"""What the rig does on its rented machines, over SSH.

The commands, flags and timers come from `network.py`, the same ones the
local network runs. `cloud run` has checked every machine against the
provider's record before anything here connects. Nothing in this file calls
the provider, and no child process started here receives the provider key.

This path has been tested with a mocked provider and local stand-ins only.
The first real rental is its first real run.
"""

from __future__ import annotations

import ipaddress
import json
import os
import secrets
import shlex
import shutil
import subprocess
import tarfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from . import ledger as money
from . import machine as machine_facts
from . import fastpay, network, series, timeline, vultr, wallets
from .network import REPO, RigError, Layout, safe_env

REMOTE = "/opt/perf-rig"
P2P_BASE = 26000
RPC_BASE = 26650
PROXY_PORT = 8080
# The client's forwarded port has the proxy's number, so the Origin the proxy allows is one value.
TUNNEL_PORT = PROXY_PORT
NODE_SETUP = "https://deb.nodesource.com/setup_22.x"
# The node refuses to listen on a public address. Validators talk over a private
# WireGuard overlay, as the live network's do; the operator still uses SSH on the
# public address.
OVERLAY_NET = "10.213.77"
WG_INTERFACE = "perfrig"
WG_PORT = 51820
FIREWALL_VERSION = 2
NUDGE_PAIRS = 3
# Two serial series, five lanes, and for each client its own pairs for the block nudge.
WALLET_PAIRS = 7 + 2 * NUDGE_PAIRS
PARALLEL = 14
CLEANUP_MARGIN_SECONDS = 900
PROBE = f"{REMOTE}/src/benchmarks/rig/probe.cjs"
# The live validators and proxy run with these; a rented machine starts with the defaults.
PARITY_TCP = {"net.ipv4.tcp_slow_start_after_idle": "0", "net.core.default_qdisc": "fq",
              "net.ipv4.tcp_congestion_control": "bbr"}
TCP_FILE = "/etc/sysctl.d/90-perf-rig-tcp.conf"
TCP_STOCK = "/etc/perf-rig-stock-tcp"
q = shlex.quote


def say(message):
    print(time.strftime("%H:%M:%S"), message, flush=True)


def ip_literal(text):
    """An IPv4 address as text, or a refusal. Nothing else ever reaches an ssh command line."""
    try:
        address = ipaddress.ip_address(text)
    except (ValueError, TypeError):
        raise RigError("a machine address is not an IP address") from None
    if address.version != 4 or address.is_loopback or address.is_unspecified:
        raise RigError("a machine address is not a usable IPv4 address")
    return str(address)


class Ssh:
    """SSH with the run's own key and nothing from the operator's configuration.

    The first contact with a machine records its host key in the run's own
    file; after that a changed key is refused.
    """

    def __init__(self, folder, guard):
        """`guard(address)` is called immediately before every connection. It must
        raise unless that address is still the recorded machine of this run."""
        self.guard = guard
        self.key = Path(folder) / "id_ed25519"
        self.options = [
            "-F", "/dev/null", "-i", str(self.key), "-o", "IdentitiesOnly=yes",
            "-o", f"UserKnownHostsFile={Path(folder) / 'known_hosts'}",
            "-o", "GlobalKnownHostsFile=/dev/null", "-o", "StrictHostKeyChecking=accept-new",
            "-o", "BatchMode=yes", "-o", "ForwardAgent=no", "-o", "ConnectTimeout=15",
            "-o", "ServerAliveInterval=30", "-o", "LogLevel=ERROR"]

    def run(self, address, script, timeout=900, check=True):
        """Run a script, given on standard input, on one machine. With `check`, a
        non-zero exit is an error; without it the caller reads `returncode`."""
        self.guard(address)
        result = subprocess.run(
            ["ssh", *self.options, f"root@{ip_literal(address)}", "bash -seuo pipefail"],
            input=script, capture_output=True, text=True, timeout=timeout, env=safe_env())
        if check and result.returncode != 0:
            raise RigError(f"a step on a rented machine failed ({result.returncode}): "
                           + failure_text(result.stderr, result.stdout))
        return result

    def put(self, address, local, remote_path):
        self.guard(address)
        code = subprocess.run(
            ["scp", "-q", *self.options, str(local), f"root@{ip_literal(address)}:{q(str(remote_path))}"],
            timeout=1800, env=safe_env(), stdin=subprocess.DEVNULL).returncode
        if code != 0:
            raise RigError(f"copying a file to a rented machine failed ({code})")

    def get(self, address, remote_path, local):
        Path(local).parent.mkdir(parents=True, exist_ok=True)
        self.guard(address)
        code = subprocess.run(
            ["scp", "-q", "-r", *self.options, f"root@{ip_literal(address)}:{q(str(remote_path))}", str(local)],
            timeout=1800, env=safe_env(), stdin=subprocess.DEVNULL).returncode
        if code != 0:
            raise RigError(f"copying results from a rented machine failed ({code})")

    def forward(self, address, local_port, target_host, target_port):
        """A local port that reaches `target_host:target_port` from that machine."""
        self.guard(address)
        return subprocess.Popen(
            ["ssh", *self.options, "-N", "-o", "ExitOnForwardFailure=yes",
             "-L", f"127.0.0.1:{int(local_port)}:{ip_literal(target_host)}:{int(target_port)}",
             f"root@{ip_literal(address)}"], stdin=subprocess.DEVNULL, env=safe_env())


def failure_text(stderr, stdout="", lines=8):
    """The last lines a failed step printed, made safe to show: its error stream, or its
    output when that is empty."""
    kept = [line.strip() for line in (stderr or "").splitlines() if line.strip()] \
        or [line.strip() for line in (stdout or "").splitlines() if line.strip()]
    if not kept:
        return "it printed nothing"
    # The node prints its error and then its whole usage text: the error lines are what matter.
    errors = [line for line in kept if line.lower().startswith(("error", "unit perf-rig-"))]
    kept = errors or kept
    return " | ".join("".join(char if 32 <= ord(char) < 127 else "?" for char in line)[:300]
                      for line in kept[-lines:])


def slice_name(validator):
    """The control group that holds one validator's three services. No dash: in a slice
    name a dash would nest it under another slice."""
    return "perfrig" + validator.replace("-", "") + ".slice"


