use super::*;
use std::io::Read as _;

pub(super) struct BlockProposalPlan<'a, T> {
    pub(super) genesis: &'a Genesis,
    pub(super) governance: &'a GovernanceState,
    pub(super) ledger: &'a LedgerState,
    pub(super) ordered_batches: &'a [String],
    pub(super) ordered_history: Option<&'a postfiat_storage::OrderedHistoryCommitment>,
    pub(super) shielded: &'a ShieldedState,
    pub(super) bridge: &'a BridgeState,
    pub(super) block_height: u64,
    pub(super) parent_hash: String,
    pub(super) view: u64,
    pub(super) batch_kind: &'a str,
    pub(super) batch_id: &'a str,
    pub(super) payload: &'a T,
    pub(super) receipts: &'a [Receipt],
    pub(super) fastpay_pre_state_effects: Vec<postfiat_types::FastPayVersionFenceV1>,
}

pub(super) fn validate_unique_receipt_ids(receipt_ids: &[String], context: &str) -> io::Result<()> {
    let mut seen = BTreeSet::new();
    for receipt_id in receipt_ids {
        if !seen.insert(receipt_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{context} contains duplicate receipt id `{receipt_id}`"),
            ));
        }
    }
    Ok(())
}

pub(super) fn build_block_proposal_from_state<T: Serialize>(
    plan: BlockProposalPlan<'_, T>,
) -> io::Result<BlockProposalFile> {
    let receipt_ids = plan
        .receipts
        .iter()
        .map(|receipt| receipt.tx_id.clone())
        .collect::<Vec<_>>();
    validate_unique_receipt_ids(&receipt_ids, "block proposal")?;
    let state_root = crate::block_state_work::proposal_root(&plan)?;
    let payload_json = serde_json::to_string(plan.payload).map_err(invalid_data)?;
    let payload_hash =
        batch_archive_payload_hash(plan.genesis, plan.batch_kind, plan.batch_id, &payload_json)?;
    let block_height = plan.block_height;
    let view = plan.view;
    let validators = active_validator_ids(plan.governance)?;
    let proposer = leader_for_view(&validators, block_height, view).map_err(invalid_data)?;
    let bridge_exit_root = bridge_exit_root_for_block(
        plan.genesis,
        plan.governance,
        plan.ledger,
        plan.receipts,
        block_height,
    )?;
    let pftl_uniswap_receipt_root = plan
        .ledger
        .block_pftl_receipt_root()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let external_lane_export_root = external_lane_export_root_for_block(
        plan.genesis,
        plan.governance,
        plan.ledger,
        plan.receipts,
        block_height,
    )?;
    Ok(BlockProposalFile {
        schema: BLOCK_PROPOSAL_FILE_SCHEMA.to_string(),
        chain_id: plan.genesis.chain_id.clone(),
        genesis_hash: genesis_hash(plan.genesis),
        protocol_version: plan.genesis.protocol_version,
        block_height,
        view,
        parent_hash: plan.parent_hash,
        proposer,
        batch_kind: plan.batch_kind.to_string(),
        batch_id: plan.batch_id.to_string(),
        payload_hash,
        state_root,
        bridge_exit_root,
        pftl_uniswap_receipt_root,
        external_lane_export_root,
        // Chosen by the proposer (`block_clock::stamp_block_proposal`), not
        // derived from the batch; voters take them from the proposal they check.
        block_time_ms: None,
        late_votes: Vec::new(),
        receipt_count: receipt_ids.len() as u64,
        receipt_ids,
        fastpay_pre_state_effects: plan.fastpay_pre_state_effects,
        signature: None,
    })
}

pub(super) fn bridge_exit_root_for_block(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    receipts: &[Receipt],
    block_height: u64,
) -> io::Result<Option<String>> {
    let Some(activation_height) = bridge_exit_root_activation_height_for_chain(governance) else {
        return Ok(None);
    };
    if block_height < activation_height {
        return Ok(None);
    }
    if !consensus_v2_active_at(genesis, block_height) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bridge-exit-root activation requires consensus v2 finality",
        ));
    }

    let leaves = bridge_exit_leaves_for_block(governance, ledger, receipts, block_height)?;
    let rejections = if governance
        .pfusdc_arc_recovery_v1_activation_height()
        .is_some_and(|h| h > 0 && block_height >= h)
    {
        bridge_rejection_leaves_for_block(ledger, block_height)?
    } else {
        Vec::new()
    };
    bridge_settlement_commitments(
        &leaves,
        &rejections,
        &ledger.solana_exclusions_at(block_height),
    )
    .and_then(|hashes| postfiat_types::bridge_settlement_root_v1(&hashes))
    .map(Some)
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// The most exports one block carries: the export root's leaf bound. A batch
/// holds at most `MAX_BATCH_TRANSACTIONS` (1,024) transactions, below it, so
/// the bound is also a defence in depth. Tests may lower it on their thread.
pub(crate) fn external_lane_export_block_bound() -> usize {
    #[cfg(test)]
    if let Some(bound) = EXTERNAL_LANE_EXPORT_BLOCK_BOUND_FOR_TESTS.with(std::cell::Cell::get) {
        return bound;
    }
    postfiat_types::EXTERNAL_LANE_EXPORT_ROOT_MAX_LEAVES_V1
}

#[cfg(test)]
thread_local! {
    pub(crate) static EXTERNAL_LANE_EXPORT_BLOCK_BOUND_FOR_TESTS: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// From the external-lane export-root activation height on, the root over the
/// export packets this block accepted, in receipt (execution) order across all
/// lanes; `None` before it, so earlier headers and hashes are unchanged.
pub(super) fn external_lane_export_root_for_block(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    receipts: &[Receipt],
    block_height: u64,
) -> io::Result<Option<String>> {
    if !postfiat_types::external_lane_export_root_active_at(genesis, governance, block_height) {
        return Ok(None);
    }
    crate::solana_exit_governance::verify_checker_activation(
        genesis,
        governance,
        || Ok(ledger),
        block_height,
    )?;
    if !consensus_v2_active_at(genesis, block_height) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external-lane export-root activation requires consensus v2 finality",
        ));
    }
    let packets = external_lane_export_packets_for_block(ledger, receipts, block_height)?;
    let bound = external_lane_export_block_bound();
    if packets.len() > bound {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{}: block {block_height} accepts {} external lane exports, above the bound of {bound}",
                postfiat_types::EXTERNAL_LANE_EXPORT_ROOT_FULL,
                packets.len()
            ),
        ));
    }
    let leaves = packets
        .iter()
        .map(|packet| packet.export_root_leaf(&genesis.chain_id))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    postfiat_types::external_lane_export_root_v1(&leaves)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// The export packets a block accepted, in the order of their receipts.
pub(crate) fn external_lane_export_packets_for_block(
    ledger: &LedgerState,
    receipts: &[Receipt],
    block_height: u64,
) -> io::Result<Vec<postfiat_types::ExternalLaneExportPacket>> {
    let mut packets = Vec::new();
    for packet in ledger
        .external_lanes
        .iter()
        .flat_map(|lane| lane.exports.iter())
        .filter(|packet| packet.exported_at_height == block_height)
    {
        let index = receipts
            .iter()
            .position(|receipt| receipt.tx_id == packet.tx_id && receipt.accepted)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "external lane export has no accepted receipt in its block",
                )
            })?;
        packets.push((index, packet.clone()));
    }
    packets.sort_by_key(|(index, _)| *index);
    Ok(packets.into_iter().map(|(_, packet)| packet).collect())
}

/// Withdrawal order is historical. Append cancellations in canonical deposit order
/// so archive reconstruction is independent of ledger iteration order.
pub(super) fn bridge_rejection_leaves_for_block(
    ledger: &LedgerState,
    height: u64,
) -> io::Result<Vec<postfiat_types::BridgeDepositRejectionLeafV1>> {
    let mut leaves = Vec::new();
    for record in &ledger.vault_bridge_deposits {
        if record.finalized_at_height != height {
            continue;
        }
        let route_binding = match record.status.as_str() {
            postfiat_types::VAULT_BRIDGE_DEPOSIT_STATUS_CANCELLED => {
                record.evidence.route_binding.clone()
            }
            postfiat_types::ARC_EXCLUDED => {
                postfiat_types::arc_timeout_route(&record.evidence.route_binding)
                    .map_err(io::Error::other)?
            }
            _ => continue,
        };
        leaves.push(postfiat_types::BridgeDepositRejectionLeafV1 {
            policy_hash: record.policy_hash.clone(),
            route_binding,
            deposit_id: record.evidence.deposit_id.clone(),
        });
    }
    leaves
        .sort_by(|a, b| (&a.route_binding, &a.deposit_id).cmp(&(&b.route_binding, &b.deposit_id)));
    Ok(leaves)
}

pub(super) fn bridge_settlement_commitments(
    exits: &[BridgeExitLeafV1],
    rejections: &[postfiat_types::BridgeDepositRejectionLeafV1],
    exclusions: &[&postfiat_types::SolanaDepositExclusion],
) -> Result<Vec<String>, String> {
    exits
        .iter()
        .map(BridgeExitLeafV1::commitment)
        .chain(
            rejections
                .iter()
                .map(postfiat_types::BridgeDepositRejectionLeafV1::commitment),
        )
        .chain(exclusions.iter().map(|leaf| leaf.commitment()))
        .collect()
}

pub(super) fn bridge_exit_leaves_for_block(
    governance: &GovernanceState,
    ledger: &LedgerState,
    receipts: &[Receipt],
    block_height: u64,
) -> io::Result<Vec<BridgeExitLeafV1>> {
    let mut leaves = Vec::new();
    for redemption in ledger
        .vault_bridge_redemptions
        .iter()
        .filter(|redemption| redemption.created_at_height == block_height)
    {
        let burn_tx_id = redemption.withdrawal_packet.burn_tx_id.as_str();
        let receipt = receipts
            .iter()
            .find(|receipt| receipt.tx_id == burn_tx_id)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bridge exit redemption has no receipt in its finalized block",
                )
            })?;
        if !receipt.accepted || receipt.code != BRIDGE_EXIT_ACCEPTED_RECEIPT_CODE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "bridge exit redemption requires a literal accepted receipt",
            ));
        }
        let bucket = ledger
            .vault_bridge_bucket(&redemption.bucket_id)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bridge exit redemption source bucket is missing",
                )
            })?;
        let route = governance
            .authorized_vault_bridge_route_profile(&redemption.asset_id, &bucket.policy_hash)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        leaves.push(
            BridgeExitLeafV1::from_withdrawal_packet(
                u64::from(route.profile.route_epoch),
                receipt.tx_id.clone(),
                receipt.code.clone(),
                &redemption.withdrawal_packet,
                redemption.withdrawal_packet_hash.clone(),
                redemption.withdrawal_packet_evm_digest.clone(),
            )
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
        );
    }

    leaves.sort_by_key(|leaf| {
        receipts
            .iter()
            .position(|receipt| receipt.tx_id == leaf.accepted_receipt_id)
            .unwrap_or(usize::MAX)
    });
    Ok(leaves)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ApplyBatchPrepareTimingReport {
    pub schema: String,
    pub total_ms: f64,
    pub ordered_batches_ms: f64,
    pub state_root_ms: f64,
    pub receipts_ms: f64,
    pub archive_clone_ms: f64,
    pub payload_json_ms: f64,
    pub payload_hash_ms: f64,
    pub archive_update_ms: f64,
    pub blocks_clone_ms: f64,
    pub proposer_selection_ms: f64,
    pub receipt_ids_ms: f64,
    pub proposal_hash_ms: f64,
    pub certificate_ms: f64,
    pub certificate_structural_ms: f64,
    pub certificate_vote_set_ms: f64,
    pub certificate_registry_root_ms: f64,
    pub certificate_vote_signature_ms: f64,
    pub certificate_id_ms: f64,
    pub certificate_block_hash_ms: f64,
    pub certificate_clone_ms: f64,
    pub certificate_local_signing_ms: f64,
    pub block_hash_ms: f64,
    pub block_push_ms: f64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ApplyBatchWriteTimingReport {
    pub schema: String,
    pub total_ms: f64,
    pub write_journal_ms: f64,
    pub write_ledger_ms: f64,
    pub write_governance_ms: f64,
    pub write_shielded_ms: f64,
    pub write_bridge_ms: f64,
    pub write_receipts_ms: f64,
    pub write_ordered_batches_ms: f64,
    pub write_batch_archive_ms: f64,
    pub write_blocks_ms: f64,
    pub write_validator_registry_ms: f64,
    pub refresh_account_tx_index_ms: f64,
    pub remove_journal_ms: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ApplyBatchStorageWorkReport {
    pub transactional: Option<postfiat_storage::transactional::TransactionalWorkCounters>,
    pub legacy: postfiat_storage::StorageWorkCounters,
    pub full_history_records_read: u64,
    pub full_history_bytes_read: u64,
    /// redb opens and closes inside this stage, process-wide (STO-07).
    #[serde(default)]
    pub database_opens: u64,
    #[serde(default)]
    pub database_closes: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ApplyBatchTimingReport {
    pub schema: String,
    pub total_ms: f64,
    pub store_init_ms: f64,
    pub journal_recovery_ms: f64,
    pub read_core_state_ms: f64,
    pub read_batch_ms: f64,
    pub verify_batch_ms: f64,
    pub ordered_reference_ms: f64,
    pub duplicate_check_ms: f64,
    pub read_blocks_ms: f64,
    pub activation_ms: f64,
    pub active_validator_ids_ms: f64,
    pub certificate_material_ms: f64,
    pub read_aux_state_ms: f64,
    pub execute_batch_ms: f64,
    pub prepare_commit_ms: f64,
    pub prepare_commit_breakdown: ApplyBatchPrepareTimingReport,
    pub live_registry_update_ms: f64,
    pub write_commit_ms: f64,
    pub write_commit_breakdown: ApplyBatchWriteTimingReport,
    pub storage_work: ApplyBatchStorageWorkReport,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ApplyBatchWithTimingsReport {
    pub receipts: Vec<Receipt>,
    pub timings: ApplyBatchTimingReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedBatchCommitIdentity {
    pub block_height: u64,
    pub block_hash: String,
    pub state_root: String,
    pub certificate_id: String,
}

#[derive(Debug, Clone)]
pub struct VerifiedBlockCertificateFile {
    certificate_file: BlockCertificateFile,
}

impl VerifiedBlockCertificateFile {
    pub fn as_block_certificate_file(&self) -> &BlockCertificateFile {
        &self.certificate_file
    }

    pub fn from_profile_commit(
        data_dir: &Path,
        proposal: &BlockProposalFile,
        commit: postfiat_types::ConsensusV2Commit,
    ) -> io::Result<Self> {
        let store = NodeStore::new(data_dir);
        let genesis = store.read_genesis()?;
        if genesis.validator_profile.is_none() {
            return Err(invalid_data(
                "precommit reference requires the registered validator profile",
            ));
        }
        verify_consensus_v2_commit_for_block(data_dir, proposal, &commit)?;
        let (validators, registry) = consensus_artifacts::committee_for_vote_height(
            &store,
            &genesis,
            proposal.block_height,
        )?;
        let precommit = consensus_artifacts::precommit_reference(&commit)?;
        let certificate_file = BlockCertificateFile {
            schema: BLOCK_CERTIFICATE_FILE_SCHEMA.into(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            block_height: proposal.block_height,
            view: proposal.view,
            proposer: proposal.proposer.clone(),
            block_hash: None,
            proposal_hash: Some(block_proposal_hash(proposal)?),
            certificate_id: precommit.certificate_id.clone(),
            certificate: BlockCertificate {
                registry_root: validator_registry_root(&registry, &validators)?,
                quorum: block_certificate_quorum(&validators)?,
                validators,
                votes: postfiat_types::CertificateVotes::Precommit { precommit },
            },
            fastpay_pre_state_effects: proposal.fastpay_pre_state_effects.clone(),
            consensus_v2_commit: Some(commit),
            block_time_ms: proposal.block_time_ms,
            late_votes: proposal.late_votes.clone(),
        };
        Ok(Self { certificate_file })
    }

    pub fn attach_consensus_v2_commit(
        mut self,
        data_dir: &Path,
        proposal: &BlockProposalFile,
        commit: postfiat_types::ConsensusV2Commit,
    ) -> io::Result<Self> {
        let genesis = NodeStore::new(data_dir).read_genesis()?;
        if !consensus_v2_active_at(&genesis, proposal.block_height) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot attach consensus v2 commit before activation",
            ));
        }
        verify_consensus_v2_commit_for_block(data_dir, proposal, &commit)?;
        let expected_proposal_hash = block_proposal_hash(proposal)?;
        if self.certificate_file.block_height != proposal.block_height
            || self.certificate_file.view != proposal.view
            || self.certificate_file.proposer != proposal.proposer
            || self.certificate_file.proposal_hash.as_deref()
                != Some(expected_proposal_hash.as_str())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "legacy prepare certificate does not match consensus v2 proposal",
            ));
        }
        self.certificate_file.consensus_v2_commit = Some(commit);
        Ok(self)
    }
}

pub fn aggregate_verified_block_certificate(
    options: BlockCertificateOptions,
) -> io::Result<VerifiedBlockCertificateFile> {
    aggregate_block_certificate(options)
        .map(|certificate_file| VerifiedBlockCertificateFile { certificate_file })
}

pub fn aggregate_prevalidated_verified_block_certificate(
    options: BlockCertificateOptions,
    proposal: &BlockProposalFile,
    prevalidated_unsigned_proposal: &BlockProposalFile,
) -> io::Result<VerifiedBlockCertificateFile> {
    aggregate_prevalidated_proposal_block_certificate(
        options,
        proposal,
        prevalidated_unsigned_proposal,
    )
    .map(|certificate_file| VerifiedBlockCertificateFile { certificate_file })
}

