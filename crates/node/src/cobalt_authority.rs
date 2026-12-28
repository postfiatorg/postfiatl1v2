//! Validator authorization is independent of block finality. The release pin is
//! compiled into the client. No configuration or transaction can set it.
use super::*;
use postfiat_types::validator_profile::{Approval, ValidatorEpoch};

pub const CONTEXT: &[u8] = b"postfiat-l1-v2/validator-decision/v1";
#[cfg(test)]
use postfiat_types::validator_profile::selected;
use postfiat_types::validator_profile::{policy_release_at, RELEASE};

#[derive(PartialEq, Eq)]
enum Mode {
    Disabled,
    PolicyOnly,
    Joint,
}

pub fn release_height(g: &Genesis) -> Option<u64> {
    #[cfg(test)]
    if let Some(h) = TEST_RELEASE.get() {
        return Some(h);
    }
    RELEASE.and_then(|_| policy_release_at(&g.chain_id, &genesis_hash(g)))
}

pub fn active(g: &Genesis, height: u64) -> bool {
    release_height(g).is_some_and(|h| height >= h)
}

fn mode(g: &Genesis, height: u64) -> Mode {
    if !active(g, height) {
        return Mode::Disabled;
    }
    #[cfg(test)]
    if TEST_JOINT.get() {
        return Mode::Joint;
    }
    Mode::PolicyOnly
}

pub fn effective_epoch(
    g: &Genesis,
    state: &GovernanceState,
    height: u64,
) -> Result<ValidatorEpoch, String> {
    g.validator_profile
        .as_ref()
        .ok_or("missing validator profile")?
        .epoch_at(
            &state.validator_changes,
            match release_height(g) {
                Some(h)
                    if height >= h
                        && state.policy_cutover.is_none()
                        && mode(g, height) == Mode::PolicyOnly =>
                {
                    h - 1
                }
                _ => height,
            },
        )
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Approve,
    Ready,
}

/// The parent and next nonce come from the finalized prefix. Signers and
/// verifiers use the same statement, with separate old and new committee roles.
pub struct Statement<'a> {
    epoch: &'a ValidatorEpoch,
    digest: [u8; 48],
}

impl<'a> Statement<'a> {
    pub fn new(
        g: &Genesis,
        state: &GovernanceState,
        height: u64,
        parent: &str,
        unsigned: &GovernanceActionBatch,
        epoch: &'a ValidatorEpoch,
        purpose: Purpose,
    ) -> io::Result<Self> {
        let hash = g
            .root_account_hash
            .ok_or_else(|| invalid_data("missing chain hash"))?;
        let nonce = state
            .profile_governance_nonce
            .checked_add(1)
            .ok_or_else(|| invalid_data("governance nonce overflow"))?;
        if height == 0
            || parent.len() != 96
            || bytes_to_hex(&hex_to_bytes(parent).map_err(invalid_data)?) != parent
        {
            return Err(invalid_data("invalid governance parent or slot"));
        }
        let bytes = serde_json::to_vec(&(
            "postfiat.validator.decision.v1",
            purpose,
            &g.chain_id,
            genesis_hash(g),
            g.protocol_version,
            height,
            parent,
            nonce,
            state.authority_mode,
            epoch.number,
            bytes_to_hex(&epoch.digest(hash).map_err(invalid_data)?),
            epoch.scheme.algorithm_id(),
            unsigned,
        ))?;
        Ok(Self {
            epoch,
            digest: hash.digest(&[&bytes]),
        })
    }

    pub fn message(&self, position: u16) -> io::Result<Vec<u8>> {
        let member = self
            .epoch
            .members
            .get(usize::from(position))
            .ok_or_else(|| invalid_data("unknown governance voter"))?;
        let mut msg = self.digest.to_vec();
        msg.extend(position.to_be_bytes());
        msg.extend(member.validator_id.as_bytes());
        Ok(msg)
    }

