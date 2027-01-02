use super::*;

/// Distinguish a local eligibility check from remote rejection text.
#[derive(Debug)]
pub struct OmittedFastPayEffect;

impl std::fmt::Display for OmittedFastPayEffect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("block proposal omitted a locally durable unanchored FastPay effect")
    }
}

impl std::error::Error for OmittedFastPayEffect {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RegistryReplayPolicy<'a> {
    Historical,
    PinnedOrdered(&'a [PaymentCommitteePin]),
}

impl<'a> RegistryReplayPolicy<'a> {
    fn pin_at(self, height: u64) -> Option<&'a PaymentCommitteePin> {
        let Self::PinnedOrdered(pins) = self else {
            return None;
        };
        pins.binary_search_by_key(&height, |pin| pin.height)
            .ok()
            .map(|i| &pins[i])
    }

    fn requires_committee_authorization(
        self,
        governance: &GovernanceState,
        registry: &ValidatorRegistry,
        batch: &GovernanceActionBatch,
    ) -> io::Result<bool> {
        if self == Self::Historical
            || (batch.validator_registry_updates.is_empty()
                && batch.cobalt_authority_transitions.is_empty())
        {
            return Ok(false);
        }
        // Only an independently pinned, superseded legacy record may lack
        // action signatures. It must leave the current signing committee in
        // force. Every effective rotation and every Cobalt handoff takes the
        // normal signed-governance path.
        let [update] = batch.validator_registry_updates.as_slice() else {
            return Ok(true);
        };
        if crate::cobalt_handoff::governance_batch_action_count(batch) != 1
            || governance.authority_mode != postfiat_types::GOVERNANCE_AUTHORITY_MODE_FOUNDATION
            || !update.signed_authorizations.is_empty()
            || !update.cobalt_authorizations.is_empty()
            || update.cobalt_decision_certificate.is_some()
        {
            return Ok(true);
        }
        let Some(pin) = update
            .activation_height
            .checked_add(1)
            .and_then(|height| self.pin_at(height))
        else {
            return Ok(true);
        };
        let validators = active_validator_ids(governance)?;
        let retained = pin.signing_registry_root == validator_registry_root(registry, &validators)?
            && (validator_registry_update_previous_validators(update) != validators
                || validator_registry_update_effect_already_reflected(registry, update));
        Ok(!retained)
    }
}

pub fn verify_blocks(options: NodeOptions) -> io::Result<BlockVerificationReport> {
    let store = NodeStore::try_new(&options.data_dir)?;
    recover_ordered_commit_journal(&store)?;
    verify_blocks_from_store(&store, RegistryReplayPolicy::Historical)
}

pub(super) fn verify_blocks_read_only(store: &NodeStore) -> io::Result<BlockVerificationReport> {
    verify_blocks_from_store(store, RegistryReplayPolicy::Historical)
}

#[cfg(test)]
pub(crate) type DamageReadBlocks = Box<dyn Fn(&mut BlockLog)>;

#[cfg(test)]
thread_local! {
    /// Lets a test damage the blocks `verify_blocks` reads, on this thread.
    pub(crate) static DAMAGE_READ_BLOCKS: std::cell::RefCell<Option<DamageReadBlocks>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn verify_blocks_from_store(
    store: &NodeStore,
    policy: RegistryReplayPolicy<'_>,
) -> io::Result<BlockVerificationReport> {
    postfiat_storage::pq_pool::audit(store.data_dir(), &store.read_shielded()?, None)?;
    let genesis = store.read_genesis()?;
    let blocks = store.read_blocks()?;
    #[cfg(test)]
    let blocks = DAMAGE_READ_BLOCKS.with(|damage| {
        let mut blocks = blocks;
        if let Some(damage) = damage.borrow().as_ref() {
            damage(&mut blocks);
        }
        blocks
    });
    let ordered_batches = store.read_ordered_batches()?;
    let archive = store.read_batch_archive()?;
    let receipts = store.read_receipts()?;
    let governance = store.read_governance()?;
    let history_checkpoint = read_history_checkpoint_state_optional(&store)?;
    let history_base_height = history_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.pruned_up_to_height)
        .unwrap_or(0);
    let history_base_ordered_batches = history_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.ordered_batches.len())
        .unwrap_or(0);
    let current_height = history_base_height
        .checked_add(blocks.blocks.len() as u64)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let live_validator_registry = if policy == RegistryReplayPolicy::Historical {
        let next_height = current_height
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
        let (next_governance, registry) =
            validator_set_state_for_block(store, &genesis, next_height)?;
        validate_validator_registry_for_validators(
            &registry,
            &active_validator_ids(&next_governance)?,
        )?;
        Some(registry)
    } else {
        None
    };
    let certificate_validator_registry = read_validator_registry_replay_base(&store)?;
    validate_validator_registry_for_count(
        &certificate_validator_registry,
        genesis.validator_count,
    )?;
    let mut persisted_receipt_counts = HashMap::<String, usize>::new();
    for receipt in &receipts {
        *persisted_receipt_counts
            .entry(receipt.tx_id.clone())
            .or_default() += 1;
    }
    let mut block_receipt_counts = HashMap::<String, usize>::new();
    let policy = match policy {
        RegistryReplayPolicy::PinnedOrdered(pins) => RegistryReplayPolicy::PinnedOrdered(
            &pins[..pins.partition_point(|pin| pin.height <= current_height)],
        ),
        RegistryReplayPolicy::Historical => RegistryReplayPolicy::Historical,
    };
    let current_state_root =
        if effective_storage_commitment_activation_height(&genesis, &governance)
            .is_some_and(|activation_height| current_height >= activation_height)
            && !store.transactional_storage_configured()?
        {
            // A portable logical snapshot intentionally contains no source database
            // pages or node-local generation pointer. Reconstruct the activated
            // backend-independent commitment from its authenticated ordered prefix
            // so the snapshot can be fully replayed before a fresh local generation
            // is built. Finalized writes still fail closed without that generation.
            let mut commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
                &genesis.chain_id,
                &genesis_hash(&genesis),
                genesis.protocol_version,
            )?;
            for batch_id in &ordered_batches {
                commitment = commitment.append(batch_id)?;
            }
            replicated_state_root_v2(
                &genesis,
                &governance,
                &store.read_ledger()?,
                &commitment,
                &store.read_shielded()?,
                &store.read_bridge()?,
            )?
        } else {
            current_replicated_state_root(&store, &genesis)?
        };
    let mut parent_hash = history_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.checkpoint_block_hash.clone())
        .unwrap_or_else(|| "genesis".to_string());
    let mut certificate_governance = history_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.governance.clone())
        .unwrap_or_else(|| genesis.initial_governance());
    let mut certificate_validator_registry = history_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.validator_registry.clone())
        .unwrap_or(certificate_validator_registry);
    let mut certificate_registry_update_ids = certificate_governance
        .validator_registry_updates
        .iter()
        .filter(|update| update.activation_height <= history_base_height)
        .map(|update| update.update_id.clone())
        .collect::<HashSet<_>>();

    if ordered_batches.len() != history_base_ordered_batches + blocks.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "ordered batch journal length {} does not match checkpoint prefix {} plus block count {}",
                ordered_batches.len(),
                history_base_ordered_batches,
                blocks.len()
            ),
        ));
    }

    let mut archive_keys = HashSet::new();
    for entry in &archive.batches {
        let key = (entry.batch_kind.clone(), entry.batch_id.clone());
        if !archive_keys.insert(key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate archived batch {}:{}",
                    entry.batch_kind, entry.batch_id
                ),
            ));
        }
    }

    // Late votes are checked against the committee each voted block was
    // replayed with (decision D5): recorded below, block by block.
    let mut attendance_committees = crate::block_clock::Committees::replayed();
    let mut block_archive_keys = HashSet::new();
    let mut certificate_pricing = if let Some(c) = &history_checkpoint {
        postfiat_execution::pq_proof_quota::recover_pq_pricing(
            &genesis,
            &genesis_hash(&genesis),
            &certificate_governance,
            &c.shielded,
            history_base_height
                .checked_add(1)
                .ok_or_else(|| invalid_data("height overflow"))?,
        )
        .map_err(invalid_data)?
    } else {
        None
    };
    let mut verify_certificate = |index: usize,
                                  block: &BlockRecord,
                                  parent: Option<&GovernanceState>|
     -> io::Result<()> {
        // A hash-governed batch may depend on a fee payer, issued custody or an
        // installed committee. Its accepted state is available after full block replay.
        if let Some(parent) = parent {
            if crate::cobalt_authority::release_height(&genesis) == Some(block.header.height)
                || (index > 0 && blocks.blocks[index - 1].header.batch_kind == "governance")
            {
                certificate_governance.clone_from(parent);
            }
        }
        block_archive_keys.insert((
            block.header.batch_kind.clone(),
            block.header.batch_id.clone(),
        ));
        let expected_height = history_base_height
            .checked_add(index as u64)
            .and_then(|height| height.checked_add(1))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
        if block.header.height != expected_height {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block height mismatch at index {index}: expected {expected_height}, got {}",
                    block.header.height
                ),
            ));
        }
        let ordered_index =
            usize::try_from(block.header.height.saturating_sub(1)).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "block ordered index overflow")
            })?;
        if ordered_batches
            .get(ordered_index)
            .map(|batch_id| batch_id.as_str())
            != Some(block.header.batch_id.as_str())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("block {} ordered batch id mismatch", block.header.height),
            ));
        }
        if block.header.parent_hash != parent_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("block {} parent hash mismatch", block.header.height),
            ));
        }
        if block.header.receipt_count != block.receipt_ids.len() as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("block {} receipt count mismatch", block.header.height),
            ));
        }
        for receipt_id in &block.receipt_ids {
            let referenced_count = block_receipt_counts
                .entry(receipt_id.clone())
                .and_modify(|count| *count += 1)
                .or_insert(1);
            let persisted_count = persisted_receipt_counts
                .get(receipt_id)
                .copied()
                .unwrap_or_default();
            if *referenced_count > persisted_count
                && !archived_wan_devnet2_deduplicated_governance_receipt_allowed(
                    &genesis, block, receipt_id,
                )
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "block {} references missing receipt `{receipt_id}`",
                        block.header.height
                    ),
                ));
            }
        }
        activate_validator_registry_updates_for_height(
            &genesis,
            &mut certificate_validator_registry,
            &mut certificate_governance,
            &mut certificate_registry_update_ids,
            block,
            policy,
        )?;
        let certificate_validators = active_validator_ids(&certificate_governance)?;
        // Independent verification only admits keys from the pinned genesis
        // committee or ordered registry updates. Legacy replay can recover
        // missing historic keys from the node's current registry.
        if let Some(live_registry) = &live_validator_registry {
            backfill_legacy_validator_registry_records(
                &mut certificate_validator_registry,
                live_registry,
                &certificate_validators,
                &format!("block {} certificate replay", block.header.height),
            )?;
        }
        let compact_committee;
        let (certificate_validators, signing_registry) =
            if genesis.compact_votes_at(block.header.height) {
                compact_committee = consensus_artifacts::vote_registry_at(
                    &genesis,
                    &certificate_governance,
                    &certificate_validator_registry,
                    block.header.height,
                )?;
                (&compact_committee.0, &compact_committee.1)
            } else {
                (&certificate_validators, &certificate_validator_registry)
            };
        verify_block_certificate_evidence(
            &genesis,
            block,
            signing_registry,
            certificate_validators,
        )?;
        attendance_committees.record(
            block.header.height,
            certificate_validators,
            signing_registry,
        );
        crate::block_clock::validate_replayed_block_clock(
            &genesis,
            &mut attendance_committees,
            block,
            &blocks.blocks
                [index.saturating_sub(postfiat_types::LATE_VOTE_MAX_SPAN_BLOCKS as usize)..index],
            history_base_height,
        )?;
        let Some(archive_entry) = archive.find(&block.header.batch_kind, &block.header.batch_id)
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} batch payload is not archived",
                    block.header.height
                ),
            ));
        };
        let payload_hash = batch_archive_payload_hash(
            &genesis,
            &archive_entry.batch_kind,
            &archive_entry.batch_id,
            &archive_entry.payload_json,
        )?;
        if archive_entry.payload_hash != payload_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} archived payload hash mismatch",
                    block.header.height
                ),
            ));
        }
        verify_replayed_block_identity(
            &genesis,
            block,
            &payload_hash,
            &certificate_governance,
            signing_registry,
            certificate_validators,
        )?;
        let h = block.header.height;
        let mut meter = postfiat_types::pq_proof_quota::PqBlockMeter::default();
        if block.header.batch_kind == "shielded" {
            let batch: ShieldedActionBatch = parse_archived_payload(block, archive_entry)?;
            reject_unset_orchard_ingress_binding_openings(
                &genesis,
                &certificate_governance,
                &batch,
            )?;
            if BatchArchiveEntry::may_contain_pq(
                &block.header.batch_kind,
                &archive_entry.payload_json,
            ) {
                if consensus_artifacts::active_pq(&genesis, &certificate_governance, h, &batch) {
                    meter = consensus_artifacts::check_pq_effects(
                        &genesis,
                        &certificate_governance,
                        h,
                        &batch,
                        certificate_pricing.as_ref(),
                        &block.fastpay_pre_state_effects,
                    )?;
                } else {
                    consensus_artifacts::check_pq_block(
                        &genesis,
                        &certificate_governance,
                        h,
                        [&batch],
                    )?;
                }
            }
        }
        verify_archived_payload_at(
            &genesis,
            block,
            archive_entry,
            Some(&certificate_governance),
        )?;
        let hash = genesis_hash(&genesis);
        if let Some(start) = certificate_governance
            .pq_congestion_pricing_v1_activation_height(
                &genesis.chain_id,
                &hash,
                genesis.protocol_version,
            )
            .filter(|a| *a <= h)
        {
            if h == start {
                certificate_pricing = Some(
                    postfiat_types::pq_proof_quota::PqPricingState::initial(start),
                );
            }
            let quota = consensus_artifacts::quota_at(&genesis, &certificate_governance, h)?;
            certificate_pricing
                .as_mut()
                .ok_or_else(|| invalid_data("pq_local_unavailable"))?
                .apply_accepted_block(h, quota, meter.pq_verify_units)
                .map_err(invalid_data)?;
        }
        if parent.is_none() {
            update_governance_for_certificate_replay(
                &mut certificate_governance,
                &certificate_validator_registry,
                &genesis,
                block,
                archive_entry,
            )?;
        }
        parent_hash = block.header.block_hash.clone();
        Ok(())
    };
    let selected_replay_root = if genesis.root_account_hash.is_some() {
        Some(verify_replayed_blocks_observing(
            &store,
            &genesis,
            &blocks,
            &archive,
            &receipts,
            policy,
            &mut |_, _| {},
            &mut |i, b, state| verify_certificate(i, b, Some(state)),
            &mut |_, _, _, _, _| Ok(()),
        )?)
    } else {
        for (index, block) in blocks.blocks.iter().enumerate() {
            verify_certificate(index, block, None)?;
        }
        None
    };

    for (batch_kind, batch_id) in archive_keys {
        if !block_archive_keys.contains(&(batch_kind.clone(), batch_id.clone())) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("archived batch {batch_kind}:{batch_id} has no matching block"),
            ));
        }
    }

    for (receipt_id, persisted_count) in persisted_receipt_counts {
        let block_count = block_receipt_counts
            .get(&receipt_id)
            .copied()
            .unwrap_or_default();
        let certified_deduplication = persisted_count == 1
            && block_count == 2
            && blocks.blocks.iter().any(|block| {
                archived_wan_devnet2_deduplicated_governance_receipt_allowed(
                    &genesis,
                    block,
                    &receipt_id,
                )
            });
        if block_count != persisted_count && !certified_deduplication {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "receipt `{receipt_id}` appears {persisted_count} time(s) in receipts but {block_count} time(s) in blocks"
                ),
            ));
        }
    }

    let replay_state_root = match selected_replay_root {
        Some(root) => root,
        None => verify_replayed_blocks(&store, &genesis, &blocks, &archive, &receipts, policy)?,
    };

    if let Some(tip) = blocks.blocks.last() {
        if tip.header.state_root != current_state_root && replay_state_root != current_state_root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block tip state root {} does not match current state root {} or replay state root {}",
                    tip.header.state_root, current_state_root, replay_state_root
                ),
            ));
        }
    } else if replay_state_root != current_state_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "genesis state root {replay_state_root} does not match current state root {}",
                current_state_root
            ),
        ));
    }

    Ok(BlockVerificationReport {
        verified: true,
        block_count: blocks.len(),
        tip_hash: parent_hash,
        state_root: current_state_root,
    })
}

pub(super) fn verify_replayed_block_identity(
    genesis: &Genesis,
    block: &BlockRecord,
    payload_hash: &str,
    certificate_governance: &GovernanceState,
    signing_registry: &ValidatorRegistry,
    certificate_validators: &[String],
) -> io::Result<()> {
    let block_evidence = BlockEvidence::from_block(block);
    let expected_hash = if consensus_v2_active_at(genesis, block.header.height) {
        let commit = block.header.consensus_v2_commit.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} is missing activated consensus v2 commit",
                    block.header.height
                ),
            )
        })?;
        let committee_epoch = 1u64
            .checked_add(
                certificate_governance
                    .validator_registry_updates
                    .iter()
                    // A registry update recorded for height H is committed by
                    // the committee that was active at the start of H.  The
                    // replacement committee signs from H + 1 onward.  This
                    // must match `activate_validator_registry_updates_for_height`,
                    // which deliberately applies only updates strictly older
                    // than the block being replayed.
                    .filter(|update| update.activation_height < block.header.height)
                    .count() as u64,
            )
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "consensus v2 replay committee epoch overflow",
                )
            })?;
        let (validators, committee_epoch) = consensus_artifacts::validator_set_for_height(
            genesis,
            certificate_governance,
            signing_registry,
            certificate_validators,
            block.header.height,
            committee_epoch,
        )?;
        let domain = postfiat_ordering_fast::consensus_v2_domain(
            genesis.chain_id.clone(),
            genesis_hash(genesis),
            genesis.protocol_version,
            committee_epoch,
            &validators,
        );
        let committed = postfiat_ordering_fast::verify_consensus_v2_commit(
            &domain,
            &validators,
            commit,
            &postfiat_ordering_fast::ConsensusV2QcGraph::default(),
            postfiat_types::consensus_v2_timeout_qc_merge_activation_height(
                genesis,
                certificate_governance,
            ),
        )
        .map_err(invalid_data)?;
        let expected_parent = if block.header.height == 1 && block.header.parent_hash == "genesis" {
            consensus_v2_genesis_parent_id(&domain).map_err(invalid_data)?
        } else {
            block.header.parent_hash.clone()
        };
        if committed.height != block.header.height
            || committed.parent_block_id != expected_parent
            || committed.payload_hash
                != crate::consensus_v2_finality::finality_payload_commitment(
                    genesis,
                    payload_hash,
                    &block.receipt_ids,
                    &block.fastpay_pre_state_effects,
                )?
            || committed.state_root != block.header.state_root
            || (genesis.validator_profile.is_some()
                && (committed.bridge_exit_root != block.header.bridge_exit_root
                    || committed.pftl_uniswap_receipt_root
                        != block.header.pftl_uniswap_receipt_root
                    || committed.external_lane_export_root
                        != block.header.external_lane_export_root))
            || committed.time_and_late_votes_root != block_evidence.time_and_late_votes_root
            || commit.proposal.proposer != block.header.proposer
            || commit.proposal.round.view != block.header.view
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} consensus v2 commit does not match replayed block",
                    block.header.height
                ),
            ));
        }
        committed.block_id
    } else {
        if block.header.consensus_v2_commit.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} carries consensus v2 commit before activation",
                    block.header.height
                ),
            ));
        }
        block_hash(genesis, &block_evidence, &block.header.certificate_id)?
    };
    if block.header.block_hash != expected_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block {} hash mismatch", block.header.height),
        ));
    }
    Ok(())
}

pub(super) fn verify_archived_payload(
    genesis: &Genesis,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
) -> io::Result<()> {
    verify_archived_payload_at(genesis, block, archive_entry, None)
}
/// Checkpoint verification can recover the parent fee tuple even when the
/// snapshot contains the checkpoint's own pages. Recovery stops before h.
pub(super) fn verify_archived_payload_with_state(
    genesis: &Genesis,
    block: &BlockRecord,
    entry: &BatchArchiveEntry,
    governance: &GovernanceState,
    shielded: &ShieldedState,
) -> io::Result<()> {
    let height = block.header.height;
    if block.header.batch_kind == "shielded"
        && governance.pq_quota_active_at(
            &genesis.chain_id,
            &genesis_hash(genesis),
            genesis.protocol_version,
            height,
        )
    {
        let batch: ShieldedActionBatch = parse_archived_payload(block, entry)?;
        consensus_artifacts::check_pq_candidate(
            genesis,
            governance,
            height,
            &batch,
            shielded,
            &block.fastpay_pre_state_effects,
        )?;
        return verify_archived_payload_at(genesis, block, entry, Some(governance));
    }
    verify_archived_payload(genesis, block, entry)
}

