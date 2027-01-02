#[derive(Debug)]
struct TxFinalityTransactionNotFound {
    tx_id: String,
}

impl std::fmt::Display for TxFinalityTransactionNotFound {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "transaction `{}` has no receipt", self.tx_id)
    }
}

impl std::error::Error for TxFinalityTransactionNotFound {}

fn tx_finality_transaction_not_found(tx_id: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        TxFinalityTransactionNotFound {
            tx_id: tx_id.to_string(),
        },
    )
}

#[doc(hidden)]
pub fn tx_finality_error_is_transaction_not_found(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        && error
            .get_ref()
            .and_then(|source| source.downcast_ref::<TxFinalityTransactionNotFound>())
            .is_some()
}

pub fn tx_finality(options: TxFinalityQueryOptions) -> io::Result<TxFinalityReport> {
    validate_finality_tx_id(&options.tx_id)?;
    let store = NodeStore::new(&options.data_dir);
    tx_finality_from_store(
        &store,
        options.tx_id,
        options.audit_block_log.then_some(|| {
            verify_blocks(NodeOptions {
                data_dir: options.data_dir,
            })
        }),
    )
}

// Use the same history and receipt selection for RPC and local verification.
// The latter operates entirely on one offline, read-only archive.
fn tx_finality_from_store(
    store: &NodeStore,
    tx_id: String,
    audit: Option<impl FnOnce() -> io::Result<BlockVerificationReport>>,
) -> io::Result<TxFinalityReport> {
    let _store_lease = store.transactional_store_lease()?;
    let genesis = store.read_genesis()?;
    let history = match audit.is_some() {
        false => keyed_finality_history(&store, &tx_id)?,
        true => None,
    };
    let history = match history {
        Some(history) => history,
        None => full_finality_history(&store, &tx_id)?,
    };

    let (receipt, block, receipt_index) = {
        let matching_receipts = &history.matching_receipts;
        if matching_receipts.is_empty() {
            if let Some(report) =
                fastpay_order_tx_finality_from_store(store, &genesis, &tx_id, &history)?
            {
                return Ok(report);
            }
            return Err(tx_finality_transaction_not_found(&tx_id));
        }

        let matches = history
            .linking_blocks
            .iter()
            .map(|(block, index)| (block, *index))
            .collect::<Vec<_>>();
        // A retried governance amendment keeps its id, so it may be linked
        // from several governance blocks: with one receipt per link
        // (transactional store) or one terminal receipt (legacy log). `tx`
        // then answers with the latest link and receipt.
        let repeated_governance = matches.len() > 1
            && matches
                .iter()
                .all(|(block, _)| block.header.batch_kind == BATCH_KIND_GOVERNANCE)
            && (matching_receipts.len() == 1 || matching_receipts.len() == matches.len());
        if matching_receipts.len() > 1 && !repeated_governance {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("transaction `{tx_id}` has multiple receipts"),
            ));
        }
        let receipt = matching_receipts
            .last()
            .cloned()
            .expect("at least one receipt");
        let (block, receipt_index) = match matches.as_slice() {
            [(block, index)] => ((*block).clone(), *index),
            [] => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("transaction `{tx_id}` receipt is not linked from any verified block"),
                ));
            }
            [.., (block, index)] if repeated_governance => ((*block).clone(), *index),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("transaction `{tx_id}` receipt is linked from multiple blocks"),
                ));
            }
        };
        (receipt, block, receipt_index)
    };

    let verification = audit.map(|verify| verify()).transpose()?;
    let (verification_mode, block_log_verified, block_count, tip_hash, tip_state_root) =
        if let Some(verification) = verification {
            (
                "full-block-replay".to_string(),
                verification.verified,
                verification.block_count as u64,
                verification.tip_hash,
                verification.state_root,
            )
        } else {
            (
                "selected-block-hot-path".to_string(),
                false,
                history.block_count,
                history.tip_hash.clone(),
                history.tip_state_root.clone(),
            )
        };

    let proof_id = tx_finality_proof_id(&genesis, &receipt, receipt_index, &block)?;
    let transaction_rows = tx_finality_transaction_rows(
        &store,
        genesis.root_account_hash.is_some(),
        &block,
        &tx_id,
        |block| history.receipts_of(block),
    )
    .unwrap_or_default();
    Ok(TxFinalityReport {
        schema: "postfiat-tx-finality-v1".to_string(),
        proof_id,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        tx_id,
        confirmed: true,
        verification_mode,
        receipt,
        receipt_index,
        receipt_count: block.receipt_ids.len() as u64,
        block,
        block_log_verified,
        block_count,
        tip_hash,
        tip_state_root,
        transaction_rows,
    })
}

/// Verify a native payment using an immutable operator-owned archive and
/// trust anchors supplied independently of the payment RPC.
pub fn verify_payment_finality(
    data_dir: &Path,
    chain_id: &str,
    expected_genesis: &str,
    genesis_registry_root: &str,
    tx_id: String,
) -> io::Result<PaymentFinalityEvidence> {
    verify_payment_finality_with_pins(
        data_dir,
        chain_id,
        expected_genesis,
        genesis_registry_root,
        tx_id,
        &[],
    )
}

pub fn verify_payment_finality_with_pins(
    data_dir: &Path,
    chain_id: &str,
    expected_genesis: &str,
    genesis_registry_root: &str,
    tx_id: String,
    pins: &[PaymentCommitteePin],
) -> io::Result<PaymentFinalityEvidence> {
    // Unique, ordered heights make both independent replay passes resolve
    // the same operator record. The RPC never contributes to this list.
    let mut last_height = 0;
    for pin in pins {
        if pin.chain_id != chain_id
            || pin.genesis_hash != expected_genesis
            || pin.height <= last_height
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "historical committee pins require the pinned chain and strictly increasing positive heights"));
        }
        for digest in [
            &pin.block_hash,
            &pin.ordered_registry_root,
            &pin.signing_registry_root,
        ] {
            if digest.len() != 96
                || !digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid historical committee pin digest",
                ));
            }
        }
        last_height = pin.height;
    }
    validate_finality_tx_id(&tx_id)?;
    // A custodian may atomically point a symlink at a newer immutable
    // archive. Keep every read in this invocation on the chosen version.
    let store = NodeStore::try_new_read_only(data_dir.canonicalize()?)?;
    let genesis = store.read_genesis()?;
    if genesis.chain_id != chain_id || genesis_hash(&genesis) != expected_genesis {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "archive does not match pinned chain identity",
        ));
    }
    if store.read_ordered_commit_journal_raw()?.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "archive contains an incomplete ordered commit",
        ));
    }
    if read_history_checkpoint_state_optional(&store)?.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "payment verification requires complete history from genesis",
        ));
    }
    let validators = active_validator_ids(&genesis.initial_governance())?;
    let registry = read_validator_registry_replay_base(&store)?;
    if registry.validators.len() != validators.len()
        || validator_registry_root(&registry, &validators)? != genesis_registry_root
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "genesis validator registry does not match pinned committee",
        ));
    }
    // On a transactional archive, absence is cheap. A positive lookup
    // still goes through the complete log, signatures and execution replay.
    let absent = store
        .read_receipts_for_tx_id(&tx_id)?
        .is_some_and(|receipts| receipts.is_empty());
    let report = if absent {
        None
    } else {
        match tx_finality_from_store(
            &store,
            tx_id.clone(),
            Some(|| {
                block_replay_wallet::verify_blocks_from_store(
                    &store,
                    block_replay_wallet::RegistryReplayPolicy::PinnedOrdered(pins),
                )
            }),
        ) {
            Err(error) if tx_finality_error_is_transaction_not_found(&error) => None,
            other => Some(other?),
        }
    };
    let confirmation = if let Some(report) = &report {
        if !report.block_log_verified {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "payment archive replay did not verify",
            ));
        }
        match report.transaction_rows.as_slice() {
            [row]
                if matches!(
                    row.transaction_kind.as_str(),
                    TRANSFER_TRANSACTION_KIND | PAYMENT_V2_TRANSACTION_KIND
                ) => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "verified receipt does not identify a native payment",
                ));
            }
        }
        if report.receipt.accepted && report.receipt.code == "accepted" {
            PaymentConfirmation::IndependentlyVerified
        } else {
            PaymentConfirmation::Rejected
        }
    } else {
        PaymentConfirmation::Pending
    };
    Ok(PaymentFinalityEvidence {
        schema: "postfiat-verified-payment-v1".into(),
        confirmation,
        tx_id,
        chain_id: chain_id.into(),
        genesis_hash: expected_genesis.into(),
        genesis_registry_root: genesis_registry_root.into(),
        historical_committee_pins: pins
            .iter()
            .filter(|pin| {
                report
                    .as_ref()
                    .is_some_and(|report| pin.height <= report.block_count)
            })
            .cloned()
            .collect(),
        report,
    })
}

/// What `tx` reads from the retained history: the receipts of the
/// transaction in block order, every block that links it with the receipt's
/// index there, and the retained tip.
struct FinalityHistory {
    matching_receipts: Vec<Receipt>,
    linking_blocks: Vec<(BlockRecord, u64)>,
    block_count: u64,
    tip_hash: String,
    tip_state_root: String,
    /// The whole receipt log when it was read; `None` on the keyed path.
    receipt_log: Option<Vec<Receipt>>,
    store: Option<std::sync::Arc<postfiat_storage::TransactionalStore>>,
}

impl FinalityHistory {
    /// The latest receipt of each transaction in `block`, keyed by `tx_id`.
    fn receipts_of(&self, block: &BlockRecord) -> io::Result<HashMap<String, Receipt>> {
        let block_receipt_ids = block
            .receipt_ids
            .iter()
            .map(String::as_str)
            .collect::<HashSet<_>>();
        if let Some(receipt_log) = &self.receipt_log {
            return Ok(receipt_log
                .iter()
                .filter(|receipt| block_receipt_ids.contains(receipt.tx_id.as_str()))
                .map(|receipt| (receipt.tx_id.clone(), receipt.clone()))
                .collect());
        }
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| io::Error::other("keyed finality history has no store"))?;
        let mut receipts = HashMap::new();
        for receipt_id in block_receipt_ids {
            if let Some(receipt) = store.receipts_for_tx_id(receipt_id)?.pop() {
                receipts.insert(receipt.tx_id.clone(), receipt);
            }
        }
        Ok(receipts)
    }
}

/// The finality inputs from the whole block and receipt history.
fn full_finality_history(store: &NodeStore, tx_id: &str) -> io::Result<FinalityHistory> {
    let receipt_log = store.read_receipts()?;
    let blocks = store.read_blocks()?;
    let matching_receipts = receipt_log
        .iter()
        .filter(|receipt| receipt.tx_id == tx_id)
        .cloned()
        .collect();
    let mut linking_blocks = Vec::new();
    for block in &blocks.blocks {
        for (index, receipt_id) in block.receipt_ids.iter().enumerate() {
            if receipt_id == tx_id {
                linking_blocks.push((block.clone(), index as u64));
            }
        }
    }
    Ok(FinalityHistory {
        matching_receipts,
        linking_blocks,
        block_count: blocks.len() as u64,
        tip_hash: blocks.tip_hash(),
        tip_state_root: blocks
            .blocks
            .last()
            .map(|block| block.header.state_root.clone())
            .unwrap_or_default(),
        receipt_log: Some(receipt_log),
        store: None,
    })
}

/// The same inputs by key: the transaction's receipt record, the blocks at
/// its heights and the tip block. `None` unless transactional storage is
/// active. Exact for the reason given at `receipts_for_tx_id`; the caller
/// keeps the full read when an audit replay is asked for.
fn keyed_finality_history(store: &NodeStore, tx_id: &str) -> io::Result<Option<FinalityHistory>> {
    if !store.transactional_storage_active()? {
        return Ok(None);
    }
    let transactional = store.transactional_store()?;
    let occurrences = transactional.receipt_occurrences_for_tx_id(tx_id)?;
    let mut linking_blocks = Vec::new();
    let mut heights = occurrences.iter().map(|(height, _)| *height).collect::<Vec<_>>();
    heights.dedup();
    for height in heights {
        let block = transactional.block(height)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("canonical block {height} is missing"),
            )
        })?;
        for (index, receipt_id) in block.receipt_ids.iter().enumerate() {
            if receipt_id == tx_id {
                linking_blocks.push((block.clone(), index as u64));
            }
        }
    }
    let meta = transactional.meta()?;
    let block_count = meta
        .finalized_height
        .checked_sub(meta.history_base_height)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid history range"))?;
    let (tip_hash, tip_state_root) = match block_count {
        0 => ("genesis".to_string(), String::new()),
        _ if occurrences.is_empty()
            && !meta.finalized_block_hash.is_empty()
            && !meta.finalized_state_root.is_empty() =>
        {
            (
                meta.finalized_block_hash.clone(),
                meta.finalized_state_root.clone(),
            )
        }
        _ => {
            let tip = transactional.block(meta.finalized_height)?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("canonical block {} is missing", meta.finalized_height),
                )
            })?;
            (tip.header.block_hash, tip.header.state_root)
        }
    };
    Ok(Some(FinalityHistory {
        matching_receipts: occurrences.into_iter().map(|(_, receipt)| receipt).collect(),
        linking_blocks,
        block_count,
        tip_hash,
        tip_state_root,
        receipt_log: None,
        store: Some(transactional),
    }))
}

/// FastPay orders are self-contained in the block. Only batch transactions
/// need the archive and receipt map. Decoration of a receipt remains best effort.
fn tx_finality_transaction_rows(
    store: &NodeStore,
    account_profile: bool,
    block: &BlockRecord,
    tx_id: &str,
    receipts_of: impl FnOnce(&BlockRecord) -> io::Result<HashMap<String, Receipt>>,
) -> io::Result<Vec<AccountTxRow>> {
    collect_account_tx_rows(
        fastpay_index_ledger(store, block)?.as_ref(),
        block,
        Some(tx_id),
        || {
            let Some(entry) = read_archived_batch_for_block(store, block)? else {
                return Ok(Vec::new());
            };
            let receipts = receipts_of(block)?;
            let receipt_by_tx = receipts
                .iter()
                .map(|(tx_id, receipt)| (tx_id.as_str(), receipt))
                .collect::<HashMap<_, _>>();
            account_tx_batch_rows(account_profile, block, &entry, &receipt_by_tx)
        },
    )
}

fn read_archived_batch_for_block(
    store: &NodeStore,
    block: &BlockRecord,
) -> io::Result<Option<BatchArchiveEntry>> {
    if store.transactional_storage_active()? {
        return store
            .transactional_store()?
            .archived_batch(&block.header.batch_kind, &block.header.batch_id)
            .map_err(io::Error::from);
    }
    Ok(store
        .read_batch_archive()?
        .find(&block.header.batch_kind, &block.header.batch_id)
        .cloned())
}

pub fn blocks(options: BlockQueryOptions) -> io::Result<Vec<BlockRecord>> {
    let store = NodeStore::new(options.data_dir);
    let limit = bounded_read_query_limit(options.limit, "blocks")?;
    store.read_blocks_window(options.from_height, limit)
}

pub fn account_tx(mut options: AccountTxQueryOptions) -> io::Result<AccountTxReport> {
    options.address = normalize_reader_address("address", &options.address)?;
    validate_account_tx_query(&options)?;
    let scan_limit = bounded_read_query_limit(options.limit, "account_tx")?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let block_log = store.read_blocks()?;
    if let Some(rows) =
        read_usable_account_tx_disk_rows(&store, &genesis, &block_log, &options.address)
    {
        return Ok(account_tx_from_rows(options, scan_limit, &genesis, rows));
    }
    account_tx_scan(options, scan_limit, &store, &genesis, &block_log)
}

/// `tx_role` of an `account_tx` row that credits a transparent account from a
/// shielded pool.
pub const ACCOUNT_TX_ROLE_SHIELDED_WITHDRAWAL: &str = "shielded_withdrawal";
const ORCHARD_WITHDRAW_ACTION_KIND: &str = "orchard_withdraw_v1";
const ASSET_ORCHARD_EGRESS_ACTION_KIND: &str = "asset_orchard_egress_v1";
const ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_KIND: &str = "asset_orchard_private_egress_v1";

/// Blocks committed after `tip_hash`, or `None` when `tip_hash` is not on the
/// local chain.
fn account_tx_index_lag_blocks(block_log: &BlockLog, tip_hash: &str) -> Option<u64> {
    if tip_hash == block_log.tip_hash() {
        return Some(0);
    }
    account_tx_index_extension_start(block_log, tip_hash)
        .map(|start| (block_log.blocks.len() - start) as u64)
}

fn account_tx_index_extension_start(block_log: &BlockLog, index_tip_hash: &str) -> Option<usize> {
    if index_tip_hash == block_log.tip_hash() {
        return Some(block_log.blocks.len());
    }
    if index_tip_hash == "genesis" {
        return Some(0);
    }
    block_log
        .blocks
        .iter()
        .position(|block| block.header.block_hash == index_tip_hash)
        .map(|index| index + 1)
}

pub fn account_tx_index_status(
    options: AccountTxIndexOptions,
) -> io::Result<AccountTxIndexStatusReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let block_log = store.read_blocks()?;
    let index_path = account_tx_index_path(store.data_dir());
    let current_tip_hash = logical_tip_hash(&store, &block_log)?;
    let current_tip_height = block_log.blocks.last().map(|block| block.header.height);
    let disk_status = account_tx_disk_index_status_fields(&store, &genesis, &block_log)?;
    match read_account_tx_index_file(&index_path) {
        Ok(index) => {
            let reason = account_tx_index_matches_chain(&index, &genesis, &store, &block_log).err();
            Ok(AccountTxIndexStatusReport {
                schema: "postfiat-account-tx-index-status-v1".to_string(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                index_path: ACCOUNT_TX_INDEX_FILE.to_string(),
                disk_index_path: ACCOUNT_TX_DISK_INDEX_FILE.to_string(),
                index_present: true,
                index_usable: reason.is_none(),
                reason,
                disk_index_present: disk_status.present,
                disk_index_usable: disk_status.usable,
                disk_index_reason: disk_status.reason,
                indexed_from_height: index.indexed_from_height,
                indexed_to_height: index.indexed_to_height,
                indexed_block_count: index.indexed_block_count,
                indexed_row_count: index.indexed_row_count,
                account_count: index.account_count,
                disk_account_shard_count: disk_status.account_shard_count,
                index_lag_blocks: account_tx_index_lag_blocks(&block_log, &index.tip_hash),
                tip_hash: index.tip_hash,
                current_tip_hash,
                current_tip_height,
                disk_indexed_from_height: disk_status.indexed_from_height,
                disk_indexed_to_height: disk_status.indexed_to_height,
                disk_tip_hash: disk_status.tip_hash,
                disk_index_lag_blocks: disk_status.lag_blocks,
            })
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(AccountTxIndexStatusReport {
            schema: "postfiat-account-tx-index-status-v1".to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            index_path: ACCOUNT_TX_INDEX_FILE.to_string(),
            disk_index_path: ACCOUNT_TX_DISK_INDEX_FILE.to_string(),
            index_present: false,
            index_usable: false,
            reason: Some("account_tx index file is absent".to_string()),
            disk_index_present: disk_status.present,
            disk_index_usable: disk_status.usable,
            disk_index_reason: disk_status.reason,
            indexed_from_height: None,
            indexed_to_height: None,
            indexed_block_count: 0,
            indexed_row_count: 0,
            account_count: 0,
            disk_account_shard_count: disk_status.account_shard_count,
            index_lag_blocks: None,
            tip_hash: String::new(),
            current_tip_hash,
            current_tip_height,
            disk_indexed_from_height: disk_status.indexed_from_height,
            disk_indexed_to_height: disk_status.indexed_to_height,
            disk_tip_hash: disk_status.tip_hash,
            disk_index_lag_blocks: disk_status.lag_blocks,
        }),
        Err(error) => Err(error),
    }
}

struct AccountTxDiskIndexStatusFields {
    present: bool,
    usable: bool,
    reason: Option<String>,
    account_shard_count: u64,
    indexed_from_height: Option<u64>,
    indexed_to_height: Option<u64>,
    tip_hash: String,
    lag_blocks: Option<u64>,
}

fn account_tx_disk_index_status_fields(
    store: &NodeStore,
    genesis: &Genesis,
    block_log: &BlockLog,
) -> io::Result<AccountTxDiskIndexStatusFields> {
    match read_account_tx_disk_index_file(&account_tx_disk_index_path(store.data_dir())) {
        Ok(index) => {
            let reason = account_tx_disk_index_matches_chain(&index, genesis, store, block_log).err();
            Ok(AccountTxDiskIndexStatusFields {
                present: true,
                usable: reason.is_none(),
                reason,
                account_shard_count: index.account_count,
                indexed_from_height: index.indexed_from_height,
                indexed_to_height: index.indexed_to_height,
                lag_blocks: account_tx_index_lag_blocks(block_log, &index.tip_hash),
                tip_hash: index.tip_hash,
            })
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(AccountTxDiskIndexStatusFields {
                present: false,
                usable: false,
                reason: Some("account_tx disk index file is absent".to_string()),
                account_shard_count: 0,
                indexed_from_height: None,
                indexed_to_height: None,
                tip_hash: String::new(),
                lag_blocks: None,
            })
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            Ok(AccountTxDiskIndexStatusFields {
                present: true,
                usable: false,
                reason: Some(error.to_string()),
                account_shard_count: 0,
                indexed_from_height: None,
                indexed_to_height: None,
                tip_hash: String::new(),
                lag_blocks: None,
            })
        }
        Err(error) => Err(error),
    }
}

fn account_tx_scan(
    options: AccountTxQueryOptions,
    scan_limit: usize,
    store: &NodeStore,
    genesis: &Genesis,
    block_log: &BlockLog,
) -> io::Result<AccountTxReport> {
    let archive = store.read_batch_archive()?;
    let receipts = store.read_receipts()?;
    let receipt_by_tx = receipt_by_tx_id(&receipts, block_log)?;

    let mut block_indexes = block_log
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(index, block)| {
            let height = block.header.height;
            if options
                .from_height
                .is_some_and(|from_height| height < from_height)
            {
                return None;
            }
            if options
                .to_height
                .is_some_and(|to_height| height > to_height)
            {
                return None;
            }
            Some(index)
        })
        .collect::<Vec<_>>();
    // The scan reads at most `scan_limit` blocks, so blocks of the range outside
    // that window are not read: `truncated` then means "possibly incomplete".
    let mut truncated = block_indexes.len() > scan_limit;
    let newest_first = options.from_height.is_none();
    if block_indexes.len() > scan_limit {
        if newest_first {
            block_indexes.drain(..block_indexes.len() - scan_limit);
        } else {
            block_indexes.truncate(scan_limit);
        }
    }

    // Without a start height keep the newest matching rows, as the index does.
    let mut block_rows = Vec::new();
    let mut row_count = 0_usize;
    let mut archive_lookup_count = 0_u64;
    let mut scan_order = block_indexes.clone();
    if newest_first {
        scan_order.reverse();
    }
    for block_index in scan_order {
        let block = &block_log.blocks[block_index];
        match account_tx_source(block) {
            AccountTxSource::None => continue,
            AccountTxSource::ArchivedBatch => archive_lookup_count += 1,
            AccountTxSource::FastPayOnly => {}
        }
        let matching = account_tx_rows_for_block(
            genesis.root_account_hash.is_some(),
            fastpay_index_ledger(store, block)?.as_ref(),
            block,
            &archive,
            &receipt_by_tx,
        )?
        .into_iter()
        .filter(|row| row.from_address == options.address || row.to_address == options.address)
        .collect::<Vec<_>>();
        row_count += matching.len();
        block_rows.push(matching);
        if row_count > scan_limit {
            truncated = true;
            break;
        }
    }
    if newest_first {
        block_rows.reverse();
    }
    let mut rows = block_rows.into_iter().flatten().collect::<Vec<_>>();
    if rows.len() > scan_limit {
        if newest_first {
            rows.drain(..rows.len() - scan_limit);
        } else {
            rows.truncate(scan_limit);
        }
    }

    Ok(AccountTxReport {
        schema: "postfiat-account-tx-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address: options.address,
        from_height: options.from_height,
        to_height: options.to_height,
        scan_limit: scan_limit as u64,
        index_used: false,
        scanned_block_count: block_indexes.len() as u64,
        archive_lookup_count,
        truncated,
        row_count: rows.len() as u64,
        rows,
    })
}

