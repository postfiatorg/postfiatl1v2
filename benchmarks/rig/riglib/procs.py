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
        [sys.executable, "-c", HOLDER], process_group=0,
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
            [str(part) for part in command], env={**os.environ, **env}, cwd=cwd,
            stdin=subprocess.DEVNULL, stdout=out, stderr=err, process_group=group["pgid"],
        )
    return {"name": name, "pid": process.pid, "start": start_time(process.pid)}


def alive(record):
    return record["start"] is not None and start_time(record["pid"]) == record["start"]


def stop_one(record, seconds=20):
    """Stop one recorded service by PID, checking it is still the process the rig started."""
    if not alive(record):
        return
    os.kill(record["pid"], signal.SIGTERM)
    deadline = time.monotonic() + seconds
    while alive(record) and time.monotonic() < deadline:
        reap(record["pid"])
        time.sleep(0.1)
    if alive(record):
        os.kill(record["pid"], signal.SIGKILL)
        reap(record["pid"])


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


def stop_group(group, seconds=30):
    """Stop the recorded group, and only it. Returns how many processes were signalled."""
    pgid = group["pgid"]
    if start_time(group["holder_pid"]) != group["holder_start"]:
        # The holder is gone, so the group id may belong to someone else by now.
        if group_members(pgid):
            raise RigError("the recorded group leader is gone; refusing to signal its group id")
        return 0
    members = group_members(pgid)
    os.killpg(pgid, signal.SIGTERM)
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        for pid in members:
            reap(pid)
        if not group_members(pgid):
            return len(members)
        time.sleep(0.2)
    # The holder ignores nothing, so anything left refused SIGTERM.
    if group_members(pgid):
        os.killpg(pgid, signal.SIGKILL)
    return len(members)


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