fn verify_archived_payload_at(
    genesis: &Genesis,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
    governance: Option<&GovernanceState>,
) -> io::Result<()> {
    if archive_entry.batch_kind != block.header.batch_kind
        || archive_entry.batch_id != block.header.batch_id
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} archived payload key does not match block header",
                block.header.height
            ),
        ));
    }
    let direct = if genesis.root_account_hash.is_some() {
        block.fastpay_pre_state_effects.len()
    } else {
        0
    };
    match block.header.batch_kind.as_str() {
        "transparent" => {
            let batch: TransactionBatch = parse_archived_payload(block, archive_entry)?;
            crate::account_block_budget::check_batch(
                genesis,
                &batch,
                &block.fastpay_pre_state_effects,
            )?;
            verify_archived_transparent_batch_id(genesis, block, &batch)?;
            verify_archived_payload_receipt_count(
                block,
                (batch.transaction_count() + direct) as u64,
            )
        }
        "governance" => {
            let batch: GovernanceActionBatch = parse_archived_payload(block, archive_entry)?;
            crate::account_block_budget::check_batch(
                genesis,
                &batch,
                &block.fastpay_pre_state_effects,
            )?;
            if genesis.ledger_engine_activation_height.is_some() {
                verify_governance_action_batch_id(genesis, &batch)?;
                verify_archived_payload_id(block, &batch.batch_id)?;
                // A root-key commitment binds the receipt ids, and the keyed commit
                // and replay compare them with execution; refusals, direct effects
                // and storage amendments make the count unpredictable from the batch.
                let count = if genesis.root_account_hash.is_some() {
                    block.receipt_ids.len()
                } else {
                    crate::cobalt_handoff::governance_batch_expected_receipt_count(&batch)
                };
                return verify_archived_payload_receipt_count(block, count as u64);
            }
            verify_archived_governance_action_batch_id(genesis, &batch)?;
            verify_archived_payload_id(block, &batch.batch_id)?;
            verify_archived_payload_receipt_count(
                block,
                (crate::cobalt_handoff::governance_batch_expected_receipt_count(&batch) + direct)
                    as u64,
            )
        }
        "shielded" => {
            let batch: ShieldedActionBatch = parse_archived_payload(block, archive_entry)?;
            crate::account_block_budget::check_batch(
                genesis,
                &batch,
                &block.fastpay_pre_state_effects,
            )?;
            if let Some(gov) = governance {
                consensus_artifacts::verify_shielded_for_height(
                    genesis,
                    gov,
                    block.header.height,
                    &batch,
                    pq_payment_actions::PqWorkClass::Consensus,
                )?;
            } else {
                verify_shielded_action_batch_id(genesis, &batch)?;
            }
            verify_archived_payload_id(block, &batch.batch_id)?;
            verify_archived_payload_receipt_count(block, (batch.actions.len() + direct) as u64)
        }
        "bridge" => {
            crate::policy::check_bridge(genesis, block.header.height)?;
            let batch: BridgeActionBatch = parse_archived_payload(block, archive_entry)?;
            crate::account_block_budget::check_batch(
                genesis,
                &batch,
                &block.fastpay_pre_state_effects,
            )?;
            verify_bridge_action_batch_id(genesis, &batch)?;
            verify_archived_payload_id(block, &batch.batch_id)?;
            verify_archived_payload_receipt_count(block, (batch.actions.len() + direct) as u64)
        }
        other => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} has unknown batch kind `{other}`",
                block.header.height
            ),
        )),
    }
}

pub(super) fn verify_archived_transparent_batch_id(
    genesis: &Genesis,
    block: &BlockRecord,
    batch: &TransactionBatch,
) -> io::Result<()> {
    verify_archived_payload_id(block, &batch.batch_id)?;
    crate::mempool_proposals::require_heartbeat_batch_allowed(genesis, batch, block.header.height)?;
    let batch_domain = mempool_batch_domain(genesis);
    let reference = match reference_for_batch(&batch_domain, batch) {
        Ok(reference) => reference,
        Err(error)
            if archived_transparent_legacy_batch_id_allowed(genesis, block, batch, &error) =>
        {
            return Ok(());
        }
        Err(error) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} archived transparent payload invalid: {error}",
                    block.header.height
                ),
            ));
        }
    };
    verify_batch_payload(&batch_domain, batch, &reference).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} archived transparent payload unavailable: {error}",
                block.header.height
            ),
        )
    })?;
    verify_archived_payload_id(block, &reference.batch_id)
}

pub(super) fn is_historical_wan_devnet(genesis: &Genesis) -> bool {
    // Recorded in testdata/wan-devnet-height-2-seed/chain_tip.json.
    const GENESIS_HASH: &str = "231b1cfb63439c23bdcc3f7ea2f7f3ce7a53f9abffef8f720f47421b575f16e7f2d9ad5e61298207be2e9ce08743f870";
    genesis.chain_id == "postfiat-wan-devnet" && genesis_hash(genesis) == GENESIS_HASH
}

pub(super) fn archived_transparent_legacy_batch_id_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    batch: &TransactionBatch,
    error: &postfiat_mempool_dag::AvailabilityError,
) -> bool {
    // WAN devnet block 9 was produced before the transparent-batch reference
    // algorithm was tightened. The archive remains safe only if the old
    // payload self-id matches the certified block id; receipt/state replay
    // still has to reproduce the recorded chain state.
    is_historical_wan_devnet(genesis)
        && block.header.height <= 9
        && batch.batch_id == block.header.batch_id
        && error.to_string().contains("batch id mismatch")
}

pub(super) const WAN_DEVNET_LEGACY_NAV_PROFILE_ID_SCHEMA_MAX_HEIGHT: u64 = 8;
pub(super) const WAN_DEVNET_LEGACY_NAV_REPLAY_MAX_HEIGHT: u64 = 119;
pub(super) const WAN_DEVNET_LEGACY_CASH_OMITTED_SP1_NAV_MAX_HEIGHT: u64 = 338;
pub(super) const WAN_DEVNET_LEGACY_STRICT_DOMAIN_VALIDATION_HEIGHT: u64 = 73;
pub(super) const WAN_DEVNET2_DEDUPLICATED_GOVERNANCE_RECEIPT: (u64, &str, &str) = (
    66,
    "2657b1fcc26ec48d0c55e26d75abab784e287f5022d03f1c77eb54028538d4487dc472239346288cfd65a857b473e8b8",
    "219306e62688976275b0c98499a4f43e2d69ced8e2d2ee12c35ca486896ed2f4fbc92fcfa5c997e1614d69ac20ad39d9",
);
pub(super) const WAN_DEVNET_LEGACY_DOMAINLESS_WITHDRAWAL_BATCHES: &[(u64, &str)] = &[
    (
        46,
        "bae0de84b72e1b627304f08ae2338a2e09797f5336b560f68bd4a1be21702f9f2650a1b3ac4982e3c82c9bf5eee87561",
    ),
    (
        60,
        "f9eb69b4fd622076a58e3d1a4b9c896f189df47dcc584608e74fbd6f3f7d29ebc9fcaf93a1becb0390e8b51399164046",
    ),
];
// Immutable, certificate-bound pre-pricing Asset-Orchard swaps in the existing
// WAN devnet-2 archive.  Current live swaps never enter this compatibility
// path: both height and the canonical 48-byte batch digest must match.
pub(super) const WAN_DEVNET2_PRE_PRICING_SWAP_BATCHES: &[(u64, &str)] = &[
    (17, "ace64594dd02afedcab12a380d16a4b3e754ec14463f0daf971b9962c0bd9093c9b73f74bd81f4c735b328fee4d9c620"),
    (27, "533aa560bdbc65251d0ab43daa60f51a93349b8f60f566adfa3a809356e2a18bd2edaa8930324904e481b353bf2fccc7"),
    (53, "7008f642f7e72064837b2bb906826740769ac6f1342509e293d2d46f7dfe0109b05a5864e77234b8abbe993654585ff2"),
    (60, "405b4b1e3ae6c3b50b5700d1bb7a0f780f73573ccc8389515d3c4ccbaeff89982acbd41f3cc17d71c3b05e688d66e60d"),
    (67, "f079e4234442cda2ca735fb47682d758536ba0183eeb1850f1029e4053450338b8cc889db681bb54cc0a4f2b71a847b4"),
    (68, "ec063c3f220b343c608e0284a710bd2229819e3941645c32d23067213aaf8b1ab2144b014d9110d4a027ed38b1bedb77"),
    (81, "92ca66f9323b8ae676c3417acbb88945494328f24d12fa1e30c627b564d7840ee38dcd224f80ad318fb29e853a28f595"),
    (85, "6183df1fe3d751c70e20b02059f2d553984e31d44c9f76ff6538895d729d72687e54b34da7130540f92c51d80149e39a"),
    (120, "5ae44ddaf3830a375f1b1d0cf6e1ce607c37ba6517804b9207a4e21b9b0070c3997a284ea8be0ebf8f9c1d33f91fe8ad"),
    (124, "ccb966d2c47b9513ca8ad55d8af93faf355ed597c63b8530f3ad46e9fb2374c7792059da8a0ef43faad219c66b4a23c1"),
    (130, "81e31487e7513ea3297ccef7c2e24022b94e29f3f8766313f9699ca443dd6772c5b2214ca9793627aba1fcf193eec6e1"),
    (151, "0266ed5d6b216fb26793b22a535ffb283a2d063c0a675023107bac303567f8b76f0704fadaa039c1c54996585e237ecb"),
    (176, "f1a7293e4274832511266e6d0a7b5e8053223f86184828ec53cdb96decdce920cb5bdbdfb9d098f6a32bafdff125494b"),
    (194, "d1831688265bbd96410d8b86930ebe9bef0ed5811392708417721f994c112c717b038c3b6a34dd3c0464027922c746ca"),
    (222, "bb5960a9f5785b9ab2ccdbc36c7773708614545608a17a28a2bf862f986c64a3ec17c76b8940c0db8d2a624333ee6c6d"),
    (346, "f70f32f040c3178c9dd8676eff7d6722543604680c74c70af30af11baef8082f6566ebd8c214f8971984c394e76e080d"),
    (365, "300ba8d714b69d00f46b85b49056be71682a4508880119e0b5c64aac5c0696d43af3ac5757721ffab92273f5d5054b84"),
    (381, "1844558c740548c3b9114d18c98db48c719edaa4153d1150f7c842115d7ea1a753110902f0d1b0016f1f8438e42de8e8"),
    (397, "affb91f5409247273b070a90a2b448e7c8b5e62f153cbc22496f5bfdf0e3ecf63d2a059dba7774b02f92f8f4a294d3ff"),
    (411, "6513538cd737df18b98c78091292257f48364e58a84ed6ccf13bc96811fb729c1393e562ca9b01d1712dec7ad1e4c938"),
    (430, "b8052093d42d9bfbb567c068fc80dc782bbe81e4579f336ca1a44d925ddd7f018c2535c48f9b822189f309741d155bc5"),
    (446, "e007ab886278eccf00d78a85946b1b346226a7173d0e0a4f6b096918139af5bd46bab6665bb99f97671a7a496f71830c"),
    (462, "f62dc842d51f340621cbda9788949e034da5c02e84b54b55da62d00f608035f19dca94c990e98e1658a195d054712587"),
    (481, "52a05829a88b4ddc1f62ccf91bee694730814e6b1a92527e911c79199a75ec0c90b71857a58597abd9cd56d36e775596"),
    (497, "e55f2f94f4933f83e5be29d52f97aa048ae69d96510be04ae96df4f3024c0f24e9c45be68386f51426bf597241a920cb"),
    (557, "3069a1c7bdff661979a84eb651e75cf1c4671674676b3965f0eed1b45810aa63919388279d006b4ebf5496bb5d68a982"),
    (571, "95b8b10d9ba9ceae2427211cce62ae64aa9d677e515ff8e6a54541fccaa7b61bbaab4c0d297d4b9af03bf3569818ad8e"),
    (584, "f167225cf97a5ec929943750e622a39b8886a35991e1af856d813469443c1e9b18e766a739ed08a062cea233ceb742e4"),
    (588, "b8f27a67fd1967c81b358eb3b6e6fb1021f522d034577e87a0c1a6c8a910c027bb1783fa806aa9259508ae11a2edae88"),
    (592, "9708a26414ea3348e7ddcd71f369cd6e09bfc8f5d0b6219b4ed9e358233a184ac36bab5744f0b7be084376a1566bce7e"),
    (596, "b7ef49cab92da1bb59acf0becda2403cb2f2ea1a33688d293425aa08e6e0b2991a6ebc63686f0eb62bd6df5c2afa7eba"),
];

pub(super) const WAN_DEVNET2_PRE_REPIN_PRIVATE_EGRESS_BATCHES: &[(u64, &str)] = &[
    (82, "95cfdfc8d5d8f523709431209de3722be2daaa826180068d2eac5974e58355a21216e490a216bf681652bc6a77dacd07"),
    (86, "59738b56be1a970b37e297905e34870080fe8b2ac155117cf79ae2b52a3b5a24d494900c8d6d3a06869c564e15547227"),
    (121, "cf575779f9e6cd67b6fc24b2d98ed5f0ce0b154bad6fc2cd150e38e6672d69dbb522ff01e54bf638ed4f38bb3969febc"),
    (125, "6fa1b7a06990d7e245c99483cf0e33ac06f67d2f2ebf395fcba01ae045883a94f580b2519dd4d24546b818af033f73d3"),
    (131, "d6eab968fe3e3aa338869cc757f3673a073df35d92d1432d8e355422ddefea502cd204e4c07bd9331aad84552daf2787"),
    (152, "4820ebf8a4dd27f0592f612ecf97e737fae1fb4efc5d23367565fbbf404494936ce4d0f3f5037c3d94b62b36058221cf"),
    (177, "1334ac6fa81376aa9936c0fcdfd0f189c281607220d01e8747b36a34e2a8749c7ac1afb613857b7d14d4a391546ed934"),
    (195, "f9f02af0e085b0a769802e26baecf9eeed4960deb22cd772b6878216c86b6266217e61313daeeaaf2826514412af84a1"),
    (223, "0e7630f9caf4071b1d51af12dd13c29b7a3632d3d76f77e577e21c3e43ebb58bfc159e7e0c85986dbebbe151a9989645"),
    (347, "48dd0525256e586a2ee8344c0718ae14e6b7731004b21643d9eb621c218a6f7c64d0513d51fa8b8615ee6639d859db5b"),
    (366, "7e68e92cfeb6129cf299d28462af538ef2dc9252b47e6f42ad3407f14ad186db897ad6093ec70e4730dac5ce4c3395a0"),
    (382, "5b79be128dd9cf43cbd5f388e64ba889f54360d5f0a5e77e2e50b990afe935ae86d6119334369f542b26fa454c0cf8c0"),
    (398, "26308ad7148166724fc0ec43de4947dbf49522b2dd0d5e2f2462689e01dcb1d135be3428baa552a5e4c7245936a4e566"),
    (412, "d53958010ec8f893de952f3c2dcfc80a3cf1e04d65557a5976fd3eda3ecf8c6259feb500fe2e234fc8fce93f150f1720"),
    (431, "9c6b4355ecc64c6f7c819f2b3ab2e88ba54e9ea0cf9ff6e88a0cc2a4aac09cd94cc95ff85f2e14f65417451574159c3b"),
    (447, "32c46fa79bb9f1d843170009c88afaaa981ce97358d46cedb7bc4b8cfbc30210f0b0b31c4efbd764d8977c8736eb9438"),
    (463, "82e3eeaba40beedee749761c3031805d6e1ac04e35d30da071988c11f25ea07c33ee21ccc49882493e464fb6db15240e"),
    (482, "1f6bd89492bb4f4aec46b3de917bf54979147ebc1280c20517204117f22c795a4fb0e17572750d9424cad4272ef6e5ae"),
    (498, "24791386a52b8101a05e659496887e08f374761e6769351766ec0ac5420caf85f427e16c4cf5eab85967b1047a683862"),
    (542, "bc6daa09e53311d71bffe07be0041c15f80d38e491da840953188db92ff7b3ca65a0407aba66ea2d44f3b7fbcedf3122"),
    (543, "4136a4045193862c70c2cec65d32afcb034c317037ab0eea8dc4c78734e14e84ea45a267508fc12ac3d3aab198e76a1f"),
    (544, "24224bd3e97cf94c9f2063d6dc5cdfb5c4a0e355deeb554dce41fd03c1859aea19017762ebc7876ebad6f48c7313c173"),
    (558, "f1495066f01bf70d5511910cdced5a15ed01eba76a607281117a897d26d25e8d841917c7fa98bd2973f954afb902c052"),
    (572, "f0c16df5910caa969ee4aaf034bca57a6ea5c2a38239abf57091fccf2aa995d791f2bbfade6006024da05d0a69095040"),
    (585, "05448929ca506772612ff7b537de70aa716e7c0946a7f4e2dbecf12458374e83f561d01ba3d9739caa7b9b3b2cee5c2c"),
    (589, "e6d29f2ad2e1b16ec73d4d9faf40da3a6a71088b1d42fccb2d9d3bf33c8dbb677659340c7389982bf77e63389f07e6ef"),
    (593, "fb8a14773cd843138be13858ee3e0b0a7d040bd2d33ea7e856d97e0ba8c69bfb9381e55949baded1f2dc8921dae5fbdd"),
    (597, "6515ab3ccf4255246278f623719b8e3d8bd1bb75153a4ff0fb010fe452da0acaebd7530efcde59abd6899ae65daef50f"),
];

// One certificate-bound private-primary issue was rejected before that action
// gained an explicit archive-replay rejection. Both the historical and current
// receipts are zero-fee rejections and therefore have the same no-state-change
// effect. Keep this compatibility tuple exact: it is not permission to execute
// a historical private-primary action under current rules.
const WAN_DEVNET2_ARCHIVED_REJECTED_PRIVATE_PRIMARY_ISSUE:
    (u64, &str, &str, &str) = (
    377,
    "aed030cd9716c15217cd371820c74bc88d589dc0dadf5e4cd4145d83ffe99197d613da52a72966bf0db5de6159f7d570",
    "4af10a87b60ce1343054b770d4b265e08ee2ca4a1cc0ee28894377de8c2c3d9f01e293adb39c0021407e3cf556daba9a",
    "588d078c219ad6bebfa48669ee980d31ae27936981ba8335a2bfd8da246497f9598057413601b73eef9b63438c924bfb",
);

// Immutable, certificate-bound private-primary actions accepted before the
// node gained an explicit archive-replay gate for this action family. Replay
// still performs the complete proof, policy, capacity, supply, nullifier, and
// state-root validation; these tuples only authorize entering that normal
// deterministic transition for the historical batch at its committed height.
// Retained as the immutable historical compatibility record; consumed by
// archive execution and receipt-ID replay compatibility.
const WAN_DEVNET2_ARCHIVED_PRIVATE_PRIMARY_ISSUES: &[(u64, &str)] = &[
    (
        378,
        "1d971584eb5cf2752aed24b7128f0412517a12844549998a66879634d3c70fe73d6ae209317052f2fd696f17f08a8b11",
    ),
    (
        420,
        "84e65da8e8e8116edd9211ae6e959780e0317a08be205747876e973d51d97a865925a1addb1f79fcb529a77cc1c8a581",
    ),
    (
        444,
        "1d82643e943210392c423a7c204edf1e68d49c92e8c9b13010215842da88cfd28abbf7655300decb2cffb9ffeec4cc86",
    ),
    (
        457,
        "3bab99198a34dd839ac50baac27eff49027db440bebb64ec67aa1de026f322d34620ee8f97a6dd2130eb4e4ffa6040c9",
    ),
    (
        472,
        "f557663997c1cdb5ab903810ef5b27f52455c6b6c6fa923765a5bcff24b6d66dfff9e8bec67732690c8ba3832d0ad366",
    ),
    (
        483,
        "ae642f1cce0e11116a6ae5965ec7704846f55ae40113a2650fada8604aee5ccec2c28f2b4bb067db7c803441eadae2de",
    ),
    (
        486,
        "9be5bca8a97e09bae57be6a7ed4381226db0589f368070a2a6c2956b23783c12ddf5e563c962ee9ab24573e24577325f",
    ),
    (
        488,
        "e9cfba8b55fc9d4bbb66a891cff186756465ea1ca65d27acc04f02af0c50a0032bfa78bcfe91553e0a27f290a1475e70",
    ),
    (
        490,
        "c598fc7f44c437caa638d42d99c566cdb40c72bf427605630a70acbe95ccbc7b82c71cda0797bd58514859e6cfbbf626",
    ),
    (
        493,
        "ae53f0eaaad64acb425c6bc945a09afd8ed791e283e8b325f9dcc126ad3a3e0426408d221faa8204b8cfd900c5f0ade1",
    ),
    (
        496,
        "f1446783adf423ca466f03746b09d3456ae5233917276edc36e0002eee62a55442eddb4c8ba4e49f14dd01e0be03d925",
    ),
    (
        499,
        "739e6adcb524c6abdb652c139899a12bcc689dbcce00f08d25f55ed16b756f07789f850333da3831c828f722ada2dcf0",
    ),
    (
        502,
        "0bbe6a447ffd986b3174ba8260ea11a3b118b10333d63e97425195413040f900d7e0d3f351358942709dd662caa46a53",
    ),
    (
        505,
        "5d181935a18ffd33908fdaf245bfd7730a16fdaa5f167dff63aa31098ecd20911b7e917168ac9c96699e8e89113f88b1",
    ),
    (
        508,
        "7f90d008d8700073f79a784432be31d02a209be24e511243fef12f96820138a7ac219b72d303d3b6b4574ed210511399",
    ),
    (
        511,
        "d4012506757cb1978d19c6492c8622f5ffeaa6e006ac5f2ca90439cc086f139552f48c6d66045f1fa4fb8253115eefef",
    ),
    (
        514,
        "1bf9ffd48e17ee18a269462990aea0722293649abfa25e0e35dcb19daccd0d5568959739e3455fdd16bfe949cb784fae",
    ),
    (
        517,
        "f03014f9da7780ccccaec4bc8541f7a34e3ac5ebc6ea7322e28c6fe87052a228f4f4f8f03dc10f7eb28f8bab71abec1d",
    ),
    (
        520,
        "1d06382cdd1fc4514c7ffd4e2c7d88b9d6a026e1adb78bdd1157d3e2cce1f8f4e4a4b7aec55042f49040e552b67e8976",
    ),
    (
        523,
        "4dd0748bd6db07fd8b06957d2062596618017bd236c5fb3898c2049395b95526e0e5e8f6a4ee24a327116ce0cf0189c0",
    ),
    (
        526,
        "abe740c7e040fa4c33254487e44adb6649b68db5a979f7187538880fa4fc891e0224c3bd6f5c46fa7117b4bfbcd1d109",
    ),
];