fn account_tx_from_rows(
    options: AccountTxQueryOptions,
    scan_limit: usize,
    genesis: &Genesis,
    rows_for_account: Vec<AccountTxRow>,
) -> AccountTxReport {
    let rows_for_account = rows_for_account
        .into_iter()
        .filter(|row| {
            options
                .from_height
                .is_none_or(|from_height| row.block_height >= from_height)
                && options
                    .to_height
                    .is_none_or(|to_height| row.block_height <= to_height)
        })
        .collect::<Vec<_>>();
    let truncated = rows_for_account.len() > scan_limit;
    let rows = if rows_for_account.len() > scan_limit {
        if options.from_height.is_some() {
            rows_for_account[..scan_limit].to_vec()
        } else {
            rows_for_account[rows_for_account.len() - scan_limit..].to_vec()
        }
    } else {
        rows_for_account
    };
    AccountTxReport {
        schema: "postfiat-account-tx-v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address: options.address,
        from_height: options.from_height,
        to_height: options.to_height,
        scan_limit: scan_limit as u64,
        index_used: true,
        scanned_block_count: 0,
        archive_lookup_count: 0,
        truncated,
        row_count: rows.len() as u64,
        rows,
    }
}

/// Receipts by `tx_id` for the `account_tx` index and archive scan.
///
/// A `tx_id` is unique in the receipt log with one exception. A governance
/// receipt's id is its amendment id (`execute_governance_batch_with_replay`),
/// and a rejected governance operation may be retried under the same id in a
/// later governance batch. The transactional store keeps one receipt per
/// linking block (`receipts_in_block_order`), so that id repeats once per
/// governance block (postfiat-wan-devnet-2: heights 64/66 and 940/941/945).
/// Such a repeat is accepted only when every block linking the id is a
/// governance block and the receipt count equals the link count; the map then
/// holds the latest receipt. Amendment receipts produce no account rows.
/// FastPay rows come from the block's effects. Every other repeat is refused.
fn receipt_by_tx_id<'a>(
    receipts: &'a [Receipt],
    block_log: &BlockLog,
) -> io::Result<HashMap<&'a str, &'a Receipt>> {
    let duplicate = |tx_id: &str| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("receipt log contains duplicate tx_id `{tx_id}`"),
        )
    };
    let mut receipt_by_tx = HashMap::new();
    let mut repeated = BTreeMap::<&str, usize>::new();
    for receipt in receipts {
        if receipt_by_tx
            .insert(receipt.tx_id.as_str(), receipt)
            .is_some()
        {
            *repeated.entry(receipt.tx_id.as_str()).or_insert(1) += 1;
        }
    }
    if repeated.is_empty() {
        return Ok(receipt_by_tx);
    }
    let mut governance_links = BTreeMap::<&str, usize>::new();
    for block in &block_log.blocks {
        for receipt_id in &block.receipt_ids {
            let Some((tx_id, _)) = repeated.get_key_value(receipt_id.as_str()) else {
                continue;
            };
            if block.header.batch_kind != BATCH_KIND_GOVERNANCE {
                return Err(duplicate(tx_id));
            }
            *governance_links.entry(tx_id).or_default() += 1;
        }
    }
    for (tx_id, count) in repeated {
        if governance_links.get(tx_id) != Some(&count) {
            return Err(duplicate(tx_id));
        }
    }
    Ok(receipt_by_tx)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccountTxSource {
    None,
    FastPayOnly,
    ArchivedBatch,
}

/// FastPay effects can accompany any batch, including governance and bridge.
/// Only transparent and shielded batches also contribute rows from the archive.
fn account_tx_source(block: &BlockRecord) -> AccountTxSource {
    match block.header.batch_kind.as_str() {
        BATCH_KIND_TRANSPARENT | BATCH_KIND_SHIELDED => AccountTxSource::ArchivedBatch,
        _ if !block.fastpay_pre_state_effects.is_empty() => AccountTxSource::FastPayOnly,
        _ => AccountTxSource::None,
    }
}

/// Shared by live commits, catch-up, rebuild, archive scans and both `tx` paths.
/// A single order lookup needs neither the batch nor unrelated certificates.
fn collect_account_tx_rows(
    ledger: Option<&LedgerState>,
    block: &BlockRecord,
    tx_id: Option<&str>,
    batch_rows: impl FnOnce() -> io::Result<Vec<AccountTxRow>>,
) -> io::Result<Vec<AccountTxRow>> {
    let source = account_tx_source(block);
    if source == AccountTxSource::None {
        return Ok(Vec::new());
    }
    let effects = account_tx_rows_for_fastpay_effects(ledger, block, tx_id)?;
    if source == AccountTxSource::FastPayOnly || (tx_id.is_some() && !effects.is_empty()) {
        return Ok(effects);
    }
    let mut rows = batch_rows()?;
    if let Some(id) = tx_id {
        rows.retain(|row| row.tx_id == id);
    }
    rows.extend(effects);
    Ok(rows)
}

fn account_tx_rows_for_block(
    account_profile: bool,
    ledger: Option<&LedgerState>,
    block: &BlockRecord,
    archive: &BatchArchive,
    receipt_by_tx: &HashMap<&str, &Receipt>,
) -> io::Result<Vec<AccountTxRow>> {
    collect_account_tx_rows(ledger, block, None, || {
        let entry = archive
            .find(&block.header.batch_kind, &block.header.batch_id)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "block {} references missing {} archive batch `{}`",
                        block.header.height, block.header.batch_kind, block.header.batch_id
                    ),
                )
            })?;
        account_tx_batch_rows(account_profile, block, entry, receipt_by_tx)
    })
}

fn account_tx_batch_rows(
    account_profile: bool,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
    receipt_by_tx: &HashMap<&str, &Receipt>,
) -> io::Result<Vec<AccountTxRow>> {
    match block.header.batch_kind.as_str() {
        BATCH_KIND_TRANSPARENT => account_tx_rows_for_transparent_batch(
            account_profile,
            block,
            archive_entry,
            receipt_by_tx,
        ),
        BATCH_KIND_SHIELDED => {
            account_tx_rows_for_shielded_batch(account_profile, block, archive_entry, receipt_by_tx)
        }
        _ => Ok(Vec::new()),
    }
}

fn fastpay_order_tx_finality_from_store(
    store: &NodeStore,
    genesis: &Genesis,
    order_hash: &str,
    history: &FinalityHistory,
) -> io::Result<Option<TxFinalityReport>> {
    let found = if let Some(entry) = store.read_fastpay_order_index_entry(order_hash)? {
        let block = store
            .read_blocks_window(Some(entry.block_height), 1)?
            .into_iter()
            .find(|b| b.header.height == entry.block_height);
        block.and_then(|b| {
            let effect = b
                .fastpay_pre_state_effects
                .get(entry.effect_index as usize)
                .cloned()?;
            Some((b, effect, entry.effect_index as u64))
        })
    } else if store.transactional_storage_active()? {
        None
    } else {
        let blocks = store.read_blocks()?;
        blocks.blocks.into_iter().find_map(|b| {
            let found = b
                .fastpay_pre_state_effects
                .iter()
                .enumerate()
                .find(|(_, effect)| {
                    matches!(
                        &effect.decision,
                        postfiat_types::FastPayRecoveryDecisionV1::Confirmed { order_digest, .. }
                            if order_digest == order_hash
                    )
                })
                .map(|(idx, effect)| (effect.clone(), idx as u64));
            found.map(|(effect, idx)| (b, effect, idx))
        })
    };
    let Some((block, effect, effect_index)) = found else {
        return Ok(None);
    };
    let transaction_rows = tx_finality_transaction_rows(
        store,
        genesis.root_account_hash.is_some(),
        &block,
        order_hash,
        |block| history.receipts_of(block),
    )?;
    let fee = match effect.certificate.as_ref() {
        Some(postfiat_types::FastPayCertificateV1::Transfer(cert)) => cert.order.fee,
        Some(postfiat_types::FastPayCertificateV1::Unwrap(cert)) => cert.order.fee,
        None => 0,
    };
    let receipt = Receipt::accepted(order_hash.to_string(), "FastPay v3 order confirmed")
        .with_fee_policy(fee, fee, 0, 0);
    let proof_id = tx_finality_proof_id(genesis, &receipt, effect_index, &block)?;
    Ok(Some(TxFinalityReport {
        schema: "postfiat-tx-finality-v1".to_string(),
        proof_id,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        tx_id: order_hash.to_string(),
        confirmed: true,
        verification_mode: "fastpay_version_fence_v1".to_string(),
        receipt,
        receipt_index: effect_index,
        receipt_count: block.receipt_ids.len() as u64,
        block,
        block_log_verified: false,
        block_count: history.block_count,
        tip_hash: history.tip_hash.clone(),
        tip_state_root: history.tip_state_root.clone(),
        transaction_rows,
    }))
}

fn fastpay_index_ledger(store: &NodeStore, block: &BlockRecord) -> io::Result<Option<LedgerState>> {
    if block
        .fastpay_pre_state_effects
        .iter()
        .filter_map(|f| f.certificate.as_ref())
        .any(|c| c.recovery().owner_key_epoch.is_some())
    {
        return store.read_ledger().map(Some);
    }
    Ok(None)
}

fn fastpay_address_from_pubkey_hex(pubkey_hex: &str) -> io::Result<String> {
    let bytes = hex_to_bytes(pubkey_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid FastPay public key hex: {error}"),
        )
    })?;
    Ok(address_from_public_key(&bytes))
}

fn account_tx_rows_for_fastpay_effects(
    ledger: Option<&LedgerState>,
    block: &BlockRecord,
    tx_id: Option<&str>,
) -> io::Result<Vec<AccountTxRow>> {
    let mut rows = Vec::new();
    for (effect_index, effect) in block.fastpay_pre_state_effects.iter().enumerate() {
        let postfiat_types::FastPayRecoveryDecisionV1::Confirmed { order_digest, .. } =
            &effect.decision
        else {
            continue;
        };
        if tx_id.is_some_and(|id| id != order_digest) {
            continue;
        }
        let effect_index = if effect
            .certificate
            .as_ref()
            .is_some_and(|c| c.recovery().owner_key_epoch.is_some())
        {
            block
                .receipt_ids
                .iter()
                .position(|id| id == order_digest)
                .unwrap_or(effect_index)
        } else {
            effect_index
        };
        rows.extend(account_tx_rows_for_fastpay_effect(
            ledger,
            block,
            effect,
            effect_index as u64,
        )?);
    }
    Ok(rows)
}

fn account_tx_rows_for_fastpay_effect(
    ledger: Option<&LedgerState>,
    block: &BlockRecord,
    effect: &postfiat_types::FastPayVersionFenceV1,
    effect_index: u64,
) -> io::Result<Vec<AccountTxRow>> {
    let postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
        order_digest,
        certificate_digest,
    } = &effect.decision
    else {
        return Ok(Vec::new());
    };
    let Some(certificate) = effect.certificate.as_ref() else {
        return Ok(Vec::new());
    };
    let address_for = |hex: &str| -> io::Result<String> {
        if certificate.recovery().owner_key_epoch.is_some() {
            let ledger = ledger.ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "missing FastPay account ledger")
            })?;
            let key = hex_to_bytes(hex).map_err(invalid_data)?;
            // Certified object descriptors carry their owner. Ordinary keys
            // use the historical appointment index, even after rotation.
            if let Some(descriptor) =
                postfiat_types::root_accounts::object_key::ObjectKey::decode(&key)
            {
                postfiat_crypto_provider::signature::validate_public_key(
                    descriptor.scheme,
                    descriptor.public_key,
                )
                .map_err(invalid_data)?;
                return Ok(descriptor.owner.to_string());
            }
            let fingerprint = postfiat_types::root_accounts::everyday_key_fingerprint(&key);
            return ledger
                .everyday_key_owners
                .as_ref()
                .and_then(|owners| owners.get(&fingerprint))
                .map(|binding| binding.owner.clone())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "missing FastPay account binding",
                    )
                });
        }
        fastpay_address_from_pubkey_hex(hex)
    };
    let mut rows = Vec::new();
    match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(cert) => {
            let from_address = address_for(&cert.owner_pubkey_hex)?;
            let memo_hash = payment_memos_hash(&cert.order.memos);
            let memo_count = Some(cert.order.memos.len() as u64);
            let memo_bytes = Some(
                cert.order
                    .memos
                    .iter()
                    .map(|memo| {
                        (memo.memo_type.len() + memo.memo_format.len() + memo.memo_data.len()) / 2
                    })
                    .sum::<usize>() as u64,
            );
            let memos = Some(payment_memo_views(&cert.order.memos));
            for (output_index, output) in cert.order.outputs.iter().enumerate() {
                let to_address = address_for(&output.owner_pubkey_hex)?;
                let tx_role = if from_address == to_address {
                    "fastpay_self_transfer"
                } else {
                    "fastpay_transfer"
                };
                rows.push(AccountTxRow {
                    tx_id: order_digest.clone(),
                    block_height: block.header.height,
                    batch_kind: "fastpay".to_string(),
                    batch_id: effect.lock_id.clone(),
                    transaction_index: effect_index,
                    transaction_kind: "owned_transfer_v3".to_string(),
                    from_address: from_address.clone(),
                    to_address,
                    amount: output.value,
                    fee: if output_index == 0 { cert.order.fee } else { 0 },
                    sequence: cert.order.nonce,
                    memo_hash: memo_hash.clone(),
                    memo_count,
                    memo_bytes,
                    memos: memos.clone(),
                    asset_id: (output.asset != postfiat_types::NATIVE_PFT_ASSET)
                        .then(|| output.asset.clone()),
                    issuer: None,
                    trustline_authorized: None,
                    trustline_frozen: None,
                    nft_id: None,
                    nft_issuer_transfer_fee: None,
                    nft_collection_flags: None,
                    escrow_id: None,
                    offer_id: None,
                    tx_role: Some(tx_role.to_string()),
                    counterparty_offer_id: None,
                    fill_index: Some(output_index as u64),
                    condition_hash: None,
                    order_hash: Some(order_digest.clone()),
                    certificate_digest: Some(certificate_digest.clone()),
                    fastpay_lock_id: Some(effect.lock_id.clone()),
                    accepted: Some(true),
                    receipt_code: Some("accepted".to_string()),
                });
            }
        }
        postfiat_types::FastPayCertificateV1::Unwrap(cert) => {
            let from_address = address_for(&cert.owner_pubkey_hex)?;
            let memo_hash = payment_memos_hash(&cert.order.memos);
            let memo_count = Some(cert.order.memos.len() as u64);
            let memo_bytes = Some(
                cert.order
                    .memos
                    .iter()
                    .map(|memo| {
                        (memo.memo_type.len() + memo.memo_format.len() + memo.memo_data.len()) / 2
                    })
                    .sum::<usize>() as u64,
            );
            let memos = Some(payment_memo_views(&cert.order.memos));
            rows.push(AccountTxRow {
                tx_id: order_digest.clone(),
                block_height: block.header.height,
                batch_kind: "fastpay".to_string(),
                batch_id: effect.lock_id.clone(),
                transaction_index: effect_index,
                transaction_kind: "owned_unwrap_v3".to_string(),
                from_address,
                to_address: cert.order.to_address.clone(),
                amount: cert.order.amount,
                fee: cert.order.fee,
                sequence: cert.order.nonce,
                memo_hash,
                memo_count,
                memo_bytes,
                memos,
                asset_id: (cert.order.asset != postfiat_types::NATIVE_PFT_ASSET)
                    .then(|| cert.order.asset.clone()),
                issuer: None,
                trustline_authorized: None,
                trustline_frozen: None,
                nft_id: None,
                nft_issuer_transfer_fee: None,
                nft_collection_flags: None,
                escrow_id: None,
                offer_id: None,
                tx_role: Some("fastpay_unwrap".to_string()),
                counterparty_offer_id: None,
                fill_index: None,
                condition_hash: None,
                order_hash: Some(order_digest.clone()),
                certificate_digest: Some(certificate_digest.clone()),
                fastpay_lock_id: Some(effect.lock_id.clone()),
                accepted: Some(true),
                receipt_code: Some("accepted".to_string()),
            });
        }
    }
    Ok(rows)
}

/// Minimal view of an archived shielded batch: only the action list, so the
/// index never depends on decoding action kinds it does not index.
#[derive(Deserialize)]
struct ShieldedBatchActionsView {
    #[serde(default)]
    actions: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct OrchardActionPoolIdView {
    pool_id: String,
}

struct ShieldedWithdrawalCredit {
    transaction_kind: &'static str,
    pool_id: String,
    to: String,
    amount: u64,
    fee: u64,
    asset_id: Option<String>,
}

/// Rows for shielded-pool exits that credit a transparent account: native PFT
/// `orchard_withdraw_v1`, and issued-asset `asset_orchard_egress_v1` /
/// `asset_orchard_private_egress_v1`. `transaction_index` is the action index,
/// which is also the action's receipt index in the block.
fn account_tx_rows_for_shielded_batch(
    account_profile: bool,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
    receipt_by_tx: &HashMap<&str, &Receipt>,
) -> io::Result<Vec<AccountTxRow>> {
    let batch: ShieldedBatchActionsView = parse_archived_payload(block, archive_entry)?;
    let direct: BTreeSet<&str> = block.fastpay_pre_state_effects.iter().filter_map(|effect| match &effect.decision {
        postfiat_types::FastPayRecoveryDecisionV1::Confirmed {order_digest,..} if account_profile => Some(order_digest.as_str()), _=>None
    }).collect();
    let positions = block.receipt_ids.iter().enumerate().filter(|(_,id)|!direct.contains(id.as_str())).collect::<Vec<_>>();
    let mut rows = Vec::new();
    for (action_index, action) in batch.actions.iter().enumerate() {
        let pq = action.get("kind").and_then(|k| k.as_str()) == Some("pq_payment_v1");
        let withdrawal = shielded_withdrawal_credit(block, action_index, action)?;
        if withdrawal.is_none() && !pq {
            continue;
        }
        let (receipt_index, tx_id) = positions.get(action_index).copied().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for shielded action {}",
                    block.header.height, action_index
                ),
            )
        })?;
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        let row =
            |kind: &str, from, to, amount, fee, sequence, asset_id, role: &str| AccountTxRow {
                tx_id: tx_id.clone(),
                block_height: block.header.height,
                batch_kind: block.header.batch_kind.clone(),
                batch_id: block.header.batch_id.clone(),
                transaction_index: receipt_index as u64,
                transaction_kind: kind.to_owned(),
                from_address: from,
                to_address: to,
                amount,
                fee,
                sequence,
                memo_hash: None,
                memo_count: None,
                memo_bytes: None,
                memos: None,
                asset_id,
                issuer: None,
                trustline_authorized: None,
                trustline_frozen: None,
                nft_id: None,
                nft_issuer_transfer_fee: None,
                nft_collection_flags: None,
                escrow_id: None,
                offer_id: None,
                tx_role: Some(role.to_owned()),
                counterparty_offer_id: None,
                fill_index: None,
                condition_hash: None,
                order_hash: None,
                certificate_digest: None,
                fastpay_lock_id: None,
                accepted: receipt.map(|receipt| receipt.accepted),
                receipt_code: receipt.map(|receipt| receipt.code.clone()),
            };
        if let Some(w) = withdrawal {
            rows.push(row(
                w.transaction_kind,
                w.pool_id,
                w.to,
                w.amount,
                w.fee,
                0,
                w.asset_id,
                ACCOUNT_TX_ROLE_SHIELDED_WITHDRAWAL,
            ));
            continue;
        }
        // Only an accepted action has public effects. In particular, M2
        // archived verified, inactive payments with a rejection receipt.
        if !receipt.is_some_and(|r| r.accepted) {
            continue;
        }
        use postfiat_types::pq_payment::{Mode, POOL_ID};
        let ShieldedAction::PqPaymentV1(payment) =
            ShieldedAction::deserialize(action).map_err(invalid_data)?
        else {
            unreachable!("checked PQ action kind")
        };
        let (terms, _, inner) = payment
            .parts()
            .map_err(|code| io::Error::new(io::ErrorKind::InvalidData, code))?;
        let amount =
            |offset: usize| u64::from_le_bytes(inner[offset..offset + 8].try_into().unwrap());
        let issue = (terms.asset != [0; 48]).then(|| bytes_to_hex(&terms.asset));
        if let Some(auth) = terms.account {
            let source = format!("pf{}", bytes_to_hex(&auth.id));
            rows.push(row(
                "pq_payment_v1",
                source,
                POOL_ID.into(),
                amount(56),
                if issue.is_some() { terms.public_fee } else { amount(104) },
                auth.sequence,
                issue.clone(),
                "shielded_deposit",
            ));
        }
        if terms.mode == Mode::Exit {
            rows.push(row(
                "pq_payment_v1",
                POOL_ID.into(),
                format!("pf{}", bytes_to_hex(&inner[84..104])),
                amount(64),
                amount(104),
                0,
                issue,
                ACCOUNT_TX_ROLE_SHIELDED_WITHDRAWAL,
            ));
        }
    }
    Ok(rows)
}

fn shielded_withdrawal_credit(
    block: &BlockRecord,
    action_index: usize,
    action: &serde_json::Value,
) -> io::Result<Option<ShieldedWithdrawalCredit>> {
    fn decode<T: serde::de::DeserializeOwned>(
        block: &BlockRecord,
        action_index: usize,
        action: &serde_json::Value,
    ) -> io::Result<T> {
        T::deserialize(action).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} shielded action {action_index} payload parse failed: {error}",
                    block.header.height
                ),
            )
        })
    }
    let kind = action
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let credit = match kind {
        ORCHARD_WITHDRAW_ACTION_KIND => {
            let payload: OrchardWithdrawActionPayload = decode(block, action_index, action)?;
            // Execution rejects an action whose JSON does not parse, so the
            // default pool id only ever labels a rejected row.
            let pool_id = serde_json::from_str::<OrchardActionPoolIdView>(&payload.action_json)
                .map(|view| view.pool_id)
                .unwrap_or_else(|_| ORCHARD_DEFAULT_POOL_ID.to_string());
            ShieldedWithdrawalCredit {
                transaction_kind: ORCHARD_WITHDRAW_ACTION_KIND,
                pool_id,
                to: payload.to,
                amount: payload.amount,
                fee: payload.fee,
                asset_id: None,
            }
        }
        ASSET_ORCHARD_EGRESS_ACTION_KIND => {
            let payload: AssetOrchardEgressActionPayload = decode(block, action_index, action)?;
            ShieldedWithdrawalCredit {
                transaction_kind: ASSET_ORCHARD_EGRESS_ACTION_KIND,
                pool_id: payload.pool_id,
                to: payload.to,
                amount: payload.amount,
                fee: 0,
                asset_id: Some(payload.asset_id),
            }
        }
        ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_KIND => {
            let payload: AssetOrchardPrivateEgressActionPayload =
                decode(block, action_index, action)?;
            ShieldedWithdrawalCredit {
                transaction_kind: ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_KIND,
                pool_id: payload.pool_id,
                to: payload.to,
                amount: payload.amount,
                fee: payload.fee,
                asset_id: Some(payload.asset_id),
            }
        }
        _ => return Ok(None),
    };
    // A malformed recipient, pool or asset id can only come from an action
    // that execution rejected with no balance effect; such a row could not be
    // queried or validated, so it is not indexed.
    let asset_id_ok = credit
        .asset_id
        .as_deref()
        .is_none_or(|asset_id| is_lower_hex_of_len(asset_id, ISSUED_ASSET_ID_HEX_LEN));
    if !asset_id_ok
        || !account_tx_key_is_clean(&credit.to)
        || !account_tx_key_is_clean(&credit.pool_id)
    {
        return Ok(None);
    }
    Ok(Some(credit))
}

