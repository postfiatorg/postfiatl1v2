//! Read-only preparation of the next FastPay recovery committee record and
//! its unsigned governance batch, a check of an assembled batch against that
//! record, and the committee health shown by `status` and `top`. Nothing here
//! signs, writes or reads a key.

use super::*;

pub const FASTPAY_COMMITTEE_PREPARE_SCHEMA_V1: &str = "postfiat-fastpay-committee-prepare-v1";
/// Shortest order window the prepare command builds unless told otherwise. An
/// operator guard, not a protocol rule: a window shorter than this leaves too
/// little time to install the next epoch.
pub const FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS: u64 = 1_000;

fn refused(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

/// The FastPay quorum for `size` members, required to equal the consensus
/// quorum for a validator set of the same size.
///
/// FastPay uses `n - floor((n - 1) / 3)` (`FastPayRecoveryCommitteeV1::expected_quorum`)
/// and consensus `floor(2n / 3) + 1` (`bft_quorum_threshold`). The two are equal
/// for every `n >= 1`; this check keeps a future change to either from making
/// a committee that the validator set would not accept as a quorum.
pub fn fastpay_committee_quorum_for_size(size: usize) -> Result<usize, String> {
    let fastpay = postfiat_types::FastPayRecoveryCommitteeV1::expected_quorum(size)
        .ok_or("a FastPay committee needs at least one member")?;
    let consensus =
        postfiat_ordering_fast::bft_quorum_threshold(size).map_err(|error| error.to_string())?;
    if fastpay != consensus {
        return Err(format!(
            "FastPay quorum {fastpay} differs from consensus quorum {consensus} for {size} members"
        ));
    }
    Ok(fastpay)
}

fn health_settings(
    governance: &GovernanceState,
    height: u64,
) -> postfiat_types::FastPayCommitteeHealthSettingsV1 {
    postfiat_types::FastPayCommitteeHealthSettingsV1 {
        committee_rules_v1_active: governance.fastpay_committee_rules_v1_active(height),
        ..Default::default()
    }
}

/// Health of the installed FastPay committees against the governed validator
/// set and the registry keys, for `status`. `None` only before FastPay is
/// bootstrapped; a read failure is reported as a critical `error` state.
pub(super) fn fastpay_committee_health_for_status(
    data_dir: &Path,
    ledger: &LedgerState,
    governance: &GovernanceState,
    height: u64,
) -> Option<postfiat_types::FastPayCommitteeHealthV1> {
    fastpay_committee_health_from(data_dir, ledger, governance, height, None)
}

/// [`fastpay_committee_health_for_status`] with the registry a commit is
/// writing (`committed_registry`) in place of `validator_registry.json`,
/// which the commit mirrors only afterwards.
pub(super) fn fastpay_committee_health_from(
    data_dir: &Path,
    ledger: &LedgerState,
    governance: &GovernanceState,
    height: u64,
    committed_registry: Option<&ValidatorRegistry>,
) -> Option<postfiat_types::FastPayCommitteeHealthV1> {
    if ledger.fastpay_recovery_committees.is_empty() {
        return None;
    }
    // The signing path's list: the next block's active set with its current
    // keys, so health counts exactly the validators that can sign.
    let inputs = load_next_validator_keys(data_dir, committed_registry, true).map(|roster| {
        let registered = roster.public_keys;
        let active: Vec<String> = registered.iter().map(|(id, _)| id.clone()).collect();
        (active, registered)
    });
    Some(match inputs {
        Ok((active, registered)) => postfiat_types::fastpay_committee_health_v1(
            &ledger.fastpay_recovery_committees,
            height,
            &active,
            &registered,
            health_settings(governance, height),
        )?,
        Err(error) => postfiat_types::FastPayCommitteeHealthV1::error(height, error.to_string()),
    })
}

/// `postfiat-node fastpay-committee-check`: the committee health of a data
/// directory. Read-only.
pub fn fastpay_committee_check(
    data_dir: &Path,
) -> io::Result<postfiat_types::FastPayCommitteeHealthV1> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let ledger = store.read_ledger()?;
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
    if ledger.fastpay_recovery_committees.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no FastPay recovery committee is installed",
        ));
    }
    Ok(
        fastpay_committee_health_for_status(data_dir, &ledger, &governance, tip.height)
            .unwrap_or_else(|| {
                postfiat_types::FastPayCommitteeHealthV1::error(tip.height, "no report")
            }),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastPayCommitteePrepareOptions {
    pub data_dir: PathBuf,
    /// Optional registry snapshot supplying member keys; every key must still
    /// match the node's current `validator_registry.json`.
    pub registry_file: Option<PathBuf>,
    pub valid_from_height: Option<u64>,
    pub new_orders_through_height: Option<u64>,
    /// An assembled batch to check against the prepared record.
    pub verify_batch_file: Option<PathBuf>,
    /// The slot the batch was signed for. It must be the next block.
    pub proposal_slot: Option<u64>,
    /// Shortest window accepted; `FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS` if unset.
    pub min_window_blocks: Option<u64>,
    /// Committee record schema: 2 (default) or 1, for a chain whose stored
    /// FastPay history cannot be encoded under schema 2.
    pub commitment_version: Option<u32>,
}

pub struct FastPayCommitteeInputs<'a> {
    pub ledger: &'a LedgerState,
    /// The block that will install the record (the next block).
    pub installing_height: u64,
    /// Finalized policy switch, if present in this projected parent.
    pub policy_cutover: Option<u64>,
    pub active_validators: &'a [String],
    /// `(validator_id, public_key_hex)` from the node's current registry.
    pub registered_keys: &'a [(String, String)],
    pub member_keys: &'a [(String, String)],
    pub requested_valid_from_height: Option<u64>,
    pub new_orders_through_height: Option<u64>,
    pub committee_rules_v1_active: bool,
    /// FastPay profile rules at `installing_height` (the committee cap).
    pub profile_rules: postfiat_types::FastPayProfileRules,
    pub min_window_blocks: u64,
    pub commitment_version: postfiat_types::FastPayRecoveryCommitmentVersion,
}