def slice_file(node, pin=True):
    """A slice that holds a packed validator to its memory limit and, unless pinning is
    switched off for the run, to its own cores."""
    cores = node["cores"]
    cpus = f"AllowedCPUs={cores[0]}-{cores[-1]}\n" if pin else ""
    return (f"[Unit]\nDescription=perf-rig {node['name']}\n\n[Slice]\n"
            f"{cpus}MemoryMax={node['memory_max']}\n")


def unit(name, command, env=None, cwd=None, log_dir=f"{REMOTE}/net/logs", slice_unit=None):
    """Shell text that starts one service as a transient unit named perf-rig-…"""
    parts = ["systemd-run", "--quiet", "--collect", f"--unit=perf-rig-{name}",
             *([f"--slice={slice_unit}"] if slice_unit else []),
             "--property=LimitNOFILE=65536",
             f"--property=StandardOutput=append:{log_dir}/{name}.stdout.log",
             f"--property=StandardError=append:{log_dir}/{name}.stderr.log"]
    parts += [f"--setenv={key}={value}" for key, value in (env or {}).items()]
    if cwd:
        parts.append(f"--working-directory={cwd}")
    return shlex.join(str(part) for part in [*parts, "--", *command])


STOP_UNITS = "systemctl stop 'perf-rig-*.service' 2>/dev/null || true\n" \
             "systemctl reset-failed 'perf-rig-*.service' 2>/dev/null || true\n"


def wait_file(path, seconds=600):
    return (f"for i in $(seq {int(seconds)}); do test -e {q(str(path))} && break; sleep 1; done\n"
            f"test -e {q(str(path))}\n")


def unit_log_tail(name, log_dir):
    """Shell text that prints the end of a unit's error log, or of its journal."""
    log = q(f"{log_dir}/{name}.stderr.log")
    return (f"{{ test -s {log} && tail -n 8 {log}; }} >&2 || "
            f"journalctl -u {q('perf-rig-' + name)} -n 8 --no-pager >&2 || true\n")


def wait_unit(name, path=None, seconds=600, log_dir=f"{REMOTE}/net/logs"):
    """Shell text that waits for a started unit: until `path` exists, or, with no path,
    for a moment to see that it stays up. If the unit stops first, or never gets
    ready, the step fails and prints the unit's own last error lines."""
    service = q(f"perf-rig-{name}")
    ready = f"test -e {q(str(path))}" if path else "test $i -ge 3"
    return (f"for i in $(seq {int(seconds)}); do\n"
            f"  {ready} && break\n"
            f"  systemctl is-active --quiet {service} || break\n"
            "  sleep 1\ndone\n"
            f"if ! systemctl is-active --quiet {service} || ! {{ {ready}; }}; then\n"
            f"  echo {q('unit perf-rig-' + name + ' did not come up:')} >&2\n"
            f"  {unit_log_tail(name, log_dir)}"
            "  exit 1\nfi\n")


def overlay_plan(machines):
    """A private overlay address for each machine of the run, by its place in the run."""
    if len(machines) > 100:
        raise RigError("too many machines for the overlay network")
    return {machine["name"]: f"{OVERLAY_NET}.{index + 1}" for index, machine in enumerate(machines)}


def overlay_addresses(machine, run):
    """The overlay addresses that live on one machine. There is one: packed validators
    share their host's address and differ by port."""
    return [machine["overlay"]]


def overlay_config(machine, run, public_keys):
    """WireGuard settings for one machine, without its private key: every other machine
    of the run as a peer, reached at its public address, routed by its overlay addresses."""
    lines = ["[Interface]"]
    lines += [f"Address = {ip_literal(address)}/24" for address in overlay_addresses(machine, run)]
    lines.append(f"ListenPort = {WG_PORT}")
    for peer in run["machines"]:
        if peer["name"] != machine["name"]:
            routed = ", ".join(f"{ip_literal(address)}/32" for address in overlay_addresses(peer, run))
            lines += ["", "[Peer]", f"PublicKey = {public_keys[peer['name']]}", f"AllowedIPs = {routed}",
                      f"Endpoint = {ip_literal(peer['address'])}:{WG_PORT}", "PersistentKeepalive = 25"]
    return "\n".join(lines) + "\n"


def ensure_overlay(home, run, ssh):
    """Build the full-mesh overlay between the run's machines, once. Each machine makes
    its own private key, which never leaves it and goes when the machine is deleted."""
    if (run.get("overlay") or {}).get("ready"):
        if run["overlay"].get("firewall") != FIREWALL_VERSION:
            # The rules changed since this run's machines were closed: lay them down again.
            each(run["machines"], lambda m: ssh.run(m["address"], firewall_script(m, run)))
            run["overlay"]["firewall"] = FIREWALL_VERSION
            home.write_run(run)
            say("firewall rules renewed on every machine")
        return
    machines = run["machines"]
    plan = overlay_plan(machines)
    for m in machines:
        m["overlay"] = plan[m["name"]]
    for entry in run.get("placement") or []:
        entry.pop("overlay", None)  # a packed validator uses its host's address
    each(machines, lambda m: ssh.run(m["address"], firewall_script(m, run)))
    key = f"/etc/wireguard/{WG_INTERFACE}.key"
    install = ("export DEBIAN_FRONTEND=noninteractive\n"
               "for attempt in $(seq 12); do\n"
               "  command -v wg >/dev/null && break\n"
               "  apt-get install -y wireguard-tools >/dev/null 2>&1 || { apt-get update >/dev/null 2>&1; sleep 15; }\n"
               "done\ncommand -v wg >/dev/null\numask 077\nmkdir -p /etc/wireguard\n"
               f"test -s {key} || wg genkey > {key}\nwg pubkey < {key}\n")
    answers = each(machines, lambda m: ssh.run(m["address"], install, timeout=900).stdout.strip().splitlines())
    public_keys = {}
    for m, lines in zip(machines, answers):
        if not lines or len(lines[-1]) != 44 or not lines[-1].endswith("="):
            raise RigError(f"{m['name']} did not return an overlay public key")
        public_keys[m["name"]] = lines[-1]

    def bring_up(m):
        conf = f"/etc/wireguard/{WG_INTERFACE}.conf"
        body = overlay_config(m, run, public_keys)
        # The private key is put into the file on the machine itself.
        ssh.run(m["address"],
                f"umask 077\nwg-quick down {WG_INTERFACE} >/dev/null 2>&1 || true\n"
                f"printf '%s' {q(body)} | sed \"s#^ListenPort#PrivateKey = $(cat {key})\\nListenPort#\" > {conf}\n"
                f"wg-quick up {WG_INTERFACE} 2>&1 | tail -n 3 >&2\nip -4 addr show dev {WG_INTERFACE} | grep -q "
                f"{q(m['overlay'] + '/')}\n")
    each(machines, bring_up)

    def reach_all(m):
        others = " ".join(q(address) for peer in machines if peer["name"] != m["name"]
                          for address in overlay_addresses(peer, run))
        ssh.run(m["address"],
                f"for peer in {others}; do\n  ok=0\n  for attempt in 1 2 3 4 5; do\n"
                "    ping -c 1 -W 3 $peer >/dev/null 2>&1 && ok=1 && break\n  done\n"
                "  test $ok -eq 1 || { echo \"no overlay route to $peer\" >&2; exit 1; }\ndone\n", timeout=300)
    each(machines, reach_all)
    run["overlay"] = {"ready": True, "firewall": FIREWALL_VERSION, "kind": "WireGuard full mesh", "network": f"{OVERLAY_NET}.0/24",
                      "interface": WG_INTERFACE, "port": WG_PORT,
                      "addresses": {m["name"]: m["overlay"] for m in machines},
                      "validator_addresses": {node["name"]: node["overlay"]
                                              for node in money.validator_nodes(run)}}
    run["round_trips_ms"] = {"direct": round_trips(ssh, run, "address"),
                             "overlay": round_trips(ssh, run, "overlay")}
    home.write_run(run)
    say(f"overlay up: {len(machines)} machines on {OVERLAY_NET}.0/24, every pair reachable")


