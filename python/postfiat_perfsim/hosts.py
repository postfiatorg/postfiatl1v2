"""Where a validator runs: this machine, or a machine reached over SSH.

Both kinds run the same shell text, so LOCAL mode exercises every command
MACHINES mode sends. Only the wrapping (`ssh`, `scp`) differs, and that part is
covered by unit tests with a recording runner.
"""

from __future__ import annotations

import json
import re
import shlex
import shutil
import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Sequence

from . import SCHEMA_INVENTORY
from .txkit import now_ms

Runner = Callable[..., subprocess.CompletedProcess]
REQUIRED_TOOLS = ("bash", "setsid", "nohup", "timeout", "tar", "sha256sum", "install", "ps",
                  "awk", "du", "getconf")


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
        """Run shell text on the host and return its standard output.

        A command that hangs past `timeout` or cannot be started is a failed
        command like any other: with `check` it raises `HostError`, without it
        returns "". Nothing else escapes, so one dead machine cannot stop the
        clean-up of the others.
        """

        try:
            result = self.runner(self.argv_for(script), timeout=timeout)
        except (subprocess.TimeoutExpired, OSError) as error:
            if check:
                raise HostError(f"{self.name}: command did not finish: "
                                f"{type(error).__name__}\n  script: {script[:300]}") from error
            return ""
        if check and result.returncode != 0:
            # What the host said is the reason: on stderr, or on stdout when a script of the run's reports.
            said = ((result.stderr or "").strip()[-800:] + "\n" + (result.stdout or "").strip()[-400:]).strip()
            raise HostError(
                f"{self.name}: command failed ({result.returncode}): {said}\n  script: {script[:400]}")
        return result.stdout or ""

    def put(self, local: Path, remote: str, *, timeout: float = 900.0) -> None:
        raise NotImplementedError

    def get(self, remote: str, local: Path, *, timeout: float = 900.0, check: bool = True) -> bool:
        raise NotImplementedError

    # -- the same shell text on both kinds ----------------------------------

    def spawn_script(self, name: str, argv: Sequence[str], *, env: dict[str, str] | None = None,
                     max_seconds: int | None = None) -> str:
        """The shell text that starts a detached service.

        The service starts its own session, so one signal to that session stops
        it with its children. With `max_seconds` it runs under `timeout`: if the
        simulator dies without stopping it (a kill -9, a lost machine), the
        service still ends on its own.

        The pid of the session leader goes to `<work_dir>/<name>.pid`, and
        `<work_dir>/<name>.start` says who that process is: its pid, the time
        it started at (field 22 of `/proc/<pid>/stat`, fixed for the life of the
        process) and the session it leads. A later `stop` signals it only while
        all three still match: a pid handed on to another process is never
        signalled. When the process does not become the leader of its own
        session, no identity is written and the run fails at `spawn`.
        """

        assignments = " ".join(f"{key}={shlex.quote(value)}" for key, value in (env or {}).items())
        command = " ".join(shlex.quote(part) for part in argv)
        if max_seconds:
            command = f"timeout -k 30 {int(max_seconds)} {command}"
        work = shlex.quote(self.work_dir)
        # `;` and not `&&`: the background job must be the service alone, with
        # its own redirections, or a waiting shell keeps the caller's pipes open.
        return (f"cd {work} || exit 1; {assignments} setsid nohup {command} "
                f"> {shlex.quote(name)}.log 2>&1 < /dev/null & echo $! > {work}/{shlex.quote(name)}.pid\n"
                f"pid=$(cat {work}/{shlex.quote(name)}.pid)\n"
                # up to five seconds for setsid to hand the process its own session
                f"i=0; while [ $i -lt 100 ]; do "
                f"sid=$(awk '{{print $6}}' /proc/$pid/stat 2>/dev/null); "
                f"[ \"$sid\" = \"$pid\" ] && break; i=$((i+1)); sleep 0.05; done\n"
                f"start=$(awk '{{print $22}}' /proc/$pid/stat 2>/dev/null)\n"
                f"printf '%s %s %s\\n' \"$pid\" \"${{start:-?}}\" \"${{sid:-?}}\" "
                f"> {work}/{shlex.quote(name)}.start")

    def spawn(self, name: str, argv: Sequence[str], *, env: dict[str, str] | None = None,
              max_seconds: int | None = None) -> None:
        """Start a detached service; its pid and identity go to `<work_dir>/<name>.*`.
        Fails when no session leader was recorded."""

        self.sh(self.spawn_script(name, argv, env=env, max_seconds=max_seconds), timeout=60.0)
        identity = self.identity(name)
        if identity is None:
            self.sh(f"rm -f {shlex.quote(f'{self.work_dir}/{name}.pid')}", timeout=30.0, check=False)
            raise HostError(f"{self.name}: the service `{name}` left no session leader to record: "
                            "it ended at once, or it did not get a session of its own. Nothing can "
                            f"tell it from another process later, so the run stops here; "
                            f"see {self.work_dir}/{name}.log")

    def identity_script(self, name: str) -> str:
        """Shell text that reads a service's identity file and prints one word
        for the process it named: `ours` while it is still that process and
        running, `gone` when no such process exists, `reused` when the pid now
        belongs to another process, `zombie` when it has ended and waits to be
        reaped, `unrecorded` when the file says nothing (no file, or no start
        time). It leaves `pid`, `start` and `sid` set for what follows, and
        exits with status 3 on `unrecorded`."""

        pid_file = shlex.quote(f"{self.work_dir}/{name}.pid")
        id_file = shlex.quote(f"{self.work_dir}/{name}.start")
        return (f"if [ ! -f {pid_file} ]; then echo unrecorded; exit 3; fi; "
                f"read pid start sid 2>/dev/null < {id_file}; "
                f"if [ -z \"$pid\" ] || [ -z \"$start\" ] || [ \"$start\" = \"?\" ] || [ -z \"$sid\" ]; "
                f"then echo unrecorded; exit 3; fi; "
                f"now=$(awk '{{print $22}}' /proc/$pid/stat 2>/dev/null); "
                f"proc_state=$(awk '{{print $3}}' /proc/$pid/stat 2>/dev/null); "
                f"if [ -z \"$now\" ]; then state=gone; elif [ \"$now\" != \"$start\" ]; then state=reused; "
                f"elif [ \"$proc_state\" = Z ]; then state=zombie; else state=ours; fi; echo $state")

    def stop_script(self, name: str, signal_name: str = "TERM") -> str:
        """Signal the session of a service started by `spawn`.

        Only the process the run recorded is signalled, and only while it is
        still that process. A service that is gone, or whose pid was handed on
        to another process, is left alone and the script succeeds. A service
        whose identity was never recorded is not signalled: the script fails
        with status 3, so nobody has to guess whether a bare pid is still ours.
        With KILL the script then waits for the session to be empty and fails
        (status 1) while a process of it is still there."""

        # After KILL: wait until no live process is left in the session. Members
        # that outlived their leader are found by the session id and killed too;
        # the pid is never used for that once another process owns it.
        after_kill = ("left=1; i=0; while [ $i -lt 60 ]; do "
                      f"left=$(ps -o pid=,stat= -s \"$sid\" 2>/dev/null | awk '$2 !~ /^Z/{{n++}} END{{print n+0}}'); "
                      "[ \"$left\" = \"0\" ] && break; i=$((i+1)); "
                      f"for p in $(ps -o pid=,stat= -s \"$sid\" 2>/dev/null | awk '$2 !~ /^Z/{{print $1}}'); do "
                      "kill -KILL \"$p\" 2>/dev/null; done; sleep 0.2; done; "
                      "if [ \"$left\" != \"0\" ]; then "
                      "echo \"still running: $(ps -o pid=,args= -s \"$sid\" 2>/dev/null | head -n 5)\"; exit 1; fi")
        return (self.identity_script(name) + "; if [ \"$state\" = unrecorded ]; then exit 3; fi; "
                "if [ \"$state\" = ours ]; then "
                f"kill -{signal_name} -- -\"$sid\" 2>/dev/null; kill -{signal_name} \"$pid\" 2>/dev/null; fi; "
                + (after_kill if signal_name.upper() == "KILL" else "exit 0"))

    def stop(self, name: str, signal_name: str = "TERM") -> None:
        self.sh(self.stop_script(name, signal_name), timeout=60.0, check=False)

    def alive(self, name: str) -> bool:
        """Is the service the run recorded still that process and running? A pid
        that was reused, a process that is gone and a zombie are all `down`."""

        out = self.sh(self.identity_script(name), timeout=30.0, check=False)
        return out.strip() == "ours"

    def identity_read_script(self, name: str) -> str:
        """Reads a service's identity file. A command of its own that always
        answers when the host does (`none` when the file is not there), so a
        host that cannot be reached is an error and not "no identity"."""
        record = shlex.quote(f"{self.work_dir}/{name}.start")
        return f"if [ -f {record} ]; then cat {record}; else echo none; fi"

    def identity(self, name: str) -> dict[str, Any] | None:
        """The recorded identity of a service: pid, start time and the session
        it leads, or None when none was written (no file, or the process did
        not become the leader of its own session)."""

        out = self.sh(self.identity_read_script(name), timeout=30.0).split()
        if len(out) != 3 or not all(part.isdigit() for part in out) or out[0] != out[2]:
            return None
        return {"pid": int(out[0]), "starttime": int(out[1]), "session": int(out[2])}

    def facts_script(self) -> str:
        """CPU model, cores, memory, kernel, a hash of the machine id and whether
        the clock is synchronised. Read-only."""
        return (
            "printf 'cpu_model=%s\\n' \"$(awk -F: '/model name/{print $2; exit}' /proc/cpuinfo | sed 's/^ *//')\"; "
            "printf 'vcpus=%s\\n' \"$(nproc)\"; "
            "printf 'memory_kb=%s\\n' \"$(awk '/^MemTotal:/{print $2}' /proc/meminfo)\"; "
            "printf 'kernel=%s\\n' \"$(uname -r)\"; "
            "printf 'machine_id_sha256=%s\\n' \"$(sha256sum /etc/machine-id 2>/dev/null | cut -c1-16)\"; "
            "printf 'clock_sync=%s\\n' \"$(timedatectl show -p NTPSynchronized --value 2>/dev/null || echo unknown)\"")

    def read_facts(self) -> dict[str, Any]:
        return parse_facts(self.sh(self.facts_script(), timeout=60.0, check=False))

    def clock_offset_ms(self, tries: int = 5) -> dict[str, Any]:
        """This host's clock against the client's, measured from the client.

        The host is asked for its time; the client notes its own time before and
        after. The offset is the host's time minus the middle of the two, and it
        is known only to within half the round trip. The try with the shortest
        round trip is kept.
        """

        best = None
        for _ in range(tries):
            before = time.time_ns()
            out = self.sh("date +%s%N", timeout=30.0, check=False).strip()
            after = time.time_ns()
            if not out.isdigit():
                continue
            round_trip = (after - before) / 1e6
            offset = (int(out) - (before + after) / 2.0) / 1e6
            if best is None or round_trip < best["round_trip_ms"]:
                best = {"offset_ms": round(offset, 1), "uncertainty_ms": round(round_trip / 2.0, 1),
                        "round_trip_ms": round(round_trip, 1),
                        # The client's time at the reading: what a later correction needs.
                        "client_unix_ms": int((before + after) / 2e6)}
        return best or {"offset_ms": None, "uncertainty_ms": None, "round_trip_ms": None,
                        "client_unix_ms": None}

    def preflight_script(self, ports: Sequence[int]) -> str:
        """Facts a host must show before anything is copied to it. Read-only.

        Every probe answers with a value or says that it could not. A count
        needs its tool: the node processes are counted with `ps`, and the
        listening ports with `ss` or `netstat`; when neither is there the
        answer is `unknown`, which is a refusal and not a clean host. Free disk
        is read on the nearest folder that exists above the run's folder, which
        does not exist yet at the first run."""

        work = shlex.quote(self.work_dir)
        tools = " ".join(REQUIRED_TOOLS)
        port_pattern = "|".join(f":{port}$" for port in ports)
        return (
            "printf 'machine_id_sha256=%s\\n' \"$(sha256sum /etc/machine-id 2>/dev/null | cut -c1-16)\"; "
            "if command -v ps >/dev/null 2>&1; then "
            "printf 'node_processes=%s\\n' \"$(ps -eo comm= 2>/dev/null "
            "| awk '$1==\"postfiat-node\"{n++} END{print n+0}')\"; "
            "else printf 'node_processes=unknown\\n'; fi; "
            f"missing=; for tool in {tools}; do command -v $tool >/dev/null 2>&1 || missing=\"$missing $tool\"; done; "
            "printf 'missing_tools=%s\\n' \"${missing:-none}\"; "
            f"if [ -d {work} ] && [ -r {work} ] && [ -x {work} ]; then "
            f"printf 'work_dir_entries=%s\\n' \"$(ls -A {work} 2>/dev/null | wc -l)\"; "
            f"elif [ -d {work} ]; then printf 'work_dir_entries=unreadable\\n'; "
            f"else printf 'work_dir_entries=absent\\n'; fi; "
            f"d=$(dirname {work}); while [ ! -d \"$d\" ]; do p=$(dirname \"$d\"); "
            "[ \"$p\" = \"$d\" ] && break; d=$p; done; "
            "printf 'disk_probe_dir=%s\\n' \"$d\"; "
            "printf 'free_kb=%s\\n' \"$(df -Pk \"$d\" 2>/dev/null | awk 'NR==2{{print $4}}')\"; "
            "if command -v ss >/dev/null 2>&1; then listing=$(ss -Hltn 2>/dev/null); ports_tool=ss; "
            "elif command -v netstat >/dev/null 2>&1; then listing=$(netstat -ltn 2>/dev/null); ports_tool=netstat; "
            "else listing=; ports_tool=none; fi; "
            "printf 'ports_tool=%s\\n' \"$ports_tool\"; "
            "if [ -n \"$listing\" ]; then "
            f"printf 'ports_in_use=%s\\n' \"$(printf '%s\\n' \"$listing\" | awk '{{print $4}}' "
            f"| grep -E -c '{port_pattern}')\"; else printf 'ports_in_use=unknown\\n'; fi"
        )

    def remove_script(self) -> str:
        """Delete this run's folder on the host, and its parent if that is now
        empty. Fails (status 1) while the folder is still there."""

        work = shlex.quote(self.work_dir)
        return (f"rm -rf -- {work} 2>&1; if [ -e {work} ]; then "
                f"echo \"not removed: {self.work_dir}\"; ls -la {work} 2>/dev/null | head -n 5; exit 1; fi; "
                f"rmdir -- $(dirname {work}) 2>/dev/null; true")

    def state(self) -> dict[str, Any]:
        """What `stop RUN` needs to reach this host again from the run folder alone."""

        return {"kind": self.kind, "name": self.name, "address": self.address,
                "work_dir": self.work_dir}


