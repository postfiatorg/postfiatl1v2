"""Where a validator runs: this machine, or a machine reached over SSH.

Both kinds run the same shell text, so LOCAL mode exercises every command
MACHINES mode sends. Only the wrapping (`ssh`, `scp`) differs, and that part is
covered by unit tests with a recording runner.
"""

from __future__ import annotations

import json
import shlex
import shutil
import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Sequence

from . import SCHEMA_INVENTORY

Runner = Callable[..., subprocess.CompletedProcess]


class HostError(RuntimeError):
    pass


def default_runner(argv: Sequence[str], *, timeout: float, input_text: str | None = None
                   ) -> subprocess.CompletedProcess:
    return subprocess.run(list(argv), capture_output=True, text=True, timeout=timeout,
                          input=input_text)


@dataclass
class Host:
    """One validator's machine. `work_dir` is the folder the run may write on it."""

    name: str
    address: str
    work_dir: str
    bind_address: str = "127.0.0.1"
    facts: dict[str, Any] = field(default_factory=dict)
    runner: Runner = default_runner

    kind = "abstract"

    def argv_for(self, script: str) -> list[str]:
        raise NotImplementedError

    def sh(self, script: str, *, timeout: float = 120.0, check: bool = True) -> str:
        """Run shell text on the host and return its standard output."""

        result = self.runner(self.argv_for(script), timeout=timeout)
        if check and result.returncode != 0:
            raise HostError(
                f"{self.name}: command failed ({result.returncode}): "
                f"{(result.stderr or '').strip()[-800:]}\n  script: {script[:400]}")
        return result.stdout or ""

    def put(self, local: Path, remote: str, *, timeout: float = 900.0) -> None:
        raise NotImplementedError

    def get(self, remote: str, local: Path, *, timeout: float = 900.0, check: bool = True) -> bool:
        raise NotImplementedError

    # -- the same shell text on both kinds ----------------------------------

    def spawn(self, name: str, argv: Sequence[str], *, env: dict[str, str] | None = None) -> None:
        """Start a detached service; its pid goes to `<work_dir>/<name>.pid`."""

        assignments = " ".join(f"{key}={shlex.quote(value)}" for key, value in (env or {}).items())
        command = " ".join(shlex.quote(part) for part in argv)
        work = shlex.quote(self.work_dir)
        self.sh(
            # `;` and not `&&`: the background job must be the service alone, with
            # its own redirections, or a waiting shell keeps the caller's pipes open.
            f"cd {work} || exit 1; {assignments} setsid nohup {command} "
            f"> {shlex.quote(name)}.log 2>&1 < /dev/null & echo $! > {work}/{shlex.quote(name)}.pid",
            timeout=60.0)

    def stop(self, name: str) -> None:
        pid_file = shlex.quote(f"{self.work_dir}/{name}.pid")
        self.sh(
            f"if [ -f {pid_file} ]; then pid=$(cat {pid_file}); kill -TERM -- -$pid 2>/dev/null "
            f"|| kill -TERM $pid 2>/dev/null; fi; true", timeout=60.0, check=False)

    def alive(self, name: str) -> bool:
        pid_file = shlex.quote(f"{self.work_dir}/{name}.pid")
        out = self.sh(f"kill -0 $(cat {pid_file} 2>/dev/null) 2>/dev/null && echo up || echo down",
                      timeout=30.0, check=False)
        return out.strip() == "up"

    def read_facts(self) -> dict[str, Any]:
        """CPU model, cores, memory and kernel: the machine list of the manifest."""

        out = self.sh(
            "printf 'cpu_model=%s\\n' \"$(awk -F: '/model name/{print $2; exit}' /proc/cpuinfo | sed 's/^ *//')\"; "
            "printf 'vcpus=%s\\n' \"$(nproc)\"; "
            "printf 'memory_kb=%s\\n' \"$(awk '/^MemTotal:/{print $2}' /proc/meminfo)\"; "
            "printf 'kernel=%s\\n' \"$(uname -r)\"; "
            "printf 'clock_sync=%s\\n' \"$(timedatectl show -p NTPSynchronized --value 2>/dev/null || echo unknown)\"; "
            "printf 'clock_offset_s=%s\\n' \"$(chronyc tracking 2>/dev/null | awk '/^System time/{print ($6==\"slow\"?\"-\":\"\") $4}')\"",
            timeout=60.0, check=False)
        return parse_facts(out)