const WAN_DEVNET2_ARCHIVED_PRIVATE_PRIMARY_REDEEMS: &[(u64, &str)] = &[
    (
        407,
        "7a494fc0cfa8f99b681fe8501ec2425e0307be771dfe4fcc26634586bbeb4675b77862d009d518ff1650e724a19fce01",
    ),
    (
        435,
        "befbaaa94d823b21c0c9eb4ff1a04a90ad7a62149321946732c40b46c1d0c59a313f0ecf8b4e676095dacbbd12faa15c",
    ),
    (
        450,
        "e6e0bee680ef1e1a18c00c040fcc669de4723583e751bbf61d688f0484ef2339562c7c7557a36f3d9e3a357438f18736",
    ),
    (
        463,
        "a17d99bb7a7aad3ed5fdca82ae95f5aab794b90bdfe788b3e02d304ad00d84179fbe1235e4f3463480836e4db3fa8675",
    ),
    (
        478,
        "409c9c7cc8b2298ef1525d68bb9e496582702316a0b90f23c410866526302dd6c6e57dd598cee535c957dcbccec0db4e",
    ),
    (
        484,
        "331f9f040ec952e2dc46efff80015c2caeb001abb6b48dd1f11e35f8d802be8fc7ecbc2f8bf8672639697af7197dcb04",
    ),
    (
        489,
        "9ad722f2f2bbc055c35305870fce6e553b59a40701fe08b6c6408af233b59eaf164fac841cb7b5659521408e9c3e784b",
    ),
    (
        491,
        "60faaf3fa75bf60f32615d02fdddbd0c3ff25f04a8e286293f4a6504f565365113e8fe3f8c149a9b026e3c81eacc2b7a",
    ),
    (
        494,
        "2c6fbc8365b21660b796cb407a5de6c6456109a8c0ecf35c685d08b713e315383b2879a2a4512e9022bbe70b83aa9281",
    ),
    (
        497,
        "dd7332908f701fa2b5b27724f7ed5c8dfe703d7277499907b2c0532b85e49f579700898ed58261ce7923b27595339e1f",
    ),
    (
        500,
        "73f50a92fa6970cba5dd56773cc02fe8888da3d7e57566599345fae3048caa12958fb528cde886da608ae4f3e0aa8784",
    ),
    (
        503,
        "0ae00ef985ad94515a3017b3259216508cfdbd88e7dfc0bb98bcb02e339a93ed14890b06ea03a1f557502f69fa8a6742",
    ),
    (
        506,
        "d627bf0b6d8f1cb00eff41e5489e5e2b36528511b210ae0d0f6104868d8594626f85562820424fa2b9e9baf5290ba0d8",
    ),
    (
        509,
        "4e91d597b8969823d8e0d7a43a1dd685d6afdfc87d25c29349bbc6f8a85dd20900ed8a44ccea113215c86ad0f38ee451",
    ),
    (
        512,
        "1c7c432c4ef9ecb5e20b90bc4643853df45413eb8708683cc9d7399623c189cef9f535256dd8f5662483df9bcef48419",
    ),
    (
        515,
        "617d843167773d2dc84d2d274e2d22d5ad31baf8bc8016bd66e4ed1f2aa4866c0fef5de662d23bdd19121f9eb6d2e1a0",
    ),
    (
        518,
        "2215412f8ae898c62aa5a15e053fe1c9b886384222e44d20f3fe0cb221b86e0d5a69b755b2fc409f8824ba8f6c04b6ab",
    ),
    (
        521,
        "b314569ba4a277bf8039ae7a4101a17ec4e341f18d471d5c3dcb0a01a0780feed44f56f88b006effc68509d67f4c97b4",
    ),
    (
        524,
        "d2fafa9fd50928b01199daef1f556dc321acde47732cb77fb100d954d6f1a06e733ae342aa6bd1646a75f1ace185570b",
    ),
    (
        527,
        "37989cf924c9feff9eb669f78ad5cbcdb86b4861bd6c2ef80cb02c181717f07359b24e034cff5aa208aad2e20db1c8fd",
    ),
];

pub(super) fn archived_wan_devnet2_pre_pricing_swap_allowed(
    genesis: &Genesis,
    height: u64,
    batch_id: &str,
) -> bool {
    genesis.chain_id == "postfiat-wan-devnet-2"
        && WAN_DEVNET2_PRE_PRICING_SWAP_BATCHES
            .iter()
            .any(|(allowed_height, allowed_batch_id)| {
                height == *allowed_height && batch_id == *allowed_batch_id
            })
}

pub(super) fn archived_wan_devnet2_pre_repin_private_egress_allowed(
    genesis: &Genesis,
    height: u64,
    batch_id: &str,
) -> bool {
    genesis.chain_id == "postfiat-wan-devnet-2"
        && WAN_DEVNET2_PRE_REPIN_PRIVATE_EGRESS_BATCHES.iter().any(
            |(allowed_height, allowed_batch_id)| {
                height == *allowed_height && batch_id == *allowed_batch_id
            },
        )
}

pub(super) fn archived_wan_devnet2_deduplicated_governance_receipt_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    receipt_id: &str,
) -> bool {
    let (height, batch_id, allowed_receipt_id) = WAN_DEVNET2_DEDUPLICATED_GOVERNANCE_RECEIPT;
    genesis.chain_id == "postfiat-wan-devnet-2"
        && block.header.height == height
        && block.header.batch_kind == BATCH_KIND_GOVERNANCE
        && block.header.batch_id == batch_id
        && receipt_id == allowed_receipt_id
}

pub(super) fn archived_wan_devnet_legacy_nav_profile_id_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    is_historical_wan_devnet(genesis)
        && block.header.height <= WAN_DEVNET_LEGACY_NAV_REPLAY_MAX_HEIGHT
}

pub(super) fn archived_wan_devnet2_legacy_receipt_id_drift_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    archived_wan_devnet2_pre_pricing_swap_allowed(
        genesis,
        block.header.height,
        &block.header.batch_id,
    ) || archived_wan_devnet2_pre_repin_private_egress_allowed(
        genesis,
        block.header.height,
        &block.header.batch_id,
    ) || archived_wan_devnet2_rejected_private_primary_issue_allowed(genesis, block)
        || archived_wan_devnet2_private_primary_receipt_id_drift_allowed(genesis, block)
}

fn archived_wan_devnet2_rejected_private_primary_issue_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    let (height, batch_id, _, _) = WAN_DEVNET2_ARCHIVED_REJECTED_PRIVATE_PRIMARY_ISSUE;
    genesis.chain_id == "postfiat-wan-devnet-2"
        && block.header.height == height
        && block.header.batch_kind == BATCH_KIND_SHIELDED
        && block.header.batch_id == batch_id
}

pub(super) fn archived_wan_devnet2_private_primary_execution_allowed(
    genesis: &Genesis,
    height: u64,
    batch_id: &str,
    is_redeem: bool,
) -> bool {
    let allowed = if is_redeem {
        WAN_DEVNET2_ARCHIVED_PRIVATE_PRIMARY_REDEEMS
    } else {
        WAN_DEVNET2_ARCHIVED_PRIVATE_PRIMARY_ISSUES
    };
    genesis.chain_id == "postfiat-wan-devnet-2"
        && allowed.iter().any(|(allowed_height, allowed_batch_id)| {
            height == *allowed_height && batch_id == *allowed_batch_id
        })
}

fn archived_wan_devnet2_private_primary_receipt_id_drift_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    block.header.batch_kind == BATCH_KIND_SHIELDED
        && (archived_wan_devnet2_private_primary_execution_allowed(
            genesis,
            block.header.height,
            &block.header.batch_id,
            false,
        ) || archived_wan_devnet2_private_primary_execution_allowed(
            genesis,
            block.header.height,
            &block.header.batch_id,
            true,
        ))
}

pub(super) fn archived_wan_devnet_legacy_nav_profile_id_schema_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    is_historical_wan_devnet(genesis)
        && block.header.height <= WAN_DEVNET_LEGACY_NAV_PROFILE_ID_SCHEMA_MAX_HEIGHT
}

pub(super) fn archived_wan_devnet_legacy_strict_domain_validation_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    is_historical_wan_devnet(genesis)
        && block.header.height == WAN_DEVNET_LEGACY_STRICT_DOMAIN_VALIDATION_HEIGHT
}

pub(super) fn archived_wan_devnet_legacy_cash_omitted_sp1_nav_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    transaction: &SignedAssetTransaction,
) -> bool {
    is_historical_wan_devnet(genesis)
        && block.header.height <= WAN_DEVNET_LEGACY_CASH_OMITTED_SP1_NAV_MAX_HEIGHT
        && matches!(
            &transaction.unsigned.operation,
            AssetTransactionOperation::NavReserveSubmit(operation)
                if !operation.sp1_public_values.is_empty()
        )
}

pub(super) fn archived_wan_devnet_legacy_domainless_withdrawal_packet_emit_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
    transaction: &SignedAssetTransaction,
) -> bool {
    is_historical_wan_devnet(genesis)
        && matches!(
            &transaction.unsigned.operation,
            AssetTransactionOperation::VaultBridgeBurnToRedeem(_)
        )
        && WAN_DEVNET_LEGACY_DOMAINLESS_WITHDRAWAL_BATCHES
            .iter()
            .any(|(height, batch_id)| {
                block.header.height == *height && block.header.batch_id == *batch_id
            })
}

pub(super) fn legacy_nav_profile_id_without_empty_sp1_fields(
    operation: &NavProfileRegisterOperation,
) -> String {
    let mut preimage = format!(
        "verifier_kind={}\nsource_class={}\nmax_snapshot_age_blocks={}\nchallenge_window_blocks={}\nmax_epoch_gap_blocks={}\nsettle_deadline_blocks={}\nmin_challenge_bond={}\nmin_attestations={}\ntolerance_bp={}\nvaluation_policy_hash={}\n",
        operation.verifier_kind,
        operation.effective_source_class(),
        operation.max_snapshot_age_blocks,
        operation.challenge_window_blocks,
        operation.max_epoch_gap_blocks,
        operation.settle_deadline_blocks,
        operation.min_challenge_bond,
        operation.min_attestations,
        operation.tolerance_bp,
        operation.valuation_policy_hash,
    );
    if !operation.sp1_program_vkey.is_empty() {
        preimage.push_str(&format!(
            "sp1_program_vkey={}\n",
            operation.sp1_program_vkey
        ));
    }
    if !operation.sp1_proof_encoding.is_empty() {
        preimage.push_str(&format!(
            "sp1_proof_encoding={}\n",
            operation.sp1_proof_encoding
        ));
    }
    if operation.max_proof_bytes != 0 {
        preimage.push_str(&format!("max_proof_bytes={}\n", operation.max_proof_bytes));
    }
    if operation.max_public_values_bytes != 0 {
        preimage.push_str(&format!(
            "max_public_values_bytes={}\n",
            operation.max_public_values_bytes
        ));
    }

    let mut hasher = sha3::Sha3_384::new();
    hasher.update(NAV_PROFILE_ID_DOMAIN.as_bytes());
    hasher.update([0u8]);
    hasher.update(preimage.as_bytes());
    bytes_to_hex(&hasher.finalize())
}

pub(super) fn legacy_nav_profile_register_signing_byte_candidates(
    transaction: &SignedAssetTransaction,
) -> Vec<Vec<u8>> {
    let AssetTransactionOperation::NavProfileRegister(operation) = &transaction.unsigned.operation
    else {
        return Vec::new();
    };
    // The archived signing schemas predate the reserve-proof ABI bindings.
    // Never let an operation carrying successor-profile semantics fall back to
    // bytes that omit those semantics, even on a legacy replay domain.
    if operation.verifier_kind == postfiat_types::NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1
        || !operation.public_values_schema.is_empty()
        || !operation.source_manifest_hash.is_empty()
        || !operation.valuation_unit_id.is_empty()
        || operation.max_observation_span_blocks != 0
        || operation.allow_controlled_sources
    {
        return Vec::new();
    }
    let has_sp1_fields = !operation.sp1_program_vkey.is_empty()
        || !operation.sp1_proof_encoding.is_empty()
        || operation.max_proof_bytes != 0
        || operation.max_public_values_bytes != 0;
    if !has_sp1_fields {
        return vec![legacy_nav_profile_register_signing_bytes(
            transaction,
            true,
            false,
            false,
        )];
    }

    vec![
        legacy_nav_profile_register_signing_bytes(transaction, false, false, false),
        legacy_nav_profile_register_signing_bytes(transaction, true, false, false),
        legacy_nav_profile_register_signing_bytes(transaction, false, true, true),
        legacy_nav_profile_register_signing_bytes(transaction, true, true, true),
    ]
}

pub(super) fn legacy_nav_profile_register_signing_bytes(
    transaction: &SignedAssetTransaction,
    include_operation_tag: bool,
    include_sp1_fields: bool,
    include_zero_sp1_limits: bool,
) -> Vec<u8> {
    let AssetTransactionOperation::NavProfileRegister(operation) = &transaction.unsigned.operation
    else {
        return Vec::new();
    };
    let mut bytes = legacy_asset_transaction_unsigned_prefix(&transaction.unsigned);
    if include_operation_tag {
        bytes.extend_from_slice(
            format!(
                "operation={}\n",
                transaction.unsigned.operation.transaction_kind()
            )
            .as_bytes(),
        );
    }
    bytes.extend_from_slice(
        format!(
            "registrant={}\nverifier_kind={}\nsource_class={}\nmax_snapshot_age_blocks={}\nchallenge_window_blocks={}\nmax_epoch_gap_blocks={}\nsettle_deadline_blocks={}\nmin_challenge_bond={}\nmin_attestations={}\ntolerance_bp={}\nvaluation_policy_hash={}\n",
            operation.registrant,
            operation.verifier_kind,
            operation.source_class,
            operation.max_snapshot_age_blocks,
            operation.challenge_window_blocks,
            operation.max_epoch_gap_blocks,
            operation.settle_deadline_blocks,
            operation.min_challenge_bond,
            operation.min_attestations,
            operation.tolerance_bp,
            operation.valuation_policy_hash,
        )
        .as_bytes(),
    );
    if include_sp1_fields {
        if !operation.sp1_program_vkey.is_empty() {
            bytes.extend_from_slice(
                format!("sp1_program_vkey={}\n", operation.sp1_program_vkey).as_bytes(),
            );
        }
        if !operation.sp1_proof_encoding.is_empty() {
            bytes.extend_from_slice(
                format!("sp1_proof_encoding={}\n", operation.sp1_proof_encoding).as_bytes(),
            );
        }
        if include_zero_sp1_limits || operation.max_proof_bytes != 0 {
            bytes.extend_from_slice(
                format!("max_proof_bytes={}\n", operation.max_proof_bytes).as_bytes(),
            );
        }
        if include_zero_sp1_limits || operation.max_public_values_bytes != 0 {
            bytes.extend_from_slice(
                format!(
                    "max_public_values_bytes={}\n",
                    operation.max_public_values_bytes
                )
                .as_bytes(),
            );
        }
    }
    bytes
}

pub(super) fn legacy_nav_reserve_submit_signing_bytes_without_sp1_evidence_fields(
    transaction: &SignedAssetTransaction,
) -> Option<Vec<u8>> {
    let AssetTransactionOperation::NavReserveSubmit(operation) = &transaction.unsigned.operation
    else {
        return None;
    };
    if !operation.sp1_proof_bytes.is_empty() || !operation.sp1_public_values.is_empty() {
        return None;
    }
    let unsigned = &transaction.unsigned;
    let mut bytes = legacy_asset_transaction_unsigned_prefix(unsigned);
    bytes.extend_from_slice(
        format!(
            "operation={}\nissuer={}\nsubmitter={}\nasset_id={}\nepoch={}\nnav_per_unit={}\ncirculating_supply={}\nverified_net_assets={}\nproof_profile={}\nsource_root={}\nattestor_root={}\nreserve_packet_hash={}\nreserve_accounts={}\n",
            transaction.unsigned.operation.transaction_kind(),
            operation.issuer,
            operation.submitter,
            operation.asset_id,
            operation.epoch,
            operation.nav_per_unit,
            operation.circulating_supply,
            operation.verified_net_assets,
            operation.proof_profile,
            operation.source_root,
            operation.attestor_root,
            operation.reserve_packet_hash,
            operation.reserve_accounts.join(","),
        )
        .as_bytes(),
    );
    Some(bytes)
}

pub(super) fn legacy_asset_transaction_unsigned_prefix(
    unsigned: &UnsignedAssetTransaction,
) -> Vec<u8> {
    format!(
        "postfiat.asset_transaction.v1\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nsource={}\nfee={}\nsequence={}\n",
        unsigned.chain_id,
        unsigned.genesis_hash,
        unsigned.protocol_version,
        unsigned.address_namespace,
        unsigned.transaction_kind,
        unsigned.signature_algorithm_id,
        unsigned.source,
        unsigned.fee,
        unsigned.sequence,
    )
    .into_bytes()
}

pub(super) fn verified_legacy_wan_asset_transaction_signing_bytes(
    transaction: &SignedAssetTransaction,
) -> Option<Vec<u8>> {
    let public_key = hex_to_bytes(&transaction.public_key_hex).ok()?;
    let signature = hex_to_bytes(&transaction.signature_hex).ok()?;
    let mut candidates = legacy_nav_profile_register_signing_byte_candidates(transaction);
    if let Some(reserve_submit) =
        legacy_nav_reserve_submit_signing_bytes_without_sp1_evidence_fields(transaction)
    {
        candidates.push(reserve_submit);
    }
    candidates
        .into_iter()
        .find(|signing_bytes| ml_dsa_65_verify(&public_key, signing_bytes, &signature))
}

pub(super) fn replay_legacy_wan_devnet_nav_profile_ids(
    genesis: &Genesis,
    block: &BlockRecord,
    ledger: &mut LedgerState,
    batch: &TransactionBatch,
) -> io::Result<()> {
    if !archived_wan_devnet_legacy_nav_profile_id_schema_allowed(genesis, block) {
        return Ok(());
    }
    for transaction in &batch.asset_transactions {
        let AssetTransactionOperation::NavProfileRegister(operation) =
            &transaction.unsigned.operation
        else {
            continue;
        };
        if !operation.sp1_program_vkey.is_empty()
            || !operation.sp1_proof_encoding.is_empty()
            || operation.max_proof_bytes != 0
            || operation.max_public_values_bytes != 0
        {
            continue;
        }
        let current_profile_id = nav_proof_profile_id(
            &operation.verifier_kind,
            operation.effective_source_class(),
            operation.max_snapshot_age_blocks,
            operation.challenge_window_blocks,
            operation.max_epoch_gap_blocks,
            operation.settle_deadline_blocks,
            operation.min_challenge_bond,
            operation.min_attestations,
            operation.tolerance_bp,
            &operation.valuation_policy_hash,
            &operation.sp1_program_vkey,
            &operation.sp1_proof_encoding,
            operation.max_proof_bytes,
            operation.max_public_values_bytes,
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let legacy_profile_id = legacy_nav_profile_id_without_empty_sp1_fields(operation);
        if legacy_profile_id == current_profile_id {
            continue;
        }
        if ledger.nav_proof_profile(&legacy_profile_id).is_some() {
            continue;
        }
        let Some(profile) = ledger
            .nav_proof_profiles
            .iter_mut()
            .find(|profile| profile.profile_id == current_profile_id)
        else {
            let present_profile_ids = ledger
                .nav_proof_profiles
                .iter()
                .map(|profile| profile.profile_id.as_str())
                .collect::<Vec<_>>();
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} legacy WAN profile replay could not find current profile id {current_profile_id}; present profile ids: {:?}",
                    block.header.height
                    , present_profile_ids
                ),
            ));
        };
        profile.profile_id = legacy_profile_id;
    }
    Ok(())
}

pub(super) fn parse_archived_payload<T: DeserializeOwned>(
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
) -> io::Result<T> {
    serde_json::from_str(&archive_entry.payload_json).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} archived {} payload parse failed: {error}",
                block.header.height, block.header.batch_kind
            ),
        )
    })
}

// These finalized WAN devnet batches predate the witness field. Recompute
// the entire chain-bound batch ID (including the approvals and certificates)
// before retaining their historical rules. No height-only or live exception.
// Source: programs/pfusdc-eth-mainnet-ingress/tests/fixtures/block-1209-public-context.json
pub(super) fn archived_pre_witness_cobalt_batch(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
    height: u64,
) -> io::Result<bool> {
    let expected = match height {
        916 => "4125ce0fab49ce01713eb852badc509f79b1b21b1fa12f529522cd97c3604bfdbe68781ed097924414f0bd892af150f9",
        917 => "1a902a19cd214bb44202d691bb804ac2ee6a11230dda7f204508d8b84bede9b72079cd105fcfe0e8fbffe3b5d7c42afb",
        920 => "5d5e20cb3719e168dcd63a4b3912118232b1b430cdd6b20ea8e6525dc2ef7d8e3df53d2a4ae8287f1e1cdb8fc0674d0c",
        921 => "57ad8800e4d644ea699989844ac4e1f987659fd72f70cf2b8b33a3303c7632fd9e55a41bd225304d680237ac630986f4",
        922 => "dfa9952af85750d7e17bc8eea8042190e3527f0f6c69a2a23bb05f24c170efe1778f40e24c1a955ba0e13bdce05c11cb",
        923 => "433aa8232e19c00fe2f456c50bbf2efa9ae4040fd561420e7f6f287495efa3a8cbc15ecb04b33db100bd8bdda89360f0",
        924 => "256323dc6b3feb2ce79f33a1ccf9500643992350dbdaeabc6770d2c1f1858d5655b19a26439603fcab780c928bfc4289",
        _ => return Ok(false),
    };
    if genesis.chain_id != "postfiat-wan-devnet-2"
        || batch.batch_id != expected
        || batch.root_approval.is_some()
        || batch.profile_approval.is_some()
        || crate::cobalt_handoff::governance_batch_action_count(batch) != 1
    {
        return Ok(false);
    }
    consensus_artifacts::governance_action_batch_id_matches_genesis_hash(
        genesis,
        batch,
        &genesis_hash(genesis),
    )
}

pub(super) fn update_governance_for_certificate_replay(
    governance: &mut GovernanceState,
    registry: &ValidatorRegistry,
    genesis: &Genesis,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
) -> io::Result<()> {
    if block.header.batch_kind != "governance" {
        return Ok(());
    }
    let batch: GovernanceActionBatch = parse_archived_payload(block, archive_entry)?;
    let mut decision = None;
    if (crate::cobalt_handoff::requires_cobalt_admission(governance, &batch)
        && !archived_pre_witness_cobalt_batch(genesis, &batch, block.header.height)?)
        || genesis.validator_profile.is_some()
        || batch
            .amendments
            .iter()
            .any(|a| consensus_artifacts::requires_pq_registry(a, governance, block.header.height))
        || postfiat_types::governance_bft_quorum_v1_active(genesis, governance, block.header.height)
        || consensus_artifacts::fastpay_committee_rules_v1_require_signatures(
            governance,
            &batch,
            block.header.height,
        )
    {
        decision = crate::cobalt_authority::verify_at(
            genesis,
            governance,
            registry,
            &batch,
            block.header.height,
            &block.header.parent_hash,
        )?;
    }
    // Without a ledger a committee move is refused here
    // (`external_lane_committee_ledger_unavailable`), so this certificate copy
    // of governance drops a move that the state-replay copy, which executes
    // with the ledger, keeps. That is harmless: this copy only checks the
    // certificates and registry of later blocks, which a lane move does not
    // change, and the state root check reads the state-replay copy.
    let _ = crate::execution_actions::execute_authorized_governance(
        governance,
        None,
        Some(genesis),
        &batch,
        block.header.height,
        true,
        &[],
        None,
        &block.header.parent_hash,
        decision,
    );
    Ok(())
}