NUMBER_FACTS = ("vcpus", "memory_kb", "node_processes", "work_dir_entries", "free_kb", "ports_in_use")
# A preflight answer that is missing, or not a number where a number is
# expected, is not a clean answer: each of these must have been read.
REQUIRED_PREFLIGHT_FACTS = ("machine_id_sha256", "node_processes", "missing_tools",
                            "work_dir_entries", "free_kb", "ports_in_use")


def parse_facts(text: str) -> dict[str, Any]:
    facts: dict[str, Any] = {}
    for line in text.splitlines():
        key, sep, value = line.partition("=")
        if not sep:
            continue
        value = value.strip()
        if key in NUMBER_FACTS:
            # A probe that could not answer names the word it printed (`unknown`, `unreadable`).
            facts[key] = int(value) if value.lstrip("-").isdigit() else (value or None)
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

    def clock_offset_ms(self, tries: int = 1) -> dict[str, Any]:
        return {"offset_ms": 0.0, "uncertainty_ms": 0.0, "round_trip_ms": 0.0, "client_unix_ms": now_ms()}


@dataclass
class SshHost(Host):
    """A machine reached with the system `ssh` and `scp`.

    The machine's host key is pinned: it comes from the inventory, is written
    to a known-hosts file of the run, and `StrictHostKeyChecking=yes` refuses
    any other key. The login key comes from the operator's SSH agent or the
    inventory's `identity_file` path; no secret is read, written or logged.
    """

    kind = "ssh"
    user: str = "root"
    port: int = 22
    identity_file: str | None = None
    ssh_options: tuple[str, ...] = ()
    known_hosts_file: str | None = None

    # Options every client (ssh, scp and a forward) gets, before the
    # inventory's own. The pinned file of the run is the only place a host key
    # is trusted: the system-wide and the user's known-hosts files, and every
    # ssh config file, are left out, and no connection made outside this run is
    # reused, since a reused connection was checked when it was made, not now.
    PINNING_OPTIONS = ("-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
                       "-o", "GlobalKnownHostsFile=/dev/null",
                       "-o", "ControlMaster=no", "-o", "ControlPath=none",
                       "-o", "ControlPersist=no")
    # What an inventory may not set: each would add a source of trust or a
    # reused connection beside the pin.
    FORBIDDEN_OPTIONS = ("stricthostkeychecking", "userknownhostsfile", "globalknownhostsfile",
                         "knownhostscommand", "hostkeyalias", "controlmaster", "controlpath",
                         "controlpersist", "verifyhostkeydns")

    def _options(self, port_flag: str) -> list[str]:
        options = ["-F", "/dev/null", *self.PINNING_OPTIONS,
                   "-o", f"UserKnownHostsFile={self.known_hosts_file or '/dev/null'}",
                   "-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=15",
                   "-o", "ServerAliveCountMax=3"]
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
        # -p keeps the file mode: a 0600 key file arrives as 0600.
        return ["scp", "-q", "-p", *self._options("-P"), source, destination]

    def tunnel_argv(self, local_port: int, remote_port: int) -> list[str]:
        """A forward from this machine to the validator's RPC, which binds to
        the validator's own loopback only."""

        return ["ssh", "-N", "-o", "ExitOnForwardFailure=yes", *self._options("-p"),
                "-L", f"127.0.0.1:{local_port}:127.0.0.1:{remote_port}", self.target]

    def put(self, local: Path, remote: str, *, timeout: float = 900.0) -> None:
        try:
            result = self.runner(self.scp_argv(str(local), f"{self.target}:{remote}"), timeout=timeout)
        except (subprocess.TimeoutExpired, OSError) as error:
            raise HostError(f"{self.name}: copy of {local} did not finish: {type(error).__name__}") from error
        if result.returncode != 0:
            raise HostError(f"{self.name}: copy of {local} failed: {(result.stderr or '').strip()[-400:]}")

    def get(self, remote: str, local: Path, *, timeout: float = 900.0, check: bool = True) -> bool:
        local.parent.mkdir(parents=True, exist_ok=True)
        try:
            result = self.runner(self.scp_argv(f"{self.target}:{remote}", str(local)), timeout=timeout)
        except (subprocess.TimeoutExpired, OSError) as error:
            if check:
                raise HostError(f"{self.name}: fetch of {remote} did not finish") from error
            return False
        if result.returncode != 0:
            if check:
                raise HostError(f"{self.name}: fetch of {remote} failed: {(result.stderr or '').strip()[-400:]}")
            return False
        return True

    def state(self) -> dict[str, Any]:
        out = super().state()
        out.update({"user": self.user, "port": self.port, "identity_file": self.identity_file,
                    "ssh_options": list(self.ssh_options),
                    "known_hosts_file": self.known_hosts_file})
        return out


