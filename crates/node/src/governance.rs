pub fn ratify_validator_set(options: RatifyValidatorSetOptions) -> io::Result<GovernanceAmendment> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let domain = cobalt_domain(&genesis);
    let mut config = EssentialSubsetConfig::all_of(options.validators);
    if let Some(quorum) = governance_bft_draft_quorum(&store, &genesis, config.validators.len())? {
        config.quorum = quorum;
    }
    let lifecycle = GovernanceAmendmentLifecycle {
        activation_height: options.activation_height,
        veto_until_height: options.veto_until_height,
        paused: options.paused,
    };
    let amendment = ratify_validator_set_amendment_with_lifecycle(
        &domain,
        &config,
        options.validator_count,
        options.support,
        lifecycle,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    write_amendment_file(&options.amendment_file, &amendment)?;
    Ok(amendment)
}

pub fn ratify_governance(options: RatifyGovernanceOptions) -> io::Result<GovernanceAmendment> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let domain = cobalt_domain(&genesis);
    let mut config = EssentialSubsetConfig::all_of(options.validators);
    // A lane amendment (cap or committee move) declares the full set but
    // needs only the registry threshold ⌊2n/3⌋ + 1 of it (design sections
    // 4.1, 5.1 and 5.2), so one offline validator cannot block a halt or a
    // move; every other kind still needs each declared validator.
    if postfiat_types::external_lane_release_cap_amendment_lane(&options.kind).is_some()
        || postfiat_types::external_lane_committee_amendment_parts(&options.kind).is_some()
    {
        config.quorum = postfiat_types::external_lane_amendment_threshold(config.validators.len());
    }
    if let Some(quorum) = governance_bft_draft_quorum(&store, &genesis, config.validators.len())? {
        config.quorum = config.quorum.min(quorum);
    }
    if options.kind == postfiat_types::PQ_EXIT_FREEZE_UNTIL_V1 {
        config.quorum = config
            .quorum
            .max(postfiat_types::pq_exit_freeze_quorum(config.validators.len()));
    }
    if let Some(quorum) = solana_exit_draft_quorum(
        &store,
        &genesis,
        &options.kind,
        config.validators.len(),
        options.activation_height,
    )? {
        config.quorum = quorum;
    }
    let lifecycle = GovernanceAmendmentLifecycle {
        activation_height: options.activation_height,
        veto_until_height: options.veto_until_height,
        paused: options.paused,
    };
    let amendment = ratify_governance_amendment_with_lifecycle(
        &domain,
        &config,
        &options.kind,
        options.value,
        options.support,
        lifecycle,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let is_binding = amendment.kind.starts_with(postfiat_types::BRIDGE_QUORUM_V2_PREFIX);
    let is_retirement = amendment.kind
        == postfiat_types::GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT;
    if is_binding
        || is_retirement
        || matches!(
            amendment.kind.as_str(),
            postfiat_types::GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT
                | postfiat_types::GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT
                | postfiat_types::GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT
        )
    {
        let height = next_block_height_from_chain_tip(&store, &genesis)?;
        let ledger = (is_binding || is_retirement)
            .then(|| store.read_ledger())
            .transpose()?;
        if let Some((code, message)) = crate::execution_actions::bridge_amendment_rejection(
            &store.read_governance()?,
            ledger.as_ref(),
            Some(&genesis),
            &amendment,
            height,
        ) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{code}: {message}"),
            ));
        }
    }
    if postfiat_types::external_lane_release_cap_amendment_lane(&amendment.kind).is_some()
        || postfiat_types::external_lane_committee_amendment_parts(&amendment.kind).is_some()
    {
        let next_height = next_block_height_from_chain_tip(&store, &genesis)?;
        let (next_governance, _) = validator_set_state_for_block(&store, &genesis, next_height)?;
        let active = active_validator_ids(&next_governance)?;
        let refusal = postfiat_types::external_lane_amendment_lane_refusal(
            &amendment.kind,
            genesis.external_lanes().iter().map(|lane| lane.id.as_str()),
        )
        .or_else(|| {
            postfiat_types::external_lane_amendment_authority_refusal(&amendment, Some(&active))
        })
        .or_else(|| postfiat_types::external_lane_amendment_slot_refusal(&amendment, None));
        if let Some((code, message)) = refusal {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{code}: {message}"),
            ));
        }
    }
    if let Some((lane_id, _)) =
        postfiat_types::external_lane_committee_amendment_parts(&amendment.kind)
    {
        let governance = store.read_governance()?;
        if let Some((code, message)) = postfiat_types::external_lane_committee_move_refusal(
            &store.read_ledger()?,
            genesis.external_lanes(),
            &governance.external_lane_committee_amendments(lane_id),
            &amendment.kind,
            amendment.value,
        ) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{code}: {message}"),
            ));
        }
    }
    write_amendment_file(&options.amendment_file, &amendment)?;
    Ok(amendment)
}

/// The quorum an amendment is drafted with once governance BFT quorum v1 is
/// active at the next block, or `None` before it (the declared set's
/// unanimity stays).
///
/// Before the gate a node accepts any declared quorum, so a drafted
/// amendment is safe only when every declared validator signs it; the first
/// activation of the gate on a running chain is therefore unanimous. From the
/// gate on, every node refuses a governance action below ⌊2n/3⌋ + 1 of the
/// active set, so the drafting tools ask for that many and one offline
/// validator no longer blocks an activation.
fn governance_bft_draft_quorum(
    store: &NodeStore,
    genesis: &Genesis,
    validators: usize,
) -> io::Result<Option<usize>> {
    let next_height = next_block_height_from_chain_tip(store, genesis)?;
    if !crate::cobalt_authority::active(genesis, next_height)
        && !postfiat_types::governance_bft_quorum_v1_active(
            genesis,
            &store.read_governance()?,
            next_height,
        )
    {
        return Ok(None);
    }
    bft_quorum_threshold(validators)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))
}

/// The quorum a Solana exit decision is drafted with, or `None` when `kind`
/// is not a Solana exit decision at `activation_height`.
fn solana_exit_draft_quorum(
    store: &NodeStore,
    genesis: &Genesis,
    kind: &str,
    validators: usize,
    activation_height: u64,
) -> io::Result<Option<usize>> {
    if crate::cobalt_authority::active(genesis, next_block_height_from_chain_tip(store, genesis)?)
        && postfiat_types::solana_exit::is_decision(kind, true)
    {
        return bft_quorum_threshold(validators)
            .map(Some)
            .map_err(invalid_data);
    }
    // From the second release, closing Solana burns, settling a payout, setting the
    // minimum and re-opening after a close need the same threshold; the first opening
    // stays unanimous. Before it every first-release decision stays unanimous, even
    // once governance_bft_quorum_v1 is active.
    let second = postfiat_types::solana_exit::second_release_active(
        &genesis.chain_id,
        &genesis_hash(genesis),
        activation_height,
    );
    if !second {
        return Ok(postfiat_types::solana_exit::is_decision(kind, false).then_some(validators));
    }
    if !postfiat_types::solana_exit::is_decision(kind, true) {
        return Ok(None);
    }
    let reopening =
        postfiat_types::solana_exit::closed_since_registration(&store.read_governance()?);
    Ok(Some(postfiat_types::solana_exit::required_quorum(
        kind, reopening, validators, true,
    )))
}

/// Draft a Solana exit decision (`ratify-solana-exit-*`) carrying the authorizations of
/// `options.support`: the validators that will sign, by default all of `options.validators`.
/// A drafting option only: the declared set and quorum are as before, and the chain checks
/// the signatures as before. The supporters must be listed validators, each once, and reach
/// the decision's quorum.
pub fn ratify_solana_exit_decision(
    options: RatifyGovernanceOptions,
) -> io::Result<GovernanceAmendment> {
    let refuse = |message: String| Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    let mut seen = std::collections::BTreeSet::new();
    for validator in &options.support {
        if !options.validators.contains(validator) {
            return refuse(format!(
                "supporter {validator} is not one of the declared validators"
            ));
        }
        if !seen.insert(validator.as_str()) {
            return refuse(format!("supporter {validator} is listed twice"));
        }
    }
    let store = NodeStore::new(&options.data_dir);
    let quorum = solana_exit_draft_quorum(
        &store,
        &store.read_genesis()?,
        &options.kind,
        options.validators.len(),
        options.activation_height,
    )?
    .unwrap_or(options.validators.len());
    if options.support.len() < quorum {
        return refuse(format!(
            "{} supporters are fewer than this decision's quorum of {quorum}",
            options.support.len()
        ));
    }
    ratify_governance(options)
}

pub fn sign_governance_amendment_authorization(
    options: GovernanceAuthorizationSignOptions,
) -> io::Result<SignedGovernanceAuthorizationV2> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let amendment = read_amendment_file(&options.amendment_file)?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
    let expected_slot = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    postfiat_consensus_cobalt::verify_governance_amendment_at(
        &cobalt_domain(&genesis), &amendment, expected_slot,
    ).map_err(invalid_data)?;
    if options.proposal_slot != expected_slot {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "governance proposal slot {} does not match next block height {expected_slot}",
                options.proposal_slot
            ),
        ));
    }
    if crate::solana_exit_governance::is_registration_amendment(&amendment.kind) {
        crate::solana_exit_governance::require_operator_release(
            &genesis.chain_id, &genesis_hash(&genesis), options.proposal_slot)?;
    }
    if options.expires_at_height < options.proposal_slot {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "governance authorization expiry precedes proposal slot",
        ));
    }
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, options.proposal_slot)?;
    let validators = active_validator_ids(&governance)?;
    if amendment.validators != validators {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "governance amendment validator set does not match the old active registry",
        ));
    }
    let vote = amendment
        .votes
        .iter()
        .find(|vote| vote.validator == options.validator && vote.accept)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "validator has no accepting vote in governance amendment",
            )
        })?;
    let registry_root = validator_registry_root(&registry, &validators)?;
    let registry_record = validator_registry_record(&registry, &options.validator)?;
    let key_file = read_validator_key_file(&options.validator_key_file)?;
    validate_validator_key_file(&key_file)?;
    let key_record = validator_key_record(&key_file, &options.validator)?;
    if key_record.algorithm_id != registry_record.algorithm_id
        || key_record.public_key_hex != registry_record.public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "governance signing key does not match the old active registry",
        ));
    }
    let committee_epoch = governance
        .validator_registry_updates
        .iter()
        .filter(|update| update.activation_height < options.proposal_slot)
        .count() as u64;
    let mut authorization = SignedGovernanceAuthorizationV2 {
        schema: SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2.to_string(),
        validator: options.validator,
        vote_id: vote.vote_id.clone(),
        old_registry_root: registry_root,
        committee_epoch,
        proposal_slot: options.proposal_slot,
        expires_at_height: options.expires_at_height,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        signature_hex: String::new(),
    };
    let signing_bytes =
        governance_amendment_authorization_signing_bytes(&amendment, &authorization)?;
    let private_key = Zeroizing::new(hex_to_bytes(&key_record.private_key_hex).map_err(invalid_data)?);
    authorization.signature_hex = bytes_to_hex(
        &ml_dsa_65_sign_with_context(
            &private_key,
            &signing_bytes,
            GOVERNANCE_AUTHORIZATION_SIGNATURE_CONTEXT_V2,
        )
        .map_err(invalid_data)?,
    );
    let json = serde_json::to_string_pretty(&authorization).map_err(invalid_data)?;
    atomic_write(&options.authorization_file, format!("{json}\n"))?;
    Ok(authorization)
}

pub fn assemble_signed_governance_amendment(
    options: GovernanceAmendmentAssembleOptions,
) -> io::Result<GovernanceAmendment> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, options.proposal_slot)?;
    let mut amendment = read_amendment_file(&options.amendment_file)?;
    let mut authorizations = options
        .authorization_files
        .iter()
        .map(|path| read_json_file(path, "signed governance authorization"))
        .collect::<io::Result<Vec<SignedGovernanceAuthorizationV2>>>()?;
    authorizations.sort_by(|left, right| left.validator.cmp(&right.validator));
    amendment.signed_authorizations = authorizations;
    let batch = GovernanceActionBatch::new("authorization-check", vec![amendment.clone()]);
    crate::consensus_artifacts::verify_governance_action_authorizations(
        &genesis,
        &governance,
        &registry,
        &batch,
        options.proposal_slot,
    )?;
    write_amendment_file(&options.output_file, &amendment)?;
    Ok(amendment)
}

pub fn apply_amendment(options: ApplyAmendmentOptions) -> io::Result<GovernanceAmendment> {
    let _ = options;
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "direct governance state mutation is disabled; live governance requires signed authorization and consensus admission",
    ))
}

pub fn create_cobalt_authority_transition(
    options: CobaltAuthorityTransitionCreateOptions,
) -> io::Result<postfiat_types::CobaltGovernanceAuthorityTransitionV1> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let registry = read_validator_registry_file(&options.data_dir.join(VALIDATOR_REGISTRY_FILE))?;
    ensure_cobalt_authority_transition_is_future(&store, &genesis, options.activation_height)?;
    let transition = crate::cobalt_handoff::build_unsigned_cobalt_authority_transition(
        &genesis,
        &governance,
        &registry,
        options.activation_height,
        options.cobalt_lock_hash,
        options.trust_graph_root,
    )?;
    let json = serde_json::to_string_pretty(&transition).map_err(invalid_data)?;
    atomic_write(&options.transition_file, format!("{json}\n"))?;
    Ok(transition)
}

