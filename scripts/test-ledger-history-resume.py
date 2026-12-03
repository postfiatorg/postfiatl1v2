"""Compare interrupted certified replay and SDK consumption against one local chain."""
import argparse
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from postfiat_rpc import PostFiatRpcClient
from postfiat_rpc.history_sync import LedgerCheckpoint, iter_ledger_history


def run(binary, command, data_dir, *args, expect_error=False):
    proc = subprocess.run([binary, command, "--data-dir", data_dir, *map(str, args)],
                          capture_output=True, text=True, timeout=120)
    if expect_error:
        assert proc.returncode != 0, command
        return proc.stderr
    if proc.returncode:
        raise RuntimeError(f"{command}: {proc.stderr}")
    return json.loads(proc.stdout)


def reader_worker(endpoint, cursor_file, stop):
    client = PostFiatRpcClient(endpoint)
    for _, cursor in iter_ledger_history(client, LedgerCheckpoint.load(cursor_file), page_size=2):
        cursor.save(cursor_file)
        print(json.dumps([cursor.height, cursor.block_hash, cursor.state_root]), flush=True)
        if cursor.height == stop:
            os._exit(73)  # Drop the process and its in-memory RPC client immediately.


def replay(binary, root, source, genesis, endpoint):
    client = PostFiatRpcClient(endpoint)
    headers = [b["header"] for b in client.blocks(from_height=1, limit=4)]
    expected = [(h["height"], h["block_hash"], h["state_root"]) for h in headers]
    assert len(expected) == 4
    baseline = root / "baseline"
    shutil.copytree(genesis, baseline)
    def catch_up(dest, *extra, expect_error=False):
        return run(binary, "rpc-catch-up", dest, "--source-host", "127.0.0.1",
                   "--source-rpc-port", client.endpoint.port, *extra, expect_error=expect_error)

    catch_up(baseline)
    assert not (baseline / "ledger-history-checkpoint.json").exists()
    baseline_blocks = run(binary, "blocks", baseline, "--from-height", 1, "--limit", 4)
    baseline_tip = run(binary, "status", baseline)
    assert [b["header"] for b in baseline_blocks] == headers

    for cut in (1, 2, 3):
        dest = root / f"resume-{cut}"
        shutil.copytree(genesis, dest)
        # Fail certificate persistence for the next block, inside a single
        # multi-block catch-up, after the first cut blocks committed normally.
        fault = dest / "rpc_catchup" / f"height-{cut + 1}" / "block-certificate.json"
        fault.mkdir(parents=True)
        error = catch_up(dest, "--checkpoint-history", expect_error=True)
        assert f"certificate reconstruction failed for block {cut + 1}" in error, error
        fault.rmdir()
        cursor_path = dest / "ledger-history-checkpoint.json"
        boundary = LedgerCheckpoint.load(cursor_path)
        assert (boundary.height, boundary.block_hash, boundary.state_root) == expected[cut-1]
        suffix = [c.block_hash for _, c in iter_ledger_history(client, boundary)]
        assert suffix == [h for _, h, _ in expected[cut:]]

        if cut == 2:
            # Model loss of the latest cursor rename after ledger commit.
            old = next(iter_ledger_history(client))[1]
            old.save(cursor_path)
        if cut == 3:
            # A wrong saved root must fail before advancing the ledger.
            record = json.loads(cursor_path.read_text())
            record["state_root"] = "wrong"
            cursor_path.write_text(json.dumps(record))
            assert "differs from local tip" in catch_up(dest, "--checkpoint-history", expect_error=True)
            boundary.save(cursor_path)
        report = catch_up(dest, "--checkpoint-history")
        assert report["applied_count"] == 4 - cut
        assert run(binary, "blocks", dest, "--from-height", 1, "--limit", 4) == baseline_blocks
        assert run(binary, "status", dest)["state_root"] == baseline_tip["state_root"]
        assert LedgerCheckpoint.load(cursor_path).state_root == baseline_tip["state_root"]
        assert catch_up(dest, "--checkpoint-history")["applied_count"] == 0

        cursor_file = root / f"reader-{cut}.json"
        worker = [sys.executable, __file__, "--reader", endpoint, str(cursor_file)]
        first = subprocess.run([*worker, str(cut)], capture_output=True, text=True, timeout=60)
        assert first.returncode == 73, first.stderr
        second = subprocess.check_output([*worker, "0"], text=True, timeout=60)
        observed = [tuple(json.loads(line)) for line in (first.stdout + second).splitlines()]
        assert observed == expected
        print(f"boundary={cut} Rust records and state root match; restarted SDK sequence matches")
    print("uninterrupted baseline (height, block hash, state root):", json.dumps(expected))


def main(binary):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source = root / "source"
        genesis = root / "genesis"
        key = root / "faucet.json"
        run(binary, "init", source, "--chain-id", "postfiat-local", "--node-id", "validator-0",
            "--validators", 1, "--faucet-key-output", key)
        shutil.copytree(source, genesis)
        for height in range(1, 5):
            batch = root / f"batch-{height}.json"
            run(binary, "batch-transfer", source, "--key-file", key, "--to", "pf" + "1"*38,
                "--amount", height, "--batch-file", batch)
            run(binary, "apply-batch", source, "--batch-file", batch)

        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        ready = root / "ready.json"
        with subprocess.Popen([binary, "rpc-serve", "--unsafe-devnet-json-storage", "--data-dir",
                               source, "--port", str(port), "--ready-file", ready],
                              stdout=subprocess.DEVNULL) as server:
            try:
                deadline = time.monotonic() + 30
                while not ready.exists():
                    if server.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("local RPC server did not start")
                    time.sleep(0.05)
                replay(binary, root, source, genesis, f"127.0.0.1:{port}")
            finally:
                server.terminate()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--node", type=Path)
    mode.add_argument("--reader", nargs=3)
    args = parser.parse_args()
    if args.reader:
        reader_worker(args.reader[0], Path(args.reader[1]), int(args.reader[2]))
    else:
        main(args.node.resolve())
