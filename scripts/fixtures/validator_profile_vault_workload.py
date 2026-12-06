"""Certify local vault receipt, allocation and redemption operations on the profile chain."""

import json
import subprocess


def submit_vault_operation(height, ledger, work, tool, owner, holder, submit):
    def facts(*arguments):
        return json.loads(
            subprocess.check_output([tool, "vault-facts", *arguments], text=True)
        )

    def holder_tx(operation):
        submit(operation, sender=holder, key="second-daily.json")

    nonce = "99" if height >= 82 else ("88" if height in (78, 79) else "77")
    deposit = facts("deposit", holder, nonce)
    policy = "42" * 48
    packet = "d5" * 48
    if height in (59, 82):
        submit(
            dict(
                operation="asset_create",
                issuer=owner,
                code="CLAIM" if height == 82 else "VAULT",
                version=1,
                precision=8,
                max_supply=100000000,
                freeze_enabled=True,
            )
        )
        return
    asset = next(
        a["asset_id"]
        for a in ledger["asset_definitions"]
        if a["code"] == ("CLAIM" if height >= 82 else "VAULT")
    )
    base = dict(asset_id=asset)
    issued = dict(**base, issuer=owner)
    source_class = "vault_bridge:" + deposit["domain"]
    if height == 60:
        submit(
            dict(
                operation="nav_profile_register",
                registrant=owner,
                verifier_kind="multi-fetch-quorum",
                source_class=source_class,
                max_snapshot_age_blocks=100,
                challenge_window_blocks=2,
                max_epoch_gap_blocks=100,
                min_attestations=1,
                bridge_observer_min_confirmations=6,
                valuation_policy_hash=policy,
            )
        )
        return
    profile = next(
        p["profile_id"]
        for p in ledger["nav_proof_profiles"]
        if p["source_class"] == source_class
    )
    if height == 61:
        holder_tx(
            dict(
                operation="trust_set",
                **issued,
                account=holder,
                limit=100000000,
                reserve_paid=10,
            )
        )
    elif height == 62:
        submit(
            dict(
                operation="issued_payment",
                **issued,
                **{"from": owner, "to": holder},
                amount=5000000,
            )
        )
    elif height in (63, 83):
        submit(
            dict(
                operation="nav_asset_register",
                **issued,
                reserve_operator=owner,
                proof_profile=profile,
                valuation_unit="SOURCE_UNIT",
                redemption_account=owner,
            )
        )
    elif height == 64:
        submit(
            dict(
                operation="vault_bridge_receipt_submit",
                **base,
                operator=owner,
                source_domain=deposit["domain"],
                source_asset=deposit["asset"],
                claim_type="bridge_deposit",
                amount_atoms=deposit["evidence"]["amount_atoms"],
                source_tx_or_attestation=deposit["transaction"],
                finality_ref=deposit["finality"],
                vault_id=deposit["vault"],
                policy_hash=policy,
                expires_at_height=1000,
                bridge_deposit_evidence=deposit["evidence"],
            )
        )
    elif height in (65, 78, 84):
        holder_tx(
            dict(
                operation="vault_bridge_deposit_propose",
                **base,
                proposer=holder,
                evidence_root=deposit["root"],
                evidence=deposit["evidence"],
                policy_hash=policy,
                expires_at_height=1000,
            )
        )
    elif height in (66, 85):
        holder_tx(
            dict(
                operation="vault_bridge_deposit_attest",
                **base,
                attestor=holder,
                evidence_root=deposit["root"],
                observation_root=deposit["observation_root"],
                observation=deposit["observation"],
                **{"pass": True},
            )
        )
    elif height in (67, 86):
        holder_tx(
            dict(
                operation="vault_bridge_deposit_finalize",
                **base,
                finalizer=holder,
                evidence_root=deposit["root"],
            )
        )
    elif height == 87:
        holder_tx(
            dict(
                operation="vault_bridge_deposit_claim",
                **base,
                claimer=holder,
                recipient=holder,
                policy_hash=policy,
                evidence_root=deposit["root"],
                amount_atoms=deposit["evidence"]["amount_atoms"],
            )
        )
    elif height == 79:
        submit(
            dict(
                operation="vault_bridge_deposit_challenge",
                **base,
                challenger=owner,
                evidence_root=deposit["root"],
                challenge_hash="c4" * 48,
                bond=1,
            )
        )
    else:
        receipt = next(
            r for r in ledger["vault_bridge_receipts"] if r["asset_id"] == asset
        )
        bucket_id, receipt_id = receipt["bucket_id"], receipt["receipt_id"]
        epoch = dict(epoch=1, reserve_packet_hash=packet)
        if height == 68:
            submit(
                dict(
                    operation="vault_bridge_receipt_count",
                    **base,
                    operator=owner,
                    receipt_id=receipt_id,
                    haircut_bps=25,
                    counted_value_atoms=9975098,
                    evidence_root=deposit["root"],
                    policy_hash=policy,
                )
            )
        elif height in (69, 70):
            path = work / "vault-buckets.json"
            path.write_text(json.dumps(ledger["vault_bridge_bucket_states"]))
            root = facts("buckets", path, asset)
            if height == 69:
                submit(
                    dict(
                        operation="nav_reserve_submit",
                        **issued,
                        **epoch,
                        submitter=owner,
                        nav_per_unit=1000000,
                        circulating_supply=5000000,
                        verified_net_assets=9975098,
                        proof_profile=profile,
                        source_root=root,
                        attestor_root="88" * 48,
                        reserve_accounts=[deposit["vault"]],
                    )
                )
            else:
                holder_tx(
                    dict(
                        operation="nav_reserve_attest",
                        **base,
                        **epoch,
                        attestor=holder,
                        observation_root=root,
                        **{"pass": True},
                    )
                )
        elif height == 71:
            submit(dict(operation="nav_epoch_finalize", **issued, **epoch))
        elif height == 72:
            holder_tx(
                dict(operation="asset_burn", **issued, owner=holder, amount=5000000)
            )
        elif height == 73:
            submit(
                dict(
                    operation="vault_bridge_mint_from_receipts",
                    **issued,
                    **epoch,
                    to=holder,
                    amount_atoms=5000000,
                    bucket_id=bucket_id,
                    receipt_ids=[receipt_id],
                )
            )
        elif height == 74:
            holder_tx(
                dict(
                    operation="vault_bridge_burn_to_redeem",
                    **issued,
                    **epoch,
                    owner=holder,
                    bucket_id=bucket_id,
                    amount_atoms=1000000,
                    destination_ref="evm-erc20:42161:0x" + "22" * 20,
                )
            )
        elif height == 75:
            redemption = next(
                r for r in ledger["vault_bridge_redemptions"] if r["asset_id"] == asset
            )
            path = work / "vault-redemption.json"
            path.write_text(json.dumps(redemption))
            attestation = facts("withdrawal", path, holder, work / "second-daily.json")
            submit(
                dict(
                    operation="vault_bridge_redeem_settle",
                    **base,
                    issuer_or_redemption_account=owner,
                    redemption_id=redemption["redemption_id"],
                    settlement_receipt_hash=attestation["observation_root"],
                    settled_atoms=1000000,
                    withdrawal_observations=[attestation],
                )
            )
        elif height == 76:
            nav = next(
                a["asset_id"] for a in ledger["asset_definitions"] if a["code"] == "NAV"
            )
            submit(
                dict(
                    operation="vault_bridge_nav_subscription_allocate",
                    operator=owner,
                    nav_asset_id=nav,
                    settlement_asset_id=asset,
                    settlement_bucket_id=bucket_id,
                    settlement_receipt_id=receipt_id,
                    settlement_amount_atoms=1000000,
                )
            )
        elif height == 77:
            bucket = next(
                b
                for b in ledger["vault_bridge_bucket_states"]
                if b["bucket_id"] == bucket_id
            )
            claims = sum(
                bucket[k]
                for k in (
                    "outstanding_vault_bridge_atoms",
                    "nav_subscription_allocations_atoms",
                    "redemption_queue_atoms",
                    "other_allocations_atoms",
                )
            )
            submit(
                dict(
                    operation="vault_bridge_bucket_impair",
                    **base,
                    operator=owner,
                    bucket_id=bucket_id,
                    updated_counted_value_atoms=3000000,
                    impairment_factor_bps=min(10000, 3000000 * 10000 // claims),
                    reason_hash="ef" * 48,
                    policy_hash=policy,
                )
            )
        else:
            raise ValueError(f"no vault operation at height {height}")
