"""A new test chain of N validators for one run: make it, start it, read it, stop it.

Each validator is two services, as on the staged units: `transport-validator-node`
(the transport and the block loop) and `rpc-serve` on the same data folder. The
chain is new for every run and lives only in the run's folders; nothing here can
reach another chain.
"""

from __future__ import annotations

import hashlib
import inspect
import json
import os
import secrets
import shlex
import fcntl
import signal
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


SCHEMA_RUN_STATE = "postfiat-performance-simulator-run-state-v3"


def current_boot_id() -> str | None:
    """Unique UUID of this Linux boot, fixed until reboot."""

    try:
        value = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        return value or None
    except OSError:
        return None


def process_has_env(pid: int, key: str, value: str) -> bool:
    """True only when `/proc/<pid>/environ` is readable and carries `key=value`."""

    target = f"{key}={value}".encode()
    try:
        raw = Path(f"/proc/{int(pid)}/environ").read_bytes()
    except (OSError, ValueError):
        return False
    return target in raw.split(b"\x00")


def process_starttime(pid: int) -> int | None:
    """When a process on this machine started: field 22 of its `/proc` stat,
    fixed for the life of the process. None when there is no such process."""

    try:
        with open(f"/proc/{int(pid)}/stat") as handle:
            return int(handle.read().rsplit(") ", 1)[1].split()[19])
    except (OSError, ValueError, IndexError):
        return None


def process_alive_with_starttime(pid: int, starttime: int | None) -> bool:
    """True only while `pid` exists, is not a zombie, and still has `starttime`."""

    if pid is None or starttime is None:
        return False
    try:
        with open(f"/proc/{int(pid)}/stat") as handle:
            fields = handle.read().rsplit(") ", 1)[1].split()
            return fields[0] != "Z" and int(fields[19]) == int(starttime)
    except (OSError, ValueError, IndexError):
        return False


def tunnel_process_state(entry: dict[str, Any]) -> str:
    """Verify a saved SSH forward entry against saved `boot_id`, `owner_token`,
    and `(pid, starttime)`.

    Returns:
    - `rebooted`: host rebooted since the forward started (old forward is gone);
    - `gone`: no live non-zombie process has `pid`;
    - `reused`: `pid` now has a different `starttime` (kernel reassigned it);
    - `ours`: exact `(boot_id, pid, starttime)` AND `POSTFIAT_PERFSIM_TUNNEL_OWNER` matches;
    - `unverified`: live process matches `(boot_id, pid, starttime)` yet lacks a
      verifiable `POSTFIAT_PERFSIM_TUNNEL_OWNER`, or entry lacks saved tokens.
    """

    pid = entry.get("pid")
    starttime = entry.get("starttime")
    boot_id = entry.get("boot_id")
    owner_token = entry.get("owner_token")
    if (pid is None or starttime is None
            or not isinstance(boot_id, str) or not boot_id.strip()
            or not isinstance(owner_token, str) or not owner_token.strip()):
        return "unverified_missing_token"
    cur_boot = current_boot_id()
    if cur_boot is None:
        return "unverified"
    if cur_boot != boot_id:
        return "rebooted"
    try:
        with open(f"/proc/{int(pid)}/stat") as handle:
            fields = handle.read().rsplit(") ", 1)[1].split()
    except (OSError, ValueError, IndexError):
        return "gone"
    if fields[0] == "Z":
        return "gone"
    try:
        now_start = int(fields[19])
    except (ValueError, IndexError):
        return "unverified"
    if now_start != int(starttime):
        return "reused"
    if process_has_env(int(pid), "POSTFIAT_PERFSIM_TUNNEL_OWNER", owner_token):
        return "ours"
    return "unverified"


def port_closed(port: int) -> bool:
    return ports_free([port])