    pub fn verify(&self, signatures: &[Approval], minimum: usize) -> io::Result<()> {
        let n = self.epoch.members.len();
        let q = bft_quorum_threshold(n).map_err(invalid_data)?.max(minimum);
        if signatures.len() < q
            || signatures.len() > n
            || signatures
                .windows(2)
                .any(|p| p[0].position >= p[1].position)
        {
            return Err(invalid_data("invalid validator decision quorum"));
        }
        let scheme = self.epoch.scheme;
        for proof in signatures {
            let msg = self.message(proof.position)?;
            let key = self.epoch.members[usize::from(proof.position)].key(scheme);
            if proof.signature.len() != 2 * scheme.signature_len() {
                return Err(invalid_data("invalid validator decision signature length"));
            }
            let signature = hex_to_bytes(&proof.signature).map_err(invalid_data)?;
            if bytes_to_hex(&signature) != proof.signature {
                return Err(invalid_data("noncanonical validator decision signature"));
            }
            postfiat_crypto_provider::signature::verify(
                scheme,
                &hex_to_bytes(key).map_err(invalid_data)?,
                CONTEXT,
                &msg,
                &signature,
            )
            .map_err(|_| invalid_data("invalid validator decision signature"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_JOINT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static TEST_RELEASE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Only this module can mint an execution permit. It borrows the exact payload
/// checked against the supplied parent, including the account consent.
pub(super) struct Verified<'a> {
    batch: &'a GovernanceActionBatch,
    height: u64,
    nonce: u64,
    parent: String,
    pub(super) registry: ValidatorRegistry,
}

impl Verified<'_> {
    pub(super) fn matches(
        &self,
        state: &GovernanceState,
        batch: &GovernanceActionBatch,
        height: u64,
        parent: &str,
    ) -> bool {
        self.parent == parent
            && self.height == height
            && self.nonce == state.profile_governance_nonce
            && std::ptr::eq(self.batch, batch)
    }
}

pub(super) fn verify_at<'a>(
    g: &Genesis,
    state: &GovernanceState,
    registry: &ValidatorRegistry,
    batch: &'a GovernanceActionBatch,
    height: u64,
    parent: &str,
) -> io::Result<Option<Verified<'a>>> {
    if mode(g, height) == Mode::Disabled {
        consensus_artifacts::verify_live_signed_governance_batch(
            g, state, registry, batch, height,
        )?;
        return Ok(None);
    }
    if mode(g, height) != Mode::Joint {
        let (ids, registry) = consensus_artifacts::vote_registry_at(g, state, registry, height)?;
        if ids != active_validator_ids(state)? {
            return Err(invalid_data("effective policy roster mismatch"));
        }
        crate::fee_schedule_v1::governance_gate(batch).map_err(invalid_data)?;
        crate::policy::verify(g, state, batch, height, parent, &registry)?;
        verify_governance_action_batch_id(g, batch)?;
        return Ok(Some(Verified {
            batch,
            height,
            nonce: state.profile_governance_nonce,
            parent: parent.to_owned(),
            registry,
        }));
    }
    let witness = batch
        .validator_decision_v1
        .as_ref()
        .ok_or_else(|| invalid_data("missing validator decision"))?;
    if batch.profile_approval.is_some()
        || !batch.governance_agent_dry_runs.is_empty()
        || batch.amendments.iter().any(|a| {
            a.kind == GOVERNANCE_KIND_AUTHORITY_MODE || a.kind == GOVERNANCE_KIND_VALIDATOR_SET
        })
    {
        return Err(invalid_data("invalid policy decision scope"));
    }
    crate::fee_schedule_v1::governance_gate(batch).map_err(invalid_data)?;
    verify_governance_action_batch_id(g, batch)?;
    let epoch = effective_epoch(g, state, height).map_err(invalid_data)?;
    let (ids, registry) = consensus_artifacts::vote_registry_at(g, state, registry, height)?;
    if ids != active_validator_ids(state)? {
        return Err(invalid_data(
            "governance roster differs from effective epoch",
        ));
    }
    let actions = batch
        .amendments
        .iter()
        .chain(
            batch
                .fastpay_recovery_bootstraps
                .iter()
                .map(|b| &b.amendment),
        )
        .chain(batch.fastswap_bootstraps.iter().map(|b| &b.amendment))
        .chain(
            batch
                .vault_bridge_route_profile_activations
                .iter()
                .map(|b| &b.amendment),
        );
    let mut minimum = 0;
    for action in actions {
        minimum = minimum.max(action.quorum);
        if witness.approvals.iter().any(|proof| {
            ids.get(usize::from(proof.position))
                .is_none_or(|id| !action.support.contains(id))
        }) {
            return Err(invalid_data("validator signature outside declared support"));
        }
    }
    let mut unsigned = batch.clone();
    unsigned.validator_decision_v1 = None;
    Statement::new(
        g,
        state,
        height,
        parent,
        &unsigned,
        &epoch,
        Purpose::Approve,
    )?
    .verify(&witness.approvals, minimum)?;
    if batch.root_approval.is_some() {
        crate::execution_actions::verify_account_governance(g, state, batch, height)
            .map_err(invalid_data)?;
    }
    if is_trust_batch(batch) {
        verify_trust(
            g, state, &registry, &epoch, batch, witness, height, parent, &unsigned,
        )?;
    } else {
        if !witness.readiness.is_empty() || witness.handover.is_some() {
            return Err(invalid_data("unexpected Cobalt evidence on policy batch"));
        }
        consensus_artifacts::verify_policy(g, state, &registry, batch, height, true)?;
    }
    Ok(Some(Verified {
        batch,
        height,
        nonce: state.profile_governance_nonce,
        parent: parent.to_owned(),
        registry,
    }))
}

use crate::{cobalt_authority_certificate as certificate, cobalt_handoff as handoff};
use postfiat_types::{
    validator_profile::{Change, ValidatorChange},
    CobaltValidatorUpdateDecisionCertificateV1 as Certificate, ValidatorDecisionV1,
};

pub(super) fn is_trust_batch(b: &GovernanceActionBatch) -> bool {
    b.validator_decision_v1.is_some()
        && (b.validator_change.is_some()
            || !b.validator_registry_updates.is_empty()
            || !b.cobalt_authority_transitions.is_empty())
}

pub(super) fn isolated_certificate(b: &GovernanceActionBatch) -> Option<&Certificate> {
    let witness = b.validator_decision_v1.as_ref()?;
    if b.root_approval.is_some() || b.profile_approval.is_some() {
        return None;
    }
    match (
        b.cobalt_authority_transitions.as_slice(),
        b.validator_registry_updates.as_slice(),
        &b.validator_change,
        handoff::governance_batch_action_count(b),
    ) {
        ([_], [], None, 1) => witness.handover.as_ref(),
        ([], [update], Some(_), 2) if witness.handover.is_none() => {
            update.cobalt_decision_certificate.as_ref()
        }
        _ => None,
    }
}

pub fn trust_batch_id(g: &Genesis, b: &GovernanceActionBatch) -> io::Result<String> {
    isolated_certificate(b).ok_or_else(|| invalid_data("expected one certified Cobalt action"))?;
    consensus_artifacts::chain_bound_action_batch_id(
        g,
        "postfiat.cobalt.profile.v1",
        "governance",
        &(
            &b.validator_change,
            &b.validator_registry_updates,
            &b.cobalt_authority_transitions,
            b.validator_decision_v1
                .as_ref()
                .and_then(|v| v.handover.as_ref()),
        ),
    )
}

/// Both the transcript and the outgoing committee bind all key proofs and
/// the same certified parent. The old registry update alone omits link keys.
pub fn profile_payload(
    parent: &str,
    change: &ValidatorChange,
    update: &ValidatorRegistryUpdateRecord,
) -> io::Result<String> {
    Ok(hash_hex(
        "postfiat.cobalt.profile-update.v1",
        &serde_json::to_vec(&(
            parent,
            change,
            certificate::cobalt_validator_update_payload_hash(update)?,
        ))?,
    ))
}

pub fn handover_payload(
    parent: &str,
    state: &GovernanceState,
    height: u64,
    root: &str,
    graph: &str,
) -> io::Result<String> {
    Ok(hash_hex(
        "postfiat.cobalt.profile-handover.v1",
        &serde_json::to_vec(&(
            parent,
            height,
            root,
            graph,
            state.profile_governance_nonce,
            state.authority_mode,
            state
                .cobalt_authority_transitions
                .last()
                .map(|t| &t.transition_id),
            state
                .validator_registry_updates
                .last()
                .map(|u| &u.update_id),
        ))?,
    ))
}

#[allow(clippy::too_many_arguments)]
fn verify_trust(
    g: &Genesis,
    state: &GovernanceState,
    registry: &ValidatorRegistry,
    epoch: &ValidatorEpoch,
    b: &GovernanceActionBatch,
    witness: &ValidatorDecisionV1,
    h: u64,
    parent: &str,
    unsigned: &GovernanceActionBatch,
) -> io::Result<()> {
    if state
        .validator_changes
        .iter()
        .any(|v| v.first_effective > h)
    {
        return Err(invalid_data("pending profile change"));
    }
    let cert = isolated_certificate(b).ok_or_else(|| invalid_data("missing Cobalt decision"))?;
    if let [t] = b.cobalt_authority_transitions.as_slice() {
        if !witness.readiness.is_empty()
            || t.to_authority_mode != postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
            || !state.cobalt_authority_transitions.is_empty()
            || t.amendment_sequence != 1
            || g.protocol_version.checked_add(1) != Some(t.cobalt_protocol_version)
        {
            return Err(invalid_data("expected initial Cobalt handover"));
        }
        handoff::verify_cobalt_authority_transition(g, state, registry, t, h)?;
        let domain = cobalt_domain(g);
        let graph = handoff::foundation_graph(&domain, &t.old_registry_root, &t.validators, h)?;
        let digest = handover_payload(parent, state, h, &t.old_registry_root, &t.trust_graph_root)?;
        let decision = certificate::verify_cobalt_validator_update_decision_certificate(
            cert,
            &domain,
            registry,
            &t.validators,
            &t.old_registry_root,
            &graph.trust_graph_root,
            &digest,
            certificate::next_cobalt_decision_round(h, None)?,
            h,
            None,
        )?;
        if t.cobalt_lock_hash != decision.decision_id {
            return Err(invalid_data("handover lock differs from decided lock"));
        }
        return Ok(());
    }
    let (Some(change), [update]) = (&b.validator_change, b.validator_registry_updates.as_slice())
    else {
        return Err(invalid_data("missing paired Cobalt profile update"));
    };
    if state.authority_mode != postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
        || !change.governance.is_empty()
        || h.checked_add(1) != Some(change.first_effective)
        || state
            .validator_registry_updates
            .iter()
            .any(|prior| prior.update_id == update.update_id)
        || (postfiat_types::solana_exit::registered(state).is_some()
            && postfiat_types::solana_exit::retirement_height(state).is_none())
    {
        return Err(invalid_data("Cobalt profile update unavailable"));
    }
    let (op, id) = match &change.change {
        Change::Admit { binding, .. } => ("admit", &binding.validator_id),
        Change::Rotate { validator_id, .. } => ("rotate_key", validator_id),
        Change::Remove { validator_id } => ("remove", validator_id),
        Change::Retire { .. } => return Err(invalid_data("unsupported Cobalt profile change")),
    };
    let next = change
        .check_proofs(
            g,
            &genesis_hash(g),
            &state.validator_changes,
            h,
            state.profile_governance_nonce,
        )
        .map_err(invalid_data)?;
    let ids = next
        .members
        .iter()
        .map(|m| m.validator_id.clone())
        .collect::<Vec<_>>();
    let projected = ValidatorRegistry {
        validators: next
            .members
            .iter()
            .map(|m| ValidatorRegistryRecord {
                node_id: m.validator_id.clone(),
                algorithm_id: next.scheme.algorithm_id().into(),
                public_key_hex: m.key(next.scheme).clone(),
            })
            .collect(),
    };
    if update.operation != op
        || update.subject_node_id != *id
        || update.new_validators != ids
        || update.new_registry_root != validator_registry_root(&projected, &ids)?
    {
        return Err(invalid_data("Cobalt and profile successors differ"));
    }
    // Treat replacement keys as different identities across the transition.
    let n = epoch.members.len();
    let m = ids.len();
    let old_q = bft_quorum_threshold(n).map_err(invalid_data)?;
    let new_q = bft_quorum_threshold(m).map_err(invalid_data)?;
    let union = n.max(m) + usize::from(op == "rotate_key");
    if old_q + new_q <= union + (n - old_q).max(m - new_q) {
        return Err(invalid_data("insufficient cross-committee overlap"));
    }
    Statement::new(g, state, h, parent, unsigned, &next, Purpose::Ready)?
        .verify(&witness.readiness, new_q)?;
    handoff::verify_bound_update(
        g,
        state,
        registry,
        update,
        h,
        Some(&profile_payload(parent, change, update)?),
    )
}

/// All fallible checks precede journal writes. The registry record is evidence.
/// Only the profile journal changes membership at the next block.
pub(super) fn record(
    state: &mut GovernanceState,
    b: &GovernanceActionBatch,
    h: u64,
) -> Result<(), String> {
    // Route epochs and pending packet hashes provide replay protection. Preserve the nonce
    // of an outstanding offline decision, including the disable action.
    if crate::policy::automatic(b) {
        return Ok(());
    }
    if crate::policy::disables(b) {
        let marker = state
            .policy_cutover
            .as_mut()
            .ok_or("missing policy marker")?;
        if b.validator_decision_v2.as_ref().unwrap().route_action
            == Some(postfiat_types::RouteAction::DisablePayouts)
        {
            marker.payouts_disabled = true;
        } else {
            marker.renewal_disabled = true;
        }
    }
    let nonce = state
        .profile_governance_nonce
        .checked_add(1)
        .ok_or("governance nonce overflow")?;
    if let Some(id) = b
        .validator_decision_v2
        .as_ref()
        .and_then(|v| v.reference.as_ref())
    {
        state
            .policy_cutover
            .as_mut()
            .and_then(|c| c.pending.remove(id))
            .ok_or("unknown quarantine reference")?;
    }
    let previous = state
        .decision_history_v1
        .as_ref()
        .map(|history| &history.root);
    let root = hash_hex(
        "postfiat.validator.decisions.v1",
        &serde_json::to_vec(&(previous, h, nonce, b)).map_err(|e| e.to_string())?,
    );
    if let [t] = b.cobalt_authority_transitions.as_slice() {
        handoff::apply_cobalt_authority_transition(state, t, h)?;
    }
    if let (Some(change), [update]) = (&b.validator_change, b.validator_registry_updates.as_slice())
    {
        state.validator_changes.push(change.clone());
        state.validator_registry_updates.push(update.clone());
    }
    let history = state.decision_history_v1.get_or_insert_with(|| {
        postfiat_types::ValidatorDecisionHistoryV1 {
            root: String::new(),
            handover: None,
        }
    });
    history.root = root;
    if let Some(cert) = b
        .validator_decision_v1
        .as_ref()
        .and_then(|v| v.handover.as_ref())
    {
        history.handover = Some(cert.clone());
    }
    state.profile_governance_nonce = nonce;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use postfiat_types::solana_exit::{TESTNET_CHAIN, TESTNET_GENESIS};

    #[test]
    fn release_is_exact_and_disabled_by_default() {
        assert!(!selected(TESTNET_CHAIN, TESTNET_GENESIS, u64::MAX, None));
        assert!(!selected(TESTNET_CHAIN, TESTNET_GENESIS, 9, Some(10)));
        assert!(selected(TESTNET_CHAIN, TESTNET_GENESIS, 10, Some(10)));
        assert!(!selected("other", TESTNET_GENESIS, 11, Some(10)));
        assert!(!selected(TESTNET_CHAIN, "other", 11, Some(10)));
    }

    #[cfg(feature = "new-devnet-accounts")]
    mod fixture {
        include!("../../types/test_support/validator_registrations.rs");
    }

    #[cfg(feature = "new-devnet-accounts")]
    fn network() -> (Genesis, Vec<fixture::ValidatorKeys>) {
        use postfiat_types::root_accounts::ChainHash;
        let mut g = Genesis::for_new_chain(TESTNET_CHAIN, 6);
        g.root_account_hash = Some(ChainHash::Sha3_384);
        g.ledger_engine_activation_height = Some(1);
        g.ledger_engine_row_version = Some(1);
        g.ordered_history_v2_activation_height = Some(1);
        g.replicated_state_v2_activation_height = Some(0);
        g.governance_bft_quorum_v1_activation_height = Some(1);
        g.block_clock_activation_height = Some(1);
        let (_, keys) = fixture::register(&mut g).unwrap();
        (g, keys)
    }

    /// FastPay installs through the real execution step, as a governance block
    /// would: the committee row, the policy row and the amendment record.
    #[cfg(feature = "new-devnet-accounts")]
    struct FastPayChain {
        g: Genesis,
        ids: Vec<String>,
        s: GovernanceState,
        l: LedgerState,
    }

    #[cfg(feature = "new-devnet-accounts")]
    impl FastPayChain {
        const SWITCH: u64 = 5_000;

        fn new() -> Self {
            let (g, _) = network();
            let mut ids = active_validator_ids(&g.initial_governance()).unwrap();
            ids.sort();
            let mut l = LedgerState::empty();
            l.everyday_key_owners = Some(Default::default());
            let s = g.initial_governance();
            Self { g, ids, s, l }
        }

        fn committee(
            &self,
            epoch: u64,
            from: u64,
            through: u64,
        ) -> postfiat_types::FastPayRecoveryCommitteeV1 {
            postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
                self.g.chain_id.clone(),
                genesis_hash(&self.g),
                self.g.protocol_version,
                epoch,
                from,
                through,
                self.g
                    .validator_profile
                    .as_ref()
                    .unwrap()
                    .validators
                    .iter()
                    .map(|m| (m.binding.validator_id.clone(), m.binding.vote_key.clone()))
                    .collect(),
                postfiat_types::validator_profile::ACTIVE,
            )
            .unwrap()
        }

        fn install(
            &mut self,
            policy: postfiat_types::FastPayRecoveryPolicyV1,
            committee: postfiat_types::FastPayRecoveryCommitteeV1,
            at: u64,
            rules: bool,
        ) -> Result<String, String> {
            let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 { policy, committee };
            let kind = format!(
                "{}{}",
                postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
                payload.payload_id()?
            );
            let amendment = postfiat_consensus_cobalt::ratify_governance_amendment(
                &cobalt_domain(&self.g),
                &EssentialSubsetConfig::all_of(self.ids.clone()),
                &kind,
                postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1,
                self.ids.clone(),
            )?;
            let bootstrap = postfiat_types::FastPayRecoveryGovernanceBootstrapV1 {
                amendment: amendment.clone(),
                payload,
            };
            postfiat_execution::execute_fastpay_recovery_governance_at_cutover(
                &mut self.l,
                &bootstrap,
                at,
                rules,
                self.g.fastpay_profile_rules_at(at),
                self.s.policy_cutover.as_ref().map(|c| c.height),
            )?;
            crate::execution_actions::apply_governance_amendment_with_lifecycle_records(
                &mut self.s,
                amendment,
                "fixture",
                at,
            );
            Ok(kind)
        }

        fn bootstrap(&mut self, through: u64) -> String {
            let policy = postfiat_types::FastPayRecoveryPolicyV1 {
                schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
                activation_height: 2_000,
                max_validity_blocks: 10,
                max_recovery_blocks: 10,
                retired_schemes: Default::default(),
            };
            let first = self.committee(1, 2_000, through);
            self.install(policy, first, 1_000, true).unwrap()
        }

        fn rotate(&mut self, from: u64, at: u64, rules: bool) -> Result<String, String> {
            let last = self.l.fastpay_recovery_committees.last().unwrap();
            let next = self.committee(last.committee_epoch + 1, from, from + 1_999);
            let policy = self.l.fastpay_recovery_policy.clone().unwrap();
            self.install(policy, next, at, rules)
        }

        /// What execute_authorized_governance writes for an accepted
        /// account decision with retire_everyday_at.
        fn retire_everyday_at(&mut self, stop: u64) {
            self.s.everyday_retirement_height = Some(stop);
            self.l.everyday_retirement_height = Some(stop);
            self.l
                .fastpay_recovery_policy
                .as_mut()
                .unwrap()
                .retired_schemes
                .insert(
                    postfiat_types::root_accounts::EVERYDAY
                        .algorithm_id()
                        .into(),
                    stop,
                );
        }

        fn project(&mut self) {
            assert!(crate::policy_cutover::project(
                &self.g,
                &mut self.s,
                &mut self.l,
                Self::SWITCH,
                &"11".repeat(48),
            ));
        }

        fn admits(&self, height: u64) -> bool {
            self.l
                .fastpay_recovery_committees
                .iter()
                .any(|c| c.valid_from_height <= height && height <= c.new_orders_through_height)
        }
    }