fn ensure_cobalt_authority_transition_is_future(
    store: &NodeStore,
    genesis: &Genesis,
    activation_height: u64,
) -> io::Result<()> {
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, genesis)?;
    if activation_height <= chain_tip.height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Cobalt authority activation height {activation_height} is not after current height {}",
                chain_tip.height
            ),
        ));
    }
    Ok(())
}

pub fn sign_cobalt_authority_transition(
    options: CobaltAuthorityTransitionSignOptions,
) -> io::Result<postfiat_types::SignedCobaltAuthorityTransitionApprovalV1> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let registry = read_validator_registry_file(&options.data_dir.join(VALIDATOR_REGISTRY_FILE))?;
    let transition: postfiat_types::CobaltGovernanceAuthorityTransitionV1 =
        read_json_file(&options.transition_file, "unsigned Cobalt authority transition")?;
    crate::cobalt_handoff::verify_unsigned_cobalt_authority_transition(
        &genesis,
        &governance,
        &registry,
        &transition,
    )?;
    ensure_cobalt_authority_transition_is_future(&store, &genesis, transition.activation_height)?;
    if options.expires_at_height < transition.activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Cobalt authority approval expiry precedes activation height",
        ));
    }
    if !transition.validators.contains(&options.validator) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Cobalt authority signer is not in the active validator registry",
        ));
    }
    let registry_record = validator_registry_record(&registry, &options.validator)?;
    let key_file = read_validator_key_file(&options.validator_key_file)?;
    validate_validator_key_file(&key_file)?;
    let key_record = validator_key_record(&key_file, &options.validator)?;
    if key_record.algorithm_id != registry_record.algorithm_id
        || key_record.public_key_hex != registry_record.public_key_hex
        || genesis.validator_scheme(&key_record.algorithm_id).is_err()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Cobalt authority signing key does not match the active ML-DSA registry entry",
        ));
    }
    let mut approval = postfiat_types::SignedCobaltAuthorityTransitionApprovalV1 {
        schema: postfiat_types::SIGNED_COBALT_AUTHORITY_TRANSITION_APPROVAL_SCHEMA_V1.to_string(),
        validator: options.validator,
        old_registry_root: transition.old_registry_root.clone(),
        proposal_slot: transition.activation_height,
        expires_at_height: options.expires_at_height,
        algorithm_id:key_record.algorithm_id.clone(),
        signature_hex: String::new(),
    };
    let signing_bytes = crate::cobalt_handoff::cobalt_authority_transition_approval_signing_bytes(
        &transition,
        &approval,
    )?;
    let private_key =
        Zeroizing::new(hex_to_bytes(&key_record.private_key_hex).map_err(invalid_data)?);
    approval.signature_hex = bytes_to_hex(
        &postfiat_crypto_provider::signature::sign(
            genesis.validator_scheme(&key_record.algorithm_id).map_err(invalid_data)?, &private_key,
            crate::cobalt_handoff::COBALT_AUTHORITY_TRANSITION_SIGNATURE_CONTEXT_V1, &signing_bytes,
        )
        .map_err(invalid_data)?,
    );
    let json = serde_json::to_string_pretty(&approval).map_err(invalid_data)?;
    atomic_write(&options.approval_file, format!("{json}\n"))?;
    Ok(approval)
}

pub fn assemble_cobalt_authority_transition(
    options: CobaltAuthorityTransitionAssembleOptions,
) -> io::Result<postfiat_types::CobaltGovernanceAuthorityTransitionV1> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let registry = read_validator_registry_file(&options.data_dir.join(VALIDATOR_REGISTRY_FILE))?;
    let mut transition: postfiat_types::CobaltGovernanceAuthorityTransitionV1 =
        read_json_file(&options.transition_file, "unsigned Cobalt authority transition")?;
    crate::cobalt_handoff::verify_unsigned_cobalt_authority_transition(
        &genesis,
        &governance,
        &registry,
        &transition,
    )?;
    ensure_cobalt_authority_transition_is_future(&store, &genesis, transition.activation_height)?;
    let mut approvals = options
        .approval_files
        .iter()
        .map(|path| read_json_file(path, "signed Cobalt authority transition approval"))
        .collect::<io::Result<Vec<postfiat_types::SignedCobaltAuthorityTransitionApprovalV1>>>()?;
    approvals.sort_by(|left, right| left.validator.cmp(&right.validator));
    if approvals
        .windows(2)
        .any(|pair| pair[0].validator == pair[1].validator)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "duplicate Cobalt authority transition approval validator",
        ));
    }
    transition.approvals = approvals;
    crate::cobalt_handoff::verify_cobalt_authority_transition(
        &genesis,
        &governance,
        &registry,
        &transition,
        transition.activation_height,
    )?;
    let json = serde_json::to_string_pretty(&transition).map_err(invalid_data)?;
    atomic_write(&options.output_file, format!("{json}\n"))?;
    Ok(transition)
}

pub fn create_cobalt_authority_transition_batch(
    options: CobaltAuthorityTransitionBatchOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let registry = read_validator_registry_file(&options.data_dir.join(VALIDATOR_REGISTRY_FILE))?;
    let transition: postfiat_types::CobaltGovernanceAuthorityTransitionV1 =
        read_json_file(&options.transition_file, "signed Cobalt authority transition")?;
    ensure_cobalt_authority_transition_is_future(&store, &genesis, transition.activation_height)?;
    crate::cobalt_handoff::verify_cobalt_authority_transition(
        &genesis,
        &governance,
        &registry,
        &transition,
        transition.activation_height,
    )?;
    let batch =
        build_governance_action_batch_with_cobalt_authority_transition(&genesis, transition)?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn create_governance_batch(
    options: GovernanceBatchOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let amendments = options
        .amendment_file
        .as_deref()
        .map(read_amendment_file)
        .transpose()?
        .into_iter()
        .collect::<Vec<_>>();
    for amendment in &amendments {
        verify_governance_amendment_evidence(&genesis, amendment)?;
    }
    let registry_updates = options
        .registry_update_file
        .as_deref()
        .map(read_validator_registry_update_file)
        .transpose()?
        .into_iter()
        .collect::<Vec<_>>();
    let domain = cobalt_domain(&genesis);
    for update in &registry_updates {
        verify_cobalt_validator_registry_update(&domain, update)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    }
    if amendments.is_empty() && registry_updates.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "governance batch requires an amendment or validator registry update",
        ));
    }
    let batch = build_governance_action_batch(&genesis, amendments, registry_updates)?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn create_fastswap_governance_bootstrap(
    options: FastSwapGovernanceBootstrapOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let raw = read_bounded_json_text_file(&options.payload_file, "FastSwap bootstrap payload")?;
    let payload = serde_json::from_str::<postfiat_types::FastSwapGovernanceBootstrapPayloadV1>(
        &raw,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    payload
        .validate_payload()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid FastSwap bootstrap payload"))?;
    if payload.committee.domain.chain.chain_id != genesis.chain_id
        || bytes_to_hex(&payload.committee.domain.chain.genesis_hash.0) != genesis_hash(&genesis)
        || payload.committee.domain.chain.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastSwap bootstrap payload domain does not match genesis",
        ));
    }
    let bootstrap_id = payload
        .bootstrap_id()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid FastSwap bootstrap id"))?;
    let kind = format!(
        "{}{}",
        postfiat_types::FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1,
        bytes_to_hex(&bootstrap_id.0)
    );
    let domain = cobalt_domain(&genesis);
    let mut config = EssentialSubsetConfig::all_of(options.validators);
    if let Some(quorum) = governance_bft_draft_quorum(&store, &genesis, config.validators.len())? {
        config.quorum = quorum;
    }
    let lifecycle = GovernanceAmendmentLifecycle {
        activation_height: options.activation_height,
        veto_until_height: options.veto_until_height,
        paused: options.paused,
    };
    let amendment = ratify_governance_amendment_with_lifecycle(
        &domain,
        &config,
        &kind,
        postfiat_types::FASTSWAP_SCHEMA_VERSION_V1,
        options.support,
        lifecycle,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    write_amendment_file(&options.amendment_file, &amendment)?;
    let bootstrap = postfiat_types::FastSwapGovernanceBootstrapV1 { amendment, payload };
    let batch = build_governance_action_batch_with_fastswap_bootstraps(&genesis, vec![bootstrap])?;
    verify_governance_action_batch_id(&genesis, &batch)?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn assemble_signed_fastswap_governance_bootstrap(
    options: SignedFastSwapGovernanceBootstrapOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, options.proposal_slot)?;
    let raw = read_bounded_json_text_file(&options.payload_file, "FastSwap bootstrap payload")?;
    let payload = serde_json::from_str::<postfiat_types::FastSwapGovernanceBootstrapPayloadV1>(
        &raw,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let amendment = read_amendment_file(&options.signed_amendment_file)?;
    let bootstrap = postfiat_types::FastSwapGovernanceBootstrapV1 { amendment, payload };
    let batch = build_governance_action_batch_with_fastswap_bootstraps(&genesis, vec![bootstrap])?;
    verify_governance_action_batch_id(&genesis, &batch)?;
    crate::consensus_artifacts::verify_governance_action_authorizations(
        &genesis,
        &governance,
        &registry,
        &batch,
        options.proposal_slot,
    )?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn create_fastpay_recovery_governance_bootstrap(
    options: FastPayRecoveryGovernanceBootstrapOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let raw = read_bounded_json_text_file(&options.payload_file, "FastPay recovery payload")?;
    let payload = serde_json::from_str::<postfiat_types::FastPayRecoveryGovernancePayloadV1>(
        &raw,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    payload
        .payload_bytes()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if payload.committee.chain_id != genesis.chain_id
        || payload.committee.genesis_hash != genesis_hash(&genesis)
        || payload.committee.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay recovery payload domain does not match genesis",
        ));
    }
    let batch = unsigned_fastpay_recovery_governance_batch(
        &genesis,
        payload,
        options.validators,
        options.support,
        options.veto_until_height,
    )?;
    write_amendment_file(
        &options.amendment_file,
        &batch.fastpay_recovery_bootstraps[0].amendment,
    )?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

/// Builds the unsigned governance batch that carries a FastPay recovery
/// payload. Validator authorizations are added later by
/// `governance-authorization-sign` and the `-assemble` command.
pub fn unsigned_fastpay_recovery_governance_batch(
    genesis: &Genesis,
    payload: postfiat_types::FastPayRecoveryGovernancePayloadV1,
    validators: Vec<String>,
    support: Vec<String>,
    veto_until_height: u64,
) -> io::Result<GovernanceActionBatch> {
    let kind = format!(
        "{}{}",
        postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
        payload
            .payload_id()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
    );
    let domain = cobalt_domain(genesis);
    // The BFT quorum of the validator set, the minimum the FastPay committee
    // rules v1 accept. `support` names who will sign: all validators by
    // default, or the ones that are up.
    let mut config = EssentialSubsetConfig::all_of(validators);
    config.quorum = bft_quorum_threshold(config.validators.len())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
    let amendment = ratify_governance_amendment_with_lifecycle(
        &domain,
        &config,
        &kind,
        postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1,
        support,
        GovernanceAmendmentLifecycle {
            // The payload hash binds the future feature activation. The
            // governance action itself must be committable before that height.
            activation_height: 0,
            veto_until_height,
            paused: false,
        },
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let bootstrap = postfiat_types::FastPayRecoveryGovernanceBootstrapV1 { amendment, payload };
    bootstrap
        .validate_payload_binding_with_profile(genesis.validator_profile.is_some())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let batch = build_governance_action_batch_with_fastpay_recovery_bootstrap(genesis, bootstrap)?;
    verify_governance_action_batch_id(genesis, &batch)?;
    Ok(batch)
}

pub fn assemble_signed_fastpay_recovery_governance_bootstrap(
    options: SignedFastPayRecoveryGovernanceBootstrapOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, options.proposal_slot)?;
    let raw = read_bounded_json_text_file(&options.payload_file, "FastPay recovery payload")?;
    let payload = serde_json::from_str::<postfiat_types::FastPayRecoveryGovernancePayloadV1>(
        &raw,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let amendment = read_amendment_file(&options.signed_amendment_file)?;
    let bootstrap = postfiat_types::FastPayRecoveryGovernanceBootstrapV1 { amendment, payload };
    bootstrap
        .validate_payload_binding_with_profile(genesis.validator_profile.is_some())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let batch =
        build_governance_action_batch_with_fastpay_recovery_bootstrap(&genesis, bootstrap)?;
    verify_governance_action_batch_id(&genesis, &batch)?;
    crate::consensus_artifacts::verify_governance_action_authorizations(
        &genesis,
        &governance,
        &registry,
        &batch,
        options.proposal_slot,
    )?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

fn decode_tier4_finality_bootstrap(
    raw: Option<&str>,
) -> io::Result<(
    Option<postfiat_types::EthereumArbitrumFinalityStateV2>,
    Option<postfiat_types::PfUsdcArcFinalityStateV1>,
)> {
    let Some(raw) = raw else {
        return Ok((None, None));
    };
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    match value.get("schema").and_then(serde_json::Value::as_str) {
        Some(postfiat_types::ETHEREUM_ARBITRUM_FINALITY_STATE_SCHEMA_V2) => {
            let state = serde_json::from_value(value)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            Ok((Some(state), None))
        }
        Some(postfiat_types::PFUSDC_ARC_FINALITY_STATE_SCHEMA_V1) => {
            let state = serde_json::from_value(value)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            Ok((None, Some(state)))
        }
        // A beacon anchor is a valid bootstrap file, just not for these two
        // lanes; decode_beacon_finality_bootstrap below picks it up.
        Some(postfiat_types::PFUSDC_BEACON_FINALITY_STATE_SCHEMA_V1) => Ok((None, None)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported Tier-4 finality bootstrap schema",
        )),
    }
}

/// Decode an Ethereum beacon finality anchor (R2-1) from the same bootstrap
/// file. Returns None when the file holds an Arbitrum or Arc anchor instead.
fn decode_beacon_finality_bootstrap(
    raw: Option<&str>,
) -> io::Result<Option<postfiat_types::PfUsdcBeaconFinalityStateV1>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if value.get("schema").and_then(serde_json::Value::as_str)
        != Some(postfiat_types::PFUSDC_BEACON_FINALITY_STATE_SCHEMA_V1)
    {
        return Ok(None);
    }
    let state: postfiat_types::PfUsdcBeaconFinalityStateV1 = serde_json::from_value(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    state
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some(state))
}

pub fn create_vault_bridge_route_profile_governance(
    options: VaultBridgeRouteProfileGovernanceOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let raw = read_bounded_json_text_file(&options.profile_file, "vault bridge route profile")?;
    let profile = serde_json::from_str::<postfiat_types::VaultBridgeRouteProfileV1>(&raw)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    profile
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let finality_bootstrap_raw = options
        .tier4_finality_bootstrap_file
        .as_ref()
        .map(|path| read_bounded_json_text_file(path, "Tier-4 finality bootstrap"))
        .transpose()?;
    let (tier4_finality_bootstrap, arc_finality_bootstrap) =
        decode_tier4_finality_bootstrap(finality_bootstrap_raw.as_deref())?;
    let beacon_finality_bootstrap =
        decode_beacon_finality_bootstrap(finality_bootstrap_raw.as_deref())?;
    // The amendment kind must commit to any bootstrap the activation carries,
    // or the validators sign only the profile and the anchor can be swapped
    // after signing.
    let kind = match (arc_finality_bootstrap.as_ref(), beacon_finality_bootstrap.as_ref()) {
        (Some(state), _) => postfiat_types::vault_bridge_arc_route_amendment_kind_v2(&profile, state),
        (None, Some(state)) => {
            postfiat_types::vault_bridge_beacon_route_amendment_kind_v2(&profile, state)
        }
        (None, None) => postfiat_types::vault_bridge_route_amendment_kind(&profile),
    }
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let domain = cobalt_domain(&genesis);
    let mut config = EssentialSubsetConfig::all_of(options.validators);
    let is_solana_exit_registration = kind.ends_with(postfiat_types::solana_exit::custody(&genesis.chain_id).profile_hash)
        && profile == postfiat_types::solana_exit::custody(&genesis.chain_id).descriptor();
    if !is_solana_exit_registration
        || crate::cobalt_authority::active(&genesis, next_block_height_from_chain_tip(&store, &genesis)?)
    {
        if let Some(quorum) = governance_bft_draft_quorum(&store, &genesis, config.validators.len())?
        {
            config.quorum = quorum;
        }
    }
    let amendment = ratify_governance_amendment_with_lifecycle(
        &domain,
        &config,
        &kind,
        profile.route_epoch,
        options.support,
        GovernanceAmendmentLifecycle {
            activation_height: profile.activation_height,
            veto_until_height: options.veto_until_height,
            paused: false,
        },
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    write_amendment_file(&options.amendment_file, &amendment)?;
    let activation = postfiat_types::VaultBridgeRouteProfileActivationV1 {
        schema: if arc_finality_bootstrap.is_some() {
            postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2
        } else {
            postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1
        }.to_string(),
        profile,
        amendment,
        tier4_finality_bootstrap,
        arc_finality_bootstrap,
        beacon_finality_bootstrap,
    };
    let batch = build_governance_action_batch_with_vault_bridge_route_profile_activation(
        &genesis,
        activation,
    )?;
    verify_governance_action_batch_id(&genesis, &batch)?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn assemble_signed_vault_bridge_route_profile_governance(
    options: SignedVaultBridgeRouteProfileGovernanceOptions,
) -> io::Result<GovernanceActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, options.proposal_slot)?;
    let raw = read_bounded_json_text_file(&options.profile_file, "vault bridge route profile")?;
    let profile = serde_json::from_str::<postfiat_types::VaultBridgeRouteProfileV1>(&raw)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let amendment = read_amendment_file(&options.signed_amendment_file)?;
    let finality_bootstrap_raw = options
        .tier4_finality_bootstrap_file
        .as_ref()
        .map(|path| {
            read_bounded_json_text_file(path, "Tier-4 finality bootstrap")
        })
        .transpose()?;
    let (tier4_finality_bootstrap, arc_finality_bootstrap) =
        decode_tier4_finality_bootstrap(finality_bootstrap_raw.as_deref())?;
    let beacon_finality_bootstrap =
        decode_beacon_finality_bootstrap(finality_bootstrap_raw.as_deref())?;
    let activation = postfiat_types::VaultBridgeRouteProfileActivationV1 {
        schema: if arc_finality_bootstrap.is_some() {
            postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2
        } else {
            postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1
        }.to_string(),
        profile,
        amendment,
        tier4_finality_bootstrap,
        arc_finality_bootstrap,
        beacon_finality_bootstrap,
    };
    let batch = build_governance_action_batch_with_vault_bridge_route_profile_activation(
        &genesis,
        activation,
    )?;
    verify_governance_action_batch_id(&genesis, &batch)?;
    if crate::solana_exit_governance::registers_descriptor(&batch) {
        crate::solana_exit_governance::require_operator_release(
            &genesis.chain_id, &genesis_hash(&genesis), options.proposal_slot)?;
    }
    crate::consensus_artifacts::verify_governance_action_authorizations(
        &genesis,
        &governance,
        &registry,
        &batch,
        options.proposal_slot,
    )?;
    write_governance_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn validator_registry_root_report(
    options: ValidatorRegistryRootOptions,
) -> io::Result<ValidatorRegistryRootReport> {
    let store = NodeStore::new(&options.data_dir);
    if options.validators.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "validators must be nonempty",
        ));
    }
    let registry_path = options
        .registry_file
        .unwrap_or_else(|| store.data_dir().join(VALIDATOR_REGISTRY_FILE));
    let registry = read_validator_registry_file(&registry_path)?;
    let registry_root = validator_registry_root(&registry, &options.validators)?;
    Ok(ValidatorRegistryRootReport {
        schema: "postfiat-validator-registry-root-v1".to_string(),
        validator_count: options.validators.len(),
        validators: options.validators,
        registry_root,
    })
}