def host_from_state(state: dict[str, Any], *, runner: Runner = default_runner) -> Host:
    """Rebuild a host from the `run-state.json` of a run folder."""

    if state["kind"] == "local":
        return LocalHost(name=state["name"], address=state["address"], work_dir=state["work_dir"],
                         runner=runner)
    return SshHost(name=state["name"], address=state["address"], work_dir=state["work_dir"],
                   runner=runner, user=state.get("user", "root"), port=int(state.get("port", 22)),
                   identity_file=state.get("identity_file"),
                   ssh_options=tuple(state.get("ssh_options", ())),
                   known_hosts_file=state.get("known_hosts_file"))


# ---------------------------------------------------------------------------
# The inventory file of MACHINES mode.
# ---------------------------------------------------------------------------

INVENTORY_HOST_KEYS = {"name", "address", "host_key", "machine_id_sha256", "p2p_address",
                       "bind_address", "user", "port", "provider", "place", "cpu_class", "vcpus",
                       "memory_gb"}
INVENTORY_TOP_KEYS = {"schema", "ssh", "remote_dir", "p2p_base_port", "rpc_base_port", "hosts",
                      "note"}
HOST_KEY_TYPES = ("ssh-ed25519", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384",
                  "ecdsa-sha2-nistp521", "ssh-rsa")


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
    seen: dict[str, set[str]] = {"name": set(), "address": set(), "host_key": set()}
    cleaned = []
    for index, host in enumerate(hosts):
        if not isinstance(host, dict):
            raise InventoryError(f"host {index} must be an object")
        entry_address_default = host.get("address", "")   # the peer address validators dial, when not given
        unknown = set(host) - INVENTORY_HOST_KEYS
        if unknown:
            raise InventoryError(f"host {index}: unknown keys {sorted(unknown)}")
        for key in ("name", "address", "host_key"):
            if not isinstance(host.get(key), str) or not host[key].strip():
                raise InventoryError(
                    f"host {index}: `{key}` is required"
                    + (" (the machine's public SSH host key, as `ssh-keyscan` prints it "
                       "without the host name: `ssh-ed25519 AAAA…`)" if key == "host_key" else ""))
        if any(ch.isspace() or ch in "'\"`$;|&<>" for ch in host["name"] + host["address"]):
            raise InventoryError(f"host {index}: name and address must not hold shell characters")
        peer = host.get("p2p_address", entry_address_default)
        if not isinstance(peer, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.:_-]*", peer):
            # It goes into a shell command on every other host: a host name or an address, nothing else.
            raise InventoryError(f"host {index}: `p2p_address` must be a host name or an IP address "
                                 "(letters, digits, dots, colons, hyphens and underscores only)")
        parts = host["host_key"].split()
        if len(parts) != 2 or parts[0] not in HOST_KEY_TYPES or not parts[1].replace(
                "+", "").replace("/", "").replace("=", "").isalnum():
            raise InventoryError(f"host {index}: `host_key` must be `<key type> <base64 key>`")
        for key in ("name", "address", "host_key"):
            if host[key] in seen[key]:
                raise InventoryError(
                    f"host {index}: one validator per machine; this {key.replace('_', ' ')} "
                    "is listed twice")
            seen[key].add(host[key])
        cleaned.append(dict(host))
    ssh = data.get("ssh") or {}
    if not isinstance(ssh, dict) or set(ssh) - {"user", "port", "identity_file", "options"}:
        raise InventoryError("`ssh` may hold user, port, identity_file and options only")
    for option in ssh.get("options", ()):
        if not isinstance(option, str) or "=" not in option:
            raise InventoryError("`ssh.options` are `Name=value` strings")
        keyword = option.split("=")[0].strip().lower()
        if keyword in SshHost.FORBIDDEN_OPTIONS:
            raise InventoryError(
                f"`{option}` is not allowed in `ssh.options`: host keys are trusted from `host_key` "
                "alone and connections are not reused (the simulator sets these itself)")
    remote_dir = data.get("remote_dir", "/var/tmp/postfiat-perfsim")
    if not isinstance(remote_dir, str) or not remote_dir.startswith("/") or remote_dir in ("/", "/var", "/home"):
        raise InventoryError("`remote_dir` must be an absolute folder of its own")
    return Inventory(hosts=tuple(cleaned), ssh=dict(ssh), remote_dir=remote_dir,
                     p2p_base_port=int(data.get("p2p_base_port", 26600)),
                     rpc_base_port=int(data.get("rpc_base_port", 27650)))


