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
    fn checks_with_effects(&self, genesis: &Genesis, units: u64) -> io::Result<()>;
}

impl BatchAccountWork for TransactionBatch {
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
    let votes = batch
        .validator_decision_v2
        .as_ref()
        .map_or(0, |v| v.approvals.len() as u64)
        + batch.validator_decision_v1.as_ref().map_or(0, |v| {
            let signatures = (v.approvals.len() + v.readiness.len()) as u64;
            // Reserve the full nested transcript, binding and key-proof work
            // before verifying a trust decision. Keep room for anchored effects.
            if crate::cobalt_authority::is_trust_batch(batch) {
                signatures + 3072
            } else {
                signatures
            }
        });
    let Some(approval) = &batch.root_approval else {
        return votes;
    };
    let quorum = votes + approval.witnesses.len() as u64 * root_accounts::ROOT_VERIFY_FEE;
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
    fn checks_with_effects(&self, genesis: &Genesis, units: u64) -> io::Result<()> {
        check_total(genesis, units, 0)
    }
}

/// Account work includes attempted signatures, irrespective of their results.
pub(super) fn check_v1(
    genesis: &Genesis,
    effects: &[FastPayVersionFenceV1],
    payload: u64,
) -> io::Result<()> {
    let anchored = anchored_work(effects)?;
    check_total(genesis, anchored, payload)?;
    crate::fee_schedule_v1::Budget::default()
        .charge_signatures(anchored.saturating_add(payload))
        .map_err(crate::invalid_data)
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

/// Reconcile a block against the local ledger without originating an offer.
pub(super) fn block_effects(
    store: &crate::NodeStore,
    genesis: &Genesis,
    ledger: &mut crate::LedgerState,
    shielded: &crate::ShieldedState,
    batch: &impl BatchAccountWork,
    supplied: Option<&[FastPayVersionFenceV1]>,
    certified: bool,
) -> io::Result<Vec<FastPayVersionFenceV1>> {
    bounded_block_effects(
        store, genesis, ledger, shielded, batch, supplied, certified, None,
    )
}

/// Only the originator selects carried effects from its transactional journal.
/// A voter or forwarded signer always rebuilds the supplied list as given.
#[allow(clippy::too_many_arguments)]
pub(super) fn proposal_effects(
    store: &crate::NodeStore,
    genesis: &Genesis,
    governance: &crate::GovernanceState,
    ledger: &mut crate::LedgerState,
    shielded: &crate::ShieldedState,
    batch: &impl BatchAccountWork,
    supplied: Option<&[FastPayVersionFenceV1]>,
    snapshot_tip_height: Option<u64>,
) -> io::Result<Vec<FastPayVersionFenceV1>> {
    if let (None, Some(tip)) = (supplied, snapshot_tip_height) {
        let carried = crate::carried_over_fastpay_effects(store, ledger)?;
        if !carried.is_empty() {
            return offer_carried_over_effects(
                store, genesis, governance, ledger, shielded, batch, carried, tip,
            );
        }
    }
    bounded_block_effects(
        store,
        genesis,
        ledger,
        shielded,
        batch,
        supplied,
        false,
        snapshot_tip_height,
    )
}

/// The effects the one-at-a-time tries of one proposal may check in all. Each
/// try checks every effect kept so far again, so without this bound a declined
/// offer costs the square of its length and the proposer misses its round. An
/// effect the bound leaves out stays carried over for a later block.
const MAX_CARRIED_OVER_RETRY_CHECKS: usize =
    2 * postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK;

/// A proposer adds carried-over effects to its local selection only while the
/// list passes the check every peer runs on the proposal. Peers never demand
/// these effects, so a step that fails is left out and the others are still
/// offered. An offer also never takes the ledger's last
/// room for a new FastPay lock: an owned deposit in the batch needs that room,
/// and the proposer would decline its own block without it.
#[allow(clippy::too_many_arguments)]
fn offer_carried_over_effects(
    store: &crate::NodeStore,
    genesis: &Genesis,
    governance: &crate::GovernanceState,
    ledger: &mut crate::LedgerState,
    shielded: &crate::ShieldedState,
    batch: &impl BatchAccountWork,
    carried: Vec<FastPayVersionFenceV1>,
    tip: u64,
) -> io::Result<Vec<FastPayVersionFenceV1>> {
    let mut local_ledger = ledger.clone();
    let local = bounded_block_effects(
        store,
        genesis,
        &mut local_ledger,
        shielded,
        batch,
        None,
        false,
        Some(tip),
    )?;
    let max = postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK;
    if local.len() >= max {
        *ledger = local_ledger;
        return Ok(local);
    }
    let local_lock_room =
        postfiat_execution::ensure_fastpay_new_lock_capacity(&local_ledger).is_ok();
    let height = next_height(tip)?;
    let trial = |effects: &[FastPayVersionFenceV1]| -> io::Result<Option<crate::LedgerState>> {
        // Decline a double spend before doing any signature work, even when
        // the two certificates are separated in lock order.
        let mut inputs = std::collections::BTreeSet::new();
        if effects
            .iter()
            .flat_map(|e| &e.inputs)
            .any(|input| !inputs.insert((input.id.as_str(), input.version)))
        {
            return Ok(None);
        }
        let mut candidate = ledger.clone();
        bounded_block_effects(
            store,
            genesis,
            &mut candidate,
            shielded,
            batch,
            Some(effects),
            false,
            Some(tip),
        )?;
        // Legacy reconciliation already applies the certificates. Ordered
        // accounts leave the rolled-back parent for actual block execution.
        let preview;
        let settled = if genesis.root_account_hash.is_some() {
            preview =
                preview_ordered_offer(genesis, governance, &candidate, shielded, effects, height)?;
            &preview
        } else {
            &candidate
        };
        if local_lock_room && postfiat_execution::ensure_fastpay_new_lock_capacity(settled).is_err()
        {
            return Ok(None);
        }
        Ok(Some(candidate))
    };
    let offer = |effects: &[FastPayVersionFenceV1]| match trial(effects) {
        // Only an invalid candidate can be skipped. In particular, WouldBlock
        // invalidates the entire selection, including the local fallback.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Ok(None),
        result => result,
    };
    let whole = with_offered(&local, carried.iter().take(max - local.len()));
    if let Some(candidate) = offer(&whole)? {
        *ledger = candidate;
        return Ok(whole);
    }
    let (mut kept, mut kept_ledger) = (local, local_ledger);
    if carried.len() > 1 {
        let mut remaining = MAX_CARRIED_OVER_RETRY_CHECKS;
        for step in carried.iter().take(max) {
            let cost = kept.len() + 1;
            if cost > max || cost > remaining {
                break;
            }
            remaining -= cost;
            let tried = with_offered(&kept, [step]);
            if let Some(candidate) = offer(&tried)? {
                (kept, kept_ledger) = (tried, candidate);
            }
        }
    }
    *ledger = kept_ledger;
    Ok(kept)
}

/// Trial settlement is private to the proposer's carried offer. Replay the
/// same phases as a block on a scratch overlay, including both pruning passes.
fn preview_ordered_offer(
    genesis: &Genesis,
    governance: &crate::GovernanceState,
    parent: &crate::LedgerState,
    shielded: &crate::ShieldedState,
    effects: &[FastPayVersionFenceV1],
    height: u64,
) -> io::Result<crate::LedgerState> {
    let mut preview = parent.clone();
    let rules = crate::block_replay_wallet::FastPayFenceRules::at(genesis, governance, height);
    crate::execution_actions::with_fastpay_block_pruning(
        &mut preview,
        postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        governance.fastpay_redemption_v1_activation_height(),
        height,
        effects,
        |state| {
            for group in crate::account_direct::phases(state, effects)? {
                crate::account_direct::settle(state, shielded, &group, rules, height)?;
            }
            Ok(Vec::new())
        },
    )?;
    Ok(preview)
}

fn next_height(tip: u64) -> io::Result<u64> {
    tip.checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "FastPay height overflow"))
}

