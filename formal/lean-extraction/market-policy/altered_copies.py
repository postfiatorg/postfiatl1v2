#!/usr/bin/env python3
"""Break market_policy.rs on purpose, translate the broken copy, and check that the proofs reject it.

Usage: altered_copies.py [ID ...]   (no ID runs all; "0" is the unedited file, which must pass)

Each copy is made in a temporary git worktree of HEAD. The checkout itself is never edited.
Run `lake build` first: this script reuses the built Aeneas library.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = "crates/execution/src/market_policy.rs"
MODULES = ["Generated", "MulDiv", "Backing", "Limits", "Controls"]
# id: (what is broken, text in the Rust, replacement, the first theorem that must fail)
COPIES = {
    "0": ("nothing (unedited file)", "", "", None),
    "1": ("vault-safe requirement rounds down", "Self::VaultSafeV1 => mul_div_ceil(x, y, z)",
          "Self::VaultSafeV1 => mul_div_floor(x, y, z)", "capacity_values"),
    "2": ("ceiling division never adds one", "quotient.checked_add(1).ok_or(MarketPolicyError::Overflow)",
          "Ok(quotient)", "mul_div_ceil_exact"),
    "3": ("capacity rounds up", "verified_capacity_remaining_atoms = mul_div_floor(",
          "verified_capacity_remaining_atoms = mul_div_ceil(", "capacity_values"),
    "4": ("backing check is strict", "Ok(lhs >= rhs)", "Ok(lhs > rhs)", "invariant_exact"),
    "5": ("capacity ignores existing liabilities", "saturating_sub(backing_required_usd_e8);\n    let verified_capacity_remaining_atoms",
          "saturating_sub(0);\n    let verified_capacity_remaining_atoms", "capacity_values"),
    "6": ("mint cap ignores the backing capacity",
          ".min(verified_capacity_remaining_atoms)\n        .min(market_response_mint_atoms)",
          ".min(market_response_mint_atoms)", "mint_cap_exact"),
    "7": ("mint cap ignores the cooldown limit",
          ".min(limits.venue_bid_depth_atoms)\n        .min(limits.cooldown_mint_atoms);",
          ".min(limits.venue_bid_depth_atoms);", "mint_cap_exact"),
    "8": ("NAV floor rounds up", "mul_div_floor(nav_per_unit_usd_e8, floor_factor_bps, BPS)?",
          "mul_div_ceil(nav_per_unit_usd_e8, floor_factor_bps, BPS)?", "nav_floor_exact"),
    "9": ("basis-point limit is off by one", "if value > BPS", "if value >= BPS", "check_bps_exact"),
    "10": ("legacy requirement rounds up", "Self::Legacy => mul_div_floor(x, y, z)",
           "Self::Legacy => mul_div_ceil(x, y, z)", "legacy_reports_1e10"),
}


def lean_path():
    out = subprocess.run(["lake", "env", "printenv", "LEAN_PATH"], cwd=HERE, check=True,
                         capture_output=True, text=True).stdout.strip()
    own = str(HERE / ".lake/build/lib/lean")
    dirs = [str((HERE / d).resolve()) for d in out.split(":") if d]
    return [d for d in dirs if d != own]  # the real package's own build must not be visible


def theorem_at(path, line):
    names = [(i, m.group(1)) for i, text in enumerate(path.read_text().splitlines(), 1)
             if (m := re.match(r"theorem (\w+)", text))]
    return next((n for i, n in reversed(names) if i <= line), "?")


def run(key, deps, tree, tmp):
    what, old, new, expected = COPIES[key]
    rust = tree / SOURCE
    original = rust.read_text()
    if old and original.count(old) != 1:
        sys.exit(f"copy {key}: the text to break occurs {original.count(old)} times, expected 1")
    pkg = tmp / f"copy{key}"
    (pkg / "MarketPolicy").mkdir(parents=True)
    try:
        if old:
            rust.write_text(original.replace(old, new))
        subprocess.run([HERE / "translate.sh", tree, pkg / "MarketPolicy/Generated.lean"],
                       check=True, stderr=subprocess.DEVNULL)
    finally:
        rust.write_text(original)
    for name in MODULES[1:]:
        shutil.copy(HERE / f"MarketPolicy/{name}.lean", pkg / "MarketPolicy")
    shutil.copy(HERE / "lean-toolchain", pkg)
    same = (pkg / "MarketPolicy/Generated.lean").read_bytes() == (HERE / "MarketPolicy/Generated.lean").read_bytes()
    if same == bool(old):
        sys.exit(f"copy {key}: translation {'did not change' if same else 'differs from the committed one'}")
    env = dict(os.environ, LEAN_PATH=":".join([str(pkg), *deps]))
    failed = None
    for name in MODULES:
        file = f"MarketPolicy/{name}.lean"
        p = subprocess.run(["lean", "-o", file[:-5] + ".olean", file], cwd=pkg, env=env, capture_output=True, text=True)
        if p.returncode:
            hit = re.search(rf"{name}\.lean:(\d+):\d+: error: (.*)", p.stdout)
            if name == "Generated" or not hit:
                sys.exit(f"copy {key}: {name} failed for another reason:\n{p.stdout}{p.stderr}")
            failed = theorem_at(pkg / file, int(hit.group(1)))
            detail = f"{name}.lean:{hit.group(1)}: {hit.group(2)}"
            break
    ok = failed == expected
    result = f"proof fails at {failed} ({detail})" if failed else "all proofs pass"
    print(f"{'PASS' if ok else 'FAIL'}  copy {key}: {what}: {result}", flush=True)
    return ok


def main():
    keys = sys.argv[1:] or list(COPIES)
    root = Path(subprocess.run(["git", "-C", HERE, "rev-parse", "--show-toplevel"], check=True,
                               capture_output=True, text=True).stdout.strip())
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        subprocess.run(["git", "-C", root, "worktree", "add", "--quiet", "--detach", tmp / "tree", "HEAD"], check=True)
        try:
            deps = lean_path()
            results = [run(k, deps, tmp / "tree", tmp) for k in keys]
        finally:
            subprocess.run(["git", "-C", root, "worktree", "remove", "--force", tmp / "tree"], check=True)
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