    /// A rotation installed before H under a retirement that falls at or after
    /// H keeps its committee in the ledger. Its amendment must stay effective
    /// too, or the pending list offers an active committee for dismissal.
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn switch_keeps_the_record_of_a_retained_fastpay_rotation() {
        let h = FastPayChain::SWITCH;
        TEST_RELEASE.set(Some(h));
        let mut lost = Vec::new();
        for stop in [h - 1, h, h + 1, h + 10] {
            let mut chain = FastPayChain::new();
            let first = chain.bootstrap(3_999);
            chain.retire_everyday_at(stop);
            let rotation = chain.rotate(4_000, 1_500, true).unwrap();
            chain.project();
            let epochs = chain
                .l
                .fastpay_recovery_committees
                .iter()
                .map(|c| c.committee_epoch)
                .collect::<Vec<_>>();
            assert_eq!(epochs, [1, 2], "both committees start before H");
            assert!(chain.admits(h), "epoch 2 signs every new order after H");
            let kinds = chain
                .s
                .amendments
                .iter()
                .map(|a| a.kind.clone())
                .collect::<Vec<_>>();
            assert!(kinds.contains(&first));
            if !kinds.contains(&rotation) {
                lost.push(format!(
                    "retirement at H{:+}: rotation record pending {:?}",
                    stop as i64 - h as i64,
                    chain.s.policy_cutover.as_ref().unwrap().pending
                ));
            }
        }
        TEST_RELEASE.set(None);
        assert!(
            lost.is_empty(),
            "the committee that admits orders at H lost its record: {lost:#?}"
        );
    }

