"""Ordered, signed market transactions for the six-validator rehearsal."""

import hashlib
import json


def fx_packet(owner, base_asset, quote_asset):
    packet = dict(
        version=1,
        schema="postfiat.fx_fix.packet.v1",
        operator=owner,
        base_asset_id=base_asset,
        quote_asset_id=quote_asset,
        epoch=1,
        ratio_numerator=1,
        ratio_denominator=1,
        band_bps=0,
        fee_bps=0,
        valid_from_height=1,
        expires_at_height=100,
        minimum_base_atoms=1,
        capacity_base_atoms=10,
        capacity_quote_atoms=10,
        max_fills=1,
        source_label="local",
        source_observation_commitment="11" * 48,
        governance_policy_hash="22" * 48,
        previous_fix_hash=None,
    )
    preimage = "".join(
        f"{key}={value if value is not None else 'none'}\n"
        for key, value in packet.items()
    )
    packet["packet_hash"] = hashlib.sha3_384(
        b"postfiat.fx_fix.packet_hash.v1\0" + preimage.encode()
    ).hexdigest()
    return packet


def submit_market_operation(
    height, ledger, owner, second, second_key, asset, submit, fixtures
):
    if height == 29:
        submit(
            dict(
                operation="asset_create",
                issuer=owner,
                code="NAV",
                version=1,
                precision=6,
                max_supply=1000,
            )
        )
        return
    nav = next(a["asset_id"] for a in ledger["asset_definitions"] if a["code"] == "NAV")
    packet_hash = "ab" * 48
    nav_fields = dict(issuer=owner, asset_id=nav)
    epoch = dict(epoch=1, reserve_packet_hash=packet_hash)
    if height == 30:
        submit(
            dict(
                operation="fx_fix_register_v1",
                operator=owner,
                packet=fx_packet(owner, asset, nav),
            )
        )
    elif height == 31:
        submit(
            dict(
                operation="fx_fix_reservation_create_v1",
                operator=owner,
                fix_packet_hash=ledger["fx_fix_states"][0]["packet"]["packet_hash"],
                action_binding_hash="ab" * 64,
                base_atoms=10,
                quote_atoms=10,
                wallet_intent_hash="bc" * 48,
                reservation_nonce="cd" * 48,
                expires_at_height=90,
            )
        )
    elif height == 32:
        submit(
            dict(
                operation="fx_fix_reservation_release_v1",
                operator=owner,
                reservation_id=ledger["fx_fix_reservations"][0]["reservation_id"],
            )
        )
    elif height == 33:
        submit(
            dict(
                operation="fx_fix_pause_v1",
                operator=owner,
                paused=True,
                fix_packet_hash=ledger["fx_fix_states"][0]["packet"]["packet_hash"],
            )
        )
    elif height == 34:
        submit(
            dict(
                operation="nav_profile_register",
                registrant=owner,
                verifier_kind="multi-fetch-quorum",
                max_snapshot_age_blocks=100,
                challenge_window_blocks=2,
                max_epoch_gap_blocks=100,
                min_attestations=1,
                valuation_policy_hash="42" * 48,
            )
        )
    elif height == 35:
        submit(
            dict(
                operation="nav_asset_register",
                **nav_fields,
                reserve_operator=owner,
                proof_profile=ledger["nav_proof_profiles"][0]["profile_id"],
                valuation_unit="usd_1e6",
                redemption_account=owner,
            )
        )
    elif height == 36:
        submit(
            dict(
                operation="trust_set",
                account=second,
                **nav_fields,
                limit=1000,
                reserve_paid=10,
            ),
            sender=second,
            key=second_key,
        )
    elif height == 37:
        submit(
            dict(
                operation="nav_attestor_register",
                attestor=second,
                domain="operator.local",
                bond=0,
            ),
            sender=second,
            key=second_key,
        )
    elif height in (38, 45):
        submit(
            dict(
                operation="nav_reserve_submit",
                **nav_fields,
                epoch=1 if height == 38 else 2,
                reserve_packet_hash=packet_hash if height == 38 else "bc" * 48,
                reserve_accounts=[second],
                submitter=owner,
                nav_per_unit=982300,
                circulating_supply=1000,
                verified_net_assets=982300000,
                proof_profile=ledger["nav_proof_profiles"][0]["profile_id"],
                source_root="01" * 48,
                attestor_root="02" * 48,
            )
        )
    elif height == 39:
        submit(
            dict(
                operation="nav_reserve_attest",
                attestor=second,
                asset_id=nav,
                **epoch,
                **{"pass": True},
                observation_root="01" * 48,
            ),
            sender=second,
            key=second_key,
        )
    elif height == 40:
        submit(dict(operation="nav_epoch_finalize", **nav_fields, **epoch))
    elif height == 41:
        submit(
            dict(
                operation="nav_mint_at_nav",
                **nav_fields,
                **epoch,
                to=second,
                amount=100,
            )
        )
    elif height == 42:
        submit(
            dict(
                operation="nav_redeem_at_nav",
                **nav_fields,
                **epoch,
                owner=second,
                amount=10,
            ),
            sender=second,
            key=second_key,
        )
    elif height == 43:
        submit(
            dict(
                operation="nav_redeem_settle",
                **nav_fields,
                redemption_id=ledger["nav_redemptions"][0]["redemption_id"],
                settlement_receipt_hash="ef" * 48,
            )
        )
    elif height == 44:
        submit(
            dict(
                operation="nav_halt",
                **nav_fields,
                halted=True,
                reason="fixture_complete",
            )
        )
    elif height == 46:
        submit(
            dict(
                operation="nav_reserve_challenge",
                challenger=second,
                asset_id=nav,
                epoch=2,
                reserve_packet_hash="bc" * 48,
                challenge_hash="ef" * 48,
                bond=1,
            ),
            sender=second,
            key=second_key,
        )
    elif height in (47, 48):
        proof = json.loads((fixtures / "target-proof.json").read_text())
        if height == 47:
            fields = {
                k: proof["values"][k]
                for k in (
                    "program_sha256",
                    "methodology_sha256",
                    "parameter_manifest_sha256",
                    "collection_manifest_sha256",
                    "series_id_sha256",
                    "underlier_id_sha256",
                    "epoch_sha256",
                    "prior_state_sha256",
                )
            }
            submit(
                dict(
                    operation="yolo_target_register_v1",
                    registrant=owner,
                    submitter=second,
                    **fields,
                    sp1_program_vkey=proof["vkey"],
                    replay_id_sha256="ab" * 32,
                    activation_height=48,
                )
            )
        else:
            submit(
                dict(
                    operation="yolo_target_submit_v1",
                    submitter=second,
                    registration_id=ledger["yolo_target_registrations"][0][
                        "registration_id"
                    ],
                    replay_id_sha256="ab" * 32,
                    values=proof["values"],
                    sp1_proof_bytes=proof["proof"],
                    sp1_public_values=proof["public"],
                ),
                sender=second,
                key=second_key,
            )
    else:
        raise ValueError(f"no market transaction at {height}")


