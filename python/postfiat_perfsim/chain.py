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
import fcntl
import socket
import subprocess
import tarfile
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Sequence

from .hosts import Host, HostError, SshHost, parse_facts, preflight_problems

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
    # The session leader is the service itself, or `timeout`, which a run puts
    # in front of every service and which is no part of it. The service's own
    # process is the leader, or the one the wrapper started; without that
    # process the service is down, whatever the wrapper does meanwhile.
    main=$pid
    wrap=""
    if [ "$(cat "/proc/$pid/comm" 2>/dev/null)" = "timeout" ]; then
      wrap=$pid
      main=$(ps -o pid= --ppid "$pid" 2>/dev/null | head -n 1 | tr -d ' ')
      if [ -z "$main" ]; then printf '{"up":false}'; return; fi
    fi
    # Memory and threads of the service with its children (its session, without
    # the wrapper); the memory high-water mark, CPU with its finished children
    # and open files of its main process.
    rss=$(ps -o rss=,pid= -s "$pid" 2>/dev/null | awk -v w="$wrap" '$2 != w {s+=$1} END{print s+0}')
    threads=$(ps -o nlwp=,pid= -s "$pid" 2>/dev/null | awk -v w="$wrap" '$2 != w {s+=$1} END{print s+0}')
    hwm=$(awk '/^VmHWM:/{print $2}' "/proc/$main/status" 2>/dev/null)
    ticks=$(awk '{print $14+$15+$16+$17}' "/proc/$main/stat" 2>/dev/null)
    fds=$(ls "/proc/$main/fd" 2>/dev/null | wc -l)
    printf '{"up":true,"pid":%s,"rss_kb":%s,"hwm_kb":%s,"threads":%s,"cpu_ticks":%s,"fds":%s}' \
      "${main:-0}" "${rss:-0}" "${hwm:-0}" "${threads:-0}" "${ticks:-0}" "${fds:-0}"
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


PORT_LOCK_DIR = Path(tempfile.gettempdir()) / "postfiat-perfsim-ports"
# Below 32768, where Linux starts handing out outgoing ports.
PORT_RANGE = (12000, 31000)


class PortReservation:
    """A base port held for the life of a run.

    Probing that ports are free is not enough: validators bind many seconds
    later, and a second run started in between could pick the same range. The
    holder keeps an exclusive lock on a file named after the base port until
    `release()`; the lock dies with the process, so a killed run frees it.
    """

    def __init__(self, base: int, handle) -> None:
        self.base = base
        self._handle = handle

    def release(self) -> None:
        if self._handle is not None:
            try:
                fcntl.flock(self._handle, fcntl.LOCK_UN)
                self._handle.close()
            finally:
                self._handle = None


def ports_free(ports: Sequence[int]) -> bool:
    sockets = []
    try:
        for port in ports:
            sock = socket.socket()
            sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            sock.bind(("127.0.0.1", port))
            sockets.append(sock)
        return True
    except OSError:
        return False
    finally:
        for sock in sockets:
            sock.close()


def reserve_base_port(count: int, *, start: int = PORT_RANGE[0], stop: int = PORT_RANGE[1],
                      lock_dir: Path = PORT_LOCK_DIR) -> PortReservation:
    """Reserve a base port with `count` free p2p ports (base + 2i) and RPC ports
    (base + 1000 + i), and hold it against other runs on this machine."""

    lock_dir.mkdir(parents=True, exist_ok=True)
    step = max(2000, 2 * count + 1100)
    for base in range(start, stop - step + 1, step):
        handle = open(lock_dir / f"{base}.lock", "w")
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            handle.close()
            continue
        wanted = [port for index in range(count) for port in (base + 2 * index, base + 1000 + index)]
        if ports_free(wanted):
            return PortReservation(base, handle)
        fcntl.flock(handle, fcntl.LOCK_UN)
        handle.close()
    raise ChainError("no free port range on this machine")


