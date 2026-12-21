"""Translate one restricted transfer instruction for a standalone loop experiment."""
import argparse
import csv
import hashlib
import json
import statistics
import subprocess
import tempfile
from pathlib import Path

from run import HERE, REV, SIZES, digest

LOOP_SHA = "04ad2351a17dd121e75a00f4923b814a844817132f54f76e4e6d94a9171c4933"
CMD = ["cargo", "run", "--release", "--locked", "-j6", "-p", "postfiat-types",
       "--example", "batch", "--features", "keyed-ledger"]


def generate(program, loop):
    if hashlib.sha256(loop.encode()).hexdigest() != LOOP_SHA:
        raise ValueError("review the new loop before generating a plan")
    op, left, right, units = program.split()
    if (op, left, right) != ("transfer", "src.balance", "dst.balance"):
        raise ValueError("unsupported effect")
    if not units.isascii() or not units.isdecimal() or not 0 < int(units) < 2**64:
        raise ValueError("invalid units")
    return """
fn reference(state: &LedgerState) -> Result<(), String> {
    let mut assets_by_id = BTreeMap::new();
    for asset in &state.asset_definitions {
        assets_by_id.insert(asset.asset_id.clone(), asset);
    }
""" + loop.replace("self.trustlines", "state.trustlines") + """
    Ok(())
}

// Private to this fixture. Caller supplies a valid state and owns all writes.
fn specialized(state: &mut LedgerState, a: usize, b: usize) -> Result<(), String> {
    let rows = &mut state.trustlines;
    if a == b || rows[a].asset_id != rows[b].asset_id {
        return Err("ineligible rows".into());
    }
    let left = rows[a].balance.checked_sub(UNITS).ok_or("underflow")?;
    let right = rows[b].balance.checked_add(UNITS).ok_or("overflow")?;
    if left == 0 || right > rows[b].limit { return Err("ineligible balances".into()); }
    rows[a].balance = left;
    rows[b].balance = right;
    rows[a.min(b)].validate()?;
    rows[a.max(b)].validate()
}
""".replace("UNITS", str(int(units)) + "u64")


def hashes(out):
    return {p.name: digest(p) for p in (out / "batch.csv", HERE / "batch_probe.py",
                                        HERE / "move.ledger", HERE / "batch.rs")}


def measure(out):
    out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        archive = root / "source.tar"
        subprocess.run(["git", "archive", "-o", str(archive), REV, "Cargo.toml",
                        "Cargo.lock", "rust-toolchain.toml", "crates", "tools",
                        "programs", "third_party"], cwd=HERE.parents[1], check=True)
        subprocess.run(["tar", "xf", archive], cwd=root, check=True)
        types = root / "crates/types"
        src = (types / "src/market_nav_asset_types.rs").read_text()
        loop = "".join(src.splitlines(keepends=True)[4541:4560])
        ex = types / "examples"
        (ex / "generated.inc").write_text(generate((HERE / "move.ledger").read_text(), loop))
        (ex / "batch.rs").write_bytes((HERE / "batch.rs").read_bytes())
        with (out / "batch.csv").open("w") as stream:
            subprocess.run(CMD, cwd=root, stdout=stream, check=True)
        meta = dict(rev=REV, command=CMD, hashes=hashes(out),
                    rustc=subprocess.check_output(["rustc", "-Vv"], cwd=root, text=True).strip())
        (out / "batch.json").write_text(json.dumps(meta, indent=2, sort_keys=True) + "\n")


def check(out):
    meta = json.loads((out / "batch.json").read_text())
    if meta["rev"] != REV or meta["hashes"] != hashes(out) or meta["command"] != CMD:
        raise ValueError("snapshot or command changed")
    with (out / "batch.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    if [(int(r["rows"]), int(r["trial"]), r["first"]) for r in rows] != [
            (n, i, "specialized" if i % 2 else "reference") for n in SIZES for i in range(1, 13)]:
        raise ValueError("invalid sample layout")
    print("rows reference_ms specialized_ms median_ratio reference_first specialized_first")
    for n in SIZES:
        pairs = [(int(r["reference_ns"]), int(r["specialized_ns"])) for r in rows
                 if int(r["rows"]) == n]
        if min(map(min, pairs)) <= 0:
            raise ValueError("invalid duration")
        ratios = [a/b for a, b in pairs]
        print(n, *(round(statistics.median(col)/1e6, 4) for col in zip(*pairs)),
              *(round(statistics.median(col), 3) for col in (ratios, ratios[1::2], ratios[::2])))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--run", type=Path)
    action.add_argument("--check", type=Path)
    args = parser.parse_args()
    if args.run:
        measure(args.run)
    check(args.run or args.check)