pub fn create_validator_registry_update(
    options: ValidatorRegistryUpdateOptions,
) -> io::Result<ValidatorRegistryUpdateRecord> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let domain = cobalt_domain(&genesis);
    let mut config = EssentialSubsetConfig::all_of(options.validators);
    if let Some(quorum) = governance_bft_draft_quorum(&store, &genesis, config.validators.len())? {
        config.quorum = quorum;
    }
    let previous_record = options
        .previous_record_file
        .as_deref()
        .map(read_validator_registry_entry_file)
        .transpose()?;
    let new_record = options
        .new_record_file
        .as_deref()
        .map(read_validator_registry_entry_file)
        .transpose()?;
    let request = ValidatorRegistryUpdateRequest {
        activation_height: options.activation_height,
        previous_registry_root: options.previous_registry_root,
        new_registry_root: options.new_registry_root,
        previous_trust_graph_root: None,
        new_trust_graph_root: None,
        trust_graph_transition_id: None,
        previous_validators: options.previous_validators,
        new_validators: options.new_validators,
        operation: options.operation,
        subject_node_id: options.subject_node_id,
        previous_record,
        new_record,
    };
    let update = certify_validator_registry_update(&domain, &config, request, options.support)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    write_validator_registry_update_file(&options.update_file, &update)?;
    Ok(update)
}

pub fn sign_validator_registry_update_authorization(
    options: ValidatorRegistryAuthorizationSignOptions,
) -> io::Result<SignedGovernanceAuthorizationV2> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let update = read_validator_registry_update_file(&options.update_file)?;
    let domain = cobalt_domain(&genesis);
    verify_cobalt_validator_registry_update(&domain, &update)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
    let expected_slot = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    if options.proposal_slot != expected_slot {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "validator registry proposal slot {} does not match next block height {expected_slot}",
                options.proposal_slot
            ),
        ));
    }
    if options.expires_at_height < options.proposal_slot {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "validator registry authorization expiry precedes proposal slot",
        ));
    }
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, options.proposal_slot)?;
    let validators = active_validator_ids(&governance)?;
    let registry_root = validator_registry_root(&registry, &validators)?;
    if update.validators != validators || update.previous_registry_root != registry_root {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "validator registry update does not bind the old active registry",
        ));
    }
    let vote = update
        .votes
        .iter()
        .find(|vote| vote.validator == options.validator && vote.accept)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "validator has no accepting vote in validator registry update",
            )
        })?;
    let registry_record = validator_registry_record(&registry, &options.validator)?;
    let key_file = read_validator_key_file(&options.validator_key_file)?;
    validate_validator_key_file(&key_file)?;
    let key_record = validator_key_record(&key_file, &options.validator)?;
    if key_record.algorithm_id != registry_record.algorithm_id
        || key_record.public_key_hex != registry_record.public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "validator registry signing key does not match the old active registry",
        ));
    }
    let committee_epoch = governance
        .validator_registry_updates
        .iter()
        .filter(|existing| existing.activation_height < options.proposal_slot)
        .count() as u64;
    let mut authorization = SignedGovernanceAuthorizationV2 {
        schema: SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2.to_string(),
        validator: options.validator,
        vote_id: vote.vote_id.clone(),
        old_registry_root: registry_root,
        committee_epoch,
        proposal_slot: options.proposal_slot,
        expires_at_height: options.expires_at_height,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        signature_hex: String::new(),
    };
    let signing_bytes =
        validator_registry_update_authorization_signing_bytes(&update, &authorization)?;
    let private_key = Zeroizing::new(hex_to_bytes(&key_record.private_key_hex).map_err(invalid_data)?);
    authorization.signature_hex = bytes_to_hex(
        &ml_dsa_65_sign_with_context(
            &private_key,
            &signing_bytes,
            GOVERNANCE_AUTHORIZATION_SIGNATURE_CONTEXT_V2,
        )
        .map_err(invalid_data)?,
    );
    let json = serde_json::to_string_pretty(&authorization).map_err(invalid_data)?;
    atomic_write(&options.authorization_file, format!("{json}\n"))?;
    Ok(authorization)
}

pub fn assemble_signed_validator_registry_update(
    options: ValidatorRegistryUpdateAssembleOptions,
) -> io::Result<ValidatorRegistryUpdateRecord> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, options.proposal_slot)?;
    let mut update = read_validator_registry_update_file(&options.update_file)?;
    let mut authorizations = options
        .authorization_files
        .iter()
        .map(|path| read_json_file(path, "signed validator registry authorization"))
        .collect::<io::Result<Vec<SignedGovernanceAuthorizationV2>>>()?;
    authorizations.sort_by(|left, right| left.validator.cmp(&right.validator));
    update.signed_authorizations = authorizations;
    let batch = GovernanceActionBatch::with_registry_updates(
        "authorization-check",
        Vec::new(),
        vec![update.clone()],
    );
    crate::consensus_artifacts::verify_governance_action_authorizations(
        &genesis,
        &governance,
        &registry,
        &batch,
        options.proposal_slot,
    )?;
    write_validator_registry_update_file(&options.output_file, &update)?;
    Ok(update)
}

pub fn verify_validator_registry_update_file(
    options: ValidatorRegistryUpdateVerifyOptions,
) -> io::Result<ValidatorRegistryUpdateVerificationReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let domain = cobalt_domain(&genesis);
    let update = read_validator_registry_update_file(&options.update_file)?;
    verify_cobalt_validator_registry_update(&domain, &update)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let previous_validators = validator_registry_update_previous_validators(&update);
    let new_validators = validator_registry_update_new_validators(&update);

    let previous_registry_root_verified = if let Some(path) = options.previous_registry_file {
        let registry = read_validator_registry_file(&path)?;
        let root = validator_registry_root(&registry, &previous_validators)?;
        if root != update.previous_registry_root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "previous validator registry root mismatch",
            ));
        }
        true
    } else {
        false
    };
    let new_registry_root_verified = if let Some(path) = options.new_registry_file {
        let registry = read_validator_registry_file(&path)?;
        let root = validator_registry_root(&registry, &new_validators)?;
        if root != update.new_registry_root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "new validator registry root mismatch",
            ));
        }
        true
    } else {
        false
    };

    Ok(ValidatorRegistryUpdateVerificationReport {
        schema: "postfiat-validator-registry-update-verification-v1".to_string(),
        verified: true,
        update_id: update.update_id,
        operation: update.operation,
        subject_node_id: update.subject_node_id,
        activation_height: update.activation_height,
        previous_registry_root: update.previous_registry_root,
        new_registry_root: update.new_registry_root,
        previous_registry_root_verified,
        new_registry_root_verified,
        previous_validator_count: previous_validators.len(),
        new_validator_count: new_validators.len(),
        support_count: update.support.len(),
        vote_count: update.votes.len(),
    })
}

