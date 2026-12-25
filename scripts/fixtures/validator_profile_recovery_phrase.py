"""Spend from a 24-word wallet, delete both backups, restore them and spend again."""

import json

WORDS, ROOT, DAILY = "words.txt", "words-root.json", "words-daily.json"
FUNDING, PAYMENT = 1_000_000, 1_000
PAYEE = "pf" + "cd" * 32
steps = []


def recovery_phrase_step(height, domain, run_dir, wallet, rpc, fund, appoint):
    def pay():
        quote = rpc(
            "transfer_fee_quote", **{"from": owner, "to": PAYEE, "amount": PAYMENT}
        )
        unsigned = dict(
            chain_id=domain[0],
            genesis_hash=domain[1],
            protocol_version=domain[2],
            address_namespace="postfiat.address.v1",
            transaction_kind="transparent_transfer",
            signature_algorithm_id="ML-DSA-87",
            **{"from": owner, "to": PAYEE},
            amount=PAYMENT,
            fee=quote["minimum_fee"],
            sequence=quote["sequence"],
        )
        (run_dir / f"unsigned-{height}.json").write_text(json.dumps(unsigned))
        signed = f"signed-{height}.json"
        wallet("sign", "transfer", DAILY, 1, f"unsigned-{height}.json", signed)
        return rpc(
            "mempool_submit_signed_transfer",
            signed_transfer_json=(run_dir / signed).read_text(),
        )

    if height == 4:
        address = wallet("create-phrase", *domain, WORDS, ROOT, DAILY).strip()
        (run_dir / "words-address").write_text(address)
        label, result = "fund the new wallet", fund(address.lower(), FUNDING)
    else:
        address = (run_dir / "words-address").read_text()
        owner = address.lower()
        if height == 5:
            label = "appoint its everyday key"
            result = appoint(owner, ROOT, DAILY, "words")
        elif height == 7:
            label, result = "pay", pay()
        elif height == 8:
            backups = [run_dir / ROOT, run_dir / DAILY]
            before = [path.read_bytes() for path in backups]
            for path in backups:
                path.unlink()
            wallet("verify-phrase", *domain, WORDS, address)
            restored = wallet("restore-phrase", *domain, WORDS, ROOT, DAILY).strip()
            if restored != address or before != [path.read_bytes() for path in backups]:
                raise RuntimeError("the words restored a different wallet")
            print(f"Deleted both backups and restored them from {WORDS}", flush=True)
            label, result = "pay with the restored everyday key", pay()
        else:
            wallet("everyday", "replacement.json", "replacement-public.bin")
            consent = "replacement-consent.json"
            wallet("consent", *domain, owner, 1, "replacement.json", consent)
            op = dict(
                operation="replace_everyday_key",
                **json.loads((run_dir / consent).read_text()),
            )
            quote = rpc("asset_fee_quote", source=owner, operation_json=json.dumps(op))
            wallet(
                "replace",
                *domain,
                ROOT,
                consent,
                quote["sequence"],
                1,
                quote["minimum_fee"],
                "replacement-control.json",
            )
            label = "replace the everyday key with the restored root key"
            result = rpc(
                "mempool_submit_signed_asset_transaction",
                signed_asset_transaction_json=(
                    run_dir / "replacement-control.json"
                ).read_text(),
            )
    steps.append((height, label, result["tx_id"]))


def recovery_phrase_report(run, run_dir, dirs):
    owner = (run_dir / "words-address").read_text().lower()
    views = []
    for directory in dirs:
        rows = (directory / "receipts.append.jsonl").read_text().splitlines()
        records = [json.loads(row)["record"] for row in rows]
        receipts = {record["tx_id"]: record for record in records}
        accounts = {}
        for address in (owner, PAYEE):
            accounts[address] = json.loads(
                run("account", "--data-dir", directory, "--address", address)
            )
        views.append(([receipts[tx_id] for _, _, tx_id in steps], accounts))
    receipts, accounts = views[0]
    if any(view != views[0] for view in views):
        raise RuntimeError("validators disagree about the restored wallet")
    if not all(receipt["accepted"] for receipt in receipts):
        raise RuntimeError("a recovery phrase transaction was refused")
    for (height, label, tx_id), receipt in zip(steps, receipts, strict=True):
        print(f"height {height} accepted {tx_id} fee {receipt['fee_charged']}: {label}")
    fees = sum(receipt["fee_charged"] for receipt in receipts[1:])
    balances = [accounts[address]["balance"] for address in (owner, PAYEE)]
    print(f"wallet balance {balances[0]} atoms, payee balance {balances[1]} atoms")
    if balances != [FUNDING - 2 * PAYMENT - fees, 2 * PAYMENT]:
        raise RuntimeError(f"unexpected balances after {fees} atoms of fees")
    replacement = (run_dir / "replacement-public.bin").read_bytes().hex()
    if accounts[owner]["public_key_hex"] != replacement:
        raise RuntimeError("the restored root key did not replace the everyday key")