/// `effects` plus the offered steps, in the lock order a block requires.
fn with_offered<'a>(
    effects: &[FastPayVersionFenceV1],
    offered: impl IntoIterator<Item = &'a FastPayVersionFenceV1>,
) -> Vec<FastPayVersionFenceV1> {
    let mut list = effects.to_vec();
    list.extend(offered.into_iter().cloned());
    list.sort_by(|left, right| left.lock_id.cmp(&right.lock_id));
    list
}

/// Bound supplied work before replaying owner or committee signatures.
#[allow(clippy::too_many_arguments)]
fn bounded_block_effects(
    store: &crate::NodeStore,
    genesis: &Genesis,
    ledger: &mut crate::LedgerState,
    shielded: &crate::ShieldedState,
    batch: &impl BatchAccountWork,
    supplied: Option<&[FastPayVersionFenceV1]>,
    certified: bool,
    snapshot_tip_height: Option<u64>,
) -> io::Result<Vec<FastPayVersionFenceV1>> {
    if genesis.root_account_hash.is_some() {
        return ordered_account_effects(
            store,
            genesis,
            ledger,
            batch,
            supplied,
            certified,
            snapshot_tip_height,
        );
    }
    if let Some(effects) = supplied {
        check_batch(genesis, batch, effects)?;
        if certified {
            crate::reconcile_certified_fastpay_pre_state_effects(store, ledger, shielded, effects)
        } else {
            crate::reconcile_fastpay_pre_state_effects(store, ledger, shielded, effects)
        }
    } else {
        let effects =
            crate::block_replay_wallet::select_local_fastpay_effects(store, ledger, shielded)?;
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
    snapshot_tip_height: Option<u64>,
) -> io::Result<Vec<FastPayVersionFenceV1>> {
    let local = crate::fastpay_pre_state_effects_for_next_block(store, ledger)?;
    if local.is_empty() && supplied.is_none_or(|effects| effects.is_empty()) {
        return Ok(Vec::new());
    }
    if let Some(effects) = supplied {
        check_batch(genesis, batch, effects)?;
        crate::validate_fastpay_pre_state_effects(effects)?;
    }
    let height = next_height(match snapshot_tip_height {
        Some(tip) => tip,
        None => crate::fastpay_recovery_node::fastpay_height(store)?,
    })?;
    let mut parent = ledger.clone();
    crate::rollback_unanchored_fastpay_effects_for_certified_block_at_tip(
        store,
        genesis,
        &mut parent,
        &local,
        snapshot_tip_height,
    )?;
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
    if !certified
        && eligible
            .iter()
            .any(|effect| !effects.iter().any(|e| e.eq_ignoring_vote_order(effect)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            crate::OmittedFastPayEffect,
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

// The activation and block execution call sites live in the integration wave.
// Keep the historical entry points above independent of the new accounting.
#[allow(unused_imports)]
pub(super) use pricing_v1::*;
#[allow(dead_code)]
mod pricing_v1 {
    use super::*;
    use crate::LedgerState;
    use postfiat_crypto_provider::SignatureScheme;
    use postfiat_execution::{resolve_fastpay_order_committee, FastPayDecisionBranch};
    use postfiat_mempool_dag::{MAX_BATCH_PAYLOAD_BYTES, MAX_BATCH_TRANSACTIONS};
    use postfiat_types::{
        root_accounts::*, AssetTransactionOperation as Asset, FastLanePrimaryOperationV1 as Lane,
        FastLanePrimaryTransactionV1, FastPayProfileRules, FastPayRecoveryCommitteeV1,
        FastPayRecoveryDecisionRequestV1, FastPaySignedOrderV1, SignedAssetTransaction,
    };
    use std::{borrow::Cow, collections::BTreeSet};

    fn invalid(msg: impl std::fmt::Debug) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, format!("{msg:?}"))
    }
    fn require(ok: bool, message: &'static str) -> io::Result<()> {
        if ok {
            Ok(())
        } else {
            Err(invalid(message))
        }
    }
    fn add(a: u64, b: u64) -> io::Result<u64> {
        a.checked_add(b)
            .ok_or_else(|| invalid("verification work overflow"))
    }
    fn mul(a: u64, b: u64) -> io::Result<u64> {
        a.checked_mul(b)
            .ok_or_else(|| invalid("verification work overflow"))
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct RecoveryPricingContext {
        pub pricing_v1_active: bool,
        pub root_profile: bool,
        pub height: u64,
        pub active_scheme: SignatureScheme,
        pub rules: FastPayProfileRules,
        pub limit: u64,
    }
    impl RecoveryPricingContext {
        pub(crate) fn resolve(
            genesis: &Genesis,
            governance: &crate::GovernanceState,
            height: u64,
            pricing_v1_active: bool,
        ) -> io::Result<Self> {
            let root_profile = genesis.root_account_hash.is_some();
            let active_scheme = if pricing_v1_active && root_profile {
                crate::cobalt_authority::effective_epoch(genesis, governance, height)
                    .map_err(invalid)?
                    .scheme
            } else {
                SignatureScheme::MlDsa65
            };
            Ok(Self {
                pricing_v1_active,
                root_profile,
                height,
                active_scheme,
                rules: genesis.fastpay_profile_rules_at(height),
                limit: limit(genesis),
            })
        }
        fn regular(self) -> io::Result<u64> {
            self.limit
                .checked_sub(PROTECTED_EDIT_RESERVE_UNITS)
                .ok_or_else(|| invalid("verification_limit_below_reserve"))
        }
        fn voters(self) -> usize {
            self.rules.voter_limit(self.root_profile)
        }
        fn emergency(self) -> bool {
            validator_sig_units(self.active_scheme) > 1
        }
    }

    fn committee_scheme(
        cm: &FastPayRecoveryCommitteeV1,
        active: Option<SignatureScheme>,
    ) -> io::Result<SignatureScheme> {
        let scheme = cm.scheme().map_err(invalid)?;
        require(
            active.is_none_or(|s| validator_sig_units(scheme) <= validator_sig_units(s)),
            "committee exceeds active signature weight",
        )?;
        Ok(scheme)
    }

    fn decision_charge(
        req: &FastPayRecoveryDecisionRequestV1,
        branch: FastPayDecisionBranch<'_>,
        max_voters: usize,
        active: Option<SignatureScheme>,
    ) -> io::Result<u64> {
        let owner = fastpay_decision_owner_units(req);
        let att = |cm: &FastPayRecoveryCommitteeV1| {
            fastpay_votes_units(
                req.cancel_attestations
                    .iter()
                    .map(|a| a.signature_hex.len()),
                committee_scheme(cm, active)?,
            )
            .map_err(invalid)
        };
        match branch {
            FastPayDecisionBranch::Replay {
                order_committee, ..
            } => add(owner, att(order_committee)?.max(1)),
            FastPayDecisionBranch::Confirm {
                certificate,
                order_committee,
            } => {
                let retained_owner = fastpay_certificate_owner_units(certificate);
                require(
                    certificate.vote_count() <= max_voters && retained_owner <= owner,
                    "retained certificate exceeds decision reservation",
                )?;
                let scheme = committee_scheme(order_committee, active)?;
                let votes = mul(
                    u64::try_from(certificate.vote_count()).map_err(invalid)?,
                    validator_sig_units(scheme),
                )?;
                add(add(owner, retained_owner)?, votes)
            }
            FastPayDecisionBranch::Cancel { cancel_committee } => {
                add(mul(2, owner)?, cancel_committee.map_or(Ok(0), att)?)
            }
        }
    }

    pub(crate) fn decision_units(
        ledger: &LedgerState,
        req: &FastPayRecoveryDecisionRequestV1,
        height: u64,
        rules: FastPayProfileRules,
        recovery_v2: bool,
    ) -> io::Result<u64> {
        let branch = postfiat_execution::resolve_fastpay_decision_branch(
            ledger,
            req,
            height,
            rules,
            recovery_v2,
        )
        .map_err(invalid)?;
        decision_charge(
            req,
            branch,
            rules.voter_limit(ledger.everyday_key_owners.is_some()),
            None,
        )
    }

    fn certificate_units(
        ledger: &LedgerState,
        cert: &FastPayCertificateV1,
        height: u64,
        active: Option<SignatureScheme>,
    ) -> io::Result<u64> {
        let (_, cm) =
            resolve_fastpay_order_committee(ledger, cert.domain(), cert.recovery(), height)
                .map_err(invalid)?;
        fastpay_direct_effect_units(cert, committee_scheme(cm, active)?).map_err(invalid)
    }

    pub(crate) fn reveal_units_for_ledger(
        ledger: &LedgerState,
        cert: &FastPayCertificateV1,
        height: u64,
    ) -> io::Result<u64> {
        certificate_units(ledger, cert, height, None)
    }
    fn confirmed(effect: &FastPayVersionFenceV1) -> io::Result<&FastPayCertificateV1> {
        require(
            effect.origin == postfiat_types::FastPayFenceOriginV1::Consensusless
                && matches!(
                    effect.decision,
                    postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }
                ),
            "not a direct confirmation",
        )?;
        effect
            .certificate
            .as_ref()
            .ok_or_else(|| invalid("missing direct certificate"))
    }
    pub(crate) fn direct_effect_units_for_ledger(
        ledger: &LedgerState,
        effect: &FastPayVersionFenceV1,
        height: u64,
    ) -> io::Result<u64> {
        certificate_units(ledger, confirmed(effect)?, height, None)
    }

    fn asset_work(tx: &SignedAssetTransaction) -> io::Result<u64> {
        let auth = match &tx.unsigned.operation {
            Asset::RootPayment(op) => add(
                ROOT_VERIFY_FEE,
                approval_work(op.everyday_approval.as_deref()),
            )?,
            Asset::AppointEverydayKey(op) | Asset::ReplaceEverydayKey(op) => add(
                ROOT_VERIFY_FEE,
                op.everyday_scheme.as_deref().map_or(1, everyday_work) + op.rotation_work(),
            )?,
            _ if tx.unsigned.uses_root_authority() => add(
                ROOT_VERIFY_FEE,
                approval_work(
                    tx.unsigned
                        .root_business
                        .as_ref()
                        .and_then(|a| a.everyday_approval.as_deref()),
                ),
            )?,
            _ => everyday_work(&tx.algorithm_id),
        };
        if let Asset::VaultBridgeRedeemSettle(op) = &tx.unsigned.operation {
            add(auth, mul(2, op.account_observer_work())?)
        } else {
            Ok(auth)
        }
    }

    /// The DAG's business and rejected-fee multiplier applies only to A and D.
    fn non_lane_work(batch: &TransactionBatch) -> io::Result<u64> {
        let mut work = 0;
        for id in batch
            .transactions
            .iter()
            .map(|t| &t.algorithm_id)
            .chain(batch.payments_v2.iter().map(|t| &t.algorithm_id))
        {
            work = add(work, everyday_work(id))?;
        }
        for tx in &batch.asset_transactions {
            work = add(work, asset_work(tx)?)?;
        }
        let role = |id: &str, approval: Option<&str>| {
            if id == ROOT.algorithm_id() {
                add(ROOT_VERIFY_FEE, approval_work(approval))
            } else {
                Ok(everyday_work(id))
            }
        };
        for (id, auth) in batch
            .escrow_transactions
            .iter()
            .map(|t| (&t.algorithm_id, &t.unsigned.root_business))
            .chain(
                batch
                    .nft_transactions
                    .iter()
                    .map(|t| (&t.algorithm_id, &t.unsigned.root_business)),
            )
            .chain(
                batch
                    .offer_transactions
                    .iter()
                    .map(|t| (&t.algorithm_id, &t.unsigned.root_business)),
            )
        {
            work = add(
                work,
                role(
                    id,
                    auth.as_ref().and_then(|a| a.everyday_approval.as_deref()),
                )?,
            )?;
        }
        for tx in &batch.atomic_swap_transactions {
            for auth in [&tx.authorization_0, &tx.authorization_1] {
                work = add(
                    work,
                    role(&auth.algorithm_id, auth.everyday_approval.as_deref())?,
                )?;
            }
        }
        Ok(work)
    }

    fn other_lane_work(op: &Lane) -> io::Result<u64> {
        let deposit = |id: &str, sig: &[u8], owned: bool| {
            if id == ROOT.algorithm_id() {
                let extra = deposit::DepositWitness::decode(sig).map_or(ROOT_VERIFY_FEE, |w| {
                    w.everyday.map_or(0, |s| {
                        if s.len() == ROOT.signature_len() {
                            ROOT_VERIFY_FEE
                        } else {
                            1
                        }
                    })
                });
                add(ROOT_VERIFY_FEE, extra)
            } else if owned && sig.len() > EVERYDAY.signature_len() {
                add(everyday_work(id), ROOT_VERIFY_FEE)
            } else {
                Ok(everyday_work(id))
            }
        };
        let units = match op {
            Lane::OwnedDeposit { signed } => {
                deposit(&signed.algorithm_id, &signed.signature, true)?
            }
            Lane::Deposit { signed } => deposit(&signed.algorithm_id, &signed.signature, false)?,
            Lane::Redeem { signed, .. } => signed.exit_effects_qc.votes.len() as u64,
            Lane::AnchorCheckpoint { certificate, .. } => certificate.votes.len() as u64,
            Lane::Control { certificate, .. } | Lane::IssuerControl { certificate, .. } => {
                let checkpoint = match &certificate.action {
                    postfiat_types::FastLaneControlActionV1::ActivateCommittee {
                        final_checkpoint,
                        ..
                    } => final_checkpoint.votes.len() as u64,
                    _ => 0,
                };
                let issuer = if let Lane::IssuerControl { approval, .. } = op {
                    approval.verification_work()
                } else {
                    0
                };
                add(add(certificate.votes.len() as u64, checkpoint)?, issuer)?
            }
            Lane::FastPayRecoveryReveal { .. }
            | Lane::FastPayRecoveryDecision { .. }
            | Lane::FastPayCompactRecoveryReveal { .. }
            | Lane::FastPayCompactRecoveryDecision { .. } => {
                return Err(invalid("unclassified recovery transaction"))
            }
        };
        mul(2, add(units, u64::from(op.submission_fee().is_some()))?)
    }

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    struct Credits {
        slots: u64,
        work: u64,
        bytes: usize,
    }

    fn edit_credits(
        batch: &TransactionBatch,
        root: bool,
        eligible: Option<&dyn Fn(usize) -> bool>,
    ) -> io::Result<Credits> {
        if !root {
            return Ok(Credits::default());
        }
        let mut ticket = None;
        let mut paid = None;
        for (i, tx) in batch.asset_transactions.iter().enumerate() {
            match &tx.unsigned.operation {
                Asset::ReplaceEverydayKey(_) => (),
                Asset::SetFastPayGuard(edit) if edit.enabled => (),
                _ => continue,
            }
            let bytes = serde_json::to_vec(tx).map_err(invalid)?.len();
            require(bytes <= MAX_ROOT_RPC_BYTES, "account edit exceeds byte cap")?;
            let work = mul(2, asset_work(tx)?)?;
            let qualifies = eligible.is_none_or(|f| f(i));
            if tx.unsigned.fee == 0 {
                require(
                    qualifies && ticket.is_none(),
                    "invalid or duplicate protection ticket",
                )?;
                ticket = Some((work, bytes));
            } else if qualifies {
                let (w, b) = paid.get_or_insert((work, bytes));
                if eligible.is_none() {
                    *w = (*w).max(work);
                    *b = (*b).max(bytes);
                }
            }
        }
        let mut credits = Credits::default();
        for (work, bytes) in [ticket, paid].into_iter().flatten() {
            credits.slots += 1;
            credits.work = add(credits.work, work)?;
            credits.bytes = credits
                .bytes
                .checked_add(bytes)
                .ok_or_else(|| invalid("edit size overflow"))?;
        }
        Ok(credits)
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct RecoveryBudgetReservation {
        pub f_wire: u64,
        pub x_wire: u64,
        pub f_stateful: u64,
        pub x_stateful: u64,
        pub per_filing_reservations: Vec<(usize, u64)>,
        pub non_lane_work_a: u64,
        pub other_lane_work_d: u64,
        pub regular_capacity: u64,
        pub recovery_cap: u64,
        pub max_rejected_units: u64,
        ctx: RecoveryPricingContext,
        batch_bytes: usize,
    }

    impl RecoveryBudgetReservation {
        /// Reclassify against staged state and check its price before signatures.
        /// A cheaper branch does not release the original reservation.
        pub(crate) fn check_staged_charge(
            &self,
            lane_index: usize,
            actual: u64,
        ) -> io::Result<u64> {
            let reserved = self
                .per_filing_reservations
                .binary_search_by_key(&lane_index, |&(i, _)| i)
                .map_err(|_| invalid("missing filing reservation"))?;
            let units = self.per_filing_reservations[reserved].1;
            require(actual <= units, "staged work exceeds filing reservation")?;
            Ok(units)
        }
        fn total(&self, f: u64, x: u64) -> io::Result<u64> {
            add(
                add(mul(2, self.non_lane_work_a)?, self.other_lane_work_d)?,
                add(f, x)?,
            )
        }
        fn fits(&self, f: u64, x: u64, credit: Credits) -> io::Result<bool> {
            let regular_bytes = self
                .batch_bytes
                .checked_sub(credit.bytes)
                .ok_or_else(|| invalid("invalid edit bytes"))?;
            require(
                regular_bytes <= MAX_BATCH_PAYLOAD_BYTES - 2 * MAX_ROOT_RPC_BYTES,
                "regular batch byte limit",
            )?;
            let total = self.total(f, x)?;
            let unoccupied = 2u64
                .checked_sub(credit.slots)
                .ok_or_else(|| invalid("excess protected edits"))?;
            let reserved = mul(unoccupied, PROTECTED_EDIT_SLOT_UNITS)?;
            let available = self
                .ctx
                .limit
                .checked_sub(reserved)
                .ok_or_else(|| invalid("verification_limit_below_reserve"))?;
            let regular = total
                .checked_sub(credit.work)
                .ok_or_else(|| invalid("invalid edit work"))?;
            Ok(x <= self.regular_capacity
                && f <= self.recovery_cap
                && total <= available
                && regular <= self.regular_capacity)
        }
    }

    fn validate_certificate_shape(
        cert: &FastPayCertificateV1,
        ctx: RecoveryPricingContext,
    ) -> io::Result<()> {
        let lock = match cert {
            FastPayCertificateV1::Transfer(c) => {
                postfiat_types::fastpay_transfer_lock_id_v1(&c.order)
            }
            FastPayCertificateV1::Unwrap(c) => postfiat_types::fastpay_unwrap_lock_id_v1(&c.order),
        };
        require(
            lock == cert.recovery().lock_id
                && cert.recovery().owner_key_epoch.is_some() == ctx.root_profile
                && cert.inputs().len() <= ctx.rules.input_limit(ctx.root_profile),
            "invalid recovery certificate lock or profile",
        )?;
        cert.validate_commitment_shape_for(ctx.rules)
            .map_err(invalid)
    }

    struct Filing<'a> {
        index: usize,
        expanded: Cow<'a, FastLanePrimaryTransactionV1>,
        wire: u64,
    }
    pub(crate) struct RecoveryPreflight<'a> {
        budget: RecoveryBudgetReservation,
        filings: Vec<Filing<'a>>,
        credits: Credits,
    }

    /// Steps 1 and 2. Keep the original wire estimates even if only the
    /// emergency lower bound fits. This result cannot authorize execution.
    pub(crate) fn preflight_recovery_budget<'a>(
        ctx: RecoveryPricingContext,
        batch: &'a TransactionBatch,
        effects: &[FastPayVersionFenceV1],
        external: u64,
    ) -> io::Result<RecoveryPreflight<'a>> {
        require(ctx.pricing_v1_active, "pricing v1 inactive")?;
        require(
            batch.transaction_count() <= MAX_BATCH_TRANSACTIONS,
            "batch count limit",
        )?;
        crate::validate_fastpay_pre_state_effects(effects)?;
        let batch_bytes = serde_json::to_vec(batch).map_err(invalid)?.len();
        require(batch_bytes <= MAX_BATCH_PAYLOAD_BYTES, "batch byte limit")?;
        let credits = edit_credits(batch, ctx.root_profile, None)?;
        let mut budget = RecoveryBudgetReservation {
            f_wire: 0,
            x_wire: external,
            f_stateful: 0,
            x_stateful: external,
            per_filing_reservations: vec![],
            non_lane_work_a: non_lane_work(batch)?,
            other_lane_work_d: 0,
            regular_capacity: ctx.regular()?,
            recovery_cap: fastpay_recovery_block_cap(ctx.limit, ctx.active_scheme)
                .map_err(invalid)?,
            max_rejected_units: fastpay_max_rejected_recovery_units(
                ctx.limit,
                ctx.voters(),
                ctx.active_scheme,
            )
            .map_err(invalid)?,
            ctx,
            batch_bytes,
        };
        let mut filings = vec![];
        let mut decisions = BTreeSet::new();
        let mut reveals = BTreeSet::new();
        let mut f_floor = 0;
        let mut x_floor = external;
        for effect in effects {
            let cert = confirmed(effect)?;
            validate_certificate_shape(cert, ctx)?;
            require(
                effect.committee_epoch == cert.recovery().committee_epoch
                    && effect.registry_root == cert.domain().registry_id,
                "direct committee mismatch",
            )?;
            budget.x_wire = add(
                budget.x_wire,
                fastpay_direct_effect_units(cert, ctx.active_scheme).map_err(invalid)?,
            )?;
            x_floor = add(
                x_floor,
                fastpay_direct_effect_units(cert, SignatureScheme::MlDsa65).map_err(invalid)?,
            )?;
        }
        for (index, tx) in batch.fastlane_primary_transactions.iter().enumerate() {
            let Some(wire) =
                fastpay_stateless_filing_units(tx, ctx.root_profile, ctx.rules, ctx.active_scheme)
                    .map_err(invalid)?
            else {
                budget.other_lane_work_d =
                    add(budget.other_lane_work_d, other_lane_work(&tx.operation)?)?;
                continue;
            };
            require(
                !ctx.emergency() || filings.is_empty(),
                "emergency recovery filing count",
            )?;
            // Expansion already validates canonical compact bytes. Tags 6/7
            // still need their historical canonical encoding checked.
            let expanded = tx.expanded().map_err(invalid)?;
            if matches!(expanded, Cow::Borrowed(_)) {
                tx.tx_id().map_err(invalid)?;
            }
            let floor = match &expanded.operation {
                Lane::FastPayRecoveryReveal { certificate } => {
                    validate_certificate_shape(certificate, ctx)?;
                    require(
                        reveals.insert((
                            certificate.recovery().lock_id.clone(),
                            postfiat_execution::fastpay_certificate_order_digest(certificate),
                        )),
                        "duplicate recovery reveal",
                    )?;
                    fastpay_reveal_units(certificate, SignatureScheme::MlDsa65).map_err(invalid)?
                }
                Lane::FastPayRecoveryDecision { request } => {
                    let order = &request.signed_order;
                    let lock = match order {
                        FastPaySignedOrderV1::Transfer(o) => {
                            postfiat_types::fastpay_transfer_lock_id_v1(&o.order)
                        }
                        FastPaySignedOrderV1::Unwrap(o) => {
                            postfiat_types::fastpay_unwrap_lock_id_v1(&o.order)
                        }
                    };
                    require(
                        lock == order.recovery().lock_id
                            && order.inputs().len() <= ctx.rules.input_limit(ctx.root_profile),
                        "invalid decision lock or input count",
                    )?;
                    require(decisions.insert(lock), "duplicate recovery decision")?;
                    add(fastpay_decision_owner_units(request), 1)?
                }
                Lane::FastPayCompactRecoveryReveal { .. }
                | Lane::FastPayCompactRecoveryDecision { .. }
                | Lane::Deposit { .. }
                | Lane::OwnedDeposit { .. }
                | Lane::Redeem { .. }
                | Lane::AnchorCheckpoint { .. }
                | Lane::Control { .. }
                | Lane::IssuerControl { .. } => {
                    return Err(invalid("compact_filing_did_not_expand"))
                }
            };
            budget.f_wire = add(budget.f_wire, wire)?;
            f_floor = add(f_floor, floor)?;
            filings.push(Filing {
                index,
                expanded,
                wire,
            });
        }
        if !budget.fits(budget.f_wire, budget.x_wire, credits)? {
            require(
                ctx.emergency() && budget.fits(f_floor, x_floor, credits)?,
                "recovery wire budget exceeded",
            )?;
        }
        Ok(RecoveryPreflight {
            budget,
            filings,
            credits,
        })
    }

    /// Caller supplies the certified parent after beginning pruning and rollback
    /// of local speculative credits. Direct fences are projected for lookup only.
    pub(crate) fn check_recovery_budget(
        ctx: RecoveryPricingContext,
        ledger: &LedgerState,
        batch: &TransactionBatch,
        effects: &[FastPayVersionFenceV1],
        recovery_v2: bool,
    ) -> io::Result<RecoveryBudgetReservation> {
        check_recovery_budget_with_external(ctx, ledger, batch, effects, recovery_v2, 0)
    }

    pub(crate) fn check_recovery_budget_with_external(
        ctx: RecoveryPricingContext,
        ledger: &LedgerState,
        batch: &TransactionBatch,
        effects: &[FastPayVersionFenceV1],
        recovery_v2: bool,
        external: u64,
    ) -> io::Result<RecoveryBudgetReservation> {
        let RecoveryPreflight {
            mut budget,
            filings,
            credits,
        } = preflight_recovery_budget(ctx, batch, effects, external)?;
        require(
            ctx.root_profile == ledger.everyday_key_owners.is_some(),
            "parent profile mismatch",
        )?;
        for effect in effects {
            let cert = confirmed(effect)?;
            let charge = certificate_units(ledger, cert, ctx.height, Some(ctx.active_scheme))?;
            require(
                charge <= fastpay_direct_effect_units(cert, ctx.active_scheme).map_err(invalid)?,
                "direct work exceeds wire",
            )?;
            budget.x_stateful = add(budget.x_stateful, charge)?;
        }
        for filing in filings {
            let charge = match &filing.expanded.operation {
                Lane::FastPayRecoveryReveal { certificate } => {
                    certificate_units(ledger, certificate, ctx.height, Some(ctx.active_scheme))?
                }
                Lane::FastPayRecoveryDecision { request } => {
                    let branch = postfiat_execution::resolve_fastpay_decision_branch_with_effects(
                        ledger,
                        request,
                        ctx.height,
                        ctx.rules,
                        ctx.root_profile || recovery_v2,
                        effects,
                    )
                    .map_err(invalid)?;
                    if matches!(branch, FastPayDecisionBranch::Cancel { .. }) {
                        let (_, order) = resolve_fastpay_order_committee(
                            ledger,
                            request.signed_order.domain(),
                            request.signed_order.recovery(),
                            ctx.height,
                        )
                        .map_err(invalid)?;
                        committee_scheme(order, Some(ctx.active_scheme))?;
                    }
                    decision_charge(request, branch, ctx.voters(), Some(ctx.active_scheme))?
                }
                Lane::FastPayCompactRecoveryReveal { .. }
                | Lane::FastPayCompactRecoveryDecision { .. }
                | Lane::Deposit { .. }
                | Lane::OwnedDeposit { .. }
                | Lane::Redeem { .. }
                | Lane::AnchorCheckpoint { .. }
                | Lane::Control { .. }
                | Lane::IssuerControl { .. } => {
                    return Err(invalid("unexpanded recovery transaction"))
                }
            };
            require(charge <= filing.wire, "filing exceeds wire reservation")?;
            budget.f_stateful = add(budget.f_stateful, charge)?;
            budget.per_filing_reservations.push((filing.index, charge));
        }
        require(
            budget.fits(budget.f_stateful, budget.x_stateful, credits)?,
            "stateful recovery budget exceeded",
        )?;
        Ok(budget)
    }

    pub(crate) fn check_recovery_budget_at_height(
        genesis: &Genesis,
        governance: &crate::GovernanceState,
        ledger: &LedgerState,
        height: u64,
        pricing_v1_active: bool,
        batch: &TransactionBatch,
        effects: &[FastPayVersionFenceV1],
        recovery_v2: bool,
    ) -> io::Result<Option<RecoveryBudgetReservation>> {
        if !pricing_v1_active {
            check_batch(genesis, batch, effects)?;
            return Ok(None);
        }
        let ctx = RecoveryPricingContext::resolve(genesis, governance, height, true)?;
        check_recovery_budget(ctx, ledger, batch, effects, recovery_v2).map(Some)
    }

    #[derive(Debug, Default)]
    pub(crate) struct RecoveryRejectionTracker {
        pub rejected_count: usize,
        pub rejected_units: u64,
    }
    impl RecoveryRejectionTracker {
        /// Called immediately after each ordered recovery receipt, using its
        /// original Lane index even when direct receipts are interleaved.
        pub(crate) fn record(
            &mut self,
            budget: &RecoveryBudgetReservation,
            lane_index: usize,
            actual: u64,
            accepted: bool,
        ) -> io::Result<()> {
            let units = budget.check_staged_charge(lane_index, actual)?;
            if !accepted {
                self.rejected_count = self
                    .rejected_count
                    .checked_add(1)
                    .ok_or_else(|| invalid("rejection count overflow"))?;
                self.rejected_units = add(self.rejected_units, units)?;
                require(
                    self.rejected_count <= MAX_REJECTED_RECOVERY_FILINGS_PER_BLOCK
                        && self.rejected_units <= budget.max_rejected_units,
                    "rejected recovery budget exceeded",
                )?;
            }
            Ok(())
        }
    }

    pub(crate) fn check_recovery_budget_post_execution(
        budget: &RecoveryBudgetReservation,
        parent: &LedgerState,
        batch: &TransactionBatch,
        asset_succeeded: impl Fn(usize) -> bool,
    ) -> io::Result<()> {
        let eligible = |index: usize| {
            let tx = &batch.asset_transactions[index].unsigned;
            asset_succeeded(index)
                && parent
                    .account(&tx.source)
                    .is_some_and(|payer| tx.operation.can_use_prepaid_edit(payer))
        };
        let credits = edit_credits(batch, budget.ctx.root_profile, Some(&eligible))?;
        require(
            budget.fits(budget.f_stateful, budget.x_stateful, credits)?,
            "final stateful budget exceeded",
        )?;
        if !budget.ctx.emergency() {
            require(
                budget.fits(budget.f_wire, budget.x_wire, credits)?,
                "final wire budget exceeded",
            )?;
        }
        Ok(())
    }

    pub(crate) fn check_direct_capacity_v1(
        ctx: RecoveryPricingContext,
        ledger: &LedgerState,
        pending: &[FastPayVersionFenceV1],
        candidate: &FastPayCertificateV1,
    ) -> io::Result<()> {
        require(
            ctx.pricing_v1_active
                && pending.len() < postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK,
            "direct effect count limit",
        )?;
        require(
            ctx.root_profile == ledger.everyday_key_owners.is_some(),
            "parent profile mismatch",
        )?;
        crate::validate_fastpay_pre_state_effects(pending)?;
        validate_certificate_shape(candidate, ctx)?;
        let mut work = certificate_units(ledger, candidate, ctx.height, Some(ctx.active_scheme))?;
        for effect in pending {
            let cert = confirmed(effect)?;
            validate_certificate_shape(cert, ctx)?;
            work = add(
                work,
                certificate_units(ledger, cert, ctx.height, Some(ctx.active_scheme))?,
            )?;
        }
        if add(work, PROTECTED_EDIT_RESERVE_UNITS)? > ctx.limit {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "pending effects exceed regular verification capacity",
            ));
        }
        Ok(())
    }

    pub(crate) fn check_nontransparent_recovery_budget(
        ctx: RecoveryPricingContext,
        ledger: &LedgerState,
        effects: &[FastPayVersionFenceV1],
        payload_work: u64,
    ) -> io::Result<u64> {
        let empty = TransactionBatch::new("", vec![]);
        let budget = check_recovery_budget(ctx, ledger, &empty, effects, false)?;
        require(
            budget.x_stateful <= ctx.regular()?
                && add(budget.x_stateful, payload_work)? <= ctx.limit,
            "nontransparent verification budget exceeded",
        )?;
        Ok(budget.x_stateful)
    }
}

