#!/usr/bin/env python3
"""Check a signed NAVCoin export fixture, local EVM mint rules and Ethereum fork pause state."""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
PAUSE_CONTROLLERS = {
    "wA666": "0x9a0262c0572fb4db08765408eb225e207f40c3d9",
    "wBMNRC": "0xca88fc8f873e2b59c1e1b3c86578aa36090469a7",
}


def rpc(url, method, params):
    body = json.dumps(dict(jsonrpc="2.0", id=1, method=method, params=params)).encode()
    request = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as response:
        data = json.load(response)
    if "error" in data:
        raise RuntimeError(f"{method} failed")
    return data["result"]


@contextlib.contextmanager
def fork(args):
    if args.fork:
        parsed = urllib.parse.urlsplit(args.fork)
        if parsed.scheme != "http" or parsed.hostname not in ("127.0.0.1", "localhost", "::1"):
            raise ValueError("--fork requires a loopback Anvil fork")
        yield args.fork
        return
    block = args.block or int(rpc(args.upstream, "eth_getBlockByNumber", ["finalized", False])["number"], 16)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    url = f"http://127.0.0.1:{port}"
    with subprocess.Popen(["anvil", "--host", "127.0.0.1", "--port", str(port), "--accounts", "0",
                           "--chain-id", "31337", "--fork-url", args.upstream,
                           "--fork-block-number", str(block), "--silent"], stdout=subprocess.DEVNULL) as child:
        try:
            for _ in range(100):
                if child.poll() is not None:
                    raise RuntimeError("Anvil exited during startup")
                try:
                    rpc(url, "web3_clientVersion", [])
                    break
                except OSError:
                    time.sleep(0.2)
            else:
                raise RuntimeError("Anvil startup timed out")
            yield url
        finally:
            child.terminate()


def run_suite(command, pattern, required):
    print("$", " ".join(command), flush=True)
    result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    print(result.stdout, end="")
    result.check_returncode()
    passed = set(re.findall(pattern, result.stdout, re.MULTILINE))
    if missing := set(required) - passed:
        raise ValueError(f"Missing passing checks: {sorted(missing)}")
    return [{"label": label, "test": name, "passed": True} for name, label in required.items()]


def execute_guest():
    program = ROOT / "programs/pftl-uniswap-receipt-v2"
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    elf = target / "export-elf/pftl-uniswap-receipt-v2-program"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), SP1_PROVER="cpu")
    if not elf.is_file():
        subprocess.run([str(program / "build.sh")], env=env, check=True)
    manifest = json.loads((program / "program-info.json").read_text())
    if hashlib.sha256(elf.read_bytes()).hexdigest() != manifest["elf_sha256"]:
        raise ValueError("Guest ELF differs from program-info.json. Rebuild with build.sh.")
    host = ["cargo", "run", "--locked", "--release", "--manifest-path",
            "tools/pftl-uniswap-prover/Cargo.toml", "--"]
    runs = {}
    with tempfile.TemporaryDirectory() as tmp:
        derived = Path(tmp) / "program-info.json"
        subprocess.run([*host, "program-info", "--elf", str(elf), "--output", str(derived)],
                       cwd=ROOT, env=env, check=True)
        if json.loads(derived.read_text()) != manifest:
            raise ValueError("Derived SP1 program identity differs from program-info.json")
        for name in ("export", "rotation", "rotation-child"):
            out = Path(tmp) / name
            subprocess.run([*host, "export-v2", "--require-prover", "cpu", "--elf", str(elf),
                            "--witness", str(program / "fixtures" / f"{name}.json"), "--output-dir", str(out)],
                           cwd=ROOT, env=env, check=True)
            values = (out / "public-values.bin").read_bytes()
            expected = ROOT / "crates/ethereum-contracts/test/fixtures" / f"navcoin-{name}-values.bin"
            if values != expected.read_bytes():
                raise ValueError(f"{name} guest output differs from Solidity fixture")
            detail = json.loads((out / "execute-report.json").read_text())
            runs[name] = {"cycles": detail["instruction_count"], "public_values_bytes": len(values),
                          "public_values_sha256": hashlib.sha256(values).hexdigest()}
    return {**manifest, **runs["export"], "executions": runs, "groth16_proofs_verified": 0}


