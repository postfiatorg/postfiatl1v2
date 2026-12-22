// The existing v2 envelope (including its validation order) remains untouched.
// A reserved route name and canonical inert tuple signal the native conversion
// only at execution, after the release gate. The name pins the sole subscriber.
const COIN: u64 = 1_000_000;
type PilotResult<T> = Result<T, (&'static str, String)>;
fn pilot_error() -> (&'static str, String) {
    (
        "native_market_only",
        "internal BMNRC requires a funded single-wallet route and reconciled inventory".into(),
    )
}
fn native_pilot<'a>(l: &'a LedgerState, id: &str) -> Option<&'a PftlUniswapConsensusRouteState> {
    l.pftl_uniswap_routes
        .iter()
        .find(|r| r.native_only() && r.native_nav_asset_id == id)
}
fn native_initialization(
    l: &LedgerState,
    wire: &PftlUniswapRouteInitV2Operation,
) -> PilotResult<PftlUniswapRouteInitV2Operation> {
    let buyer = wire
        .route_id
        .strip_prefix("NATIVE_ONLY-")
        .ok_or_else(pilot_error)?;
    let a = l
        .asset_definition(&wire.native_nav_asset_id)
        .ok_or_else(pilot_error)?;
    let binding = format!("0x{}", "11".repeat(20));
    let p = &wire.ethereum_verification_policy;
    const BMNRC: &str = "a06661c7f8d40f69513fef41e38ead219dfe0cb586ecb45ae6b894859365f8e580c9b997075817742f128052f3ae41d6";
    let approved = a.asset_id == BMNRC
        && wire.settlement_asset_id == postfiat_types::solana_exit::TESTNET.family
        && l.nav_asset(&a.asset_id)
            .is_some_and(|n| nav_overlay::governed(l, n));
    if !approved
        || a.code != "BMNRC"
        || a.precision != 6
        || a.issuer != wire.operator
        || a.issuer == buyer
        || l.account(buyer).is_none()
        || a.clawback_enabled
        || a.freeze_enabled
        || wire.live_value_enabled
        || wire.route_epoch != 1
        || wire.opening_inventory_atoms != 0
        || wire.route_supply_cap_atoms != COIN
        || wire.handoff_controller != binding
        || wire.settlement_adapter != binding
        || wire.wrapped_navcoin_token != binding
        || wire.ethereum_chain_id != 1
        || wire.return_finality_blocks != 1
        || wire.packet_notional_cap_atoms != 1
        || p.minimum_confirmations != 1
        || p.authority_epoch != 1
        || p.committee_root.0 != [1; 48]
        || p.handoff_controller_code_hash != [1; 32]
        || p.wrapped_navcoin_code_hash != [1; 32]
    {
        return Err(pilot_error());
    }
    let mut n = wire.clone();
    n.outbound_verification_class = postfiat_types::NATIVE_ONLY.into();
    n.return_verification_class = postfiat_types::NATIVE_ONLY.into();
    n.handoff_controller.clear();
    n.settlement_adapter.clear();
    n.wrapped_navcoin_token.clear();
    n.ethereum_chain_id = 0;
    n.return_finality_blocks = 0;
    n.packet_notional_cap_atoms = 0;
    Ok(n)
}

fn pilot_inventory(l: &LedgerState) -> PilotResult<()> {
    for r in l.pftl_uniswap_routes.iter().filter(|r| r.native_only()) {
        let v = r.v2.as_ref().ok_or_else(pilot_error)?;
        let p = &v.primary_market_policy;
        let id = &r.native_nav_asset_id;
        let buyer = r
            .route_id
            .strip_prefix("NATIVE_ONLY-")
            .ok_or_else(pilot_error)?;
        let public = r.authorized_valid_supply_atoms;
        let all = v
            .locked_owner_atoms
            .unwrap_or(0)
            .checked_add(public)
            .ok_or_else(pilot_error)?;
        if p.issue_capacity_atoms != COIN
            || p.redeem_capacity_atoms != COIN
            || p.max_order_atoms != COIN
            || p.min_order_atoms != COIN
            || p.issue_multiplier_bps != 10050
            || p.redeem_multiplier_bps != 9995
            || p.max_nav_age_blocks > 80
            || p.max_nav_age_blocks == 0
            || p.spread_recipient.is_some()
            || v.issue_capacity_used_atoms
                .checked_sub(v.redeem_capacity_used_atoms)
                != Some(public)
            || v.issue_capacity_used_atoms > COIN
            || issued_asset_supply(l, id)? != all
            || l.nav_asset(id).ok_or_else(pilot_error)?.circulating_supply != all
            || l.trustline_for_account_asset(buyer, id)
                .map_or(0, |t| t.balance)
                != public
            || r.native_spendable_balances_atoms
                .get(buyer)
                .copied()
                .unwrap_or(0)
                != public
            || pftl_source_totals(l, &r.route_id)?
                != (r.settlement_reserve_atoms, v.non_nav_spread_atoms)
        {
            return Err(pilot_error());
        }
    }
    Ok(())
}