fn account_tx_key_is_clean(value: &str) -> bool {
    !value.is_empty()
        && value == value.trim()
        && !value.chars().any(char::is_control)
        && value.len() <= MAX_TEXT_FIELD_BYTES
}

fn is_lower_hex_of_len(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

// The submitter pays once for the proof. Each settled receipt credits its
// own recipient, including when one proof contains several deposits for them.
// Use the journal ordinal even if an earlier receipt went to a bridge hold.
fn solana_deposit_rows(
    proof: &AccountTxRow,
    receipt: &Receipt,
    public_values: &[u8],
) -> io::Result<Vec<AccountTxRow>> {
    let journal = postfiat_types::SolanaDepositPublicValues::decode(public_values)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut rows = Vec::new();
    for (index, deposit) in journal.receipts.into_iter().enumerate() {
        let reference = format!("solana_deposit:{}", deposit.deposit_id);
        if receipt.bridge_hold_events.iter().any(|event| event.source_reference == reference) {
            continue;
        }
        rows.push(AccountTxRow {
            transaction_kind: "solana_deposit".into(),
            tx_role: Some("bridge_credit".into()),
            fill_index: Some(index as u64),
            from_address: "solana".into(),
            to_address: deposit.recipient,
            amount: deposit.amount_atoms,
            fee: 0,
            sequence: 0,
            ..proof.clone()
        });
    }
    Ok(rows)
}

fn account_tx_rows_for_transparent_batch(
    account_profile: bool,
    block: &BlockRecord,
    archive_entry: &BatchArchiveEntry,
    receipt_by_tx: &HashMap<&str, &Receipt>,
) -> io::Result<Vec<AccountTxRow>> {
    let batch: TransactionBatch = parse_archived_payload(block, archive_entry)?;
    let positions = account_profile.then(|| {
        block
            .receipt_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (id.as_str(), index))
            .collect::<HashMap<_, _>>()
    });
    let receipt_position = |payload_index: usize, id: &str| -> io::Result<usize> {
        match &positions {
            None => Ok(payload_index),
            Some(index) => index.get(id).copied().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("missing ordered receipt for {id}"),
                )
            }),
        }
    };
    let mut rows = Vec::new();
    for (transaction_index, transfer) in batch.transactions.iter().enumerate() {
        let unsigned = &transfer.unsigned;
        let expected_tx_id = transfer_tx_id(transfer);
        let transaction_index = receipt_position(transaction_index, &expected_tx_id)?;
        let tx_id = block.receipt_ids.get(transaction_index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for transparent transaction {}",
                    block.header.height, transaction_index
                ),
            )
        })?;
        if tx_id != &expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} receipt id for transaction {} does not match transfer id",
                    block.header.height, transaction_index
                ),
            ));
        }
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        rows.push(AccountTxRow {
            tx_id: tx_id.clone(),
            block_height: block.header.height,
            batch_kind: block.header.batch_kind.clone(),
            batch_id: block.header.batch_id.clone(),
            transaction_index: transaction_index as u64,
            transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
            from_address: unsigned.from.clone(),
            to_address: unsigned.to.clone(),
            amount: unsigned.amount,
            fee: unsigned.fee,
            sequence: unsigned.sequence,
            memo_hash: None,
            memo_count: None,
            memo_bytes: None,
            memos: None,
            asset_id: None,
            issuer: None,
            trustline_authorized: None,
            trustline_frozen: None,
            nft_id: None,
            nft_issuer_transfer_fee: None,
            nft_collection_flags: None,
            escrow_id: None,
            offer_id: None,
            tx_role: None,
            counterparty_offer_id: None,
            fill_index: None,
            condition_hash: None,
            order_hash: None,
            certificate_digest: None,
            fastpay_lock_id: None,
            accepted: receipt.map(|receipt| receipt.accepted),
            receipt_code: receipt.map(|receipt| receipt.code.clone()),
        });
    }
    for (payment_index, payment) in batch.payments_v2.iter().enumerate() {
        let transaction_index = batch.transactions.len().saturating_add(payment_index);
        let unsigned = &payment.unsigned;
        let expected_tx_id = payment_v2_tx_id(payment);
        let transaction_index = receipt_position(transaction_index, &expected_tx_id)?;
        let tx_id = block.receipt_ids.get(transaction_index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for payment_v2 transaction {}",
                    block.header.height, transaction_index
                ),
            )
        })?;
        if tx_id != &expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} receipt id for payment_v2 transaction {} does not match payment id",
                    block.header.height, transaction_index
                ),
            ));
        }
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        rows.push(AccountTxRow {
            tx_id: tx_id.clone(),
            block_height: block.header.height,
            batch_kind: block.header.batch_kind.clone(),
            batch_id: block.header.batch_id.clone(),
            transaction_index: transaction_index as u64,
            transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
            from_address: unsigned.from.clone(),
            to_address: unsigned.to.clone(),
            amount: unsigned.amount,
            fee: unsigned.fee,
            sequence: unsigned.sequence,
            memo_hash: payment_v2_memo_hash(payment),
            memo_count: Some(unsigned.memos.len() as u64),
            memo_bytes: Some(unsigned.memo_bytes() as u64),
            memos: Some(payment_v2_memo_views(payment)),
            asset_id: None,
            issuer: None,
            trustline_authorized: None,
            trustline_frozen: None,
            nft_id: None,
            nft_issuer_transfer_fee: None,
            nft_collection_flags: None,
            escrow_id: None,
            offer_id: None,
            tx_role: None,
            counterparty_offer_id: None,
            fill_index: None,
            condition_hash: None,
            order_hash: None,
            certificate_digest: None,
            fastpay_lock_id: None,
            accepted: receipt.map(|receipt| receipt.accepted),
            receipt_code: receipt.map(|receipt| receipt.code.clone()),
        });
    }
    for (asset_index, transaction) in batch.asset_transactions.iter().enumerate() {
        let transaction_index = batch
            .transactions
            .len()
            .saturating_add(batch.payments_v2.len())
            .saturating_add(asset_index);
        let unsigned = &transaction.unsigned;
        let expected_tx_id = asset_transaction_tx_id(transaction);
        let transaction_index = receipt_position(transaction_index, &expected_tx_id)?;
        let tx_id = block.receipt_ids.get(transaction_index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for asset transaction {}",
                    block.header.height, transaction_index
                ),
            )
        })?;
        if tx_id != &expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} receipt id for asset transaction {} does not match asset tx id",
                    block.header.height, transaction_index
                ),
            ));
        }
        let (
            from_address,
            to_address,
            amount,
            asset_id,
            issuer,
            trustline_authorized,
            trustline_frozen,
        ) = match &unsigned.operation {
            AssetTransactionOperation::AssetCreate(operation) => {
                let asset_id = postfiat_types::issued_asset_id(
                    &unsigned.chain_id,
                    &operation.issuer,
                    &operation.code,
                    operation.version,
                )
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                (
                    unsigned.source.clone(),
                    operation.issuer.clone(),
                    0,
                    Some(asset_id),
                    Some(operation.issuer.clone()),
                    None,
                    None,
                )
            }
            AssetTransactionOperation::TrustSet(operation) => (
                unsigned.source.clone(),
                operation.account.clone(),
                0,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                Some(operation.authorized),
                Some(operation.frozen),
            ),
            AssetTransactionOperation::IssuedPayment(operation) => (
                operation.from.clone(),
                operation.to.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::IssuedPaymentV2(operation) => (
                operation.from.clone(),
                operation.to.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::RecoverOwnedObject(op) => (op.account.clone(), op.account.clone(), op.amount, None, None, None, None),
            AssetTransactionOperation::RootPayment(op) => (
                op.account.clone(), op.recipient.clone(), op.amount, None, None, None, None,
            ),
            AssetTransactionOperation::SetFastPayGuard(op) => (
                unsigned.source.clone(),
                op.account.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::FundProtection(op) => (
                op.funder.clone(),
                op.recipient.clone(),
                op.amount,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::AppointEverydayKey(op)
            | AssetTransactionOperation::ReplaceEverydayKey(op) => (
                unsigned.source.clone(),
                op.account.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::AccountSet(operation) => (
                unsigned.source.clone(),
                operation.account.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::AssetBurn(operation) => (
                operation.owner.clone(),
                operation.issuer.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::AssetClawback(operation) => (
                operation.owner.clone(),
                operation.issuer.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::NavAssetRegister(operation) => (
                unsigned.source.clone(),
                operation.issuer.clone(),
                0,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::NavReserveSubmit(operation) => (
                operation.submitter.clone(),
                operation.issuer.clone(),
                operation.verified_net_assets,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::NavReserveChallenge(operation) => (
                operation.challenger.clone(),
                operation.challenger.clone(),
                0,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::NavEpochFinalize(operation) => (
                operation.issuer.clone(),
                operation.issuer.clone(),
                0,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::MarketOpsPolicyRegister(operation) => (
                operation.issuer.clone(),
                operation.issuer.clone(),
                0,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::MarketOpsFinalize(operation) => (
                operation.issuer.clone(),
                operation.issuer.clone(),
                0,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::FxFixRegisterV1(operation) => (
                operation.operator.clone(),
                operation.packet.packet_hash.clone(),
                0,
                Some(operation.packet.base_asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::FxFixPauseV1(operation) => (
                operation.operator.clone(),
                operation.fix_packet_hash.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::FxFixReservationCreateV1(operation) => (
                operation.operator.clone(),
                operation.action_binding_hash.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::FxFixReservationReleaseV1(operation) => (
                operation.operator.clone(),
                operation.reservation_id.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::NavMintAtNav(operation) => (
                operation.issuer.clone(),
                operation.to.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::NavRedeemAtNav(operation) => (
                operation.owner.clone(),
                operation.issuer.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::NavHalt(operation) => (
                operation.issuer.clone(),
                operation.issuer.clone(),
                0,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::YoloTargetRegisterV1(operation) => (
                operation.registrant.clone(), operation.registrant.clone(), 0, None, None, None, None,
            ),
            AssetTransactionOperation::YoloTargetSubmitV1(operation) => (
                operation.submitter.clone(), operation.submitter.clone(), 0, None, None, None, None,
            ),
            AssetTransactionOperation::NavProfileRegister(operation) => (
                operation.registrant.clone(),
                operation.registrant.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::NavRedeemSettle(operation) => (
                operation.issuer.clone(),
                operation.issuer.clone(),
                0,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::NavReserveAttest(operation) => (
                operation.attestor.clone(),
                operation.attestor.clone(),
                0,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::NavAttestorRegister(operation) => (
                operation.attestor.clone(),
                operation.attestor.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::ArcHeaderSync(op) =>
                (op.submitter.clone(), op.policy_hash.clone(), 0, None, None, None, None),
            AssetTransactionOperation::ArcDepositCancel(op) =>
                (op.submitter.clone(), op.evidence_root.clone(), 0, Some(op.asset_id.clone()), None, None, None),
            AssetTransactionOperation::VaultBridgeDepositPropose(operation) => (
                operation.proposer.clone(),
                operation.evidence.vault_id(),
                operation.evidence.amount_atoms,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeDepositChallenge(operation) => (
                operation.challenger.clone(),
                operation.evidence_root.clone(),
                0,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeDepositAttest(operation) => (
                operation.attestor.clone(),
                operation.evidence_root.clone(),
                0,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeDepositFinalize(operation) => (
                operation.finalizer.clone(),
                operation.evidence_root.clone(),
                0,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeDepositClaim(operation) => (
                operation.claimer.clone(),
                operation.recipient.clone(),
                operation.amount_atoms,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::SolanaBridgeProof(operation) => (
                operation.submitter.clone(),
                operation.profile_hash.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeFastIngressLifecycle(operation) => (
                operation.operator.clone(),
                operation.source_assertion_id.clone(),
                0,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeReceiptSubmit(operation) => (
                operation.operator.clone(),
                operation.operator.clone(),
                operation.amount_atoms,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeReceiptCount(operation) => (
                operation.operator.clone(),
                operation.operator.clone(),
                operation.counted_value_atoms,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeMintFromReceipts(operation) => (
                operation.issuer.clone(),
                operation.to.clone(),
                operation.amount_atoms,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeBurnToRedeem(operation) => (
                operation.owner.clone(),
                operation.issuer.clone(),
                operation.amount_atoms,
                Some(operation.asset_id.clone()),
                Some(operation.issuer.clone()),
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeRedeemSettle(operation) => (
                operation.issuer_or_redemption_account.clone(),
                operation.redemption_id.clone(),
                operation.settled_atoms,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeBucketImpair(operation) => (
                operation.operator.clone(),
                operation.bucket_id.clone(),
                operation.updated_counted_value_atoms,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(operation) => (
                operation.operator.clone(),
                operation.nav_asset_id.clone(),
                operation.settlement_amount_atoms,
                Some(operation.settlement_asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapRouteInit(operation) => (
                operation.operator.clone(),
                operation.route_id.clone(),
                0,
                Some(operation.native_nav_asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapPrimarySubscribe(operation) => (
                operation.subscriber.clone(),
                operation.route_id.clone(),
                operation.settlement_value_atoms,
                Some(operation.settlement_asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapRouteInitV2(operation) => (
                operation.operator.clone(),
                operation.route_id.clone(),
                0,
                Some(operation.native_nav_asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapOrderReserve(operation) => (
                operation.subscriber.clone(),
                operation.route_id.clone(),
                operation.mint_amount_atoms,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapOrderRelease(operation) => (
                operation.releaser.clone(),
                operation.route_id.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapPrimarySubscribeV2(operation) => (
                operation.subscriber.clone(),
                operation.route_id.clone(),
                operation.settlement_value_atoms,
                Some(operation.settlement_asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapRedemptionFund(operation) => (
                operation.funder.clone(),
                operation.route_id.clone(),
                operation.amount_atoms,
                Some(operation.settlement_asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapPrimaryRedeem(operation) => (
                operation.owner.clone(),
                operation.settlement_recipient.clone(),
                operation.nav_amount_atoms,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapRouteEpochAdvance(operation) => (
                operation.operator.clone(),
                operation.route_id.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapRoutePause(operation) => (
                operation.operator.clone(),
                operation.route_id.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapRouteBridgePolicyUpdate(operation) => (
                operation.issuer.clone(),
                operation.route_id.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapExportDebit(operation) => (
                operation.owner.clone(),
                operation.ethereum_recipient.clone(),
                operation.amount_atoms,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapDestinationConsume(operation) => (
                operation.operator.clone(),
                operation.packet_hash.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapRefundSource(operation) => (
                operation.operator.clone(),
                operation.packet_hash.clone(),
                0,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::PftlUniswapReturnImport(operation) => (
                operation.operator.clone(),
                operation.pftl_recipient.clone(),
                operation.amount_atoms,
                Some(operation.native_nav_asset_id.clone()),
                None,
                None,
                None,
            ),            AssetTransactionOperation::ExternalLaneReleaseV1(operation) => (
                operation.submitter.clone(),
                operation.recipient.clone(),
                operation.amount_atoms,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::ExternalLaneExportV1(operation) => (
                operation.sender.clone(),
                operation.base_recipient.clone(),
                operation.amount_atoms,
                None,
                None,
                None,
                None,
            ),
            AssetTransactionOperation::BridgeHoldClaim(operation) => (
                operation.recipient.clone(),
                operation.recipient.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
            AssetTransactionOperation::BridgeHoldReturn(operation) => (
                operation.recipient.clone(),
                operation.recipient.clone(),
                operation.amount,
                Some(operation.asset_id.clone()),
                None,
                None,
                None,
            ),
        };
        let (memo_hash, memo_count, memo_bytes) = match &unsigned.operation {
            AssetTransactionOperation::IssuedPaymentV2(operation) => (
                payment_memos_hash(&operation.memos),
                Some(operation.memos.len() as u64),
                Some(operation.memo_bytes() as u64),
            ),
            _ => (None, None, None),
        };
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        let mut row = AccountTxRow {
            tx_id: tx_id.clone(),
            block_height: block.header.height,
            batch_kind: block.header.batch_kind.clone(),
            batch_id: block.header.batch_id.clone(),
            transaction_index: transaction_index as u64,
            transaction_kind: unsigned.transaction_kind.clone(),
            from_address,
            to_address,
            amount,
            fee: unsigned.fee,
            sequence: unsigned.sequence,
            memo_hash,
            memo_count,
            memo_bytes,
            memos: match &unsigned.operation {
                AssetTransactionOperation::IssuedPaymentV2(operation) => Some(payment_memo_views(&operation.memos)),
                _ => None,
            },
            asset_id,
            issuer,
            trustline_authorized,
            trustline_frozen,
            nft_id: None,
            nft_issuer_transfer_fee: None,
            nft_collection_flags: None,
            escrow_id: None,
            offer_id: None,
            tx_role: None,
            counterparty_offer_id: None,
            fill_index: None,
            condition_hash: None,
            order_hash: None,
            certificate_digest: None,
            fastpay_lock_id: None,
            accepted: receipt.map(|receipt| receipt.accepted),
            receipt_code: receipt.map(|receipt| receipt.code.clone()),
        };
        if account_profile {
            match &unsigned.operation {
                AssetTransactionOperation::SolanaBridgeProof(op)
                    if op.proof_kind == postfiat_types::SOLANA_DEPOSIT_PROOF =>
                {
                    if let Some(receipt) = receipt.filter(|r| r.accepted) {
                        let credits = solana_deposit_rows(&row, receipt, &op.public_values)?;
                        rows.push(row);
                        rows.extend(credits);
                        continue;
                    }
                }
                AssetTransactionOperation::VaultBridgeBurnToRedeem(op)
                    if op.destination_ref.starts_with("solana-spl:") =>
                {
                    row.tx_role = Some("solana_withdrawal".into());
                }
                _ => {}
            }
        }
        rows.push(row);
    }
    for (swap_index, transaction) in batch.atomic_swap_transactions.iter().enumerate() {
        let transaction_index = batch
            .transactions
            .len()
            .saturating_add(batch.payments_v2.len())
            .saturating_add(batch.asset_transactions.len())
            .saturating_add(swap_index);
        let expected_tx_id = atomic_swap_transaction_tx_id(transaction);
        let transaction_index = receipt_position(transaction_index, &expected_tx_id)?;
        let tx_id = block.receipt_ids.get(transaction_index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for atomic swap transaction {}",
                    block.header.height, transaction_index
                ),
            )
        })?;
        if tx_id != &expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} receipt id for atomic swap transaction {} does not match swap tx id",
                    block.header.height, transaction_index
                ),
            ));
        }
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        for (role, leg) in [
            ("leg_0", &transaction.unsigned.leg_0),
            ("leg_1", &transaction.unsigned.leg_1),
        ] {
            rows.push(AccountTxRow {
                tx_id: tx_id.clone(),
                block_height: block.header.height,
                batch_kind: block.header.batch_kind.clone(),
                batch_id: block.header.batch_id.clone(),
                transaction_index: transaction_index as u64,
                transaction_kind: ATOMIC_SWAP_TRANSACTION_KIND.to_string(),
                from_address: leg.owner.clone(),
                to_address: leg.recipient.clone(),
                amount: leg.amount,
                fee: leg.fee,
                sequence: leg.sequence,
                memo_hash: None,
                memo_count: None,
                memo_bytes: None,
                memos: None,
                asset_id: Some(leg.asset_id.clone()),
                issuer: Some(leg.issuer.clone()),
                trustline_authorized: None,
                trustline_frozen: None,
                nft_id: None,
                nft_issuer_transfer_fee: None,
                nft_collection_flags: None,
                escrow_id: None,
                offer_id: None,
                tx_role: Some(role.to_string()),
                counterparty_offer_id: None,
                fill_index: None,
                condition_hash: None,
                order_hash: None,
                certificate_digest: None,
                fastpay_lock_id: None,
                accepted: receipt.map(|receipt| receipt.accepted),
                receipt_code: receipt.map(|receipt| receipt.code.clone()),
            });
        }
    }
    for (escrow_index, transaction) in batch.escrow_transactions.iter().enumerate() {
        let transaction_index = batch
            .transactions
            .len()
            .saturating_add(batch.payments_v2.len())
            .saturating_add(batch.asset_transactions.len())
            .saturating_add(batch.atomic_swap_transactions.len())
            .saturating_add(batch.fastlane_primary_transactions.len())
            .saturating_add(escrow_index);
        let unsigned = &transaction.unsigned;
        let expected_tx_id = escrow_transaction_tx_id(transaction);
        let transaction_index = receipt_position(transaction_index, &expected_tx_id)?;
        let tx_id = block.receipt_ids.get(transaction_index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for escrow transaction {}",
                    block.header.height, transaction_index
                ),
            )
        })?;
        if tx_id != &expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} receipt id for escrow transaction {} does not match escrow tx id",
                    block.header.height, transaction_index
                ),
            ));
        }
        let (from_address, to_address, amount, asset_id, escrow_id, condition_hash) =
            match &unsigned.operation {
                EscrowTransactionOperation::EscrowCreate(operation) => {
                    let escrow_id = match transaction.account_intent() {
                        Some(intent) => intent.object_id(b"postfiat.escrow.v2"),
                        None => postfiat_types::escrow_id(
                            &unsigned.chain_id, &operation.owner, unsigned.sequence,
                        ),
                    }
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                    let condition_hash = if operation.condition.is_empty() {
                        None
                    } else {
                        Some(
                            postfiat_types::escrow_condition_hash(&operation.condition).map_err(
                                |error| io::Error::new(io::ErrorKind::InvalidData, error),
                            )?,
                        )
                    };
                    (
                        operation.owner.clone(),
                        operation.recipient.clone(),
                        operation.amount,
                        if operation.asset_id == postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID {
                            None
                        } else {
                            Some(operation.asset_id.clone())
                        },
                        escrow_id,
                        condition_hash,
                    )
                }
                // The recipient signs a finish, pays its fee and consumes its
                // sequence. Execution credits the recipient here, but the
                // operation and the receipt do not carry the amount (only the
                // escrow record does), so the row keeps `amount` 0.
                EscrowTransactionOperation::EscrowFinish(operation) => (
                    unsigned.source.clone(),
                    operation.recipient.clone(),
                    0,
                    None,
                    operation.escrow_id.clone(),
                    None,
                ),
                EscrowTransactionOperation::EscrowCancel(operation) => (
                    operation.owner.clone(),
                    operation.owner.clone(),
                    0,
                    None,
                    operation.escrow_id.clone(),
                    None,
                ),
            };
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        rows.push(AccountTxRow {
            tx_id: tx_id.clone(),
            block_height: block.header.height,
            batch_kind: block.header.batch_kind.clone(),
            batch_id: block.header.batch_id.clone(),
            transaction_index: transaction_index as u64,
            transaction_kind: unsigned.transaction_kind.clone(),
            from_address,
            to_address,
            amount,
            fee: unsigned.fee,
            sequence: unsigned.sequence,
            memo_hash: None,
            memo_count: None,
            memo_bytes: None,
            memos: None,
            asset_id,
            issuer: None,
            trustline_authorized: None,
            trustline_frozen: None,
            nft_id: None,
            nft_issuer_transfer_fee: None,
            nft_collection_flags: None,
            escrow_id: Some(escrow_id),
            offer_id: None,
            tx_role: None,
            counterparty_offer_id: None,
            fill_index: None,
            condition_hash,
            order_hash: None,
            certificate_digest: None,
            fastpay_lock_id: None,
            accepted: receipt.map(|receipt| receipt.accepted),
            receipt_code: receipt.map(|receipt| receipt.code.clone()),
        });
    }
    for (nft_index, transaction) in batch.nft_transactions.iter().enumerate() {
        let transaction_index = batch
            .transactions
            .len()
            .saturating_add(batch.payments_v2.len())
            .saturating_add(batch.asset_transactions.len())
            .saturating_add(batch.atomic_swap_transactions.len())
            .saturating_add(batch.fastlane_primary_transactions.len())
            .saturating_add(batch.escrow_transactions.len())
            .saturating_add(nft_index);
        let unsigned = &transaction.unsigned;
        let expected_tx_id = nft_transaction_tx_id(transaction);
        let transaction_index = receipt_position(transaction_index, &expected_tx_id)?;
        let tx_id = block.receipt_ids.get(transaction_index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for nft transaction {}",
                    block.header.height, transaction_index
                ),
            )
        })?;
        if tx_id != &expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} receipt id for nft transaction {} does not match nft tx id",
                    block.header.height, transaction_index
                ),
            ));
        }
        let (
            from_address,
            to_address,
            nft_id,
            issuer,
            nft_issuer_transfer_fee,
            nft_collection_flags,
        ) =
            match &unsigned.operation {
            NftTransactionOperation::NftMint(operation) => {
                let nft_id = postfiat_types::nft_id(
                    &unsigned.chain_id,
                    &operation.issuer,
                    &operation.collection_id,
                    operation.serial,
                )
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                (
                    operation.issuer.clone(),
                    operation.owner.clone(),
                    nft_id,
                    Some(operation.issuer.clone()),
                    None,
                    (operation.collection_flags != 0).then_some(operation.collection_flags),
                )
            }
            NftTransactionOperation::NftTransfer(operation) => (
                operation.from.clone(),
                operation.to.clone(),
                operation.nft_id.clone(),
                if operation.issuer.is_empty() {
                    None
                } else {
                    Some(operation.issuer.clone())
                },
                (operation.issuer_transfer_fee != 0).then_some(operation.issuer_transfer_fee),
                None,
            ),
            NftTransactionOperation::NftOffer(op) => (unsigned.source.clone(), unsigned.source.clone(), op.nft_id.clone(), None, None, None),
            NftTransactionOperation::NftBurn(operation) => (
                operation.owner.clone(),
                operation.owner.clone(),
                operation.nft_id.clone(),
                None,
                None,
                None,
            ),
        };
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        rows.push(AccountTxRow {
            tx_id: tx_id.clone(),
            block_height: block.header.height,
            batch_kind: block.header.batch_kind.clone(),
            batch_id: block.header.batch_id.clone(),
            transaction_index: transaction_index as u64,
            transaction_kind: unsigned.transaction_kind.clone(),
            from_address,
            to_address,
            amount: 0,
            fee: unsigned.fee,
            sequence: unsigned.sequence,
            memo_hash: None,
            memo_count: None,
            memo_bytes: None,
            memos: None,
            asset_id: None,
            issuer,
            trustline_authorized: None,
            trustline_frozen: None,
            nft_id: Some(nft_id),
            nft_issuer_transfer_fee,
            nft_collection_flags,
            escrow_id: None,
            offer_id: None,
            tx_role: None,
            counterparty_offer_id: None,
            fill_index: None,
            condition_hash: None,
            order_hash: None,
            certificate_digest: None,
            fastpay_lock_id: None,
            accepted: receipt.map(|receipt| receipt.accepted),
            receipt_code: receipt.map(|receipt| receipt.code.clone()),
        });
    }
    for (offer_index, transaction) in batch.offer_transactions.iter().enumerate() {
        let transaction_index = batch
            .transactions
            .len()
            .saturating_add(batch.payments_v2.len())
            .saturating_add(batch.asset_transactions.len())
            .saturating_add(batch.atomic_swap_transactions.len())
            .saturating_add(batch.fastlane_primary_transactions.len())
            .saturating_add(batch.escrow_transactions.len())
            .saturating_add(batch.nft_transactions.len())
            .saturating_add(offer_index);
        let unsigned = &transaction.unsigned;
        let expected_tx_id = offer_transaction_tx_id(transaction);
        let transaction_index = receipt_position(transaction_index, &expected_tx_id)?;
        let tx_id = block.receipt_ids.get(transaction_index).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} has no receipt id for offer transaction {}",
                    block.header.height, transaction_index
                ),
            )
        })?;
        if tx_id != &expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "block {} receipt id for offer transaction {} does not match offer tx id",
                    block.header.height, transaction_index
                ),
            ));
        }
        let (from_address, to_address, amount, asset_id, offer_id, tx_role) = match &unsigned.operation {
            OfferTransactionOperation::OfferCreate(operation) => {
                let offer_id = match transaction.account_intent() {
                    Some(intent) => intent.object_id(b"postfiat.offer.v2"),
                    None => postfiat_types::offer_id(
                        &unsigned.chain_id, &operation.owner, unsigned.sequence,
                    ),
                }
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                let asset_id =
                    if operation.taker_gets_asset_id != postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
                    {
                        Some(operation.taker_gets_asset_id.clone())
                    } else if operation.taker_pays_asset_id
                        != postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
                    {
                        Some(operation.taker_pays_asset_id.clone())
                    } else {
                        None
                    };
                (
                    operation.owner.clone(),
                    operation.owner.clone(),
                    operation.taker_gets_amount,
                    asset_id,
                    offer_id,
                    OFFER_TX_ROLE_TAKER.to_string(),
                )
            }
            OfferTransactionOperation::OfferCancel(operation) => (
                operation.owner.clone(),
                operation.owner.clone(),
                0,
                None,
                operation.offer_id.clone(),
                OFFER_TX_ROLE_CANCEL.to_string(),
            ),
            OfferTransactionOperation::OfferPruneIneligible(operation) => (
                operation.pruner.clone(),
                operation.pruner.clone(),
                0,
                None,
                operation
                    .offer_ids
                    .first()
                    .cloned()
                    .unwrap_or_default(),
                "offer_prune_ineligible".to_string(),
            ),
        };
        let receipt = receipt_by_tx.get(tx_id.as_str()).copied();
        let taker_offer_id = offer_id.clone();
        rows.push(AccountTxRow {
            tx_id: tx_id.clone(),
            block_height: block.header.height,
            batch_kind: block.header.batch_kind.clone(),
            batch_id: block.header.batch_id.clone(),
            transaction_index: transaction_index as u64,
            transaction_kind: unsigned.transaction_kind.clone(),
            from_address,
            to_address,
            amount,
            fee: unsigned.fee,
            sequence: unsigned.sequence,
            memo_hash: None,
            memo_count: None,
            memo_bytes: None,
            memos: None,
            asset_id,
            issuer: None,
            trustline_authorized: None,
            trustline_frozen: None,
            nft_id: None,
            nft_issuer_transfer_fee: None,
            nft_collection_flags: None,
            escrow_id: None,
            offer_id: Some(offer_id),
            tx_role: Some(tx_role),
            counterparty_offer_id: None,
            fill_index: None,
            condition_hash: None,
            order_hash: None,
            certificate_digest: None,
            fastpay_lock_id: None,
            accepted: receipt.map(|receipt| receipt.accepted),
            receipt_code: receipt.map(|receipt| receipt.code.clone()),
        });
        if let (OfferTransactionOperation::OfferCreate(_), Some(receipt)) =
            (&unsigned.operation, receipt)
        {
            for fill in &receipt.offer_fills {
                rows.push(AccountTxRow {
                    tx_id: tx_id.clone(),
                    block_height: block.header.height,
                    batch_kind: block.header.batch_kind.clone(),
                    batch_id: block.header.batch_id.clone(),
                    transaction_index: transaction_index as u64,
                    transaction_kind: unsigned.transaction_kind.clone(),
                    from_address: fill.maker_owner.clone(),
                    to_address: fill.taker.clone(),
                    amount: fill.maker_sends_amount,
                    fee: 0,
                    sequence: 0,
                    memo_hash: None,
                    memo_count: None,
                    memo_bytes: None,
                    memos: None,
                    asset_id: if fill.maker_sends_asset_id
                        == postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
                    {
                        None
                    } else {
                        Some(fill.maker_sends_asset_id.clone())
                    },
                    issuer: None,
                    trustline_authorized: None,
                    trustline_frozen: None,
                    nft_id: None,
                    nft_issuer_transfer_fee: None,
                    nft_collection_flags: None,
                    escrow_id: None,
                    offer_id: Some(fill.maker_offer_id.clone()),
                    tx_role: Some(OFFER_TX_ROLE_MAKER.to_string()),
                    counterparty_offer_id: Some(taker_offer_id.clone()),
                    fill_index: Some(fill.fill_index),
                    condition_hash: None,
                    order_hash: None,
                    certificate_digest: None,
                    fastpay_lock_id: None,
                    accepted: Some(receipt.accepted),
                    receipt_code: Some(receipt.code.clone()),
                });
            }
        }
    }
    Ok(rows)
}

fn payment_v2_memo_hash(payment: &SignedPaymentV2) -> Option<String> {
    payment_memos_hash(&payment.unsigned.memos)
}

/// Memo digest shared by `payment_v2` and `issued_payment_v2` account_tx rows,
/// so the same memos yield the same `memo_hash` for native and issued assets.
fn payment_memos_hash(memos: &[postfiat_types::PaymentMemo]) -> Option<String> {
    if memos.is_empty() {
        return None;
    }
    let mut bytes = format!("memo_count={}\n", memos.len()).into_bytes();
    for (index, memo) in memos.iter().enumerate() {
        bytes.extend_from_slice(
            format!(
                "memo[{index}].type_bytes={}\nmemo[{index}].type={}\nmemo[{index}].format_bytes={}\nmemo[{index}].format={}\nmemo[{index}].data_bytes={}\nmemo[{index}].data={}\n",
                memo.memo_type.len() / 2,
                memo.memo_type,
                memo.memo_format.len() / 2,
                memo.memo_format,
                memo.memo_data.len() / 2,
                memo.memo_data
            )
            .as_bytes(),
        );
    }
    Some(hash_hex("postfiat.payment_v2.memo.v1", &bytes))
}

fn payment_v2_memo_views(payment: &SignedPaymentV2) -> Vec<PaymentMemoView> {
    payment_memo_views(&payment.unsigned.memos)
}

fn payment_memo_views(memos: &[postfiat_types::PaymentMemo]) -> Vec<PaymentMemoView> {
    memos.iter()
        .map(|memo| PaymentMemoView {
            memo_type: memo.memo_type.clone(),
            memo_format: memo.memo_format.clone(),
            memo_data: memo.memo_data.clone(),
            memo_type_text: memo_hex_utf8_text(&memo.memo_type),
            memo_format_text: memo_hex_utf8_text(&memo.memo_format),
            memo_data_text: memo_hex_utf8_text(&memo.memo_data),
        })
        .collect()
}

/// The UTF-8 reading of a hex memo field, when it is nonempty and valid UTF-8.
fn memo_hex_utf8_text(hex: &str) -> Option<String> {
    if hex.is_empty() {
        return None;
    }
    String::from_utf8(hex_to_bytes(hex).ok()?).ok()
}

fn validate_account_tx_query(options: &AccountTxQueryOptions) -> io::Result<()> {
    if options.address.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "account_tx address must be nonempty",
        ));
    }
    if options.address != options.address.trim() || options.address.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "account_tx address must not contain leading, trailing, or control whitespace",
        ));
    }
    if options.address.len() > MAX_TEXT_FIELD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "account_tx address must not exceed {MAX_TEXT_FIELD_BYTES} bytes"
            ),
        ));
    }
    if options
        .from_height
        .zip(options.to_height)
        .is_some_and(|(from_height, to_height)| from_height > to_height)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "account_tx from_height must be less than or equal to to_height",
        ));
    }
    Ok(())
}

pub fn create_block_vote(options: BlockVoteOptions) -> io::Result<BlockVoteFile> {
    Ok(create_block_vote_with_timings(options)?.vote)
}

/// Re-execute a profile proposal and reserve its local vote lock before a V2 signature.
pub fn validate_profile_vote_target(
    data_dir: &Path,
    validator: &str,
    batch: &Path,
    proposal: &Path,
    timeout: Option<&Path>,
    height: u64,
) -> io::Result<BlockVoteTargetTimingReport> {
    let store = NodeStore::try_new(data_dir)?;
    let genesis = store.read_genesis()?;
    if genesis.validator_profile.is_none() {
        return Err(invalid_data("expected a validator profile"));
    }
    let checked = block_vote_target_with_timings(
        &store,
        &genesis,
        Some(batch),
        Some(proposal),
        timeout,
        Some(height),
    )?;
    reserve_profile_vote_target(&store, &genesis, &checked.target, validator)?;
    Ok(checked.timings)
}

pub fn create_block_vote_with_timings(
    options: BlockVoteOptions,
) -> io::Result<BlockVoteWithTimingsReport> {
    let total_start = std::time::Instant::now();
    let mut timings = BlockVoteCreationTimingReport {
        schema: "postfiat.block_vote_creation_timing.v1".to_string(),
        ..BlockVoteCreationTimingReport::default()
    };
    if options.verify_block_log {
        let stage_start = std::time::Instant::now();
        verify_blocks(NodeOptions {
            data_dir: options.data_dir.clone(),
        })?;
        timings.verify_block_log_ms = node_timing_elapsed_ms(stage_start);
    }
    let stage_start = std::time::Instant::now();
    let store = NodeStore::new(&options.data_dir);
    timings.store_init_ms = node_timing_elapsed_ms(stage_start);
    let legacy_work_before = store.work_counters();
    let opens_before = postfiat_storage::transactional::transactional_open_counts();
    let transactional_work_store = (store.storage_backend_mode()?.is_transactional()
        && store.transactional_storage_configured()?)
    .then(|| store.transactional_store())
    .transpose()?;
    let transactional_work_before = transactional_work_store
        .as_ref()
        .map(|transactional| transactional.work_counters());

    let stage_start = std::time::Instant::now();
    let genesis = store.read_genesis()?;
    timings.read_genesis_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let target = block_vote_target_with_timings(
        &store,
        &genesis,
        options.batch_file.as_deref(),
        options.proposal_file.as_deref(),
        options.timeout_certificate_file.as_deref(),
        options.block_height,
    )?;
    timings.target_ms = node_timing_elapsed_ms(stage_start);
    let target_breakdown = target.timings;
    let target = target.target;

    let mut vote = create_block_vote_for_target_with_timings(
        &store,
        &genesis,
        target,
        &options.key_file,
        options.validator_id.as_deref(),
        &options.vote_file,
        target_breakdown,
        timings,
        total_start,
    )?;
    let transactional_work = transactional_work_store
        .as_ref()
        .zip(transactional_work_before)
        .map(|(transactional, before)| transactional.work_counters().saturating_delta(before));
    let legacy_work = legacy_work_delta(store.work_counters(), legacy_work_before);
    vote.timings.storage_work = Some(storage_work_report(
        transactional_work,
        legacy_work,
        opens_before,
    ));
    Ok(vote)
}

pub fn create_block_vote_for_verified_proposal(
    options: BlockVoteForVerifiedProposalOptions,
) -> io::Result<BlockVoteFile> {
    if options.verify_block_log {
        verify_blocks(NodeOptions {
            data_dir: options.data_dir.clone(),
        })?;
    }
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let target =
        verified_proposal_vote_target(&store, &genesis, &options.proposal, options.block_height)?;
    create_block_vote_for_target(
        &store,
        &genesis,
        target,
        &options.key_file,
        options.validator_id.as_deref(),
        &options.vote_file,
    )
}
fn verified_proposal_vote_target(
    store: &NodeStore,
    genesis: &Genesis,
    proposal: &BlockProposalFile,
    height: Option<u64>,
) -> io::Result<BlockVoteTarget> {
    validate_block_proposal_file(proposal, genesis)?;
    verify_block_proposal_signature_if_present(store, proposal)?;
    if let Some(block_height) = height {
        if proposal.block_height != block_height {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "proposal block height {} does not match --height {block_height}",
                    proposal.block_height
                ),
            ));
        }
    }
    let governance =
        governance_with_due_validator_registry_activations(store, genesis, proposal.block_height)?;
    validate_bridge_exit_root_activation(proposal, genesis, &governance)?;
    validate_external_lane_export_root_activation(proposal, genesis, &governance)?;
    crate::block_clock::validate_proposal_block_clock(
        store,
        genesis,
        proposal,
        Some(crate::block_clock::unix_now_ms()),
    )?;
    let validators = active_validator_ids(&governance)?;
    let proposal_hash = block_proposal_hash(proposal)?;
    Ok(BlockVoteTarget {
        evidence: OwnedBlockEvidence::from_proposal(proposal),
        validators,
        block_hash: None,
        proposal_hash: Some(proposal_hash),
    })
}

pub fn reserve_profile_proposal_vote(
    dir: &Path,
    validator: &str,
    proposal: &BlockProposalFile,
    height: u64,
) -> io::Result<()> {
    let store = NodeStore::try_new(dir)?;
    let genesis = store.read_genesis()?;
    if genesis.validator_profile.is_none() {
        return Err(invalid_data("expected a validator profile"));
    }
    let target = verified_proposal_vote_target(&store, &genesis, proposal, Some(height))?;
    reserve_profile_vote_target(&store, &genesis, &target, validator)
}

fn reserve_profile_vote_target(
    store: &NodeStore,
    genesis: &Genesis,
    target: &BlockVoteTarget,
    validator: &str,
) -> io::Result<()> {
    let height = target.evidence.height;
    let (validators, _) = consensus_artifacts::committee_for_vote_height(store, genesis, height)?;
    if validators != target.validators || !validators.iter().any(|member| member == validator) {
        return Err(invalid_data(
            "validator or proposal committee differs from the governing epoch",
        ));
    }
    storage_vote_guard::require_unambiguous_storage_for_vote(
        store.data_dir(),
        height,
        Some(&target.evidence.parent_hash),
    )?;
    reserve_block_proposal_vote_lock(store, genesis, target, validator).map(|_| ())
}

pub fn read_block_vote_for_verified_proposal(
    data_dir: &Path,
    proposal: &BlockProposalFile,
    vote_file: &Path,
) -> io::Result<BlockVoteFile> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    validate_block_proposal_file(proposal, &genesis)?;
    verify_block_proposal_signature_if_present(&store, proposal)?;
    let (governance, registry) =
        proposal_signing_registry(&store, &genesis, proposal.block_height)?;
    validate_bridge_exit_root_activation(proposal, &genesis, &governance)?;
    validate_external_lane_export_root_activation(proposal, &genesis, &governance)?;
    crate::block_clock::validate_block_clock_presence(
        &genesis,
        proposal.block_height,
        proposal.block_time_ms,
        &proposal.late_votes,
    )?;
    let validators = active_validator_ids(&governance)?;
    let proposal_hash = block_proposal_hash(proposal)?;
    let target = BlockVoteTarget {
        evidence: OwnedBlockEvidence::from_proposal(proposal),
        validators,
        block_hash: None,
        proposal_hash: Some(proposal_hash),
    };
    let vote = read_block_vote_file(vote_file)?;
    validate_block_vote_file_for_target(
        &vote,
        &genesis,
        &target.evidence,
        &target.validators,
        target.block_hash.as_deref(),
        target.proposal_hash.as_deref(),
    )?;
    let registry_root = validator_registry_root(&registry, &target.validators)?;
    verify_block_certificate_vote_for_evidence(
        &genesis,
        &target.evidence.as_evidence(),
        &registry,
        &vote.vote,
        &vote.vote.validator,
        &registry_root,
    )?;
    Ok(vote)
}

fn create_block_vote_for_target(
    store: &NodeStore,
    genesis: &Genesis,
    target: BlockVoteTarget,
    key_file_path: &Path,
    validator_id: Option<&str>,
    vote_file: &Path,
) -> io::Result<BlockVoteFile> {
    Ok(create_block_vote_for_target_with_timings(
        store,
        genesis,
        target,
        key_file_path,
        validator_id,
        vote_file,
        BlockVoteTargetTimingReport {
            schema: "postfiat.block_vote_target_timing.v1".to_string(),
            ..BlockVoteTargetTimingReport::default()
        },
        BlockVoteCreationTimingReport {
            schema: "postfiat.block_vote_creation_timing.v1".to_string(),
            ..BlockVoteCreationTimingReport::default()
        },
        std::time::Instant::now(),
    )?
    .vote)
}

fn create_block_vote_for_target_with_timings(
    store: &NodeStore,
    genesis: &Genesis,
    target: BlockVoteTarget,
    key_file_path: &Path,
    validator_id: Option<&str>,
    vote_file: &Path,
    target_breakdown: BlockVoteTargetTimingReport,
    mut timings: BlockVoteCreationTimingReport,
    total_start: std::time::Instant,
) -> io::Result<BlockVoteWithTimingsReport> {
    storage_vote_guard::require_unambiguous_storage_for_vote(
        store.data_dir(),
        target.evidence.height,
        Some(&target.evidence.parent_hash),
    )?;
    let stage_start = std::time::Instant::now();
    let signer = validator_signer_for(key_file_path)?;
    timings.key_read_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let key_record = signer.validator_key(BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, validator_id)?;
    timings.key_validation_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    if !target
        .validators
        .iter()
        .any(|validator| validator == &key_record.node_id)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "validator `{}` is not in block {} certificate set",
                key_record.node_id, target.evidence.height
            ),
        ));
    }
    timings.validator_membership_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let registry = if genesis.compact_vote_activation_height.is_some() {
        let (validators, registry) =
            consensus_artifacts::committee_for_vote_height(store, genesis, target.evidence.height)?;
        if validators != target.validators {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "block vote committee differs from committee at height",
            ));
        }
        registry
    } else {
        read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?
    };
    timings.registry_read_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let registry_record = validator_registry_record(&registry, &key_record.node_id)?;
    if key_record.algorithm_id != registry_record.algorithm_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "validator key `{}` algorithm does not match registry",
                key_record.node_id
            ),
        ));
    }
    if key_record.public_key_hex != registry_record.public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "validator key `{}` public key does not match registry",
                key_record.node_id
            ),
        ));
    }
    timings.registry_key_check_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let vote_lock_work =
        reserve_block_proposal_vote_lock(store, genesis, &target, &key_record.node_id)?;
    timings.vote_lock_reservation_ms = node_timing_elapsed_ms(stage_start);
    timings.vote_lock_files_examined = vote_lock_work.files_examined;
    timings.vote_lock_bytes_decoded = vote_lock_work.bytes_decoded;
    timings.vote_lock_migration_performed = vote_lock_work.migration_performed;

    let stage_start = std::time::Instant::now();
    let evidence_ref = target.evidence.as_evidence();
    let registry_root = validator_registry_root(&registry, &target.validators)?;
    let message = block_certificate_vote_message(
        &genesis,
        &evidence_ref,
        &key_record.node_id,
        true,
        &registry_root,
    )?;
    timings.message_build_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    timings.private_key_decode_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let signature = signer.sign(
        &key_record.node_id,
        BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
        &message,
    )?;
    timings.mldsa_signing_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let vote = BlockVoteFile {
        schema: BLOCK_VOTE_FILE_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        block_height: target.evidence.height,
        view: target.evidence.view,
        block_hash: target.block_hash.clone(),
        proposal_hash: target.proposal_hash.clone(),
        vote: BlockCertificateVote {
            vote_id: block_certificate_vote_id(&message),
            validator: key_record.node_id.clone(),
            accept: true,
            algorithm_id: key_record.algorithm_id.clone(),
            registry_root,
            public_key_hex: String::new(),
            signature_hex: bytes_to_hex(&signature),
        },
    };
    timings.vote_construct_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    validate_block_vote_file_for_target(
        &vote,
        genesis,
        &target.evidence,
        &target.validators,
        vote.block_hash.as_deref(),
        vote.proposal_hash.as_deref(),
    )?;
    timings.vote_validation_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let json = serde_json::to_string_pretty(&vote).map_err(invalid_data)?;
    timings.json_serde_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    atomic_write(vote_file, format!("{json}\n"))?;
    timings.vote_file_write_ms = node_timing_elapsed_ms(stage_start);

    timings.target_breakdown = target_breakdown;
    timings.total_ms = node_timing_elapsed_ms(total_start);
    Ok(BlockVoteWithTimingsReport { vote, timings })
}

