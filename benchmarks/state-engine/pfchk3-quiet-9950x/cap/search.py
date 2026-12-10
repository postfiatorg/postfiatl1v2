"""Bracket the 21M all-block deadline on a 1,000-change grid using the growth timer."""
import csv
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys

binary, fixture, out = map(Path, sys.argv[1:])
out.mkdir()
env = dict(os.environ, RAYON_NUM_THREADS="8")
processes = {}
files = {}
readers = {}
writers = {}
try:
    for mode in ("cold", "warm"):
        def clone(src, dst):
            return shutil.copyfile(src, dst) if Path(src).parent.name == "wal" else os.link(src, dst)
        shutil.copytree(fixture / "base", fixture / mode, copy_function=clone)
        files[mode] = (out / f"{mode}.csv").open("x")
        with (out / f"{mode}.startup").open("x") as err:
            proc = subprocess.Popen([binary, fixture, "21000000", mode], env=env, text=True,
                                    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err)
        processes[mode] = proc
        reader = csv.DictReader(proc.stdout)
        assert reader.fieldnames and "root" in reader.fieldnames
        writer = csv.DictWriter(files[mode], fieldnames=reader.fieldnames, lineterminator="\n")
        writer.writeheader()
        readers[mode], writers[mode] = reader, writer
    lower = 0
    upper = None
    candidate = 10000
    while True:
        series = {}
        for mode, proc in processes.items():
            proc.stdin.write(f"{candidate}\n")
            proc.stdin.flush()
            rows = [next(readers[mode]) for _ in range(30)]
            assert [int(r["block"]) for r in rows] == list(range(30))
            for r in rows:
                assert r["requested"] == r["distinct"] == str(candidate)
                assert r["expected_bytes"] == r["journal_bytes"] and r["syncs"] == "1"
                assert r["pages"] == r["cached_after"] and r["overlapping_pages"] == "0"
                if mode == "cold":
                    assert int(r["physical_read"]) >= int(r["pages"]) * 4096 and r["cached_before"] == "0"
                else:
                    assert r["cached_before"] == r["pages"] and r["physical_read"] == "0"
            writers[mode].writerows(rows)
            files[mode].flush()
            series[mode] = rows
        assert [r["root"] for r in series["cold"]] == [r["root"] for r in series["warm"]]
        worst = max(float(r["ms"]) for rows in series.values() for r in rows)
        print(f"{candidate} changes, worst across both arms {worst} ms", flush=True)
        if worst <= 250:
            lower = candidate
        else:
            upper = candidate
        if upper is not None:
            if upper - lower <= 1000:
                break
            candidate = 1000 * ((upper + lower) // 2000)
        else:
            estimate = math.ceil(1.12 * candidate * 250 / worst / 1000) * 1000
            candidate = min(40000, max(lower + 1000, min(2 * lower, estimate)))
            if candidate == lower:
                break
finally:
    for proc in processes.values():
        proc.stdin.close()
    for file in files.values():
        file.close()
    for proc in processes.values():
        if proc.wait():
            raise RuntimeError("capacity driver failed")