/// Whether a recorded update's end state is already present in the replayed
/// registry: its affected validator set reproduces `new_registry_root` and
/// the subject record already matches the update's outcome (rotated,
/// admitted, or reactivated record present; removed or suspended record
/// absent). Reproducing the subset root alone is not enough because a
/// removal's remaining records are unchanged by the removal itself.
fn validator_registry_update_effect_already_reflected(
    registry: &ValidatorRegistry,
    update: &ValidatorRegistryUpdateRecord,
) -> bool {
    let new_validators = validator_registry_update_new_validators(update);
    let root_reflected = validator_registry_root(registry, &new_validators)
        .map(|current_new_root| current_new_root == update.new_registry_root)
        .unwrap_or(false);
    if !root_reflected {
        return false;
    }
    let subject_record = registry
        .validators
        .iter()
        .find(|record| record.node_id == update.subject_node_id);
    match update.operation.as_str() {
        VALIDATOR_REGISTRY_OP_ROTATE_KEY
        | VALIDATOR_REGISTRY_OP_ADMIT
        | VALIDATOR_REGISTRY_OP_REACTIVATE => match (subject_record, update.new_record.as_ref()) {
            (Some(record), Some(new_record)) => {
                new_record.active
                    && record.node_id == new_record.node_id
                    && record.algorithm_id == new_record.algorithm_id
                    && record.public_key_hex == new_record.public_key_hex
            }
            _ => false,
        },
        VALIDATOR_REGISTRY_OP_REMOVE | VALIDATOR_REGISTRY_OP_SUSPEND => subject_record.is_none(),
        _ => false,
    }
}

/// Activate the recorded validator-registry updates that are due strictly
/// before `block_height` on the replay path.
///
/// Recorded history may contain accepted updates that never entered the
/// certified registry lineage: a drill rotation that live activation never
/// applied, or a recorded signed restore of off-chain history. Reapplying
/// such superseded history in isolation either diverges from the recorded
/// certificate roots or fails the previous-root check, which is the
/// fleet-wide block-924 checkpoint-export stop. Two guards keep replay on
/// the certified lineage while every pending update stays fail-closed:
///
/// - an update whose affected validator set already reproduces its
///   `new_registry_root` from the replayed registry is applied history and
///   is skipped without mutation (the recorded-restore case); and
/// - after applying the due run, the block's quorum-signed certificate
///   registry root anchors the lineage: when it matches an earlier state of
///   the run, the trailing updates are superseded history and their effect
///   is rewound while they stay marked as applied (the never-applied
///   drill-rotation case). Certificate vote verification then still
///   fail-closes on the reconstructed registry.
pub(super) fn activate_validator_registry_updates_for_height(
    genesis: &Genesis,
    registry: &mut ValidatorRegistry,
    governance: &mut GovernanceState,
    applied_update_ids: &mut HashSet<String>,
    block: &BlockRecord,
    policy: RegistryReplayPolicy<'_>,
) -> io::Result<()> {
    let block_height = block.header.height;
    let certificate_registry_root = block.header.certificate.registry_root.as_str();
    let pin = policy.pin_at(block_height);
    if let Some(pin) = pin {
        if block.header.block_hash != pin.block_hash
            || certificate_registry_root != pin.signing_registry_root
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {block_height} differs from the independent historical committee pin"
                ),
            ));
        }
    }
    if genesis.validator_profile.is_some() {
        let (members, effective) =
            consensus_artifacts::vote_registry_at(genesis, governance, registry, block_height)?;
        if active_validator_ids(governance)? != members {
            set_active_validator_ids(governance, members)?;
        }
        *registry = effective;
        return Ok(());
    }
    let due_updates = governance
        .validator_registry_updates
        .iter()
        .filter(|update| {
            update.activation_height < block_height
                && !applied_update_ids.contains(&update.update_id)
        })
        .cloned()
        .collect::<Vec<_>>();
    if due_updates.is_empty() {
        if pin.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("block {block_height} historical committee pin has no ordered transition"),
            ));
        }
        return Ok(());
    }
    let mut lineage_states = vec![(registry.clone(), active_validator_ids(governance)?)];
    for update in due_updates {
        let context = format!(
            "block {} replay update `{}`",
            block_height, update.update_id
        );
        let new_validators = if matches!(policy, RegistryReplayPolicy::PinnedOrdered(_)) {
            // The predecessor is the independently derived full committee.
            // A subject-scoped drill or a restore requires a separate trust
            // anchor and cannot authorize a custodian's payment confirmation.
            if pin.is_none()
                && validator_registry_update_previous_validators(&update)
                    != active_validator_ids(governance)?
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{context} predecessor differs from the pinned active committee"),
                ));
            }
            if pin.is_some()
                && validator_registry_update_effect_already_reflected(registry, &update)
            {
                // A recorded restore may already agree with the selected
                // predecessor. Still verify the update in the pinned domain.
                verify_cobalt_validator_registry_update(&cobalt_domain(genesis), &update)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                validator_registry_update_new_validators(&update)
            } else {
                apply_verified_validator_registry_update_to_registry(
                    genesis,
                    registry,
                    &update,
                    block_height,
                    &context,
                )?
            }
        } else if validator_registry_update_effect_already_reflected(registry, &update) {
            validator_registry_update_new_validators(&update)
        } else {
            apply_historical_validator_registry_update_to_registry(
                genesis,
                registry,
                &update,
                block_height,
                &context,
            )?
        };
        if update.operation != VALIDATOR_REGISTRY_OP_ROTATE_KEY {
            set_active_validator_ids(governance, new_validators)?;
        }
        applied_update_ids.insert(update.update_id);
        if policy == RegistryReplayPolicy::Historical || pin.is_some() {
            lineage_states.push((registry.clone(), active_validator_ids(governance)?));
        }
    }
    if let Some(pin) = pin {
        let ordered_root = validator_registry_root(registry, &active_validator_ids(governance)?)?;
        if ordered_root != pin.ordered_registry_root {
            return Err(io::Error::new(io::ErrorKind::InvalidData,
                format!("block {block_height} ordered registry differs from the independent historical committee pin")));
        }
    } else if matches!(policy, RegistryReplayPolicy::PinnedOrdered(_)) {
        // The certificate is checked against the committee that was due. It
        // has no authority to choose a predecessor of that committee.
        return Ok(());
    }
    if certificate_registry_root.is_empty() {
        return Ok(());
    }
    let anchored_state_index = lineage_states.iter().rposition(|(candidate, validators)| {
        validator_registry_root(candidate, validators)
            .map(|candidate_root| candidate_root == certificate_registry_root)
            .unwrap_or(false)
    });
    // Without a matching lineage state the fully applied history stands and
    // certificate verification fails closed against it.
    if pin.is_some() && anchored_state_index.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block {block_height} pinned signing committee is outside the ordered lineage"),
        ));
    }
    if let Some(index) = anchored_state_index {
        let (anchored_registry, anchored_validators) = lineage_states.swap_remove(index);
        *registry = anchored_registry;
        if active_validator_ids(governance)? != anchored_validators {
            set_active_validator_ids(governance, anchored_validators)?;
        }
    }
    Ok(())
}

pub(super) fn backfill_legacy_validator_registry_records(
    registry: &mut ValidatorRegistry,
    live_registry: &ValidatorRegistry,
    validators: &[String],
    context: &str,
) -> io::Result<()> {
    for node_id in validators {
        if registry
            .validators
            .iter()
            .any(|record| record.node_id == *node_id)
        {
            continue;
        }
        let record = validator_registry_record(live_registry, node_id).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{context} missing legacy validator registry key `{node_id}`"),
            )
        })?;
        registry.validators.push(record.clone());
    }
    sort_validator_registry_records(&mut registry.validators);
    validate_validator_registry(registry)
}

/// Length of the leading run of recorded validator-registry updates that are
/// already reflected in the persisted live registry.
///
/// The persisted registry always equals the state produced by the most
/// recently applied update, so the applied history ends at the *last*
/// recorded update whose affected validator set reproduces its
/// `new_registry_root` from the current registry. Earlier updates are
/// accepted history even when a later update to the same validator record
/// has superseded them and their own roots are no longer reproducible.
/// Testing each update in isolation treats such superseded history as due
/// again, reapplies it to a registry that is not its predecessor, and fails
/// the previous-root check, so activation must derive the applied prefix
/// from the latest matching update instead. Updates after the prefix remain
/// subject to the fail-closed previous-root and new-root checks when they
/// are applied.
pub(super) fn applied_validator_registry_update_prefix_len(
    registry: &ValidatorRegistry,
    updates: &[ValidatorRegistryUpdateRecord],
) -> usize {
    let mut applied_prefix_len = 0;
    for (index, update) in updates.iter().enumerate() {
        let new_validators = validator_registry_update_new_validators(update);
        let reflects_registry = validator_registry_root(registry, &new_validators)
            .map(|current_new_root| current_new_root == update.new_registry_root)
            .unwrap_or(false);
        if reflects_registry {
            applied_prefix_len = index + 1;
        }
    }
    applied_prefix_len
}

pub(super) fn live_validator_registry_after_due_updates(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    block_height: u64,
) -> io::Result<Option<ValidatorRegistry>> {
    if genesis.validator_profile.is_some() {
        return Ok(None);
    }
    let registry = read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
    registry_after_due_updates(genesis, governance, block_height, registry)
}

pub(super) fn registry_after_due_updates(
    genesis: &Genesis,
    governance: &GovernanceState,
    block_height: u64,
    mut registry: ValidatorRegistry,
) -> io::Result<Option<ValidatorRegistry>> {
    if genesis.validator_profile.is_some() {
        return Ok(None);
    }
    let applied_prefix_len = applied_validator_registry_update_prefix_len(
        &registry,
        &governance.validator_registry_updates,
    );
    let mut changed = false;
    for update in governance
        .validator_registry_updates
        .iter()
        .skip(applied_prefix_len)
    {
        if update.activation_height > block_height {
            continue;
        }
        if !validator_registry_update_can_live_apply(update, governance)? {
            continue;
        }
        apply_verified_validator_registry_update_to_registry(
            genesis,
            &mut registry,
            update,
            block_height,
            "live validator registry activation",
        )?;
        changed = true;
    }
    Ok(changed.then_some(registry))
}

pub(super) struct DueValidatorRegistryActivations {
    pub(super) registry: Option<ValidatorRegistry>,
    pub(super) governance_changed: bool,
}

pub(super) fn governance_with_due_validator_registry_activations(
    store: &NodeStore,
    genesis: &Genesis,
    block_height: u64,
) -> io::Result<GovernanceState> {
    if genesis.compact_votes_at(block_height) {
        return validator_set_state_for_block(store, genesis, block_height)
            .map(|(governance, _)| governance);
    }
    let mut governance = store.read_governance()?;
    let _ = activate_due_validator_registry_updates_for_commit(
        store,
        genesis,
        &mut governance,
        block_height,
    )?;
    Ok(governance)
}

/// Governance and validator registry of the committee that certifies the
/// block at `block_height`: the committed state with every registry update
/// due at that height applied. This is the set block replay checks the
/// certificate against (`activate_validator_registry_updates_for_height`), so
/// a proposer, a voter and the consensus v2 domain all agree on it at a
/// membership or key boundary.
pub(super) fn validator_set_state_for_block(
    store: &NodeStore,
    genesis: &Genesis,
    block_height: u64,
) -> io::Result<(GovernanceState, ValidatorRegistry)> {
    validator_set_state_for_block_from(store, genesis, block_height, None)
}

/// [`validator_set_state_for_block`] starting from `committed_registry`
/// instead of `validator_registry.json` when given: the registry a commit
/// is writing, before the file mirrors it.
pub(super) fn validator_set_state_for_block_from(
    store: &NodeStore,
    genesis: &Genesis,
    block_height: u64,
    committed_registry: Option<&ValidatorRegistry>,
) -> io::Result<(GovernanceState, ValidatorRegistry)> {
    validator_set_with_ledger(store, genesis, block_height, committed_registry, None)
}

pub(super) fn validator_set_with_ledger(
    store: &NodeStore,
    genesis: &Genesis,
    block_height: u64,
    committed_registry: Option<&ValidatorRegistry>,
    ledger: Option<&mut LedgerState>,
) -> io::Result<(GovernanceState, ValidatorRegistry)> {
    let mut governance = store.read_governance()?;
    if crate::cobalt_authority::release_height(genesis) == Some(block_height) {
        let mut loaded;
        let state = match ledger {
            Some(l) => l,
            None => {
                loaded = store.read_ledger()?;
                &mut loaded
            }
        };
        crate::policy_cutover::project(
            genesis,
            &mut governance,
            state,
            block_height,
            &store.read_chain_tip()?.block_hash,
        );
    }
    if genesis.compact_votes_at(block_height) {
        crate::solana_exit_governance::verify_checker_activation(
            genesis,
            &governance,
            || store.read_ledger(),
            block_height,
        )?;
        let persisted;
        let registry = match committed_registry {
            Some(registry) => registry,
            None => {
                persisted =
                    read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
                &persisted
            }
        };
        let (members, registry) =
            consensus_artifacts::vote_registry_at(genesis, &governance, registry, block_height)?;
        set_active_validator_ids(&mut governance, members)?;
        return Ok((governance, registry));
    }
    let due = activate_due_validator_registry_updates_from(
        store,
        genesis,
        &mut governance,
        block_height,
        committed_registry.cloned(),
    )?;
    let registry = match due.registry {
        Some(registry) => registry,
        None => match committed_registry {
            Some(registry) => registry.clone(),
            None => read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?,
        },
    };
    Ok((governance, registry))
}

/// Reconstructs the validator registry that certified `block_height` from the
/// persisted live registry and `governance`.
///
/// On the block where a validator registry update activates
/// (`update.activation_height == block_height`), `live_validator_registry_after_due_updates`
/// applies the update to `validator_registry.json` during commit while
/// `governance.active_validators` still records the committee that certified
/// `block_height` (updates take effect in consensus at `block_height + 1`).
/// Reversing any already-applied updates with `activation_height >= block_height`
/// yields the exact certifying registry of `block_height`.
pub(super) fn validator_registry_for_committed_block(
    live_registry: &ValidatorRegistry,
    governance: &GovernanceState,
    block_height: u64,
) -> io::Result<ValidatorRegistry> {
    let applied_prefix_len = applied_validator_registry_update_prefix_len(
        live_registry,
        &governance.validator_registry_updates,
    );
    let mut registry = live_registry.clone();
    for update in governance.validator_registry_updates[..applied_prefix_len]
        .iter()
        .rev()
    {
        if update.activation_height < block_height
            || !validator_registry_update_effect_already_reflected(&registry, update)
        {
            continue;
        }
        match update.operation.as_str() {
            VALIDATOR_REGISTRY_OP_ADMIT | VALIDATOR_REGISTRY_OP_REACTIVATE => {
                registry
                    .validators
                    .retain(|record| record.node_id != update.subject_node_id);
            }
            VALIDATOR_REGISTRY_OP_REMOVE | VALIDATOR_REGISTRY_OP_SUSPEND => {
                let previous_record = update.previous_record.as_ref().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "validator registry update missing previous record",
                    )
                })?;
                if !registry
                    .validators
                    .iter()
                    .any(|record| record.node_id == update.subject_node_id)
                {
                    registry
                        .validators
                        .push(validator_registry_record_from_entry(previous_record));
                }
            }
            VALIDATOR_REGISTRY_OP_ROTATE_KEY => {
                let previous_record = update.previous_record.as_ref().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "validator registry update missing previous record",
                    )
                })?;
                if let Some(record) = registry
                    .validators
                    .iter_mut()
                    .find(|record| record.node_id == update.subject_node_id)
                {
                    *record = validator_registry_record_from_entry(previous_record);
                }
            }
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unsupported validator registry update operation `{other}`"),
                ));
            }
        }
        sort_validator_registry_records(&mut registry.validators);
        let previous_validators = validator_registry_update_previous_validators(update);
        let previous_root = validator_registry_root(&registry, &previous_validators)?;
        if previous_root != update.previous_registry_root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "validator registry rollback at block {block_height} does not match previous_registry_root"
                ),
            ));
        }
    }
    Ok(registry)
}

pub(super) fn activate_due_validator_registry_updates_for_commit(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &mut GovernanceState,
    block_height: u64,
) -> io::Result<DueValidatorRegistryActivations> {
    activate_due_validator_registry_updates_from(store, genesis, governance, block_height, None)
}

fn activate_due_validator_registry_updates_from(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &mut GovernanceState,
    block_height: u64,
    registry: Option<ValidatorRegistry>,
) -> io::Result<DueValidatorRegistryActivations> {
    crate::solana_exit_governance::verify_checker_activation(
        genesis,
        governance,
        || store.read_block_ledger(),
        block_height,
    )?;
    let registry = match registry {
        Some(registry) => registry,
        None => read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?,
    };
    activate_committed_registry(genesis, governance, block_height, registry)
}

pub(super) fn activate_committed_registry(
    genesis: &Genesis,
    governance: &mut GovernanceState,
    block_height: u64,
    mut registry: ValidatorRegistry,
) -> io::Result<DueValidatorRegistryActivations> {
    let projected = governance
        .policy_cutover
        .as_ref()
        .is_some_and(|c| c.height == block_height);
    if genesis.validator_profile.is_some() {
        let (names, next) =
            consensus_artifacts::vote_registry_at(genesis, governance, &registry, block_height)?;
        // Preserve the exact parent encoding when only the cutover marker changes.
        let changed = active_validator_ids(governance)? != names;
        let persist = changed || projected;
        if changed {
            set_active_validator_ids(governance, names)?;
        }
        return Ok(DueValidatorRegistryActivations {
            registry: (next != registry).then_some(next),
            governance_changed: persist,
        });
    }
    let applied_prefix_len = applied_validator_registry_update_prefix_len(
        &registry,
        &governance.validator_registry_updates,
    );
    let mut registry_changed = false;
    let mut governance_changed = projected;
    for (index, update) in governance
        .validator_registry_updates
        .clone()
        .iter()
        .enumerate()
    {
        if update.activation_height >= block_height
            || update.operation == VALIDATOR_REGISTRY_OP_ROTATE_KEY
        {
            continue;
        }
        let new_validators = validator_registry_update_new_validators(update);
        if index >= applied_prefix_len {
            apply_verified_validator_registry_update_to_registry(
                genesis,
                &mut registry,
                update,
                block_height,
                "ordered validator registry activation",
            )?;
            registry_changed = true;
        }
        let previous = active_validator_ids(governance)?;
        set_active_validator_ids(governance, new_validators)?;
        if active_validator_ids(governance)? != previous {
            governance_changed = true;
        }
    }
    Ok(DueValidatorRegistryActivations {
        registry: registry_changed.then_some(registry),
        governance_changed,
    })
}

pub(super) fn validator_registry_update_can_live_apply(
    update: &ValidatorRegistryUpdateRecord,
    governance: &GovernanceState,
) -> io::Result<bool> {
    let previous_validators = validator_registry_update_previous_validators(update);
    let new_validators = validator_registry_update_new_validators(update);
    let active_validators = active_validator_ids(governance)?;
    match update.operation.as_str() {
        VALIDATOR_REGISTRY_OP_ROTATE_KEY => {
            let rotated_count = u32::try_from(new_validators.len()).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "validator registry rotation validator count exceeds u32",
                )
            })?;
            Ok(previous_validators == new_validators
                && (new_validators == active_validators
                    || (new_validators == local_validator_ids(rotated_count)?
                        && new_validators.len() <= active_validators.len())))
        }
        VALIDATOR_REGISTRY_OP_ADMIT => Ok(new_validators.len() == previous_validators.len() + 1),
        VALIDATOR_REGISTRY_OP_REMOVE
        | VALIDATOR_REGISTRY_OP_SUSPEND
        | VALIDATOR_REGISTRY_OP_REACTIVATE => Ok(!new_validators.is_empty()),
        _ => Ok(false),
    }
}

pub(super) fn verify_archived_payload_id(block: &BlockRecord, batch_id: &str) -> io::Result<()> {
    if batch_id != block.header.batch_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} archived payload batch id mismatch",
                block.header.height
            ),
        ));
    }
    Ok(())
}

pub(super) fn verify_archived_payload_receipt_count(
    block: &BlockRecord,
    action_count: u64,
) -> io::Result<()> {
    if action_count != block.header.receipt_count {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} archived payload action count {} does not match receipt count {}",
                block.header.height, action_count, block.header.receipt_count
            ),
        ));
    }
    Ok(())
}

fn archived_replay_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
    block: Option<&BlockRecord>,
) -> io::Result<String> {
    match replicated_state_root(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
    ) {
        Ok(root) => Ok(root),
        Err(_strict_error)
            if block.is_some_and(|candidate| {
                archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(genesis, candidate)
            }) =>
        {
            match legacy_non_nav_spread_supply_omitted_replicated_state_root(
                genesis,
                governance,
                ledger,
                ordered_batches,
                shielded,
                bridge,
            ) {
                Ok(root) => Ok(root),
                Err(_legacy_spread_error)
                    if block.is_some_and(|candidate| {
                        archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(
                            genesis, candidate,
                        )
                    }) =>
                {
                    legacy_pre_orchard_supply_cap_enforcement_replicated_state_root(
                        genesis,
                        governance,
                        ledger,
                        ordered_batches,
                        shielded,
                        bridge,
                    )
                    .map_err(|legacy_cap_error| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "block {} legacy pre-Orchard-cap replay failed: {legacy_cap_error}",
                                block.expect("allowlisted replay block").header.height
                            ),
                        )
                    })
                }
                Err(legacy_error) => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "block {} legacy non-NAV-spread supply replay failed: {legacy_error}",
                        block.expect("allowlisted replay block").header.height
                    ),
                )),
            }
        }
        Err(error) => Err(error),
    }
}

fn archived_legacy_nav_incomplete_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
    block: &BlockRecord,
) -> io::Result<String> {
    match legacy_nav_incomplete_replicated_state_root(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
    ) {
        Ok(root) => Ok(root),
        Err(_strict_error)
            if archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(genesis, block) =>
        {
            legacy_nav_incomplete_pre_orchard_supply_cap_replicated_state_root(
                genesis,
                governance,
                ledger,
                ordered_batches,
                shielded,
                bridge,
            )
            .map_err(|legacy_error| {
                io::Error::new(
                    legacy_error.kind(),
                    format!(
                        "block {} legacy NAV-incomplete pre-Orchard-cap replay failed: {legacy_error}",
                        block.header.height
                    ),
                )
            })
        }
        Err(error) => Err(error),
    }
}