pub fn aggregate_block_certificate(
    options: BlockCertificateOptions,
) -> io::Result<BlockCertificateFile> {
    if options.vote_files.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "at least one block vote file is required",
        ));
    }
    if options.verify_block_log {
        verify_blocks(NodeOptions {
            data_dir: options.data_dir.clone(),
        })?;
    }
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let target = block_vote_target(
        &store,
        &genesis,
        options.batch_file.as_deref(),
        options.proposal_file.as_deref(),
        options.timeout_certificate_file.as_deref(),
        options.block_height,
    )?;
    aggregate_block_certificate_for_target(&store, &genesis, target, &options)
}

pub(crate) fn aggregate_prevalidated_proposal_block_certificate(
    options: BlockCertificateOptions,
    proposal: &BlockProposalFile,
    prevalidated_unsigned_proposal: &BlockProposalFile,
) -> io::Result<BlockCertificateFile> {
    if options.vote_files.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "at least one block vote file is required",
        ));
    }
    if options.verify_block_log {
        verify_blocks(NodeOptions {
            data_dir: options.data_dir.clone(),
        })?;
    }
    if prevalidated_unsigned_proposal.signature.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "prevalidated proposal must be unsigned",
        ));
    }
    let mut unsigned_proposal = proposal.clone();
    unsigned_proposal.signature = None;
    if &unsigned_proposal != prevalidated_unsigned_proposal {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "signed proposal differs from the locally prevalidated proposal",
        ));
    }
    if options
        .block_height
        .is_some_and(|height| height != proposal.block_height)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "prevalidated proposal height does not match certificate height",
        ));
    }

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    validate_block_proposal_file(proposal, &genesis)?;
    verify_block_proposal_signature_if_present(&store, proposal)?;
    validate_block_proposal_timeout_evidence(
        &store,
        proposal,
        options.timeout_certificate_file.as_deref(),
        false,
    )?;
    let governance =
        governance_with_due_validator_registry_activations(&store, &genesis, proposal.block_height)?;
    validate_bridge_exit_root_activation(proposal, &genesis, &governance)?;
    validate_external_lane_export_root_activation(proposal, &genesis, &governance)?;
    crate::block_clock::validate_block_clock_presence(
        &genesis,
        proposal.block_height,
        proposal.block_time_ms,
        &proposal.late_votes,
    )?;
    let validators = active_validator_ids(&governance)?;
    let expected_proposer =
        leader_for_view(&validators, proposal.block_height, proposal.view).map_err(invalid_data)?;
    if proposal.proposer != expected_proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "prevalidated proposal has the wrong deterministic proposer",
        ));
    }
    let target = BlockVoteTarget {
        evidence: OwnedBlockEvidence::from_proposal(proposal),
        validators,
        block_hash: None,
        proposal_hash: Some(block_proposal_hash(proposal)?),
    };
    aggregate_block_certificate_for_target(&store, &genesis, target, &options)
}

