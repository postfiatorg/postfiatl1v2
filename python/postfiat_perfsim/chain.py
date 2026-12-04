"""A new test chain of N validators for one run: make it, start it, read it, stop it.

Each validator is two services, as on the staged units: `transport-validator-node`
(the transport and the block loop) and `rpc-serve` on the same data folder. The
chain is new for every run and lives only in the run's folders; nothing here can
reach another chain.
"""

from __future__ import annotations

import hashlib
import json
import shlex
import socket
import subprocess
import tarfile
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Sequence

from .hosts import Host, HostError, SshHost

# Each entry: the node's own default, read at the commit the spec names.
NODE_DEFAULTS = {
    "heartbeat_ms": 300_000,
    "view_timeout_ms": 30_000,
    "max_view_timeout_ms": 300_000,
    "transport_timeout_ms": 30_000,
    "rpc_submit_per_peer": 16,
    "rpc_submit_total": 64,
}

# `rpc-serve` stops after this many requests and sizes a table by it at start.
RPC_MAX_REQUESTS = 1_000_000

SAMPLER_SH = r"""#!/bin/sh
# One line of JSON per interval: memory, threads, CPU and open files of the two
# services of a validator, and the size of its data folder.
# usage: sampler.sh OUT INTERVAL_SECONDS DATA_DIR NODE_PIDFILE RPC_PIDFILE
out=$1; interval=$2; data=$3; node_pidfile=$4; rpc_pidfile=$5
tck=$(getconf CLK_TCK 2>/dev/null || echo 100)
service() {
  pid=$(cat "$1" 2>/dev/null)
  if [ -n "$pid" ] && [ -r "/proc/$pid/stat" ]; then
    # Memory and threads over the whole session of the service (it starts its
    # own session), CPU of the main process with its finished children.
    rss=$(ps -o rss= -s "$pid" 2>/dev/null | awk '{s+=$1} END{print s+0}')
    threads=$(ps -o nlwp= -s "$pid" 2>/dev/null | awk '{s+=$1} END{print s+0}')
    hwm=$(awk '/^VmHWM:/{print $2}' "/proc/$pid/status" 2>/dev/null)
    ticks=$(awk '{print $14+$15+$16+$17}' "/proc/$pid/stat" 2>/dev/null)
    fds=$(ls "/proc/$pid/fd" 2>/dev/null | wc -l)
    printf '{"up":true,"rss_kb":%s,"hwm_kb":%s,"threads":%s,"cpu_ticks":%s,"fds":%s}' \
      "${rss:-0}" "${hwm:-0}" "${threads:-0}" "${ticks:-0}" "${fds:-0}"
  else
    printf '{"up":false}'
  fi
}
while :; do
  now=$(date +%s%3N)
  size=$(du -sk "$data" 2>/dev/null | cut -f1)
  printf '{"unix_ms":%s,"clk_tck":%s,"data_kb":%s,"node":%s,"rpc":%s}\n' \
    "$now" "$tck" "${size:-0}" "$(service "$node_pidfile")" "$(service "$rpc_pidfile")" >> "$out"
  sleep "$interval"
done
"""


class ChainError(RuntimeError):
    pass


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def free_base_port(count: int, *, start: int = 31000, stop: int = 60000) -> int:
    """A base port with `count` free p2p ports (base + 2i) and RPC ports (base + 1000 + i)."""

    step = max(2000, 2 * count + 1100)
    for base in range(start, stop - step, step):
        sockets = []
        try:
            for index in range(count):
                for port in (base + 2 * index, base + 1000 + index):
                    sock = socket.socket()
                    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                    sock.bind(("127.0.0.1", port))
                    sockets.append(sock)
            return base
        except OSError:
            continue
        finally:
            for sock in sockets:
                sock.close()
    raise ChainError("no free port range on this machine")