def close_tunnel_entry(entry: dict[str, Any], *, process: Any = None,
                       wait_s: float = 10.0) -> str | None:
    """End one SSH forward by verified `(boot_id, owner_token, pid, starttime)`
    (re-checked immediately before every signal), wait for exit, escalate to
    SIGKILL if needed, wait again, and verify its local port is released.
    Shared by normal cleanup and post-crash `stop_run` recovery."""

    state = tunnel_process_state(entry)
    pid = entry.get("pid")
    if state == "rebooted":
        return None
    if state == "unverified_missing_token":
        return (f"forward entry for pid {pid} lacks saved boot_id or owner_token; "
                "refusing to signal an unverified process")
    if state == "unverified":
        return (f"forward pid {pid} could not be verified as owned by this run; "
                "refusing to signal")
    if state == "ours":
        try:
            if process is not None:
                if tunnel_process_state(entry) == "ours":
                    process.terminate()
                try:
                    process.wait(timeout=wait_s)
                except subprocess.TimeoutExpired:
                    if tunnel_process_state(entry) == "ours":
                        process.kill()
                    process.wait(timeout=10)
            else:
                if tunnel_process_state(entry) == "ours":
                    os.kill(int(pid), signal.SIGTERM)
                deadline = time.monotonic() + wait_s
                while tunnel_process_state(entry) in ("ours", "unverified") and time.monotonic() < deadline:
                    time.sleep(0.05)
                if tunnel_process_state(entry) == "ours":
                    os.kill(int(pid), signal.SIGKILL)
                    kill_deadline = time.monotonic() + 5.0
                    while tunnel_process_state(entry) in ("ours", "unverified") and time.monotonic() < kill_deadline:
                        time.sleep(0.05)
        except ProcessLookupError:
            pass
        except OSError as error:
            return f"{type(error).__name__}: {error}"[:200]
        final_state = tunnel_process_state(entry)
        if final_state in ("ours", "unverified"):
            return f"forward pid {pid} is still running after SIGKILL"
    if entry.get("local_port") and not port_closed(entry["local_port"]):
        return f"127.0.0.1:{entry['local_port']} is still held after the forward was ended"
    return None


def _is_uncertain_transport_error(error: HostError) -> bool:
    """True when a HostError reflects a lost acknowledgement (timeout, OSError,
    or SSH transport exit 255) rather than a definitive remote refusal."""
    text = str(error)
    return ("command did not finish" in text) or ("command failed (255)" in text)