def tcp_script(stock=False):
    """Shell text that gives a machine the live network's TCP settings, or, with `stock`,
    puts back the values it had when the rig first touched it. Prints the three values."""
    keys = " ".join(PARITY_TCP)
    # The first time, remember what the machine came with.
    script = (f"test -s {TCP_STOCK} || for key in {keys}; do echo \"$key=$(sysctl -n $key)\"; done > {TCP_STOCK}\n")
    if stock:
        script += f"rm -f {TCP_FILE}\nwhile read -r line; do sysctl -q -w \"$line\"; done < {TCP_STOCK}\n"
    else:
        body = "".join(f"{key} = {value}\n" for key, value in PARITY_TCP.items())
        script += (f"printf '%s' {q(body)} > {TCP_FILE}\nmodprobe tcp_bbr 2>/dev/null || true\n"
                   f"sysctl -q -p {TCP_FILE}\n")
    return script + f"for key in {keys}; do echo \"$key=$(sysctl -n $key)\"; done\n"


def read_settings(text):
    """`key=value` lines as a dict."""
    return dict(line.split("=", 1) for line in text.splitlines() if "=" in line)


def ensure_tcp(ssh, run, stock=False):
    """Set and verify the TCP settings on every machine of the run. Returns what to record."""
    def apply(m):
        return read_settings(ssh.run(m["address"], tcp_script(stock), timeout=120).stdout)
    values = dict(zip((m["name"] for m in run["machines"]), each(run["machines"], apply)))
    for name, got in values.items():
        if set(got) != set(PARITY_TCP):
            raise RigError(f"{name} did not report its TCP settings")
        if not stock and got != PARITY_TCP:
            raise RigError(f"{name} did not take the TCP settings: " + ", ".join(
                f"{key} is {vultr.sanitise(got[key])[:20]}" for key in PARITY_TCP if got[key] != PARITY_TCP[key]))
    same = len({json.dumps(got, sort_keys=True) for got in values.values()}) == 1
    return {"mode": "stock: as the machines came" if stock else "parity with the live network",
            "values": next(iter(values.values())) if same else values}


def window_script(segments, peer):
    """Shell text that sets, or with no number clears, the initial send and receive windows
    on the default route and on every route of the overlay interface, then prints the two
    windows of the route to `peer`, an overlay address (0 0 when the route names none)."""
    extra = f" initcwnd {int(segments)} initrwnd {int(segments)}" if segments else ""
    strip = "sed -E 's/ (initcwnd|initrwnd) [0-9]+//g; s/ linkdown//g; s/ +$//'"
    return ("change() { while IFS= read -r route; do if test -n \"$route\"; then "
            f"ip -4 route change $route{extra}; fi; done; }}\n"
            f"ip -4 route show default | head -n 1 | {strip} | change\n"
            # Listed for one interface, a route is printed without its interface.
            f"ip -4 route show dev {WG_INTERFACE} | {strip} | sed 's/$/ dev {WG_INTERFACE}/' | change\n"
            f"got=$(ip -4 route get {q(ip_literal(peer))})\n"
            "cwnd=$(echo \"$got\" | sed -nE 's/.* initcwnd ([0-9]+).*/\\1/p')\n"
            "rwnd=$(echo \"$got\" | sed -nE 's/.* initrwnd ([0-9]+).*/\\1/p')\n"
            "echo \"${cwnd:-0} ${rwnd:-0}\"\n")


def ensure_windows(ssh, run, segments=None):
    """Set the initial windows on the proxy host and on every machine that carries a
    validator, and verify them on the route the proxy-to-validator traffic takes. With no
    number the routes go back to the system's default of 10 segments."""
    proxy = by_role(run, "proxy")[0]
    carriers = {node["host"] for node in money.validator_nodes(run)}
    machines = [m for m in run["machines"] if m["name"] in carriers]
    want = f"{segments} {segments}" if segments else "0 0"

    def apply(m):
        peer = machines[0]["overlay"] if m is proxy else proxy["overlay"]
        got = ssh.run(m["address"], window_script(segments, peer), timeout=120).stdout.strip().splitlines()
        if not got or got[-1] != want:
            raise RigError(f"{m['name']} did not take the initial windows")
    each([proxy, *machines], apply)
    return {"segments": segments or 10, "set_by_the_rig": bool(segments),
            "routes": "the default route and the overlay routes of the proxy host and of every machine "
                      "that carries a validator; checked with ip route get on the overlay route between them"}


def by_role(run, role):
    return [m for m in run["machines"] if m["role"] == role]


def each(machines, action):
    with ThreadPoolExecutor(max_workers=PARALLEL) as pool:
        return list(pool.map(action, machines))


