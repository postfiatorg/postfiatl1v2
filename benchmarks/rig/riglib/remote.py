"""What the rig does on its rented machines, over SSH.

The commands, flags and timers come from `network.py`, the same ones the
local network runs. Every machine reached here was created by the rig and
carries its tag. Nothing in this file calls the provider.

This path was written against the provider's documentation and tested only
with a mocked provider. The first real rental is its first real run.
"""

from __future__ import annotations

import json
import os
import shlex
import shutil
import subprocess
import tarfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from . import machine as machine_facts
from . import network, series, timeline, wallets
from .network import REPO, RigError, Layout

REMOTE = "/opt/perf-rig"
P2P_BASE = 26000
RPC_BASE = 26650
PROXY_PORT = 8080
# The client's forwarded port has the proxy's number, so the Origin the proxy allows is one value.
TUNNEL_PORT = PROXY_PORT
NODE_SETUP = "https://deb.nodesource.com/setup_22.x"
BUNDLE = ("wallet-proxy", "wallet-extension/wasm", "benchmarks/feature-payments")
BUNDLE_SKIP = ("benchmarks/feature-payments/results",)
WALLET_PAIRS = 7  # one for each client's serial series and five lanes on the near client
PARALLEL = 14


def say(message):
    print(time.strftime("%H:%M:%S"), message, flush=True)


class Ssh:
    """SSH with the run's own key and its own known-hosts file."""

    def __init__(self, folder):
        self.key = Path(folder) / "id_ed25519"
        self.options = ["-i", str(self.key), "-o", f"UserKnownHostsFile={Path(folder) / 'known_hosts'}",
                        "-o", "StrictHostKeyChecking=accept-new", "-o", "BatchMode=yes",
                        "-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=30", "-o", "LogLevel=ERROR"]

    def run(self, address, script, timeout=900, check=True):
        result = subprocess.run(["ssh", *self.options, f"root@{address}", "bash -seuo pipefail"],
                                input=script, capture_output=True, text=True, timeout=timeout)
        if check and result.returncode != 0:
            tail = (result.stderr.strip().splitlines() or ["no error text"])[-1][:400]
            raise RigError(f"a step on a rented machine failed ({result.returncode}): {tail}")
        return result

    def put(self, address, local, remote_path):
        subprocess.run(["scp", "-q", *self.options, str(local), f"root@{address}:{remote_path}"],
                       check=True, timeout=1800)

    def get(self, address, remote_path, local):
        Path(local).parent.mkdir(parents=True, exist_ok=True)
        return subprocess.run(["scp", "-q", "-r", *self.options, f"root@{address}:{remote_path}", str(local)],
                              timeout=1800).returncode

    def forward(self, address, local_port, target_host, target_port):
        """A local port that reaches `target_host:target_port` from that machine."""
        return subprocess.Popen(
            ["ssh", *self.options, "-N", "-o", "ExitOnForwardFailure=yes",
             "-L", f"127.0.0.1:{local_port}:{target_host}:{target_port}", f"root@{address}"],
            stdin=subprocess.DEVNULL)


def unit(name, command, env=None, cwd=None, log_dir=f"{REMOTE}/net/logs"):
    """Shell text that starts one service as a transient unit named perf-rig-…"""
    parts = ["systemd-run", "--quiet", "--collect", f"--unit=perf-rig-{name}",
             "--property=LimitNOFILE=65536",
             f"--property=StandardOutput=append:{log_dir}/{name}.stdout.log",
             f"--property=StandardError=append:{log_dir}/{name}.stderr.log"]
    parts += [f"--setenv={key}={value}" for key, value in (env or {}).items()]
    if cwd:
        parts.append(f"--working-directory={cwd}")
    return " ".join(shlex.quote(str(part)) for part in [*parts, "--", *command])


STOP_UNITS = "systemctl stop 'perf-rig-*.service' 2>/dev/null || true\n" \
             "systemctl reset-failed 'perf-rig-*.service' 2>/dev/null || true\n"


def wait_file(path, seconds=600):
    return (f"for i in $(seq {seconds}); do test -e {shlex.quote(str(path))} && break; sleep 1; done\n"
            f"test -e {shlex.quote(str(path))}\n")


def by_role(run, role):
    return [m for m in run["machines"] if m["role"] == role]


def each(machines, action):
    with ThreadPoolExecutor(max_workers=PARALLEL) as pool:
        return list(pool.map(action, machines))


