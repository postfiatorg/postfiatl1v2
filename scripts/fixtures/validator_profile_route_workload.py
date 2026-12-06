"""Certified route, reservation and redemption transactions on the loopback chain."""

import hashlib
import json


def primary_policy(epoch, packet, spread_recipient=None):
    policy = dict(
        policy_epoch=epoch,
        issue_multiplier_bps=10000,
        redeem_multiplier_bps=10000,
        issue_capacity_atoms=1000,
        redeem_capacity_atoms=1000,
        max_order_atoms=100,
        min_order_atoms=1,
        valid_from_height=1,
        expires_at_height=1000,
        max_nav_age_blocks=1000,
        pricing_nav_epoch=1,
        pricing_reserve_packet_hash=packet,
    )
    if spread_recipient is not None:
        policy["spread_recipient"] = spread_recipient
    preimage = "".join(f"{field}={value}\n" for field, value in policy.items())
    policy["policy_hash"] = hashlib.sha3_384(
        b"postfiat.pftl_uniswap.primary_market_policy.v2\0" + preimage.encode()
    ).hexdigest()
    return policy


def route_operation(
    step, ledger, owner, holder, settlement, submit, run, work, dirs, fixtures
):
    def holder_tx(operation):
        submit(operation, sender=holder, key="second-daily.json")

    route = dict(route_id="profile-checkpoint-route")
    packet = "a7" * 48
    epoch = dict(epoch=1, reserve_packet_hash=packet)
    if step == 1:
        submit(
            dict(
                operation="asset_create",
                issuer=owner,
                code="ROUTE",
                freeze_enabled=True,
                version=1,
                precision=6,
            )
        )
        return
    nav = next(
        a["asset_id"] for a in ledger["asset_definitions"] if a["code"] == "ROUTE"
    )
    issued = dict(issuer=owner, asset_id=nav)
    if step == 2:
        submit(
            dict(
                operation="nav_profile_register",
                registrant=owner,
                source_class="local_route_reserve",
                verifier_kind="multi-fetch-quorum",
                max_snapshot_age_blocks=200,
                challenge_window_blocks=2,
                max_epoch_gap_blocks=200,
                min_attestations=1,
                valuation_policy_hash="ae" * 48,
            )
        )
        return
    profile = next(
        p["profile_id"]
        for p in ledger["nav_proof_profiles"]
        if p["source_class"] == "local_route_reserve"
    )
    if step in (3, 4):
        submit(
            dict(
                operation="nav_asset_register",
                issuer=owner,
                asset_id=nav if step == 3 else settlement,
                reserve_operator=holder if step == 3 else owner,
                proof_profile=profile,
                valuation_unit="usd_1e6",
                redemption_account=owner,
            )
        )
    elif step == 5:
        holder_tx(
            dict(
                operation="trust_set",
                **issued,
                account=holder,
                limit=100000,
                reserve_paid=10,
            )
        )
    elif step == 6:
        if any(a["address"] == holder for a in ledger.get("nav_attestors", [])):
            submit(
                dict(
                    operation="fund_protection",
                    funder=owner,
                    recipient=owner,
                    amount=20,
                )
            )
        else:
            holder_tx(
                dict(
                    operation="nav_attestor_register",
                    attestor=holder,
                    domain="route.local",
                    bond=0,
                )
            )
    elif step == 7:
        submit(
            dict(
                operation="nav_reserve_submit",
                **issued,
                **epoch,
                reserve_accounts=[holder],
                submitter=owner,
                nav_per_unit=1000000,
                circulating_supply=10,
                verified_net_assets=10000000,
                proof_profile=profile,
                source_root="01" * 48,
                attestor_root="02" * 48,
            )
        )
    elif step == 8:
        holder_tx(
            dict(
                operation="nav_reserve_attest",
                attestor=holder,
                asset_id=nav,
                **epoch,
                observation_root="01" * 48,
                **{"pass": True},
            )
        )
    elif step == 9:
        submit(dict(operation="nav_epoch_finalize", **issued, **epoch))
    elif step == 10:
        submit(
            dict(operation="nav_mint_at_nav", **issued, **epoch, to=holder, amount=10)
        )
    elif step in (20, 21, 22):
        epoch = dict(epoch=1, reserve_packet_hash="b7" * 48)
        issued = dict(issuer=owner, asset_id=settlement)
        if step == 20:
            submit(
                dict(
                    operation="nav_reserve_submit",
                    **issued,
                    **epoch,
                    reserve_accounts=[holder],
                    submitter=owner,
                    nav_per_unit=1000000,
                    circulating_supply=1000,
                    verified_net_assets=1000000000,
                    proof_profile=profile,
                    source_root="03" * 48,
                    attestor_root="04" * 48,
                )
            )
        elif step == 21:
            holder_tx(
                dict(
                    operation="nav_reserve_attest",
                    attestor=holder,
                    asset_id=settlement,
                    **epoch,
                    observation_root="03" * 48,
                    **{"pass": True},
                )
            )
        else:
            submit(dict(operation="nav_epoch_finalize", **issued, **epoch))
    elif step in (26, 27, 29):
        from .validator_profile_route_checkpoint import checkpoint_operation

        active = next(
            r
            for r in ledger["pftl_uniswap_routes"]
            if r["route_id"] == route["route_id"]
        )
        submit(
            checkpoint_operation(
                run, dirs, fixtures, work, ledger, active, owner, holder, step
            )
        )
    elif step in (28, 30):
        line = next(
            line
            for line in ledger["trustlines"]
            if line["account"] == holder and line["asset_id"] == nav
        )
        submit(
            dict(
                operation="trust_set",
                **issued,
                account=holder,
                limit=line["limit"],
                reserve_paid=line["reserve_paid"],
                authorized=line["authorized"],
                frozen=step == 28,
            )
        )
    elif step in (31, 32):
        op = dict(asset_id=nav, recipient=holder, amount=1)
        if step == 31:
            holder_tx(dict(operation="bridge_hold_return", **op, burn=True))
        else:
            holder_tx(dict(operation="bridge_hold_claim", **op))
    elif step == 23:
        v2 = next(
            r
            for r in ledger["pftl_uniswap_routes"]
            if r["route_id"] == route["route_id"]
        )
        submit(
            dict(
                operation="pftl_uniswap_route_init",
                operator=owner,
                route_id="profile-subscription",
                route_config_digest="b8" * 48,
                route_trust_class="BFT_CHECKPOINT",
                native_nav_asset_id=settlement,
                settlement_asset_id=nav,
                latest_finalized_nav_epoch=1,
                live_value_enabled=True,
                **{
                    field: v2[field]
                    for field in (
                        "handoff_controller",
                        "settlement_adapter",
                        "wrapped_navcoin_token",
                        "ethereum_chain_id",
                        "route_supply_cap_atoms",
                        "packet_notional_cap_atoms",
                        "return_finality_blocks",
                        "ethereum_verification_policy",
                    )
                },
            )
        )
    elif step == 24:
        holder_tx(
            dict(
                operation="pftl_uniswap_primary_subscribe",
                subscriber=holder,
                route_id="profile-subscription",
                settlement_asset_id=nav,
                subscription_nonce="16" * 32,
                settlement_value_atoms=2,
                nav_price_settlement_atoms_per_nav_atom=1,
                pricing_nav_epoch=1,
                pricing_reserve_packet_hash="b7" * 48,
            )
        )
    elif step == 11:
        from .validator_profile_route_checkpoint import (
            CONTROLLER_CODE,
            WRAPPED_CODE,
            keccak,
        )

        committee = ledger["fastswap_committees"][0]["domain"]
        submit(
            dict(
                operation="pftl_uniswap_route_init_v2",
                operator=owner,
                **route,
                route_config_digest="b1" * 48,
                native_nav_asset_id=nav,
                settlement_asset_id=settlement,
                opening_inventory_atoms=10,
                opening_inventory_holder=holder,
                handoff_controller="0x" + "1a" * 20,
                settlement_adapter="0x" + "22" * 20,
                wrapped_navcoin_token="0x" + "2b" * 20,
                ethereum_chain_id=84532,
                route_supply_cap_atoms=2000,
                packet_notional_cap_atoms=100,
                latest_finalized_nav_epoch=1,
                return_finality_blocks=64,
                route_epoch=1,
                outbound_verification_class="TRUSTLESS_FINALITY",
                return_verification_class="BFT_CHECKPOINT",
                live_value_enabled=False,
                ethereum_verification_policy=dict(
                    authority_epoch=committee["committee_epoch"],
                    committee_root=committee["committee_root"],
                    minimum_confirmations=64,
                    handoff_controller_code_hash=list(keccak(CONTROLLER_CODE)),
                    wrapped_navcoin_code_hash=list(keccak(WRAPPED_CODE)),
                ),
                primary_market_policy=primary_policy(1, packet),
            )
        )
    elif step == 12:
        submit(
            dict(
                operation="pftl_uniswap_route_epoch_advance",
                operator=owner,
                **route,
                prior_route_epoch=1,
                next_route_epoch=2,
                next_route_config_digest="b2" * 48,
                live_value_enabled=True,
                next_primary_market_policy=primary_policy(2, packet, holder),
            )
        )
    else:
        policy = dict(
            route_epoch=2,
            policy_epoch=2,
            policy_hash=primary_policy(2, packet, holder)["policy_hash"],
        )
        reservation = "31" * 48 if step in (13, 14) else "32" * 48
        if step in (13, 15):
            holder_tx(
                dict(
                    operation="pftl_uniswap_order_reserve",
                    subscriber=holder,
                    **route,
                    **policy,
                    reservation_id=reservation,
                    ethereum_recipient="0x" + "55" * 20,
                    mint_amount_atoms=4,
                    max_settlement_value_atoms=4,
                    expires_at_height=400,
                )
            )
        elif step == 14:
            holder_tx(
                dict(
                    operation="pftl_uniswap_order_release",
                    releaser=holder,
                    **route,
                    reservation_id=reservation,
                )
            )
        elif step == 16:
            holder_tx(
                dict(
                    operation="pftl_uniswap_primary_subscribe_v2",
                    subscriber=holder,
                    **route,
                    reservation_id=reservation,
                    subscription_nonce="41" * 32,
                    settlement_asset_id=settlement,
                    settlement_value_atoms=4,
                    pricing_nav_epoch=1,
                    pricing_reserve_packet_hash=packet,
                )
            )
        elif step == 17:
            holder_tx(
                dict(
                    operation="pftl_uniswap_redemption_fund",
                    funder=holder,
                    **route,
                    settlement_asset_id=settlement,
                    funding_nonce="43" * 32,
                    funding_sequence=1,
                    amount_atoms=5,
                )
            )
        elif step == 18:
            holder_tx(
                dict(
                    operation="pftl_uniswap_primary_redeem",
                    owner=holder,
                    settlement_recipient=holder,
                    **route,
                    **policy,
                    redemption_nonce="44" * 32,
                    nav_amount_atoms=1,
                    min_settlement_value_atoms=1,
                    pricing_nav_epoch=1,
                    pricing_reserve_packet_hash=packet,
                    expires_at_height=400,
                )
            )
        elif step in (19, 25):
            from eth_hash.auto import keccak

            active = next(
                r
                for r in ledger["pftl_uniswap_routes"]
                if r["route_id"] == route["route_id"]
            )
            mint = dict(
                route_config_digest=active["route_config_digest"],
                source_packet_hash=("46" if step == 19 else "48") * 48,
                reservation_id=reservation,
                source_receipt_hash="01" * 48,
                source_receipt_root="02" * 48,
                settlement_asset_id=settlement,
                native_nav_asset_id=nav,
                pricing_reserve_packet_hash=packet,
                policy_hash_commitment=keccak(
                    bytes.fromhex(policy["policy_hash"])
                ).hex(),
                route_epoch=2,
                pricing_nav_epoch=1,
                deadline_seconds=2000000000,
                nonce=("47" if step == 19 else "48") * 32,
                destination_chain_id=active["ethereum_chain_id"],
                destination_controller=active["handoff_controller"],
                wrapped_token=active["wrapped_navcoin_token"],
                ethereum_recipient="0x" + "55" * 20,
                mint_amount_atoms=2,
                settlement_value_atoms=2,
            )
            path = work / "route-mint-packet.json"
            path.write_text(json.dumps(mint))
            digest = json.loads(
                run("pftl-uniswap-mint-packet-digest", "--packet-file", path)
            )["packet_digest"]
            holder_tx(
                dict(
                    operation="pftl_uniswap_export_debit",
                    owner=holder,
                    **route,
                    packet_hash=mint["source_packet_hash"],
                    export_nonce=mint["nonce"],
                    ethereum_recipient=mint["ethereum_recipient"],
                    amount_atoms=mint["mint_amount_atoms"],
                    reservation_id=reservation,
                    settlement_value_atoms=mint["settlement_value_atoms"],
                    destination_deadline_seconds=mint["deadline_seconds"],
                    refund_delay_blocks=2,
                    ethereum_packet_digest=digest,
                    ethereum_packet_schema_version=2,
                )
            )
        else:
            raise ValueError("unknown route rehearsal step")
