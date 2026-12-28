//! Only the finalized transaction reference comes from the observers. The
//! packet hash commits the complete withdrawal, including recipient and amount.
use super::*;
use postfiat_types::{solana_exit as exit, ValidatorDecisionV2, VaultBridgeRedemption};

pub fn pending<'a>(
    chain: &str,
    l: &'a LedgerState,
    packet: &str,
    h: u64,
) -> io::Result<&'a VaultBridgeRedemption> {
    let custody = exit::custody(chain);
    let r = l
        .vault_bridge_redemptions
        .iter()
        .find(|r| r.withdrawal_packet_hash == packet)
        .ok_or_else(|| invalid_data("unknown withdrawal packet"))?;
    r.validate_for_chain(chain).map_err(invalid_data)?;
    if r.state != postfiat_types::VAULT_BRIDGE_REDEMPTION_STATE_PENDING
        || r.settled_atoms != 0
        || r.created_at_height >= h
        || r.asset_id != custody.family
        || !r.destination_ref.starts_with("solana-spl:")
        || postfiat_types::vault_bridge_withdrawal_packet_hash(&r.withdrawal_packet)
            .map_err(invalid_data)?
            != packet
        || r.withdrawal_packet.source_chain_id != postfiat_types::SOLANA_EGRESS_PACKET_CHAIN
        || l.vault_bridge_bucket(&r.bucket_id)
            .is_none_or(|b| !custody.matches(b, true))
    {
        return Err(invalid_data("expected a pending Solana burn"));
    }
    Ok(r)
}

pub fn check_parent(
    g: &Genesis,
    l: &LedgerState,
    b: &GovernanceActionBatch,
    h: u64,
) -> io::Result<()> {
    if route(b) == Some(&RouteAction::RecordPayouts) {
        for a in &b.amendments {
            let p = exit::payout_fields(&a.kind).map_err(invalid_data)?;
            pending(&g.chain_id, l, p.packet_hash, h)?;
        }
    }
    Ok(())
}

fn first(s: &GovernanceState, next: u64, requested: Option<u64>) -> io::Result<u64> {
    let base = s
        .policy_cutover
        .as_ref()
        .filter(|c| !c.payouts_disabled)
        .and_then(|c| c.height.checked_add(1))
        .ok_or_else(|| invalid_data("automatic payouts unavailable"))?;
    renewal::boundary(base, 64, next, requested)
}

pub fn prepare(
    g: &Genesis,
    s: &GovernanceState,
    kinds: &[String],
    next: u64,
    requested: Option<u64>,
) -> io::Result<GovernanceActionBatch> {
    let first = first(s, next, requested)?;
    let ids = active_validator_ids(s)?;
    let config = EssentialSubsetConfig::all_of(ids.clone());
    let mut b = GovernanceActionBatch::new("", vec![]);
    for kind in kinds {
        b.amendments.push(
            ratify_governance_amendment_with_lifecycle(
                &cobalt_domain(g),
                &config,
                kind,
                1,
                ids.clone(),
                GovernanceAmendmentLifecycle {
                    activation_height: first,
                    veto_until_height: 0,
                    paused: false,
                },
            )
            .map_err(invalid_data)?,
        );
    }
    b.validator_decision_v2 = Some(ValidatorDecisionV2 {
        route_action: Some(RouteAction::RecordPayouts),
        first,
        last: first
            .checked_add(63)
            .ok_or_else(|| invalid_data("payout height overflow"))?,
        nonce: first,
        ancestor: s.policy_cutover.as_ref().unwrap().parent.clone(),
        ..Default::default()
    });
    validate(s, &b)?;
    Ok(b)
}

pub(super) fn validate(s: &GovernanceState, b: &GovernanceActionBatch) -> io::Result<()> {
    let bad = || invalid_data("expected only distinct finalized payouts");
    let v = b.validator_decision_v2.as_ref().ok_or_else(bad)?;
    first(s, v.first, Some(v.first))?;
    let mut expected = GovernanceActionBatch::new(&b.batch_id, b.amendments.clone());
    expected.validator_decision_v2 = Some(v.clone());
    if expected != *b
        || b.amendments.is_empty()
        || v.reference.is_some()
        || v.bridge_control.is_some()
        || v.nonce != v.first
        || v.first.checked_add(63) != Some(v.last)
    {
        return Err(bad());
    }
    let mut packets = BTreeSet::new();
    let mut signatures = BTreeSet::new();
    for a in &b.amendments {
        let p = exit::payout_fields(&a.kind).map_err(invalid_data)?;
        if a.value != 1
            || a.paused
            || a.veto_until_height != 0
            || !a.signed_authorizations.is_empty()
            || p.index != 0
            || !packets.insert(p.packet_hash)
            || !signatures.insert(p.signature_hex)
        {
            return Err(bad());
        }
    }
    for a in s
        .amendments
        .iter()
        .filter(|a| a.kind.starts_with(exit::PAID))
    {
        let p = exit::payout_fields(&a.kind).map_err(invalid_data)?;
        if packets.contains(p.packet_hash) || signatures.contains(p.signature_hex) {
            return Err(bad());
        }
    }
    Ok(())
}