def bundle_files():
    """Exactly the files the proxy host and the clients run: the proxy's own top-level
    modules and its installed packages, the wallet's two WASM files, and the payment
    benchmark. No tests, no results, nothing else of the repository."""
    proxy = REPO / "wallet-proxy"
    if not (proxy / "node_modules").is_dir():
        raise RigError("run `npm ci --prefix wallet-proxy` first; the proxy host needs its packages")
    files = [path for path in sorted(proxy.glob("*.js"))
             if "test" not in path.name]
    files += [proxy / "package.json", proxy / "node_modules"]
    wasm = REPO / "wallet-extension" / "wasm"
    files += [wasm / "postfiat_wallet_wasm.js", wasm / "postfiat_wallet_wasm_bg.wasm"]
    bench = REPO / "benchmarks" / "feature-payments"
    files += [bench / "run", bench / "package.json"]
    files += [path for path in sorted(bench.glob("*.mjs")) if not path.name.endswith(".test.mjs")]
    files.append(REPO / "benchmarks" / "rig" / "probe.cjs")
    return files


def source_bundle(folder):
    path = Path(folder) / "private" / "bundle.tar.gz"
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    with tarfile.open(path, "w:gz") as bundle:
        for item in bundle_files():
            bundle.add(item, arcname=str(item.relative_to(REPO)))
    return path


def firewall_script(machine, run):
    """Rules for one machine. SSH from the operator and the run's machines. The overlay's
    UDP port from the run's machines only. A validator's peer port from the validators'
    overlay addresses; its RPC port from the proxy host's overlay address and its own.
    Nothing else comes in."""
    validators = money.validator_nodes(run)
    lines = ["ufw --force reset >/dev/null", "ufw default deny incoming >/dev/null",
             "ufw default allow outgoing >/dev/null"]

    def allow(source, port, proto="tcp"):
        lines.append(f"ufw allow proto {proto} from {q(ip_literal(source))} to any port {int(port)} >/dev/null")
    allow(run["operator_ip"], 22)
    for other in run["machines"]:
        allow(other["address"], 22)
        if other["name"] != machine["name"]:
            allow(other["address"], WG_PORT, "udp")
    carriers = {node["host"] for node in validators}
    peer_addresses = {address for other in run["machines"] if other["name"] in carriers and "overlay" in other
                      for address in overlay_addresses(other, run)}
    if "overlay" in machine:
        for index, node in enumerate(validators):
            if node["host"] != machine["name"]:
                continue
            # A validator dials out from its machine's first overlay address, not its own,
            # so every overlay address of every machine that carries a validator is admitted.
            for source in sorted(peer_addresses):
                allow(source, P2P_BASE + 2 * index)
            allow(by_role(run, "proxy")[0]["overlay"], RPC_BASE + index)
            allow(machine["overlay"], RPC_BASE + index)
    lines += ["ufw --force enable >/dev/null", f"mkdir -p -m 700 {REMOTE}/builds {REMOTE}/results"]
    return "\n".join(lines) + "\n"


def prepare_machines(home, run, client):
    """After `cloud up`: reach every machine, close it, check it is still reachable,
    and install what the proxy host and the clients run. No service starts before this."""
    folder = home.run_dir(run["run_id"])
    ssh = Ssh(folder, vultr.Guard(client, run))
    machines = run["machines"]

    def reach(m):
        for _ in range(60):
            if ssh.run(m["address"], "true\n", timeout=30, check=False).returncode == 0:
                return
            time.sleep(10)
        raise RigError(f"{m['name']} did not answer over SSH")
    each(machines, reach)

    ensure_overlay(home, run, ssh)  # closes each machine, then builds the private overlay
    run["tcp"] = ensure_tcp(ssh, run)  # the live network's TCP settings, from the start
    home.write_run(run)
    each(machines, lambda m: ssh.run(m["address"], "ufw status | grep -q '^Status: active'\n"))  # fresh connections
    bundle = source_bundle(folder)
    # A new machine may still hold the package lock for its first-boot updates.
    node = ("export DEBIAN_FRONTEND=noninteractive\n"
            "for attempt in $(seq 12); do\n"
            f"  if curl -fsSL {q(NODE_SETUP)} | bash - >/dev/null 2>&1 && apt-get install -y nodejs >/dev/null 2>&1\n"
            "  then break; fi\n  sleep 20\ndone\n"
            f"node --version | grep -q '^v22\\.'\nmkdir -p {REMOTE}/src\n"
            f"tar -xzf {REMOTE}/bundle.tar.gz -C {REMOTE}/src\n")
    tunnel_public = (folder / "tunnel_ed25519.pub").read_text().strip()
    # The tunnel key can open the proxy's loopback port and nothing else: no shell, no other forward.
    restricted = (f'restrict,port-forwarding,permitopen="127.0.0.1:{PROXY_PORT}",command="/bin/false" '
                  f"{tunnel_public}")

    def install(m):
        ssh.put(m["address"], bundle, f"{REMOTE}/bundle.tar.gz")
        ssh.run(m["address"], node, timeout=1200)
        if m["role"] == "client":
            ssh.put(m["address"], folder / "tunnel_ed25519", "/root/.ssh/perf-rig-tunnel")
            ssh.run(m["address"], "chmod 600 /root/.ssh/perf-rig-tunnel\n")
        if m["role"] == "proxy":
            ssh.run(m["address"], f"printf '%s\\n' {q(restricted)} >> /root/.ssh/authorized_keys\n")
    each([m for m in machines if m["role"] != "validator"], install)
    bundle.unlink()
    say(f"{len(machines)} machines reachable, closed to outsiders and installed")


def round_trips(ssh, run, field="address"):
    """Average ping time between the first validator of every pair of regions, over the
    public addresses (`address`) or over the overlay (`overlay`)."""
    first = {}
    for m in money.validator_nodes(run):
        first.setdefault(m["region"], m)
    table = {}
    for region, source in first.items():
        script = "".join(f"echo {q(other)} $(ping -c 5 -q {q(ip_literal(target[field]))} | tail -1 || true)\n"
                         for other, target in first.items() if other != region)
        row = {}
        for line in ssh.run(source["address"], script).stdout.splitlines():
            other, _, rest = line.partition(" ")
            try:  # rtt min/avg/max/mdev = a/b/c/d ms
                row[other] = float(rest.split("=")[1].split("/")[1])
            except (IndexError, ValueError):
                row[other] = None
        table[region] = row
    return table