fn aggregate_block_certificate_for_target(
    store: &NodeStore,
    genesis: &Genesis,
    target: BlockVoteTarget,
    options: &BlockCertificateOptions,
) -> io::Result<BlockCertificateFile> {
    let registry = if genesis.compact_vote_activation_height.is_some() {
        let (validators, registry) =
            consensus_artifacts::committee_for_vote_height(store, genesis, target.evidence.height)?;
        if validators != target.validators {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "block vote committee differs from committee at height",
            ));
        }
        registry
    } else {
        read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?
    };

    let mut votes_by_validator = HashMap::<String, BlockCertificateVote>::new();
    for vote_file in &options.vote_files {
        let vote = read_block_vote_file(vote_file)?;
        validate_block_vote_file_for_target(
            &vote,
            genesis,
            &target.evidence,
            &target.validators,
            target.block_hash.as_deref(),
            target.proposal_hash.as_deref(),
        )?;
        if votes_by_validator
            .insert(vote.vote.validator.clone(), vote.vote)
            .is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate block vote for `{}`", vote_file.display()),
            ));
        }
    }

    let quorum = block_certificate_quorum(&target.validators)?;
    let registry_root = validator_registry_root(&registry, &target.validators)?;
    if votes_by_validator.len() < quorum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "insufficient block votes: got {}, need {quorum}",
                votes_by_validator.len()
            ),
        ));
    }
    let mut votes = Vec::with_capacity(votes_by_validator.len());
    for expected_validator in &target.validators {
        if let Some(vote) = votes_by_validator.remove(expected_validator) {
            verify_block_certificate_vote_for_evidence(
                genesis,
                &target.evidence.as_evidence(),
                &registry,
                &vote,
                expected_validator,
                &registry_root,
            )?;
            votes.push(vote);
        }
    }
    if let Some(unexpected_validator) = votes_by_validator.keys().next() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected block vote for `{unexpected_validator}`"),
        ));
    }

    let certificate = BlockCertificate {
        votes: consensus_artifacts::block_votes_for_height(
            genesis,
            target.evidence.height,
            &registry_root,
            &target.validators,
            votes,
        )?,
        validators: target.validators,
        quorum,
        registry_root,
    };
    let evidence_ref = target.evidence.as_evidence();
    let certificate_id = block_certificate_id(genesis, &evidence_ref, &certificate)?;
    if let Some(block_hash) = target.block_hash.as_ref() {
        let blocks = store.read_blocks()?;
        let block = select_block(&blocks, options.block_height)?;
        if certificate_id != block.header.certificate_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "aggregated certificate id {certificate_id} does not match block {} certificate id {}",
                    block.header.height, block.header.certificate_id
                ),
            ));
        }
        if block_hash != &block.header.block_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("block {} hash mismatch", block.header.height),
            ));
        }
    }
    let certificate_file = BlockCertificateFile {
        schema: BLOCK_CERTIFICATE_FILE_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        block_height: target.evidence.height,
        view: target.evidence.view,
        proposer: target.evidence.proposer.clone(),
        block_hash: target.block_hash,
        proposal_hash: target.proposal_hash,
        certificate_id,
        certificate,
        fastpay_pre_state_effects: target.evidence.fastpay_pre_state_effects,
        consensus_v2_commit: None,
        block_time_ms: target.evidence.block_time_ms,
        late_votes: target.evidence.late_votes,
    };
    write_block_certificate_file(&options.certificate_file, &certificate_file)?;
    Ok(certificate_file)
}

pub fn reconstruct_block_certificate_from_archive(
    options: BlockCertificateFromArchiveOptions,
) -> io::Result<BlockCertificateFile> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let block = read_block_record_file(&options.block_file, "block record", genesis.large_block_files())?;
    let (validators, registry) = if genesis.compact_vote_activation_height.is_some() {
        consensus_artifacts::committee_for_vote_height(&store, &genesis, block.header.height)?
    } else {
        (
            block.header.certificate.validators.clone(),
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?,
        )
    };
    let payload_json = read_bounded_json_text_file(&options.batch_file, "archived batch payload")?;
    serde_json::from_str::<serde_json::Value>(&payload_json).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "archived batch payload `{}` is not valid JSON: {error}",
                options.batch_file.display()
            ),
        )
    })?;
    let payload_hash = batch_archive_payload_hash(
        &genesis,
        &block.header.batch_kind,
        &block.header.batch_id,
        &payload_json,
    )?;
    if genesis.validator_profile.is_some() {
        let commit = block.header.consensus_v2_commit.as_ref().ok_or_else(|| invalid_data("profile archive requires finality commit"))?;
        let expected = crate::consensus_v2_finality::finality_payload_commitment(&genesis, &payload_hash, &block.receipt_ids, &block.fastpay_pre_state_effects)?;
        if commit.proposal.block.payload_hash != expected
            || commit.proposal.block.bridge_exit_root != block.header.bridge_exit_root
            || commit.proposal.block.pftl_uniswap_receipt_root != block.header.pftl_uniswap_receipt_root
            || commit.proposal.block.external_lane_export_root != block.header.external_lane_export_root
            || commit.proposal.block.time_and_late_votes_root != optional_time_and_late_votes_root(block.header.block_time_ms, &block.header.late_votes)
        {
            return Err(invalid_data("profile archive differs from signed block contents"));
        }
    }
    let evidence = BlockEvidence::from_block(&block);
    let proposal_hash = block_proposal_hash_from_evidence(&genesis, &evidence, &payload_hash)?;
    let certificate_file = BlockCertificateFile {
        schema: BLOCK_CERTIFICATE_FILE_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        block_height: block.header.height,
        view: block.header.view,
        proposer: block.header.proposer.clone(),
        block_hash: Some(block.header.block_hash.clone()),
        proposal_hash: Some(proposal_hash.clone()),
        certificate_id: block.header.certificate_id.clone(),
        certificate: block.header.certificate.clone(),
        fastpay_pre_state_effects: block.fastpay_pre_state_effects.clone(),
        consensus_v2_commit: block.header.consensus_v2_commit.clone(),
        block_time_ms: block.header.block_time_ms,
        late_votes: block.header.late_votes.clone(),
    };
    verify_external_block_certificate(
        &genesis,
        &evidence,
        &certificate_file,
        Some(&proposal_hash),
        &registry,
        &validators,
    )?;
    if genesis.compact_votes_at(block.header.height) {
        consensus_artifacts::check_transport_certificate_file(
            &options.data_dir,
            &genesis,
            &certificate_file,
        )?;
    }
    write_block_certificate_file(&options.certificate_file, &certificate_file)?;
    Ok(certificate_file)
}

pub fn create_block_timeout_vote(
    options: BlockTimeoutVoteOptions,
) -> io::Result<BlockTimeoutVoteFile> {
    if options.verify_block_log {
        verify_blocks(NodeOptions {
            data_dir: options.data_dir.clone(),
        })?;
    }
    if options.block_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "timeout vote block height must be positive",
        ));
    }
    if options.high_qc_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "timeout vote high_qc_id must be nonempty",
        ));
    }
    storage_vote_guard::require_unambiguous_storage_for_vote(
        &options.data_dir,
        options.block_height,
        None,
    )?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let (validators, registry) = if genesis.compact_vote_activation_height.is_some() {
        consensus_artifacts::committee_for_vote_height(&store, &genesis, options.block_height)?
    } else {
        let (governance, registry) =
            validator_set_state_for_block(&store, &genesis, options.block_height)?;
        (active_validator_ids(&governance)?, registry)
    };
    let signer = validator_signer_for(&options.key_file)?;
    let key_record =
        signer.validator_key(BLOCK_TIMEOUT_SIGNATURE_CONTEXT, options.validator_id.as_deref())?;
    if !validators
        .iter()
        .any(|validator| validator == &key_record.node_id)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "validator `{}` is not in timeout validator set",
                key_record.node_id
            ),
        ));
    }

    let registry_root = validator_registry_root(&registry, &validators)?;
    let registry_record = validator_registry_record(&registry, &key_record.node_id)?;
    if key_record.algorithm_id != registry_record.algorithm_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "validator key `{}` algorithm does not match registry",
                key_record.node_id
            ),
        ));
    }
    if key_record.public_key_hex != registry_record.public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "validator key `{}` public key does not match registry",
                key_record.node_id
            ),
        ));
    }

    let message = block_timeout_vote_message(
        &genesis,
        options.block_height,
        options.view,
        &options.high_qc_id,
        &key_record.node_id,
        &registry_root,
    )?;
    let signature = signer.sign(&key_record.node_id, BLOCK_TIMEOUT_SIGNATURE_CONTEXT, &message)?;
    let consensus_v2_vote = if consensus_v2_active_at(&genesis, options.block_height) {
        Some(create_consensus_v2_timeout_vote(
            &options.data_dir,
            postfiat_types::ConsensusV2Round {
                height: options.block_height,
                view: options.view,
            },
            &options.key_file,
            &key_record.node_id,
        )?)
    } else {
        None
    };
    // Validators that never stored this QC (a failed precommit fan-out leaves
    // it with the proposer alone) need it to use the vote.
    let consensus_v2_high_qc = match consensus_v2_vote
        .as_ref()
        .and_then(|vote| vote.high_qc.as_ref().map(|reference| (&vote.domain, reference)))
    {
        Some((domain, reference)) => {
            read_stored_consensus_v2_qc(&options.data_dir, domain, reference)?
        }
        None => None,
    };
    let vote = BlockTimeoutVoteFile {
        schema: BLOCK_TIMEOUT_VOTE_FILE_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        block_height: options.block_height,
        view: options.view,
        vote: BlockTimeoutVote {
            vote_id: block_timeout_vote_id(&message),
            validator: key_record.node_id.clone(),
            high_qc_id: options.high_qc_id,
            algorithm_id: key_record.algorithm_id.clone(),
            registry_root,
            public_key_hex: String::new(),
            signature_hex: bytes_to_hex(&signature),
        },
        consensus_v2_vote,
        consensus_v2_high_qc,
    };
    validate_block_timeout_vote_file_for_target(
        &vote,
        &genesis,
        options.block_height,
        options.view,
        &validators,
    )?;
    write_block_timeout_vote_file(&options.vote_file, &vote)?;
    Ok(vote)
}

impl BlockTimeoutCertificateFile {
    /// Rebuild the local file header solely from the signed profile timeout.
    /// The normal timeout verifier checks its domain, votes and carried QCs.
    pub fn from_profile_timeout(
        timeout: postfiat_types::ConsensusV2TimeoutCertificate,
        prior_qcs: Vec<postfiat_types::ConsensusV2QuorumCertificate>,
    ) -> Self {
        Self {
            schema: BLOCK_TIMEOUT_CERTIFICATE_FILE_SCHEMA.into(),
            chain_id: timeout.domain.chain_id.clone(),
            genesis_hash: timeout.domain.genesis_hash.clone(),
            protocol_version: timeout.domain.protocol_version,
            block_height: timeout.round.height,
            view: timeout.round.view,
            hotstuff_certificate_id: String::new(),
            certificate_id: timeout.certificate_id.clone(),
            certificate: BlockTimeoutCertificate {
                validators: timeout.validators.clone(),
                quorum: timeout.quorum,
                registry_root: timeout.domain.committee_root.clone(),
                high_qc_id: timeout
                    .high_qc
                    .as_ref()
                    .map(|qc| qc.certificate_id.clone())
                    .unwrap_or_default(),
                votes: Vec::new(),
            },
            consensus_v2_certificate: Some(timeout),
            consensus_v2_high_qcs: prior_qcs,
        }
    }
}

pub fn aggregate_block_timeout_certificate(
    options: BlockTimeoutCertificateOptions,
) -> io::Result<BlockTimeoutCertificateFile> {
    if options.vote_files.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "at least one block timeout vote file is required",
        ));
    }
    if options.verify_block_log {
        verify_blocks(NodeOptions {
            data_dir: options.data_dir.clone(),
        })?;
    }
    if options.block_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "timeout certificate block height must be positive",
        ));
    }
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let (validators, registry) = if genesis.compact_vote_activation_height.is_some() {
        consensus_artifacts::committee_for_vote_height(&store, &genesis, options.block_height)?
    } else {
        let (governance, registry) =
            validator_set_state_for_block(&store, &genesis, options.block_height)?;
        (active_validator_ids(&governance)?, registry)
    };
    let mut votes_by_validator = HashMap::<String, BlockTimeoutVote>::new();
    let mut consensus_v2_votes_by_validator =
        HashMap::<String, postfiat_types::ConsensusV2TimeoutVote>::new();
    let mut carried_high_qcs = Vec::new();
    for vote_file in &options.vote_files {
        let vote = read_block_timeout_vote_file(vote_file)?;
        validate_block_timeout_vote_file_for_target(
            &vote,
            &genesis,
            options.block_height,
            options.view,
            &validators,
        )?;
        let validator_id = vote.vote.validator.clone();
        if consensus_v2_active_at(&genesis, options.block_height) {
            let consensus_v2_vote = vote.consensus_v2_vote.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "activated consensus v2 timeout vote `{}` omitted v2 evidence",
                        vote_file.display()
                    ),
                )
            })?;
            if let Some(carried) = vote.consensus_v2_high_qc.clone() {
                carried_high_qcs.push((
                    vote_file.display().to_string(),
                    consensus_v2_vote.round,
                    consensus_v2_vote.high_qc.clone(),
                    carried,
                ));
            }
            if consensus_v2_vote.validator != validator_id
                || consensus_v2_votes_by_validator
                    .insert(validator_id.clone(), consensus_v2_vote)
                    .is_some()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "duplicate or mismatched consensus v2 timeout vote for `{}`",
                        vote_file.display()
                    ),
                ));
            }
        } else if vote.consensus_v2_vote.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 timeout vote appears before activation",
            ));
        }
        if votes_by_validator
            .insert(validator_id, vote.vote)
            .is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate block timeout vote for `{}`", vote_file.display()),
            ));
        }
    }

    let quorum = block_certificate_quorum(&validators)?;
    let registry_root = validator_registry_root(&registry, &validators)?;
    if votes_by_validator.len() < quorum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "insufficient block timeout votes: got {}, need {quorum}",
                votes_by_validator.len()
            ),
        ));
    }
    let mut votes = Vec::with_capacity(votes_by_validator.len());
    for expected_validator in &validators {
        if let Some(vote) = votes_by_validator.remove(expected_validator) {
            verify_block_timeout_vote_for_target(
                &genesis,
                options.block_height,
                options.view,
                &registry,
                &vote,
                expected_validator,
                &registry_root,
            )?;
            votes.push(vote);
        }
    }
    if let Some(unexpected_validator) = votes_by_validator.keys().next() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected block timeout vote for `{unexpected_validator}`"),
        ));
    }
    validate_block_timeout_vote_set(&votes, &validators, "block timeout certificate")?;
    let high_qc_id = votes
        .iter()
        .map(|vote| vote.high_qc_id.clone())
        .max()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "timeout certificate has no votes",
            )
        })?;
    let hotstuff_certificate_id = verify_hotstuff_timeout_certificate(
        &genesis,
        &validators,
        options.block_height,
        options.view,
        &votes,
    )?;
    let certificate = BlockTimeoutCertificate {
        validators: validators.clone(),
        quorum,
        registry_root,
        high_qc_id,
        votes,
    };
    let certificate_id = block_timeout_certificate_id(
        &genesis,
        options.block_height,
        options.view,
        &hotstuff_certificate_id,
        &certificate,
    )?;
    let mut consensus_v2_high_qcs = Vec::new();
    let consensus_v2_certificate = if consensus_v2_active_at(&genesis, options.block_height) {
        let (domain, consensus_v2_validators) = consensus_artifacts::vote_context_at(
            &options.data_dir,
            &genesis,
            options.block_height,
        )?;
        let mut graph = read_consensus_v2_qc_graph_for_refs(
            &options.data_dir,
            &domain,
            &consensus_v2_validators,
            consensus_v2_votes_by_validator
                .values()
                .filter_map(|vote| vote.high_qc.as_ref()),
        )?;
        // Each vote's carried QC is checked against that vote's signed
        // reference; it is stored only once the certificate verifies.
        let mut added = Vec::new();
        for (vote_file, round, reference, carried) in &carried_high_qcs {
            added.extend(add_carried_consensus_v2_qcs(
                &mut graph,
                &domain,
                &consensus_v2_validators,
                *round,
                &reference.iter().collect::<Vec<_>>(),
                std::slice::from_ref(carried),
                &format!("timeout vote `{vote_file}`"),
            ));
        }
        let ordered_votes = validators
            .iter()
            .filter_map(|validator| consensus_v2_votes_by_validator.remove(validator))
            .collect::<Vec<_>>();
        if !consensus_v2_votes_by_validator.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected consensus v2 timeout vote validator",
            ));
        }
        let certificate = postfiat_ordering_fast::certify_consensus_v2_timeouts(
            &domain,
            &consensus_v2_validators,
            postfiat_types::ConsensusV2Round {
                height: options.block_height,
                view: options.view,
            },
            postfiat_types::ConsensusV2Phase::Precommit,
            ordered_votes,
            &graph,
            live_consensus_v2_timeout_qc_merge_activation_height(&options.data_dir)?,
        )
        .map_err(invalid_data)?;
        persist_carried_consensus_v2_qcs(&options.data_dir, &added)?;
        consensus_v2_high_qcs = consensus_v2_timeout_certificate_high_qcs(
            &graph,
            &domain,
            &consensus_v2_validators,
            &certificate,
        )
        .map_err(invalid_data)?;
        Some(certificate)
    } else {
        None
    };
    let certificate_file = if genesis.validator_profile.is_some() {
        BlockTimeoutCertificateFile::from_profile_timeout(
            consensus_v2_certificate
                .ok_or_else(|| invalid_data("missing profile timeout certificate"))?,
            consensus_v2_high_qcs,
        )
    } else {
        BlockTimeoutCertificateFile {
        schema: BLOCK_TIMEOUT_CERTIFICATE_FILE_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        block_height: options.block_height,
        view: options.view,
        hotstuff_certificate_id,
        certificate_id,
        certificate,
        consensus_v2_certificate,
        consensus_v2_high_qcs,
        }
    };
    verify_block_timeout_certificate_material(&genesis, &registry, &validators, &certificate_file)?;
    verify_consensus_v2_timeout_extension(&options.data_dir, &genesis, &certificate_file)?;
    write_block_timeout_certificate_file(&options.certificate_file, &certificate_file)?;
    Ok(certificate_file)
}

/// Checks one timeout vote received from a peer the way
/// `aggregate_block_timeout_certificate` checks each of its votes: chain
/// domain, active validator, legacy signature and, once consensus v2 is
/// active, the v2 timeout vote (with the prepare QC it may carry). Read only:
/// nothing is stored, so a vote that verifies here still has to pass the
/// certificate aggregation that uses it.
pub fn verify_block_timeout_vote_file(
    data_dir: &Path,
    vote: &BlockTimeoutVoteFile,
) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let (validators, registry) = if genesis.compact_vote_activation_height.is_some() {
        consensus_artifacts::committee_for_vote_height(&store, &genesis, vote.block_height)?
    } else {
        let (governance, registry) =
            validator_set_state_for_block(&store, &genesis, vote.block_height)?;
        (active_validator_ids(&governance)?, registry)
    };
    validate_block_timeout_vote_file_for_target(
        vote,
        &genesis,
        vote.block_height,
        vote.view,
        &validators,
    )?;
    let registry_root = validator_registry_root(&registry, &validators)?;
    verify_block_timeout_vote_for_target(
        &genesis,
        vote.block_height,
        vote.view,
        &registry,
        &vote.vote,
        &vote.vote.validator,
        &registry_root,
    )?;
    if !consensus_v2_active_at(&genesis, vote.block_height) {
        if vote.consensus_v2_vote.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 timeout vote appears before activation",
            ));
        }
        return Ok(());
    }
    let consensus_v2_vote = vote.consensus_v2_vote.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "activated consensus v2 timeout vote omitted v2 evidence",
        )
    })?;
    if consensus_v2_vote.validator != vote.vote.validator
        || consensus_v2_vote.round.height != vote.block_height
        || consensus_v2_vote.round.view != vote.view
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "consensus v2 timeout vote does not match its legacy envelope",
        ));
    }
    let (domain, consensus_v2_validators) =
        consensus_artifacts::vote_context_at(data_dir, &genesis, vote.block_height)?;
    let mut graph = read_consensus_v2_qc_graph_for_refs(
        data_dir,
        &domain,
        &consensus_v2_validators,
        consensus_v2_vote.high_qc.iter(),
    )?;
    add_carried_consensus_v2_qcs(
        &mut graph,
        &domain,
        &consensus_v2_validators,
        consensus_v2_vote.round,
        &consensus_v2_vote.high_qc.iter().collect::<Vec<_>>(),
        vote.consensus_v2_high_qc.as_slice(),
        "received timeout vote",
    );
    postfiat_ordering_fast::verify_consensus_v2_timeout_vote(
        &domain,
        &consensus_v2_validators,
        consensus_v2_vote,
        &graph,
    )
    .map_err(invalid_data)
}

