"""Where a validator runs: this machine, or a machine reached over SSH.

Both kinds run the same shell text, so LOCAL mode exercises every command
MACHINES mode sends. Only the wrapping (`ssh`, `scp`) differs, and that part is
covered by unit tests with a recording runner.
"""

from __future__ import annotations

import json
import re
import secrets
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
    owner_token: str = field(default_factory=lambda: secrets.token_hex(12))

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

    def service_owner_tag(self, name: str, *, owner_token: str | None = None) -> str:
        """Unique per-run, per-host, per-service ownership marker carried in the
        service's environment so stop/recovery can prove a process belongs to
        this exact run even after path reuse, PID reuse, or session reuse."""

        token = owner_token if owner_token is not None else self.owner_token
        if not isinstance(token, str) or not token.strip():
            raise HostError(f"{self.name}: refusing to identify service `{name}` without an owner_token")
        return f"{token}:{self.work_dir}:{name}"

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
        process), the session it leads, the host's `/proc/sys/kernel/random/boot_id`,
        and this run's `owner_token`. Every spawned process also inherits
        `POSTFIAT_PERFSIM_OWNER=<owner_token>:<work_dir>:<name>` in its environment.
        A later `stop` verifies boot_id, start time, session and ownership marker
        immediately before every signal: a pid, session or path handed on to
        another process is never signalled. When the process does not become the
        leader of its own session, no identity is written and the run fails at `spawn`.
        """

        token = self.owner_token
        if not isinstance(token, str) or not token.strip():
            raise HostError(f"{self.name}: refusing to spawn `{name}` without an owner_token")
        full_env = {"POSTFIAT_PERFSIM_OWNER": self.service_owner_tag(name, owner_token=token), **(env or {})}
        assignments = " ".join(f"{key}={shlex.quote(value)}" for key, value in full_env.items())
        command = " ".join(shlex.quote(part) for part in argv)
        if max_seconds:
            command = f"timeout -k 30 {int(max_seconds)} {command}"
        work = shlex.quote(self.work_dir)
        tok = shlex.quote(token)
        # `;` and not `&&`: the background job must be the service alone, with
        # its own redirections, or a waiting shell keeps the caller's pipes open.
        return (f"cd {work} || exit 1; {assignments} setsid nohup {command} "
                f"> {shlex.quote(name)}.log 2>&1 < /dev/null & echo $! > {work}/{shlex.quote(name)}.pid\n"
                f"pid=$(cat {work}/{shlex.quote(name)}.pid)\n"
                # up to five seconds for setsid to hand the process its own session
                f"i=0; while [ $i -lt 100 ]; do "
                f"sid=$(awk '{{sub(/^.*\\) /, \"\"); print $4}}' /proc/$pid/stat 2>/dev/null); "
                f"[ \"$sid\" = \"$pid\" ] && break; i=$((i+1)); sleep 0.05; done\n"
                f"start=$(awk '{{sub(/^.*\\) /, \"\"); print $20}}' /proc/$pid/stat 2>/dev/null)\n"
                f"boot_id=$(cat /proc/sys/kernel/random/boot_id 2>/dev/null)\n"
                f"printf '%s %s %s %s %s\\n' \"$pid\" \"${{start:-?}}\" \"${{sid:-?}}\" \"${{boot_id:-?}}\" {tok} "
                f"> {work}/{shlex.quote(name)}.start")

    def spawn(self, name: str, argv: Sequence[str], *, env: dict[str, str] | None = None,
              max_seconds: int | None = None) -> dict[str, Any]:
        """Start a detached service; its pid and identity go to `<work_dir>/<name>.*`.
        Fails when no session leader was recorded."""

        self.sh(self.spawn_script(name, argv, env=env, max_seconds=max_seconds), timeout=60.0)
        identity = self.identity(name)
        if identity is None:
            self.sh(f"rm -f {shlex.quote(f'{self.work_dir}/{name}.pid')} "
                    f"{shlex.quote(f'{self.work_dir}/{name}.start')}", timeout=30.0, check=False)
            raise HostError(f"{self.name}: the service `{name}` left no session leader to record: "
                            "it ended at once, or it did not get a session of its own. Nothing can "
                            f"tell it from another process later, so the run stops here; "
                            f"see {self.work_dir}/{name}.log")
        return identity

    def _owner_check_fn(self, name: str, *, owner_token: str | None = None) -> str:
        """Bash helper `_perfsim_is_ours <pid>` that verifies immediately before
        any signal that the host has not rebooted (`$cur_boot = $boot_id`), and
        that `<pid>` is a live member of this run's session `$sid`, started at
        or after `$start` (and at exactly `$start` if it is `$pid`), and carries
        this run+service's exact `POSTFIAT_PERFSIM_OWNER` env marker."""

        owner = shlex.quote(self.service_owner_tag(name, owner_token=owner_token))
        return (
            f"owner={owner}; "
            "_perfsim_has_owner() { "
            "local _p=$1 _kv; [ -r \"/proc/$_p/environ\" ] || return 1; "
            "while IFS= read -r -d '' _kv; do "
            "[ \"$_kv\" = \"POSTFIAT_PERFSIM_OWNER=$owner\" ] && return 0; "
            "done < \"/proc/$_p/environ\" 2>/dev/null; return 1; }; "
            "_perfsim_is_ours() { "
            "local _p=$1 _st _psid _pstart _cb; "
            "_cb=$(cat /proc/sys/kernel/random/boot_id 2>/dev/null); "
            "[ -n \"$_cb\" ] && [ \"$_cb\" = \"$boot_id\" ] || return 1; "
            "read _st _psid _pstart < <(awk '{sub(/^.*\\) /, \"\"); print $1, $4, $20}' \"/proc/$_p/stat\" 2>/dev/null); "
            "[ -n \"$_pstart\" ] && [ \"$_st\" != Z ] && [ \"$_psid\" = \"$sid\" ] || return 1; "
            "if [ \"$_p\" = \"$pid\" ]; then [ \"$_pstart\" = \"$start\" ] || return 1; "
            "else [ \"$_pstart\" -ge \"$start\" ] 2>/dev/null || return 1; fi; "
            "_perfsim_has_owner \"$_p\"; }"
        )

    def identity_script(self, name: str, *, allow_absent: bool = False,
                        expected_identity: dict[str, Any] | None = None,
                        owner_token: str | None = None) -> str:
        """Shell text that checks a service's process identity against saved
        run tokens and prints one word:
        - `ours`: still our exact process (boot_id, pid, starttime, session, and
          `POSTFIAT_PERFSIM_OWNER` all match) and running;
        - `gone`: no live process has that pid;
        - `rebooted`: host `boot_id` changed since launch (old process is gone);
        - `reused`: pid now belongs to a different process (starttime or session differs);
        - `zombie`: our process ended and waits to be reaped;
        - `unverified`: a live process matches the exact saved `(boot_id, pid, starttime, sid)`
          yet lacks a verifiable `POSTFIAT_PERFSIM_OWNER` marker (exits 5; never called stopped!);
        - `wrong_owner`: `<work_dir>` or `<name>.start` belongs to another run (exits 4);
        - `unrecorded`: no valid identity on record (exits 3);
        - `absent`: when `allow_absent` is True, our run's folder has no `.pid`/`.start`.

        When `expected_identity` is provided (from `Chain.identities` or
        `run-state.json`), the saved `(pid, starttime, session, boot_id, owner_token)`
        are bound directly without trusting whatever `.start` file currently sits
        at `<work_dir>`."""

        token = owner_token if owner_token is not None else self.owner_token
        if not isinstance(token, str) or not token.strip():
            raise HostError(f"{self.name}: refusing identity check for `{name}` without an owner_token")
        tok = shlex.quote(token)
        probe_tail = (
            self._owner_check_fn(name, owner_token=token) + "; "
            "cur_boot=$(cat /proc/sys/kernel/random/boot_id 2>/dev/null); "
            "if [ -z \"$cur_boot\" ]; then state=unverified; echo unverified; exit 5; fi; "
            "if [ \"$cur_boot\" != \"$boot_id\" ]; then state=rebooted; echo rebooted; "
            "else "
            "read proc_state proc_sid now < <(awk '{sub(/^.*\\) /, \"\"); print $1, $4, $20}' \"/proc/$pid/stat\" 2>/dev/null); "
            "if [ -z \"$now\" ]; then state=gone; "
            "elif [ \"$now\" != \"$start\" ] || [ \"$proc_sid\" != \"$sid\" ]; then state=reused; "
            "elif [ \"$proc_state\" = Z ]; then state=zombie; "
            "elif _perfsim_has_owner \"$pid\"; then state=ours; "
            "else state=unverified; fi; echo $state; fi"
        )
        if expected_identity is not None:
            saved_tok = expected_identity.get("owner_token")
            if saved_tok is not None and saved_tok != token:
                raise HostError(f"{self.name}: saved identity token for `{name}` does not match run owner_token")
            pid = expected_identity.get("pid")
            start = expected_identity.get("starttime")
            sid = expected_identity.get("session")
            boot_id = expected_identity.get("boot_id")
            if pid is None or start is None or sid is None or not isinstance(boot_id, str) or not boot_id.strip():
                raise HostError(f"{self.name}: saved identity for `{name}` is incomplete: {expected_identity}")
            if str(pid) != str(sid):
                raise HostError(f"{self.name}: saved identity for `{name}` is not a session leader: {expected_identity}")
            bind = (
                f"pid={shlex.quote(str(pid))}; start={shlex.quote(str(start))}; "
                f"sid={shlex.quote(str(sid))}; boot_id={shlex.quote(boot_id)}; "
            )
            return bind + probe_tail

        work = shlex.quote(self.work_dir)
        pid_file = shlex.quote(f"{self.work_dir}/{name}.pid")
        id_file = shlex.quote(f"{self.work_dir}/{name}.start")
        owner_file = shlex.quote(f"{self.work_dir}/.perfsim-owner")
        dir_owner_guard = (
            f"if [ -L {work} ]; then echo wrong_owner; exit 4; fi; "
            f"if [ -e {owner_file} ] || [ -L {owner_file} ]; then "
            f"if [ -L {owner_file} ] || [ ! -f {owner_file} ] || "
            f"[ \"$(cat {owner_file} 2>/dev/null)\" != {tok} ]; then echo wrong_owner; exit 4; fi; fi; "
        )
        absent_guard = (f"if [ ! -e {work} ] || ( [ ! -f {pid_file} ] && [ ! -f {id_file} ] ); "
                        "then echo absent; state=absent; else " if allow_absent else "")
        absent_close = "; fi" if allow_absent else ""
        body = (f"if [ ! -f {pid_file} ] || [ ! -f {id_file} ] || [ -L {id_file} ]; then echo unrecorded; exit 3; fi; "
                f"read pid start sid boot_id file_tok 2>/dev/null < {id_file}; "
                "case \"$pid:$start:$sid\" in *[!0-9:]*|\"\"|*::*) echo unrecorded; exit 3;; esac; "
                "if [ -z \"$pid\" ] || [ -z \"$start\" ] || [ -z \"$sid\" ] || [ \"$pid\" != \"$sid\" ] "
                "|| [ -z \"$boot_id\" ] || [ \"$boot_id\" = \"?\" ]; "
                "then echo unrecorded; exit 3; fi; "
                f"if [ \"$file_tok\" != {tok} ]; then echo wrong_owner; exit 4; fi; "
                + probe_tail)
        return dir_owner_guard + absent_guard + body + absent_close

    def stop_script(self, name: str, signal_name: str = "TERM", *, allow_absent: bool = False,
                    expected_identity: dict[str, Any] | None = None,
                    owner_token: str | None = None) -> str:
        """Signal the session of a service started by `spawn`.

        Only processes provably owned by this exact run and service are
        signalled, with boot_id, start-time, session and ownership re-checked
        immediately before every signal. A service whose pid was genuinely
        reassigned (`reused`) or whose host rebooted (`rebooted`) exits 0
        immediately without scanning or signalling. A live process at the exact
        saved `(boot_id, pid, starttime, sid)` without a verifiable owner marker
        exits 5 (`unverified`) without signalling and NEVER claims stopped.
        Wrong owner exits 4; unrecorded exits 3. With KILL the script waits
        until no verified member of this service's session remains and fails
        (status 1) if any survives."""

        sig = signal_name.upper()
        signal_verified = (
            "if [ \"$state\" = ours ] && _perfsim_is_ours \"$pid\"; then "
            f"kill -{sig} -- -\"$sid\" 2>/dev/null; "
            f"_perfsim_is_ours \"$pid\" && kill -{sig} \"$pid\" 2>/dev/null; fi; "
            "for p in $(ps -o pid= -s \"$sid\" 2>/dev/null); do "
            f"_perfsim_is_ours \"$p\" && kill -{sig} \"$p\" 2>/dev/null; done"
        )
        after_kill = (
            "left=1; i=0; while [ $i -lt 60 ]; do "
            "survivors=\"\"; "
            "for p in $(ps -o pid= -s \"$sid\" 2>/dev/null); do "
            "_perfsim_is_ours \"$p\" && survivors=\"$survivors $p\"; done; "
            "if [ -z \"$survivors\" ]; then left=0; break; fi; "
            "i=$((i+1)); "
            "for p in $survivors; do _perfsim_is_ours \"$p\" && kill -KILL \"$p\" 2>/dev/null; done; "
            "sleep 0.2; done; "
            "if [ \"$left\" != \"0\" ]; then "
            "echo \"still running: $(ps -o pid=,args= -p $(echo $survivors | tr ' ' ',') 2>/dev/null | head -n 5)\"; "
            "exit 1; fi"
        )
        return (self.identity_script(name, allow_absent=allow_absent,
                                     expected_identity=expected_identity, owner_token=owner_token)
                + "; if [ \"$state\" = unrecorded ]; then exit 3; fi; "
                "if [ \"$state\" = wrong_owner ]; then exit 4; fi; "
                "if [ \"$state\" = unverified ]; then exit 5; fi; "
                "if [ \"$state\" = reused ] || [ \"$state\" = absent ] || [ \"$state\" = rebooted ]; then exit 0; fi; "
                + signal_verified + "; "
                + (after_kill if sig == "KILL" else "exit 0"))

    def stop(self, name: str, signal_name: str = "TERM", *,
             expected_identity: dict[str, Any] | None = None,
             owner_token: str | None = None) -> None:
        self.sh(self.stop_script(name, signal_name, expected_identity=expected_identity,
                                 owner_token=owner_token), timeout=60.0, check=False)

    def alive(self, name: str, *, expected_identity: dict[str, Any] | None = None,
              owner_token: str | None = None) -> bool:
        """Is the service the run recorded still that exact process and running?
        A pid that was reused, a rebooted host, a gone process, a zombie, or an
        unverified process are all `False`."""

        out = self.sh(self.identity_script(name, expected_identity=expected_identity,
                                           owner_token=owner_token), timeout=30.0, check=False)
        return out.strip() == "ours"

    def identity_read_script(self, name: str) -> str:
        """Reads a service's identity file. A command of its own that always
        answers when the host does (`none` when the file is not there), so a
        host that cannot be reached is an error and not "no identity"."""
        record = shlex.quote(f"{self.work_dir}/{name}.start")
        return f"if [ -f {record} ]; then cat {record}; else echo none; fi"

    def identity(self, name: str) -> dict[str, Any] | None:
        """The recorded identity of a service: pid, start time, session it
        leads, host boot_id, and run owner_token; or None when none was written
        or the token does not match this host's owner_token."""

        out = self.sh(self.identity_read_script(name), timeout=30.0).split()
        if len(out) != 5 or not all(part.isdigit() for part in out[:3]) or out[0] != out[2]:
            return None
        boot_id, file_tok = out[3], out[4]
        if not boot_id or boot_id == "?" or file_tok != self.owner_token:
            return None
        return {"pid": int(out[0]), "starttime": int(out[1]), "session": int(out[2]),
                "boot_id": boot_id, "owner_token": file_tok}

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

    def read_facts(self, *, check: bool = False) -> dict[str, Any]:
        return parse_facts(self.sh(self.facts_script(), timeout=60.0, check=check))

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
            "if mid_out=$(sha256sum /etc/machine-id 2>/dev/null); then "
            "printf 'machine_id_sha256=%s\\n' \"$(printf '%s' \"$mid_out\" | cut -c1-16)\"; "
            "else printf 'machine_id_sha256=\\n'; fi; "
            "if command -v ps >/dev/null 2>&1 && ps_out=$(ps -eo comm= 2>/dev/null); then "
            "printf 'node_processes=%s\\n' \"$(printf '%s\\n' \"$ps_out\" "
            "| awk '$1==\"postfiat-node\"{n++} END{print n+0}')\"; "
            "else printf 'node_processes=unknown\\n'; fi; "
            f"missing=; for tool in {tools}; do command -v $tool >/dev/null 2>&1 || missing=\"$missing $tool\"; done; "
            "printf 'missing_tools=%s\\n' \"${missing:-none}\"; "
            f"if [ -e {work} ] || [ -L {work} ]; then "
            f"if [ -d {work} ] && [ -r {work} ] && [ -x {work} ] && ls_out=$(ls -A {work} 2>/dev/null); then "
            "if [ -z \"$ls_out\" ]; then printf 'work_dir_entries=0\\n'; "
            "else printf 'work_dir_entries=%s\\n' \"$(printf '%s\\n' \"$ls_out\" | wc -l)\"; fi; "
            "else printf 'work_dir_entries=unreadable\\n'; fi; "
            "else printf 'work_dir_entries=absent\\n'; fi; "
            f"d=$(dirname {work}); while [ ! -d \"$d\" ]; do p=$(dirname \"$d\"); "
            "[ \"$p\" = \"$d\" ] && break; d=$p; done; "
            "printf 'disk_probe_dir=%s\\n' \"$d\"; "
            "if df_out=$(df -Pk \"$d\" 2>/dev/null); then "
            "printf 'free_kb=%s\\n' \"$(printf '%s\\n' \"$df_out\" | awk 'NR==2{print $4}')\"; "
            "else printf 'free_kb=unknown\\n'; fi; "
            "ports_ok=0; listing=; "
            "if command -v ss >/dev/null 2>&1; then ports_tool=ss; "
            "if listing=$(ss -Hltn 2>/dev/null); then ports_ok=1; fi; "
            "elif command -v netstat >/dev/null 2>&1; then ports_tool=netstat; "
            "if listing=$(netstat -ltn 2>/dev/null); then ports_ok=1; fi; "
            "else ports_tool=none; fi; "
            "printf 'ports_tool=%s\\n' \"$ports_tool\"; "
            "if [ \"$ports_ok\" = 1 ]; then "
            f"pcount=$(printf '%s\\n' \"$listing\" | awk '{{print $4}}' | grep -E -c '{port_pattern}'; rc=$?; "
            "[ $rc -le 1 ] || echo unknown); "
            "case \"$pcount\" in ''|*[!0-9]*) printf 'ports_in_use=unknown\\n';; "
            "*) printf 'ports_in_use=%s\\n' \"$pcount\";; esac; "
            "else printf 'ports_in_use=unknown\\n'; fi"
        )

    def remove_script(self, *, owner_token: str | None = None) -> str:
        """Delete this run's folder on the host, and its parent ONLY if this
        run created that parent (marked by `<work>/.perfsim-created-parent`)
        and it is now empty. ALWAYS verifies `<work>` is a real directory (never
        a symlink) whose non-symlink `<work>/.perfsim-owner` matches the saved
        `owner_token` before touching anything. Fails (status 1) while the
        folder is still there."""

        token = owner_token if owner_token is not None else self.owner_token
        if not isinstance(token, str) or not token.strip():
            raise HostError(f"{self.name}: refusing to build remove_script without an owner_token")
        work = shlex.quote(self.work_dir)
        tok = shlex.quote(token)
        owner_guard = (
            f"if [ ! -e {work} ] && [ ! -L {work} ]; then exit 0; fi; "
            f"if [ -L {work} ] || [ ! -d {work} ]; then "
            f"echo \"refusing non-directory or symlink: {self.work_dir}\"; exit 4; fi; "
            f"if [ -L {work}/.perfsim-owner ] || [ ! -f {work}/.perfsim-owner ] || "
            f"[ \"$(cat {work}/.perfsim-owner 2>/dev/null)\" != {tok} ]; then "
            f"echo \"not owned by this run: {self.work_dir}\"; exit 4; fi; "
        )
        return (owner_guard
                + f"rm_parent=0; [ ! -L {work}/.perfsim-created-parent ] && [ -f {work}/.perfsim-created-parent ] && rm_parent=1; "
                + f"shopt -s dotglob nullglob; "
                + f"for _e in {work}/*; do _b=${{_e##*/}}; "
                + "[ \"$_b\" = .perfsim-owner ] || [ \"$_b\" = .perfsim-created-parent ] && continue; "
                + "rm -rf -- \"$_e\" 2>&1; done; "
                + f"_left=0; for _e in {work}/*; do _b=${{_e##*/}}; "
                + "[ \"$_b\" = .perfsim-owner ] || [ \"$_b\" = .perfsim-created-parent ] && continue; "
                + "_left=1; break; done; "
                + f"if [ \"$_left\" = 0 ]; then rm -rf -- {work} 2>&1; fi; "
                + f"if [ -e {work} ] || [ -L {work} ]; then "
                + f"echo \"not removed: {self.work_dir}\"; ls -la {work} 2>/dev/null | head -n 5; exit 1; fi; "
                + f"if [ \"$rm_parent\" = 1 ]; then rmdir -- $(dirname {work}) 2>/dev/null; fi; true")

    def state(self) -> dict[str, Any]:
        """What `stop RUN` needs to reach this host again from the run folder alone."""

        return {"kind": self.kind, "name": self.name, "address": self.address,
                "work_dir": self.work_dir, "owner_token": self.owner_token}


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

    def tunnel_argv(self, local_port: int | str, remote_port: int) -> list[str]:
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