pub fn apply_validator_registry_update(
    options: ValidatorRegistryUpdateApplyOptions,
) -> io::Result<ValidatorRegistryUpdateApplyReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let domain = cobalt_domain(&genesis);
    let update = read_validator_registry_update_file(&options.update_file)?;
    verify_cobalt_validator_registry_update(&domain, &update)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if options.current_height < update.activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "validator registry update activation height not reached",
        ));
    }

    let previous_validators = validator_registry_update_previous_validators(&update);
    let new_validators = validator_registry_update_new_validators(&update);
    let previous_registry_path = options
        .previous_registry_file
        .unwrap_or_else(|| store.data_dir().join(VALIDATOR_REGISTRY_FILE));
    let output = options.output_registry_file.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "registry projection requires an explicit offline output file",
        )
    })?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let name = output.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "missing offline registry filename",
        )
    })?;
    if parent.starts_with(store.data_dir().canonicalize()?)
        || name == VALIDATOR_REGISTRY_FILE
        || name == VALIDATOR_REGISTRY_GENESIS_FILE
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "use an offline output outside the node directory with a non-resident filename",
        ));
    }
    let output_registry_path = parent.join(name);
    let mut registry = read_validator_registry_file(&previous_registry_path)?;
    apply_verified_validator_registry_update_to_registry(
        &genesis,
        &mut registry,
        &update,
        options.current_height,
        "validator registry update apply",
    )?;
    crate::storage_activation_cli::write_exclusive_json(
        &output_registry_path,
        &registry,
        "offline registry",
    )?;

    Ok(ValidatorRegistryUpdateApplyReport {
        schema: "postfiat-validator-registry-update-apply-v1".to_string(),
        applied: true,
        update_id: update.update_id,
        operation: update.operation,
        subject_node_id: update.subject_node_id,
        activation_height: update.activation_height,
        current_height: options.current_height,
        previous_registry_root: update.previous_registry_root,
        new_registry_root: update.new_registry_root,
        previous_validator_count: previous_validators.len(),
        new_validator_count: new_validators.len(),
        output_registry_file: output_registry_path.display().to_string(),
    })
}

pub fn verify_validator_registry_lifecycle_replay_bundle(
    options: ValidatorRegistryLifecycleReplayVerifyOptions,
) -> io::Result<ValidatorRegistryLifecycleReplayVerifyReport> {
    let bundle: ValidatorRegistryLifecycleReplayBundle = read_json_file(
        &options.bundle_file,
        "validator registry lifecycle replay bundle",
    )?;
    if bundle.schema != "postfiat-validator-registry-lifecycle-replay-bundle-v0" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported validator registry lifecycle replay bundle schema `{}`",
                bundle.schema
            ),
        ));
    }
    if bundle.initial_validators.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "validator registry lifecycle replay initial validator set is empty",
        ));
    }
    if bundle.ordered_updates.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "validator registry lifecycle replay has no updates",
        ));
    }
    let domain = CobaltDomain {
        chain_id: bundle.chain_id.clone(),
        genesis_hash: bundle.genesis_hash.clone(),
        protocol_version: bundle.protocol_version,
    };
    let mut registry = bundle.initial_registry.clone();
    let mut current_validators = bundle.initial_validators.clone();
    let initial_registry_root = validator_registry_root(&registry, &current_validators)?;
    let first_previous_validators =
        validator_registry_update_previous_validators(&bundle.ordered_updates[0]);
    if current_validators != first_previous_validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "validator registry lifecycle replay initial validators do not match first update",
        ));
    }

    let mut seen_update_ids = HashSet::new();
    let mut operations = Vec::with_capacity(bundle.ordered_updates.len());
    let mut update_ids = Vec::with_capacity(bundle.ordered_updates.len());
    for (index, update) in bundle.ordered_updates.iter().enumerate() {
        if update.chain_id != domain.chain_id
            || update.genesis_hash != domain.genesis_hash
            || update.protocol_version != domain.protocol_version
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("validator registry lifecycle replay update {index} domain mismatch"),
            ));
        }
        if !seen_update_ids.insert(update.update_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate validator registry lifecycle replay update id",
            ));
        }
        let previous_validators = validator_registry_update_previous_validators(update);
        if previous_validators != current_validators {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator registry lifecycle replay update {index} validator order mismatch"
                ),
            ));
        }
        current_validators = apply_verified_validator_registry_update_to_registry_for_domain(
            &domain,
            &mut registry,
            update,
            update.activation_height,
            "validator registry lifecycle replay",
        )?;
        operations.push(update.operation.clone());
        update_ids.push(update.update_id.clone());
    }

    if current_validators != bundle.final_validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "validator registry lifecycle replay final validators mismatch",
        ));
    }
    let final_registry_root = validator_registry_root(&registry, &bundle.final_validators)?;
    if final_registry_root != bundle.final_registry_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "validator registry lifecycle replay final registry root mismatch",
        ));
    }

    Ok(ValidatorRegistryLifecycleReplayVerifyReport {
        schema: "postfiat-validator-registry-lifecycle-replay-verify-v0".to_string(),
        verified: true,
        bundle_file: options.bundle_file.display().to_string(),
        chain_id: domain.chain_id,
        genesis_hash: domain.genesis_hash,
        protocol_version: domain.protocol_version,
        initial_validator_count: bundle.initial_validators.len(),
        final_validator_count: bundle.final_validators.len(),
        initial_registry_root,
        final_registry_root,
        update_count: bundle.ordered_updates.len(),
        latest_update_id: update_ids.last().cloned().unwrap_or_default(),
        operations,
        update_ids,
    })
}

pub fn verify_governance_replay_package(
    options: GovernanceReplayVerifyOptions,
) -> io::Result<GovernanceReplayVerifyReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let genesis_hash = genesis_hash(&genesis);
    let package: GovernanceReplayPackage =
        read_json_file(&options.package_file, "governance replay package")?;
    if package.schema != "postfiat-governance-replay-package-v0" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported governance replay package schema `{}`",
                package.schema
            ),
        ));
    }
    if package
        .chain_id
        .as_ref()
        .is_some_and(|chain_id| chain_id != &genesis.chain_id)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance replay package chain id mismatch",
        ));
    }
    if package
        .genesis_hash
        .as_ref()
        .is_some_and(|hash| hash != &genesis_hash)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance replay package genesis hash mismatch",
        ));
    }
    if package
        .protocol_version
        .is_some_and(|version| version != genesis.protocol_version)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance replay package protocol version mismatch",
        ));
    }

    let previous_registry_file =
        resolve_governance_replay_path(&options.package_file, &package.previous_registry_file)?;
    let update_file = resolve_governance_replay_path(&options.package_file, &package.update_file)?;
    let new_registry_file =
        resolve_governance_replay_path(&options.package_file, &package.new_registry_file)?;

    let update = read_validator_registry_update_file(&update_file)?;
    if package
        .expected_update_id
        .as_ref()
        .is_some_and(|expected| expected != &update.update_id)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance replay package expected update id mismatch",
        ));
    }
    let genesis_bundle_report = if let Some(bundle_file) = package.genesis_bundle_file.as_deref() {
        let bundle_file = resolve_governance_replay_path(&options.package_file, bundle_file)?;
        let report = verify_governance_genesis_bundle(GovernanceGenesisVerifyOptions {
            data_dir: options.data_dir.clone(),
            bundle_file,
        })?;
        if report.registry_root != update.previous_registry_root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance replay package genesis registry root does not match previous registry root",
            ));
        }
        Some(report)
    } else {
        None
    };

    let update_report =
        verify_validator_registry_update_file(ValidatorRegistryUpdateVerifyOptions {
            data_dir: options.data_dir.clone(),
            update_file: update_file.clone(),
            previous_registry_file: Some(previous_registry_file),
            new_registry_file: Some(new_registry_file.clone()),
        })?;

    let (governance_batch_verified, governance_batch_id, governance_batch_contains_update) =
        if let Some(batch_file) = package.governance_batch_file.as_deref() {
            let batch_file = resolve_governance_replay_path(&options.package_file, batch_file)?;
            let batch = read_governance_action_batch_file(&batch_file)?;
            verify_governance_action_batch_id(&genesis, &batch)?;
            if package
                .expected_batch_id
                .as_ref()
                .is_some_and(|expected| expected != &batch.batch_id)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "governance replay package expected batch id mismatch",
                ));
            }
            let contains_update = batch
                .validator_registry_updates
                .iter()
                .any(|candidate| candidate.update_id == update.update_id);
            if !contains_update {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "governance replay batch does not contain the registry update",
                ));
            }
            (true, batch.batch_id, true)
        } else {
            (false, String::new(), false)
        };

    let amendment_replay_report =
        if let Some(bundle_file) = package.amendment_replay_bundle_file.as_deref() {
            let bundle_file = resolve_governance_replay_path(&options.package_file, bundle_file)?;
            let report = verify_governance_amendment_replay_bundle(
                GovernanceAmendmentReplayVerifyOptions { bundle_file },
            )?;
            if report.chain_id.as_str() != genesis.chain_id.as_str()
                || report.genesis_hash.as_str() != genesis_hash.as_str()
                || report.protocol_version != genesis.protocol_version
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "governance replay package amendment replay domain mismatch",
                ));
            }
            Some(report)
        } else {
            None
        };

    let post_change =
        if let Some(certificate_file) = package.post_change_certificate_file.as_deref() {
            let block_file = package.post_change_block_file.as_deref().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "post-change certificate requires post_change_block_file",
                )
            })?;
            let block_file = resolve_governance_replay_path(&options.package_file, block_file)?;
            let certificate_file =
                resolve_governance_replay_path(&options.package_file, certificate_file)?;
            let batch_file = package
                .post_change_batch_file
                .as_deref()
                .map(|path| resolve_governance_replay_path(&options.package_file, path))
                .transpose()?;
            let registry = read_validator_registry_file(&new_registry_file)?;
            let block = read_block_record_file(&block_file, "post-change block record", genesis.large_block_files())?;
            if block.header.height < update.activation_height {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "post-change block height is before registry update activation",
                ));
            }
            if block.header.certificate_id.trim().is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "post-change block has empty certificate id",
                ));
            }
            let certificate = read_block_certificate_file(&certificate_file)?;
            if certificate.certificate_id != block.header.certificate_id {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "post-change certificate id does not match block header",
                ));
            }
            if certificate
                .block_hash
                .as_ref()
                .is_some_and(|hash| hash != &block.header.block_hash)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "post-change certificate block hash does not match block header",
                ));
            }
            if certificate.proposal_hash.is_some() && batch_file.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "post-change certificate with proposal hash requires post_change_batch_file",
                ));
            }
            let evidence = BlockEvidence::from_block(&block);
            let expected_proposal_hash = if certificate.proposal_hash.is_some() {
                let batch_file = batch_file.as_ref().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "post-change batch file is required for proposal hash verification",
                    )
                })?;
                let payload_json = canonical_governance_replay_batch_payload_json(
                    &block.header.batch_kind,
                    batch_file,
                )?;
                let payload_hash = batch_archive_payload_hash(
                    &genesis,
                    &block.header.batch_kind,
                    &block.header.batch_id,
                    &payload_json,
                )?;
                Some(block_proposal_hash_from_evidence(
                    &genesis,
                    &evidence,
                    &payload_hash,
                )?)
            } else {
                None
            };
            if genesis.validator_profile.is_some() {
                return Err(invalid_data("legacy registry replay bundle cannot attest a profile registry transition"));
            }
            // This offline package supplies a verified update and its two registries.
            let expected = validator_registry_update_new_validators(&update);
            let projected;
            let (names, signing_registry) = if genesis.compact_votes_at(evidence.height) {
                let mut history = GovernanceState::new(genesis.validator_count);
                set_active_validator_ids(&mut history, expected.clone())?;
                history.validator_registry_updates.push(update.clone());
                projected = consensus_artifacts::vote_registry_at(&genesis, &history, &registry, evidence.height)?;
                (&projected.0, &projected.1)
            } else {
                (&expected, &registry)
            };
            verify_external_block_certificate(
                &genesis,
                &evidence,
                &certificate,
                expected_proposal_hash.as_deref(),
                signing_registry,
                names,
            )?;
            if certificate.certificate.registry_root != update.new_registry_root {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "post-change certificate registry root does not match registry update new root",
                ));
            }
            Some((
                block.header.height,
                certificate.certificate_id,
                certificate.certificate.registry_root,
            ))
        } else {
            None
        };

    Ok(GovernanceReplayVerifyReport {
        schema: "postfiat-governance-replay-verify-v0".to_string(),
        verified: true,
        package_file: options.package_file.display().to_string(),
        chain_id: genesis.chain_id,
        genesis_hash,
        protocol_version: genesis.protocol_version,
        update_id: update_report.update_id,
        operation: update_report.operation,
        subject_node_id: update_report.subject_node_id,
        activation_height: update_report.activation_height,
        previous_registry_root: update_report.previous_registry_root,
        new_registry_root: update_report.new_registry_root,
        previous_registry_root_verified: update_report.previous_registry_root_verified,
        new_registry_root_verified: update_report.new_registry_root_verified,
        previous_validator_count: update_report.previous_validator_count,
        new_validator_count: update_report.new_validator_count,
        support_count: update_report.support_count,
        vote_count: update_report.vote_count,
        governance_genesis_bundle_verified: genesis_bundle_report.is_some(),
        governance_genesis_bundle_hash: genesis_bundle_report
            .as_ref()
            .map(|report| report.bundle_hash.clone()),
        governance_genesis_registry_root: genesis_bundle_report
            .as_ref()
            .map(|report| report.registry_root.clone()),
        governance_genesis_operator_manifest_count: genesis_bundle_report
            .as_ref()
            .map(|report| report.operator_manifest_count),
        governance_batch_verified,
        governance_batch_id,
        governance_batch_contains_update,
        amendment_replay_verified: amendment_replay_report.is_some(),
        amendment_replay_bundle_file: amendment_replay_report
            .as_ref()
            .map(|report| report.bundle_file.clone()),
        amendment_replay_amendment_count: amendment_replay_report
            .as_ref()
            .map(|report| report.amendment_count),
        amendment_replay_activation_record_count: amendment_replay_report
            .as_ref()
            .map(|report| report.activation_record_count),
        amendment_replay_supersession_record_count: amendment_replay_report
            .as_ref()
            .map(|report| report.supersession_record_count),
        amendment_replay_rollback_record_count: amendment_replay_report
            .as_ref()
            .map(|report| report.rollback_record_count),
        post_change_certificate_verified: post_change.is_some(),
        post_change_block_height: post_change.as_ref().map(|(height, _, _)| *height),
        post_change_certificate_id: post_change
            .as_ref()
            .map(|(_, certificate_id, _)| certificate_id.clone()),
        post_change_certificate_registry_root: post_change.map(|(_, _, root)| root),
    })
}

