//! The signer and consensus both rebuild the only allowed successor from
//! the finalized route. New fields are immutable by construction.
use super::*;
use postfiat_types::{
    SolanaRoutePins, ValidatorDecisionV2, VaultBridgeRouteProfileActivationV1 as Activation,
    VaultBridgeRouteProfileV1 as Profile, SOLANA_USDC_ROUTE,
};

pub(crate) const RENEWAL_TERM_BLOCKS: u64 = 8_192;

fn successor(old: &Profile, source: &SolanaRoutePins, first: u64) -> io::Result<Profile> {
    let mut next = old.clone();
    let bad = || invalid_data("invalid Solana renewal");
    let pins = next.solana.as_mut().ok_or_else(bad)?;
    let safety = pins.safety.as_mut().ok_or_else(bad)?;
    let witness = source.safety.as_ref().ok_or_else(bad)?;
    // The full target bank opens both commitments independently. Neither
    // case accepts a partial transition through a skipped epoch.
    if old.route_id != SOLANA_USDC_ROUTE
        || first <= old.activation_height
        || !matches!(
            source.anchor.epoch.checked_sub(pins.anchor.epoch),
            Some(1 | 2)
        )
        || source.anchor_slot <= pins.anchor_slot
        || source.slot_epoch(source.anchor_slot) != Some(source.anchor.epoch)
        || source.slot_epoch(source.anchor_slot - 1) == Some(source.anchor.epoch)
        || witness.ranked_keys_hex.is_empty()
        || !safety.ranked_pop_hex.is_empty()
    {
        return Err(bad());
    }
    next.route_epoch = old.route_epoch.checked_add(1).ok_or_else(bad)?;
    next.activation_height = first;
    next.expires_at_height = first.checked_add(RENEWAL_TERM_BLOCKS).ok_or_else(bad)?;
    pins.anchor_slot = source.anchor_slot;
    pins.anchor.epoch = source.anchor.epoch;
    pins.anchor
        .validator_set_hash
        .clone_from(&source.anchor.validator_set_hash);
    pins.anchor
        .known_key_table_hash
        .clone_from(&source.anchor.known_key_table_hash);
    pins.anchor
        .total_stake
        .clone_from(&source.anchor.total_stake);
    safety.ranked_keys_hex.clone_from(&witness.ranked_keys_hex);
    if pins != source {
        return Err(bad());
    }
    next.validate().map_err(invalid_data)?;
    Ok(next)
}

/// Partition eligible heights into disjoint windows. A timer may join the
/// current window at any height. Near a boundary the collector can request
/// the next window from a seat one block behind.
pub fn boundary(base: u64, width: u64, next: u64, requested: Option<u64>) -> io::Result<u64> {
    let bad = || invalid_data("outside automatic signing window");
    let height = requested.unwrap_or(next);
    if width == 0 || height < base || height > next.saturating_add(1) {
        return Err(bad());
    }
    let first = height - (height - base) % width;
    if requested.is_some_and(|r| r != first) || next.saturating_sub(first) >= width {
        return Err(bad());
    }
    Ok(first)
}

pub fn first(s: &GovernanceState, next: u64, requested: Option<u64>) -> io::Result<u64> {
    let r = current(s)?;
    let window = r
        .profile
        .solana
        .as_ref()
        .and_then(|p| p.safety.as_ref())
        .ok_or_else(|| invalid_data("missing safety"))?
        .window_blocks;
    let base = r
        .authorized_height
        .checked_add(window)
        .ok_or_else(|| invalid_data("renewal height overflow"))?;
    let switched = s
        .policy_cutover
        .as_ref()
        .and_then(|c| c.height.checked_add(1))
        .ok_or_else(|| invalid_data("automatic renewal unavailable"))?;
    boundary(base.max(switched), window.min(64), next, requested)
}

fn current(s: &GovernanceState) -> io::Result<&postfiat_types::VaultBridgeRouteProfileRecordV1> {
    s.vault_bridge_route_profiles
        .iter()
        .filter(|r| r.profile.route_id == SOLANA_USDC_ROUTE && r.profile.solana.is_some())
        .max_by_key(|r| r.profile.route_epoch)
        .ok_or_else(|| invalid_data("no current Solana route"))
}

