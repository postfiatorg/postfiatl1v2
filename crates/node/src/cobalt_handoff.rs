//! Versioned, consensus-ordered Cobalt governance-authority handoff.
//!
//! The handoff is deliberately narrower than block consensus: it can authorize
//! validator-registry and trust-graph evolution only. Consensus v2 remains the
//! sole block-ordering and finality protocol.

use super::*;
use postfiat_consensus_cobalt::{
    build_canonical_unl_trust_graph, verify_cobalt_safety_witness, CobaltSafetyWitnessInput,
    CobaltSafetyWitnessProfile, TrustGraph, COBALT_CHALLENGE_STATE_CLEARED,
};
use postfiat_types::CobaltSafetyWitnessV1;

pub const COBALT_AUTHORITY_TRANSITION_SIGNATURE_CONTEXT_V1: &[u8] =
    b"postfiat-l1-v2/cobalt-authority-transition/v1";
pub const COBALT_VALIDATOR_UPDATE_SIGNATURE_CONTEXT_V1: &[u8] =
    b"postfiat-l1-v2/cobalt-validator-update/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GovernanceAuthorityBatchKind {
    Foundation,
    AuthorityTransition,
    CobaltValidatorTrustUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CobaltAuthorityProgress {
    transition_id: String,
    parent_lock_hash: String,
    trust_graph_root: String,
    amendment_sequence: u64,
}

// Only the canonical, single all-member subset is authorized. This pins q, t
// and the complete set of view owners independently of the witness producer.
fn canonical_graph(
    domain: &CobaltDomain,
    registry_root: &str,
    validators: &[String],
    height: u64,
    parent: Option<String>,
) -> io::Result<TrustGraph> {
    if validators.len() < 3 {
        return Err(permission(
            "Cobalt safety witness needs at least three validators",
        ));
    }
    let quorum =
        bft_quorum_threshold(validators.len()).map_err(|error| invalid(error.to_string()))?;
    build_canonical_unl_trust_graph(
        domain,
        1,
        registry_root,
        height,
        parent,
        validators.to_vec(),
        quorum,
    )
    .map_err(permission)
}

// Foundation has no stored trust graph. Project its actual signing committee
// immediately before the handoff, without changing the signing registry.
pub(super) fn foundation_graph(
    domain: &CobaltDomain,
    root: &str,
    validators: &[String],
    height: u64,
) -> io::Result<TrustGraph> {
    let previous = height
        .checked_sub(1)
        .ok_or_else(|| permission("zero Cobalt activation height"))?;
    canonical_graph(domain, root, validators, previous, None)
}

/// Construct the exact graph a shadow binding must use at a handoff or update.
pub fn cobalt_successor_graph(
    domain: &CobaltDomain,
    root: &str,
    validators: &[String],
    height: u64,
    previous_root: Option<&str>,
) -> io::Result<TrustGraph> {
    let parent = match previous_root {
        Some("") => return Err(permission("empty Cobalt graph parent")),
        Some(parent) => parent.to_owned(),
        None => foundation_graph(domain, root, validators, height)?.trust_graph_root,
    };
    canonical_graph(domain, root, validators, height, Some(parent))
}

fn active_graph(
    domain: &CobaltDomain,
    governance: &GovernanceState,
    root: &str,
    validators: &[String],
) -> io::Result<TrustGraph> {
    let activation = governance
        .cobalt_authority_transitions
        .last()
        .ok_or_else(|| invalid("Cobalt authority mode has no transition record"))?;
    if governance.authority_mode != postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
        || activation.to_authority_mode != governance.authority_mode
    {
        return Err(permission("Cobalt validator trust authority is inactive"));
    }
    let latest = governance
        .validator_registry_updates
        .iter()
        .rev()
        .find(|update| {
            update
                .cobalt_authorizations
                .first()
                .is_some_and(|auth| auth.authority_transition_id == activation.transition_id)
        });
    // Old shadow bindings were canonical but unparented. A new proposal
    // must still match the committed root and supply a parented successor.
    if let Some(update) = latest.filter(|update| update.cobalt_safety_witness.is_none()) {
        return canonical_graph(domain, root, validators, update.activation_height, None);
    }
    let (height, parent) = match latest {
        Some(update) => (
            update.activation_height,
            Some(
                update
                    .previous_trust_graph_root
                    .as_deref()
                    .ok_or_else(|| invalid("missing active Cobalt trust graph parent"))?,
            ),
        ),
        None => (activation.activation_height, None),
    };
    cobalt_successor_graph(domain, root, validators, height, parent)
}

fn safety_witness(
    domain: &CobaltDomain,
    old: &TrustGraph,
    new: &TrustGraph,
    challenge_state: &str,
) -> io::Result<CobaltSafetyWitnessV1> {
    // Never lower the fault assumption when changing committee size. The
    // extractor rejects a budget above the weakest covered subset.
    let mut budget = 0;
    for graph in [old, new] {
        let n = graph.trust_views.len();
        let quorum = bft_quorum_threshold(n).map_err(|error| invalid(error.to_string()))?;
        budget = budget.max(n - quorum);
        for view in &graph.trust_views {
            let [subset] = view.essential_subsets.as_slice() else {
                return Err(permission(
                    "Cobalt safety witness requires one common essential subset",
                ));
            };
            if subset.quorum != quorum
                || subset.max_active_byzantine != n - quorum
                || !subset
                    .validators
                    .iter()
                    .eq(graph.trust_views.iter().map(|v| &v.validator))
            {
                return Err(permission("Cobalt safety witness lacks full linkage"));
            }
        }
    }
    let report = verify_cobalt_safety_witness(
        domain,
        old,
        new,
        CobaltSafetyWitnessInput {
            previous_registry_root: old.registry_root.clone(),
            new_registry_root: new.registry_root.clone(),
            previous_trust_graph_root: old.trust_graph_root.clone(),
            new_trust_graph_root: new.trust_graph_root.clone(),
            activation_height: new.activation_height,
            challenge_state: challenge_state.to_owned(),
            profile: CobaltSafetyWitnessProfile {
                byzantine_budget: budget,
                max_cover_subsets: 2,
                require_cleared_challenge_state: true,
            },
        },
    )
    .map_err(permission)?;
    // Ok(report) can contain a counterexample.
    if !report.accepted {
        return Err(permission(format!(
            "Cobalt safety witness rejected: {}",
            report.reason
        )));
    }
    Ok(CobaltSafetyWitnessV1 {
        challenge_state: report.challenge_state,
        report_hash: report.report_hash,
    })
}

pub(super) fn authority_witness(
    genesis: &Genesis,
    governance: &GovernanceState,
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
    challenge_state: &str,
) -> io::Result<CobaltSafetyWitnessV1> {
    let domain = cobalt_domain(genesis);
    let validators = &transition.validators;
    let height = transition.activation_height;
    let activating =
        transition.from_authority_mode == postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION;
    let old = if activating {
        foundation_graph(&domain, &transition.old_registry_root, validators, height)?
    } else {
        active_graph(
            &domain,
            governance,
            &transition.old_registry_root,
            validators,
        )?
    };
    let new = cobalt_successor_graph(
        &domain,
        &transition.cobalt_registry_root,
        validators,
        height,
        Some(&old.trust_graph_root),
    )?;
    // Rollback signs the outgoing graph. Its Foundation successor is a
    // projection of the unchanged committee, never a new Cobalt authority.
    let bound = if activating { &new } else { &old };
    if transition.trust_graph_root != bound.trust_graph_root {
        return Err(permission(
            "Cobalt safety witness authority graph root mismatch",
        ));
    }
    safety_witness(&domain, &old, &new, challenge_state)
}

fn verify_authority_witness(
    genesis: &Genesis,
    governance: &GovernanceState,
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
) -> io::Result<()> {
    let witness = transition
        .cobalt_safety_witness
        .as_ref()
        .ok_or_else(|| permission("Cobalt authority transition requires a safety witness"))?;
    if authority_witness(genesis, governance, transition, &witness.challenge_state)? != *witness {
        return Err(permission("Cobalt safety witness digest mismatch"));
    }
    Ok(())
}

pub(super) fn update_witness(
    domain: &CobaltDomain,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
    challenge_state: &str,
) -> io::Result<CobaltSafetyWitnessV1> {
    let mut projected = registry.clone();
    let validators = apply_verified_validator_registry_update_to_registry_inner(
        &mut projected,
        update,
        update.activation_height,
        "Cobalt safety witness",
    )?;
    // Registry roots hash the requested scope. Derive that scope from the
    // operation as well, so an unrelated member cannot disappear or enter.
    let mut expected = update.validators.clone();
    match update.operation.as_str() {
        VALIDATOR_REGISTRY_OP_ADMIT | VALIDATOR_REGISTRY_OP_REACTIVATE => {
            expected.push(update.subject_node_id.clone());
            expected.sort();
        }
        VALIDATOR_REGISTRY_OP_REMOVE | VALIDATOR_REGISTRY_OP_SUSPEND => {
            expected.retain(|id| id != &update.subject_node_id);
        }
        VALIDATOR_REGISTRY_OP_ROTATE_KEY => {}
        _ => return Err(permission("unsupported Cobalt registry operation")),
    }
    if validators != expected {
        return Err(permission(
            "Cobalt safety witness successor roster mismatch",
        ));
    }
    let old = active_graph(
        domain,
        governance,
        &update.previous_registry_root,
        &update.validators,
    )?;
    let new = cobalt_successor_graph(
        domain,
        &update.new_registry_root,
        &validators,
        update.activation_height,
        Some(&old.trust_graph_root),
    )?;
    if update.previous_trust_graph_root.as_ref() != Some(&old.trust_graph_root)
        || update.new_trust_graph_root.as_ref() != Some(&new.trust_graph_root)
    {
        return Err(permission(
            "Cobalt safety witness trust graph root mismatch",
        ));
    }
    safety_witness(domain, &old, &new, challenge_state)
}

pub fn cobalt_authority_transition_id(
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
) -> io::Result<String> {
    let encoded = serde_json::to_vec(&(
        (
            postfiat_types::COBALT_AUTHORITY_TRANSITION_SCHEMA_V1,
            transition.chain_id.as_str(),
            transition.genesis_hash.as_str(),
            transition.from_authority_mode,
            transition.to_authority_mode,
            transition.transition_kind.as_str(),
            transition.previous_transition_id.as_deref(),
        ),
        (
            transition.old_registry_root.as_str(),
            transition.cobalt_lock_hash.as_str(),
            transition.trust_graph_root.as_str(),
            transition.cobalt_registry_root.as_str(),
            transition.amendment_sequence,
            transition.activation_height,
            transition.cobalt_protocol_version,
        ),
        (
            transition.authority_scope.as_str(),
            transition.validators.as_slice(),
            transition.approval_quorum,
        ),
    ))
    .map_err(invalid_data)?;
    // Preserve the identity of pre-witness records for historical decoding.
    // Current admission independently requires the signed witness.
    let id = hash_hex(
        "postfiat.cobalt.governance-authority-transition.v1",
        &encoded,
    );
    match &transition.cobalt_safety_witness {
        None => Ok(id),
        Some(witness) => Ok(hash_hex(
            "postfiat.cobalt.witnessed-authority-transition.v1",
            &serde_json::to_vec(&(id, witness)).map_err(invalid_data)?,
        )),
    }
}

pub fn cobalt_authority_transition_approval_signing_bytes(
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
    approval: &postfiat_types::SignedCobaltAuthorityTransitionApprovalV1,
) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&(
        (
            postfiat_types::SIGNED_COBALT_AUTHORITY_TRANSITION_APPROVAL_SCHEMA_V1,
            transition.transition_id.as_str(),
            transition.chain_id.as_str(),
            transition.genesis_hash.as_str(),
            transition.from_authority_mode,
            transition.to_authority_mode,
            transition.transition_kind.as_str(),
        ),
        (
            transition.previous_transition_id.as_deref(),
            transition.old_registry_root.as_str(),
            transition.cobalt_lock_hash.as_str(),
            transition.trust_graph_root.as_str(),
            transition.cobalt_registry_root.as_str(),
            transition.amendment_sequence,
            transition.activation_height,
        ),
        (
            transition.cobalt_protocol_version,
            transition.authority_scope.as_str(),
            transition.validators.as_slice(),
            transition.approval_quorum,
        ),
        (
            approval.validator.as_str(),
            approval.old_registry_root.as_str(),
            approval.proposal_slot,
            approval.expires_at_height,
            approval.algorithm_id.as_str(),
        ),
    ))
    .map_err(invalid_data)
}

pub fn cobalt_validator_update_authorization_signing_bytes(
    update: &ValidatorRegistryUpdateRecord,
    authorization: &postfiat_types::SignedCobaltValidatorUpdateAuthorizationV1,
) -> io::Result<Vec<u8>> {
    let mut unsigned_update = update.clone();
    unsigned_update.signed_authorizations.clear();
    unsigned_update.cobalt_authorizations.clear();
    serde_json::to_vec(&(
        postfiat_types::SIGNED_COBALT_VALIDATOR_UPDATE_AUTHORIZATION_SCHEMA_V1,
        &unsigned_update,
        authorization.validator.as_str(),
        authorization.authority_transition_id.as_str(),
        authorization.parent_cobalt_lock_hash.as_str(),
        authorization.amendment_sequence,
        authorization.proposal_slot,
        authorization.expires_at_height,
        authorization.algorithm_id.as_str(),
    ))
    .map_err(invalid_data)
}