pub fn verify_governance_amendment_replay_bundle(
    options: GovernanceAmendmentReplayVerifyOptions,
) -> io::Result<GovernanceAmendmentReplayVerifyReport> {
    let bundle: GovernanceAmendmentReplayBundle =
        read_json_file(&options.bundle_file, "governance amendment replay bundle")?;
    if bundle.schema != "postfiat-cobalt-amendment-replay-bundle-v0" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported governance amendment replay bundle schema `{}`",
                bundle.schema
            ),
        ));
    }
    verify_governance_amendment_replay_counts(&bundle)?;

    let first = bundle.ordered_amendments.first().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay bundle has no amendments",
        )
    })?;
    let domain = CobaltDomain {
        chain_id: first.chain_id.clone(),
        genesis_hash: first.genesis_hash.clone(),
        protocol_version: first.protocol_version,
    };
    let mut seen_amendment_ids = HashSet::new();
    for (index, amendment) in bundle.ordered_amendments.iter().enumerate() {
        let record = bundle.ordered_activation_records.get(index)
            .ok_or_else(|| invalid_data("missing amendment activation record"))?;
        postfiat_consensus_cobalt::verify_governance_amendment_at(
            &domain, amendment, record.activated_height,
        )
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if consensus_artifacts::requires_signed_pq_governance(amendment) {
            return Err(io::Error::new(io::ErrorKind::InvalidData,
                "PQ governance requires certified block replay with the historical validator registry"));
        }
        if !seen_amendment_ids.insert(amendment.amendment_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment replay amendment id",
            ));
        }
    }

    let mut replay = GovernanceState::new(initial_amendment_replay_validator_count(&bundle));
    verify_governance_amendment_replay_activation_records(&bundle, &mut replay)?;
    verify_governance_amendment_replay_supersession_records(&domain, &bundle)?;
    verify_governance_amendment_replay_rollback_records(&domain, &bundle)?;
    verify_governance_amendment_replay_final_state(&bundle, &replay)?;

    Ok(GovernanceAmendmentReplayVerifyReport {
        schema: "postfiat-governance-amendment-replay-verify-v0".to_string(),
        verified: true,
        bundle_file: options.bundle_file.display().to_string(),
        chain_id: domain.chain_id,
        genesis_hash: domain.genesis_hash,
        protocol_version: domain.protocol_version,
        active_validator_count: replay.active_validator_count,
        crypto_policy_version: replay.crypto_policy_version,
        bridge_witness_epoch: replay.bridge_witness_epoch,
        authority_mode: replay.authority_mode,
        amendment_count: bundle.ordered_amendments.len(),
        latest_amendment_id: bundle
            .ordered_amendments
            .last()
            .map(|amendment| amendment.amendment_id.clone())
            .unwrap_or_default(),
        activation_record_count: bundle.ordered_activation_records.len(),
        latest_activation_record_id: bundle
            .ordered_activation_records
            .last()
            .map(|record| record.activation_record_id.clone())
            .unwrap_or_default(),
        supersession_record_count: bundle.ordered_supersession_records.len(),
        latest_supersession_record_id: bundle
            .ordered_supersession_records
            .last()
            .map(|record| record.supersession_record_id.clone())
            .unwrap_or_default(),
        rollback_record_count: bundle.ordered_rollback_records.len(),
        latest_rollback_record_id: bundle
            .ordered_rollback_records
            .last()
            .map(|record| record.rollback_record_id.clone())
            .unwrap_or_default(),
    })
}

fn verify_governance_amendment_replay_counts(
    bundle: &GovernanceAmendmentReplayBundle,
) -> io::Result<()> {
    if bundle.ordered_amendment_count != bundle.ordered_amendments.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay amendment count mismatch",
        ));
    }
    if bundle.ordered_activation_record_count != bundle.ordered_activation_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay activation record count mismatch",
        ));
    }
    if bundle.ordered_supersession_record_count != bundle.ordered_supersession_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay supersession record count mismatch",
        ));
    }
    if bundle.ordered_rollback_record_count != bundle.ordered_rollback_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay rollback record count mismatch",
        ));
    }
    Ok(())
}

fn initial_amendment_replay_validator_count(bundle: &GovernanceAmendmentReplayBundle) -> u32 {
    bundle
        .ordered_amendments
        .iter()
        .zip(bundle.ordered_activation_records.iter())
        .find(|(amendment, _)| amendment.kind == GOVERNANCE_KIND_VALIDATOR_SET)
        .map(|(_, record)| record.previous_value)
        .unwrap_or(bundle.final_governance.active_validator_count)
}

fn verify_governance_amendment_replay_activation_records(
    bundle: &GovernanceAmendmentReplayBundle,
    replay: &mut GovernanceState,
) -> io::Result<()> {
    if bundle.ordered_amendments.len() != bundle.ordered_activation_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay activation record count mismatch",
        ));
    }

    let mut seen_record_ids = HashSet::new();
    let mut seen_amendment_ids = HashSet::new();
    for (index, amendment) in bundle.ordered_amendments.iter().enumerate() {
        let record = &bundle.ordered_activation_records[index];
        if record.amendment_id != amendment.amendment_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "governance amendment replay activation record order mismatch for {}",
                    amendment.amendment_id
                ),
            ));
        }
        verify_governance_amendment_activation_record(replay, amendment, record, true)?;
        if !seen_record_ids.insert(record.activation_record_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment replay activation record id",
            ));
        }
        if !seen_amendment_ids.insert(record.amendment_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment replay activation record amendment id",
            ));
        }
        replay.apply(amendment.clone());
    }
    Ok(())
}

fn verify_governance_amendment_replay_supersession_records(
    domain: &CobaltDomain,
    bundle: &GovernanceAmendmentReplayBundle,
) -> io::Result<()> {
    let expected = expected_governance_amendment_supersessions_with_previous(
        initial_amendment_replay_validator_count(bundle),
        &bundle.ordered_amendments,
    );
    if expected.len() != bundle.ordered_supersession_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay supersession record count mismatch",
        ));
    }

    let mut seen_record_ids = HashSet::new();
    let mut seen_superseding_ids = HashSet::new();
    for (index, (superseded, superseding, replayed_previous_value)) in expected.iter().enumerate() {
        let record = &bundle.ordered_supersession_records[index];
        verify_governance_amendment_supersession_record_for_domain_with_previous(
            domain,
            superseded,
            superseding,
            record,
            true,
            *replayed_previous_value,
        )?;
        if !seen_record_ids.insert(record.supersession_record_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment replay supersession record id",
            ));
        }
        if !seen_superseding_ids.insert(record.superseding_amendment_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment replay supersession record superseding amendment id",
            ));
        }
    }
    Ok(())
}

fn verify_governance_amendment_replay_rollback_records(
    domain: &CobaltDomain,
    bundle: &GovernanceAmendmentReplayBundle,
) -> io::Result<()> {
    let expected = expected_governance_amendment_rollbacks_with_previous(
        initial_amendment_replay_validator_count(bundle),
        &bundle.ordered_amendments,
    );
    if expected.len() != bundle.ordered_rollback_records.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay rollback record count mismatch",
        ));
    }

    let mut seen_record_ids = HashSet::new();
    let mut seen_rollback_ids = HashSet::new();
    for (index, (rolled_back, restored, rollback, replayed_previous_value)) in
        expected.iter().enumerate()
    {
        let record = &bundle.ordered_rollback_records[index];
        verify_governance_amendment_rollback_record_for_domain_with_previous(
            domain,
            rolled_back,
            restored,
            rollback,
            record,
            true,
            *replayed_previous_value,
        )?;
        if !seen_record_ids.insert(record.rollback_record_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment replay rollback record id",
            ));
        }
        if !seen_rollback_ids.insert(record.rollback_amendment_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance amendment replay rollback record rollback amendment id",
            ));
        }
    }
    Ok(())
}

fn verify_governance_amendment_replay_final_state(
    bundle: &GovernanceAmendmentReplayBundle,
    replay: &GovernanceState,
) -> io::Result<()> {
    let final_governance = &bundle.final_governance;
    let latest_amendment_id = bundle
        .ordered_amendments
        .last()
        .map(|amendment| amendment.amendment_id.as_str())
        .unwrap_or_default();
    let latest_activation_record_id = bundle
        .ordered_activation_records
        .last()
        .map(|record| record.activation_record_id.as_str())
        .unwrap_or_default();
    let latest_supersession_record_id = bundle
        .ordered_supersession_records
        .last()
        .map(|record| record.supersession_record_id.as_str())
        .unwrap_or_default();
    let latest_rollback_record_id = bundle
        .ordered_rollback_records
        .last()
        .map(|record| record.rollback_record_id.as_str())
        .unwrap_or_default();

    if final_governance.active_validator_count != replay.active_validator_count
        || final_governance.crypto_policy_version != replay.crypto_policy_version
        || final_governance.bridge_witness_epoch != replay.bridge_witness_epoch
        || final_governance.authority_mode != replay.authority_mode
        || final_governance.amendment_count != bundle.ordered_amendments.len()
        || final_governance.latest_amendment_id != latest_amendment_id
        || final_governance.amendment_activation_record_count
            != bundle.ordered_activation_records.len()
        || final_governance.latest_amendment_activation_record_id != latest_activation_record_id
        || final_governance.amendment_supersession_record_count
            != bundle.ordered_supersession_records.len()
        || final_governance.latest_amendment_supersession_record_id != latest_supersession_record_id
        || final_governance.amendment_rollback_record_count != bundle.ordered_rollback_records.len()
        || final_governance.latest_amendment_rollback_record_id != latest_rollback_record_id
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance amendment replay final governance mismatch",
        ));
    }
    Ok(())
}