pub(super) fn apply_batch_elapsed_ms(start: std::time::Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn transactional_work_delta(
    after: postfiat_storage::transactional::TransactionalWorkCounters,
    before: postfiat_storage::transactional::TransactionalWorkCounters,
) -> postfiat_storage::transactional::TransactionalWorkCounters {
    postfiat_storage::transactional::TransactionalWorkCounters {
        read_transactions: after
            .read_transactions
            .saturating_sub(before.read_transactions),
        write_transactions: after
            .write_transactions
            .saturating_sub(before.write_transactions),
        committed_write_transactions: after
            .committed_write_transactions
            .saturating_sub(before.committed_write_transactions),
        records_read: after.records_read.saturating_sub(before.records_read),
        records_written: after.records_written.saturating_sub(before.records_written),
        bytes_read: after.bytes_read.saturating_sub(before.bytes_read),
        bytes_written: after.bytes_written.saturating_sub(before.bytes_written),
        page_reads: after.page_reads.saturating_sub(before.page_reads),
        page_writes: after.page_writes.saturating_sub(before.page_writes),
        full_history_scans: after
            .full_history_scans
            .saturating_sub(before.full_history_scans),
        full_history_records_read: after
            .full_history_records_read
            .saturating_sub(before.full_history_records_read),
        full_history_bytes_read: after
            .full_history_bytes_read
            .saturating_sub(before.full_history_bytes_read),
        durable_commit_micros: after
            .durable_commit_micros
            .saturating_sub(before.durable_commit_micros),
    }
}

pub(super) fn legacy_work_delta(
    after: postfiat_storage::StorageWorkCounters,
    before: postfiat_storage::StorageWorkCounters,
) -> postfiat_storage::StorageWorkCounters {
    postfiat_storage::StorageWorkCounters {
        jsonl_append_calls: after
            .jsonl_append_calls
            .saturating_sub(before.jsonl_append_calls),
        checkpoint_bytes_read: after
            .checkpoint_bytes_read
            .saturating_sub(before.checkpoint_bytes_read),
        crash_suffix_bytes_read: after
            .crash_suffix_bytes_read
            .saturating_sub(before.crash_suffix_bytes_read),
        crash_suffix_records_verified: after
            .crash_suffix_records_verified
            .saturating_sub(before.crash_suffix_records_verified),
        legacy_prefix_bytes_read: after
            .legacy_prefix_bytes_read
            .saturating_sub(before.legacy_prefix_bytes_read),
        legacy_prefix_records_verified: after
            .legacy_prefix_records_verified
            .saturating_sub(before.legacy_prefix_records_verified),
        ordered_history_bytes_read: after
            .ordered_history_bytes_read
            .saturating_sub(before.ordered_history_bytes_read),
        ordered_history_records_read: after
            .ordered_history_records_read
            .saturating_sub(before.ordered_history_records_read),
        ordered_index_bitmap_bytes_read: after
            .ordered_index_bitmap_bytes_read
            .saturating_sub(before.ordered_index_bitmap_bytes_read),
        ordered_index_bitmap_bytes_written: after
            .ordered_index_bitmap_bytes_written
            .saturating_sub(before.ordered_index_bitmap_bytes_written),
        ordered_index_slots_read: after
            .ordered_index_slots_read
            .saturating_sub(before.ordered_index_slots_read),
        ordered_index_slots_written: after
            .ordered_index_slots_written
            .saturating_sub(before.ordered_index_slots_written),
    }
}

pub(super) fn storage_work_report(
    transactional: Option<postfiat_storage::transactional::TransactionalWorkCounters>,
    legacy: postfiat_storage::StorageWorkCounters,
    opens_before: postfiat_storage::transactional::TransactionalOpenCounts,
) -> ApplyBatchStorageWorkReport {
    let opens =
        postfiat_storage::transactional::transactional_open_counts().saturating_delta(opens_before);
    let transactional_full_history_records = transactional
        .as_ref()
        .map(|work| work.full_history_records_read)
        .unwrap_or(0);
    let transactional_full_history_bytes = transactional
        .as_ref()
        .map(|work| work.full_history_bytes_read)
        .unwrap_or(0);
    ApplyBatchStorageWorkReport {
        transactional,
        full_history_records_read: transactional_full_history_records
            .saturating_add(legacy.crash_suffix_records_verified)
            .saturating_add(legacy.legacy_prefix_records_verified)
            .saturating_add(legacy.ordered_history_records_read),
        full_history_bytes_read: transactional_full_history_bytes
            .saturating_add(legacy.checkpoint_bytes_read)
            .saturating_add(legacy.crash_suffix_bytes_read)
            .saturating_add(legacy.legacy_prefix_bytes_read)
            .saturating_add(legacy.ordered_history_bytes_read)
            .saturating_add(legacy.ordered_index_bitmap_bytes_read),
        legacy,
        database_opens: opens.database_opens,
        database_closes: opens.database_closes,
    }
}

pub fn apply_batch(options: ApplyBatchOptions) -> io::Result<Vec<Receipt>> {
    apply_batch_with_replay(options, None).map(|report| report.receipts)
}

pub fn apply_batch_with_timings(
    options: ApplyBatchOptions,
) -> io::Result<ApplyBatchWithTimingsReport> {
    apply_batch_with_replay(options, None)
}

pub fn apply_batch_with_replay(
    options: ApplyBatchOptions,
    replay_block_file: Option<PathBuf>,
) -> io::Result<ApplyBatchWithTimingsReport> {
    apply_batch_with_timings_inner(options, None, replay_block_file, None)
}

pub fn apply_batch_with_expected_commit_identity(
    options: ApplyBatchOptions,
    expected: &ExpectedBatchCommitIdentity,
) -> io::Result<ApplyBatchWithTimingsReport> {
    apply_batch_with_timings_inner(options, None, None, Some(expected))
}

pub fn apply_batch_with_verified_certificate_with_timings(
    options: ApplyBatchOptions,
    verified_certificate: VerifiedBlockCertificateFile,
) -> io::Result<ApplyBatchWithTimingsReport> {
    if options.certificate_file.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "verified certificate apply requires a certificate file for artifact consistency",
        ));
    }
    apply_batch_with_timings_inner(options, Some(verified_certificate), None, None)
}

fn apply_batch_with_timings_inner(
    options: ApplyBatchOptions,
    verified_certificate: Option<VerifiedBlockCertificateFile>,
    replay_block_file: Option<PathBuf>,
    expected_commit: Option<&ExpectedBatchCommitIdentity>,
) -> io::Result<ApplyBatchWithTimingsReport> {
    let total_start = std::time::Instant::now();
    let stage_start = std::time::Instant::now();
    let store = NodeStore::new(&options.data_dir);
    let store_init_ms = apply_batch_elapsed_ms(stage_start);
    let opens_before = postfiat_storage::transactional::transactional_open_counts();
    let transactional_work_store = (store.storage_backend_mode()?.is_transactional()
        && store.transactional_storage_configured()?)
    .then(|| store.transactional_store())
    .transpose()?;
    let transactional_work_before = transactional_work_store
        .as_ref()
        .map(|transactional| transactional.work_counters());
    let legacy_work_before = store.work_counters();

    let stage_start = std::time::Instant::now();
    let commit_lock = store.lock_ordered_commit()?;
    recover_ordered_commit_journal_locked(&store, &commit_lock)?;
    let journal_recovery_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let genesis = store.read_genesis()?;
    let mut ledger = read_fastpay_ledger(&store)?;
    let mut governance = store.read_governance()?;
    let read_core_state_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let batch = read_batch_file(&options.batch_file)?;
    let read_batch_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let batch_domain = mempool_batch_domain(&genesis);
    let reference = reference_for_batch(&batch_domain, &batch).map_err(invalid_data)?;
    verify_batch_payload(&batch_domain, &batch, &reference).map_err(invalid_data)?;
    let verify_batch_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let ordered_reference = next_reference(vec![reference]).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "ordering produced no batch reference",
        )
    })?;
    let ordered_reference_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
    crate::policy_cutover::project(
        &genesis,
        &mut governance,
        &mut ledger,
        chain_tip.height.saturating_add(1),
        &chain_tip.block_hash,
    );
    let block_height = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let parent_hash = chain_tip.block_hash.clone();
    crate::mempool_proposals::require_heartbeat_batch_allowed(&genesis, &batch, block_height)?;
    let read_blocks_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let (proposed_ordered_batches, ordered_history) = proposed_ordered_state(
        &store,
        &genesis,
        &governance,
        &ordered_reference.batch_id,
        block_height,
    )?;
    let mut ordered_batches = proposed_ordered_batches.clone();
    if ordered_history.is_none() {
        ordered_batches.pop();
    } else {
        ordered_batches.clear();
    }
    let duplicate_check_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let due_activations = activate_due_validator_registry_updates_for_commit(
        &store,
        &genesis,
        &mut governance,
        block_height,
    )?;
    let activation_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let certificate_validators = active_validator_ids(&governance)?;
    let active_validator_ids_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let certificate_material = read_commit_certificate_material(
        &store,
        &certificate_validators,
        options.certificate_file.as_deref(),
        verified_certificate.as_ref(),
    )?;
    let certificate_material_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let shielded = store.read_shielded()?;
    let bridge = store.read_bridge()?;
    let read_aux_state_ms = apply_batch_elapsed_ms(stage_start);

    let supplied_effects = certificate_material
        .external_certificate
        .as_ref()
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
        &store,
        &genesis,
        &mut ledger,
        &shielded,
        &batch,
        supplied_effects,
        true,
    )?;

    let stage_start = std::time::Instant::now();
    let compatibility =
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    ensure_atomic_swap_batch_allowed(&batch, block_height, compatibility)?;
    let receipts = crate::execution_actions::execute_transparent_batch_with_limits(
        &genesis,
        &governance,
        &mut ledger,
        &batch,
        block_height,
        compatibility,
        &shielded,
        &fastpay_pre_state_effects,
    )?;
    let execute_batch_ms = apply_batch_elapsed_ms(stage_start);

    let batch_id = ordered_reference.batch_id;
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
        batch_kind: BATCH_KIND_TRANSPARENT,
        batch_id: &batch_id,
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
    let (historical_replay, archived_payload_json) = historical_replay_commit_inputs(
        &certificate_material,
        replay_block_file.as_deref(),
        &options.batch_file,
        genesis.large_block_files(),
    )?;
    let stage_start = std::time::Instant::now();
    let prepared_commit = prepare_ordered_commit_timed(OrderedCommitPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash,
        batch_kind: "transparent",
        batch_id: &batch_id,
        payload: &batch,
        batch_receipts: &receipts,
        archived_payload_json: archived_payload_json.as_deref(),
        validator_keys: certificate_material.validator_keys.as_ref(),
        external_certificate: certificate_material.external_certificate.as_ref(),
        external_validator_registry: certificate_material.external_validator_registry.as_ref(),
        external_certificate_preverified: certificate_material.external_certificate_preverified,
        historical_replay,
        certificate_validators: &certificate_validators,
        fastpay_pre_state_effects: &fastpay_pre_state_effects,
    })?;
    let prepare_commit_breakdown = prepared_commit.timings;
    let commit = prepared_commit.artifacts;
    let prepare_commit_ms = apply_batch_elapsed_ms(stage_start);

    if let Some(expected) = expected_commit {
        if commit.height != expected.block_height
            || commit.block.header.block_hash != expected.block_hash
            || commit.block.header.state_root != expected.state_root
            || commit.block.header.certificate_id != expected.certificate_id
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "prepared commit identity mismatch: expected height {} hash {} root {} certificate {}, prepared height {} hash {} root {} certificate {}",
                    expected.block_height,
                    expected.block_hash,
                    expected.state_root,
                    expected.certificate_id,
                    commit.height,
                    commit.block.header.block_hash,
                    commit.block.header.state_root,
                    commit.block.header.certificate_id,
                ),
            ));
        }
    }

    let stage_start = std::time::Instant::now();
    let live_registry_update =
        live_validator_registry_after_due_updates(&store, &genesis, &governance, commit.height)?;
    let live_registry_update_ms = apply_batch_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let write_commit_breakdown = write_ordered_commit_with_journal_timed_locked(
        &store,
        &commit_lock,
        OrderedCommitWrite {
            ledger: Some(ledger),
            governance: due_activations.governance_changed.then_some(governance),
            shielded: None,
            bridge: None,
            commit,
            validator_registry: live_registry_update.or(due_activations.registry),
        },
    )?;
    let write_commit_ms = apply_batch_elapsed_ms(stage_start);
    let legacy_work = legacy_work_delta(store.work_counters(), legacy_work_before);
    let transactional_work = transactional_work_store
        .as_ref()
        .zip(transactional_work_before)
        .map(|(transactional, before)| {
            transactional_work_delta(transactional.work_counters(), before)
        });
    let storage_work = storage_work_report(transactional_work, legacy_work, opens_before);

    Ok(ApplyBatchWithTimingsReport {
        receipts,
        timings: ApplyBatchTimingReport {
            schema: "postfiat-apply-batch-timings-v1".to_string(),
            total_ms: apply_batch_elapsed_ms(total_start),
            store_init_ms,
            journal_recovery_ms,
            read_core_state_ms,
            read_batch_ms,
            verify_batch_ms,
            ordered_reference_ms,
            duplicate_check_ms,
            read_blocks_ms,
            activation_ms,
            active_validator_ids_ms,
            certificate_material_ms,
            read_aux_state_ms,
            execute_batch_ms,
            prepare_commit_ms,
            prepare_commit_breakdown,
            live_registry_update_ms,
            write_commit_ms,
            write_commit_breakdown,
            storage_work,
        },
    })
}

pub fn bridge_upsert_domain(options: BridgeDomainOptions) -> io::Result<BridgeDomain> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let mut bridge = store.read_bridge()?;
    let domain = upsert_domain_with_metadata(
        &mut bridge,
        BridgeDomainSpec {
            domain_id: options.domain_id,
            name: options.name,
            source_chain: options.source_chain,
            target_chain: options.target_chain,
            bridge_id: options.bridge_id,
            door_account: options.door_account,
            inbound_cap: options.inbound_cap,
            outbound_cap: options.outbound_cap,
        },
    )
    .map_err(bridge_error)?;
    store.write_bridge(&bridge)?;
    store.append_receipt(Receipt::accepted(
        direct_bridge_domain_receipt_id(&genesis, "upsert", &domain)?,
        "bridge domain upserted",
    ))?;
    Ok(domain)
}

pub fn bridge_transfer(options: BridgeTransferOptions) -> io::Result<BridgeTransfer> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let governance = store.read_governance()?;
    let witness_epoch =
        resolve_bridge_witness_epoch(options.witness_epoch, governance.bridge_witness_epoch)?;
    let mut bridge = store.read_bridge()?;
    let mut request = BridgeTransferRequest {
        domain_id: options.domain_id.clone(),
        direction: options.direction.clone(),
        from: options.from.clone(),
        to: options.to.clone(),
        asset_id: options.asset_id.clone(),
        amount: options.amount,
        witness_id: options.witness_id.clone(),
        witness_epoch,
        witness_attestation: None,
    };
    request.witness_attestation = Some(build_bridge_witness_attestation(
        &store,
        &genesis,
        &bridge,
        &request,
        &options.witness_signer,
    )?);

    if request.witness_epoch != governance.bridge_witness_epoch {
        let error = io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "bridge witness epoch {} does not match governed epoch {}",
                request.witness_epoch, governance.bridge_witness_epoch
            ),
        );
        let reject_id = direct_rejection_id(
            &genesis,
            "postfiat.bridge.rejected_transfer.sim.v2",
            &bridge_direct_rejection_seed(&request, "bad_witness_epoch"),
        )?;
        store.append_receipt(Receipt::rejected(
            reject_id,
            "bad_witness_epoch",
            error.to_string(),
        ))?;
        return Err(error);
    }

    match postfiat_bridge::apply_simulated_transfer_for_profile(
        &mut bridge,
        request.clone(),
        genesis.validator_profile.is_some(),
    ) {
        Ok(transfer) => {
            store.write_bridge(&bridge)?;
            store.append_receipt(Receipt::accepted(
                transfer.transfer_id.clone(),
                "bridge transfer applied",
            ))?;
            Ok(transfer)
        }
        Err(error) => {
            let reject_id = direct_rejection_id(
                &genesis,
                "postfiat.bridge.rejected_transfer.sim.v2",
                &bridge_direct_rejection_seed(&request, error.code()),
            )?;
            store.append_receipt(Receipt::rejected(
                reject_id,
                error.code(),
                error.to_string(),
            ))?;
            Err(bridge_error(error))
        }
    }
}

pub fn bridge_pause(options: BridgePauseOptions) -> io::Result<BridgeDomain> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let mut bridge = store.read_bridge()?;
    let domain =
        set_domain_paused(&mut bridge, &options.domain_id, options.paused).map_err(bridge_error)?;
    store.write_bridge(&bridge)?;
    let operation = if options.paused { "pause" } else { "resume" };
    store.append_receipt(Receipt::accepted(
        direct_bridge_domain_receipt_id(&genesis, operation, &domain)?,
        if options.paused {
            "bridge domain paused"
        } else {
            "bridge domain resumed"
        },
    ))?;
    Ok(domain)
}

pub fn create_bridge_domain_batch(
    options: BridgeDomainBatchOptions,
) -> io::Result<BridgeActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let actions = vec![BridgeAction::Domain(BridgeDomainAction {
        domain_id: options.domain_id,
        name: options.name,
        source_chain: options.source_chain,
        target_chain: options.target_chain,
        bridge_id: options.bridge_id,
        door_account: options.door_account,
        inbound_cap: options.inbound_cap,
        outbound_cap: options.outbound_cap,
    })];
    let batch = build_bridge_action_batch(&genesis, actions)?;
    write_bridge_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn create_bridge_transfer_batch(
    options: BridgeTransferBatchOptions,
) -> io::Result<BridgeActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let governance = store.read_governance()?;
    let witness_epoch =
        resolve_bridge_witness_epoch(options.witness_epoch, governance.bridge_witness_epoch)?;
    let bridge = store.read_bridge()?;
    let mut request = BridgeTransferRequest {
        domain_id: options.domain_id,
        direction: options.direction,
        from: options.from,
        to: options.to,
        asset_id: options.asset_id,
        amount: options.amount,
        witness_id: options.witness_id,
        witness_epoch,
        witness_attestation: None,
    };
    request.witness_attestation = Some(build_bridge_witness_attestation(
        &store,
        &genesis,
        &bridge,
        &request,
        &options.witness_signer,
    )?);
    let actions = vec![BridgeAction::Transfer(BridgeTransferAction {
        domain_id: request.domain_id,
        direction: request.direction,
        from: request.from,
        to: request.to,
        asset_id: request.asset_id,
        amount: request.amount,
        witness_id: request.witness_id,
        witness_epoch: request.witness_epoch,
        witness_attestation: request.witness_attestation,
    })];
    let batch = build_bridge_action_batch(&genesis, actions)?;
    write_bridge_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn create_bridge_pause_batch(
    options: BridgePauseBatchOptions,
) -> io::Result<BridgeActionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let actions = vec![BridgeAction::Pause(BridgePauseAction {
        domain_id: options.domain_id,
        paused: options.paused,
    })];
    let batch = build_bridge_action_batch(&genesis, actions)?;
    write_bridge_action_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn apply_bridge_batch(options: ApplyBatchOptions) -> io::Result<Vec<Receipt>> {
    apply_bridge_batch_with_replay(options, None)
}