@dataclass
class NodeSettings:
    heartbeat_ms: int = NODE_DEFAULTS["heartbeat_ms"]
    view_timeout_ms: int = NODE_DEFAULTS["view_timeout_ms"]
    max_view_timeout_ms: int = NODE_DEFAULTS["max_view_timeout_ms"]
    transport_timeout_ms: int = NODE_DEFAULTS["transport_timeout_ms"]
    rpc_submit_per_peer: int = 1_000_000
    rpc_submit_total: int = 1_000_000
    sample_interval_s: float = 5.0
    native_supply_atoms: int | None = None
    # `transactional`: the redb store live validators use, active from block 2.
    # `json`: the legacy JSON files; their per-block cost grows with the chain.
    storage: str = "transactional"

    @classmethod
    def from_template(cls, node: dict[str, Any]) -> "NodeSettings":
        known = {name for name in cls.__dataclass_fields__}
        unknown = set(node) - known
        if unknown:
            raise ChainError(f"unknown node settings in the template: {sorted(unknown)}")
        settings = cls(**node)
        if settings.storage not in ("transactional", "json"):
            raise ChainError("node.storage must be `transactional` or `json`")
        return settings

    def changed_from_defaults(self) -> list[dict[str, Any]]:
        """Every setting that differs from the node's default, with its reason
        (network-benchmark-v1, Section 9.1, `manifest.json`)."""

        reasons = {
            "rpc_submit_per_peer": "R4 of network-benchmark-v1: at the default the load is refused at the RPC, not measured",
            "rpc_submit_total": "R4 of network-benchmark-v1: at the default the load is refused at the RPC, not measured",
            "heartbeat_ms": "set by the template",
            "view_timeout_ms": "set by the template",
            "max_view_timeout_ms": "set by the template",
            "transport_timeout_ms": "set by the template",
        }
        changed = [
            {"setting": name, "value": getattr(self, name), "default": default,
             "reason": reasons[name]}
            for name, default in NODE_DEFAULTS.items() if getattr(self, name) != default
        ]
        changed.append({
            "setting": "signer", "value": "--unsafe-devnet-file-signer with one shared key file",
            "default": "a separate signer service per validator (--finality-signer-socket)",
            "reason": "version 1 of the simulator starts no signer service; the signing work is done in the validator process"})
        if self.storage == "json":
            changed.append({
                "setting": "storage", "value": "--unsafe-devnet-json-storage for the whole run",
                "default": "the transactional (redb) store",
                "reason": "set by the template; the per-block cost of the JSON files grows with the chain, so no long-run verdict is read from such a run"})
        else:
            changed.append({
                "setting": "storage activation", "value": "block 1 on the JSON files, the transactional (redb) store from block 2",
                "default": "a live validator's store is transactional throughout",
                "reason": "a new chain made by `init-consensus-v2` starts on the JSON files; the run rebuilds each validator's store after block 1"})
        changed.append({
            "setting": "rpc max-requests", "value": RPC_MAX_REQUESTS,
            "default": "100 (100000 in the example unit)",
            "reason": "the RPC service must outlive the run; it stops after this many requests"})
        if self.native_supply_atoms is not None:
            changed.append({"setting": "native_supply_atoms", "value": self.native_supply_atoms,
                            "default": "the node's default supply", "reason": "set by the template"})
        return changed


