#!/usr/bin/env python3
"""Certify transfers with six separate local signers on the carried-over profile."""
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

from resident_session import read_rounds, receive_round


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--work-parent", required=True, type=Path)
    parser.add_argument("--results", required=True, type=Path)
    scenario = parser.add_mutually_exclusive_group()
    scenario.add_argument("--fastpay-fixture", type=Path, help="exercise the signed multi-domain fixture sequence")
    parser.add_argument("--blocks", default=4, type=int)
    parser.add_argument("--chain", default="ledger-engine-local-v1")
    parser.add_argument("--bootstrap-with-init", action="store_true")
    parser.add_argument("--late-start", action="store_true",
                        help="start validator 5 from the height-2 checkpoint after the original five certify it")
    parser.add_argument("--resident-from-height", type=int,
                        help="keep six rotating signers resident for the remaining transfer heights")
    scenario.add_argument("--cobalt-transition", action="store_true",
                        help="certify the validator-set, crypto-policy and bridge-witness amendments from devnet-cobalt-transition")
    args = parser.parse_args()
    if args.cobalt_transition and args.late_start:
        parser.error("--late-start requires a transfer or mixed sequence")
    if args.cobalt_transition and args.blocks != 3:
        parser.error("--cobalt-transition requires --blocks 3")
    if args.late_start and (args.bootstrap_with_init or args.blocks < 3):
        parser.error("--late-start requires checkpoint bootstrap and at least three blocks")
    if args.resident_from_height is not None:
        minimum = 30 if args.fastpay_fixture else 3
        if (args.chain != "ledger-engine-growth-1" or args.cobalt_transition
                or not minimum <= args.resident_from_height <= args.blocks):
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
        for index in list(initial_signers)[1:]:
            d = dirs[index]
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
        for i in initial_signers:
            isolate(i)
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
        def fixture(action, index):
            subprocess.run([args.fastpay_fixture, action, root, dirs[index].name], check=True)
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
                try: p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()
        def owned_value(index, owner):
            inventory = node("owned-objects", "--data-dir", dirs[index],
                             "--owner-public-key-hex", owner, "--asset", "PFT")
            return int(inventory["total_value"])

        def sign_amendment(amendment, signed, d, height):
            authorizations=[]
            participants = [n for n, peer in enumerate(dirs) if peer.is_dir()]
            for n in participants:
                signer = dirs[n]
                stop(n)
                auth=root/f"auth-{n}.json"
                node("governance-authorization-sign","--data-dir",signer,"--amendment-file",amendment,
                     "--validator",signer.name,"--validator-key-file",signer/"validator_keys.json",
                     "--proposal-slot",height,"--expires-at-height",height+8,"--authorization-file",auth)
                authorizations.append(str(auth))
            node("governance-amendment-assemble","--data-dir",d,"--amendment-file",amendment,
                 "--authorization-files",",".join(authorizations),"--proposal-slot",height,"--output",signed)
            peers = [index for index in participants if dirs[index] != d]
            for index in peers:
                start(index)
            for index in peers:
                wait(index)

        def rotation_batch(proposer, height, batch):
            subject = dirs[5].name
            voters = ",".join(d.name for d in dirs)
            old = json.loads((proposer / "validator_registry.json").read_text())
            new = json.loads(json.dumps(old))
            fresh = root / "rotation-origin"
            node("init", "--data-dir", fresh, "--genesis-file", genesis, "--node-id", subject,
                 "--faucet-account-file", faucet)
            signer = next(k for k in json.loads((fresh / "validator_keys.json").read_text())["validators"]
                          if k["node_id"] == subject)
            (root / "replacement-signer.json").write_text(json.dumps(dict(validators=[signer])))
            prior = next(r for r in old["validators"] if r["node_id"] == subject)
            following = next(r for r in new["validators"] if r["node_id"] == subject)
            following["public_key_hex"] = signer["public_key_hex"]
            registry_file = root / "rotation-registry.json"
            def registry_root(value):
                registry_file.write_text(json.dumps(value))
                return node("validator-registry-root", "--data-dir", proposer, "--registry-file", registry_file,
                            "--validators", voters)["registry_root"]
            old_entry, new_entry = root / "old-record.json", root / "new-record.json"
            old_entry.write_text(json.dumps(dict(prior, active=True)))
            new_entry.write_text(json.dumps(dict(following, active=True)))
            unsigned, signed = root / "rotation.json", root / "signed-rotation.json"
            node("validator-registry-update", "--data-dir", proposer, "--validators", voters, "--support", voters,
                 "--activation-height", height + 1, "--previous-registry-root", registry_root(old),
                 "--new-registry-root", registry_root(new), "--previous-validators", voters, "--new-validators", voters,
                 "--operation", "rotate_key", "--subject-node-id", subject, "--previous-record-file", old_entry,
                 "--new-record-file", new_entry, "--update-file", unsigned)
            auth = []
            for n, d in enumerate(dirs):
                stop(n)
                path = root / f"registry-authorization-{n}.json"
                node("validator-registry-authorization-sign", "--data-dir", d, "--update-file", unsigned,
                     "--validator", d.name, "--validator-key-file", d / "validator_keys.json", "--proposal-slot", height,
                     "--expires-at-height", height + 8, "--authorization-file", path)
                auth.append(str(path))
            node("validator-registry-update-assemble", "--data-dir", proposer, "--update-file", unsigned,
                 "--authorization-files", ",".join(auth), "--proposal-slot", height, "--output", signed)
            node("governance-batch", "--data-dir", proposer, "--registry-update-file", signed, "--batch-file", batch)
            for n, d in enumerate(dirs):
                if d != proposer:
                    start(n)
                    wait(n)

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
                kind = "transparent"
                extra = ["--allow-peer-failures"] if args.late_start and height <= 2 else []
                if args.fastpay_fixture and height == 1:
                    kind = "governance"
                    fixture("committee", i)
                    payload = root/"fastpay-payload.json"
                    amendment = root/"fastpay-amendment.json"
                    signed = root/"fastpay-signed.json"
                    node("fastpay-recovery-governance-bootstrap", "--data-dir", d, "--validators",
                         ",".join(p.name for p in dirs), "--support", ",".join(dirs[n].name for n in initial_signers), "--payload-file", payload,
                         "--amendment-file", amendment, "--batch-file", batch)
                    sign_amendment(amendment, signed, d, height)
                    node("fastpay-recovery-governance-bootstrap-assemble","--data-dir",d,"--payload-file",payload,
                         "--signed-amendment-file",signed,"--proposal-slot",height,"--batch-file",batch)
                elif args.fastpay_fixture and height == 27:
                    kind = "governance"
                    rotation_batch(d, height, batch)
                elif args.cobalt_transition:
                    kind = "governance"
                    command, flag, value = [
                        ("ratify-validator-set", "--validator-count", 6),
                        ("ratify-crypto-policy", "--version", 2),
                        ("ratify-bridge-witness-epoch", "--witness-epoch", 2),
                    ][height - 1]
                    validators = ",".join(p.name for p in dirs)
                    amendment, signed = root/"amendment.json", root/"signed.json"
                    node(command, "--data-dir", d, "--validators", validators, "--support", validators,
                         flag, value, "--amendment-file", amendment)
                    sign_amendment(amendment, signed, d, height)
                    node("governance-batch", "--data-dir", d, "--amendment-file", signed, "--batch-file", batch)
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
                elif args.fastpay_fixture and height in (10, 11):
                    kind = "shielded"
                    orchard = root/"orchard-key.json"
                    action = root/f"orchard-action-{height}.json"
                    scan = node("orchard-scan", "--data-dir", d, "--key-file", orchard)
                    note = max((r for r in scan["outputs"] if not r["spent"]), key=lambda r:r["value"])
                    if height == 10:
                        node("orchard-spend-create", "--data-dir", d, "--key-file", orchard, "--input-output-index", note["output_index"],
                             "--recipient-key-file", orchard, "--amount", "25", "--fee", "2", "--action-file", action)
                        node("shield-batch-orchard", "--data-dir", d, "--action-file", action, "--batch-file", batch)
                    else:
                        destination = json.loads(faucet.read_text())["address"]
                        node("orchard-withdraw-create", "--data-dir", d, "--key-file", orchard, "--input-output-index", note["output_index"],
                             "--to", destination, "--amount", "10", "--fee", "2", "--action-file", action)
                        node("shield-batch-orchard-withdraw", "--data-dir", d, "--action-file", action, "--to", destination,
                             "--amount", "10", "--fee", "2", "--batch-file", batch)
                elif args.fastpay_fixture and height == 14:
                    seed = root/"holder-seed"
                    seed.write_text(os.urandom(32).hex())
                    holder = node("wallet-keygen", "--master-seed-hex-file", seed, "--chain-id", args.chain,
                                  "--key-file", root/"holder.json", "--backup-file", root/"holder-backup.json")
                    node("batch-transfer", "--data-dir", d, "--key-file", key, "--to", holder["address"], "--amount", 1000000, "--batch-file", batch)
                elif args.fastpay_fixture and 12 <= height <= 23:
                    issuer = json.loads(faucet.read_text())["address"]
                    holder = json.loads((root/"holder.json").read_text())["address"] if height >= 15 else None
                    family = "asset"
                    signer = "faucet"
                    if height == 12:
                        family = "payment"
                    elif height == 13:
                        op = dict(operation="asset_create", issuer=issuer, code="ROW", version=1, precision=2)
                    elif height in (15,16,19):
                        asset = node("issuer-assets", "--data-dir", d, "--issuer", issuer)["assets"][0]["asset_id"]
                        if height == 15:
                            signer = "holder"
                            op = dict(operation="trust_set", account=holder, issuer=issuer, asset_id=asset, limit=1000000, reserve_paid=10)
                        elif height == 16:
                            op = dict(operation="issued_payment", issuer=issuer, asset_id=asset, amount=1000, **{"from":issuer, "to":holder})
                        else:
                            family, signer = "offer", "holder"
                            op = dict(operation="offer_create", owner=holder, taker_gets_asset_id=asset, taker_gets_amount=20,
                                      taker_pays_asset_id="PFT", taker_pays_amount=10)
                    elif height in (17,18):
                        family = "escrow"
                        if height == 17:
                            op = dict(operation="escrow_create", owner=issuer, recipient=holder, asset_id="PFT",
                                      amount=100, finish_after=18, cancel_after=25)
                        else:
                            signer = "holder"
                            escrow = node("account-escrows", "--data-dir", d, "--account", issuer)["escrows"][0]["escrow_id"]
                            op = dict(operation="escrow_finish", owner=issuer, recipient=holder, escrow_id=escrow)
                    elif height == 20:
                        family, signer = "offer", "holder"
                        offer = node("account-offers", "--data-dir", d, "--account", holder)["offers"][0]["offer_id"]
                        op = dict(operation="offer_cancel", owner=holder, offer_id=offer)
                    else:
                        family = "nft"
                        if height == 21:
                            op = dict(operation="nft_mint", issuer=issuer, owner=issuer, collection_id="engine", serial=1, metadata_hash="42", flags=1)
                        elif height == 22:
                            nft = node("account-nfts", "--data-dir", d, "--account", issuer)["nfts"][0]["nft_id"]
                            op = dict(operation="nft_transfer", nft_id=nft, **{"from":issuer, "to":holder})
                        else:
                            signer = "holder"
                            nft = node("account-nfts", "--data-dir", d, "--account", holder)["nfts"][0]["nft_id"]
                            op = dict(operation="nft_burn", nft_id=nft, owner=holder)
                    if family in ("nft","payment"):
                        (root/"fixture-signer.json").write_text(json.dumps(signer))
                        if family == "nft":
                            (root/"operation.json").write_text(json.dumps(op))
                        fixture(family, i)
                        signed = json.loads((root/"wallet-signed.json").read_text())
                    else:
                        source = issuer if signer == "faucet" else holder
                        quote = node(f"{family}-fee-quote", "--data-dir", d, "--source", source, "--operation-json",json.dumps(op))
                        quote_file = root/"wallet-quote.json"
                        quote_file.write_text(json.dumps(quote))
                        signed = node(f"wallet-sign-{family}-transaction","--key-file",root/f"{signer}.json","--quote-file",quote_file)
                    cmd = "payment-v2" if family == "payment" else f"{family}-transaction"
                    node(f"mempool-submit-signed-{cmd}", "--data-dir", d, f"--signed-{cmd}-json", json.dumps(signed))
                    node("mempool-batch","--data-dir", d,"--max-transactions","1","--batch-file",batch)
                elif args.fastpay_fixture and height == 26:
                    fixture("heartbeat", i)
                elif args.fastpay_fixture and height in (2, 24):
                    fixture("deposit", i)
                else:
                    if args.fastpay_fixture and height in (3, 4, 25):
                        prefix = "unwrap-" if height == 25 else ""
                        fixture(prefix + "order", i)
                        # Direct FastPay runs while the other five validator listeners stay online.
                        for n in range(5): fixture(prefix + "sign", n)
                        order=json.loads((root/"order.json").read_text())
                        order["votes"]=[json.loads((root/f"fastpay-vote-{dirs[n].name}.json").read_text()) for n in range(5)]
                        (root/"certificate.json").write_text(json.dumps(order))
                        for n in ((0,) if height == 4 else range(5)): fixture(prefix + "apply", n)
                        # Restart the peer that alone applied the second effect.
                        if height == 4:
                            owner = order["owner_pubkey_hex"]
                            committed_value = owned_value(5, owner)
                            speculative_value = owned_value(0, owner)
                            assert speculative_value == committed_value - order["order"]["fee"]
                            stop(0)
                            start(0)
                            wait(0)
                            recovered_value = owned_value(0, owner)
                            assert recovered_value == speculative_value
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
                assert report["round_ok"] and report["local_accepted_count"] == (0 if args.fastpay_fixture and height == 26 else 1), height
                if args.fastpay_fixture and height == 4:
                    post_commit_value = owned_value(0, owner)
                    assert post_commit_value == committed_value
                    save("minority-restart.json", dict(parent=committed_value, applied=speculative_value,
                         restarted=recovered_value, after_omission=post_commit_value))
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
                    isolate(late)
                    assert joined == exported
                    start(late)
                    wait(late)
                    print(f"Checkpoint join at height {height}", flush=True)
                if args.fastpay_fixture and height == 28:
                    stop(5)
                    replacement = root / "replacement-signer.json"
                    next_key = json.loads(replacement.read_text())["validators"][0]["public_key_hex"]
                    for peer in dirs:
                        records = json.loads((peer / "validator_registry.json").read_text())["validators"]
                        assert next(r for r in records if r["node_id"] == dirs[5].name)["public_key_hex"] == next_key
                    (dirs[5] / "validator_keys.json").write_bytes(replacement.read_bytes())
                    start(5)
                    wait(5)
                start(i)
                wait(i)
                observe_checkpoint(height)
            for i in list(procs):
                stop(i)
            histories = []
            for i, d in enumerate(dirs):
                result = node("blocks", "--data-dir", d)
                blocks = result["blocks"] if isinstance(result, dict) else result
                if args.fastpay_fixture:
                    if args.blocks >= 3:
                        assert len(blocks[2]["fastpay_pre_state_effects"]) == 1
                    if args.blocks >= 4:
                        assert not blocks[3].get("fastpay_pre_state_effects")
                    if args.blocks >= 25:
                        assert len(blocks[24]["fastpay_pre_state_effects"]) == 1
                history = [(b["header"]["height"], b["header"]["block_hash"], b["header"]["state_root"]) for b in blocks]
                assert len(history) == args.blocks
                histories.append(history)
            assert all(history == histories[0] for history in histories)
            save("six-histories.json", histories)
            print(f"All six roots agree at all {args.blocks} heights", flush=True)
            if args.fastpay_fixture or args.cobalt_transition:
                verified = node("verify-blocks", "--data-dir", dirs[0])
                assert verified["verified"] and verified["block_count"] == args.blocks
                assert verified["state_root"] == histories[0][-1][2]
                save("verified-blocks.json", verified)
        finally:
            for i in list(procs):
                stop(i)


if __name__ == "__main__":
    main()