def proxy_round_trips(ssh, run):
    """Average ping time over the overlay from the proxy host to the first validator of
    every region."""
    first = {}
    for m in money.validator_nodes(run):
        first.setdefault(m["region"], m)
    proxy = by_role(run, "proxy")[0]
    script = "".join(f"echo {q(region)} $(ping -c 5 -q {q(ip_literal(target['overlay']))} | tail -1 || true)\n"
                     for region, target in first.items())
    row = {}
    for line in ssh.run(proxy["address"], script).stdout.splitlines():
        region, _, rest = line.partition(" ")
        try:
            row[region] = float(rest.split("=")[1].split("/")[1])
        except (IndexError, ValueError):
            row[region] = None
    return row


class Deployment:
    """One build installed on the run's machines as a fresh chain with its own name."""

    def __init__(self, args, home, run, build, index, client):
        folder = home.run_dir(run["run_id"])
        self.args, self.run = args, run
        self.ssh = Ssh(folder, vultr.Guard(client, run))
        self.tools = network.Tools(Path(build) / "postfiat-node", Path(build) / "postfiat-root-account",
                                   args.genesis_tool)
        self.digest = machine_facts.sha256(self.tools.node)
        self.remote_node = f"{REMOTE}/builds/{self.digest}/postfiat-node"
        self.layout = Layout(f"{REMOTE}/net", self.remote_node)
        self.validators = money.validator_nodes(run)
        self.names = [m["name"] for m in self.validators]
        self.hosts = {m["host"]: m["address"] for m in self.validators}  # machine name -> public address
        self.proxy = by_role(run, "proxy")[0]
        self.clients = {m["name"]: m for m in by_role(run, "client")}
        # Unique within the rental: a second build never meets the first one's chain or folders.
        self.execution = f"{index + 1}-{secrets.token_hex(2)}"
        self.chain_id = f"perf-rig-{run['run_id']}-{self.execution}"
        # Keys are staged beside the run's record, never in the result folder.
        self.stage = folder / "private" / f"stage-{self.execution}"
        self.token = secrets.token_hex(24)
        self.extra_validator_env = network.parse_env(args.validator_env)
        self.extra_proxy_env = network.parse_env(args.proxy_env)
        self.timers = {"heartbeat-ms": args.heartbeat_ms} if args.heartbeat_ms else {}
        self.forwards, self.forward_ports = {}, set()
        self.pin = not getattr(args, "no_pin_cores", False)

    def start(self):
        os.umask(0o077)
        self.stage.mkdir(parents=True)
        self.chain = network.generate_network(
            self.stage, self.tools, self.chain_id, [m["overlay"] for m in self.validators],
            P2P_BASE, RPC_BASE)
        say(f"chain {self.chain_id}; build {self.digest[:12]}; installing on {len(self.validators)} validators")
        each(sorted(self.hosts), self.install_host)
        each(self.validators, self.install_validator)
        proposer = self.chain["fastpay_proposer"]
        others = [m for m in self.validators if m["name"] != proposer]
        leader = next(m for m in self.validators if m["name"] == proposer)
        each(others, self.start_validator)
        self.ssh.put(leader["address"], self.chain["fastpay_batch"], f"{REMOTE}/net/fastpay-batch.json")
        round_command = network.governance_round_command(
            self.layout, proposer, f"{REMOTE}/net/fastpay-batch.json", f"{REMOTE}/net/fastpay-round", 1)
        env = shlex.join(f"{key}={value}" for key, value in
                         {**network.VALIDATOR_ENV, **network.ROUND_ENV}.items())
        self.ssh.run(leader["address"], f"env {env} {shlex.join(round_command)} >/dev/null\n")
        self.start_validator(leader)
        each(self.validators, self.start_rpc)
        self.start_proxy()
        self.fund()

    def slice_of(self, node):
        return slice_name(node["name"]) if node.get("cores") else None

    def install_host(self, host):
        """Once per machine: stop what ran before, lay down the build and the chain's public
        files, and, in the packed layout, the slice that holds each validator to its cores."""
        address, layout = self.hosts[host], self.layout
        folder = f"{REMOTE}/builds/{self.digest}"
        self.ssh.run(address, STOP_UNITS + f"rm -rf {REMOTE}/net\n"
                     f"mkdir -p -m 700 {REMOTE}/net/private/keys {REMOTE}/net/logs {q(folder)}\n")
        if self.ssh.run(address, f"test -x {q(self.remote_node)}\n", check=False).returncode != 0:
            self.ssh.put(address, self.tools.node, self.remote_node)
            self.ssh.run(address, f"chmod 700 {q(self.remote_node)}\n")
        for local, remote_path in ((self.stage / "genesis.json", layout.genesis),
                                   (self.stage / "topology.json", layout.topology),
                                   (self.stage / "faucet-public.json", layout.faucet_public)):
            self.ssh.put(address, local, remote_path)
        packed = [node for node in self.validators if node["host"] == host and node.get("cores")]
        if packed:
            script = "".join(f"printf '%s' {q(slice_file(node, self.pin))} > "
                             f"{q('/etc/systemd/system/' + slice_name(node['name']))}\n" for node in packed)
            self.ssh.run(address, script + "systemctl daemon-reload\n")

    def install_validator(self, m):
        name, address, layout = m["name"], m["address"], self.layout
        self.ssh.run(address, f"mkdir -p -m 700 {q(f'{REMOTE}/net/logs/{name}')} "
                     f"{q(str(layout.signer_dir(name)))}\n")
        private = self.stage / "private" / "keys"
        for local, remote_path in ((private / f"{name}-active.json", layout.keys(name, "active")),
                                   (private / f"{name}-link.json", layout.keys(name, "link"))):
            self.ssh.put(address, local, remote_path)
        first_use = shlex.join(network.signer_command(layout, name, self.chain, 0, True))
        init = shlex.join([self.remote_node, "init", "--genesis-file", str(layout.genesis), "--node-id", name,
                           "--data-dir", str(layout.data(name)), "--faucet-account-file",
                           str(layout.faucet_public)])
        guard = layout.signer_dir(name) / "guard" / "state.json"
        self.ssh.run(address, f"{init} >/dev/null\n"
                     # First use of the fresh signer store, once, outside the routine unit.
                     f"{first_use} > {q(f'{REMOTE}/net/logs/{name}-signer-first-use.log')} 2>&1 &\nfirst=$!\n"
                     + wait_file(guard, 60).replace(
                         f"test -e {q(str(guard))}\n",
                         f"test -e {q(str(guard))} || {{ tail -n 8 "
                         f"{q(f'{REMOTE}/net/logs/{name}-signer-first-use.log')} >&2; exit 1; }}\n", 1)
                     + f"kill $first\nwait $first 2>/dev/null || true\nrm -f {q(str(layout.socket(name)))}\n"
                     + unit(f"{name}-signer", network.signer_command(layout, name, self.chain, 0),
                            slice_unit=self.slice_of(m)) + "\n"
                     + wait_unit(f"{name}-signer", layout.socket(name), 60))

    def start_validator(self, m):
        name = m["name"]
        self.ssh.run(m["address"], unit(
            name, network.validator_command(self.layout, name, m["overlay"], self.timers),
            network.validator_env(self.layout, name, self.extra_validator_env),
            slice_unit=self.slice_of(m)) + "\n"
            + wait_unit(name, self.layout.ready(name, "transport-validator")))

    def start_rpc(self, m):
        name = m["name"]
        port = RPC_BASE + self.names.index(name)
        self.ssh.run(m["address"], unit(
            f"{name}-rpc", network.rpc_command(self.layout, name, m["overlay"], port),
            network.rpc_env(self.extra_validator_env), slice_unit=self.slice_of(m)) + "\n"
            + wait_unit(f"{name}-rpc", self.layout.ready(name, "rpc")))

    def start_proxy(self):
        fleet = {m["name"]: (m["overlay"], RPC_BASE + index) for index, m in enumerate(self.validators)}
        env = {**network.proxy_env(PROXY_PORT, fleet, f"{REMOTE}/proxy/fastpay-outbox.json", self.extra_proxy_env),
               "WALLET_PROXY_API_TOKEN": self.token, "HOME": f"{REMOTE}/proxy",
               # The rig's probe: sizes and times of the proxy's requests to the validators.
               "NODE_OPTIONS": f"--require={PROBE}", "PERF_RIG_PROBE_ROLE": "proxy",
               "PERF_RIG_PROBE_OUT": f"{REMOTE}/proxy/logs/probe.jsonl"}
        address = self.proxy["address"]
        self.ssh.run(address, STOP_UNITS + f"rm -rf {REMOTE}/proxy\nmkdir -p -m 700 {REMOTE}/proxy/logs\n"
                     + unit("proxy", ["/usr/bin/node", "server.js"], env,
                            cwd=f"{REMOTE}/src/wallet-proxy", log_dir=f"{REMOTE}/proxy/logs") + "\n"
                     + wait_unit("proxy", seconds=10, log_dir=f"{REMOTE}/proxy/logs"))
        tunnel = ["/usr/bin/ssh", "-F", "/dev/null", "-N", "-i", "/root/.ssh/perf-rig-tunnel",
                  "-o", "IdentitiesOnly=yes", "-o", "StrictHostKeyChecking=accept-new",
                  "-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=30",
                  "-L", f"127.0.0.1:{TUNNEL_PORT}:127.0.0.1:{PROXY_PORT}", f"root@{ip_literal(address)}"]
        for client in self.clients.values():
            # The tunnel is a connection from the client to the proxy host: check both ends now.
            self.ssh.guard(address)
            self.ssh.run(client["address"], STOP_UNITS + f"rm -rf {REMOTE}/wallets {REMOTE}/client-logs\n"
                         f"mkdir -p -m 700 {REMOTE}/wallets {REMOTE}/client-logs\n"
                         + unit("tunnel", tunnel, log_dir=f"{REMOTE}/client-logs") + "\n"
                         + wait_unit("tunnel", seconds=10, log_dir=f"{REMOTE}/client-logs"))

    def rpc(self, index=0):
        """A local port forwarded to one validator's RPC port; the first one by default."""
        if index not in self.forwards:
            port = network.spread_ports(4, lambda candidate: network.loopback_port_free(candidate)
                                        and candidate not in self.forward_ports)["proxy"]
            self.forward_ports.add(port)
            target = self.validators[index]
            process = self.ssh.forward(target["address"], port, target["overlay"], RPC_BASE + index)
            network.wait_for(lambda: not network.loopback_port_free(port), 60, "the RPC forward")
            self.forwards[index] = (process, ("127.0.0.1", port))
        return self.forwards[index][1]

    def fund(self):
        folder = self.stage / "private" / "wallets"

        def active():
            try:
                return network.rpc_call(*self.rpc(), "fastpay_recovery_committee").get("active")
            except RigError:
                return None
        network.wait_for(active, 900, "an active FastPay committee", poll=2)
        # Every funding payment goes to the validator that proposes the next block, as the
        # proxy sends a client's: it is then in a block at once, with no wait for the copies
        # between validators, which a small or distant validator can take minutes over.
        proposer = lambda height: self.rpc(self.names.index(  # noqa: E731
            network.next_proposer(self.tools.node, self.stage / "draft", height)))
        faucet = wallets.Faucet(self.tools, self.chain, self.chain["faucet_root"], self.rpc(),
                                folder / "faucet-work", proposer=proposer)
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

    def collect(self, result):
        """Every validator's logs, into the result folder in the local layout."""
        raw, flat = result / "validator-logs-raw", result / "validator-logs-flat"
        for folder in (raw, flat):
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir(parents=True)
        # Each machine's log folder already has the local layout for its one validator.
        data = result / "validator-data-raw"
        shutil.rmtree(data, ignore_errors=True)

        def fetch_logs(host):
            self.ssh.get(self.hosts[host], f"{REMOTE}/net/logs", raw / host)

        def fetch_events(m):
            # The validator loop's own event file lives beside its store.
            self.ssh.get(m["address"], f"{REMOTE}/net/data/{m['name']}/validator-loop/events.jsonl",
                         data / m["name"] / "validator-loop" / "events.jsonl")
        each(sorted(self.hosts), fetch_logs)
        each(self.validators, fetch_events)
        for host in self.hosts:
            shutil.copytree(raw / host, flat, dirs_exist_ok=True)
        shutil.rmtree(raw)
        collected = timeline.collect_logs(flat, self.names, result / "validator-logs", data=data)
        shutil.rmtree(flat)
        shutil.rmtree(data)
        return collected

    def collect_proxy(self, result):
        """The proxy's own logs and the probe's lines, into `proxy-logs`. Addresses and the
        proxy's token are taken out of the log text before it is kept."""
        raw, kept = result / "proxy-logs-raw", result / "proxy-logs"
        for folder in (raw, kept):
            shutil.rmtree(folder, ignore_errors=True)
        self.ssh.get(self.proxy["address"], f"{REMOTE}/proxy/logs", raw)
        kept.mkdir()
        try:
            for path in sorted(raw.iterdir()):
                if path.is_file():
                    (kept / path.name).write_text(
                        fastpay.scrub(path.read_text(errors="replace"), [self.token]))
        finally:
            shutil.rmtree(raw, ignore_errors=True)
        return kept

    def stop(self):
        """End of this build: close the forward and delete every staged key."""
        for process, _ in self.forwards.values():
            process.terminate()
            try:
                process.wait(timeout=20)
            except subprocess.TimeoutExpired:
                process.kill()
        self.forwards = {}
        if self.stage.exists():
            try:
                shutil.rmtree(self.stage)
            except OSError:
                pass
        if self.stage.exists():
            raise RigError(f"staged keys could not be deleted: {self.stage}. Delete that folder by hand")