    /// A real rotation whose successor would start at H-1, H or H+1, with the
    /// committee rules v1 on and off. After the switch, either a committee
    /// admits orders at H, or a quorum can install the next one in block H.
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn switch_leaves_fastpay_a_committee_or_a_way_to_install_one() {
        let h = FastPayChain::SWITCH;
        TEST_RELEASE.set(Some(h));
        let mut seen = Vec::new();
        let mut stuck = Vec::new();
        for rules in [true, false] {
            for start in [h - 1, h, h + 1] {
                let mut chain = FastPayChain::new();
                chain.bootstrap(start - 1);
                chain.rotate(start, 1_500, rules).unwrap();
                chain.project();
                let kept = chain.l.fastpay_recovery_committees.len();
                let admits = [h, h + 1].map(|at| chain.admits(at));
                let last = chain.l.fastpay_recovery_committees.last().unwrap().clone();
                let cutover = chain.s.policy_cutover.as_ref().map(|c| c.height);
                let from = postfiat_execution::fastpay_next_committee_start_height_at_cutover(
                    &last, h, rules, cutover,
                )
                .unwrap();
                let fresh = chain.rotate(from, h, rules);
                // Also report whether enabling the separate rules would help.
                let after_rules = (fresh.is_err() && !rules).then(|| {
                    let from = postfiat_execution::fastpay_next_committee_start_height_v1(
                        &last,
                        h + 1,
                        true,
                    )
                    .unwrap();
                    chain.rotate(from, h + 1, true).is_ok()
                });
                let shift = |at: u64| at as i64 - h as i64;
                let fresh_at_h = fresh.as_ref().map(|_| format!("from H{:+}", shift(from)));
                let line = format!(
                    "rules_v1={rules} successor_start=H{:+} kept={kept} \
                     admits[H,H+1]={admits:?} fresh_at_H={fresh_at_h:?} \
                     at_H+1_once_rules_v1_on={after_rules:?}",
                    shift(start),
                );
                if !admits[0] && fresh.is_err() {
                    stuck.push(line.clone());
                }
                seen.push(line);
            }
        }
        TEST_RELEASE.set(None);
        assert!(stuck.is_empty(), "stuck: {stuck:#?}\nall: {seen:#?}");
    }
}
