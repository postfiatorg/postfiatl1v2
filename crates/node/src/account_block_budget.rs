//! Charge account verification in both the ordered payload and its first-anchored FastPay effects.
use crate::{
    BridgeActionBatch, Genesis, GovernanceActionBatch, ShieldedActionBatch, TransactionBatch,
};
use postfiat_types::{root_accounts, FastPayCertificateV1, FastPayVersionFenceV1};
use std::io;

fn limit(genesis: &Genesis) -> u64 {
    u64::from(
        genesis
            .account_verification_units
            .map_or(root_accounts::DEFAULT_VERIFICATION_UNITS, |value| {
                value.get()
            }),
    )
}

pub(super) fn owner_and_votes(signature_hex_len: usize, votes: usize) -> u64 {
    postfiat_mempool_dag::direct_owner_work(signature_hex_len).saturating_add(votes as u64)
}

pub(super) fn anchored_work(effects: &[FastPayVersionFenceV1]) -> io::Result<u64> {
    effects.iter().try_fold(0u64, |total, effect| {
        let (owner, votes) = match effect.certificate.as_ref() {
            Some(FastPayCertificateV1::Transfer(c)) => (&c.owner_signature_hex, c.votes.len()),
            Some(FastPayCertificateV1::Unwrap(c)) => (&c.owner_signature_hex, c.votes.len()),
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "anchored effect has no certificate",
                ))
            }
        };
        Ok(total.saturating_add(owner_and_votes(owner.len(), votes)))
    })
}

pub(super) fn check_direct_capacity(
    genesis: &Genesis,
    pending: &[FastPayVersionFenceV1],
    candidate: u64,
) -> io::Result<()> {
    // Keep room to include both protective edits when a transparent block anchors these effects.
    let reserved = 8 * root_accounts::ROOT_VERIFY_FEE;
    if anchored_work(pending)?
        .saturating_add(candidate)
        .saturating_add(reserved)
        > limit(genesis)
    {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "pending FastPay effects exceed the regular account verification budget",
        ));
    }
    Ok(())
}

pub(super) fn provisional_object_ids(
    ledger: &crate::LedgerState,
    effects: &[FastPayVersionFenceV1],
) -> io::Result<std::collections::BTreeSet<String>> {
    let mut created = std::collections::BTreeSet::new();
    for effect in effects {
        let certificate = effect.certificate.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "direct effect lacks its certificate",
            )
        })?;
        let objects = postfiat_execution::account_fastpay_certificate_outputs(ledger, certificate)
            .map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid FastPay output origin: {e:?}"),
                )
            })?;
        created.extend(objects);
    }
    Ok(created)
}

pub(super) trait BatchAccountWork {
    const ORDER_DIRECT_WITH_PAYLOAD: bool = false;

    fn checks_with_effects(&self, genesis: &Genesis, units: u64) -> io::Result<()>;
}

impl BatchAccountWork for TransactionBatch {
    const ORDER_DIRECT_WITH_PAYLOAD: bool = true;

    fn checks_with_effects(&self, genesis: &Genesis, units: u64) -> io::Result<()> {
        postfiat_mempool_dag::check_account_budget_with_external_work(
            &crate::mempool_batch_domain(genesis),
            self,
            |_| true,
            units,
        )
        .map_err(crate::invalid_data)
    }
}

pub(super) fn governance_work(batch: &GovernanceActionBatch) -> u64 {
    let Some(approval) = &batch.root_approval else {
        return 0;
    };
    let quorum = approval.witnesses.len() as u64 * root_accounts::ROOT_VERIFY_FEE;
    let relay = approval
        .relay_fee
        .as_ref()
        .map_or(0, |fee| fee.verification_work());
    batch
        .fastswap_bootstraps
        .iter()
        .flat_map(|bootstrap| &bootstrap.payload.issuer_approvals)
        .fold(quorum.saturating_add(relay), |work, issuer| {
            work.saturating_add(issuer.verification_work())
        })
}

impl BatchAccountWork for GovernanceActionBatch {
    const ORDER_DIRECT_WITH_PAYLOAD: bool = true;
    fn checks_with_effects(&self, genesis: &Genesis, units: u64) -> io::Result<()> {
        check_total(genesis, units, governance_work(self))
    }
}

impl BatchAccountWork for ShieldedActionBatch {
    fn checks_with_effects(&self, genesis: &Genesis, units: u64) -> io::Result<()> {
        check_total(
            genesis,
            units,
            crate::consensus_artifacts::shielded_account_work(self),
        )
    }
}