pub fn create_governance_replay_package(
    options: GovernanceReplayBuildOptions,
) -> io::Result<GovernanceReplayPackage> {
    ensure_output_can_be_written(
        &options.output_file,
        options.overwrite,
        "governance replay package",
    )?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let update = read_validator_registry_update_file(&options.update_file)?;
    if let Some(parent) = options
        .output_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    let expected_batch_id = options
        .governance_batch_file
        .as_deref()
        .map(read_governance_action_batch_file)
        .transpose()?
        .map(|batch| batch.batch_id);
    let package = GovernanceReplayPackage {
        schema: "postfiat-governance-replay-package-v0".to_string(),
        chain_id: Some(genesis.chain_id.clone()),
        genesis_hash: Some(genesis_hash(&genesis)),
        protocol_version: Some(genesis.protocol_version),
        genesis_bundle_file: options
            .genesis_bundle_file
            .as_deref()
            .map(|path| governance_replay_path_reference(&options.output_file, path)),
        previous_registry_file: governance_replay_path_reference(
            &options.output_file,
            &options.previous_registry_file,
        ),
        update_file: governance_replay_path_reference(&options.output_file, &options.update_file),
        new_registry_file: governance_replay_path_reference(
            &options.output_file,
            &options.new_registry_file,
        ),
        amendment_replay_bundle_file: options
            .amendment_replay_bundle_file
            .as_deref()
            .map(|path| governance_replay_path_reference(&options.output_file, path)),
        governance_batch_file: options
            .governance_batch_file
            .as_deref()
            .map(|path| governance_replay_path_reference(&options.output_file, path)),
        post_change_block_file: options
            .post_change_block_file
            .as_deref()
            .map(|path| governance_replay_path_reference(&options.output_file, path)),
        post_change_batch_file: options
            .post_change_batch_file
            .as_deref()
            .map(|path| governance_replay_path_reference(&options.output_file, path)),
        post_change_certificate_file: options
            .post_change_certificate_file
            .as_deref()
            .map(|path| governance_replay_path_reference(&options.output_file, path)),
        expected_update_id: Some(update.update_id),
        expected_batch_id,
    };

    let package_json = serde_json::to_string_pretty(&package).map_err(invalid_data)?;
    let data_dir = options.data_dir;
    atomic_write_checked(
        &options.output_file,
        format!("{package_json}\n"),
        |package_file| {
            verify_governance_replay_package(GovernanceReplayVerifyOptions {
                data_dir: data_dir.clone(),
                package_file: package_file.to_path_buf(),
            })
            .map(|_| ())
        },
    )?;
    Ok(package)
}

pub fn verify_operator_manifest(
    options: OperatorManifestVerifyOptions,
) -> io::Result<OperatorManifestVerifyReport> {
    let manifest = read_operator_manifest_file(&options.manifest_file)?;
    verify_operator_manifest_record(&manifest, &options.manifest_file)
}

fn record_operator_fingerprint_owner(
    owners: &mut BTreeMap<String, String>,
    label: &str,
    fingerprint: &str,
    operator: &str,
) -> io::Result<()> {
    if let Some(existing_operator) = owners.get(fingerprint) {
        if existing_operator != operator {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "operator independence {label} is shared by operators `{existing_operator}` and `{operator}`"
                ),
            ));
        }
    } else {
        owners.insert(fingerprint.to_string(), operator.to_string());
    }
    Ok(())
}

fn verified_operator_control_attestation(
    path: &Path,
    manifest: &OperatorManifest,
    evidence: &OperatorIndependenceEvidence,
    expected_kind: &str,
    expected_hash: &str,
) -> io::Result<OperatorControlAttestation> {
    let attestation = read_operator_control_attestation_file(path)?;
    verify_operator_control_attestation_record(&attestation, path)?;
    if attestation.body.kind() != expected_kind {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "operator control attestation `{}` must have kind `{expected_kind}`",
                path.display()
            ),
        ));
    }
    if attestation.attestation_hash != expected_hash
        || attestation.validator_id != manifest.validator_id
        || attestation.operator != manifest.operator
        || attestation.onboarding_challenge_id != evidence.onboarding_challenge_id
        || attestation.manifest_signing_key_hex != manifest.master_public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "operator control attestation `{}` does not bind to its signed manifest",
                path.display()
            ),
        ));
    }
    Ok(attestation)
}

pub fn verify_operator_independence(
    options: OperatorIndependenceVerifyOptions,
) -> io::Result<OperatorIndependenceVerifyReport> {
    validate_active_validator_ids(&options.validators, "operator independence validators")?;
    validate_governance_genesis_quorum(options.quorum, options.validators.len())?;
    validate_manifest_text_field("operator independence network", &options.network)?;
    validate_hex_string(
        "operator independence expected Section 2 packet root",
        &options.expected_section2_packet_root,
        Some(64),
    )?;
    validate_hex_string(
        "operator independence expected source commit",
        &options.expected_source_commit,
        Some(40),
    )?;
    validate_hex_string(
        "operator independence expected release binary SHA-256",
        &options.expected_release_binary_sha256,
        Some(64),
    )?;
    if options.min_operator_groups == 0 || options.min_infrastructure_domains == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "operator independence minimum group and infrastructure-domain counts must be nonzero",
        ));
    }

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let registry =
        read_validator_registry_file(&options.data_dir.join(VALIDATOR_REGISTRY_FILE))?;

    let mut operator_counts = BTreeMap::<String, usize>::new();
    let mut infrastructure_domains = BTreeSet::<String>::new();
    let mut provider_account_owners = BTreeMap::<String, String>::new();
    let mut host_admin_owners = BTreeMap::<String, String>::new();
    let mut key_custody_owners = BTreeMap::<String, String>::new();
    let mut provider_attestation_owners = BTreeMap::<String, String>::new();
    let mut host_control_attestation_owners = BTreeMap::<String, String>::new();
    let mut custody_attestation_owners = BTreeMap::<String, String>::new();
    let mut provider_instance_owners = BTreeMap::<String, String>::new();
    let mut host_fingerprint_owners = BTreeMap::<String, String>::new();
    let mut master_keys = BTreeSet::<String>::new();
    let mut hot_keys = BTreeSet::<String>::new();
    let mut onboarding_challenges = BTreeSet::<String>::new();
    let mut trust_graph: Option<(String, u64)> = None;
    let mut trust_view_ids = BTreeSet::<String>::new();
    let mut rows = Vec::with_capacity(options.validators.len());

    for validator_id in &options.validators {
        let manifest_file = options
            .manifest_dir
            .join(format!("{validator_id}.operator-manifest.json"));
        let manifest = read_operator_manifest_file(&manifest_file)?;
        verify_operator_manifest_record(&manifest, &manifest_file)?;
        if manifest.schema != OPERATOR_MANIFEST_FILE_SCHEMA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "operator manifest `{validator_id}` must use custody-bound schema `{OPERATOR_MANIFEST_FILE_SCHEMA}`"
                ),
            ));
        }
        validate_operator_manifest_for_genesis(
            &manifest,
            &genesis,
            &options.network,
            validator_id,
            validator_registry_record(&registry, validator_id)?,
        )?;

        let cobalt_trust = manifest.cobalt_trust.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("operator manifest `{validator_id}` lacks Cobalt trust binding"),
            )
        })?;
        match &trust_graph {
            Some((root, version))
                if root != &cobalt_trust.trust_graph_root
                    || version != &cobalt_trust.trust_graph_version =>
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "operator independence manifests contain mixed Cobalt trust graphs",
                ));
            }
            None => {
                trust_graph = Some((
                    cobalt_trust.trust_graph_root.clone(),
                    cobalt_trust.trust_graph_version,
                ));
            }
            _ => {}
        }
        if !trust_view_ids.insert(cobalt_trust.trust_view_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "operator independence manifests contain duplicate Cobalt trust view ids",
            ));
        }

        let evidence = manifest.independence_evidence.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("operator manifest `{validator_id}` lacks independence evidence"),
            )
        })?;
        let provider_attestation_file = options
            .attestation_dir
            .join(format!("{validator_id}.provider-attestation.json"));
        let provider_attestation = verified_operator_control_attestation(
            &provider_attestation_file,
            &manifest,
            evidence,
            "provider",
            &evidence.provider_attestation_hash,
        )?;
        let host_attestation_file = options
            .attestation_dir
            .join(format!("{validator_id}.host-control-attestation.json"));
        let host_attestation = verified_operator_control_attestation(
            &host_attestation_file,
            &manifest,
            evidence,
            "host",
            &evidence.host_control_attestation_hash,
        )?;
        let custody_attestation_file = options
            .attestation_dir
            .join(format!("{validator_id}.custody-attestation.json"));
        let custody_attestation = verified_operator_control_attestation(
            &custody_attestation_file,
            &manifest,
            evidence,
            "custody",
            &evidence.custody_attestation_hash,
        )?;
        let (provider_instance_id, provider_account_fingerprint) =
            match &provider_attestation.body {
                OperatorControlAttestationBody::Provider {
                    provider_name,
                    provider_account_fingerprint,
                    instance_id,
                    region,
                    ..
                } => {
                    if provider_name != &manifest.infrastructure.provider_group
                        || region != &manifest.infrastructure.region_group
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "operator provider attestation `{validator_id}` infrastructure labels do not match its signed manifest"
                            ),
                        ));
                    }
                    (instance_id.clone(), provider_account_fingerprint.clone())
                }
                _ => unreachable!("attestation kind was checked"),
            };
        let (host_fingerprint, host_admin_fingerprint) = match &host_attestation.body {
            OperatorControlAttestationBody::Host {
                host_fingerprint,
                host_admin_fingerprint,
                ..
            } => (host_fingerprint.clone(), host_admin_fingerprint.clone()),
            _ => unreachable!("attestation kind was checked"),
        };
        let key_custody_fingerprint = match &custody_attestation.body {
            OperatorControlAttestationBody::Custody {
                key_custody_fingerprint,
                ..
            } => key_custody_fingerprint.clone(),
            _ => unreachable!("attestation kind was checked"),
        };
        if provider_account_fingerprint != evidence.provider_account_fingerprint
            || host_admin_fingerprint != evidence.host_admin_fingerprint
            || key_custody_fingerprint != evidence.key_custody_fingerprint
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "operator control attestations for `{validator_id}` do not match manifest independence fingerprints"
                ),
            ));
        }
        if evidence.section2_packet_root != options.expected_section2_packet_root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "operator manifest `{validator_id}` Section 2 packet root mismatch"
                ),
            ));
        }
        if evidence.source_commit != options.expected_source_commit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("operator manifest `{validator_id}` source commit mismatch"),
            ));
        }
        if evidence.release_binary_sha256 != options.expected_release_binary_sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("operator manifest `{validator_id}` release binary hash mismatch"),
            ));
        }
        if !master_keys.insert(manifest.master_public_key_hex.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "operator independence manifests contain duplicate master keys",
            ));
        }
        if !hot_keys.insert(manifest.hot_public_key_hex.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "operator independence manifests contain duplicate hot keys",
            ));
        }
        if !onboarding_challenges.insert(evidence.onboarding_challenge_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "operator independence manifests contain duplicate onboarding challenge ids",
            ));
        }
        record_operator_fingerprint_owner(
            &mut provider_account_owners,
            "provider account fingerprint",
            &evidence.provider_account_fingerprint,
            &manifest.operator,
        )?;
        record_operator_fingerprint_owner(
            &mut host_admin_owners,
            "host admin fingerprint",
            &evidence.host_admin_fingerprint,
            &manifest.operator,
        )?;
        record_operator_fingerprint_owner(
            &mut key_custody_owners,
            "key custody fingerprint",
            &evidence.key_custody_fingerprint,
            &manifest.operator,
        )?;
        record_operator_fingerprint_owner(
            &mut provider_attestation_owners,
            "provider attestation hash",
            &evidence.provider_attestation_hash,
            &manifest.operator,
        )?;
        record_operator_fingerprint_owner(
            &mut host_control_attestation_owners,
            "host-control attestation hash",
            &evidence.host_control_attestation_hash,
            &manifest.operator,
        )?;
        record_operator_fingerprint_owner(
            &mut custody_attestation_owners,
            "custody attestation hash",
            &evidence.custody_attestation_hash,
            &manifest.operator,
        )?;
        record_operator_fingerprint_owner(
            &mut provider_instance_owners,
            "provider instance id",
            &provider_instance_id,
            &manifest.operator,
        )?;
        record_operator_fingerprint_owner(
            &mut host_fingerprint_owners,
            "host fingerprint",
            &host_fingerprint,
            &manifest.operator,
        )?;

        *operator_counts.entry(manifest.operator.clone()).or_default() += 1;
        infrastructure_domains.insert(manifest.infrastructure.provider_group.clone());
        rows.push(OperatorIndependenceValidatorReport {
            validator_id: validator_id.clone(),
            operator: manifest.operator,
            provider_group: manifest.infrastructure.provider_group,
            manifest_hash: manifest.manifest_hash,
            provider_account_fingerprint: evidence.provider_account_fingerprint.clone(),
            host_admin_fingerprint: evidence.host_admin_fingerprint.clone(),
            key_custody_fingerprint: evidence.key_custody_fingerprint.clone(),
            onboarding_challenge_id: evidence.onboarding_challenge_id.clone(),
            provider_attestation_hash: evidence.provider_attestation_hash.clone(),
            host_control_attestation_hash: evidence.host_control_attestation_hash.clone(),
            custody_attestation_hash: evidence.custody_attestation_hash.clone(),
            provider_instance_id,
            host_fingerprint,
        });
    }

    if operator_counts.len() < options.min_operator_groups {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "operator independence requires at least {} operator groups; found {}",
                options.min_operator_groups,
                operator_counts.len()
            ),
        ));
    }
    if infrastructure_domains.len() < options.min_infrastructure_domains {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "operator independence requires at least {} infrastructure domains; found {}",
                options.min_infrastructure_domains,
                infrastructure_domains.len()
            ),
        ));
    }
    let max_operator_validator_count = operator_counts.values().copied().max().unwrap_or(0);
    if max_operator_validator_count >= options.quorum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "one operator group can reach quorum alone",
        ));
    }
    let every_operator_withdrawal_preserves_quorum = operator_counts
        .values()
        .all(|count| options.validators.len().saturating_sub(*count) >= options.quorum);
    if !every_operator_withdrawal_preserves_quorum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "withdrawing one operator group's validators can halt quorum",
        ));
    }

    Ok(OperatorIndependenceVerifyReport {
        schema: OPERATOR_INDEPENDENCE_VERIFY_REPORT_SCHEMA.to_string(),
        verified: true,
        chain_id: genesis.chain_id,
        network: options.network,
        validator_count: options.validators.len(),
        quorum: options.quorum,
        operator_group_count: operator_counts.len(),
        infrastructure_domain_count: infrastructure_domains.len(),
        max_operator_validator_count,
        every_operator_below_quorum: true,
        every_operator_withdrawal_preserves_quorum,
        section2_packet_root: options.expected_section2_packet_root,
        source_commit: options.expected_source_commit,
        release_binary_sha256: options.expected_release_binary_sha256,
        validators: rows,
    })
}