pub fn apply_bridge_batch_with_replay(
    options: ApplyBatchOptions,
    replay_block_file: Option<PathBuf>,
) -> io::Result<Vec<Receipt>> {
    let store = NodeStore::new(&options.data_dir);
    let _store_lease = store.transactional_store_lease()?;
    let commit_lock = store.lock_ordered_commit()?;
    recover_ordered_commit_journal_locked(&store, &commit_lock)?;
    let genesis = store.read_genesis()?;
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let mut bridge = store.read_bridge()?;
    let mut governance = store.read_governance()?;
    let validator_registry =
        read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
    let batch = read_bridge_action_batch_file(&options.batch_file)?;
    verify_bridge_action_batch_id(&genesis, &batch)?;

    let mut ledger = read_fastpay_ledger(&store)?;
    let shielded = store.read_shielded()?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
    let block_height = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let parent_hash = chain_tip.block_hash.clone();
    let (proposed_ordered_batches, ordered_history) =
        proposed_ordered_state(&store, &genesis, &governance, &batch.batch_id, block_height)?;
    let mut ordered_batches = proposed_ordered_batches.clone();
    if ordered_history.is_none() {
        ordered_batches.pop();
    } else {
        ordered_batches.clear();
    }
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
    let supplied_effects = certificate_material
        .external_certificate
        .as_ref()
        .map(|certificate| certificate.fastpay_pre_state_effects.as_slice());
    let mint_before = ledger.fastpay_mint_version;
    let fences_before = ledger.fastpay_version_fences.len();
    let reveals_before = ledger.fastpay_recovery_reveals.len();
    crate::state_commitment::checkpoint_nav_parent(
        &store,
        &chain_tip,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
    )?;
    let fastpay_pre_state_effects = crate::account_block_budget::block_effects(
        &store,
        &genesis,
        &mut ledger,
        &shielded,
        &batch,
        supplied_effects,
        true,
    )?;
    let bridge_registry = if genesis.ledger_engine_activation_height.is_some() {
        due_activations
            .registry
            .as_ref()
            .unwrap_or(&validator_registry)
    } else {
        &validator_registry
    };
    let receipts = crate::account_direct::bridge(
        &genesis,
        &mut ledger,
        &shielded,
        &mut bridge,
        &governance,
        &batch,
        bridge_registry,
        &fastpay_pre_state_effects,
        crate::block_replay_wallet::FastPayFenceRules::at(&genesis, &governance, block_height),
    )?;
    // The bridge batch itself never touches the ledger, and without FastPay
    // effects or a rollback the stored ledger stays as it is. Otherwise write
    // it only when the final ledger, after any root-account settlement,
    // differs from the stored parent; held effects can leave it unchanged.
    let fastpay_changed = (!fastpay_pre_state_effects.is_empty()
        || (governance
            .fastpay_redemption_v1_activation_height()
            .is_some_and(|h| block_height >= h)
            && ledger.fastpay_mint_version != mint_before)
        || ledger.fastpay_version_fences.len() != fences_before
        || ledger.fastpay_recovery_reveals.len() != reveals_before)
        && genesis.ledger_engine_activation_height.is_none()
        && *store.read_block_ledger()? != ledger;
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
        batch_kind: BATCH_KIND_BRIDGE,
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
        batch_kind: "bridge",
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
            ledger: (genesis.ledger_engine_activation_height.is_some()
                || fastpay_changed
                || !ledger.nav_ancestors.is_empty())
            .then_some(ledger),
            governance: due_activations.governance_changed.then_some(governance),
            shielded: None,
            bridge: Some(bridge),
            commit,
            validator_registry: live_registry_update.or(due_activations.registry),
        },
    )?;
    Ok(receipts)
}

pub fn bridge_state(options: NodeOptions) -> io::Result<BridgeState> {
    let store = NodeStore::new(options.data_dir);
    store.read_bridge()
}

pub fn verify_bridge(options: NodeOptions) -> io::Result<BridgeVerificationReport> {
    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let bridge = store.read_bridge()?;
    let validator_registry =
        read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
    verify_bridge_state(&genesis, &bridge, &validator_registry)?;
    Ok(BridgeVerificationReport {
        verified: true,
        domain_count: bridge.domains.len(),
        transfer_count: bridge.transfers.len(),
        attestation_count: bridge
            .transfers
            .iter()
            .filter(|transfer| transfer.witness_attestation.is_some())
            .count(),
        replay_cache_count: bridge.replay_cache.len(),
        inbound_used: bridge
            .domains
            .iter()
            .map(|domain| domain.inbound_used)
            .sum(),
        outbound_used: bridge
            .domains
            .iter()
            .map(|domain| domain.outbound_used)
            .sum(),
        latest_transfer_id: bridge
            .transfers
            .last()
            .map(|transfer| transfer.transfer_id.clone())
            .unwrap_or_default(),
    })
}

fn verify_bridge_state(
    genesis: &Genesis,
    bridge: &BridgeState,
    validator_registry: &ValidatorRegistry,
) -> io::Result<()> {
    let mut replay = BridgeState {
        domains: bridge
            .domains
            .iter()
            .map(|domain| {
                let mut domain = domain.clone();
                domain.inbound_used = 0;
                domain.outbound_used = 0;
                domain.paused = false;
                domain
            })
            .collect(),
        transfers: Vec::new(),
        replay_cache: Vec::new(),
    };

    for domain in &bridge.domains {
        if domain.domain_id.trim().is_empty()
            || domain.source_chain.trim().is_empty()
            || domain.target_chain.trim().is_empty()
            || domain.bridge_id.trim().is_empty()
            || domain.door_account.trim().is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge domain `{}` has incomplete metadata",
                    domain.domain_id
                ),
            ));
        }
        if domain.inbound_used > domain.inbound_cap || domain.outbound_used > domain.outbound_cap {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge domain `{}` cap accounting exceeds cap",
                    domain.domain_id
                ),
            ));
        }
    }

    for transfer in &bridge.transfers {
        if transfer.direction != BRIDGE_DIRECTION_INBOUND
            && transfer.direction != BRIDGE_DIRECTION_OUTBOUND
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge transfer `{}` has invalid direction `{}`",
                    transfer.transfer_id, transfer.direction
                ),
            ));
        }
        let action = BridgeTransferAction {
            domain_id: transfer.domain_id.clone(),
            direction: transfer.direction.clone(),
            from: transfer.from.clone(),
            to: transfer.to.clone(),
            asset_id: transfer.asset_id.clone(),
            amount: transfer.amount,
            witness_id: transfer.witness_id.clone(),
            witness_epoch: transfer.witness_epoch,
            witness_attestation: transfer.witness_attestation.clone(),
        };
        if let Some((code, message)) = bridge_witness_registry_error(&action, validator_registry) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge transfer `{}` {code}: {message}",
                    transfer.transfer_id
                ),
            ));
        }
        if let Some((code, message)) = bridge_witness_chain_domain_error(&action, genesis) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge transfer `{}` {code}: {message}",
                    transfer.transfer_id
                ),
            ));
        }
        let request = BridgeTransferRequest {
            domain_id: transfer.domain_id.clone(),
            direction: transfer.direction.clone(),
            from: transfer.from.clone(),
            to: transfer.to.clone(),
            asset_id: transfer.asset_id.clone(),
            amount: transfer.amount,
            witness_id: transfer.witness_id.clone(),
            witness_epoch: transfer.witness_epoch,
            witness_attestation: transfer.witness_attestation.clone(),
        };
        let replayed = postfiat_bridge::apply_simulated_transfer_for_profile(
            &mut replay,
            request,
            genesis.validator_profile.is_some(),
        )
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge transfer `{}` replay failed: {error}",
                    transfer.transfer_id
                ),
            )
        })?;
        if replayed.transfer_id != transfer.transfer_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("bridge transfer `{}` id mismatch", transfer.transfer_id),
            ));
        }
    }

    if replay.replay_cache != bridge.replay_cache {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bridge replay cache does not match replayed transfers",
        ));
    }
    for replayed_domain in &replay.domains {
        let stored_domain = bridge.domain(&replayed_domain.domain_id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge domain `{}` missing after replay",
                    replayed_domain.domain_id
                ),
            )
        })?;
        if replayed_domain.inbound_used != stored_domain.inbound_used
            || replayed_domain.outbound_used != stored_domain.outbound_used
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "bridge domain `{}` cap accounting mismatch",
                    replayed_domain.domain_id
                ),
            ));
        }
    }
    Ok(())
}

fn resolve_bridge_witness_epoch(requested: Option<u32>, governed_epoch: u32) -> io::Result<u32> {
    let witness_epoch = requested.unwrap_or(governed_epoch);
    if witness_epoch == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "bridge witness epoch must be nonzero",
        ));
    }
    Ok(witness_epoch)
}

fn build_bridge_witness_attestation(
    store: &NodeStore,
    genesis: &Genesis,
    bridge: &BridgeState,
    request: &BridgeTransferRequest,
    signer: &str,
) -> io::Result<BridgeWitnessAttestation> {
    let signer = if signer.trim().is_empty() {
        DEFAULT_BRIDGE_WITNESS_SIGNER
    } else {
        signer
    };
    let domain = bridge.domain(&request.domain_id).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("bridge domain `{}` not found", request.domain_id),
        )
    })?;
    let validator_count = validator_index(signer)
        .map(|index| index + 1)
        .unwrap_or(1)
        .max(1);
    let validator_keys = if genesis.validator_profile.is_some() {
        read_validator_key_file(&store.data_dir().join(VALIDATOR_KEYS_FILE))?
    } else {
        ensure_validator_keys(store, validator_count)?
    };
    let key_record = validator_key_record(&validator_keys, signer)?;
    let scheme = genesis
        .validator_scheme(&key_record.algorithm_id)
        .map_err(invalid_data)?;
    if genesis.validator_profile.is_some()
        && !load_active_validator_pubkeys(store.data_dir())?
            .contains(&(signer.to_owned(), key_record.public_key_hex.clone()))
    {
        return Err(invalid_data(
            "bridge witness key differs from the effective validator registry",
        ));
    }
    let genesis_hash_hex = genesis_hash(genesis);
    let chain_domain = BridgeWitnessChainDomain {
        chain_id: &genesis.chain_id,
        genesis_hash: &genesis_hash_hex,
        protocol_version: genesis.protocol_version,
    };
    let message = bridge_witness_attestation_message(
        chain_domain,
        domain,
        request,
        signer,
        &key_record.algorithm_id,
        &key_record.public_key_hex,
    )
    .map_err(bridge_error)?;
    let private_key =
        Zeroizing::new(hex_to_bytes(&key_record.private_key_hex).map_err(invalid_data)?);
    let signature_seed = bridge_witness_signature_seed(&message)?;
    let signature = if genesis.validator_profile.is_some() {
        postfiat_crypto_provider::signature::sign(
            scheme,
            &private_key,
            BRIDGE_WITNESS_SIGNATURE_CONTEXT,
            &message,
        )
        .map_err(invalid_data)?
    } else {
        ml_dsa_65_sign_with_context_seed(
            &private_key,
            &message,
            BRIDGE_WITNESS_SIGNATURE_CONTEXT,
            &signature_seed,
        )
        .map_err(invalid_data)?
    };
    let attestation_id = bridge_witness_attestation_id(
        chain_domain,
        domain,
        request,
        signer,
        &key_record.algorithm_id,
        &key_record.public_key_hex,
    )
    .map_err(bridge_error)?;
    Ok(BridgeWitnessAttestation {
        attestation_id,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash_hex,
        protocol_version: genesis.protocol_version,
        signer: signer.to_string(),
        algorithm_id: key_record.algorithm_id.clone(),
        public_key_hex: key_record.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    })
}

fn bridge_witness_signature_seed(message: &[u8]) -> io::Result<[u8; 32]> {
    let digest = hash_bytes("postfiat.bridge_witness.signature_seed.v1", message);
    digest[..32].try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "bridge witness signature seed length mismatch",
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SnapshotVerificationBasis {
    FullHistory,
    FinalizedCheckpoint,
}

pub(super) fn checkpoint_header_roots_match(
    profile: bool,
    committed: &postfiat_types::ConsensusV2BlockRef,
    header: &BlockHeader,
) -> bool {
    committed.bridge_exit_root == header.bridge_exit_root
        && (!profile
            || (committed.pftl_uniswap_receipt_root == header.pftl_uniswap_receipt_root
                && committed.external_lane_export_root == header.external_lane_export_root
                && (header.block_time_ms.is_some() || header.late_votes.is_empty())
                && committed.time_and_late_votes_root
                    == optional_time_and_late_votes_root(header.block_time_ms, &header.late_votes)))
}

pub fn verify_finalized_checkpoint(
    options: NodeOptions,
) -> io::Result<FinalizedCheckpointVerificationReport> {
    let store = NodeStore::new(&options.data_dir);
    recover_ordered_commit_journal(&store)?;
    let genesis = store.read_genesis()?;
    let activation_height = genesis.consensus_v2_activation_height.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "finalized-checkpoint verification requires a committed consensus v2 activation height",
        )
    })?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
    if chain_tip.height < activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "finalized checkpoint height {} is below consensus v2 activation height {activation_height}",
                chain_tip.height
            ),
        ));
    }
    let blocks = store.read_blocks()?;
    let checkpoint = blocks.blocks.last().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "finalized-checkpoint verification requires a retained certified tip block",
        )
    })?;
    if checkpoint.header.height != chain_tip.height
        || checkpoint.header.block_hash != chain_tip.block_hash
        || checkpoint.header.state_root != chain_tip.state_root
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "retained finalized checkpoint does not match the durable chain tip",
        ));
    }
    let current_state_root = current_replicated_state_root(&store, &genesis)?;
    if current_state_root != chain_tip.state_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "finalized checkpoint state root {} does not match current replicated state root {current_state_root}",
                chain_tip.state_root
            ),
        ));
    }
    let ordered_batches = store.read_ordered_batches()?;
    let receipts = store.read_receipts()?;
    if chain_tip.ordered_batch_count != ordered_batches.len() as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "finalized checkpoint ordered-batch count {} does not match durable chain-tip count {}",
                ordered_batches.len(),
                chain_tip.ordered_batch_count
            ),
        ));
    }
    // The durable tip counter records raw receipt journal appends. Legacy
    // rejected-then-accepted retries intentionally collapse to one canonical
    // receipt in `read_receipts`, so the raw counter may be greater. It must
    // never be smaller than the canonical set.
    if chain_tip.receipt_count < receipts.len() as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "finalized checkpoint canonical receipt count {} exceeds durable chain-tip journal count {}",
                receipts.len(),
                chain_tip.receipt_count
            ),
        ));
    }
    if ordered_batches.last().map(String::as_str) != Some(checkpoint.header.batch_id.as_str()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "finalized checkpoint batch id does not match the last ordered batch",
        ));
    }
    if checkpoint.header.receipt_count != checkpoint.receipt_ids.len() as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "finalized checkpoint receipt count does not match its receipt id list",
        ));
    }
    validate_unique_receipt_ids(&checkpoint.receipt_ids, "finalized checkpoint")?;
    if store.transactional_storage_active()? {
        // read_receipts uses receipts_in_block_order, which looks up every
        // occurrence by (id, height). Only the final block's slice belongs
        // to this checkpoint, even if earlier blocks retried the same id.
        let start = receipts.len().saturating_sub(checkpoint.receipt_ids.len());
        if !receipts[start..]
            .iter()
            .map(|receipt| &receipt.tx_id)
            .eq(&checkpoint.receipt_ids)
        {
            return Err(invalid_data(
                "finalized checkpoint receipt ids do not match the tip",
            ));
        }
    } else {
        // Legacy journals have no height key and canonicalize retries.
        let mut counts = HashMap::<&str, usize>::new();
        for receipt in &receipts {
            *counts.entry(&receipt.tx_id).or_default() += 1;
        }
        for receipt_id in &checkpoint.receipt_ids {
            if counts.get(receipt_id.as_str()) != Some(&1) {
                return Err(invalid_data(format!(
                    "finalized checkpoint references missing or duplicate receipt `{receipt_id}`"
                )));
            }
        }
    }

    let archive = store.read_batch_archive()?;
    let archive_entry = archive
        .find(&checkpoint.header.batch_kind, &checkpoint.header.batch_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "finalized checkpoint payload is absent from the batch archive",
            )
        })?;
    let payload_hash = batch_archive_payload_hash(
        &genesis,
        &archive_entry.batch_kind,
        &archive_entry.batch_id,
        &archive_entry.payload_json,
    )?;
    if archive_entry.payload_hash != payload_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "finalized checkpoint archived payload hash mismatch",
        ));
    }
    let governance = store.read_governance()?;
    if checkpoint.header.batch_kind == "shielded"
        && governance.pq_quota_active_at(
            &genesis.chain_id,
            &genesis_hash(&genesis),
            genesis.protocol_version,
            checkpoint.header.height,
        )
    {
        block_replay_wallet::verify_archived_payload_with_state(
            &genesis,
            checkpoint,
            archive_entry,
            &governance,
            &store.read_shielded()?,
        )?;
    } else {
        verify_archived_payload(&genesis, checkpoint, archive_entry)?;
    }

    let next_height = checkpoint
        .header
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let (next_governance, live_validator_registry) =
        validator_set_state_for_block(&store, &genesis, next_height)?;
    validate_validator_registry_for_validators(
        &live_validator_registry,
        &active_validator_ids(&next_governance)?,
    )?;
    let (validator_ids, validator_registry) = if genesis.compact_votes_at(checkpoint.header.height)
    {
        consensus_artifacts::vote_registry_at(
            &genesis,
            &governance,
            &live_validator_registry,
            checkpoint.header.height,
        )?
    } else {
        (
            active_validator_ids(&governance)?,
            validator_registry_for_committed_block(
                &live_validator_registry,
                &governance,
                checkpoint.header.height,
            )?,
        )
    };
    validate_validator_registry_for_validators(&validator_registry, &validator_ids)?;
    verify_block_certificate_evidence(&genesis, checkpoint, &validator_registry, &validator_ids)?;
    let committee_epoch = 1u64
        .checked_add(
            governance
                .validator_registry_updates
                .iter()
                .filter(|update| update.activation_height < checkpoint.header.height)
                .count() as u64,
        )
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "finalized checkpoint committee epoch overflow",
            )
        })?;
    let (validators, committee_epoch) = consensus_artifacts::validator_set_for_height(
        &genesis,
        &governance,
        &validator_registry,
        &validator_ids,
        checkpoint.header.height,
        committee_epoch,
    )?;
    let domain = postfiat_ordering_fast::consensus_v2_domain(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        committee_epoch,
        &validators,
    );
    let commit = checkpoint
        .header
        .consensus_v2_commit
        .as_ref()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "activated finalized checkpoint is missing its consensus v2 commit",
            )
        })?;
    let committed = postfiat_ordering_fast::verify_consensus_v2_commit(
        &domain,
        &validators,
        commit,
        &postfiat_ordering_fast::ConsensusV2QcGraph::default(),
        postfiat_types::consensus_v2_timeout_qc_merge_activation_height(&genesis, &governance),
    )
    .map_err(invalid_data)?;
    let expected_parent =
        if checkpoint.header.height == 1 && checkpoint.header.parent_hash == "genesis" {
            consensus_v2_genesis_parent_id(&domain).map_err(invalid_data)?
        } else {
            checkpoint.header.parent_hash.clone()
        };
    if committed.height != checkpoint.header.height
        || committed.parent_block_id != expected_parent
        || committed.payload_hash
            != crate::consensus_v2_finality::finality_payload_commitment(
                &genesis,
                &payload_hash,
                &checkpoint.receipt_ids,
                &checkpoint.fastpay_pre_state_effects,
            )?
        || committed.state_root != checkpoint.header.state_root
        || committed.block_id != checkpoint.header.block_hash
        || commit.proposal.proposer != checkpoint.header.proposer
        || commit.proposal.round.view != checkpoint.header.view
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "consensus v2 finality certificate does not bind the exact checkpoint block and state",
        ));
    }

    if !checkpoint_header_roots_match(
        genesis.validator_profile.is_some(),
        &committed,
        &checkpoint.header,
    ) {
        let message = if genesis.validator_profile.is_some() {
            "finalized checkpoint header commitment mismatch"
        } else {
            "consensus v2 finality certificate does not bind the exact checkpoint block and state"
        };
        return Err(io::Error::new(io::ErrorKind::InvalidData, message));
    }

    Ok(FinalizedCheckpointVerificationReport {
        schema: "postfiat.finalized_checkpoint_verification.v1".to_string(),
        verified: true,
        verification_basis: "consensus-v2-finalized-checkpoint".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        consensus_v2_activation_height: activation_height,
        checkpoint_height: checkpoint.header.height,
        checkpoint_block_hash: checkpoint.header.block_hash.clone(),
        checkpoint_state_root: checkpoint.header.state_root.clone(),
        certificate_id: checkpoint.header.certificate_id.clone(),
        committee_epoch,
        validator_count: validator_ids.len(),
        quorum: checkpoint.header.certificate.quorum,
    })
}