fn archived_legacy_vault_bridge_deposit_attestation_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
    block: &BlockRecord,
) -> io::Result<String> {
    match legacy_vault_bridge_deposit_attestation_replicated_state_root(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
    ) {
        Ok(root) => Ok(root),
        Err(_strict_error)
            if archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(genesis, block) =>
        {
            legacy_vault_bridge_deposit_attestation_pre_orchard_supply_cap_replicated_state_root(
                genesis,
                governance,
                ledger,
                ordered_batches,
                shielded,
                bridge,
            )
            .map_err(|legacy_error| {
                io::Error::new(
                    legacy_error.kind(),
                    format!(
                        "block {} legacy vault-deposit-attestation pre-Orchard-cap replay failed: {legacy_error}",
                        block.header.height
                    ),
                )
            })
        }
        Err(error) => Err(error),
    }
}

pub(super) fn verify_replayed_blocks(
    store: &NodeStore,
    genesis: &Genesis,
    blocks: &BlockLog,
    archive: &BatchArchive,
    persisted_receipts: &[Receipt],
    policy: RegistryReplayPolicy<'_>,
) -> io::Result<String> {
    verify_replayed_blocks_with_exports(
        store,
        genesis,
        blocks,
        archive,
        persisted_receipts,
        policy,
        &mut |_, _| {},
    )
}

/// `verify_replayed_blocks`, handing each replayed block's lane export packets,
/// in receipt order, to `on_exports` once the block's export root matched.
pub(super) fn verify_replayed_blocks_with_exports(
    store: &NodeStore,
    genesis: &Genesis,
    blocks: &BlockLog,
    archive: &BatchArchive,
    persisted_receipts: &[Receipt],
    policy: RegistryReplayPolicy<'_>,
    on_exports: &mut dyn FnMut(u64, Vec<postfiat_types::ExternalLaneExportPacket>),
) -> io::Result<String> {
    verify_replayed_blocks_observing(
        store,
        genesis,
        blocks,
        archive,
        persisted_receipts,
        policy,
        on_exports,
        &mut |_, _, _| Ok(()),
        &mut |_, _, _, _, _| Ok(()),
    )
}

/// A replayed block, its archived batch and the state the batch runs on.
type BeforePayload<'a> = dyn FnMut(
        &BlockRecord,
        &BatchArchiveEntry,
        &GovernanceState,
        &LedgerState,
        &ShieldedState,
    ) -> io::Result<()>
    + 'a;

/// `verify_replayed_blocks`, handing each block to `before_payload` just before
/// its batch is executed.
pub(super) fn verify_replayed_blocks_before_payload(
    store: &NodeStore,
    genesis: &Genesis,
    blocks: &BlockLog,
    archive: &BatchArchive,
    persisted_receipts: &[Receipt],
    policy: RegistryReplayPolicy<'_>,
    before_payload: &mut BeforePayload<'_>,
) -> io::Result<String> {
    verify_replayed_blocks_observing(
        store,
        genesis,
        blocks,
        archive,
        persisted_receipts,
        policy,
        &mut |_, _| {},
        &mut |_, _, _| Ok(()),
        before_payload,
    )
}

#[allow(clippy::too_many_arguments)]
fn verify_replayed_blocks_observing(
    store: &NodeStore,
    genesis: &Genesis,
    blocks: &BlockLog,
    archive: &BatchArchive,
    persisted_receipts: &[Receipt],
    policy: RegistryReplayPolicy<'_>,
    on_exports: &mut dyn FnMut(u64, Vec<postfiat_types::ExternalLaneExportPacket>),
    before_block: &mut dyn FnMut(usize, &BlockRecord, &GovernanceState) -> io::Result<()>,
    before_payload: &mut BeforePayload<'_>,
) -> io::Result<String> {
    let mut persisted_receipts_by_id = BTreeMap::<&str, Vec<&Receipt>>::new();
    for receipt in persisted_receipts {
        persisted_receipts_by_id
            .entry(receipt.tx_id.as_str())
            .or_default()
            .push(receipt);
    }
    let mut consumed_persisted_receipts = HashMap::<&str, usize>::new();
    let live_validator_registry = if policy == RegistryReplayPolicy::Historical {
        Some(read_validator_registry_file(
            &store.data_dir().join(VALIDATOR_REGISTRY_FILE),
        )?)
    } else {
        None
    };
    let checkpoint = read_history_checkpoint_state_optional(store)?;
    let has_history_checkpoint = checkpoint.is_some();
    let mut validator_registry;
    let mut governance;
    let mut registry_update_ids;
    let mut ledger;
    let mut ordered_batches;
    let mut shielded;
    let mut bridge;
    let live_ledger = store.read_ledger()?;
    let tip_fastpay_effects = fastpay_pre_state_effects_for_next_block(store, &live_ledger)?;
    let mut replayed_fastpay_locks = BTreeSet::new();
    let mut nav_parent_root = checkpoint
        .as_ref()
        .map(|c| c.checkpoint_state_root.clone())
        .unwrap_or_default();
    if let Some(checkpoint) = checkpoint {
        validator_registry = checkpoint.validator_registry;
        governance = checkpoint.governance;
        registry_update_ids = governance
            .validator_registry_updates
            .iter()
            .filter(|update| update.activation_height <= checkpoint.pruned_up_to_height)
            .map(|update| update.update_id.clone())
            .collect::<HashSet<_>>();
        ledger = checkpoint.ledger;
        ordered_batches = checkpoint.ordered_batches;
        shielded = checkpoint.shielded;
        bridge = checkpoint.bridge;
    } else {
        let faucet_account = read_genesis_faucet_account_file(store.data_dir(), genesis)?;
        validator_registry = read_validator_registry_replay_base(store)?;
        validate_validator_registry_for_count(&validator_registry, genesis.validator_count)?;
        governance = genesis.initial_governance();
        registry_update_ids = HashSet::new();
        ledger = genesis_ledger_state(genesis, faucet_account)?;
        ordered_batches = Vec::<String>::new();
        shielded = pq_payment_fixture::genesis_shielded_state(genesis)?;
        bridge = BridgeState::empty();
    }
    let mut ordered_history =
        if effective_storage_commitment_activation_height(genesis, &governance).is_some() {
            let mut commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
                &genesis.chain_id,
                &genesis_hash(genesis),
                genesis.protocol_version,
            )?;
            for batch_id in &ordered_batches {
                commitment = commitment.append(batch_id)?;
            }
            Some(commitment)
        } else {
            None
        };
    let initial_native_supply = native_pft_live_total(&ledger, &shielded)?;
    if initial_native_supply > u128::from(genesis.expected_native_supply_atoms()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "replay base live native supply {initial_native_supply} exceeds genesis native supply {}",
                genesis.expected_native_supply_atoms()
            ),
        ));
    }
    if !has_history_checkpoint
        && initial_native_supply != u128::from(genesis.expected_native_supply_atoms())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "height-zero live native supply {initial_native_supply} does not equal genesis native supply {}",
                genesis.expected_native_supply_atoms()
            ),
        ));
    }
    #[cfg(all(test, feature = "keyed-ledger"))]
    let mut keyed_probe = crate::keyed_ledger_replay::Probe::start(genesis, &mut ledger)?;
    let mut replay_state_root;

    for (index, block) in blocks.blocks.iter().enumerate() {
        crate::policy_cutover::project(
            genesis,
            &mut governance,
            &mut ledger,
            block.header.height,
            &block.header.parent_hash,
        );
        before_block(index, block, &governance)?;
        // Seal the parent once before cloning any transaction trials, even
        // when a legacy-only prefix has no header field.
        ledger.block_pftl_receipt_root().map_err(invalid_data)?;
        if let Some(gate) =
            postfiat_types::navcoin_overlay_guardrails_v1_activation_height(genesis, &governance)
        {
            let parent_height = block
                .header
                .height
                .checked_sub(1)
                .ok_or_else(|| io::Error::other("invalid block height"))?;
            postfiat_execution::checkpoint_nav_cutoff_with_governance(
                &mut ledger,
                shielded.asset_orchard_balances(),
                parent_height,
                &nav_parent_root,
                gate,
                Some(&governance),
            );
        }
        nav_parent_root.clone_from(&block.header.state_root);
        validate_fastpay_pre_state_effects(&block.fastpay_pre_state_effects)?;
        validate_fastpay_anchor_height(
            &ledger,
            &block.fastpay_pre_state_effects,
            block.header.height,
        )?;
        for effect in &block.fastpay_pre_state_effects {
            if !replayed_fastpay_locks.insert(effect.lock_id.clone()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "FastPay pre-state effect is anchored by more than one block",
                ));
            }
        }
        if genesis.root_account_hash.is_none() {
            #[cfg(all(test, feature = "keyed-ledger"))]
            if let Some(probe) = keyed_probe
                .as_mut()
                .filter(|_| crate::keyed_ledger_replay::reversed())
            {
                ledger = probe.reload_parent()?;
            }
            #[cfg(all(test, feature = "keyed-ledger"))]
            let alternate =
                if let Some(probe) = keyed_probe.as_ref().filter(|_| block.header.height == 254) {
                    let mut reverse = block.fastpay_pre_state_effects.clone();
                    reverse.reverse();
                    Some(probe.restored_effects(
                        &shielded,
                        &reverse,
                        FastPayFenceRules::at(genesis, &governance, block.header.height),
                    )?)
                } else {
                    None
                };
            let effects = &block.fastpay_pre_state_effects;
            #[cfg(all(test, feature = "keyed-ledger"))]
            let reverse;
            #[cfg(all(test, feature = "keyed-ledger"))]
            let effects = if crate::keyed_ledger_replay::reversed() && effects.len() > 1 {
                reverse = effects.iter().rev().cloned().collect::<Vec<_>>();
                &reverse
            } else {
                effects
            };
            #[cfg(all(test, feature = "keyed-ledger"))]
            let mut applications = Vec::new();
            replay_fastpay_effects_observed(
                &mut ledger,
                &shielded,
                effects,
                FastPayFenceRules::at(genesis, &governance, block.header.height),
                |_effect| {
                    #[cfg(all(test, feature = "keyed-ledger"))]
                    if keyed_probe.is_some() {
                        applications.push(_effect.lock_id.clone());
                    }
                },
            )
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "block {} FastPay pre-state replay failed: {error}",
                        block.header.height
                    ),
                )
            })?;
            #[cfg(all(test, feature = "keyed-ledger"))]
            if keyed_probe.is_some() {
                assert_eq!(applications.len(), effects.len());
                if block.header.height == 254 {
                    println!(
                        "LEDGER_EXEC_254 reversed={} supplied={:?} applied={applications:?}",
                        crate::keyed_ledger_replay::reversed(),
                        effects.iter().map(|e| &e.lock_id).collect::<Vec<_>>()
                    );
                }
                crate::keyed_ledger_replay::compare_effect_order(block.header.height, applications);
            }
            #[cfg(all(test, feature = "keyed-ledger"))]
            if let Some(other) = alternate {
                let left = postfiat_types::keyed_ledger::entries(&other)?;
                let right = postfiat_types::keyed_ledger::entries(&ledger)?;
                assert!(
                    left == right,
                    "FastPay arrival-order entries at {}",
                    block.header.height
                );
                assert_eq!(
                    postfiat_state_engine::bare_root(left)?,
                    postfiat_state_engine::bare_root(right)?,
                    "FastPay arrival-order root at {}",
                    block.header.height
                );
                println!(
                    "LEDGER_REORDER {} {}",
                    block.header.height,
                    block.fastpay_pre_state_effects.len()
                );
            }
        }
        let native_supply_before = native_pft_live_total(&ledger, &shielded)?;
        if ordered_batches.contains(&block.header.batch_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} replays duplicate ordered batch `{}`",
                    block.header.height, block.header.batch_id
                ),
            ));
        }
        let Some(archive_entry) = archive.find(&block.header.batch_kind, &block.header.batch_id)
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} batch payload is not archived",
                    block.header.height
                ),
            ));
        };
        let parent_numbered_count =
            crate::solana_exit_governance::numbered_parent_count(&governance);
        activate_validator_registry_updates_for_height(
            genesis,
            &mut validator_registry,
            &mut governance,
            &mut registry_update_ids,
            block,
            policy,
        )?;
        let replay_validators = active_validator_ids(&governance)?;
        if let Some(live_registry) = &live_validator_registry {
            backfill_legacy_validator_registry_records(
                &mut validator_registry,
                live_registry,
                &replay_validators,
                &format!("block {} state replay", block.header.height),
            )?;
        }
        before_payload(block, archive_entry, &governance, &ledger, &shielded)?;
        let receipts = replay_archived_payload(
            genesis,
            block,
            archive_entry,
            policy,
            ArchivedReplayState {
                parent_numbered_count,
                governance: &mut governance,
                ledger: &mut ledger,
                shielded: &mut shielded,
                bridge: &mut bridge,
                validator_registry: &validator_registry,
            },
        )?;
        #[cfg(all(test, feature = "keyed-ledger"))]
        if let Some(probe) = &keyed_probe {
            probe.compare_receipts(block.header.height, &receipts);
        }
        // The export root is recomputed from the replayed exports, so a header
        // whose root, or whose number of exports, disagrees fails here.
        let replayed_export_root = external_lane_export_root_for_block(
            genesis,
            &governance,
            &ledger,
            &receipts,
            block.header.height,
        )?;
        if replayed_export_root != block.header.external_lane_export_root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} external lane export root does not match the replayed exports",
                    block.header.height
                ),
            ));
        }
        if replayed_export_root.is_some() {
            on_exports(
                block.header.height,
                external_lane_export_packets_for_block(&ledger, &receipts, block.header.height)?,
            );
        }
        let native_supply_after = native_pft_live_total(&ledger, &shielded)?;
        verify_native_pft_transition(
            block.header.height,
            native_supply_before,
            native_supply_after,
            &receipts,
        )?;
        let replay_receipt_ids = receipts
            .iter()
            .map(|receipt| receipt.tx_id.clone())
            .collect::<Vec<_>>();
        let legacy_receipt_id_mismatch = replay_receipt_ids != block.receipt_ids
            && (archived_wan_devnet_legacy_nav_profile_id_allowed(genesis, block)
                || archived_wan_devnet2_legacy_receipt_id_drift_allowed(genesis, block));
        if replay_receipt_ids != block.receipt_ids && !legacy_receipt_id_mismatch {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} replay receipt ids mismatch: replayed {:?}; expected {:?}",
                    block.header.height, replay_receipt_ids, block.receipt_ids
                ),
            ));
        }
        if legacy_receipt_id_mismatch && replay_receipt_ids.len() != block.receipt_ids.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} legacy replay receipt id mismatch changed receipt count: replayed {:?}; expected {:?}",
                    block.header.height, replay_receipt_ids, block.receipt_ids
                ),
            ));
        }
        for (receipt_index, replayed_receipt) in receipts.iter().enumerate() {
            let expected_receipt_id = block.receipt_ids.get(receipt_index).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "block {} replay receipt index {receipt_index} has no block receipt id",
                        block.header.height
                    ),
                )
            })?;
            let consumed = consumed_persisted_receipts
                .entry(expected_receipt_id.as_str())
                .or_default();
            let persisted_receipt = persisted_receipts_by_id
                .get(expected_receipt_id.as_str())
                .and_then(|receipts| receipts.get(*consumed))
                .copied()
                .or_else(|| {
                    archived_wan_devnet2_deduplicated_governance_receipt_allowed(
                        genesis,
                        block,
                        expected_receipt_id,
                    )
                    .then(|| {
                        persisted_receipts_by_id
                            .get(expected_receipt_id.as_str())
                            .and_then(|receipts| receipts.first())
                            .copied()
                    })
                    .flatten()
                })
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "block {} replay receipt `{expected_receipt_id}` is missing from persisted receipts",
                            block.header.height
                        ),
                    )
                })?;
            *consumed += 1;
            if !replayed_receipt_matches_persisted(
                genesis,
                block,
                replayed_receipt,
                persisted_receipt,
            ) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "block {} replay receipt `{expected_receipt_id}` differs from persisted receipt: replayed {}; persisted {}",
                        block.header.height,
                        receipt_replay_summary(replayed_receipt),
                        receipt_replay_summary(persisted_receipt)
                    ),
                ));
            }
        }

        ordered_batches.push(block.header.batch_id.clone());
        if ordered_history.is_none()
            && effective_storage_commitment_activation_height(genesis, &governance).is_some()
        {
            let mut commitment = postfiat_storage::OrderedHistoryCommitment::genesis(
                &genesis.chain_id,
                &genesis_hash(genesis),
                genesis.protocol_version,
            )?;
            for batch_id in &ordered_batches {
                commitment = commitment.append(batch_id)?;
            }
            ordered_history = Some(commitment);
        } else if let Some(commitment) = ordered_history.as_mut() {
            *commitment = commitment.append(&block.header.batch_id)?;
        }
        let ordered_history_v2_active =
            effective_storage_commitment_activation_height(genesis, &governance)
                .is_some_and(|activation_height| block.header.height >= activation_height);
        #[cfg(all(test, feature = "keyed-ledger"))]
        let root_started = std::time::Instant::now();
        replay_state_root = if ordered_history_v2_active {
            replicated_state_root_v2(
                genesis,
                &governance,
                &ledger,
                ordered_history.as_ref().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "ordered-history replay commitment is missing after activation",
                    )
                })?,
                &shielded,
                &bridge,
            )
        } else {
            archived_replay_state_root(
                genesis,
                &governance,
                &ledger,
                &ordered_batches,
                &shielded,
                &bridge,
                Some(block),
            )
        }
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} replay state validation failed: {error}",
                    block.header.height
                ),
            )
        })?;
        #[cfg(all(test, feature = "keyed-ledger"))]
        if let Some(probe) = &mut keyed_probe {
            probe.block(block, &mut ledger, root_started.elapsed())?;
        }
        #[cfg(test)]
        if std::env::var_os("POSTFIAT_BLOCK_PROFILE_TRACE").is_some() {
            println!(
                "REPLAY_ROW {} {} {} {}",
                block.header.height,
                block.header.state_root,
                replay_state_root,
                replay_receipt_ids.join(",")
            );
        }
        #[cfg(test)]
        if block.header.height == 2059 && replay_state_root == block.header.state_root {
            if let Some(path) = std::env::var_os("POSTFIAT_BLOCK_PROFILE_PARENT_LEDGER") {
                let file = std::fs::File::create_new(path)?;
                let mut writer = std::io::BufWriter::new(file);
                serde_json::to_writer(&mut writer, &ledger).map_err(invalid_data)?;
                std::io::Write::flush(&mut writer)?;
            }
        }
        if replay_state_root != block.header.state_root {
            if governance.pq_pricing_active_at(
                &genesis.chain_id,
                &genesis_hash(genesis),
                genesis.protocol_version,
                block.header.height,
            ) && block.header.state_root
                == crate::state_commitment::replicated_inner_root(
                    genesis,
                    &governance,
                    &ledger,
                    &ordered_batches,
                    ordered_history
                        .as_ref()
                        .filter(|_| ordered_history_v2_active),
                    &shielded,
                    &bridge,
                )?
            {
                // A header carries only one digest. An unwrapped inner root
                // proves wrapper omission. Other mismatches are ambiguous.
                return Err(invalid_data("pq_pricing_root"));
            }
            if ordered_history_v2_active {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "block {} ordered-history v2 replay state root {} does not match header {}",
                        block.header.height, replay_state_root, block.header.state_root
                    ),
                ));
            }
            let legacy_nav_state_root = archived_legacy_nav_incomplete_state_root(
                genesis,
                &governance,
                &ledger,
                &ordered_batches,
                &shielded,
                &bridge,
                block,
            )
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "block {} legacy NAV-incomplete state validation failed after primary root mismatch: {error}",
                        block.header.height
                    ),
                )
            })?;
            if legacy_nav_state_root == block.header.state_root {
                continue;
            }
            let legacy_nav_profile_sp1_uncommitted_state_root =
                if archived_wan_devnet_legacy_nav_profile_id_allowed(genesis, block) {
                    Some(legacy_nav_profile_sp1_uncommitted_replicated_state_root(
                        genesis,
                        &governance,
                        &ledger,
                        &ordered_batches,
                        &shielded,
                        &bridge,
                    )?)
                } else {
                    None
                };
            if legacy_nav_profile_sp1_uncommitted_state_root.as_deref()
                == Some(block.header.state_root.as_str())
            {
                continue;
            }
            let legacy_nav_asset_uncommitted_state_root =
                if archived_wan_devnet_legacy_nav_asset_commitment_allowed(genesis, block) {
                    Some(legacy_nav_asset_uncommitted_replicated_state_root(
                        genesis,
                        &governance,
                        &ledger,
                        &ordered_batches,
                        &shielded,
                        &bridge,
                    )?)
                } else {
                    None
                };
            if legacy_nav_asset_uncommitted_state_root.as_deref()
                == Some(block.header.state_root.as_str())
            {
                continue;
            }
            let legacy_vault_bridge_domainless_withdrawal_state_root =
                if archived_wan_devnet_legacy_nav_profile_id_allowed(genesis, block) {
                    Some(
                        legacy_vault_bridge_domainless_withdrawal_replicated_state_root(
                            genesis,
                            &governance,
                            &ledger,
                            &ordered_batches,
                            &shielded,
                            &bridge,
                        )?,
                    )
                } else {
                    None
                };
            if legacy_vault_bridge_domainless_withdrawal_state_root.as_deref()
                == Some(block.header.state_root.as_str())
            {
                continue;
            }
            let legacy_vault_bridge_deposit_attestation_state_root =
                if bridge_verification_legacy_replay_allowed(&governance, block.header.height) {
                    Some(archived_legacy_vault_bridge_deposit_attestation_state_root(
                        genesis,
                        &governance,
                        &ledger,
                        &ordered_batches,
                        &shielded,
                        &bridge,
                        block,
                    )?)
                } else {
                    None
                };
            if legacy_vault_bridge_deposit_attestation_state_root.as_deref()
                == Some(block.header.state_root.as_str())
            {
                continue;
            }
            let pre_age_release_root_allowed =
                archived_wan_devnet2_pre_age_release_state_root_allowed(genesis, block);
            let legacy_pre_age_release_state_root = if pre_age_release_root_allowed {
                Some(legacy_pre_age_release_replicated_state_root(
                    genesis,
                    &governance,
                    &ledger,
                    &ordered_batches,
                    &shielded,
                    &bridge,
                )?)
            } else {
                None
            };
            if block.header.height <= 67
                && legacy_pre_age_release_state_root.as_deref()
                    == Some(block.header.state_root.as_str())
            {
                continue;
            }
            if block.header.height == 68 && pre_age_release_root_allowed {
                let finality_only = legacy_pre_age_release_finality_replicated_state_root(
                    genesis,
                    &governance,
                    &ledger,
                    &ordered_batches,
                    &shielded,
                    &bridge,
                )?;
                if finality_only == block.header.state_root {
                    continue;
                }
            }
            let legacy_state_root = legacy_json_replicated_state_root(
                genesis,
                &governance,
                &ledger,
                &ordered_batches,
                &shielded,
                &bridge,
            )?;
            if legacy_state_root == block.header.state_root {
                continue;
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} replay state root {}, legacy NAV-incomplete replay state root {}, legacy NAV-profile-SP1-uncommitted replay state root {}, legacy NAV-asset-uncommitted replay state root {}, legacy vault-bridge-domainless-withdrawal replay state root {}, legacy vault-bridge-deposit-attestation replay state root {}, legacy pre-age-release replay state root {}, and legacy JSON replay state root {} do not match header {}",
                    block.header.height,
                    replay_state_root,
                    legacy_nav_state_root,
                    legacy_nav_profile_sp1_uncommitted_state_root.as_deref().unwrap_or("not applicable"),
                    legacy_nav_asset_uncommitted_state_root.as_deref().unwrap_or("not applicable"),
                    legacy_vault_bridge_domainless_withdrawal_state_root.as_deref().unwrap_or("not applicable"),
                    legacy_vault_bridge_deposit_attestation_state_root.as_deref().unwrap_or("not applicable"),
                    legacy_pre_age_release_state_root.as_deref().unwrap_or("not applicable"),
                    legacy_state_root,
                    block.header.state_root
                ),
            ));
        }
    }

    #[cfg(all(test, feature = "keyed-ledger"))]
    if let Some(probe) = &keyed_probe {
        probe.check_archive_tip(&live_ledger)?;
    }

    if genesis.ledger_engine_activation_height.is_some() && !blocks.blocks.is_empty() {
        // Speculative effects never enter the certified tip.
        return replicated_state_root_v2(
            genesis,
            &governance,
            &ledger,
            ordered_history
                .as_ref()
                .ok_or_else(|| io::Error::other("engine replay missing history"))?,
            &shielded,
            &bridge,
        );
    }
    validate_fastpay_pre_state_effects(&tip_fastpay_effects)?;
    for effect in &tip_fastpay_effects {
        if !replayed_fastpay_locks.insert(effect.lock_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "FastPay tip effect was already anchored by a block",
            ));
        }
    }
    replay_confirmed_fastpay_fences_dependency_ordered(
        &mut ledger,
        &shielded,
        &tip_fastpay_effects,
        FastPayFenceRules::at(
            genesis,
            &governance,
            crate::lifecycle_queries::logical_next_height(store, blocks)?,
        ),
    )?;
    replay_state_root = archived_replay_state_root(
        genesis,
        &governance,
        &ledger,
        &ordered_batches,
        &shielded,
        &bridge,
        blocks.blocks.last(),
    )?;

    Ok(replay_state_root)
}