def free_port(start: int = 31000, stop: int = 32700) -> int:
    """One free loopback port for an SSH forward."""

    for port in range(start, stop):
        if ports_free([port]):
            return port
    raise ChainError("no free port for an SSH forward")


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
    # Every service runs under `timeout` with this limit, so a run whose
    # simulator was killed outright still ends. None: the run sets it from the
    # template's steps.
    max_run_seconds: int | None = None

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
    service_limit_s: int | None = None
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

    def deploy_files(self, index: int) -> list[tuple[Path, str]]:
        """Every file copied to a validator, in order: (local, remote)."""

        host = self.hosts[index]
        files = []
        if host.kind != "local":
            files.append((self.node_bin, self.remote_bin(host)))
        for name in ("snapshot.tar.gz", "topology.json", "sampler.sh"):
            files.append((self.genesis_dir / name, f"{host.work_dir}/{name}"))
        files.append((self.genesis_dir / "validator-0" / "validator_keys.json",
                      f"{host.work_dir}/validator_keys.json"))
        return files

    def preflight(self, *, parallel: int = 8) -> list[str]:
        """MACHINES mode, before anything is copied: is every host a distinct,
        reachable, empty machine with the tools a run needs? Read-only."""

        def ask(index: int) -> dict[str, Any]:
            host = self.hosts[index]
            ports = [self.p2p_port(index), self.rpc_port(index)]
            return parse_facts(host.sh(host.preflight_script(ports), timeout=60.0, check=False))

        with ThreadPoolExecutor(max_workers=parallel) as pool:
            facts = list(pool.map(ask, range(self.count)))
        for host, fact in zip(self.hosts, facts):
            host.facts["preflight"] = fact
        return preflight_problems(self.hosts, facts)

    def _deploy_one(self, index: int, binary_sha256: str) -> None:
        host = self.hosts[index]
        # 0700: the folder holds the chain's key file.
        host.sh(f"mkdir -p {shlex.quote(host.work_dir)}/bin && chmod 0700 {shlex.quote(host.work_dir)}",
                timeout=60.0)
        key_file = self.genesis_dir / "validator-0" / "validator_keys.json"
        if key_file.exists():
            key_file.chmod(0o600)   # the copy keeps the mode, so it is never readable on the way
        for local, remote in self.deploy_files(index):
            host.put(local, remote)
        host.sh(self.prepare_script(index, binary_sha256), timeout=600.0)
        host.facts.update(host.read_facts())

    def deploy(self, binary_sha256: str, *, parallel: int = 8) -> None:
        with ThreadPoolExecutor(max_workers=parallel) as pool:
            list(pool.map(lambda index: self._deploy_one(index, binary_sha256), range(self.count)))

    def _wait_ready(self, ready_timeout_s: float) -> None:
        deadline = time.monotonic() + ready_timeout_s
        for host in self.hosts:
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

    def _start_services(self, ready_timeout_s: float) -> None:
        for host in self.hosts:
            work = shlex.quote(host.work_dir)
            host.sh(f"rm -f {work}/node.ready.json {work}/rpc.ready.json", timeout=30.0)
        self._started = True
        for index, host in enumerate(self.hosts):
            host.spawn("node", self.node_argv(index), env=self.node_env(index),
                       max_seconds=self.service_limit_s)
        for index, host in enumerate(self.hosts):
            host.spawn("rpc", self.rpc_argv(index), max_seconds=self.service_limit_s)
        self._wait_ready(ready_timeout_s)

    def _stop_one(self, host: Host, names: Sequence[str], problems: list[dict[str, Any]],
                  wait_s: float = 30.0) -> None:
        """Stop the named services of one host: TERM, wait, KILL. Every failure
        is recorded and none stops the work on this or another host."""

        for name in names:
            try:
                host.sh(host.stop_script(name, "TERM"), timeout=30.0)
            except HostError as error:
                problems.append({"host": host.name, "phase": f"stop {name}", "error": str(error)[:200]})
        deadline = time.monotonic() + wait_s
        for name in names:
            while time.monotonic() < deadline and host.alive(name):
                time.sleep(0.3)
            try:
                host.sh(host.stop_script(name, "KILL"), timeout=30.0)
            except HostError as error:
                problems.append({"host": host.name, "phase": f"kill {name}", "error": str(error)[:200]})

    def _stop_services(self, names: Sequence[str] = ("rpc", "node")) -> list[dict[str, Any]]:
        problems: list[dict[str, Any]] = []
        with ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(lambda host: self._stop_one(host, names, problems), self.hosts))
        return problems

    def start(self, *, ready_timeout_s: float = 900.0) -> None:
        self._start_services(ready_timeout_s)
        self._open_endpoints()

    def start_samplers(self) -> None:
        for index, host in enumerate(self.hosts):
            host.spawn("sampler", self.sampler_argv(index), max_seconds=self.service_limit_s)

    def stop_samplers(self) -> None:
        """Before the blocks are read back: that read is the tool's own load."""

        for host in self.hosts:
            host.stop("sampler")

    def rebuild_script(self, index: int, tip_hash: str, state_root: str) -> str:
        host = self.hosts[index]
        data = shlex.quote(self.data_dir(host))
        return (f"{shlex.quote(self.remote_bin(host))} storage-rebuild-transactional "
                f"--offline-confirmed --data-dir {data} --output-dir "
                f"{data}/transactional-generation-v1 --expected-tip {shlex.quote(tip_hash)} "
                f"--expected-state-root {shlex.quote(state_root)} >/dev/null")

    def activate_transactional_store(self, make_block: Callable[[], Any],
                                     statuses: Callable[[], list[dict[str, Any]]],
                                     *, ready_timeout_s: float = 900.0,
                                     settle_timeout_s: float = 120.0) -> dict[str, Any]:
        """Move every validator to the transactional store, as a live validator runs.

        Block 1 is made on the JSON files. Then every service stops, each
        validator's store is rebuilt at the shared tip, the services start again
        and block 2 activates the store. `statuses()` returns each validator's
        RPC `status`; the store must report active on every one.
        """

        def settled(height: int) -> list[dict[str, Any]]:
            deadline = time.monotonic() + settle_timeout_s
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
        problems = self._stop_services()
        if problems:
            raise ChainError(f"a service could not be stopped for the store change: {problems[:3]}")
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

    def _open_endpoints(self, *, forward_timeout_s: float = 30.0) -> None:
        self._endpoints = []
        for index, host in enumerate(self.hosts):
            if isinstance(host, SshHost):
                local_port = free_port(31000 + 20 * index)
                self.tunnels.append(subprocess.Popen(
                    host.tunnel_argv(local_port, self.rpc_port(index)),
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
                self._endpoints.append(f"127.0.0.1:{local_port}")
                # The forward is used only once it accepts a connection.
                deadline = time.monotonic() + forward_timeout_s
                while True:
                    try:
                        socket.create_connection(("127.0.0.1", local_port), timeout=2.0).close()
                        break
                    except OSError:
                        if time.monotonic() > deadline or self.tunnels[-1].poll() is not None:
                            raise ChainError(f"{host.name}: the SSH forward to its RPC did not come up")
                        time.sleep(0.3)
            else:
                self._endpoints.append(f"127.0.0.1:{self.rpc_port(index)}")

    @property
    def endpoints(self) -> list[str]:
        return list(self._endpoints)

    def reachability_script(self, index: int) -> str:
        """From one validator, can every other validator's p2p port be reached?"""

        checks = []
        for other, host in enumerate(self.hosts):
            if other == index:
                continue
            address = host.facts.get("p2p_address", host.address)
            checks.append(f"timeout 5 bash -c '</dev/tcp/{address}/{self.p2p_port(other)}' "
                          f"2>/dev/null || echo unreachable={host.name}")
        return "; ".join(checks) + "; true"

    def unreachable_pairs(self) -> list[str]:
        def ask(index: int) -> list[str]:
            out = self.hosts[index].sh(self.reachability_script(index), timeout=120.0, check=False)
            return [f"{self.hosts[index].name} cannot reach {line.split('=', 1)[1]}"
                    for line in out.splitlines() if line.startswith("unreachable=")]

        with ThreadPoolExecutor(max_workers=8) as pool:
            return [pair for pairs in pool.map(ask, range(self.count)) for pair in pairs]

    def services_alive(self) -> dict[str, dict[str, bool]]:
        return {host.name: {"node": host.alive("node"), "rpc": host.alive("rpc")}
                for host in self.hosts}

    def collect_files(self, index: int) -> list[tuple[str, str]]:
        host = self.hosts[index]
        data = self.data_dir(host)
        return [(f"{data}/validator-loop/events.jsonl", "loop-events.jsonl"),
                (f"{host.work_dir}/samples.jsonl", "samples.jsonl"),
                (f"{host.work_dir}/node.log", "node.log"),
                (f"{host.work_dir}/rpc.log", "rpc.log")]

    def remove_script(self, host: Host) -> str:
        return host.remove_script()

    def clean_up(self, destination: Path, *, remove_remote: bool) -> dict[str, Any]:
        """Stop everything this run started, fetch its records, remove its
        remote folders. Each host and each phase is guarded on its own: a host
        that hangs or is gone costs its own records and nothing else.

        Returns what could not be done, per host and phase.
        """

        problems: list[dict[str, Any]] = []
        for tunnel in self.tunnels:
            try:
                tunnel.terminate()
            except OSError:
                pass
        self.tunnels.clear()

        def one(index: int) -> None:
            host = self.hosts[index]
            if self._started:
                self._stop_one(host, ("sampler", "rpc", "node"), problems, wait_s=20.0)
            folder = destination / host.name
            folder.mkdir(parents=True, exist_ok=True)
            for remote, name in self.collect_files(index):
                try:
                    if not host.get(remote, folder / name, timeout=300.0, check=False) \
                            and name in ("loop-events.jsonl", "samples.jsonl") and self._started:
                        problems.append({"host": host.name, "phase": f"fetch {name}",
                                         "error": "not fetched"})
                except Exception as error:  # noqa: BLE001 - one file never stops the rest
                    problems.append({"host": host.name, "phase": f"fetch {name}",
                                     "error": f"{type(error).__name__}: {error}"[:200]})
            if remove_remote and host.kind != "local":
                try:
                    host.sh(self.remove_script(host), timeout=120.0)
                except HostError as error:
                    problems.append({"host": host.name, "phase": "remove the run's folder",
                                     "error": str(error)[:200]})

        with ThreadPoolExecutor(max_workers=8) as pool:
            for index, future in enumerate([pool.submit(one, i) for i in range(self.count)]):
                try:
                    future.result()
                except Exception as error:  # noqa: BLE001
                    problems.append({"host": self.hosts[index].name, "phase": "clean-up",
                                     "error": f"{type(error).__name__}: {error}"[:200]})
        not_cleaned = sorted({p["host"] for p in problems
                              if p["phase"].startswith(("stop", "kill", "remove", "clean-up"))})
        return {"problems": problems, "hosts_not_cleaned": not_cleaned}

    def state(self) -> dict[str, Any]:
        """What `stop RUN` needs, written to the run folder before anything starts."""

        return {"schema": "postfiat-performance-simulator-run-state-v1",
                "chain_id": self.chain_id,
                "hosts": [host.state() for host in self.hosts],
                "services": ["sampler", "rpc", "node"]}

    def plan_lines(self, index: int, binary_sha256: str = "<sha256>") -> list[tuple[str, str]]:
        """Every command a run sends to one validator's machine, in order."""

        host = self.hosts[index]
        quote = lambda argv: " ".join(shlex.quote(part) for part in argv)  # noqa: E731
        lines = [("preflight (read-only)", quote(host.argv_for(host.preflight_script(
                     [self.p2p_port(index), self.rpc_port(index)])))),
                 ("make the run's folder", quote(host.argv_for(
                     f"mkdir -p {shlex.quote(host.work_dir)}/bin && chmod 0700 {shlex.quote(host.work_dir)}")))]
        for local, remote in self.deploy_files(index):
            if isinstance(host, SshHost):
                lines.append((f"copy {Path(local).name}",
                              quote(host.scp_argv(str(local), f"{host.target}:{remote}"))))
            else:
                lines.append((f"copy {Path(local).name}", f"cp {local} {remote}"))
        lines.append(("check the binary, import the snapshot",
                      quote(host.argv_for(self.prepare_script(index, binary_sha256)))))
        lines.append(("start the validator service", quote(host.argv_for(host.spawn_script(
            "node", self.node_argv(index), env=self.node_env(index),
            max_seconds=self.service_limit_s)))))
        lines.append(("start the RPC service", quote(host.argv_for(host.spawn_script(
            "rpc", self.rpc_argv(index), max_seconds=self.service_limit_s)))))
        if self.settings.storage == "transactional":
            lines.append(("after block 1, services stopped: rebuild the store",
                          quote(host.argv_for(self.rebuild_script(index, "<tip hash>", "<state root>")))))
        lines.append(("start the sampler", quote(host.argv_for(host.spawn_script(
            "sampler", self.sampler_argv(index), max_seconds=self.service_limit_s)))))
        lines.append(("check the other validators can be reached",
                      quote(host.argv_for(self.reachability_script(index)))))
        if isinstance(host, SshHost):
            lines.append(("forward the RPC to this machine",
                          quote(host.tunnel_argv(31000 + 20 * index, self.rpc_port(index)))))
        for name in ("sampler", "rpc", "node"):
            lines.append((f"stop {name}", quote(host.argv_for(host.stop_script(name, "TERM")))))
            lines.append((f"kill {name} if it is still there",
                          quote(host.argv_for(host.stop_script(name, "KILL")))))
        for remote, name in self.collect_files(index):
            if isinstance(host, SshHost):
                lines.append((f"fetch {name}", quote(host.scp_argv(
                    f"{host.target}:{remote}", f"runs/<run id>/validators/{host.name}/{name}"))))
        if host.kind != "local":
            lines.append(("remove the run's folder", quote(host.argv_for(self.remove_script(host)))))
        return lines
