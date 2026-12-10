"""Cold and preloaded controls using ordinary buffered pread on synthetic data."""
import csv
import os
import random
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

def read_batch(fd, offsets):
    for offset in offsets:
        if len(os.pread(fd, 4096, offset)) != 4096:
            raise IOError("short read")

def io_bytes():
    return int(next(x.split()[1] for x in Path("/proc/self/io").read_text().splitlines()
                    if x.startswith("read_bytes:")))

out = csv.writer(sys.stdout, lineterminator="\n")
out.writerow(("rep", "threads", "mode", "reads", "read_bytes", "elapsed_ms", "reads_per_s"))
with tempfile.TemporaryFile(dir=sys.argv[1]) as file:
    fd = file.fileno()
    chunk = random.Random(144).randbytes(1 << 20)
    for _ in range(4096):
        if os.write(fd, chunk) != len(chunk):
            raise IOError("short write")
    os.fsync(fd)
    os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_RANDOM)
    for rep in range(6):
        offsets = [4096 * i for i in random.Random(442 + rep).sample(range(1 << 20), 3075)]
        for threads in ((1, 32) if rep % 2 == 0 else (32, 1)):
            batches = [offsets[i::threads] for i in range(threads)]
            with ThreadPoolExecutor(threads) as pool:
                list(pool.map(lambda b: read_batch(fd, b[:1]), batches))
                os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
                for mode in ("cold", "warm"):
                    before = io_bytes()
                    start = time.perf_counter()
                    list(pool.map(lambda b: read_batch(fd, b), batches))
                    seconds = time.perf_counter() - start
                    physical = io_bytes() - before
                    out.writerow((rep, threads, mode, len(offsets), physical,
                                  f"{1000*seconds:.3f}", f"{len(offsets)/seconds:.1f}"))
