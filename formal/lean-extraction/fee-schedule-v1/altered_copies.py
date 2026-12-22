#!/usr/bin/env python3
"""Change the fee code on purpose, translate the changed copy, and check that the proofs reject it.

Usage: altered_copies.py [ID ...]   (no ID runs all; "0" is the unedited file, which must pass)

Copies 1 to 15 change one fee rule each and cover all 14 arms of the match in `minimum_fee_v1`. For these the
script also checks that the proof breaks for exactly the transaction families whose fee the change touches.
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
FEE = "crates/execution/src/fee_schedule_v1.rs"
CONSTANTS = "crates/types/src/core_chain.rs"
GENERATED = ["Types", "Funs", "FunsExternal_Template"]
MODULES = ["Types", "FunsExternal", "Funs", "StateBytes", "ProofUnits", "MinimumFee"]
MIN, STATE, UNITS = "minimum_fee_v1_spec", "canonical_state_bytes_exact", "tx_proof_units_exact"
# id: (what changes, file, text in the Rust, replacement, first theorem that must fail, families that must fail)
COPIES = {
    "0": ("nothing (unedited file)", FEE, "", "", None, ""),
    "1": ("transfer loses its floor", FEE, "TransparentTransfer => base.max(b + v + s + reserve)",
          "TransparentTransfer => b + v + s + reserve", MIN, "TransparentTransfer"),
    "2": ("FastPay ignores its input count", FEE,
          "+ u128::from(m.input_count) * u128::from(FEE_V1_FASTPAY_INPUT_FEE_ATOMS)", "", MIN,
          "FastPayCert FastPayUnwrap"),
    "3": ("FastPay deposit is not charged the reserve", FEE, "_MIN_FEE_ATOMS).max(b + v + reserve)",
          "_MIN_FEE_ATOMS).max(b + v)", MIN, "FastPayDeposit"),
    "4": ("FastLane certificate is not charged for votes", FEE, "base + b + votes + v + reserve",
          "base + b + v + reserve", MIN, "FastLaneCertificate"),
    "5": ("FastSwap takes the smaller of floor and cost", FEE,
          "_SETTLEMENT_MIN_FEE_ATOMS)\n            .max(b", "_SETTLEMENT_MIN_FEE_ATOMS)\n            .min(b", MIN,
          "FastSwapSettlement"),
    "6": ("SP1 asset is priced without its proof count", FEE,
          "FEE_V1_SP1_GROTH16_VERIFY_FEE_ATOMS) * u128::from(m.proof_count.max(1))",
          "FEE_V1_SP1_GROTH16_VERIFY_FEE_ATOMS)", MIN, "Sp1Groth16Asset"),
    "7": ("NAVCoin mint is not charged for its signature", FEE,
          "NavCoinMint => b + v + s", "NavCoinMint => b + s", MIN, "NavCoinMint"),
    "8": ("Orchard adds its minimum instead of applying it", FEE,
          "proof.max(u128::from(FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_FEE_ATOMS))",
          "(proof + u128::from(FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_FEE_ATOMS))", MIN, "OrchardNative"),
    "9": ("private primary is priced for one proof", FEE,
          "let min = if m.family == AssetOrchardPrivatePrimary {\n                2",
          "let min = if m.family == AssetOrchardPrivatePrimary {\n                1", MIN,
          "AssetOrchardPrivatePrimary"),
    "10": ("PQ multiplier rounds down", FEE, ".div_ceil(10_000)", " / 10_000", MIN, "PqBiniusShielded"),
    "11": ("NFT mint is not charged for its signature", FEE,
           "NftMint => b + v + s", "NftMint => b + s", MIN, "NftMint"),
    "12": ("NFT offer accept is charged the reserve", FEE, "NftOfferAccept => b + v + s +",
           "NftOfferAccept => b + v + s + reserve +", MIN, "NftOfferAccept"),
    "13": ("quorum batch is charged by the byte", FEE, "GovernanceQuorumBatch => 0,",
           "GovernanceQuorumBatch => b,", MIN, "GovernanceQuorumBatch"),
    "14": ("relayed batch is not charged for its work", FEE, "base.max(b + s + u128::from(m.governance_work))",
           "base.max(b + s)", MIN, "GovernanceRelayedBatch"),
    "15": ("asset Orchard fee is one atom low per proof", FEE,
           "u128::from(FEE_V1_ASSET_ORCHARD_PROOF_FEE_ATOMS)",
           "u128::from(FEE_V1_ASSET_ORCHARD_PROOF_FEE_ATOMS - 1)", MIN,
           "AssetOrchardSwap AssetOrchardPrivateEgress AssetOrchardPrivatePrimary"),
    "16": ("byte counts round down", FEE, "n.div_ceil(q)", "n / q", "ceil_div_exact", ""),
    "17": ("amendment state bytes wrap instead of refusing", FEE,
           "m.amendment_count.max(1).checked_mul(23_296)?", "m.amendment_count.max(1).wrapping_mul(23_296)",
           STATE, ""),
    "18": ("an unwrap stores 256 bytes less", FEE, "FastPayUnwrap => 41_472", "FastPayUnwrap => 41_216", STATE, ""),
    "19": ("a fee above u64 is cut to 64 bits instead of refused", FEE, "fee.try_into().ok()",
           "Some(fee as u64)", MIN, ""),
    "20": ("private primary uses one proof of units", FEE,
           "FEE_V1_ASSET_ORCHARD_PROOF_UNITS, m.proof_count.max(2)",
           "FEE_V1_ASSET_ORCHARD_PROOF_UNITS, m.proof_count.max(1)", UNITS, ""),
    "21": ("root signature constant is one atom low", CONSTANTS, "FEE_V1_SLH_DSA_VERIFY_FEE_ATOMS: u64 = 128",
           "FEE_V1_SLH_DSA_VERIFY_FEE_ATOMS: u64 = 127", "sig_fee_spec", ""),
}


def lean_path():
    out = subprocess.run(["lake", "env", "printenv", "LEAN_PATH"], cwd=HERE, check=True,
                         capture_output=True, text=True).stdout.strip()
    own = str(HERE / ".lake/build/lib/lean")
    dirs = [str((HERE / d).resolve()) for d in out.split(":") if d]
    return [d for d in dirs if d != own], Path(own)  # the package's own proofs must not be visible


def theorem_at(path, line):
    names = [(i, m.group(1)) for i, text in enumerate(path.read_text().splitlines(), 1)
             if (m := re.match(r"(?:@\[step\] )?theorem (\w+)", text))]
    return next((n for i, n in reversed(names) if i <= line), "?")


def run(key, deps, own, tree, tmp):
    what, source, old, new, expected, families = COPIES[key]
    rust = tree / source
    original = rust.read_text()
    if old and original.count(old) != 1:
        sys.exit(f"copy {key}: the text to change occurs {original.count(old)} times, expected 1")
    pkg = tmp / f"copy{key}"
    (pkg / "FeeExtraction").mkdir(parents=True)
    try:
        if old:
            rust.write_text(original.replace(old, new))
        p = subprocess.run([HERE / "translate.sh", tree, pkg / "FeeExtraction"], capture_output=True, text=True)
        if p.returncode:
            sys.exit(f"copy {key}: the changed Rust did not translate:\n{p.stderr[-3000:]}")
    finally:
        rust.write_text(original)
    same = all((pkg / f"FeeExtraction/{n}.lean").read_bytes() == (HERE / f"FeeExtraction/{n}.lean").read_bytes()
               for n in GENERATED)
    if same == bool(old):
        sys.exit(f"copy {key}: translation {'did not change' if same else 'differs from the committed one'}")
    for name in MODULES:
        if name not in GENERATED:
            shutil.copy(HERE / f"FeeExtraction/{name}.lean", pkg / "FeeExtraction")
    shutil.copy(HERE / "lean-toolchain", pkg)
    (pkg / "FeeScheduleV1").symlink_to(own / "FeeScheduleV1")
    env = dict(os.environ, LEAN_PATH=":".join([str(pkg), *deps]))
    failed, broke = None, set()
    for name in MODULES:
        file = f"FeeExtraction/{name}.lean"
        p = subprocess.run(["lean", "-o", file[:-5] + ".olean", file], cwd=pkg, env=env, capture_output=True, text=True)
        if p.returncode:
            errors = re.split(rf"^{re.escape(file)}:", p.stdout, flags=re.M)[1:]
            errors = [e for e in errors if re.match(r"\d+:\d+: error", e)]
            if name in ("Types", "FunsExternal", "Funs") or not errors:
                sys.exit(f"copy {key}: {name} failed for another reason:\n{p.stdout[-3000:]}{p.stderr}")
            failed = theorem_at(pkg / file, int(errors[0].split(":")[0]))
            broke = set(re.findall(r"m\.family = TxFamily\.(\w+)", " ".join(errors)))
            if os.environ.get("SHOW"):
                print(p.stdout)
            break
    ok = failed == expected and (not families or broke == set(families.split()))
    where = f" for {', '.join(sorted(broke))}" if families else ""
    result = f"proof fails at {failed}{where}" if failed else "all proofs pass"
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
