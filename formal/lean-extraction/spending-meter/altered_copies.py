#!/usr/bin/env python3
"""Change the spending meter on purpose, translate the changed copy, and check that the proof rejects it.
Then run the unedited and the changed translation on one debit and check that the answer changed too.

Usage: altered_copies.py [ID ...]   (no ID runs all; "0" is the unedited file, which must pass)

Each copy is made in a temporary git worktree of HEAD. The checkout itself is never edited.
Run `lake build` first: this script reuses the built Aeneas library and model.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = "crates/types/src/root_accounts.rs"
GENERATED = ["Types", "Funs", "FunsExternal_Template"]
MODULES = ["Types", "FunsExternal", "Funs", "Exact", "Limit"]
MAX = 2**128 - 1
# id: (what changes, text in the Rust, replacement, debit whose answer must change: window, used, block, amount)
COPIES = {
    "0": ("nothing (unedited file)", "", "", None),
    "1": ("window starts one block early", ".checked_sub(1)\n            .and_then(|h| h.checked_div(width))",
          ".checked_sub(0)\n            .and_then(|h| h.checked_div(width))", (0, 60, 10, 41)),
    "2": ("an earlier window is accepted", "if window < self.window {", "if window > self.window {", (1, 60, 10, 100)),
    "3": ("spending carries over into a new window", "let prior = if self.window == window { self.used } else { 0 };",
          "let prior = self.used;", (0, 60, 11, 41)),
    "4": ("spending in the same window is forgotten", "let prior = if self.window == window { self.used } else { 0 };",
          "let prior = 0u128;", (0, 60, 10, 41)),
    "5": ("the total wraps instead of refusing", 'prior.checked_add(debit).ok_or("guard_meter_overflow")?',
          "prior.wrapping_add(debit)", (0, MAX, 10, 41)),
    "6": ("one atom over the limit is accepted", "used > u128::from(limit)", "used > u128::from(limit) + 1",
          (0, 60, 10, 41)),
    "7": ("the limit applies to each debit, not the total", "used > u128::from(limit)", "debit > u128::from(limit)",
          (0, 60, 10, 100)),
    "8": ("a zero debit is refused over the limit", "used > u128::from(limit)) && debit != 0 {",
          "used > u128::from(limit)) {", (0, 101, 10, 0)),
    "9": ("the new total is not stored", "            used,\n            ..*self", "            ..*self",
          (0, 60, 10, 40)),
    "10": ("the new window is not stored", "            window,\n            used,\n            ..*self",
           "            used,\n            ..*self", (0, 60, 11, 100)),
}
# Runs the translated Rust on one debit, with a limit of 100 and windows 10 blocks wide.
ASK = """import SpendExtraction.Funs
open Aeneas Aeneas.Std postfiat_types.root_accounts
#eval IO.println <| match (SpendingMeter.after_debit
    {{ limit := some 100#u64, window := {}#u64, used := {}#u128 }} {}#u64 10#u64 {}#u128).match with
  | .ok (.Ok r) => s!"accepts, window {{r.window.val}}, used {{r.used.val}}"
  | .ok (.Err e) => s!"refuses, {{String.ofList (e.val.map fun b : U8 => Char.ofNat b.val)}}"
  | _ => "does not return"
"""


def lean_path():
    out = subprocess.run(["lake", "env", "printenv", "LEAN_PATH"], cwd=HERE, check=True,
                         capture_output=True, text=True).stdout.strip()
    own = str(HERE / ".lake/build/lib/lean")
    dirs = [str((HERE / d).resolve()) for d in out.split(":") if d]
    return [d for d in dirs if d != own], Path(own)  # the package's own proofs must not be visible


def answer(debit, tmp, *paths):
    (tmp / "Ask.lean").write_text(ASK.format(*debit))
    p = subprocess.run(["lean", "Ask.lean"], cwd=tmp, env=dict(os.environ, LEAN_PATH=":".join(map(str, paths))),
                       capture_output=True, text=True)
    if p.returncode:
        sys.exit(f"the translated function did not run:\n{p.stdout[-3000:]}{p.stderr}")
    return p.stdout.strip()


def theorem_at(path, line):
    names = [(i, m.group(1)) for i, text in enumerate(path.read_text().splitlines(), 1)
             if (m := re.match(r"(?:@\[step\] )?theorem (\w+)", text))]
    return next((n for i, n in reversed(names) if i <= line), "?")


def run(key, deps, own, tree, tmp):
    what, old, new, debit = COPIES[key]
    rust = tree / SOURCE
    original = rust.read_text()
    if old and original.count(old) != 1:
        sys.exit(f"copy {key}: the text to change occurs {original.count(old)} times, expected 1")
    pkg = tmp / f"copy{key}"
    (pkg / "SpendExtraction").mkdir(parents=True)
    try:
        if old:
            rust.write_text(original.replace(old, new))
        p = subprocess.run([HERE / "translate.sh", tree, pkg / "SpendExtraction"], capture_output=True, text=True)
        if p.returncode:
            sys.exit(f"copy {key}: the changed Rust did not translate:\n{p.stderr[-3000:]}")
    finally:
        rust.write_text(original)
    same = all((pkg / f"SpendExtraction/{n}.lean").read_bytes() == (HERE / f"SpendExtraction/{n}.lean").read_bytes()
               for n in GENERATED)
    if same == bool(old):
        sys.exit(f"copy {key}: translation {'did not change' if same else 'differs from the committed one'}")
    for name in MODULES:
        if name not in GENERATED:
            shutil.copy(HERE / f"SpendExtraction/{name}.lean", pkg / "SpendExtraction")
    shutil.copy(HERE / "lean-toolchain", pkg)
    (pkg / "AccountGovV1").symlink_to(own / "AccountGovV1")
    env = dict(os.environ, LEAN_PATH=":".join([str(pkg), *deps]))
    failed = None
    for name in MODULES:
        file = f"SpendExtraction/{name}.lean"
        p = subprocess.run(["lean", "-o", file[:-5] + ".olean", file], cwd=pkg, env=env, capture_output=True, text=True)
        if p.returncode:
            errors = re.split(rf"^{re.escape(file)}:", p.stdout, flags=re.M)[1:]
            errors = [e for e in errors if re.match(r"\d+:\d+: error", e)]
            if name in ("Types", "FunsExternal", "Funs") or not errors:
                sys.exit(f"copy {key}: {name} failed for another reason:\n{p.stdout[-3000:]}{p.stderr}")
            failed = theorem_at(pkg / file, int(errors[0].split(":")[0]))
            break
    ok = failed == ("after_debit_exact" if old else None)
    result = f"proof fails at {failed}" if failed else "all proofs pass"
    if debit:
        window, used, block, amount = debit
        shutil.copy(HERE / "lean-toolchain", tmp)
        before, after = answer(debit, tmp, own, *deps), answer(debit, tmp, pkg, *deps)
        ok = ok and before != after
        used = "u128::MAX" if used == MAX else used
        result += f"; used {used} in window {window}, block {block}, debit {amount}: [{before}] became [{after}]"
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
            deps, own = lean_path()
            results = [run(k, deps, own, tmp / "tree", tmp) for k in keys]
        finally:
            subprocess.run(["git", "-C", root, "worktree", "remove", "--force", tmp / "tree"], check=True)
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
