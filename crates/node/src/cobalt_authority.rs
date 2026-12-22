//! Validator authorization is independent of block finality. The release pin is
//! compiled into the client. No configuration or transaction can set it.
use super::*;
use postfiat_types::{
    solana_exit::{TESTNET_CHAIN, TESTNET_GENESIS},
    validator_profile::{Approval, ValidatorEpoch},
};

const RELEASE: Option<u64> = None;
pub const CONTEXT: &[u8] = b"postfiat-l1-v2/validator-decision/v1";

fn selected(chain: &str, digest: &str, height: u64, release: Option<u64>) -> bool {
    release.is_some_and(|h| h != 0 && height >= h)
        && chain == TESTNET_CHAIN
        && digest == TESTNET_GENESIS
}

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
    RELEASE.filter(|h| selected(&g.chain_id, &genesis_hash(g), *h, RELEASE))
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

// A scheduled change made under earlier rules cannot change membership at
// or beyond the release boundary. Preserve the journal and keep the last
// committee until a reviewed resolution. Ordinary policy remains available.
fn frozen_height(g: &Genesis, state: &GovernanceState, height: u64) -> Option<u64> {
    if state.validator_changes.is_empty() || !active(g, height) {
        return None;
    }
    #[cfg(test)]
    let first = TEST_RELEASE.get().or(RELEASE)?;
    #[cfg(not(test))]
    let first = RELEASE?;
    ValidatorChange::has_legacy_schedule(&state.validator_changes, first)
        .then(|| first.saturating_sub(1))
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
            frozen_height(g, state, height).unwrap_or(height),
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
    pub(super) registry: ValidatorRegistry,
}

impl Verified<'_> {
    pub(super) fn matches(
        &self,
        state: &GovernanceState,
        batch: &GovernanceActionBatch,
        height: u64,
    ) -> bool {
        self.height == height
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
    if frozen_height(g, state, h).is_some()
        || state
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
    let nonce = state
        .profile_governance_nonce
        .checked_add(1)
        .ok_or("governance nonce overflow")?;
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
mod tests {
    use super::*;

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
        let (g, keys) = network();
        let mut state = g.initial_governance();
        let ids = active_validator_ids(&state).unwrap();
        let r = ValidatorRegistry { validators: vec![] };
        let parent = "ab".repeat(48);
        let epoch = g
            .validator_profile
            .as_ref()
            .unwrap()
            .epoch_at(&[], 3000)
            .unwrap();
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
            let statement = Statement::new(&g, s, h, &parent, b, &epoch, Purpose::Approve).unwrap();
            let proofs = keys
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
            for n in [q - 1, q] {
                b.validator_decision_v1 = Some(postfiat_types::ValidatorDecisionV1 {
                    approvals: proofs[..n].to_vec(),
                    readiness: vec![],
                    handover: None,
                });
                let result = verify_at(&g, s, &r, b, h, &parent);
                if n < q {
                    assert!(result.is_err());
                } else {
                    assert!(result.unwrap().is_some());
                }
            }
        };
        TEST_JOINT.set(true);
        TEST_RELEASE.set(Some(2999));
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
                verified,
            );
            assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
            assert_eq!(scratch.profile_governance_nonce, 1);
            assert!(verify_at(&g, &scratch, &r, &b, 2999, &parent).is_err());
        }
        let profile = sx::TESTNET.descriptor();
        let kind = postfiat_types::vault_bridge_route_amendment_kind(&profile).unwrap();
        let a = amendment(&kind, profile.route_epoch, profile.activation_height, 6);
        let act = postfiat_types::VaultBridgeRouteProfileActivationV1 {
            schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1.into(),
            profile,
            amendment: a.clone(),
            tier4_finality_bootstrap: None,
            arc_finality_bootstrap: None,
            beacon_finality_bootstrap: None,
        };
        let mut b = consensus_artifacts::build_governance_action_batch_with_vault_bridge_route_profile_activation(&g,act.clone()).unwrap();
        check(&state, &mut b, 3000, 6);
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
            (3001, sx::OPEN, 6),
            (3002, sx::CLOSE, 5),
            (3003, sx::OPEN, 5),
            (3004, sx::CLOSE, 5),
            (3005, sx::RETIRE, 6),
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
        TEST_JOINT.set(false);
        TEST_RELEASE.set(None);
    }
}