/// Checks one timeout certificate in memory without requiring it to be written
/// to disk first.
pub fn verify_block_timeout_certificate(
    data_dir: &Path,
    certificate: &BlockTimeoutCertificateFile,
) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let (validators, registry) = if genesis.compact_vote_activation_height.is_some() {
        consensus_artifacts::committee_for_vote_height(&store, &genesis, certificate.block_height)?
    } else {
        let (governance, registry) =
            validator_set_state_for_block(&store, &genesis, certificate.block_height)?;
        (active_validator_ids(&governance)?, registry)
    };
    verify_block_timeout_certificate_material(&genesis, &registry, &validators, certificate)?;
    verify_consensus_v2_timeout_extension(data_dir, &genesis, certificate)?;
    Ok(())
}

/// Verifies an incoming consensus-v2 certificate for a block already committed
/// at the same height, possibly in an earlier or later view by a different
/// proposer. Rejects forged certificates before an already-applied ACK is sent.
pub fn verify_consensus_v2_already_applied_certificate(
    data_dir: &Path,
    stored_block: &BlockRecord,
    certificate: &BlockCertificateFile,
) -> io::Result<()> {
    let err = |message: &str| io::Error::new(io::ErrorKind::InvalidData, message);
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    if !consensus_v2_active_at(&genesis, stored_block.header.height) {
        return Err(err(
            "consensus v2 alternate certificate verification called before activation",
        ));
    }
    let stored_commit = stored_block
        .header
        .consensus_v2_commit
        .as_ref()
        .ok_or_else(|| err("stored consensus v2 block is missing its commit"))?;
    let incoming_commit = certificate
        .consensus_v2_commit
        .as_ref()
        .ok_or_else(|| err("incoming consensus v2 certificate is missing its commit"))?;
    if incoming_commit.proposal.block != stored_commit.proposal.block {
        return Err(err(
            "incoming consensus v2 commit block identity differs from stored block",
        ));
    }
    if incoming_commit.proposal.domain != stored_commit.proposal.domain {
        return Err(err(
            "incoming consensus v2 commit domain differs from stored block",
        ));
    }
    if incoming_commit.proposal.round.height != certificate.block_height
        || incoming_commit.proposal.round.view != certificate.view
        || incoming_commit.proposal.proposer != certificate.proposer
    {
        return Err(err(
            "incoming consensus v2 commit does not match legacy certificate envelope",
        ));
    }
    if certificate.block_time_ms != stored_block.header.block_time_ms
        || certificate.late_votes != stored_block.header.late_votes
    {
        return Err(err(
            "incoming consensus v2 certificate block clock fields differ from stored block",
        ));
    }
    let (validators, registry) = if genesis.compact_vote_activation_height.is_some() {
        consensus_artifacts::committee_for_vote_height(
            &store,
            &genesis,
            stored_block.header.height,
        )?
    } else {
        let (governance, registry) =
            validator_set_state_for_block(&store, &genesis, stored_block.header.height)?;
        (active_validator_ids(&governance)?, registry)
    };
    let mut candidate_block = stored_block.clone();
    candidate_block.header.view = certificate.view;
    candidate_block.header.proposer = certificate.proposer.clone();
    candidate_block.header.certificate_id = certificate.certificate_id.clone();
    candidate_block.header.certificate = certificate.certificate.clone();
    candidate_block.header.consensus_v2_commit = Some(incoming_commit.clone());
    verify_block_certificate_evidence(&genesis, &candidate_block, &registry, &validators)?;
    let (domain, consensus_v2_validators) =
        consensus_artifacts::vote_context_at(data_dir, &genesis, stored_block.header.height)?;
    if domain != incoming_commit.proposal.domain {
        return Err(err(
            "incoming consensus v2 commit domain does not match active committee",
        ));
    }
    let graph = read_consensus_v2_qc_graph_for_proposal(
        data_dir,
        &domain,
        &consensus_v2_validators,
        incoming_commit.proposal.round.view,
        incoming_commit.proposal.valid_qc.as_ref(),
        incoming_commit.timeout_certificate.as_ref(),
    )?;
    let committed = postfiat_ordering_fast::verify_consensus_v2_commit(
        &domain,
        &consensus_v2_validators,
        incoming_commit,
        &graph,
        live_consensus_v2_timeout_qc_merge_activation_height(data_dir)?,
    )
    .map_err(invalid_data)?;
    if committed != incoming_commit.proposal.block {
        return Err(err(
            "incoming consensus v2 commit block does not match signed proposal",
        ));
    }
    postfiat_ordering_fast::consensus_v2_commit_from_precommit_qc(
        &domain,
        &consensus_v2_validators,
        &incoming_commit.precommit_qc,
    )
    .map_err(invalid_data)?;
    Ok(())
}

pub fn verify_block_timeout_certificate_file(
    options: BlockTimeoutCertificateVerifyOptions,
) -> io::Result<BlockTimeoutCertificateFile> {
    if options.verify_block_log {
        verify_blocks(NodeOptions {
            data_dir: options.data_dir.clone(),
        })?;
    }
    let certificate = read_block_timeout_certificate_file(&options.certificate_file)?;
    verify_block_timeout_certificate(&options.data_dir, &certificate)?;
    Ok(certificate)
}

fn verify_consensus_v2_timeout_extension(
    data_dir: &Path,
    genesis: &Genesis,
    certificate: &BlockTimeoutCertificateFile,
) -> io::Result<()> {
    if consensus_v2_active_at(genesis, certificate.block_height) {
        let consensus_v2_certificate =
            certificate
                .consensus_v2_certificate
                .as_ref()
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "activated timeout certificate omitted consensus v2 evidence",
                    )
                })?;
        let (domain, validators) =
            consensus_artifacts::vote_context_at(data_dir, genesis, certificate.block_height)?;
        if !consensus_v2_certificate.permits_ancestry(&certificate.consensus_v2_high_qcs) {
            return Err(invalid_data("excessive or unrelated timeout QC ancestry"));
        }
        if genesis.validator_profile.is_some() {
            let mut ids = std::collections::HashSet::new();
            if certificate.consensus_v2_high_qcs.len() > validators.validators.len()
                || certificate
                    .consensus_v2_high_qcs
                    .iter()
                    .any(|qc| !ids.insert(&qc.certificate_id))
            {
                return Err(invalid_data("too many or repeated profile timeout QCs"));
            }
        }
        if genesis.compact_votes_at(certificate.block_height) {
            for qc in &certificate.consensus_v2_high_qcs {
                if qc.round.height != certificate.block_height {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "timeout evidence crosses heights",
                    ));
                }
                postfiat_ordering_fast::verify_consensus_v2_qc(&domain, &validators, qc)
                    .map_err(invalid_data)?;
            }
        }
        let mut graph = read_consensus_v2_qc_graph_for_timeout_certificate(
            data_dir,
            &domain,
            &validators,
            consensus_v2_certificate,
        )?;
        // A validator that never stored a QC the votes name gets it from the
        // certificate (proposer, forwarded proposals and peers); it is stored
        // only once the certificate verifies.
        let added = add_carried_consensus_v2_qcs(
            &mut graph,
            &domain,
            &validators,
            consensus_v2_certificate.round,
            &consensus_v2_certificate
                .required_qcs()
                .collect::<Vec<_>>(),
            &certificate.consensus_v2_high_qcs,
            &format!(
                "timeout certificate `{}`",
                consensus_v2_certificate.certificate_id
            ),
        );
        postfiat_ordering_fast::verify_consensus_v2_timeout_certificate(
            &domain,
            &validators,
            consensus_v2_certificate,
            &graph,
            live_consensus_v2_timeout_qc_merge_activation_height(data_dir)?,
        )
        .map_err(invalid_data)?;
        if consensus_v2_certificate.round.height != certificate.block_height
            || consensus_v2_certificate.round.view != certificate.view
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 timeout target does not match legacy transport envelope",
            ));
        }
        persist_carried_consensus_v2_qcs(data_dir, &added)?;
    } else if certificate.consensus_v2_certificate.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "consensus v2 timeout evidence appears before activation",
        ));
    }
    Ok(())
}

pub fn detect_block_vote_equivocation(
    options: BlockVoteEquivocationOptions,
) -> io::Result<BlockEquivocationEvidenceFile> {
    let evidence = build_block_vote_equivocation_evidence(&options)?;
    write_block_equivocation_evidence_file(&options.evidence_file, &evidence)?;
    Ok(evidence)
}

pub fn verify_block_vote_equivocation(
    options: BlockVoteEquivocationOptions,
) -> io::Result<BlockEquivocationEvidenceFile> {
    let expected = build_block_vote_equivocation_evidence(&options)?;
    let actual = read_block_equivocation_evidence_file(&options.evidence_file)?;
    if actual != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote equivocation evidence mismatch",
        ));
    }
    Ok(actual)
}

fn build_block_vote_equivocation_evidence(
    options: &BlockVoteEquivocationOptions,
) -> io::Result<BlockEquivocationEvidenceFile> {
    verify_blocks(NodeOptions {
        data_dir: options.data_dir.clone(),
    })?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;

    let first_proposal = read_block_proposal_file(&options.first_proposal_file, genesis.large_block_files())?;
    let second_proposal = read_block_proposal_file(&options.second_proposal_file, genesis.large_block_files())?;
    let (governance, registry) =
        validator_set_state_for_block(&store, &genesis, first_proposal.block_height)?;
    let validators = active_validator_ids(&governance)?;
    validate_block_vote_equivocation_proposal(&first_proposal, &genesis, &validators)?;
    verify_block_proposal_signature_if_present(&store, &first_proposal)?;
    validate_block_vote_equivocation_proposal(&second_proposal, &genesis, &validators)?;
    verify_block_proposal_signature_if_present(&store, &second_proposal)?;
    if first_proposal.block_height != second_proposal.block_height
        || first_proposal.view != second_proposal.view
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote equivocation proposals must target the same height and view",
        ));
    }

    let first_proposal_hash = block_proposal_hash(&first_proposal)?;
    let second_proposal_hash = block_proposal_hash(&second_proposal)?;
    if first_proposal_hash == second_proposal_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote equivocation requires conflicting proposal targets",
        ));
    }

    let first_vote = read_block_vote_file(&options.first_vote_file)?;
    let second_vote = read_block_vote_file(&options.second_vote_file)?;
    let first_evidence = OwnedBlockEvidence::from_proposal(&first_proposal);
    let second_evidence = OwnedBlockEvidence::from_proposal(&second_proposal);
    validate_block_vote_file_for_target(
        &first_vote,
        &genesis,
        &first_evidence,
        &validators,
        None,
        Some(&first_proposal_hash),
    )?;
    validate_block_vote_file_for_target(
        &second_vote,
        &genesis,
        &second_evidence,
        &validators,
        None,
        Some(&second_proposal_hash),
    )?;
    let registry_root = if !first_vote.vote.registry_root.is_empty()
        || !second_vote.vote.registry_root.is_empty()
    {
        validator_registry_root(&registry, &validators)?
    } else {
        String::new()
    };
    verify_block_certificate_vote_for_evidence(
        &genesis,
        &first_evidence.as_evidence(),
        &registry,
        &first_vote.vote,
        &first_vote.vote.validator,
        &registry_root,
    )?;
    verify_block_certificate_vote_for_evidence(
        &genesis,
        &second_evidence.as_evidence(),
        &registry,
        &second_vote.vote,
        &second_vote.vote.validator,
        &registry_root,
    )?;
    if first_vote.vote.validator != second_vote.vote.validator {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote equivocation requires two votes from the same validator",
        ));
    }
    if first_vote.vote.vote_id == second_vote.vote.vote_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote equivocation requires distinct signed votes",
        ));
    }

    let (first_evidence_id, second_evidence_id, first_target_hash, second_target_hash) =
        if first_proposal_hash <= second_proposal_hash {
            (
                first_vote.vote.vote_id.clone(),
                second_vote.vote.vote_id.clone(),
                first_proposal_hash,
                second_proposal_hash,
            )
        } else {
            (
                second_vote.vote.vote_id.clone(),
                first_vote.vote.vote_id.clone(),
                second_proposal_hash,
                first_proposal_hash,
            )
        };
    let evidence_id = block_equivocation_evidence_id(BlockEquivocationEvidenceIdInput {
        genesis: &genesis,
        kind: "block_vote",
        block_height: first_proposal.block_height,
        view: first_proposal.view,
        validator: &first_vote.vote.validator,
        first_evidence_id: &first_evidence_id,
        second_evidence_id: &second_evidence_id,
        first_target_hash: &first_target_hash,
        second_target_hash: &second_target_hash,
    })?;
    let evidence = BlockEquivocationEvidenceFile {
        schema: BLOCK_EQUIVOCATION_EVIDENCE_FILE_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        kind: "block_vote".to_string(),
        block_height: first_proposal.block_height,
        view: first_proposal.view,
        validator: first_vote.vote.validator,
        first_evidence_kind: "block_vote".to_string(),
        second_evidence_kind: "block_vote".to_string(),
        first_evidence_id,
        second_evidence_id,
        first_target_kind: "proposal".to_string(),
        second_target_kind: "proposal".to_string(),
        first_target_hash,
        second_target_hash,
        evidence_id,
    };
    Ok(evidence)
}

pub fn detect_block_proposal_equivocation(
    options: BlockProposalEquivocationOptions,
) -> io::Result<BlockEquivocationEvidenceFile> {
    let evidence = build_block_proposal_equivocation_evidence(&options)?;
    write_block_equivocation_evidence_file(&options.evidence_file, &evidence)?;
    Ok(evidence)
}

pub fn verify_block_proposal_equivocation(
    options: BlockProposalEquivocationOptions,
) -> io::Result<BlockEquivocationEvidenceFile> {
    let expected = build_block_proposal_equivocation_evidence(&options)?;
    let actual = read_block_equivocation_evidence_file(&options.evidence_file)?;
    if actual != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal equivocation evidence mismatch",
        ));
    }
    Ok(actual)
}

fn build_block_proposal_equivocation_evidence(
    options: &BlockProposalEquivocationOptions,
) -> io::Result<BlockEquivocationEvidenceFile> {
    verify_blocks(NodeOptions {
        data_dir: options.data_dir.clone(),
    })?;
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let validators = active_validator_ids(&governance)?;

    let first_proposal = read_block_proposal_file(&options.first_proposal_file, genesis.large_block_files())?;
    let second_proposal = read_block_proposal_file(&options.second_proposal_file, genesis.large_block_files())?;
    validate_block_vote_equivocation_proposal(&first_proposal, &genesis, &validators)?;
    validate_block_vote_equivocation_proposal(&second_proposal, &genesis, &validators)?;
    require_signed_block_proposal(&first_proposal)?;
    require_signed_block_proposal(&second_proposal)?;
    verify_block_proposal_signature_if_present(&store, &first_proposal)?;
    verify_block_proposal_signature_if_present(&store, &second_proposal)?;
    if first_proposal.block_height != second_proposal.block_height
        || first_proposal.view != second_proposal.view
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal equivocation requires proposals for the same height and view",
        ));
    }
    if first_proposal.proposer != second_proposal.proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal equivocation requires proposals from the same proposer",
        ));
    }

    let first_proposal_hash = block_proposal_hash(&first_proposal)?;
    let second_proposal_hash = block_proposal_hash(&second_proposal)?;
    if first_proposal_hash == second_proposal_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal equivocation requires conflicting proposal targets",
        ));
    }

    let (first_evidence_id, second_evidence_id, first_target_hash, second_target_hash) =
        if first_proposal_hash <= second_proposal_hash {
            (
                first_proposal_hash.clone(),
                second_proposal_hash.clone(),
                first_proposal_hash,
                second_proposal_hash,
            )
        } else {
            (
                second_proposal_hash.clone(),
                first_proposal_hash.clone(),
                second_proposal_hash,
                first_proposal_hash,
            )
        };
    let evidence_id = block_equivocation_evidence_id(BlockEquivocationEvidenceIdInput {
        genesis: &genesis,
        kind: "block_proposal",
        block_height: first_proposal.block_height,
        view: first_proposal.view,
        validator: &first_proposal.proposer,
        first_evidence_id: &first_evidence_id,
        second_evidence_id: &second_evidence_id,
        first_target_hash: &first_target_hash,
        second_target_hash: &second_target_hash,
    })?;
    let evidence = BlockEquivocationEvidenceFile {
        schema: BLOCK_EQUIVOCATION_EVIDENCE_FILE_SCHEMA.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        kind: "block_proposal".to_string(),
        block_height: first_proposal.block_height,
        view: first_proposal.view,
        validator: first_proposal.proposer,
        first_evidence_kind: "block_proposal".to_string(),
        second_evidence_kind: "block_proposal".to_string(),
        first_evidence_id,
        second_evidence_id,
        first_target_kind: "proposal".to_string(),
        second_target_kind: "proposal".to_string(),
        first_target_hash,
        second_target_hash,
        evidence_id,
    };
    Ok(evidence)
}

pub fn certify_batch_round(
    options: BatchCertificateRoundOptions,
) -> io::Result<BatchCertificateRoundReport> {
    if !options.validator_key_dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "validator key directory `{}` not found",
                options.validator_key_dir.display()
            ),
        ));
    }
    std::fs::create_dir_all(&options.vote_dir)?;
    if let Some(parent) = options
        .proposal_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(parent) = options
        .certificate_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }

    let mut proposal = propose_batch(BatchProposalOptions {
        data_dir: options.data_dir.clone(),
        verify_block_log: !options.skip_block_log_verify,
        batch_kind: options.batch_kind.clone(),
        batch_file: options.batch_file.clone(),
        proposal_file: options.proposal_file.clone(),
        view: options.view,
        timeout_certificate_file: options.timeout_certificate_file.clone(),
        key_file: None,
        validator_id: None,
    })?;
    let store = NodeStore::new(&options.data_dir);
    crate::check_operator_batch_submission(&proposal, &options.batch_file)?;
    let proposer = proposal.proposer.clone();
    let proposer_key_file = options
        .validator_key_dir
        .join(format!("{proposer}.validator_keys.json"));
    sign_block_proposal_file(
        &store,
        &mut proposal,
        &proposer_key_file,
        Some(proposer.as_str()),
    )?;
    write_block_proposal_file(&options.proposal_file, &proposal)?;
    if let Some(block_height) = options.block_height {
        if proposal.block_height != block_height {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "proposed block height {} does not match --height {block_height}",
                    proposal.block_height
                ),
            ));
        }
    }

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let target = block_vote_target(
        &store,
        &genesis,
        Some(&options.batch_file),
        Some(&options.proposal_file),
        options.timeout_certificate_file.as_deref(),
        Some(proposal.block_height),
    )?;
    let proposal_hash = target.proposal_hash.clone().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "certified batch round did not produce proposal hash",
        )
    })?;

    let mut vote_files = Vec::with_capacity(target.validators.len());
    for validator_id in &target.validators {
        let key_file = options
            .validator_key_dir
            .join(format!("{validator_id}.validator_keys.json"));
        if !key_file.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "split validator key file `{}` not found",
                    key_file.display()
                ),
            ));
        }
        let vote_file = options
            .vote_dir
            .join(format!("{validator_id}.block_vote.json"));
        let vote = create_block_vote(BlockVoteOptions {
            data_dir: options.data_dir.clone(),
            verify_block_log: !options.skip_block_log_verify,
            key_file,
            validator_id: Some(validator_id.clone()),
            batch_file: Some(options.batch_file.clone()),
            proposal_file: Some(options.proposal_file.clone()),
            timeout_certificate_file: options.timeout_certificate_file.clone(),
            block_height: Some(proposal.block_height),
            vote_file: vote_file.clone(),
        })?;
        if vote.vote.validator != *validator_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "split vote validator `{}` did not match expected `{validator_id}`",
                    vote.vote.validator
                ),
            ));
        }
        vote_files.push(vote_file);
    }

    let certificate = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: options.data_dir.clone(),
        verify_block_log: !options.skip_block_log_verify,
        batch_file: Some(options.batch_file.clone()),
        proposal_file: Some(options.proposal_file.clone()),
        timeout_certificate_file: options.timeout_certificate_file.clone(),
        block_height: Some(proposal.block_height),
        vote_files: vote_files.clone(),
        certificate_file: options.certificate_file.clone(),
    })?;
    if certificate.certificate.validators != target.validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "certified batch round validator set mismatch",
        ));
    }
    let expected_quorum = block_certificate_quorum(&target.validators)?;
    if certificate.certificate.quorum != expected_quorum
        || certificate.certificate.votes.len() < expected_quorum
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "certified batch round quorum mismatch",
        ));
    }

    Ok(BatchCertificateRoundReport {
        schema: "postfiat.batch_certificate_round.v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        batch_kind: proposal.batch_kind,
        batch_id: proposal.batch_id,
        block_height: proposal.block_height,
        view: proposal.view,
        proposal_hash,
        certificate_id: certificate.certificate_id,
        validators: target.validators,
        vote_count: certificate.certificate.votes.len(),
        proposal_file: options.proposal_file.display().to_string(),
        certificate_file: options.certificate_file.display().to_string(),
        vote_dir: options.vote_dir.display().to_string(),
        vote_files: vote_files
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
        private_key_policy: CertificateRoundPrivateKeyPolicy {
            split_key_files: true,
            private_key_material_redacted: true,
        },
        round_ok: true,
    })
}

fn select_block(blocks: &BlockLog, block_height: Option<u64>) -> io::Result<&BlockRecord> {
    match block_height {
        Some(height) => blocks
            .blocks
            .iter()
            .find(|block| block.header.height == height)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, format!("block {height} not found"))
            }),
        None => blocks.blocks.last().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "block log has no committed blocks")
        }),
    }
}

fn select_validator_key_record<'a>(
    key_file: &'a ValidatorKeyFile,
    validator_id: Option<&str>,
) -> io::Result<&'a ValidatorKeyRecord> {
    if let Some(validator_id) = validator_id.filter(|validator_id| !validator_id.is_empty()) {
        return validator_key_record(key_file, validator_id);
    }
    match key_file.validators.as_slice() {
        [record] => Ok(record),
        [] => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "validator key file has no validators",
        )),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "validator key file has multiple validators; pass --validator",
        )),
    }
}

struct BlockVoteTargetWithTimings {
    target: BlockVoteTarget,
    timings: BlockVoteTargetTimingReport,
}

fn block_vote_target(
    store: &NodeStore,
    genesis: &Genesis,
    batch_file: Option<&Path>,
    proposal_file: Option<&Path>,
    timeout_certificate_file: Option<&Path>,
    block_height: Option<u64>,
) -> io::Result<BlockVoteTarget> {
    Ok(block_vote_target_with_timings(
        store,
        genesis,
        batch_file,
        proposal_file,
        timeout_certificate_file,
        block_height,
    )?
        .target)
}

