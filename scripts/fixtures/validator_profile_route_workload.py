"""Certified route, reservation and redemption transactions on the loopback chain."""

import hashlib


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


def route_operation(step, ledger, owner, holder, settlement, submit):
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
    elif step == 11:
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
                    handoff_controller_code_hash=[0x4D] * 32,
                    wrapped_navcoin_code_hash=[0x3C] * 32,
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
                    mint_amount_atoms=2,
                    max_settlement_value_atoms=2,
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
                    subscription_nonce="41" * 48,
                    settlement_asset_id=settlement,
                    settlement_value_atoms=2,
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
                    funding_nonce="43" * 48,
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
                    redemption_nonce="44" * 48,
                    nav_amount_atoms=1,
                    min_settlement_value_atoms=1,
                    pricing_nav_epoch=1,
                    pricing_reserve_packet_hash=packet,
                    expires_at_height=400,
                )
            )
        else:
            raise ValueError("unknown route rehearsal step")
