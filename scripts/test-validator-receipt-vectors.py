#!/usr/bin/env python3
"""Run the public make(message)/check commands against the shared public vectors."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--node", required=True)
args = parser.parse_args()
node = str(Path(args.node).resolve())
root = Path(__file__).resolve().parents[1]
vectors = json.loads((root / "docs/specs/vectors/validator-two-key-receipt-v1.json").read_text())["vectors"]
failed = 0
with tempfile.TemporaryDirectory(prefix="validator-receipt-vectors-") as folder:
    receipt_file = Path(folder) / "receipt.json"
    body_file = Path(folder) / "body.json"
    for vector in vectors:
        receipt_file.write_text(vector.get("receipt_json", json.dumps(vector["receipt"])))
        command = [node, "validator-receipt-check", "--receipt-file", str(receipt_file),
            "--expected-chain-id", vector["expected_chain_id"],
            "--expected-old-public-key", vector["expected_old_public_key"],
            "--expected-genesis-round-id", vector["expected_genesis_round_id"]]
        if "deadline_close_time" in vector:
            command += ["--deadline-close-time", str(vector["deadline_close_time"])]
        result = subprocess.run(command, capture_output=True, text=True)
        expected = vector["expected"]
        if expected == "accepted":
            body = vector["receipt"]["body"]
            try:
                report = json.loads(result.stdout)
                ok = result.returncode == 0 and report["accepted"] is True
                ok = ok and all(report[field] == value for field, value in body.items())
            except (ValueError, KeyError):
                ok = False
            body_file.write_text(json.dumps(body))
            message = subprocess.run([node,"validator-receipt-make","--body-file",str(body_file),"--print-signing-message"], capture_output=True,text=True)
            fingerprint = hashlib.sha256(bytes.fromhex(body["new_mldsa_public_key_hex"])).hexdigest()[:16]
            summary = json.dumps(dict(chain_id=body["chain_id"], genesis_round_id=body["genesis_round_id"],
                tasknode_account=body["tasknode_account"], new_key_sha256_prefix=fingerprint), sort_keys=True)
            try:
                readable = json.dumps(json.loads(message.stderr), sort_keys=True)
            except ValueError:
                readable = ""
            ok = ok and message.returncode == 0 and message.stdout == vector["signing_message"] + "\n"
            ok = ok and readable == summary
        else:
            # The node prints its existing usage help after the error line.
            ok = result.returncode != 0 and result.stderr.splitlines()[0:1] == ["error: validator-receipt-check refused: " + expected]
        print(f'{"PASS" if ok else "FAIL"} {vector["name"]}: expected {expected}')
        failed += not ok
    # Absence must not silently opt out of the round policy.
    vector = vectors[0]
    receipt_file.write_text(json.dumps(vector["receipt"]))
    missing = subprocess.run([node, "validator-receipt-check", "--receipt-file", str(receipt_file),
        "--expected-chain-id", vector["expected_chain_id"],
        "--expected-old-public-key", vector["expected_old_public_key"]], capture_output=True, text=True)
    ok = missing.returncode != 0 and missing.stderr.splitlines()[0:1] == [
        "error: validator-receipt-check refused: missing --expected-genesis-round-id"]
    print(f'{"PASS" if ok else "FAIL"} missing_expected_round')
    failed += not ok
print(f"{len(vectors)+1-failed} passed; {failed} failed")
raise SystemExit(bool(failed))