fn block_vote_target_with_timings(
    store: &NodeStore,
    genesis: &Genesis,
    batch_file: Option<&Path>,
    proposal_file: Option<&Path>,
    timeout_certificate_file: Option<&Path>,
    block_height: Option<u64>,
) -> io::Result<BlockVoteTargetWithTimings> {
    let total_start = std::time::Instant::now();
    let mut timings = BlockVoteTargetTimingReport {
        schema: "postfiat.block_vote_target_timing.v1".to_string(),
        ..BlockVoteTargetTimingReport::default()
    };
    if let Some(proposal_file) = proposal_file {
        let batch_file = batch_file.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "--batch-file is required with --proposal-file",
            )
        })?;
        let stage_start = std::time::Instant::now();
        let proposal = read_block_proposal_file(proposal_file, genesis.large_block_files())?;
        timings.proposal_read_ms = node_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        validate_block_proposal_file(&proposal, genesis)?;
        timings.proposal_validate_ms = node_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        verify_block_proposal_signature_if_present(store, &proposal)?;
        timings.proposal_signature_verify_ms = node_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        if let Some(block_height) = block_height {
            if proposal.block_height != block_height {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "proposal block height {} does not match --height {block_height}",
                        proposal.block_height
                    ),
                ));
            }
        }
        timings.proposal_height_check_ms = node_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        validate_block_proposal_timeout_evidence(
            store,
            &proposal,
            timeout_certificate_file,
            false,
        )?;
        timings.timeout_evidence_ms = node_timing_elapsed_ms(stage_start);

        reset_asset_orchard_private_egress_timings();
        reset_asset_orchard_swap_timings();
        reset_asset_orchard_private_egress_node_timings();
        let stage_start = std::time::Instant::now();
        let (expected, shielded_breakdown) = build_ordered_batch_proposal_with_timings(
            store,
            &proposal.batch_kind,
            batch_file,
            Some(proposal.view),
            Some(&proposal.fastpay_pre_state_effects),
        )?;
        let mut comparable_proposal = proposal.clone();
        comparable_proposal.signature = None;
        // The time and late votes are the proposer's choice, not derived from
        // the batch: they are checked on their own below, before the vote.
        let mut expected = expected;
        expected.block_time_ms = proposal.block_time_ms;
        expected.late_votes = proposal.late_votes.clone();
        if expected != comparable_proposal {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "block proposal does not match local batch and state",
            ));
        }
        timings.proposal_rebuild_compare_ms = node_timing_elapsed_ms(stage_start);
        let mut private_egress_verifier_breakdown = take_asset_orchard_private_egress_timings();
        let asset_orchard_swap_verifier_breakdown = take_asset_orchard_swap_timings();
        let mut private_egress_state_breakdown = take_asset_orchard_private_egress_node_timings();
        if let Some(shielded_breakdown) = shielded_breakdown {
            if private_egress_verifier_breakdown.is_empty() {
                private_egress_verifier_breakdown =
                    shielded_breakdown.private_egress_verifier_breakdown.clone();
            }
            if private_egress_state_breakdown.is_empty() {
                private_egress_state_breakdown =
                    shielded_breakdown.private_egress_state_breakdown.clone();
            }
        }
        // The shielded proposal report clones the same thread-local collectors
        // returned above. Select one source, then sum once; adding both would
        // report every proof verification twice.
        timings.local_proof_verify_ms = private_egress_verifier_breakdown
            .proof_verifications
            .iter()
            .map(|timing| timing.halo2_verify_proof_ms)
            .sum::<f64>()
            + asset_orchard_swap_verifier_breakdown
                .proof_verifications
                .iter()
                .map(|timing| timing.halo2_verify_proof_ms)
                .sum::<f64>();
        timings.private_egress_verifier_breakdown = private_egress_verifier_breakdown;
        timings.private_egress_state_breakdown = private_egress_state_breakdown;
        timings.asset_orchard_swap_verifier_breakdown =
            asset_orchard_swap_verifier_breakdown;

        let stage_start = std::time::Instant::now();
        let governance = governance_with_due_validator_registry_activations(
            store,
            genesis,
            proposal.block_height,
        )?;
        validate_bridge_exit_root_activation(&proposal, genesis, &governance)?;
        validate_external_lane_export_root_activation(&proposal, genesis, &governance)?;
        crate::block_clock::validate_proposal_block_clock(
            store,
            genesis,
            &proposal,
            Some(crate::block_clock::unix_now_ms()),
        )?;
        timings.governance_ms = node_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let validators = active_validator_ids(&governance)?;
        timings.active_validators_ms = node_timing_elapsed_ms(stage_start);

        let stage_start = std::time::Instant::now();
        let proposal_hash = block_proposal_hash(&proposal)?;
        timings.proposal_hash_ms = node_timing_elapsed_ms(stage_start);
        timings.total_ms = node_timing_elapsed_ms(total_start);
        if timings.local_proof_verify_ms > 0.0 {
            if let Err(error) = record_local_proof_verify_latency(store, timings.local_proof_verify_ms)
            {
                eprintln!("WARN failed to persist non-gating proof latency telemetry: {error}");
            }
        }
        return Ok(BlockVoteTargetWithTimings {
            target: BlockVoteTarget {
            evidence: OwnedBlockEvidence::from_proposal(&proposal),
            validators,
            block_hash: None,
            proposal_hash: Some(proposal_hash),
            },
            timings,
        });
    }
    if batch_file.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--batch-file requires --proposal-file",
        ));
    }
    let stage_start = std::time::Instant::now();
    let blocks = store.read_blocks()?;
    let block = select_block(&blocks, block_height)?;
    timings.block_read_ms = node_timing_elapsed_ms(stage_start);
    timings.total_ms = node_timing_elapsed_ms(total_start);
    Ok(BlockVoteTargetWithTimings {
        target: BlockVoteTarget {
            evidence: OwnedBlockEvidence::from_block(block),
            validators: block.header.certificate.validators.clone(),
            block_hash: Some(block.header.block_hash.clone()),
            proposal_hash: None,
        },
        timings,
    })
}

fn validate_block_proposal_file(proposal: &BlockProposalFile, genesis: &Genesis) -> io::Result<()> {
    if proposal.schema != BLOCK_PROPOSAL_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported block proposal schema `{}`", proposal.schema),
        ));
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if proposal.chain_id != genesis.chain_id
        || proposal.genesis_hash != expected_genesis_hash
        || proposal.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal chain domain mismatch",
        ));
    }
    if proposal.block_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal height must be nonzero",
        ));
    }
    normalize_block_proposal_batch_kind(Some(&proposal.batch_kind))?;
    if proposal.parent_hash.is_empty()
        || proposal.proposer.is_empty()
        || proposal.batch_id.is_empty()
        || proposal.payload_hash.is_empty()
        || proposal.state_root.is_empty()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal contains empty evidence fields",
        ));
    }
    if proposal.receipt_count != proposal.receipt_ids.len() as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal receipt count mismatch",
        ));
    }
    validate_unique_receipt_ids(&proposal.receipt_ids, "block proposal")?;
    if let Some(root) = &proposal.external_lane_export_root {
        validate_lower_hex_len("block_proposal.external_lane_export_root", root, 96)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    }
    if let Some(root) = &proposal.pftl_uniswap_receipt_root {
        validate_lower_hex_len("block_proposal.pftl_uniswap_receipt_root", root, 96)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if !consensus_v2_active_at(genesis, proposal.block_height) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PFTL-Uniswap receipt roots require consensus v2 finality",
            ));
        }
    }
    validate_fastpay_pre_state_effects(&proposal.fastpay_pre_state_effects)?;
    if let Some(signature) = proposal.signature.as_ref() {
        if signature.signer.is_empty()
            || signature.algorithm_id.is_empty()
            || signature.public_key_hex.is_empty()
            || signature.signature_hex.is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "block proposal signature contains empty fields",
            ));
        }
    }
    Ok(())
}

fn validate_bridge_exit_root_activation(
    proposal: &BlockProposalFile,
    genesis: &Genesis,
    governance: &GovernanceState,
) -> io::Result<()> {
    let active = bridge_exit_root_activation_height_for_chain(governance)
        .is_some_and(|height| proposal.block_height >= height);
    match (active, proposal.bridge_exit_root.as_deref()) {
        (false, None) => Ok(()),
        (false, Some(_)) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal supplies bridge_exit_root before activation",
        )),
        (true, None) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "activated block proposal omits bridge_exit_root",
        )),
        (true, Some(root)) => {
            if !consensus_v2_active_at(genesis, proposal.block_height) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bridge-exit-root activation requires consensus v2 finality",
                ));
            }
            validate_lower_hex_len("block_proposal.bridge_exit_root", root, 96)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        }
    }
}

/// The lane export root's presence follows its activation height exactly,
/// as the bridge-exit root's does: refused before it is hashed or signed.
fn validate_external_lane_export_root_activation(
    proposal: &BlockProposalFile,
    genesis: &Genesis,
    governance: &GovernanceState,
) -> io::Result<()> {
    let active = postfiat_types::external_lane_export_root_active_at(
        genesis,
        governance,
        proposal.block_height,
    );
    match (active, proposal.external_lane_export_root.as_deref()) {
        (false, None) => Ok(()),
        (false, Some(_)) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal supplies external_lane_export_root before activation",
        )),
        (true, None) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "activated block proposal omits external_lane_export_root",
        )),
        (true, Some(root)) => {
            if !consensus_v2_active_at(genesis, proposal.block_height) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "external-lane export-root activation requires consensus v2 finality",
                ));
            }
            validate_lower_hex_len("block_proposal.external_lane_export_root", root, 96)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        }
    }
}

#[cfg(test)]
mod bridge_exit_root_activation_tests {
    use super::*;

    fn proposal(height: u64, root: Option<String>) -> BlockProposalFile {
        let genesis = Genesis::new("postfiat-tier4-test");
        BlockProposalFile {
            schema: BLOCK_PROPOSAL_FILE_SCHEMA.to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            block_height: height,
            view: 0,
            parent_hash: "11".repeat(48),
            proposer: "validator-0".to_string(),
            batch_kind: BATCH_KIND_TRANSPARENT.to_string(),
            batch_id: "22".repeat(48),
            payload_hash: "33".repeat(48),
            state_root: "44".repeat(48),
            bridge_exit_root: root,
            pftl_uniswap_receipt_root: None,
            external_lane_export_root: None,
            block_time_ms: None,
            late_votes: Vec::new(),
            receipt_count: 0,
            receipt_ids: Vec::new(),
            fastpay_pre_state_effects: Vec::new(),
            signature: None,
        }
    }

    fn governance(activation_height: u32) -> GovernanceState {
        let mut governance = GovernanceState::new(1);
        governance.apply(GovernanceAmendment {
            amendment_id: "bridge-exit-root-activation".to_string(),
            chain_id: "postfiat-tier4-test".to_string(),
            genesis_hash: "aa".repeat(48),
            protocol_version: 1,
            instance_id: "tier4".to_string(),
            proposal_id: "tier4-proposal".to_string(),
            certificate_id: "tier4-certificate".to_string(),
            proposer: "validator-0".to_string(),
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            kind: GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT.to_string(),
            value: activation_height,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            support: vec!["validator-0".to_string()],
            votes: Vec::new(),
            signed_authorizations: Vec::new(),
        });
        governance
    }

    #[test]
    fn proposer_signature_reserves_durable_proposal_lock_before_returning() {
        let data_dir = std::env::temp_dir().join(format!(
            "postfiat-proposer-signing-lock-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-tier4-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init proposer signing test");
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let key_file = data_dir.join(VALIDATOR_KEYS_FILE);
        let mut first = proposal(1, None);
        first.genesis_hash = genesis_hash(&genesis);
        first.protocol_version = genesis.protocol_version;
        let signed = sign_verified_block_proposal(&data_dir, first.clone(), &key_file, "validator-0")
            .expect("first proposer signature");
        verify_signed_block_proposal(&data_dir, &signed).expect("signature verifies");
        let same = sign_verified_block_proposal(&data_dir, first.clone(), &key_file, "validator-0")
            .expect("retry of exactly the same proposal");
        assert_eq!(signed, same);

        let mut conflicting = first;
        conflicting.payload_hash = "55".repeat(48);
        let error = sign_verified_block_proposal(&data_dir, conflicting, &key_file, "validator-0")
            .expect_err("new store instance must reject a conflicting proposal");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(error.to_string().contains("conflicting block proposal vote"), "{error}");
        std::fs::remove_dir_all(data_dir).expect("cleanup proposer signing test");
    }

    #[test]
    fn proposer_durable_lock_property_rejects_conflicting_payloads_after_signing() {
        let data_dir = std::env::temp_dir().join(format!("postfiat-proposer-lock-property-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .expect("clock").as_nanos()));
        init(InitOptions { data_dir: data_dir.clone(),
            chain_id: "postfiat-tier4-test".to_string(),
            node_id: "validator-0".to_string(), validator_count: 1,
        }).expect("initialize signer fixture");
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let key_file = data_dir.join(VALIDATOR_KEYS_FILE);
        let mut first = proposal(1, None);
        first.genesis_hash = genesis_hash(&genesis);
        first.protocol_version = genesis.protocol_version;
        let signed = sign_verified_block_proposal(&data_dir, first.clone(),
            &key_file, "validator-0").expect("sign and reserve lock");
        verify_signed_block_proposal(&data_dir, &signed).expect("signature verifies");
        for byte in 0..8 {
            let mut conflict = first.clone();
            conflict.payload_hash = format!("{byte:02x}").repeat(48);
            let error = sign_verified_block_proposal(&data_dir, conflict,
                &key_file, "validator-0").expect_err("durable lock forbids new payload");
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "byte={byte}: {error}");
        }
        std::fs::remove_dir_all(data_dir).expect("cleanup");
    }

    #[test]
    fn supplied_proposal_rejects_duplicate_receipt_ids() {
        let genesis = Genesis::new("postfiat-tier4-test");
        let mut duplicate = proposal(1, None);
        duplicate.receipt_ids = vec!["same-transaction".to_string(); 2];
        duplicate.receipt_count = 2;

        let error = validate_block_proposal_file(&duplicate, &genesis)
            .expect_err("duplicate receipt ids must not be eligible for votes");
        assert!(error.to_string().contains("duplicate receipt id"), "{error}");
    }

    #[test]
    fn supplied_proposal_receipt_id_property_rejects_every_duplicate_position() {
        let genesis = Genesis::new("postfiat-tier4-test");
        for length in 0..=16 {
            let unique = (0..length).map(|index| format!("receipt-{index}"))
                .collect::<Vec<_>>();
            let mut candidate = proposal(1, None);
            candidate.receipt_count = length;
            candidate.receipt_ids = unique.clone();
            validate_block_proposal_file(&candidate, &genesis)
                .expect("distinct receipts must be admissible");
            for duplicate_at in 1..length {
                candidate.receipt_ids[duplicate_at as usize] = unique[0].clone();
                let error = validate_block_proposal_file(&candidate, &genesis)
                    .expect_err("repeated receipt must reject before signing");
                assert!(error.to_string().contains("duplicate receipt id"), "{error}");
                candidate.receipt_ids[duplicate_at as usize] = unique[duplicate_at as usize].clone();
            }
            candidate.receipt_ids.reverse();
            validate_block_proposal_file(&candidate, &genesis)
                .expect("reordered unique receipts must remain admissible");
        }
    }

    #[test]
    fn bridge_exit_root_encoding_is_exactly_activation_gated() {
        let mut genesis = Genesis::new("postfiat-tier4-test");
        genesis.consensus_v2_activation_height = Some(1);
        let governance = governance(10);
        let root = postfiat_types::bridge_exit_empty_root_v1();

        validate_bridge_exit_root_activation(&proposal(9, None), &genesis, &governance)
            .expect("legacy encoding before activation");
        assert!(validate_bridge_exit_root_activation(
            &proposal(9, Some(root.clone())),
            &genesis,
            &governance,
        )
        .is_err());
        assert!(validate_bridge_exit_root_activation(
            &proposal(10, None),
            &genesis,
            &governance,
        )
        .is_err());
        validate_bridge_exit_root_activation(
            &proposal(10, Some(root)),
            &genesis,
            &governance,
        )
        .expect("v1 exit root at activation");
    }

    #[test]
    fn external_lane_export_root_encoding_is_exactly_activation_gated() {
        let mut genesis = Genesis::new("postfiat-tier4-test");
        genesis.external_lane_export_root_activation_height = Some(10);
        let governance = GovernanceState::new(4);
        let root = postfiat_types::bridge_exit_empty_root_v1();
        let with_root = |height: u64, root: Option<String>| {
            let mut proposal = proposal(height, None);
            proposal.external_lane_export_root = root;
            proposal
        };
        let check = |genesis: &Genesis, proposal: BlockProposalFile| {
            validate_external_lane_export_root_activation(&proposal, genesis, &governance)
        };
        // Inactive and missing; inactive and present; active and missing.
        check(&genesis, with_root(9, None)).expect("no root before activation");
        let error = check(&genesis, with_root(9, Some(root.clone()))).unwrap_err();
        assert!(error.to_string().contains("before activation"), "{error}");
        let error = check(&genesis, with_root(10, None)).unwrap_err();
        assert!(error.to_string().contains("omits external_lane_export_root"), "{error}");
        // Active and present, without and with consensus v2.
        let error = check(&genesis, with_root(10, Some(root.clone()))).unwrap_err();
        assert!(error.to_string().contains("requires consensus v2"), "{error}");
        genesis.consensus_v2_activation_height = Some(1);
        check(&genesis, with_root(10, Some(root))).expect("root at activation");
        assert!(check(&genesis, with_root(10, Some("ab".to_string()))).is_err());
    }
}

/// A proposal whose lane export root presence does not follow the activation
/// height is refused through every entry point that signs it, votes for it,
/// reads a vote for it or certifies it, and nothing is signed or written.
#[cfg(test)]
mod external_lane_export_root_entry_point_tests {
    use super::*;

    /// Consensus v2 from height 1, the export root from height 2.
    const ACTIVATION: u64 = 2;
    const BEFORE: &str = "supplies external_lane_export_root before activation";
    const OMITS: &str = "omits external_lane_export_root";

    struct Fixture {
        data_dir: PathBuf,
        genesis: Genesis,
        key_file: PathBuf,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.data_dir);
        }
    }

    fn fixture(label: &str) -> Fixture {
        let data_dir = std::env::temp_dir().join(format!(
            "pf-export-root-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let mut genesis = Genesis::try_new_with_validator_count("postfiat-tier4-test", 1)
            .expect("genesis");
        genesis.consensus_v2_activation_height = Some(1);
        genesis.external_lane_export_root_activation_height = Some(ACTIVATION);
        crate::lifecycle_queries::init_with_genesis(
            data_dir.clone(),
            "validator-0".to_string(),
            genesis,
        )
        .expect("init");
        let genesis = NodeStore::new(&data_dir).read_genesis().expect("genesis");
        let key_file = data_dir.join(VALIDATOR_KEYS_FILE);
        Fixture { data_dir, genesis, key_file }
    }

    fn proposal(fx: &Fixture, height: u64, root: bool) -> BlockProposalFile {
        BlockProposalFile {
            schema: BLOCK_PROPOSAL_FILE_SCHEMA.to_string(),
            chain_id: fx.genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&fx.genesis),
            protocol_version: fx.genesis.protocol_version,
            block_height: height,
            view: 0,
            parent_hash: "11".repeat(48),
            proposer: "validator-0".to_string(),
            batch_kind: BATCH_KIND_TRANSPARENT.to_string(),
            batch_id: "22".repeat(48),
            payload_hash: "33".repeat(48),
            state_root: "44".repeat(48),
            bridge_exit_root: None,
            pftl_uniswap_receipt_root: None,
            external_lane_export_root: root.then(postfiat_types::bridge_exit_empty_root_v1),
            block_time_ms: None,
            late_votes: Vec::new(),
            receipt_count: 0,
            receipt_ids: Vec::new(),
            fastpay_pre_state_effects: Vec::new(),
            signature: None,
        }
    }

    /// A root before the activation height and none from it on, each with the
    /// refusal it must meet and the well-formed proposal for the same slot.
    fn wrong_presences(fx: &Fixture) -> [(BlockProposalFile, &'static str, BlockProposalFile); 2] {
        [
            (proposal(fx, ACTIVATION - 1, true), BEFORE, proposal(fx, ACTIVATION - 1, false)),
            (proposal(fx, ACTIVATION, false), OMITS, proposal(fx, ACTIVATION, true)),
        ]
    }

    fn assert_refused(result: io::Result<impl std::fmt::Debug>, expected: &str) {
        let error = result.expect_err("wrong export root presence must be refused");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
        assert!(error.to_string().contains(expected), "{error}");
    }

    /// Signs `proposal` with the validator key directly, past every check.
    fn forge_signature(fx: &Fixture, mut proposal: BlockProposalFile) -> BlockProposalFile {
        let signer = validator_signer_for(&fx.key_file).expect("signer");
        let key = signer
            .validator_key(BLOCK_PROPOSAL_SIGNATURE_CONTEXT, Some("validator-0"))
            .expect("key");
        let message = block_proposal_signature_message(&proposal).expect("message");
        let signature = signer
            .sign(&key.node_id, BLOCK_PROPOSAL_SIGNATURE_CONTEXT, &message)
            .expect("sign");
        proposal.signature = Some(BlockProposalSignature {
            signer: key.node_id,
            algorithm_id: key.algorithm_id,
            public_key_hex: key.public_key_hex,
            signature_hex: bytes_to_hex(&signature),
        });
        proposal
    }

    /// Writes a vote for `proposal` with the validator key, past the
    /// proposal checks, so the reading and certifying paths have one.
    fn forge_vote(fx: &Fixture, proposal: &BlockProposalFile, vote_file: &Path) {
        let store = NodeStore::new(&fx.data_dir);
        let target = BlockVoteTarget {
            evidence: OwnedBlockEvidence::from_proposal(proposal),
            validators: vec!["validator-0".to_string()],
            block_hash: None,
            proposal_hash: Some(block_proposal_hash(proposal).expect("hash")),
        };
        create_block_vote_for_target(
            &store,
            &fx.genesis,
            target,
            &fx.key_file,
            Some("validator-0"),
            vote_file,
        )
        .expect("forged vote");
    }

    fn vote_options(fx: &Fixture, proposal: BlockProposalFile, vote_file: &Path) -> BlockVoteForVerifiedProposalOptions {
        BlockVoteForVerifiedProposalOptions {
            data_dir: fx.data_dir.clone(),
            verify_block_log: false,
            key_file: fx.key_file.clone(),
            validator_id: Some("validator-0".to_string()),
            block_height: Some(proposal.block_height),
            proposal,
            vote_file: vote_file.to_path_buf(),
        }
    }

    /// `sign_verified_block_proposal`: refused before the key is opened, and
    /// no proposal lock is taken, so the right proposal for the slot signs.
    #[test]
    fn external_lane_export_root_wrong_presence_is_not_signed_as_a_proposal() {
        let fx = fixture("sign");
        let missing_key = fx.data_dir.join("missing.validator_keys.json");
        for (wrong, expected, right) in wrong_presences(&fx) {
            assert_refused(
                sign_verified_block_proposal(&fx.data_dir, wrong.clone(), &missing_key, "validator-0"),
                expected,
            );
            assert_refused(
                sign_verified_block_proposal(&fx.data_dir, wrong, &fx.key_file, "validator-0"),
                expected,
            );
            let signed = sign_verified_block_proposal(&fx.data_dir, right, &fx.key_file, "validator-0")
                .expect("the right proposal for the slot is still signable");
            verify_signed_block_proposal(&fx.data_dir, &signed).expect("signature verifies");
        }
    }

    /// `verify_signed_block_proposal`: a proposal signed past the checks is
    /// still refused when its signature is verified.
    #[test]
    fn external_lane_export_root_wrong_presence_fails_signed_proposal_verification() {
        let fx = fixture("verify");
        for (wrong, expected, _) in wrong_presences(&fx) {
            let forged = forge_signature(&fx, wrong);
            assert_refused(verify_signed_block_proposal(&fx.data_dir, &forged), expected);
        }
    }

    /// `create_block_vote_for_verified_proposal`, unsigned and signed: no vote
    /// file is written and no vote lock is taken.
    #[test]
    fn external_lane_export_root_wrong_presence_is_not_voted_for() {
        let fx = fixture("vote");
        for (wrong, expected, right) in wrong_presences(&fx) {
            let height = wrong.block_height;
            let vote_file = fx.data_dir.join(format!("{height}.block-vote.json"));
            let signed = forge_signature(&fx, wrong.clone());
            for candidate in [wrong, signed] {
                assert_refused(
                    create_block_vote_for_verified_proposal(vote_options(&fx, candidate, &vote_file)),
                    expected,
                );
                assert!(!vote_file.exists(), "a vote was written for height {height}");
            }
            create_block_vote_for_verified_proposal(vote_options(&fx, right, &vote_file))
                .expect("the right proposal for the slot is still votable");
            assert!(vote_file.exists());
        }
    }

    /// `read_block_vote_for_verified_proposal`: a vote signed for the
    /// proposal past the checks is not accepted.
    #[test]
    fn external_lane_export_root_wrong_presence_vote_is_not_read() {
        let fx = fixture("read");
        for (wrong, expected, _) in wrong_presences(&fx) {
            let vote_file = fx.data_dir.join(format!("{}.block-vote.json", wrong.block_height));
            forge_vote(&fx, &wrong, &vote_file);
            assert_refused(
                read_block_vote_for_verified_proposal(&fx.data_dir, &wrong, &vote_file),
                expected,
            );
        }
    }

    /// `aggregate_prevalidated_verified_block_certificate`: a vote for the
    /// proposal does not become a certificate, and none is written.
    #[test]
    fn external_lane_export_root_wrong_presence_is_not_certified() {
        let fx = fixture("certify");
        for (wrong, expected, _) in wrong_presences(&fx) {
            let height = wrong.block_height;
            let vote_file = fx.data_dir.join(format!("{height}.block-vote.json"));
            let certificate_file = fx.data_dir.join(format!("{height}.block-certificate.json"));
            forge_vote(&fx, &wrong, &vote_file);
            let options = BlockCertificateOptions {
                data_dir: fx.data_dir.clone(),
                verify_block_log: false,
                batch_file: None,
                proposal_file: None,
                timeout_certificate_file: None,
                block_height: Some(height),
                vote_files: vec![vote_file],
                certificate_file: certificate_file.clone(),
            };
            assert_refused(
                aggregate_prevalidated_verified_block_certificate(options, &wrong, &wrong),
                expected,
            );
            assert!(
                !certificate_file.exists(),
                "a certificate was written for height {height}"
            );
        }
    }
}

fn proposal_signing_registry(
    store: &NodeStore,
    genesis: &Genesis,
    height: u64,
) -> io::Result<(GovernanceState, ValidatorRegistry)> {
    if genesis.compact_votes_at(height) {
        return validator_set_state_for_block(store, genesis, height);
    }
    let governance = governance_with_due_validator_registry_activations(store, genesis, height)?;
    let registry = read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
    Ok((governance, registry))
}

fn sign_block_proposal_file(
    store: &NodeStore,
    proposal: &mut BlockProposalFile,
    key_file: &Path,
    validator_id: Option<&str>,
) -> io::Result<()> {
    if proposal.signature.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "block proposal is already signed",
        ));
    }
    storage_vote_guard::require_unambiguous_storage_for_vote(
        store.data_dir(),
        proposal.block_height,
        Some(&proposal.parent_hash),
    )?;
    let signer = validator_signer_for(key_file)?;
    let key_record = signer.validator_key(BLOCK_PROPOSAL_SIGNATURE_CONTEXT, validator_id)?;
    if key_record.node_id != proposal.proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "proposal signer `{}` does not match proposer `{}`",
                key_record.node_id, proposal.proposer
            ),
        ));
    }
    let genesis = store.read_genesis()?;
    let (governance, registry) = proposal_signing_registry(store, &genesis, proposal.block_height)?;
    validate_bridge_exit_root_activation(proposal, &genesis, &governance)?;
    validate_external_lane_export_root_activation(proposal, &genesis, &governance)?;
    let validators = active_validator_ids(&governance)?;
    if !validators
        .iter()
        .any(|validator| validator == &key_record.node_id)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "proposal signer `{}` is not in validator set",
                key_record.node_id
            ),
        ));
    }
    let registry_record = validator_registry_record(&registry, &key_record.node_id)?;
    if key_record.algorithm_id != registry_record.algorithm_id
        || key_record.public_key_hex != registry_record.public_key_hex
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "proposal signer `{}` key does not match registry",
                key_record.node_id
            ),
        ));
    }

    let target = BlockVoteTarget {
        evidence: OwnedBlockEvidence::from_proposal(proposal),
        validators,
        block_hash: None,
        proposal_hash: Some(block_proposal_hash(proposal)?),
    };
    reserve_block_proposal_vote_lock(store, &genesis, &target, &key_record.node_id)?;

    let message = block_proposal_signature_message(proposal)?;
    let signature = signer.sign(&key_record.node_id, BLOCK_PROPOSAL_SIGNATURE_CONTEXT, &message)?;
    proposal.signature = Some(BlockProposalSignature {
        signer: key_record.node_id.clone(),
        algorithm_id: key_record.algorithm_id.clone(),
        public_key_hex: key_record.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    });
    Ok(())
}