fn verify_snapshot_source(data_dir: &Path, basis: SnapshotVerificationBasis) -> io::Result<()> {
    match basis {
        SnapshotVerificationBasis::FullHistory => {
            verify_governance(NodeOptions {
                data_dir: data_dir.to_path_buf(),
            })
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("snapshot governance verification failed: {error}"),
                )
            })?;
            verify_blocks(NodeOptions {
                data_dir: data_dir.to_path_buf(),
            })
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("snapshot block verification failed: {error}"),
                )
            })?;
        }
        SnapshotVerificationBasis::FinalizedCheckpoint => {
            verify_finalized_checkpoint(NodeOptions {
                data_dir: data_dir.to_path_buf(),
            })
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("snapshot finalized-checkpoint verification failed: {error}"),
                )
            })?;
        }
    }
    verify_bridge(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("snapshot bridge verification failed: {error}"),
        )
    })?;
    verify_shielded(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("snapshot shielded verification failed: {error}"),
        )
    })?;
    verify_mempool(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("snapshot mempool verification failed: {error}"),
        )
    })?;
    Ok(())
}

fn export_snapshot_with_basis(
    options: SnapshotExportOptions,
    basis: SnapshotVerificationBasis,
) -> io::Result<SnapshotManifest> {
    let dest = &options.snapshot_dir;
    if NodeStore::try_new(&options.data_dir)?
        .read_genesis()?
        .ledger_engine_activation_height
        .is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "use engine-checkpoint-export for this genesis",
        ));
    }
    if dest.join(".integrity.key").try_exists()?
        || (dest.join(GENESIS_FILE).try_exists()?
            && !dest.join(SNAPSHOT_MANIFEST_FILE).try_exists()?)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "snapshot export destination contains node state",
        ));
    }
    let report = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })?;
    verify_snapshot_source(&options.data_dir, basis)?;
    let snapshot_dir = options.snapshot_dir;
    std::fs::create_dir_all(&snapshot_dir)?;
    let store = NodeStore::new(&options.data_dir);

    let mut files = Vec::new();
    for &file_name in SNAPSHOT_FILES {
        let bytes =
            snapshot_file_bytes(&store, &options.data_dir, &snapshot_dir, file_name, basis)?;
        atomic_write(snapshot_dir.join(file_name), &bytes)?;
        files.push(SnapshotFile {
            name: (*file_name).to_string(),
            bytes: bytes.len() as u64,
            hash_hex: hash_hex("postfiat.snapshot.file.v1", &bytes),
        });
    }

    let manifest = SnapshotManifest {
        snapshot_version: SNAPSHOT_VERSION,
        chain_id: report.chain_id,
        genesis_hash: report.genesis_hash,
        protocol_version: report.protocol_version,
        node_id: report.node_id,
        state_root: report.state_root,
        block_height: report.block_height,
        block_tip_hash: report.block_tip_hash,
        exported_unix: unix_now(),
        files,
    };
    write_snapshot_manifest(&snapshot_dir.join(SNAPSHOT_MANIFEST_FILE), &manifest)?;
    Ok(manifest)
}

pub fn export_snapshot(options: SnapshotExportOptions) -> io::Result<SnapshotManifest> {
    export_snapshot_with_basis(options, SnapshotVerificationBasis::FullHistory)
}

pub fn export_snapshot_from_finalized_checkpoint(
    options: SnapshotExportOptions,
) -> io::Result<SnapshotManifest> {
    export_snapshot_with_basis(options, SnapshotVerificationBasis::FinalizedCheckpoint)
}

fn signed_snapshot_manifest_payload(signed: &SignedSnapshotManifest) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&(
        signed.schema.as_str(),
        signed.publisher.as_str(),
        signed.algorithm_id.as_str(),
        signed.public_key_hex.as_str(),
        signed.source_build_git_revision.as_str(),
        signed.source_build_profile.as_str(),
        signed.last_certificate_id.as_deref(),
        signed.mempool_policy.as_str(),
        signed.signer_material_included,
        &signed.manifest,
    ))
    .map_err(invalid_data)
}

fn verify_signed_snapshot_manifest(
    signed: &SignedSnapshotManifest,
    trusted: &SnapshotPublisherPublicKey,
) -> io::Result<()> {
    if signed.schema != SIGNED_SNAPSHOT_MANIFEST_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported signed snapshot schema `{}`", signed.schema),
        ));
    }
    if trusted.schema != SNAPSHOT_PUBLISHER_PUBLIC_KEY_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported snapshot publisher key schema `{}`",
                trusted.schema
            ),
        ));
    }
    if signed.publisher != trusted.publisher
        || signed.algorithm_id != trusted.algorithm_id
        || signed.public_key_hex != trusted.public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "signed snapshot publisher does not match trusted publisher key",
        ));
    }
    if signed.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported signed snapshot algorithm `{}`",
                signed.algorithm_id
            ),
        ));
    }
    if signed.signer_material_included
        || signed.mempool_policy != "preserve-verified-empty-or-pending"
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "signed snapshot signer isolation or mempool policy is invalid",
        ));
    }
    let public_key = hex_to_bytes(&signed.public_key_hex).map_err(invalid_data)?;
    let signature = hex_to_bytes(&signed.signature_hex).map_err(invalid_data)?;
    let payload = signed_snapshot_manifest_payload(signed)?;
    if !ml_dsa_65_verify_with_context(
        &public_key,
        &payload,
        &signature,
        SNAPSHOT_MANIFEST_SIGNATURE_CONTEXT,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage_snapshot_integrity_failure: signed snapshot manifest signature verification failed",
        ));
    }
    Ok(())
}

pub fn export_snapshot_publisher_public_key(
    options: SnapshotPublisherKeyExportOptions,
) -> io::Result<SnapshotPublisherPublicKey> {
    let key = read_key_file(&options.publisher_key_file)?;
    let public = SnapshotPublisherPublicKey {
        schema: SNAPSHOT_PUBLISHER_PUBLIC_KEY_SCHEMA.to_string(),
        publisher: key.address,
        algorithm_id: key.algorithm_id,
        public_key_hex: key.public_key_hex,
    };
    let json = serde_json::to_string_pretty(&public).map_err(invalid_data)?;
    atomic_write(&options.public_key_file, format!("{json}\n"))?;
    Ok(public)
}

pub fn export_signed_snapshot(
    options: SignedSnapshotExportOptions,
) -> io::Result<SignedSnapshotManifest> {
    export_signed_snapshot_with_basis(options, SnapshotVerificationBasis::FullHistory)
}

fn export_signed_snapshot_with_basis(
    options: SignedSnapshotExportOptions,
    basis: SnapshotVerificationBasis,
) -> io::Result<SignedSnapshotManifest> {
    let publisher_key = read_key_file(&options.publisher_key_file)?;
    let source_status = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })?;
    let blocks = NodeStore::new(&options.data_dir).read_blocks()?;
    let last_certificate_id = blocks
        .blocks
        .last()
        .map(|block| block.header.certificate_id.clone());
    let manifest = export_snapshot_with_basis(
        SnapshotExportOptions {
            data_dir: options.data_dir,
            snapshot_dir: options.snapshot_dir.clone(),
        },
        basis,
    )?;
    let mut signed = SignedSnapshotManifest {
        schema: SIGNED_SNAPSHOT_MANIFEST_SCHEMA.to_string(),
        publisher: publisher_key.address,
        algorithm_id: publisher_key.algorithm_id,
        public_key_hex: publisher_key.public_key_hex,
        source_build_git_revision: source_status.build_git_revision,
        source_build_profile: source_status.build_profile,
        last_certificate_id,
        mempool_policy: "preserve-verified-empty-or-pending".to_string(),
        signer_material_included: false,
        manifest,
        signature_hex: String::new(),
    };
    let private_key =
        Zeroizing::new(hex_to_bytes(&publisher_key.private_key_hex).map_err(invalid_data)?);
    let payload = signed_snapshot_manifest_payload(&signed)?;
    let signature =
        ml_dsa_65_sign_with_context(&private_key, &payload, SNAPSHOT_MANIFEST_SIGNATURE_CONTEXT)
            .map_err(invalid_data)?;
    signed.signature_hex = bytes_to_hex(&signature);
    let trusted_self = SnapshotPublisherPublicKey {
        schema: SNAPSHOT_PUBLISHER_PUBLIC_KEY_SCHEMA.to_string(),
        publisher: signed.publisher.clone(),
        algorithm_id: signed.algorithm_id.clone(),
        public_key_hex: signed.public_key_hex.clone(),
    };
    verify_signed_snapshot_manifest(&signed, &trusted_self)?;
    let json = serde_json::to_string_pretty(&signed).map_err(invalid_data)?;
    atomic_write(
        options.snapshot_dir.join(SIGNED_SNAPSHOT_MANIFEST_FILE),
        format!("{json}\n"),
    )?;
    Ok(signed)
}

pub fn export_signed_snapshot_from_finalized_checkpoint(
    options: SignedSnapshotExportOptions,
) -> io::Result<SignedSnapshotManifest> {
    export_signed_snapshot_with_basis(options, SnapshotVerificationBasis::FinalizedCheckpoint)
}

pub fn import_signed_snapshot(options: SignedSnapshotImportOptions) -> io::Result<StatusReport> {
    import_signed_snapshot_with_basis(options, SnapshotVerificationBasis::FullHistory)
}

fn import_signed_snapshot_with_basis(
    options: SignedSnapshotImportOptions,
    basis: SnapshotVerificationBasis,
) -> io::Result<StatusReport> {
    let signed: SignedSnapshotManifest = read_json_file(
        &options.snapshot_dir.join(SIGNED_SNAPSHOT_MANIFEST_FILE),
        "signed snapshot manifest",
    )?;
    let trusted: SnapshotPublisherPublicKey = read_json_file(
        &options.trusted_publisher_key_file,
        "trusted snapshot publisher key",
    )?;
    verify_signed_snapshot_manifest(&signed, &trusted)?;
    let unsigned = read_snapshot_manifest(&options.snapshot_dir.join(SNAPSHOT_MANIFEST_FILE))?;
    if unsigned != signed.manifest {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsigned snapshot manifest does not match signed manifest",
        ));
    }
    import_snapshot_with_basis(
        SnapshotImportOptions {
            data_dir: options.data_dir,
            snapshot_dir: options.snapshot_dir,
            node_id: options.node_id,
        },
        basis,
        unsigned,
    )
}

pub fn import_signed_snapshot_from_finalized_checkpoint(
    options: SignedSnapshotImportOptions,
) -> io::Result<StatusReport> {
    import_signed_snapshot_with_basis(options, SnapshotVerificationBasis::FinalizedCheckpoint)
}

#[cfg(unix)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DeploymentFileStatIdentity {
    len: u64,
    dev: u64,
    ino: u64,
    mtime_sec: i64,
    mtime_nsec: i64,
    ctime_sec: i64,
    ctime_nsec: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DeploymentFileStatStamp {
    #[cfg(unix)]
    canonical_path: PathBuf,
    #[cfg(unix)]
    identity: DeploymentFileStatIdentity,
}

#[cfg(unix)]
pub(super) fn deployment_file_identity_from_meta(
    meta: &std::fs::Metadata,
) -> DeploymentFileStatIdentity {
    use std::os::unix::fs::MetadataExt as _;

    DeploymentFileStatIdentity {
        len: meta.len(),
        dev: meta.dev(),
        ino: meta.ino(),
        mtime_sec: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        ctime_sec: meta.ctime(),
        ctime_nsec: meta.ctime_nsec(),
    }
}

#[cfg(unix)]
pub(super) fn verify_open_handle_stamp(
    path: &Path,
    meta_before: &std::fs::Metadata,
    meta_after: &std::fs::Metadata,
) -> Option<DeploymentFileStatStamp> {
    let id_before = deployment_file_identity_from_meta(meta_before);
    let id_after = deployment_file_identity_from_meta(meta_after);
    if id_before != id_after {
        return None;
    }
    let path_meta = std::fs::metadata(path).ok()?;
    if deployment_file_identity_from_meta(&path_meta) != id_after {
        return None;
    }
    let canonical_path = std::fs::canonicalize(path).ok()?;
    let canon_meta = std::fs::metadata(&canonical_path).ok()?;
    if deployment_file_identity_from_meta(&canon_meta) != id_after {
        return None;
    }
    Some(DeploymentFileStatStamp {
        canonical_path,
        identity: id_after,
    })
}

pub(super) fn read_deployment_file_stamp(path: &Path) -> Option<DeploymentFileStatStamp> {
    #[cfg(unix)]
    {
        let meta = std::fs::metadata(path).ok()?;
        let canonical_path = std::fs::canonicalize(path).ok()?;
        let canon_meta = std::fs::metadata(&canonical_path).ok()?;
        let id = deployment_file_identity_from_meta(&meta);
        if deployment_file_identity_from_meta(&canon_meta) != id {
            return None;
        }
        Some(DeploymentFileStatStamp {
            canonical_path,
            identity: id,
        })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

pub(super) fn read_file_bytes_with_verified_stamp(
    path: &Path,
    label: &str,
    max_bytes: Option<u64>,
) -> io::Result<(Vec<u8>, Option<DeploymentFileStatStamp>)> {
    use std::io::Read as _;

    for attempt in 0..2 {
        let mut file = std::fs::File::open(path).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{label} `{}` read failed: {error}", path.display()),
            )
        })?;
        let meta_before = file.metadata().map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{label} `{}` read failed: {error}", path.display()),
            )
        })?;
        if let Some(limit) = max_bytes {
            if meta_before.len() > limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{label} `{}` exceeds {limit} bytes", path.display()),
                ));
            }
        }
        let mut bytes = Vec::new();
        let read_result = match max_bytes {
            Some(limit) => (&mut file)
                .take(limit.saturating_add(1))
                .read_to_end(&mut bytes),
            None => file.read_to_end(&mut bytes),
        };
        read_result.map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{label} `{}` read failed: {error}", path.display()),
            )
        })?;
        if let Some(limit) = max_bytes {
            if bytes.len() as u64 > limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{label} `{}` exceeds {limit} bytes", path.display()),
                ));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = attempt;
            return Ok((bytes, None));
        }
        #[cfg(unix)]
        {
            let meta_after = file.metadata().map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("{label} `{}` read failed: {error}", path.display()),
                )
            })?;
            if let Some(stamp) = verify_open_handle_stamp(path, &meta_before, &meta_after) {
                return Ok((bytes, Some(stamp)));
            }
            if attempt == 0 {
                continue;
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{label} `{}` changed concurrently during read",
                    path.display()
                ),
            ));
        }
    }
    unreachable!("loop returns on attempt 0 or 1")
}

pub(super) fn sha256_file_hex_with_verified_stamp(
    path: &Path,
    label: &str,
) -> io::Result<(String, Option<DeploymentFileStatStamp>)> {
    use std::io::Read as _;

    for attempt in 0..2 {
        let mut file = std::fs::File::open(path).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{label} `{}` read failed: {error}", path.display()),
            )
        })?;
        #[cfg(unix)]
        let meta_before = file.metadata().map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("{label} `{}` read failed: {error}", path.display()),
            )
        })?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 65_536];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(bytes_read) => Sha2Digest::update(&mut hasher, &buffer[..bytes_read]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(io::Error::new(
                        error.kind(),
                        format!("{label} `{}` read failed: {error}", path.display()),
                    ));
                }
            }
        }
        let digest = bytes_to_hex(&hasher.finalize());
        #[cfg(not(unix))]
        {
            let _ = attempt;
            return Ok((digest, None));
        }
        #[cfg(unix)]
        {
            let meta_after = file.metadata().map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("{label} `{}` read failed: {error}", path.display()),
                )
            })?;
            if let Some(stamp) = verify_open_handle_stamp(path, &meta_before, &meta_after) {
                return Ok((digest, Some(stamp)));
            }
            if attempt == 0 {
                continue;
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{label} `{}` changed concurrently during read",
                    path.display()
                ),
            ));
        }
    }
    unreachable!("loop returns on attempt 0 or 1")
}

pub(super) fn sha256_file_hex(path: &Path, label: &str) -> io::Result<String> {
    sha256_file_hex_with_verified_stamp(path, label).map(|(digest, _)| digest)
}

pub(super) fn validate_deployment_identifier(value: &str, label: &str) -> io::Result<()> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("deployment {label} is not a canonical identifier"),
        ));
    }
    Ok(())
}

fn validate_deployment_sha256(hash: &str, label: &str) -> io::Result<()> {
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("deployment manifest {label} sha256 is invalid"),
        ));
    }
    Ok(())
}

fn validate_deployment_validator_bindings(
    bindings: &[DeploymentValidatorBinding],
    expected_validator_ids: Option<&[String]>,
) -> io::Result<()> {
    if bindings.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment manifest contains no validator bindings",
        ));
    }
    let binding_ids = bindings
        .iter()
        .map(|binding| binding.validator_id.clone())
        .collect::<Vec<_>>();
    if binding_ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment validator bindings are not strictly sorted by validator_id",
        ));
    }
    if let Some(expected) = expected_validator_ids {
        if binding_ids != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "deployment validator bindings do not exactly match topology validators",
            ));
        }
    }
    for binding in bindings {
        validate_deployment_identifier(&binding.validator_id, "validator_id")?;
        if binding.services.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "deployment validator binding `{}` has no service artifacts",
                    binding.validator_id
                ),
            ));
        }
        let service_ids = binding
            .services
            .iter()
            .map(|service| service.service_id.clone())
            .collect::<Vec<_>>();
        if service_ids.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "deployment services for validator `{}` are not strictly sorted",
                    binding.validator_id
                ),
            ));
        }
        // Key-file validators bind their two node units; a validator with a
        // separate signer binds the signer unit as well.
        let ids = service_ids.iter().map(String::as_str).collect::<Vec<_>>();
        if ids != ["rpc", "transport"] && ids != ["rpc", "signer", "transport"] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "deployment validator binding `{}` must include exactly rpc and transport services, and a signer service with a separate signer",
                    binding.validator_id
                ),
            ));
        }
        for service in &binding.services {
            validate_deployment_identifier(&service.service_id, "service_id")?;
            validate_deployment_sha256(&service.service_unit_sha256, "service unit")?;
            validate_deployment_sha256(&service.environment_sha256, "environment")?;
        }
    }
    Ok(())
}