// Archived execution must not use the legacy unsigned path for Cobalt, even
// on chains without the separate governance BFT quorum gate.
pub(super) fn requires_cobalt_admission(
    governance: &GovernanceState,
    batch: &GovernanceActionBatch,
) -> bool {
    let active =
        governance.authority_mode == postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED;
    !batch.cobalt_authority_transitions.is_empty()
        || batch.validator_registry_updates.iter().any(|update| {
            active
                || update.cobalt_safety_witness.is_some()
                || !update.cobalt_authorizations.is_empty()
                || update.cobalt_decision_certificate.is_some()
        })
        || batch.amendments.iter().any(|a| {
            a.kind == GOVERNANCE_KIND_AUTHORITY_MODE
                || (active && a.kind == GOVERNANCE_KIND_VALIDATOR_SET)
        })
}

pub(super) fn verify_governance_authority_batch(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    batch: &GovernanceActionBatch,
    proposal_slot: u64,
) -> io::Result<GovernanceAuthorityBatchKind> {
    if crate::cobalt_authority::active(genesis, proposal_slot)
        || batch.validator_decision_v2.is_some()
    {
        return Err(permission("validator policy requires the finalized parent"));
    }
    if (genesis.validator_profile.is_some() && batch.root_approval.is_none())
        || batch.profile_approval.is_some()
    {
        postfiat_types::validator_profile::verify_batch_approval(
            genesis,
            &genesis_hash(genesis),
            governance,
            batch,
            proposal_slot,
        )
        .map_err(permission)?;
    }
    if !batch.cobalt_authority_transitions.is_empty() {
        if batch.cobalt_authority_transitions.len() != 1
            || governance_batch_action_count(batch) != 1
        {
            return Err(permission(
                "Cobalt authority transition must be the only action in its batch",
            ));
        }
        verify_cobalt_authority_transition(
            genesis,
            governance,
            registry,
            &batch.cobalt_authority_transitions[0],
            proposal_slot,
        )?;
        return Ok(GovernanceAuthorityBatchKind::AuthorityTransition);
    }

    match governance.authority_mode {
        postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION => {
            if batch.validator_registry_updates.iter().any(|update| {
                !update.cobalt_authorizations.is_empty()
                    || update.cobalt_safety_witness.is_some()
                    || update.cobalt_decision_certificate.is_some()
            }) {
                return Err(permission(
                    "Cobalt validator authorization is inactive under Foundation authority",
                ));
            }
            if batch
                .amendments
                .iter()
                .any(|amendment| amendment.kind == GOVERNANCE_KIND_AUTHORITY_MODE)
            {
                return Err(permission(
                    "authority_mode cannot be changed by a label-only governance amendment",
                ));
            }
            Ok(GovernanceAuthorityBatchKind::Foundation)
        }
        postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED => {
            if batch
                .amendments
                .iter()
                .any(|a| a.kind == GOVERNANCE_KIND_VALIDATOR_SET)
            {
                return Err(permission(
                    "Cobalt validator set changes require a witnessed registry update",
                ));
            }
            if batch.validator_registry_updates.is_empty() {
                if batch
                    .amendments
                    .iter()
                    .any(|amendment| amendment.kind == GOVERNANCE_KIND_AUTHORITY_MODE)
                {
                    return Err(permission(
                        "authority_mode cannot be changed by a label-only governance amendment",
                    ));
                }
                // Cobalt's ratified scope is validator-registry and trust-graph
                // evolution only. All other governance domains continue to use
                // the existing signed Foundation/validator authorization path.
                return Ok(GovernanceAuthorityBatchKind::Foundation);
            }
            if batch.validator_registry_updates.len() != 1
                || governance_batch_action_count(batch) != 1
            {
                return Err(permission(
                    "Cobalt authority accepts exactly one validator trust update per governance batch",
                ));
            }
            verify_cobalt_validator_trust_update(
                genesis,
                governance,
                registry,
                &batch.validator_registry_updates[0],
                proposal_slot,
            )?;
            Ok(GovernanceAuthorityBatchKind::CobaltValidatorTrustUpdate)
        }
        _ => Err(permission("unsupported governance authority mode")),
    }
}

pub fn verify_cobalt_scoped_governance_batch(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    batch: &GovernanceActionBatch,
    proposal_slot: u64,
) -> io::Result<()> {
    verify_governance_authority_batch(genesis, governance, registry, batch, proposal_slot)
        .map(|_| ())
}

pub fn cobalt_governance_state_commitment(governance: &GovernanceState) -> Vec<u8> {
    let mut commitment = Vec::new();
    append_governance_state(&mut commitment, governance);
    commitment
}

pub fn verify_cobalt_authority_transition(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
    proposal_slot: u64,
) -> io::Result<()> {
    let (validators, registry_root, expected_quorum) = verify_cobalt_authority_transition_binding(
        genesis,
        governance,
        registry,
        transition,
        proposal_slot,
    )?;

    if transition.approvals.len() < expected_quorum || transition.approvals.len() > validators.len()
    {
        return Err(permission(
            "Cobalt authority transition approval set is outside quorum bounds",
        ));
    }
    let mut previous_validator: Option<&str> = None;
    for approval in &transition.approvals {
        if previous_validator.is_some_and(|previous| previous >= approval.validator.as_str()) {
            return Err(permission(
                "Cobalt authority transition approvals must be sorted unique",
            ));
        }
        previous_validator = Some(approval.validator.as_str());
        if approval.schema != postfiat_types::SIGNED_COBALT_AUTHORITY_TRANSITION_APPROVAL_SCHEMA_V1
            || !validators.contains(&approval.validator)
            || approval.old_registry_root != registry_root
            || approval.proposal_slot != proposal_slot
            || approval.expires_at_height < proposal_slot
            || genesis.validator_scheme(&approval.algorithm_id).is_err()
        {
            return Err(permission(
                "Cobalt authority transition approval binding mismatch",
            ));
        }
        verify_registry_signature(
            registry,
            &approval.validator,
            &approval.algorithm_id,
            &cobalt_authority_transition_approval_signing_bytes(transition, approval)?,
            &approval.signature_hex,
            COBALT_AUTHORITY_TRANSITION_SIGNATURE_CONTEXT_V1,
            "Cobalt authority transition approval",
        )?;
    }
    verify_authority_witness(genesis, governance, transition)
}

pub fn verify_unsigned_cobalt_authority_transition(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
) -> io::Result<()> {
    if !transition.approvals.is_empty() {
        return Err(permission(
            "unsigned Cobalt authority transition must not contain approvals",
        ));
    }
    verify_cobalt_authority_transition_binding(
        genesis,
        governance,
        registry,
        transition,
        transition.activation_height,
    )?;
    verify_authority_witness(genesis, governance, transition)
}