/// Fee, vote and profile rules for the block first anchoring this fence.
#[derive(Clone, Copy, Debug)]
pub struct FastPayFenceRules {
    pub fee_v1_activation_height: Option<u64>,
    strict_votes_v1_activation_height: Option<u64>,
    pub(crate) fees: postfiat_execution::FastPayFeeSchedule,
    pub(crate) anchor_height: u64,
    pub profile: postfiat_types::FastPayProfileRules,
}

impl FastPayFenceRules {
    pub(crate) fn at(genesis: &Genesis, governance: &GovernanceState, anchor_height: u64) -> Self {
        Self::with_fees(
            genesis,
            governance.fastpay_fee_v1_activation_height(),
            governance.fastpay_strict_votes_v1_activation_height(),
            postfiat_execution::FastPayFeeSchedule::resolve(genesis, governance),
            anchor_height,
        )
    }

    pub(crate) fn with_fees(
        genesis: &Genesis,
        fee_v1_activation_height: Option<u64>,
        strict_votes_v1_activation_height: Option<u64>,
        fees: postfiat_execution::FastPayFeeSchedule,
        anchor_height: u64,
    ) -> Self {
        Self {
            fee_v1_activation_height,
            strict_votes_v1_activation_height,
            fees,
            anchor_height,
            profile: genesis.fastpay_profile_rules_at(anchor_height),
        }
    }

    fn strict_votes_at(&self, height: u64) -> bool {
        self.strict_votes_v1_activation_height
            .is_some_and(|h| h > 0 && height >= h)
    }

    pub(crate) fn strict_votes_for_direct_apply(&self, expires_at_height: u64) -> bool {
        // A certified block can omit a local payment. Carry-over and
        // check_fastpay_direct_window both include the expiry *parent*.
        let last_anchor = expires_at_height.saturating_add(1);
        self.strict_votes_at(self.anchor_height.max(last_anchor))
    }
}

pub(super) fn replay_confirmed_fastpay_fence(
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    expected_fence: &postfiat_types::FastPayVersionFenceV1,
    rules: FastPayFenceRules,
) -> io::Result<()> {
    let fastpay_fee_v1_activation_height = rules.fee_v1_activation_height;
    expected_fence.validate_shape().map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("FastPay confirmed fence is invalid: {error}"),
        )
    })?;
    if let Some(existing) = ledger.fastpay_fence(&expected_fence.lock_id) {
        if existing == expected_fence {
            return Ok(());
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay replay fence conflicts with ordered state",
        ));
    }
    let certificate = expected_fence.certificate.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay confirmed fence omitted its certificate",
        )
    })?;
    rules
        .fees
        .check_certificate(certificate, rules.anchor_height)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("FastPay fee: {e:?}")))?;
    let policy = ledger.fastpay_recovery_policy.clone().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay confirmed fence predates its recovery policy",
        )
    })?;
    let committee = ledger
        .fastpay_recovery_committees
        .iter()
        .find(|committee| {
            committee.committee_epoch == expected_fence.committee_epoch
                && committee.registry_root == expected_fence.registry_root
        })
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "FastPay confirmed fence predates its committee",
            )
        })?;
    committee.validate().map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("FastPay replay committee is invalid: {error}"),
        )
    })?;
    let validator_public_keys = committee.validator_public_keys();
    let domain = committee.certificate_domain();
    let context = postfiat_execution::FastPayRecoveryVerificationContext {
        validator_public_keys: &validator_public_keys,
        expected_domain: &domain,
        committee_epoch: committee.committee_epoch,
        policy: &policy,
        quorum: committee.quorum,
        // The fence's decision reference can predate its first anchoring block.
        strict_votes: rules.strict_votes_at(rules.anchor_height),
        profile_rules: rules.profile,
    };
    let supply_before = native_pft_live_total(ledger, shielded)?;
    let fee_v1_active = fastpay_fee_v1_activation_height
        .is_some_and(|activation| activation > 0 && expected_fence.decided_at_height >= activation);
    let fee = match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(certificate) => {
            postfiat_execution::apply_owned_transfer_certificate_v3_with_fee_v1(
                ledger,
                certificate,
                context,
                expected_fence.decided_at_height,
                fee_v1_active,
            )
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("FastPay transfer replay failed: {error:?}"),
                )
            })?;
            certificate.order.fee
        }
        postfiat_types::FastPayCertificateV1::Unwrap(certificate) => {
            postfiat_execution::apply_owned_unwrap_certificate_v3_with_fee_v1(
                ledger,
                certificate,
                context,
                expected_fence.decided_at_height,
                fee_v1_active,
            )
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("FastPay unwrap replay failed: {error:?}"),
                )
            })?;
            certificate.order.fee
        }
    };
    let supply_after = native_pft_live_total(ledger, shielded)?;
    if supply_after.checked_add(u128::from(fee)) != Some(supply_before)
        || ledger.fastpay_version_fences.last() != Some(expected_fence)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay replay effect does not match its durable fence or fee burn",
        ));
    }
    Ok(())
}

/// Replay a canonically lock-ID-sorted FastPay evidence set in dependency
/// order. The wire order remains canonical and signed, but one effect may
/// consume an object created by another effect in the same block. Applying the
/// wire order directly can therefore reject a valid certified block when the
/// consumer lock ID sorts before the producer lock ID.
///
/// The transition is atomic: no partial replay is published if a dependency is
/// missing, cyclic, or any certificate fails validation.
pub(super) fn replay_confirmed_fastpay_fences_dependency_ordered(
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
    rules: FastPayFenceRules,
) -> io::Result<()> {
    replay_fastpay_effects_observed(ledger, shielded, effects, rules, |_| {})
}

fn replay_fastpay_effects_observed(
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
    rules: FastPayFenceRules,
    mut applied: impl FnMut(&postfiat_types::FastPayVersionFenceV1),
) -> io::Result<()> {
    if effects.is_empty() {
        return Ok(());
    }

    let mut next = ledger.clone();
    let mut pending = effects.iter().collect::<Vec<_>>();

    while !pending.is_empty() {
        let ready = next_replayable_fastpay_effect_index(&next, &pending);
        let Some(ready) = ready else {
            let blocked = pending[0];
            return replay_confirmed_fastpay_fence(&mut next, shielded, blocked, rules).map_err(
                |error| {
                    io::Error::new(
                        error.kind(),
                        format!(
                            "FastPay effect `{}` has no satisfiable input dependency: {error}",
                            blocked.lock_id
                        ),
                    )
                },
            );
        };
        let effect = pending.remove(ready);
        replay_confirmed_fastpay_fence(&mut next, shielded, effect, rules).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("FastPay effect `{}` replay failed: {error}", effect.lock_id),
            )
        })?;
        applied(effect);
    }

    *ledger = next;
    Ok(())
}

pub(super) fn next_replayable_fastpay_effect_index(
    ledger: &LedgerState,
    pending: &[&postfiat_types::FastPayVersionFenceV1],
) -> Option<usize> {
    pending.iter().position(|effect| {
        ledger.fastpay_fence(&effect.lock_id).is_some()
            || effect.inputs.iter().all(|input| {
                ledger
                    .owned_object(&input.id)
                    .is_some_and(|object| object.version == input.version)
            })
    })
}

pub(super) fn fastpay_pre_state_effects_for_next_block(
    store: &NodeStore,
    ledger: &LedgerState,
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    if store.transactional_storage_active()? {
        let transactional = store.transactional_store()?;
        let mut effects = transactional.unanchored_block_fences(&ledger.fastpay_version_fences)?;
        effects.sort_by(|left, right| left.lock_id.cmp(&right.lock_id));
        if effects.len() > postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{} unanchored FastPay effects exceed the per-block limit {}",
                    effects.len(),
                    postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK
                ),
            ));
        }
        return Ok(effects);
    }

    let mut anchored = BTreeMap::<String, postfiat_types::FastPayVersionFenceV1>::new();
    if let Some(checkpoint) = read_history_checkpoint_state_optional(store)? {
        for effect in checkpoint
            .ledger
            .fastpay_version_fences
            .into_iter()
            .filter(|fence| {
                fence.origin == postfiat_types::FastPayFenceOriginV1::Consensusless
                    && matches!(
                        fence.decision,
                        postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }
                    )
            })
        {
            if anchored.insert(effect.lock_id.clone(), effect).is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "FastPay effect is duplicated in the history checkpoint",
                ));
            }
        }
    }
    for block in store.read_blocks()?.blocks {
        validate_fastpay_pre_state_effects(&block.fastpay_pre_state_effects)?;
        for effect in block.fastpay_pre_state_effects {
            if anchored.insert(effect.lock_id.clone(), effect).is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "FastPay effect is anchored more than once across checkpoint and block history",
                ));
            }
        }
    }
    let mut effects = ledger
        .fastpay_version_fences
        .iter()
        .filter(|fence| {
            fence.origin == postfiat_types::FastPayFenceOriginV1::Consensusless
                && matches!(
                    fence.decision,
                    postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }
                )
                && !anchored.contains_key(&fence.lock_id)
        })
        .cloned()
        .collect::<Vec<_>>();
    for (lock_id, effect) in &anchored {
        let matches = match ledger.fastpay_fence(lock_id) {
            Some(live) => live == effect,
            None => ledger.fastpay_mint_version.is_some_and(|floor| {
                effect.inputs.iter().all(|i| {
                    i.version < floor
                        && ledger
                            .owned_object(&i.id)
                            .is_none_or(|o| o.version > i.version)
                })
            }),
        };
        if !matches {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("anchored FastPay effect `{lock_id}` does not match live ledger evidence"),
            ));
        }
    }
    effects.sort_by(|left, right| left.lock_id.cmp(&right.lock_id));
    if effects.len() > postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} unanchored FastPay effects exceed the per-block limit {}",
                effects.len(),
                postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK
            ),
        ));
    }
    Ok(effects)
}

pub(super) fn select_local_fastpay_effects(
    store: &NodeStore,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    let effects = fastpay_block_effects(store, ledger, shielded)?;
    #[cfg(feature = "keyed-ledger")]
    if store
        .read_genesis()?
        .ledger_engine_activation_height
        .is_some()
    {
        return execute_engine_pre_state_effects(store, ledger, shielded, &effects);
    }
    let _ = shielded;
    Ok(effects)
}

#[cfg(feature = "keyed-ledger")]
fn execute_engine_pre_state_effects(
    store: &NodeStore,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    supplied: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    let mut parent = store.read_ledger()?;
    if supplied
        .iter()
        .any(|effect| parent.fastpay_fence(&effect.lock_id).is_some())
    {
        return Err(io::Error::other(
            "block includes an already anchored FastPay effect",
        ));
    }
    replay_confirmed_fastpay_fences_dependency_ordered(
        &mut parent,
        shielded,
        supplied,
        FastPayFenceRules::at(
            &store.read_genesis()?,
            &store.read_governance()?,
            fastpay_recovery_node::fastpay_height(store)?.saturating_add(1),
        ),
    )?;
    *ledger = parent;
    Ok(supplied.to_vec())
}
pub(super) fn validate_fastpay_anchor_height(
    ledger: &LedgerState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
    height: u64,
) -> io::Result<()> {
    if ledger.everyday_key_owners.is_none() {
        return Ok(());
    }
    if effects.len() > 1 {
        let created = crate::account_block_budget::provisional_object_ids(ledger, effects)?;
        if effects
            .iter()
            .flat_map(|effect| &effect.inputs)
            .any(|input| created.contains(&input.id))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "FastPay input must already exist in the certified parent",
            ));
        }
    }
    for fence in effects {
        let certificate = fence.certificate.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "direct effect lacks certificate",
            )
        })?;
        postfiat_execution::check_fastpay_anchor_height(ledger, certificate, height).map_err(
            |e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("ineligible direct FastPay anchor at {height}: {e:?}"),
                )
            },
        )?;
    }
    Ok(())
}

/// Unanchored journals are retained for recovery. Project the eligible effects
/// onto the proposal overlay before comparing local and peer evidence.
pub(super) fn fastpay_block_effects(
    store: &NodeStore,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    let local = fastpay_pre_state_effects_for_next_block(store, ledger)?;
    project_fastpay_block_effects(store, ledger, shielded, local)
}

fn project_fastpay_block_effects(
    store: &NodeStore,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    local: Vec<postfiat_types::FastPayVersionFenceV1>,
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    if ledger.everyday_key_owners.is_none() || local.is_empty() {
        return Ok(local);
    }
    let height = fastpay_recovery_node::fastpay_height(store)?
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "height overflow"))?;
    if validate_fastpay_anchor_height(ledger, &local, height).is_ok() {
        return Ok(local);
    }
    let mut next = ledger.clone();
    let genesis = store.read_genesis()?;
    rollback_unanchored_fastpay_effects_for_certified_block(store, &genesis, &mut next, &local)?;
    let activation = FastPayFenceRules::at(&genesis, &store.read_governance()?, height);
    let local_locks: BTreeSet<_> = local.iter().map(|f| &f.lock_id).collect();
    let mut eligible: Vec<_> = ledger
        .fastpay_version_fences
        .iter()
        .filter(|f| local_locks.contains(&f.lock_id))
        .filter(|f| validate_fastpay_anchor_height(&next, std::slice::from_ref(*f), height).is_ok())
        .collect();
    // A retained journal may include later operations on provisional outputs.
    // Only the original parent's versions can enter this block.
    let parent_versions: BTreeSet<_> = next
        .owned_objects
        .iter()
        .map(|o| (&o.id, o.version))
        .collect();
    eligible.retain(|effect| {
        effect
            .inputs
            .iter()
            .all(|i| parent_versions.contains(&(&i.id, i.version)))
    });
    let mut kept = Vec::new();
    while let Some(index) = next_replayable_fastpay_effect_index(&next, &eligible) {
        let effect = eligible.remove(index);
        replay_confirmed_fastpay_fence(&mut next, shielded, effect, activation)?;
        kept.push(effect.clone());
    }
    kept.sort_by(|a, b| a.lock_id.cmp(&b.lock_id));
    *ledger = next;
    Ok(kept)
}

/// Whether some local effect differs from a supplied one only in vote order.
pub(super) fn fastpay_effects_only_reordered(
    local: &[postfiat_types::FastPayVersionFenceV1],
    supplied: &[postfiat_types::FastPayVersionFenceV1],
) -> bool {
    local.iter().any(|local| {
        supplied
            .iter()
            .any(|effect| effect != local && effect.eq_ignoring_vote_order(local))
    })
}

pub(super) fn reconcile_fastpay_pre_state_effects(
    store: &NodeStore,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    supplied: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    validate_fastpay_pre_state_effects(supplied)?;

    if ledger.everyday_key_owners.is_some() && !supplied.is_empty() {
        let height = fastpay_recovery_node::fastpay_height(store)?
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "height overflow"))?;
        validate_fastpay_anchor_height(ledger, supplied, height)?;
    }
    // A local effect the block carries only in another vote order is undone
    // with the whole local suffix, then the block's copies replay as on a
    // fresh peer. Every other case keeps the projection as before. The parent
    // is kept only when an unanchored effect could be such a reordered copy.
    let unanchored = fastpay_pre_state_effects_for_next_block(store, ledger)?;
    let parent = (ledger.everyday_key_owners.is_some()
        && fastpay_effects_only_reordered(&unanchored, supplied))
    .then(|| ledger.clone());
    let local = project_fastpay_block_effects(store, ledger, shielded, unanchored.clone())?;
    let reordered = fastpay_effects_only_reordered(&local, supplied);
    for expected in &local {
        if !supplied
            .iter()
            .any(|effect| effect.eq_ignoring_vote_order(expected))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                crate::OmittedFastPayEffect,
            ));
        }
    }
    #[cfg(feature = "keyed-ledger")]
    if store
        .read_genesis()?
        .ledger_engine_activation_height
        .is_some()
    {
        return execute_engine_pre_state_effects(store, ledger, shielded, supplied);
    }
    if reordered {
        if let Some(parent) = parent {
            *ledger = parent;
        }
        // A ledger-engine chain returned above: positions here are this
        // process's own.
        rollback_unanchored_fastpay_effects_with_order_rule(store, ledger, &unanchored, false)?;
    }
    let fastpay_fee_v1_activation = FastPayFenceRules::at(
        &store.read_genesis()?,
        &store.read_governance()?,
        fastpay_recovery_node::fastpay_height(store)?.saturating_add(1),
    );
    replay_confirmed_fastpay_fences_dependency_ordered(
        ledger,
        shielded,
        supplied,
        fastpay_fee_v1_activation,
    )?;
    let reconciled = fastpay_pre_state_effects_for_next_block(store, ledger)?;
    if reconciled != supplied {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay pre-state effects do not exactly reconcile local state",
        ));
    }
    Ok(reconciled)
}

pub(super) fn reconcile_certified_fastpay_pre_state_effects(
    store: &NodeStore,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
    supplied: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    validate_fastpay_pre_state_effects(supplied)?;
    if ledger.everyday_key_owners.is_some() && !supplied.is_empty() {
        let height = fastpay_recovery_node::fastpay_height(store)?
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "height overflow"))?;
        validate_fastpay_anchor_height(ledger, supplied, height)?;
    }
    #[cfg(feature = "keyed-ledger")]
    if store
        .read_genesis()?
        .ledger_engine_activation_height
        .is_some()
    {
        return execute_engine_pre_state_effects(store, ledger, shielded, supplied);
    }
    let local = fastpay_pre_state_effects_for_next_block(store, ledger)?;
    if local
        .iter()
        .any(|expected| !supplied.iter().any(|effect| effect == expected))
    {
        // A valid block certificate can omit a direct effect only when fewer
        // than q validators applied it: q durable applies and q block voters
        // intersect in honest validators that reject omission. Such a minority
        // effect was never product-final, so roll back the entire unanchored
        // suffix in reverse order, retain its certificate for recovery, and
        // replay the certificate-bound effects selected by the canonical block.
        // A ledger-engine chain returned above: positions here are this
        // process's own.
        rollback_unanchored_fastpay_effects_with_order_rule(store, ledger, &local, false)?;
    }
    reconcile_fastpay_pre_state_effects(store, ledger, shielded, supplied)
}

pub(super) fn validate_fastpay_pre_state_effects(
    supplied: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<()> {
    if supplied.len() > postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay pre-state effect list exceeds its per-block limit",
        ));
    }
    let mut prior_lock_id: Option<&str> = None;
    for effect in supplied {
        effect.validate_shape().map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("FastPay pre-state effect is invalid: {error}"),
            )
        })?;
        if effect.origin != postfiat_types::FastPayFenceOriginV1::Consensusless
            || !matches!(
                effect.decision,
                postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }
            )
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "block pre-state evidence may contain only confirmed consensusless FastPay effects",
            ));
        }
        let certificate = effect.certificate.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "FastPay pre-state effect omitted its certificate",
            )
        })?;
        if effect.decided_at_height != certificate.recovery().valid_from_height {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensusless FastPay effect used a non-canonical decision reference height",
            ));
        }
        if prior_lock_id.is_some_and(|prior| prior >= effect.lock_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "FastPay pre-state effects are not strictly ordered by lock ID",
            ));
        }
        prior_lock_id = Some(&effect.lock_id);
    }

    Ok(())
}