pub(super) fn read_deployment_validator_bindings_file(
    path: &Path,
) -> io::Result<Vec<DeploymentValidatorBinding>> {
    read_deployment_validator_bindings_file_with_stamps(path).map(|(bindings, _)| bindings)
}

/// Each file read for a bindings document, with the stat stamp it was verified against.
pub(super) type DeploymentFileStamps = Vec<(PathBuf, Option<DeploymentFileStatStamp>)>;

pub(super) fn read_deployment_validator_bindings_file_with_stamps(
    path: &Path,
) -> io::Result<(Vec<DeploymentValidatorBinding>, DeploymentFileStamps)> {
    let (raw_bytes, bindings_stamp) = read_file_bytes_with_verified_stamp(
        path,
        "deployment validator bindings",
        Some(MAX_LOCAL_JSON_FILE_BYTES),
    )?;
    let input: DeploymentValidatorBindingsFile =
        serde_json::from_slice(&raw_bytes).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "failed to parse deployment validator bindings `{}`: {error}",
                    path.display()
                ),
            )
        })?;
    if input.schema != DEPLOYMENT_VALIDATOR_BINDINGS_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported deployment validator bindings schema `{}`",
                input.schema
            ),
        ));
    }
    let mut tracked_stamps = vec![(path.to_path_buf(), bindings_stamp)];
    let mut bindings = Vec::with_capacity(input.validators.len());
    for validator in input.validators {
        validate_deployment_identifier(&validator.validator_id, "validator_id")?;
        let mut services = Vec::with_capacity(validator.services.len());
        for service in validator.services {
            validate_deployment_identifier(&service.service_id, "service_id")?;
            if !service.service_unit_file.is_absolute() || !service.environment_file.is_absolute() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "deployment validator service paths must be absolute",
                ));
            }
            let (service_unit_sha256, unit_stamp) = sha256_file_hex_with_verified_stamp(
                &service.service_unit_file,
                "deployment validator service unit",
            )?;
            tracked_stamps.push((service.service_unit_file, unit_stamp));
            let (environment_sha256, env_stamp) = sha256_file_hex_with_verified_stamp(
                &service.environment_file,
                "deployment validator environment",
            )?;
            tracked_stamps.push((service.environment_file, env_stamp));
            services.push(DeploymentServiceArtifact {
                service_id: service.service_id,
                service_unit_sha256,
                environment_sha256,
            });
        }
        bindings.push(DeploymentValidatorBinding {
            validator_id: validator.validator_id,
            services,
        });
    }
    validate_deployment_validator_bindings(&bindings, None)?;
    Ok((bindings, tracked_stamps))
}

fn deployment_manifest_payload(manifest: &DeploymentManifest) -> io::Result<Vec<u8>> {
    let mut unsigned = manifest.clone();
    unsigned.signature_hex.clear();
    serde_json::to_vec(&unsigned).map_err(invalid_data)
}

fn deployment_publisher_public_key(
    key: &DeploymentPublisherPrivateKey,
) -> DeploymentPublisherPublicKey {
    DeploymentPublisherPublicKey {
        schema: DEPLOYMENT_PUBLISHER_PUBLIC_KEY_SCHEMA.to_string(),
        publisher: key.publisher.clone(),
        algorithm_id: key.algorithm_id.clone(),
        public_key_hex: key.public_key_hex.clone(),
    }
}

fn validate_deployment_publisher_private_key(
    key: &DeploymentPublisherPrivateKey,
) -> io::Result<()> {
    if key.schema != DEPLOYMENT_PUBLISHER_PRIVATE_KEY_SCHEMA
        || key.purpose != DEPLOYMENT_PUBLISHER_KEY_PURPOSE
        || key.algorithm_id != ML_DSA_65_ALGORITHM
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment publisher key has an unsupported schema, purpose, or algorithm",
        ));
    }
    let public_key = hex_to_bytes(&key.public_key_hex).map_err(invalid_data)?;
    ml_dsa_65_validate_public_key(&public_key).map_err(invalid_data)?;
    if key.publisher != address_from_public_key(&public_key) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment publisher key publisher does not match public key",
        ));
    }
    let private_key = Zeroizing::new(hex_to_bytes(&key.private_key_hex).map_err(invalid_data)?);
    let signature = ml_dsa_65_sign_with_context(
        &private_key,
        DEPLOYMENT_PUBLISHER_KEY_SELF_CHECK_CONTEXT,
        DEPLOYMENT_PUBLISHER_KEY_SELF_CHECK_CONTEXT,
    )
    .map_err(invalid_data)?;
    if !ml_dsa_65_verify_with_context(
        &public_key,
        DEPLOYMENT_PUBLISHER_KEY_SELF_CHECK_CONTEXT,
        &signature,
        DEPLOYMENT_PUBLISHER_KEY_SELF_CHECK_CONTEXT,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment publisher private key does not match public key",
        ));
    }
    Ok(())
}

pub(super) fn read_deployment_publisher_private_key(
    path: &Path,
) -> io::Result<DeploymentPublisherPrivateKey> {
    validate_private_file_permissions(path, "deployment publisher key")?;
    let key: DeploymentPublisherPrivateKey = read_json_file(path, "deployment publisher key")?;
    validate_deployment_publisher_private_key(&key)?;
    Ok(key)
}

fn write_new_deployment_publisher_private_key(path: &Path, contents: &[u8]) -> io::Result<()> {
    {
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;

            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?
        };
        #[cfg(not(unix))]
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        use std::io::Write;

        file.write_all(contents)?;
        file.sync_all()?;
    }
    set_private_file_permissions(path)?;
    #[cfg(unix)]
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

pub fn create_deployment_publisher_private_key(
    options: DeploymentPublisherKeyCreateOptions,
) -> io::Result<DeploymentPublisherPublicKey> {
    if options.publisher_key_file.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "deployment publisher key `{}` already exists",
                options.publisher_key_file.display()
            ),
        ));
    }
    let parent = options.publisher_key_file.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment publisher key path has no parent directory",
        )
    })?;
    if !parent.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "deployment publisher key directory `{}` does not exist",
                parent.display()
            ),
        ));
    }
    let key_pair = ml_dsa_65_keygen().map_err(invalid_data)?;
    let key = DeploymentPublisherPrivateKey {
        schema: DEPLOYMENT_PUBLISHER_PRIVATE_KEY_SCHEMA.to_string(),
        purpose: DEPLOYMENT_PUBLISHER_KEY_PURPOSE.to_string(),
        publisher: address_from_public_key(&key_pair.public_key),
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: bytes_to_hex(&key_pair.public_key),
        private_key_hex: bytes_to_hex(&key_pair.private_key),
    };
    validate_deployment_publisher_private_key(&key)?;
    let json = serde_json::to_string_pretty(&key).map_err(invalid_data)?;
    write_new_deployment_publisher_private_key(
        &options.publisher_key_file,
        format!("{json}\n").as_bytes(),
    )?;
    Ok(deployment_publisher_public_key(&key))
}

fn deployment_staged_root_path(rootfs: &Path, target: &Path) -> io::Result<PathBuf> {
    let relative = target.strip_prefix("/").map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment staged target path must be absolute",
        )
    })?;
    Ok(rootfs.join(relative))
}

fn deployment_stage_write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let json = serde_json::to_string_pretty(value).map_err(invalid_data)?;
    write_public_deployment_artifact(path, format!("{json}\n"))
}

#[cfg(unix)]
fn set_public_deployment_artifact_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(0o644);
    std::fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn set_public_deployment_artifact_permissions(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn write_public_deployment_artifact(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    atomic_write(path, contents)?;
    set_public_deployment_artifact_permissions(path)
}

#[cfg(unix)]
fn normalize_deployment_rootfs_permissions(rootfs: &Path, binary: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fn normalize(directory: &Path, binary: &Path) -> io::Result<()> {
        let mut directory_permissions = std::fs::metadata(directory)?.permissions();
        directory_permissions.set_mode(0o755);
        std::fs::set_permissions(directory, directory_permissions)?;
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                normalize(&path, binary)?;
                continue;
            }
            let mut permissions = entry.metadata()?.permissions();
            permissions.set_mode(if path == binary { 0o755 } else { 0o644 });
            std::fs::set_permissions(path, permissions)?;
        }
        Ok(())
    }

    normalize(rootfs, binary)
}

#[cfg(not(unix))]
fn normalize_deployment_rootfs_permissions(_rootfs: &Path, _binary: &Path) -> io::Result<()> {
    Ok(())
}

fn deployment_runtime_environment(
    release_config_dir: &Path,
    binary_path: &Path,
    validator_id: &str,
) -> String {
    format!(
        "POSTFIAT_DEPLOYMENT_MANIFEST={}\nPOSTFIAT_DEPLOYMENT_VALIDATOR_ID={}\nPOSTFIAT_DEPLOYMENT_VALIDATOR_BINDINGS_FILE={}/{}.bindings.json\nPOSTFIAT_DEPLOYMENT_BINARY={}\nPOSTFIAT_DEPLOYMENT_TOPOLOGY={}/topology.json\nPOSTFIAT_DEPLOYMENT_SWAP_CIRCUIT_METADATA={}/swap.metadata.json\nPOSTFIAT_DEPLOYMENT_PRIVATE_EGRESS_CIRCUIT_METADATA={}/private-egress.metadata.json\n",
        release_config_dir.join("deployment-manifest.json").display(),
        validator_id,
        release_config_dir.display(),
        validator_id,
        binary_path.display(),
        release_config_dir.display(),
        release_config_dir.display(),
        release_config_dir.display(),
    )
}

fn deployment_manifest_verify_command(
    release_config_dir: &Path,
    binary_path: &Path,
    validator_id: &str,
) -> String {
    format!(
        "{} deployment-manifest-verify --manifest-file {}/deployment-manifest.json --trusted-publisher-key-file {}/deployment.public.json --validator-id {} --validator-bindings-file {}/{}.bindings.json --runtime-binary-file {} --runtime-topology-file {}/topology.json --runtime-swap-circuit-metadata-file {}/swap.metadata.json --runtime-private-egress-circuit-metadata-file {}/private-egress.metadata.json",
        binary_path.display(),
        release_config_dir.display(),
        release_config_dir.display(),
        validator_id,
        release_config_dir.display(),
        validator_id,
        binary_path.display(),
        release_config_dir.display(),
        release_config_dir.display(),
        release_config_dir.display(),
    )
}

fn validate_private_deployment_bind_host(host: &str) -> io::Result<()> {
    let normalized = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    let private = normalized == "localhost"
        || normalized
            .parse::<std::net::IpAddr>()
            .map(|address| match address {
                std::net::IpAddr::V4(address) => {
                    address.is_loopback() || address.is_private() || address.is_link_local()
                }
                std::net::IpAddr::V6(address) => {
                    address.is_loopback()
                        || address.is_unique_local()
                        || address.is_unicast_link_local()
                }
            })
            .unwrap_or(false);
    if private {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("deployment bind host `{host}` is not loopback or a private-overlay IP address"),
    ))
}

fn deployment_transport_unit(
    release_config_dir: &Path,
    binary_path: &Path,
    data_dir: &Path,
    log_dir: &Path,
    validator_id: &str,
    bind_host: &str,
    signer_shape: DeploymentSignerShape,
) -> io::Result<String> {
    let unit = deployment_key_file_transport_unit(
        release_config_dir,
        binary_path,
        data_dir,
        log_dir,
        validator_id,
        bind_host,
    );
    if signer_shape == DeploymentSignerShape::KeyFile {
        return Ok(unit);
    }
    // As the rpc unit: the signer's socket instead of the key file and the
    // file-signer acknowledgement, the socket's group, the signer first. The
    // JSON-storage acknowledgement goes too: a validator on the transactional
    // store past its activation height passes the startup storage check
    // without it, and one that is not refuses to start
    // (`require_transactional_or_unsafe_devnet_json_storage`).
    let signer_unit = format!("postfiat-{validator_id}-signer.service");
    let two_user = unit
        .replacen(" --unsafe-devnet-json-storage", "", 1)
        .replacen(
            "\nAfter=network-online.target\n",
            &format!("\nAfter=network-online.target {signer_unit}\nRequires={signer_unit}\n"),
            1,
        )
        .replacen(
            "\nGroup=postfiat\n",
            &format!("\nGroup=postfiat\nSupplementaryGroups={DEPLOYMENT_SIGNER_CLIENTS_GROUP}\n"),
            1,
        )
        .replacen(" --unsafe-devnet-file-signer", "", 1)
        .replacen(
            &format!(
                "--key-file {}",
                data_dir.join("validator_keys.json").display()
            ),
            &format!(
                "--finality-signer-socket {}",
                deployment_signer_socket(validator_id).display()
            ),
            1,
        );
    require_signer_shape_unit(
        &two_user,
        &signer_unit,
        &[
            "--key-file",
            "--unsafe-devnet-file-signer",
            "--unsafe-devnet-json-storage",
        ],
    )?;
    Ok(two_user)
}

/// A generated signer-shape unit must name no key file and no unsafe
/// acknowledgement, and must require the signer unit; checked in every
/// build (a template change that breaks the replacement fails staging).
pub(crate) fn require_signer_shape_unit(
    unit: &str,
    signer_unit: &str,
    refused: &[&str],
) -> io::Result<()> {
    if let Some(flag) = refused.iter().find(|flag| unit.contains(*flag)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("generated signer-shape unit still carries `{flag}`"),
        ));
    }
    if !unit.contains(&format!("\nRequires={signer_unit}\n"))
        || !unit.contains("--finality-signer-socket ")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("generated signer-shape unit does not require {signer_unit} and its socket"),
        ));
    }
    Ok(())
}

fn deployment_key_file_transport_unit(
    release_config_dir: &Path,
    binary_path: &Path,
    data_dir: &Path,
    log_dir: &Path,
    validator_id: &str,
    bind_host: &str,
) -> String {
    let ready_file = data_dir.join("readiness/transport-validator.ready.json");
    format!(
        "[Unit]\nDescription=PostFiat L1 validator {validator_id}\nAfter=network-online.target\nWants=network-online.target\nStartLimitIntervalSec=300\nStartLimitBurst=5\n\n[Service]\nType=simple\nUser=postfiat\nGroup=postfiat\nEnvironmentFile={release_config_dir}/{validator_id}.transport.env\nExecStartPre=/usr/bin/rm -f {ready_file}\nExecStartPre={verify_command}\nExecStart={binary_path} transport-validator-node --unsafe-devnet-file-signer --unsafe-devnet-json-storage --data-dir {data_dir} --topology {release_config_dir}/topology.json --key-file {data_dir}/validator_keys.json --vote-dir {data_dir}/transport_votes --bind-host {bind_host} --max-connections 10000 --timeout-ms 90000 --heartbeat-ms 60000 --view-timeout-ms 120000 --max-view-timeout-ms 300000 --poll-ms 250 --round-timeout-ms 60000 --event-log {log_dir}/transport-validator-events.ndjson\nNoNewPrivileges=true\nPrivateTmp=true\nProtectSystem=strict\nProtectHome=true\nProtectControlGroups=true\nProtectKernelTunables=true\nProtectKernelModules=true\nProtectKernelLogs=true\nRestrictSUIDSGID=true\nLockPersonality=true\nRestrictRealtime=true\nSystemCallArchitectures=native\nCapabilityBoundingSet=\nAmbientCapabilities=\nReadWritePaths={data_dir} {log_dir}\nUMask=0077\nLimitNOFILE=65536\nLimitCORE=0\nTasksMax=4096\nKillMode=control-group\nRestart=on-failure\nRestartSec=5\nTimeoutStopSec=30\nStandardOutput=append:{log_dir}/stdout.log\nStandardError=append:{log_dir}/stderr.log\n\n[Install]\nWantedBy=multi-user.target\n",
        release_config_dir = release_config_dir.display(),
        ready_file = ready_file.display(),
        verify_command = deployment_manifest_verify_command(
            release_config_dir,
            binary_path,
            validator_id,
        ),
        binary_path = binary_path.display(),
        data_dir = data_dir.display(),
        log_dir = log_dir.display(),
        bind_host = bind_host,
    )
}

fn deployment_rpc_unit(
    release_config_dir: &Path,
    binary_path: &Path,
    data_dir: &Path,
    log_dir: &Path,
    validator_id: &str,
    rpc_port: u16,
    signer_shape: DeploymentSignerShape,
) -> io::Result<String> {
    let unit = deployment_key_file_rpc_unit(
        release_config_dir,
        binary_path,
        data_dir,
        log_dir,
        validator_id,
        rpc_port,
    );
    if signer_shape == DeploymentSignerShape::KeyFile {
        return Ok(unit);
    }
    // The same unit, signing through the signer's socket: no key-file flag,
    // no JSON-storage acknowledgement (as the transport unit), the socket's
    // group, and the signer started first.
    let key_file = data_dir.join("validator_keys.json");
    let key_file_flags = format!(
        "--finality-key-file {} --finality-proposal-key-file {}",
        key_file.display(),
        key_file.display()
    );
    let signer_unit = format!("postfiat-{validator_id}-signer.service");
    let two_user = unit
        .replacen(" --unsafe-devnet-json-storage", "", 1)
        .replacen(
            &format!(" postfiat-{validator_id}.service\n"),
            &format!(" postfiat-{validator_id}.service {signer_unit}\nRequires={signer_unit}\n"),
            1,
        )
        .replacen(
            "\nGroup=postfiat\n",
            &format!("\nGroup=postfiat\nSupplementaryGroups={DEPLOYMENT_SIGNER_CLIENTS_GROUP}\n"),
            1,
        )
        .replacen(
            &key_file_flags,
            &format!(
                "--finality-signer-socket {}",
                deployment_signer_socket(validator_id).display()
            ),
            1,
        );
    require_signer_shape_unit(
        &two_user,
        &signer_unit,
        &[
            "--finality-key-file",
            "--finality-proposal-key-file",
            "--unsafe-devnet-json-storage",
            "--unsafe-devnet-file-signer",
        ],
    )?;
    Ok(two_user)
}

/// The two-user shape's names (`docs/runbooks/public-rpc-operator-policy.md`,
/// "Two-user units").
const DEPLOYMENT_SIGNER_USER: &str = "postfiat-signer";
const DEPLOYMENT_SIGNER_CLIENTS_GROUP: &str = "postfiat-signer-clients";

