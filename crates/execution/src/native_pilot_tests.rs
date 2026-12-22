use super::*;
use postfiat_types::*;
use serde_json::from_value;
include!("../../types/test_support/invalid_native_init.rs");

#[test]
fn native_market_rejected_fee_and_admission() {
    use crate::b23_facility_tests::{facility_fixture, signed_asset_transaction};
    let (g, mut l, key, _) = facility_fixture(true);
    let init = invalid_native_init(&l.accounts[0].address);
    assert!(init.validate().unwrap_err().contains("handoff_controller"));
    assert!(require_native_market(&g, u64::MAX).is_err());
    let op = AssetTransactionOperation::PftlUniswapRouteInitV2(init);
    let tx = signed_asset_transaction(&g, &key, op.transaction_kind(), 1000, 1, op);
    let before = serde_json::to_vec(&l).unwrap();
    assert!(tx.validate().is_err());
    let rules =
        AssetExecutionCompatibility::strict().with_rejected_tx_fee_activation_height(Some(1));
    let receipt = execute_asset_transaction_with_compatibility(&g, &mut l, &tx, 11, rules);
    assert!(!receipt.accepted);
    assert_eq!(receipt.code, "bad_asset_transaction_envelope");
    assert_eq!(before, serde_json::to_vec(&l).unwrap());
}

pub(crate) fn holding() -> (Genesis, LedgerState, PftlUniswapPrimaryRedeemOperation) {
    use crate::b23_facility_tests::facility_fixture;
    let (g, mut l, _, mut redeem) = facility_fixture(true);
    let nav = &mut l.nav_assets[0];
    let asset_id = nav.asset_id.clone();
    let issuer = nav.issuer.clone();
    let buyer = redeem.owner.clone();
    let route_id = format!("NATIVE_ONLY-{buyer}");
    let r = &mut l.pftl_uniswap_routes[0];
    r.route_id = route_id.clone();
    r.route_trust_class = NATIVE_ONLY.into();
    r.route_supply_cap_atoms = COIN;
    r.live_value_enabled = true;
    r.handoff_controller.clear();
    r.settlement_adapter.clear();
    r.wrapped_navcoin_token.clear();
    r.packet_notional_cap_atoms = 0;
    r.ethereum_chain_id = 0;
    r.return_finality_blocks = 0;
    let v = r.v2.as_mut().unwrap();
    v.return_verification_class = NATIVE_ONLY.into();
    v.outbound_verification_class = NATIVE_ONLY.into();
    v.locked_owner_atoms = Some(659_427_161);
    v.funding_sequence = Some(1);
    v.issue_capacity_used_atoms = COIN;
    v.non_nav_spread_atoms = 5000;
    let p = &mut v.primary_market_policy;
    p.issue_capacity_atoms = COIN;
    p.redeem_capacity_atoms = COIN;
    p.max_order_atoms = COIN;
    p.issue_multiplier_bps = 10050;
    p.redeem_multiplier_bps = 9995;
    p.policy_hash = p.computed_hash();
    redeem.policy_hash = p.policy_hash.clone();
    redeem.route_id = route_id.clone();
    redeem.min_settlement_value_atoms = 999500;
    r.authorized_valid_supply_atoms = COIN;
    r.pftl_spendable_supply_atoms = COIN;
    r.native_spendable_balances_atoms
        .insert(buyer.clone(), COIN);
    r.settlement_reserve_atoms = 9 * COIN;
    let source = &mut l.pftl_uniswap_source_custody[0];
    source.route_id = route_id.clone();
    source.enabled_for_issue = true;
    source.principal_atoms = 9 * COIN;
    source.spread_atoms = 5000;

    nav.nav_per_unit = COIN;
    nav.circulating_supply = 660_427_161;
    l.trustlines[0].balance = COIN;
    let mut packet = NavReservePacket::new(
        &asset_id,
        &issuer,
        &issuer,
        7,
        COIN,
        660_427_161,
        660_427_161,
        &nav.proof_profile,
        "77".repeat(48),
        "88".repeat(48),
        &nav.finalized_reserve_packet_hash,
    )
    .unwrap();
    packet.state = NAV_RESERVE_STATE_FINALIZED.into();
    packet.submitted_at_height = 10;
    packet.proof_verified_net_assets = 651_427_161;
    l.nav_reserve_packets.push(packet);
    pilot_inventory(&l).unwrap();
    (g, l, redeem)
}

