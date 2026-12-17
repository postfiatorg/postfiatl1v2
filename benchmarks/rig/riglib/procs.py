"""Start and stop the rig's own processes. Nothing here finds a process by name."""

from __future__ import annotations

import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

from . import network
from .network import RigError

PORT_REGISTRY = Path.home() / ".local" / "state" / "perf-rig" / "local-ports.json"

HOLDER = "import signal\nwhile True:\n    signal.pause()\n"


def start_time(pid):
    """Kernel start tick of a process, or None when it is gone. Tells a reused PID apart."""
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return None
    return int(stat.rsplit(")", 1)[1].split()[19])


def start_group():
    """A new process group led by an idle holder. Every service joins it.

    The group stays in the caller's session: a process may only join a group
    of its own session.
    """
    holder = subprocess.Popen(
        [sys.executable, "-c", HOLDER], process_group=0, env=network.safe_env(),
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    return {"pgid": holder.pid, "holder_pid": holder.pid, "holder_start": start_time(holder.pid)}


def spawn(group, name, command, env, log_dir, cwd=None):
    """Start one long-running service inside the rig's group. Returns its record."""
    log_dir = Path(log_dir)
    log_dir.mkdir(parents=True, exist_ok=True)
    with open(log_dir / f"{name}.stdout.log", "ab") as out, \
            open(log_dir / f"{name}.stderr.log", "ab") as err:
        process = subprocess.Popen(
            [str(part) for part in command], env=network.safe_env(env), cwd=cwd,
            stdin=subprocess.DEVNULL, stdout=out, stderr=err, process_group=group["pgid"],
        )
    return {"name": name, "pid": process.pid, "start": start_time(process.pid)}


def checked(record):
    """A process record the rig may act on: a PID and the start tick it was recorded with."""
    if (not isinstance(record, dict) or type(record.get("pid")) is not int or record["pid"] <= 1
            or type(record.get("start")) is not int):
        raise RigError("incomplete process record; refusing to signal anything")
    return record


def alive(record):
    checked(record)
    return start_time(record["pid"]) == record["start"]


def process_group(pid):
    """The process group of a PID as /proc reports it, or None when it is gone."""
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return None
    return int(stat.rsplit(")", 1)[1].split()[2])


def send(record, signum, group=None):
    """Signal exactly the recorded process, through a pidfd.

    The pidfd is opened first and pins the process; its start tick (and, when
    `group` is given, its process group) is checked after that, so a PID reused
    in between cannot be hit. There is no signalling by number: if a pidfd
    cannot be had, nothing is sent and the caller is told.

    Returns "sent", "gone", or "skipped".
    """
    checked(record)
    try:
        handle = os.pidfd_open(record["pid"])
    except ProcessLookupError:
        return "gone"
    except (AttributeError, OSError):
        return "skipped"
    try:
        if start_time(record["pid"]) != record["start"]:
            return "gone"
        if group is not None and process_group(record["pid"]) != group:
            return "gone"
        signal.pidfd_send_signal(handle, signum)
        return "sent"
    except ProcessLookupError:
        return "gone"
    finally:
        os.close(handle)


def stop_one(record, seconds=20):
    """Stop one recorded service, checking it is still the process the rig started.
    Returns True only when the process is confirmed gone."""
    outcome = send(record, signal.SIGTERM)
    if outcome != "sent":
        return outcome == "gone"
    deadline = time.monotonic() + seconds
    while alive(record) and time.monotonic() < deadline:
        reap(record["pid"])
        time.sleep(0.1)
    if send(record, signal.SIGKILL) == "sent":
        deadline = time.monotonic() + 5
        while alive(record) and time.monotonic() < deadline:
            reap(record["pid"])
            time.sleep(0.05)
    return not alive(record)  # confirmed gone, or not


def reap(pid):
    try:
        os.waitpid(pid, os.WNOHANG)
    except (ChildProcessError, OSError):
        pass


def group_members(pgid):
    """PIDs whose process group is `pgid`, read from /proc."""
    members = []
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                stat = (entry / "stat").read_text()
            except OSError:
                continue
            if int(stat.rsplit(")", 1)[1].split()[2]) == pgid:
                members.append(int(entry.name))
    return members


def checked_group(group):
    if (not isinstance(group, dict) or any(type(group.get(key)) is not int for key in
                                           ("pgid", "holder_pid", "holder_start"))
            or group["pgid"] <= 1 or group["pgid"] != group["holder_pid"]):
        raise RigError("incomplete process group record; refusing to signal anything")
    return group


def stop_group(group, seconds=30, report=print):
    """Stop the recorded group, and only it. Returns (processes signalled, PIDs skipped).

    The group is touched only while its recorded holder is alive, is the process
    the rig started, and still leads that group. Each member is signalled through
    its own pidfd, after checking it is the same process and still in the group.
    A member whose pidfd cannot be opened is skipped and reported.
    """
    pgid = checked_group(group)["pgid"]
    holder = {"pid": group["holder_pid"], "start": group["holder_start"]}
    if not alive(holder):
        if group_members(pgid):
            raise RigError("the recorded group leader is gone; refusing to signal its group id")
        return 0, []
    if process_group(group["holder_pid"]) != pgid:
        raise RigError("the recorded holder no longer leads the recorded group")
    signalled, skipped = set(), set()

    def others():
        return [pid for pid in group_members(pgid) if pid != group["holder_pid"]]

    # The holder goes last: while it lives, the group id cannot pass to a stranger.
    for signum, wait in ((signal.SIGTERM, seconds), (signal.SIGKILL, 10)):
        for pid in others():
            start = start_time(pid)
            if start is None:
                continue
            outcome = send({"pid": pid, "start": start}, signum, group=pgid)
            if outcome == "sent":
                signalled.add(pid)
            elif outcome == "skipped":
                skipped.add(pid)
        deadline = time.monotonic() + wait
        while others() and time.monotonic() < deadline:
            for pid in signalled:
                reap(pid)
            time.sleep(0.2)
        if not others():
            break
    left = sorted(set(others()) | (skipped & set(group_members(pgid))))
    if left:
        report(f"rig: could not stop processes {left} of group {pgid}; they may still run")
        return len(signalled), left
    if not stop_one(holder, seconds=5) or alive(holder):
        report(f"rig: could not stop the group holder {holder['pid']}; it may still run")
        return len(signalled), [holder["pid"]]
    return len(signalled) + 1, []


def reserve_ports(count, group, registry=PORT_REGISTRY, probe=network.loopback_port_free):
    """Pick a free block of loopback ports and record it against the group's holder.

    Two networks started at the same moment would otherwise both find the same
    block free. The record is dropped once its holder is gone.
    """
    import fcntl
    registry = Path(registry)
    registry.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    with open(registry, "a+") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX)
        handle.seek(0)
        text = handle.read()
        held = [entry for entry in (json.loads(text) if text.strip() else [])
                if start_time(entry["pid"]) == entry["start"]]
        ranges = [range(entry["base"], entry["base"] + network.PORT_BLOCK) for entry in held]
        ports = network.spread_ports(
            count, lambda port: not any(port in block for block in ranges) and probe(port))
        held.append({"base": ports["base"], "pid": group["holder_pid"], "start": group["holder_start"]})
        handle.seek(0)
        handle.truncate()
        handle.write(json.dumps(held) + "\n")
    return ports