class RemoteRunner:
    """Runs the payment benchmark on a client machine and brings its files back."""

    def __init__(self, deployment, client):
        self.deployment, self.client = deployment, client
        self.proxy_url = f"ws://127.0.0.1:{TUNNEL_PORT}"

    def path(self, out):
        out = Path(out)
        return f"{REMOTE}/results/{self.deployment.chain_id}/{self.client['name']}/{out.parent.name}-{out.name}"

    def fastpay_rows(self, out):
        """FastPay rows recorded so far on the client. No file yet is zero rows. A failed
        connection or an answer that is not a count is an error."""
        steps = "|".join(series.NUDGE_STEPS)
        pattern = f'"step":"({steps})"'
        samples = q(self.path(out) + "/samples.jsonl")
        result = self.deployment.ssh.run(
            self.client["address"],
            f"if test -e {samples}; then grep -cE {q(pattern)} {samples} || test $? -eq 1; "
            "else echo absent; fi\n", timeout=60)  # a failed command raises here
        answer = result.stdout.strip()
        if answer == "absent":
            return 0
        if not answer.isdigit():
            raise RigError("the client did not answer with a sample count")
        return int(answer)

    def execute(self, arguments, out, fetch=True):
        remote_out = self.path(out)
        command = shlex.join(["node", series.RUNNER, *arguments])
        if fetch and "--trace" in arguments:
            # The probe counts what this run writes to the proxy, beside its trace.
            trace = Path(arguments[arguments.index("--trace") + 1])
            upload = trace.with_name(trace.name.replace("trace", "upload", 1))
            command = shlex.join([f"NODE_OPTIONS=--require={PROBE}", "PERF_RIG_PROBE_ROLE=client",
                                  f"PERF_RIG_PROBE_PORT={TUNNEL_PORT}", f"PERF_RIG_PROBE_OUT={upload}"]) \
                + " " + command
        # The script travels on standard input, so the token is on no command line.
        result = self.deployment.ssh.run(
            self.client["address"],
            f"mkdir -p {q(str(Path(remote_out).parent))}\ncd {REMOTE}/src\n"
            f"WALLET_PROXY_API_TOKEN={q(self.deployment.token)} {command}\n", timeout=4 * 3600, check=False)
        if fetch:
            Path(out).parent.mkdir(parents=True, exist_ok=True)
            shutil.rmtree(out, ignore_errors=True)  # a resumed run is fetched whole again
            self.deployment.ssh.get(self.client["address"], remote_out, out)
            with open(Path(out).parent / f"{Path(out).name}.console.log", "a") as console:
                console.write(result.stdout + result.stderr)
        return result.returncode


