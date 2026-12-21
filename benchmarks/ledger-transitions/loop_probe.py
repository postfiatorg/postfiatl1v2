"""Time the complete trustline traversal inside the signed handler in a fresh archive."""
import argparse
import csv
import json
import statistics
import subprocess
import tempfile
from pathlib import Path

from run import HERE, REV, SIGNED, SIZES, digest, prepare


def splice(path, before, after):
    text = path.read_text()
    if text.count(before) != 1:
        raise ValueError(f"call site changed: {path.name} {before}")
    path.write_text(text.replace(before, after))


def measure(out):
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        archive = root / "source.tar"
        subprocess.run(["git", "archive", "-o", str(archive), REV, "Cargo.toml",
                        "Cargo.lock", "rust-toolchain.toml", "crates", "tools",
                        "programs", "third_party"], cwd=HERE.parents[1], check=True)
        subprocess.run(["tar", "xf", archive], cwd=root, check=True)
        prepare(root)
        types = root / "crates/types/src"
        with (types / "lib.rs").open("a") as stream:
            stream.write("""
std::thread_local! {
    pub static LINE_NS: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
}
""")
        src = types / "market_nav_asset_types.rs"
        begin = "let mut trustline_ids = BTreeSet::new();"
        end = "let solana_policies = self.solana_policies()?;"
        splice(src, begin, "let line_start = std::time::Instant::now();\n        " + begin)
        splice(src, end, "LINE_NS.set(line_start.elapsed().as_nanos());\n        " + end)
        ex = root / "crates/execution/examples/signed.rs"
        splice(ex, "asset_ns,nav_ns", "asset_ns,nav_ns,loop_ns")
        splice(ex, "measure_validation_ns();\n            let start",
               "measure_validation_ns();\n            postfiat_types::LINE_NS.set(0);\n            let start")
        splice(ex, '{nav_ns}");', '{nav_ns},{}", postfiat_types::LINE_NS.get());')
        with (out / "loop.csv").open("w") as stream:
            subprocess.run(SIGNED, cwd=root, stdout=stream, check=True)
        meta = dict(rev=REV, command=SIGNED, hashes=hashes(out),
                    rustc=subprocess.check_output(["rustc", "-Vv"], cwd=root, text=True).strip())
        (out / "loop.json").write_text(json.dumps(meta, indent=2, sort_keys=True) + "\n")


def hashes(out):
    return {p.name: digest(p) for p in (out / "loop.csv", HERE / "instrument.py",
                                        HERE / "signed.rs", HERE / "loop_probe.py")}


def check(out):
    meta = json.loads((out / "loop.json").read_text())
    if meta["rev"] != REV or meta["hashes"] != hashes(out) or meta["command"] != SIGNED:
        raise ValueError("snapshot or command changed")
    with (out / "loop.csv").open() as f:
        rows = list(csv.DictReader(f))
    if [(int(r["rows"]), int(r["iteration"])) for r in rows] != [
            (n, i) for n in SIZES for i in range(1, 21)]:
        raise ValueError("invalid sample layout")
    print("rows total_ms loop_ms paired_share_percent")
    for n in SIZES:
        selected = [r for r in rows if int(r["rows"]) == n]
        for r in selected:
            if not (0 < int(r["loop_ns"]) <= int(r["asset_ns"]) and
                    0 < int(r["nav_ns"]) <= int(r["total_ns"]) - int(r["asset_ns"])):
                raise ValueError("inconsistent timers")
        print(n, *(round(statistics.median(int(r[k]) for r in selected)/1e6, 5)
                   for k in ("total_ns", "loop_ns")),
              round(statistics.median(int(r["loop_ns"])/int(r["total_ns"])
                                      for r in selected)*100, 3))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument("--check", type=Path)
    modes.add_argument("--run", type=Path)
    args = parser.parse_args()
    if args.run:
        measure(args.run)
    check(args.run or args.check)