def source_bundle(folder):
    """The proxy and the payment benchmark, packed from this checkout."""
    path = Path(folder) / "source.tar.gz"
    if not (REPO / "wallet-proxy" / "node_modules").is_dir():
        raise RigError("run `npm ci --prefix wallet-proxy` first; the proxy host needs its packages")
    with tarfile.open(path, "w:gz") as bundle:
        for name in BUNDLE:
            bundle.add(REPO / name, arcname=name,
                       filter=lambda item: None if item.name.startswith(BUNDLE_SKIP) else item)
    return path


def prepare_machines(args, run):
    """After `cloud up`: reach every machine, close it to outsiders, install what it runs."""
    folder = Path(args.ledger).expanduser().parent / "runs" / run["run_id"]
    ssh = Ssh(folder)
    machines = run["machines"]
    addresses = [m["address"] for m in machines]

    def reach(m):
        for _ in range(60):
            if ssh.run(m["address"], "true\n", timeout=30, check=False).returncode == 0:
                return
            time.sleep(10)
        raise RigError(f"{m['name']} did not answer over SSH; run cloud sweep")
    each(machines, reach)
    # Only the run's own machines may reach a validator or RPC port. SSH stays key-only.
    firewall = "ufw --force reset >/dev/null\nufw default deny incoming >/dev/null\n" \
               "ufw default allow outgoing >/dev/null\nufw allow 22/tcp >/dev/null\n" \
               + "".join(f"ufw allow from {address} >/dev/null\n" for address in addresses) \
               + f"ufw --force enable >/dev/null\nmkdir -p -m 700 {REMOTE}/builds {REMOTE}/results\n"
    each(machines, lambda m: ssh.run(m["address"], firewall))
    bundle = source_bundle(folder)
    # A new machine may still hold the package lock for its first-boot updates.
    node = (f"export DEBIAN_FRONTEND=noninteractive\n"
            f"for attempt in $(seq 12); do\n"
            f"  if curl -fsSL {NODE_SETUP} | bash - >/dev/null 2>&1 && apt-get install -y nodejs >/dev/null 2>&1\n"
            f"  then break; fi\n  sleep 20\ndone\n"
            f"node --version | grep -q '^v22\\.'\nmkdir -p {REMOTE}/src\n"
            f"tar -xzf {REMOTE}/source.tar.gz -C {REMOTE}/src\n")

    def install(m):
        ssh.put(m["address"], bundle, f"{REMOTE}/source.tar.gz")
        ssh.run(m["address"], node, timeout=1200)
        if m["role"] == "client":
            # The client reaches the proxy through a forwarded port, with the run's key.
            ssh.put(m["address"], ssh.key, "/root/.ssh/perf-rig")
            ssh.run(m["address"], "chmod 600 /root/.ssh/perf-rig\n")
    each([m for m in machines if m["role"] != "validator"], install)
    run["round_trips_ms"] = round_trips(ssh, run)
    say(f"{len(machines)} machines reachable, closed to outsiders and installed")


def round_trips(ssh, run):
    """Average ping time between the first validator of every pair of regions."""
    first = {}
    for m in by_role(run, "validator"):
        first.setdefault(m["region"], m)
    table = {}
    for region, source in first.items():
        script = "".join(f"echo {other} $(ping -c 5 -q {target['address']} | tail -1)\n"
                         for other, target in first.items() if other != region)
        row = {}
        for line in ssh.run(source["address"], script, check=False).stdout.splitlines():
            other, _, rest = line.partition(" ")
            if "=" in rest:  # rtt min/avg/max/mdev = a/b/c/d ms
                row[other] = float(rest.split("=")[1].split("/")[1])
        table[region] = row
    return table