#[test]
fn native_market_return() {
    let (g, l, mut op) = holding();
    let rules = AssetExecutionCompatibility::strict();
    op.min_settlement_value_atoms = COIN;
    let cashout = |state: &mut LedgerState, o: &PftlUniswapPrimaryRedeemOperation, h| {
        pilot_preflight(
            state,
            &AssetTransactionOperation::PftlUniswapPrimaryRedeem(o.clone()),
            h,
        )?;
        apply_pftl_uniswap_primary_redeem(&g, state, o, h, rules)
    };
    // A fresh price, even on the last eligible block, does not waive fees.
    assert!(cashout(&mut l.clone(), &op, 15).is_err());
    for (height, halted, aged) in [(16, false, false), (11, true, false), (11, false, true)] {
        let mut state = l.clone();
        state.nav_assets[0].halted = halted;
        state.nav_assets[0].nav_per_unit = 960000;
        if aged {
            let id = state.nav_assets[0].asset_id.clone();
            let bucket = state.vault_bridge_bucket_states[0].bucket_id.clone();
            state
                .nav_flow
                .entry(id)
                .or_default()
                .backing_expiry
                .insert(bucket, 10);
        }
        {
            let mut bad = op.clone();
            bad.settlement_recipient = "someone-else".into();
            assert!(cashout(&mut state.clone(), &bad, height).is_err());
            bad = op.clone();
            bad.settlement_source_asset_id = None;
            assert!(cashout(&mut state.clone(), &bad, height).is_err());
            bad = op.clone();
            bad.expires_at_height = height - 1;
            assert!(cashout(&mut state.clone(), &bad, height).is_err());
        }
        cashout(&mut state, &op, height).unwrap();
        assert_eq!(state.trustlines[1].balance, l.trustlines[1].balance + COIN);
        assert_eq!(
            pftl_source_totals(&state, &op.route_id).unwrap(),
            (8 * COIN, 5000)
        );
        assert!(cashout(&mut state.clone(), &op, height).is_err());
        pilot_inventory(&state).unwrap();
    }
    let mut short = l.clone();
    short.pftl_uniswap_routes[0].settlement_reserve_atoms = 700000;
    short.pftl_uniswap_source_custody[0].principal_atoms = 700000;
    assert!(cashout(&mut short.clone(), &op, 16).is_err());
    op.min_settlement_value_atoms = 700000;
    cashout(&mut short, &op, 16).unwrap();
    assert_eq!(
        short.trustlines[1].balance,
        l.trustlines[1].balance + 700000
    );
}