/// `/run/postfiat-signer/<validator>/signer.sock`: each signer unit has its
/// own runtime directory, so two validators on one host never remove each
/// other's socket.
fn deployment_signer_socket(validator_id: &str) -> PathBuf {
    PathBuf::from("/run")
        .join(DEPLOYMENT_SIGNER_USER)
        .join(validator_id)
        .join("signer.sock")
}

/// `postfiat-<validator>-signer.service`: `validator-signer-serve` as its own
/// user, holding the key and the double-sign guard under
/// `/var/lib/postfiat-signer/<validator>`. One process serves both clients,
/// rpc-serve and transport-validator-node, which run as the same `postfiat`
/// user; that uid comes from the host's `/etc/postfiat/signer/<validator>.env`
/// (the only unbound file; the staged `<validator>.signer.env` is bound by
/// the manifest). `Type=notify`: the signer reports ready once its socket
/// accepts, so the node units it starts before never find it absent. The
/// guard is initialized once by the operator (`--initialize-state`, with the
/// node's consensus marks for a key that already signed), never by this
/// unit.
fn deployment_signer_unit(
    release_config_dir: &Path,
    binary_path: &Path,
    validator_id: &str,
    chain_id: &str,
    genesis_hash: &str,
) -> String {
    let verify_command =
        deployment_manifest_verify_command(release_config_dir, binary_path, validator_id);
    let state = PathBuf::from("/var/lib")
        .join(DEPLOYMENT_SIGNER_USER)
        .join(validator_id);
    format!(
        "[Unit]\nDescription=PostFiat L1 validator signer {validator_id}\nBefore=postfiat-{validator_id}.service postfiat-{validator_id}-rpc.service\nStartLimitIntervalSec=300\nStartLimitBurst=5\n\n[Service]\nType=notify\nNotifyAccess=main\nUser={DEPLOYMENT_SIGNER_USER}\nGroup={DEPLOYMENT_SIGNER_CLIENTS_GROUP}\nEnvironmentFile={release_config_dir}/{validator_id}.signer.env\nEnvironmentFile=/etc/postfiat/signer/{validator_id}.env\nExecStartPre={verify_command}\nExecStart={binary_path} validator-signer-serve --key-file {state}/validator_keys.json --link-key-file {state}/validator_link_keys.json --state-dir {state}/guard --chain-id {chain_id} --genesis-hash {genesis_hash} --socket {socket} --socket-group {DEPLOYMENT_SIGNER_CLIENTS_GROUP} --allow-peer-uid ${{POSTFIAT_SIGNER_ALLOW_PEER_UID}}\nRuntimeDirectory={DEPLOYMENT_SIGNER_USER}/{validator_id}\nRuntimeDirectoryMode=0750\nStateDirectory={DEPLOYMENT_SIGNER_USER}/{validator_id}\nStateDirectoryMode=0700\nNoNewPrivileges=true\nPrivateTmp=true\nProtectSystem=strict\nProtectHome=true\nProtectControlGroups=true\nProtectKernelTunables=true\nProtectKernelModules=true\nProtectKernelLogs=true\nRestrictSUIDSGID=true\nLockPersonality=true\nRestrictRealtime=true\nSystemCallArchitectures=native\nCapabilityBoundingSet=\nAmbientCapabilities=\nPrivateNetwork=true\nUMask=0077\nLimitCORE=0\nTasksMax=64\nKillMode=control-group\nRestart=on-failure\nRestartSec=5\nTimeoutStopSec=30\n\n[Install]\nWantedBy=multi-user.target\n",
        release_config_dir = release_config_dir.display(),
        binary_path = binary_path.display(),
        state = state.display(),
        socket = deployment_signer_socket(validator_id).display(),
    )
}

fn deployment_key_file_rpc_unit(
    release_config_dir: &Path,
    binary_path: &Path,
    data_dir: &Path,
    log_dir: &Path,
    validator_id: &str,
    rpc_port: u16,
) -> String {
    let ready_file = data_dir.join("readiness/rpc.ready.json");
    format!(
        "[Unit]\nDescription=PostFiat L1 RPC {validator_id}\nAfter=network-online.target postfiat-{validator_id}.service\nWants=network-online.target\nStartLimitIntervalSec=300\nStartLimitBurst=5\n\n[Service]\nType=simple\nUser=postfiat\nGroup=postfiat\nEnvironmentFile={release_config_dir}/{validator_id}.rpc.env\nExecStartPre=+/usr/bin/install -d -o postfiat -g postfiat -m 0700 {data_dir}/finality-artifacts\nExecStartPre=/usr/bin/rm -f {ready_file}\nExecStartPre={verify_command}\nExecStart={binary_path} rpc-serve --unsafe-devnet-json-storage --data-dir {data_dir} --spool-dir {data_dir}/runtime/rpc-spool --ready-file {ready_file} --bind-host 127.0.0.1 --port {rpc_port} --max-requests 100000 --timeout-ms 30000 --child-timeout-ms 30000 --event-log {log_dir}/rpc-events.ndjson --allow-owned-lane --allow-mempool-submit-finality --finality-topology {release_config_dir}/topology.json --finality-key-file {data_dir}/validator_keys.json --finality-proposal-key-file {data_dir}/validator_keys.json --finality-artifact-root {data_dir}/finality-artifacts --finality-timeout-ms 30000 --finality-send-retries 16 --finality-retry-backoff-ms 250 --finality-vote-phase-deadline-ms 20000 --finality-quorum-early-full-propagation --keep-alive\nNoNewPrivileges=true\nPrivateTmp=true\nProtectSystem=strict\nProtectHome=true\nProtectControlGroups=true\nProtectKernelTunables=true\nProtectKernelModules=true\nProtectKernelLogs=true\nRestrictSUIDSGID=true\nLockPersonality=true\nRestrictRealtime=true\nSystemCallArchitectures=native\nCapabilityBoundingSet=\nAmbientCapabilities=\nReadWritePaths={data_dir} {log_dir}\nUMask=0077\nLimitNOFILE=65536\nLimitCORE=0\nTasksMax=1024\nKillMode=control-group\nRestart=always\nRestartSec=1\nTimeoutStopSec=30\nStandardOutput=append:{log_dir}/rpc-stdout.log\nStandardError=append:{log_dir}/rpc-stderr.log\n\n[Install]\nWantedBy=multi-user.target\n",
        release_config_dir = release_config_dir.display(),
        ready_file = ready_file.display(),
        verify_command = deployment_manifest_verify_command(
            release_config_dir,
            binary_path,
            validator_id,
        ),
        binary_path = binary_path.display(),
        data_dir = data_dir.display(),
        log_dir = log_dir.display(),
    )
}

#[cfg(unix)]
fn deployment_stage_set_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn deployment_stage_set_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub fn stage_deployment_validator_units(
    options: DeploymentValidatorUnitsStageOptions,
) -> io::Result<DeploymentValidatorUnitsStageReport> {
    validate_deployment_identifier(&options.release_id, "release_id")?;
    if !options.output_dir.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment stage output directory must be absolute",
        ));
    }
    if options.output_dir.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "deployment stage output `{}` already exists",
                options.output_dir.display()
            ),
        ));
    }
    let parent = options.output_dir.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment stage output has no parent directory",
        )
    })?;
    if !parent.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "deployment stage output parent directory does not exist",
        ));
    }
    let topology: NetworkTopology =
        read_json_file(&options.topology_file, "deployment stage topology")?;
    // Any validator set a BFT chain can run: four or more (one fault
    // tolerated at four). The units are per validator; nothing below
    // depends on the count.
    if topology.peers.len() < 4 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "deployment stage needs at least four validators, the topology has {}",
                topology.peers.len()
            ),
        ));
    }
    let validator_ids = topology
        .peers
        .iter()
        .map(|peer| peer.node_id.clone())
        .collect::<Vec<_>>();
    if let Some(unknown) = options
        .key_file_validators
        .iter()
        .find(|id| !validator_ids.contains(id))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("--key-file-validators names `{unknown}`, which is not in the topology"),
        ));
    }
    if validator_ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment stage topology validators must be strictly sorted",
        ));
    }
    for peer in &topology.peers {
        validate_deployment_identifier(&peer.node_id, "validator_id")?;
        if peer.host.trim().is_empty() || peer.p2p_port == 0 || peer.rpc_port == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "deployment stage topology contains an incomplete peer",
            ));
        }
        validate_private_deployment_bind_host(&peer.host).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "deployment stage topology requires a private validator overlay for {}: {error}",
                    peer.node_id
                ),
            )
        })?;
    }

    std::fs::create_dir(&options.output_dir)?;
    let result = (|| -> io::Result<DeploymentValidatorUnitsStageReport> {
        let rootfs = options.output_dir.join("rootfs");
        let release_config_dir = PathBuf::from("/etc/postfiat/releases").join(&options.release_id);
        let binary_path = PathBuf::from("/opt/postfiat/releases")
            .join(&options.release_id)
            .join("postfiat-node");
        let topology_path = release_config_dir.join("topology.json");
        let swap_metadata_path = release_config_dir.join("swap.metadata.json");
        let private_egress_metadata_path = release_config_dir.join("private-egress.metadata.json");
        let staged_binary = deployment_staged_root_path(&rootfs, &binary_path)?;
        let staged_topology = deployment_staged_root_path(&rootfs, &topology_path)?;
        let staged_swap_metadata = deployment_staged_root_path(&rootfs, &swap_metadata_path)?;
        let staged_private_egress_metadata =
            deployment_staged_root_path(&rootfs, &private_egress_metadata_path)?;
        atomic_write(&staged_binary, std::fs::read(&options.binary_file)?)?;
        deployment_stage_set_executable(&staged_binary)?;
        write_public_deployment_artifact(&staged_topology, std::fs::read(&options.topology_file)?)?;
        write_public_deployment_artifact(
            &staged_swap_metadata,
            std::fs::read(&options.swap_circuit_metadata_file)?,
        )?;
        write_public_deployment_artifact(
            &staged_private_egress_metadata,
            std::fs::read(&options.private_egress_circuit_metadata_file)?,
        )?;

        let mut signing_entries = Vec::with_capacity(topology.peers.len());
        let mut rows = Vec::with_capacity(topology.peers.len());
        for peer in &topology.peers {
            let validator_id = &peer.node_id;
            // A validator named in `--key-file-validators` keeps its key-file
            // units until it moves to the signer.
            let signer_shape = if options.key_file_validators.contains(validator_id) {
                DeploymentSignerShape::KeyFile
            } else {
                options.signer_shape
            };
            let data_dir = PathBuf::from("/var/lib/postfiat").join(validator_id);
            let log_dir = PathBuf::from("/var/log/postfiat").join(validator_id);
            let rpc_unit_target = PathBuf::from(format!(
                "/etc/systemd/system/postfiat-{validator_id}-rpc.service"
            ));
            let transport_unit_target = PathBuf::from(format!(
                "/etc/systemd/system/postfiat-{validator_id}.service"
            ));
            let rpc_environment_target = release_config_dir.join(format!("{validator_id}.rpc.env"));
            let transport_environment_target =
                release_config_dir.join(format!("{validator_id}.transport.env"));
            let runtime_bindings_target =
                release_config_dir.join(format!("{validator_id}.bindings.json"));
            let rpc_unit = deployment_staged_root_path(&rootfs, &rpc_unit_target)?;
            let transport_unit = deployment_staged_root_path(&rootfs, &transport_unit_target)?;
            let rpc_environment = deployment_staged_root_path(&rootfs, &rpc_environment_target)?;
            let transport_environment =
                deployment_staged_root_path(&rootfs, &transport_environment_target)?;
            let runtime_bindings = deployment_staged_root_path(&rootfs, &runtime_bindings_target)?;

            let base_environment =
                deployment_runtime_environment(&release_config_dir, &binary_path, validator_id);
            write_public_deployment_artifact(
                &rpc_environment,
                format!(
                    "{base_environment}POSTFIAT_DEPLOYMENT_VERIFIED_RECORD={}/readiness/rpc.deployment-verified.json\n",
                    data_dir.display(),
                ),
            )?;
            write_public_deployment_artifact(
                &transport_environment,
                format!(
                    "{base_environment}POSTFIAT_DEPLOYMENT_VERIFIED_RECORD={}/readiness/transport.deployment-verified.json\nPOSTFIAT_VALIDATOR_SESSION_HELLO=v2\nPOSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session\nPOSTFIAT_PREWARM_SHIELDED_VERIFIER=1\nPOSTFIAT_PREWARM_ASSET_ORCHARD_SWAP_VERIFIER=1\nPOSTFIAT_PREWARM_ASSET_ORCHARD_PRIVATE_EGRESS_VERIFIER=1\nPOSTFIAT_TRANSPORT_VALIDATOR_READY_FILE={}/readiness/transport-validator.ready.json\nPOSTFIAT_TRANSPORT_BLOCK_VOTE_READY_FILE={}/readiness/transport-block-vote.ready.json\n",
                    data_dir.display(),
                    data_dir.display(),
                    data_dir.display(),
                ),
            )?;
            write_public_deployment_artifact(
                &rpc_unit,
                deployment_rpc_unit(
                    &release_config_dir,
                    &binary_path,
                    &data_dir,
                    &log_dir,
                    validator_id,
                    peer.rpc_port,
                    signer_shape,
                )?,
            )?;
            // The signer unit and its staged environment are bound by the
            // manifest like the node units; the host's
            // `/etc/postfiat/signer/<validator>.env` holds only the node
            // user's uid.
            let signer_unit_target = PathBuf::from(format!(
                "/etc/systemd/system/postfiat-{validator_id}-signer.service"
            ));
            let signer_environment_target =
                release_config_dir.join(format!("{validator_id}.signer.env"));
            let signer_files = match signer_shape {
                DeploymentSignerShape::KeyFile => None,
                DeploymentSignerShape::TwoUser => {
                    let file = deployment_staged_root_path(&rootfs, &signer_unit_target)?;
                    write_public_deployment_artifact(
                        &file,
                        deployment_signer_unit(
                            &release_config_dir,
                            &binary_path,
                            validator_id,
                            &topology.chain_id,
                            &topology.genesis_hash,
                        ),
                    )?;
                    let environment =
                        deployment_staged_root_path(&rootfs, &signer_environment_target)?;
                    write_public_deployment_artifact(&environment, base_environment.clone())?;
                    Some((file, environment))
                }
            };
            let signer_unit_file = signer_files.as_ref().map(|(unit, _)| unit.clone());
            write_public_deployment_artifact(
                &transport_unit,
                deployment_transport_unit(
                    &release_config_dir,
                    &binary_path,
                    &data_dir,
                    &log_dir,
                    validator_id,
                    &peer.host,
                    signer_shape,
                )?,
            )?;

            let mut runtime_services = vec![
                DeploymentServiceBindingFileEntry {
                    service_id: "rpc".to_string(),
                    service_unit_file: rpc_unit_target,
                    environment_file: rpc_environment_target,
                },
                DeploymentServiceBindingFileEntry {
                    service_id: "transport".to_string(),
                    service_unit_file: transport_unit_target,
                    environment_file: transport_environment_target,
                },
            ];
            let mut signing_services = vec![
                DeploymentServiceBindingFileEntry {
                    service_id: "rpc".to_string(),
                    service_unit_file: rpc_unit.clone(),
                    environment_file: rpc_environment.clone(),
                },
                DeploymentServiceBindingFileEntry {
                    service_id: "transport".to_string(),
                    service_unit_file: transport_unit.clone(),
                    environment_file: transport_environment.clone(),
                },
            ];
            if let Some((unit, environment)) = &signer_files {
                runtime_services.insert(
                    1,
                    DeploymentServiceBindingFileEntry {
                        service_id: "signer".to_string(),
                        service_unit_file: signer_unit_target,
                        environment_file: signer_environment_target,
                    },
                );
                signing_services.insert(
                    1,
                    DeploymentServiceBindingFileEntry {
                        service_id: "signer".to_string(),
                        service_unit_file: unit.clone(),
                        environment_file: environment.clone(),
                    },
                );
            }
            let runtime_binding = DeploymentValidatorBindingsFile {
                schema: DEPLOYMENT_VALIDATOR_BINDINGS_SCHEMA.to_string(),
                validators: vec![DeploymentValidatorBindingFileEntry {
                    validator_id: validator_id.clone(),
                    services: runtime_services,
                }],
            };
            deployment_stage_write_json(&runtime_bindings, &runtime_binding)?;
            signing_entries.push(DeploymentValidatorBindingFileEntry {
                validator_id: validator_id.clone(),
                services: signing_services,
            });
            rows.push(DeploymentValidatorUnitsStageRow {
                validator_id: validator_id.clone(),
                rpc_unit_file: rpc_unit,
                rpc_environment_file: rpc_environment,
                transport_unit_file: transport_unit,
                transport_environment_file: transport_environment,
                runtime_bindings_file: runtime_bindings,
                signer_unit_file,
            });
        }
        let signing_bindings_file = options.output_dir.join("validator-bindings.signing.json");
        deployment_stage_write_json(
            &signing_bindings_file,
            &DeploymentValidatorBindingsFile {
                schema: DEPLOYMENT_VALIDATOR_BINDINGS_SCHEMA.to_string(),
                validators: signing_entries,
            },
        )?;
        normalize_deployment_rootfs_permissions(&rootfs, &staged_binary)?;
        let report = DeploymentValidatorUnitsStageReport {
            schema: DEPLOYMENT_VALIDATOR_UNIT_STAGE_SCHEMA.to_string(),
            release_id: options.release_id,
            rootfs_dir: rootfs,
            binary_file: staged_binary,
            topology_file: staged_topology,
            swap_circuit_metadata_file: staged_swap_metadata,
            private_egress_circuit_metadata_file: staged_private_egress_metadata,
            signing_bindings_file,
            validators: rows,
        };
        deployment_stage_write_json(&options.output_dir.join("stage-report.json"), &report)?;
        Ok(report)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&options.output_dir);
    }
    result
}