class Deployment:
    """One build installed on the run's machines as a fresh chain."""

    def __init__(self, args, run, build, index, result):
        self.args, self.run, self.result = args, run, Path(result)
        self.ssh = Ssh(Path(args.ledger).expanduser().parent / "runs" / run["run_id"])
        self.tools = network.Tools(Path(build) / "postfiat-node", Path(build) / "postfiat-root-account",
                                   args.genesis_tool)
        self.digest = machine_facts.sha256(self.tools.node)
        self.remote_node = f"{REMOTE}/builds/{self.digest}/postfiat-node"
        self.layout = Layout(f"{REMOTE}/net", self.remote_node)
        self.validators = by_role(run, "validator")
        self.names = [m["name"] for m in self.validators]
        self.proxy = by_role(run, "proxy")[0]
        self.clients = {m["name"]: m for m in by_role(run, "client")}
        self.chain_id = f"perf-rig-{run['run_id']}-{index + 1}"
        self.stage = self.result / "network"
        self.token = os.urandom(24).hex()
        self.extra_validator_env = network.parse_env(args.validator_env)
        self.extra_proxy_env = network.parse_env(args.proxy_env)
        self.timers = {"heartbeat-ms": args.heartbeat_ms} if args.heartbeat_ms else {}
        self.forwarder = None

    def start(self):
        os.umask(0o077)
        self.stage.mkdir(parents=True)
        self.chain = network.generate_network(
            self.stage, self.tools, self.chain_id, [m["address"] for m in self.validators],
            P2P_BASE, RPC_BASE)
        say(f"chain {self.chain_id}; build {self.digest[:12]}; installing on {len(self.validators)} validators")
        each(self.validators, self.install_validator)
        proposer = self.chain["fastpay_proposer"]
        others = [m for m in self.validators if m["name"] != proposer]
        leader = next(m for m in self.validators if m["name"] == proposer)
        each(others, self.start_validator)
        self.ssh.put(leader["address"], self.chain["fastpay_batch"], f"{REMOTE}/net/fastpay-batch.json")
        round_command = network.governance_round_command(
            self.layout, proposer, f"{REMOTE}/net/fastpay-batch.json", f"{REMOTE}/net/fastpay-round", 1)
        env = " ".join(f"{k}={shlex.quote(v)}" for k, v in {**network.VALIDATOR_ENV, **network.ROUND_ENV}.items())
        self.ssh.run(leader["address"], f"env {env} {shlex.join(round_command)} >/dev/null\n")
        self.start_validator(leader)
        each(self.validators, self.start_rpc)
        self.start_proxy()
        self.fund()

    def install_validator(self, m):
        name, address, layout = m["name"], m["address"], self.layout
        folder = f"{REMOTE}/builds/{self.digest}"
        self.ssh.run(address, STOP_UNITS + f"rm -rf {REMOTE}/net\n"
                     f"mkdir -p -m 700 {REMOTE}/net/keys {REMOTE}/net/logs/{name} {layout.signer_dir(name)} {folder}\n")
        if self.ssh.run(address, f"test -x {self.remote_node}\n", check=False).returncode != 0:
            self.ssh.put(address, self.tools.node, self.remote_node)
            self.ssh.run(address, f"chmod 700 {self.remote_node}\n")
        for local, remote_path in ((self.stage / "genesis.json", layout.genesis),
                                   (self.stage / "topology.json", layout.topology),
                                   (self.stage / "faucet-public.json", layout.faucet_public),
                                   (self.stage / "keys" / f"{name}-active.json", layout.keys(name, "active")),
                                   (self.stage / "keys" / f"{name}-link.json", layout.keys(name, "link"))):
            self.ssh.put(address, local, remote_path)
        first_use = shlex.join(network.signer_command(layout, name, self.chain, 0, True))
        init = shlex.join([self.remote_node, "init", "--genesis-file", str(layout.genesis), "--node-id", name,
                           "--data-dir", str(layout.data(name)), "--faucet-account-file",
                           str(layout.faucet_public)])
        guard = layout.signer_dir(name) / "guard" / "state.json"
        self.ssh.run(address, f"{init} >/dev/null\n"
                     # First use of the fresh signer store, once, outside the routine unit.
                     f"{first_use} >/dev/null 2>&1 &\nfirst=$!\n" + wait_file(guard, 60)
                     + f"kill $first\nwait $first 2>/dev/null || true\nrm -f {layout.socket(name)}\n"
                     + unit(f"{name}-signer", network.signer_command(layout, name, self.chain, 0)) + "\n"
                     + wait_file(layout.socket(name), 60))

    def start_validator(self, m):
        name = m["name"]
        self.ssh.run(m["address"], unit(
            name, network.validator_command(self.layout, name, m["address"], self.timers),
            network.validator_env(self.layout, name, self.extra_validator_env)) + "\n"
            + wait_file(self.layout.ready(name, "transport-validator")))

    def start_rpc(self, m):
        name = m["name"]
        port = RPC_BASE + self.names.index(name)
        self.ssh.run(m["address"], unit(
            f"{name}-rpc", network.rpc_command(self.layout, name, m["address"], port), network.RPC_ENV) + "\n"
            + wait_file(self.layout.ready(name, "rpc")))

    def start_proxy(self):
        fleet = {m["name"]: (m["address"], RPC_BASE + index) for index, m in enumerate(self.validators)}
        env = {**network.proxy_env(PROXY_PORT, fleet, f"{REMOTE}/proxy/fastpay-outbox.json", self.extra_proxy_env),
               "WALLET_PROXY_API_TOKEN": self.token, "HOME": f"{REMOTE}/proxy"}
        address = self.proxy["address"]
        self.ssh.run(address, STOP_UNITS + f"rm -rf {REMOTE}/proxy\nmkdir -p -m 700 {REMOTE}/proxy/logs\n"
                     + unit("proxy", ["/usr/bin/node", "server.js"], env,
                            cwd=f"{REMOTE}/src/wallet-proxy", log_dir=f"{REMOTE}/proxy/logs") + "\n")
        tunnel = ["/usr/bin/ssh", "-N", "-i", "/root/.ssh/perf-rig", "-o", "StrictHostKeyChecking=accept-new",
                  "-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=30",
                  "-L", f"127.0.0.1:{TUNNEL_PORT}:127.0.0.1:{PROXY_PORT}", f"root@{address}"]
        for client in self.clients.values():
            self.ssh.run(client["address"], STOP_UNITS + f"rm -rf {REMOTE}/wallets {REMOTE}/client-logs\n"
                         f"mkdir -p -m 700 {REMOTE}/wallets {REMOTE}/client-logs\n"
                         + unit("tunnel", tunnel, log_dir=f"{REMOTE}/client-logs") + "\n")

    def rpc(self):
        """A local port forwarded to the first validator's RPC port."""
        if self.forwarder is None:
            port = network.spread_ports(4, network.loopback_port_free)["proxy"]
            first = self.validators[0]
            self.forwarder = self.ssh.forward(first["address"], port, first["address"], RPC_BASE)
            network.wait_for(lambda: not network.loopback_port_free(port), 60, "the RPC forward")
            self.local_rpc = ("127.0.0.1", port)
        return self.local_rpc

    def fund(self):
        folder = self.stage / "wallets"

        def active():
            try:
                return network.rpc_call(*self.rpc(), "fastpay_recovery_committee").get("active")
            except RigError:
                return None
        network.wait_for(active, 900, "an active FastPay committee", poll=2)
        faucet = wallets.Faucet(self.tools, self.chain, self.chain["faucet_root"], self.rpc(),
                                folder / "faucet-work")
        faucet.appoint()
        # The lock port is taken on the client; there only its range matters.
        self.pairs = wallets.create_pairs(
            WALLET_PAIRS, lambda name: wallets.create_pair(self.tools, self.chain, folder, name),
            usable=lambda port: port in wallets.LOCK_PORTS)
        for pair in self.pairs:
            for wallet in pair:
                faucet.pay(wallet["address"], 1_000_000_000)
        for client in self.clients.values():
            for pair in self.pairs:
                for wallet in pair:
                    for kind in ("root", "everyday"):
                        self.ssh.put(client["address"], wallet[kind], f"{REMOTE}/wallets/")
        say("FastPay committee active; wallets funded and copied to the clients")

    def remote_pair(self, index):
        return [tuple(f"{REMOTE}/wallets/{Path(wallet[kind]).name}" for kind in ("root", "everyday"))
                for wallet in self.pairs[index]]

    def height(self):
        return network.rpc_call(*self.rpc(), "status")["block_height"]

    def collect(self):
        """Every validator's logs, into the result folder in the local layout."""
        raw = self.result / "validator-logs-raw"
        flat = self.result / "validator-logs-flat"
        for folder in (raw, flat):
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir(parents=True)
        # Each machine's log folder already has the local layout for its one validator.
        each(self.validators, lambda m: self.ssh.get(m["address"], f"{REMOTE}/net/logs", raw / m["name"]))
        for m in self.validators:
            if (raw / m["name"]).is_dir():
                shutil.copytree(raw / m["name"], flat, dirs_exist_ok=True)
        shutil.rmtree(raw)
        return timeline.collect_logs(flat, self.names, self.result / "validator-logs")

    def stop(self):
        if self.forwarder is not None:
            self.forwarder.terminate()
            self.forwarder.wait(timeout=20)
            self.forwarder = None


