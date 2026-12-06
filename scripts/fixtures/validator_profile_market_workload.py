"""Ordered, signed market transactions for the six-validator rehearsal."""

import hashlib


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


def submit_market_operation(height, ledger, owner, second, second_key, asset, submit):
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
                operation="nav_asset_register",
                **nav_fields,
                reserve_operator=owner,
                proof_profile="nitro-reserve-v0",
                valuation_unit="usd_1e6",
                redemption_account=owner,
            )
        )
    elif height == 35:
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
    elif height == 36:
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
    elif height == 37:
        submit(
            dict(
                operation="nav_reserve_submit",
                **nav_fields,
                **epoch,
                submitter=owner,
                nav_per_unit=982300,
                circulating_supply=1000,
                verified_net_assets=982300000,
                proof_profile="nitro-reserve-v0",
                source_root="01" * 48,
                attestor_root="02" * 48,
            )
        )
    elif height == 38:
        submit(dict(operation="nav_epoch_finalize", **nav_fields, **epoch))
    elif height == 39:
        submit(
            dict(
                operation="nav_mint_at_nav",
                **nav_fields,
                **epoch,
                to=second,
                amount=100,
            )
        )
    elif height == 40:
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
    elif height == 41:
        submit(
            dict(
                operation="nav_redeem_settle",
                **nav_fields,
                redemption_id=ledger["nav_redemptions"][0]["redemption_id"],
                settlement_receipt_hash="ef" * 48,
            )
        )
    elif height == 42:
        submit(
            dict(
                operation="nav_halt",
                **nav_fields,
                halted=True,
                reason="fixture_complete",
            )
        )
    elif height == 43:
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
    else:
        raise ValueError(f"no market transaction at {height}")
