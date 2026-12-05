"""Measure packed-value preads independently of the state engine.

Run with a prepared 21M fixture directory (base and positions) and a new CSV path.
"""
import concurrent.futures
import csv
import ctypes
import mmap
import os
from pathlib import Path
import random
import sys
import time


def physical_reads():
    with open("/proc/thread-self/io") as counters:
        return int(next(line.split()[1] for line in counters if line.startswith("read_bytes:")))


def read_batch(fd, batch):
    before = physical_reads()
    cpu = time.thread_time_ns()
    for offset, size in batch:
        if len(os.pread(fd, size, offset)) != size:
            raise ValueError("short packed row")
    return physical_reads() - before, time.thread_time_ns() - cpu


def selected_rows(positions, requested, repetition):
    page_size = mmap.PAGESIZE
    entries = len(positions) // 8
    generator = random.Random(123452026 + repetition + requested)
    selected = set()
    ranges = []
    for ordinal in range(requested * 3 // 4):
        account = ordinal < requested // 2
        while True:
            index = generator.randrange((entries + 10) // 11) * 11 if account else generator.randrange(entries)
            if index >= entries or (index % 11 == 0) != account:
                continue
            offset = int.from_bytes(positions[8 * index:8 * index + 8], "big")
            size = 2049 if account else 889
            pages = set(range(offset // page_size, (offset + size - 1) // page_size + 1))
            if selected.isdisjoint(pages):
                break
        ranges.append((offset, size))
        selected.update(pages)
    return ranges, selected


def resident_pages(address, pages):
    libc = ctypes.CDLL(None, use_errno=True)
    byte = ctypes.c_ubyte()
    resident = 0
    for page in pages:
        ptr = ctypes.c_void_p(address + mmap.PAGESIZE * page)
        if libc.mincore(ptr, ctypes.c_size_t(1), ctypes.byref(byte)):
            raise OSError(ctypes.get_errno(), "mincore")
        resident += byte.value & 1
    return resident


def probe(fixture, output):
    root = Path(fixture) / "base"
    pack = root / "gen" / (root / "CURRENT").read_bytes().hex() / "rows"
    with (pack.open("rb") as rows, (Path(fixture) / "positions").open("rb") as offsets,
          mmap.mmap(offsets.fileno(), 0, access=mmap.ACCESS_READ) as positions,
          mmap.mmap(rows.fileno(), 0, flags=mmap.MAP_PRIVATE, prot=mmap.PROT_READ | mmap.PROT_WRITE) as mapping,
          open(output, "x", newline="") as out):
        address = ctypes.addressof(ctypes.c_char.from_buffer(mapping))
        log = csv.writer(out)
        log.writerow(("requested", "old_rows", "rep", "threads", "cache", "pages", "cached_before",
                      "cached_after", "worker_read_bytes", "worker_cpu_ms", "elapsed_ms"))
        for requested in (1000, 4100):
            for repetition in range(6):
                ranges, pages = selected_rows(positions, requested, repetition)
                for threads in ((32, 128) if repetition % 2 == 0 else (128, 32)):
                    with concurrent.futures.ThreadPoolExecutor(threads) as pool:
                        batches = [ranges[i::threads] for i in range(threads)]
                        def read(batch):
                            return read_batch(rows.fileno(), batch)
                        list(pool.map(read, batches))
                        for cache in ("warm", "cold"):
                            if cache == "cold":
                                os.posix_fadvise(rows.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)
                            before = resident_pages(address, pages)
                            start = time.monotonic_ns()
                            results = list(pool.map(read, batches))
                            elapsed = (time.monotonic_ns() - start) / 1e6
                            after = resident_pages(address, pages)
                            log.writerow((requested, len(ranges), repetition, threads, cache, len(pages),
                                          before, after, sum(r for r, _ in results),
                                          round(sum(c for _, c in results) / 1e6, 3), round(elapsed, 3)))
                            out.flush()


if __name__ == "__main__":
    probe(*sys.argv[1:])