pub fn build_unsigned_cobalt_authority_transition(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    activation_height: u64,
    requested_cobalt_lock_hash: Option<String>,
    requested_trust_graph_root: Option<String>,
) -> io::Result<postfiat_types::CobaltGovernanceAuthorityTransitionV1> {
    verify_cobalt_authority_history(genesis, governance)?;
    let validators = active_validator_ids(governance)?;
    let registry_root = validator_registry_root(registry, &validators)?;
    let approval_quorum =
        bft_quorum_threshold(validators.len()).map_err(|error| invalid(error.to_string()))?;
    let previous = governance.cobalt_authority_transitions.last();
    let amendment_sequence = if previous.is_some() {
        highest_cobalt_amendment_sequence(governance)
            .checked_add(1)
            .ok_or_else(|| invalid("Cobalt amendment sequence overflow"))?
    } else {
        1
    };
    let cobalt_protocol_version = previous
        .map(|transition| transition.cobalt_protocol_version)
        .unwrap_or(genesis.protocol_version)
        .checked_add(1)
        .ok_or_else(|| invalid("Cobalt protocol version overflow"))?;
    let (to_authority_mode, transition_kind, cobalt_lock_hash, trust_graph_root) =
        match governance.authority_mode {
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION => (
                postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED,
                postfiat_types::COBALT_AUTHORITY_TRANSITION_ACTIVATE,
                requested_cobalt_lock_hash.ok_or_else(|| {
                    invalid("Cobalt activation requires the decided Cobalt lock hash")
                })?,
                requested_trust_graph_root.ok_or_else(|| {
                    invalid("Cobalt activation requires the decided trust graph root")
                })?,
            ),
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED => {
                let progress = current_cobalt_authority_progress(governance)?;
                if requested_cobalt_lock_hash
                    .as_ref()
                    .is_some_and(|value| value != &progress.parent_lock_hash)
                    || requested_trust_graph_root
                        .as_ref()
                        .is_some_and(|value| value != &progress.trust_graph_root)
                {
                    return Err(permission(
                        "Cobalt rollback inputs do not match the current authority lock",
                    ));
                }
                (
                    postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION,
                    postfiat_types::COBALT_AUTHORITY_TRANSITION_ROLLBACK,
                    progress.parent_lock_hash,
                    progress.trust_graph_root,
                )
            }
            _ => return Err(permission("unsupported governance authority mode")),
        };
    let mut transition = postfiat_types::CobaltGovernanceAuthorityTransitionV1 {
        cobalt_safety_witness: None,
        schema: postfiat_types::COBALT_AUTHORITY_TRANSITION_SCHEMA_V1.to_string(),
        transition_id: String::new(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        from_authority_mode: governance.authority_mode,
        to_authority_mode,
        transition_kind: transition_kind.to_string(),
        previous_transition_id: previous.map(|transition| transition.transition_id.clone()),
        old_registry_root: registry_root.clone(),
        cobalt_lock_hash,
        trust_graph_root,
        cobalt_registry_root: registry_root,
        amendment_sequence,
        activation_height,
        cobalt_protocol_version,
        authority_scope: postfiat_types::COBALT_AUTHORITY_SCOPE_VALIDATOR_TRUST_V1.to_string(),
        validators,
        approval_quorum,
        approvals: Vec::new(),
    };
    transition.cobalt_safety_witness = Some(authority_witness(
        genesis,
        governance,
        &transition,
        COBALT_CHALLENGE_STATE_CLEARED,
    )?);
    transition.transition_id = cobalt_authority_transition_id(&transition)?;
    verify_unsigned_cobalt_authority_transition(genesis, governance, registry, &transition)?;
    Ok(transition)
}

fn verify_cobalt_authority_transition_binding(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
    proposal_slot: u64,
) -> io::Result<(Vec<String>, String, usize)> {
    if transition.schema != postfiat_types::COBALT_AUTHORITY_TRANSITION_SCHEMA_V1
        || transition.chain_id != genesis.chain_id
        || transition.genesis_hash != genesis_hash(genesis)
        || transition.authority_scope != postfiat_types::COBALT_AUTHORITY_SCOPE_VALIDATOR_TRUST_V1
    {
        return Err(permission("Cobalt authority transition domain mismatch"));
    }
    if transition.activation_height == 0 || transition.activation_height != proposal_slot {
        return Err(permission(
            "Cobalt authority transition must be ordered at its exact activation height",
        ));
    }
    if transition.amendment_sequence == 0 || transition.cobalt_protocol_version == 0 {
        return Err(permission(
            "Cobalt authority transition sequence and protocol version must be nonzero",
        ));
    }
    validate_digest("Cobalt transition id", &transition.transition_id)?;
    validate_digest("Cobalt old registry root", &transition.old_registry_root)?;
    validate_digest("Cobalt lock hash", &transition.cobalt_lock_hash)?;
    validate_digest("Cobalt trust graph root", &transition.trust_graph_root)?;
    validate_digest("Cobalt registry root", &transition.cobalt_registry_root)?;
    if let Some(previous_transition_id) = &transition.previous_transition_id {
        validate_digest("Cobalt previous transition id", previous_transition_id)?;
    }

    let validators = active_validator_ids(governance)?;
    let registry_root = validator_registry_root(registry, &validators)?;
    let expected_quorum =
        bft_quorum_threshold(validators.len()).map_err(|error| invalid(error.to_string()))?;
    if transition.validators != validators
        || transition.old_registry_root != registry_root
        || transition.cobalt_registry_root != registry_root
        || transition.approval_quorum != expected_quorum
    {
        return Err(permission(
            "Cobalt authority transition does not bind the active validator registry",
        ));
    }

    verify_transition_direction(governance, transition)?;
    if crate::execution_actions::pending_validator_registry_update(governance, proposal_slot)
        .is_some()
    {
        return Err(permission(
            "Cobalt authority transition cannot cross a pending registry update",
        ));
    }
    let expected_id = cobalt_authority_transition_id(transition)?;
    if transition.transition_id != expected_id {
        return Err(permission("Cobalt authority transition id mismatch"));
    }
    Ok((validators, registry_root, expected_quorum))
}

pub(super) fn prior_decision(
    governance: &GovernanceState,
) -> io::Result<Option<postfiat_consensus_cobalt::DabcRatifiedAmendment>> {
    let last = governance
        .validator_registry_updates
        .iter()
        .rev()
        .find(|u| !u.cobalt_authorizations.is_empty());
    let handover = governance
        .decision_history_v1
        .as_ref()
        .and_then(|d| d.handover.as_ref());
    let cert = if handover.is_some()
        && last.is_none_or(|u| {
            governance
                .cobalt_authority_transitions
                .last()
                .is_some_and(|t| t.activation_height > u.activation_height)
        }) {
        handover
    } else {
        last.map(|u| {
            u.cobalt_decision_certificate.as_ref().ok_or_else(|| {
                invalid("stored Cobalt validator update has no decision certificate")
            })
        })
        .transpose()?
    };
    cert.map(crate::cobalt_authority_certificate::cobalt_decision_ratification)
        .transpose()
}

pub fn verify_cobalt_validator_trust_update(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
    proposal_slot: u64,
) -> io::Result<()> {
    verify_bound_update(genesis, governance, registry, update, proposal_slot, None)
}

pub(super) fn verify_bound_update(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
    proposal_slot: u64,
    profile_payload: Option<&str>,
) -> io::Result<()> {
    let domain = cobalt_domain(genesis);
    verify_cobalt_validator_registry_update(&domain, update)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if !update.signed_authorizations.is_empty() {
        return Err(permission(
            "old-rule signed authorizations are forbidden after Cobalt activation",
        ));
    }
    if update.activation_height != proposal_slot {
        return Err(permission(
            "Cobalt validator trust update must be ordered at its exact activation height",
        ));
    }

    let validators = active_validator_ids(governance)?;
    let registry_root = validator_registry_root(registry, &validators)?;
    let quorum =
        bft_quorum_threshold(validators.len()).map_err(|error| invalid(error.to_string()))?;
    if update.validators != validators
        || validator_registry_update_previous_validators(update) != validators
        || update.previous_registry_root != registry_root
        || update.quorum != quorum
    {
        return Err(permission(
            "Cobalt validator trust update does not bind the current active registry",
        ));
    }

    let progress = current_cobalt_authority_progress(governance)?;
    let decision_certificate = update.cobalt_decision_certificate.as_ref().ok_or_else(|| {
        permission("Cobalt validator update requires a protocol decision certificate")
    })?;
    let witness = update
        .cobalt_safety_witness
        .as_ref()
        .ok_or_else(|| permission("Cobalt validator update requires a safety witness"))?;
    if update.previous_trust_graph_root.as_ref() != Some(&progress.trust_graph_root)
        || update.new_trust_graph_root.is_none()
        || update.trust_graph_transition_id.is_none()
    {
        return Err(permission(
            "Cobalt validator update does not extend the active trust graph",
        ));
    }
    if update_witness(
        &domain,
        governance,
        registry,
        update,
        &witness.challenge_state,
    )? != *witness
    {
        return Err(permission("Cobalt safety witness digest mismatch"));
    }
    let expected_payload_hash = match profile_payload {
        Some(hash) => hash.to_owned(),
        None => crate::cobalt_authority_certificate::cobalt_validator_update_payload_hash(update)?,
    };
    let previous_ratification = prior_decision(governance)?;
    let expected_round = crate::cobalt_authority_certificate::next_cobalt_decision_round(
        proposal_slot,
        previous_ratification.as_ref(),
    )?;
    crate::cobalt_authority_certificate::verify_cobalt_validator_update_decision_certificate(
        decision_certificate,
        &domain,
        registry,
        &validators,
        &registry_root,
        &progress.trust_graph_root,
        &expected_payload_hash,
        expected_round,
        proposal_slot,
        previous_ratification.as_ref(),
    )?;

    let expected_sequence = progress
        .amendment_sequence
        .checked_add(1)
        .ok_or_else(|| invalid("Cobalt amendment sequence overflow"))?;
    if update.cobalt_authorizations.len() != update.support.len()
        || update.cobalt_authorizations.len() != update.votes.len()
        || update.cobalt_authorizations.len() < quorum
    {
        return Err(permission(
            "Cobalt validator update requires one signed authorization for every support vote",
        ));
    }
    let mut previous_validator: Option<&str> = None;
    for ((authorization, support), vote) in update
        .cobalt_authorizations
        .iter()
        .zip(&update.support)
        .zip(&update.votes)
    {
        if previous_validator.is_some_and(|previous| previous >= authorization.validator.as_str()) {
            return Err(permission(
                "Cobalt validator update authorizations must be sorted unique",
            ));
        }
        previous_validator = Some(authorization.validator.as_str());
        if authorization.schema
            != postfiat_types::SIGNED_COBALT_VALIDATOR_UPDATE_AUTHORIZATION_SCHEMA_V1
            || authorization.validator != *support
            || authorization.validator != vote.validator
            || !vote.accept
            || !validators.contains(&authorization.validator)
            || authorization.authority_transition_id != progress.transition_id
            || authorization.parent_cobalt_lock_hash != progress.parent_lock_hash
            || authorization.amendment_sequence != expected_sequence
            || authorization.proposal_slot != proposal_slot
            || authorization.expires_at_height < proposal_slot
            || genesis
                .validator_scheme(&authorization.algorithm_id)
                .is_err()
        {
            return Err(permission(
                "Cobalt validator update authorization binding mismatch",
            ));
        }
        verify_registry_signature(
            registry,
            &authorization.validator,
            &authorization.algorithm_id,
            &cobalt_validator_update_authorization_signing_bytes(update, authorization)?,
            &authorization.signature_hex,
            COBALT_VALIDATOR_UPDATE_SIGNATURE_CONTEXT_V1,
            "Cobalt validator update authorization",
        )?;
    }
    Ok(())
}

pub fn verify_cobalt_authority_history(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> io::Result<()> {
    if governance.cobalt_authority_transitions.is_empty() {
        if governance.authority_mode == postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED {
            return Err(invalid(
                "Cobalt authority mode has no versioned handoff record",
            ));
        }
        if governance.validator_registry_updates.iter().any(|update| {
            !update.cobalt_authorizations.is_empty()
                || update.cobalt_decision_certificate.is_some()
                || update.cobalt_safety_witness.is_some()
        }) {
            return Err(invalid(
                "Cobalt-authorized validator update predates the authority handoff",
            ));
        }
        return Ok(());
    }

    if governance.validator_registry_updates.iter().any(|update| {
        !update.cobalt_authorizations.is_empty() && update.cobalt_decision_certificate.is_none()
    }) {
        return Err(invalid(
            "stored Cobalt validator update has no protocol decision certificate",
        ));
    }

    let mut previous: Option<&postfiat_types::CobaltGovernanceAuthorityTransitionV1> = None;
    let mut progress_by_transition = BTreeMap::<String, CobaltAuthorityProgress>::new();
    let mut ordered_sequences = Vec::<(u64, u64)>::new();
    for transition in &governance.cobalt_authority_transitions {
        if transition.schema != postfiat_types::COBALT_AUTHORITY_TRANSITION_SCHEMA_V1
            || transition.chain_id != genesis.chain_id
            || transition.genesis_hash != genesis_hash(genesis)
            || transition.authority_scope
                != postfiat_types::COBALT_AUTHORITY_SCOPE_VALIDATOR_TRUST_V1
            || transition.transition_id != cobalt_authority_transition_id(transition)?
        {
            return Err(invalid("stored Cobalt authority transition is invalid"));
        }
        validate_transition_modes(transition).map_err(invalid)?;
        validate_digest("stored Cobalt transition id", &transition.transition_id)?;
        validate_digest("stored Cobalt lock", &transition.cobalt_lock_hash)?;
        validate_digest(
            "stored Cobalt trust graph root",
            &transition.trust_graph_root,
        )?;
        validate_digest(
            "stored Cobalt registry root",
            &transition.cobalt_registry_root,
        )?;
        if transition.amendment_sequence == 0
            || transition.activation_height == 0
            || transition.cobalt_protocol_version == 0
        {
            return Err(invalid(
                "stored Cobalt transition has a zero version boundary",
            ));
        }
        match previous {
            None => {
                if transition.previous_transition_id.is_some()
                    || transition.from_authority_mode
                        != postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION
                {
                    return Err(invalid(
                        "stored first Cobalt transition is not an activation",
                    ));
                }
            }
            Some(prior) => {
                if transition.previous_transition_id.as_deref()
                    != Some(prior.transition_id.as_str())
                    || transition.from_authority_mode != prior.to_authority_mode
                    || transition.activation_height <= prior.activation_height
                    || transition.cobalt_protocol_version <= prior.cobalt_protocol_version
                {
                    return Err(invalid(
                        "stored Cobalt authority transition history is not forward-moving",
                    ));
                }
            }
        }
        if progress_by_transition
            .insert(
                transition.transition_id.clone(),
                CobaltAuthorityProgress {
                    transition_id: transition.transition_id.clone(),
                    parent_lock_hash: transition.cobalt_lock_hash.clone(),
                    trust_graph_root: transition.trust_graph_root.clone(),
                    amendment_sequence: transition.amendment_sequence,
                },
            )
            .is_some()
        {
            return Err(invalid("duplicate stored Cobalt authority transition"));
        }
        ordered_sequences.push((transition.activation_height, transition.amendment_sequence));
        previous = Some(transition);
    }

    for update in &governance.validator_registry_updates {
        let Some(first) = update.cobalt_authorizations.first() else {
            continue;
        };
        if !update.signed_authorizations.is_empty() {
            return Err(invalid(
                "stored validator update mixes Foundation and Cobalt authorization",
            ));
        }
        let progress = progress_by_transition
            .get_mut(&first.authority_transition_id)
            .ok_or_else(|| invalid("stored Cobalt update references an unknown handoff"))?;
        let expected_sequence = progress
            .amendment_sequence
            .checked_add(1)
            .ok_or_else(|| invalid("stored Cobalt sequence overflow"))?;
        if first.parent_cobalt_lock_hash != progress.parent_lock_hash
            || first.amendment_sequence != expected_sequence
            || first.proposal_slot != update.activation_height
            || update.previous_trust_graph_root.as_deref() != Some(&progress.trust_graph_root)
            || update.new_trust_graph_root.is_none()
            || update.cobalt_authorizations.iter().any(|authorization| {
                authorization.schema
                    != postfiat_types::SIGNED_COBALT_VALIDATOR_UPDATE_AUTHORIZATION_SCHEMA_V1
                    || authorization.authority_transition_id != progress.transition_id
                    || authorization.parent_cobalt_lock_hash != progress.parent_lock_hash
                    || authorization.amendment_sequence != expected_sequence
                    || authorization.proposal_slot != update.activation_height
            })
        {
            return Err(invalid(
                "stored Cobalt validator update does not extend its handoff lock",
            ));
        }
        progress.parent_lock_hash = update.update_id.clone();
        progress.trust_graph_root = update
            .new_trust_graph_root
            .clone()
            .ok_or_else(|| invalid("stored Cobalt update has no new trust graph root"))?;
        progress.amendment_sequence = expected_sequence;
        ordered_sequences.push((update.activation_height, expected_sequence));
    }

    ordered_sequences.sort_unstable();
    for pair in ordered_sequences.windows(2) {
        if pair[0].0 >= pair[1].0 || pair[0].1 >= pair[1].1 {
            return Err(invalid(
                "stored Cobalt authority events are not strictly forward-moving",
            ));
        }
    }

    for (index, transition) in governance
        .cobalt_authority_transitions
        .iter()
        .enumerate()
        .skip(1)
    {
        let prior = &governance.cobalt_authority_transitions[index - 1];
        if transition.from_authority_mode
            == postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
        {
            let progress = progress_by_transition
                .get(&prior.transition_id)
                .ok_or_else(|| invalid("stored Cobalt rollback parent is missing"))?;
            if transition.cobalt_lock_hash != progress.parent_lock_hash
                || transition.trust_graph_root != progress.trust_graph_root
            {
                return Err(invalid(
                    "stored Cobalt rollback does not bind the prior authority lock",
                ));
            }
        }
    }

    if governance.authority_mode
        != governance
            .cobalt_authority_transitions
            .last()
            .expect("nonempty transition history checked")
            .to_authority_mode
    {
        return Err(invalid(
            "governance authority mode does not match its transition history",
        ));
    }
    Ok(())
}

pub(super) fn apply_cobalt_authority_transition(
    governance: &mut GovernanceState,
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
    block_height: u64,
) -> Result<(), String> {
    if transition.activation_height != block_height {
        return Err("Cobalt authority transition activation height mismatch".to_string());
    }
    if governance
        .cobalt_authority_transitions
        .iter()
        .any(|existing| existing.transition_id == transition.transition_id)
    {
        return Err("Cobalt authority transition replay rejected".to_string());
    }
    if governance.authority_mode != transition.from_authority_mode {
        return Err("Cobalt authority transition source mode mismatch".to_string());
    }
    let previous = governance.cobalt_authority_transitions.last();
    if transition.previous_transition_id.as_deref()
        != previous.map(|existing| existing.transition_id.as_str())
    {
        return Err("Cobalt authority transition parent mismatch".to_string());
    }
    if let Some(previous) = previous {
        let minimum_sequence = highest_cobalt_amendment_sequence(governance)
            .checked_add(1)
            .ok_or_else(|| "Cobalt amendment sequence overflow".to_string())?;
        if transition.activation_height <= previous.activation_height
            || transition.cobalt_protocol_version <= previous.cobalt_protocol_version
            || transition.amendment_sequence != minimum_sequence
        {
            return Err("Cobalt authority transition is not forward-moving".to_string());
        }
    }
    validate_transition_modes(transition)?;
    governance
        .cobalt_authority_transitions
        .push(transition.clone());
    governance.authority_mode = transition.to_authority_mode;
    Ok(())
}

fn verify_transition_direction(
    governance: &GovernanceState,
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
) -> io::Result<()> {
    if transition.from_authority_mode != governance.authority_mode {
        return Err(permission(
            "Cobalt authority transition source mode mismatch",
        ));
    }
    validate_transition_modes(transition).map_err(permission)?;
    let previous = governance.cobalt_authority_transitions.last();
    if transition.previous_transition_id.as_deref()
        != previous.map(|existing| existing.transition_id.as_str())
    {
        return Err(permission("Cobalt authority transition parent mismatch"));
    }
    match previous {
        None => {
            if transition.from_authority_mode
                != postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION
                || transition.to_authority_mode
                    != postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
            {
                return Err(permission(
                    "first Cobalt authority transition must activate from Foundation",
                ));
            }
        }
        Some(previous) => {
            let expected_sequence = highest_cobalt_amendment_sequence(governance)
                .checked_add(1)
                .ok_or_else(|| invalid("Cobalt amendment sequence overflow"))?;
            if transition.activation_height <= previous.activation_height
                || transition.cobalt_protocol_version <= previous.cobalt_protocol_version
                || transition.amendment_sequence != expected_sequence
            {
                return Err(permission(
                    "Cobalt authority transition must move height, sequence, and protocol version forward",
                ));
            }
            if transition.from_authority_mode
                == postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
            {
                let progress = current_cobalt_authority_progress(governance)?;
                if transition.cobalt_lock_hash != progress.parent_lock_hash
                    || transition.trust_graph_root != progress.trust_graph_root
                {
                    return Err(permission(
                        "Cobalt rollback must bind the exact current lock and trust graph",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn validate_transition_modes(
    transition: &postfiat_types::CobaltGovernanceAuthorityTransitionV1,
) -> Result<(), String> {
    match (
        transition.from_authority_mode,
        transition.to_authority_mode,
        transition.transition_kind.as_str(),
    ) {
        (
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION,
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED,
            postfiat_types::COBALT_AUTHORITY_TRANSITION_ACTIVATE,
        )
        | (
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED,
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION,
            postfiat_types::COBALT_AUTHORITY_TRANSITION_ROLLBACK,
        ) => Ok(()),
        _ => Err("Cobalt authority transition mode and kind mismatch".to_string()),
    }
}

fn current_cobalt_authority_progress(
    governance: &GovernanceState,
) -> io::Result<CobaltAuthorityProgress> {
    let transition = governance
        .cobalt_authority_transitions
        .last()
        .ok_or_else(|| invalid("Cobalt authority mode has no transition record"))?;
    let mut progress = CobaltAuthorityProgress {
        transition_id: transition.transition_id.clone(),
        parent_lock_hash: transition.cobalt_lock_hash.clone(),
        trust_graph_root: transition.trust_graph_root.clone(),
        amendment_sequence: transition.amendment_sequence,
    };
    for update in &governance.validator_registry_updates {
        let Some(first) = update.cobalt_authorizations.first() else {
            continue;
        };
        if first.authority_transition_id != progress.transition_id {
            continue;
        }
        let expected_sequence = progress
            .amendment_sequence
            .checked_add(1)
            .ok_or_else(|| invalid("Cobalt amendment sequence overflow"))?;
        if first.amendment_sequence != expected_sequence
            || first.parent_cobalt_lock_hash != progress.parent_lock_hash
            || update.cobalt_authorizations.iter().any(|authorization| {
                authorization.authority_transition_id != progress.transition_id
                    || authorization.parent_cobalt_lock_hash != progress.parent_lock_hash
                    || authorization.amendment_sequence != expected_sequence
            })
        {
            return Err(invalid(
                "stored Cobalt validator update does not extend the authority lock",
            ));
        }
        progress.parent_lock_hash = update.update_id.clone();
        progress.trust_graph_root = update
            .new_trust_graph_root
            .clone()
            .ok_or_else(|| invalid("stored Cobalt update has no new trust graph root"))?;
        progress.amendment_sequence = expected_sequence;
    }
    Ok(progress)
}

fn highest_cobalt_amendment_sequence(governance: &GovernanceState) -> u64 {
    governance
        .cobalt_authority_transitions
        .iter()
        .map(|transition| transition.amendment_sequence)
        .chain(
            governance
                .validator_registry_updates
                .iter()
                .flat_map(|update| update.cobalt_authorizations.first())
                .map(|authorization| authorization.amendment_sequence),
        )
        .max()
        .unwrap_or(0)
}

fn verify_registry_signature(
    registry: &ValidatorRegistry,
    validator: &str,
    algorithm_id: &str,
    message: &[u8],
    signature_hex: &str,
    context: &[u8],
    label: &str,
) -> io::Result<()> {
    let record = validator_registry_record(registry, validator)?;
    if record.algorithm_id != algorithm_id {
        return Err(permission(format!("{label} key algorithm mismatch")));
    }
    let scheme =
        postfiat_types::validator_profile::signer_scheme(algorithm_id).map_err(permission)?;
    let public_key = hex_to_bytes(&record.public_key_hex).map_err(invalid_data)?;
    let signature = hex_to_bytes(signature_hex).map_err(invalid_data)?;
    if postfiat_crypto_provider::signature::verify(
        scheme,
        &public_key,
        context,
        message,
        &signature,
    )
    .is_err()
    {
        return Err(permission(format!("{label} signature verification failed")));
    }
    Ok(())
}

pub(super) fn governance_batch_action_count(batch: &GovernanceActionBatch) -> usize {
    batch.account_policy_action_count()
        + batch.amendments.len()
        + usize::from(batch.validator_change.is_some())
        + batch.validator_registry_updates.len()
        + batch.cobalt_authority_transitions.len()
        + batch.governance_agent_dry_runs.len()
        + batch.fastswap_bootstraps.len()
        + batch.fastpay_recovery_bootstraps.len()
        + batch.vault_bridge_route_profile_activations.len()
        + batch.storage_commitment_activations.len()
        + batch.storage_commitment_cancellations.len()
}

/// Number of receipts emitted by `apply_governance_action_batch` on a chain
/// without a root-key profile: mirrors `execution_actions.rs`, where
/// authorization amendments paired with a storage-commitment activation or
/// cancellation are skipped in the amendment loop so the paired record emits
/// one literal receipt.
pub(super) fn governance_batch_expected_receipt_count(batch: &GovernanceActionBatch) -> usize {
    if batch.validator_change.is_some()
        || crate::policy::disables(batch)
        || crate::policy::dismissal(batch)
        || crate::policy::bridge_control(batch).is_some()
    {
        return 1;
    }
    let paired_auth_ids: std::collections::HashSet<&str> = batch
        .storage_commitment_activations
        .iter()
        .map(|record| record.authorization_amendment_id.as_str())
        .chain(
            batch
                .storage_commitment_cancellations
                .iter()
                .map(|record| record.authorization_amendment_id.as_str()),
        )
        .collect();
    let standalone_amendments = batch
        .amendments
        .iter()
        .filter(|amendment| !paired_auth_ids.contains(amendment.amendment_id.as_str()))
        .count();
    batch.account_policy_action_count()
        + standalone_amendments
        + batch.validator_registry_updates.len()
        + batch.cobalt_authority_transitions.len()
        + batch.governance_agent_dry_runs.len()
        + batch.fastswap_bootstraps.len()
        + batch.fastpay_recovery_bootstraps.len()
        + batch.vault_bridge_route_profile_activations.len()
        + batch.storage_commitment_activations.len()
        + batch.storage_commitment_cancellations.len()
}

fn validate_digest(label: &str, value: &str) -> io::Result<()> {
    validate_lower_hex_len(label, value, 96).map_err(invalid)
}

fn permission(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message.into())
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
pub(super) use tests::signed_exit_rotation;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cobalt_shadow::{
        assemble_protocol_transcript_at_activation_height_extending,
        build_registry_binding_manifest, CobaltShadowIdentity, CobaltShadowLimits,
        CobaltShadowRegistryBinding, CobaltShadowService,
    };
    use postfiat_consensus_cobalt::{
        trust_graph_transition_id, TrustGraphTransition, VALIDATOR_REGISTRY_OP_ROTATE_KEY,
    };
    use postfiat_types::{
        CobaltGovernanceAuthorityTransitionV1, CobaltValidatorUpdateDecisionCertificateV1,
        SignedCobaltAuthorityTransitionApprovalV1, SignedCobaltValidatorUpdateAuthorizationV1,
        ValidatorRegistryEntry, COBALT_VALIDATOR_UPDATE_DECISION_CERTIFICATE_SCHEMA_V1,
    };
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_FIXTURE_ROOT: AtomicU64 = AtomicU64::new(0);

    struct Fixture {
        genesis: Genesis,
        governance: GovernanceState,
        registry: ValidatorRegistry,
        keys: Vec<MlDsa65KeyPair>,
        validators: Vec<String>,
        registry_root: String,
        cobalt_root: PathBuf,
        cobalt_binding: CobaltShadowRegistryBinding,
    }

    fn fixture_with_validator_count(validator_count: usize) -> Fixture {
        let validator_count_u32 = u32::try_from(validator_count).expect("validator count fits u32");
        let genesis =
            Genesis::new_with_validator_count("postfiat-cobalt-handoff-test", validator_count_u32);
        fixture_for_genesis(genesis)
    }

    fn fixture_for_genesis(genesis: Genesis) -> Fixture {
        let validator_count_u32 = genesis.validator_count;
        let validator_count = validator_count_u32 as usize;
        let mut validators = (0..validator_count)
            .map(|index| format!("validator-{index}"))
            .collect::<Vec<_>>();
        validators.sort();
        let keys = (0..validator_count)
            .map(|index| ml_dsa_65_keygen_from_seed(&[index as u8 + 41; 32]))
            .collect::<Vec<_>>();
        let registry = ValidatorRegistry {
            validators: validators
                .iter()
                .zip(&keys)
                .map(|(node_id, key)| ValidatorRegistryRecord {
                    node_id: node_id.clone(),
                    algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                    public_key_hex: bytes_to_hex(&key.public_key),
                })
                .collect(),
        };
        let governance = GovernanceState::new(validator_count_u32);
        let registry_root = validator_registry_root(&registry, &validators).expect("registry root");
        let cobalt_root = fixture_root();
        let mut services = validators
            .iter()
            .map(|validator| {
                CobaltShadowService::initialize(
                    cobalt_root.join(validator),
                    CobaltShadowIdentity {
                        node_id: validator.clone(),
                        chain_id: genesis.chain_id.clone(),
                        genesis_hash: genesis_hash(&genesis),
                        protocol_version: genesis.protocol_version,
                    },
                    CobaltShadowLimits::default(),
                )
                .expect("initialize Cobalt signer")
            })
            .collect::<Vec<_>>();
        let validator_bindings = services
            .iter()
            .zip(validators.iter().zip(&keys))
            .map(|(service, (validator, key))| {
                let key_path = cobalt_root.join(format!("{validator}.validator-keys.json"));
                crate::write_validator_key_file(
                    &key_path,
                    &ValidatorKeyFile {
                        validators: vec![ValidatorKeyRecord {
                            node_id: validator.clone(),
                            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                            public_key_hex: bytes_to_hex(&key.public_key),
                            private_key_hex: bytes_to_hex(&key.private_key),
                        }],
                    },
                )
                .expect("write validator key");
                service
                    .create_validator_binding(registry_root.clone(), &key_path)
                    .expect("create Cobalt key binding")
            })
            .collect::<Vec<_>>();
        let mut cobalt_binding = build_registry_binding_manifest(
            registry_root.clone(),
            registry.clone(),
            validator_bindings,
            bft_quorum_threshold(validators.len()).expect("quorum"),
            10,
        )
        .expect("build Cobalt registry binding");
        cobalt_binding.trust_graph = cobalt_successor_graph(
            &cobalt_domain(&genesis),
            &registry_root,
            &validators,
            10,
            None,
        )
        .expect("activation graph");
        for service in &mut services {
            service
                .bind_registry_manifest(&cobalt_binding)
                .expect("bind Cobalt registry");
        }
        Fixture {
            genesis,
            governance,
            registry,
            keys,
            validators,
            registry_root,
            cobalt_root,
            cobalt_binding,
        }
    }

    fn fixture() -> Fixture {
        fixture_with_validator_count(4)
    }

    /// libtest runs this module's tests on threads of one process, so the pid is
    /// shared and two fixtures can read the same clock nanoseconds; the counter
    /// keeps every root distinct within the process.
    fn fixture_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "postfiat-cobalt-authority-certificate-{}-{nonce}-{}",
            std::process::id(),
            NEXT_FIXTURE_ROOT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn fixture_roots_are_unique_within_one_process() {
        const THREADS: usize = 16;
        const ROUNDS: usize = 200;
        let mut roots = std::collections::BTreeSet::new();
        for _ in 0..ROUNDS {
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
            let handles = (0..THREADS)
                .map(|_| {
                    let barrier = barrier.clone();
                    std::thread::spawn(move || {
                        barrier.wait();
                        fixture_root()
                    })
                })
                .collect::<Vec<_>>();
            for handle in handles {
                let root = handle.join().expect("fixture root thread");
                assert!(
                    roots.insert(root.clone()),
                    "duplicate fixture root {}",
                    root.display()
                );
            }
        }
        assert_eq!(roots.len(), THREADS * ROUNDS);
    }

    fn signed_transition(
        fixture: &Fixture,
        governance: &GovernanceState,
        height: u64,
        protocol_version: u32,
        lock_hash: String,
        graph_root: String,
    ) -> CobaltGovernanceAuthorityTransitionV1 {
        let from = governance.authority_mode;
        let (to, kind) = if from == postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION {
            (
                postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED,
                postfiat_types::COBALT_AUTHORITY_TRANSITION_ACTIVATE,
            )
        } else {
            (
                postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION,
                postfiat_types::COBALT_AUTHORITY_TRANSITION_ROLLBACK,
            )
        };
        let sequence = if governance.cobalt_authority_transitions.is_empty() {
            7
        } else {
            highest_cobalt_amendment_sequence(governance) + 1
        };
        let mut transition = CobaltGovernanceAuthorityTransitionV1 {
            cobalt_safety_witness: None,
            schema: postfiat_types::COBALT_AUTHORITY_TRANSITION_SCHEMA_V1.to_string(),
            transition_id: String::new(),
            chain_id: fixture.genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&fixture.genesis),
            from_authority_mode: from,
            to_authority_mode: to,
            transition_kind: kind.to_string(),
            previous_transition_id: governance
                .cobalt_authority_transitions
                .last()
                .map(|previous| previous.transition_id.clone()),
            old_registry_root: fixture.registry_root.clone(),
            cobalt_lock_hash: lock_hash,
            trust_graph_root: graph_root,
            cobalt_registry_root: fixture.registry_root.clone(),
            amendment_sequence: sequence,
            activation_height: height,
            cobalt_protocol_version: protocol_version,
            authority_scope: postfiat_types::COBALT_AUTHORITY_SCOPE_VALIDATOR_TRUST_V1.to_string(),
            validators: fixture.validators.clone(),
            approval_quorum: bft_quorum_threshold(fixture.validators.len()).expect("quorum"),
            approvals: Vec::new(),
        };
        transition.cobalt_safety_witness = Some(
            authority_witness(
                &fixture.genesis,
                governance,
                &transition,
                COBALT_CHALLENGE_STATE_CLEARED,
            )
            .expect("authority witness"),
        );
        approve_transition(fixture, transition)
    }

    fn approve_transition(
        fixture: &Fixture,
        mut transition: CobaltGovernanceAuthorityTransitionV1,
    ) -> CobaltGovernanceAuthorityTransitionV1 {
        let height = transition.activation_height;
        transition.transition_id = cobalt_authority_transition_id(&transition).expect("id");
        transition.approvals = fixture
            .validators
            .iter()
            .zip(&fixture.keys)
            .take(transition.approval_quorum)
            .map(|(validator, key)| {
                let mut approval = SignedCobaltAuthorityTransitionApprovalV1 {
                    schema: postfiat_types::SIGNED_COBALT_AUTHORITY_TRANSITION_APPROVAL_SCHEMA_V1
                        .to_string(),
                    validator: validator.clone(),
                    old_registry_root: fixture.registry_root.clone(),
                    proposal_slot: height,
                    expires_at_height: height + 10,
                    algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                    signature_hex: String::new(),
                };
                approval.signature_hex = bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &key.private_key,
                        &cobalt_authority_transition_approval_signing_bytes(&transition, &approval)
                            .expect("signing bytes"),
                        COBALT_AUTHORITY_TRANSITION_SIGNATURE_CONTEXT_V1,
                    )
                    .expect("signature"),
                );
                approval
            })
            .collect();
        transition
    }

    fn activate(fixture: &Fixture) -> GovernanceState {
        let mut governance = fixture.governance.clone();
        let transition = signed_transition(
            fixture,
            &governance,
            10,
            1,
            "11".repeat(48),
            fixture.cobalt_binding.trust_graph.trust_graph_root.clone(),
        );
        verify_cobalt_authority_transition(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &transition,
            10,
        )
        .expect("transition verifies");
        apply_cobalt_authority_transition(&mut governance, &transition, 10)
            .expect("transition applies");
        governance
    }

    fn rotate_update(
        fixture: &Fixture,
        governance: &GovernanceState,
        height: u64,
    ) -> ValidatorRegistryUpdateRecord {
        let progress = current_cobalt_authority_progress(governance).expect("progress");
        let replacement = ml_dsa_65_keygen_from_seed(&[99; 32]);
        let mut new_registry = fixture.registry.clone();
        new_registry.validators[0].public_key_hex = bytes_to_hex(&replacement.public_key);
        let new_root =
            validator_registry_root(&new_registry, &fixture.validators).expect("new root");
        let new_graph_root = cobalt_successor_graph(
            &cobalt_domain(&fixture.genesis),
            &new_root,
            &fixture.validators,
            height,
            Some(&progress.trust_graph_root),
        )
        .expect("successor graph")
        .trust_graph_root;
        let transition = TrustGraphTransition {
            previous_registry_root: fixture.registry_root.clone(),
            new_registry_root: new_root.clone(),
            previous_trust_graph_root: progress.trust_graph_root.clone(),
            new_trust_graph_root: new_graph_root.clone(),
            activation_height: height,
            transition_id: String::new(),
        };
        let transition_id =
            trust_graph_transition_id(&cobalt_domain(&fixture.genesis), &transition)
                .expect("trust transition id");
        let request = ValidatorRegistryUpdateRequest {
            activation_height: height,
            previous_registry_root: fixture.registry_root.clone(),
            new_registry_root: new_root,
            previous_trust_graph_root: Some(progress.trust_graph_root.clone()),
            new_trust_graph_root: Some(new_graph_root),
            trust_graph_transition_id: Some(transition_id),
            previous_validators: fixture.validators.clone(),
            new_validators: fixture.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: fixture.validators[0].clone(),
            previous_record: Some(ValidatorRegistryEntry {
                node_id: fixture.validators[0].clone(),
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: fixture.registry.validators[0].public_key_hex.clone(),
                active: true,
            }),
            new_record: Some(ValidatorRegistryEntry {
                node_id: fixture.validators[0].clone(),
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: bytes_to_hex(&replacement.public_key),
                active: true,
            }),
        };
        let quorum = bft_quorum_threshold(fixture.validators.len()).expect("quorum");
        let mut update = certify_validator_registry_update(
            &cobalt_domain(&fixture.genesis),
            &EssentialSubsetConfig {
                validators: fixture.validators.clone(),
                quorum,
            },
            request,
            fixture.validators[..quorum].to_vec(),
        )
        .expect("update");
        update.cobalt_safety_witness = Some(
            update_witness(
                &cobalt_domain(&fixture.genesis),
                governance,
                &fixture.registry,
                &update,
                COBALT_CHALLENGE_STATE_CLEARED,
            )
            .expect("update witness"),
        );
        update
    }

    fn signed_rotate_update(
        fixture: &Fixture,
        governance: &GovernanceState,
        height: u64,
    ) -> ValidatorRegistryUpdateRecord {
        decide_and_sign(
            fixture,
            governance,
            rotate_update(fixture, governance, height),
        )
    }

    fn decide_and_sign(
        fixture: &Fixture,
        governance: &GovernanceState,
        mut update: ValidatorRegistryUpdateRecord,
    ) -> ValidatorRegistryUpdateRecord {
        let progress = current_cobalt_authority_progress(governance).expect("progress");
        let height = update.activation_height;
        let quorum = update.quorum;
        let payload_hash =
            crate::cobalt_authority_certificate::cobalt_validator_update_payload_hash(&update)
                .expect("Cobalt update payload hash");
        let mut services = fixture
            .validators
            .iter()
            .map(|validator| {
                CobaltShadowService::open(fixture.cobalt_root.join(validator))
                    .expect("open Cobalt signer")
            })
            .collect::<Vec<_>>();
        let previous_ratification = governance
            .validator_registry_updates
            .iter()
            .rev()
            .find(|prior| !prior.cobalt_authorizations.is_empty())
            .map(|prior| {
                crate::cobalt_authority_certificate::cobalt_decision_ratification(
                    prior
                        .cobalt_decision_certificate
                        .as_ref()
                        .expect("stored Cobalt certificate"),
                )
                .expect("stored Cobalt ratification")
            });
        let round = crate::cobalt_authority_certificate::next_cobalt_decision_round(
            height,
            previous_ratification.as_ref(),
        )
        .expect("Cobalt protocol round");
        let proposal = services[0]
            .create_protocol_proposal(&fixture.cobalt_binding, round, payload_hash)
            .expect("create Cobalt proposal");
        let contributions = services
            .iter_mut()
            .map(|service| {
                service
                    .create_protocol_contribution_at_activation_height(
                        &fixture.cobalt_binding,
                        &proposal,
                        height,
                    )
                    .expect("create Cobalt contribution")
            })
            .collect::<Vec<_>>();
        let transcript = assemble_protocol_transcript_at_activation_height_extending(
            &fixture.cobalt_binding,
            proposal,
            contributions,
            previous_ratification.as_ref(),
            height,
        )
        .expect("assemble Cobalt protocol transcript");
        update.cobalt_decision_certificate = Some(
            crate::cobalt_authority_certificate::compact_cobalt_validator_update_decision_certificate(
                CobaltValidatorUpdateDecisionCertificateV1 {
            schema: COBALT_VALIDATOR_UPDATE_DECISION_CERTIFICATE_SCHEMA_V1.to_string(),
            registry_binding: serde_json::to_value(&fixture.cobalt_binding)
                .expect("serialize Cobalt registry binding"),
            protocol_transcript: serde_json::to_value(transcript)
                .expect("serialize Cobalt protocol transcript"),
                },
            )
            .expect("compact Cobalt protocol transcript"),
        );
        let sequence = progress.amendment_sequence + 1;
        update.cobalt_authorizations = fixture
            .validators
            .iter()
            .zip(&fixture.keys)
            .take(quorum)
            .map(|(validator, key)| {
                let mut authorization = SignedCobaltValidatorUpdateAuthorizationV1 {
                    schema: postfiat_types::SIGNED_COBALT_VALIDATOR_UPDATE_AUTHORIZATION_SCHEMA_V1
                        .to_string(),
                    validator: validator.clone(),
                    authority_transition_id: progress.transition_id.clone(),
                    parent_cobalt_lock_hash: progress.parent_lock_hash.clone(),
                    amendment_sequence: sequence,
                    proposal_slot: height,
                    expires_at_height: height + 10,
                    algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                    signature_hex: String::new(),
                };
                authorization.signature_hex = bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &key.private_key,
                        &cobalt_validator_update_authorization_signing_bytes(
                            &update,
                            &authorization,
                        )
                        .expect("signing bytes"),
                        COBALT_VALIDATOR_UPDATE_SIGNATURE_CONTEXT_V1,
                    )
                    .expect("signature"),
                );
                authorization
            })
            .collect();
        update
    }

    /// Give the isolated exit fork its own Cobalt committee and a valid rotation certificate.
    pub(crate) fn signed_exit_rotation(
        genesis: &Genesis,
        governance: &mut GovernanceState,
        height: u64,
    ) -> (
        ValidatorRegistry,
        Vec<MlDsa65KeyPair>,
        GovernanceActionBatch,
    ) {
        let fixture = fixture_for_genesis(genesis.clone());
        let local = activate(&fixture);
        governance.cobalt_authority_transitions = local.cobalt_authority_transitions;
        governance.authority_mode = local.authority_mode;
        governance.validator_registry_updates.clear();
        let update = signed_rotate_update(&fixture, governance, height);
        let batch = build_governance_action_batch(genesis, vec![], vec![update]).unwrap();
        verify_live_signed_governance_batch(genesis, governance, &fixture.registry, &batch, height)
            .expect("valid six-member Cobalt rotation under ordinary signature rules");
        std::fs::remove_dir_all(fixture.cobalt_root).unwrap();
        (fixture.registry, fixture.keys, batch)
    }

    #[test]
    fn burn5_cobalt_authority_rejects_replayed_full_knowledge_checkpoint() {
        use crate::cobalt_authority_certificate::{
            compress_cobalt_protocol_transcript, decompress_cobalt_protocol_transcript,
            verify_cobalt_validator_update_decision_certificate,
        };
        let fixture = fixture();
        let governance = activate(&fixture);
        let first = signed_rotate_update(&fixture, &governance, 11);
        let second = signed_rotate_update(&fixture, &governance, 12);
        let old_transcript = decompress_cobalt_protocol_transcript(
            &first
                .cobalt_decision_certificate
                .as_ref()
                .expect("first certificate")
                .protocol_transcript,
        )
        .expect("first transcript");
        let mut certificate = second
            .cobalt_decision_certificate
            .clone()
            .expect("second certificate");
        let mut transcript =
            decompress_cobalt_protocol_transcript(&certificate.protocol_transcript)
                .expect("second transcript");
        let verify = |certificate: &CobaltValidatorUpdateDecisionCertificateV1| {
            verify_cobalt_validator_update_decision_certificate(
                certificate,
                &cobalt_domain(&fixture.genesis),
                &fixture.registry,
                &fixture.validators,
                &fixture.registry_root,
                &fixture.cobalt_binding.trust_graph.trust_graph_root,
                &crate::cobalt_authority_certificate::cobalt_validator_update_payload_hash(&second)
                    .expect("payload"),
                11,
                12,
                None,
            )
        };
        verify(&certificate).expect("current full-knowledge evidence verifies");
        assert_ne!(old_transcript.ratification, transcript.ratification);
        transcript.full_knowledge_checkpoints = old_transcript.full_knowledge_checkpoints;
        certificate.protocol_transcript = compress_cobalt_protocol_transcript(&transcript)
            .expect("compress valid older checkpoints");
        let result = verify(&certificate);
        std::fs::remove_dir_all(&fixture.cobalt_root).expect("cleanup");
        let error = result.expect_err(
            "an older decision's full-knowledge checkpoint must not authorize this decision",
        );
        assert!(error.to_string().contains("ratification"), "{error}");
    }

    #[test]
    fn burn5_cobalt_authority_bounds_shared_check_expansion() {
        use crate::cobalt_authority_certificate::{
            amplify_cobalt_certificate_for_test, decompress_cobalt_protocol_transcript,
            MAX_COBALT_DECOMPRESSED_VALUE_BYTES,
        };
        let fixture = fixture();
        let governance = activate(&fixture);
        let update = signed_rotate_update(&fixture, &governance, 11);
        let mut certificate = update.cobalt_decision_certificate.expect("certificate");
        decompress_cobalt_protocol_transcript(&certificate.protocol_transcript)
            .expect("normal expansion is accepted");
        // A roughly 2 MiB shared vector would be cloned into sixteen checkpoints.
        amplify_cobalt_certificate_for_test(&mut certificate).expect("bounded compact input");
        assert!(
            certificate.protocol_transcript["decompressed_bytes"]
                .as_u64()
                .expect("compact JSON size")
                < MAX_COBALT_DECOMPRESSED_VALUE_BYTES as u64
        );
        let result = decompress_cobalt_protocol_transcript(&certificate.protocol_transcript);
        std::fs::remove_dir_all(&fixture.cobalt_root).expect("cleanup");
        let error = result.expect_err("expanded data must be bounded before checkpoint cloning");
        assert!(error.to_string().contains("expanded transcript"), "{error}");
    }

    #[test]
    fn burn5_rehearsal_finalizes_valid_update_with_mixed_scope_evidence() {
        let fixture = fixture();
        let governance = activate(&fixture);
        let update = signed_rotate_update(&fixture, &governance, 11);
        let root = &fixture.cobalt_root;
        let manifest_path = root.join("manifest.json");
        let activation_path = root.join("activation.json");
        let update_path = root.join("update.json");
        let authorizations_path = root.join("authorizations.json");
        let output_path = root.join("finalized.json");
        let manifest = serde_json::json!({
            "schema": "postfiat-cobalt-handoff-clone-manifest-v1",
            "source_commit": "a".repeat(40),
            "genesis": fixture.genesis,
            "registry": fixture.registry,
            "registry_root": fixture.registry_root,
            "trust_graph_root": fixture.cobalt_binding.trust_graph.trust_graph_root,
            "cobalt_lock_hash": "11".repeat(48),
            "anchor_height": 9,
            "anchor_genesis_hash": genesis_hash(&fixture.genesis),
            "anchor_block_hash": "44".repeat(48),
            "anchor_state_root": "55".repeat(48),
            "activation_height": 10,
        });
        for (path, value) in [
            (&manifest_path, manifest),
            (
                &activation_path,
                serde_json::json!({"governance": governance}),
            ),
            (
                &update_path,
                serde_json::to_value(&update).expect("update JSON"),
            ),
            (
                &authorizations_path,
                serde_json::to_value(&update.cobalt_authorizations).expect("authorizations JSON"),
            ),
        ] {
            std::fs::write(path, serde_json::to_vec(&value).expect("JSON")).expect("write fixture");
        }
        crate::cobalt_handoff_rehearsal::finalize_update(
            &manifest_path,
            &activation_path,
            &update_path,
            &authorizations_path,
            &output_path,
        )
        .expect("valid rehearsal update finalizes");
        let result: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&output_path).expect("finalization output"))
                .expect("result JSON");
        assert_eq!(result["accepted"], true);
        assert_eq!(result["update_id"], update.update_id);
        assert!(result["mixed_authority_batch_rejected"]
            .as_str()
            .expect("scope evidence")
            .contains("exactly one validator trust update"));
        assert_ne!(
            result["governance_commitment_before"],
            result["governance_commitment_after"]
        );
        let restored: GovernanceState =
            serde_json::from_value(result["governance"].clone()).expect("restored governance");
        verify_cobalt_authority_history(&fixture.genesis, &restored).expect("history");
        assert_eq!(restored.validator_registry_updates, vec![update]);
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn burn5_negative_rehearsal_probes_reject_for_their_own_reasons_with_approvals_present() {
        // CHO-05: the probes used to strip every approval, so each case that
        // reached the approval check could only fail for a missing quorum.
        let fixture = fixture();
        let governance = fixture.governance.clone();
        let lock_hash = "11".repeat(48);
        let transition = signed_transition(
            &fixture,
            &governance,
            10,
            1,
            lock_hash.clone(),
            fixture.cobalt_binding.trust_graph.trust_graph_root.clone(),
        );
        let activated = activate(&fixture);
        let update = signed_rotate_update(&fixture, &activated, 11);
        let report = crate::cobalt_handoff_rehearsal::negative_probe_report(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &transition,
            &update,
            &lock_hash,
            &fixture.validators[0],
        )
        .expect("negative probes with real approvals");
        assert_eq!(report["all_rejected"], true);
        assert_eq!(report["durable_state_unchanged"], true);
        assert_eq!(report["positive_fixture_verified"], true);
        assert_eq!(
            report["approval_count"].as_u64().expect("approval count"),
            transition.approvals.len() as u64
        );
        assert!(report["scope"]
            .as_str()
            .expect("scope")
            .contains("in-memory"));
        let cases = report["cases"].as_object().expect("cases");
        assert_eq!(cases.len(), 6);
        for (case, expected) in [
            ("early", "must be ordered at its exact activation height"),
            ("stale", "approval binding mismatch"),
            ("wrong_root", "does not bind the active validator registry"),
            (
                "self_authorized",
                "does not bind the active validator registry",
            ),
            ("replayed", "replay rejected"),
            (
                "mixed_authority",
                "Cobalt authority mode has no transition record",
            ),
        ] {
            let error = cases[case].as_str().expect("case error");
            assert!(error.contains(expected), "{case}: {error}");
            assert!(
                !error.contains("outside quorum bounds"),
                "{case} rejected only for a missing quorum: {error}"
            );
            assert!(report["expected_reasons"][case].as_str().is_some());
        }

        // A fixture without approvals is refused up front instead of being
        // reported as six independent rejections.
        let mut stripped = transition.clone();
        stripped.approvals.clear();
        let error = crate::cobalt_handoff_rehearsal::negative_probe_report(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &stripped,
            &update,
            &lock_hash,
            &fixture.validators[0],
        )
        .expect_err("stripped approvals must be refused");
        assert!(error.to_string().contains("carries none"), "{error}");

        // A fixture whose approvals do not verify is refused as not positive.
        let mut tampered = transition.clone();
        tampered.approvals[0].signature_hex = "00".repeat(3309);
        let error = crate::cobalt_handoff_rehearsal::negative_probe_report(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &tampered,
            &update,
            &lock_hash,
            &fixture.validators[0],
        )
        .expect_err("tampered positive fixture must be refused");
        assert!(
            error
                .to_string()
                .contains("require a verifying positive signed fixture"),
            "{error}"
        );
        std::fs::remove_dir_all(&fixture.cobalt_root).expect("cleanup");
    }

    #[test]
    fn burn5_negative_rehearsal_probes_each_vary_only_their_declared_binding() {
        // CHO-05 follow-up: `self_authorized` used to remove a validator, set
        // `approval_quorum` to 4 and replace `cobalt_registry_root` at once, so
        // the root or quorum mismatch alone produced the same OR-combined
        // binding rejection and the probe could not show that a
        // candidate-chosen validator set is rejected.
        use crate::cobalt_handoff_rehearsal::{
            negative_probe_candidates, NEGATIVE_PROBE_VARIED_FIELDS,
        };
        let fixture = fixture();
        let governance = fixture.governance.clone();
        let lock_hash = "11".repeat(48);
        let transition = signed_transition(
            &fixture,
            &governance,
            10,
            1,
            lock_hash.clone(),
            fixture.cobalt_binding.trust_graph.trust_graph_root.clone(),
        );
        verify_cobalt_authority_transition(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &transition,
            transition.activation_height,
        )
        .expect("positive signed fixture verifies");
        let positive = serde_json::to_value(&transition).expect("positive json");
        let positive = positive.as_object().expect("positive object");
        let candidates = negative_probe_candidates(&transition).expect("probe candidates");
        assert_eq!(candidates.len(), NEGATIVE_PROBE_VARIED_FIELDS.len());
        for ((case, candidate, slot), (declared_case, declared_fields)) in
            candidates.iter().zip(NEGATIVE_PROBE_VARIED_FIELDS)
        {
            assert_eq!(*case, declared_case);
            assert_eq!(candidate.approvals, transition.approvals, "{case}");
            let value = serde_json::to_value(candidate).expect("candidate json");
            let value = value.as_object().expect("candidate object");
            let mut varied = positive
                .keys()
                .filter(|key| {
                    key.as_str() != "transition_id"
                        && value.get(key.as_str()) != positive.get(key.as_str())
                })
                .map(String::as_str)
                .collect::<Vec<_>>();
            varied.sort_unstable();
            assert_eq!(
                varied, declared_fields,
                "{case} varies exactly its declared binding"
            );
            assert!(
                verify_cobalt_authority_transition(
                    &fixture.genesis,
                    &governance,
                    &fixture.registry,
                    candidate,
                    *slot,
                )
                .is_err(),
                "{case} must reject"
            );
        }

        // The self-authorized candidate differs from the active registry only
        // in its validator set: restoring the active set (and recomputing the
        // id) yields the positive fixture, which verifies. If a root or quorum
        // mismatch were still present, this restored candidate would reject.
        let (_, self_authorized, slot) = candidates
            .iter()
            .find(|(case, _, _)| *case == "self_authorized")
            .expect("self_authorized candidate");
        let active = active_validator_ids(&governance).expect("active validators");
        assert_ne!(self_authorized.validators, active);
        assert_eq!(self_authorized.approval_quorum, transition.approval_quorum);
        assert_eq!(
            self_authorized.old_registry_root,
            transition.old_registry_root
        );
        assert_eq!(
            self_authorized.cobalt_registry_root,
            transition.cobalt_registry_root
        );
        let error = verify_cobalt_authority_transition(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            self_authorized,
            *slot,
        )
        .expect_err("candidate-chosen validator set must reject");
        assert!(
            error
                .to_string()
                .contains("does not bind the active validator registry"),
            "{error}"
        );
        let mut restored = self_authorized.clone();
        restored.validators = active;
        restored.transition_id =
            cobalt_authority_transition_id(&restored).expect("restored transition id");
        assert_eq!(restored, transition);
        verify_cobalt_authority_transition(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &restored,
            *slot,
        )
        .expect("restoring only the validator set must verify");
        std::fs::remove_dir_all(&fixture.cobalt_root).expect("cleanup");
    }

    #[test]
    fn cobalt_devnet_replay_pins_only_the_original_seven_batches() {
        use crate::block_replay_wallet::archived_pre_witness_cobalt_batch;
        #[derive(Deserialize)]
        struct Context {
            genesis: Genesis,
            registry: ValidatorRegistry,
            governance: GovernanceState,
        }
        let Context { genesis, registry, governance } = serde_json::from_str(include_str!(
            "../../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/block-1209-public-context.json"
        )).expect("archived devnet context");
        verify_cobalt_authority_history(&genesis, &governance).unwrap();
        let mut batches = Vec::new();
        for transition in &governance.cobalt_authority_transitions {
            batches.push((
                transition.activation_height,
                build_governance_action_batch_with_cobalt_authority_transition(
                    &genesis,
                    transition.clone(),
                )
                .unwrap(),
            ));
        }
        for update in &governance.validator_registry_updates {
            batches.push((
                update.activation_height,
                build_governance_action_batch(&genesis, vec![], vec![update.clone()]).unwrap(),
            ));
        }
        assert_eq!(batches.len(), 7);
        batches.sort_by_key(|(height, _)| *height);
        let mut replay = GovernanceState::new(genesis.validator_count);
        let mut signing_registry =
            crate::cobalt_authority_certificate::cobalt_decision_registry_binding(
                governance.validator_registry_updates[0]
                    .cobalt_decision_certificate
                    .as_ref()
                    .unwrap(),
            )
            .unwrap()
            .validator_registry;
        for (height, mut batch) in batches {
            verify_archived_governance_action_batch_id(&genesis, &batch).unwrap();
            let err = verify_live_signed_governance_batch(
                &genesis,
                &replay,
                &signing_registry,
                &batch,
                height,
            )
            .expect_err("an archived batch cannot be freshly admitted");
            assert!(
                err.to_string().contains("requires a safety witness"),
                "height {height}: {err}"
            );
            let receipts = crate::execution_actions::execute_ledgerless_archived_governance_batch(
                &mut replay,
                &genesis,
                &batch,
                height,
            );
            assert_eq!(receipts.len(), 1);
            assert!(receipts[0].accepted);
            if let Some(update) = batch.validator_registry_updates.first() {
                apply_verified_validator_registry_update_to_registry(
                    &genesis,
                    &mut signing_registry,
                    update,
                    height,
                    "archived Cobalt rotation",
                )
                .unwrap();
            }
            assert!(
                archived_pre_witness_cobalt_batch(&genesis, &batch, height).unwrap(),
                "height {height}"
            );
            assert!(!archived_pre_witness_cobalt_batch(&genesis, &batch, height + 1).unwrap());
            if let Some(transition) = batch.cobalt_authority_transitions.first_mut() {
                transition.approvals.pop();
            } else {
                batch.validator_registry_updates[0]
                    .cobalt_authorizations
                    .pop();
            }
            assert!(!archived_pre_witness_cobalt_batch(&genesis, &batch, height).unwrap());
        }
        assert_eq!(
            replay.cobalt_authority_transitions,
            governance.cobalt_authority_transitions
        );
        assert_eq!(
            replay.validator_registry_updates,
            governance.validator_registry_updates
        );
        assert_eq!(replay.authority_mode, governance.authority_mode);
        assert_eq!(signing_registry, registry);
        // A witnessed action must be able to extend the actual old graph.
        let rollback = build_unsigned_cobalt_authority_transition(
            &genesis,
            &governance,
            &registry,
            1210,
            None,
            None,
        )
        .expect("extend the last devnet graph");
        assert!(rollback.cobalt_safety_witness.is_some());
    }

    fn assert_admission_rejected(
        fixture: &Fixture,
        governance: &GovernanceState,
        batch: &GovernanceActionBatch,
        slot: u64,
        reason: &str,
    ) {
        verify_governance_action_batch_id(&fixture.genesis, batch).expect("well-formed batch");
        assert!(requires_cobalt_admission(governance, batch));
        let reject = || {
            verify_live_signed_governance_batch(
                &fixture.genesis,
                governance,
                &fixture.registry,
                batch,
                slot,
            )
            .expect_err("unsafe batch admitted")
        };
        let error = reject();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains(reason), "{error}");
        assert_eq!(error.to_string(), reject().to_string());
    }

    #[test]
    fn cobalt_signed_handoff_and_rollback_require_exact_safety_witness() {
        let fixture = fixture();
        let active = activate(&fixture);
        let activation = &active.cobalt_authority_transitions[0];
        let rollback = signed_transition(
            &fixture,
            &active,
            11,
            2,
            activation.cobalt_lock_hash.clone(),
            activation.trust_graph_root.clone(),
        );
        for (governance, valid) in [(&fixture.governance, activation), (&active, &rollback)] {
            for (bad, reason) in [
                (None, "requires a safety witness"),
                (
                    Some(CobaltSafetyWitnessV1 {
                        challenge_state: "pending".into(),
                        report_hash: "00".repeat(48),
                    }),
                    "challenge state not cleared",
                ),
                (
                    Some(CobaltSafetyWitnessV1 {
                        challenge_state: "cleared".into(),
                        report_hash: "00".repeat(48),
                    }),
                    "digest mismatch",
                ),
            ] {
                let mut candidate = valid.clone();
                candidate.cobalt_safety_witness = bad;
                // Sign the bad proposal itself. No stale signature or ID can mask the failure.
                let candidate = approve_transition(&fixture, candidate);
                assert_ne!(candidate.transition_id, valid.transition_id);
                let batch = build_governance_action_batch_with_cobalt_authority_transition(
                    &fixture.genesis,
                    candidate,
                )
                .unwrap();
                assert_admission_rejected(
                    &fixture,
                    governance,
                    &batch,
                    valid.activation_height,
                    reason,
                );
            }
        }
        let mut forged = activation.clone();
        forged.trust_graph_root = "ff".repeat(48);
        let batch = build_governance_action_batch_with_cobalt_authority_transition(
            &fixture.genesis,
            approve_transition(&fixture, forged),
        )
        .unwrap();
        assert_admission_rejected(
            &fixture,
            &fixture.governance,
            &batch,
            10,
            "graph root mismatch",
        );
        std::fs::remove_dir_all(fixture.cobalt_root).unwrap();
    }

    #[test]
    fn cobalt_decided_updates_reject_missing_forged_and_uncleared_witnesses() {
        let fixture = fixture();
        let governance = activate(&fixture);
        for (height, bad, reason) in [
            (11, None, "requires a safety witness"),
            (
                12,
                Some(CobaltSafetyWitnessV1 {
                    challenge_state: "cleared".into(),
                    report_hash: "00".repeat(48),
                }),
                "digest mismatch",
            ),
            (
                13,
                Some(CobaltSafetyWitnessV1 {
                    challenge_state: "pending".into(),
                    report_hash: "00".repeat(48),
                }),
                "challenge state not cleared",
            ),
        ] {
            let mut update = rotate_update(&fixture, &governance, height);
            update.cobalt_safety_witness = bad;
            let signed = decide_and_sign(&fixture, &governance, update);
            let batch =
                build_governance_action_batch(&fixture.genesis, vec![], vec![signed]).unwrap();
            assert_admission_rejected(&fixture, &governance, &batch, height, reason);
        }
        let valid = signed_rotate_update(&fixture, &governance, 14);
        let batch = build_governance_action_batch(&fixture.genesis, vec![], vec![valid]).unwrap();
        assert_admission_rejected(&fixture, &governance, &batch, 15, "exact activation height");
        verify_live_signed_governance_batch(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &batch,
            14,
        )
        .expect("3-of-4 overlapping in at least two identities at budget one");
        std::fs::remove_dir_all(fixture.cobalt_root).unwrap();
    }

    #[test]
    fn cobalt_cannot_lower_the_fault_budget_or_change_members_by_count() {
        let fixture = fixture();
        let governance = activate(&fixture);
        let domain = cobalt_domain(&fixture.genesis);
        let old = &fixture.cobalt_binding.trust_graph;
        let config = EssentialSubsetConfig {
            validators: fixture.validators.clone(),
            quorum: 3,
        };
        let support = fixture.validators[..3].to_vec();
        let amendment = ratify_validator_set_amendment_with_lifecycle(
            &domain,
            &config,
            3,
            support.clone(),
            GovernanceAmendmentLifecycle::immediate(),
        )
        .unwrap();
        let batch =
            build_governance_action_batch(&fixture.genesis, vec![amendment], vec![]).unwrap();
        assert_admission_rejected(
            &fixture,
            &governance,
            &batch,
            11,
            "witnessed registry update",
        );

        // The proposed 3-of-3 roster tolerates zero faults. Even a signed decision
        // cannot select B=0 to evade the prior 3-of-4 committee's fault bound.
        let new_root = validator_registry_root(&fixture.registry, &support).unwrap();
        let new = cobalt_successor_graph(
            &domain,
            &new_root,
            &support,
            11,
            Some(&old.trust_graph_root),
        )
        .unwrap();
        let subject = &fixture.registry.validators[3];
        let transition = postfiat_consensus_cobalt::build_trust_graph_transition(
            &domain,
            &fixture.registry_root,
            &new_root,
            &old.trust_graph_root,
            &new.trust_graph_root,
            11,
        )
        .unwrap();
        let mut update = certify_validator_registry_update(
            &domain,
            &config,
            ValidatorRegistryUpdateRequest {
                activation_height: 11,
                previous_registry_root: fixture.registry_root.clone(),
                new_registry_root: new_root,
                previous_trust_graph_root: Some(old.trust_graph_root.clone()),
                new_trust_graph_root: Some(new.trust_graph_root),
                trust_graph_transition_id: Some(transition.transition_id),
                previous_validators: fixture.validators.clone(),
                new_validators: support.clone(),
                operation: VALIDATOR_REGISTRY_OP_REMOVE.into(),
                subject_node_id: subject.node_id.clone(),
                previous_record: Some(ValidatorRegistryEntry {
                    node_id: subject.node_id.clone(),
                    algorithm_id: subject.algorithm_id.clone(),
                    public_key_hex: subject.public_key_hex.clone(),
                    active: true,
                }),
                new_record: None,
            },
            support,
        )
        .unwrap();
        update.cobalt_safety_witness = governance.cobalt_authority_transitions[0]
            .cobalt_safety_witness
            .clone();
        let signed = decide_and_sign(&fixture, &governance, update);
        let batch = build_governance_action_batch(&fixture.genesis, vec![], vec![signed]).unwrap();
        assert_admission_rejected(&fixture, &governance, &batch, 11, "budget exceeds weakest");

        // A same-size replacement leaves only one guaranteed common signer.
        let mut swapped = fixture.validators.clone();
        swapped[3] = "validator-4".into();
        let unsafe_graph = cobalt_successor_graph(
            &domain,
            &"bb".repeat(48),
            &swapped,
            11,
            Some(&old.trust_graph_root),
        )
        .unwrap();
        let error = safety_witness(&domain, old, &unsafe_graph, "cleared").unwrap_err();
        assert!(
            error.to_string().contains("intersection bound failed"),
            "{error}"
        );
        std::fs::remove_dir_all(fixture.cobalt_root).unwrap();
    }

    #[test]
    fn handoff_requires_distinct_mldsa65_quorum_approvals() {
        let fixture = fixture();
        let transition = signed_transition(
            &fixture,
            &fixture.governance,
            10,
            1,
            "11".repeat(48),
            fixture.cobalt_binding.trust_graph.trust_graph_root.clone(),
        );
        verify_cobalt_authority_transition(
            &fixture.genesis,
            &fixture.governance,
            &fixture.registry,
            &transition,
            10,
        )
        .expect("valid approval quorum");

        let mut missing = transition.clone();
        missing.approvals.pop();
        assert!(verify_cobalt_authority_transition(
            &fixture.genesis,
            &fixture.governance,
            &fixture.registry,
            &missing,
            10,
        )
        .expect_err("missing signature rejected")
        .to_string()
        .contains("quorum"));

        let mut duplicate = transition;
        duplicate.approvals[1] = duplicate.approvals[0].clone();
        assert!(verify_cobalt_authority_transition(
            &fixture.genesis,
            &fixture.governance,
            &fixture.registry,
            &duplicate,
            10,
        )
        .expect_err("duplicate signature rejected")
        .to_string()
        .contains("sorted unique"));
    }

    #[test]
    fn authority_modes_are_exclusive_and_cobalt_scope_is_validator_trust_only() {
        let fixture = fixture();
        let governance = activate(&fixture);
        let mut update = signed_rotate_update(&fixture, &governance, 11);
        verify_cobalt_validator_trust_update(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &update,
            11,
        )
        .expect("Cobalt-authorized validator trust update");

        update
            .signed_authorizations
            .push(SignedGovernanceAuthorizationV2 {
                schema: SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2.to_string(),
                validator: fixture.validators[0].clone(),
                vote_id: update.votes[0].vote_id.clone(),
                old_registry_root: fixture.registry_root.clone(),
                committee_epoch: 0,
                proposal_slot: 11,
                expires_at_height: 20,
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                signature_hex: "00".repeat(ML_DSA_65_SIGNATURE_BYTES),
            });
        assert!(verify_cobalt_validator_trust_update(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &update,
            11,
        )
        .expect_err("mixed old/new authority rejected")
        .to_string()
        .contains("old-rule"));

        let amendment = ratify_governance_amendment_with_lifecycle(
            &cobalt_domain(&fixture.genesis),
            &EssentialSubsetConfig {
                validators: fixture.validators.clone(),
                quorum: 3,
            },
            GOVERNANCE_KIND_CRYPTO_POLICY,
            2,
            fixture.validators[..3].to_vec(),
            GovernanceAmendmentLifecycle::immediate(),
        )
        .expect("amendment fixture");
        let batch = GovernanceActionBatch::new("unused", vec![amendment]);
        assert_eq!(
            verify_governance_authority_batch(
                &fixture.genesis,
                &governance,
                &fixture.registry,
                &batch,
                11,
            )
            .expect("non-validator governance stays on the Foundation authorization path"),
            GovernanceAuthorityBatchKind::Foundation
        );
    }

    #[test]
    fn subsequent_cobalt_decision_round_is_independent_of_activation_height_gap() {
        let fixture = fixture();
        let governance = activate(&fixture);
        let first = signed_rotate_update(&fixture, &governance, 11);
        let previous = crate::cobalt_authority_certificate::cobalt_decision_ratification(
            first
                .cobalt_decision_certificate
                .as_ref()
                .expect("first decision certificate"),
        )
        .expect("first ratification");

        assert_eq!(previous.amendment_slot, 10);
        assert_eq!(
            crate::cobalt_authority_certificate::next_cobalt_decision_round(42, Some(&previous))
                .expect("next logical DABC slot"),
            11
        );
        assert_eq!(
            crate::cobalt_authority_certificate::next_cobalt_decision_round(42, None)
                .expect("first decision round"),
            41
        );
        assert!(crate::cobalt_authority_certificate::next_cobalt_decision_round(0, None).is_err());
        let mut overflow = previous;
        overflow.amendment_slot = u64::MAX;
        assert!(
            crate::cobalt_authority_certificate::next_cobalt_decision_round(42, Some(&overflow),)
                .is_err()
        );
    }

    #[test]
    fn cobalt_authority_rejects_quorum_only_and_tampered_protocol_decisions() {
        let fixture = fixture();
        let governance = activate(&fixture);
        let update = signed_rotate_update(&fixture, &governance, 11);

        let mut quorum_only = update.clone();
        quorum_only.cobalt_decision_certificate = None;
        assert!(verify_cobalt_validator_trust_update(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &quorum_only,
            11,
        )
        .expect_err("quorum signatures without Cobalt decision must be rejected")
        .to_string()
        .contains("protocol decision certificate"));

        let mut tampered = update;
        tampered
            .cobalt_decision_certificate
            .as_mut()
            .expect("decision certificate")
            .protocol_transcript["payload_base64"] =
            serde_json::Value::String("tampered".to_string());
        verify_cobalt_validator_trust_update(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &tampered,
            11,
        )
        .expect_err("tampered Cobalt decision must be rejected");

        let mut not_yet_active = signed_rotate_update(&fixture, &governance, 11);
        let payload_hash =
            crate::cobalt_authority_certificate::cobalt_validator_update_payload_hash(
                &not_yet_active,
            )
            .expect("payload hash");
        let trust_graph_root =
            crate::cobalt_authority_certificate::rewrite_cobalt_certificate_trust_activation_for_test(
                not_yet_active
                    .cobalt_decision_certificate
                    .as_mut()
                    .expect("decision certificate"),
                11,
            )
            .expect("rewrite trust graph activation");
        assert!(
            crate::cobalt_authority_certificate::verify_cobalt_validator_update_decision_certificate(
                not_yet_active
                    .cobalt_decision_certificate
                    .as_ref()
                    .expect("decision certificate"),
                &cobalt_domain(&fixture.genesis),
                &fixture.registry,
                &fixture.validators,
                &fixture.registry_root,
                &trust_graph_root,
                &payload_hash,
                10,
                11,
                None,
            )
            .expect_err("not-yet-active trust graph must be rejected")
            .to_string()
            .contains("was not active before")
        );

        let mut wrong_domain = signed_rotate_update(&fixture, &governance, 12);
        let certificate = wrong_domain
            .cobalt_decision_certificate
            .as_mut()
            .expect("decision certificate");
        crate::cobalt_authority_certificate::rewrite_cobalt_certificate_domain_for_test(
            certificate,
            "another-chain",
        )
        .expect("rewrite compressed certificate domain");
        verify_cobalt_validator_trust_update(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &wrong_domain,
            12,
        )
        .expect_err("cross-chain Cobalt decision must be rejected");
    }

    #[test]
    fn transition_replay_and_non_forward_rollback_are_rejected() {
        let fixture = fixture();
        let mut governance = fixture.governance.clone();
        let transition = signed_transition(
            &fixture,
            &governance,
            10,
            1,
            "11".repeat(48),
            fixture.cobalt_binding.trust_graph.trust_graph_root.clone(),
        );
        apply_cobalt_authority_transition(&mut governance, &transition, 10).expect("activate");
        assert!(
            apply_cobalt_authority_transition(&mut governance, &transition, 10)
                .expect_err("replay rejected")
                .contains("replay")
        );

        let mut rollback = signed_transition(
            &fixture,
            &governance,
            11,
            2,
            transition.cobalt_lock_hash.clone(),
            transition.trust_graph_root.clone(),
        );
        rollback.amendment_sequence = transition.amendment_sequence;
        rollback.transition_id = cobalt_authority_transition_id(&rollback).expect("rollback id");
        assert!(verify_cobalt_authority_transition(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &rollback,
            11,
        )
        .expect_err("non-forward rollback rejected")
        .to_string()
        .contains("move"));

        let rollback = signed_transition(
            &fixture,
            &governance,
            11,
            2,
            transition.cobalt_lock_hash,
            transition.trust_graph_root,
        );
        verify_cobalt_authority_transition(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &rollback,
            11,
        )
        .expect("forward rollback verifies");
        apply_cobalt_authority_transition(&mut governance, &rollback, 11)
            .expect("forward rollback applies");
        verify_cobalt_authority_history(&fixture.genesis, &governance)
            .expect("rollback history verifies");
        assert_eq!(
            governance.authority_mode,
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION
        );
        assert_eq!(governance.cobalt_authority_transitions.len(), 2);
    }

    #[test]
    fn cobalt_update_replay_parent_is_rejected_after_first_apply() {
        let fixture = fixture();
        let mut governance = activate(&fixture);
        let update = signed_rotate_update(&fixture, &governance, 11);
        verify_cobalt_validator_trust_update(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &update,
            11,
        )
        .expect("first update verifies");
        governance.validator_registry_updates.push(update.clone());
        let replay_error = verify_cobalt_validator_trust_update(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &update,
            11,
        )
        .expect_err("replayed update rejected");
        assert!(
            replay_error.to_string().contains("active trust graph")
                || replay_error.to_string().contains("binding mismatch")
                || replay_error.to_string().contains("trust graph")
        );
    }

    #[test]
    fn cobalt_validator_update_fits_and_verifies_through_the_live_governance_batch_path() {
        let fixture = fixture();
        let governance = activate(&fixture);
        let update = signed_rotate_update(&fixture, &governance, 11);
        let certificate_bytes = serde_json::to_vec(
            update
                .cobalt_decision_certificate
                .as_ref()
                .expect("decision certificate"),
        )
        .expect("serialize decision certificate")
        .len();
        assert!(
            certificate_bytes
                <= crate::cobalt_authority_certificate::MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES,
            "decision certificate must fit its consensus admission bound"
        );

        let batch = build_governance_action_batch(&fixture.genesis, Vec::new(), vec![update])
            .expect("governance batch");
        verify_governance_action_batch_id(&fixture.genesis, &batch).expect("batch id");
        let batch_bytes = serde_json::to_vec(&batch)
            .expect("serialize governance batch")
            .len();
        assert!(
            batch_bytes <= postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES,
            "Cobalt validator update governance batch is {batch_bytes} bytes; mempool maximum is {}",
            postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
        );
        verify_live_signed_governance_batch(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &batch,
            11,
        )
        .expect("live governance batch authorization");
    }

    #[test]
    fn twenty_validator_post_quantum_decision_certificate_fits_consensus_batch() {
        let fixture = fixture_with_validator_count(20);
        let mut services = fixture
            .validators
            .iter()
            .map(|validator| {
                CobaltShadowService::open(fixture.cobalt_root.join(validator))
                    .expect("open Cobalt signer")
            })
            .collect::<Vec<_>>();
        let payload_hash = "ab".repeat(48);
        let proposal = services[0]
            .create_protocol_proposal(&fixture.cobalt_binding, 1, payload_hash.clone())
            .expect("create Cobalt proposal");
        let contributions = services
            .iter_mut()
            .map(|service| {
                service
                    .create_protocol_contribution_at_activation_height(
                        &fixture.cobalt_binding,
                        &proposal,
                        11,
                    )
                    .expect("create Cobalt contribution")
            })
            .collect::<Vec<_>>();
        let transcript = assemble_protocol_transcript_at_activation_height_extending(
            &fixture.cobalt_binding,
            proposal,
            contributions,
            None,
            11,
        )
        .expect("assemble Cobalt protocol transcript");
        let expanded_bytes = serde_json::to_vec(&transcript)
            .expect("serialize expanded transcript")
            .len();
        let rpc_request = crate::cobalt_shadow_runtime::compressed_commit_request(&transcript)
            .expect("compress 20-validator sidecar commit");
        let rpc_request_bytes = serde_json::to_vec(&rpc_request)
            .expect("serialize compressed sidecar request")
            .len();
        assert!(
            rpc_request_bytes <= crate::cobalt_shadow_runtime::MAX_RPC_FRAME_BYTES,
            "20-validator sidecar commit is {rpc_request_bytes} bytes"
        );
        let certificate = crate::cobalt_authority_certificate::compact_cobalt_validator_update_decision_certificate(
            CobaltValidatorUpdateDecisionCertificateV1 {
                schema: COBALT_VALIDATOR_UPDATE_DECISION_CERTIFICATE_SCHEMA_V1.to_string(),
                registry_binding: serde_json::to_value(&fixture.cobalt_binding)
                    .expect("serialize registry binding"),
                protocol_transcript: serde_json::to_value(transcript)
                    .expect("serialize protocol transcript"),
            },
        )
        .expect("compress 20-validator certificate");
        let certificate_bytes = serde_json::to_vec(&certificate)
            .expect("serialize compressed certificate")
            .len();
        assert!(
            certificate_bytes
                <= crate::cobalt_authority_certificate::MAX_COBALT_AUTHORITY_CERTIFICATE_BYTES,
            "20-validator certificate is {certificate_bytes} bytes; expanded transcript was {expanded_bytes} bytes"
        );
        let decision = crate::cobalt_authority_certificate::verify_cobalt_validator_update_decision_certificate(
            &certificate,
            &cobalt_domain(&fixture.genesis),
            &fixture.registry,
            &fixture.validators,
            &fixture.registry_root,
            &fixture.cobalt_binding.trust_graph.trust_graph_root,
            &payload_hash,
            1,
            11,
            None,
        )
        .expect("verify 20-validator compressed certificate");
        assert_eq!(
            decision.certificate_signer_count,
            bft_quorum_threshold(fixture.validators.len()).expect("quorum")
        );
        eprintln!(
            "20-validator Cobalt certificate: expanded_transcript_bytes={expanded_bytes} compressed_certificate_bytes={certificate_bytes} compressed_sidecar_request_bytes={rpc_request_bytes} signers={}",
            decision.certificate_signer_count
        );
    }

    #[test]
    fn handoff_uses_the_consensus_ordered_governance_batch_and_committed_state_path() {
        let fixture = fixture();
        let mut governance = fixture.governance.clone();
        let transition = signed_transition(
            &fixture,
            &governance,
            10,
            1,
            "11".repeat(48),
            fixture.cobalt_binding.trust_graph.trust_graph_root.clone(),
        );
        let batch = build_governance_action_batch_with_cobalt_authority_transition(
            &fixture.genesis,
            transition.clone(),
        )
        .expect("batch");
        verify_governance_action_batch_id(&fixture.genesis, &batch).expect("batch id");
        verify_live_signed_governance_batch(
            &fixture.genesis,
            &governance,
            &fixture.registry,
            &batch,
            10,
        )
        .expect("live authorization");

        let mut before = Vec::new();
        append_governance_state(&mut before, &governance);
        let receipts = execute_governance_batch(&mut governance, None, None, &batch, 10);
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted);
        assert_eq!(receipts[0].tx_id, transition.transition_id);
        assert_eq!(
            governance.authority_mode,
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
        );
        let mut after = Vec::new();
        append_governance_state(&mut after, &governance);
        assert_ne!(
            before, after,
            "handoff must enter the replicated state root"
        );

        let persisted = serde_json::to_vec(&governance).expect("serialize governance");
        let mut restored: GovernanceState =
            serde_json::from_slice(&persisted).expect("restore governance");
        verify_cobalt_authority_history(&fixture.genesis, &restored)
            .expect("restored authority history");
        let mut restored_commitment = Vec::new();
        append_governance_state(&mut restored_commitment, &restored);
        assert_eq!(after, restored_commitment);
        let replay = execute_governance_batch(&mut restored, None, None, &batch, 10);
        assert_eq!(replay.len(), 1);
        assert!(!replay[0].accepted);
        assert_eq!(replay[0].code, "cobalt_authority_transition_rejected");
    }

    #[test]
    fn production_operator_lifecycle_emits_an_applicable_cobalt_handoff_batch() {
        // Only this test uses this prefix, so it cannot meet another root from the
        // same process; it does not need fixture_root()'s counter.
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let data_dir = std::env::temp_dir().join(format!(
            "postfiat-cobalt-authority-operator-lifecycle-{}-{nonce}",
            std::process::id()
        ));
        crate::init(crate::InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-cobalt-authority-operator-lifecycle".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
        })
        .expect("initialize operator lifecycle state");

        let unsigned_file = data_dir.join("cobalt-authority-unsigned.json");
        let signed_file = data_dir.join("cobalt-authority-signed.json");
        let batch_file = data_dir.join("cobalt-authority-batch.json");
        let stale_error = crate::create_cobalt_authority_transition(
            crate::CobaltAuthorityTransitionCreateOptions {
                data_dir: data_dir.clone(),
                activation_height: 0,
                cobalt_lock_hash: Some("11".repeat(48)),
                trust_graph_root: Some("22".repeat(48)),
                transition_file: data_dir.join("stale-cobalt-authority.json"),
            },
        )
        .expect_err("stale authority transition must not be created");
        assert!(
            stale_error
                .to_string()
                .contains("is not after current height"),
            "{stale_error}"
        );
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let mut governance = store.read_governance().expect("governance");
        let registry = read_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE))
            .expect("validator registry");
        let validators = active_validator_ids(&governance).expect("validators");
        let root = validator_registry_root(&registry, &validators).expect("root");
        let graph = cobalt_successor_graph(&cobalt_domain(&genesis), &root, &validators, 5, None)
            .expect("activation graph");
        let transition = crate::create_cobalt_authority_transition(
            crate::CobaltAuthorityTransitionCreateOptions {
                data_dir: data_dir.clone(),
                activation_height: 5,
                cobalt_lock_hash: Some("11".repeat(48)),
                trust_graph_root: Some(graph.trust_graph_root),
                transition_file: unsigned_file.clone(),
            },
        )
        .expect("create unsigned transition");
        assert!(transition.approvals.is_empty());
        assert_eq!(transition.amendment_sequence, 1);
        assert_eq!(transition.cobalt_protocol_version, 2);

        let validator_key_file = data_dir.join(crate::VALIDATOR_KEYS_FILE);
        let mut approval_files = Vec::new();
        for validator in transition
            .validators
            .iter()
            .take(transition.approval_quorum)
        {
            let approval_file = data_dir.join(format!("{validator}.cobalt-approval.json"));
            crate::sign_cobalt_authority_transition(crate::CobaltAuthorityTransitionSignOptions {
                data_dir: data_dir.clone(),
                transition_file: unsigned_file.clone(),
                validator: validator.clone(),
                validator_key_file: validator_key_file.clone(),
                expires_at_height: 8,
                approval_file: approval_file.clone(),
            })
            .expect("sign transition approval");
            approval_files.push(approval_file);
        }

        let under_quorum_error = crate::assemble_cobalt_authority_transition(
            crate::CobaltAuthorityTransitionAssembleOptions {
                data_dir: data_dir.clone(),
                transition_file: unsigned_file.clone(),
                approval_files: approval_files[..transition.approval_quorum - 1].to_vec(),
                output_file: signed_file.clone(),
            },
        )
        .expect_err("under-quorum transition must be rejected");
        assert!(
            under_quorum_error
                .to_string()
                .contains("approval set is outside quorum bounds"),
            "{under_quorum_error}"
        );

        let signed = crate::assemble_cobalt_authority_transition(
            crate::CobaltAuthorityTransitionAssembleOptions {
                data_dir: data_dir.clone(),
                transition_file: unsigned_file,
                approval_files,
                output_file: signed_file.clone(),
            },
        )
        .expect("assemble signed transition");
        assert_eq!(signed.approvals.len(), signed.approval_quorum);
        assert!(signed
            .approvals
            .windows(2)
            .all(|pair| pair[0].validator < pair[1].validator));

        let batch = crate::create_cobalt_authority_transition_batch(
            crate::CobaltAuthorityTransitionBatchOptions {
                data_dir: data_dir.clone(),
                transition_file: signed_file,
                batch_file,
            },
        )
        .expect("create Cobalt authority governance batch");
        assert_eq!(batch.cobalt_authority_transitions, vec![signed.clone()]);
        assert_eq!(governance_batch_action_count(&batch), 1);

        verify_live_signed_governance_batch(&genesis, &governance, &registry, &batch, 5)
            .expect("verify exact-height batch");
        assert!(
            verify_live_signed_governance_batch(&genesis, &governance, &registry, &batch, 4,)
                .is_err()
        );
        let receipts = execute_governance_batch(&mut governance, None, None, &batch, 5);
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        assert_eq!(
            governance.authority_mode,
            postfiat_types::GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
        );
        crate::execution_actions::verify_governance_amendment_activation_records(
            &genesis,
            &governance,
        )
        .expect("verify amendment replay after Cobalt authority activation");
    }
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
#[path = "cobalt_profile_tests.rs"]
mod profile_tests;