// The $8 issue is fixed and the locked balance cannot change before retirement.
// Cross multiplication preserves the inclusive 95% boundary down to one atom.
pub fn native_portfolio_in_band(r: &PftlUniswapConsensusRouteState, external: u64) -> bool {
    r.v2.as_ref()
        .and_then(|v| v.locked_owner_atoms)
        .and_then(|locked| locked.checked_sub(8 * COIN))
        .is_some_and(|opening| {
            opening > 0 && u128::from(external) * 100 >= u128::from(opening) * 95
        })
}

// The same inclusive deadline is exposed to the wallet. Zero means halted
// or invalidated. The overlay already commits the earliest unreleased receipt.
pub fn native_price_valid_through(
    l: &LedgerState,
    r: &PftlUniswapConsensusRouteState,
) -> Option<u64> {
    if !r.native_only() {
        return None;
    }
    let policy = &r.v2.as_ref()?.primary_market_policy;
    let nav = l.nav_asset(&r.native_nav_asset_id)?;
    let packet = l.nav_reserve_packet(
        &nav.asset_id,
        policy.pricing_nav_epoch,
        &policy.pricing_reserve_packet_hash,
    )?;
    let observed = if packet.observation_not_after == 0 {
        packet.submitted_at_height
    } else {
        packet.observation_not_after
    };
    let mut last = policy
        .expires_at_height
        .min(observed.saturating_add(100))
        .min(
            nav.finalized_at_height
                .saturating_add(policy.max_nav_age_blocks),
        );
    if nav.halted {
        return Some(0);
    }
    if let Some(p) = nav_profile_for_asset(l, nav) {
        if p.max_snapshot_age_blocks > 0 {
            last = last.min(observed.saturating_add(p.max_snapshot_age_blocks));
        }
        if p.max_epoch_gap_blocks > 0 {
            last = last.min(
                nav.finalized_at_height
                    .saturating_add(p.max_epoch_gap_blocks),
            );
        }
    }
    if let Some(flow) = l.nav_flow.get(&nav.asset_id) {
        if flow.impaired {
            return Some(0);
        }
        for (id, expiry) in &flow.backing_expiry {
            last = last.min(*expiry);
            let Some(bucket) = l.vault_bridge_bucket(id) else {
                return Some(0);
            };
            if bucket.source_domain.starts_with("spl:")
                && !l.solana_clients().any(|c| {
                    c.profile.profile_hash().ok().as_ref() == Some(&bucket.policy_hash)
                        && !l.solana_route_superseded(&c.profile)
                })
            {
                return Some(0);
            }
        }
    }
    Some(last)
}

fn native_return(l: &LedgerState, r: &PftlUniswapConsensusRouteState, h: u64) -> bool {
    r.native_only() && h > native_price_valid_through(l, r).unwrap_or(0)
}