def load_inventory(path: Path) -> Inventory:
    return parse_inventory(json.loads(Path(path).read_text()))


def known_hosts_text(inventory: Inventory, count: int) -> str:
    """The pinned host keys of the first `count` hosts, as a known-hosts file."""

    lines = []
    for entry in inventory.first(count):
        port = int(entry.get("port", inventory.ssh.get("port", 22)))
        host = entry["address"] if port == 22 else f"[{entry['address']}]:{port}"
        lines.append(f"{host} {entry['host_key']}")
    return "\n".join(lines) + "\n"


def ssh_hosts(inventory: Inventory, count: int, run_id: str, *, runner: Runner = default_runner,
              known_hosts_file: str | None = None) -> list[SshHost]:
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
                   "expected_machine_id_sha256": entry.get("machine_id_sha256"),
                   "p2p_address": entry.get("p2p_address", entry["address"])},
            runner=runner,
            user=entry.get("user", inventory.ssh.get("user", "root")),
            port=int(entry.get("port", inventory.ssh.get("port", 22))),
            identity_file=inventory.ssh.get("identity_file"),
            ssh_options=tuple(inventory.ssh.get("options", ())),
            known_hosts_file=known_hosts_file,
        ))
    return hosts


def preflight_problems(hosts: Sequence[Host], facts: Sequence[dict[str, Any]], *,
                       min_free_kb: int = 2_000_000) -> list[str]:
    """Why a set of hosts may not be used. Empty when every host is a distinct,
    reachable, empty machine with what a run needs, and the machine the
    inventory expects.

    Every probe must have answered. A fact that is missing, or that says it
    could not be read, is a refusal: a host on which nothing could be read is
    not a clean host."""

    problems = []
    seen: dict[str, str] = {}
    for host, fact in zip(hosts, facts):
        if not isinstance(fact, dict) or not fact.get("machine_id_sha256"):
            problems.append(f"{host.name} ({host.address}): not reachable, or it has no machine id")
            continue
        unread = [name for name in REQUIRED_PREFLIGHT_FACTS if fact.get(name) is None]
        if unread:
            problems.append(f"{host.name}: the preflight could not read {', '.join(unread)} "
                            "(a probe that did not answer is not a clean answer)")
        machine = fact["machine_id_sha256"]
        if machine in seen:
            problems.append(f"{host.name} and {seen[machine]} are the same machine "
                            f"(machine id hash {machine}): one validator per machine")
        seen.setdefault(machine, host.name)
        expected = host.facts.get("expected_machine_id_sha256")
        if expected and expected != machine:
            problems.append(f"{host.name}: this is not the machine the inventory names "
                            f"(machine id hash {machine}, expected {expected})")
        running = fact.get("node_processes")
        if running == "unknown":
            problems.append(f"{host.name}: the postfiat-node processes there could not be counted (no ps)")
        elif isinstance(running, int) and running > 0:
            problems.append(f"{host.name}: {running} postfiat-node process(es) "
                            "already run there; the simulator only uses machines that run none")
        if fact.get("missing_tools") and fact["missing_tools"] != "none":
            problems.append(f"{host.name}: missing tools: {fact['missing_tools']}")
        entries = fact.get("work_dir_entries")
        if isinstance(entries, int) and entries > 0:
            problems.append(f"{host.name}: the run's folder {host.work_dir} is not empty")
        elif entries == "unreadable":
            problems.append(f"{host.name}: the run's folder {host.work_dir} cannot be read")
        ports = fact.get("ports_in_use")
        if ports == "unknown":
            problems.append(f"{host.name}: no tool there lists the listening ports (ss or netstat), "
                            "so the run's ports cannot be checked")
        elif isinstance(ports, int) and ports > 0:
            problems.append(f"{host.name}: a port the run needs is already in use")
        if fact.get("free_kb") is not None and fact["free_kb"] < min_free_kb:
            problems.append(f"{host.name}: {fact['free_kb']} KB free, {min_free_kb} needed")
    return problems