impl BatchAccountWork for BridgeActionBatch {
    const ORDER_DIRECT_WITH_PAYLOAD: bool = true;
    fn checks_with_effects(&self, genesis: &Genesis, units: u64) -> io::Result<()> {
        check_total(genesis, units, 0)
    }
}

pub(super) fn check_total(genesis: &Genesis, effects: u64, payload: u64) -> io::Result<()> {
    if effects.saturating_add(payload) > limit(genesis) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block exceeds the account verification budget",
        ));
    }
    Ok(())
}

pub(super) fn check_batch(
    genesis: &Genesis,
    batch: &impl BatchAccountWork,
    effects: &[FastPayVersionFenceV1],
) -> io::Result<()> {
    if genesis.root_account_hash.is_none() || effects.is_empty() {
        return Ok(());
    }
    batch.checks_with_effects(genesis, anchored_work(effects)?)
}

/// Bound supplied work before replaying owner or committee signatures.
pub(super) fn block_effects<B: BatchAccountWork>(
    store: &crate::NodeStore,
    genesis: &Genesis,
    ledger: &mut crate::LedgerState,
    shielded: &crate::ShieldedState,
    batch: &B,
    supplied: Option<&[FastPayVersionFenceV1]>,
    certified: bool,
) -> io::Result<Vec<FastPayVersionFenceV1>> {
    if B::ORDER_DIRECT_WITH_PAYLOAD && genesis.root_account_hash.is_some() {
        return ordered_account_effects(store, genesis, ledger, batch, supplied, certified);
    }
    if let Some(effects) = supplied {
        check_batch(genesis, batch, effects)?;
        if certified {
            crate::reconcile_certified_fastpay_pre_state_effects(store, ledger, shielded, effects)
        } else {
            crate::reconcile_fastpay_pre_state_effects(store, ledger, shielded, effects)
        }
    } else {
        let effects = crate::fastpay_block_effects(store, ledger, shielded)?;
        check_batch(genesis, batch, &effects)?;
        Ok(effects)
    }
}

/// Undo speculative credits before ordered account inputs see the parent. A peer
/// proposing an uncertified payload must carry every still-eligible local effect.
fn ordered_account_effects(
    store: &crate::NodeStore,
    genesis: &Genesis,
    ledger: &mut crate::LedgerState,
    batch: &impl BatchAccountWork,
    supplied: Option<&[FastPayVersionFenceV1]>,
    certified: bool,
) -> io::Result<Vec<FastPayVersionFenceV1>> {
    let local = crate::fastpay_pre_state_effects_for_next_block(store, ledger)?;
    if local.is_empty() && supplied.is_none_or(|effects| effects.is_empty()) {
        return Ok(Vec::new());
    }
    if let Some(effects) = supplied {
        check_batch(genesis, batch, effects)?;
        crate::validate_fastpay_pre_state_effects(effects)?;
    }
    let height = crate::fastpay_recovery_node::fastpay_height(store)?
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "FastPay height overflow"))?;
    let mut parent = ledger.clone();
    crate::rollback_unanchored_fastpay_effects_for_certified_block(store, &mut parent, &local)?;
    let versions = parent
        .owned_objects
        .iter()
        .map(|object| (object.id.as_str(), object.version))
        .collect::<std::collections::BTreeSet<_>>();
    let present = |effect: &FastPayVersionFenceV1| {
        effect
            .inputs
            .iter()
            .all(|input| versions.contains(&(input.id.as_str(), input.version)))
    };
    let eligible = local
        .iter()
        .filter(|effect| {
            present(effect)
                && crate::block_replay_wallet::validate_fastpay_anchor_height(
                    &parent,
                    std::slice::from_ref(*effect),
                    height,
                )
                .is_ok()
        })
        .cloned()
        .collect::<Vec<_>>();
    let effects = supplied.unwrap_or(&eligible);
    if !certified && eligible.iter().any(|effect| !effects.contains(effect)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal omitted a locally durable unanchored FastPay effect",
        ));
    }
    check_batch(genesis, batch, effects)?;
    crate::validate_fastpay_pre_state_effects(effects)?;
    if !effects.iter().all(present) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay input must already exist in the certified parent",
        ));
    }
    crate::block_replay_wallet::validate_fastpay_anchor_height(&parent, effects, height)?;
    *ledger = parent;
    Ok(effects.to_vec())
}