/// Native PFT supply split into what circulates (native custody plus the
/// Orchard pool) and what genesis external lanes still hold outside
/// circulation. The conservation checks use `live_total_atoms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePftSupplyBreakdown {
    pub circulating_atoms: u128,
    pub external_lane_remainder_atoms: u128,
    pub live_total_atoms: u128,
}

pub fn native_pft_live_total(ledger: &LedgerState, shielded: &ShieldedState) -> io::Result<u128> {
    native_pft_supply_breakdown(ledger, shielded).map(|supply| supply.live_total_atoms)
}

pub fn native_pft_supply_breakdown(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<NativePftSupplyBreakdown> {
    #[cfg(feature = "keyed-ledger")]
    if let Some(supply) = incremental_native_supply(ledger, shielded)? {
        return Ok(supply);
    }
    scan_native_pft_supply(ledger, shielded)
}

#[cfg(feature = "keyed-ledger")]
fn incremental_native_supply(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<Option<NativePftSupplyBreakdown>> {
    let mut circulating =
        scan_native_pft_supply(&LedgerState::empty(), shielded)?.circulating_atoms;
    for lane in [
        ledger.accounts.native_total(),
        ledger.escrows.native_total(),
        ledger.offers.native_total(),
        ledger.nav_attestors.native_total(),
        ledger.nav_reserve_packets.native_total(),
        ledger.vault_bridge_deposits.native_total(),
        ledger.owned_objects.native_total(),
        ledger.fast_lane_reserves.native_total(),
    ] {
        let Some(amount) = lane else {
            return Ok(None);
        };
        circulating = circulating
            .checked_add(amount)
            .ok_or_else(|| io::Error::other("native custody overflow"))?;
    }
    let Some(remainder) = ledger.external_lanes.native_total() else {
        return Ok(None);
    };
    Ok(Some(NativePftSupplyBreakdown {
        circulating_atoms: circulating,
        external_lane_remainder_atoms: remainder,
        live_total_atoms: circulating
            .checked_add(remainder)
            .ok_or_else(|| io::Error::other("native supply overflow"))?,
    }))
}

#[cfg(feature = "keyed-ledger")]
pub fn audit_engine_native_supply(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<NativePftSupplyBreakdown> {
    let scan = scan_native_pft_supply(ledger, shielded)?;
    if incremental_native_supply(ledger, shielded)? != Some(scan) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "engine native supply differs from full audit",
        ));
    }
    Ok(scan)
}

pub(crate) fn scan_native_pft_supply(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<NativePftSupplyBreakdown> {
    fn add(total: &mut u128, amount: u128, lane: &str) -> io::Result<()> {
        *total = total.checked_add(amount).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("native supply overflow while accounting {lane}"),
            )
        })?;
        Ok(())
    }

    // Deliberately exhaustive. A new ledger or shielded-state field fails the
    // build until it is classified as native custody or explicitly non-native.
    let LedgerState {
        scheduled_lane_control: _,
        account_parameters: _,
        everyday_retirement_height: _,
        everyday_key_owners: _,
        accounts,
        asset_definitions: _,
        trustlines: _,
        escrows,
        nfts: _,
        nfts_by_id: _,
        used_nft_serials: _,
        nft_collection_policies: _,
        asset_bridge_holds: _,
        revoked_fast_lane_holder_permits: _,
        offers,
        nav_assets: _,
        nav_cutoff: _,
        nav_flow: _,
        nav_ancestors: _,
        nav_reserve_packets,
        nav_redemptions: _,
        nav_proof_profiles: _,
        yolo_target_registrations: _,
        yolo_target_receipts: _,
        nav_attestors,
        market_ops_policies: _,
        market_ops_envelopes: _,
        fx_fix_states: _,
        fx_fix_reservations: _,
        vault_bridge_receipts: _,
        vault_bridge_bucket_states: _,
        vault_bridge_allocations: _,
        vault_bridge_redemptions: _,
        vault_bridge_deposits,
        collected_private_fees: _,
        pftl_uniswap_source_custody: _, // issued pfUSDC custody, never native PFT
        pftl_uniswap_routes: _,
        pftl_uniswap_receipts: _,
        owned_objects,
        fastpay_recovery_policy: _,
        fastpay_recovery_committees: _,
        fastpay_recovery_reveals: _,
        fastpay_version_fences: _,
        fastpay_mint_version: _,
        fast_lane_reserves,
        fast_lane_deposit_receipts: _,
        redeemed_fast_lane_exit_claims: _,
        fast_lane_asset_rules: _,
        fast_lane_holder_permits: _,
        fastswap_policy_snapshots: _,
        fastswap_committees: _,
        fast_lane_prepare_fences: _,
        fast_lane_checkpoint_anchors: _,
        fastswap_activation_height: _,
        ethereum_arbitrum_finality_states: _,
        fast_ingress_campaigns: _,
        arc_finality_states: _,
        external_lanes, // native PFT held outside circulation, counted below
        beacon_finality_states: _,
        solana_route: _,
        additional_solana_routes: _,
    } = ledger;
    let ShieldedState {
        next_note_position: _,
        notes: _,
        nullifiers: _,
        turnstile_events: _,
        pq_pool_v1,
        pq_fixture: _, // disposable test units, outside native PFT supply
        orchard,
    } = shielded;

    let duplicate = |lane: &str, key: &str| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("duplicate native custody {lane} key `{key}`"),
        )
    };
    let mut total = pq_pool_v1
        .as_ref()
        .and_then(|pool| {
            pool.head
                .assets
                .get(postfiat_types::pq_payment::NATIVE_ASSET_HEX)
        })
        .map_or(0, |asset| u128::from(asset.reserve));
    let mut account_ids = std::collections::BTreeSet::new();
    for account in accounts {
        if !account_ids.insert(account.address.as_str()) {
            return Err(duplicate("account", &account.address));
        }
        add(&mut total, u128::from(account.balance), "account balances")?;
        if let Some(authority) = &account.root_authority {
            add(
                &mut total,
                u128::from(authority.protection_fees),
                "protected fee reserves",
            )?;
        }
    }
    let mut attestor_ids = std::collections::BTreeSet::new();
    for attestor in nav_attestors {
        if !attestor_ids.insert(attestor.address.as_str()) {
            return Err(duplicate("NAV attestor", &attestor.address));
        }
        add(&mut total, u128::from(attestor.bond), "NAV attestor bonds")?;
    }
    let mut packet_ids = std::collections::BTreeSet::new();
    for packet in nav_reserve_packets {
        if !packet_ids.insert(packet.packet_id.as_str()) {
            return Err(duplicate("NAV reserve packet", &packet.packet_id));
        }
        add(
            &mut total,
            u128::from(packet.challenge_bond),
            "NAV challenge bonds",
        )?;
    }
    let mut deposit_ids = std::collections::BTreeSet::new();
    for deposit in vault_bridge_deposits {
        if !deposit_ids.insert((deposit.asset_id.as_str(), deposit.evidence_root.as_str())) {
            return Err(duplicate("vault deposit", &deposit.evidence_root));
        }
        add(
            &mut total,
            u128::from(deposit.challenge_bond),
            "vault deposit challenge bonds",
        )?;
    }
    let mut escrow_ids = std::collections::BTreeSet::new();
    for escrow in escrows {
        if !escrow_ids.insert(escrow.escrow_id.as_str()) {
            return Err(duplicate("escrow", &escrow.escrow_id));
        }
        if escrow.state == ESCROW_STATE_OPEN
            && escrow.asset_id == postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
        {
            add(&mut total, u128::from(escrow.amount), "open escrows")?;
        }
    }
    let mut offer_ids = std::collections::BTreeSet::new();
    for offer in offers {
        if !offer_ids.insert(offer.offer_id.as_str()) {
            return Err(duplicate("offer", &offer.offer_id));
        }
        add(&mut total, u128::from(offer.reserve_paid), "offer reserves")?;
        if offer.state == OFFER_STATE_OPEN
            && offer.taker_gets_asset_id == postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
        {
            add(
                &mut total,
                u128::from(offer.taker_gets_amount_remaining),
                "open offer native sell balances",
            )?;
        }
    }
    let mut object_ids = std::collections::BTreeSet::new();
    for object in owned_objects {
        if !object_ids.insert((object.id.as_str(), object.version)) {
            return Err(duplicate("owned object", &object.id));
        }
        if object.asset == postfiat_execution::OWNED_NATIVE_ASSET {
            add(&mut total, u128::from(object.value), "owned native objects")?;
        }
    }
    let mut reserve_assets = std::collections::BTreeSet::new();
    for reserve in fast_lane_reserves {
        if !reserve_assets.insert(reserve.asset_id.0) {
            return Err(duplicate(
                "FastLane reserve",
                &postfiat_crypto_provider::bytes_to_hex(&reserve.asset_id.0),
            ));
        }
        if reserve.asset_id == postfiat_types::FastAssetIdV1::native_pft() {
            add(&mut total, reserve.amount_atoms, "FastLane native reserves")?;
        }
    }
    if let Some(pool) = orchard.as_ref() {
        let orchard_live = pool
            .turnstile_deposit_total
            .checked_sub(pool.fee_burn_total)
            .and_then(|value| value.checked_sub(pool.withdraw_total))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Orchard native accounting exceeds turnstile deposits",
                )
            })?;
        add(
            &mut total,
            u128::from(orchard_live),
            "Orchard live native value",
        )?;
    }
    let mut external_lane_remainder = 0_u128;
    let mut lane_ids = std::collections::BTreeSet::new();
    for lane in external_lanes {
        if !lane_ids.insert(lane.lane_id.as_str()) {
            return Err(duplicate("external lane", &lane.lane_id));
        }
        lane.validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        add(
            &mut external_lane_remainder,
            u128::from(
                lane.remainder_atoms()
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            ),
            "external lane remainder",
        )?;
    }
    let mut live_total = total;
    add(
        &mut live_total,
        external_lane_remainder,
        "external lane remainder",
    )?;
    Ok(NativePftSupplyBreakdown {
        circulating_atoms: total,
        external_lane_remainder_atoms: external_lane_remainder,
        live_total_atoms: live_total,
    })
}

pub(super) fn verify_native_pft_transition(
    block_height: u64,
    live_before: u128,
    live_after: u128,
    receipts: &[Receipt],
) -> io::Result<()> {
    let fee_burn = native_pft_fee_burn_total(block_height, receipts)?;
    let expected_after = live_before.checked_sub(fee_burn).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {block_height} burns {fee_burn} native atoms from live supply {live_before}"
            ),
        )
    })?;
    if live_after != expected_after {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {block_height} native supply conservation failed: live before {live_before}, receipt fee burn {fee_burn}, expected live after {expected_after}, observed {live_after}"
            ),
        ));
    }
    Ok(())
}

pub(super) fn native_pft_fee_burn_total(
    block_height: u64,
    receipts: &[Receipt],
) -> io::Result<u128> {
    receipts.iter().try_fold(0_u128, |total, receipt| {
        total
            .checked_add(u128::from(receipt.fee_burned))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("block {block_height} native fee burn total overflow"),
                )
            })
    })
}

pub(super) fn receipt_replay_summary(receipt: &Receipt) -> String {
    format!(
        "tx_id={} accepted={} code={} message={:?} fee_charged={} fee_burned={} minimum_fee={} account_reserve={} state_expansion_fee={} nft_issuer_transfer_fee={} nft_issuer_transfer_fee_recipient={:?} nft_collection_flags={} offer_id={:?} offer_fills={} atomic_swap_legs={}",
        receipt.tx_id,
        receipt.accepted,
        receipt.code,
        receipt.message,
        receipt.fee_charged,
        receipt.fee_burned,
        receipt.minimum_fee,
        receipt.account_reserve,
        receipt.state_expansion_fee,
        receipt.nft_issuer_transfer_fee,
        receipt.nft_issuer_transfer_fee_recipient,
        receipt.nft_collection_flags,
        receipt.offer_id,
        receipt.offer_fills.len(),
        receipt.atomic_swap_legs.as_ref().map_or(0, Vec::len)
    )
}

pub(super) fn replayed_receipt_matches_persisted(
    genesis: &Genesis,
    block: &BlockRecord,
    replayed_receipt: &Receipt,
    persisted_receipt: &Receipt,
) -> bool {
    if replayed_receipt == persisted_receipt {
        return true;
    }
    if archived_wan_devnet2_rejected_private_primary_issue_allowed(genesis, block) {
        let (_, _, persisted_receipt_id, replayed_receipt_id) =
            WAN_DEVNET2_ARCHIVED_REJECTED_PRIVATE_PRIMARY_ISSUE;
        let expected_replayed = Receipt::rejected(
            replayed_receipt_id,
            "asset_orchard_private_primary_issue_apply_error",
            "issued asset supply exceeds finalized NAV circulating supply for `02c46a36eb0da3516b4d8affea8f4028ad3f36825a3e8f0e009ea9dbbbcfb3c233f6830bd5221fe2717fb6a1a7005d7b`: global supply 105520010 exceeds finalized supply 105005010",
        );
        let expected_persisted = Receipt::rejected(
            persisted_receipt_id,
            "bad_pftl_uniswap_receipt",
            "unsupported pftl_uniswap receipt transition",
        );
        return *replayed_receipt == expected_replayed && *persisted_receipt == expected_persisted;
    }
    if genesis.chain_id == "postfiat-wan-devnet-2"
        && block.header.height == 64
        && block.header.batch_kind == BATCH_KIND_GOVERNANCE
        && block.header.batch_id
            == "b9dfc8ddbaefa6fa9ae458b1326c88c4f414b2c92987390732a7bee27ff2eeab2b741b2cc2b3b8c7d8d58e3949e57913"
        && replayed_receipt.tx_id == WAN_DEVNET2_DEDUPLICATED_GOVERNANCE_RECEIPT.2
        && !replayed_receipt.accepted
        && replayed_receipt.code == "vault_bridge_route_profile_rejected"
        && replayed_receipt.message == "vault bridge route asset is missing from the NAV registry"
        && persisted_receipt.tx_id == replayed_receipt.tx_id
        && persisted_receipt.accepted
        && persisted_receipt.code == "accepted"
        && persisted_receipt.message == "vault bridge route profile activated"
    {
        return true;
    }
    if !archived_wan_devnet_legacy_nav_profile_id_allowed(genesis, block)
        && !archived_wan_devnet2_legacy_receipt_id_drift_allowed(genesis, block)
    {
        return false;
    }
    let mut replayed_with_persisted_id = replayed_receipt.clone();
    replayed_with_persisted_id.tx_id = persisted_receipt.tx_id.clone();
    replayed_with_persisted_id == *persisted_receipt
}

pub(super) struct ArchivedReplayState<'a> {
    pub(super) parent_numbered_count: Option<u32>,
    pub(super) governance: &'a mut GovernanceState,
    pub(super) ledger: &'a mut LedgerState,
    pub(super) shielded: &'a mut ShieldedState,
    pub(super) bridge: &'a mut BridgeState,
    pub(super) validator_registry: &'a ValidatorRegistry,
}

pub(super) fn replay_archived_payload(
    genesis: &Genesis,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
    policy: RegistryReplayPolicy<'_>,
    state: ArchivedReplayState<'_>,
) -> io::Result<Vec<Receipt>> {
    execute_block_payload(
        genesis,
        block,
        archive_entry,
        policy,
        state,
        genesis.ledger_engine_activation_height.is_none(),
    )
}

pub(super) fn execute_block_payload(
    genesis: &Genesis,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
    policy: RegistryReplayPolicy<'_>,
    state: ArchivedReplayState<'_>,
    historical: bool,
) -> io::Result<Vec<Receipt>> {
    crate::solana_exit_governance::verify_checker_activation(
        genesis,
        state.governance,
        || Ok(&*state.ledger),
        block.header.height,
    )?;
    match block.header.batch_kind.as_str() {
        "transparent" => {
            let batch: TransactionBatch = parse_archived_payload(block, archive_entry)?;
            verify_archived_transparent_batch_id(genesis, block, &batch)?;
            if !historical {
                let compatibility = asset_execution_compatibility_for_genesis_and_governance(
                    genesis,
                    state.governance,
                );
                ensure_atomic_swap_batch_allowed(&batch, block.header.height, compatibility)?;
                return crate::execution_actions::execute_transparent_batch_with_limits(
                    genesis,
                    state.governance,
                    state.ledger,
                    &batch,
                    block.header.height,
                    compatibility,
                    state.shielded,
                    &block.fastpay_pre_state_effects,
                );
            }
            let receipts = execute_transparent_batch_for_archive_replay(
                genesis,
                state.ledger,
                &batch,
                block,
                state.governance,
                state.shielded,
            )?;
            replay_legacy_wan_devnet_nav_profile_ids(genesis, block, state.ledger, &batch)?;
            Ok(receipts)
        }
        "governance" => {
            let batch: GovernanceActionBatch = parse_archived_payload(block, archive_entry)?;
            crate::solana_exit_governance::verify_rotation_interlock(
                genesis,
                state.governance,
                state.ledger,
                state.parent_numbered_count,
                &batch,
                block.header.height,
            )?;
            let has_v2_authorization = batch
                .amendments
                .iter()
                .any(|amendment| !amendment.signed_authorizations.is_empty())
                || batch
                    .validator_registry_updates
                    .iter()
                    .any(|update| !update.signed_authorizations.is_empty())
                || batch
                    .fastswap_bootstraps
                    .iter()
                    .any(|bootstrap| !bootstrap.amendment.signed_authorizations.is_empty())
                || batch
                    .vault_bridge_route_profile_activations
                    .iter()
                    .any(|activation| !activation.amendment.signed_authorizations.is_empty());
            let committee_check =
                crate::cobalt_handoff::requires_cobalt_admission(state.governance, &batch)
                    || policy.requires_committee_authorization(
                        state.governance,
                        state.validator_registry,
                        &batch,
                    )?;
            let mut decision = None;
            if !historical
                || (committee_check
                    && !archived_pre_witness_cobalt_batch(genesis, &batch, block.header.height)?)
                || has_v2_authorization
                || crate::solana_exit_governance::needs_signatures(
                    genesis,
                    &batch,
                    block.header.height,
                )
                || genesis.validator_profile.is_some()
                || batch.amendments.iter().any(|a| {
                    consensus_artifacts::requires_pq_registry(
                        a,
                        state.governance,
                        block.header.height,
                    )
                })
                || postfiat_types::governance_bft_quorum_v1_active(
                    genesis,
                    state.governance,
                    block.header.height,
                )
                || consensus_artifacts::fastpay_committee_rules_v1_require_signatures(
                    state.governance,
                    &batch,
                    block.header.height,
                )
            {
                decision = crate::cobalt_authority::verify_at(
                    genesis,
                    state.governance,
                    state.validator_registry,
                    &batch,
                    block.header.height,
                    &block.header.parent_hash,
                )?;
            }
            crate::account_direct::governance(
                genesis,
                state.ledger,
                state.shielded,
                state.governance,
                state.bridge,
                &batch,
                Some(state.validator_registry),
                &block.fastpay_pre_state_effects,
                block.header.height,
                historical,
                &block.header.parent_hash,
                decision,
            )
        }
        "shielded" => {
            let batch: ShieldedActionBatch = parse_archived_payload(block, archive_entry)?;
            reject_unset_orchard_ingress_binding_openings(genesis, state.governance, &batch)?;
            consensus_artifacts::check_pq_candidate(
                genesis,
                state.governance,
                block.header.height,
                &batch,
                state.shielded,
                &block.fastpay_pre_state_effects,
            )?;
            pq_payment_fixture::check_batch_domain(genesis, &batch)?;
            if consensus_artifacts::active_pq(
                genesis,
                state.governance,
                block.header.height,
                &batch,
            ) {
                pq_pool_state::precheck_batch(
                    state.shielded.pq_pool_v1.as_ref(),
                    &batch,
                    block.header.height,
                )
                .map_err(invalid_data)?;
            }
            let _pins = consensus_artifacts::verify_development_pq_payments_for_height(
                genesis,
                state.governance,
                block.header.height,
                &batch,
                pq_payment_actions::PqWorkClass::Consensus,
            )?;
            let compatibility = if historical {
                let base = if archived_wan_devnet_legacy_strict_domain_validation_allowed(
                    genesis, block,
                ) {
                    AssetExecutionCompatibility::wan_devnet_legacy_strict_domain_validation()
                } else {
                    AssetExecutionCompatibility::strict()
                };
                asset_execution_compatibility_with_chain_activation(base, genesis, state.governance)
            } else {
                asset_execution_compatibility_for_genesis_and_governance(genesis, state.governance)
            };
            let check_atomic = !historical
                || (postfiat_types::pq_rehearsal_domain(&genesis.chain_id, &genesis_hash(genesis))
                    && state
                        .governance
                        .pq_fee_schedule_in_force(block.header.height));
            crate::execution_actions::execute_ordered_shielded_block(
                genesis,
                state.ledger,
                state.shielded,
                &batch,
                block.header.height,
                compatibility,
                state.governance,
                historical,
                check_atomic,
                &block.fastpay_pre_state_effects,
            )
        }
        "bridge" => {
            crate::policy::check_bridge(genesis, block.header.height)?;
            let batch: BridgeActionBatch = parse_archived_payload(block, archive_entry)?;
            crate::account_direct::bridge(
                genesis,
                state.ledger,
                state.shielded,
                state.bridge,
                state.governance,
                &batch,
                state.validator_registry,
                &block.fastpay_pre_state_effects,
                FastPayFenceRules::at(genesis, state.governance, block.header.height),
            )
        }
        other => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} has unknown batch kind `{other}`",
                block.header.height
            ),
        )),
    }
}

pub fn faucet_key(options: NodeOptions) -> io::Result<DevKeyFile> {
    read_key_file(&options.data_dir.join(FAUCET_KEY_FILE))
}

pub fn faucet_key_from_file(path: &Path) -> io::Result<DevKeyFile> {
    read_key_file(path)
}

fn ensure_wallet_output_paths_distinct(key_file: &Path, backup_file: &Path) -> io::Result<()> {
    // Resolve existing ancestors too, so new output files reached through a
    // symlinked directory compare equal. Do not create anything during preflight.
    fn resolve(path: &Path) -> io::Result<PathBuf> {
        let absolute = std::path::absolute(path)?;
        let mut ancestor = absolute.as_path();
        let mut missing = Vec::new();
        loop {
            match std::fs::canonicalize(ancestor) {
                Ok(mut resolved) => {
                    for component in missing.into_iter().rev() {
                        resolved.push(component);
                    }
                    return Ok(resolved);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let name = ancestor.file_name().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "unresolvable wallet output path",
                        )
                    })?;
                    missing.push(name.to_os_string());
                    ancestor = ancestor.parent().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "wallet output path has no parent",
                        )
                    })?;
                }
                Err(error) => return Err(error),
            }
        }
    }
    if resolve(key_file)? == resolve(backup_file)? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet key and backup paths must be distinct",
        ));
    }
    Ok(())
}

