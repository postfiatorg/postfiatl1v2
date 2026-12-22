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

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_types::{PolicyCutover, VaultBridgeBucketState};

    #[test]
    fn mismatched_or_finished_burn_must_be_refused() {
        let c = &exit::TESTNET;
        let chain = exit::TESTNET_CHAIN;
        let mut l = LedgerState::new(vec![]);
        let bucket = VaultBridgeBucketState::new(c.family, c.domain, c.policy, 1).unwrap();
        let dest = format!(
            "solana-spl:{}:58{}",
            c.domain.split(':').nth(1).unwrap(),
            "66".repeat(31)
        );
        let r = VaultBridgeRedemption::new_for_exit(
            true,
            chain,
            "owner",
            "issuer",
            c.family,
            &bucket.bucket_id,
            c.domain,
            1,
            300_000,
            1,
            "ab".repeat(48),
            dest,
            "aa".repeat(48),
            10,
        )
        .unwrap();
        let packet = &r.withdrawal_packet_hash;
        l.vault_bridge_bucket_states.push(bucket);
        l.vault_bridge_redemptions.push(r.clone());
        pending(chain, &l, packet, 11).unwrap();
        assert!(pending(chain, &l, packet, 10).is_err());
        assert!(pending(chain, &l, &"bb".repeat(48), 11).is_err());
        for mutate in [
            (|r: &mut VaultBridgeRedemption| r.amount_atoms += 1) as fn(&mut VaultBridgeRedemption),
            |r| r.settled_atoms = 1,
            |r| r.state = "settled".into(),
            |r| r.destination_ref.push('1'),
            |r| r.withdrawal_packet.amount_atoms += 1,
            |r| r.withdrawal_packet.recipient = "00".repeat(20),
            |r| r.withdrawal_packet.burn_tx_id = "cc".repeat(48),
            |r| r.withdrawal_packet_hash = "dd".repeat(48),
            |r| r.asset_id = "ee".repeat(48),
            |r| r.bucket_id = "ff".repeat(48),
        ] {
            l.vault_bridge_redemptions[0] = r.clone();
            mutate(&mut l.vault_bridge_redemptions[0]);
            assert!(pending(chain, &l, packet, 11).is_err());
        }
    }

    #[test]
    fn duplicate_mixed_disabled_and_replayed_payouts_must_be_refused() {
        let g = Genesis::new("postfiat-local");
        let mut s = g.initial_governance();
        s.policy_cutover = Some(PolicyCutover {
            height: 10,
            parent: "ab".repeat(48),
            renewal_disabled: true,
            payouts_disabled: false,
            pending: Default::default(),
        });
        let kind = |packet: &str, sig: &str| {
            format!(
                "{}{}:42:0:{}",
                exit::PAID,
                packet.repeat(48),
                sig.repeat(64)
            )
        };
        let a = kind("11", "12");
        let b = kind("22", "23");
        let kinds = [a.clone(), b.clone()];
        let batch = prepare(&g, &s, &kinds, 11, None).unwrap();
        assert_eq!(batch, prepare(&g, &s, &kinds, 12, None).unwrap());
        assert_eq!(batch, prepare(&g, &s, &kinds, 10, Some(11)).unwrap());
        assert_ne!(batch, prepare(&g, &s, &kinds, 75, None).unwrap());
        for other in [
            a.clone(),
            kind("11", "44"),
            kind("33", "12"),
            exit::CLOSE.into(),
            exit::OPEN.into(),
            exit::RETIRE.into(),
            kind("22", "00"),
            b.replace(":42:", ":0:"),
            b.replace(":0:", ":1:"),
            b.replace(exit::PAID, exit::REFUND),
        ] {
            assert!(prepare(&g, &s, &[a.clone(), other], 11, None).is_err());
        }
        for mutate in [
            (|b: &mut GovernanceActionBatch| b.amendments[0].value = 2)
                as fn(&mut GovernanceActionBatch),
            |b| b.amendments[0].paused = true,
            |b| b.amendments[0].veto_until_height = 3,
            |b| b.validator_decision_v2.as_mut().unwrap().reference = Some("aa".repeat(48)),
            |b| b.validator_decision_v2.as_mut().unwrap().last += 1,
            |b| b.validator_decision_v2.as_mut().unwrap().nonce += 1,
        ] {
            let mut bad = batch.clone();
            mutate(&mut bad);
            assert!(validate(&s, &bad).is_err());
        }
        s.policy_cutover.as_mut().unwrap().payouts_disabled = true;
        assert!(validate(&s, &batch).is_err());
        s.policy_cutover.as_mut().unwrap().payouts_disabled = false;
        s.amendments.push(batch.amendments[0].clone());
        assert!(validate(&s, &batch).is_err());
        assert!(prepare(&g, &s, &[kind("11", "34")], 75, None).is_err());
    }
}