def check_schedule(builds, args, run, now=None):
    """Refuse a schedule that cannot finish before the watchdog deletes the machines."""
    heartbeat_ms = args.heartbeat_ms or network.TIMERS["heartbeat-ms"]
    each_build = series.estimate_seconds(args.count, args.gap_ms, heartbeat_ms,
                                         nudge_delay_ms=args.nudge_delay_ms,
                                         names=series.chosen(getattr(args, "series", None)),
                                         fastpay_only=getattr(args, "fastpay_only", False))
    need = each_build * len(builds)
    left = run["watchdog_deadline_unix"] - (time.time() if now is None else now) - CLEANUP_MARGIN_SECONDS
    say(f"estimate: {len(builds)} builds x {each_build / 60:.0f} minutes = {need / 60:.0f} minutes; "
        f"{max(0, left) / 60:.0f} minutes are left before the watchdog, after a 15-minute margin")
    if need > left:
        raise RigError("that schedule does not fit before the watchdog deletes the machines. Use fewer "
                       "builds, a smaller --count or a shorter --heartbeat-ms, or start a new run")
    return need


def run_builds(args, home, run, client):
    """`cloud run --builds A,B,A`: each build in turn on the same machines, the series for each."""
    series.check_count(args.count)
    builds = [build for build in args.builds.split(",") if build]
    if not builds:
        raise RigError("--builds names no folder")
    check_schedule(builds, args, run)
    # A run rented before the overlay existed gets it now; otherwise this does nothing.
    ssh = Ssh(home.run_dir(run["run_id"]), vultr.Guard(client, run))
    ensure_overlay(home, run, ssh)
    names = series.chosen(getattr(args, "series", None))
    fastpay_only = getattr(args, "fastpay_only", False)
    tcp = ensure_tcp(ssh, run, getattr(args, "stock_tcp", False))
    windows = ensure_windows(ssh, run, getattr(args, "initial_window", None))
    say(f"TCP settings: {tcp['mode']}; initial windows {windows['segments']} segments")
    proxy_trips = proxy_round_trips(ssh, run)
    root = Path(args.out or home.path / "results" / run["run_id"]).resolve()
    root.mkdir(parents=True, exist_ok=True)
    (root / "round-trips.json").write_text(json.dumps(run.get("round_trips_ms", {}), indent=2) + "\n")
    failed = False
    for index, build in enumerate(builds):
        deployment = Deployment(args, home, run, build, index, client)
        label = f"{deployment.execution}-{Path(build).resolve().name}"
        result = root / label
        result.mkdir()
        heartbeat_ms = {**network.TIMERS, **deployment.timers}["heartbeat-ms"]
        facts = {
            "schema": "perf-rig-result-v1", "kind": "cloud", "build": str(build), "phase": label,
            "position_in_run": index + 1, "builds_in_run": builds, "chain_id": deployment.chain_id,
            "validators": len(deployment.validators), "plan": run["plan"],
            "regions": {m["name"]: m["region"] for m in run["machines"]},
            "node_binary_sha256": deployment.digest, "rig_commit": build_commit(),
            "settings": {"timers_ms": {**network.TIMERS, **deployment.timers},
                         "validator_env": {**network.VALIDATOR_ENV, **deployment.extra_validator_env},
                         "rpc_env": network.rpc_env(deployment.extra_validator_env),
                         "proxy_env": {**network.PROXY_ENV, **deployment.extra_proxy_env}},
            "client_route": "each client reaches the proxy through an SSH forwarded port",
            "overlay": run.get("overlay"),
            "layout": run.get("layout", "one machine for each validator"),
            "layout_note": run.get("layout_note"),
            "hosts": {m["name"]: {"plan": m["plan"], "region": m["region"],
                                  "validators": [n["name"] for n in deployment.validators
                                                 if n["host"] == m["name"]]}
                      for m in run["machines"] if m["role"] in ("host", "validator")},
            "validator_limits": {n["name"]: {"host": n["host"],
                                             "cores": n["cores"] if deployment.pin else None,
                                             "memory_max": n["memory_max"]}
                                 for n in deployment.validators},
            "core_pinning": ("each packed validator is held to its own two cores" if run.get("placement")
                             and deployment.pin else
                             "OFF for this build: the validators of a host share all its cores"
                             if run.get("placement") else "not applicable: one machine for each validator"),
            "round_trips_ms": {**run.get("round_trips_ms", {}), "proxy_overlay": proxy_trips},
            "proxy_region": by_role(run, "proxy")[0]["region"],
            "tcp": tcp, "initial_windows": windows,
            "series": {"count": args.count, "gap_ms": args.gap_ms, "cert": args.cert,
                       "nudge_delay_ms": args.nudge_delay_ms, "run": names,
                       "fastpay_only": fastpay_only},
            "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "outcome": {},
            "attempts": {},  # runs of the benchmark per series; above 1 it failed and was resumed
            "block_nudge": {"used": True, "attempted": 0, "succeeded": 0, "pairs_given_up": 0,
                            "note": series.NUDGE_NOTE},
        }

        def save():
            (result / "meta.json").write_text(json.dumps(facts, indent=2) + "\n")

        def check_short(name, expected):
            """A series that confirmed fewer than asked for has failed, whatever its exit code."""
            short = series.shortfalls(result / name, expected)
            if short:
                facts["outcome"][name] = 1
                facts.setdefault("short", {})[name] = short
                say(f"SHORT SERIES {name}: {'; '.join(short)}")
        save()
        try:
            deployment.start()
            facts["genesis_hash"] = deployment.chain["genesis_hash"]
            for name in ("genesis.json", "topology.json"):  # public files only
                shutil.copyfile(deployment.stage / name, result / name)
            meta = {"release": label, "commit": facts["rig_commit"][:9], "machines": "separate",
                    "network": deployment.chain_id, "validators": len(deployment.validators)}
            near = RemoteRunner(deployment, deployment.clients["client-near"])
            far = RemoteRunner(deployment, deployment.clients["client-far"])
            for name, runner, pair, nudge in (("payments-near", near, 0, 7),
                                              ("payments-far", far, 1, 7 + NUDGE_PAIRS)):
                if name not in names:
                    continue
                say(f"{label}: {name}, " + ("" if fastpay_only else f"{args.count} normal and ")
                    + f"{args.count} FastPay payments")
                facts["outcome"][name], facts["attempts"][name], nudges = series.run_payments(
                    runner, deployment.remote_pair(pair),
                    [deployment.remote_pair(nudge + spare) for spare in range(NUDGE_PAIRS)], meta,
                    result / name, args.count, args.gap_ms, args.cert, poll=3.0,
                    nudge_delay=args.nudge_delay_ms / 1000, fastpay_only=fastpay_only)
                for kind in ("attempted", "succeeded", "pairs_given_up"):
                    facts["block_nudge"][kind] += nudges[kind]
                facts["block_nudge"].setdefault("without_nudges", {})[name] = nudges["without_nudges"]
                check_short(name, series.payments_expected(args.count, fastpay_only))
                save()
            if "five-at-once" not in names:
                pass
            elif network.no_tx_share(deployment.extra_validator_env):
                facts.setdefault("skipped", {})["five-at-once"] = network.LANES_SKIPPED
                say(f"{label}: five-at-once {network.LANES_SKIPPED}")
            else:
                say(f"{label}: five-at-once from the near client")
                facts["outcome"]["five-at-once"], facts["attempts"]["five-at-once"] = series.run_lanes(
                    near, [deployment.remote_pair(lane) for lane in range(2, 7)], meta,
                    result / "five-at-once", args.count, args.gap_ms)
                check_short("five-at-once", {"normal-payment": args.count})
            save()
            if "empty-rounds" in names:
                say(f"{label}: {args.count} empty rounds, one each {heartbeat_ms} ms")
                facts["outcome"]["empty-rounds"] = series.run_empty_rounds(
                    deployment.height, lambda: deployment.collect(result), meta, result / "empty-rounds",
                    args.count, heartbeat_ms)
            collected = deployment.collect(result)
            deployment.collect_proxy(result)
            facts["sizes"] = fastpay.write(
                result, [name for name in ("payments-near", "payments-far") if name in names],
                {node["name"]: node["region"] for node in deployment.validators})
            for name in ("payments-near", "payments-far", "five-at-once"):
                if not (result / name).is_dir():
                    continue
                facts.setdefault("timeline_rows", {})[name] = series.write_timeline(
                    collected, result / name, deployment.names, label)
        except BaseException:
            facts["outcome"]["build"] = 1
            raise
        finally:
            deployment.stop()
            facts["finished"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
            save()
        for line in series.summary_lines(result):
            print(label, line)
        failed = failed or any(code != 0 for code in facts["outcome"].values())
    say(f"results in {root}. The machines are still rented: finish with rig cloud down")
    return 1 if failed else 0


def build_commit():
    try:
        return subprocess.run(["git", "-C", str(REPO), "rev-parse", "HEAD"], capture_output=True,
                              text=True, check=True, env=safe_env()).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"
