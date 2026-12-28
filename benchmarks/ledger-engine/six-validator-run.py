#!/usr/bin/env python3
"""Certify transfers with six separate local signers on a registered root-key engine chain."""
import argparse
import contextlib
import json
import os
import queue
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import threading

from engine_profile import create_profile, install_signer, payment_batch, prepare_payments
from resident_session import read_rounds, receive_round


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--work-parent", required=True, type=Path)
    parser.add_argument("--results", required=True, type=Path)
    parser.add_argument("--blocks", default=4, type=int)
    parser.add_argument("--chain", default="ledger-engine-local-v1")
    parser.add_argument("--bootstrap-with-init", action="store_true")
    parser.add_argument("--late-start", action="store_true",
                        help="start validator 5 from the height-2 checkpoint after the original five certify it")
    parser.add_argument("--resident-from-height", type=int,
                        help="keep six rotating signers resident for the remaining transfer heights")
    args = parser.parse_args()
    if args.late_start and (args.bootstrap_with_init or args.blocks < 3):
        parser.error("--late-start requires checkpoint bootstrap and at least three blocks")
    if args.resident_from_height is not None:
        minimum = 3
        if args.chain != "ledger-engine-growth-1" or not minimum <= args.resident_from_height <= args.blocks:
            parser.error(f"resident transfers require the fresh growth chain and a start height in {minimum}..{args.blocks}")
    initial_signers = range(5 if args.late_start else 6)
    os.umask(0o077)
    args.results.mkdir(parents=True, exist_ok=True)

    def node(*argv):
        p = subprocess.run([args.binary, *map(str, argv)], capture_output=True, text=True, timeout=1800)
        if p.returncode:
            raise RuntimeError(f"{argv[0]}: {p.stderr.split('usage:')[0][:1600]}")
        return json.loads(p.stdout)

    def save(name, value):
        (args.results / name).write_text(json.dumps(value, indent=2) + "\n")

    with tempfile.TemporaryDirectory(dir=args.work_parent, prefix="six-engine-") as tmp:
        root = Path(tmp)
        genesis = create_profile(args.binary, root, args.chain)
        dirs = [root / f"validator-{i}" for i in range(6)]
        key = root / "faucet.json"
        init = node("init", "--genesis-file", genesis, "--data-dir", dirs[0], "--node-id", dirs[0].name,
                    "--faucet-key-output", key)
        prepare_payments(args.binary, root)
        faucet = dirs[0] / "faucet_account.json"
        registry = dirs[0] / "validator_registry_genesis.json"

        def restore(d, snapshot, expected):
            return node("engine-checkpoint-import", "--data-dir", d, "--snapshot-dir", snapshot,
                        "--node-id", d.name, "--genesis-file", genesis, "--faucet-account-file", faucet,
                        "--genesis-registry-file", registry, "--expected-state-root", expected)

        if not args.bootstrap_with_init:
            snapshot = root / "origin"
            node("engine-checkpoint-export", "--data-dir", dirs[0], "--snapshot-dir", snapshot)
        for index in list(initial_signers)[1:]:
            d = dirs[index]
            if args.bootstrap_with_init:
                state = node("init", "--genesis-file", genesis, "--data-dir", d, "--node-id", d.name,
                             "--faucet-account-file", faucet)
                assert state["state_root"] == init["state_root"]
            else:
                restore(d, snapshot, init["state_root"])
        for i in initial_signers:
            install_signer(genesis, dirs[i])
        with contextlib.ExitStack() as reservations:
            # Keep restart listeners outside the Linux ephemeral source-port range.
            for base in range(20010, 22000, 20):
                sockets = []
                try:
                    for port in [base+offset+2*i for i in range(6) for offset in (0, 100)]:
                        sock = socket.socket()
                        sockets.append(sock)
                        sock.bind(("127.0.0.1", port))
                    break
                except OSError:
                    for sock in sockets:
                        sock.close()
            else:
                raise RuntimeError("no free loopback ports")
            for sock in sockets:
                reservations.callback(sock.close)
            topology = root / "topology.json"
            node("topology", "--genesis-file", genesis, "--base-port", base, "--rpc-base-port", base+100,
                 "--hosts", ",".join(["127.0.0.1"]*6), "--output", topology)
        procs = {}
        responses = {}

        def start(i, resident=False):
            d = dirs[i]
            ready = root / f"ready-{i}"
            ready.unlink(missing_ok=True)
            with (args.results/f"listener-{i}.log").open("a") as log:
                command = ["engine-benchmark-session", "--faucet-key-file", key] if resident else ["transport-validator-serve"]
                procs[i] = subprocess.Popen([args.binary, *command, "--unsafe-devnet-file-signer",
                    "--data-dir", d, "--topology", topology, "--key-file", d/"validator_keys.json",
                    "--vote-dir", d/"votes", "--bind-host", "127.0.0.1", "--max-connections", "10000",
                    "--timeout-ms", "90000"], stdout=subprocess.PIPE if resident else subprocess.DEVNULL,
                    stdin=subprocess.PIPE if resident else None, text=True, stderr=log,
                    env={**os.environ, "POSTFIAT_PREWARM_SHIELDED_VERIFIER": "1", "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE": str(ready)})
            if resident:
                responses[i] = queue.Queue()
                threading.Thread(target=read_rounds, args=(procs[i].stdout, responses[i]), daemon=True).start()

        def wait(i):
            deadline = time.monotonic()+900
            while not (root/f"ready-{i}").exists():
                if procs[i].poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError(f"listener {i} failed readiness")
                time.sleep(0.1)

        def stop(i):
            p = procs.pop(i, None)
            if p and p.poll() is None:
                p.terminate()
                try:
                    p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()

        def observe_checkpoint(height):
            if args.blocks >= 256 and (height == 1 or height % 256 == 0):
                selected = {}
                deadline = time.monotonic() + 600
                while time.monotonic() < deadline:
                    for n in list(procs):
                        engine = dirs[n] / "ledger-engine"
                        pointer = (engine / "CURRENT").read_bytes().hex()
                        with (engine / "gen" / pointer / "manifest").open("rb") as manifest:
                            manifest.seek(54)
                            cut_height = int.from_bytes(manifest.read(8), "big")
                        if cut_height == height:
                            selected[dirs[n].name] = pointer
                    if len(selected) == len(procs):
                        break
                    time.sleep(0.05)
                assert len(selected) == len(procs), (height, sorted(selected))
                save(f"checkpoint-{height}.json", selected)

        try:
            for i in initial_signers:
                start(i)
            for i in initial_signers:
                wait(i)
            print(f"{len(initial_signers)} local listeners ready", flush=True)
            for height in range(1, args.blocks+1):
                if height == args.resident_from_height:
                    for n in list(procs):
                        stop(n)
                    for n in range(6):
                        start(n, resident=True)
                    for n in range(6):
                        wait(n)
                if args.resident_from_height is not None and height >= args.resident_from_height:
                    i = height % 6
                    procs[i].stdin.write(f"{height}\n")
                    procs[i].stdin.flush()
                    result = receive_round(responses[i], height)
                    assert result["round_ok"] and result["all_sends_verified"] and result["local_accepted_count"] == 1
                    states = [result["local_state"], *(send["ack"]["certified_state"] for send in result["sends"])]
                    assert {state["node_id"] for state in states} == {d.name for d in dirs}
                    assert {state["block_height"] for state in states} == {height}
                    assert len({(state["state_root"], state["block_tip_hash"]) for state in states}) == 1
                    save(f"round-{height}.json", result)
                    observe_checkpoint(height)
                    print(f"Certified height {height}", flush=True)
                    continue
                # The round process owns this signer's directory for the round.
                # Five resident validator processes receive votes and commits.
                i = height % 6
                d = dirs[i]
                stop(i)
                batch = root/f"batch-{height}.json"
                extra = ["--allow-peer-failures"] if args.late_start and height <= 2 else []
                payment_batch(node, root, d, height, batch)
                started = time.monotonic()
                report = node("transport-peer-certified-batch-round", "--data-dir", d, "--topology", topology,
                    "--batch-kind", "transparent", "--batch-file", batch, "--key-file", d/"validator_keys.json",
                    "--require-local-proposer", "--artifact-dir", root/f"round-{height}", "--height", height,
                    "--timeout-ms", 90000, *extra)
                report["process_wall_ms"] = (time.monotonic()-started)*1000
                save(f"round-{height}.json", report)
                assert report["round_ok"] and report["local_accepted_count"] == 1, height
                if args.late_start and height <= 2:
                    assert report["certification"]["vote_count"] == 5
                    assert {s["to"] for s in report["sends"] if s["verified"]} == {
                        dirs[n].name for n in initial_signers if n != i
                    }
                print(f"Certified height {height}", flush=True)
                if height == 2 and not args.bootstrap_with_init:
                    late = 5 if args.late_start else (i+1)%6
                    stop(late)
                    cut = root/"late-cut"
                    exported = node("engine-checkpoint-export", "--data-dir", d, "--snapshot-dir", cut)
                    old = dirs[late].with_name(dirs[late].name+"-retired")
                    if args.late_start:
                        assert not dirs[late].exists()
                    else:
                        dirs[late].rename(old)
                    joined = restore(dirs[late], cut, exported["state_root"])
                    install_signer(genesis, dirs[late])
                    assert joined == exported
                    start(late)
                    wait(late)
                    print(f"Checkpoint join at height {height}", flush=True)
                start(i)
                wait(i)
                observe_checkpoint(height)
            for i in list(procs):
                stop(i)
            histories = []
            for i, d in enumerate(dirs):
                result = node("blocks", "--data-dir", d)
                blocks = result["blocks"] if isinstance(result, dict) else result
                history = [(b["header"]["height"], b["header"]["block_hash"], b["header"]["state_root"]) for b in blocks]
                assert len(history) == args.blocks
                histories.append(history)
            assert all(history == histories[0] for history in histories)
            save("six-histories.json", histories)
            print(f"All six roots agree at all {args.blocks} heights", flush=True)
        finally:
            for i in list(procs):
                stop(i)


if __name__ == "__main__":
    main()