class RemoteRunner:
    """Runs the payment benchmark on a client machine and brings its files back."""

    def __init__(self, deployment, client):
        self.deployment, self.client = deployment, client
        self.proxy_url = f"ws://127.0.0.1:{TUNNEL_PORT}"

    def path(self, out):
        return f"{REMOTE}/results/{self.deployment.chain_id}/{self.client['name']}/{Path(out).name}"

    def execute(self, arguments, out):
        remote_out = self.path(out)
        command = shlex.join(["node", series.RUNNER, *arguments])
        result = self.deployment.ssh.run(
            self.client["address"],
            f"mkdir -p {shlex.quote(str(Path(remote_out).parent))}\ncd {REMOTE}/src\n"
            f"WALLET_PROXY_API_TOKEN={self.deployment.token} {command}\n", timeout=4 * 3600, check=False)
        Path(out).parent.mkdir(parents=True, exist_ok=True)
        shutil.rmtree(out, ignore_errors=True)  # a resumed run is fetched whole again
        self.deployment.ssh.get(self.client["address"], remote_out, out)
        with open(Path(out).parent / f"{Path(out).name}.console.log", "a") as console:
            console.write(result.stdout + result.stderr)
        return result.returncode


def run_builds(args, run):
    """`cloud run --builds A,B,A`: each build in turn on the same machines, the series for each."""
    builds = [build for build in args.builds.split(",") if build]
    left = run["watchdog_deadline_unix"] - time.time()
    say(f"{len(builds)} builds; the watchdog deletes the machines in {max(0, left) / 60:.0f} minutes")
    if left <= 0:
        raise RigError("the watchdog deadline has passed; run cloud sweep and start a new run")
    root = Path(args.out or Path(args.ledger).expanduser().parent / "results" / run["run_id"]).resolve()
    root.mkdir(parents=True, exist_ok=True)
    (root / "round-trips.json").write_text(json.dumps(run.get("round_trips_ms", {}), indent=2) + "\n")
    worst = 0
    for index, build in enumerate(builds):
        label = f"{index + 1:02d}-{Path(build).resolve().name}"
        result = root / time.strftime(f"{label}-%H%M%S")
        result.mkdir()
        deployment = Deployment(args, run, build, index, result)
        heartbeat_ms = {**network.TIMERS, **deployment.timers}["heartbeat-ms"]
        facts = {
            "schema": "perf-rig-result-v1", "kind": "cloud", "build": str(build), "phase": label,
            "position_in_run": index + 1, "builds_in_run": builds, "chain_id": deployment.chain_id,
            "validators": len(deployment.validators), "plan": run["plan"],
            "regions": {m["name"]: m["region"] for m in run["machines"]},
            "node_binary_sha256": deployment.digest, "rig_commit": build_commit(),
            "settings": {"timers_ms": {**network.TIMERS, **deployment.timers},
                         "validator_env": {**network.VALIDATOR_ENV, **deployment.extra_validator_env},
                         "rpc_env": network.RPC_ENV,
                         "proxy_env": {**network.PROXY_ENV, **deployment.extra_proxy_env}},
            "client_route": "each client reaches the proxy through an SSH forwarded port",
            "round_trips_ms": run.get("round_trips_ms", {}),
            "series": {"count": args.count, "gap_ms": args.gap_ms, "cert": args.cert},
            "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "outcome": {},
            "attempts": {},  # runs of the benchmark per series; above 1 it failed and was resumed
        }

        def save():
            (result / "meta.json").write_text(json.dumps(facts, indent=2) + "\n")
        save()
        try:
            deployment.start()
            facts["genesis_hash"] = deployment.chain["genesis_hash"]
            meta = {"release": label, "commit": facts["rig_commit"][:9], "machines": "separate",
                    "network": deployment.chain_id, "validators": len(deployment.validators)}
            near = RemoteRunner(deployment, deployment.clients["client-near"])
            far = RemoteRunner(deployment, deployment.clients["client-far"])
            for name, runner, pair in (("payments-near", near, 0), ("payments-far", far, 1)):
                say(f"{label}: {name}, {args.count} normal and {args.count} FastPay payments")
                facts["outcome"][name], facts["attempts"][name] = series.run_payments(
                    runner, deployment.remote_pair(pair), meta, result / name, args.count, args.gap_ms, args.cert)
                save()
            say(f"{label}: five-at-once from the near client")
            facts["outcome"]["five-at-once"], facts["attempts"]["five-at-once"] = series.run_lanes(
                near, [deployment.remote_pair(lane) for lane in range(2, 7)], meta, result / "five-at-once",
                args.count, args.gap_ms)
            save()
            say(f"{label}: {args.count} empty rounds, one each {heartbeat_ms} ms")
            facts["outcome"]["empty-rounds"] = series.run_empty_rounds(
                deployment.height, deployment.collect, meta, result / "empty-rounds", args.count, heartbeat_ms)
            collected = deployment.collect()
            for name in ("payments-near", "payments-far", "five-at-once"):
                facts.setdefault("timeline_rows", {})[name] = series.write_timeline(
                    collected, result / name, deployment.names, label)
        finally:
            deployment.stop()
            facts["finished"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
            save()
        for line in series.summary_lines(result):
            print(label, line)
        worst = max([worst, *facts["outcome"].values()])
    say(f"results in {root}. The machines are still rented: finish with rig cloud down")
    return 1 if worst else 0


def build_commit():
    try:
        return subprocess.run(["git", "-C", str(REPO), "rev-parse", "HEAD"], capture_output=True,
                              text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"