def parse_facts(text: str) -> dict[str, Any]:
    facts: dict[str, Any] = {}
    for line in text.splitlines():
        key, sep, value = line.partition("=")
        if not sep:
            continue
        value = value.strip()
        if key in ("vcpus", "memory_kb"):
            facts[key] = int(value) if value.isdigit() else None
        elif key == "clock_offset_s":
            try:
                facts[key] = float(value)
            except ValueError:
                facts[key] = None
        else:
            facts[key] = value or None
    return facts


@dataclass
class LocalHost(Host):
    kind = "local"

    def argv_for(self, script: str) -> list[str]:
        return ["bash", "-c", script]

    def put(self, local: Path, remote: str, *, timeout: float = 900.0) -> None:
        Path(remote).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(local, remote)

    def get(self, remote: str, local: Path, *, timeout: float = 900.0, check: bool = True) -> bool:
        source = Path(remote)
        if not source.exists():
            if check:
                raise HostError(f"{self.name}: {remote} does not exist")
            return False
        local.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, local)
        return True


@dataclass
class SshHost(Host):
    """A machine reached with the system `ssh` and `scp`. Keys come from the
    operator's SSH agent or the inventory's `identity_file` path; no secret is
    read, written or logged by the simulator."""

    kind = "ssh"
    user: str = "root"
    port: int = 22
    identity_file: str | None = None
    ssh_options: tuple[str, ...] = ()

    def _options(self, port_flag: str) -> list[str]:
        options = ["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new",
                   "-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=15"]
        for option in self.ssh_options:
            options += ["-o", option]
        if self.identity_file:
            options += ["-i", self.identity_file]
        options += [port_flag, str(self.port)]
        return options

    @property
    def target(self) -> str:
        return f"{self.user}@{self.address}"

    def argv_for(self, script: str) -> list[str]:
        return ["ssh", *self._options("-p"), self.target, "bash -c " + shlex.quote(script)]

    def scp_argv(self, source: str, destination: str) -> list[str]:
        return ["scp", "-q", *self._options("-P"), source, destination]

    def tunnel_argv(self, local_port: int, remote_port: int) -> list[str]:
        """A forward from this machine to the validator's RPC, which binds to
        the validator's own loopback only."""

        return ["ssh", "-N", "-o", "ExitOnForwardFailure=yes", *self._options("-p"),
                "-L", f"127.0.0.1:{local_port}:127.0.0.1:{remote_port}", self.target]

    def put(self, local: Path, remote: str, *, timeout: float = 900.0) -> None:
        result = self.runner(self.scp_argv(str(local), f"{self.target}:{remote}"), timeout=timeout)
        if result.returncode != 0:
            raise HostError(f"{self.name}: copy of {local} failed: {(result.stderr or '').strip()[-400:]}")

    def get(self, remote: str, local: Path, *, timeout: float = 900.0, check: bool = True) -> bool:
        local.parent.mkdir(parents=True, exist_ok=True)
        result = self.runner(self.scp_argv(f"{self.target}:{remote}", str(local)), timeout=timeout)
        if result.returncode != 0:
            if check:
                raise HostError(f"{self.name}: fetch of {remote} failed: {(result.stderr or '').strip()[-400:]}")
            return False
        return True


# ---------------------------------------------------------------------------
# The inventory file of MACHINES mode.
# ---------------------------------------------------------------------------

INVENTORY_HOST_KEYS = {"name", "address", "p2p_address", "bind_address", "user", "port",
                       "provider", "place", "cpu_class", "vcpus", "memory_gb"}
INVENTORY_TOP_KEYS = {"schema", "ssh", "remote_dir", "p2p_base_port", "rpc_base_port", "hosts",
                      "note"}


class InventoryError(ValueError):
    pass


