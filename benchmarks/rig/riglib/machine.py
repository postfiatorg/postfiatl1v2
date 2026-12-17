"""Facts about the machine a run was made on, for the result folder."""

from __future__ import annotations

import hashlib
import os
from pathlib import Path


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def memory_bytes():
    for line in Path("/proc/meminfo").read_text().splitlines():
        if line.startswith("MemTotal:"):
            return int(line.split()[1]) * 1024
    return None


def disk_type(path):
    """`ssd`, `rotational` or `unknown` for the disk that holds `path`."""
    try:
        device = os.stat(path).st_dev
        block = Path(f"/sys/dev/block/{os.major(device)}:{os.minor(device)}").resolve()
        for folder in (block, block.parent):
            flag = folder / "queue" / "rotational"
            if flag.exists():
                return "rotational" if flag.read_text().strip() == "1" else "ssd"
    except OSError:
        pass
    return "unknown"


def cpu_model():
    """The processor's name as /proc/cpuinfo gives it, or "unknown"."""
    try:
        for line in Path("/proc/cpuinfo").read_text(errors="replace").splitlines():
            if line.startswith("model name") and ":" in line:
                return line.split(":", 1)[1].strip() or "unknown"
    except OSError:
        pass
    return "unknown"


def facts(path):
    return {"cores": os.cpu_count(), "cpu": cpu_model(), "memory_bytes": memory_bytes(),
            "disk": disk_type(path), "kernel": os.uname().release,
            "load_average": [round(value, 2) for value in os.getloadavg()]}