fn pilot_preflight(l: &LedgerState, op: &AssetTransactionOperation, h: u64) -> PilotResult<()> {
    use AssetTransactionOperation as Op;
    let forbidden = match op {
        Op::NavMintAtNav(o) => Some(&o.asset_id),
        Op::NavRedeemAtNav(o) => Some(&o.asset_id),
        Op::IssuedPayment(o) => Some(&o.asset_id),
        Op::IssuedPaymentV2(o) => Some(&o.asset_id),
        Op::VaultBridgeNavSubscriptionAllocate(o) => Some(&o.nav_asset_id),
        _ => None,
    };
    if forbidden.is_some_and(|id| native_pilot(l, id).is_some()) {
        return Err(pilot_error());
    }
    let (id, supply, total, price, epoch) = match op {
        Op::NavReserveSubmit(o) if native_pilot(l, &o.asset_id).is_some() => (
            &o.asset_id,
            o.circulating_supply,
            o.verified_net_assets,
            o.nav_per_unit,
            o.epoch,
        ),
        Op::NavEpochFinalize(o) if native_pilot(l, &o.asset_id).is_some() => {
            let p = l
                .nav_reserve_packet(&o.asset_id, o.epoch, &o.reserve_packet_hash)
                .ok_or_else(pilot_error)?;
            (
                &o.asset_id,
                p.circulating_supply,
                p.verified_net_assets,
                p.nav_per_unit,
                p.epoch,
            )
        }
        _ => {
            let rid = match op {
                Op::PftlUniswapOrderReserve(o) => &o.route_id,
                Op::PftlUniswapPrimarySubscribeV2(o) => &o.route_id,
                Op::PftlUniswapPrimaryRedeem(o) => &o.route_id,
                Op::PftlUniswapRedemptionFund(o) => &o.route_id,
                _ => return Ok(()),
            };
            if let Some(r) = l.pftl_uniswap_route(rid).filter(|r| r.native_only()) {
                let nav = l
                    .nav_asset(&r.native_nav_asset_id)
                    .ok_or_else(pilot_error)?;
                let policy = &r.v2.as_ref().ok_or_else(pilot_error)?.primary_market_policy;
                if matches!(op, Op::PftlUniswapPrimaryRedeem(_)) && native_return(l, r, h) {
                    return Ok(());
                }
                let end = if matches!(op, Op::PftlUniswapOrderReserve(_)) {
                    h.saturating_add(1)
                } else {
                    h
                };
                if end > native_price_valid_through(l, r).unwrap_or(0)
                    || policy.pricing_nav_epoch != nav.finalized_epoch
                    || policy.pricing_reserve_packet_hash != nav.finalized_reserve_packet_hash
                    || h < policy.valid_from_height
                {
                    return Err((
                        "nav_price_window_expired",
                        "current BMNRC price required".into(),
                    ));
                }
            }
            return Ok(());
        }
    };
    let r = native_pilot(l, id).unwrap();
    let nav = l.nav_asset(id).ok_or_else(pilot_error)?;
    if r.v2.as_ref().and_then(|v| v.locked_owner_atoms) == Some(0) {
        // Only a new zero-inventory proof can follow permanent retirement.
        return if supply == 0 {
            Ok(())
        } else {
            Err(pilot_error())
        };
    }
    let external = total
        .checked_sub(r.settlement_reserve_atoms)
        .ok_or_else(pilot_error)?;
    if Some(epoch) != nav.finalized_epoch.checked_add(1)
        || supply != nav.circulating_supply
        || supply == 0
        || u128::from(total) * u128::from(COIN) / u128::from(supply) != u128::from(price)
        || !r.paused
        || !r.v2.as_ref().unwrap().active_reservations.is_empty()
    {
        return Err(pilot_error());
    }
    if !native_portfolio_in_band(r, external) {
        return Err((
            "nav_unexplained_loss",
            "portfolio fell more than 5% below opening".into(),
        ));
    }
    Ok(())
}

// First disabled roll closes issuance. A second disabled roll, explicitly
// removing the source, burns all locked units and returns residual cash last.
fn pilot_roll(
    l: &mut LedgerState,
    r: &mut PftlUniswapConsensusRouteState,
    o: &PftlUniswapRouteEpochAdvanceOperation,
    h: u64,
) -> PilotResult<()> {
    let v = r.v2.as_mut().ok_or_else(pilot_error)?;
    let sources = o
        .settlement_source_asset_ids
        .as_deref()
        .ok_or_else(pilot_error)?;
    let existing = l
        .pftl_uniswap_source_custody
        .iter()
        .find(|s| s.route_id == r.route_id);
    if v.locked_owner_atoms == Some(0)
        || o.operator
            != l.nav_asset(&r.native_nav_asset_id)
                .ok_or_else(pilot_error)?
                .issuer
    {
        return Err(pilot_error());
    }
    if o.live_value_enabled || r.live_value_enabled {
        let [source] = sources else {
            return Err(pilot_error());
        };
        let def = l.asset_definition(source).ok_or_else(pilot_error)?;
        let b = l
            .vault_bridge_bucket(&def.source_bucket_id)
            .ok_or_else(pilot_error)?;
        if !b.source_domain.starts_with("spl:")
            || existing.is_some_and(|s| s.asset_id != *source)
            || (!r.live_value_enabled && existing.is_some())
            || (!o.live_value_enabled && (!r.paused || r.authorized_valid_supply_atoms != 0))
        {
            return Err(pilot_error());
        }
    } else {
        let s = existing.ok_or_else(pilot_error)?;
        if !sources.is_empty()
            || !r.paused
            || r.authorized_valid_supply_atoms != 0
            || v.locked_owner_atoms.is_none()
            || !s.reservation_escrows.is_empty()
        {
            return Err(pilot_error());
        }
        let payout = s
            .principal_atoms
            .checked_add(s.spread_atoms)
            .ok_or_else(pilot_error)?;
        let source = s.asset_id.clone();
        let s = l
            .pftl_uniswap_source_custody
            .iter_mut()
            .find(|s| s.route_id == r.route_id)
            .unwrap();
        s.principal_atoms = 0;
        s.spread_atoms = 0;
        s.principal_by_height.clear();
        s.last_principal_update_height = h;
        r.settlement_reserve_atoms = 0;
        v.non_nav_spread_atoms = 0;
        v.locked_owner_atoms = Some(0);
        l.nav_asset_mut(&r.native_nav_asset_id)
            .ok_or_else(pilot_error)?
            .circulating_supply = 0;
        if payout > 0 {
            credit_issued_asset_balance_from_custody(
                l,
                &o.operator,
                &source,
                payout,
                "owner residual",
            )?;
        }
    }
    Ok(())
}
