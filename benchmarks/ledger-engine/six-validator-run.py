#!/usr/bin/env python3
"""Certify transfers with six separate local signers on the carried-over profile."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--work-parent", required=True, type=Path)
    parser.add_argument("--results", required=True, type=Path)
    parser.add_argument("--fastpay-fixture", type=Path)
    parser.add_argument("--blocks", default=4, type=int)
    parser.add_argument("--chain", default="ledger-engine-local-v1")
    parser.add_argument("--bootstrap-with-init", action="store_true")
    args = parser.parse_args()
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
        genesis = root / "genesis.json"
        genesis.write_text(json.dumps(dict(chain_id=args.chain, protocol_version=1, validator_count=6,
            native_supply_atoms=1000000000, replicated_state_v2_activation_height=1,
            ordered_history_v2_activation_height=1, ledger_engine_activation_height=1, ledger_engine_row_version=1,
            consensus_v2_activation_height=1, heartbeat_block_activation_height=1, block_clock_activation_height=1)))
        dirs = [root / f"validator-{i}" for i in range(6)]
        key = root / "faucet.json"
        init = node("init", "--genesis-file", genesis, "--data-dir", dirs[0], "--node-id", dirs[0].name,
                    "--faucet-key-output", key)
        committee = json.loads((dirs[0] / "validator_keys.json").read_text())["validators"]
        faucet = dirs[0] / "faucet_account.json"
        registry = dirs[0] / "validator_registry_genesis.json"
        def restore(d, snapshot, expected):
            return node("engine-checkpoint-import", "--data-dir", d, "--snapshot-dir", snapshot,
                        "--node-id", d.name, "--genesis-file", genesis, "--faucet-account-file", faucet,
                        "--genesis-registry-file", registry, "--expected-state-root", expected)
        if not args.bootstrap_with_init:
            snapshot = root / "origin"
            node("engine-checkpoint-export", "--data-dir", dirs[0], "--snapshot-dir", snapshot)
        for d in dirs[1:]:
            if args.bootstrap_with_init:
                d.mkdir()
                (d/"validator_keys.json").write_text(json.dumps(dict(validators=committee)))
                state = node("init", "--genesis-file", genesis, "--data-dir", d, "--node-id", d.name,
                     "--faucet-account-file", faucet)
                assert state["state_root"] == init["state_root"]
            else:
                restore(d, snapshot, init["state_root"])
        def isolate(i):
            (dirs[i]/"validator_keys.json").write_text(json.dumps(dict(validators=[next(
                r for r in committee if r["node_id"] == dirs[i].name)])))
        for i in range(6):
            isolate(i)
        with contextlib.ExitStack() as reservations:
            for base in range(38010, 50000, 20):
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
        def fixture(action, index):
            subprocess.run([args.fastpay_fixture, action, root, dirs[index].name], check=True)
        def start(i):
            d = dirs[i]
            ready = root / f"ready-{i}"
            ready.unlink(missing_ok=True)
            with (args.results/f"listener-{i}.log").open("a") as log:
                procs[i] = subprocess.Popen([args.binary, "transport-validator-serve", "--unsafe-devnet-file-signer",
                    "--data-dir", d, "--topology", topology, "--key-file", d/"validator_keys.json",
                    "--vote-dir", d/"votes", "--bind-host", "127.0.0.1", "--max-connections", "10000",
                    "--timeout-ms", "90000"], stdout=subprocess.DEVNULL, stderr=log,
                    env={**os.environ, "POSTFIAT_PREWARM_SHIELDED_VERIFIER": "1", "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE": str(ready)})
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
                try: p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()
        try:
            for i in range(6):
                start(i)
            for i in range(6):
                wait(i)
            print("Six local listeners ready", flush=True)
            for height in range(1, args.blocks+1):
                # The round process owns this signer's directory for the round.
                # Five resident validator processes receive votes and commits.
                i = height % 6
                d = dirs[i]
                stop(i)
                batch = root/f"batch-{height}.json"
                kind = "transparent"
                extra = []
                if args.fastpay_fixture and height == 1:
                    kind = "governance"
                    fixture("committee", i)
                    payload = root/"fastpay-payload.json"
                    amendment = root/"fastpay-amendment.json"
                    signed = root/"fastpay-signed.json"
                    node("fastpay-recovery-governance-bootstrap", "--data-dir", d, "--validators",
                         ",".join(p.name for p in dirs), "--payload-file", payload,
                         "--amendment-file", amendment, "--batch-file", batch)
                    authorizations=[]
                    for n, signer in enumerate(dirs):
                        stop(n)
                        auth=root/f"auth-{n}.json"
                        node("governance-authorization-sign","--data-dir",signer,"--amendment-file",amendment,
                             "--validator",signer.name,"--validator-key-file",signer/"validator_keys.json",
                             "--proposal-slot",height,"--expires-at-height",height+8,"--authorization-file",auth)
                        authorizations.append(str(auth))
                    node("governance-amendment-assemble","--data-dir",d,"--amendment-file",amendment,
                         "--authorization-files",",".join(authorizations),"--proposal-slot",height,"--output",signed)
                    node("fastpay-recovery-governance-bootstrap-assemble","--data-dir",d,"--payload-file",payload,
                         "--signed-amendment-file",signed,"--proposal-slot",height,"--batch-file",batch)
                    for n in range(6):
                        if n != i: start(n)
                    for n in range(6):
                        if n != i: wait(n)
                elif args.fastpay_fixture and height in (5,6,7,8):
                    kind = "bridge"
                    if height == 5:
                        node("bridge-batch-domain","--data-dir",d,"--inbound-cap","1000000","--outbound-cap","1000000","--batch-file",batch)
                    elif height == 6:
                        node("bridge-batch-transfer","--data-dir",d,"--direction","inbound","--from","external-account",
                             "--to","pf"+"a"*40,"--amount","10","--witness-id","fixture-witness","--batch-file",batch)
                    else:
                        command = "bridge-batch-pause" if height == 7 else "bridge-batch-resume"
                        node(command,"--data-dir",d,"--batch-file",batch)
                elif args.fastpay_fixture and height == 9:
                    kind = "shielded"
                    seed=root/"orchard-seed"
                    seed.write_text(os.urandom(32).hex())
                    orchard=root/"orchard-key.json"
                    node("orchard-keygen","--master-seed-hex-file",seed,"--key-file",orchard)
                    deposit=root/"orchard-deposit.json"
                    node("orchard-deposit-create","--data-dir",d,"--key-file",key,"--recipient-key-file",orchard,
                         "--deposit-file",deposit,"--amount","40","--fee","2")
                    node("shield-batch-orchard-deposit","--data-dir",d,"--deposit-file",deposit,"--batch-file",batch)
                elif args.fastpay_fixture and height == 2:
                    fixture("deposit", i)
                else:
                    if args.fastpay_fixture and height in (3,4):
                        fixture("order",i)
                        for n in range(6): stop(n)
                        for n in range(5): fixture("sign",n)
                        order=json.loads((root/"order.json").read_text())
                        order["votes"]=[json.loads((root/f"fastpay-vote-{dirs[n].name}.json").read_text()) for n in range(5)]
                        (root/"certificate.json").write_text(json.dumps(order))
                        for n in (range(5) if height==3 else (0,)): fixture("apply",n)
                        for n in range(6):
                            if n != i: start(n)
                        for n in range(6):
                            if n != i: wait(n)
                        if height==4: extra=["--allow-peer-failures","--quorum-early-full-propagation"]
                    node("batch-transfer", "--data-dir", d, "--key-file", key,
                         "--to", "pf"+"a"*40, "--amount", 100, "--batch-file", batch)
                started = time.monotonic()
                report = node("transport-peer-certified-batch-round", "--data-dir", d, "--topology", topology,
                    "--batch-kind", kind, "--batch-file", batch, "--key-file", d/"validator_keys.json",
                    "--require-local-proposer", "--artifact-dir", root/f"round-{height}", "--height", height,
                    "--timeout-ms", 90000, *extra)
                report["process_wall_ms"] = (time.monotonic()-started)*1000
                save(f"round-{height}.json", report)
                assert report["round_ok"] and report["local_accepted_count"] == 1, height
                print(f"Certified height {height}", flush=True)
                if height == 2 and not args.bootstrap_with_init:
                    late = (i+1)%6
                    stop(late)
                    cut = root/"late-cut"
                    exported = node("engine-checkpoint-export", "--data-dir", d, "--snapshot-dir", cut)
                    old = dirs[late].with_name(dirs[late].name+"-retired")
                    dirs[late].rename(old)
                    joined = restore(dirs[late], cut, exported["state_root"])
                    isolate(late)
                    assert joined == exported
                    start(late)
                    wait(late)
                    print(f"Checkpoint join at height {height}", flush=True)
                start(i)
                wait(i)
            for i in list(procs):
                stop(i)
            histories = []
            for i, d in enumerate(dirs):
                result = node("blocks", "--data-dir", d)
                blocks = result["blocks"] if isinstance(result, dict) else result
                if args.fastpay_fixture:
                    assert len(blocks[2]["fastpay_pre_state_effects"]) == 1
                    assert not blocks[3].get("fastpay_pre_state_effects")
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