#[cfg(test)]
mod recovery_pricing_tests {
    use super::pricing_v1::*;
    use postfiat_crypto_provider::SignatureScheme::*;
    use postfiat_types::{root_accounts::*, FastLanePrimaryOperationV1 as Lane, *};

    fn fixture(root: bool) -> (RecoveryPricingContext, LedgerState) {
        let mut ledger = LedgerState::empty();
        if root {
            ledger.everyday_key_owners = Some(Default::default());
        }
        ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 1,
            max_validity_blocks: 10,
            max_recovery_blocks: 10,
            retired_schemes: Default::default(),
        });
        // These are non-cryptographic accounting fixtures. The default build
        // recognizes only ML-DSA-65 committee keys.
        let scheme = if root && cfg!(feature = "new-devnet-accounts") {
            MlDsa87
        } else {
            MlDsa65
        };
        // Use a legal registry even when simulating compact pricing in the
        // default build. The synthetic 25-vote wire load below stays fixed.
        let members = if scheme == MlDsa65 {
            FASTPAY_LAUNCH_COMMITTEE_CAP
        } else {
            FASTPAY_COMPACT_COMMITTEE_CAP
        };
        let cm = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
            "pf-test".into(),
            "ab".repeat(48),
            1,
            1,
            1,
            10,
            (0..members)
                .map(|i| {
                    (
                        format!("{i:03}"),
                        format!("{i:02x}").repeat(scheme.public_key_len()),
                    )
                })
                .collect(),
            scheme,
        )
        .unwrap();
        ledger.fastpay_recovery_committees.push(cm);
        (
            RecoveryPricingContext {
                pricing_v1_active: true,
                root_profile: root,
                height: 5,
                active_scheme: if root { MlDsa87 } else { MlDsa65 },
                rules: if root {
                    FastPayProfileRules::COMPACT
                } else {
                    FastPayProfileRules::LEGACY
                },
                limit: 4096,
            },
            ledger,
        )
    }

    fn order(
        ledger: &LedgerState,
        i: usize,
    ) -> (FastPayRecoveryDecisionRequestV1, FastPayCertificateV1) {
        let root = ledger.everyday_key_owners.is_some();
        let mut order = OwnedUnwrapOrderV3 {
            domain: ledger.fastpay_recovery_committees[0].certificate_domain(),
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                owner_key_epoch: root.then_some(1),
                committee_epoch: 1,
                valid_from_height: 1,
                expires_at_height: 3,
                recovery_closes_at_height: 5,
                lock_id: String::new(),
            },
            inputs: vec![OwnedObjectRef {
                id: format!("{i:096x}"),
                version: 1,
            }],
            to_address: format!("pf{}", "d".repeat(40)),
            amount: 1,
            asset: "PFT".into(),
            fee: 1,
            nonce: 1,
            memos: vec![],
        };
        order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
        let scheme = if root { MlDsa87 } else { MlDsa65 };
        let owner_pubkey_hex = "aa".repeat(scheme.public_key_len());
        let owner_signature_hex = "bb".repeat(scheme.signature_len());
        let req = FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 5,
            cancel_attestations: vec![],
            signed_order: FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                order: order.clone(),
                owner_pubkey_hex: owner_pubkey_hex.clone(),
                owner_signature_hex: owner_signature_hex.clone(),
            }),
        };
        let votes = (0..25)
            .map(|v| OwnedUnwrapVote {
                validator_id: format!("{v:03}"),
                signature_hex: "cc".repeat(scheme.signature_len()),
            })
            .collect();
        (
            req,
            FastPayCertificateV1::Unwrap(OwnedUnwrapCertificateV3 {
                order,
                owner_pubkey_hex,
                owner_signature_hex,
                votes,
            }),
        )
    }

    fn decisions(ledger: &mut LedgerState, n: usize, retain: bool) -> TransactionBatch {
        let mut batch = TransactionBatch::new("b".repeat(96), vec![]);
        for i in 0..n {
            let (request, certificate) = order(ledger, i);
            if retain {
                ledger
                    .fastpay_recovery_reveals
                    .push(FastPayRecoveryRevealV1 {
                        schema: FASTPAY_RECOVERY_REVEAL_SCHEMA_V1.into(),
                        lock_id: certificate.recovery().lock_id.clone(),
                        order_digest: postfiat_execution::fastpay_certificate_order_digest(
                            &certificate,
                        ),
                        certificate_digest: format!("{i:096x}"),
                        revealed_at_height: 4,
                        certificate,
                    });
            }
            let tx = FastLanePrimaryTransactionV1 {
                operation: Lane::FastPayRecoveryDecision { request },
            };
            batch
                .fastlane_primary_transactions
                .push(if ledger.everyday_key_owners.is_some() {
                    tx.compacted().unwrap()
                } else {
                    tx
                });
        }
        batch
    }

    fn direct(cert: FastPayCertificateV1) -> FastPayVersionFenceV1 {
        let mut next_versions = cert.inputs().to_vec();
        next_versions[0].version += 1;
        FastPayVersionFenceV1 {
            schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
            operation: cert.operation(),
            origin: FastPayFenceOriginV1::Consensusless,
            committee_epoch: 1,
            registry_root: cert.domain().registry_id.clone(),
            lock_id: cert.recovery().lock_id.clone(),
            inputs: cert.inputs().to_vec(),
            decision: FastPayRecoveryDecisionV1::Confirmed {
                order_digest: postfiat_execution::fastpay_certificate_order_digest(&cert),
                certificate_digest: "ab".repeat(48),
            },
            certificate: Some(cert),
            decided_at_height: 1,
            next_versions,
        }
    }

    #[test]
    fn fastpay_pricing_profile_edges() {
        for (scheme, w) in [
            (MlDsa65, 1),
            (MlDsa87, 1),
            (SlhDsaSha2_256s, 128),
            (SlhDsaShake256s, 128),
        ] {
            assert_eq!(validator_sig_units(scheme), w);
            assert_eq!(wire_validator_sig_units(59583, scheme), w);
            assert_eq!(wire_validator_sig_units(59584, scheme), 128);
            assert_eq!(wire_validator_sig_units(usize::MAX, scheme), 128);
        }
        for (n, w) in [
            (59583, 1),
            (59584, 128),
            (68837, 128),
            (68838, 129),
            (119167, 129),
            (119168, 256),
        ] {
            assert_eq!(direct_owner_work(n), w);
            assert_eq!(postfiat_mempool_dag::direct_owner_work(n), w);
        }
        for (root, rules, s, units, z) in [
            (true, FastPayProfileRules::LEGACY, MlDsa87, 9, 18),
            (true, FastPayProfileRules::COMPACT, MlDsa87, 27, 54),
            (false, FastPayProfileRules::LEGACY, MlDsa65, 130, 260),
            (true, FastPayProfileRules::COMPACT, ROOT, 3202, 3072),
        ] {
            let req = order(&fixture(root).1, 0).0;
            assert_eq!(
                fastpay_stateless_decision_units(&req, rules, root, s),
                Ok(units)
            );
            assert!(fastpay_stateless_decision_units(&req, rules, !root, s).is_err());
            assert_eq!(
                fastpay_max_rejected_recovery_units(4096, rules.voter_limit(root), s),
                Ok(z)
            );
        }
        assert!(fastpay_max_rejected_recovery_units(4096, usize::MAX, MlDsa65).is_err());
        assert!(fastpay_recovery_block_cap(1023, MlDsa65).is_err());
        assert_eq!(fastpay_recovery_block_cap(1024, ROOT), Ok(0));
    }

    #[test]
    fn fastpay_pricing_proposer_limits() {
        let (ctx, mut ledger) = fixture(true);
        let mut batch = decisions(&mut ledger, 57, true);
        let check =
            |batch: &TransactionBatch| check_recovery_budget(ctx, &ledger, batch, &[], true);
        assert!(check(&batch)
            .unwrap_err()
            .to_string()
            .contains("wire budget"));
        batch.fastlane_primary_transactions.pop();
        let budget = check(&batch).unwrap();
        assert_eq!(
            (
                budget.f_wire,
                budget.f_stateful,
                budget.recovery_cap,
                budget.max_rejected_units
            ),
            (1512, 1512, 1536, 54)
        );
        assert_eq!(
            budget.per_filing_reservations,
            (0..56).map(|i| (i, 27)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn fastpay_pricing_rejected_receipts() {
        let (ctx, mut ledger) = fixture(true);
        let batch = decisions(&mut ledger, 3, true);
        let mut budget = check_recovery_budget(ctx, &ledger, &batch, &[], true).unwrap();
        let mut tracker = RecoveryRejectionTracker::default();
        tracker.record(&budget, 0, 27, false).unwrap();
        tracker.record(&budget, 1, 2, false).unwrap();
        assert_eq!((tracker.rejected_count, tracker.rejected_units), (2, 54));
        assert!(tracker.record(&budget, 2, 1, false).is_err());
        let mut tracker = RecoveryRejectionTracker::default();
        assert!(tracker.record(&budget, 0, 28, true).is_err());
        budget.per_filing_reservations[0].1 = 55;
        assert!(tracker.record(&budget, 0, 1, false).is_err());
    }

    #[test]
    fn fastpay_pricing_nonroot_empty_effects() {
        let (ctx, mut ledger) = fixture(false);
        let mut batch = decisions(&mut ledger, 12, false);
        let mut g = Genesis::new("legacy");
        let gov = GovernanceState::new(4);
        assert!(
            check_recovery_budget_at_height(&g, &gov, &ledger, 5, false, &batch, &[], false)
                .unwrap()
                .is_none()
        );
        assert!(
            check_recovery_budget_at_height(&g, &gov, &ledger, 5, true, &batch, &[], false)
                .is_err()
        );
        batch.fastlane_primary_transactions.pop();
        let budget = check_recovery_budget(ctx, &ledger, &batch, &[], false).unwrap();
        assert_eq!((budget.f_wire, budget.f_stateful), (1430, 22));
        g.root_account_hash = Some(ChainHash::Sha3_384);
        assert!(RecoveryPricingContext::resolve(&g, &gov, 5, true).is_err());
        assert!(RecoveryPricingContext::resolve(&g, &gov, 5, false).is_ok());
    }

    #[test]
    fn fastpay_pricing_filing_and_effect_order() {
        let (ctx, mut ledger) = fixture(true);
        let mut batch = decisions(&mut ledger, 1, false);
        let mut tx = batch.fastlane_primary_transactions[0]
            .expanded()
            .unwrap()
            .into_owned();
        let check =
            |batch: &TransactionBatch| preflight_recovery_budget(ctx, batch, &[], 0).is_err();
        batch
            .fastlane_primary_transactions
            .push(batch.fastlane_primary_transactions[0].clone());
        assert!(check(&batch));
        batch.fastlane_primary_transactions = vec![tx.clone()];
        assert!(check(&batch));
        if let Lane::FastPayRecoveryDecision { request } = &mut tx.operation {
            if let FastPaySignedOrderV1::Unwrap(o) = &mut request.signed_order {
                o.order.recovery.lock_id = "ee".repeat(48);
            }
        }
        batch.fastlane_primary_transactions = vec![tx.compacted().unwrap()];
        assert!(check(&batch));
        batch.fastlane_primary_transactions[0].operation =
            Lane::FastPayCompactRecoveryDecision { compact: vec![0] };
        assert!(check(&batch));
        assert!(fastpay_stateless_filing_units(
            &batch.fastlane_primary_transactions[0],
            true,
            ctx.rules,
            EVERYDAY
        )
        .is_err());
        let cert = order(&ledger, 2).1;
        batch.fastlane_primary_transactions = vec![
            FastLanePrimaryTransactionV1 {
                operation: Lane::FastPayRecoveryReveal {
                    certificate: cert.clone()
                }
            }
            .compacted()
            .unwrap();
            2
        ];
        assert!(check(&batch));
        batch.fastlane_primary_transactions.clear();
        let mut effects = [direct(cert), direct(order(&ledger, 1).1)];
        effects.sort_by(|a, b| b.lock_id.cmp(&a.lock_id));
        assert!(preflight_recovery_budget(ctx, &batch, &effects, 0).is_err());
        effects.reverse();
        preflight_recovery_budget(ctx, &batch, &effects, 0).unwrap();
        effects[0].certificate = None;
        assert!(preflight_recovery_budget(ctx, &batch, &effects, 0).is_err());
    }

    #[test]
    fn fastpay_pricing_emergency_bounds() {
        let (mut ctx, mut ledger) = fixture(true);
        ctx.active_scheme = ROOT;
        let mut batch = decisions(&mut ledger, 2, true);
        let effects = [direct(order(&ledger, 3).1)];
        assert!(preflight_recovery_budget(
            RecoveryPricingContext {
                limit: 20000,
                ..ctx
            },
            &batch,
            &[],
            0
        )
        .is_err());
        batch.fastlane_primary_transactions.pop();
        let check =
            |y| check_recovery_budget_with_external(ctx, &ledger, &batch, &effects, true, y);
        let budget = check(3018).unwrap();
        assert_eq!(
            (
                budget.f_wire,
                budget.x_wire,
                budget.f_stateful,
                budget.x_stateful
            ),
            (3202, 3201 + 3018, 27, 26 + 3018)
        );
        check_recovery_budget_post_execution(&budget, &ledger, &batch, |_| false).unwrap();
        preflight_recovery_budget(ctx, &batch, &effects, 3020).unwrap();
        assert!(check(3020).unwrap_err().to_string().contains("stateful"));
        assert!(check(u64::MAX).is_err());
        let budget = check_recovery_budget(
            ctx,
            &ledger,
            &TransactionBatch::new("", vec![]),
            &effects,
            true,
        )
        .unwrap();
        assert_eq!((budget.x_wire, budget.x_stateful), (3201, 26));
        let projected = [direct(order(&ledger, 0).1)];
        let replay = check_recovery_budget(ctx, &ledger, &batch, &projected, true).unwrap();
        assert_eq!(replay.f_stateful, 2);
        assert!(ledger.fastpay_version_fences.is_empty());
    }

    fn ordinary(scheme: postfiat_crypto_provider::SignatureScheme) -> SignedTransfer {
        SignedTransfer {
            unsigned: UnsignedTransfer {
                everyday_intent: None,
                chain_id: "pf-test".into(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                address_namespace: "pf".into(),
                transaction_kind: "transfer".into(),
                signature_algorithm_id: scheme.algorithm_id().into(),
                from: "from".into(),
                to: "to".into(),
                amount: 1,
                fee: 1,
                sequence: 1,
                orchard_deposit_binding: None,
            },
            algorithm_id: scheme.algorithm_id().into(),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        }
    }
    fn edit(
        fee: u64,
        scheme: postfiat_crypto_provider::SignatureScheme,
        bytes: usize,
    ) -> SignedAssetTransaction {
        let op = EverydayKeyAppointment {
            rotation: None,
            everyday_scheme: Some(scheme.algorithm_id().into()),
            initial_limit: None,
            account: "alice".into(),
            epoch: 2,
            consent_signature_base64: String::new(),
            everyday_public_key_base64: String::new(),
        };
        SignedAssetTransaction {
            unsigned: UnsignedAssetTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: "pf-test".into(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                address_namespace: "pf".into(),
                transaction_kind: "replace_everyday_key".into(),
                signature_algorithm_id: ROOT.algorithm_id().into(),
                source: "alice".into(),
                fee,
                sequence: 1,
                operation: AssetTransactionOperation::ReplaceEverydayKey(op),
            },
            algorithm_id: ROOT.algorithm_id().into(),
            public_key_hex: String::new(),
            signature_hex: "a".repeat(bytes),
        }
    }

    #[test]
    fn fastpay_pricing_mixed_multiplier() {
        let (mut ctx, ledger) = fixture(true);
        ctx.height = 4;
        let mut batch = TransactionBatch::new("mixed", vec![ordinary(EVERYDAY)]);
        let effects = [direct(order(&ledger, 1).1)];
        let reveal = FastLanePrimaryTransactionV1 {
            operation: Lane::FastPayRecoveryReveal {
                certificate: order(&ledger, 2).1,
            },
        }
        .compacted()
        .unwrap();
        for (extra, d) in [(0, 2), (ROOT.signature_len(), 258)] {
            let deposit = OwnedDepositV1 {
                everyday_intent: None,
                domain: FastSwapChainDomainV1 {
                    chain_id: "test".into(),
                    genesis_hash: FastSwapOpaqueHashV1([0; 48]),
                    protocol_version: 1,
                },
                source_address: "alice".into(),
                source_pubkey: vec![0; EVERYDAY.public_key_len()],
                sequence: 1,
                asset: "PFT".into(),
                amount_atoms: 100,
                fee_pft: 1,
                destination_owner_pubkey: vec![1; EVERYDAY.public_key_len()],
                valid_through_height: 5,
                nonce: [2; 32],
            };
            let signed = SignedOwnedDepositV1 {
                deposit,
                algorithm_id: EVERYDAY.algorithm_id().into(),
                signature: vec![3; EVERYDAY.signature_len() + extra],
            };
            batch.fastlane_primary_transactions = vec![
                FastLanePrimaryTransactionV1 {
                    operation: Lane::OwnedDeposit { signed },
                },
                reveal.clone(),
            ];
            let b = check_recovery_budget(ctx, &ledger, &batch, &effects, true).unwrap();
            assert_eq!(
                (
                    b.non_lane_work_a,
                    b.other_lane_work_d,
                    b.f_stateful,
                    b.x_stateful
                ),
                (1, d, 26, 26)
            );
            assert_eq!(
                2 * b.non_lane_work_a + b.other_lane_work_d + b.f_stateful + b.x_stateful,
                if extra == 0 { 56 } else { 312 }
            );
            assert_eq!(b.per_filing_reservations, vec![(1, 26)]);
        }
    }

    #[test]
    fn fastpay_pricing_edit_reserve() {
        let (ctx, mut ledger) = fixture(true);
        let mut alice = Account::new("alice", 1, None);
        alice.root_authority = Some(RootAuthority {
            root_sequence: None,
            spending: Default::default(),
            epochs: vec![],
            free_edit: true,
            protection_fees: 0,
            root_public_key_hex: "12".repeat(64),
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            epoch: 1,
        });
        ledger.accounts.push(alice);
        let check = |batch: &TransactionBatch, y| {
            check_recovery_budget_with_external(ctx, &ledger, batch, &[], true, y)
        };
        let mut batch = TransactionBatch::new("edits", vec![]);
        check(&batch, 3072).unwrap();
        assert!(check(&batch, 3073).is_err());
        batch.asset_transactions = vec![edit(0, EVERYDAY, 1), edit(1, EVERYDAY, 1000)];
        let b = check(&batch, 3072).unwrap();
        check_recovery_budget_post_execution(&b, &ledger, &batch, |_| true).unwrap();
        for i in [0, 1] {
            assert!(check_recovery_budget_post_execution(&b, &ledger, &batch, |j| j != i).is_err());
        }
        batch.transactions.push(ordinary(EVERYDAY));
        assert!(check(&batch, 3072).is_err());
        batch.transactions.clear();
        batch.asset_transactions.push(edit(1, SUCCESSOR, 0));
        let b = check(&batch, 3072 - 258).unwrap();
        assert!(check_recovery_budget_post_execution(&b, &ledger, &batch, |_| true).is_err());
        check_recovery_budget_post_execution(&b, &ledger, &batch, |i| i != 1).unwrap();
        batch.asset_transactions.push(edit(0, EVERYDAY, 0));
        assert!(check(&batch, 0).is_err());
        batch.asset_transactions = vec![edit(1, EVERYDAY, MAX_ROOT_RPC_BYTES)];
        assert!(check(&batch, 0).is_err());
        // Stateful cancel is 2, wire is 27. Losing paid protection only breaks the wire pass.
        let mut batch = decisions(&mut ledger, 1, false);
        batch.asset_transactions.push(edit(1, EVERYDAY, 1));
        let b = check_recovery_budget_with_external(ctx, &ledger, &batch, &[], true, 2800).unwrap();
        assert_eq!((b.f_wire, b.f_stateful), (27, 2));
        assert!(
            check_recovery_budget_post_execution(&b, &ledger, &batch, |_| false)
                .unwrap_err()
                .to_string()
                .contains("wire")
        );
    }

    #[test]
    fn fastpay_pricing_effect_matrix() {
        for root in [true, false] {
            let (mut ctx, ledger) = fixture(root);
            let mut cert = order(&ledger, 1).1;
            if let FastPayCertificateV1::Unwrap(c) = &mut cert {
                c.votes[0].signature_hex = "ab".repeat(29792);
            }
            let effect = direct(cert.clone());
            let effects = std::slice::from_ref(&effect);
            assert_eq!(
                direct_effect_units_for_ledger(&ledger, &effect, 5).unwrap(),
                153
            );
            assert_eq!(reveal_units_for_ledger(&ledger, &cert, 5).unwrap(), 153);
            ctx.limit = 1024 + 153;
            check_direct_capacity_v1(ctx, &ledger, &[], &cert).unwrap();
            assert_eq!(
                check_nontransparent_recovery_budget(ctx, &ledger, effects, 1024).unwrap(),
                153
            );
            assert!(check_nontransparent_recovery_budget(ctx, &ledger, effects, 1025).is_err());
            assert!(check_nontransparent_recovery_budget(ctx, &ledger, effects, u64::MAX).is_err());
            ctx.limit -= 1;
            assert!(check_direct_capacity_v1(ctx, &ledger, &[], &cert).is_err());
            assert!(check_nontransparent_recovery_budget(ctx, &ledger, effects, 0).is_err());
        }
    }

    #[test]
    fn fastpay_pricing_retained_work() {
        let (ctx, mut ledger) = fixture(true);
        let batch = decisions(&mut ledger, 1, true);
        let req = order(&ledger, 0).0;
        assert_eq!(
            decision_units(&ledger, &req, 5, ctx.rules, true).unwrap(),
            27
        );
        for excess_voter in [true, false] {
            let mut bad = ledger.clone();
            if let FastPayCertificateV1::Unwrap(c) =
                &mut bad.fastpay_recovery_reveals[0].certificate
            {
                if excess_voter {
                    c.votes.push(OwnedUnwrapVote {
                        validator_id: "025".into(),
                        signature_hex: "00".into(),
                    });
                } else {
                    c.owner_signature_hex = "ab".repeat(29792);
                }
            }
            assert!(check_recovery_budget(ctx, &bad, &batch, &[], true).is_err());
        }
        ledger.fastpay_recovery_committees[0].quorum = 1;
        assert!(check_recovery_budget(ctx, &ledger, &batch, &[], true).is_err());
    }

    #[test]
    fn fastpay_pricing_emergency_mixed_work() {
        let (mut ctx, mut ledger) = fixture(true);
        ctx.active_scheme = ROOT;
        let mut batch = decisions(&mut ledger, 1, true);
        let effects = [direct(order(&ledger, 1).1)];
        batch.transactions = vec![ordinary(SUCCESSOR); 11];
        batch.transactions.extend(vec![ordinary(EVERYDAY); 101]);
        let budget = check_recovery_budget(ctx, &ledger, &batch, &effects, true).unwrap();
        assert_eq!(
            (
                budget.non_lane_work_a * 2,
                budget.f_stateful,
                budget.x_stateful
            ),
            (3018, 27, 26)
        );
        batch.transactions.push(ordinary(EVERYDAY));
        preflight_recovery_budget(ctx, &batch, &effects, 0).unwrap();
        assert!(check_recovery_budget(ctx, &ledger, &batch, &effects, true)
            .unwrap_err()
            .to_string()
            .contains("stateful"));
    }
}