# The order services are stopped in: the sampler first, then the RPC, which
# reads the data folder, then the validator that writes it.
STOP_ORDER = ("sampler", "rpc", "node")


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
    owner_token: str = ""
    # The SSH forwards to the validators' RPCs, by host, local port, remote port
    # and the identity of the client process that holds them.
    tunnels: list[dict[str, Any]] = field(default_factory=list)
    _endpoints: list[str] = field(default_factory=list)
    # What this run made itself, per host, and nothing else is ever touched:
    # whether it created the host's work folder, and which services it started
    # there and has not stopped yet.
    created: list[bool] = field(default_factory=list)
    created_uncertain: list[bool] = field(default_factory=list)
    started: list[list[str]] = field(default_factory=list)
    spawn_uncertain: list[set[str]] = field(default_factory=list)
    identities: list[dict[str, dict[str, Any]]] = field(default_factory=list)
    ran: list[set[str]] = field(default_factory=list)          # per host: every service started there
    stop_problems: list[dict[str, Any]] = field(default_factory=list)
    # Called whenever `created` or `started` changes: the run rewrites `run-state.json`.
    on_change: Callable[[], None] | None = None
    # How an SSH forward is started; the real `ssh` unless a test puts a fake here.
    open_tunnel: Callable[..., Any] | None = None

    def __post_init__(self) -> None:
        if not self.owner_token:
            self.owner_token = self.chain_id or secrets.token_hex(12)
        for host in self.hosts:
            host.owner_token = self.owner_token
        self.created = [False] * self.count
        self.created_uncertain = [False] * self.count
        self.started = [[] for _ in self.hosts]
        self.spawn_uncertain = [set() for _ in self.hosts]
        self.identities = [{} for _ in self.hosts]
        self.ran = [set() for _ in self.hosts]
        self._tunnel_processes: dict[int, Any] = {}

    def _note_starting(self, index: int, name: str) -> None:
        """Record a service BEFORE issuing remote spawn so a lost
        acknowledgement still leaves recovery able to stop it."""
        if name not in self.started[index]:
            self.started[index].append(name)
        self.spawn_uncertain[index].add(name)
        self.ran[index].add(name)
        self._changed()

    def _note_started(self, index: int, name: str, identity: dict[str, Any] | None = None) -> None:
        if name not in self.started[index]:
            self.started[index].append(name)
        self.spawn_uncertain[index].discard(name)
        if identity is not None:
            self.identities[index][name] = identity
        self.ran[index].add(name)
        self._changed()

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

    def index_of(self, host: Host) -> int:
        return next(i for i, mine in enumerate(self.hosts) if mine is host)

    def _changed(self) -> None:
        if self.on_change is not None:
            self.on_change()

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

    def make_folder_script(self, index: int) -> str:
        """Create the host's work folder. On a machine it must not exist: a
        folder that is there is not this run's, empty or not, and the run fails
        rather than write into it or ever remove it.

        Records `.perfsim-owner` (the run's unique owner token) inside the newly
        created work folder, and records `.perfsim-created-parent` ONLY when
        this run itself created the parent directory so cleanup never calls
        `rmdir` on a pre-existing parent. Exits 17 on SSH only when `mkdir`
        definitively refused before creating the folder."""

        host = self.hosts[index]
        work = shlex.quote(host.work_dir)
        owner = shlex.quote(self.owner_token)
        if host.kind == "local":
            return (f"mkdir -p {work}/bin && chmod 0700 {work} && "
                    f"printf '%s\\n' {owner} > {work}/.perfsim-owner")
        parent = shlex.quote(str(Path(host.work_dir).parent))
        return (
            f"created_parent=0; if [ ! -d {parent} ]; then mkdir -p -- {parent} || exit 17; created_parent=1; fi; "
            f"mkdir -m 0700 -- {work} || exit 17; "
            f"printf '%s\\n' {owner} > {work}/.perfsim-owner && "
            f"if [ \"$created_parent\" = 1 ]; then : > {work}/.perfsim-created-parent; fi && "
            f"mkdir -- {work}/bin"
        )

    def clear_ready_script(self, index: int) -> str:
        work = shlex.quote(self.hosts[index].work_dir)
        return f"rm -f {work}/node.ready.json {work}/rpc.ready.json"

    def ready_count_script(self, index: int) -> str:
        work = shlex.quote(self.hosts[index].work_dir)
        return f"ls {work}/node.ready.json {work}/rpc.ready.json 2>/dev/null | wc -l"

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
        self.protocol_version = report.get("protocol_version")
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
        reachable, empty machine with the tools a run needs? Read-only: no
        command of it writes anything on a host."""

        def ask(index: int) -> dict[str, Any]:
            host = self.hosts[index]
            ports = [self.p2p_port(index), self.rpc_port(index)]
            return parse_facts(host.sh(host.preflight_script(ports), timeout=60.0, check=False))

        with ThreadPoolExecutor(max_workers=parallel) as pool:
            facts = list(pool.map(ask, range(self.count)))
        for host, fact in zip(self.hosts, facts):
            host.facts["preflight"] = fact
            if fact.get("machine_id_sha256"):
                host.facts["machine_id_sha256"] = fact["machine_id_sha256"]
        return preflight_problems(self.hosts, facts)

    def _deploy_one(self, index: int, binary_sha256: str) -> None:
        host = self.hosts[index]
        # Persist `created_uncertain` BEFORE issuing the remote mkdir so even an
        # in-flight controller SIGKILL leaves recovery able to verify `.perfsim-owner`
        # and clean up any folder this run created without touching another run's.
        if host.kind != "local":
            self.created_uncertain[index] = True
            self._changed()
        try:
            host.sh(self.make_folder_script(index), timeout=60.0)
        except HostError as error:
            if host.kind != "local" and "command failed (17)" in str(error):
                # Definitive pre-creation refusal: nothing was created by this run.
                self.created_uncertain[index] = False
                self._changed()
            raise
        self.created[index] = True
        self.created_uncertain[index] = False
        self._changed()
        key_file = self.genesis_dir / "validator-0" / "validator_keys.json"
        if key_file.exists():
            key_file.chmod(0o600)   # the copy keeps the mode, so it is never readable on the way
        for local, remote in self.deploy_files(index):
            host.put(local, remote)
        host.sh(self.prepare_script(index, binary_sha256), timeout=600.0)
        post_facts = host.read_facts(check=(host.kind != "local"))
        preflight_id = host.facts.get("machine_id_sha256")
        if preflight_id and post_facts.get("machine_id_sha256") and post_facts["machine_id_sha256"] != preflight_id:
            raise ChainError(f"{host.name}: machine id changed between preflight ({preflight_id}) "
                             f"and deploy ({post_facts['machine_id_sha256']})")
        host.facts.update({k: v for k, v in post_facts.items() if v is not None})

    def deploy(self, binary_sha256: str, *, parallel: int = 8) -> None:
        with ThreadPoolExecutor(max_workers=parallel) as pool:
            list(pool.map(lambda index: self._deploy_one(index, binary_sha256), range(self.count)))

    def _spawn_service(self, index: int, name: str, argv: Sequence[str], *,
                       env: dict[str, str] | None = None) -> None:
        host = self.hosts[index]
        self._note_starting(index, name)
        try:
            identity = host.spawn(name, argv, env=env, max_seconds=self.service_limit_s)
        except HostError as error:
            if "left no session leader to record" in str(error):
                # The host answered cleanly that nothing became a session leader
                # and removed the stale pid/start files.
                self._forget(host, name)
            raise
        self._note_started(index, name, identity)

    def _start_services(self, ready_timeout_s: float) -> None:
        for index, host in enumerate(self.hosts):
            host.sh(self.clear_ready_script(index), timeout=30.0)
        for name, argv_of in (("node", self.node_argv), ("rpc", self.rpc_argv)):
            for index, host in enumerate(self.hosts):
                self._spawn_service(index, name, argv_of(index),
                                    env=self.node_env(index) if name == "node" else None)
        self._wait_ready(ready_timeout_s)

    def _wait_ready(self, ready_timeout_s: float) -> None:
        deadline = time.monotonic() + ready_timeout_s
        for index, host in enumerate(self.hosts):
            while True:
                out = host.sh(self.ready_count_script(index), timeout=30.0, check=False)
                if out.strip() == "2":
                    break
                if (not host.alive("node", expected_identity=self.identities[index].get("node"),
                                   owner_token=self.owner_token)
                        or not host.alive("rpc", expected_identity=self.identities[index].get("rpc"),
                                          owner_token=self.owner_token)):
                    raise ChainError(f"{host.name}: a service stopped before it was ready; "
                                     f"see {host.work_dir}/node.log and rpc.log")
                if time.monotonic() > deadline:
                    raise ChainError(f"{host.name} was not ready after {ready_timeout_s:.0f} s")
                time.sleep(0.5)

    def _forget(self, host: Host, name: str) -> None:
        index = self.index_of(host)
        changed = False
        if name in self.started[index]:
            self.started[index].remove(name)
            changed = True
        if name in self.spawn_uncertain[index]:
            self.spawn_uncertain[index].discard(name)
            changed = True
        if name in self.identities[index]:
            self.identities[index].pop(name, None)
            changed = True
        if changed:
            self._changed()

    def _stop_one(self, host: Host, names: Sequence[str], problems: list[dict[str, Any]],
                  wait_s: float = 30.0) -> None:
        """Stop the named services of one host: TERM, wait, KILL, and a check
        that nothing of their sessions is left. Every failure is recorded and
        none stops the work on this or another host."""

        index = self.index_of(host)
        for name in names:
            allow_absent = name in self.spawn_uncertain[index]
            expected = self.identities[index].get(name)
            try:
                host.sh(host.stop_script(name, "TERM", allow_absent=allow_absent,
                                         expected_identity=expected, owner_token=self.owner_token),
                        timeout=60.0)
            except HostError as error:
                problems.append({"host": host.name, "phase": f"stop {name}", "error": str(error)[:200]})
        deadline = time.monotonic() + wait_s
        for name in names:
            expected = self.identities[index].get(name)
            while time.monotonic() < deadline and host.alive(name, expected_identity=expected,
                                                             owner_token=self.owner_token):
                time.sleep(0.3)
        for name in names:
            allow_absent = name in self.spawn_uncertain[index]
            expected = self.identities[index].get(name)
            try:
                host.sh(host.stop_script(name, "KILL", allow_absent=allow_absent,
                                         expected_identity=expected, owner_token=self.owner_token),
                        timeout=60.0)
            except HostError as error:
                problems.append({"host": host.name, "phase": f"kill {name}", "error": str(error)[:200]})
            else:
                self._forget(host, name)   # verified gone: `stop RUN` has nothing left to do there

    def _stop_services(self, names: Sequence[str] = STOP_ORDER[1:]) -> list[dict[str, Any]]:
        problems: list[dict[str, Any]] = []
        with ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(lambda host: self._stop_one(host, names, problems), self.hosts))
        return problems

    def start(self, *, ready_timeout_s: float = 900.0) -> None:
        self._start_services(ready_timeout_s)
        self._open_endpoints()

    def start_samplers(self) -> None:
        for index, _host in enumerate(self.hosts):
            self._spawn_service(index, "sampler", self.sampler_argv(index))

    def stop_samplers(self) -> None:
        """Before the blocks are read back: that read is the tool's own load.
        What could not be stopped is kept for the result (check C10)."""

        with ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(lambda host: self._stop_one(host, ("sampler",), self.stop_problems, wait_s=5.0),
                          self.hosts))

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

    def _start_tunnel(self, argv: Sequence[str], host: Host, local_port: int, remote_port: int) -> Any:
        tunnel_token = f"{self.owner_token}:{host.name}:{local_port}:{remote_port}"
        tunnel_env = {**os.environ, "POSTFIAT_PERFSIM_TUNNEL_OWNER": tunnel_token}
        if self.open_tunnel is None:
            process = subprocess.Popen(argv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                       env=tunnel_env)
        else:
            params = inspect.signature(self.open_tunnel).parameters
            accepts_env = "env" in params or any(
                p.kind == inspect.Parameter.VAR_KEYWORD for p in params.values())
            process = self.open_tunnel(argv, env=tunnel_env) if accepts_env else self.open_tunnel(argv)
        entry = {"host": host.name, "local_port": local_port, "remote_port": remote_port,
                 "pid": process.pid, "starttime": process_starttime(process.pid),
                 "boot_id": current_boot_id(), "owner_token": tunnel_token}
        self.tunnels.append(entry)
        self._tunnel_processes[local_port] = process
        self._changed()
        return process

    def _open_endpoints(self, *, forward_timeout_s: float = 30.0) -> None:
        self._endpoints = []
        for index, host in enumerate(self.hosts):
            if isinstance(host, SshHost):
                local_port = free_port(31000 + 20 * index)
                process = self._start_tunnel(host.tunnel_argv(local_port, self.rpc_port(index)),
                                             host, local_port, self.rpc_port(index))
                # The forward is accepted ONLY while its own ssh process is still
                # alive (polled both before and after connect) and accepts connections.
                deadline = time.monotonic() + forward_timeout_s
                while True:
                    rc = process.poll()
                    if rc is not None:
                        raise ChainError(f"{host.name}: the SSH forward to its RPC exited ({rc})")
                    try:
                        socket.create_connection(("127.0.0.1", local_port), timeout=2.0).close()
                    except OSError:
                        if time.monotonic() > deadline or process.poll() is not None:
                            raise ChainError(f"{host.name}: the SSH forward to its RPC did not come up")
                        time.sleep(0.3)
                        continue
                    rc_after = process.poll()
                    if rc_after is not None:
                        raise ChainError(
                            f"{host.name}: the SSH forward to its RPC exited ({rc_after}) while "
                            f"127.0.0.1:{local_port} was answered by another listener")
                    self._endpoints.append(f"127.0.0.1:{local_port}")
                    break
            else:
                self._endpoints.append(f"127.0.0.1:{self.rpc_port(index)}")

    @property
    def endpoints(self) -> list[str]:
        return list(self._endpoints)

    def close_tunnel(self, entry: dict[str, Any], *, wait_s: float = 10.0) -> str | None:
        """End one SSH forward of this run, and say so if its port is still held.
        The process is signalled only while it is still the one that was started."""

        process = self._tunnel_processes.pop(entry.get("local_port"), None)
        problem = close_tunnel_entry(entry, process=process, wait_s=wait_s)
        if problem is not None:
            return problem
        self.tunnels.remove(entry)
        self._changed()
        return None

    def close_tunnels(self, problems: list[dict[str, Any]]) -> None:
        for entry in list(self.tunnels):
            problem = self.close_tunnel(entry)
            if problem:
                problems.append({"host": entry["host"], "phase": "close the RPC forward", "error": problem})

    def reachability_script(self, index: int) -> str:
        """From one validator, can every other validator's p2p port be reached?
        Every pair gets a line that says `ok` or `FAIL`, and the last line says
        the check is done: an answer that lacks any of them is no answer."""

        checks = []
        for other, host in enumerate(self.hosts):
            if other == index:
                continue
            address = host.facts.get("p2p_address", host.address)
            checks.append(f"if timeout 5 bash -c '</dev/tcp/{address}/{self.p2p_port(other)}' "
                          f"2>/dev/null; then echo 'reach {host.name} ok'; "
                          f"else echo 'reach {host.name} FAIL'; fi")
        return "; ".join(checks) + f"; echo reach_done {self.count - 1}"

    def reachability_answer(self, index: int, out: str) -> list[str]:
        """The unreachable validators named by one host's answer. A missing or
        incomplete answer is an error, never an empty list."""

        host = self.hosts[index]
        others = [other.name for other in self.hosts if other is not host]
        answered: dict[str, str] = {}
        done = 0
        for line in out.splitlines():
            parts = line.split()
            if parts[:1] == ["reach_done"]:
                done = int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else -1
            elif parts[:1] == ["reach"] and len(parts) == 3:
                answered[parts[1]] = parts[2]
        if done != len(others) or set(answered) != set(others):
            raise ChainError(f"{host.name}: the reachability check did not answer for every other "
                             f"validator ({len(answered)} of {len(others)} answered, "
                             f"{'complete' if done == len(others) else 'incomplete'}); an unanswered "
                             "check is not a pass")
        return [f"{host.name} cannot reach {name}" for name in others if answered[name] != "ok"]

    def unreachable_pairs(self) -> list[str]:
        def ask(index: int) -> list[str]:
            host = self.hosts[index]
            try:
                out = host.sh(self.reachability_script(index), timeout=120.0)
            except HostError as error:
                raise ChainError(f"{host.name} could not be asked whether it reaches the others: "
                                 f"{error}") from error
            return self.reachability_answer(index, out)

        with ThreadPoolExecutor(max_workers=8) as pool:
            return [pair for pairs in pool.map(ask, range(self.count)) for pair in pairs]

    def services_alive(self) -> dict[str, dict[str, bool]]:
        return {
            host.name: {
                "node": host.alive("node", expected_identity=self.identities[index].get("node"),
                                   owner_token=self.owner_token),
                "rpc": host.alive("rpc", expected_identity=self.identities[index].get("rpc"),
                                  owner_token=self.owner_token),
            }
            for index, host in enumerate(self.hosts)
        }

    def collect_files(self, index: int) -> list[tuple[str, str]]:
        host = self.hosts[index]
        data = self.data_dir(host)
        return [(f"{data}/validator-loop/events.jsonl", "loop-events.jsonl"),
                (f"{host.work_dir}/samples.jsonl", "samples.jsonl"),
                (f"{host.work_dir}/node.log", "node.log"),
                (f"{host.work_dir}/rpc.log", "rpc.log")]

    def remove_script(self, host: Host) -> str:
        return host.remove_script(owner_token=self.owner_token)

    def clean_up(self, destination: Path, *, remove_remote: bool) -> dict[str, Any]:
        """Stop everything this run started, fetch its records, remove the
        folders this run made. Each host and each phase is guarded on its own: a
        host that hangs or is gone costs its own records and nothing else.

        A host on which this run made nothing is not contacted at all: a run
        that was refused before its deploy neither fetches from a folder that is
        not its own nor removes it.

        Returns what could not be done, per host and phase.
        """

        problems: list[dict[str, Any]] = list(self.stop_problems)
        self.close_tunnels(problems)

        def one(index: int) -> None:
            host = self.hosts[index]
            if not self.created[index]:
                if self.created_uncertain[index] and remove_remote and host.kind != "local":
                    try:
                        host.sh(host.remove_script(owner_token=self.owner_token), timeout=120.0)
                    except HostError as error:
                        problems.append({"host": host.name, "phase": "remove the run's folder",
                                         "error": str(error)[:200]})
                    else:
                        self.created_uncertain[index] = False
                        self._changed()
                return
            prior_stop_problems = [p for p in self.stop_problems if p.get("host") == host.name]
            new_stop_problems: list[dict[str, Any]] = []
            names = [name for name in STOP_ORDER if name in self.started[index]]
            self._stop_one(host, names, new_stop_problems, wait_s=20.0)
            problems.extend(new_stop_problems)
            host_stop_problems = prior_stop_problems + new_stop_problems
            folder = destination / host.name
            folder.mkdir(parents=True, exist_ok=True)
            host_fetch_problems: list[dict[str, Any]] = []
            service_for_file = {
                "loop-events.jsonl": "node",
                "node.log": "node",
                "rpc.log": "rpc",
                "samples.jsonl": "sampler",
            }
            for remote, name in self.collect_files(index):
                try:
                    # Every log and record produced by a service that ran on this
                    # host must be collected before the remote directory is removed.
                    wanted = service_for_file.get(name) in self.ran[index]
                    if not host.get(remote, folder / name, timeout=300.0, check=False) and wanted:
                        host_fetch_problems.append({"host": host.name, "phase": f"fetch {name}",
                                                    "error": "not fetched"})
                except Exception as error:  # noqa: BLE001 - one file never stops the rest
                    host_fetch_problems.append({"host": host.name, "phase": f"fetch {name}",
                                                "error": f"{type(error).__name__}: {error}"[:200]})
            problems.extend(host_fetch_problems)
            if remove_remote and host.kind != "local":
                # Preserve recovery evidence (identity files and original logs) until
                # both stop and fetch have succeeded cleanly on this host.
                if host_stop_problems or host_fetch_problems or self.started[index]:
                    problems.append({
                        "host": host.name, "phase": "remove the run's folder",
                        "error": "skipped to preserve identity files and logs after stop/fetch failure",
                    })
                else:
                    try:
                        host.sh(self.remove_script(host), timeout=120.0)
                    except HostError as error:
                        problems.append({"host": host.name, "phase": "remove the run's folder",
                                         "error": str(error)[:200]})
                    else:
                        self.created[index] = False
                        self._changed()

        with ThreadPoolExecutor(max_workers=8) as pool:
            for index, future in enumerate([pool.submit(one, i) for i in range(self.count)]):
                try:
                    future.result()
                except Exception as error:  # noqa: BLE001
                    problems.append({"host": self.hosts[index].name, "phase": "clean-up",
                                     "error": f"{type(error).__name__}: {error}"[:200]})
        not_cleaned = sorted({p["host"] for p in problems
                              if p["phase"].startswith(("stop", "kill", "remove", "clean-up", "close"))})
        return {"problems": problems, "hosts_not_cleaned": not_cleaned}

    def state(self) -> dict[str, Any]:
        """What `stop RUN` needs, written to the run folder before anything
        starts and again whenever it changes: how to reach each host, whether
        this run made the host's folder (only then may it be removed), which
        services it started there and has not stopped (only those are
        signalled), and the forwards it opened on the client."""

        return {"schema": SCHEMA_RUN_STATE,
                "chain_id": self.chain_id,
                "owner_token": self.owner_token,
                "hosts": [{**host.state(), "created": self.created[index],
                           "created_uncertain": self.created_uncertain[index],
                           "services": list(self.started[index]),
                           "services_uncertain": sorted(self.spawn_uncertain[index]),
                           "service_identities": dict(self.identities[index])}
                          for index, host in enumerate(self.hosts)],
                "tunnels": [dict(entry) for entry in self.tunnels]}

    # -- the plan: what a run sends to one host, in the order it sends it ----

    def plan(self, index: int, binary_sha256: str = "<sha256>", ready_timeout_s: float = 900.0
             ) -> list[tuple[str, list[str], str]]:
        """Every command a run sends to one validator's machine, in the order
        `Run.execute` sends it, each with what it is.

        Each line is made by the builder the life cycle itself uses, so the two
        cannot drift apart. A poll is one line that says how often and how long
        it repeats (the third item of the line is then `repeated`); a line with
        `client` is done on the client, not on the host. A value in `<...>` is
        known only while the run goes.
        """

        host = self.hosts[index]
        lines: list[tuple[str, list[str], str]] = []

        def add(title: str, script: str, repeat: str = "") -> None:
            lines.append((title, host.argv_for(script), repeat))

        placeholder = {"pid": "<pid>", "starttime": "<starttime>", "session": "<pid>",
                       "boot_id": "<boot_id>", "owner_token": self.owner_token}

        def stop(names: Sequence[str], titles: dict[str, str], wait_s: float) -> None:
            """TERM to each, a poll on each, KILL on each: the order `_stop_one` sends them."""
            for name in names:
                add(f"{titles[name]} (TERM)", host.stop_script(
                    name, "TERM", expected_identity=placeholder, owner_token=self.owner_token))
            for name in names:
                add(f"poll until the {name} service has ended (every 0.3 s, at most {wait_s:.0f} s)",
                    host.identity_script(name, expected_identity=placeholder, owner_token=self.owner_token))
            for name in names:
                add(f"kill the {name} service if it is still there, and check that nothing of it is left",
                    host.stop_script(name, "KILL", expected_identity=placeholder, owner_token=self.owner_token))

        def start_both() -> None:
            add("clear the ready files", self.clear_ready_script(index))
            for name, title in (("node", "start the validator service"), ("rpc", "start the RPC service")):
                add(title, host.spawn_script(
                    name, self.node_argv(index) if name == "node" else self.rpc_argv(index),
                    env=self.node_env(index) if name == "node" else None, max_seconds=self.service_limit_s))
                add(f"read which process the {name} service is (its pid, start time and session)",
                    host.identity_read_script(name))
            add(f"poll until both ready files exist (every 0.5 s, at most {ready_timeout_s:.0f} s)",
                self.ready_count_script(index), "repeated")

        add("preflight (read-only)", host.preflight_script([self.p2p_port(index), self.rpc_port(index)]))
        add("make the run's folder (it must not exist there yet)", self.make_folder_script(index))
        for local, remote in self.deploy_files(index):
            if isinstance(host, SshHost):
                lines.append((f"copy {Path(local).name}",
                              host.scp_argv(str(local), f"{host.target}:{remote}"), ""))
            else:
                lines.append((f"copy {Path(local).name}", ["cp", str(local), remote], ""))
        add("check the binary, import the snapshot", self.prepare_script(index, binary_sha256))
        add("read the host's facts (CPU, memory, machine id)", host.facts_script())
        start_both()
        if isinstance(host, SshHost):
            lines.append(("forward the RPC to this machine (an ssh -N that stays open until the run ends)",
                          host.tunnel_argv("<free local port>", self.rpc_port(index)), "client"))
        add("check that the other validators can be reached", self.reachability_script(index))
        if self.settings.storage == "transactional":
            stop(("rpc", "node"), {"rpc": "stop the RPC service for the store change (after block 1)",
                                   "node": "stop the validator service for the store change (after block 1)"}, 30)
            add("rebuild the store at the tip of block 1",
                self.rebuild_script(index, "<tip hash>", "<state root>"))
            start_both()
        add("read the clock at the start of the run (five times; the shortest round trip is kept)",
            "date +%s%N", "repeated")
        add("start the sampler", host.spawn_script(
            "sampler", self.sampler_argv(index), max_seconds=self.service_limit_s))
        add("read which process the sampler is (its pid, start time and session)",
            host.identity_read_script("sampler"))
        add("ask whether the validator service is still the process the run started",
            host.identity_script("node", expected_identity=placeholder, owner_token=self.owner_token))
        add("ask whether the RPC service is still the process the run started",
            host.identity_script("rpc", expected_identity=placeholder, owner_token=self.owner_token))
        add("read the clock at the end of the run (five times; the shortest round trip is kept)",
            "date +%s%N", "repeated")
        stop(("sampler",), {"sampler": "stop the sampler (before the blocks are read back)"}, 5)
        if isinstance(host, SshHost):
            lines.append(("close the RPC forward: the ssh -N of this run, found again by its pid and "
                          "start time", ["kill", "<pid of the forward>"], "client"))
        stop(("rpc", "node"), {"rpc": "stop the RPC service", "node": "stop the validator service"}, 20)
        if isinstance(host, SshHost):
            for remote, name in self.collect_files(index):
                lines.append((f"fetch {name}", host.scp_argv(
                    f"{host.target}:{remote}", f"runs/<run id>/validators/{host.name}/{name}"), ""))
        add("remove the run's folder", self.remove_script(host))
        return lines

    def plan_lines(self, index: int, binary_sha256: str = "<sha256>") -> list[tuple[str, str]]:
        """The plan of one host as `plan` prints it: (what it is, the command)."""

        out = []
        for title, argv, repeat in self.plan(index, binary_sha256):
            note = (" [repeated until it has its answer]" if repeat == "repeated" else
                    (" [on the client]" if repeat == "client" else ""))
            out.append((title, " ".join(shlex.quote(part) for part in argv) + note))
        return out
