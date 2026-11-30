#!/usr/bin/env python3
"""Run the public make(message)/check commands against the shared public vectors."""
import argparse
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
        receipt_file.write_text(json.dumps(vector["receipt"]))
        result = subprocess.run([node, "validator-receipt-check", "--receipt-file", str(receipt_file),
            "--expected-chain-id", vector["expected_chain_id"], "--expected-old-public-key", vector["expected_old_public_key"]],
            capture_output=True, text=True)
        expected = vector["expected"]
        if expected == "accepted":
            try:
                ok = result.returncode == 0 and json.loads(result.stdout)["accepted"] is True
            except (ValueError, KeyError):
                ok = False
            body_file.write_text(json.dumps(vector["receipt"]["body"]))
            message = subprocess.run([node,"validator-receipt-make","--body-file",str(body_file),"--print-signing-message"], capture_output=True,text=True)
            ok = ok and message.returncode == 0 and message.stdout == vector["signing_message"] + "\n"
        else:
            # The node prints its existing usage help after the error line.
            ok = result.returncode != 0 and result.stderr.splitlines()[0:1] == ["error: validator-receipt-check refused: " + expected]
        print(f'{"PASS" if ok else "FAIL"} {vector["name"]}: expected {expected}')
        failed += not ok
print(f"{len(vectors)-failed} passed; {failed} failed")
raise SystemExit(bool(failed))
