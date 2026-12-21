"""Reverse validation order at identical row indices in a separate release build."""
import argparse
import csv
import json
import statistics
import subprocess
import tempfile
from pathlib import Path

from run import HERE, REV, SIZES, digest

CMD = ["cargo", "run", "--release", "--locked", "-j6", "-p",
       "postfiat-types", "--example", "line_probe", "--features", "keyed-ledger"]


def measure(out):
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        archive = root / "source.tar"
        subprocess.run(["git", "archive", "-o", str(archive), REV, "Cargo.toml",
                        "Cargo.lock", "rust-toolchain.toml", "crates", "tools",
                        "programs", "third_party"], cwd=HERE.parents[1], check=True)
        subprocess.run(["tar", "xf", archive], cwd=root, check=True)
        source = (HERE / "line_probe.rs").read_text()
        if source.count("i % 2 == 0") != 1:
            raise ValueError("unexpected order branch")
        for label, condition in [("original", "i % 2 == 0"), ("reverse", "i % 2 != 0")]:
            (root / "crates/types/examples/line_probe.rs").write_text(
                source.replace("i % 2 == 0", condition))
            with (out / (label + ".csv")).open("w") as stream:
                subprocess.run(CMD, cwd=root, stdout=stream, check=True)
        meta = dict(rev=REV, command=CMD, hashes=hashes(out),
                    rustc=subprocess.check_output(["rustc", "-Vv"], cwd=root, text=True).strip())
        (out / "order.json").write_text(json.dumps(meta, indent=2, sort_keys=True) + "\n")


def hashes(out):
    return {p.name: digest(p) for p in (out / "original.csv", out / "reverse.csv",
                                        HERE / "line_probe.rs", HERE / "order_probe.py")}


def check(out):
    meta = json.loads((out / "order.json").read_text())
    if meta["rev"] != REV or meta["hashes"] != hashes(out) or meta["command"] != CMD:
        raise ValueError("snapshot or command changed")
    pairs = {(n, i): [] for n in SIZES for i in range(1, 21)}
    for label in ("original", "reverse"):
        with (out / (label + ".csv")).open() as f:
            rows = list(csv.DictReader(f))
        if [(int(r["rows"]), int(r["iteration"])) for r in rows] != list(pairs):
            raise ValueError("invalid sample layout")
        for key, row in zip(pairs, rows):
            if row["layout"] != "lines" or min(int(row[k]) for k in
                                               ("clone_mutate_ns", "full_ns", "local_ns")) <= 0:
                raise ValueError("unexpected measurement")
            pairs[key].append(int(row["local_ns"]) / 1000)
    print("rows first_us second_us second_slower_pairs pairs")
    for n in SIZES:
        ordered = [p if i % 2 else p[::-1] for (size, i), p in pairs.items() if size == n]
        print(n, *(statistics.median(col) for col in zip(*ordered)),
              sum(a < b for a, b in ordered), len(ordered))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--run", type=Path)
    action.add_argument("--check", type=Path)
    args = parser.parse_args()
    if args.run:
        measure(args.run)
    check(args.run or args.check)