#[derive(Debug)]
pub struct PreparedFastPayCommittee {
    pub previous: postfiat_types::FastPayRecoveryCommitteeV1,
    pub earliest_valid_from_height: u64,
    pub window_lapsed: bool,
    pub payload: postfiat_types::FastPayRecoveryGovernancePayloadV1,
}

/// Applies the rotation rules of `execute_fastpay_recovery_governance_update_with_rules_v1`
/// and the FastPay committee rules v1 before anything is built, so a refused
/// record never reaches a signer.
pub fn prepare_next_fastpay_committee(
    inputs: FastPayCommitteeInputs<'_>,
) -> Result<PreparedFastPayCommittee, String> {
    let policy = inputs.ledger.fastpay_recovery_policy.clone().ok_or(
        "no FastPay recovery policy is installed; use fastpay-recovery-governance-bootstrap",
    )?;
    let previous = inputs
        .ledger
        .fastpay_recovery_committees
        .last()
        .cloned()
        .ok_or(
            "no FastPay recovery committee is installed; use fastpay-recovery-governance-bootstrap",
        )?;
    previous.validate()?;

    let earliest = postfiat_execution::fastpay_next_committee_start_height_v1(
        &previous,
        inputs.installing_height,
        inputs.committee_rules_v1_active
            || inputs
                .policy_cutover
                .is_some_and(|h| inputs.installing_height >= h),
    )?;
    let window_lapsed = earliest != previous.new_orders_through_height.saturating_add(1);
    let valid_from = inputs
        .requested_valid_from_height
        .map_or(earliest, |requested| requested.max(earliest));
    if valid_from != earliest {
        return Err(format!(
            "valid_from_height {valid_from} refused: committee epoch {} must start at exactly \
             {earliest}",
            previous.committee_epoch + 1
        ));
    }
    if valid_from <= inputs.installing_height {
        return Err(format!(
            "rotation window closed: the installing block is {} and epoch {} would have to \
             start at {valid_from}. Without the FastPay committee rules v1 no later epoch can be \
             installed; activate them (ratify-fastpay-committee-rules-v1-activation-height) to \
             install one that starts one block after its installing block",
            inputs.installing_height,
            previous.committee_epoch + 1
        ));
    }
    let new_orders_through = match inputs.new_orders_through_height {
        Some(height) => height,
        None => valid_from
            .checked_add(previous.new_orders_through_height - previous.valid_from_height)
            .ok_or("new_orders_through_height overflow")?,
    };
    let mut min_window = inputs.min_window_blocks.max(
        policy
            .max_validity_blocks
            .saturating_add(policy.max_recovery_blocks),
    );
    if inputs.committee_rules_v1_active {
        min_window = min_window.max(postfiat_execution::FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1);
    }
    let window = new_orders_through
        .checked_sub(valid_from)
        .map(|blocks| blocks + 1)
        .ok_or("new_orders_through_height is below valid_from_height")?;
    if window < min_window {
        return Err(format!(
            "new_orders_through_height {new_orders_through} leaves a window of {window} block(s) \
             from {valid_from}; the minimum is {min_window} (FastPay would stop soon after the \
             epoch starts). Pass a later --new-orders-through"
        ));
    }
    if inputs.committee_rules_v1_active
        && window > postfiat_execution::FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1
    {
        return Err(format!(
            "a window of {window} blocks is longer than the {} the FastPay committee rules v1 \
             accept. Pass an earlier --new-orders-through",
            postfiat_execution::FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1
        ));
    }

    let cap = inputs.profile_rules.committee_cap();
    if inputs.ledger.everyday_key_owners.is_some() && inputs.active_validators.len() > cap {
        return Err(format!(
            "FastPay committee exceeds the active validator cap of {cap}"
        ));
    }
    let mut active = inputs.active_validators.to_vec();
    active.sort();
    let mut members = inputs.member_keys.to_vec();
    members.sort();
    if members.iter().map(|(id, _)| id).ne(active.iter()) {
        return Err("committee members must be exactly the active validators".to_string());
    }
    for member in &members {
        if !inputs.registered_keys.contains(member) {
            return Err(format!(
                "{} key is not its currently registered validator key (stale or unregistered)",
                member.0
            ));
        }
    }
    if members.len() < postfiat_types::FASTPAY_COMMITTEE_MIN_FAULT_TOLERANT_SIZE {
        return Err(format!(
            "a FastPay committee of {} tolerates no fault; at least {} members are required",
            members.len(),
            postfiat_types::FASTPAY_COMMITTEE_MIN_FAULT_TOLERANT_SIZE
        ));
    }

    let mut committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        previous.chain_id.clone(),
        previous.genesis_hash.clone(),
        previous.protocol_version,
        previous
            .committee_epoch
            .checked_add(1)
            .ok_or("FastPay committee epoch overflow")?,
        valid_from,
        new_orders_through,
        members,
        previous.scheme()?,
    )?;
    if inputs.commitment_version == postfiat_types::FastPayRecoveryCommitmentVersion::V1 {
        if previous.commitment_version()? == postfiat_types::FastPayRecoveryCommitmentVersion::V2 {
            return Err("a schema-1 record cannot follow a schema-2 record".to_string());
        }
        committee.schema = postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1.to_string();
        committee.registry_root = committee.computed_root()?;
        committee.validate()?;
    }
    let quorum = fastpay_committee_quorum_for_size(committee.validators.len())?;
    if committee.quorum != quorum {
        return Err(format!(
            "committee quorum is {} of {}; the validator set's quorum is {quorum}",
            committee.quorum,
            committee.validators.len()
        ));
    }
    if inputs
        .ledger
        .fastpay_recovery_committees
        .iter()
        .any(|existing| existing.registry_root == committee.registry_root)
    {
        return Err("committee registry_root duplicates an installed committee".to_string());
    }
    let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 { policy, committee };
    payload.payload_bytes()?;
    Ok(PreparedFastPayCommittee {
        previous,
        earliest_valid_from_height: earliest,
        window_lapsed,
        payload,
    })
}