def check(url):
    if "anvil" not in rpc(url, "web3_clientVersion", []).lower() or rpc(url, "eth_chainId", []) != "0x7a69":
        raise ValueError("Expected Anvil on chain 31337")
    info = rpc(url, "anvil_nodeInfo", [])
    raw_block = info["forkConfig"]["forkBlockNumber"]
    if raw_block is None:
        raise ValueError("Anvil has no upstream fork")
    block = int(str(raw_block), 0)
    if rpc(url, "eth_blockNumber", []) != hex(block):
        raise ValueError("Use an untouched fork at its upstream block")
    header = rpc(url, "eth_getBlockByNumber", [hex(block), False])
    if rpc(url, "eth_getBlockByNumber", ["0x0", False])["hash"] != (
        "0xd4e56740f876aef8c010b86a40d5f56745a118d0906a34e69aec8c0db1cb8fa3"
    ):
        raise ValueError("Expected Ethereum mainnet genesis on the fork")
    checks = []
    def call(address, signature):
        return subprocess.check_output(["cast", "call", "--rpc-url", url, "--block", str(block),
                                        address, signature], text=True).strip()

    selector = subprocess.check_output(["cast", "sig", "mintPaused()"], text=True).strip()
    for symbol, addr in PAUSE_CONTROLLERS.items():
        token = call(addr, "wrappedToken()(address)")
        if json.loads(call(token, "symbol()(string)")) != symbol or call(token, "controller()(address)").lower() != addr:
            raise ValueError(f"Token/controller identity differs for {symbol}")
        result = rpc(url, "eth_call", [{"to": addr, "data": selector}, hex(block)])
        print(f"eth_call {symbol} {addr} mintPaused() at {block}: {result}", flush=True)
        if result != "0x" + "0" * 63 + "1":
            raise ValueError(f"{symbol} mint pause not confirmed")
        checks.append({"label": f"{symbol} mint paused", "passed": True, "controller": addr, "token": token, "result": result})
    checks += run_suite(["cargo", "test", "--locked", "-p", "postfiat-pftl-uniswap-proofs",
                         "--lib", "tests::export_v2::"], r"^test tests::export_v2::(\w+) \.\.\. ok$", {
        "chain_signed_rotation_and_its_child_verify": "Chain-signed six-validator rotation and its child accepted",
        "authorization_epoch_is_one_below_the_signed_block_epoch": "Authorization epoch is one below the signed block epoch",
        "v1_entry_points_keep_their_rule_and_v2_entry_points_follow_the_chain": "V1 entry points unchanged; the V2 guest follows the chain",
        "interior_block_text_and_batch_kind_are_bound_by_its_quorum": "Interior block text and batch kind bound by its quorum",
        "delayed_update_cannot_be_applied_early_or_skipped": "Delayed registry update cannot be applied early or skipped",
        "governance_endpoint_requires_an_authenticated_non_governance_child": "Governance requires a signed non-governance child",
        "invalid_rotation_votes_rejected": "Fewer, duplicate, reordered and unknown votes rejected",
        "non_contiguous_signed_heights_rejected": "Gap between signed block heights rejected",
        "signed_20_bps_export_and_valid_ancestry_accepted": "Signed 20 bps export accepted",
        "forged_committee_rejected_by_signed_ancestry": "Forged committee rejected",
        "disagreeing_route_rejected": "Mismatched route digest rejected",
        "either_multiplier_changes_committed_route": "Both multipliers bound",
        "later_signed_checkpoint_preserves_source_identity": "Later signed checkpoint preserves receipt ID",
    })
    checks += run_suite(["forge", "test", "--root", "crates/ethereum-contracts", "--match-contract",
                         "^PFTLReceiptFinalityVerifierV2Test$", "--fork-url", url, "--fork-block-number", str(block)],
                        r"^\[PASS\] (\w+)\(", {
        "testConstructorPinsVerifierAndSizeBounds": "Constructor verifies runtime, selector, empty-proof rejection and size bounds",
        "testVerifierSelectorAndRuntimeArePinned": "Changed verifier runtime or proof selector rejected",
        "testBothReceiptPathsVerifyBeforeDecode": "Receipt proof checked before decoding for mint and cancellation",
        "testReceiptRequiresForwardSegmentEvenAtKnownResult": "Recorded result still requires a forward segment",
        "testCheckpointCannotExtendRetiredAnchor": "Checkpoint cannot extend a retired tip",
        "testReceiptCannotExtendRetiredAnchor": "Receipt cannot extend a retired tip",
        "testPausedPastDeadlineCanCancelAndNeverMint": "Paused export cancels after deadline and emits refund event",
        "testExpiredCancelBindsPacketAndCanRetry": "Expired export cancels only with the committed packet",
        "testMintedReceiptCannotCancel": "Minted receipt cannot be cancelled",
        "testSixValidatorRotationCallOrder": "Rotation installs new authority and rejects out-of-order calls",
        "testVerifierPinsRecordedGuestKey": "Verifier pins the recorded guest key",
        "testPausedProductionControllerPreservesReceipt": "Paused controller preserves the receipt",
        "testDifferentBaseRouteCannotUseProof": "Different base route rejected",
        "testSignedExportMintsThroughBoundController": "Signed 20 bps output authorizes the fixture mint",
        "testSignedGuestTupleDecodes": "Signed guest output decodes in Solidity",
        "testGenuinePriorCannotIntroduceUnprovenCheckpoint": "Unproven checkpoint rejected",
        "testReusedProofNullifierRejected": "Used proof nullifier rejected",
        "testValidAncestryMintsExactlyOnce": "Valid ancestry mints once",
        "testStaleCheckpointRejected": "Non-advancing checkpoint rejected",
        "testRejectsMadeUpCommittee": "Untrusted starting authority rejected",
        "testChangedPacketOrRouteRejected": "Changed mint destination or terms rejected",
        "testRejectsSameReceiptReProvedAgainstLaterCheckpoint": "Later-checkpoint replay rejected",
        "testRevertedMintRollsBackAndCanRetry": "Failed mint rolls back",
        "testPlantedAcceptanceCannotAuthorizeMint": "Prior acceptance cannot authorize mint",
        "testUnknownPriorAndAbsentSegmentRejected": "Unknown prior and absent ancestry rejected",
        "testUnprovenValuesRejectedBeforeDecoding": "Invalid proof rejected before decoding",
    })
    return {"schema": "navcoin-export-fork-checks-v1", "block": block, "block_hash": header["hash"],
            "scope": "SP1 executed a synthetic export and two checkpoints the node exported from a six-validator "
                     "chain run. EVM tests used a proof double. Zero Groth16 proofs verified.",
            "checks": checks}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fork", help="existing untouched loopback Anvil fork on chain 31337")
    parser.add_argument("--upstream", default="https://ethereum-rpc.publicnode.com", help="read-only Ethereum fork source")
    parser.add_argument("--block", type=int, help="fork at this block (default: finalized)")
    parser.add_argument("--output", type=Path, required=True, help="new JSON report to open in NAV Markets")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("choose a new report path")
    guest = execute_guest()
    with fork(args) as url:
        report = check(url)
    report["guest"] = guest
    report["checks"].insert(0, {"label": "Derived guest key and three SP1 executions match the Solidity fixtures", "passed": True})
    with tempfile.NamedTemporaryFile(dir=args.output.parent, mode="w", delete=False) as out:
        json.dump(report, out, indent=2)
        out.write("\n")
    path = Path(out.name)
    try:
        args.output.hardlink_to(path)
    finally:
        path.unlink()
    print(f'{len(report["checks"])} checks passed at block {report["block"]} ({report["block_hash"]}). Report: {args.output}')


if __name__ == "__main__":
    try:
        main()
    except (ValueError, RuntimeError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
