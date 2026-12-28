"""Time growing single-file appends on the target filesystem; keep fixture setup outside timing."""
import csv
import os
from pathlib import Path
import random
import sys
import tempfile
import time

# 16 KiB reproduces the preliminary probe. MB sizes below are decimal.
sizes = [4096, 16384, 1_500_000, 7_000_000]
modes = ["buffered", "fsync", "fdatasync", "O_DSYNC"]
out = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
out.writerow(["bytes", "mode", "sample", "append_ms", "sync_ms", "total_ms",
              "device_flushes", "partition_sectors_written"])
device = Path("/sys/block/nvme1n1")
def counters():
    return (int((device / "stat").read_text().split()[15]),
            int((device / "nvme1n1p1/stat").read_text().split()[6]))

rng = random.Random(11)
with tempfile.TemporaryDirectory(dir=sys.argv[1]) as tmp:
    cases = [(size, mode) for size in sizes for mode in modes]
    files = {}
    payloads = {size: rng.randbytes(size) for size in sizes}
    for size, mode in cases:
        flags = os.O_WRONLY | os.O_APPEND | os.O_CREAT | os.O_EXCL
        if mode == "O_DSYNC":
            flags |= os.O_DSYNC
        fd = os.open(Path(tmp) / f"{size}-{mode}", flags, 0o600)
        os.fsync(fd)
        files[size, mode] = fd
    parent = os.open(tmp, os.O_DIRECTORY)
    os.fsync(parent)
    os.close(parent)
    for sample in range(30):
        rng.shuffle(cases)
        for size, mode in cases:
            fd = files[size, mode]
            payload = payloads[size]
            before = counters()
            start = time.perf_counter_ns()
            n = os.write(fd, payload)
            split = time.perf_counter_ns()
            if mode == "fsync":
                os.fsync(fd)
            elif mode == "fdatasync":
                os.fdatasync(fd)
            end = time.perf_counter_ns()
            assert n == size
            after = counters()
            out.writerow([size, mode, sample, f"{(split-start)/1e6:.6f}",
                          f"{(end-split)/1e6:.6f}", f"{(end-start)/1e6:.6f}",
                          after[0]-before[0], after[1]-before[1]])
            if mode == "buffered":
                os.fsync(fd)  # Keep this control's deferred work out of the next timing.
    for (size, mode), fd in files.items():
        assert os.fstat(fd).st_size == 30 * size
        os.close(fd)