/// Runs the batch through the node's own governance execution on copies of
/// the state, at `height`: amendment lifecycle, duplicate amendment, the
/// rotation rules (with the committee rules v1 if they are in force), and the
/// schema-2 encoding of stored FastPay history.
fn dry_run_fastpay_committee_batch(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    batch: &GovernanceActionBatch,
    height: u64,
    authorization: Option<(&str, crate::cobalt_authority::Verified<'_>)>,
) -> io::Result<String> {
    let mut ledger = ledger.clone();
    if genesis.validator_profile.is_some()
        && batch.profile_approval.is_none()
        && batch.validator_decision_v2.is_none()
    {
        // A preview precedes the council signing ceremony. Exercise the lane
        // transition on scratch state without submitting an unsigned batch.
        let [bootstrap] = batch.fastpay_recovery_bootstraps.as_slice() else {
            return Err(refused("expected one FastPay committee rotation"));
        };
        if let Some((code, reason)) =
            crate::execution_actions::governance_amendment_rejection_with_genesis(
                &bootstrap.amendment,
                height,
                Some(genesis),
            )
        {
            return Err(refused(format!("{code}: {reason}")));
        }
        if governance
            .amendments
            .iter()
            .any(|a| a.amendment_id == bootstrap.amendment.amendment_id)
        {
            return Err(refused("FastPay committee amendment already applied"));
        }
        let outcome = postfiat_execution::execute_fastpay_recovery_governance_at_cutover(
            &mut ledger,
            bootstrap,
            height,
            governance.fastpay_committee_rules_v1_active(height),
            genesis.fastpay_profile_rules_at(height),
            governance.policy_cutover.as_ref().map(|c| c.height),
        )
        .map_err(refused)?;
        return match outcome {
            postfiat_execution::FastPayRecoveryGovernanceOutcomeV1::CommitteeRotated => {
                Ok("unsigned_fastpay_committee_rotation_prepared".into())
            }
            _ => Err(refused("preview did not rotate the FastPay committee")),
        };
    }
    let mut governance = governance.clone();
    let shielded = store.read_shielded()?;
    let (parent, permit) = authorization.map_or(("", None), |(p, v)| (p, Some(v)));
    let receipts = crate::execution_actions::execute_authorized_governance(
        &mut governance,
        Some(&mut ledger),
        Some(genesis),
        batch,
        height,
        false,
        shielded.asset_orchard_balances(),
        None,
        parent,
        permit,
    );
    match receipts.as_slice() {
        [receipt] if receipt.accepted && receipt.code == "fastpay_recovery_committee_rotated" => {
            Ok(receipt.code.clone())
        }
        _ => Err(refused(format!(
            "dry run at height {height} did not rotate the committee: {}",
            receipts
                .iter()
                .map(|receipt| format!("{} {}", receipt.code, receipt.message))
                .collect::<Vec<_>>()
                .join("; ")
        ))),
    }
}

/// Checks an assembled FastPay rotation batch against the record prepared
/// from this node's state: it carries only that rotation, its payload is
/// byte-for-byte the prepared one, it meets the FastPay committee rules v1
/// whether or not they are in force yet, every signature checks against the
/// current registry at the slot, and it applies at that slot.
#[allow(clippy::too_many_arguments)]
fn verify_fastpay_committee_batch(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    ledger: &LedgerState,
    active: &[String],
    next_block: u64,
    prepared: &postfiat_types::FastPayRecoveryGovernancePayloadV1,
    batch_file: &Path,
    proposal_slot: Option<u64>,
    min_window_blocks: u64,
) -> io::Result<serde_json::Value> {
    let batch = read_governance_action_batch_file(batch_file)?;
    verify_governance_action_batch_id(genesis, &batch)?;
    let [bootstrap] = batch.fastpay_recovery_bootstraps.as_slice() else {
        return Err(refused(
            "batch does not carry exactly one FastPay committee rotation",
        ));
    };
    if &bootstrap.payload != prepared {
        return Err(refused(
            "batch carries a different FastPay committee or policy than the one prepared from \
             this node's validator set and registry",
        ));
    }
    bootstrap
        .validate_payload_binding_with_profile(genesis.validator_profile.is_some())
        .map_err(refused)?;
    let independent = batch.profile_approval.as_ref();
    let decision = batch.validator_decision_v2.as_ref();
    let signatures = independent.map_or(
        bootstrap.amendment.signed_authorizations.len(),
        |approval| approval.signatures.len(),
    );
    let signatures = decision.map_or(signatures, |v| v.approvals.len());
    let slot = match proposal_slot {
        Some(slot) => slot,
        None if signatures == 0 => next_block,
        None => {
            return Err(refused(
                "the batch is signed; pass --proposal-slot to check its signatures",
            ))
        }
    };
    if slot != next_block {
        return Err(refused(format!(
            "--proposal-slot {slot} is not the next block {next_block}: the batch can only be \
             submitted at the slot it was signed for; sign again for the next block"
        )));
    }
    let required = bft_quorum_threshold(active.len()).map_err(invalid_data)?;
    if bootstrap.amendment.quorum < required {
        return Err(refused(format!(
            "the amendment's quorum {} is below the BFT quorum {required} of the {} active \
             validators",
            bootstrap.amendment.quorum,
            active.len()
        )));
    }
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(store, genesis)?;
    let mut permit = None;
    let signatures_checked = if signatures == 0 && independent.is_none() && decision.is_none() {
        false
    } else {
        let lane = lane_registry_at(genesis, governance, registry, slot)?;
        crate::consensus_artifacts::verify_fastpay_committee_rules_v1_with_min_window(
            independent.is_some() || decision.is_some(),
            active,
            &lane,
            &crate::consensus_artifacts::lane_validator_ids(genesis, &lane, active),
            bootstrap,
            min_window_blocks,
        )?;
        permit = crate::cobalt_authority::verify_at(
            genesis,
            governance,
            registry,
            &batch,
            slot,
            &tip.block_hash,
        )?;
        true
    };
    if let Some(expired) = bootstrap
        .amendment
        .signed_authorizations
        .iter()
        .find(|authorization| authorization.expires_at_height < slot)
    {
        return Err(refused(format!(
            "{}'s authorization expired at height {}",
            expired.validator, expired.expires_at_height
        )));
    }
    let dry_run = dry_run_fastpay_committee_batch(
        store,
        genesis,
        governance,
        ledger,
        &batch,
        slot,
        permit.map(|v| (tip.block_hash.as_str(), v)),
    )?;
    Ok(serde_json::json!({
        "batch_file": batch_file.display().to_string(),
        "batch_id": batch.batch_id,
        "amendment_id": bootstrap.amendment.amendment_id,
        "payload_matches_prepared": true,
        "amendment_quorum": bootstrap.amendment.quorum,
        "signatures": signatures,
        "signatures_required": if crate::cobalt_authority::active(genesis, slot) {
            required
        } else {
            genesis.validator_profile.as_ref().map_or(required, |profile| usize::from(profile.governance_threshold))
        },
        "signatures_checked": signatures_checked,
        "signers": if let Some(v) = decision {
            v.approvals.iter().filter_map(|p| active.get(usize::from(p.position))).cloned().collect::<Vec<_>>()
        } else if let (Some(approval), Some(profile)) = (independent, &genesis.validator_profile) {
            approval.signatures.iter().filter_map(|signature| profile.governance.get(usize::from(signature.position))).map(|key|key.member_id.clone()).collect::<Vec<_>>()
        } else {
            bootstrap.amendment.signed_authorizations.iter().map(|authorization|authorization.validator.clone()).collect()
        },
        "proposal_slot": slot,
        "dry_run": dry_run,
    }))
}

/// Reads a node data directory and prints-ready JSON: the record, its payload
/// and the unsigned governance batch, dry-run against the next block, with the
/// committee health before and after the rotation. With `verify_batch_file`,
/// also checks an assembled batch against the prepared record.
pub fn fastpay_committee_prepare(
    options: FastPayCommitteePrepareOptions,
) -> io::Result<serde_json::Value> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let mut ledger = store.read_ledger()?;
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
    let next_block = tip
        .height
        .checked_add(1)
        .ok_or_else(|| refused("block height overflow"))?;
    let (governance, registry) = crate::block_replay_wallet::validator_set_with_ledger(
        &store,
        &genesis,
        next_block,
        None,
        Some(&mut ledger),
    )?;
    let rules_active = governance.fastpay_committee_rules_v1_active(next_block);
    let active = active_validator_ids(&governance)?;
    let lane_registry = lane_registry_at(&genesis, &governance, &registry, next_block)?;
    let eligible =
        crate::consensus_artifacts::lane_validator_ids(&genesis, &lane_registry, &active);
    let registered =
        crate::consensus_artifacts::validator_pubkeys_for_ids(&lane_registry, &eligible)?;
    let members = match &options.registry_file {
        Some(path) => read_validator_registry_file(path)?
            .validators
            .into_iter()
            .filter(|record| eligible.contains(&record.node_id))
            .map(|record| {
                if genesis.validator_scheme(&record.algorithm_id).is_err() {
                    return Err(refused(format!(
                        "{} registry key differs from the genesis scheme",
                        record.node_id
                    )));
                }
                Ok((record.node_id, record.public_key_hex))
            })
            .collect::<io::Result<Vec<_>>>()?,
        None => registered.clone(),
    };
    let commitment_version = match options.commitment_version {
        None | Some(2) => postfiat_types::FastPayRecoveryCommitmentVersion::V2,
        Some(1) => postfiat_types::FastPayRecoveryCommitmentVersion::V1,
        Some(other) => {
            return Err(refused(format!(
                "--commitment-version {other} is not 1 or 2"
            )))
        }
    };
    let prepared = prepare_next_fastpay_committee(FastPayCommitteeInputs {
        ledger: &ledger,
        installing_height: next_block,
        policy_cutover: governance.policy_cutover.as_ref().map(|c| c.height),
        active_validators: &eligible,
        registered_keys: &registered,
        member_keys: &members,
        requested_valid_from_height: options.valid_from_height,
        new_orders_through_height: options.new_orders_through_height,
        committee_rules_v1_active: rules_active,
        profile_rules: genesis.fastpay_profile_rules_at(next_block),
        min_window_blocks: options
            .min_window_blocks
            .unwrap_or(FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS),
        commitment_version,
    })
    .map_err(refused)?;
    let record = &prepared.payload.committee;
    if record.chain_id != genesis.chain_id
        || record.genesis_hash != genesis_hash(&genesis)
        || record.protocol_version != genesis.protocol_version
    {
        return Err(refused(
            "installed FastPay committee domain does not match genesis",
        ));
    }
    let batch = unsigned_fastpay_recovery_governance_batch(
        &genesis,
        prepared.payload.clone(),
        active.clone(),
        active.clone(),
        0,
    )?;
    let bootstrap = &batch.fastpay_recovery_bootstraps[0];
    // The dry run also re-encodes stored FastPay history under the new
    // record's schema; a failure here is the schema pre-check.
    let dry_run = dry_run_fastpay_committee_batch(
        &store,
        &genesis,
        &governance,
        &ledger,
        &batch,
        next_block,
        None,
    )?;
    let mut rotated = ledger.clone();
    postfiat_execution::execute_fastpay_recovery_governance_at_cutover(
        &mut rotated,
        bootstrap,
        next_block,
        rules_active,
        genesis.fastpay_profile_rules_at(next_block),
        governance.policy_cutover.as_ref().map(|c| c.height),
    )
    .map_err(refused)?;
    let settings = health_settings(&governance, next_block);
    let health_now = postfiat_types::fastpay_committee_health_v1(
        &ledger.fastpay_recovery_committees,
        tip.height,
        &eligible,
        &registered,
        settings,
    );
    // The rotated ledger, read at the first height the new epoch admits
    // orders. Only membership and signers matter here, so the expiry lead
    // time is not applied.
    let health_after = postfiat_types::fastpay_committee_health_v1(
        &rotated.fastpay_recovery_committees,
        record.valid_from_height,
        &eligible,
        &registered,
        settings.without_expiry(),
    )
    .ok_or_else(|| refused("dry-run ledger has no FastPay committee"))?;
    if health_after.state != postfiat_types::FASTPAY_COMMITTEE_HEALTH_OK
        || health_after
            .active
            .as_ref()
            .is_none_or(|active| active.committee_epoch != record.committee_epoch)
    {
        return Err(refused(format!(
            "the prepared committee would not match the validator set at height {}: {:?}",
            record.valid_from_height, health_after.warning
        )));
    }
    let verification = options
        .verify_batch_file
        .as_deref()
        .map(|batch_file| {
            verify_fastpay_committee_batch(
                &store,
                &genesis,
                &governance,
                &registry,
                &ledger,
                &active,
                next_block,
                &prepared.payload,
                batch_file,
                options.proposal_slot,
                options
                    .min_window_blocks
                    .unwrap_or(FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS),
            )
        })
        .transpose()?;
    let replaced: Vec<&str> = record
        .validators
        .iter()
        .filter(|member| !prepared.previous.validators.contains(member))
        .map(|member| member.validator_id.as_str())
        .collect();
    let schema_name = |version| match version {
        postfiat_types::FastPayRecoveryCommitmentVersion::V1 => 1,
        postfiat_types::FastPayRecoveryCommitmentVersion::V2 => 2,
    };
    Ok(serde_json::json!({
        "schema": FASTPAY_COMMITTEE_PREPARE_SCHEMA_V1,
        "signed": false,
        "chain_tip_height": tip.height,
        "installing_height": next_block,
        "committee_rules_v1_active": rules_active,
        "previous_committee": {
            "committee_epoch": prepared.previous.committee_epoch,
            "valid_from_height": prepared.previous.valid_from_height,
            "new_orders_through_height": prepared.previous.new_orders_through_height,
            "registry_root": prepared.previous.registry_root,
            "record_schema": schema_name(prepared.previous.commitment_version().map_err(refused)?),
        },
        "earliest_valid_from_height": prepared.earliest_valid_from_height,
        "window_lapsed": prepared.window_lapsed,
        "replaced_member_keys": replaced,
        "committee_size": record.validators.len(),
        "quorum": record.quorum,
        "fault_tolerance": record.validators.len() - record.quorum,
        "record_schema": schema_name(record.commitment_version().map_err(refused)?),
        "governance_signers_required": bootstrap.amendment.quorum,
        "dry_run": dry_run,
        "health_now": health_now,
        "health_after_rotation": health_after,
        "batch_verification": verification,
        "record": record,
        "payload": prepared.payload,
        "unsigned_transaction": batch,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: &str = "fastpay-prepare-fixture";

    fn key(seed: u8) -> String {
        bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[seed; 32]).public_key)
    }

    /// Validators 0-5 with current keys; validator-5 was rotated after epoch 1.
    fn fixture() -> (LedgerState, Vec<String>, Vec<(String, String)>, String) {
        let ids: Vec<String> = (0..6).map(|index| format!("validator-{index}")).collect();
        let registered: Vec<(String, String)> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| (id.clone(), key(80 + index as u8)))
            .collect();
        let stale_key = key(99);
        let mut genesis_keys = registered.clone();
        genesis_keys[5].1 = stale_key.clone();
        let mut ledger = LedgerState::empty();
        ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 11,
            max_validity_blocks: 100,
            max_recovery_blocks: 100,
        });
        ledger.fastpay_recovery_committees.push(
            postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
                CHAIN.to_string(),
                "11".repeat(48),
                1,
                1,
                11,
                10_000,
                genesis_keys,
            )
            .unwrap(),
        );
        (ledger, ids, registered, stale_key)
    }

    fn inputs<'a>(
        ledger: &'a LedgerState,
        ids: &'a [String],
        registered: &'a [(String, String)],
        members: &'a [(String, String)],
        tip: u64,
        requested: Option<u64>,
    ) -> FastPayCommitteeInputs<'a> {
        FastPayCommitteeInputs {
            ledger,
            installing_height: tip + 1,
            policy_cutover: None,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
            active_validators: ids,
            registered_keys: registered,
            member_keys: members,
            requested_valid_from_height: requested,
            new_orders_through_height: None,
            committee_rules_v1_active: false,
            min_window_blocks: FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS,
            commitment_version: postfiat_types::FastPayRecoveryCommitmentVersion::V2,
        }
    }

    #[test]
    fn fastpay_committee_prepare_reproduces_registry_root_and_quorum_over_fixture_registry() {
        let (ledger, ids, registered, _) = fixture();
        let prepared = prepare_next_fastpay_committee(inputs(
            &ledger,
            &ids,
            &registered,
            &registered,
            1115,
            None,
        ))
        .unwrap();
        let record = &prepared.payload.committee;
        record.validate().unwrap();
        assert_eq!(record.committee_epoch, 2);
        assert_eq!(
            (record.valid_from_height, record.new_orders_through_height),
            (10_001, 19_990)
        );
        assert_eq!(record.quorum, 5);
        assert_eq!(record.validator_public_keys(), registered);
        assert_eq!(record.registry_root, "fa2ee46490c5e0c24b8f174aa64e4ed0d26d094d9bc4d1333f965bff38d3b2520f4c3a292e182f072d53d2b0cc833137");
    }

    #[test]
    fn fastpay_committee_prepare_refuses_stale_member_key() {
        let (ledger, ids, registered, stale_key) = fixture();
        let mut members = registered.clone();
        members[5].1 = stale_key;
        let error = prepare_next_fastpay_committee(inputs(
            &ledger,
            &ids,
            &registered,
            &members,
            1115,
            None,
        ))
        .unwrap_err();
        assert!(
            error.contains("validator-5 key is not its currently registered"),
            "{error}"
        );
    }

    #[test]
    fn fastpay_committee_prepare_applies_earliest_height_rule() {
        let (ledger, ids, registered, _) = fixture();
        let run = |tip, requested| {
            prepare_next_fastpay_committee(inputs(
                &ledger,
                &ids,
                &registered,
                &registered,
                tip,
                requested,
            ))
        };
        for requested in [None, Some(1200), Some(10_001)] {
            let prepared = run(1115, requested).unwrap();
            assert_eq!(prepared.earliest_valid_from_height, 10_001);
            assert_eq!(prepared.payload.committee.valid_from_height, 10_001);
        }
        assert!(run(1115, Some(10_002))
            .unwrap_err()
            .contains("must start at exactly 10001"));
        assert!(run(9_999, None).is_ok());
        assert!(run(10_000, None)
            .unwrap_err()
            .contains("rotation window closed"));
    }

    /// Every admissible size prepares with the validator set's consensus quorum
    /// (`bft_quorum_threshold`). Epoch 1 has stale keys for the last member.
    #[test]
    fn fastpay_committee_prepare_any_size_uses_consensus_quorum() {
        for size in [4usize, 5, 6, 7, 8, 10, 16, 25] {
            let ids: Vec<String> = (0..size)
                .map(|index| format!("validator-{index}"))
                .collect();
            let roster = |scheme| {
                let key_for = |seed| {
                    let pair =
                        postfiat_crypto_provider::signature::keygen_from_seed(scheme, &[seed; 32])
                            .unwrap();
                    bytes_to_hex(&pair.public_key)
                };
                let members = ids
                    .iter()
                    .enumerate()
                    .map(|(index, id)| (id.clone(), key_for(100 + index as u8)))
                    .collect::<Vec<_>>();
                (members, key_for(99))
            };
            let mut ledger = fixture().0;
            let text = postfiat_crypto_provider::SignatureScheme::MlDsa65;
            let large = size > postfiat_types::FASTPAY_LAUNCH_COMMITTEE_CAP;
            let scheme = if large {
                let (members, _) = roster(text);
                let rejected = prepare_next_fastpay_committee(inputs(
                    &ledger, &ids, &members, &members, 1115, None,
                ));
                assert_eq!(
                    rejected.err().as_deref(),
                    Some("FastPay text quorum exceeds launch cap")
                );
                if !cfg!(feature = "new-devnet-accounts") {
                    continue;
                }
                ledger.everyday_key_owners = Some(Default::default());
                postfiat_types::validator_profile::ACTIVE
            } else {
                text
            };
            let (registered, stale_key) = roster(scheme);
            let mut epoch_one = registered.clone();
            epoch_one[size - 1].1 = stale_key;
            ledger.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![
                postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
                    CHAIN.to_string(),
                    "11".repeat(48),
                    1,
                    1,
                    11,
                    10_000,
                    epoch_one,
                    scheme,
                )
                .unwrap(),
            ]);
            let mut request = inputs(&ledger, &ids, &registered, &registered, 1115, None);
            if large {
                request.profile_rules = postfiat_types::FastPayProfileRules::COMPACT;
            }
            let prepared = prepare_next_fastpay_committee(request)
                .unwrap_or_else(|error| panic!("size {size}: {error}"));
            let record = &prepared.payload.committee;
            let consensus = postfiat_ordering_fast::bft_quorum_threshold(size).unwrap();
            assert_eq!(record.validators.len(), size);
            assert_eq!(record.quorum, consensus, "size {size}");
            // Canonical member order is by ID text: validator-10 before validator-2.
            let mut canonical = registered.clone();
            canonical.sort();
            assert_eq!(record.validator_public_keys(), canonical);
        }
    }

    /// FastPay's quorum rule `n - floor((n - 1) / 3)` equals consensus's
    /// `floor(2n / 3) + 1` at every committee size the types accept, and two
    /// quorums always share more members than the fault bound.
    #[test]
    fn fastpay_quorum_equals_consensus_quorum_for_every_size() {
        for size in 1..=postfiat_types::MAX_FASTPAY_RECOVERY_VALIDATORS {
            let quorum = fastpay_committee_quorum_for_size(size).unwrap();
            let faults = (size - 1) / 3;
            assert_eq!(
                quorum,
                postfiat_ordering_fast::bft_quorum_threshold(size).unwrap()
            );
            assert_eq!(quorum, size - faults, "f members can be offline");
            assert!(2 * quorum > size + faults, "quorum intersection at {size}");
        }
        assert!(fastpay_committee_quorum_for_size(0).is_err());
    }

    #[test]
    fn fastpay_committee_prepare_builds_unsigned_batch_from_data_dir() {
        let root = std::env::temp_dir().join(format!(
            "postfiat-fastpay-committee-prepare-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: CHAIN.to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 6,
        })
        .unwrap();
        let store = NodeStore::new(&root);
        let genesis = store.read_genesis().unwrap();
        store
            .write_chain_tip(&ChainTipState {
                schema: CHAIN_TIP_SCHEMA.to_string(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height: 1115,
                block_hash: "aa".repeat(48),
                state_root: "bb".repeat(48),
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            })
            .unwrap();
        let registered = load_validator_pubkeys(&root).unwrap();
        let mut epoch_one_keys = registered.clone();
        epoch_one_keys[5].1 = key(99);
        let mut ledger = store.read_ledger().unwrap();
        ledger.fastpay_recovery_policy = fixture().0.fastpay_recovery_policy;
        ledger.fastpay_recovery_committees.push(
            postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
                genesis.chain_id.clone(),
                genesis_hash(&genesis),
                genesis.protocol_version,
                1,
                11,
                10_000,
                epoch_one_keys,
            )
            .unwrap(),
        );
        store.write_ledger(&ledger).unwrap();
        let options = |registry_file| FastPayCommitteePrepareOptions {
            data_dir: root.clone(),
            registry_file,
            valid_from_height: None,
            new_orders_through_height: None,
            verify_batch_file: None,
            proposal_slot: None,
            min_window_blocks: None,
            commitment_version: None,
        };

        let output = fastpay_committee_prepare(options(None)).unwrap();
        assert_eq!(output["signed"], false);
        assert_eq!(output["earliest_valid_from_height"], 10_001);
        assert_eq!(
            output["replaced_member_keys"],
            serde_json::json!(["validator-5"])
        );
        assert_eq!(output["record"]["quorum"], 5);
        assert_eq!(output["governance_signers_required"], 5);
        let batch: GovernanceActionBatch =
            serde_json::from_value(output["unsigned_transaction"].clone()).unwrap();
        let bootstrap = &batch.fastpay_recovery_bootstraps[0];
        assert!(bootstrap.amendment.signed_authorizations.is_empty());
        assert_eq!(
            bootstrap.payload.committee.validator_public_keys(),
            registered
        );
        verify_governance_action_batch_id(&genesis, &batch).unwrap();

        let stale_registry = root.join("stale_registry.json");
        let mut snapshot =
            read_validator_registry_file(&root.join("validator_registry.json")).unwrap();
        snapshot.validators[5].public_key_hex = key(99);
        std::fs::write(&stale_registry, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        let error = fastpay_committee_prepare(options(Some(stale_registry))).unwrap_err();
        assert!(error
            .to_string()
            .contains("validator-5 key is not its currently registered"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