#[test]
fn native_market_refusals() {
    use AssetTransactionOperation as Op;
    let (g, mut l, redeem) = holding();
    let asset_id = l.nav_assets[0].asset_id.clone();
    let issuer = l.nav_assets[0].issuer.clone();
    let buyer = redeem.owner.clone();
    let series = l.pftl_uniswap_source_custody[0].asset_id.clone();
    let route_id = redeem.route_id.clone();
    let payment = IssuedPaymentOperation {
        from: issuer.clone(),
        to: buyer.clone(),
        asset_id: asset_id.clone(),
        issuer: issuer.clone(),
        amount: 1000 * COIN,
    };
    let mut transfer = payment.clone();
    transfer.from = buyer.clone();
    transfer.to = issuer.clone();
    let v2 = IssuedPaymentV2Operation {
        from: issuer.clone(),
        to: buyer.clone(),
        asset_id: asset_id.clone(),
        issuer: issuer.clone(),
        amount: COIN,
        memos: vec![],
    };
    let mint:NavMintAtNavOperation=from_value(serde_json::json!({"issuer":issuer,"to":buyer,"asset_id":asset_id,"amount":100000000,"epoch":7,"reserve_packet_hash":"55".repeat(48)})).unwrap();
    for op in [
        Op::IssuedPayment(payment),
        Op::IssuedPayment(transfer),
        Op::IssuedPaymentV2(v2),
        Op::NavMintAtNav(mint),
    ] {
        assert_eq!(
            pilot_preflight(&l, &op, 11).unwrap_err().0,
            "native_market_only"
        );
    }
    for kind in [
        AssetMovementOpKind::OfferCreate,
        AssetMovementOpKind::OfferFill,
        AssetMovementOpKind::AtomicSwap,
        AssetMovementOpKind::ShieldedEntry,
        AssetMovementOpKind::AssetClawback,
    ] {
        assert!(matches!(
            asset_gate(&l, &l.asset_definitions[0], Some(&buyer), None, kind, 11),
            AssetGateOutcome::Reject { .. }
        ));
    }
    let mut shifted = l.clone();
    shifted.trustlines[0].balance = 0;
    assert!(pilot_inventory(&shifted).is_err());
    let mut loss:NavReserveSubmitOperation=from_value(serde_json::json!({"issuer":issuer,"asset_id":asset_id,"submitter":issuer,"epoch":8,"nav_per_unit":316461,
        "circulating_supply":660427161,"verified_net_assets":209000000,"source_root":"77".repeat(48),"attestor_root":"88".repeat(48),"reserve_packet_hash":"99".repeat(48),"proof_profile":"burn6-fixture"})).unwrap();
    loss.nav_per_unit = 209_000_000_u64 * COIN / 660_427_161;
    assert_eq!(
        pilot_preflight(&l, &Op::NavReserveSubmit(loss.clone()), 11)
            .unwrap_err()
            .0,
        "nav_unexplained_loss"
    );
    let floor = (651_427_161u64 * 95).div_ceil(100);
    for external in [651_417_161, floor, floor - 1] {
        loss.verified_net_assets = external + 9 * COIN;
        loss.nav_per_unit = loss.verified_net_assets * COIN / loss.circulating_supply;
        assert_eq!(
            pilot_preflight(&l, &Op::NavReserveSubmit(loss.clone()), 11).is_ok(),
            external >= floor
        );
    }
    loss.circulating_supply = 100 * COIN;
    assert!(pilot_preflight(&l, &Op::NavReserveSubmit(loss), 11).is_err());
    let mut bad = l.clone();
    bad.pftl_uniswap_routes[0]
        .v2
        .as_mut()
        .unwrap()
        .primary_market_policy
        .min_order_atoms = 1;
    assert!(pilot_inventory(&bad).is_err());
    let rules = AssetExecutionCompatibility::strict();
    let cashout = |l: &mut LedgerState, op: &PftlUniswapPrimaryRedeemOperation| {
        apply_pftl_uniswap_primary_redeem(&g, l, op, 11, rules)
    };
    let mut dust = redeem.clone();
    dust.nav_amount_atoms = 9;
    dust.min_settlement_value_atoms = 1;
    assert!(cashout(&mut l.clone(), &dust).is_err());
    dust = redeem.clone();
    dust.owner = issuer.clone();
    assert!(cashout(&mut l.clone(), &dust).is_err());

    let funding = PftlUniswapRedemptionFundOperation {
        funder: issuer.clone(),
        route_id: route_id.clone(),
        amount_atoms: 8 * COIN,
        funding_sequence: Some(2),
        settlement_asset_id: series.clone(),
        funding_nonce: "77".repeat(32),
    };
    assert!(apply_pftl_uniswap_redemption_fund(&mut l.clone(), &funding, 11, None).is_err());
    let mut policy = l.pftl_uniswap_routes[0]
        .v2
        .as_ref()
        .unwrap()
        .primary_market_policy
        .clone();
    policy.policy_epoch += 1;
    policy.policy_hash = policy.computed_hash();
    let close = PftlUniswapRouteEpochAdvanceOperation {
        operator: issuer.clone(),
        route_id: route_id.clone(),
        prior_route_epoch: 1,
        next_route_epoch: 2,
        next_route_config_digest: "55".repeat(48),
        live_value_enabled: false,
        next_primary_market_policy: policy,
        settlement_source_asset_ids: Some(vec![series.clone()]),
    };
    assert!(apply_pftl_uniswap_route_epoch_advance(&mut l.clone(), &close, 11).is_err());
    let mut distress = l.clone();
    distress.nav_assets[0].nav_per_unit = 12 * COIN;
    distress.pftl_uniswap_routes[0]
        .v2
        .as_mut()
        .unwrap()
        .non_nav_spread_atoms = 5000;
    distress.pftl_uniswap_source_custody[0].spread_atoms = 5000;
    let mut haircut = redeem.clone();
    haircut.min_settlement_value_atoms = 9_005_001;
    assert!(cashout(&mut distress.clone(), &haircut).is_err());
    haircut.min_settlement_value_atoms -= 1;
    cashout(&mut distress, &haircut).unwrap();
    assert_eq!(pftl_source_totals(&distress, &route_id).unwrap(), (0, 0));
    pilot_inventory(&distress).unwrap();
    cashout(&mut l, &redeem).unwrap();
    pilot_inventory(&l).unwrap();
    assert!(cashout(&mut l.clone(), &redeem).is_err());
    l.pftl_uniswap_routes[0].paused = false;
    let mut reserve = PftlUniswapOrderReserveOperation {
        settlement_source_asset_id: Some(series),
        subscriber: buyer.clone(),
        route_id,
        reservation_id: "99".repeat(48),
        ethereum_recipient: format!("0x{}", "33".repeat(20)),
        route_epoch: 1,
        policy_epoch: 1,
        policy_hash: redeem.policy_hash,
        mint_amount_atoms: COIN,
        max_settlement_value_atoms: 1_005_000,
        expires_at_height: 40,
    };
    let hold = |l: &mut LedgerState, op: &PftlUniswapOrderReserveOperation| {
        apply_pftl_uniswap_order_reserve(&g, l, op, 12, rules)
    };
    assert_eq!(
        hold(&mut l.clone(), &reserve).unwrap_err().0,
        "pftl_uniswap_issue_capacity_exceeded"
    );
    // Isolate source and wallet checks with an unused allowance. A valid control must lock funds.
    let v = l.pftl_uniswap_routes[0].v2.as_mut().unwrap();
    v.issue_capacity_used_atoms = 0;
    v.redeem_capacity_used_atoms = 0;
    hold(&mut l.clone(), &reserve).unwrap();
    reserve.subscriber = issuer;
    assert_eq!(
        hold(&mut l.clone(), &reserve).unwrap_err().0,
        "native_market_only"
    );
    reserve.subscriber = buyer;
    reserve.settlement_source_asset_id = None;
    assert_eq!(hold(&mut l, &reserve).unwrap_err().0, "native_market_only");
}

#[test]
fn native_market_retired_zero_supply_preflight() {
    let (_, mut l, _) = holding();
    let nav = &mut l.nav_assets[0];
    nav.circulating_supply = 0;
    let mut next: NavReserveSubmitOperation = from_value(serde_json::json!({
        "issuer":nav.issuer, "asset_id":nav.asset_id, "submitter":nav.issuer, "epoch":8,
        "nav_per_unit":COIN,"circulating_supply":0,"verified_net_assets":620_000_000,
        "source_root":"77".repeat(48),"attestor_root":"88".repeat(48),
        "reserve_packet_hash":"99".repeat(48),"proof_profile":nav.proof_profile
    }))
    .unwrap();
    let r = &mut l.pftl_uniswap_routes[0];
    r.v2.as_mut().unwrap().locked_owner_atoms = Some(0);
    r.settlement_reserve_atoms = 0;
    pilot_preflight(
        &l,
        &AssetTransactionOperation::NavReserveSubmit(next.clone()),
        20,
    )
    .unwrap();
    next.circulating_supply = COIN;
    assert!(pilot_preflight(&l, &AssetTransactionOperation::NavReserveSubmit(next), 20).is_err());
}