pub fn prepare(
    g: &Genesis,
    s: &GovernanceState,
    source: &SolanaRoutePins,
    first: u64,
) -> io::Result<GovernanceActionBatch> {
    let c = s
        .policy_cutover
        .as_ref()
        .filter(|c| !c.renewal_disabled)
        .ok_or_else(|| invalid_data("automatic renewal unavailable"))?;
    self::first(s, first, Some(first))?;
    let current = current(s)?;
    let profile = successor(&current.profile, source, first)?;
    let window = source.safety.as_ref().unwrap().window_blocks;
    let last = first
        .checked_add(window.min(64) - 1)
        .ok_or_else(|| invalid_data("renewal height overflow"))?;
    if last >= current.profile.expires_at_height {
        return Err(invalid_data("outside Solana renewal window"));
    }
    postfiat_execution::verify_solana_anchor(source, &g.chain_id, first).map_err(invalid_data)?;
    let ids = active_validator_ids(s)?;
    let kind = postfiat_types::vault_bridge_route_amendment_kind(&profile).map_err(invalid_data)?;
    let amendment = ratify_governance_amendment_with_lifecycle(
        &cobalt_domain(g),
        &EssentialSubsetConfig::all_of(ids.clone()),
        &kind,
        profile.route_epoch,
        ids,
        GovernanceAmendmentLifecycle {
            activation_height: first,
            veto_until_height: 0,
            paused: false,
        },
    )
    .map_err(invalid_data)?;
    let mut b = GovernanceActionBatch::new("", vec![]);
    b.validator_decision_v2 = Some(ValidatorDecisionV2 {
        route_action: Some(RouteAction::Renew),
        first,
        last,
        nonce: u64::from(profile.route_epoch),
        ancestor: c.parent.clone(),
        ..Default::default()
    });
    b.vault_bridge_route_profile_activations.push(Activation {
        schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1.into(),
        profile,
        amendment,
        tier4_finality_bootstrap: None,
        arc_finality_bootstrap: None,
        beacon_finality_bootstrap: None,
    });
    Ok(b)
}

/// A vote-key renewal may refresh a profile only after the ledger client
/// has authenticated the target epoch. Check before signing or voting, and
/// again against the actual parent on commit and historical state replay.
pub fn check_parent(ledger: &LedgerState, b: &GovernanceActionBatch) -> io::Result<()> {
    if !matches!(route(b), Some(RouteAction::Renew)) {
        return Ok(());
    }
    let bad = || invalid_data("Solana anchor conflicts with authenticated epoch");
    let [a] = b.vault_bridge_route_profile_activations.as_slice() else {
        return Err(bad());
    };
    let new = &a.profile.solana.as_ref().ok_or_else(bad)?.anchor;
    let prior = ledger
        .solana_clients()
        .filter(|r| r.profile.route_id == a.profile.route_id)
        .max_by_key(|r| r.profile.route_epoch)
        .ok_or_else(bad)?;
    if new.epoch != prior.client.epoch
        || new.validator_set_hash != prior.client.validator_set_hash
        || new.total_stake != prior.client.total_stake
        || new.known_key_table_hash != prior.client.known_key_table_hash
    {
        return Err(bad());
    }
    Ok(())
}

pub(crate) fn validate(
    g: &Genesis,
    s: &GovernanceState,
    b: &GovernanceActionBatch,
) -> io::Result<()> {
    let v = b.validator_decision_v2.as_ref().unwrap();
    let bad = || invalid_data("expected one exact Solana route action");
    let mut expected = if disables(b) {
        let c = s.policy_cutover.as_ref().ok_or_else(bad)?;
        let disabled = if v.route_action == Some(RouteAction::DisablePayouts) {
            c.payouts_disabled
        } else {
            c.renewal_disabled
        };
        if disabled || v.reference.is_some() || v.bridge_control.is_some() {
            return Err(bad());
        }
        let mut empty = GovernanceActionBatch::new("", vec![]);
        empty.validator_decision_v2 = Some(v.clone());
        empty
    } else {
        let [a] = b.vault_bridge_route_profile_activations.as_slice() else {
            return Err(bad());
        };
        let mut exact = prepare(g, s, a.profile.solana.as_ref().ok_or_else(bad)?, v.first)?;
        // Assembly reconstructs and checks the complete certificate. Only its
        // derived fields may differ between the draft and the signed batch.
        let row = &mut exact.vault_bridge_route_profile_activations[0];
        a.validate().map_err(invalid_data)?;
        if a.amendment.veto_until_height != 0 {
            return Err(bad());
        }
        row.amendment.clone_from(&a.amendment);
        exact
            .validator_decision_v2
            .as_mut()
            .unwrap()
            .approvals
            .clone_from(&v.approvals);
        exact
    };
    expected.batch_id.clone_from(&b.batch_id);
    if expected != *b {
        return Err(bad());
    }
    Ok(())
}

#[test]
fn disjoint_windows_tolerate_skew_and_retry() {
    let base = 5431 + 1440;
    assert!(boundary(base, 64, base - 1, None).is_err());
    assert_eq!(boundary(base, 64, base - 1, Some(base)).unwrap(), base);
    for h in base..base + 64 {
        assert_eq!(boundary(base, 64, h, None).unwrap(), base);
    }
    assert!(boundary(base, 64, base + 64, Some(base)).is_err());
    assert!(boundary(base, 64, base + 64, Some(base + 1)).is_err());
    assert_eq!(boundary(base, 64, base + 64, None).unwrap(), base + 64);
}