@dataclass
class Chain:
    hosts: Sequence[Host]
    node_bin: Path
    run_dir: Path
    chain_id: str
    settings: NodeSettings
    p2p_base_port: int
    rpc_base_port: int
    genesis_hash: str | None = None
    binary_revision: str | None = None
    build_profile: str | None = None
    tunnels: list[subprocess.Popen] = field(default_factory=list)
    _endpoints: list[str] = field(default_factory=list)
    _started: bool = False

    # -- paths ------------------------------------------------------------

    @property
    def count(self) -> int:
        return len(self.hosts)

    @property
    def genesis_dir(self) -> Path:
        return self.run_dir / "genesis"

    @property
    def faucet_key_file(self) -> Path:
        return self.genesis_dir / "faucet_key.json"

    def remote_bin(self, host: Host) -> str:
        return str(self.node_bin) if host.kind == "local" else f"{host.work_dir}/bin/postfiat-node"

    def data_dir(self, host: Host) -> str:
        return f"{host.work_dir}/data"

    def p2p_port(self, index: int) -> int:
        return self.p2p_base_port + 2 * index

    def rpc_port(self, index: int) -> int:
        return self.rpc_base_port + index

    # -- commands (pure: unit-tested) -------------------------------------

    def node_argv(self, index: int) -> list[str]:
        host = self.hosts[index]
        data = self.data_dir(host)
        return [
            self.remote_bin(host), "transport-validator-node", "--unsafe-devnet-file-signer",
            "--unsafe-devnet-json-storage", "--data-dir", data, "--topology",
            f"{host.work_dir}/topology.json", "--key-file", f"{data}/validator_keys.json",
            "--vote-dir", f"{data}/transport_votes", "--bind-host", host.bind_address,
            "--timeout-ms", str(self.settings.transport_timeout_ms), "--event-log",
            f"{host.work_dir}/transport-events.jsonl", "--heartbeat-ms",
            str(self.settings.heartbeat_ms), "--view-timeout-ms",
            str(self.settings.view_timeout_ms), "--max-view-timeout-ms",
            str(self.settings.max_view_timeout_ms),
        ]

    def rpc_argv(self, index: int) -> list[str]:
        host = self.hosts[index]
        data = self.data_dir(host)
        return [
            self.remote_bin(host), "rpc-serve", "--unsafe-devnet-json-storage", "--data-dir", data,
            "--spool-dir", f"{host.work_dir}/rpc-spool", "--ready-file",
            f"{host.work_dir}/rpc.ready.json", "--bind-host", "127.0.0.1", "--port",
            str(self.rpc_port(index)), "--max-requests", str(RPC_MAX_REQUESTS), "--allow-mempool-submit",
            "--allow-mempool-submit-finality", "--finality-topology",
            f"{host.work_dir}/topology.json", "--finality-key-file",
            f"{data}/validator_keys.json", "--max-mempool-submit-per-peer",
            str(self.settings.rpc_submit_per_peer), "--max-mempool-submit-total",
            str(self.settings.rpc_submit_total), "--keep-alive", "--event-log",
            f"{host.work_dir}/rpc-events.jsonl",
        ]

    def node_env(self, index: int) -> dict[str, str]:
        host = self.hosts[index]
        return {
            # A validator binds only with its shielded verifiers warm.
            "POSTFIAT_PREWARM_SHIELDED_VERIFIER": "1",
            "POSTFIAT_VALIDATOR_LOOP_QUIET": "1",
            "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE": f"{host.work_dir}/node.ready.json",
        }

    def sampler_argv(self, index: int) -> list[str]:
        host = self.hosts[index]
        return ["sh", f"{host.work_dir}/sampler.sh", f"{host.work_dir}/samples.jsonl",
                str(self.settings.sample_interval_s), self.data_dir(host),
                f"{host.work_dir}/node.pid", f"{host.work_dir}/rpc.pid"]

    def prepare_script(self, index: int, binary_sha256: str) -> str:
        """Unpack the genesis snapshot, check the binary, import the snapshot."""

        host = self.hosts[index]
        work = shlex.quote(host.work_dir)
        binary = shlex.quote(self.remote_bin(host))
        data = shlex.quote(self.data_dir(host))
        lines = [f"set -e; cd {work}"]
        if host.kind != "local":
            lines.append(f"chmod 0755 {binary}")
        lines += [
            f"echo {shlex.quote(binary_sha256 + '  ' + self.remote_bin(host))} | sha256sum -c - >/dev/null",
            "rm -rf snapshot && tar -xzf snapshot.tar.gz",
            f"{binary} snapshot-import --data-dir {data} --snapshot-dir {work}/snapshot "
            f"--node-id validator-{index} >/dev/null",
            # The snapshot leaves keys out; this throwaway chain shares one key file.
            f"install -m 0600 validator_keys.json {data}/validator_keys.json",
        ]
        return "; ".join(lines)

    # -- life cycle -------------------------------------------------------

    def _local(self, *args: str, timeout: float = 900.0) -> str:
        result = subprocess.run([str(self.node_bin), *args], capture_output=True, text=True,
                                timeout=timeout)
        if result.returncode != 0:
            raise ChainError(f"{args[0]} failed ({result.returncode}): {result.stderr.strip()[-1500:]}")
        return result.stdout

    def create_genesis(self) -> None:
        """Make the genesis, the snapshot every validator imports, and the topology."""

        self.genesis_dir.mkdir(parents=True, exist_ok=False)
        seed = self.genesis_dir / "validator-0"
        supply = ([] if self.settings.native_supply_atoms is None
                  else ["--native-supply-atoms", str(self.settings.native_supply_atoms)])
        storage = (["--storage-activation-height", "2"]
                   if self.settings.storage == "transactional" else [])
        report = json.loads(self._local(
            "init-consensus-v2", "--data-dir", str(seed), "--chain-id", self.chain_id,
            "--node-id", "validator-0", "--validators", str(self.count), "--activation-height",
            "1", "--heartbeat-activation-height", "1", *storage, *supply, "--faucet-key-output",
            str(self.faucet_key_file)))
        self.genesis_hash = report.get("genesis_hash")
        self.binary_revision = report.get("build_git_revision")
        self.build_profile = report.get("build_profile")
        self._local("snapshot-export", "--data-dir", str(seed), "--snapshot-dir",
                    str(self.genesis_dir / "snapshot"))
        with tarfile.open(self.genesis_dir / "snapshot.tar.gz", "w:gz") as archive:
            archive.add(self.genesis_dir / "snapshot", arcname="snapshot")
        p2p_hosts = ",".join(host.facts.get("p2p_address", host.address) for host in self.hosts)
        self._local(
            "topology-consensus-v2", "--chain-id", self.chain_id, "--validators", str(self.count),
            *supply, "--base-port", str(self.p2p_base_port), "--rpc-base-port",
            str(self.rpc_base_port), "--hosts", p2p_hosts, "--output",
            str(self.genesis_dir / "topology.json"), "--activation-height", "1",
            "--heartbeat-activation-height", "1", *storage)
        (self.genesis_dir / "sampler.sh").write_text(SAMPLER_SH)

    def _deploy_one(self, index: int, binary_sha256: str) -> None:
        host = self.hosts[index]
        host.sh(f"mkdir -p {shlex.quote(host.work_dir)}/bin", timeout=60.0)
        if host.kind != "local":
            host.put(self.node_bin, self.remote_bin(host))
        for name in ("snapshot.tar.gz", "topology.json", "sampler.sh"):
            host.put(self.genesis_dir / name, f"{host.work_dir}/{name}")
        host.put(self.genesis_dir / "validator-0" / "validator_keys.json",
                 f"{host.work_dir}/validator_keys.json")
        host.sh(f"chmod 0600 {shlex.quote(host.work_dir)}/validator_keys.json", timeout=30.0)
        host.sh(self.prepare_script(index, binary_sha256), timeout=600.0)
        host.facts.update(host.read_facts())

    def deploy(self, binary_sha256: str, *, parallel: int = 8) -> None:
        with ThreadPoolExecutor(max_workers=parallel) as pool:
            list(pool.map(lambda index: self._deploy_one(index, binary_sha256), range(self.count)))

    def _start_services(self, ready_timeout_s: float) -> None:
        for host in self.hosts:
            work = shlex.quote(host.work_dir)
            host.sh(f"rm -f {work}/node.ready.json {work}/rpc.ready.json", timeout=30.0)
        for index, host in enumerate(self.hosts):
            host.spawn("node", self.node_argv(index), env=self.node_env(index))
        for index, host in enumerate(self.hosts):
            host.spawn("rpc", self.rpc_argv(index))
        deadline = time.monotonic() + ready_timeout_s
        for index, host in enumerate(self.hosts):
            work = shlex.quote(host.work_dir)
            while True:
                out = host.sh(f"ls {work}/node.ready.json {work}/rpc.ready.json 2>/dev/null | wc -l",
                              timeout=30.0, check=False)
                if out.strip() == "2":
                    break
                if not host.alive("node") or not host.alive("rpc"):
                    raise ChainError(f"{host.name}: a service stopped before it was ready; "
                                     f"see {host.work_dir}/node.log and rpc.log")
                if time.monotonic() > deadline:
                    raise ChainError(f"{host.name} was not ready after {ready_timeout_s:.0f} s")
                time.sleep(0.5)

    def _stop_services(self) -> None:
        with ThreadPoolExecutor(max_workers=8) as pool:
            def stop_one(host: Host) -> None:
                for name in ("rpc", "node"):
                    host.stop(name)
            list(pool.map(stop_one, self.hosts))
        deadline = time.monotonic() + 30.0
        for host in self.hosts:
            for name in ("node", "rpc"):
                while host.alive(name) and time.monotonic() < deadline:
                    time.sleep(0.3)
                if host.alive(name):
                    pid_file = shlex.quote(f"{host.work_dir}/{name}.pid")
                    host.sh(f"kill -KILL -- -$(cat {pid_file}) 2>/dev/null; true", check=False)

    def start(self, *, ready_timeout_s: float = 900.0) -> None:
        self._started = True
        self._start_services(ready_timeout_s)
        self._open_endpoints()

    def start_samplers(self) -> None:
        for index, host in enumerate(self.hosts):
            host.spawn("sampler", self.sampler_argv(index))

    def rebuild_script(self, index: int, tip_hash: str, state_root: str) -> str:
        host = self.hosts[index]
        data = shlex.quote(self.data_dir(host))
        return (f"{shlex.quote(self.remote_bin(host))} storage-rebuild-transactional "
                f"--offline-confirmed --data-dir {data} --output-dir "
                f"{data}/transactional-generation-v1 --expected-tip {shlex.quote(tip_hash)} "
                f"--expected-state-root {shlex.quote(state_root)} >/dev/null")

    def activate_transactional_store(self, make_block: Callable[[], Any],
                                     statuses: Callable[[], list[dict[str, Any]]],
                                     *, ready_timeout_s: float = 900.0) -> dict[str, Any]:
        """Move every validator to the transactional store, as a live validator runs.

        Block 1 is made on the JSON files. Then every service stops, each
        validator's store is rebuilt at the shared tip, the services start again
        and block 2 activates the store. `statuses()` returns each validator's
        RPC `status`; the store must report active on every one.
        """

        def settled(height: int) -> list[dict[str, Any]]:
            deadline = time.monotonic() + 120.0
            while True:
                states = statuses()
                tips = {(s.get("block_height"), s.get("block_tip_hash"), s.get("state_root"))
                        for s in states}
                if len(tips) == 1 and states[0].get("block_height") == height:
                    return states
                if time.monotonic() > deadline:
                    raise ChainError(f"the validators did not agree on block {height}: {sorted(map(str, tips))}")
                time.sleep(0.5)

        make_block()
        first = settled(1)[0]
        self._stop_services()
        with ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(lambda index: self.hosts[index].sh(
                self.rebuild_script(index, first["block_tip_hash"], first["state_root"]),
                timeout=600.0), range(self.count)))
        self._start_services(ready_timeout_s)
        make_block()
        states = settled(2)
        inactive = [index for index, state in enumerate(states)
                    if not (state.get("storage") or {}).get("transactional_active")]
        if inactive:
            raise ChainError(f"the transactional store is not active on validators {inactive}")
        return {"activated_at_height": 2, "backend": (states[0].get("storage") or {}).get("backend"),
                "expected_loop_starts": 2}

    def _open_endpoints(self) -> None:
        self._endpoints = []
        for index, host in enumerate(self.hosts):
            if isinstance(host, SshHost):
                local_port = free_base_port(1, start=20000 + 7 * index, stop=30000)
                self.tunnels.append(subprocess.Popen(
                    host.tunnel_argv(local_port, self.rpc_port(index)),
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
                self._endpoints.append(f"127.0.0.1:{local_port}")
            else:
                self._endpoints.append(f"127.0.0.1:{self.rpc_port(index)}")
        if self.tunnels:
            time.sleep(2.0)

    @property
    def endpoints(self) -> list[str]:
        return list(self._endpoints)

    def services_alive(self) -> dict[str, dict[str, bool]]:
        return {host.name: {"node": host.alive("node"), "rpc": host.alive("rpc")}
                for host in self.hosts}

    def stop(self) -> None:
        if not self._started:
            return
        for tunnel in self.tunnels:
            tunnel.terminate()
        self.tunnels.clear()
        for host in self.hosts:
            host.stop("sampler")
        self._stop_services()

    def collect(self, destination: Path) -> None:
        """Fetch what the summary reads from each validator: the loop's event
        log, the resource samples and the service logs. Blocks are read over
        RPC before the stop."""

        def fetch(index: int) -> None:
            host = self.hosts[index]
            folder = destination / host.name
            folder.mkdir(parents=True, exist_ok=True)
            data = self.data_dir(host)
            wanted = [(f"{data}/validator-loop/events.jsonl", "loop-events.jsonl"),
                      (f"{host.work_dir}/samples.jsonl", "samples.jsonl"),
                      (f"{host.work_dir}/node.log", "node.log"),
                      (f"{host.work_dir}/rpc.log", "rpc.log")]
            for remote, name in wanted:
                try:
                    host.get(remote, folder / name, check=False)
                except HostError:
                    pass

        with ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(fetch, range(self.count)))

    def remove_remote(self) -> None:
        """Delete the run's folder on each remote machine (never on this one)."""

        for host in self.hosts:
            if host.kind != "local":
                host.sh(f"rm -rf -- {shlex.quote(host.work_dir)}", timeout=120.0, check=False)