fn verify_deployment_manifest_record(
    manifest: &DeploymentManifest,
    trusted: &DeploymentPublisherPublicKey,
    now_unix: u64,
) -> io::Result<()> {
    if manifest.schema != DEPLOYMENT_MANIFEST_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported deployment manifest schema `{}`",
                manifest.schema
            ),
        ));
    }
    if trusted.schema != DEPLOYMENT_PUBLISHER_PUBLIC_KEY_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported deployment publisher key schema `{}`",
                trusted.schema
            ),
        ));
    }
    if manifest.publisher != trusted.publisher
        || manifest.algorithm_id != trusted.algorithm_id
        || manifest.public_key_hex != trusted.public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment manifest publisher does not match trusted publisher key",
        ));
    }
    if manifest.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported deployment manifest algorithm `{}`",
                manifest.algorithm_id
            ),
        ));
    }
    if manifest.deployment_id.trim().is_empty()
        || manifest.chain_id.trim().is_empty()
        || manifest.genesis_hash.trim().is_empty()
        || manifest.git_revision.trim().is_empty()
        || manifest.build_profile.trim().is_empty()
        || manifest.rpc_schema.trim().is_empty()
        || manifest.build_features.is_empty()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment manifest contains an empty required identity field",
        ));
    }
    let mut canonical_features = manifest.build_features.clone();
    canonical_features.sort();
    canonical_features.dedup();
    if canonical_features != manifest.build_features
        || manifest.valid_from_unix > manifest.valid_until_unix
        || now_unix < manifest.valid_from_unix
        || now_unix > manifest.valid_until_unix
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment manifest is non-canonical, inactive, or expired",
        ));
    }
    for (label, hash) in [
        ("binary", &manifest.binary_sha256),
        ("service unit", &manifest.service_unit_sha256),
        ("environment", &manifest.environment_sha256),
        ("topology", &manifest.topology_sha256),
        (
            "swap circuit metadata",
            &manifest.swap_circuit_metadata_sha256,
        ),
        (
            "private-egress circuit metadata",
            &manifest.private_egress_circuit_metadata_sha256,
        ),
    ] {
        validate_deployment_sha256(hash, label)?;
    }
    validate_deployment_validator_bindings(&manifest.validator_bindings, None)?;
    let public_key = hex_to_bytes(&manifest.public_key_hex).map_err(invalid_data)?;
    let signature = hex_to_bytes(&manifest.signature_hex).map_err(invalid_data)?;
    let payload = deployment_manifest_payload(manifest)?;
    if !ml_dsa_65_verify_with_context(
        &public_key,
        &payload,
        &signature,
        DEPLOYMENT_MANIFEST_SIGNATURE_CONTEXT,
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment manifest signature verification failed",
        ));
    }
    Ok(())
}

pub fn export_deployment_publisher_public_key(
    options: DeploymentPublisherKeyExportOptions,
) -> io::Result<DeploymentPublisherPublicKey> {
    let key = read_deployment_publisher_private_key(&options.publisher_key_file)?;
    let public = deployment_publisher_public_key(&key);
    let json = serde_json::to_string_pretty(&public).map_err(invalid_data)?;
    write_public_deployment_artifact(&options.public_key_file, format!("{json}\n"))?;
    Ok(public)
}

pub fn create_deployment_manifest(
    options: DeploymentManifestCreateOptions,
) -> io::Result<DeploymentManifest> {
    if options.valid_from_unix > options.valid_until_unix {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment manifest validity window is inverted",
        ));
    }
    let publisher_key = read_deployment_publisher_private_key(&options.publisher_key_file)?;
    let mut features = options
        .build_features
        .into_iter()
        .map(|feature| feature.trim().to_string())
        .filter(|feature| !feature.is_empty())
        .collect::<Vec<_>>();
    features.sort();
    features.dedup();
    let topology: NetworkTopology = read_json_file(&options.topology_file, "deployment topology")?;
    if topology.chain_id != options.chain_id
        || topology.genesis_hash != options.genesis_hash
        || topology.protocol_version != options.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment topology does not match manifest chain, genesis, or protocol",
        ));
    }
    let mut expected_validator_ids = topology
        .peers
        .iter()
        .map(|peer| peer.node_id.clone())
        .collect::<Vec<_>>();
    expected_validator_ids.sort();
    if expected_validator_ids
        .windows(2)
        .any(|pair| pair[0] == pair[1])
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "deployment topology contains duplicate validator IDs",
        ));
    }
    let validator_bindings =
        read_deployment_validator_bindings_file(&options.validator_bindings_file)?;
    validate_deployment_validator_bindings(&validator_bindings, Some(&expected_validator_ids))?;
    let mut manifest = DeploymentManifest {
        schema: DEPLOYMENT_MANIFEST_SCHEMA.to_string(),
        deployment_id: options.deployment_id,
        created_unix: unix_now(),
        valid_from_unix: options.valid_from_unix,
        valid_until_unix: options.valid_until_unix,
        chain_id: options.chain_id,
        genesis_hash: options.genesis_hash,
        git_revision: options.git_revision,
        binary_sha256: sha256_file_hex(&options.binary_file, "deployment binary")?,
        build_profile: options.build_profile,
        build_features: features,
        protocol_version: options.protocol_version,
        rpc_schema: options.rpc_schema,
        service_unit_sha256: sha256_file_hex(
            &options.service_unit_file,
            "deployment service unit",
        )?,
        environment_sha256: sha256_file_hex(&options.environment_file, "deployment environment")?,
        validator_bindings,
        topology_sha256: sha256_file_hex(&options.topology_file, "deployment topology")?,
        swap_circuit_metadata_sha256: sha256_file_hex(
            &options.swap_circuit_metadata_file,
            "deployment swap circuit metadata",
        )?,
        private_egress_circuit_metadata_sha256: sha256_file_hex(
            &options.private_egress_circuit_metadata_file,
            "deployment private-egress circuit metadata",
        )?,
        publisher: publisher_key.publisher,
        algorithm_id: publisher_key.algorithm_id,
        public_key_hex: publisher_key.public_key_hex,
        signature_hex: String::new(),
    };
    let private_key =
        Zeroizing::new(hex_to_bytes(&publisher_key.private_key_hex).map_err(invalid_data)?);
    let payload = deployment_manifest_payload(&manifest)?;
    let signature = ml_dsa_65_sign_with_context(
        &private_key,
        &payload,
        DEPLOYMENT_MANIFEST_SIGNATURE_CONTEXT,
    )
    .map_err(invalid_data)?;
    manifest.signature_hex = bytes_to_hex(&signature);
    let trusted_self = DeploymentPublisherPublicKey {
        schema: DEPLOYMENT_PUBLISHER_PUBLIC_KEY_SCHEMA.to_string(),
        publisher: manifest.publisher.clone(),
        algorithm_id: manifest.algorithm_id.clone(),
        public_key_hex: manifest.public_key_hex.clone(),
    };
    verify_deployment_manifest_record(&manifest, &trusted_self, unix_now())?;
    let json = serde_json::to_string_pretty(&manifest).map_err(invalid_data)?;
    write_public_deployment_artifact(&options.manifest_file, format!("{json}\n"))?;
    Ok(manifest)
}

pub fn verify_deployment_manifest(
    options: DeploymentManifestVerifyOptions,
) -> io::Result<DeploymentManifest> {
    let manifest: DeploymentManifest =
        read_json_file(&options.manifest_file, "deployment manifest")?;
    let trusted: DeploymentPublisherPublicKey = read_json_file(
        &options.trusted_publisher_key_file,
        "trusted deployment publisher key",
    )?;
    verify_deployment_manifest_record(
        &manifest,
        &trusted,
        options.now_unix.unwrap_or_else(unix_now),
    )?;
    match (&options.validator_id, &options.validator_bindings_file) {
        (None, None) => {}
        (Some(validator_id), Some(bindings_file)) => {
            validate_deployment_identifier(validator_id, "validator_id")?;
            let local_bindings = read_deployment_validator_bindings_file(bindings_file)?;
            let local = local_bindings
                .iter()
                .find(|binding| binding.validator_id == *validator_id)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "local deployment bindings do not contain configured validator",
                    )
                })?;
            let signed = manifest
                .validator_bindings
                .iter()
                .find(|binding| binding.validator_id == *validator_id)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "deployment manifest does not contain configured validator",
                    )
                })?;
            if local != signed {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "local deployment service artifacts do not match signed validator binding",
                ));
            }
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "deployment validator ID and bindings file must be supplied together",
            ))
        }
    }
    match (
        &options.runtime_binary_file,
        &options.runtime_topology_file,
        &options.runtime_swap_circuit_metadata_file,
        &options.runtime_private_egress_circuit_metadata_file,
    ) {
        (None, None, None, None) => {}
        (Some(binary), Some(topology), Some(swap), Some(private_egress)) => {
            let actual = DeploymentRuntimeArtifactHashes {
                binary_sha256: sha256_file_hex(binary, "deployment runtime binary")?,
                topology_sha256: sha256_file_hex(topology, "deployment runtime topology")?,
                swap_circuit_metadata_sha256: sha256_file_hex(
                    swap,
                    "deployment runtime swap circuit metadata",
                )?,
                private_egress_circuit_metadata_sha256: sha256_file_hex(
                    private_egress,
                    "deployment runtime private-egress circuit metadata",
                )?,
            };
            let signed = DeploymentRuntimeArtifactHashes {
                binary_sha256: manifest.binary_sha256.clone(),
                topology_sha256: manifest.topology_sha256.clone(),
                swap_circuit_metadata_sha256: manifest.swap_circuit_metadata_sha256.clone(),
                private_egress_circuit_metadata_sha256: manifest
                    .private_egress_circuit_metadata_sha256
                    .clone(),
            };
            if actual != signed {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "deployment runtime artifacts do not match signed manifest",
                ));
            }
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "deployment runtime artifact files must be supplied together",
            ))
        }
    }
    Ok(manifest)
}

/// Runs `verify_deployment_manifest` and, when it passes, records the verified
/// manifest hash at `record_file` so `status` can report the result. Any earlier
/// record is removed first, so a failed verification never leaves one behind.
pub fn verify_deployment_manifest_with_record(
    options: DeploymentManifestVerifyOptions,
    record_file: Option<&Path>,
) -> io::Result<DeploymentManifest> {
    let Some(record_file) = record_file else {
        return verify_deployment_manifest(options);
    };
    match std::fs::remove_file(record_file) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let manifest_file = options.manifest_file.clone();
    let manifest_sha256 = sha256_file_hex(&manifest_file, "deployment manifest")?;
    let now_unix = options.now_unix.unwrap_or_else(unix_now);
    let manifest = verify_deployment_manifest(DeploymentManifestVerifyOptions {
        now_unix: Some(now_unix),
        ..options
    })?;
    if sha256_file_hex(&manifest_file, "deployment manifest")? != manifest_sha256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "deployment manifest changed during verification",
        ));
    }
    let record = DeploymentManifestVerifiedRecord {
        schema: DEPLOYMENT_MANIFEST_VERIFIED_RECORD_SCHEMA.to_string(),
        manifest_sha256,
        deployment_id: manifest.deployment_id.clone(),
        publisher: manifest.publisher.clone(),
        verified_at_unix: now_unix,
        valid_from_unix: manifest.valid_from_unix,
        valid_until_unix: manifest.valid_until_unix,
    };
    let json = serde_json::to_string_pretty(&record).map_err(invalid_data)?;
    atomic_write(record_file, format!("{json}\n"))?;
    Ok(manifest)
}

const CONSENSUS_V2_ARTIFACT_SNAPSHOT_SCHEMA: &str = "postfiat.consensus_v2_artifact_snapshot.v1";
// Snapshot v6 originally embedded every durable consensus-v2 artifact as hex.
// A live h902 checkpoint produced a 134 MiB QC snapshot even though each
// authenticated artifact remained below the ordinary 8 MiB JSON bound.  New
// finalized-checkpoint exports are compact, but the importer must retain a
// bounded compatibility path for already-exported recovery snapshots.
pub(crate) const MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_FILES: usize = 8_192;
const MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_DECODED_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ConsensusV2ArtifactSnapshot {
    pub(crate) schema: String,
    pub(crate) directory: String,
    pub(crate) files: Vec<ConsensusV2ArtifactSnapshotFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ConsensusV2ArtifactSnapshotFile {
    name: String,
    bytes_hex: String,
    hash_hex: String,
}

pub(crate) fn read_consensus_v2_artifact_snapshot(
    path: &Path,
) -> io::Result<ConsensusV2ArtifactSnapshot> {
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if metadata.len() > MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "consensus v2 snapshot `{}` exceeds {} bytes",
                path.display(),
                MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_BYTES
            ),
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "consensus v2 snapshot grew while it was being read",
        ));
    }
    let snapshot: ConsensusV2ArtifactSnapshot = serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if snapshot.files.len() > MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_FILES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "consensus v2 snapshot contains too many artifacts",
        ));
    }
    Ok(snapshot)
}

fn check_snapshot_qc(data_dir: &Path, directory: &str, bytes: &[u8]) -> io::Result<()> {
    if directory == CONSENSUS_V2_QC_DIR {
        let genesis = NodeStore::new(data_dir).read_genesis()?;
        if genesis.compact_vote_activation_height.is_none() {
            let entry: serde_json::Value = serde_json::from_slice(bytes).map_err(invalid_data)?;
            if entry.get("vote_set").is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected compact QC in legacy snapshot",
                ));
            }
            return Ok(());
        }
        let qc = serde_json::from_slice(bytes).map_err(invalid_data)?;
        crate::consensus_v2_store::check_historical_qc(data_dir, &qc)?;
    }
    Ok(())
}

fn consensus_v2_artifact_snapshot_bytes(data_dir: &Path, directory: &str) -> io::Result<Vec<u8>> {
    let source_dir = data_dir.join(directory);
    let mut paths = match std::fs::read_dir(&source_dir) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        if !path.is_file() || path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "consensus v2 artifact filename is not UTF-8",
                )
            })?
            .to_string();
        let bytes = std::fs::read(&path)?;
        if bytes.len() as u64 > MAX_LOCAL_JSON_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("consensus v2 artifact `{}` is oversized", path.display()),
            ));
        }
        serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "consensus v2 artifact `{}` is invalid JSON: {error}",
                    path.display()
                ),
            )
        })?;
        check_snapshot_qc(data_dir, directory, &bytes)?;
        files.push(ConsensusV2ArtifactSnapshotFile {
            name,
            bytes_hex: bytes_to_hex(&bytes),
            hash_hex: hash_hex("postfiat.consensus_v2.snapshot_artifact.v1", &bytes),
        });
    }
    snapshot_json_bytes(&ConsensusV2ArtifactSnapshot {
        schema: CONSENSUS_V2_ARTIFACT_SNAPSHOT_SCHEMA.to_string(),
        directory: directory.to_string(),
        files,
    })
}

fn restore_consensus_v2_artifact_snapshot(
    data_dir: &Path,
    snapshot_file: &str,
    expected_directory: &str,
) -> io::Result<()> {
    let path = data_dir.join(snapshot_file);
    let snapshot = read_consensus_v2_artifact_snapshot(&path)?;
    if snapshot.schema != CONSENSUS_V2_ARTIFACT_SNAPSHOT_SCHEMA
        || snapshot.directory != expected_directory
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "consensus v2 artifact snapshot schema or directory mismatch",
        ));
    }
    let target = data_dir.join(expected_directory);
    if target.exists() && std::fs::read_dir(&target)?.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "consensus v2 restore target `{}` is not empty",
                target.display()
            ),
        ));
    }
    std::fs::create_dir_all(&target)?;
    let mut prior_name = None::<String>;
    let mut decoded_bytes = 0_u64;
    for file in snapshot.files {
        let candidate = Path::new(&file.name);
        if candidate.components().count() != 1
            || candidate.extension().and_then(|value| value.to_str()) != Some("json")
            || prior_name.as_ref().is_some_and(|prior| prior >= &file.name)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 snapshot artifact names are unsafe or noncanonical",
            ));
        }
        let bytes = hex_to_bytes(&file.bytes_hex).map_err(invalid_data)?;
        decoded_bytes = decoded_bytes
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "consensus v2 snapshot decoded size overflowed",
                )
            })?;
        if decoded_bytes > MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_DECODED_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 snapshot decoded artifacts exceed the compatibility bound",
            ));
        }
        if bytes.len() as u64 > MAX_LOCAL_JSON_FILE_BYTES
            || hash_hex("postfiat.consensus_v2.snapshot_artifact.v1", &bytes) != file.hash_hex
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 snapshot artifact hash or size mismatch",
            ));
        }
        serde_json::from_slice::<serde_json::Value>(&bytes).map_err(invalid_data)?;
        check_snapshot_qc(data_dir, expected_directory, &bytes)?;
        atomic_write(target.join(&file.name), bytes)?;
        prior_name = Some(file.name);
    }
    std::fs::remove_file(path)?;
    Ok(())
}

fn empty_consensus_v2_artifact_snapshot_bytes(directory: &str) -> io::Result<Vec<u8>> {
    snapshot_json_bytes(&ConsensusV2ArtifactSnapshot {
        schema: CONSENSUS_V2_ARTIFACT_SNAPSHOT_SCHEMA.to_string(),
        directory: directory.to_string(),
        files: Vec::new(),
    })
}

fn snapshot_file_bytes(
    store: &NodeStore,
    data_dir: &Path,
    snapshot_dir: &Path,
    file_name: &str,
    basis: SnapshotVerificationBasis,
) -> io::Result<Vec<u8>> {
    match file_name {
        GENESIS_FILE => snapshot_json_bytes(&store.read_genesis()?),
        NODE_STATE_FILE => snapshot_json_bytes(&store.read_node_state()?),
        GOVERNANCE_FILE => snapshot_json_bytes(&store.read_governance()?),
        LEDGER_FILE => snapshot_json_bytes(&store.read_ledger()?),
        BLOCKS_FILE => snapshot_json_bytes(&store.read_blocks()?),
        HISTORY_CHECKPOINT_FILE => {
            snapshot_json_bytes(&read_history_checkpoint_state_optional(store)?)
        }
        BATCH_ARCHIVE_FILE => snapshot_json_bytes(
            &postfiat_storage::pq_archive::SnapshotBatchArchive::from_archive(
                store.read_batch_archive()?,
            )?,
        ),
        ORDERED_BATCHES_FILE => snapshot_json_bytes(&store.read_ordered_batches()?),
        RECEIPTS_FILE => snapshot_json_bytes(&store.read_receipts()?),
        MEMPOOL_FILE => snapshot_json_bytes(&store.read_mempool()?),
        SHIELDED_FILE => {
            let state = store.read_shielded()?;
            postfiat_storage::pq_pool::audit(data_dir, &state, Some(snapshot_dir))?;
            snapshot_json_bytes(&state)
        }
        BRIDGE_FILE => snapshot_json_bytes(&store.read_bridge()?),
        CONSENSUS_V2_SAFETY_SNAPSHOT_FILE => {
            if basis == SnapshotVerificationBasis::FinalizedCheckpoint {
                // The certified checkpoint fixes every state transition through
                // the durable tip.  A restored signer starts at tip + 1, so
                // completed-height anti-equivocation records are obsolete and
                // must not make checkpoint snapshots grow without bound.
                empty_consensus_v2_artifact_snapshot_bytes(CONSENSUS_V2_SAFETY_DIR)
            } else {
                consensus_v2_artifact_snapshot_bytes(data_dir, CONSENSUS_V2_SAFETY_DIR)
            }
        }
        CONSENSUS_V2_QC_SNAPSHOT_FILE => {
            if basis == SnapshotVerificationBasis::FinalizedCheckpoint {
                // The tip block embeds its independently verified consensus-v2
                // commit.  Historical QCs remain in the retained block log and
                // are not required for a new view-zero round at tip + 1.
                empty_consensus_v2_artifact_snapshot_bytes(CONSENSUS_V2_QC_DIR)
            } else {
                consensus_v2_artifact_snapshot_bytes(data_dir, CONSENSUS_V2_QC_DIR)
            }
        }
        OWNED_LOCKS_FILE => snapshot_json_bytes(&load_owned_input_locks_for_snapshot(data_dir)?),
        OWNED_LOCKS_WAL_FILE => owned_locks_wal_for_snapshot(data_dir),
        FASTPAY_SPECULATIVE_JOURNAL_FILE => fastpay_speculative_journal_snapshot_bytes(data_dir),
        _ => {
            let source = data_dir.join(file_name);
            if !source.exists() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("snapshot source file `{}` is missing", source.display()),
                ));
            }
            std::fs::read(&source)
        }
    }
}

