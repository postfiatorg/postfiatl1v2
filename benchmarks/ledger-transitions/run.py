"""Run the ledger validation probes, or check an existing measurement set."""
import argparse
import csv
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import tempfile
from pathlib import Path

from instrument import prepare

HERE = Path(__file__).resolve().parent
REV = "78a043b6970813dc95d2fddc7556e5e291b92f8c"
CASES = {"lines": "line_probe", "keyed": "delta_probe", "default": "delta_probe"}
SIZES = (100, 1000, 10000, 50000)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


SIGNED = ["cargo", "run", "--release", "--locked", "-j6", "-p",
          "postfiat-execution", "--features", "keyed-ledger", "--example", "signed"]


def hashes(out):
    files = [out / (key + ".csv") for key in (*CASES, "signed")]
    files += [HERE / name for name in ("line_probe.rs", "delta_probe.rs", "signed.rs",
                                       "instrument.py")]
    return {p.name: digest(p) for p in files}


def measure(out):
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        archive = root / "source.tar"
        subprocess.run(["git", "archive", "-o", str(archive), REV, "Cargo.toml",
                        "Cargo.lock", "rust-toolchain.toml", "crates", "tools",
                        "programs", "third_party"], cwd=HERE.parents[1], check=True)
        subprocess.run(["tar", "xf", archive], cwd=root, check=True)
        for name in sorted(set(CASES.values())):
            shutil.copy(HERE / (name + ".rs"), root / "crates/types/examples")
        cpu = platform.processor()
        if Path("/proc/cpuinfo").exists():
            cpu = next((s.split(":", 1)[1].strip() for s in
                        Path("/proc/cpuinfo").read_text().splitlines()
                        if s.startswith("model name")), cpu)
        env = dict(revision=REV, cpu=cpu, os=platform.system(), arch=platform.machine(),
                   kernel=platform.release(), jobs=6, rustflags=os.getenv("RUSTFLAGS", ""),
                   rustc=subprocess.check_output(["rustc", "-Vv"], cwd=root, text=True).strip(),
                   cargo=subprocess.check_output(["cargo", "-V"], cwd=root, text=True).strip(),
                   lock_sha256=digest(root / "Cargo.lock"), commands={})
        for label, name in CASES.items():
            cmd = ["cargo", "run", "--release", "--locked", "-j6", "-p",
                   "postfiat-types", "--example", name]
            if label != "default":
                cmd += ["--features", "keyed-ledger"]
            env["commands"][label] = cmd
            with (out / (label + ".csv")).open("w") as handle:
                subprocess.run(cmd, cwd=root, stdout=handle, check=True)
        prepare(root)
        env["commands"]["signed"] = SIGNED
        with (out / "signed.csv").open("w") as handle:
            subprocess.run(SIGNED, cwd=root, stdout=handle, check=True)
        env["sha256"] = hashes(out)
        (out / "environment.json").write_text(json.dumps(env, indent=2, sort_keys=True) + "\n")


def summarize(out):
    meta = json.loads((out / "environment.json").read_text())
    if meta["revision"] != REV:
        raise ValueError("wrong execution revision")
    if hashes(out) != meta["sha256"]:
        raise ValueError("changed input or measurement")
    if meta["commands"]["signed"] != SIGNED:
        raise ValueError("unexpected signed command")
    print("case rows clone+edit_ms full_ms subset_us subset_first_us subset_second_us")
    for label, name in CASES.items():
        path = out / (label + ".csv")
        with path.open() as handle:
            rows = list(csv.DictReader(handle))
        expected = [(label, n, i) for n in SIZES for i in range(1, 21)]
        if [(r["layout"], int(r["rows"]), int(r["iteration"])) for r in rows] != expected:
            raise ValueError(f"incomplete or reordered sample {label}")
        for n in SIZES:
            group = [r for r in rows if int(r["rows"]) == n]

            def median(field, divisor, parity=None):
                data = [int(r[field + "_ns"]) for r in group
                        if parity is None or int(r["iteration"]) % 2 == parity]
                if min(data) <= 0:
                    raise ValueError("invalid time")
                return round(statistics.median(data) / divisor, 4)

            print(label, n, median("clone_mutate", 1e6), median("full", 1e6),
                  median("local", 1e3), median("local", 1e3, 1), median("local", 1e3, 0))


    with (out / "signed.csv").open() as handle:
        rows = list(csv.DictReader(handle))
    if [(int(r["rows"]), int(r["iteration"])) for r in rows] != [
            (n, i) for n in SIZES for i in range(1, 21)]:
        raise ValueError("incomplete or reordered signed sample")
    print("rows handler_ms asset_ms nav_ms paired_share_percent")
    for n in SIZES:
        data = [(int(r["total_ns"]), int(r["asset_ns"]), int(r["nav_ns"]))
                for r in rows if int(r["rows"]) == n]
        if any(min(x, y) <= 0 or x + y > t for t, x, y in data):
            raise ValueError("invalid nested timing")
        print(n, *(round(statistics.median(v) / 1e6, 6) for v in zip(*data)),
              round(statistics.median((x+y)/t for t, x, y in data) * 100, 3))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--run", type=Path, help="write fresh data in a new directory")
    mode.add_argument("--check", type=Path, help="validate and summarize saved CSVs")
    args = parser.parse_args()
    if args.run:
        measure(args.run)
    summarize(args.run or args.check)