def host_from_state(state: dict[str, Any], *, runner: Runner = default_runner,
                    owner_token: str | None = None) -> Host:
    """Rebuild a host from the `run-state.json` of a run folder."""

    token = owner_token if owner_token is not None else state.get("owner_token")
    extra: dict[str, Any] = {"owner_token": token} if isinstance(token, str) and token.strip() else {}
    if state["kind"] == "local":
        return LocalHost(name=state["name"], address=state["address"], work_dir=state["work_dir"],
                         runner=runner, **extra)
    return SshHost(name=state["name"], address=state["address"], work_dir=state["work_dir"],
                   runner=runner, user=state.get("user", "root"), port=int(state.get("port", 22)),
                   identity_file=state.get("identity_file"),
                   ssh_options=tuple(state.get("ssh_options", ())),
                   known_hosts_file=state.get("known_hosts_file"), **extra)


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
        if running == "unknown" or (running is not None and (not isinstance(running, int) or running < 0)):
            problems.append(f"{host.name}: the postfiat-node processes there could not be counted "
                            f"({running})")
        elif isinstance(running, int) and running > 0:
            problems.append(f"{host.name}: {running} postfiat-node process(es) "
                            "already run there; the simulator only uses machines that run none")
        if fact.get("missing_tools") and fact["missing_tools"] != "none":
            problems.append(f"{host.name}: missing tools: {fact['missing_tools']}")
        entries = fact.get("work_dir_entries")
        if entries is not None and entries != "absent":
            if isinstance(entries, int) and entries > 0:
                problems.append(f"{host.name}: the run's folder {host.work_dir} is not empty")
            elif entries == 0:
                problems.append(f"{host.name}: the run's folder {host.work_dir} already exists "
                                "(empty); a run must create its folder exclusively")
            elif entries == "unreadable":
                problems.append(f"{host.name}: the run's folder {host.work_dir} cannot be read")
            else:
                problems.append(f"{host.name}: the run's folder {host.work_dir} probe returned "
                                f"`{entries}` instead of absent")
        ports = fact.get("ports_in_use")
        if ports == "unknown" or (ports is not None and (not isinstance(ports, int) or ports < 0)):
            problems.append(f"{host.name}: no tool there lists the listening ports (ss or netstat), "
                            "so the run's ports cannot be checked")
        elif isinstance(ports, int) and ports > 0:
            problems.append(f"{host.name}: a port the run needs is already in use")
        free_kb = fact.get("free_kb")
        if free_kb is not None:
            if not isinstance(free_kb, int) or free_kb < 0:
                problems.append(f"{host.name}: free disk space could not be read ({free_kb})")
            elif free_kb < min_free_kb:
                problems.append(f"{host.name}: {free_kb} KB free, {min_free_kb} needed")
    return problems