pub fn sign_verified_block_proposal(
    data_dir: &Path,
    mut proposal: BlockProposalFile,
    key_file: &Path,
    validator_id: &str,
) -> io::Result<BlockProposalFile> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    validate_block_proposal_file(&proposal, &genesis)?;
    let governance =
        governance_with_due_validator_registry_activations(&store, &genesis, proposal.block_height)?;
    validate_bridge_exit_root_activation(&proposal, &genesis, &governance)?;
    validate_external_lane_export_root_activation(&proposal, &genesis, &governance)?;
    let validators = active_validator_ids(&governance)?;
    let expected_proposer =
        leader_for_view(&validators, proposal.block_height, proposal.view).map_err(invalid_data)?;
    if proposal.proposer != expected_proposer || proposal.proposer != validator_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "proposal signer `{validator_id}` is not deterministic proposer `{expected_proposer}`"
            ),
        ));
    }
    sign_block_proposal_file(&store, &mut proposal, key_file, Some(validator_id))?;
    verify_block_proposal_signature_if_present(&store, &proposal)?;
    Ok(proposal)
}

/// Start of the error a proposer returns when it already signed at this
/// (height, view). Only a timeout certificate moves the height on from there.
pub const CONSENSUS_V2_VIEW_SPENT: &str = "consensus v2 view spent";

/// A proposer that signed a proposal or a vote at (height, view) and then
/// failed can never finish that view itself: its vote lock refuses any other
/// proposal there, and its safety record refuses a second prepare even for
/// the same block. Returns the reason when that is the case, so the caller
/// stops before it signs anything new or asks any peer, and the height moves
/// to the next view through a timeout certificate.
pub fn consensus_v2_proposer_view_spent(
    data_dir: &Path,
    proposal: &BlockProposalFile,
) -> io::Result<Option<String>> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    if !consensus_v2_active_at(&genesis, proposal.block_height) {
        return Ok(None);
    }
    let round = postfiat_types::ConsensusV2Round {
        height: proposal.block_height,
        view: proposal.view,
    };
    let mut unsigned = proposal.clone();
    unsigned.signature = None;
    let proposal_hash = block_proposal_hash(&unsigned)?;
    let recorded = recorded_block_proposal_vote_hash(
        &store,
        &genesis,
        round.height,
        round.view,
        &proposal.proposer,
    )?;
    let (domain, _) = live_consensus_v2_context(data_dir)?;
    let safety = read_consensus_v2_safety_state(data_dir, &domain, round.height)?;
    let signed_round = [
        safety.highest_prepare_round,
        safety.highest_precommit_round,
        safety.highest_timeout_round,
    ]
    .into_iter()
    .flatten()
    .filter(|signed| *signed >= round)
    .max();
    let reason = match (recorded, signed_round) {
        (Some(recorded), _) if recorded != proposal_hash => {
            format!("proposer `{}` already signed proposal {recorded}", proposal.proposer)
        }
        (_, Some(signed)) => format!(
            "proposer `{}` already signed a vote at height {} view {}",
            proposal.proposer, signed.height, signed.view
        ),
        _ => return Ok(None),
    };
    // The next view must lie above every round this proposer has signed.
    let highest = signed_round.map_or(round, |signed| signed.max(round));
    Ok(Some(format!(
        "{CONSENSUS_V2_VIEW_SPENT}: {reason} at height {} view {}; highest round signed is view {}; the height needs a timeout certificate for view {} and a proposal at view {}",
        round.height,
        round.view,
        highest.view,
        highest.view,
        highest.view.saturating_add(1)
    )))
}

pub fn verify_signed_block_proposal(
    data_dir: &Path,
    proposal: &BlockProposalFile,
) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    validate_block_proposal_file(proposal, &genesis)?;
    if proposal.signature.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal is unsigned",
        ));
    }
    let governance =
        governance_with_due_validator_registry_activations(&store, &genesis, proposal.block_height)?;
    let validators = active_validator_ids(&governance)?;
    let expected_proposer =
        leader_for_view(&validators, proposal.block_height, proposal.view).map_err(invalid_data)?;
    if proposal.proposer != expected_proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block proposal proposer `{}` is not deterministic proposer `{expected_proposer}`",
                proposal.proposer
            ),
        ));
    }
    verify_block_proposal_signature_if_present(&store, proposal)
}

fn verify_block_proposal_signature_if_present(
    store: &NodeStore,
    proposal: &BlockProposalFile,
) -> io::Result<()> {
    let Some(signature) = proposal.signature.as_ref() else {
        return Ok(());
    };
    if signature.signer != proposal.proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal signature signer does not match proposer",
        ));
    }
    let genesis = store.read_genesis()?;
    let (governance, registry) = proposal_signing_registry(store, &genesis, proposal.block_height)?;
    validate_bridge_exit_root_activation(proposal, &genesis, &governance)?;
    validate_external_lane_export_root_activation(proposal, &genesis, &governance)?;
    let validators = active_validator_ids(&governance)?;
    if !validators
        .iter()
        .any(|validator| validator == &signature.signer)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block proposal signature signer `{}` is not in validator set",
                signature.signer
            ),
        ));
    }
    let registry_record = validator_registry_record(&registry, &signature.signer)?;
    if signature.algorithm_id != registry_record.algorithm_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal signature algorithm mismatch",
        ));
    }
    if signature.public_key_hex != registry_record.public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal signature public key mismatch",
        ));
    }
    let message = block_proposal_signature_message(proposal)?;
    let public_key = hex_to_bytes(&signature.public_key_hex).map_err(invalid_data)?;
    let signature_bytes = hex_to_bytes(&signature.signature_hex).map_err(invalid_data)?;
    let scheme = genesis.validator_scheme(&registry_record.algorithm_id).map_err(invalid_data)?;
    if postfiat_crypto_provider::signature::verify(scheme, &public_key, BLOCK_PROPOSAL_SIGNATURE_CONTEXT, &message, &signature_bytes).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal signature mismatch",
        ));
    }
    Ok(())
}

fn require_signed_block_proposal(proposal: &BlockProposalFile) -> io::Result<()> {
    if proposal.signature.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal equivocation evidence requires signed proposals",
        ));
    }
    Ok(())
}

fn block_proposal_hash(proposal: &BlockProposalFile) -> io::Result<String> {
    block_proposal_hash_fields(BlockProposalHashInput {
        chain_id: proposal.chain_id.as_str(),
        genesis_hash: proposal.genesis_hash.as_str(),
        protocol_version: proposal.protocol_version,
        block_height: proposal.block_height,
        view: proposal.view,
        parent_hash: proposal.parent_hash.as_str(),
        proposer: proposal.proposer.as_str(),
        batch_kind: proposal.batch_kind.as_str(),
        batch_id: proposal.batch_id.as_str(),
        payload_hash: proposal.payload_hash.as_str(),
        state_root: proposal.state_root.as_str(),
        bridge_exit_root: proposal.bridge_exit_root.as_deref(),
        pftl_uniswap_receipt_root: proposal.pftl_uniswap_receipt_root.as_deref(),
        external_lane_export_root: proposal.external_lane_export_root.as_deref(),
        time_and_late_votes_root: postfiat_types::block_time_and_late_votes_root_for(
            proposal.block_time_ms,
            &proposal.late_votes,
        )
        .as_deref(),
        receipt_ids: &proposal.receipt_ids,
        fastpay_pre_state_effects: &proposal.fastpay_pre_state_effects,
    })
}

fn validate_block_proposal_timeout_evidence(
    store: &NodeStore,
    proposal: &BlockProposalFile,
    timeout_certificate_file: Option<&Path>,
    _verify_block_log: bool,
) -> io::Result<()> {
    if proposal.view == 0 {
        if timeout_certificate_file.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "view 0 proposal must not include timeout certificate evidence",
            ));
        }
        return Ok(());
    }
    let genesis = store.read_genesis()?;
    if !consensus_v2_active_at(&genesis, proposal.block_height) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "nonzero-view block proposals require activated consensus v2",
        ));
    }
    let timeout_certificate_file = timeout_certificate_file.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "nonzero-view block proposal omitted timeout certificate",
        )
    })?;
    let certificate = read_block_timeout_certificate_file(timeout_certificate_file)?;
    if genesis.compact_votes_at(certificate.block_height) {
        verify_block_timeout_certificate(store.data_dir(), &certificate)?;
    } else {
        let governance = store.read_governance()?;
        let validators = active_validator_ids(&governance)?;
        let registry =
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
        verify_block_timeout_certificate_material(&genesis, &registry, &validators, &certificate)?;
        verify_consensus_v2_timeout_extension(store.data_dir(), &genesis, &certificate)?;
    }
    if certificate.block_height != proposal.block_height
        || certificate
            .view
            .checked_add(1)
            .is_none_or(|next_view| next_view != proposal.view)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "timeout certificate does not authorize the proposed height/view",
        ));
    }
    Ok(())
}

fn validate_block_vote_equivocation_proposal(
    proposal: &BlockProposalFile,
    genesis: &Genesis,
    validators: &[String],
) -> io::Result<()> {
    validate_block_proposal_file(proposal, genesis)?;
    let expected_proposer =
        leader_for_view(validators, proposal.block_height, proposal.view).map_err(invalid_data)?;
    if proposal.proposer != expected_proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block vote equivocation proposal proposer mismatch: expected {expected_proposer}, got {}",
                proposal.proposer
            ),
        ));
    }
    Ok(())
}

struct BlockEquivocationEvidenceIdInput<'a> {
    genesis: &'a Genesis,
    kind: &'a str,
    block_height: u64,
    view: u64,
    validator: &'a str,
    first_evidence_id: &'a str,
    second_evidence_id: &'a str,
    first_target_hash: &'a str,
    second_target_hash: &'a str,
}

fn block_equivocation_evidence_id(
    fields: BlockEquivocationEvidenceIdInput<'_>,
) -> io::Result<String> {
    let encoded = serde_json::to_vec(&(
        fields.genesis.chain_id.as_str(),
        genesis_hash(fields.genesis),
        fields.genesis.protocol_version,
        fields.kind,
        fields.block_height,
        fields.view,
        fields.validator,
        fields.first_evidence_id,
        fields.second_evidence_id,
        fields.first_target_hash,
        fields.second_target_hash,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex(
        "postfiat.block_equivocation_evidence.v1",
        &encoded,
    ))
}

fn block_proposal_hash_from_evidence(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    payload_hash: &str,
) -> io::Result<String> {
    block_proposal_hash_fields(BlockProposalHashInput {
        chain_id: genesis.chain_id.as_str(),
        genesis_hash: &genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        block_height: evidence.height,
        view: evidence.view,
        parent_hash: evidence.parent_hash,
        proposer: evidence.proposer,
        batch_kind: evidence.batch_kind,
        batch_id: evidence.batch_id,
        payload_hash,
        state_root: evidence.state_root,
        bridge_exit_root: evidence.bridge_exit_root,
        pftl_uniswap_receipt_root: evidence.pftl_uniswap_receipt_root,
        external_lane_export_root: evidence.external_lane_export_root,
        time_and_late_votes_root: evidence.time_and_late_votes_root.as_deref(),
        receipt_ids: evidence.receipt_ids,
        fastpay_pre_state_effects: evidence.fastpay_pre_state_effects,
    })
}

struct BlockProposalHashInput<'a> {
    chain_id: &'a str,
    genesis_hash: &'a str,
    protocol_version: u32,
    block_height: u64,
    view: u64,
    parent_hash: &'a str,
    proposer: &'a str,
    batch_kind: &'a str,
    batch_id: &'a str,
    payload_hash: &'a str,
    state_root: &'a str,
    bridge_exit_root: Option<&'a str>,
    pftl_uniswap_receipt_root: Option<&'a str>,
    external_lane_export_root: Option<&'a str>,
    time_and_late_votes_root: Option<&'a str>,
    receipt_ids: &'a [String],
    fastpay_pre_state_effects: &'a [postfiat_types::FastPayVersionFenceV1],
}

fn block_proposal_hash_fields(fields: BlockProposalHashInput<'_>) -> io::Result<String> {
    if let Some(time_and_late_votes_root) = fields.time_and_late_votes_root {
        let encoded = serde_json::to_vec(&(
            "postfiat.block_proposal.v6",
            fields.chain_id,
            fields.genesis_hash,
            fields.protocol_version,
            fields.block_height,
            fields.view,
            fields.parent_hash,
            fields.proposer,
            fields.batch_kind,
            fields.batch_id,
            fields.payload_hash,
            fields.state_root,
            (
                fields.bridge_exit_root,
                fields.pftl_uniswap_receipt_root,
                fields.external_lane_export_root,
                time_and_late_votes_root,
            ),
            fields.receipt_ids,
            fields.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block_proposal.v6", &encoded));
    }
    if let Some(external_lane_export_root) = fields.external_lane_export_root {
        let encoded = serde_json::to_vec(&(
            "postfiat.block_proposal.v5",
            fields.chain_id,
            fields.genesis_hash,
            fields.protocol_version,
            fields.block_height,
            fields.view,
            fields.parent_hash,
            fields.proposer,
            fields.batch_kind,
            fields.batch_id,
            fields.payload_hash,
            fields.state_root,
            (
                fields.bridge_exit_root,
                fields.pftl_uniswap_receipt_root,
                external_lane_export_root,
            ),
            fields.receipt_ids,
            fields.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block_proposal.v5", &encoded));
    }
    if let Some(pftl_uniswap_receipt_root) = fields.pftl_uniswap_receipt_root {
        let encoded = serde_json::to_vec(&(
            "postfiat.block_proposal.v4",
            fields.chain_id,
            fields.genesis_hash,
            fields.protocol_version,
            fields.block_height,
            fields.view,
            fields.parent_hash,
            fields.proposer,
            fields.batch_kind,
            fields.batch_id,
            fields.payload_hash,
            fields.state_root,
            fields.bridge_exit_root,
            pftl_uniswap_receipt_root,
            fields.receipt_ids,
            fields.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block_proposal.v4", &encoded));
    }
    if let Some(bridge_exit_root) = fields.bridge_exit_root {
        let encoded = serde_json::to_vec(&(
            "postfiat.block_proposal.v3",
            fields.chain_id,
            fields.genesis_hash,
            fields.protocol_version,
            fields.block_height,
            fields.view,
            fields.parent_hash,
            fields.proposer,
            fields.batch_kind,
            fields.batch_id,
            fields.payload_hash,
            fields.state_root,
            bridge_exit_root,
            fields.receipt_ids,
            fields.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block_proposal.v3", &encoded));
    }
    if fields.fastpay_pre_state_effects.is_empty() {
        let encoded = serde_json::to_vec(&(
            fields.chain_id,
            fields.genesis_hash,
            fields.protocol_version,
            fields.block_height,
            fields.view,
            fields.parent_hash,
            fields.proposer,
            fields.batch_kind,
            fields.batch_id,
            fields.payload_hash,
            fields.state_root,
            fields.receipt_ids,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block_proposal.v1", &encoded));
    }
    let encoded = serde_json::to_vec(&(
        fields.chain_id,
        fields.genesis_hash,
        fields.protocol_version,
        fields.block_height,
        fields.view,
        fields.parent_hash,
        fields.proposer,
        fields.batch_kind,
        fields.batch_id,
        fields.payload_hash,
        fields.state_root,
        fields.receipt_ids,
        fields.fastpay_pre_state_effects,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex("postfiat.block_proposal.v2", &encoded))
}

fn validate_block_vote_file_for_target(
    vote_file: &BlockVoteFile,
    genesis: &Genesis,
    evidence: &OwnedBlockEvidence,
    expected_validators: &[String],
    expected_block_hash: Option<&str>,
    expected_proposal_hash: Option<&str>,
) -> io::Result<()> {
    if vote_file.schema != BLOCK_VOTE_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported block vote schema `{}`", vote_file.schema),
        ));
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if vote_file.chain_id != genesis.chain_id
        || vote_file.genesis_hash != expected_genesis_hash
        || vote_file.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote chain domain mismatch",
        ));
    }
    if vote_file.block_height != evidence.height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block vote height {} does not match block {}",
                vote_file.block_height, evidence.height
            ),
        ));
    }
    if vote_file.view != evidence.view {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block vote view {} does not match block view {}",
                vote_file.view, evidence.view
            ),
        ));
    }
    if vote_file.block_hash.as_deref() != expected_block_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote hash mismatch",
        ));
    }
    if vote_file.proposal_hash.as_deref() != expected_proposal_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block vote proposal hash mismatch",
        ));
    }
    if !expected_validators
        .iter()
        .any(|validator| validator == &vote_file.vote.validator)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block vote validator `{}` is not in certificate set",
                vote_file.vote.validator
            ),
        ));
    }
    Ok(())
}

fn validate_block_timeout_vote_file_for_target(
    vote_file: &BlockTimeoutVoteFile,
    genesis: &Genesis,
    block_height: u64,
    view: u64,
    expected_validators: &[String],
) -> io::Result<()> {
    if vote_file.schema != BLOCK_TIMEOUT_VOTE_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported block timeout vote schema `{}`",
                vote_file.schema
            ),
        ));
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if vote_file.chain_id != genesis.chain_id
        || vote_file.genesis_hash != expected_genesis_hash
        || vote_file.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout vote chain domain mismatch",
        ));
    }
    if vote_file.block_height != block_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block timeout vote height {} does not match block {block_height}",
                vote_file.block_height
            ),
        ));
    }
    if vote_file.view != view {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block timeout vote view {} does not match view {view}",
                vote_file.view
            ),
        ));
    }
    if vote_file.vote.high_qc_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout vote high_qc_id must be nonempty",
        ));
    }
    if !expected_validators
        .iter()
        .any(|validator| validator == &vote_file.vote.validator)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block timeout vote validator `{}` is not in validator set",
                vote_file.vote.validator
            ),
        ));
    }
    Ok(())
}

pub fn batch_archive(options: BatchArchiveQueryOptions) -> io::Result<Vec<BatchArchiveEntry>> {
    let store = NodeStore::new(options.data_dir);
    let mut batches = store.read_batch_archive()?.batches;
    if let Some(batch_kind) = options.batch_kind {
        batches.retain(|entry| entry.batch_kind == batch_kind);
    }
    if let Some(batch_id) = options.batch_id {
        batches.retain(|entry| entry.batch_id == batch_id);
    }
    let limit = bounded_read_query_limit(options.limit, "batch archive")?;
    if batches.len() > limit {
        batches = batches[batches.len() - limit..].to_vec();
    }
    Ok(batches)
}

fn bounded_read_query_limit(limit: Option<usize>, label: &str) -> io::Result<usize> {
    bounded_read_query_limit_with_max(limit, label, MAX_READ_QUERY_LIMIT)
}

fn bounded_read_query_limit_with_max(
    limit: Option<usize>,
    label: &str,
    max_limit: usize,
) -> io::Result<usize> {
    match limit {
        Some(0) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} query limit must be greater than zero"),
        )),
        Some(limit) if limit > max_limit => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label} query limit must not exceed {max_limit}"),
        )),
        Some(limit) => Ok(limit),
        None => Ok(max_limit),
    }
}
