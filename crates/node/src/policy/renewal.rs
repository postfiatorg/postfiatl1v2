//! The signer and consensus both rebuild the only allowed successor from
//! the finalized route. New fields are immutable by construction.
use super::*;
use postfiat_types::{
    SolanaRoutePins, ValidatorDecisionV2, VaultBridgeRouteProfileActivationV1 as Activation,
    VaultBridgeRouteProfileV1 as Profile, SOLANA_USDC_ROUTE,
};

fn successor(old: &Profile, source: &SolanaRoutePins, first: u64) -> io::Result<Profile> {
    let mut next = old.clone();
    let bad = || invalid_data("invalid Solana renewal");
    let pins = next.solana.as_mut().ok_or_else(bad)?;
    let safety = pins.safety.as_mut().ok_or_else(bad)?;
    let witness = source.safety.as_ref().ok_or_else(bad)?;
    if old.route_id != SOLANA_USDC_ROUTE
        || first <= old.activation_height
        || first >= old.expires_at_height
        || pins.anchor.epoch.checked_add(1) != Some(source.anchor.epoch)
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
    next.expires_at_height = first.checked_add(4096).ok_or_else(bad)?;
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
    let current = s
        .vault_bridge_route_profiles
        .iter()
        .filter(|r| r.profile.route_id == SOLANA_USDC_ROUTE && r.profile.solana.is_some())
        .max_by_key(|r| r.profile.route_epoch)
        .ok_or_else(|| invalid_data("no current Solana route"))?;
    let profile = successor(&current.profile, source, first)?;
    let window = source.safety.as_ref().unwrap().window_blocks;
    let last = first
        .checked_add(window.min(64) - 1)
        .ok_or_else(|| invalid_data("renewal height overflow"))?;
    if first.saturating_sub(current.authorized_height) < window
        || last >= current.profile.expires_at_height
    {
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

pub(crate) fn validate(
    g: &Genesis,
    s: &GovernanceState,
    b: &GovernanceActionBatch,
    height: u64,
) -> io::Result<()> {
    let v = b.validator_decision_v2.as_ref().unwrap();
    let bad = || invalid_data("expected one exact Solana route action");
    let mut expected = if disables(b) {
        if s.policy_cutover.as_ref().is_none_or(|c| c.renewal_disabled)
            || v.reference.is_some()
            || v.bridge_control.is_some()
        {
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
        if a.amendment.veto_until_height != 0 || !(v.first..=v.last).contains(&height) {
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
