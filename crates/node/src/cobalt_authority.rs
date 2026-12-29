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
    type SwitchFixture = (
        Genesis,
        Vec<postfiat_crypto_provider::signature::SignatureKeyPair>,
    );

    #[cfg(feature = "new-devnet-accounts")]
    pub(crate) fn switch_network() -> &'static SwitchFixture {
        static FIXTURE: std::sync::OnceLock<SwitchFixture> = std::sync::OnceLock::new();
        FIXTURE.get_or_init(|| {
            let (g, keys) = network();
            (g, keys.into_iter().map(|(vote, _, _)| vote).collect())
        })
    }

    #[cfg(feature = "new-devnet-accounts")]
    mod switch_regression;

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
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn validator_decision_is_exact_and_role_bound() {
        let (g, keys) = network();
        let epoch = g
            .validator_profile
            .as_ref()
            .unwrap()
            .epoch_at(&[], 10)
            .unwrap();
        let state = GovernanceState::new(6);
        let batch = GovernanceActionBatch::new("test", vec![]);
        let parent = "ab".repeat(48);
        let issue =
            |g: &Genesis, s: &GovernanceState, h, p: &str, b: &GovernanceActionBatch, role| {
                Statement::new(g, s, h, p, b, &epoch, role).unwrap()
            };
        let statement = issue(&g, &state, 10, &parent, &batch, Purpose::Approve);
        let mut proofs = keys
            .iter()
            .enumerate()
            .map(|(i, (key, _, _))| {
                let position = i as u16;
                Approval {
                    position,
                    signature: bytes_to_hex(
                        &postfiat_crypto_provider::signature::sign(
                            key.scheme,
                            &key.private_key,
                            CONTEXT,
                            &statement.message(position).unwrap(),
                        )
                        .unwrap(),
                    ),
                }
            })
            .collect::<Vec<_>>();
        for n in 0..=6 {
            assert_eq!(statement.verify(&proofs[..n], 0).is_ok(), n >= 5);
            assert_eq!(statement.verify(&proofs[..n], 6).is_ok(), n == 6);
        }
        let mut other = g.clone();
        other.chain_id.push('x');
        let mut stale = state.clone();
        stale.profile_governance_nonce = 1;
        let different = GovernanceActionBatch::new("other", vec![]);
        for changed in [
            issue(&g, &state, 10, &parent, &batch, Purpose::Ready),
            issue(&other, &state, 10, &parent, &batch, Purpose::Approve),
            issue(&g, &stale, 10, &parent, &batch, Purpose::Approve),
            issue(&g, &state, 11, &parent, &batch, Purpose::Approve),
            issue(&g, &state, 10, &"cd".repeat(48), &batch, Purpose::Approve),
            issue(&g, &state, 10, &parent, &different, Purpose::Approve),
        ] {
            assert!(changed.verify(&proofs, 0).is_err());
        }
        proofs[1] = proofs[0].clone();
        assert!(statement.verify(&proofs, 0).is_err());
    }
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn policy_thresholds_and_execution() {
        use postfiat_consensus_cobalt::{
            ratify_governance_amendment_with_lifecycle, EssentialSubsetConfig,
            GovernanceAmendmentLifecycle,
        };
        use postfiat_types::solana_exit as sx;
        let (g, _) = network();
        let mut state = g.initial_governance();
        let ids = active_validator_ids(&state).unwrap();
        let keys = crate::policy::test_keys(&ids);
        let r = ValidatorRegistry { validators: vec![] };
        let parent = "ab".repeat(48);
        let amendment = |kind: &str, value, h, q| {
            ratify_governance_amendment_with_lifecycle(
                &cobalt_domain(&g),
                &EssentialSubsetConfig {
                    validators: ids.clone(),
                    quorum: q,
                },
                kind,
                value,
                ids.clone(),
                GovernanceAmendmentLifecycle {
                    activation_height: h,
                    veto_until_height: 0,
                    paused: false,
                },
            )
            .unwrap()
        };
        let check = |s: &GovernanceState, b: &mut GovernanceActionBatch, h, q| {
            b.validator_decision_v2 = Some(postfiat_types::ValidatorDecisionV2 {
                route_action: None,
                bridge_control: None,
                ancestor: parent.clone(),
                nonce: 1,
                reference: None,
                first: 2999,
                last: 3010,
                approvals: vec![],
            });
            let st = crate::policy::statement(&g, s, b, h, &parent).unwrap();
            let proofs = test_votes(&st, &ids, &keys, 0..q);
            *b = crate::policy::assemble(&g, s, b.clone(), h, &parent, proofs).unwrap();
            let mut short = b.clone();
            short
                .validator_decision_v2
                .as_mut()
                .unwrap()
                .approvals
                .pop();
            assert!(
                verify_at(&g, s, &r, &short, h, &parent).is_err(),
                "four signatures must be refused"
            );
            assert!(verify_at(&g, s, &r, b, h, &parent).unwrap().is_some());
        };
        TEST_RELEASE.set(Some(2999));
        postfiat_types::validator_profile::POLICY_RELEASE_FOR_TESTS.set(Some(2999));
        crate::policy_cutover::project(&g, &mut state, &mut LedgerState::default(), 2999, &parent);
        sx::set_first_release_for_tests(Some(3000));
        sx::set_second_release_for_tests(Some(3000));
        for kind in [
            postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
        ] {
            let mut b =
                build_governance_action_batch(&g, vec![amendment(kind, 3020, 0, 5)], vec![])
                    .unwrap();
            assert!(!serde_json::to_string(&b)
                .unwrap()
                .contains("validator_decision_v1"));
            check(&state, &mut b, 2999, 5);
            assert!(verify_at(&g, &state, &r, &b, 2998, &parent).is_err());
            let mut scratch = state.clone();
            let verified = verify_at(&g, &scratch, &r, &b, 2999, &parent).unwrap();
            let receipts = crate::execution_actions::execute_authorized_governance(
                &mut scratch,
                None,
                Some(&g),
                &b,
                2999,
                false,
                &[],
                Some(&r),
                &parent,
                verified,
            );
            assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
            assert_eq!(scratch.profile_governance_nonce, 1);
            assert!(verify_at(&g, &scratch, &r, &b, 2999, &parent).is_err());
        }
        let profile = sx::TESTNET.descriptor();
        let kind = postfiat_types::vault_bridge_route_amendment_kind(&profile).unwrap();
        let a = amendment(&kind, profile.route_epoch, profile.activation_height, 5);
        let act = postfiat_types::VaultBridgeRouteProfileActivationV1 {
            schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1.into(),
            profile,
            amendment: a.clone(),
            tier4_finality_bootstrap: None,
            arc_finality_bootstrap: None,
            beacon_finality_bootstrap: None,
        };
        let mut b = consensus_artifacts::build_governance_action_batch_with_vault_bridge_route_profile_activation(&g,act.clone()).unwrap();
        check(&state, &mut b, 3000, 5);
        state.vault_bridge_route_profiles.push(
            postfiat_types::VaultBridgeRouteProfileRecordV1::new_for_replay(&act, 3000).unwrap(),
        );
        state.amendments.push(a);
        state.amendments.push(amendment(
            postfiat_types::GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
            3000,
            0,
            6,
        ));
        let mut change = GovernanceActionBatch::new("", vec![]);
        change.validator_change = Some(ValidatorChange {
            nonce: 1,
            first_effective: 3007,
            previous_roster: String::new(),
            change: Change::Remove {
                validator_id: ids[5].clone(),
            },
            replacement_proof: None,
            fallback_approval: None,
            governance: vec![],
        });
        let interlock = |s: &GovernanceState| {
            crate::solana_exit_governance::verify_rotation_interlock(
                &g,
                s,
                &LedgerState::default(),
                None,
                &change,
                3006,
            )
        };
        for (h, kind, q) in [
            (3001, sx::OPEN, 5),
            (3002, sx::CLOSE, 5),
            (3003, sx::OPEN, 5),
            (3004, sx::CLOSE, 5),
            (3005, sx::RETIRE, 5),
        ] {
            assert!(interlock(&state).is_err());
            if h == 3004 {
                // Signature checks on independent successors of the reopened state.
                // No payout, refund or burn is executed by this fixture.
                for kind in [
                    format!("{}12345", sx::MIN_WITHDRAWAL),
                    format!(
                        "{}{}:12345:0:{}",
                        sx::PAID,
                        "11".repeat(48),
                        "ab".repeat(64)
                    ),
                    format!(
                        "{}{}:473300000:{}",
                        sx::REFUND,
                        "ab".repeat(48),
                        "cd".repeat(64)
                    ),
                ] {
                    let mut decision =
                        build_governance_action_batch(&g, vec![amendment(&kind, 1, h, 5)], vec![])
                            .unwrap();
                    check(&state, &mut decision, h, 5);
                }
            }
            let a = amendment(kind, 1, h, q);
            let mut b = build_governance_action_batch(&g, vec![a.clone()], vec![]).unwrap();
            check(&state, &mut b, h, q);
            let rec = crate::execution_actions::governance_amendment_activation_record(
                &state,
                &a,
                &b.batch_id,
                h,
                0,
            );
            state.amendment_activation_records.push(rec);
            state.amendments.push(a);
        }
        interlock(&state).unwrap();
        sx::set_first_release_for_tests(None);
        sx::set_second_release_for_tests(None);
        postfiat_types::validator_profile::POLICY_RELEASE_FOR_TESTS.set(None);
        TEST_RELEASE.set(None);
    }
    #[cfg(feature = "new-devnet-accounts")]
    pub(crate) fn test_votes(
        st: &crate::policy::Statement,
        ids: &[String],
        keys: &[postfiat_crypto_provider::signature::SignatureKeyPair],
        positions: std::ops::Range<usize>,
    ) -> Vec<Approval> {
        positions
            .map(|i| {
                let key = &keys[i];
                let msg = st.message(i as u16, &ids[i]).unwrap();
                let proof = postfiat_crypto_provider::signature::sign(
                    key.scheme,
                    &key.private_key,
                    st.context(),
                    &msg,
                )
                .unwrap();
                Approval {
                    position: i as u16,
                    signature: bytes_to_hex(&proof),
                }
            })
            .collect()
    }
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn projection_window_and_parent_permit() {
        let (mut g, _) = network();
        g.ordered_history_v2_activation_height = None;
        let mut s = g.initial_governance();
        let ids = active_validator_ids(&s).unwrap();
        let keys = crate::policy::test_keys(&ids);
        let a = ratify_governance_amendment_with_lifecycle(
            &cobalt_domain(&g),
            &EssentialSubsetConfig {
                validators: ids.clone(),
                quorum: 5,
            },
            postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            55,
            ids[..5].to_vec(),
            GovernanceAmendmentLifecycle {
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
            },
        )
        .unwrap();
        let mut freeze = a.clone();
        freeze.kind =
            postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS.into();
        freeze.amendment_id = "bb".repeat(48);
        for row in [freeze.clone(), a.clone()] {
            crate::execution_actions::apply_governance_amendment_with_lifecycle_records(
                &mut s, row, "fixture", 9,
            );
        }
        s.everyday_retirement_height = Some(10);
        let mut ledger = LedgerState {
            everyday_retirement_height: Some(10),
            ..Default::default()
        };
        let anchor = "aa".repeat(48);
        s.storage_commitment_activations.push(
            postfiat_types::StorageCommitmentActivationRecordV1 {
                schema: postfiat_types::STORAGE_COMMITMENT_ACTIVATION_SCHEMA_V1.into(),
                feature_id: postfiat_types::STORAGE_COMMITMENT_FEATURE_ID_V1.into(),
                activation_id: String::new(),
                authorization_amendment_id: String::new(),
                chain_id: g.chain_id.clone(),
                genesis_hash: genesis_hash(&g),
                protocol_version: g.protocol_version,
                scheduling_block_height: 10,
                activation_height: 50,
                legacy_commitment_version: postfiat_types::STORAGE_COMMITMENT_LEGACY_VERSION_V1
                    .into(),
                new_commitment_version: postfiat_types::STORAGE_COMMITMENT_NEW_VERSION_V1.into(),
                pre_activation_finalized_height: 9,
                pre_activation_block_hash: anchor.clone(),
                pre_activation_state_root: "ab".repeat(48),
                pre_activation_ordered_count: 9,
                pre_activation_ordered_accumulator: "bc".repeat(48),
                migration_packet_root: "cd".repeat(48),
                required_verifier_version: postfiat_types::STORAGE_COMMITMENT_VERIFIER_VERSION_V2
                    .into(),
            },
        );
        let record = s.storage_commitment_activations[0].clone();
        TEST_RELEASE.set(Some(10));
        assert!(crate::policy_cutover::project(
            &g,
            &mut s,
            &mut ledger,
            10,
            &anchor
        ));
        assert!(ledger.everyday_retirement_height.is_none() && s.amendments == vec![freeze]);
        let c = s.policy_cutover.as_ref().unwrap();
        assert_eq!(c.pending.len(), 3);
        let id = c
            .pending
            .iter()
            .find(|(_, source)| *source == "storage_commitment_activations")
            .unwrap()
            .0
            .clone();
        let mut b = GovernanceActionBatch::new("", vec![a]);
        b.validator_decision_v2 = Some(postfiat_types::ValidatorDecisionV2 {
            route_action: None,
            bridge_control: None,
            ancestor: anchor.clone(),
            first: 10,
            last: 13,
            nonce: 1,
            reference: Some(id),
            approvals: vec![],
        });
        b.storage_commitment_activations.push(record);
        let mut wrong = b.clone();
        wrong.validator_decision_v2.as_mut().unwrap().reference = Some(
            c.pending
                .iter()
                .find(|(_, source)| *source == "amendments")
                .unwrap()
                .0
                .clone(),
        );
        assert!(
            crate::policy::statement(&g, &s, &wrong, 10, &anchor).is_err(),
            "unrelated reference must be refused"
        );
        let st = crate::policy::statement(&g, &s, &b, 10, &anchor).unwrap();
        let sign = |st: &crate::policy::Statement| test_votes(st, &ids, &keys, 0..5);
        let approvals = sign(&st);
        for kind in [
            postfiat_types::external_lane_release_cap_amendment_kind("base-erc20"),
            postfiat_types::external_lane_committee_amendment_kind("base-erc20", 2, &[3; 48]),
        ] {
            let mut lane = b.clone();
            lane.storage_commitment_activations.clear();
            lane.validator_decision_v2.as_mut().unwrap().reference = None;
            lane.amendments[0].kind = kind;
            lane.amendments[0].value = 2;
            lane.amendments[0].activation_height = 10;
            let vote = crate::policy::statement(&g, &s, &lane, 10, &anchor).unwrap();
            let moved = crate::policy::assemble(&g, &s, lane, 13, &anchor, sign(&vote)).unwrap();
            assert_eq!(moved.amendments[0].activation_height, 13);
            assert_eq!(
                crate::policy::statement(&g, &s, &moved, 13, &anchor).unwrap(),
                vote
            );
        }
        let parent = "ff".repeat(48);
        b.storage_commitment_activations[0].pre_activation_ordered_count = 12;
        let b = crate::policy::assemble(&g, &s, b, 13, &parent, approvals).unwrap();
        let r = ValidatorRegistry { validators: vec![] };
        let permit = verify_at(&g, &s, &r, &b, 13, &parent).unwrap().unwrap();
        assert!(!permit.matches(&s, &b, 13, &anchor));
        assert!(verify_at(&g, &s, &r, &b, 14, &parent).is_err());
        let receipts = crate::execution_actions::execute_authorized_governance(
            &mut s,
            None,
            Some(&g),
            &b,
            13,
            false,
            &[],
            Some(&r),
            &parent,
            Some(permit),
        );
        assert!(receipts[0].accepted, "{receipts:?}");
        assert_eq!(s.policy_cutover.as_ref().unwrap().pending.len(), 2);
        assert!(verify_at(&g, &s, &r, &b, 13, &parent).is_err());
        TEST_RELEASE.set(None);
    }
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn cutover_keeps_a_postponed_latest_wins_gate_postponed() {
        let (g, _) = network();
        let mut s = g.initial_governance();
        let ids = active_validator_ids(&s).unwrap();
        let kind = postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT;
        let schedule = |value| {
            ratify_governance_amendment_with_lifecycle(
                &cobalt_domain(&g),
                &EssentialSubsetConfig {
                    validators: ids.clone(),
                    quorum: 5,
                },
                kind,
                value,
                ids[..5].to_vec(),
                GovernanceAmendmentLifecycle {
                    activation_height: 0,
                    veto_until_height: 0,
                    paused: false,
                },
            )
            .unwrap()
        };
        // Height 6 is scheduled at 3 and postponed to 20 at 4, before it starts.
        for (value, at) in [(6, 3), (20, 4)] {
            crate::execution_actions::apply_governance_amendment_with_lifecycle_records(
                &mut s,
                schedule(value),
                "fixture",
                at,
            );
        }
        assert_eq!(s.require_memo_v2_activation_height(), Some(20));
        TEST_RELEASE.set(Some(10));
        assert!(crate::policy_cutover::project(
            &g,
            &mut s,
            &mut LedgerState::default(),
            10,
            &"aa".repeat(48)
        ));
        TEST_RELEASE.set(None);
        let gate = s.require_memo_v2_activation_height();
        assert!(
            gate.is_none_or(|h| h > 10),
            "the H-1 state had the rule off until 20; after the switch it starts at {gate:?}"
        );
    }
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn cutover_schedules_and_keyed_replay() {
        use crate::execution_actions::*;
        use postfiat_types::{
            keyed_ledger::{entries, Mirror},
            root_accounts as ra, FastAssetDefinitionHashV1, FastAssetIdV1, FastAssetRuleV1,
        };
        let (g, _) = network();
        let ids = active_validator_ids(&g.initial_governance()).unwrap();
        let signed = |kind: &str, value| {
            postfiat_consensus_cobalt::ratify_governance_amendment(
                &cobalt_domain(&g),
                &EssentialSubsetConfig::all_of(ids.clone()),
                kind,
                value,
                ids.clone(),
            )
            .unwrap()
        };
        let gate = postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT;
        let asset = "a".repeat(96);
        let grid = format!("dex_tick_lot_v1:PFT:{asset}:10:2");
        let egress = format!(
            "asset_orchard_egress_policy_v1:{asset}:{}:local",
            "b".repeat(96)
        );
        let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
            g.chain_id.clone(),
            genesis_hash(&g),
            g.protocol_version,
            2,
            100,
            10000,
            g.validator_profile
                .as_ref()
                .unwrap()
                .validators
                .iter()
                .map(|m| (m.binding.validator_id.clone(), m.binding.vote_key.clone()))
                .collect(),
            postfiat_types::validator_profile::ACTIVE,
        )
        .unwrap();
        let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 {
            committee,
            policy: postfiat_types::FastPayRecoveryPolicyV1 {
                schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
                activation_height: 1,
                max_validity_blocks: 10,
                max_recovery_blocks: 10,
                retired_schemes: Default::default(),
            },
        };
        let rotation = format!(
            "{}{}",
            postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
            payload.payload_id().unwrap()
        );
        let mut seed = 0x8a61_ebf1u32;
        TEST_RELEASE.set(Some(10));
        for height in 7..=9 {
            for trial in 0..16 {
                let mut include = || {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    trial == 0 || seed >> 31 != 0
                };
                let mut s = g.initial_governance();
                let mut l = LedgerState::empty();
                let mut file = |kind: &str, value, at| {
                    apply_governance_amendment_with_lifecycle_records(
                        &mut s,
                        signed(kind, value),
                        "fixture",
                        at,
                    )
                };
                if include() {
                    file(gate, 6, 4);
                }
                file(gate, 100, height);
                if include() {
                    file(gate, 9, 9);
                }
                if include() {
                    file(&grid, 10, height);
                }
                if include() {
                    file(&egress, 11, height);
                }
                if include() {
                    file(&rotation, 1, height);
                    l.fastpay_recovery_committees
                        .push(payload.committee.clone());
                    let mut p = payload.policy.clone();
                    p.retired_schemes
                        .insert(ra::EVERYDAY.algorithm_id().into(), 10);
                    l.fastpay_recovery_policy = Some(p);
                    s.everyday_retirement_height = Some(10);
                    l.everyday_retirement_height = Some(10);
                }
                if include() {
                    let parameters = ra::ScheduledAccountParameters {
                        nonce: height,
                        successor: ra::EverydaySuccessor {
                            scheme: "fixture".into(),
                            effective_height: 11,
                        },
                    };
                    s.account_parameters = Some(parameters.clone());
                    l.account_parameters = Some(parameters);
                }
                if include() {
                    l.fastswap_activation_height = Some(if include() { 1 } else { 10 });
                    l.fast_lane_asset_rules.push(FastAssetRuleV1 {
                        asset_id: FastAssetIdV1::native_pft(),
                        asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
                        issuer_address: "native".into(),
                        issuer_control_pubkey: vec![1],
                        requires_authorization: false,
                        freeze_enabled: false,
                        clawback_enabled: false,
                        fast_lane_enabled: true,
                        valid_from_height: 100,
                        valid_through_height: 200,
                    });
                }
                use postfiat_types::{
                    FastSwapChainDomainV1, FastSwapCommitteeDomainV1, FastSwapCommitteeRootV1,
                    FastSwapOpaqueHashV1,
                };
                let outstanding = include();
                let due = if include() { 10 } else { 9 };
                s.scheduled_lane_control = Some(ra::ScheduledLaneControl {
                    governance_nonce: height,
                    effective_height: due,
                    action_digest: FastSwapOpaqueHashV1::ZERO,
                    committee: FastSwapCommitteeDomainV1 {
                        chain: FastSwapChainDomainV1 {
                            chain_id: g.chain_id.clone(),
                            genesis_hash: FastSwapOpaqueHashV1::ZERO,
                            protocol_version: g.protocol_version,
                        },
                        committee_root: FastSwapCommitteeRootV1::ZERO,
                        committee_epoch: 1,
                        validator_count: 6,
                        quorum: 5,
                        fastswap_schema_version: postfiat_types::FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
                    },
                });
                if outstanding {
                    l.scheduled_lane_control = s.scheduled_lane_control.clone();
                }
                let parent = "11".repeat(48);
                let (mut keyed, mut mirror) = Mirror::from_rows(entries(&l).unwrap()).unwrap();
                let mut copy = s.clone();
                assert!(!crate::policy_cutover::project(
                    &g, &mut s, &mut l, 9, &parent
                ));
                assert!(crate::policy_cutover::project(
                    &g, &mut s, &mut l, 10, &parent
                ));
                assert!(!crate::policy_cutover::project(
                    &g, &mut s, &mut l, 10, &parent
                ));
                assert_eq!(
                    s.policy_cutover
                        .as_ref()
                        .unwrap()
                        .pending
                        .values()
                        .any(|v| v == "scheduled_lane_control"),
                    outstanding && due >= 10
                );
                assert!(s.amendments.iter().all(|a| a.kind == gate && a.value < 10));
                assert!(
                    l.fast_lane_asset_rules.is_empty()
                        && l.fastpay_recovery_committees.is_empty()
                        && l.everyday_retirement_height.is_none()
                        && l.account_parameters.is_none()
                );
                verify_governance_amendment_activation_records(&g, &s).unwrap();
                verify_governance_amendment_supersession_records(&g, &s).unwrap();
                verify_governance_amendment_rollback_records(&g, &s).unwrap();
                crate::policy_cutover::project(&g, &mut copy, &mut keyed, 10, &parent);
                mirror.advance(&mut keyed).unwrap();
                assert_eq!(mirror.rows(), &entries(&l).unwrap());
                assert_eq!(copy, s);
            }
        }
        TEST_RELEASE.set(None);
    }
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn policy_controls() {
        let (g, _) = network();
        let mut state = g.initial_governance();
        let ids = active_validator_ids(&state).unwrap();
        let keys = crate::policy::test_keys(&ids);
        let parent = "bc".repeat(48);
        TEST_RELEASE.set(Some(10));
        assert!(crate::policy::check_bridge(&g, 9).is_ok());
        assert!(
            crate::policy::check_bridge(&g, 10).is_err(),
            "raw batches must be refused"
        );
        let mut ledger = LedgerState::default();
        crate::policy_cutover::project(&g, &mut state, &mut ledger, 10, &parent);
        let mut batch = GovernanceActionBatch::new("", vec![]);
        batch.root_approval = Some(postfiat_types::root_accounts::GovernanceApproval {
            nonce: 1,
            inclusion_height: 0,
            next_roster: None,
            retire_everyday_at: Some(20),
            witnesses: vec![],
            lane_control: None,
            relay_fee: None,
            successor: None,
            cancel_parameter_nonce: None,
            roster_effective_height: None,
            cancel_roster_nonce: None,
        });
        batch.validator_decision_v2 = Some(postfiat_types::ValidatorDecisionV2 {
            route_action: None,
            bridge_control: None,
            ancestor: parent.clone(),
            nonce: 1,
            reference: None,
            first: 10,
            last: 15,
            approvals: vec![],
        });
        let id = "cc".repeat(48);
        state
            .policy_cutover
            .as_mut()
            .unwrap()
            .pending
            .insert(id.clone(), "validator_changes".into());
        let signed = |batch: GovernanceActionBatch| {
            let st = crate::policy::statement(&g, &state, &batch, 10, &parent).unwrap();
            let votes = test_votes(&st, &ids, &keys, 1..6);
            crate::policy::assemble(&g, &state, batch, 11, &parent, votes).unwrap()
        };
        let reg = ValidatorRegistry { validators: vec![] };
        let mut control = batch.clone();
        control.root_approval = None;
        control
            .validator_decision_v2
            .as_mut()
            .unwrap()
            .bridge_control = Some(BridgeAction::Pause(postfiat_types::BridgePauseAction {
            domain_id: "fixture".into(),
            paused: true,
        }));
        for action in [
            postfiat_types::RouteAction::DisablePayouts,
            postfiat_types::RouteAction::DisableRenewal,
        ] {
            let mut disable = batch.clone();
            disable.root_approval = None;
            disable.validator_decision_v2.as_mut().unwrap().route_action = Some(action.clone());
            let disable = signed(disable);
            let mut other = state.clone();
            let permit = verify_at(&g, &other, &reg, &disable, 11, &parent).unwrap();
            let receipts = crate::execution_actions::execute_authorized_governance(
                &mut other,
                None,
                Some(&g),
                &disable,
                11,
                false,
                &[],
                Some(&reg),
                &parent,
                permit,
            );
            assert_eq!(receipts.len(), 1);
            assert!(receipts[0].accepted);
            let marker = other.policy_cutover.as_ref().unwrap();
            assert_eq!(
                marker.payouts_disabled,
                action == postfiat_types::RouteAction::DisablePayouts
            );
            assert_eq!(
                marker.renewal_disabled,
                action == postfiat_types::RouteAction::DisableRenewal
            );
            assert_eq!(other.profile_governance_nonce, 1);
        }
        let mut pause = signed(control.clone());
        assert_eq!(
            crate::cobalt_handoff::governance_batch_expected_receipt_count(&pause),
            1
        );
        verify_at(&g, &state, &reg, &pause, 11, &parent)
            .unwrap()
            .unwrap();
        let Some(BridgeAction::Pause(action)) = pause
            .validator_decision_v2
            .as_mut()
            .unwrap()
            .bridge_control
            .as_mut()
        else {
            unreachable!()
        };
        action.paused = false;
        assert!(
            verify_at(&g, &state, &reg, &pause, 11, &parent).is_err(),
            "a changed bridge control must be refused"
        );
        let v = control.validator_decision_v2.as_mut().unwrap();
        v.bridge_control = None;
        v.reference = Some(id);
        let dismiss = signed(control);
        assert_eq!(
            crate::cobalt_handoff::governance_batch_expected_receipt_count(&dismiss),
            1
        );
        let mut other = state.clone();
        let permit = verify_at(&g, &other, &reg, &dismiss, 11, &parent).unwrap();
        let receipts = crate::execution_actions::execute_authorized_governance(
            &mut other,
            None,
            Some(&g),
            &dismiss,
            11,
            false,
            &[],
            Some(&reg),
            &parent,
            permit,
        );
        assert!(receipts[0].accepted);
        assert!(other.policy_cutover.as_ref().unwrap().pending.is_empty());
        assert!(
            verify_at(&g, &other, &reg, &dismiss, 11, &parent).is_err(),
            "a second dismissal must be refused"
        );
        let b = signed(batch);
        let mut invalid = b.clone();
        invalid.root_approval.as_mut().unwrap().next_roster = g.account_governance.clone();
        assert!(
            verify_at(&g, &state, &reg, &invalid, 11, &parent).is_err(),
            "roster edits must be refused"
        );
        let permit = verify_at(&g, &state, &reg, &b, 11, &parent).unwrap();
        let receipts = crate::execution_actions::execute_authorized_governance(
            &mut state,
            Some(&mut ledger),
            Some(&g),
            &b,
            11,
            false,
            &[],
            Some(&reg),
            &parent,
            permit,
        );
        assert!(receipts[0].accepted, "{receipts:?}");
        assert_eq!(ledger.everyday_retirement_height, Some(20));
        assert_eq!(state.profile_governance_nonce, 1);
        assert_eq!(state.account_governance_nonce, 0);
        TEST_RELEASE.set(None);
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