pub fn create_operator_onboarding_keys(
    options: OperatorOnboardingKeygenOptions,
) -> io::Result<OperatorOnboardingKeygenReport> {
    validate_manifest_text_field("operator onboarding validator id", &options.validator_id)?;
    if options.master_key_file == options.validator_key_file {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "operator onboarding master and validator key files must be distinct",
        ));
    }
    ensure_output_can_be_written(
        &options.master_key_file,
        options.overwrite,
        "operator onboarding master key",
    )?;
    ensure_output_can_be_written(
        &options.validator_key_file,
        options.overwrite,
        "operator onboarding validator key",
    )?;

    let master_key = create_dev_key_file()?;
    let hot_key = create_validator_key_record(options.validator_id.clone())?;
    let hot_public_key_hex = hot_key.public_key_hex.clone();
    write_key_file(&options.master_key_file, &master_key)?;
    write_validator_key_file(
        &options.validator_key_file,
        &ValidatorKeyFile {
            validators: vec![hot_key],
        },
    )?;

    Ok(OperatorOnboardingKeygenReport {
        schema: OPERATOR_ONBOARDING_KEYGEN_REPORT_SCHEMA.to_string(),
        validator_id: options.validator_id,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        master_public_key_hex: master_key.public_key_hex,
        hot_public_key_hex,
        master_key_file: options.master_key_file.display().to_string(),
        validator_key_file: options.validator_key_file.display().to_string(),
        private_key_material_redacted: true,
    })
}

pub fn create_operator_manifest(
    options: OperatorManifestCreateOptions,
) -> io::Result<OperatorManifest> {
    ensure_output_can_be_written(&options.output_file, options.overwrite, "operator manifest")?;
    validate_private_file_permissions(&options.master_key_file, "operator manifest master key")?;
    let master_key = read_key_file(&options.master_key_file)?;
    decode_ml_dsa_65_public_key_hex(
        "operator manifest hot public key",
        &options.hot_public_key_hex,
    )?;
    let cobalt_trust = operator_cobalt_trust_binding_from_options(
        options.trust_graph_root,
        options.trust_graph_version,
        options.trust_view_id,
        options.trust_view_version,
    )?;

    let mut manifest = OperatorManifest {
        schema: OPERATOR_MANIFEST_FILE_SCHEMA.to_string(),
        chain_id: options.chain_id,
        network: options.network,
        validator_id: options.validator_id,
        master_public_key_hex: master_key.public_key_hex.clone(),
        hot_public_key_hex: options.hot_public_key_hex,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        key_role: "validator-hot".to_string(),
        operator: options.operator,
        contact: options.contact,
        infrastructure: OperatorInfrastructureLabels {
            provider_group: options.provider_group,
            region_group: options.region_group,
            jurisdiction_group: options.jurisdiction_group,
            legal_domain_group: options.legal_domain_group,
            funding_domain_group: options.funding_domain_group,
        },
        rotation_state: options.rotation_state,
        effective_height: options.effective_height,
        cobalt_trust,
        independence_evidence: options.independence_evidence,
        manifest_signing_key_hex: master_key.public_key_hex,
        signature_hex: String::new(),
        manifest_hash: String::new(),
    };
    validate_operator_manifest_fields_for_signing(&manifest)?;
    let private_key = Zeroizing::new(hex_to_bytes(&master_key.private_key_hex).map_err(invalid_data)?);
    let signing_payload = operator_manifest_signing_payload_bytes(&manifest)?;
    let signature = ml_dsa_65_sign_with_context(
        &private_key,
        &signing_payload,
        OPERATOR_MANIFEST_SIGNATURE_CONTEXT,
    )
    .map_err(invalid_data)?;
    manifest.signature_hex = bytes_to_hex(&signature);
    manifest.manifest_hash = operator_manifest_hash(&manifest)?;
    verify_operator_manifest_record(&manifest, &options.output_file)?;
    write_operator_manifest_file(&options.output_file, &manifest)?;
    Ok(manifest)
}

pub fn create_governance_genesis_bundle(
    options: GovernanceGenesisBundleOptions,
) -> io::Result<GovernanceGenesisBundle> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let genesis_hash = genesis_hash(&genesis);
    validate_active_validator_ids(&options.validators, "governance genesis validators")?;
    validate_governance_genesis_quorum(options.quorum, options.validators.len())?;
    validate_manifest_text_field("governance genesis network", &options.network)?;

    let registry = ensure_validator_registry_genesis(&store)?;
    let registry_records =
        validator_registry_subset_for_validators(&registry, &options.validators)?.validators;
    let registry_root = validator_registry_root(&registry, &options.validators)?;
    let output_parent = options
        .output_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut operator_manifests = Vec::with_capacity(options.validators.len());
    for validator_id in &options.validators {
        let manifest_file = options
            .manifest_dir
            .join(format!("{validator_id}.operator-manifest.json"));
        let manifest = read_operator_manifest_file(&manifest_file)?;
        verify_operator_manifest_record(&manifest, &manifest_file)?;
        validate_operator_manifest_for_genesis(
            &manifest,
            &genesis,
            &options.network,
            validator_id,
            validator_registry_record(&registry, validator_id)?,
        )?;
        operator_manifests.push(GovernanceGenesisOperatorManifestRef {
            validator_id: validator_id.clone(),
            manifest_file: display_relative_artifact_path(output_parent, &manifest_file),
            manifest_hash: manifest.manifest_hash.clone(),
            hot_public_key_hex: manifest.hot_public_key_hex.clone(),
            provider_group: manifest.infrastructure.provider_group.clone(),
            region_group: manifest.infrastructure.region_group.clone(),
            jurisdiction_group: manifest.infrastructure.jurisdiction_group.clone(),
            legal_domain_group: manifest.infrastructure.legal_domain_group.clone(),
            funding_domain_group: manifest.infrastructure.funding_domain_group.clone(),
            cobalt_trust: manifest.cobalt_trust.clone(),
            independence_evidence: manifest.independence_evidence.clone(),
        });
    }
    validate_governance_genesis_cobalt_trust(&operator_manifests)?;

    let mut bundle = GovernanceGenesisBundle {
        schema: GOVERNANCE_GENESIS_BUNDLE_SCHEMA.to_string(),
        chain_id: genesis.chain_id,
        genesis_hash,
        protocol_version: genesis.protocol_version,
        network: options.network,
        validators: options.validators,
        validator_count: registry_records.len(),
        quorum: options.quorum,
        registry_root,
        registry_records,
        operator_manifests,
        bundle_hash: String::new(),
    };
    bundle.bundle_hash = governance_genesis_bundle_hash(&bundle)?;
    write_governance_genesis_bundle_file(&options.output_file, &bundle)?;
    Ok(bundle)
}

pub fn verify_governance_genesis_bundle(
    options: GovernanceGenesisVerifyOptions,
) -> io::Result<GovernanceGenesisVerifyReport> {
    verify_governance_genesis_bundle_snapshot(options).map(|(report, _)| report)
}

/// Verifies one read of the bundle and returns its operator manifest
/// references, so callers never pair the report with a later file read.
pub fn verify_governance_genesis_bundle_snapshot(
    options: GovernanceGenesisVerifyOptions,
) -> io::Result<(
    GovernanceGenesisVerifyReport,
    Vec<GovernanceGenesisOperatorManifestRef>,
)> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let expected_genesis_hash = genesis_hash(&genesis);
    let bundle = read_governance_genesis_bundle_file(&options.bundle_file)?;
    if bundle.schema != GOVERNANCE_GENESIS_BUNDLE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported governance genesis bundle schema `{}`",
                bundle.schema
            ),
        ));
    }
    if bundle.chain_id != genesis.chain_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle chain id mismatch",
        ));
    }
    if bundle.genesis_hash != expected_genesis_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle genesis hash mismatch",
        ));
    }
    if bundle.protocol_version != genesis.protocol_version {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle protocol version mismatch",
        ));
    }
    validate_manifest_text_field("governance genesis network", &bundle.network)?;
    validate_active_validator_ids(&bundle.validators, "governance genesis validators")?;
    validate_governance_genesis_quorum(bundle.quorum, bundle.validators.len())?;
    if bundle.validator_count != bundle.validators.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle validator count mismatch",
        ));
    }

    let registry = ensure_validator_registry_genesis(&store)?;
    let expected_registry_records =
        validator_registry_subset_for_validators(&registry, &bundle.validators)?.validators;
    if bundle.registry_records != expected_registry_records {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle registry records mismatch",
        ));
    }
    let expected_registry_root = validator_registry_root(&registry, &bundle.validators)?;
    if bundle.registry_root != expected_registry_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle registry root mismatch",
        ));
    }
    if bundle.operator_manifests.len() != bundle.validators.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle operator manifest count mismatch",
        ));
    }
    validate_governance_genesis_cobalt_trust(&bundle.operator_manifests)?;
    let expected_bundle_hash = governance_genesis_bundle_hash(&bundle)?;
    if bundle.bundle_hash != expected_bundle_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle hash mismatch",
        ));
    }

    for (index, validator_id) in bundle.validators.iter().enumerate() {
        let manifest_ref = &bundle.operator_manifests[index];
        if manifest_ref.validator_id != *validator_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance genesis bundle operator manifest order mismatch",
            ));
        }
        let manifest_file =
            resolve_governance_genesis_path(&options.bundle_file, &manifest_ref.manifest_file)?;
        let manifest = read_operator_manifest_file(&manifest_file)?;
        verify_operator_manifest_record(&manifest, &manifest_file)?;
        validate_operator_manifest_for_genesis(
            &manifest,
            &genesis,
            &bundle.network,
            validator_id,
            validator_registry_record(&registry, validator_id)?,
        )?;
        validate_governance_genesis_manifest_ref(&manifest, manifest_ref)?;
    }

    let report = GovernanceGenesisVerifyReport {
        schema: GOVERNANCE_GENESIS_VERIFY_REPORT_SCHEMA.to_string(),
        verified: true,
        bundle_file: options.bundle_file.display().to_string(),
        bundle_hash: bundle.bundle_hash,
        chain_id: bundle.chain_id,
        genesis_hash: bundle.genesis_hash,
        protocol_version: bundle.protocol_version,
        network: bundle.network,
        validators: bundle.validators,
        validator_count: bundle.validator_count,
        quorum: bundle.quorum,
        registry_root: bundle.registry_root,
        operator_manifest_count: bundle.operator_manifests.len(),
        operator_manifests_verified: true,
    };
    Ok((report, bundle.operator_manifests))
}

pub fn apply_governance_batch(options: ApplyBatchOptions) -> io::Result<Vec<Receipt>> {
    apply_governance_batch_internal(options, None, false)
}

pub fn apply_governance_batch_with_replay(
    options: ApplyBatchOptions,
    replay_block_file: Option<PathBuf>,
) -> io::Result<Vec<Receipt>> {
    apply_governance_batch_internal(options, replay_block_file, false)
}

#[cfg(test)]
pub(crate) fn apply_unsigned_governance_fixture_for_test(
    options: ApplyBatchOptions,
) -> io::Result<Vec<Receipt>> {
    apply_governance_batch_internal(options, None, true)
}