fn snapshot_json_bytes<T: Serialize + ?Sized>(value: &T) -> io::Result<Vec<u8>> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(format!("{json}\n").into_bytes())
}

fn key_imported_snapshot_state(data_dir: &Path) -> io::Result<NodeStore> {
    // Snapshot manifests bind the portable logical JSON. Node-local integrity
    // MACs must never cross that boundary: doing so either leaks/reuses a
    // source trust anchor or makes the restored files unverifiable under the
    // destination key. The explicit migration opener accepts each verified
    // untagged file once and durably rewrites it under the newly created
    // destination key.
    let store = NodeStore::try_new_for_legacy_migration(data_dir)?;
    store.migrate_legacy_state()?;
    Ok(store)
}

fn snapshot_import_file_max_bytes(file_name: &str) -> u64 {
    match file_name {
        CONSENSUS_V2_SAFETY_SNAPSHOT_FILE | CONSENSUS_V2_QC_SNAPSHOT_FILE => {
            MAX_CONSENSUS_V2_ARTIFACT_SNAPSHOT_BYTES
        }
        // The block log grows with every block; see the bound's note.
        BLOCKS_FILE => postfiat_storage::MAX_BLOCK_LOG_FILE_BYTES,
        _ => postfiat_storage::MAX_STATE_FILE_BYTES,
    }
}

fn read_bounded_snapshot_source_file(
    snapshot_dir: &Path,
    declared: &SnapshotFile,
) -> io::Result<Vec<u8>> {
    let source = snapshot_dir.join(&declared.name);
    let max_bytes = snapshot_import_file_max_bytes(&declared.name);
    if declared.bytes > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "snapshot file `{}` declares {} bytes, exceeding the {} byte import bound",
                declared.name, declared.bytes, max_bytes
            ),
        ));
    }
    let file = std::fs::File::open(&source)?;
    let actual_bytes = file.metadata()?.len();
    if actual_bytes > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "snapshot file `{}` is {} bytes, exceeding the {} byte import bound",
                declared.name, actual_bytes, max_bytes
            ),
        ));
    }
    if actual_bytes != declared.bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("snapshot file `{}` byte length mismatch", declared.name),
        ));
    }
    let mut bytes = Vec::with_capacity(actual_bytes as usize);
    file.take(max_bytes + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "snapshot file `{}` grew beyond its import bound",
                declared.name
            ),
        ));
    }
    Ok(bytes)
}

static SNAPSHOT_IMPORT_STAGING_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(super) fn create_private_import_staging_dir(
    target: &Path,
    operation: &str,
) -> io::Result<PathBuf> {
    let target_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "snapshot import destination must have a valid final path component",
            )
        })?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        .as_nanos();
    for _ in 0..128 {
        let id = SNAPSHOT_IMPORT_STAGING_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let staging = parent.join(format!(
            ".{target_name}.{operation}-{}-{timestamp}-{id}",
            std::process::id()
        ));
        match std::fs::create_dir(&staging) {
            Ok(()) => return Ok(staging),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a unique snapshot import staging directory",
    ))
}

pub(super) fn publish_private_import_staging_dir(staging: &Path, target: &Path) -> io::Result<()> {
    if target.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "snapshot import destination appeared before publication: `{}`",
                target.display()
            ),
        ));
    }
    rename_import_directory_without_replacement(staging, target)?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn rename_import_directory_without_replacement(staging: &Path, target: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;

    let staging = std::ffi::CString::new(staging.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "snapshot staging path contains an interior NUL",
        )
    })?;
    let target = std::ffi::CString::new(target.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "snapshot target path contains an interior NUL",
        )
    })?;
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            staging.as_ptr(),
            libc::AT_FDCWD,
            target.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "linux"))]
fn rename_import_directory_without_replacement(staging: &Path, target: &Path) -> io::Result<()> {
    std::fs::rename(staging, target)
}

pub(super) fn prospective_absolute_import_target(target: &Path) -> io::Result<PathBuf> {
    let target_name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "snapshot import destination must have a final path component",
        )
    })?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(std::fs::canonicalize(parent)?.join(target_name))
}

// A sealed capability for the fresh destination created by snapshot import.
// Other modules can consume it, but cannot construct one for a live directory.
pub(super) struct FreshCheckpointImport {
    data_dir: PathBuf,
}

impl FreshCheckpointImport {
    pub(super) fn data_dir(&self) -> &Path {
        &self.data_dir
    }
}

fn import_snapshot_with_basis(
    options: SnapshotImportOptions,
    basis: SnapshotVerificationBasis,
    manifest: SnapshotManifest,
) -> io::Result<StatusReport> {
    let SnapshotImportOptions {
        data_dir,
        snapshot_dir,
        node_id,
    } = options;
    if manifest.snapshot_version != SNAPSHOT_VERSION
        && manifest.snapshot_version != PRE_STORAGE_SNAPSHOT_VERSION
        && manifest.snapshot_version != LEGACY_SNAPSHOT_VERSION
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported snapshot version {}, expected {LEGACY_SNAPSHOT_VERSION}, {PRE_STORAGE_SNAPSHOT_VERSION}, or {SNAPSHOT_VERSION}",
                manifest.snapshot_version,
            ),
        ));
    }
    validate_snapshot_manifest_files(&manifest)?;

    if data_dir.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "snapshot import destination must not already exist: `{}`; import into a fresh path to prevent state overlay",
                data_dir.display()
            ),
        ));
    }
    let staging_dir = create_private_import_staging_dir(&data_dir, "snapshot-import")?;
    let outcome =
        import_snapshot_into_staging(&snapshot_dir, &staging_dir, node_id, &manifest, basis);
    match outcome {
        Ok(restored) => {
            let future_data_dir = match prospective_absolute_import_target(&data_dir) {
                Ok(path) => path,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&staging_dir);
                    return Err(error);
                }
            };
            if let Err(error) = NodeStore::new(&staging_dir)
                .prepare_transactional_generation_for_data_dir_move(&future_data_dir)
            {
                let _ = std::fs::remove_dir_all(&staging_dir);
                return Err(error);
            }
            if let Err(error) = publish_private_import_staging_dir(&staging_dir, &data_dir) {
                let _ = std::fs::remove_dir_all(&staging_dir);
                return Err(error);
            }
            Ok(restored)
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staging_dir);
            Err(error)
        }
    }
}

fn import_snapshot_into_staging(
    snapshot_dir: &Path,
    data_dir: &Path,
    node_id: Option<String>,
    manifest: &SnapshotManifest,
    basis: SnapshotVerificationBasis,
) -> io::Result<StatusReport> {
    for file in &manifest.files {
        let bytes = read_bounded_snapshot_source_file(snapshot_dir, file)?;
        let actual_hash = hash_hex("postfiat.snapshot.file.v1", &bytes);
        if actual_hash != file.hash_hex {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("snapshot file `{}` hash mismatch", file.name),
            ));
        }
        if bytes.len() as u64 != file.bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("snapshot file `{}` byte length mismatch", file.name),
            ));
        }
        if file.name == GENESIS_FILE
            && serde_json::from_slice::<Genesis>(&bytes)?
                .ledger_engine_activation_height
                .is_some()
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "use engine-checkpoint-import with independently pinned genesis, committee and root"));
        }
        if file.name == BATCH_ARCHIVE_FILE {
            let portable: postfiat_storage::pq_archive::SnapshotBatchArchive =
                serde_json::from_slice(&bytes).map_err(invalid_data)?;
            atomic_write(
                data_dir.join(&file.name),
                snapshot_json_bytes(&portable.stage(data_dir)?)?,
            )?;
            continue;
        }
        if file.name == SHIELDED_FILE {
            let state: ShieldedState = serde_json::from_slice(&bytes).map_err(invalid_data)?;
            postfiat_storage::pq_pool::audit(snapshot_dir, &state, Some(data_dir))?;
        }
        if file.name == HISTORY_CHECKPOINT_FILE {
            let checkpoint: Option<HistoryCheckpointState> =
                serde_json::from_slice(&bytes).map_err(invalid_data)?;
            if checkpoint.is_none() {
                continue;
            }
        }
        atomic_write(data_dir.join(&file.name), bytes)?;
    }
    let imported_store = key_imported_snapshot_state(&data_dir)?;

    if manifest.snapshot_version == SNAPSHOT_VERSION
        || manifest.snapshot_version == PRE_STORAGE_SNAPSHOT_VERSION
    {
        restore_consensus_v2_artifact_snapshot(
            &data_dir,
            CONSENSUS_V2_SAFETY_SNAPSHOT_FILE,
            CONSENSUS_V2_SAFETY_DIR,
        )?;
        restore_consensus_v2_artifact_snapshot(
            &data_dir,
            CONSENSUS_V2_QC_SNAPSHOT_FILE,
            CONSENSUS_V2_QC_DIR,
        )?;
    } else {
        let legacy_genesis = imported_store.read_genesis()?;
        if legacy_genesis.consensus_v2_activation_height.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "legacy snapshot cannot restore an activated consensus v2 signer without safety state",
            ));
        }
        let legacy_ledger = imported_store.read_ledger()?;
        if legacy_ledger.fastpay_recovery_policy.is_some()
            || !legacy_ledger.fastpay_recovery_committees.is_empty()
            || !legacy_ledger.fastpay_recovery_reveals.is_empty()
            || !legacy_ledger.fastpay_version_fences.is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "legacy snapshot cannot restore activated FastPay recovery without lock and speculative-effect safety state",
            ));
        }
    }

    if let Some(node_id) = node_id {
        let store = NodeStore::new(data_dir);
        let mut state = store.read_node_state()?;
        state.node_id = node_id;
        store.write_node_state(&state)?;
    }
    // A restore may rewind this node id's owned objects: start a new
    // inventory incarnation so no earlier revision is ordered against it.
    renew_inventory_incarnation(data_dir)?;

    let imported_store = NodeStore::new(data_dir);
    let imported_genesis = imported_store.read_genesis()?;
    let imported_governance = imported_store.read_governance()?;
    validate_external_lanes_match_genesis(
        &imported_genesis,
        &imported_store.read_ledger()?,
        &imported_governance,
        "snapshot ledger",
    )?;
    let imported_tip =
        read_chain_tip_or_reconstruct_for_genesis(&imported_store, &imported_genesis)?;
    if effective_storage_commitment_activation_height(&imported_genesis, &imported_governance)
        .is_some_and(|height| imported_tip.height >= height)
    {
        let transactional_generation = data_dir.join("transactional-snapshot-generation-v1");
        let migration = StorageMigrationOptions {
            data_dir: data_dir.to_path_buf(),
            output_dir: transactional_generation,
            expected_tip: imported_tip.block_hash,
            expected_state_root: imported_tip.state_root,
            verify_only: false,
        };
        match basis {
            SnapshotVerificationBasis::FullHistory => rebuild_transactional_storage(migration)?,
            SnapshotVerificationBasis::FinalizedCheckpoint => {
                super::storage_migration::restore_transactional_checkpoint(
                    migration,
                    FreshCheckpointImport {
                        data_dir: data_dir.to_path_buf(),
                    },
                )?
            }
        };
    }

    let restored = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })?;
    if restored.chain_id != manifest.chain_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "restored chain id {} does not match snapshot {}",
                restored.chain_id, manifest.chain_id
            ),
        ));
    }
    if restored.genesis_hash != manifest.genesis_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "restored genesis hash {} does not match snapshot {}",
                restored.genesis_hash, manifest.genesis_hash
            ),
        ));
    }
    if restored.protocol_version != manifest.protocol_version {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "restored protocol version {} does not match snapshot {}",
                restored.protocol_version, manifest.protocol_version
            ),
        ));
    }
    if restored.state_root != manifest.state_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "restored state root {} does not match snapshot {}",
                restored.state_root, manifest.state_root
            ),
        ));
    }
    if restored.block_height != manifest.block_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "restored block height {} does not match snapshot {}",
                restored.block_height, manifest.block_height
            ),
        ));
    }
    if restored.block_tip_hash != manifest.block_tip_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "restored block tip {} does not match snapshot {}",
                restored.block_tip_hash, manifest.block_tip_hash
            ),
        ));
    }
    verify_snapshot_source(&data_dir, basis)?;
    Ok(restored)
}

pub fn import_snapshot(options: SnapshotImportOptions) -> io::Result<StatusReport> {
    let manifest = read_snapshot_manifest(&options.snapshot_dir.join(SNAPSHOT_MANIFEST_FILE))?;
    import_snapshot_with_basis(options, SnapshotVerificationBasis::FullHistory, manifest)
}

/// Pin the exact exported manifest (including governance and validator registry
/// file hashes) using a digest obtained independently from a trusted source.
pub fn import_snapshot_from_finalized_checkpoint(
    options: SnapshotImportOptions,
    trusted_manifest_sha256: &str,
) -> io::Result<StatusReport> {
    let raw = read_bounded_json_text_file(
        &options.snapshot_dir.join(SNAPSHOT_MANIFEST_FILE),
        "snapshot manifest",
    )?;
    if !bytes_to_hex(&Sha256::digest(raw.as_bytes())).eq_ignore_ascii_case(trusted_manifest_sha256)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot manifest does not match trusted checkpoint SHA-256",
        ));
    }
    // Parse the same bytes that were authenticated, even if the source changes.
    let manifest = serde_json::from_str(&raw).map_err(invalid_data)?;
    import_snapshot_with_basis(
        options,
        SnapshotVerificationBasis::FinalizedCheckpoint,
        manifest,
    )
}

#[cfg(test)]
mod proposal_admission_tests {
    use super::*;

    #[test]
    fn proposal_builder_rejects_duplicate_execution_receipt_ids() {
        let genesis = Genesis::new("postfiat-proposal-receipt-test");
        let governance = GovernanceState::new(1);
        let ledger = LedgerState::empty();
        let shielded = ShieldedState::empty();
        let bridge = BridgeState::empty();
        let receipt = Receipt::accepted("duplicate-transaction", "first execution");
        let receipts = vec![
            receipt.clone(),
            Receipt::rejected(receipt.tx_id, "bad_sequence", "duplicate execution"),
        ];

        let error = build_block_proposal_from_state(BlockProposalPlan {
            genesis: &genesis,
            governance: &governance,
            ledger: &ledger,
            ordered_batches: &[],
            ordered_history: None,
            shielded: &shielded,
            bridge: &bridge,
            block_height: 1,
            parent_hash: "genesis".to_string(),
            view: 0,
            batch_kind: BATCH_KIND_TRANSPARENT,
            batch_id: "duplicate-receipt-batch",
            payload: &(),
            receipts: &receipts,
            fastpay_pre_state_effects: Vec::new(),
        })
        .expect_err("a proposal must not contain duplicate receipt ids");
        assert!(
            error.to_string().contains("duplicate receipt id"),
            "{error}"
        );
    }
}

#[cfg(test)]
mod snapshot_import_bounds_tests {
    use super::*;

    #[test]
    fn oversized_sparse_snapshot_file_is_rejected_before_allocation() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let snapshot_dir = std::env::temp_dir().join(format!(
            "postfiat-snapshot-import-bound-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&snapshot_dir).expect("create snapshot fixture");
        let source = snapshot_dir.join(LEDGER_FILE);
        let file = std::fs::File::create(&source).expect("create sparse source");
        file.set_len(postfiat_storage::MAX_STATE_FILE_BYTES + 1)
            .expect("extend sparse source");
        drop(file);

        let error = read_bounded_snapshot_source_file(
            &snapshot_dir,
            &SnapshotFile {
                name: LEDGER_FILE.to_string(),
                bytes: postfiat_storage::MAX_STATE_FILE_BYTES,
                hash_hex: String::new(),
            },
        )
        .expect_err("oversized snapshot source must fail before allocation");
        assert!(error.to_string().contains("exceeding"), "{error}");

        std::fs::remove_dir_all(snapshot_dir).expect("cleanup snapshot fixture");
    }
}

#[test]
fn arc_timeout_leaf_requires_terminal_exclusion_and_binds_vault_domain() {
    let mut ledger = LedgerState::new(Vec::new());
    let evidence: postfiat_types::VaultBridgeDepositEvidence = serde_json::from_str(include_str!(
        "../../../docs/evidence/arc-mvp-20260828/deposit-evidence.json"
    ))
    .unwrap();
    let deadline = 10 + postfiat_types::ARC_EXCLUSION_GRACE_BLOCKS;
    let mut record = postfiat_types::VaultBridgeDepositRecord::new(
        "ab".repeat(48),
        postfiat_types::vault_bridge_deposit_evidence_root(&evidence).unwrap(),
        evidence.clone(),
        "cd".repeat(48),
        "",
        "",
        "",
        "relayer",
        10,
        deadline,
    )
    .unwrap();
    record.status = postfiat_types::ARC_EXCLUSION_REQUESTED.into();
    ledger.vault_bridge_deposits.push(record);
    assert!(bridge_rejection_leaves_for_block(&ledger, deadline)
        .unwrap()
        .is_empty());
    ledger.vault_bridge_deposits[0].status = postfiat_types::ARC_EXCLUDED.into();
    ledger.vault_bridge_deposits[0].finalized_at_height = deadline;
    ledger.vault_bridge_deposits[0].validate().unwrap();
    let leaves = bridge_rejection_leaves_for_block(&ledger, deadline).unwrap();
    assert_eq!(leaves.len(), 1);
    assert_eq!(leaves[0].deposit_id, evidence.deposit_id);
    assert_eq!(
        leaves[0].route_binding,
        "b558889d56a39d99629cb909881902e1e36c2bdc878114507899be827657a2a7"
    );
    let hashes = bridge_settlement_commitments(&[], &leaves, &[]).unwrap();
    let root = postfiat_types::bridge_settlement_root_v1(&hashes).unwrap();
    let mut proof =
        postfiat_types::bridge_settlement_proof_v1(&hashes, 0, leaves[0].clone()).unwrap();
    postfiat_types::verify_bridge_rejection_proof_v1(&root, &proof).unwrap();
    proof.leaf.route_binding = evidence.route_binding;
    assert!(postfiat_types::verify_bridge_rejection_proof_v1(&root, &proof).is_err());
    assert!(bridge_rejection_leaves_for_block(&ledger, deadline + 1)
        .unwrap()
        .is_empty());
}