pub fn wallet_keygen(options: WalletKeygenOptions) -> io::Result<WalletKeyReport> {
    if options.chain_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet chain id must not be empty",
        ));
    }
    ensure_wallet_output_paths_distinct(&options.key_file, &options.backup_file)?;
    ensure_output_can_be_written(&options.key_file, options.overwrite, "wallet key file")?;
    ensure_output_can_be_written(
        &options.backup_file,
        options.overwrite,
        "wallet backup file",
    )?;

    let master = Zeroizing::new(options.master_seed_hex);
    let backup = postfiat_rpc_sdk::wallet_backup_from_master_seed(
        options.chain_id,
        master.as_str(),
        options.account_index,
    )
    .map_err(invalid_data)?;
    validate_wallet_backup_file(&backup)?;
    let key_file = derive_wallet_dev_key_file(&backup)?;

    write_wallet_backup_file(&options.backup_file, &backup)?;
    write_key_file(&options.key_file, &key_file)?;
    Ok(wallet_key_report(
        "keygen",
        &backup,
        &key_file,
        &options.key_file,
        Some(&options.backup_file),
    ))
}

pub fn wallet_restore(options: WalletRestoreOptions) -> io::Result<WalletKeyReport> {
    ensure_wallet_output_paths_distinct(&options.key_file, &options.backup_file)?;
    ensure_output_can_be_written(&options.key_file, options.overwrite, "wallet key file")?;
    let backup = read_wallet_backup_file(&options.backup_file)?;
    let key_file = derive_wallet_dev_key_file(&backup)?;
    write_key_file(&options.key_file, &key_file)?;
    Ok(wallet_key_report(
        "restore",
        &backup,
        &key_file,
        &options.key_file,
        Some(&options.backup_file),
    ))
}

#[cfg(feature = "new-devnet-accounts")]
pub(super) fn read_everyday_backup(
    path: &Path,
) -> io::Result<postfiat_rpc_sdk::root_accounts::EverydayBackup> {
    use std::io::Read;
    validate_private_file_permissions(path, "everyday backup")?;
    let mut data = Zeroizing::new(Vec::with_capacity(8193));
    std::fs::File::open(path)?
        .take(8193)
        .read_to_end(&mut data)?;
    if data.len() > 8192 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "everyday backup exceeds size limit",
        ));
    }
    serde_json::from_slice(&data)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid everyday backup"))
}

#[cfg(feature = "new-devnet-accounts")]
pub fn wallet_sign_transfer_appointed(
    options: WalletSignTransferOptions,
    owner: postfiat_types::root_accounts::RootAddress,
    epoch: u64,
) -> io::Result<SignedTransfer> {
    let backup = read_everyday_backup(&options.key_file)?;
    let wallet = postfiat_rpc_sdk::WalletAccount::Appointed {
        chain_hash: postfiat_types::root_accounts::ChainHash::Sha3_384,
        backup: &backup,
        owner,
        epoch,
        chain_id: &options.chain_id,
        genesis_hash: &options.genesis_hash,
        protocol_version: options.protocol_version,
    };
    postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
        wallet,
        postfiat_rpc_sdk::WalletSignTransferFields {
            chain_id: options.chain_id.clone(),
            genesis_hash: options.genesis_hash.clone(),
            protocol_version: options.protocol_version,
            to: options.to,
            amount: options.amount,
            fee: options.fee,
            sequence: options.sequence,
        },
    )
    .map_err(invalid_data)
}

#[cfg(feature = "new-devnet-accounts")]
pub fn wallet_sign_asset_transaction_appointed(
    options: WalletSignAssetTransactionOptions,
    owner: postfiat_types::root_accounts::RootAddress,
    epoch: u64,
) -> io::Result<SignedAssetTransaction> {
    let backup = read_everyday_backup(&options.key_file)?;
    let wallet = postfiat_rpc_sdk::WalletAccount::Appointed {
        chain_hash: postfiat_types::root_accounts::ChainHash::Sha3_384,
        backup: &backup,
        owner,
        epoch,
        chain_id: &options.chain_id,
        genesis_hash: &options.genesis_hash,
        protocol_version: options.protocol_version,
    };
    postfiat_rpc_sdk::wallet_sign_asset_transaction_from_fields(
        wallet,
        postfiat_rpc_sdk::WalletSignAssetTransactionFields {
            chain_id: options.chain_id.clone(),
            genesis_hash: options.genesis_hash.clone(),
            protocol_version: options.protocol_version,
            source: options.expected_source.unwrap_or_else(|| owner.to_string()),
            operation: options.operation,
            fee: options.fee,
            sequence: options.sequence,
        },
    )
    .map_err(invalid_data)
}

#[cfg(feature = "new-devnet-accounts")]
pub fn wallet_sign_escrow_transaction_appointed(
    options: WalletSignEscrowTransactionOptions,
    owner: postfiat_types::root_accounts::RootAddress,
    epoch: u64,
) -> io::Result<SignedEscrowTransaction> {
    let backup = read_everyday_backup(&options.key_file)?;
    let wallet = postfiat_rpc_sdk::WalletAccount::Appointed {
        chain_hash: postfiat_types::root_accounts::ChainHash::Sha3_384,
        backup: &backup,
        owner,
        epoch,
        chain_id: &options.chain_id,
        genesis_hash: &options.genesis_hash,
        protocol_version: options.protocol_version,
    };
    postfiat_rpc_sdk::wallet_sign_escrow_transaction_from_fields(
        wallet,
        postfiat_rpc_sdk::WalletSignEscrowTransactionFields {
            chain_id: options.chain_id.clone(),
            genesis_hash: options.genesis_hash.clone(),
            protocol_version: options.protocol_version,
            source: options.expected_source.unwrap_or_else(|| owner.to_string()),
            operation: options.operation,
            fee: options.fee,
            sequence: options.sequence,
        },
    )
    .map_err(invalid_data)
}

#[cfg(feature = "new-devnet-accounts")]
pub fn wallet_sign_offer_transaction_appointed(
    options: WalletSignOfferTransactionOptions,
    owner: postfiat_types::root_accounts::RootAddress,
    epoch: u64,
) -> io::Result<SignedOfferTransaction> {
    let backup = read_everyday_backup(&options.key_file)?;
    let wallet = postfiat_rpc_sdk::WalletAccount::Appointed {
        chain_hash: postfiat_types::root_accounts::ChainHash::Sha3_384,
        backup: &backup,
        owner,
        epoch,
        chain_id: &options.chain_id,
        genesis_hash: &options.genesis_hash,
        protocol_version: options.protocol_version,
    };
    postfiat_rpc_sdk::wallet_sign_offer_transaction_from_fields(
        wallet,
        postfiat_rpc_sdk::WalletSignOfferTransactionFields {
            chain_id: options.chain_id.clone(),
            genesis_hash: options.genesis_hash.clone(),
            protocol_version: options.protocol_version,
            source: options.expected_source.unwrap_or_else(|| owner.to_string()),
            operation: options.operation,
            fee: options.fee,
            sequence: options.sequence,
        },
    )
    .map_err(invalid_data)
}

pub fn wallet_sign_transfer(options: WalletSignTransferOptions) -> io::Result<SignedTransfer> {
    if options.amount == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-transfer amount must be nonzero",
        ));
    }
    if options.fee == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-transfer fee must be nonzero",
        ));
    }
    if options.sequence == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-transfer sequence must be nonzero",
        ));
    }

    let key_file = read_key_file(&options.key_file)?;
    let private_key =
        Zeroizing::new(hex_to_bytes(&key_file.private_key_hex).map_err(invalid_data)?);
    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: options.chain_id,
        genesis_hash: options.genesis_hash,
        protocol_version: options.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        from: key_file.address.clone(),
        to: options.to,
        amount: options.amount,
        fee: options.fee,
        sequence: options.sequence,
        orchard_deposit_binding: None,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let signature =
        ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;
    let signed = SignedTransfer {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key_file.public_key_hex,
        signature_hex: bytes_to_hex(&signature),
    };
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let public_key = hex_to_bytes(&signed.public_key_hex).map_err(invalid_data)?;
    if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wallet sign-transfer signature verification failed",
        ));
    }
    Ok(signed)
}

pub fn wallet_sign_asset_transaction(
    options: WalletSignAssetTransactionOptions,
) -> io::Result<SignedAssetTransaction> {
    if options.fee == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-asset-transaction fee must be nonzero",
        ));
    }
    if options.sequence == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-asset-transaction sequence must be nonzero",
        ));
    }
    options
        .operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let key_file = read_key_file(&options.key_file)?;
    if let Some(expected_source) = &options.expected_source {
        if expected_source != &key_file.address {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "wallet sign-asset-transaction quote source `{expected_source}` does not match key address `{}`",
                    key_file.address
                ),
            ));
        }
    }
    let private_key =
        Zeroizing::new(hex_to_bytes(&key_file.private_key_hex).map_err(invalid_data)?);
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: options.chain_id,
        genesis_hash: options.genesis_hash,
        protocol_version: options.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: options.operation.transaction_kind().to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        source: key_file.address.clone(),
        fee: options.fee,
        sequence: options.sequence,
        operation: options.operation,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let signature =
        ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;
    let signed = SignedAssetTransaction {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key_file.public_key_hex,
        signature_hex: bytes_to_hex(&signature),
    };
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let public_key = hex_to_bytes(&signed.public_key_hex).map_err(invalid_data)?;
    if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wallet sign-asset-transaction signature verification failed",
        ));
    }
    Ok(signed)
}

pub fn wallet_sign_escrow_transaction(
    options: WalletSignEscrowTransactionOptions,
) -> io::Result<SignedEscrowTransaction> {
    if options.fee == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-escrow-transaction fee must be nonzero",
        ));
    }
    if options.sequence == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-escrow-transaction sequence must be nonzero",
        ));
    }
    options
        .operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let key_file = read_key_file(&options.key_file)?;
    if let Some(expected_source) = &options.expected_source {
        if expected_source != &key_file.address {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "wallet sign-escrow-transaction quote source `{expected_source}` does not match key address `{}`",
                    key_file.address
                ),
            ));
        }
    }
    let private_key =
        Zeroizing::new(hex_to_bytes(&key_file.private_key_hex).map_err(invalid_data)?);
    let unsigned = UnsignedEscrowTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: options.chain_id,
        genesis_hash: options.genesis_hash,
        protocol_version: options.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: options.operation.transaction_kind().to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        source: key_file.address.clone(),
        fee: options.fee,
        sequence: options.sequence,
        operation: options.operation,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let signature =
        ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;
    let signed = SignedEscrowTransaction {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key_file.public_key_hex,
        signature_hex: bytes_to_hex(&signature),
    };
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let public_key = hex_to_bytes(&signed.public_key_hex).map_err(invalid_data)?;
    if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wallet sign-escrow-transaction signature verification failed",
        ));
    }
    Ok(signed)
}

pub fn wallet_sign_offer_transaction(
    options: WalletSignOfferTransactionOptions,
) -> io::Result<SignedOfferTransaction> {
    if options.fee == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-offer-transaction fee must be nonzero",
        ));
    }
    if options.sequence == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet sign-offer-transaction sequence must be nonzero",
        ));
    }
    options
        .operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let key_file = read_key_file(&options.key_file)?;
    if let Some(expected_source) = &options.expected_source {
        if expected_source != &key_file.address {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "wallet sign-offer-transaction quote source `{expected_source}` does not match key address `{}`",
                    key_file.address
                ),
            ));
        }
    }
    let private_key =
        Zeroizing::new(hex_to_bytes(&key_file.private_key_hex).map_err(invalid_data)?);
    let unsigned = UnsignedOfferTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: options.chain_id,
        genesis_hash: options.genesis_hash,
        protocol_version: options.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: options.operation.transaction_kind().to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        source: key_file.address.clone(),
        fee: options.fee,
        sequence: options.sequence,
        operation: options.operation,
    };
    unsigned
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let signature =
        ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).map_err(invalid_data)?;
    let signed = SignedOfferTransaction {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key_file.public_key_hex,
        signature_hex: bytes_to_hex(&signature),
    };
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let public_key = hex_to_bytes(&signed.public_key_hex).map_err(invalid_data)?;
    if !ml_dsa_65_verify(&public_key, &signed.unsigned.signing_bytes(), &signature) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wallet sign-offer-transaction signature verification failed",
        ));
    }
    Ok(signed)
}

pub fn wallet_test_vector(options: WalletTestVectorOptions) -> io::Result<WalletTestVectorReport> {
    if options.amount == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "wallet test-vector amount must be nonzero",
        ));
    }
    let genesis =
        Genesis::try_new_with_validator_count(options.chain_id.clone(), options.validator_count)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let genesis_hash_hex = genesis_hash(&genesis);
    let master = Zeroizing::new(options.master_seed_hex);
    let backup = postfiat_rpc_sdk::wallet_backup_from_master_seed(
        genesis.chain_id.clone(),
        master.as_str(),
        options.account_index,
    )
    .map_err(invalid_data)?;
    validate_wallet_backup_file(&backup)?;
    let key_file = derive_wallet_dev_key_file(&backup)?;
    let private_key =
        Zeroizing::new(hex_to_bytes(&key_file.private_key_hex).map_err(invalid_data)?);
    let signature_seed = wallet_test_vector_signature_seed_bytes(&options.signature_seed_hex)?;

    let mut fee = MIN_TRANSFER_FEE;
    let mut signed_transfer = None;
    for _ in 0..8 {
        let unsigned = UnsignedTransfer {
            everyday_intent: None,
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash_hex.clone(),
            protocol_version: genesis.protocol_version,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            from: key_file.address.clone(),
            to: options.to.clone(),
            amount: options.amount,
            fee,
            sequence: options.sequence,
            orchard_deposit_binding: None,
        };
        unsigned
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let signature = ml_dsa_65_sign_with_context_seed(
            &private_key,
            &unsigned.signing_bytes(),
            TX_SIGNATURE_CONTEXT,
            &signature_seed,
        )
        .map_err(invalid_data)?;
        let signed = SignedTransfer {
            unsigned,
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: key_file.public_key_hex.clone(),
            signature_hex: bytes_to_hex(&signature),
        };
        let state_expansion_fee = if signed.unsigned.to != signed.unsigned.from {
            TRANSFER_ACCOUNT_CREATION_FEE
        } else {
            0
        };
        let minimum_fee = minimum_transfer_fee(&signed).saturating_add(state_expansion_fee);
        if fee >= minimum_fee {
            signed_transfer = Some(signed);
            break;
        }
        fee = minimum_fee;
    }
    let signed_transfer = signed_transfer.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "wallet test-vector minimum transfer fee did not converge",
        )
    })?;

    let public_key = hex_to_bytes(&signed_transfer.public_key_hex).map_err(invalid_data)?;
    let signature = hex_to_bytes(&signed_transfer.signature_hex).map_err(invalid_data)?;
    let signing_bytes = signed_transfer.unsigned.signing_bytes();
    let signature_verified = ml_dsa_65_verify(&public_key, &signing_bytes, &signature);
    if !signature_verified {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wallet test-vector signature verification failed",
        ));
    }
    let state_expansion_fee = if signed_transfer.unsigned.to != signed_transfer.unsigned.from {
        TRANSFER_ACCOUNT_CREATION_FEE
    } else {
        0
    };
    let minimum_fee = minimum_transfer_fee(&signed_transfer).saturating_add(state_expansion_fee);
    Ok(WalletTestVectorReport {
        schema: "postfiat-wallet-test-vector-v2".to_string(),
        fixture_warning: "public fixture only; do not fund or reuse this seed".to_string(),
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        kdf: WALLET_DERIVATION_KDF.to_string(),
        derivation_domain: WALLET_DERIVATION_DOMAIN.to_string(),
        chain_id: genesis.chain_id,
        validator_count: genesis.validator_count,
        genesis_hash: genesis_hash_hex,
        protocol_version: genesis.protocol_version,
        account_index: backup.account_index,
        key_role: backup.key_role.clone(),
        address: key_file.address,
        public_key_hex: key_file.public_key_hex,
        transfer_signing_bytes_hex: bytes_to_hex(&signing_bytes),
        transfer_signing_hash: hash_hex(
            "postfiat.wallet_test_vector.signing_bytes.v1",
            &signing_bytes,
        ),
        tx_id: transfer_tx_id(&signed_transfer),
        signed_transfer,
        minimum_fee,
        signature_verified,
        private_key_material_redacted: true,
    })
}

#[cfg(test)]
mod burn6_wallet_tests {
    use super::*;

    fn root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "postfiat-burn6-wallet-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn options(key_file: PathBuf, backup_file: PathBuf) -> WalletKeygenOptions {
        WalletKeygenOptions {
            chain_id: "postfiat-local".to_string(),
            master_seed_hex: "03".repeat(32),
            account_index: 0,
            key_file,
            backup_file,
            overwrite: false,
        }
    }

    #[test]
    fn burn6_nod_wallet_keygen_rejects_aliased_outputs_before_writing() {
        let root = root("keygen");
        let path = root.join("nested/wallet.json");
        let result = wallet_keygen(options(path.clone(), path.clone()));
        assert!(
            result.is_err(),
            "key generation must not replace its backup"
        );
        assert!(!path.exists());
        std::fs::create_dir_all(root.join("nested")).unwrap();
        let alias = root.join("nested/../nested/./wallet.json");
        assert!(wallet_keygen(options(path.clone(), alias)).is_err());
        assert!(!path.exists());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("nested"), root.join("alias")).unwrap();
            assert!(wallet_keygen(options(path.clone(), root.join("alias/wallet.json"))).is_err());
            assert!(!path.exists());
        }
        wallet_keygen(options(
            root.join("new/key.json"),
            root.join("new/backup.json"),
        ))
        .expect("distinct outputs under a new directory remain supported");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn burn6_nod_wallet_restore_preserves_backup_on_output_alias() {
        let root = root("restore");
        let backup = root.join("backup.json");
        wallet_keygen(options(root.join("key.json"), backup.clone())).unwrap();
        let before = std::fs::read(&backup).unwrap();
        let result = wallet_restore(WalletRestoreOptions {
            backup_file: backup.clone(),
            key_file: root.join("./backup.json"),
            overwrite: true,
        });
        assert!(
            result.is_err(),
            "restore must not overwrite its recovery input"
        );
        assert_eq!(std::fs::read(&backup).unwrap(), before);
        wallet_restore(WalletRestoreOptions {
            backup_file: backup,
            key_file: root.join("restored.json"),
            overwrite: false,
        })
        .expect("distinct restore destination");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod native_bond_custody_tests {
    use super::*;

    #[test]
    fn native_bond_custody_is_conserved_and_duplicate_custody_rejected() {
        let shielded = ShieldedState::empty();
        let mut ledger = LedgerState::new(vec![Account::new("pfbondowner", 100, None)]);
        #[cfg(feature = "keyed-ledger")]
        let _mirror = postfiat_types::keyed_ledger::Mirror::new(&mut ledger).unwrap();
        let before = native_pft_live_total(&ledger, &shielded).unwrap();
        ledger.accounts[0].balance -= 7;
        ledger.nav_attestors.push(postfiat_types::NavAttestor {
            address: "pfbondowner".to_string(),
            domain: "test".to_string(),
            bond: 7,
            registered_at_height: 1,
        });
        assert_eq!(native_pft_live_total(&ledger, &shielded).unwrap(), before);
        #[cfg(feature = "keyed-ledger")]
        assert_eq!(
            audit_engine_native_supply(&ledger, &shielded)
                .unwrap()
                .live_total_atoms,
            before
        );
        let mut packet: postfiat_types::NavReservePacket = serde_json::from_str(include_str!(
            "../testdata/pfeth-reserve-replay/reserve-packet.json"
        ))
        .unwrap();
        packet.challenge_bond = 11;
        ledger.accounts[0].balance -= 11;
        ledger.nav_reserve_packets.push(packet);
        assert_eq!(native_pft_live_total(&ledger, &shielded).unwrap(), before);
        #[cfg(feature = "keyed-ledger")]
        assert_eq!(
            audit_engine_native_supply(&ledger, &shielded)
                .unwrap()
                .live_total_atoms,
            before
        );
        let mut deposit: postfiat_types::VaultBridgeDepositRecord = serde_json::from_str(
            include_str!("../testdata/pfeth-reserve-replay/deposit.json"),
        )
        .unwrap();
        deposit.challenge_bond = 13;
        ledger.accounts[0].balance -= 13;
        ledger.vault_bridge_deposits.push(deposit);
        assert_eq!(native_pft_live_total(&ledger, &shielded).unwrap(), before);
        #[cfg(feature = "keyed-ledger")]
        assert_eq!(
            audit_engine_native_supply(&ledger, &shielded)
                .unwrap()
                .live_total_atoms,
            before
        );
        for lane in ["attestor", "packet", "deposit"] {
            let mut duplicate = ledger.clone();
            match lane {
                "attestor" => duplicate
                    .nav_attestors
                    .push(ledger.nav_attestors[0].clone()),
                "packet" => duplicate
                    .nav_reserve_packets
                    .push(ledger.nav_reserve_packets[0].clone()),
                "deposit" => duplicate
                    .vault_bridge_deposits
                    .push(ledger.vault_bridge_deposits[0].clone()),
                _ => unreachable!(),
            }
            assert!(native_pft_live_total(&duplicate, &shielded)
                .unwrap_err()
                .to_string()
                .contains("duplicate native custody"));
        }
        // Payouts clear the outstanding bond. Counting it after payout would inflate supply.
        ledger.accounts[0].balance += 24;
        ledger.nav_reserve_packets[0].challenge_bond = 0;
        ledger.vault_bridge_deposits[0].challenge_bond = 0;
        assert_eq!(native_pft_live_total(&ledger, &shielded).unwrap(), before);
        #[cfg(feature = "keyed-ledger")]
        assert_eq!(
            audit_engine_native_supply(&ledger, &shielded)
                .unwrap()
                .live_total_atoms,
            before
        );
        ledger.accounts[0].balance -= 1;
        assert!(verify_native_pft_transition(
            963,
            before,
            native_pft_live_total(&ledger, &shielded).unwrap(),
            &[]
        )
        .is_err());
    }
}