fn apply_governance_batch_internal(
    options: ApplyBatchOptions,
    replay_block_file: Option<PathBuf>,
    allow_unsigned_test_fixture: bool,
) -> io::Result<Vec<Receipt>> {
    let store = NodeStore::new(&options.data_dir);
    let _store_lease = store.transactional_store_lease()?;
    let commit_lock = store.lock_ordered_commit()?;
    recover_ordered_commit_journal_locked(&store, &commit_lock)?;
    let genesis = store.read_genesis()?;
    let batch = read_governance_action_batch_file(&options.batch_file)?;
    verify_governance_action_batch_id(&genesis, &batch)?;

    let mut governance = store.read_governance()?;
    let mut ledger = read_fastpay_ledger(&store)?;
    let shielded = store.read_shielded()?;
    let mut bridge = store.read_bridge()?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
    let block_height = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let parent_hash = chain_tip.block_hash.clone();
    crate::policy_cutover::project(
        &genesis,
        &mut governance,
        &mut ledger,
        block_height,
        &parent_hash,
    );
    let (proposed_ordered_batches, ordered_history) =
        proposed_ordered_state(&store, &genesis, &governance, &batch.batch_id, block_height)?;
    let mut ordered_batches = proposed_ordered_batches.clone();
    if ordered_history.is_none() {
        ordered_batches.pop();
    } else {
        ordered_batches.clear();
    }
    let parent_numbered_count = crate::solana_exit_governance::numbered_parent_count(&governance);
    let due_activations = activate_due_validator_registry_updates_for_commit(
        &store,
        &genesis,
        &mut governance,
        block_height,
    )?;
    let certificate_validators = active_validator_ids(&governance)?;
    let certificate_material = read_commit_certificate_material(
        &store,
        &certificate_validators,
        options.certificate_file.as_deref(),
        None,
    )?;
    let (historical_replay, archived_payload_json) = historical_replay_commit_inputs(
        &certificate_material,
        replay_block_file.as_deref(),
        &options.batch_file,
        genesis.large_block_files(),
    )?;
    let supplied_effects = certificate_material.external_certificate.as_ref()
        .map(|certificate| certificate.fastpay_pre_state_effects.as_slice());
    crate::state_commitment::checkpoint_nav_parent(
        &store,
        &chain_tip,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
    )?;
    let fastpay_pre_state_effects = crate::account_block_budget::block_effects(
        &store, &genesis, &mut ledger, &shielded, &batch, supplied_effects, true,
    )?;
    crate::solana_exit_governance::verify_rotation_interlock(
        &genesis, &governance, &ledger, parent_numbered_count, &batch, block_height,
    )?;
    let cobalt_admission = crate::cobalt_handoff::requires_cobalt_admission(&governance, &batch)
        && (historical_replay.is_none()
            || !crate::block_replay_wallet::archived_pre_witness_cobalt_batch(
                &genesis,
                &batch,
                block_height,
            )?);
    let mut decision = None;
    let verified_registry = if cobalt_admission
        || genesis.validator_profile.is_some()
        || crate::solana_exit_governance::needs_signatures(&genesis, &batch, block_height)
        || (historical_replay.is_none() && !allow_unsigned_test_fixture)
        || postfiat_types::governance_bft_quorum_v1_active(&genesis, &governance, block_height)
        || consensus_artifacts::fastpay_committee_rules_v1_require_signatures(
            &governance,
            &batch,
            block_height,
        )
        || batch
            .amendments
            .iter()
            .any(|a| consensus_artifacts::requires_pq_registry(a, &governance, block_height))
    {
        let registry = due_activations.registry.clone().unwrap_or(
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?,
        );
        decision = crate::cobalt_authority::verify_at(
            &genesis, &governance, &registry, &batch, block_height, &parent_hash,
        )?;
        Some(registry)
    } else {
        None
    };
    verify_storage_commitment_action_readiness(&store, &genesis, &batch, &chain_tip)?;
    ensure_governance_batch_lifecycle_ready(&genesis, &batch, block_height)?;
    ensure_orchard_ingress_binding_v1_activation_earlier(&genesis, &governance, &batch)?;
    ensure_asset_orchard_sound_circuits_v1_activation_earlier(&genesis, &governance, &batch)?;
    let receipts = crate::account_direct::governance(
        &genesis,
        &mut ledger,
        &shielded,
        &mut governance,
        &mut bridge,
        &batch,
        verified_registry.as_ref(),
        &fastpay_pre_state_effects,
        block_height,
        false,
        &parent_hash,
        decision,
    )?;
    let consensus_proposal = build_block_proposal_from_state(BlockProposalPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &proposed_ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash: parent_hash.clone(),
        view: certificate_material
            .external_certificate
            .as_ref()
            .map_or(0, |certificate| certificate.view),
        batch_kind: BATCH_KIND_GOVERNANCE,
        batch_id: &batch.batch_id,
        payload: &batch,
        receipts: &receipts,
        fastpay_pre_state_effects: fastpay_pre_state_effects.clone(),
    })?;
    verify_consensus_v2_finality_requirement(
        store.data_dir(),
        &genesis,
        &consensus_proposal,
        certificate_material.external_certificate.as_ref(),
    )?;
    let commit = prepare_ordered_commit(OrderedCommitPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash,
        batch_kind: "governance",
        batch_id: &batch.batch_id,
        payload: &batch,
        batch_receipts: &receipts,
        archived_payload_json: archived_payload_json.as_deref(),
        validator_keys: certificate_material.validator_keys.as_ref(),
        external_certificate: certificate_material.external_certificate.as_ref(),
        external_validator_registry: certificate_material.external_validator_registry.as_ref(),
        external_certificate_preverified: false,
        historical_replay,
        certificate_validators: &certificate_validators,
        fastpay_pre_state_effects: &fastpay_pre_state_effects,
    })?;
    let live_registry_update =
        live_validator_registry_after_due_updates(&store, &genesis, &governance, commit.height)?;

    write_ordered_commit_with_journal_locked(
        &store,
        &commit_lock,
        OrderedCommitWrite {
            ledger: Some(ledger),
            governance: Some(governance),
            shielded: None,
            bridge: crate::policy::bridge_control(&batch).map(|_| bridge),
            commit,
            validator_registry: live_registry_update.or(due_activations.registry),
        },
    )?;
    Ok(receipts)
}

const COBALT_MODE_CANONICAL: &str = "canonical";
const COBALT_MODE_NON_UNIFORM: &str = "non_uniform";

pub fn verify_governance(options: NodeOptions) -> io::Result<GovernanceVerificationReport> {
    verify_governance_with_options(GovernanceVerifyOptions {
        data_dir: options.data_dir,
        cobalt_mode: COBALT_MODE_CANONICAL.to_string(),
        trust_graph_root: None,
    })
}

pub fn verify_governance_with_options(
    options: GovernanceVerifyOptions,
) -> io::Result<GovernanceVerificationReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    crate::cobalt_handoff::verify_cobalt_authority_history(&genesis, &governance)?;
    let mode = parse_cobalt_governance_mode(&options.cobalt_mode)?;
    let cobalt_mode = cobalt_governance_mode_name(mode).to_string();
    validate_cobalt_cutover_options(mode, options.trust_graph_root.as_deref())?;
    // GovernanceAmendment records remain canonical historical evidence after
    // Cobalt takes authority over validator-registry transitions. Reinterpreting
    // the pre-cutover amendment log under the current non-uniform registry mode
    // makes an activated chain unverifiable. Registry updates are checked under
    // the selected Cobalt mode separately below.
    verify_governance_amendment_activation_records(&genesis, &governance)?;
    let domain = cobalt_domain(&genesis);
    for (amendment, record) in governance.amendments.iter()
        .zip(&governance.amendment_activation_records)
    {
        postfiat_consensus_cobalt::verify_governance_amendment_at(
            &domain, amendment, record.activated_height,
        ).map_err(invalid_data)?;
    }
    if genesis.validator_profile.is_some() {
        let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
        let epoch = crate::cobalt_authority::effective_epoch(&genesis, &governance, tip.height)
            .map_err(invalid_data)?;
        if epoch.members.len() != governance.active_validator_count as usize
            || !epoch.members.iter().map(|member| &member.validator_id)
                .eq(active_validator_ids(&governance)?.iter())
        {
            return Err(invalid_data("active validators differ from the committed profile epoch"));
        }
    }
    verify_governance_amendment_supersession_records(&genesis, &governance)?;
    verify_governance_amendment_rollback_records(&genesis, &governance)?;
    let mut seen_registry_updates = HashSet::new();
    for update in &governance.validator_registry_updates {
        verify_historical_cobalt_validator_registry_update(&genesis, update)?;
        if !seen_registry_updates.insert(update.update_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate validator registry update in governance state",
            ));
        }
        if mode == CobaltGovernanceMode::NonUniform {
            validate_nonuniform_registry_update(update, options.trust_graph_root.as_deref())?;
        }
    }
    let mut seen_agent_dry_runs = HashSet::new();
    let mut expected_previous_dry_run_id = String::new();
    for record in &governance.governance_agent_dry_run_records {
        validate_governance_agent_dry_run_record(&expected_previous_dry_run_id, record)?;
        if record.chain_id != genesis.chain_id
            || record.genesis_hash != genesis_hash(&genesis)
            || record.protocol_version != genesis.protocol_version
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance agent dry-run record domain mismatch",
            ));
        }
        if !seen_agent_dry_runs.insert(record.dry_run_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate governance agent dry run in governance state",
            ));
        }
        expected_previous_dry_run_id = record.dry_run_id.clone();
    }
    Ok(GovernanceVerificationReport {
        verified: true,
        cobalt_mode,
        trust_graph_root: options.trust_graph_root,
        active_validator_count: governance.active_validator_count,
        active_validators: active_validator_ids(&governance)?,
        crypto_policy_version: governance.crypto_policy_version,
        bridge_witness_epoch: governance.bridge_witness_epoch,
        authority_mode: governance.authority_mode,
        amendment_count: governance.amendments.len(),
        latest_amendment_id: governance
            .amendments
            .last()
            .map(|amendment| amendment.amendment_id.clone())
            .unwrap_or_default(),
        amendment_activation_record_count: governance.amendment_activation_records.len(),
        latest_amendment_activation_record_id: governance
            .amendment_activation_records
            .last()
            .map(|record| record.activation_record_id.clone())
            .unwrap_or_default(),
        amendment_supersession_record_count: governance.amendment_supersession_records.len(),
        latest_amendment_supersession_record_id: governance
            .amendment_supersession_records
            .last()
            .map(|record| record.supersession_record_id.clone())
            .unwrap_or_default(),
        amendment_rollback_record_count: governance.amendment_rollback_records.len(),
        latest_amendment_rollback_record_id: governance
            .amendment_rollback_records
            .last()
            .map(|record| record.rollback_record_id.clone())
            .unwrap_or_default(),
        validator_registry_update_count: governance.validator_registry_updates.len(),
        latest_validator_registry_update_id: governance
            .validator_registry_updates
            .last()
            .map(|update| update.update_id.clone())
            .unwrap_or_default(),
        governance_agent_dry_run_count: governance.governance_agent_dry_run_records.len(),
        latest_governance_agent_dry_run_id: governance
            .governance_agent_dry_run_records
            .last()
            .map(|record| record.dry_run_id.clone())
            .unwrap_or_default(),
    })
}

fn parse_cobalt_governance_mode(raw: &str) -> io::Result<CobaltGovernanceMode> {
    match raw {
        COBALT_MODE_CANONICAL => Ok(CobaltGovernanceMode::Canonical),
        COBALT_MODE_NON_UNIFORM | "non-uniform" => Ok(CobaltGovernanceMode::NonUniform),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--cobalt-mode must be canonical or non-uniform",
        )),
    }
}

fn cobalt_governance_mode_name(mode: CobaltGovernanceMode) -> &'static str {
    match mode {
        CobaltGovernanceMode::Canonical => COBALT_MODE_CANONICAL,
        CobaltGovernanceMode::NonUniform => COBALT_MODE_NON_UNIFORM,
    }
}

fn validate_cobalt_cutover_options(
    mode: CobaltGovernanceMode,
    trust_graph_root: Option<&str>,
) -> io::Result<()> {
    if mode == CobaltGovernanceMode::Canonical {
        if trust_graph_root.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "--trust-graph-root is only valid with --cobalt-mode non-uniform",
            ));
        }
        return Ok(());
    }
    let trust_graph_root = trust_graph_root.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "--cobalt-mode non-uniform requires --trust-graph-root",
        )
    })?;
    validate_lower_hex_96("trust graph root", trust_graph_root)
}

fn validate_lower_hex_96(label: &str, value: &str) -> io::Result<()> {
    let valid = value.len() == 96
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if valid {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{label} must be a 96-character lowercase hex hash"),
    ))
}

fn validate_chain_bound_id(label: &str, value: &str) -> io::Result<()> {
    validate_lower_hex_96(label, value)
}

fn validate_chain_id_text(label: &str, value: &str) -> io::Result<()> {
    if value.is_empty() || value.len() > MAX_TEXT_FIELD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} must be 1..={MAX_TEXT_FIELD_BYTES} bytes"),
        ));
    }
    if value != value.trim() || value.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} must not contain whitespace edges or control bytes"),
        ));
    }
    Ok(())
}

fn validate_nonuniform_registry_update(
    update: &ValidatorRegistryUpdateRecord,
    current_trust_graph_root: Option<&str>,
) -> io::Result<()> {
    let Some(previous_trust_graph_root) = update.previous_trust_graph_root.as_deref() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "non-uniform Cobalt registry update missing previous trust graph root",
        ));
    };
    let Some(new_trust_graph_root) = update.new_trust_graph_root.as_deref() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "non-uniform Cobalt registry update missing new trust graph root",
        ));
    };
    if update.trust_graph_transition_id.as_deref().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "non-uniform Cobalt registry update missing trust graph transition id",
        ));
    }
    if let Some(current) = current_trust_graph_root {
        if previous_trust_graph_root != current && new_trust_graph_root != current {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "non-uniform Cobalt registry update is not bound to current trust graph root",
            ));
        }
    }
    Ok(())
}