def market_bundle(run, data_dir, work, asset):
    policy = {
        name: [i] * 32
        for i, name in enumerate(
            (
                "program_id",
                "policy_hash",
                "parameter_hash",
                "venue_id",
                "pool_config_hash",
                "hook_code_hash",
            ),
            1,
        )
    }
    observation = dict(dt_seconds=10, price_usd_e8=982300, volume_usd_e8=100000)
    inputs = dict(
        unit_scale=1,
        floor_factor_bps=10000,
        alignment_params=dict(
            policy_min_usd_e8=1000,
            min_alignment_bps=100,
            stress_repeat_factor_14d=3,
            stress_repeat_factor_90d=2,
            stale_epochs_allowed=1,
            max_decay_per_epoch_bps=1000,
        ),
        previous_required_alignment_reserve_usd_e8=0,
        cost_to_restore_14d_usd_e8=[1000],
        cost_to_restore_90d_usd_e8=[1000],
        reserve_limits=dict(
            available_alignment_reserve_usd_e8=20000,
            venue_policy_cap_usd_e8=5000,
            depth_limited_cap_usd_e8=3000,
            cooldown_limited_cap_usd_e8=4000,
        ),
        mint_limits=dict(
            policy_max_mint_atoms=50, venue_bid_depth_atoms=12, cooldown_mint_atoms=10
        ),
        discount_observations=[observation],
        premium_observations=[observation],
    )
    policy_file, inputs_file = work / "market-policy.json", work / "market-inputs.json"
    policy_file.write_text(json.dumps(policy))
    inputs_file.write_text(json.dumps(inputs))
    run(
        "market-ops-operation-bundle",
        "--data-dir",
        data_dir,
        "--asset-id",
        asset,
        "--bundle",
        work / "market-bundle",
        "--policy-file",
        policy_file,
        "--policy-inputs-file",
        inputs_file,
        "--evm-chain-id",
        1,
        "--adapter-address",
        "11" * 20,
        "--vault-address",
        "12" * 20,
        "--mint-controller-address",
        "13" * 20,
        "--funded-alignment-reserve-usd-e8",
        20000,
        "--data-window-start",
        100,
        "--data-window-end",
        110,
        "--valid-after",
        110,
        "--expires-at",
        220,
    )


def atomic_swap(work, ledger, issuer, maker, taker, nav, asset, rpc, wallet):
    terms = dict(
        rfq_hash="ab" * 48,
        market_envelope_hash=ledger["market_ops_envelopes"][0]["envelope_hash"],
        nav_epoch=1,
        expires_at_height=100,
        swap_nonce="bc" * 48,
    )
    legs = sorted(
        [
            (nav, maker, taker, "second-daily.json"),
            (asset, taker, maker, "third-daily.json"),
        ]
    )
    for i, (sell, start, end, _) in enumerate(legs):
        for field, value in dict(
            owner=start, recipient=end, issuer=issuer, asset_id=sell, amount=1
        ).items():
            terms[f"leg_{i}_{field}"] = value
    unsigned = rpc("atomic_swap_fee_quote", **terms)["unsigned_transaction"]
    (work / "atomic.json").write_text(json.dumps(unsigned))
    signed = dict(unsigned=unsigned)
    for i, (_, _, _, key) in enumerate(legs):
        out = f"swap-leg-{i}.json"
        wallet("sign", f"swap-leg-{i}", key, 1, "atomic.json", out)
        signed[f"authorization_{i}"] = json.loads((work / out).read_text())
    rpc(
        "mempool_submit_signed_atomic_swap_transaction",
        signed_atomic_swap_transaction_json=json.dumps(signed),
    )