@dataclass(frozen=True)
class Inventory:
    hosts: tuple[dict[str, Any], ...]
    ssh: dict[str, Any]
    remote_dir: str
    p2p_base_port: int
    rpc_base_port: int

    def first(self, count: int) -> tuple[dict[str, Any], ...]:
        """Size `n` uses the first `n` hosts of the ordered list, so a smaller
        size is inside a larger one (network-benchmark-v1, Section 5.2)."""

        if count > len(self.hosts):
            raise InventoryError(
                f"the inventory lists {len(self.hosts)} hosts; {count} validators need {count}")
        return self.hosts[:count]


def parse_inventory(data: Any) -> Inventory:
    if not isinstance(data, dict):
        raise InventoryError("the inventory must be a JSON object")
    if data.get("schema") != SCHEMA_INVENTORY:
        raise InventoryError(f"inventory schema must be {SCHEMA_INVENTORY}")
    unknown = set(data) - INVENTORY_TOP_KEYS
    if unknown:
        raise InventoryError(f"unknown inventory keys: {sorted(unknown)}")
    hosts = data.get("hosts")
    if not isinstance(hosts, list) or not hosts:
        raise InventoryError("the inventory needs a non-empty `hosts` list")
    seen_names: set[str] = set()
    seen_addresses: set[str] = set()
    cleaned = []
    for index, host in enumerate(hosts):
        if not isinstance(host, dict):
            raise InventoryError(f"host {index} must be an object")
        unknown = set(host) - INVENTORY_HOST_KEYS
        if unknown:
            raise InventoryError(f"host {index}: unknown keys {sorted(unknown)}")
        for key in ("name", "address"):
            if not isinstance(host.get(key), str) or not host[key].strip():
                raise InventoryError(f"host {index}: `{key}` is required")
        if any(ch.isspace() or ch in "'\"`$;|&<>" for ch in host["name"] + host["address"]):
            raise InventoryError(f"host {index}: name and address must not hold shell characters")
        if host["name"] in seen_names or host["address"] in seen_addresses:
            raise InventoryError(f"host {index}: one validator per machine; "
                                 f"`{host['name']}` or its address is listed twice")
        seen_names.add(host["name"])
        seen_addresses.add(host["address"])
        cleaned.append(dict(host))
    ssh = data.get("ssh") or {}
    if not isinstance(ssh, dict) or set(ssh) - {"user", "port", "identity_file", "options"}:
        raise InventoryError("`ssh` may hold user, port, identity_file and options only")
    remote_dir = data.get("remote_dir", "/var/tmp/postfiat-perfsim")
    if not isinstance(remote_dir, str) or not remote_dir.startswith("/") or remote_dir in ("/", "/var", "/home"):
        raise InventoryError("`remote_dir` must be an absolute folder of its own")
    return Inventory(hosts=tuple(cleaned), ssh=dict(ssh), remote_dir=remote_dir,
                     p2p_base_port=int(data.get("p2p_base_port", 26600)),
                     rpc_base_port=int(data.get("rpc_base_port", 27650)))


def load_inventory(path: Path) -> Inventory:
    return parse_inventory(json.loads(Path(path).read_text()))


def ssh_hosts(inventory: Inventory, count: int, run_id: str, *, runner: Runner = default_runner
              ) -> list[SshHost]:
    hosts = []
    for index, entry in enumerate(inventory.first(count)):
        facts = {key: entry[key] for key in ("provider", "place", "cpu_class", "vcpus", "memory_gb")
                 if key in entry}
        hosts.append(SshHost(
            name=f"validator-{index}",
            address=entry["address"],
            work_dir=f"{inventory.remote_dir}/{run_id}/validator-{index}",
            bind_address=entry.get("bind_address", "0.0.0.0"),
            facts={"inventory_name": entry["name"], "declared": facts,
                   "p2p_address": entry.get("p2p_address", entry["address"])},
            runner=runner,
            user=entry.get("user", inventory.ssh.get("user", "root")),
            port=int(entry.get("port", inventory.ssh.get("port", 22))),
            identity_file=inventory.ssh.get("identity_file"),
            ssh_options=tuple(inventory.ssh.get("options", ())),
        ))
    return hosts
