use super::execution_actions::execute_fastlane_primary_for_chain_with_compatibility;
use super::mempool_pending_view::{
    admission_exec, pending_checkpoint, precheck_refusal, precheck_signer_account,
    record_admitted_entry, run_entries, PendingExecution, PendingFamily, PendingStage, SignerRole,
};
use super::*;
use std::sync::Arc;

/// Refuses an owned deposit once the ledger has no room for a new FastPay
/// lock: every way out of the owned lane needs one, so the funds could not
/// leave. Admission and block building apply this; block execution does not,
/// so a block that carries such a deposit applies it on every node.
fn owned_deposit_fence_limit_refusal(
    ledger: &LedgerState,
    transaction: &postfiat_types::FastLanePrimaryTransactionV1,
) -> Option<Receipt> {
    if !matches!(
        transaction.operation,
        postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { .. }
    ) || postfiat_execution::ensure_fastpay_new_lock_capacity(ledger).is_ok()
    {
        return None;
    }
    let tx_id = transaction
        .tx_id()
        .map(|id| bytes_to_hex(&id.0))
        .unwrap_or_else(|_| "owned-deposit-invalid-id".to_string());
    Some(Receipt::rejected(
        tx_id,
        postfiat_execution::fastlane_primary::OWNED_DEPOSIT_FASTPAY_FENCE_LIMIT,
        "signed account-to-FastPay deposit refused: the FastPay fence limit is reached, \
         so the funds could not leave the owned lane",
    ))
}

pub fn transfer(options: TransferOptions) -> io::Result<Receipt> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let mut ledger = read_fastpay_ledger(&store)?;
    let signed = build_signed_transfer(
        &genesis,
        &ledger,
        &options.data_dir,
        options.key_file,
        options.to,
        options.amount,
    )?;

    let height = next_block_height_from_chain_tip(&store, &genesis)?;
    let governance = store.read_governance()?;
    let receipt = if fee_schedule_v1::active(&genesis, &governance, height) {
        execute_transfer_with_compatibility(
            &genesis,
            &mut ledger,
            &signed,
            height,
            asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance),
        )
    } else {
        execute_transfer(&genesis, &mut ledger, &signed)
    };
    if receipt.accepted {
        store.write_ledger(&ledger)?;
        crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(store.data_dir());
    }
    store.append_receipt(receipt.clone())?;
    Ok(receipt)
}

pub fn create_transfer_batch(options: BatchTransferOptions) -> io::Result<TransactionBatch> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = read_fastpay_ledger(&store)?;
    let signed = build_signed_transfer(
        &genesis,
        &ledger,
        &options.data_dir,
        options.key_file,
        options.to,
        options.amount,
    )?;
    let batch_domain = mempool_batch_domain(&genesis);
    let batch = build_transaction_batch(&batch_domain, vec![signed])
        .map_err(invalid_data)?
        .batch;
    write_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

pub fn submit_transfer_to_mempool(options: TransferOptions) -> io::Result<MempoolEntry> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = admission_base_ledger(&store)?;
    let key_file = read_transfer_key_file(&options.data_dir, options.key_file)?;
    let sender = ledger.account(&key_file.address).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("sender account `{}` not found", key_file.address),
        )
    })?;
    let mempool = admission_snapshot(&store)?;
    mempool.enforce_limits(&key_file.address)?;
    let sequence = mempool.next_sequence(&key_file.address, sender.sequence)?;
    // Declare the fee of the ledger this transfer executes on, as
    // `transfer_fee_quote` quotes it: after the pending plain transfers.
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let fee_ledger = mempool
        .checkpoint(
            &ledger,
            &PendingExecution {
                genesis: &genesis,
                block_height,
                compatibility: asset_execution_compatibility,
                orchard_balances: &[],
            },
            PendingStage::Transfers,
        )
        .map_err(|e| e.into_error("mempool dry-run"))?;
    let signed = crate::storage_commit::build_transfer_at_schedule(
        &genesis,
        &fee_ledger,
        &key_file,
        options.to,
        options.amount,
        sequence,
        None,
        asset_execution_compatibility.fee_schedule_v1_active(block_height),
    )?;
    admit_signed_transfer_to_mempool(&options.data_dir, signed)
}

pub fn submit_signed_transfer_to_mempool(
    options: SignedTransferSubmitOptions,
) -> io::Result<MempoolEntry> {
    let signed = read_signed_transfer_file(&options.transfer_file)?;
    admit_signed_transfer_to_mempool(&options.data_dir, signed)
}

pub fn submit_signed_transfer_json_to_mempool(
    options: SignedTransferJsonSubmitOptions,
) -> io::Result<MempoolEntry> {
    if options.signed_transfer_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("signed transfer JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }
    let signed: SignedTransfer =
        serde_json::from_str(&options.signed_transfer_json).map_err(invalid_data)?;
    admit_signed_transfer_to_mempool(&options.data_dir, signed)
}

pub fn submit_signed_payment_v2_json_to_mempool(
    options: SignedPaymentV2JsonSubmitOptions,
) -> io::Result<MempoolPaymentV2Entry> {
    if options.signed_payment_v2_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("signed payment_v2 JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }
    let signed: SignedPaymentV2 =
        serde_json::from_str(&options.signed_payment_v2_json).map_err(invalid_data)?;
    admit_signed_payment_v2_to_mempool(&options.data_dir, signed)
}

pub fn submit_signed_asset_transaction_json_to_mempool(
    options: SignedAssetTransactionJsonSubmitOptions,
) -> io::Result<MempoolAssetTransactionEntry> {
    check_asset_json_size(
        &options.data_dir,
        options.signed_asset_transaction_json.len(),
        "signed asset transaction",
    )?;
    let signed: SignedAssetTransaction =
        serde_json::from_str(&options.signed_asset_transaction_json).map_err(invalid_data)?;
    admit_signed_asset_transaction_to_mempool(&options.data_dir, signed)
}

pub fn submit_signed_escrow_transaction_json_to_mempool(
    options: SignedEscrowTransactionJsonSubmitOptions,
) -> io::Result<MempoolEscrowTransactionEntry> {
    if options.signed_escrow_transaction_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "signed escrow transaction JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"
            ),
        ));
    }
    let signed: SignedEscrowTransaction =
        serde_json::from_str(&options.signed_escrow_transaction_json).map_err(invalid_data)?;
    admit_signed_escrow_transaction_to_mempool(&options.data_dir, signed)
}

pub fn submit_signed_nft_transaction_json_to_mempool(
    options: SignedNftTransactionJsonSubmitOptions,
) -> io::Result<MempoolNftTransactionEntry> {
    if options.signed_nft_transaction_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("signed nft transaction JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }
    let signed: SignedNftTransaction =
        serde_json::from_str(&options.signed_nft_transaction_json).map_err(invalid_data)?;
    admit_signed_nft_transaction_to_mempool(&options.data_dir, signed)
}

pub fn submit_signed_offer_transaction_json_to_mempool(
    options: SignedOfferTransactionJsonSubmitOptions,
) -> io::Result<MempoolOfferTransactionEntry> {
    if options.signed_offer_transaction_json.len() > MAX_SIGNED_TRANSFER_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("signed offer transaction JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }
    let signed: SignedOfferTransaction =
        serde_json::from_str(&options.signed_offer_transaction_json).map_err(invalid_data)?;
    admit_signed_offer_transaction_to_mempool(&options.data_dir, signed)
}

/// Stable RPC error code carried by a destination-address admission error,
/// if the error message contains one.
pub fn recipient_address_error_code(message: &str) -> Option<&'static str> {
    [
        postfiat_crypto_provider::INVALID_RECIPIENT_CHECKSUM_CODE,
        postfiat_crypto_provider::NONCANONICAL_RECIPIENT_ADDRESS_CODE,
        postfiat_crypto_provider::INVALID_RECIPIENT_ADDRESS_CODE,
    ]
    .into_iter()
    .find(|code| message.contains(&format!("{code}: ")))
}

/// Admission-time destination address rule. This is a local policy check
/// that applies immediately on upgrade; block execution applies the same rule
/// only from the governed recipient-format activation height.
pub(super) fn ensure_destination_addresses_admissible(
    genesis: &Genesis,
    fields: &[(&'static str, &str)],
) -> io::Result<()> {
    match postfiat_execution::destination_address_rejection_for_genesis(genesis, fields) {
        Some((code, message)) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{code}: {message}"),
        )),
        None => Ok(()),
    }
}

/// Keep the historical format error before storage access. Root recipients require
/// the genesis profile to distinguish them from invalid historical addresses.
pub(super) fn admission_genesis_for_destinations(
    store: &NodeStore,
    fields: &[(&'static str, &str)],
) -> io::Result<Genesis> {
    #[cfg(feature = "new-devnet-accounts")]
    if fields
        .iter()
        .any(|(_, value)| postfiat_types::root_accounts::RootAddress::is_canonical(value))
    {
        let genesis = store.read_genesis()?;
        ensure_destination_addresses_admissible(&genesis, fields)?;
        return Ok(genesis);
    }
    if let Some((code, message)) = postfiat_execution::destination_address_rejection(fields) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{code}: {message}"),
        ));
    }
    let genesis = store.read_genesis()?;
    ensure_destination_addresses_admissible(&genesis, fields)?;
    Ok(genesis)
}

macro_rules! singleton {
    ($field:ident, $tx:expr) => {{
        let mut batch = TransactionBatch::new("0".repeat(96), vec![]);
        batch.$field.push($tx.clone());
        batch
    }};
}

// Admission, restart, pruning and singleton retries use the same block budgets.
// A possible protected edit gets a provisional count before reading its account.
fn fits_block(
    domain: &MempoolBatchDomain,
    tx: &TransactionBatch,
    eligible: bool,
) -> io::Result<()> {
    check_block_limits(domain, tx, |_| eligible, 0)
}

fn over_limit() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "exceeds_block_limits")
}

fn check_block_limits(
    domain: &MempoolBatchDomain,
    tx: &TransactionBatch,
    eligible: impl Fn(usize) -> bool,
    external: u64,
) -> io::Result<()> {
    use postfiat_mempool_dag as dag;
    dag::check_pre_execution_budget(tx)
        .and_then(|()| dag::check_account_budget_with_external_work(domain, tx, eligible, external))
        .map_err(|error| {
            // Keep the budget reason for prefix selection. Admission still
            // reports the same refusal for every oversized single entry.
            if tx.transaction_count() > 1 {
                io::Error::new(io::ErrorKind::InvalidInput, error)
            } else {
                over_limit()
            }
        })?;
    // Selection bounds both forms of every further entry itself. Only the first
    // one bypasses those caps, so only a single entry is measured here.
    if tx.transaction_count() != 1 {
        return Ok(());
    }
    if !domain.root_accounts {
        let tracker = CompactBatchPayloadTracker::new(domain)?;
        macro_rules! cap {
            ($($field:ident: $family:ident),*) => {$(
                if let Some(entry) = tx.$field.first() {
                    if tracker.projected_bytes(BatchPayloadFamily::$family, compact_json_bytes(entry)?) > dag::MAX_BATCH_PAYLOAD_BYTES {
                        return Err(over_limit());
                    }
                }
            )*};
        }
        cap!(transactions: Transfer, payments_v2: PaymentV2, asset_transactions: Asset,
            atomic_swap_transactions: AtomicSwap, fastlane_primary_transactions: FastLanePrimary,
            escrow_transactions: Escrow, nft_transactions: Nft, offer_transactions: Offer);
    }
    if consensus_artifacts::written_batch_bytes(tx, MAX_VALIDATOR_LOOP_BLOCK_BYTES)?
        > MAX_VALIDATOR_LOOP_BLOCK_BYTES
    {
        return Err(over_limit());
    }
    Ok(())
}

fn retain_fitting_entries(
    pool: &mut MempoolState,
    genesis: &Genesis,
    ledger: &LedgerState,
    terminal: &BTreeSet<String>,
) -> BTreeSet<String> {
    let domain = mempool_batch_domain(genesis);
    let mut removed = BTreeSet::new();
    macro_rules! filter {
        ($pending:ident, $field:ident) => {
            filter!($pending, $field, transaction)
        };
        ($pending:ident, $field:ident, $tx:ident) => {
            pool.$pending.retain(|entry| {
                if terminal.contains(&entry.tx_id) {
                    return false;
                }
                let batch = singleton!($field, entry.$tx);
                let eligible = batch.asset_transactions.first().is_some_and(|tx| {
                    let tx = &tx.unsigned;
                    tx.operation.is_key_edit()
                        && ledger
                            .account(&tx.source)
                            .is_some_and(|a| tx.operation.can_use_prepaid_edit(a))
                });
                if fits_block(&domain, &batch, eligible).is_ok() {
                    return true;
                }
                removed.insert(entry.tx_id.clone());
                false
            });
        };
    }
    filter!(pending, transactions, transfer);
    filter!(pending_payment_v2, payments_v2, payment);
    filter!(pending_asset_transactions, asset_transactions);
    filter!(pending_atomic_swaps, atomic_swap_transactions);
    filter!(pending_fastlane_primary, fastlane_primary_transactions);
    filter!(pending_escrow_transactions, escrow_transactions);
    filter!(pending_nft_transactions, nft_transactions);
    filter!(pending_offer_transactions, offer_transactions);
    removed
}

fn admit_signed_transfer_to_mempool(
    data_dir: &Path,
    signed: SignedTransfer,
) -> io::Result<MempoolEntry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(data_dir);
    let genesis =
        admission_genesis_for_destinations(&store, &transfer_destination_addresses(&signed))?;
    let domain = mempool_batch_domain(&genesis);
    fits_block(&domain, &singleton!(transactions, signed), true)?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != domain.genesis_hash
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed transfer chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    if asset_execution_compatibility.fee_schedule_v1_active(block_height) {
        crate::private_action_admission::check_pending_relayer(
            data_dir,
            &signed.unsigned.from,
            signed.unsigned.sequence,
        )?;
    }
    mempool.enforce_limits(&signed.unsigned.from)?;
    let tx_id = transfer_tx_id(&signed);
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    if mempool.has_sender_sequence(&signed.unsigned.from, signed.unsigned.sequence) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "sender `{}` already has pending sequence {}",
                signed.unsigned.from, signed.unsigned.sequence
            ),
        ));
    }
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility: asset_execution_compatibility,
        orchard_balances: &[],
    };
    // The ledger this transfer executes on: the pending view after the pending
    // plain transfers. Cheap checks run on it first; the executor, which
    // verifies the signature, runs only for a transfer that passes them.
    let before = mempool
        .checkpoint(&ledger, &execution, PendingStage::Transfers)
        .map_err(|stale| stale.into_error("mempool admission"))?;
    precheck_transfer(
        &before,
        &signed,
        asset_execution_compatibility.fee_schedule_v1_active(block_height),
    )
    .map_err(precheck_refusal)?;
    let mut dry_run_ledger = (*before).clone();
    let dry_run_receipt = admission_exec::transfer(
        &genesis,
        &mut dry_run_ledger,
        &signed,
        block_height,
        asset_execution_compatibility,
    );
    if !dry_run_receipt.accepted {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "mempool admission rejected `{}`: {}",
                dry_run_receipt.code, dry_run_receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &dry_run_ledger)?;
    let after_candidate = if no_pending_after(&mempool, PendingStage::Transfers) {
        dry_run_ledger
    } else {
        // The pending entries of the later families execute after this
        // transfer in a block, so they must still execute with it in front.
        let after_candidate = dry_run_ledger.clone();
        let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
        let later = PendingExecution {
            orchard_balances: &orchard_balances,
            ..execution
        };
        run_pending_after_candidate::<MempoolPaymentV2Entry>(
            &mempool,
            &later,
            &mut dry_run_ledger,
        )?;
        run_ordinary_assets_after_candidate(&mempool, &later, &mut dry_run_ledger)?;
        apply_pending_atomic_and_fastlane(
            &genesis,
            &ledger,
            &mut dry_run_ledger,
            &mempool,
            block_height,
            asset_execution_compatibility,
            &orchard_balances,
        )?;
        run_pending_after_candidate::<MempoolEscrowTransactionEntry>(
            &mempool,
            &later,
            &mut dry_run_ledger,
        )?;
        run_pending_after_candidate::<MempoolNftTransactionEntry>(
            &mempool,
            &later,
            &mut dry_run_ledger,
        )?;
        run_pending_after_candidate::<MempoolOfferTransactionEntry>(
            &mempool,
            &later,
            &mut dry_run_ledger,
        )?;
        after_candidate
    };
    let entry = MempoolEntry::new(tx_id, signed);
    let updated = mempool.append(&store, |state| state.pending.push(entry.clone()))?;
    record_admitted_entry(
        &ledger,
        &execution,
        &before,
        &mempool.state,
        &updated,
        &entry,
        after_candidate,
    );
    Ok(entry)
}

fn admit_signed_payment_v2_to_mempool(
    data_dir: &Path,
    signed: SignedPaymentV2,
) -> io::Result<MempoolPaymentV2Entry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(data_dir);
    let genesis =
        admission_genesis_for_destinations(&store, &payment_v2_destination_addresses(&signed))?;
    let domain = mempool_batch_domain(&genesis);
    fits_block(&domain, &singleton!(payments_v2, signed), true)?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != domain.genesis_hash
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed payment_v2 chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    if asset_execution_compatibility.fee_schedule_v1_active(block_height) {
        crate::private_action_admission::check_pending_relayer(
            data_dir,
            &signed.unsigned.from,
            signed.unsigned.sequence,
        )?;
    }
    mempool.enforce_limits(&signed.unsigned.from)?;
    let tx_id = payment_v2_tx_id(&signed);
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    if mempool.has_sender_sequence(&signed.unsigned.from, signed.unsigned.sequence) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "sender `{}` already has pending sequence {}",
                signed.unsigned.from, signed.unsigned.sequence
            ),
        ));
    }
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility: asset_execution_compatibility,
        orchard_balances: &[],
    };
    let before = mempool
        .checkpoint(&ledger, &execution, PendingStage::PaymentV2)
        .map_err(|stale| stale.into_error("mempool admission"))?;
    precheck_payment_v2(
        &before,
        &signed,
        asset_execution_compatibility.fee_schedule_v1_active(block_height),
    )
    .map_err(precheck_refusal)?;
    let mut dry_run_ledger = (*before).clone();
    let dry_run_receipt = admission_exec::payment_v2(
        &genesis,
        &mut dry_run_ledger,
        &signed,
        block_height,
        asset_execution_compatibility,
    );
    if !dry_run_receipt.accepted {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "mempool admission rejected `{}`: {}",
                dry_run_receipt.code, dry_run_receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &dry_run_ledger)?;
    let after_candidate = if no_pending_after(&mempool, PendingStage::PaymentV2) {
        dry_run_ledger
    } else {
        let after_candidate = dry_run_ledger.clone();
        let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
        let later = PendingExecution {
            orchard_balances: &orchard_balances,
            ..execution
        };
        run_ordinary_assets_after_candidate(&mempool, &later, &mut dry_run_ledger)?;
        apply_pending_atomic_and_fastlane(
            &genesis,
            &ledger,
            &mut dry_run_ledger,
            &mempool,
            block_height,
            asset_execution_compatibility,
            &orchard_balances,
        )?;
        run_pending_after_candidate::<MempoolEscrowTransactionEntry>(
            &mempool,
            &later,
            &mut dry_run_ledger,
        )?;
        run_pending_after_candidate::<MempoolNftTransactionEntry>(
            &mempool,
            &later,
            &mut dry_run_ledger,
        )?;
        run_pending_after_candidate::<MempoolOfferTransactionEntry>(
            &mempool,
            &later,
            &mut dry_run_ledger,
        )?;
        after_candidate
    };
    let entry = MempoolPaymentV2Entry::new(tx_id, signed);
    let updated = mempool.append(&store, |state| state.pending_payment_v2.push(entry.clone()))?;
    record_admitted_entry(
        &ledger,
        &execution,
        &before,
        &mempool.state,
        &updated,
        &entry,
        after_candidate,
    );
    Ok(entry)
}

fn admit_signed_asset_transaction_to_mempool(
    data_dir: &Path,
    signed: SignedAssetTransaction,
) -> io::Result<MempoolAssetTransactionEntry> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let domain = mempool_batch_domain(&genesis);
    fits_block(&domain, &singleton!(asset_transactions, signed), true)?;
    let governance = store.read_governance()?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let asset_execution_compatibility =
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    signed
        .validate_with_legacy_vault_bridge_consume_supply_operator(
            !asset_execution_compatibility.bridge_verification_rules_active(block_height),
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    ensure_destination_addresses_admissible(
        &genesis,
        &asset_transaction_destination_addresses(&signed),
    )?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != domain.genesis_hash
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed asset transaction chain domain does not match local node",
        ));
    }
    // Explain the release gate at ingress while preserving historical block receipts.
    if let AssetTransactionOperation::VaultBridgeBurnToRedeem(op) = &signed.unsigned.operation {
        let route = postfiat_types::solana_exit::custody(&genesis.chain_id);
        if op.bucket_id == route.bucket
            && op.asset_id == route.family
            && op.destination_ref.starts_with("solana-spl:")
            && postfiat_types::solana_exit::release_height(
                &genesis.chain_id,
                &signed.unsigned.genesis_hash,
            )
            .is_none_or(|h| block_height < h)
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "solana_exit_burns_closed: the Solana exit release is not active",
            ));
        }
    }
    let ledger = admission_base_ledger(&store)?;
    if signed.unsigned.operation.is_key_edit() {
        let eligible = ledger
            .account(&signed.unsigned.source)
            .is_some_and(|a| signed.unsigned.operation.can_use_prepaid_edit(a));
        postfiat_mempool_dag::check_account_budget_with_external_work(
            &domain,
            &singleton!(asset_transactions, signed),
            |_| eligible,
            0,
        )
        .map_err(|_| over_limit())?;
    }
    let shielded = store.read_shielded()?;
    let orchard_balances = shielded
        .orchard
        .as_ref()
        .map_or(&[][..], |pool| pool.asset_orchard_balances.as_slice());
    if asset_execution_compatibility.fee_schedule_v1_active(block_height) {
        crate::private_action_admission::check_pending_relayer(
            data_dir,
            &signed.unsigned.source,
            signed.unsigned.sequence,
        )?;
    }
    let mempool = admission_snapshot(&store)?;
    let proof_key = if asset_execution_compatibility.fee_schedule_v1_active(block_height)
        && fee_schedule_v1::sp1(&signed)
    {
        let wire = serde_json::to_vec(&signed).map_err(invalid_data)?;
        let floor = postfiat_execution::minimum_asset_transaction_fee_for_ledger_with_compatibility(
            &ledger,
            &signed,
            block_height,
            asset_execution_compatibility,
        );
        postfiat_mempool_dag::check_fee_v1(signed.unsigned.fee, floor, wire.len())
            .map_err(invalid_data)?;
        let digest = hash_hex("postfiat.tx_id.v1", &wire);
        fee_schedule_v1::ADMISSION
            .lock()
            .unwrap()
            .check(&digest, Some(&signed.unsigned.source))
            .map_err(invalid_data)?;
        Some(digest)
    } else {
        None
    };
    if signed.unsigned.uses_root_authority() {
        if genesis.root_account_hash.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "root_profile_inactive",
            ));
        }
        let edit = signed.unsigned.operation.is_key_edit();
        let mut updated = (*mempool.state).clone();
        let mut deferred_business = Vec::new();
        if edit {
            // Verify edits against the other edits first. Replay later business on the new epoch.
            (deferred_business, updated.pending_asset_transactions) =
                std::mem::take(&mut updated.pending_asset_transactions)
                    .into_iter()
                    .partition(|e| {
                        e.transaction.unsigned.uses_root_authority()
                            && !e.transaction.unsigned.operation.is_key_edit()
                    });
        } else {
            mempool.enforce_limits(&signed.unsigned.source)?;
        }
        let (mut overlay, active) = protective_control_view(
            &genesis,
            &ledger,
            &updated.pending_asset_transactions,
            block_height,
            asset_execution_compatibility,
        );
        updated
            .pending_asset_transactions
            .retain(|e| !e.transaction.unsigned.uses_root_authority() || active.contains(&e.tx_id));
        // Pin the first observed turn of edits in a pre-upgrade pending file.
        for entry in &mut updated.pending_asset_transactions {
            if entry.transaction.unsigned.operation.is_key_edit()
                && entry.root_control_due_height.is_none()
            {
                entry.root_control_due_height =
                    root_control_due_height(&entry.transaction.unsigned.source, block_height);
            }
        }
        let controls = updated
            .pending_asset_transactions
            .iter()
            .filter(|e| e.transaction.unsigned.operation.is_key_edit());
        if edit
            && controls
                .clone()
                .any(|e| e.transaction.unsigned.source == signed.unsigned.source)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "account already has a pending root control",
            ));
        }
        let limit = postfiat_types::root_accounts::MAX_PENDING_ROOT_CONTROLS;
        if edit && controls.count() >= limit {
            let Some(index) =
                root_control_eviction(&updated, &signed.unsigned.source, block_height)
                    .filter(|_| active.len() == limit)
            else {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "root control queue full",
                ));
            };
            updated.pending_asset_transactions.remove(index);
            overlay = protective_control_view(
                &genesis,
                &ledger,
                &updated.pending_asset_transactions,
                block_height,
                asset_execution_compatibility,
            )
            .0;
        }
        precheck_asset_transaction(
            &overlay,
            &signed,
            block_height,
            asset_execution_compatibility,
        )
        .map_err(precheck_refusal)?;
        let before_root = overlay.clone();
        let receipt = execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut overlay,
            &signed,
            block_height,
            asset_execution_compatibility,
            &[],
        );
        if !receipt.accepted {
            if let Some(key) = proof_key {
                let payer =
                    (receipt.code == "invalid_proof").then(|| signed.unsigned.source.clone());
                if payer.is_some() || receipt.code == "bad_signature" {
                    fee_schedule_v1::ADMISSION
                        .lock()
                        .unwrap()
                        .penalize(key, payer);
                }
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{}: {}", receipt.code, receipt.message),
            ));
        }
        crate::block_state_work::enforce_admission_state_growth(&store, &before_root, &overlay)?;
        let due = root_control_due_height(&signed.unsigned.source, block_height);
        let mut entry = MempoolAssetTransactionEntry::new(asset_transaction_tx_id(&signed), signed);
        entry.root_control_due_height = due;
        let execution = PendingExecution {
            genesis: &genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances,
        };
        updated.pending_asset_transactions.push(entry.clone());
        for pending in deferred_business {
            if execute_asset_transaction_with_compatibility_and_orchard(
                &genesis,
                &mut overlay,
                &pending.transaction,
                block_height,
                asset_execution_compatibility,
                orchard_balances,
            )
            .accepted
            {
                updated.pending_asset_transactions.push(pending);
            }
        }
        enforce_mempool_state_limits(&updated)?;
        retain_executable_ordinary_entries(&mut updated, &execution, &mut overlay.clone());
        mempool.append_control(&store, updated, &ledger, &execution, overlay)?;
        return Ok(entry);
    }
    mempool.enforce_limits(&signed.unsigned.source)?;
    let tx_id = asset_transaction_tx_id(&signed);
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    if mempool.has_sender_sequence(&signed.unsigned.source, signed.unsigned.sequence) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "sender `{}` already has pending sequence {}",
                signed.unsigned.source, signed.unsigned.sequence
            ),
        ));
    }
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility: asset_execution_compatibility,
        orchard_balances,
    };
    let before = mempool
        .checkpoint(&ledger, &execution, PendingStage::Assets)
        .map_err(|stale| stale.into_error("mempool admission"))?;
    precheck_asset_transaction(
        &before,
        &signed,
        block_height,
        asset_execution_compatibility,
    )
    .map_err(precheck_refusal)?;
    let mut dry_run_ledger = (*before).clone();
    let dry_run_receipt = admission_exec::asset(
        &genesis,
        &mut dry_run_ledger,
        &signed,
        block_height,
        asset_execution_compatibility,
        orchard_balances,
    );
    if !dry_run_receipt.accepted {
        if let Some(key) = proof_key {
            let payer =
                (dry_run_receipt.code == "invalid_proof").then(|| signed.unsigned.source.clone());
            if payer.is_some() || dry_run_receipt.code == "bad_signature" {
                fee_schedule_v1::ADMISSION
                    .lock()
                    .unwrap()
                    .penalize(key, payer);
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "mempool admission rejected `{}`: {}",
                dry_run_receipt.code, dry_run_receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &dry_run_ledger)?;
    let after_candidate = dry_run_ledger.clone();
    apply_pending_atomic_and_fastlane(
        &genesis,
        &ledger,
        &mut dry_run_ledger,
        &mempool,
        block_height,
        asset_execution_compatibility,
        orchard_balances,
    )?;
    run_pending_after_candidate::<MempoolEscrowTransactionEntry>(
        &mempool,
        &execution,
        &mut dry_run_ledger,
    )?;
    run_pending_after_candidate::<MempoolNftTransactionEntry>(
        &mempool,
        &execution,
        &mut dry_run_ledger,
    )?;
    run_pending_after_candidate::<MempoolOfferTransactionEntry>(
        &mempool,
        &execution,
        &mut dry_run_ledger,
    )?;
    verify_global_issued_asset_supply_caps(&dry_run_ledger, &shielded).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("mempool admission violates global issued supply: {error}"),
        )
    })?;
    let entry = MempoolAssetTransactionEntry::new(tx_id, signed);
    let updated = mempool.append(&store, |state| {
        state.pending_asset_transactions.push(entry.clone())
    })?;
    // The stored asset checkpoint ran with the balances the asset executor
    // could observe before this entry: none when no asset was pending.
    if !mempool.pending_asset_transactions.is_empty() || orchard_balances.is_empty() {
        record_admitted_entry(
            &ledger,
            &execution,
            &before,
            &mempool.state,
            &updated,
            &entry,
            after_candidate,
        );
    }
    Ok(entry)
}

pub(super) fn swap_json_byte_limit(tx: &SignedAtomicSwapTransaction) -> usize {
    let root_legs = [&tx.unsigned.leg_0, &tx.unsigned.leg_1]
        .iter()
        .filter(|leg| leg.root_authority.is_some())
        .count();
    MAX_SIGNED_TRANSFER_JSON_BYTES
        + root_legs * 2 * postfiat_types::root_accounts::ROOT.signature_len()
}

#[allow(dead_code)] // P4 exposes the already-consensus-gated parsed admission path.
pub(super) fn admit_signed_atomic_swap_to_mempool(
    data_dir: &Path,
    signed: SignedAtomicSwapTransaction,
) -> io::Result<MempoolAtomicSwapEntry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let encoded = serde_json::to_vec(&signed).map_err(invalid_data)?;
    if encoded.len() > swap_json_byte_limit(&signed) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("signed atomic swap JSON exceeds {MAX_SIGNED_TRANSFER_JSON_BYTES} bytes"),
        ));
    }

    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let domain = mempool_batch_domain(&genesis);
    fits_block(&domain, &singleton!(atomic_swap_transactions, signed), true)?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != domain.genesis_hash
        || signed.unsigned.protocol_version != genesis.protocol_version
        || signed.unsigned.address_namespace != ADDRESS_NAMESPACE
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed atomic swap chain domain does not match local node",
        ));
    }
    let governance = store.read_governance()?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let compatibility =
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    if compatibility.atomic_swap_paused {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "atomic_swap_paused: atomic swap admission is disabled by governance",
        ));
    }
    if !compatibility.atomic_swap_active(block_height) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("atomic_swap_not_active: atomic swap is not active at height {block_height}"),
        ));
    }

    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let tx_id = atomic_swap_transaction_tx_id(&signed);
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    for owner in [&signed.unsigned.leg_0.owner, &signed.unsigned.leg_1.owner] {
        mempool.enforce_limits(owner)?;
        if mempool.count(owner) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "atomic swap owner `{owner}` already has a pending transaction; sequence chains across atomic swaps are not admitted"
                ),
            ));
        }
    }
    for leg in [&signed.unsigned.leg_0, &signed.unsigned.leg_1] {
        if compatibility.fee_schedule_v1_active(block_height) && leg.root_authority.is_none() {
            crate::private_action_admission::check_pending_relayer(
                data_dir,
                &leg.owner,
                leg.sequence,
            )?;
        }
        if mempool.has_account_sequence(&leg.owner, leg.sequence, leg.root_authority.is_some()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "sender `{}` already has pending sequence {}",
                    leg.owner, leg.sequence
                ),
            ));
        }
    }

    let shielded = store.read_shielded()?;
    // Cheap checks on the two owner accounts, on the ledger the swap executes
    // on: the pending view after the pending atomic swaps. They are the
    // account checks the executor makes for each leg after its signature, so
    // a swap refused here is one `verify_mempool_state` refuses below. When
    // the view holds a stale entry the full verification reports it instead.
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility,
        orchard_balances: shielded.asset_orchard_balances(),
    };
    let before = mempool
        .checkpoint(&ledger, &execution, PendingStage::AtomicSwaps)
        .map_err(|stale| stale.into_error_with_code("mempool admission"))?;
    precheck_atomic_swap_owners(
        &before,
        &signed,
        compatibility.fee_schedule_v1_active(block_height),
    )
    .map_err(|(code, message)| {
        #[cfg(test)]
        crate::mempool_pending_view::test_support::count_precheck_refusal();
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("mempool atomic swap entry `{tx_id}` is not executable: {code}: {message}"),
        )
    })?;
    let mut candidate_ledger = (*before).clone();
    let receipt = admission_exec::atomic_swap(
        &genesis,
        &mut candidate_ledger,
        &signed,
        block_height,
        compatibility,
    );
    if !receipt.accepted {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "mempool atomic swap entry `{tx_id}` is not executable: {}: {}",
                receipt.code, receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &candidate_ledger)?;
    let entry = MempoolAtomicSwapEntry::new(tx_id, signed);
    let mut prospective = (*mempool.state).clone();
    prospective.pending_atomic_swaps.push(entry.clone());
    verify_mempool_with_prefix(
        &genesis,
        &candidate_ledger,
        &shielded,
        &prospective,
        block_height,
        compatibility,
        VerifiedPrefix::ThroughAtomicSwaps,
    )?;
    let updated = mempool.append(&store, |state| {
        state.pending_atomic_swaps.push(entry.clone())
    })?;
    record_admitted_entry(
        &ledger,
        &execution,
        &before,
        &mempool.state,
        &updated,
        &entry,
        candidate_ledger,
    );
    Ok(entry)
}

/// True when `receipt` is the accepted outcome block execution emits for the
/// FastLane primary `operation` (deposit, anchor, control, ...).
pub fn fastlane_primary_receipt_is_success(
    operation: &postfiat_types::FastLanePrimaryOperationV1,
    receipt: &postfiat_types::Receipt,
) -> bool {
    receipt.accepted
        && postfiat_execution::fastlane_primary::fastlane_primary_accepted_receipt_codes(operation)
            .contains(&receipt.code.as_str())
}

/// The FastPay filing form check at the next block height under the
/// genesis rules: an inactive compact filing is refused before it is decoded
/// (`tx_id` expands it). Every FastLane primary entry point runs it first.
pub fn check_fastlane_primary_filing_form(
    data_dir: &Path,
    transaction: &postfiat_types::FastLanePrimaryTransactionV1,
) -> io::Result<()> {
    match fastlane_primary_filing_form_refusal(data_dir, transaction)? {
        Some(refusal) => Err(io::Error::new(io::ErrorKind::InvalidInput, refusal)),
        None => Ok(()),
    }
}

/// The filing form check apart from its store reads: `Err` is a store error,
/// `Ok(Some(_))` the refusal of a filing the next block does not accept.
pub fn fastlane_primary_filing_form_refusal(
    data_dir: &Path,
    transaction: &postfiat_types::FastLanePrimaryTransactionV1,
) -> io::Result<Option<String>> {
    let store = NodeStore::try_new(data_dir)?;
    let genesis = store.read_genesis()?;
    // A genesis that cannot switch has one form at every height; no tip read,
    // as the proposer's check.
    let rules = if genesis
        .root_account_hash
        .and(genesis.fastpay_compact_recovery_activation_height)
        .is_none()
    {
        postfiat_types::FastPayProfileRules::LEGACY
    } else {
        genesis.fastpay_profile_rules_at(next_block_height_from_chain_tip(&store, &genesis)?)
    };
    Ok(transaction
        .check_fastpay_filing_form(genesis.root_account_hash.is_some(), rules)
        .err()
        .map(|refusal| refusal.to_string()))
}

/// The filing form check at a given next block height; an admission reads
/// that height once and passes it here and to its dry run.
pub(crate) fn check_fastlane_primary_filing_form_at(
    genesis: &Genesis,
    transaction: &postfiat_types::FastLanePrimaryTransactionV1,
    block_height: u64,
) -> io::Result<()> {
    transaction
        .check_fastpay_filing_form(
            genesis.root_account_hash.is_some(),
            genesis.fastpay_profile_rules_at(block_height),
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

pub fn admit_fastlane_primary_to_mempool(
    data_dir: &Path,
    transaction: postfiat_types::FastLanePrimaryTransactionV1,
) -> io::Result<MempoolFastLanePrimaryEntry> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let domain = mempool_batch_domain(&genesis);
    // The cheap form check first: an inactive compact filing is refused
    // before it is decoded. Only a chain that can switch reads the next height
    // for it; a chain that cannot has one form and reads it once, as main.
    let can_switch = genesis
        .root_account_hash
        .and(genesis.fastpay_compact_recovery_activation_height)
        .is_some();
    let form_height = if can_switch {
        Some(next_block_height_from_chain_tip(&store, &genesis)?)
    } else {
        None
    };
    #[cfg(test)]
    ADMISSION_HEIGHT_READ.with(|hook| {
        if let Some(hook) = hook.borrow_mut().as_mut() {
            hook(form_height);
        }
    });
    match form_height {
        Some(height) => check_fastlane_primary_filing_form_at(&genesis, &transaction, height)?,
        None => transaction
            .check_fastpay_filing_form(
                genesis.root_account_hash.is_some(),
                postfiat_types::FastPayProfileRules::LEGACY,
            )
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?,
    }
    fits_block(
        &domain,
        &singleton!(fastlane_primary_transactions, transaction),
        true,
    )?;
    // Computing the ID encodes the transaction under the canonical byte limit.
    let tx_id = bytes_to_hex(
        &transaction
            .tx_id()
            .map_err(|error| {
                let message = match error {
                    postfiat_types::FastSwapCodecError::LengthExceeded("canonical bytes") => {
                        format!(
                            "FastLane primary encoding failed: {error:?} (limit {} bytes)",
                            postfiat_types::FASTSWAP_MAX_INTENT_BYTES
                        )
                    }
                    _ => format!("FastLane primary encoding failed: {error:?}"),
                };
                io::Error::new(io::ErrorKind::InvalidData, message)
            })?
            .0,
    );
    let ledger = admission_base_ledger(&store)?;
    let shielded = store.read_shielded()?;
    let mempool = admission_snapshot(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    // On a chain that can switch, the form height must belong to the same
    // parent as the ledger and the snapshot: a block committed since the form
    // read is a retryable conflict.
    if form_height.is_some_and(|height| height != block_height) {
        return Err(postfiat_storage::admission_version_conflict(
            "chain tip advanced during admission; retry submission",
        ));
    }
    if mempool.ordinary_count() >= MAX_MEMPOOL_PENDING_TRANSACTIONS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "mempool pending limit reached",
        ));
    }
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    let bridge_governance = store.read_governance()?;
    let compatibility = asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let account_debit = match &transaction.operation {
        postfiat_types::FastLanePrimaryOperationV1::Deposit { signed } => Some((
            &signed.deposit.source_address,
            signed.deposit.sequence,
            signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id(),
        )),
        postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } => Some((
            &signed.deposit.source_address,
            signed.deposit.sequence,
            signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id(),
        )),
        op if fee_schedule_v1::active(&genesis, &bridge_governance, block_height) => {
            if let Some(fee) = op.submission_fee() {
                crate::private_action_admission::check_pending_relayer(
                    data_dir,
                    &fee.fee_payer,
                    fee.sequence,
                )?;
                Some((&fee.fee_payer, fee.sequence, false))
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some((source_address, sequence, root)) = account_debit {
        mempool.enforce_limits(source_address)?;
        if mempool.has_account_sequence(source_address, sequence, root) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "FastLane primary sender sequence is already pending",
            ));
        }
    }
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility,
        orchard_balances: shielded.asset_orchard_balances(),
    };
    // The pending escrow, NFT and offer entries execute after a FastLane
    // primary transaction and are not read.
    let before = mempool
        .checkpoint(&ledger, &execution, PendingStage::FastLane)
        .map_err(|stale| stale.into_error_with_code("mempool dry-run"))?;
    precheck_fastlane_deposit(&genesis, &before, &transaction).inspect_err(|_| {
        #[cfg(test)]
        crate::mempool_pending_view::test_support::count_precheck_refusal();
    })?;
    if let Some(refused) = owned_deposit_fence_limit_refusal(&before, &transaction) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "FastLane primary admission rejected `{}`: {}",
                refused.code, refused.message
            ),
        ));
    }
    let mut dry_run_ledger = (*before).clone();
    let receipt = admission_exec::fastlane_primary(
        &genesis,
        &mut dry_run_ledger,
        &transaction,
        block_height,
        compatibility,
    );
    if !receipt.accepted {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "FastLane primary admission rejected `{}`: {}",
                receipt.code, receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &dry_run_ledger)?;
    verify_global_issued_asset_supply_caps(&dry_run_ledger, &shielded).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("FastLane admission violates global issued supply: {error}"),
        )
    })?;
    let entry = MempoolFastLanePrimaryEntry::new(tx_id, transaction);
    let updated = mempool.append(&store, |state| {
        state.pending_fastlane_primary.push(entry.clone())
    })?;
    record_admitted_entry(
        &ledger,
        &execution,
        &before,
        &mempool.state,
        &updated,
        &entry,
        dry_run_ledger,
    );
    Ok(entry)
}

fn admit_signed_escrow_transaction_to_mempool(
    data_dir: &Path,
    signed: SignedEscrowTransaction,
) -> io::Result<MempoolEscrowTransactionEntry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(data_dir);
    let genesis = admission_genesis_for_destinations(
        &store,
        &escrow_transaction_destination_addresses(&signed),
    )?;
    let domain = mempool_batch_domain(&genesis);
    fits_block(&domain, &singleton!(escrow_transactions, signed), true)?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != domain.genesis_hash
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed escrow transaction chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    if asset_execution_compatibility.fee_schedule_v1_active(block_height) {
        crate::private_action_admission::check_pending_relayer(
            data_dir,
            &signed.unsigned.source,
            signed.unsigned.sequence,
        )?;
    }
    mempool.enforce_limits(&signed.unsigned.source)?;
    let tx_id = escrow_transaction_tx_id(&signed);
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    if mempool.has_account_sequence(
        &signed.unsigned.source,
        signed.unsigned.sequence,
        signed.unsigned.root_business.is_some(),
    ) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "sender `{}` already has pending sequence {}",
                signed.unsigned.source, signed.unsigned.sequence
            ),
        ));
    }
    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility: asset_execution_compatibility,
        orchard_balances: &orchard_balances,
    };
    let strict = mempool.checkpoint(&ledger, &execution, PendingStage::Escrows);
    let strict_prefix = strict.is_ok();
    let before = match strict {
        Ok(before) => before,
        Err(stale)
            if mempool.pending_atomic_swaps.is_empty()
                && mempool.pending_fastlane_primary.is_empty() =>
        {
            return Err(stale.into_error("mempool admission"))
        }
        Err(_) => {
            let after_assets = mempool
                .checkpoint(&ledger, &execution, PendingStage::Assets)
                .map_err(|stale| stale.into_error("mempool admission"))?;
            mempool.tolerant_escrow(after_assets, |after_assets| {
                let mut prefix_ledger = after_assets.clone();
                apply_pending_atomic_and_fastlane(
                    &genesis,
                    &ledger,
                    &mut prefix_ledger,
                    &mempool,
                    block_height,
                    asset_execution_compatibility,
                    &orchard_balances,
                )?;
                run_pending_after_candidate::<MempoolEscrowTransactionEntry>(
                    &mempool,
                    &execution,
                    &mut prefix_ledger,
                )?;
                Ok(prefix_ledger)
            })?
        }
    };
    precheck_escrow_transaction(
        &before,
        &signed,
        asset_execution_compatibility.fee_schedule_v1_active(block_height),
    )
    .map_err(precheck_refusal)?;
    let mut dry_run_ledger = (*before).clone();
    let dry_run_receipt = admission_exec::escrow(
        &genesis,
        &mut dry_run_ledger,
        &signed,
        block_height,
        asset_execution_compatibility,
    );
    if !dry_run_receipt.accepted {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "mempool admission rejected `{}`: {}",
                dry_run_receipt.code, dry_run_receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &dry_run_ledger)?;
    let after_candidate = dry_run_ledger.clone();
    run_pending_after_candidate::<MempoolNftTransactionEntry>(
        &mempool,
        &execution,
        &mut dry_run_ledger,
    )?;
    run_pending_after_candidate::<MempoolOfferTransactionEntry>(
        &mempool,
        &execution,
        &mut dry_run_ledger,
    )?;
    let entry = MempoolEscrowTransactionEntry::new(tx_id, signed);
    let updated = mempool.append(&store, |state| {
        state.pending_escrow_transactions.push(entry.clone())
    })?;
    if strict_prefix {
        record_admitted_entry(
            &ledger,
            &execution,
            &before,
            &mempool.state,
            &updated,
            &entry,
            after_candidate,
        );
    }
    Ok(entry)
}

fn admit_signed_nft_transaction_to_mempool(
    data_dir: &Path,
    signed: SignedNftTransaction,
) -> io::Result<MempoolNftTransactionEntry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(data_dir);
    let genesis = admission_genesis_for_destinations(
        &store,
        &nft_transaction_destination_addresses(&signed),
    )?;
    let domain = mempool_batch_domain(&genesis);
    fits_block(&domain, &singleton!(nft_transactions, signed), true)?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != domain.genesis_hash
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed nft transaction chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    if asset_execution_compatibility.fee_schedule_v1_active(block_height) {
        crate::private_action_admission::check_pending_relayer(
            data_dir,
            &signed.unsigned.source,
            signed.unsigned.sequence,
        )?;
    }
    mempool.enforce_limits(&signed.unsigned.source)?;
    let tx_id = nft_transaction_tx_id(&signed);
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    if mempool.has_account_sequence(
        &signed.unsigned.source,
        signed.unsigned.sequence,
        signed.unsigned.root_business.is_some(),
    ) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "sender `{}` already has pending sequence {}",
                signed.unsigned.source, signed.unsigned.sequence
            ),
        ));
    }
    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility: asset_execution_compatibility,
        orchard_balances: &orchard_balances,
    };
    // The pending offers execute after an NFT transaction and are not read.
    let before = mempool
        .checkpoint(&ledger, &execution, PendingStage::Nfts)
        .map_err(|stale| stale.into_error_with_code("mempool dry-run"))?;
    precheck_nft_transaction(
        &before,
        &signed,
        asset_execution_compatibility.fee_schedule_v1_active(block_height),
    )
    .map_err(precheck_refusal)?;
    let mut dry_run_ledger = (*before).clone();
    let dry_run_receipt = admission_exec::nft(
        &genesis,
        &mut dry_run_ledger,
        &signed,
        block_height,
        asset_execution_compatibility,
    );
    if !dry_run_receipt.accepted {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "mempool admission rejected `{}`: {}",
                dry_run_receipt.code, dry_run_receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &dry_run_ledger)?;
    let entry = MempoolNftTransactionEntry::new(tx_id, signed);
    let updated = mempool.append(&store, |state| {
        state.pending_nft_transactions.push(entry.clone())
    })?;
    record_admitted_entry(
        &ledger,
        &execution,
        &before,
        &mempool.state,
        &updated,
        &entry,
        dry_run_ledger,
    );
    Ok(entry)
}

fn admit_signed_offer_transaction_to_mempool(
    data_dir: &Path,
    signed: SignedOfferTransaction,
) -> io::Result<MempoolOfferTransactionEntry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let domain = mempool_batch_domain(&genesis);
    fits_block(&domain, &singleton!(offer_transactions, signed), true)?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != domain.genesis_hash
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed offer transaction chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = admission_snapshot(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    if asset_execution_compatibility.fee_schedule_v1_active(block_height) {
        crate::private_action_admission::check_pending_relayer(
            data_dir,
            &signed.unsigned.source,
            signed.unsigned.sequence,
        )?;
    }
    mempool.enforce_limits(&signed.unsigned.source)?;
    let tx_id = offer_transaction_tx_id(&signed);
    if mempool.contains_tx(&tx_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("transaction `{tx_id}` is already pending"),
        ));
    }
    if mempool.has_account_sequence(
        &signed.unsigned.source,
        signed.unsigned.sequence,
        signed.unsigned.root_business.is_some(),
    ) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "sender `{}` already has pending sequence {}",
                signed.unsigned.source, signed.unsigned.sequence
            ),
        ));
    }
    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    let execution = PendingExecution {
        genesis: &genesis,
        block_height,
        compatibility: asset_execution_compatibility,
        orchard_balances: &orchard_balances,
    };
    let before = mempool
        .checkpoint(&ledger, &execution, PendingStage::Offers)
        .map_err(|stale| stale.into_error_with_code("mempool dry-run"))?;
    precheck_offer_transaction(
        &genesis,
        &before,
        &signed,
        block_height,
        asset_execution_compatibility,
    )
    .map_err(precheck_refusal)?;
    let mut dry_run_ledger = (*before).clone();
    let dry_run_receipt = admission_exec::offer(
        &genesis,
        &mut dry_run_ledger,
        &signed,
        block_height,
        asset_execution_compatibility,
    );
    if !dry_run_receipt.accepted {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "mempool admission rejected `{}`: {}",
                dry_run_receipt.code, dry_run_receipt.message
            ),
        ));
    }
    crate::block_state_work::enforce_admission_state_growth(&store, &before, &dry_run_ledger)?;

    let entry = MempoolOfferTransactionEntry::new(tx_id, signed);
    let updated = mempool.append(&store, |state| {
        state.pending_offer_transactions.push(entry.clone())
    })?;
    record_admitted_entry(
        &ledger,
        &execution,
        &before,
        &mempool.state,
        &updated,
        &entry,
        dry_run_ledger,
    );
    Ok(entry)
}

fn run_ordinary_assets_after_candidate(
    mempool: &MempoolState,
    execution: &PendingExecution<'_>,
    ledger: &mut LedgerState,
) -> io::Result<()> {
    for entry in mempool
        .pending_asset_transactions
        .iter()
        .filter(|e| !e.transaction.unsigned.uses_root_authority())
    {
        run_entries(std::slice::from_ref(entry), execution, ledger)
            .map_err(|stale| stale.into_error("mempool admission"))?;
    }
    Ok(())
}

/// Runs the pending entries of family `E` on the ledger that already holds
/// the new transaction. They execute after it in a block, so one that no
/// longer executes refuses the admission.
fn run_pending_after_candidate<E: PendingFamily>(
    mempool: &MempoolState,
    execution: &PendingExecution<'_>,
    ledger: &mut LedgerState,
) -> io::Result<()> {
    run_entries(E::entries(mempool), execution, ledger)
        .map_err(|stale| stale.into_error("mempool admission"))
}

/// True when no pending entry executes after the family of `stage`.
fn no_pending_after(mempool: &MempoolState, stage: PendingStage) -> bool {
    (stage >= PendingStage::PaymentV2 || mempool.pending_payment_v2.is_empty())
        && (stage >= PendingStage::Assets || mempool.pending_asset_transactions.is_empty())
        && (stage >= PendingStage::AtomicSwaps || mempool.pending_atomic_swaps.is_empty())
        && (stage >= PendingStage::FastLane || mempool.pending_fastlane_primary.is_empty())
        && (stage >= PendingStage::Escrows || mempool.pending_escrow_transactions.is_empty())
        && (stage >= PendingStage::Nfts || mempool.pending_nft_transactions.is_empty())
        && (stage >= PendingStage::Offers || mempool.pending_offer_transactions.is_empty())
}

// The cheap checks below repeat, on the ledger the new transaction executes
// on, checks its executor makes on that same ledger, with the executor's code
// and message. Each one can only refuse a transaction the executor refuses, so
// they do not change which transactions are admitted. They run first so that a
// transaction they refuse costs no signature verification.

fn precheck_transfer(
    ledger: &LedgerState,
    signed: &SignedTransfer,
    v1: bool,
) -> Result<(), (&'static str, String)> {
    let minimum_fee = if v1 {
        let reserve = postfiat_execution::transfer_state_expansion_fee(ledger, signed);
        postfiat_execution::signed_fee_v1(
            serde_json::to_vec(signed),
            postfiat_execution::fee_schedule_v1::TxFamily::TransparentTransfer,
            &signed.algorithm_id,
            false,
            reserve,
            reserve > 0,
        )
        .ok_or(("fee_overflow", "fee_overflow".into()))?
    } else {
        postfiat_execution::minimum_transfer_fee_for_ledger(ledger, signed)
    };
    if signed.unsigned.fee < minimum_fee {
        return Err((
            "fee_too_low",
            format!("minimum transfer fee is {minimum_fee}"),
        ));
    }
    let sender = precheck_signer_account(
        ledger,
        &signed.unsigned.from,
        &signed.public_key_hex,
        signed.unsigned.sequence,
        SignerRole::Sender,
    )?;
    precheck_amount_plus_fee(sender, signed.unsigned.amount, signed.unsigned.fee)
}

fn precheck_payment_v2(
    ledger: &LedgerState,
    signed: &SignedPaymentV2,
    v1: bool,
) -> Result<(), (&'static str, String)> {
    let minimum_fee = if v1 {
        let reserve = postfiat_execution::payment_v2_state_expansion_fee(ledger, signed);
        postfiat_execution::signed_fee_v1(
            serde_json::to_vec(signed),
            postfiat_execution::fee_schedule_v1::TxFamily::TransparentTransfer,
            &signed.algorithm_id,
            false,
            reserve,
            reserve > 0,
        )
        .ok_or(("fee_overflow", "fee_overflow".into()))?
    } else {
        postfiat_execution::minimum_payment_v2_fee_for_ledger(ledger, signed)
    };
    if signed.unsigned.fee < minimum_fee {
        return Err((
            "fee_too_low",
            format!("minimum payment fee is {minimum_fee}"),
        ));
    }
    let sender = precheck_signer_account(
        ledger,
        &signed.unsigned.from,
        &signed.public_key_hex,
        signed.unsigned.sequence,
        SignerRole::Sender,
    )?;
    precheck_amount_plus_fee(sender, signed.unsigned.amount, signed.unsigned.fee)
}

fn precheck_amount_plus_fee(
    sender: &Account,
    amount: u64,
    fee: u64,
) -> Result<(), (&'static str, String)> {
    let Some(total_debit) = amount.checked_add(fee) else {
        return Err(("amount_overflow", "amount plus fee overflowed".to_string()));
    };
    if sender.balance < total_debit {
        return Err((
            "insufficient_funds",
            "sender balance is too low for amount plus fee".to_string(),
        ));
    }
    Ok(())
}

fn precheck_fee_from_source(
    source: &Account,
    fee: u64,
    minimum_fee: u64,
    kind: &str,
) -> Result<(), (&'static str, String)> {
    if fee < minimum_fee {
        return Err((
            "fee_too_low",
            format!("minimum {kind} transaction fee is {minimum_fee}"),
        ));
    }
    if source.balance < fee {
        return Err((
            "insufficient_funds",
            "source balance is too low for fee".to_string(),
        ));
    }
    Ok(())
}

fn root_control_due_height(address: &str, height: u64) -> Option<u64> {
    use postfiat_types::root_accounts::{RootAddress, MAX_PENDING_ROOT_CONTROLS};
    let buckets = MAX_PENDING_ROOT_CONTROLS as u64;
    let bucket = u64::from(address.parse::<RootAddress>().ok()?.0[0]) % buckets;
    Some(height.saturating_add((bucket + buckets - height % buckets) % buckets))
}

fn control_service_height(entry: &MempoolAssetTransactionEntry, height: u64) -> u64 {
    entry
        .root_control_due_height
        .or_else(|| root_control_due_height(&entry.transaction.unsigned.source, height))
        .unwrap_or(u64::MAX)
}

/// Service uses the first eligible bucket turn at or after admission. Keeping
/// that height preserves the priority of ties carried over into the next block.
/// A stable sort gives earlier arrivals precedence at the same service height.
fn order_root_controls(controls: &mut [MempoolAssetTransactionEntry], height: u64) {
    controls.sort_by_cached_key(|entry| control_service_height(entry, height));
}

pub(super) fn root_control_eviction(
    pending: &MempoolState,
    incoming: &str,
    height: u64,
) -> Option<usize> {
    use postfiat_types::root_accounts::MAX_ROOT_CONTROLS_PER_BATCH;
    let arrival = root_control_due_height(incoming, height)?;
    pending
        .pending_asset_transactions
        .iter()
        .enumerate()
        .filter(|(_, e)| e.transaction.unsigned.operation.is_key_edit())
        .skip(MAX_ROOT_CONTROLS_PER_BATCH)
        .filter_map(|(index, entry)| {
            let rank = control_service_height(entry, height);
            (rank > arrival).then_some((rank, index))
        })
        .max()
        .map(|(_, index)| index)
}

/// Replays the pending root controls used for admission and quoting.
pub(super) fn protective_control_view(
    genesis: &Genesis,
    base: &LedgerState,
    asset_entries: &[MempoolAssetTransactionEntry],
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> (LedgerState, std::collections::BTreeSet<String>) {
    let mut ledger = base.clone();
    let mut active = std::collections::BTreeSet::new();
    let mut owners = std::collections::BTreeSet::new();
    for entry in asset_entries
        .iter()
        .filter(|e| e.transaction.unsigned.uses_root_authority())
    {
        let edit = entry.transaction.unsigned.operation.is_key_edit();
        if edit && owners.contains(&entry.transaction.unsigned.source) {
            continue;
        }
        let receipt = execute_asset_transaction_with_compatibility_and_orchard(
            genesis,
            &mut ledger,
            &entry.transaction,
            block_height,
            compatibility,
            &[],
        );
        if receipt.accepted {
            if edit {
                owners.insert(&entry.transaction.unsigned.source);
            }
            active.insert(entry.tx_id.clone());
        }
    }
    (ledger, active)
}

fn retain_executable_ordinary_entries(
    pending: &mut MempoolState,
    execution: &PendingExecution<'_>,
    ledger: &mut LedgerState,
) {
    fn keep<E: PendingFamily>(
        entry: &E,
        execution: &PendingExecution<'_>,
        ledger: &mut LedgerState,
    ) -> bool {
        entry
            .run(execution, ledger)
            .is_none_or(|receipt| receipt.accepted)
    }
    pending.pending.retain(|e| keep(e, execution, ledger));
    pending
        .pending_payment_v2
        .retain(|e| keep(e, execution, ledger));
    pending
        .pending_asset_transactions
        .retain(|e| e.transaction.unsigned.uses_root_authority() || keep(e, execution, ledger));
    pending
        .pending_atomic_swaps
        .retain(|e| keep(e, execution, ledger));
    pending
        .pending_fastlane_primary
        .retain(|e| keep(e, execution, ledger));
    pending
        .pending_escrow_transactions
        .retain(|e| keep(e, execution, ledger));
    pending
        .pending_nft_transactions
        .retain(|e| keep(e, execution, ledger));
    pending
        .pending_offer_transactions
        .retain(|e| keep(e, execution, ledger));
}

fn precheck_asset_transaction(
    ledger: &LedgerState,
    signed: &SignedAssetTransaction,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Result<(), (&'static str, String)> {
    let source = precheck_signer_account(
        ledger,
        &signed.unsigned.source,
        &signed.public_key_hex,
        signed.unsigned.sequence,
        if signed.unsigned.uses_root_authority() {
            SignerRole::Root
        } else {
            SignerRole::Source
        },
    )?;
    let minimum_fee =
        postfiat_execution::minimum_asset_transaction_fee_for_ledger_with_compatibility(
            ledger,
            signed,
            block_height,
            compatibility,
        );
    if let Some(epoch) = signed.unsigned.root_epoch() {
        let auth = source.root_authority.as_ref();
        if epoch != auth.map_or(0, |a| a.epoch) {
            return Err(("bad_key_epoch", "root appointment mismatch".into()));
        }
        if signed.unsigned.fee == 0 && signed.unsigned.operation.has_prepaid_edit(source) {
            return Ok(());
        }
        if signed.unsigned.fee >= minimum_fee {
            let spendable = signed
                .unsigned
                .operation
                .spendable_fee(source, signed.unsigned.fee);
            if spendable == 0 {
                return Ok(());
            }
            return precheck_fee_from_source(source, spendable, 0, "asset");
        }
    }
    precheck_fee_from_source(source, signed.unsigned.fee, minimum_fee, "asset")
}

fn precheck_escrow_transaction(
    ledger: &LedgerState,
    signed: &SignedEscrowTransaction,
    v1: bool,
) -> Result<(), (&'static str, String)> {
    let source = precheck_signer_account(
        ledger,
        &signed.unsigned.source,
        &signed.public_key_hex,
        signed.unsigned.sequence,
        if signed.unsigned.root_business.is_some() {
            SignerRole::Root
        } else {
            SignerRole::Source
        },
    )?;
    let minimum_fee = if v1 {
        let reserve = postfiat_execution::escrow_transaction_state_expansion_fee(ledger, signed);
        postfiat_execution::signed_fee_v1(
            serde_json::to_vec(signed),
            postfiat_execution::fee_schedule_v1::TxFamily::TransparentTransfer,
            &signed.algorithm_id,
            signed
                .unsigned
                .root_business
                .as_ref()
                .is_some_and(|a| a.everyday_approval.is_some()),
            reserve,
            false,
        )
        .ok_or(("fee_overflow", "fee_overflow".into()))?
    } else {
        postfiat_execution::minimum_escrow_transaction_fee_for_ledger(ledger, signed)
    };
    precheck_fee_from_source(source, signed.unsigned.fee, minimum_fee, "escrow")
}

fn precheck_nft_transaction(
    ledger: &LedgerState,
    signed: &SignedNftTransaction,
    v1: bool,
) -> Result<(), (&'static str, String)> {
    let source = precheck_signer_account(
        ledger,
        &signed.unsigned.source,
        &signed.public_key_hex,
        signed.unsigned.sequence,
        if signed.unsigned.root_business.is_some() {
            SignerRole::Root
        } else {
            SignerRole::Source
        },
    )?;
    let minimum_fee = if v1 {
        let reserve = postfiat_execution::nft_transaction_state_expansion_fee(ledger, signed);
        postfiat_execution::signed_fee_v1(
            serde_json::to_vec(signed),
            postfiat_execution::nft_fee_family_v1(&signed.unsigned.operation),
            &signed.algorithm_id,
            signed
                .unsigned
                .root_business
                .as_ref()
                .is_some_and(|a| a.everyday_approval.is_some()),
            reserve,
            false,
        )
        .ok_or(("fee_overflow", "fee_overflow".into()))?
    } else {
        postfiat_execution::minimum_nft_transaction_fee_for_ledger(ledger, signed)
    };
    precheck_fee_from_source(source, signed.unsigned.fee, minimum_fee, "nft")
}

/// The account checks `prepare_atomic_swap_owner` makes for each leg after it
/// has verified the leg's signature, with its codes and messages.
fn precheck_atomic_swap_owners(
    ledger: &LedgerState,
    signed: &SignedAtomicSwapTransaction,
    v1: bool,
) -> Result<(), (&'static str, String)> {
    for (leg, authorization) in [
        (&signed.unsigned.leg_0, &signed.authorization_0),
        (&signed.unsigned.leg_1, &signed.authorization_1),
    ] {
        let Some(account) = ledger.account(&leg.owner) else {
            return Err((
                "missing_sender",
                format!("atomic swap owner account `{}` does not exist", leg.owner),
            ));
        };
        let root = leg.root_authority.is_some();
        let bound = if root {
            account
                .root_authority
                .as_ref()
                .map(|a| a.root_public_key_hex.as_str())
        } else {
            account.public_key_hex.as_deref()
        };
        if let Some(stored_public_key) = bound {
            if stored_public_key != authorization.public_key_hex {
                return Err((
                    "sender_key_mismatch",
                    format!(
                        "atomic swap owner `{}` public key does not match ledger",
                        leg.owner
                    ),
                ));
            }
        }
        let previous = if root {
            account
                .root_authority
                .as_ref()
                .map_or(0, |a| a.root_sequence())
        } else {
            account.sequence
        };
        let Some(expected_sequence) = previous.checked_add(1) else {
            return Err((
                "sequence_overflow",
                format!("atomic swap owner `{}` sequence cannot advance", leg.owner),
            ));
        };
        if leg.sequence != expected_sequence {
            return Err((
                "bad_sequence",
                format!(
                    "expected sequence {expected_sequence} for `{}`, got {}",
                    leg.owner, leg.sequence
                ),
            ));
        }
        let minimum_fee = postfiat_execution::effective_atomic_leg_fee(ledger, signed, leg, v1);
        if leg.fee < minimum_fee {
            return Err((
                "fee_too_low",
                format!(
                    "minimum atomic swap fee for `{}` is {minimum_fee}",
                    leg.owner
                ),
            ));
        }
        let balance = account.balance.checked_sub(leg.fee).ok_or_else(|| {
            (
                "insufficient_funds",
                format!(
                    "atomic swap owner `{}` balance is too low for fee",
                    leg.owner
                ),
            )
        })?;
        let reserve = postfiat_execution::required_account_reserve(&leg.owner);
        if balance < reserve {
            return Err((
                "below_account_reserve",
                format!(
                    "account `{}` final balance {balance} is below reserve {reserve}",
                    leg.owner
                ),
            ));
        }
        // Swap legs spend distinct assets. The other leg cannot fund this debit.
        let line = ledger
            .trustline_for_account_asset(&leg.owner, &leg.asset_id)
            .ok_or_else(|| {
                (
                    "missing_asset_balance",
                    "atomic swap owner has no balance for the issued asset".to_string(),
                )
            })?;
        if line.balance < leg.amount {
            return Err((
                "insufficient_issued_balance",
                "atomic swap amount exceeds the owner's issued-asset balance".to_string(),
            ));
        }
    }
    Ok(())
}

/// Only Deposit and OwnedDeposit debit a source account in the ordered ledger.
fn precheck_fastlane_deposit(
    genesis: &Genesis,
    ledger: &LedgerState,
    transaction: &postfiat_types::FastLanePrimaryTransactionV1,
) -> io::Result<()> {
    use postfiat_types::FastLanePrimaryOperationV1::{Deposit, OwnedDeposit};
    let (source, public_key, sequence, native_amount, fee, owned) = match &transaction.operation {
        Deposit { signed } => {
            let d = &signed.deposit;
            let native_amount = if d.asset_id == postfiat_types::FastAssetIdV1::native_pft() {
                d.amount_atoms
            } else {
                let line = ledger
                    .trustline_for_account_asset(&d.source_address, &bytes_to_hex(&d.asset_id.0));
                let reason = match line {
                    None => Some("TrustlineMissing"),
                    Some(line) if line.balance < d.amount_atoms => Some("InsufficientBalance"),
                    _ => None,
                };
                if let Some(reason) = reason {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput,
                        format!("FastLane primary admission rejected `fastlane_deposit_rejected`: FastLane deposit rejected: {reason}")));
                }
                0
            };
            (
                &d.source_address,
                &d.source_pubkey,
                d.sequence,
                native_amount,
                d.fee_pft,
                false,
            )
        }
        OwnedDeposit { signed } => {
            let d = &signed.deposit;
            let native_amount = if d.asset == postfiat_execution::OWNED_NATIVE_ASSET {
                d.amount_atoms
            } else {
                let funded = ledger
                    .trustline_for_account_asset(&d.source_address, &d.asset)
                    .is_some_and(|line| line.balance >= d.amount_atoms);
                if !funded {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "FastLane primary admission rejected `owned_deposit_rejected`: signed account-to-FastPay deposit rejected: NotConserved",
                    ));
                }
                0
            };
            (
                &d.source_address,
                &d.source_pubkey,
                d.sequence,
                native_amount,
                d.fee_pft,
                true,
            )
        }
        _ => return Ok(()),
    };
    let refused = |deposit_reason: &str, owned_reason: &str| {
        let message = if owned {
            format!("FastLane primary admission rejected `owned_deposit_rejected`: signed account-to-FastPay deposit rejected: {owned_reason}")
        } else {
            format!("FastLane primary admission rejected `fastlane_deposit_rejected`: FastLane deposit rejected: {deposit_reason}")
        };
        io::Error::new(io::ErrorKind::InvalidInput, message)
    };
    let account = ledger
        .account(source)
        .ok_or_else(|| refused("AccountMissing", "UnknownInput"))?;
    let root_debit = genesis.root_account_hash.is_some()
        && matches!(
            &transaction.operation,
            Deposit { signed } if signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id()
        );
    let previous = if root_debit {
        account
            .root_authority
            .as_ref()
            .map_or(0, |a| a.root_sequence())
    } else {
        account.sequence
    };
    if previous.checked_add(1) != Some(sequence) {
        return Err(refused("InvalidSequence", "InvalidSequence"));
    }
    if genesis.root_account_hash.is_none() && address_from_public_key(public_key) != *source {
        return Err(refused("SourceKeyMismatch", "OwnerAuthFailed"));
    }
    if !root_debit
        && account
            .public_key_hex
            .as_ref()
            .is_some_and(|key| *key != bytes_to_hex(public_key))
    {
        return Err(refused("SourceKeyMismatch", "NotOwner"));
    }
    let debit = native_amount
        .checked_add(fee)
        .ok_or_else(|| refused("AmountOverflow", "Overflow"))?;
    let remaining = account
        .balance
        .checked_sub(debit)
        .ok_or_else(|| refused("InsufficientBalance", "NotConserved"))?;
    if owned
        && genesis.root_account_hash.is_some()
        && remaining < postfiat_execution::ACCOUNT_RESERVE
    {
        return Err(refused("InsufficientBalance", "NotConserved"));
    }
    Ok(())
}

fn precheck_offer_transaction(
    genesis: &Genesis,
    ledger: &LedgerState,
    signed: &SignedOfferTransaction,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Result<(), (&'static str, String)> {
    let source = precheck_signer_account(
        ledger,
        &signed.unsigned.source,
        &signed.public_key_hex,
        signed.unsigned.sequence,
        if signed.unsigned.root_business.is_some() {
            SignerRole::Root
        } else {
            SignerRole::Source
        },
    )?;
    let minimum_fee = postfiat_execution::offer_fee_estimate_with_compatibility(
        genesis,
        ledger,
        signed,
        block_height,
        compatibility,
    )
    .minimum_fee;
    precheck_fee_from_source(source, signed.unsigned.fee, minimum_fee, "offer")
}

#[cfg(test)]
pub(super) fn mempool_has_tx_id(mempool: &MempoolState, tx_id: &str) -> bool {
    mempool.pending.iter().any(|entry| entry.tx_id == tx_id)
        || mempool
            .pending_payment_v2
            .iter()
            .any(|entry| entry.tx_id == tx_id)
        || mempool
            .pending_asset_transactions
            .iter()
            .any(|entry| entry.tx_id == tx_id)
        || mempool
            .pending_atomic_swaps
            .iter()
            .any(|entry| entry.tx_id == tx_id)
        || mempool
            .pending_fastlane_primary
            .iter()
            .any(|entry| entry.tx_id == tx_id)
        || mempool
            .pending_escrow_transactions
            .iter()
            .any(|entry| entry.tx_id == tx_id)
        || mempool
            .pending_nft_transactions
            .iter()
            .any(|entry| entry.tx_id == tx_id)
        || mempool
            .pending_offer_transactions
            .iter()
            .any(|entry| entry.tx_id == tx_id)
}

#[cfg(test)]
pub(super) fn mempool_pending_count_for_sender(mempool: &MempoolState, sender: &str) -> u64 {
    let count = mempool
        .pending
        .iter()
        .filter(|entry| entry.transfer.unsigned.from == sender)
        .count()
        + mempool
            .pending_payment_v2
            .iter()
            .filter(|entry| entry.payment.unsigned.from == sender)
            .count()
        + mempool
            .pending_asset_transactions
            .iter()
            .filter(|entry| {
                !entry.transaction.unsigned.uses_root_authority()
                    && entry.transaction.unsigned.source == sender
            })
            .count()
        + mempool
            .pending_atomic_swaps
            .iter()
            .filter(|entry| {
                entry.transaction.unsigned.leg_0.owner == sender
                    || entry.transaction.unsigned.leg_1.owner == sender
            })
            .count()
        + mempool
            .pending_fastlane_primary
            .iter()
            .filter(|entry| match &entry.transaction.operation {
                postfiat_types::FastLanePrimaryOperationV1::Deposit { signed } => {
                    signed.deposit.source_address == sender
                }
                postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
                    signed.deposit.source_address == sender
                }
                _ => false,
            })
            .count()
        + mempool
            .pending_escrow_transactions
            .iter()
            .filter(|entry| entry.transaction.unsigned.source == sender)
            .count()
        + mempool
            .pending_nft_transactions
            .iter()
            .filter(|entry| entry.transaction.unsigned.source == sender)
            .count()
        + mempool
            .pending_offer_transactions
            .iter()
            .filter(|entry| entry.transaction.unsigned.source == sender)
            .count();
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// The ledger admission starts from, and so every fee quote: the committed
/// ledger plus the confirmed FastPay effects not yet in a block
/// (`read_fastpay_ledger`). The pending entries of the mempool run on top of it.
pub(super) fn admission_base_ledger(store: &NodeStore) -> io::Result<LedgerState> {
    let mut ledger = read_fastpay_ledger(store)?;
    if !ledger.nav_assets.is_empty() {
        let genesis = store.read_genesis()?;
        let governance = store.read_governance()?;
        if postfiat_types::navcoin_overlay_guardrails_v1_activation_height(&genesis, &governance)
            .is_some()
        {
            let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, &genesis)?;
            crate::state_commitment::checkpoint_nav_parent(
                store,
                &chain_tip,
                &genesis,
                &governance,
                &mut ledger,
                &store.read_shielded()?,
            )?;
        }
    }
    Ok(ledger)
}

/// The pending families that run before a new transfer, in admission's and
/// the block's order: plain transfers first, then `payment_v2` entries, then
/// the other kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
pub(super) enum PendingPrefix {
    /// Before a new plain transfer: the pending plain transfers.
    Transfer,
    /// Before a new `payment_v2`: the pending plain transfers, then the
    /// pending `payment_v2` entries.
    PaymentV2,
}

/// Runs on `ledger` the pending entries that execute before a new transfer of
/// `prefix`'s kind. Admission and the transfer quote share it, so the ledger a
/// quote prices is the one admission dry-runs the transfer on.
#[cfg(test)]
pub(super) fn apply_pending_before_new_transfer(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    mempool: &MempoolState,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    prefix: PendingPrefix,
    context: &str,
) -> io::Result<()> {
    let stage = match prefix {
        PendingPrefix::Transfer => PendingStage::Transfers,
        PendingPrefix::PaymentV2 => PendingStage::PaymentV2,
    };
    let checkpoint = pending_checkpoint(
        ledger,
        mempool,
        &PendingExecution {
            genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances: &[],
        },
        stage,
    )
    .map_err(|stale| stale.into_error(context))?;
    *ledger = (*checkpoint).clone();
    Ok(())
}

pub(super) fn pending_asset_orchard_balances(
    store: &NodeStore,
    mempool: &MempoolState,
) -> io::Result<Vec<postfiat_types::AssetOrchardAssetBalance>> {
    if mempool.pending_asset_transactions.is_empty() {
        return Ok(Vec::new());
    }
    Ok(store
        .read_shielded()?
        .orchard
        .map_or_else(Vec::new, |pool| pool.asset_orchard_balances))
}

pub(super) fn ledger_after_executable_mempool(
    genesis: &Genesis,
    ledger: LedgerState,
    mempool: &MempoolState,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
) -> io::Result<LedgerState> {
    let checkpoint = pending_checkpoint(
        &ledger,
        mempool,
        &PendingExecution {
            genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances,
        },
        PendingStage::Offers,
    )
    .map_err(|stale| stale.into_error_with_code("mempool dry-run"))?;
    drop(ledger);
    Ok(Arc::try_unwrap(checkpoint).unwrap_or_else(|shared| (*shared).clone()))
}

fn apply_pending_atomic_and_fastlane(
    genesis: &Genesis,
    base_ledger: &LedgerState,
    ledger: &mut LedgerState,
    mempool: &MempoolState,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
) -> io::Result<()> {
    // A transaction that is already stale against the committed ledger must
    // not wedge an unrelated admission. At the same time, a pending atomic
    // transaction that is valid without the candidate must still reject a
    // candidate that would invalidate it in canonical family order. Build the
    // no-candidate prefix independently so those two cases are not conflated.
    //
    // The no-candidate prefix is the pending view's ledger after the pending
    // transfers, `payment_v2` entries and asset transactions.
    let without_candidate = pending_checkpoint(
        base_ledger,
        mempool,
        &PendingExecution {
            genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances,
        },
        PendingStage::Assets,
    )
    .map_err(|stale| stale.into_error_with_code("mempool admission"))?;
    if mempool.pending_atomic_swaps.is_empty() && mempool.pending_fastlane_primary.is_empty() {
        return Ok(());
    }
    let mut without_candidate = (*without_candidate).clone();
    if asset_execution_compatibility.atomic_swap_active(block_height) {
        for pending in &mempool.pending_atomic_swaps {
            let existing_receipt = admission_exec::atomic_swap(
                genesis,
                &mut without_candidate,
                &pending.transaction,
                block_height,
                asset_execution_compatibility,
            );
            if !existing_receipt.accepted {
                continue;
            }
            let receipt = admission_exec::atomic_swap(
                genesis,
                ledger,
                &pending.transaction,
                block_height,
                asset_execution_compatibility,
            );
            if !receipt.accepted {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "mempool admission blocked by stale pending `{}`: {}: {}",
                        pending.tx_id, receipt.code, receipt.message
                    ),
                ));
            }
        }
    }
    for pending in &mempool.pending_fastlane_primary {
        let existing_receipt = admission_exec::fastlane_primary(
            genesis,
            &mut without_candidate,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !existing_receipt.accepted {
            continue;
        }
        let receipt = admission_exec::fastlane_primary(
            genesis,
            ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}: {}",
                    pending.tx_id, receipt.code, receipt.message
                ),
            ));
        }
    }
    Ok(())
}

/// Preserve finality admission's reconciliation of committed, out-of-order
/// and stale entries. Skip the durable prune when it would make no change.
pub fn prepare_finality_admission(data_dir: &Path) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    let lease = store.transactional_store_lease()?;
    let pending = admission_snapshot(&store)?;
    if pending.is_empty() {
        return Ok(());
    }
    let sorted = pending.sorted.get_or_init(|| {
        let mut copy = (*pending.state).clone();
        !sort_mempool_families_by_sender_sequence(&mut copy)
    });
    let genesis = store.read_genesis()?;
    let base = admission_base_ledger(&store)?;
    let bridge_governance = store.read_governance()?;
    let execution = PendingExecution {
        genesis: &genesis,
        block_height: next_block_height_from_chain_tip(&store, &genesis)?,
        compatibility: asset_execution_compatibility_from_store(&store, &bridge_governance)?,
        orchard_balances: &pending_asset_orchard_balances(&store, &pending)?,
    };
    let tx_store = if store.transactional_storage_active()? {
        lease.as_deref()
    } else {
        None
    };
    use crate::admission_snapshot::ReceiptVersion;
    let version = match tx_store {
        Some(store) => ReceiptVersion::Transactional(Box::new(store.meta()?)),
        None => ReceiptVersion::Legacy(Box::new(store.admission_receipt_files()?)),
    };
    let mut checked = pending
        .checked_receipts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let previously_checked = checked
        .as_ref()
        .is_some_and(|old| old.same_version(&version));
    let mut committed = false;
    if !previously_checked {
        let mut legacy = None;
        for id in &pending.ids {
            if is_tx_committed(&store, tx_store, &mut legacy, id)? {
                committed = true;
                break;
            }
        }
        if !committed {
            *checked = Some(version);
        }
    }
    drop(checked);
    if !sorted
        || committed
        || pending
            .checkpoint(&base, &execution, PendingStage::Offers)
            .is_err()
    {
        prune_unexecutable_mempool_entries(data_dir)?;
    }
    Ok(())
}

pub fn mempool_state(options: NodeOptions) -> io::Result<MempoolState> {
    let store = NodeStore::new(options.data_dir);
    store.read_mempool()
}

/// Remove terminal entries and entries that cannot fit an empty block on restart.
///
/// A non-proposer may have admitted a transaction before another proposer
/// commits the same transaction. Consensus commit is authoritative; retaining
/// that local entry would permanently block the sender sequence after restart.
pub fn reconcile_terminal_mempool_entries(data_dir: &Path) -> io::Result<usize> {
    let store = NodeStore::new(data_dir);
    let mut pool = store.read_mempool()?;
    let pending = mempool_state_tx_ids(&pool);
    if pending.is_empty() {
        return Ok(0);
    }
    let terminal: BTreeSet<String> = store
        .read_receipts()?
        .into_iter()
        .map(|receipt| receipt.tx_id)
        .filter(|id| !id.is_empty() && pending.contains(id))
        .collect();
    let unfit = retain_fitting_entries(
        &mut pool,
        &store.read_genesis()?,
        &admission_base_ledger(&store)?,
        &terminal,
    );
    if terminal.is_empty() && unfit.is_empty() {
        return Ok(0);
    }
    let count = store.retain_mempool_tx_ids(|id| !terminal.contains(id) && !unfit.contains(id))?;
    for id in unfit {
        eprintln!("mempool removed {id}: exceeds_block_limits");
    }
    Ok(count)
}

pub fn verify_mempool(options: NodeOptions) -> io::Result<MempoolVerificationReport> {
    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = read_fastpay_ledger(&store)?;
    let shielded = store.read_shielded()?;
    let mempool = store.read_mempool()?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    verify_mempool_state(
        &genesis,
        &ledger,
        &shielded,
        &mempool,
        block_height,
        asset_execution_compatibility,
    )
}

pub(super) fn verify_mempool_state(
    genesis: &Genesis,
    ledger: &LedgerState,
    shielded: &ShieldedState,
    mempool: &MempoolState,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
) -> io::Result<MempoolVerificationReport> {
    verify_mempool_with_prefix(
        genesis,
        ledger,
        shielded,
        mempool,
        block_height,
        asset_execution_compatibility,
        VerifiedPrefix::None,
    )
}

#[derive(PartialEq, Eq)]
enum VerifiedPrefix {
    None,
    ThroughAtomicSwaps,
}

// Admission can supply the exact ledger after the candidate swap. All ID,
// sequence, total and supply checks and all later families still run here.
fn verify_mempool_with_prefix(
    genesis: &Genesis,
    ledger: &LedgerState,
    shielded: &ShieldedState,
    mempool: &MempoolState,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    prefix: VerifiedPrefix,
) -> io::Result<MempoolVerificationReport> {
    enforce_mempool_state_limits(mempool)?;
    let mut dry_run_ledger = ledger.clone();
    let mut tx_ids = HashSet::<String>::new();
    let mut sender_sequences = HashSet::<(String, u64)>::new();
    let mut senders = HashSet::<String>::new();
    let mut total_amount = 0u64;
    let mut total_fee = 0u64;

    if prefix == VerifiedPrefix::None {
        for control in mempool
            .pending_asset_transactions
            .iter()
            .filter(|e| e.transaction.unsigned.uses_root_authority())
        {
            let receipt = execute_asset_transaction_with_compatibility_and_orchard(
                genesis,
                &mut dry_run_ledger,
                &control.transaction,
                block_height,
                asset_execution_compatibility,
                &[],
            );
            if !receipt.accepted {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "mempool root control {}: {}",
                        control.tx_id, receipt.message
                    ),
                ));
            }
        }
    }
    for (index, entry) in mempool.pending.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool entry {index} has empty tx id"),
            ));
        }
        let expected_tx_id = transfer_tx_id(&entry.transfer);
        if entry.tx_id != expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool entry `{}` tx id mismatch", entry.tx_id),
            ));
        }
        if !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate mempool tx id `{}`", entry.tx_id),
            ));
        }
        let sender_sequence = (
            entry.transfer.unsigned.from.clone(),
            entry.transfer.unsigned.sequence,
        );
        if !sender_sequences.insert(sender_sequence.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate mempool sender sequence `{}`:{}",
                    sender_sequence.0, sender_sequence.1
                ),
            ));
        }
        if prefix == VerifiedPrefix::None {
            let receipt = execute_transfer_with_compatibility(
                genesis,
                &mut dry_run_ledger,
                &entry.transfer,
                block_height,
                asset_execution_compatibility,
            );
            if !receipt.accepted {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "mempool entry `{}` is not executable: {}: {}",
                        entry.tx_id, receipt.code, receipt.message
                    ),
                ));
            }
        }
        senders.insert(entry.transfer.unsigned.from.clone());
        total_amount = total_amount
            .checked_add(entry.transfer.unsigned.amount)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
            })?;
        total_fee = total_fee
            .checked_add(entry.transfer.unsigned.fee)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
            })?;
    }
    for (index, entry) in mempool.pending_payment_v2.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool payment_v2 entry {index} has empty tx id"),
            ));
        }
        let expected_tx_id = payment_v2_tx_id(&entry.payment);
        if entry.tx_id != expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool payment_v2 entry `{}` tx id mismatch", entry.tx_id),
            ));
        }
        if !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate mempool tx id `{}`", entry.tx_id),
            ));
        }
        let sender_sequence = (
            entry.payment.unsigned.from.clone(),
            entry.payment.unsigned.sequence,
        );
        if !sender_sequences.insert(sender_sequence.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate mempool sender sequence `{}`:{}",
                    sender_sequence.0, sender_sequence.1
                ),
            ));
        }
        if prefix == VerifiedPrefix::None {
            let receipt = execute_payment_v2_with_compatibility(
                genesis,
                &mut dry_run_ledger,
                &entry.payment,
                block_height,
                asset_execution_compatibility,
            );
            if !receipt.accepted {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "mempool payment_v2 entry `{}` is not executable: {}: {}",
                        entry.tx_id, receipt.code, receipt.message
                    ),
                ));
            }
        }
        senders.insert(entry.payment.unsigned.from.clone());
        total_amount = total_amount
            .checked_add(entry.payment.unsigned.amount)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
            })?;
        total_fee = total_fee
            .checked_add(entry.payment.unsigned.fee)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
            })?;
    }
    for (index, entry) in mempool.pending_asset_transactions.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool asset transaction entry {index} has empty tx id"),
            ));
        }
        let expected_tx_id = asset_transaction_tx_id(&entry.transaction);
        if entry.tx_id != expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool asset transaction entry `{}` tx id mismatch",
                    entry.tx_id
                ),
            ));
        }
        if !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate mempool tx id `{}`", entry.tx_id),
            ));
        }
        let sender_sequence = (
            entry.transaction.unsigned.source.clone(),
            entry.transaction.unsigned.sequence,
        );
        let ordinary = !entry.transaction.unsigned.uses_root_authority();
        if ordinary && !sender_sequences.insert(sender_sequence.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate mempool sender sequence `{}`:{}",
                    sender_sequence.0, sender_sequence.1
                ),
            ));
        }
        if ordinary && prefix == VerifiedPrefix::None {
            let receipt = execute_asset_transaction_with_compatibility_and_orchard(
                genesis,
                &mut dry_run_ledger,
                &entry.transaction,
                block_height,
                asset_execution_compatibility,
                shielded.asset_orchard_balances(),
            );
            if !receipt.accepted {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "mempool asset transaction entry `{}` is not executable: {}: {}",
                        entry.tx_id, receipt.code, receipt.message
                    ),
                ));
            }
        }
        senders.insert(entry.transaction.unsigned.source.clone());
        total_amount = total_amount
            .checked_add(asset_transaction_amount(&entry.transaction))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
            })?;
        total_fee = total_fee
            .checked_add(entry.transaction.unsigned.fee)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
            })?;
    }
    for (index, entry) in mempool.pending_atomic_swaps.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool atomic swap entry {index} has empty tx id"),
            ));
        }
        entry
            .transaction
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let expected_tx_id = atomic_swap_transaction_tx_id(&entry.transaction);
        if entry.tx_id != expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool atomic swap entry `{}` tx id mismatch", entry.tx_id),
            ));
        }
        if !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate mempool tx id `{}`", entry.tx_id),
            ));
        }
        for leg in [
            &entry.transaction.unsigned.leg_0,
            &entry.transaction.unsigned.leg_1,
        ] {
            let sender_sequence = (leg.owner.clone(), leg.sequence);
            if !sender_sequences.insert(sender_sequence.clone()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "duplicate mempool sender sequence `{}`:{}",
                        sender_sequence.0, sender_sequence.1
                    ),
                ));
            }
            senders.insert(leg.owner.clone());
            total_amount = total_amount.checked_add(leg.amount).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
            })?;
            total_fee = total_fee.checked_add(leg.fee).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
            })?;
        }
        if prefix == VerifiedPrefix::None {
            let receipt = execute_atomic_swap_transaction_with_compatibility(
                genesis,
                &mut dry_run_ledger,
                &entry.transaction,
                block_height,
                asset_execution_compatibility,
            );
            if !receipt.accepted {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "mempool atomic swap entry `{}` is not executable: {}: {}",
                        entry.tx_id, receipt.code, receipt.message
                    ),
                ));
            }
        }
    }
    for (index, entry) in mempool.pending_fastlane_primary.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool FastLane primary entry {index} has empty tx id"),
            ));
        }
        let expected_tx_id = bytes_to_hex(
            &entry
                .transaction
                .tx_id()
                .map_err(|error| {
                    let message = match error {
                        postfiat_types::FastSwapCodecError::LengthExceeded("canonical bytes") => {
                            format!(
                                "FastLane tx id failed: {error:?} (limit {} bytes)",
                                postfiat_types::FASTSWAP_MAX_INTENT_BYTES
                            )
                        }
                        _ => format!("FastLane tx id failed: {error:?}"),
                    };
                    io::Error::new(io::ErrorKind::InvalidData, message)
                })?
                .0,
        );
        if entry.tx_id != expected_tx_id || !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool FastLane primary entry `{}` id mismatch or duplicate",
                    entry.tx_id
                ),
            ));
        }
        if asset_execution_compatibility.fee_schedule_v1_active(block_height) {
            if let Some(fee) = entry.transaction.operation.submission_fee() {
                if !sender_sequences.insert((fee.fee_payer.clone(), fee.sequence)) {
                    return Err(invalid_data("duplicate mempool sponsor sequence"));
                }
                senders.insert(fee.fee_payer.clone());
                total_fee = total_fee
                    .checked_add(fee.fee_pft)
                    .ok_or_else(|| invalid_data("mempool fee total overflow"))?;
            }
        }
        match &entry.transaction.operation {
            postfiat_types::FastLanePrimaryOperationV1::Deposit { signed } => {
                let sender_sequence = (
                    signed.deposit.source_address.clone(),
                    signed.deposit.sequence,
                );
                if !sender_sequences.insert(sender_sequence.clone()) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "duplicate mempool sender sequence `{}`:{}",
                            sender_sequence.0, sender_sequence.1
                        ),
                    ));
                }
                senders.insert(signed.deposit.source_address.clone());
                total_amount = total_amount
                    .checked_add(signed.deposit.amount_atoms)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
                    })?;
                total_fee = total_fee
                    .checked_add(signed.deposit.fee_pft)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
                    })?;
            }
            postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
                let sender_sequence = (
                    signed.deposit.source_address.clone(),
                    signed.deposit.sequence,
                );
                if !sender_sequences.insert(sender_sequence.clone()) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "duplicate mempool sender sequence `{}`:{}",
                            sender_sequence.0, sender_sequence.1
                        ),
                    ));
                }
                senders.insert(signed.deposit.source_address.clone());
                total_amount = total_amount
                    .checked_add(signed.deposit.amount_atoms)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
                    })?;
                total_fee = total_fee
                    .checked_add(signed.deposit.fee_pft)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
                    })?;
            }
            postfiat_types::FastLanePrimaryOperationV1::Redeem { signed, .. } => {
                total_amount = total_amount
                    .checked_add(signed.claim.amount_atoms)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
                    })?;
            }
            postfiat_types::FastLanePrimaryOperationV1::AnchorCheckpoint { .. } => {}
            postfiat_types::FastLanePrimaryOperationV1::Control { .. }
            | postfiat_types::FastLanePrimaryOperationV1::IssuerControl { .. } => {}
            postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. }
            | postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. }
            | postfiat_types::FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
            | postfiat_types::FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision {
                ..
            } => {}
        }
        // Block execution, not proposer selection: the fence limit refusal is
        // an admission rule, and a queued deposit at the limit must not make
        // unrelated admissions that verify the whole mempool fail.
        let receipt = execute_fastlane_primary_for_chain_with_compatibility(
            genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool FastLane primary entry `{}` is not executable: {}: {}",
                    entry.tx_id, receipt.code, receipt.message
                ),
            ));
        }
    }
    for (index, entry) in mempool.pending_escrow_transactions.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool escrow transaction entry {index} has empty tx id"),
            ));
        }
        let expected_tx_id = escrow_transaction_tx_id(&entry.transaction);
        if entry.tx_id != expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool escrow transaction entry `{}` tx id mismatch",
                    entry.tx_id
                ),
            ));
        }
        if !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate mempool tx id `{}`", entry.tx_id),
            ));
        }
        let sender_sequence = (
            entry.transaction.unsigned.source.clone(),
            entry.transaction.unsigned.sequence,
        );
        if !sender_sequences.insert(sender_sequence.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate mempool sender sequence `{}`:{}",
                    sender_sequence.0, sender_sequence.1
                ),
            ));
        }
        let receipt = execute_escrow_transaction_with_compatibility(
            genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool escrow transaction entry `{}` is not executable: {}: {}",
                    entry.tx_id, receipt.code, receipt.message
                ),
            ));
        }
        senders.insert(entry.transaction.unsigned.source.clone());
        total_amount = total_amount
            .checked_add(escrow_transaction_amount(&entry.transaction))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
            })?;
        total_fee = total_fee
            .checked_add(entry.transaction.unsigned.fee)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
            })?;
    }
    for (index, entry) in mempool.pending_nft_transactions.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool nft transaction entry {index} has empty tx id"),
            ));
        }
        let expected_tx_id = nft_transaction_tx_id(&entry.transaction);
        if entry.tx_id != expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool nft transaction entry `{}` tx id mismatch",
                    entry.tx_id
                ),
            ));
        }
        if !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate mempool tx id `{}`", entry.tx_id),
            ));
        }
        let sender_sequence = (
            entry.transaction.unsigned.source.clone(),
            entry.transaction.unsigned.sequence,
        );
        if !sender_sequences.insert(sender_sequence.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate mempool sender sequence `{}`:{}",
                    sender_sequence.0, sender_sequence.1
                ),
            ));
        }
        let receipt = execute_nft_transaction_with_compatibility(
            genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool nft transaction entry `{}` is not executable: {}: {}",
                    entry.tx_id, receipt.code, receipt.message
                ),
            ));
        }
        senders.insert(entry.transaction.unsigned.source.clone());
        total_fee = total_fee
            .checked_add(entry.transaction.unsigned.fee)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
            })?;
    }
    for (index, entry) in mempool.pending_offer_transactions.iter().enumerate() {
        if entry.tx_id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("mempool offer transaction entry {index} has empty tx id"),
            ));
        }
        let expected_tx_id = offer_transaction_tx_id(&entry.transaction);
        if entry.tx_id != expected_tx_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool offer transaction entry `{}` tx id mismatch",
                    entry.tx_id
                ),
            ));
        }
        if !tx_ids.insert(entry.tx_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate mempool tx id `{}`", entry.tx_id),
            ));
        }
        let sender_sequence = (
            entry.transaction.unsigned.source.clone(),
            entry.transaction.unsigned.sequence,
        );
        if !sender_sequences.insert(sender_sequence.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate mempool sender sequence `{}`:{}",
                    sender_sequence.0, sender_sequence.1
                ),
            ));
        }
        let receipt = execute_offer_transaction_with_compatibility(
            genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool offer transaction entry `{}` is not executable: {}: {}",
                    entry.tx_id, receipt.code, receipt.message
                ),
            ));
        }
        senders.insert(entry.transaction.unsigned.source.clone());
        total_amount = total_amount
            .checked_add(offer_transaction_amount(&entry.transaction))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool amount total overflow")
            })?;
        total_fee = total_fee
            .checked_add(entry.transaction.unsigned.fee)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "mempool fee total overflow")
            })?;
    }

    verify_global_issued_asset_supply_caps(&dry_run_ledger, shielded)?;

    Ok(MempoolVerificationReport {
        verified: true,
        pending_count: mempool.len(),
        sender_count: senders.len(),
        total_amount,
        total_fee,
        latest_tx_id: mempool_latest_tx_id(mempool),
    })
}

#[cfg(test)]
pub(super) fn enforce_mempool_admission_limits(
    mempool: &MempoolState,
    sender: &str,
) -> io::Result<()> {
    match mempool_admission_limit_refusal(mempool, sender) {
        Some((kind, _, message)) => Err(io::Error::new(kind, message)),
        None => Ok(()),
    }
}

/// The refusal `enforce_mempool_admission_limits` returns, with a code: the
/// mempool full (`mempool_full`), the sender in a pending atomic swap
/// (`mempool_sender_in_pending_atomic_swap`) or at its pending limit
/// (`mempool_sender_pending_limit`). The export quote reports it before
/// signing.
#[cfg(test)]
pub(super) fn mempool_admission_limit_refusal(
    mempool: &MempoolState,
    sender: &str,
) -> Option<(io::ErrorKind, &'static str, String)> {
    admission_limit_refusal(
        mempool.ordinary_count(),
        sender,
        mempool_pending_count_for_sender(mempool, sender),
        mempool.pending_atomic_swaps.iter().any(|entry| {
            entry.transaction.unsigned.leg_0.owner == sender
                || entry.transaction.unsigned.leg_1.owner == sender
        }),
    )
}

pub(super) fn admission_limit_refusal(
    count: usize,
    sender: &str,
    sender_pending: u64,
    in_swap: bool,
) -> Option<(io::ErrorKind, &'static str, String)> {
    if count >= MAX_MEMPOOL_PENDING_TRANSACTIONS {
        return Some((
            io::ErrorKind::InvalidInput,
            "mempool_full",
            format!("mempool pending limit reached: {MAX_MEMPOOL_PENDING_TRANSACTIONS}"),
        ));
    }
    if in_swap {
        return Some((
            io::ErrorKind::AlreadyExists,
            "mempool_sender_in_pending_atomic_swap",
            format!("sender `{sender}` already participates in a pending atomic swap"),
        ));
    }
    if sender_pending >= MAX_MEMPOOL_PENDING_PER_SENDER as u64 {
        return Some((
            io::ErrorKind::InvalidInput,
            "mempool_sender_pending_limit",
            format!(
                "mempool sender pending limit reached for `{sender}`: {MAX_MEMPOOL_PENDING_PER_SENDER}"
            ),
        ));
    }
    None
}

pub(super) fn enforce_mempool_state_limits(mempool: &MempoolState) -> io::Result<()> {
    check_pending_limits(
        mempool,
        postfiat_types::root_accounts::MAX_PENDING_ROOT_CONTROLS,
    )
}

fn check_pending_limits(mempool: &MempoolState, control_limit: usize) -> io::Result<()> {
    let business = mempool
        .pending_asset_transactions
        .iter()
        .filter(|e| {
            e.transaction.unsigned.uses_root_authority()
                && !e.transaction.unsigned.operation.is_key_edit()
        })
        .count();
    if business > postfiat_types::root_accounts::MAX_PENDING_ROOT_CONTROLS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "pending root business queue full",
        ));
    }
    let mut control_senders = HashSet::new();
    for e in mempool
        .pending_asset_transactions
        .iter()
        .filter(|e| e.transaction.unsigned.operation.is_key_edit())
    {
        if !control_senders.insert(&e.transaction.unsigned.source) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "multiple pending root controls for one account",
            ));
        }
    }
    if control_senders.len() > control_limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "root control queue full",
        ));
    }
    if mempool.len() - control_senders.len() > MAX_MEMPOOL_PENDING_TRANSACTIONS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "mempool pending count {} exceeds limit {}",
                mempool.len(),
                MAX_MEMPOOL_PENDING_TRANSACTIONS
            ),
        ));
    }
    let mut by_sender = HashMap::<String, usize>::new();
    for entry in &mempool.pending {
        let count = by_sender
            .entry(entry.transfer.unsigned.from.clone())
            .and_modify(|count| *count += 1)
            .or_insert(1);
        if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool sender `{}` pending count {} exceeds limit {}",
                    entry.transfer.unsigned.from, *count, MAX_MEMPOOL_PENDING_PER_SENDER
                ),
            ));
        }
    }
    for entry in &mempool.pending_payment_v2 {
        let count = by_sender
            .entry(entry.payment.unsigned.from.clone())
            .and_modify(|count| *count += 1)
            .or_insert(1);
        if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool sender `{}` pending count {} exceeds limit {}",
                    entry.payment.unsigned.from, *count, MAX_MEMPOOL_PENDING_PER_SENDER
                ),
            ));
        }
    }
    for entry in &mempool.pending_asset_transactions {
        if entry.transaction.unsigned.operation.is_key_edit() {
            continue;
        }
        let count = by_sender
            .entry(entry.transaction.unsigned.source.clone())
            .and_modify(|count| *count += 1)
            .or_insert(1);
        if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool sender `{}` pending count {} exceeds limit {}",
                    entry.transaction.unsigned.source, *count, MAX_MEMPOOL_PENDING_PER_SENDER
                ),
            ));
        }
    }
    for entry in &mempool.pending_atomic_swaps {
        for owner in [
            &entry.transaction.unsigned.leg_0.owner,
            &entry.transaction.unsigned.leg_1.owner,
        ] {
            let count = by_sender
                .entry(owner.clone())
                .and_modify(|count| *count += 1)
                .or_insert(1);
            if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "mempool sender `{owner}` pending count {} exceeds limit {}",
                        *count, MAX_MEMPOOL_PENDING_PER_SENDER
                    ),
                ));
            }
        }
    }
    for entry in &mempool.pending_fastlane_primary {
        let source_address = match &entry.transaction.operation {
            postfiat_types::FastLanePrimaryOperationV1::Deposit { signed } => {
                Some(&signed.deposit.source_address)
            }
            postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
                Some(&signed.deposit.source_address)
            }
            _ => None,
        };
        if let Some(source_address) = source_address {
            let count = by_sender
                .entry(source_address.clone())
                .and_modify(|count| *count += 1)
                .or_insert(1);
            if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "mempool sender `{}` pending count {} exceeds limit {}",
                        source_address, *count, MAX_MEMPOOL_PENDING_PER_SENDER
                    ),
                ));
            }
        }
    }
    for entry in &mempool.pending_escrow_transactions {
        let count = by_sender
            .entry(entry.transaction.unsigned.source.clone())
            .and_modify(|count| *count += 1)
            .or_insert(1);
        if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool sender `{}` pending count {} exceeds limit {}",
                    entry.transaction.unsigned.source, *count, MAX_MEMPOOL_PENDING_PER_SENDER
                ),
            ));
        }
    }
    for entry in &mempool.pending_nft_transactions {
        let count = by_sender
            .entry(entry.transaction.unsigned.source.clone())
            .and_modify(|count| *count += 1)
            .or_insert(1);
        if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool sender `{}` pending count {} exceeds limit {}",
                    entry.transaction.unsigned.source, *count, MAX_MEMPOOL_PENDING_PER_SENDER
                ),
            ));
        }
    }
    for entry in &mempool.pending_offer_transactions {
        let count = by_sender
            .entry(entry.transaction.unsigned.source.clone())
            .and_modify(|count| *count += 1)
            .or_insert(1);
        if *count > MAX_MEMPOOL_PENDING_PER_SENDER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "mempool sender `{}` pending count {} exceeds limit {}",
                    entry.transaction.unsigned.source, *count, MAX_MEMPOOL_PENDING_PER_SENDER
                ),
            ));
        }
    }
    Ok(())
}

/// The id of the pending transaction that verification and batch selection
/// process last: the tail entry of the last non-empty family in execution
/// order (transfers, payments_v2, asset, atomic swap, FastLane primary,
/// escrow, NFT, offer). It is a position in that order, not a wall-clock
/// admission time: families keep no common arrival order.
fn mempool_latest_tx_id(mempool: &MempoolState) -> String {
    latest_tx_id_in_execution_order(MempoolFamilyTails {
        transfers: mempool.pending.last().map(|entry| entry.tx_id.as_str()),
        payments_v2: mempool
            .pending_payment_v2
            .last()
            .map(|entry| entry.tx_id.as_str()),
        asset: mempool
            .pending_asset_transactions
            .last()
            .map(|entry| entry.tx_id.as_str()),
        atomic_swap: mempool
            .pending_atomic_swaps
            .last()
            .map(|entry| entry.tx_id.as_str()),
        fastlane_primary: mempool
            .pending_fastlane_primary
            .last()
            .map(|entry| entry.tx_id.as_str()),
        escrow: mempool
            .pending_escrow_transactions
            .last()
            .map(|entry| entry.tx_id.as_str()),
        nft: mempool
            .pending_nft_transactions
            .last()
            .map(|entry| entry.tx_id.as_str()),
        offer: mempool
            .pending_offer_transactions
            .last()
            .map(|entry| entry.tx_id.as_str()),
    })
    .map(str::to_string)
    .unwrap_or_default()
}

/// Tail transaction ids per pending family, named by family.
#[derive(Default)]
struct MempoolFamilyTails<'a> {
    transfers: Option<&'a str>,
    payments_v2: Option<&'a str>,
    asset: Option<&'a str>,
    atomic_swap: Option<&'a str>,
    fastlane_primary: Option<&'a str>,
    escrow: Option<&'a str>,
    nft: Option<&'a str>,
    offer: Option<&'a str>,
}

/// The last tail in execution order. (MPL-02: atomic swaps were consulted
/// after FastLane primary transactions although verification and selection
/// process FastLane after atomic swaps, so a pool holding one of each
/// reported the swap.)
fn latest_tx_id_in_execution_order(tails: MempoolFamilyTails<'_>) -> Option<&str> {
    [
        tails.offer,
        tails.nft,
        tails.escrow,
        tails.fastlane_primary,
        tails.atomic_swap,
        tails.asset,
        tails.payments_v2,
        tails.transfers,
    ]
    .into_iter()
    .flatten()
    .next()
}

pub(crate) fn asset_transaction_amount(transaction: &SignedAssetTransaction) -> u64 {
    match &transaction.unsigned.operation {
        AssetTransactionOperation::IssuedPayment(operation) => operation.amount,
        AssetTransactionOperation::IssuedPaymentV2(operation) => operation.amount,
        AssetTransactionOperation::AssetBurn(operation) => operation.amount,
        AssetTransactionOperation::AssetClawback(operation) => operation.amount,
        AssetTransactionOperation::ExternalLaneReleaseV1(operation) => operation.amount_atoms,
        _ => 0,
    }
}

fn escrow_transaction_amount(transaction: &SignedEscrowTransaction) -> u64 {
    match &transaction.unsigned.operation {
        EscrowTransactionOperation::EscrowCreate(operation) => operation.amount,
        _ => 0,
    }
}

fn offer_transaction_amount(transaction: &SignedOfferTransaction) -> u64 {
    match &transaction.unsigned.operation {
        OfferTransactionOperation::OfferCreate(operation) => operation.taker_gets_amount,
        _ => 0,
    }
}

/// Serialized size of `value` when pretty-printed inside a `TransactionBatch`
/// array field and then embedded as an escaped JSON string inside a transport
/// envelope.
fn escaped_json_entry_bytes<T: serde::Serialize>(value: &T) -> io::Result<usize> {
    let pretty = serde_json::to_string_pretty(value).map_err(invalid_data)?;
    let newlines = pretty.bytes().filter(|&b| b == b'\n').count();
    let escaped_pretty = serde_json::to_string(&pretty).map_err(invalid_data)?;
    // Each line of `pretty` receives 4 spaces of indentation inside a
    // pretty-printed `TransactionBatch` array, plus `,\n` (3 escaped bytes).
    let indent_bytes = newlines.saturating_add(1).saturating_mul(4);
    Ok(escaped_pretty
        .len()
        .saturating_add(indent_bytes)
        .saturating_add(3))
}

struct ByteCountWriter(usize);

impl io::Write for ByteCountWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Exact compact JSON serialized byte size of `value` (matching
/// `serde_json::to_vec(value)?.len()` without allocating a buffer).
fn compact_json_bytes<T: serde::Serialize>(value: &T) -> io::Result<usize> {
    let mut writer = ByteCountWriter(0);
    serde_json::to_writer(&mut writer, value).map_err(invalid_data)?;
    Ok(writer.0)
}

#[derive(Clone, Copy)]
enum BatchPayloadFamily {
    Transfer = 0,
    PaymentV2 = 1,
    Asset = 2,
    AtomicSwap = 3,
    FastLanePrimary = 4,
    Escrow = 5,
    Nft = 6,
    Offer = 7,
}

/// Tracks the exact compact JSON payload byte length enforced by
/// `postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES` across all 8 batch payload
/// tuple variants.
struct CompactBatchPayloadTracker {
    domain_header_bytes: usize,
    entries_bytes: usize,
    family_counts: [usize; 8],
}

impl CompactBatchPayloadTracker {
    fn new(domain: &MempoolBatchDomain) -> io::Result<Self> {
        let domain_header_bytes = compact_json_bytes(&(
            domain.chain_id.as_str(),
            domain.genesis_hash.as_str(),
            domain.protocol_version,
        ))?;
        Ok(Self {
            domain_header_bytes,
            entries_bytes: 0,
            family_counts: [0; 8],
        })
    }

    fn tuple_array_count(counts: &[usize; 8]) -> usize {
        if counts[BatchPayloadFamily::FastLanePrimary as usize] > 0 {
            8
        } else if counts[BatchPayloadFamily::AtomicSwap as usize] > 0 {
            7
        } else if counts[BatchPayloadFamily::Offer as usize] > 0 {
            6
        } else if counts[BatchPayloadFamily::Nft as usize] > 0 {
            5
        } else if counts[BatchPayloadFamily::Escrow as usize] > 0 {
            4
        } else if counts[BatchPayloadFamily::Asset as usize] > 0 {
            3
        } else if counts[BatchPayloadFamily::PaymentV2 as usize] > 0 {
            2
        } else {
            1
        }
    }

    fn projected_bytes(&self, family: BatchPayloadFamily, entry_bytes: usize) -> usize {
        let idx = family as usize;
        let mut next_counts = self.family_counts;
        next_counts[idx] = next_counts[idx].saturating_add(1);
        let extra_entry_bytes = if self.family_counts[idx] == 0 {
            entry_bytes
        } else {
            entry_bytes.saturating_add(1)
        };
        self.domain_header_bytes
            .saturating_add(Self::tuple_array_count(&next_counts).saturating_mul(3))
            .saturating_add(self.entries_bytes)
            .saturating_add(extra_entry_bytes)
    }

    fn record(&mut self, family: BatchPayloadFamily, entry_bytes: usize) {
        let idx = family as usize;
        let extra_entry_bytes = if self.family_counts[idx] == 0 {
            entry_bytes
        } else {
            entry_bytes.saturating_add(1)
        };
        self.family_counts[idx] = self.family_counts[idx].saturating_add(1);
        self.entries_bytes = self.entries_bytes.saturating_add(extra_entry_bytes);
    }
}

fn candidate_batch_entry_bytes<T: serde::Serialize>(
    value: &T,
    max_batch_bytes: Option<usize>,
) -> io::Result<(usize, usize)> {
    let escaped_bytes = if max_batch_bytes.is_some() {
        escaped_json_entry_bytes(value)?
    } else {
        0
    };
    let compact_bytes = compact_json_bytes(value)?;
    Ok((escaped_bytes, compact_bytes))
}

fn exceeds_batch_byte_caps(
    selected_count: usize,
    used_bytes: usize,
    tx_escaped_bytes: usize,
    max_batch_bytes: Option<usize>,
    compact_payload: &CompactBatchPayloadTracker,
    family: BatchPayloadFamily,
    tx_compact_bytes: usize,
) -> bool {
    if selected_count == 0 {
        return false;
    }
    let exceeds_escaped =
        max_batch_bytes.is_some_and(|limit| used_bytes.saturating_add(tx_escaped_bytes) > limit);
    let exceeds_compact = compact_payload.projected_bytes(family, tx_compact_bytes)
        > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES;
    exceeds_escaped || exceeds_compact
}

/// Stable-sorts entries belonging to the same sender by ascending sequence
/// within the indices already occupied by that sender, preserving cross-sender
/// arrival positions and leaving unkeyed entries in place. Returns `true` if
/// any entry moved.
fn sort_same_sender_entries_by_sequence<T, F>(entries: &mut [T], sender_sequence: F) -> bool
where
    F: Fn(&T) -> Option<(&str, u64)>,
{
    if entries.len() < 2 {
        return false;
    }
    let mut positions_by_sender: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if let Some((sender, _)) = sender_sequence(entry) {
            positions_by_sender
                .entry(sender.to_string())
                .or_default()
                .push(index);
        }
    }
    let mut reordered = false;
    for positions in positions_by_sender.into_values() {
        if positions.len() < 2 {
            continue;
        }
        let already_sorted = positions.windows(2).all(|pair| {
            let left_seq = sender_sequence(&entries[pair[0]]).map(|(_, seq)| seq);
            let right_seq = sender_sequence(&entries[pair[1]]).map(|(_, seq)| seq);
            left_seq <= right_seq
        });
        if already_sorted {
            continue;
        }
        reordered = true;
        let mut order: Vec<usize> = (0..positions.len()).collect();
        order.sort_by_key(|&slot| {
            let seq = sender_sequence(&entries[positions[slot]]).map_or(0, |(_, seq)| seq);
            (seq, slot)
        });
        let mut visited = vec![false; positions.len()];
        for start in 0..positions.len() {
            if visited[start] || order[start] == start {
                visited[start] = true;
                continue;
            }
            let mut current = start;
            while !visited[current] {
                visited[current] = true;
                let next = order[current];
                if !visited[next] {
                    entries.swap(positions[current], positions[next]);
                }
                current = next;
            }
        }
    }
    reordered
}

fn fastlane_primary_sender_sequence(
    entry: &postfiat_types::MempoolFastLanePrimaryEntry,
) -> Option<(&str, u64)> {
    match &entry.transaction.operation {
        postfiat_types::FastLanePrimaryOperationV1::Deposit { signed } => Some((
            signed.deposit.source_address.as_str(),
            signed.deposit.sequence,
        )),
        postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } => Some((
            signed.deposit.source_address.as_str(),
            signed.deposit.sequence,
        )),
        op => op
            .submission_fee()
            .map(|f| (f.fee_payer.as_str(), f.sequence)),
    }
}

fn sort_atomic_swap_entries_by_owner_sequence(
    entries: &mut Vec<postfiat_types::MempoolAtomicSwapEntry>,
) -> bool {
    let n = entries.len();
    if n < 2 {
        return false;
    }
    let mut by_owner: HashMap<&str, Vec<(usize, u64)>> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let leg_0 = &entry.transaction.unsigned.leg_0;
        let leg_1 = &entry.transaction.unsigned.leg_1;
        by_owner
            .entry(leg_0.owner.as_str())
            .or_default()
            .push((index, leg_0.sequence));
        if leg_1.owner != leg_0.owner {
            by_owner
                .entry(leg_1.owner.as_str())
                .or_default()
                .push((index, leg_1.sequence));
        }
    }
    let mut has_out_of_order = false;
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indegree: Vec<usize> = vec![0; n];
    for items in by_owner.values() {
        if items.len() < 2 {
            continue;
        }
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let (idx_i, seq_i) = items[i];
                let (idx_j, seq_j) = items[j];
                if seq_i < seq_j {
                    outgoing[idx_i].push(idx_j);
                    indegree[idx_j] += 1;
                } else if seq_j < seq_i {
                    has_out_of_order = true;
                    outgoing[idx_j].push(idx_i);
                    indegree[idx_i] += 1;
                }
            }
        }
    }
    if !has_out_of_order {
        return false;
    }
    let mut ready = std::collections::BinaryHeap::new();
    for (index, &deg) in indegree.iter().enumerate() {
        if deg == 0 {
            ready.push(std::cmp::Reverse(index));
        }
    }
    let mut ordered_indices = Vec::with_capacity(n);
    let mut placed = vec![false; n];
    while let Some(std::cmp::Reverse(index)) = ready.pop() {
        if placed[index] {
            continue;
        }
        placed[index] = true;
        ordered_indices.push(index);
        for &next in &outgoing[index] {
            indegree[next] = indegree[next].saturating_sub(1);
            if indegree[next] == 0 {
                ready.push(std::cmp::Reverse(next));
            }
        }
    }
    for (index, &was_placed) in placed.iter().enumerate() {
        if !was_placed {
            ordered_indices.push(index);
        }
    }
    if ordered_indices
        .iter()
        .enumerate()
        .all(|(pos, &idx)| pos == idx)
    {
        return false;
    }
    let mut slots: Vec<Option<postfiat_types::MempoolAtomicSwapEntry>> =
        entries.drain(..).map(Some).collect();
    for index in ordered_indices {
        if let Some(entry) = slots[index].take() {
            entries.push(entry);
        }
    }
    true
}

fn sort_mempool_families_by_sender_sequence(mempool: &mut MempoolState) -> bool {
    let mut reordered = false;
    reordered |= sort_same_sender_entries_by_sequence(&mut mempool.pending, |entry| {
        Some((
            entry.transfer.unsigned.from.as_str(),
            entry.transfer.unsigned.sequence,
        ))
    });
    reordered |= sort_same_sender_entries_by_sequence(&mut mempool.pending_payment_v2, |entry| {
        Some((
            entry.payment.unsigned.from.as_str(),
            entry.payment.unsigned.sequence,
        ))
    });
    reordered |=
        sort_same_sender_entries_by_sequence(&mut mempool.pending_asset_transactions, |entry| {
            Some((
                entry.transaction.unsigned.source.as_str(),
                entry.transaction.unsigned.sequence,
            ))
        });
    reordered |= sort_atomic_swap_entries_by_owner_sequence(&mut mempool.pending_atomic_swaps);
    reordered |= sort_same_sender_entries_by_sequence(
        &mut mempool.pending_fastlane_primary,
        fastlane_primary_sender_sequence,
    );
    reordered |=
        sort_same_sender_entries_by_sequence(&mut mempool.pending_escrow_transactions, |entry| {
            Some((
                entry.transaction.unsigned.source.as_str(),
                entry.transaction.unsigned.sequence,
            ))
        });
    reordered |=
        sort_same_sender_entries_by_sequence(&mut mempool.pending_nft_transactions, |entry| {
            Some((
                entry.transaction.unsigned.source.as_str(),
                entry.transaction.unsigned.sequence,
            ))
        });
    reordered |=
        sort_same_sender_entries_by_sequence(&mut mempool.pending_offer_transactions, |entry| {
            Some((
                entry.transaction.unsigned.source.as_str(),
                entry.transaction.unsigned.sequence,
            ))
        });
    reordered
}

/// Runs after a FastLane primary admission reads its form height (`None` on
/// a chain that cannot switch).
#[cfg(test)]
type AdmissionHeightHook = Option<Box<dyn FnMut(Option<u64>)>>;
#[cfg(test)]
std::thread_local! { pub(super) static ADMISSION_HEIGHT_READ: std::cell::RefCell<AdmissionHeightHook> = const { std::cell::RefCell::new(None) }; }

#[cfg(test)]
std::thread_local! { pub(super) static RECEIPT_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn is_tx_committed(
    store: &NodeStore,
    transactional: Option<&postfiat_storage::TransactionalStore>,
    legacy_ids: &mut Option<HashSet<String>>,
    tx_id: &str,
) -> io::Result<bool> {
    #[cfg(test)]
    RECEIPT_LOOKUPS.with(|n| n.set(n.get() + 1));
    if tx_id.is_empty() {
        return Ok(false);
    }
    if let Some(tx_store) = transactional {
        return Ok(!tx_store.receipts_for_tx_id(tx_id)?.is_empty());
    }
    let committed_ids = match legacy_ids {
        Some(ids) => ids,
        None => {
            let receipts = match store.read_receipts() {
                Ok(receipts) => receipts,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    match store.read_chain_tip() {
                        Ok(tip) if tip.receipt_count == 0 => Vec::new(),
                        Err(tip_err) if tip_err.kind() == io::ErrorKind::NotFound => Vec::new(),
                        _ => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            };
            let ids = receipts
                .into_iter()
                .map(|receipt| receipt.tx_id)
                .filter(|id| !id.is_empty())
                .collect();
            legacy_ids.insert(ids)
        }
    };
    Ok(committed_ids.contains(tx_id))
}

/// Drops pending mempool entries that cannot execute on top of the current
/// ledger (committed, stale-sequence, or conflicting entries) while keeping
/// subsequent valid entries in canonical order. Runs under the mempool
/// mutation lock so concurrent admissions are never lost.
pub fn prune_unexecutable_mempool_entries(data_dir: &Path) -> io::Result<usize> {
    let store = NodeStore::new(data_dir);
    if store.read_mempool()?.is_empty() {
        return Ok(0);
    }
    // Always acquire the transactional redb lease before `.mempool.mutation.lock`
    // to preserve one global lock order across validator-loop and rpc-serve.
    let transactional_lease = store.transactional_store_lease()?;
    let _lock = store.lock_mempool_mutation()?;
    let mut mempool = store.read_mempool()?;
    if mempool.is_empty() {
        return Ok(0);
    }
    let transactional = if store.transactional_storage_active()? {
        transactional_lease.as_deref()
    } else {
        None
    };
    let mut legacy_committed = None;
    let genesis = store.read_genesis()?;
    let mut dry_run_ledger = admission_base_ledger(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    let before = mempool.len();
    let mut unfit = BTreeSet::new();
    let domain = mempool_batch_domain(&genesis);
    let reordered = sort_mempool_families_by_sender_sequence(&mut mempool);

    let (controls, ordinary) = std::mem::take(&mut mempool.pending_asset_transactions)
        .into_iter()
        .partition::<Vec<_>, _>(|e| e.transaction.unsigned.uses_root_authority());
    mempool.pending_asset_transactions = ordinary;
    let mut kept_controls = Vec::new();
    let mut owners = std::collections::BTreeSet::new();
    for entry in controls {
        let edit = entry.transaction.unsigned.operation.is_key_edit();
        if edit && owners.contains(&entry.transaction.unsigned.source) {
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        if edit {
            let tx = &entry.transaction.unsigned;
            let eligible = dry_run_ledger
                .account(&tx.source)
                .is_some_and(|a| tx.operation.can_use_prepaid_edit(a));
            if fits_block(
                &domain,
                &singleton!(asset_transactions, entry.transaction),
                eligible,
            )
            .is_err()
            {
                unfit.insert(entry.tx_id);
                continue;
            }
        }
        if execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
            &[],
        )
        .accepted
        {
            if edit {
                owners.insert(entry.transaction.unsigned.source.clone());
            }
            kept_controls.push(entry);
        }
    }
    let mut kept_pending = Vec::with_capacity(mempool.pending.len());
    for entry in std::mem::take(&mut mempool.pending) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let receipt = execute_transfer_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transfer,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            kept_pending.push(entry);
        }
    }
    mempool.pending = kept_pending;

    let mut kept_payment_v2 = Vec::with_capacity(mempool.pending_payment_v2.len());
    for entry in std::mem::take(&mut mempool.pending_payment_v2) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let receipt = execute_payment_v2_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.payment,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            kept_payment_v2.push(entry);
        }
    }
    mempool.pending_payment_v2 = kept_payment_v2;

    let mut kept_asset = Vec::with_capacity(mempool.pending_asset_transactions.len());
    for entry in std::mem::take(&mut mempool.pending_asset_transactions) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let receipt = execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
            &orchard_balances,
        );
        if receipt.accepted {
            kept_asset.push(entry);
        }
    }
    kept_controls.append(&mut kept_asset);
    mempool.pending_asset_transactions = kept_controls;

    let mut kept_atomic = Vec::with_capacity(mempool.pending_atomic_swaps.len());
    for entry in std::mem::take(&mut mempool.pending_atomic_swaps) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        if !asset_execution_compatibility.atomic_swap_active(block_height) {
            kept_atomic.push(entry);
            continue;
        }
        let receipt = execute_atomic_swap_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            kept_atomic.push(entry);
        }
    }
    mempool.pending_atomic_swaps = kept_atomic;

    let mut kept_fastlane = Vec::with_capacity(mempool.pending_fastlane_primary.len());
    for entry in std::mem::take(&mut mempool.pending_fastlane_primary) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let receipt = owned_deposit_fence_limit_refusal(&dry_run_ledger, &entry.transaction)
            .unwrap_or_else(|| {
                execute_fastlane_primary_for_chain_with_compatibility(
                    &genesis,
                    &mut dry_run_ledger,
                    &entry.transaction,
                    block_height,
                    asset_execution_compatibility,
                )
            });
        if receipt.accepted {
            kept_fastlane.push(entry);
        }
    }
    mempool.pending_fastlane_primary = kept_fastlane;

    let mut kept_escrow = Vec::with_capacity(mempool.pending_escrow_transactions.len());
    for entry in std::mem::take(&mut mempool.pending_escrow_transactions) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let receipt = execute_escrow_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            kept_escrow.push(entry);
        }
    }
    mempool.pending_escrow_transactions = kept_escrow;

    let mut kept_nft = Vec::with_capacity(mempool.pending_nft_transactions.len());
    for entry in std::mem::take(&mut mempool.pending_nft_transactions) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let receipt = execute_nft_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            kept_nft.push(entry);
        }
    }
    mempool.pending_nft_transactions = kept_nft;

    let mut kept_offer = Vec::with_capacity(mempool.pending_offer_transactions.len());
    for entry in std::mem::take(&mut mempool.pending_offer_transactions) {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let receipt = execute_offer_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            kept_offer.push(entry);
        }
    }
    mempool.pending_offer_transactions = kept_offer;
    drop(transactional_lease);

    let removed = before.saturating_sub(mempool.len());
    if removed > 0 || reordered {
        store.write_mempool_unlocked(&mempool)?;
    }
    for id in unfit {
        eprintln!("mempool removed {id}: exceeds_block_limits");
    }
    Ok(removed)
}

pub fn create_mempool_batch(options: MempoolBatchOptions) -> io::Result<TransactionBatch> {
    create_mempool_batch_with_max_bytes(options, None)
}

pub fn create_mempool_batch_with_max_bytes(
    options: MempoolBatchOptions,
    max_batch_bytes: Option<usize>,
) -> io::Result<TransactionBatch> {
    create_mempool_batch_with_max_bytes_inner(options, max_batch_bytes, true, Retry::Search)
}

pub fn create_mempool_batch_with_max_bytes_retaining_pending(
    options: MempoolBatchOptions,
    max_batch_bytes: Option<usize>,
) -> io::Result<TransactionBatch> {
    create_mempool_batch_for_round(options, max_batch_bytes, true)
}

pub fn create_mempool_batch_for_round(
    options: MempoolBatchOptions,
    max_batch_bytes: Option<usize>,
    first_attempt: bool,
) -> io::Result<TransactionBatch> {
    use Retry::{Half, Search};
    let retry = if first_attempt { Search } else { Half };
    create_mempool_batch_with_max_bytes_inner(options, max_batch_bytes, false, retry)
}

#[derive(Clone, Copy)]
enum Retry {
    Search,
    Fallback(usize),
    Half,
}

impl Retry {
    fn half(&self, count: usize) -> usize {
        match *self {
            Self::Fallback(n) if n < count => n,
            _ => count / 2,
        }
    }
}

fn has_root_signature(batch: &TransactionBatch) -> bool {
    use postfiat_types::{
        root_accounts::{EVERYDAY, ROOT},
        FastLanePrimaryOperationV1 as Lane,
    };
    batch.asset_transactions.iter().any(|tx| tx.unsigned.uses_root_authority() ||
        matches!(&tx.unsigned.operation, postfiat_types::AssetTransactionOperation::VaultBridgeRedeemSettle(op)
            if op.withdrawal_observations.iter().any(|a| a.account_grant.is_some())))
        || batch.escrow_transactions.iter().any(|tx| tx.unsigned.root_business.is_some())
        || batch.nft_transactions.iter().any(|tx| tx.unsigned.root_business.is_some())
        || batch.offer_transactions.iter().any(|tx| tx.unsigned.root_business.is_some())
        || batch.atomic_swap_transactions.iter().any(|tx| tx.unsigned.leg_0.root_authority.is_some() || tx.unsigned.leg_1.root_authority.is_some())
        || batch.fastlane_primary_transactions.iter().any(|tx| match &tx.operation {
            Lane::Deposit {signed} => signed.algorithm_id == ROOT.algorithm_id(),
            Lane::OwnedDeposit {signed} => signed.algorithm_id == ROOT.algorithm_id() || signed.signature.len() == EVERYDAY.signature_len() + ROOT.signature_len(),
            Lane::IssuerControl {approval,..} => !matches!(approval.instruction.authority,postfiat_types::FastSwapOwnerAuthority::Everyday{..}),
            Lane::Redeem{..} | Lane::AnchorCheckpoint{..} | Lane::Control{..} => false,
            // Recovery filings can include a root witness or settle an earlier reveal.
            _ => true,
        })
}

fn order_proof_senders(entries: &mut [MempoolAssetTransactionEntry]) {
    // Sender sequences are already ordered. Use the first proof as the bid
    // for the entire queue, including any prerequisites. Stable sorting keeps
    // that sequence intact and leaves non-proof-only senders in arrival order.
    let mut heads = BTreeMap::new();
    for entry in entries.iter() {
        if fee_schedule_v1::sp1(&entry.transaction) {
            let tx = &entry.transaction.unsigned;
            heads
                .entry(tx.source.clone())
                .or_insert_with(|| (std::cmp::Reverse(tx.fee), entry.tx_id.clone()));
        }
    }
    entries.sort_by_key(|entry| heads.get(&entry.transaction.unsigned.source));
}

fn create_mempool_batch_with_max_bytes_inner(
    options: MempoolBatchOptions,
    max_batch_bytes: Option<usize>,
    remove_selected: bool,
    retry: Retry,
) -> io::Result<TransactionBatch> {
    // Restart at the original width without growing the stack per discarded entry.
    loop {
        if let Some(batch) =
            select_mempool_batch(options.clone(), max_batch_bytes, remove_selected, retry)?
        {
            return Ok(batch);
        }
    }
}

fn select_mempool_batch(
    options: MempoolBatchOptions,
    max_batch_bytes: Option<usize>,
    remove_selected: bool,
    retry: Retry,
) -> io::Result<Option<TransactionBatch>> {
    if options.max_transactions == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--max-transactions must be greater than zero",
        ));
    }
    if options.max_transactions > MAX_BATCH_TRANSACTIONS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "--max-transactions must not exceed {}",
                MAX_BATCH_TRANSACTIONS
            ),
        ));
    }
    if max_batch_bytes == Some(0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--max-block-bytes must be greater than zero",
        ));
    }

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let mut mempool = store.read_mempool()?;
    check_pending_limits(&mempool, usize::MAX)?;
    if mempool.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "mempool has no pending transactions",
        ));
    }
    let transactional_lease = store.transactional_store_lease()?;
    let transactional = if store.transactional_storage_active()? {
        transactional_lease.as_deref()
    } else {
        None
    };
    let mut legacy_committed = None;
    let ledger = read_fastpay_ledger(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let read_tx_ids = mempool_state_tx_ids(&mempool);
    let finalized_state =
        crate::block_state_work::finalized_state_file_bytes(&store, Some(&genesis))?;
    sort_mempool_families_by_sender_sequence(&mut mempool);
    let batch_domain = mempool_batch_domain(&genesis);
    let mut compact_payload = CompactBatchPayloadTracker::new(&batch_domain)?;
    let external_work =
        if genesis.root_account_hash.is_some() && !ledger.fastpay_version_fences.is_empty() {
            let effects = fastpay_pre_state_effects_for_next_block(&store, &ledger)?;
            crate::account_block_budget::anchored_work(&effects)?
        } else {
            0
        };
    #[cfg(all(test, feature = "new-devnet-accounts"))]
    let external_work = crate::tests::full_blocks::work(external_work);
    let mut dry_run_ledger = ledger;
    let mut transactions = Vec::new();
    let mut payments_v2 = Vec::new();
    let mut asset_transactions = Vec::new();
    let mut atomic_swap_transactions = Vec::new();
    let mut fastlane_primary_transactions = Vec::new();
    let mut escrow_transactions = Vec::new();
    let mut nft_transactions = Vec::new();
    let mut offer_transactions = Vec::new();
    let mut selected_tx_ids = BTreeSet::<String>::new();
    let mut remaining = Vec::new();
    let mut remaining_payments_v2 = Vec::new();
    let mut remaining_asset_transactions = Vec::new();
    let mut remaining_atomic_swaps = Vec::new();
    let mut remaining_fastlane_primary = Vec::new();
    let mut remaining_escrow_transactions = Vec::new();
    let mut remaining_nft_transactions = Vec::new();
    let mut remaining_offer_transactions = Vec::new();
    // Account for empty pretty-printed batch JSON envelope overhead when
    // tracking escaped byte size.
    let mut used_bytes: usize = 1024;
    let mut selected_count: usize = 0;
    let mut byte_limit_reached = false;
    let mut deferred_senders = HashSet::<String>::new();

    let v1 = asset_execution_compatibility.fee_schedule_v1_active(block_height);
    let mut budget = fee_schedule_v1::Budget::default();
    let after_proof = |budget: fee_schedule_v1::Budget, tx: &SignedAssetTransaction| {
        use postfiat_execution::fee_schedule_v1::{TxFamily, TxMetrics};
        if v1 && fee_schedule_v1::sp1(tx) {
            budget.next(&TxMetrics::new(TxFamily::Sp1Groth16Asset, 0))
        } else {
            Ok(budget)
        }
    };
    let (mut controls, ordinary) = std::mem::take(&mut mempool.pending_asset_transactions)
        .into_iter()
        .partition::<Vec<_>, _>(|e| e.transaction.unsigned.uses_root_authority());
    mempool.pending_asset_transactions = ordinary;
    order_root_controls(&mut controls, block_height);
    let mut reserved_edits = std::collections::HashSet::new();
    let mut included_ticket = false;
    controls.sort_by_key(|entry| {
        let tx = &entry.transaction.unsigned;
        !dry_run_ledger
            .account(&tx.source)
            .is_some_and(|account| tx.operation.can_use_prepaid_edit(account))
    });
    for entry in controls {
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (size, compact) = candidate_batch_entry_bytes(&entry.transaction, max_batch_bytes)?;
        let tx = &entry.transaction.unsigned;
        let qualifies = dry_run_ledger
            .account(&tx.source)
            .is_some_and(|account| tx.operation.can_use_prepaid_edit(account));
        let ticket = qualifies && tx.fee == 0;
        if ticket && included_ticket {
            remaining_asset_transactions.push(entry);
            continue;
        }
        if selected_count
            >= options
                .max_transactions
                .min(postfiat_types::root_accounts::MAX_ROOT_CONTROLS_PER_BATCH)
            || exceeds_batch_byte_caps(
                selected_count,
                used_bytes,
                size,
                max_batch_bytes,
                &compact_payload,
                BatchPayloadFamily::Asset,
                compact,
            )
        {
            deferred_senders.insert(entry.transaction.unsigned.source.clone());
            remaining_asset_transactions.push(entry);
            continue;
        }
        let Ok(next) = after_proof(budget, &entry.transaction) else {
            deferred_senders.insert(entry.transaction.unsigned.source.clone());
            remaining_asset_transactions.push(entry);
            continue;
        };
        let receipt = execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
            &[],
        );
        if receipt.accepted {
            if qualifies {
                reserved_edits.insert((
                    entry.transaction.unsigned.source.clone(),
                    entry.transaction.unsigned.sequence,
                ));
            }
            budget = next;
            included_ticket |= ticket;
            selected_tx_ids.insert(entry.tx_id);
            asset_transactions.push(entry.transaction);
            selected_count += 1;
            used_bytes = used_bytes.saturating_add(size);
            compact_payload.record(BatchPayloadFamily::Asset, compact);
        }
    }

    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    let root_controls_deferred = !deferred_senders.is_empty();
    if root_controls_deferred {
        // A deferred appointment can supply another account's funds or destination key.
        // Validate ordinary entries against all controls before selecting this block's subset.
        let (mut overlay, _) = protective_control_view(
            &genesis,
            &dry_run_ledger,
            &remaining_asset_transactions,
            block_height,
            asset_execution_compatibility,
        );
        let execution = PendingExecution {
            genesis: &genesis,
            block_height,
            compatibility: asset_execution_compatibility,
            orchard_balances: &orchard_balances,
        };
        retain_executable_ordinary_entries(&mut mempool, &execution, &mut overlay);
    }
    let pending = std::mem::take(&mut mempool.pending);
    for entry in pending {
        if selected_count >= options.max_transactions
            || byte_limit_reached
            || deferred_senders.contains(&entry.transfer.unsigned.from)
        {
            remaining.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.transfer, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::Transfer,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining.push(entry);
            continue;
        }
        let receipt = execute_transfer_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transfer,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            transactions.push(entry.transfer);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::Transfer, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining.push(entry);
        }
    }
    let pending_payment_v2 = std::mem::take(&mut mempool.pending_payment_v2);
    for entry in pending_payment_v2 {
        if selected_count >= options.max_transactions
            || byte_limit_reached
            || deferred_senders.contains(&entry.payment.unsigned.from)
        {
            remaining_payments_v2.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.payment, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::PaymentV2,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining_payments_v2.push(entry);
            continue;
        }
        let receipt = execute_payment_v2_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.payment,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            payments_v2.push(entry.payment);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::PaymentV2, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining_payments_v2.push(entry);
        }
    }
    let mut pending_asset_transactions = std::mem::take(&mut mempool.pending_asset_transactions);
    if v1 {
        order_proof_senders(&mut pending_asset_transactions);
    }
    let export_bound = external_lane_export_block_bound();
    let mut exports = 0_usize;
    for entry in pending_asset_transactions {
        let Ok(next) = after_proof(budget, &entry.transaction) else {
            deferred_senders.insert(entry.transaction.unsigned.source.clone());
            remaining_asset_transactions.push(entry);
            continue;
        };
        let is_export = entry.transaction.unsigned.transaction_kind
            == postfiat_types::EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1;
        if selected_count >= options.max_transactions
            || byte_limit_reached
            || (is_export && exports >= export_bound)
            || deferred_senders.contains(&entry.transaction.unsigned.source)
        {
            // An export past the block's bound waits for the next block, along
            // with any subsequent transaction from the same sender.
            if is_export && exports >= export_bound {
                deferred_senders.insert(entry.transaction.unsigned.source.clone());
            }
            remaining_asset_transactions.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.transaction, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::Asset,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining_asset_transactions.push(entry);
            continue;
        }
        let receipt = execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
            &orchard_balances,
        );
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            budget = next;
            exports += usize::from(is_export);
            asset_transactions.push(entry.transaction);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::Asset, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining_asset_transactions.push(entry);
        }
    }
    let pending_atomic_swaps = std::mem::take(&mut mempool.pending_atomic_swaps);
    for entry in pending_atomic_swaps {
        if !asset_execution_compatibility.atomic_swap_active(block_height) {
            continue;
        }
        let leg_deferred = deferred_senders.contains(&entry.transaction.unsigned.leg_0.owner)
            || deferred_senders.contains(&entry.transaction.unsigned.leg_1.owner);
        if selected_count >= options.max_transactions || byte_limit_reached || leg_deferred {
            if leg_deferred {
                deferred_senders.insert(entry.transaction.unsigned.leg_0.owner.clone());
                deferred_senders.insert(entry.transaction.unsigned.leg_1.owner.clone());
            }
            remaining_atomic_swaps.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.transaction, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::AtomicSwap,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining_atomic_swaps.push(entry);
            continue;
        }
        let receipt = execute_atomic_swap_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            atomic_swap_transactions.push(entry.transaction);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::AtomicSwap, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining_atomic_swaps.push(entry);
        }
    }
    let pending_fastlane_primary = std::mem::take(&mut mempool.pending_fastlane_primary);
    for entry in pending_fastlane_primary {
        let sender_deferred = fastlane_primary_sender_sequence(&entry)
            .is_some_and(|(sender, _)| deferred_senders.contains(sender));
        if selected_count >= options.max_transactions || byte_limit_reached || sender_deferred {
            remaining_fastlane_primary.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.transaction, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::FastLanePrimary,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining_fastlane_primary.push(entry);
            continue;
        }
        let receipt = owned_deposit_fence_limit_refusal(&dry_run_ledger, &entry.transaction)
            .unwrap_or_else(|| {
                execute_fastlane_primary_for_chain_with_compatibility(
                    &genesis,
                    &mut dry_run_ledger,
                    &entry.transaction,
                    block_height,
                    asset_execution_compatibility,
                )
            });
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            fastlane_primary_transactions.push(entry.transaction);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::FastLanePrimary, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining_fastlane_primary.push(entry);
        }
    }
    let pending_escrow_transactions = std::mem::take(&mut mempool.pending_escrow_transactions);
    for entry in pending_escrow_transactions {
        if selected_count >= options.max_transactions
            || byte_limit_reached
            || deferred_senders.contains(&entry.transaction.unsigned.source)
        {
            remaining_escrow_transactions.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.transaction, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::Escrow,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining_escrow_transactions.push(entry);
            continue;
        }
        let receipt = execute_escrow_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            escrow_transactions.push(entry.transaction);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::Escrow, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining_escrow_transactions.push(entry);
        }
    }
    let pending_nft_transactions = std::mem::take(&mut mempool.pending_nft_transactions);
    for entry in pending_nft_transactions {
        if selected_count >= options.max_transactions
            || byte_limit_reached
            || deferred_senders.contains(&entry.transaction.unsigned.source)
        {
            remaining_nft_transactions.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.transaction, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::Nft,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining_nft_transactions.push(entry);
            continue;
        }
        let receipt = execute_nft_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            nft_transactions.push(entry.transaction);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::Nft, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining_nft_transactions.push(entry);
        }
    }
    let pending_offer_transactions = std::mem::take(&mut mempool.pending_offer_transactions);
    for entry in pending_offer_transactions {
        if selected_count >= options.max_transactions
            || byte_limit_reached
            || deferred_senders.contains(&entry.transaction.unsigned.source)
        {
            remaining_offer_transactions.push(entry);
            continue;
        }
        if is_tx_committed(&store, transactional, &mut legacy_committed, &entry.tx_id)? {
            continue;
        }
        let (tx_bytes, tx_compact_bytes) =
            candidate_batch_entry_bytes(&entry.transaction, max_batch_bytes)?;
        if exceeds_batch_byte_caps(
            selected_count,
            used_bytes,
            tx_bytes,
            max_batch_bytes,
            &compact_payload,
            BatchPayloadFamily::Offer,
            tx_compact_bytes,
        ) {
            byte_limit_reached = true;
            remaining_offer_transactions.push(entry);
            continue;
        }
        let receipt = execute_offer_transaction_with_compatibility(
            &genesis,
            &mut dry_run_ledger,
            &entry.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if receipt.accepted {
            selected_tx_ids.insert(entry.tx_id);
            offer_transactions.push(entry.transaction);
            selected_count = selected_count.saturating_add(1);
            used_bytes = used_bytes.saturating_add(tx_bytes);
            compact_payload.record(BatchPayloadFamily::Offer, tx_compact_bytes);
        } else if root_controls_deferred {
            remaining_offer_transactions.push(entry);
        }
    }
    drop(transactional_lease);

    if transactions.is_empty()
        && payments_v2.is_empty()
        && asset_transactions.is_empty()
        && atomic_swap_transactions.is_empty()
        && fastlane_primary_transactions.is_empty()
        && escrow_transactions.is_empty()
        && nft_transactions.is_empty()
        && offer_transactions.is_empty()
    {
        mempool.pending = remaining;
        mempool.pending_payment_v2 = remaining_payments_v2;
        mempool.pending_asset_transactions = remaining_asset_transactions;
        mempool.pending_atomic_swaps = remaining_atomic_swaps;
        mempool.pending_fastlane_primary = remaining_fastlane_primary;
        mempool.pending_escrow_transactions = remaining_escrow_transactions;
        mempool.pending_nft_transactions = remaining_nft_transactions;
        mempool.pending_offer_transactions = remaining_offer_transactions;
        remove_consumed_mempool_entries(&store, &read_tx_ids, &mempool, None)?;
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "mempool has no valid pending transactions",
        ));
    }

    // Checked for every batch, whatever the size of the finalized state: one
    // batch can take a state from below the growth headroom past the bound,
    // and `proposal_root` would then refuse it after selection.
    let refusal =
        crate::block_state_work::batch_state_size_refusal(finalized_state, &dry_run_ledger)?;
    #[cfg(all(test, feature = "new-devnet-accounts"))]
    let refusal = refusal.or_else(crate::tests::full_blocks::growth_refusal);
    if let Some(reason) = refusal {
        if selected_count >= 2 {
            // Nothing has been removed from the queue. A smaller prefix may
            // fit, or hold only transactions that release state.
            return select_mempool_batch(
                MempoolBatchOptions {
                    max_transactions: retry.half(selected_count),
                    ..options
                },
                max_batch_bytes,
                remove_selected,
                Retry::Half,
            );
        }
        // Drop the one transaction that grows the state, so that the next
        // proposal reaches what is queued behind it. The caller builds an
        // empty or heartbeat block for this height.
        mempool.pending = remaining;
        mempool.pending_payment_v2 = remaining_payments_v2;
        mempool.pending_asset_transactions = remaining_asset_transactions;
        mempool.pending_atomic_swaps = remaining_atomic_swaps;
        mempool.pending_fastlane_primary = remaining_fastlane_primary;
        mempool.pending_escrow_transactions = remaining_escrow_transactions;
        mempool.pending_nft_transactions = remaining_nft_transactions;
        mempool.pending_offer_transactions = remaining_offer_transactions;
        remove_consumed_mempool_entries(&store, &read_tx_ids, &mempool, None)?;
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{reason}; dropped a state-growing transaction"),
        ));
    }

    let candidate = TransactionBatch {
        batch_id: "0".repeat(96),
        transactions,
        payments_v2,
        asset_transactions,
        atomic_swap_transactions,
        fastlane_primary_transactions,
        escrow_transactions,
        nft_transactions,
        offer_transactions,
        heartbeat_height: None,
    };
    #[cfg(all(test, feature = "new-devnet-accounts"))]
    let candidate = crate::tests::full_blocks::with_extra_bytes(candidate);
    let check = |candidate: &TransactionBatch| {
        check_block_limits(
            &batch_domain,
            candidate,
            |index| {
                let tx = &candidate.asset_transactions[index].unsigned;
                reserved_edits.contains(&(tx.source.clone(), tx.sequence))
            },
            external_work,
        )
    };
    if let Err(error) = check(&candidate) {
        if error.kind() != io::ErrorKind::InvalidInput {
            return Err(error);
        }
        if selected_count < 2 {
            if fits_block(&batch_domain, &candidate, !reserved_edits.is_empty()).is_err() {
                store.retain_mempool_tx_ids(|id| !selected_tx_ids.contains(id))?;
                for id in selected_tx_ids {
                    eprintln!("mempool removed {id}: exceeds_block_limits");
                }
                return Ok(None);
            }
            if !remove_selected && external_work > 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "payment work fills this batch",
                ));
            }
            return Err(invalid_data(error));
        }
        let half = retry.half(selected_count);
        let (max_transactions, next) = if matches!(retry, Retry::Search)
            && error
                .get_ref()
                .and_then(|cause| cause.downcast_ref::<postfiat_mempool_dag::AvailabilityError>())
                .is_some_and(|cause| cause.exceeds_regular_bytes())
            && batch_domain.account_verification_units.is_none_or(|limit| {
                limit.get() == postfiat_types::root_accounts::DEFAULT_VERIFICATION_UNITS
            })
            && !has_root_signature(&candidate)
        {
            let (mut lo, mut hi) = (half, selected_count);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                let mut prefix = candidate.clone();
                let mut left = mid;
                fn trim<T>(items: &mut Vec<T>, left: &mut usize) {
                    items.truncate(*left);
                    *left -= items.len();
                }
                trim(&mut prefix.transactions, &mut left);
                trim(&mut prefix.payments_v2, &mut left);
                trim(&mut prefix.asset_transactions, &mut left);
                trim(&mut prefix.atomic_swap_transactions, &mut left);
                trim(&mut prefix.fastlane_primary_transactions, &mut left);
                trim(&mut prefix.escrow_transactions, &mut left);
                trim(&mut prefix.nft_transactions, &mut left);
                prefix.offer_transactions.truncate(left);
                if check(&prefix).is_ok() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            (lo, Retry::Fallback(half))
        } else {
            (half, Retry::Half)
        };
        return select_mempool_batch(
            MempoolBatchOptions {
                max_transactions,
                ..options
            },
            max_batch_bytes,
            remove_selected,
            next,
        );
    }
    let base_batch = build_mixed_transaction_batch_with_atomic_swaps(
        &batch_domain,
        candidate.transactions,
        candidate.payments_v2,
        candidate.asset_transactions,
        candidate.atomic_swap_transactions,
        candidate.escrow_transactions,
        candidate.nft_transactions,
        candidate.offer_transactions,
    )
    .map_err(invalid_data)?
    .batch;
    let batch = attach_fastlane_primary_transactions(
        &batch_domain,
        base_batch,
        candidate.fastlane_primary_transactions,
    )
    .map_err(invalid_data)?
    .batch;
    write_batch_file(&options.batch_file, &batch)?;
    mempool.pending = remaining;
    mempool.pending_payment_v2 = remaining_payments_v2;
    mempool.pending_asset_transactions = remaining_asset_transactions;
    mempool.pending_atomic_swaps = remaining_atomic_swaps;
    mempool.pending_fastlane_primary = remaining_fastlane_primary;
    mempool.pending_escrow_transactions = remaining_escrow_transactions;
    mempool.pending_nft_transactions = remaining_nft_transactions;
    mempool.pending_offer_transactions = remaining_offer_transactions;
    remove_consumed_mempool_entries(
        &store,
        &read_tx_ids,
        &mempool,
        (!remove_selected).then_some(&selected_tx_ids),
    )?;
    Ok(Some(batch))
}

fn mempool_state_tx_ids(mempool: &MempoolState) -> BTreeSet<String> {
    mempool
        .pending
        .iter()
        .map(|entry| entry.tx_id.clone())
        .chain(
            mempool
                .pending_payment_v2
                .iter()
                .map(|entry| entry.tx_id.clone()),
        )
        .chain(
            mempool
                .pending_asset_transactions
                .iter()
                .map(|entry| entry.tx_id.clone()),
        )
        .chain(
            mempool
                .pending_atomic_swaps
                .iter()
                .map(|entry| entry.tx_id.clone()),
        )
        .chain(
            mempool
                .pending_fastlane_primary
                .iter()
                .map(|entry| entry.tx_id.clone()),
        )
        .chain(
            mempool
                .pending_escrow_transactions
                .iter()
                .map(|entry| entry.tx_id.clone()),
        )
        .chain(
            mempool
                .pending_nft_transactions
                .iter()
                .map(|entry| entry.tx_id.clone()),
        )
        .chain(
            mempool
                .pending_offer_transactions
                .iter()
                .map(|entry| entry.tx_id.clone()),
        )
        .collect()
}

/// Removes, under the mempool lock, the entries the batch took or found
/// invalid (read but not left in `remaining` or `retain_extra`). Writing
/// `remaining` back whole would also drop any entry admitted while the batch
/// was being built.
fn remove_consumed_mempool_entries(
    store: &NodeStore,
    read_tx_ids: &BTreeSet<String>,
    remaining: &MempoolState,
    retain_extra: Option<&BTreeSet<String>>,
) -> io::Result<()> {
    let mut kept = mempool_state_tx_ids(remaining);
    if let Some(extra) = retain_extra {
        kept.extend(extra.iter().cloned());
    }
    let consumed = read_tx_ids
        .difference(&kept)
        .cloned()
        .collect::<BTreeSet<_>>();
    if !consumed.is_empty() {
        store.retain_mempool_tx_ids(|tx_id| !consumed.contains(tx_id))?;
    }
    Ok(())
}

pub fn create_signed_asset_transaction_batch(
    options: SignedAssetTransactionBatchOptions,
) -> io::Result<TransactionBatch> {
    if options.signed_asset_transaction_files.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "at least one signed asset transaction file is required",
        ));
    }
    if options.signed_asset_transaction_files.len() > MAX_BATCH_TRANSACTIONS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "signed asset transaction count must not exceed {}",
                MAX_BATCH_TRANSACTIONS
            ),
        ));
    }

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let ledger = read_fastpay_ledger(&store)?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    let mut dry_run_ledger = ledger;
    let shielded = store.read_shielded()?;
    let mut asset_transactions = Vec::new();
    for signed_file in &options.signed_asset_transaction_files {
        let signed: SignedAssetTransaction =
            read_json_file(signed_file, "signed asset transaction")?;
        let receipt = execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut dry_run_ledger,
            &signed,
            block_height,
            asset_execution_compatibility,
            shielded.asset_orchard_balances(),
        );
        if !receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "signed asset transaction `{}` rejected in batch dry-run at height {}: {} ({})",
                    signed_file.display(),
                    block_height,
                    receipt.code,
                    receipt.message
                ),
            ));
        }
        asset_transactions.push(signed);
    }

    let batch_domain = mempool_batch_domain(&genesis);
    let batch = build_mixed_transaction_batch_with_offers(
        &batch_domain,
        Vec::new(),
        Vec::new(),
        asset_transactions,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .map_err(invalid_data)?
    .batch;
    write_batch_file(&options.batch_file, &batch)?;
    Ok(batch)
}

/// Local round submission policy. Peers validating a proposed block must still
/// reproduce the predecessor's execution receipt below the release height.
pub fn check_operator_batch_submission(
    proposal: &BlockProposalFile,
    file: &Path,
) -> io::Result<()> {
    if proposal.batch_kind == BATCH_KIND_GOVERNANCE {
        let batch = read_governance_action_batch_file(file)?;
        if batch.batch_id != proposal.batch_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance submission batch changed",
            ));
        }
        if crate::solana_exit_governance::registers_descriptor(&batch) {
            crate::solana_exit_governance::require_operator_release(
                &proposal.chain_id,
                &proposal.genesis_hash,
                proposal.block_height,
            )?;
        }
    }
    Ok(())
}

/// False when a verified timeout certificate carries a high QC that does
/// not require this proposal as its reproposal (the existing exemption of
/// the fresh-proposal checks below).
fn fresh_proposal(
    store: &NodeStore,
    proposal: &BlockProposalFile,
    timeout_certificate_file: Option<&Path>,
) -> io::Result<bool> {
    if let Some(path) = timeout_certificate_file {
        let certificate = crate::read_block_timeout_certificate_file(path)?;
        if let Some(v2) = certificate
            .consensus_v2_certificate
            .as_ref()
            .filter(|v2| v2.high_qc.is_some())
        {
            if crate::consensus_v2_required_reproposal(store.data_dir(), proposal, Some(v2))?
                .is_none()
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// A node does not originate a block with a FastPay recovery filing in the
/// wrong form for the block's height (a compact filing before the genesis
/// `fastpay_compact_recovery_activation_height`, a text filing from it), as
/// the mempool builder leaves such a filing out. A block built elsewhere
/// still executes it as a refused receipt that applies nothing. A genesis
/// that cannot switch to compact filings is not checked here, as on main
/// (nothing is read); its execution refuses a compact filing.
fn decline_fresh_proposal_with_inactive_filing_form(
    store: &NodeStore,
    genesis: &Genesis,
    proposal: &BlockProposalFile,
    batch_file: &Path,
    timeout_certificate_file: Option<&Path>,
) -> io::Result<()> {
    if proposal.batch_kind != BATCH_KIND_TRANSPARENT
        || genesis
            .root_account_hash
            .and(genesis.fastpay_compact_recovery_activation_height)
            .is_none()
    {
        return Ok(());
    }
    let batch = read_batch_file(batch_file)?;
    let rules = genesis.fastpay_profile_rules_at(proposal.block_height);
    let refused = batch.fastlane_primary_transactions.iter().find_map(|tx| {
        tx.check_fastpay_filing_form(genesis.root_account_hash.is_some(), rules)
            .err()
    });
    let Some(error) = refused else {
        return Ok(());
    };
    if !fresh_proposal(store, proposal, timeout_certificate_file)? {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "fresh proposal declined at height {}: {error}",
            proposal.block_height
        ),
    ))
}

/// A node does not originate a fresh block with an owned deposit its own
/// ledger has no FastPay fence room for. A reproposal the verified timeout
/// certificate requires is exempt; votes, execution and replay never check.
fn decline_fresh_proposal_at_fence_limit(
    store: &NodeStore,
    proposal: &BlockProposalFile,
    batch_file: &Path,
    timeout_certificate_file: Option<&Path>,
) -> io::Result<()> {
    if proposal.batch_kind != BATCH_KIND_TRANSPARENT {
        return Ok(());
    }
    let batch = read_batch_file(batch_file)?;
    let is_deposit = |tx: &postfiat_types::FastLanePrimaryTransactionV1| {
        matches!(
            tx.operation,
            postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { .. }
        )
    };
    if !batch.fastlane_primary_transactions.iter().any(is_deposit)
        || !fresh_proposal(store, proposal, timeout_certificate_file)?
    {
        return Ok(());
    }
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let (mut ledger, snapshot_tip_height) = read_fastpay_ledger_with_tip(store)?;
    crate::account_block_budget::proposal_effects(
        store,
        &genesis,
        &governance,
        &mut ledger,
        &store.read_shielded()?,
        &batch,
        // Model exactly the effects about to be signed.
        Some(&proposal.fastpay_pre_state_effects),
        snapshot_tip_height,
    )?;
    let compatibility =
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    for tx in &batch.fastlane_primary_transactions {
        if let Some(refused) = owned_deposit_fence_limit_refusal(&ledger, tx) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "fresh proposal declined `{}`: {}",
                    refused.code, refused.message
                ),
            ));
        }
        execute_fastlane_primary_for_chain_with_compatibility(
            &genesis,
            &mut ledger,
            tx,
            proposal.block_height,
            compatibility,
        );
    }
    Ok(())
}

pub fn propose_batch(options: BatchProposalOptions) -> io::Result<BlockProposalFile> {
    Ok(propose_batch_with_timings(options)?.proposal)
}

pub fn propose_batch_with_timings(
    options: BatchProposalOptions,
) -> io::Result<BatchProposalWithTimingsReport> {
    propose_batch_with_optional_required_parent(options, None, None)
}

pub fn propose_batch_with_required_parent_with_timings(
    options: BatchProposalOptions,
    required_parent: &RequiredBlockParent,
) -> io::Result<BatchProposalWithTimingsReport> {
    propose_batch_with_optional_required_parent(options, Some(required_parent), None)
}

/// Rebuilds a requested proposal with the requester's FastPay effects. They
/// pass the same check as a proposal vote: a locally held effect may differ
/// only in vote order.
pub fn propose_batch_with_required_parent_and_effects_with_timings(
    options: BatchProposalOptions,
    required_parent: &RequiredBlockParent,
    fastpay_pre_state_effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<BatchProposalWithTimingsReport> {
    propose_batch_with_optional_required_parent(
        options,
        Some(required_parent),
        Some(fastpay_pre_state_effects),
    )
}

fn propose_batch_with_optional_required_parent(
    options: BatchProposalOptions,
    required_parent: Option<&RequiredBlockParent>,
    supplied_fastpay_effects: Option<&[postfiat_types::FastPayVersionFenceV1]>,
) -> io::Result<BatchProposalWithTimingsReport> {
    let total_start = std::time::Instant::now();
    let mut timings = BatchProposalTimingReport {
        schema: "postfiat.batch_proposal_timing.v1".to_string(),
        ..BatchProposalTimingReport::default()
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
    let legacy_work_before = store.work_counters();
    let opens_before = postfiat_storage::transactional::transactional_open_counts();
    let transactional_work_store = (store.storage_backend_mode()?.is_transactional()
        && store.transactional_storage_configured()?)
    .then(|| store.transactional_store())
    .transpose()?;
    let transactional_work_before = transactional_work_store
        .as_ref()
        .map(|transactional| transactional.work_counters());
    timings.store_init_ms = node_timing_elapsed_ms(stage_start);

    if let Some(required_parent) = required_parent {
        let _store_lease = store.transactional_store_lease()?;
        recover_ordered_commit_journal(&store)?;
        let genesis = store.read_genesis()?;
        crate::state_commitment::require_validator_ledger_profile(&genesis)?;
        let observed = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
        if observed.height != required_parent.height
            || observed.block_hash != required_parent.block_hash
            || observed.state_root != required_parent.state_root
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "required proposal parent mismatch: expected height {} hash {} root {}, observed height {} hash {} root {}",
                    required_parent.height,
                    required_parent.block_hash,
                    required_parent.state_root,
                    observed.height,
                    observed.block_hash,
                    observed.state_root,
                ),
            ));
        }
    }

    let stage_start = std::time::Instant::now();
    let batch_kind = normalize_block_proposal_batch_kind(options.batch_kind.as_deref())?;
    timings.batch_kind_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let (mut proposal, shielded_breakdown) = build_ordered_batch_proposal_with_timings(
        &store,
        batch_kind,
        &options.batch_file,
        options.view,
        supplied_fastpay_effects,
    )?;
    timings.ordered_proposal_ms = node_timing_elapsed_ms(stage_start);
    if let Some(required_parent) = required_parent {
        let expected_child_height = required_parent.height.checked_add(1).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "required parent height overflow",
            )
        })?;
        if proposal.block_height != expected_child_height
            || proposal.parent_hash != required_parent.block_hash
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "proposal escaped required parent: expected child height {} parent {}, built height {} parent {}",
                    expected_child_height,
                    required_parent.block_hash,
                    proposal.block_height,
                    proposal.parent_hash,
                ),
            ));
        }
    }
    if let Some(shielded_breakdown) = shielded_breakdown {
        timings.verifier_setup_ms = shielded_breakdown
            .private_egress_verifier_breakdown
            .vk_cached_calls
            .iter()
            .map(|timing| timing.total_ms)
            .sum();
        timings.state_exec_ms = shielded_breakdown.state_exec_ms;
        timings.shielded_breakdown = Some(shielded_breakdown);
    }

    let stage_start = std::time::Instant::now();
    validate_block_proposal_timeout_evidence(
        &store,
        &proposal,
        options.timeout_certificate_file.as_deref(),
        options.verify_block_log,
    )?;
    timings.timeout_evidence_ms = node_timing_elapsed_ms(stage_start);
    // The proposer's own choices: the block time and the late votes.
    let genesis = store.read_genesis()?;
    crate::block_clock::stamp_block_proposal(
        &store,
        &genesis,
        &mut proposal,
        options.timeout_certificate_file.as_deref(),
    )?;

    decline_fresh_proposal_with_inactive_filing_form(
        &store,
        &genesis,
        &proposal,
        &options.batch_file,
        options.timeout_certificate_file.as_deref(),
    )?;
    decline_fresh_proposal_at_fence_limit(
        &store,
        &proposal,
        &options.batch_file,
        options.timeout_certificate_file.as_deref(),
    )?;

    if let Some(key_file) = options.key_file.as_ref() {
        check_operator_batch_submission(&proposal, &options.batch_file)?;
        let stage_start = std::time::Instant::now();
        let signer_id = options
            .validator_id
            .clone()
            .unwrap_or_else(|| proposal.proposer.clone());
        sign_block_proposal_file(&store, &mut proposal, key_file, Some(signer_id.as_str()))?;
        timings.signing_ms = node_timing_elapsed_ms(stage_start);
    } else if options.validator_id.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--validator requires --key-file for signed proposals",
        ));
    }

    let stage_start = std::time::Instant::now();
    verify_block_proposal_signature_if_present(&store, &proposal)?;
    timings.signature_verify_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    write_block_proposal_file(&options.proposal_file, &proposal)?;
    timings.serialization_ms = node_timing_elapsed_ms(stage_start);
    let transactional_work = transactional_work_store
        .as_ref()
        .zip(transactional_work_before)
        .map(|(transactional, before)| transactional.work_counters().saturating_delta(before));
    let legacy_work = legacy_work_delta(store.work_counters(), legacy_work_before);
    timings.transactional_work = transactional_work;
    timings.storage_work = Some(storage_work_report(
        transactional_work,
        legacy_work,
        opens_before,
    ));
    timings.total_ms = node_timing_elapsed_ms(total_start);
    Ok(BatchProposalWithTimingsReport { proposal, timings })
}

pub(super) fn normalize_block_proposal_batch_kind(
    batch_kind: Option<&str>,
) -> io::Result<&'static str> {
    match batch_kind.unwrap_or(BATCH_KIND_TRANSPARENT) {
        BATCH_KIND_TRANSPARENT => Ok(BATCH_KIND_TRANSPARENT),
        BATCH_KIND_GOVERNANCE => Ok(BATCH_KIND_GOVERNANCE),
        BATCH_KIND_SHIELDED => Ok(BATCH_KIND_SHIELDED),
        BATCH_KIND_BRIDGE => Ok(BATCH_KIND_BRIDGE),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unsupported block proposal batch kind `{other}`"),
        )),
    }
}

pub(super) fn proposed_ordered_state(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    batch_id: &str,
    block_height: u64,
) -> io::Result<(
    Vec<String>,
    Option<postfiat_storage::OrderedHistoryCommitment>,
)> {
    if effective_storage_commitment_activation_height(genesis, governance)
        .is_some_and(|activation_height| block_height >= activation_height)
    {
        let commitment = match store.storage_backend_mode()? {
            postfiat_storage::StorageBackendMode::Transactional => {
                if !store.transactional_storage_configured()? {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "storage commitment activation requires a verified transactional store",
                    ));
                }
                store
                    .transactional_store()?
                    .next_ordered_history_commitment(batch_id)
                    .map_err(|error| {
                        if error.code()
                            == postfiat_storage::transactional::StorageErrorCode::DuplicateRecord
                        {
                            io::Error::new(io::ErrorKind::AlreadyExists, error)
                        } else {
                            io::Error::from(error)
                        }
                    })?
            }
            postfiat_storage::StorageBackendMode::BoundedJsonl => {
                store.next_ordered_history_commitment(batch_id)?
            }
            postfiat_storage::StorageBackendMode::LegacyJsonl => {
                let ordered_batches = store.read_ordered_batches()?;
                if ordered_batches.iter().any(|existing| existing == batch_id) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("batch '{batch_id}' already applied"),
                    ));
                }
                store
                    .legacy_ordered_history_commitment()?
                    .append(batch_id)?
            }
        };
        if commitment.count != block_height {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "ordered-history commitment count {} does not match proposal height {block_height}",
                    commitment.count
                ),
            ));
        }
        return Ok((Vec::new(), Some(commitment)));
    }
    let mut ordered_batches = store.read_ordered_batches()?;
    if ordered_batches.iter().any(|existing| existing == batch_id) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("batch '{batch_id}' already applied"),
        ));
    }
    ordered_batches.push(batch_id.to_owned());
    Ok((ordered_batches, None))
}

#[allow(dead_code)]
fn build_ordered_batch_proposal(
    store: &NodeStore,
    batch_kind: &str,
    batch_file: &Path,
    view: Option<u64>,
) -> io::Result<BlockProposalFile> {
    Ok(build_ordered_batch_proposal_with_timings(store, batch_kind, batch_file, view, None)?.0)
}

pub(super) fn build_ordered_batch_proposal_with_timings(
    store: &NodeStore,
    batch_kind: &str,
    batch_file: &Path,
    view: Option<u64>,
    supplied_fastpay_effects: Option<&[postfiat_types::FastPayVersionFenceV1]>,
) -> io::Result<(BlockProposalFile, Option<ShieldedBatchProposalTimingReport>)> {
    match normalize_block_proposal_batch_kind(Some(batch_kind))? {
        BATCH_KIND_TRANSPARENT => {
            build_transparent_batch_proposal(store, batch_file, view, supplied_fastpay_effects)
                .map(|proposal| (proposal, None))
        }
        BATCH_KIND_GOVERNANCE => {
            build_governance_batch_proposal(store, batch_file, view, supplied_fastpay_effects)
                .map(|proposal| (proposal, None))
        }
        BATCH_KIND_SHIELDED => build_shielded_batch_proposal_with_timings(
            store,
            batch_file,
            view,
            supplied_fastpay_effects,
        )
        .map(|(proposal, timings)| (proposal, Some(timings))),
        BATCH_KIND_BRIDGE => {
            build_bridge_batch_proposal(store, batch_file, view, supplied_fastpay_effects)
                .map(|proposal| (proposal, None))
        }
        _ => unreachable!("normalize_block_proposal_batch_kind only returns supported kinds"),
    }
}

/// The rule for heartbeat batches (`TransactionBatch::heartbeat_height`):
/// accepted only from the genesis `heartbeat_block_activation_height` on,
/// with consensus v2 active, and only at the height the batch names. Every
/// other batch passes unchanged, so no existing block is affected.
pub(crate) fn require_heartbeat_batch_allowed(
    genesis: &Genesis,
    batch: &TransactionBatch,
    block_height: u64,
) -> io::Result<()> {
    let Some(heartbeat_height) = batch.heartbeat_height else {
        return Ok(());
    };
    let active = genesis
        .heartbeat_block_activation_height
        .is_some_and(|activation| block_height >= activation)
        && consensus_v2_active_at(genesis, block_height);
    if !active {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("heartbeat batch at height {block_height} before heartbeat block activation"),
        ));
    }
    if heartbeat_height != block_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "heartbeat batch for height {heartbeat_height} proposed at height {block_height}"
            ),
        ));
    }
    Ok(())
}

fn build_transparent_batch_proposal(
    store: &NodeStore,
    batch_file: &Path,
    view: Option<u64>,
    supplied_fastpay_effects: Option<&[postfiat_types::FastPayVersionFenceV1]>,
) -> io::Result<BlockProposalFile> {
    let genesis = store.read_genesis()?;
    let (mut ledger, snapshot_tip_height) = read_fastpay_ledger_with_tip(store)?;
    let mut governance = store.read_governance()?;
    let batch = read_batch_file(batch_file)?;
    let batch_domain = mempool_batch_domain(&genesis);
    let reference = reference_for_batch(&batch_domain, &batch).map_err(invalid_data)?;
    verify_batch_payload(&batch_domain, &batch, &reference).map_err(invalid_data)?;
    let ordered_reference = next_reference(vec![reference]).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "ordering produced no batch reference",
        )
    })?;

    let shielded = store.read_shielded()?;
    let bridge = store.read_bridge()?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, &genesis)?;
    crate::policy_cutover::project(
        &genesis,
        &mut governance,
        &mut ledger,
        chain_tip.height.saturating_add(1),
        &chain_tip.block_hash,
    );
    crate::state_commitment::checkpoint_nav_parent(
        &store,
        &chain_tip,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
    )?;
    let fastpay_pre_state_effects = crate::account_block_budget::proposal_effects(
        store,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
        &batch,
        supplied_fastpay_effects,
        snapshot_tip_height,
    )?;
    let block_height = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let parent_hash = chain_tip.block_hash.clone();
    require_heartbeat_batch_allowed(&genesis, &batch, block_height)?;
    let _ = activate_due_validator_registry_updates_for_commit(
        store,
        &genesis,
        &mut governance,
        block_height,
    )?;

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
    if fee_schedule_v1::active(&genesis, &governance, block_height)
        && batch
            .asset_transactions
            .iter()
            .filter(|tx| fee_schedule_v1::sp1(tx))
            .any(|tx| {
                let id = asset_transaction_tx_id(tx);
                !receipts.iter().any(|r| r.tx_id == id && r.accepted)
            })
    {
        return Err(invalid_data("cannot propose a rejected SP1 transaction"));
    }
    let batch_id = ordered_reference.batch_id;
    let (proposed_ordered_batches, ordered_history) =
        proposed_ordered_state(store, &genesis, &governance, &batch_id, block_height)?;
    build_block_proposal_from_state(BlockProposalPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &proposed_ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash,
        view: view.unwrap_or(0),
        batch_kind: BATCH_KIND_TRANSPARENT,
        batch_id: &batch_id,
        payload: &batch,
        receipts: &receipts,
        fastpay_pre_state_effects,
    })
}

fn build_governance_batch_proposal(
    store: &NodeStore,
    batch_file: &Path,
    view: Option<u64>,
    supplied_fastpay_effects: Option<&[postfiat_types::FastPayVersionFenceV1]>,
) -> io::Result<BlockProposalFile> {
    let genesis = store.read_genesis()?;
    let (mut ledger, snapshot_tip_height) = read_fastpay_ledger_with_tip(store)?;
    let mut governance = store.read_governance()?;
    let batch = read_governance_action_batch_file(batch_file)?;
    verify_governance_action_batch_id(&genesis, &batch)?;

    let shielded = store.read_shielded()?;
    let mut bridge = store.read_bridge()?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, &genesis)?;
    crate::policy_cutover::project(
        &genesis,
        &mut governance,
        &mut ledger,
        chain_tip.height.saturating_add(1),
        &chain_tip.block_hash,
    );
    crate::state_commitment::checkpoint_nav_parent(
        &store,
        &chain_tip,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
    )?;
    let fastpay_pre_state_effects = crate::account_block_budget::proposal_effects(
        store,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
        &batch,
        supplied_fastpay_effects,
        snapshot_tip_height,
    )?;
    let block_height = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let parent_hash = chain_tip.block_hash.clone();
    let (proposed_ordered_batches, ordered_history) =
        proposed_ordered_state(store, &genesis, &governance, &batch.batch_id, block_height)?;
    let parent_numbered_count = crate::solana_exit_governance::numbered_parent_count(&governance);
    let due_activations = activate_due_validator_registry_updates_for_commit(
        store,
        &genesis,
        &mut governance,
        block_height,
    )?;
    let registry = due_activations
        .registry
        .unwrap_or(read_validator_registry_file(
            &store.data_dir().join(VALIDATOR_REGISTRY_FILE),
        )?);
    crate::solana_exit_governance::verify_rotation_interlock(
        &genesis,
        &governance,
        &ledger,
        parent_numbered_count,
        &batch,
        block_height,
    )?;
    let decision = crate::cobalt_authority::verify_at(
        &genesis,
        &governance,
        &registry,
        &batch,
        block_height,
        &parent_hash,
    )?;

    verify_storage_commitment_action_readiness(store, &genesis, &batch, &chain_tip)?;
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
        Some(&registry),
        &fastpay_pre_state_effects,
        block_height,
        false,
        &parent_hash,
        decision,
    )?;
    build_block_proposal_from_state(BlockProposalPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &proposed_ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash,
        view: view.unwrap_or(0),
        batch_kind: BATCH_KIND_GOVERNANCE,
        batch_id: &batch.batch_id,
        payload: &batch,
        receipts: &receipts,
        fastpay_pre_state_effects,
    })
}

#[allow(dead_code)]
fn build_shielded_batch_proposal(
    store: &NodeStore,
    batch_file: &Path,
    view: Option<u64>,
) -> io::Result<BlockProposalFile> {
    Ok(build_shielded_batch_proposal_with_timings(store, batch_file, view, None)?.0)
}

fn build_shielded_batch_proposal_with_timings(
    store: &NodeStore,
    batch_file: &Path,
    view: Option<u64>,
    supplied_fastpay_effects: Option<&[postfiat_types::FastPayVersionFenceV1]>,
) -> io::Result<(BlockProposalFile, ShieldedBatchProposalTimingReport)> {
    let total_start = std::time::Instant::now();
    let mut timings = ShieldedBatchProposalTimingReport {
        schema: "postfiat.shielded_batch_proposal_timing.v1".to_string(),
        ..ShieldedBatchProposalTimingReport::default()
    };

    let stage_start = std::time::Instant::now();
    let genesis = store.read_genesis()?;
    timings.read_genesis_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let (mut ledger, snapshot_tip_height) = read_fastpay_ledger_with_tip(store)?;
    timings.read_ledger_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let mut governance = store.read_governance()?;
    timings.read_governance_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let mut shielded = store.read_shielded()?;
    timings.read_shielded_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let batch = consensus_artifacts::read_shielded_action_batch_file_for_chain(
        store, &genesis, batch_file,
    )?;
    timings.read_batch_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();

    reject_live_legacy_cleartext_shielded_actions(&batch)?;
    timings.verify_batch_id_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let bridge = store.read_bridge()?;
    timings.read_bridge_ms = node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, &genesis)?;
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
    timings.chain_tip_ms = node_timing_elapsed_ms(stage_start);
    let stage_start = std::time::Instant::now();
    let (proposed_ordered_batches, ordered_history) =
        proposed_ordered_state(store, &genesis, &governance, &batch.batch_id, block_height)?;
    timings.read_ordered_batches_ms = node_timing_elapsed_ms(stage_start);
    timings.duplicate_check_ms = 0.0;

    let stage_start = std::time::Instant::now();
    let _ = activate_due_validator_registry_updates_for_commit(
        store,
        &genesis,
        &mut governance,
        block_height,
    )?;
    timings.activation_ms = node_timing_elapsed_ms(stage_start);

    consensus_artifacts::check_pq_shape(&genesis, &governance, block_height, &batch)?;
    if let Some(effects) = supplied_fastpay_effects {
        if consensus_artifacts::active_pq(&genesis, &governance, block_height, &batch) {
            consensus_artifacts::check_pq_candidate(
                &genesis,
                &governance,
                block_height,
                &batch,
                &shielded,
                effects,
            )?;
        }
    }
    crate::state_commitment::checkpoint_nav_parent(
        &store,
        &chain_tip,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
    )?;
    let fastpay_pre_state_effects = crate::account_block_budget::proposal_effects(
        store,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
        &batch,
        supplied_fastpay_effects,
        snapshot_tip_height,
    )?;

    consensus_artifacts::check_pq_candidate(
        &genesis,
        &governance,
        block_height,
        &batch,
        &shielded,
        &fastpay_pre_state_effects,
    )?;
    reject_unset_orchard_ingress_binding_openings(&genesis, &governance, &batch)?;
    pq_pool_state::precheck_batch(shielded.pq_pool_v1.as_ref(), &batch, block_height)
        .map_err(|code| io::Error::new(io::ErrorKind::InvalidData, code))?;
    let (_pins, mut metrics) = consensus_artifacts::verify_shielded_for_height(
        &genesis,
        &governance,
        block_height,
        &batch,
        pq_payment_actions::PqWorkClass::Consensus,
    )?;
    if metrics.proofs > 0 {
        metrics.view = view.unwrap_or(0);
        let _ = crate::lifecycle_queries::record_local_pq_proof_verify_latency(store, metrics);
    }
    reset_asset_orchard_private_egress_timings();
    reset_asset_orchard_private_egress_node_timings();
    let stage_start = std::time::Instant::now();
    let receipts = crate::execution_actions::execute_ordered_shielded_block(
        &genesis,
        &mut ledger,
        &mut shielded,
        &batch,
        block_height,
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance),
        &governance,
        false,
        true,
        &fastpay_pre_state_effects,
    )?;
    if fee_schedule_v1::active(&genesis, &governance, block_height) {
        if let Some(r) = receipts.iter().find(|r| !r.accepted) {
            return Err(invalid_data(format!(
                "shielded candidate rejected: {}",
                r.code
            )));
        }
    }
    timings.state_exec_ms = node_timing_elapsed_ms(stage_start);
    let private_egress_verifier_breakdown = take_asset_orchard_private_egress_timings();
    let private_egress_state_breakdown = take_asset_orchard_private_egress_node_timings();
    let verifier_setup_ms = private_egress_verifier_breakdown
        .vk_cached_calls
        .iter()
        .map(|timing| timing.total_ms)
        .sum::<f64>()
        + private_egress_state_breakdown
            .state_applications
            .iter()
            .flat_map(|timing| timing.verifier_breakdown.vk_cached_calls.iter())
            .map(|timing| timing.total_ms)
            .sum::<f64>();
    timings.verifier_setup_ms = verifier_setup_ms;
    timings.private_egress_verifier_breakdown = private_egress_verifier_breakdown;
    timings.private_egress_state_breakdown = private_egress_state_breakdown;

    let stage_start = std::time::Instant::now();
    let proposal = build_block_proposal_from_state(BlockProposalPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &proposed_ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash,
        view: view.unwrap_or(0),
        batch_kind: BATCH_KIND_SHIELDED,
        batch_id: &batch.batch_id,
        payload: &batch,
        receipts: &receipts,
        fastpay_pre_state_effects,
    })?;
    timings.build_proposal_from_state_ms = node_timing_elapsed_ms(stage_start);
    timings.total_ms = node_timing_elapsed_ms(total_start);
    Ok((proposal, timings))
}

fn build_bridge_batch_proposal(
    store: &NodeStore,
    batch_file: &Path,
    view: Option<u64>,
    supplied_fastpay_effects: Option<&[postfiat_types::FastPayVersionFenceV1]>,
) -> io::Result<BlockProposalFile> {
    crate::policy::check_bridge_at_tip(store.data_dir())?;
    let genesis = store.read_genesis()?;
    let (mut ledger, snapshot_tip_height) = read_fastpay_ledger_with_tip(store)?;
    let mut governance = store.read_governance()?;
    let shielded = store.read_shielded()?;
    let mut bridge = store.read_bridge()?;
    let batch = read_bridge_action_batch_file(batch_file)?;
    verify_bridge_action_batch_id(&genesis, &batch)?;
    let chain_tip = read_chain_tip_or_reconstruct_for_genesis(store, &genesis)?;
    crate::state_commitment::checkpoint_nav_parent(
        &store,
        &chain_tip,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
    )?;
    let fastpay_pre_state_effects = crate::account_block_budget::proposal_effects(
        store,
        &genesis,
        &governance,
        &mut ledger,
        &shielded,
        &batch,
        supplied_fastpay_effects,
        snapshot_tip_height,
    )?;
    let validator_registry =
        read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;

    let block_height = chain_tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let parent_hash = chain_tip.block_hash.clone();
    let due_activations = activate_due_validator_registry_updates_for_commit(
        store,
        &genesis,
        &mut governance,
        block_height,
    )?;
    let execution_validator_registry = due_activations
        .registry
        .as_ref()
        .unwrap_or(&validator_registry);

    let receipts = crate::account_direct::bridge(
        &genesis,
        &mut ledger,
        &shielded,
        &mut bridge,
        &governance,
        &batch,
        execution_validator_registry,
        &fastpay_pre_state_effects,
        crate::block_replay_wallet::FastPayFenceRules::at(&genesis, &governance, block_height),
    )?;
    let (proposed_ordered_batches, ordered_history) =
        proposed_ordered_state(store, &genesis, &governance, &batch.batch_id, block_height)?;
    build_block_proposal_from_state(BlockProposalPlan {
        genesis: &genesis,
        governance: &governance,
        ledger: &ledger,
        ordered_batches: &proposed_ordered_batches,
        ordered_history: ordered_history.as_ref(),
        shielded: &shielded,
        bridge: &bridge,
        block_height,
        parent_hash,
        view: view.unwrap_or(0),
        batch_kind: BATCH_KIND_BRIDGE,
        batch_id: &batch.batch_id,
        payload: &batch,
        receipts: &receipts,
        fastpay_pre_state_effects,
    })
}

#[cfg(test)]
mod burn5_tests {
    use super::*;

    #[test]
    fn heartbeat_batch_needs_genesis_activation_consensus_v2_and_its_own_height() {
        let domain = postfiat_mempool_dag::MempoolBatchDomain {
            chain_id: "postfiat-heartbeat-gate".to_string(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            root_accounts: false,
            account_verification_units: None,
            fastpay_compact_filings: false,
        };
        let heartbeat = postfiat_mempool_dag::build_heartbeat_batch(&domain, 5)
            .expect("heartbeat")
            .batch;
        let plain = postfiat_mempool_dag::build_transaction_batch(&domain, Vec::new())
            .expect("plain")
            .batch;
        let mut genesis = Genesis::new("postfiat-heartbeat-gate");
        // An existing chain: no activation, so a heartbeat batch is refused
        // and every other batch passes as before.
        assert!(require_heartbeat_batch_allowed(&genesis, &heartbeat, 5).is_err());
        assert!(require_heartbeat_batch_allowed(&genesis, &plain, 5).is_ok());
        genesis.heartbeat_block_activation_height = Some(3);
        // Consensus v2 must be active too.
        assert!(require_heartbeat_batch_allowed(&genesis, &heartbeat, 5).is_err());
        genesis.consensus_v2_activation_height = Some(1);
        assert!(require_heartbeat_batch_allowed(&genesis, &heartbeat, 5).is_ok());
        // Only at the height it names, and not before activation.
        assert!(require_heartbeat_batch_allowed(&genesis, &heartbeat, 6).is_err());
        let early = postfiat_mempool_dag::build_heartbeat_batch(&domain, 2)
            .expect("heartbeat 2")
            .batch;
        assert!(require_heartbeat_batch_allowed(&genesis, &early, 2).is_err());
    }

    #[test]
    fn latest_tx_id_follows_execution_order() {
        // MPL-02: FastLane primary is processed after atomic swaps, so with
        // both present the FastLane tail is the latest.
        let both = MempoolFamilyTails {
            atomic_swap: Some("swap-9"),
            fastlane_primary: Some("fastlane-3"),
            ..MempoolFamilyTails::default()
        };
        assert_eq!(latest_tx_id_in_execution_order(both), Some("fastlane-3"));
        let swap_only = MempoolFamilyTails {
            atomic_swap: Some("swap-9"),
            ..MempoolFamilyTails::default()
        };
        assert_eq!(latest_tx_id_in_execution_order(swap_only), Some("swap-9"));
        // Later families still win over both.
        let with_escrow = MempoolFamilyTails {
            transfers: Some("transfer-1"),
            atomic_swap: Some("swap-9"),
            fastlane_primary: Some("fastlane-3"),
            escrow: Some("escrow-2"),
            ..MempoolFamilyTails::default()
        };
        assert_eq!(
            latest_tx_id_in_execution_order(with_escrow),
            Some("escrow-2")
        );
        // Full precedence, last family first.
        let all = MempoolFamilyTails {
            transfers: Some("t"),
            payments_v2: Some("p"),
            asset: Some("a"),
            atomic_swap: Some("s"),
            fastlane_primary: Some("f"),
            escrow: Some("e"),
            nft: Some("n"),
            offer: Some("o"),
        };
        assert_eq!(latest_tx_id_in_execution_order(all), Some("o"));
        assert_eq!(
            latest_tx_id_in_execution_order(MempoolFamilyTails::default()),
            None
        );
    }

    // XR-02 (exchange-readiness review 2026-10-23): `verify_mempool` counts a
    // pending `issued_payment_v2` amount exactly like an `issued_payment`.
    #[test]
    fn verify_mempool_amount_counts_issued_payment_v2_like_issued_payment() {
        let payment = postfiat_types::IssuedPaymentOperation {
            from: format!("pf{}", "1".repeat(40)),
            to: format!("pf{}", "2".repeat(40)),
            issuer: format!("pf{}", "3".repeat(40)),
            asset_id: "ab".repeat(48),
            amount: 77,
        };
        let asset_transaction = |kind: &str, operation| SignedAssetTransaction {
            unsigned: postfiat_types::UnsignedAssetTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: "amount-test".to_string(),
                genesis_hash: String::new(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: kind.to_string(),
                signature_algorithm_id: String::new(),
                source: payment.from.clone(),
                fee: 1,
                sequence: 1,
                operation,
            },
            algorithm_id: String::new(),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        };
        let v1 = asset_transaction(
            postfiat_types::ISSUED_PAYMENT_TRANSACTION_KIND,
            AssetTransactionOperation::IssuedPayment(payment.clone()),
        );
        let v2 = asset_transaction(
            postfiat_types::ISSUED_PAYMENT_V2_TRANSACTION_KIND,
            AssetTransactionOperation::IssuedPaymentV2(postfiat_types::IssuedPaymentV2Operation {
                from: payment.from.clone(),
                to: payment.to.clone(),
                issuer: payment.issuer.clone(),
                asset_id: payment.asset_id.clone(),
                amount: payment.amount,
                memos: Vec::new(),
            }),
        );
        assert_eq!(asset_transaction_amount(&v1), 77);
        assert_eq!(asset_transaction_amount(&v2), 77);
    }

    // Quota guards inspect only sender identities, so these fixtures do not
    // carry signatures and are never submitted to an execution path.
    fn offer_entry(sender: &str, sequence: u64) -> MempoolOfferTransactionEntry {
        let transaction = SignedOfferTransaction {
            unsigned: postfiat_types::UnsignedOfferTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: "quota-test".to_string(),
                genesis_hash: String::new(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: "offer".to_string(),
                source: sender.to_string(),
                sequence,
                fee: 1,
                signature_algorithm_id: String::new(),
                operation: OfferTransactionOperation::OfferCancel(
                    postfiat_types::OfferCancelOperation {
                        offer_id: format!("cancel-{sequence}"),
                        owner: sender.to_string(),
                    },
                ),
            },
            algorithm_id: String::new(),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        };
        MempoolOfferTransactionEntry::new(format!("offer-{sender}-{sequence}"), transaction)
    }

    fn transfer_entry(sender: &str) -> MempoolEntry {
        let transfer = SignedTransfer {
            unsigned: postfiat_types::UnsignedTransfer {
                everyday_intent: None,
                chain_id: "quota-test".to_string(),
                genesis_hash: String::new(),
                protocol_version: 1,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: "transfer".to_string(),
                signature_algorithm_id: String::new(),
                from: sender.to_string(),
                to: "recipient".to_string(),
                amount: 1,
                sequence: MAX_MEMPOOL_PENDING_PER_SENDER as u64,
                fee: 1,
                orchard_deposit_binding: None,
            },
            algorithm_id: String::new(),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        };
        MempoolEntry::new(format!("transfer-{sender}"), transfer)
    }

    #[test]
    fn offer_sender_quota_is_enforced_at_admission() {
        let mut mempool = MempoolState::empty();
        for sequence in 0..MAX_MEMPOOL_PENDING_PER_SENDER {
            assert!(enforce_mempool_admission_limits(&mempool, "sender").is_ok());
            mempool
                .pending_offer_transactions
                .push(offer_entry("sender", sequence as u64));
        }
        assert!(enforce_mempool_state_limits(&mempool).is_ok());
        let error = enforce_mempool_admission_limits(&mempool, "sender")
            .expect_err("offers must occupy the sender's admission quota");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("sender pending limit"));
        assert!(enforce_mempool_admission_limits(&mempool, "other").is_ok());

        mempool
            .pending_offer_transactions
            .push(offer_entry("sender", MAX_MEMPOOL_PENDING_PER_SENDER as u64));
        assert!(enforce_mempool_state_limits(&mempool).is_err());
    }

    #[test]
    fn offers_share_the_sender_quota_with_transfers() {
        let mut mempool = MempoolState::empty();
        for sequence in 0..MAX_MEMPOOL_PENDING_PER_SENDER - 1 {
            mempool
                .pending_offer_transactions
                .push(offer_entry("sender", sequence as u64));
        }
        mempool.pending.push(transfer_entry("other"));
        assert!(enforce_mempool_admission_limits(&mempool, "sender").is_ok());
        mempool.pending.push(transfer_entry("sender"));
        assert!(enforce_mempool_state_limits(&mempool).is_ok());
        assert!(enforce_mempool_admission_limits(&mempool, "sender").is_err());
        assert!(enforce_mempool_admission_limits(&mempool, "other").is_ok());
    }
}

#[cfg(test)]
mod mempool_batch_tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    const SINK_RECIPIENT: &str = "pf0000000000000000000000000000000000000099";

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn root_control_service_over_four_rotations() {
        use postfiat_types::root_accounts::{
            RootAddress, MAX_PENDING_ROOT_CONTROLS as CAPACITY,
            MAX_ROOT_CONTROLS_PER_BATCH as SLOTS,
        };
        // Unsigned records exercise only local queue selection. The admission
        // integration test commits signed appointments through the block executor.
        fn record(bucket: usize, member: usize, height: u64) -> MempoolAssetTransactionEntry {
            let mut bytes = [0; 32];
            bytes[0] = bucket as u8;
            bytes[1] = member as u8;
            let source = RootAddress(bytes).to_string();
            let due = root_control_due_height(&source, height);
            let tx = SignedAssetTransaction {
                unsigned: postfiat_types::UnsignedAssetTransaction {
                    everyday_intent: None,
                    root_business: None,
                    chain_id: String::new(),
                    genesis_hash: String::new(),
                    protocol_version: 1,
                    address_namespace: String::new(),
                    transaction_kind: String::new(),
                    signature_algorithm_id: String::new(),
                    source: source.clone(),
                    fee: 0,
                    sequence: 1,
                    operation: AssetTransactionOperation::SetFastPayGuard(
                        postfiat_types::FastPayGuardEdit {
                            account: source.clone(),
                            epoch: 1,
                            enabled: true,
                            limit: None,
                        },
                    ),
                },
                algorithm_id: String::new(),
                public_key_hex: String::new(),
                signature_hex: String::new(),
            };
            let mut entry = MempoolAssetTransactionEntry::new(source, tx);
            entry.root_control_due_height = due;
            entry
        }
        let mut pool = MempoolState::empty();
        let start = 128;
        for bucket in 0..CAPACITY / SLOTS {
            for member in 0..SLOTS {
                pool.pending_asset_transactions
                    .push(record(bucket, member, start));
            }
        }
        let mut last_served = [start - 1; CAPACITY];
        let mut max_gap = 0;
        for height in start..start + 256 {
            let turn = height as usize % CAPACITY;
            // The fixed accounts refill first. One other account in every bucket
            // requests service at every height, including the farthest distance.
            let refills = (0..SLOTS).map(|m| ((turn + 14) % CAPACITY, m));
            let arrivals = (0..CAPACITY).rev().map(|d| ((turn + d) % CAPACITY, SLOTS));
            for (bucket, member) in refills.chain(arrivals) {
                let entry = record(bucket, member, height);
                if pool
                    .pending_asset_transactions
                    .iter()
                    .any(|e| e.tx_id == entry.tx_id)
                {
                    continue;
                }
                if pool.pending_asset_transactions.len() == CAPACITY {
                    let Some(index) = root_control_eviction(&pool, &entry.tx_id, height) else {
                        continue;
                    };
                    assert!(index >= SLOTS);
                    assert!(
                        pool.pending_asset_transactions[index].root_control_due_height
                            > entry.root_control_due_height
                    );
                    pool.pending_asset_transactions.remove(index);
                }
                pool.pending_asset_transactions.push(entry);
            }
            assert_eq!(pool.pending_asset_transactions.len(), CAPACITY);
            let mut candidates = pool.pending_asset_transactions.clone();
            order_root_controls(&mut candidates, height);
            for winner in &candidates[..SLOTS] {
                let addr = winner.tx_id.parse::<RootAddress>().unwrap();
                if usize::from(addr.0[1]) == SLOTS {
                    let last = &mut last_served[usize::from(addr.0[0])];
                    max_gap = max_gap.max(height - *last);
                    *last = height;
                }
                pool.pending_asset_transactions
                    .retain(|e| e.tx_id != winner.tx_id);
            }
        }
        // One full rotation plus at most one full queue of already-due ties.
        let bound = (CAPACITY + CAPACITY.div_ceil(SLOTS)) as u64;
        assert!(max_gap <= bound);
        assert!(last_served.iter().all(|last| start + 255 - last <= bound));
        eprintln!("256 full batches, all 64 challenger buckets served, longest gap {max_gap}");
    }

    fn fresh_mempool_test_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let suffix = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "postfiat-mempool-batch-{label}-{}-{suffix}",
            std::process::id(),
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test dir");
        dir
    }

    #[test]
    fn proof_slots_rank_senders_by_head_fee_then_head_id() {
        let proof = |source: &str, sequence, fee, id: &str| {
            let operation =
                AssetTransactionOperation::ArcHeaderSync(postfiat_types::ArcHeaderSyncOperation {
                    submitter: source.into(),
                    policy_hash: "00".repeat(48),
                    route_epoch: 1,
                    proof: vec![1],
                    public_values: vec![1],
                });
            let tx = SignedAssetTransaction {
                unsigned: postfiat_types::UnsignedAssetTransaction {
                    everyday_intent: None,
                    root_business: None,
                    chain_id: String::new(),
                    genesis_hash: String::new(),
                    protocol_version: 1,
                    address_namespace: String::new(),
                    transaction_kind: String::new(),
                    signature_algorithm_id: String::new(),
                    source: source.into(),
                    fee,
                    sequence,
                    operation,
                },
                algorithm_id: String::new(),
                public_key_hex: String::new(),
                signature_hex: String::new(),
            };
            MempoolAssetTransactionEntry::new(id.to_owned(), tx)
        };
        let mut entries = vec![
            proof("low", 1, 10, "low-head"),
            proof("high", 1, 50, "b"),
            proof("low", 2, 1000, "expensive-tail"),
            proof("tie", 1, 50, "a"),
            proof("low", 3, 10, "third"),
            proof("low", 4, 10, "fourth"),
        ];
        order_proof_senders(&mut entries);
        let ids = entries.iter().map(|e| e.tx_id.as_str()).collect::<Vec<_>>();
        assert_eq!(
            ids,
            ["a", "b", "low-head", "expensive-tail", "third", "fourth"]
        );
    }

    fn init_single_node(label: &str) -> PathBuf {
        let data_dir = fresh_mempool_test_dir(label);
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-mempool-batch-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");
        data_dir
    }

    fn create_funded_key(data_dir: &Path, name: &str, amount: u64) -> DevKeyFile {
        let key = create_dev_key_file().expect("create key");
        let key_path = data_dir.join(format!("{name}.key.json"));
        fs::write(
            &key_path,
            serde_json::to_string_pretty(&key).expect("serialize key"),
        )
        .expect("write key");
        set_private_file_permissions(&key_path).expect("key permissions");
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.to_path_buf(),
            key_file: None,
            to: key.address.clone(),
            amount,
        })
        .expect("submit funding transfer");
        let batch_file = data_dir.join(format!("fund-{name}.batch.json"));
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data_dir.to_path_buf(),
            batch_file: batch_file.clone(),
            max_transactions: 8,
        })
        .expect("batch funding transfer");
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.to_path_buf(),
            batch_file,
            certificate_file: None,
        })
        .expect("apply funding batch");
        assert!(
            receipts.iter().all(|receipt| receipt.accepted),
            "funding receipts must all succeed: {receipts:?}"
        );
        key
    }

    fn sign_payment_v2(
        genesis: &Genesis,
        ledger: &LedgerState,
        key: &DevKeyFile,
        to: &str,
        amount: u64,
        sequence: u64,
        memo_data_hex: &str,
    ) -> SignedPaymentV2 {
        let private_key = hex_to_bytes(&key.private_key_hex).expect("private key bytes");
        let memo = postfiat_types::PaymentMemo {
            memo_type: "74657374".to_string(),
            memo_format: String::new(),
            memo_data: memo_data_hex.to_string(),
        };
        let mut fee = postfiat_execution::MIN_TRANSFER_FEE;
        for _ in 0..8 {
            let unsigned = UnsignedPaymentV2 {
                everyday_intent: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(genesis),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                from: key.address.clone(),
                to: to.to_string(),
                amount,
                fee,
                sequence,
                memos: vec![memo.clone()],
            };
            let signature =
                ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign payment_v2");
            let signed = SignedPaymentV2 {
                unsigned,
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: key.public_key_hex.clone(),
                signature_hex: bytes_to_hex(&signature),
            };
            let minimum = postfiat_execution::minimum_payment_v2_fee_for_ledger(ledger, &signed);
            if fee >= minimum {
                return signed;
            }
            fee = minimum;
        }
        panic!("payment_v2 minimum fee did not converge");
    }

    #[test]
    fn compact_payload_tracker_matches_mempool_dag_serialization_and_sender_sort_preserves_slots() {
        let domain = MempoolBatchDomain {
            chain_id: "postfiat-tracker-test".to_string(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            root_accounts: false,
            account_verification_units: None,
            fastpay_compact_filings: false,
        };
        let mut tracker = CompactBatchPayloadTracker::new(&domain).expect("tracker");

        let make_transfer = |from: &str, seq: u64| SignedTransfer {
            unsigned: UnsignedTransfer {
                everyday_intent: None,
                chain_id: domain.chain_id.clone(),
                genesis_hash: domain.genesis_hash.clone(),
                protocol_version: domain.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                from: from.to_string(),
                to: SINK_RECIPIENT.to_string(),
                amount: 10,
                fee: 1,
                sequence: seq,
                orchard_deposit_binding: None,
            },
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: "11".repeat(32),
            signature_hex: "22".repeat(64),
        };

        let t1 = make_transfer("alice", 1);
        let t2 = make_transfer("bob", 1);
        let t1_bytes = compact_json_bytes(&t1).expect("t1 bytes");
        let projected_one = tracker.projected_bytes(BatchPayloadFamily::Transfer, t1_bytes);
        let actual_one = serde_json::to_vec(&(
            domain.chain_id.as_str(),
            domain.genesis_hash.as_str(),
            domain.protocol_version,
            &[t1.clone()][..],
        ))
        .expect("payload 1")
        .len();
        assert_eq!(projected_one, actual_one);
        tracker.record(BatchPayloadFamily::Transfer, t1_bytes);

        let t2_bytes = compact_json_bytes(&t2).expect("t2 bytes");
        let projected_two = tracker.projected_bytes(BatchPayloadFamily::Transfer, t2_bytes);
        let actual_two = serde_json::to_vec(&(
            domain.chain_id.as_str(),
            domain.genesis_hash.as_str(),
            domain.protocol_version,
            &[t1.clone(), t2.clone()][..],
        ))
        .expect("payload 2")
        .len();
        assert_eq!(projected_two, actual_two);
        tracker.record(BatchPayloadFamily::Transfer, t2_bytes);

        let p1 = SignedPaymentV2 {
            unsigned: UnsignedPaymentV2 {
                everyday_intent: None,
                chain_id: domain.chain_id.clone(),
                genesis_hash: domain.genesis_hash.clone(),
                protocol_version: domain.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                from: "carol".to_string(),
                to: SINK_RECIPIENT.to_string(),
                amount: 25,
                fee: 2,
                sequence: 1,
                memos: Vec::new(),
            },
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: "33".repeat(32),
            signature_hex: "44".repeat(64),
        };
        let p1_bytes = compact_json_bytes(&p1).expect("p1 bytes");
        let projected_mixed = tracker.projected_bytes(BatchPayloadFamily::PaymentV2, p1_bytes);
        let actual_mixed = serde_json::to_vec(&(
            domain.chain_id.as_str(),
            domain.genesis_hash.as_str(),
            domain.protocol_version,
            &[t1, t2][..],
            &[p1][..],
        ))
        .expect("mixed payload")
        .len();
        assert_eq!(projected_mixed, actual_mixed);

        // Verify in-place per-sender sorting preserves cross-sender slots and
        // is stable for duplicate sequences.
        let mut items = vec![
            ("alice", 3u64, "a3"),
            ("bob", 2, "b2"),
            ("alice", 1, "a1-first"),
            ("carol", 1, "c1"),
            ("bob", 1, "b1"),
            ("alice", 1, "a1-second"),
            ("alice", 2, "a2"),
        ];
        assert!(sort_same_sender_entries_by_sequence(&mut items, |item| {
            Some((item.0, item.1))
        }));
        let labels: Vec<&str> = items.iter().map(|item| item.2).collect();
        assert_eq!(
            labels,
            vec!["a1-first", "b1", "a1-second", "c1", "b2", "a2", "a3",]
        );
        // Calling a second time reports no movement.
        assert!(!sort_same_sender_entries_by_sequence(&mut items, |item| {
            Some((item.0, item.1))
        }));
    }

    #[test]
    fn compact_payload_cap_chunks_mempool_transfers_under_one_mib() {
        let data_dir = init_single_node("compact-1mib");
        let store = NodeStore::new(&data_dir);
        let faucet = read_transfer_key_file(&data_dir, None).expect("faucet key");
        let second_sender = create_funded_key(&data_dir, "second-sender", 50_000_000);
        // Pre-create SINK_RECIPIENT so all queued transfers pay standard fees.
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: None,
            to: SINK_RECIPIENT.to_string(),
            amount: 10_000,
        })
        .expect("fund sink");
        let sink_batch = data_dir.join("fund-sink.batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: sink_batch.clone(),
            max_transactions: 8,
        })
        .expect("batch sink");
        apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: sink_batch,
            certificate_file: None,
        })
        .expect("apply sink");

        let genesis = store.read_genesis().expect("genesis");
        let block_height = next_block_height_from_chain_tip(&store, &genesis).expect("height");
        let bridge_governance = store.read_governance().expect("compat");
        let compatibility =
            asset_execution_compatibility_from_store(&store, &bridge_governance).expect("compat");
        let mut dry_run_ledger = read_fastpay_ledger(&store).expect("ledger");
        let mut faucet_seq = dry_run_ledger
            .account(&faucet.address)
            .expect("faucet account")
            .sequence;
        let mut second_seq = dry_run_ledger
            .account(&second_sender.address)
            .expect("second sender account")
            .sequence;

        // 55 transfers per sender = 110 real signed transfers (~1.21 MiB compact
        // JSON, strictly above the 1 MiB MAX_BATCH_PAYLOAD_BYTES cap while well
        // below the 2_000_000 escaped max_block_bytes cap).
        let per_sender = 55usize;
        let mut mempool = MempoolState::empty();
        for _ in 0..per_sender {
            faucet_seq += 1;
            let tx_a = build_signed_transfer_for_key(
                &genesis,
                &dry_run_ledger,
                &faucet,
                SINK_RECIPIENT.to_string(),
                10,
                faucet_seq,
            )
            .expect("sign faucet transfer");
            let receipt_a = execute_transfer_with_compatibility(
                &genesis,
                &mut dry_run_ledger,
                &tx_a,
                block_height,
                compatibility,
            );
            assert!(receipt_a.accepted, "{receipt_a:?}");
            mempool
                .pending
                .push(MempoolEntry::new(transfer_tx_id(&tx_a), tx_a));

            second_seq += 1;
            let tx_b = build_signed_transfer_for_key(
                &genesis,
                &dry_run_ledger,
                &second_sender,
                SINK_RECIPIENT.to_string(),
                10,
                second_seq,
            )
            .expect("sign second transfer");
            let receipt_b = execute_transfer_with_compatibility(
                &genesis,
                &mut dry_run_ledger,
                &tx_b,
                block_height,
                compatibility,
            );
            assert!(receipt_b.accepted, "{receipt_b:?}");
            mempool
                .pending
                .push(MempoolEntry::new(transfer_tx_id(&tx_b), tx_b));
        }

        let total_transfers = per_sender * 2;
        let domain = mempool_batch_domain(&genesis);
        let all_transfers: Vec<SignedTransfer> = mempool
            .pending
            .iter()
            .map(|entry| entry.transfer.clone())
            .collect();
        let full_compact_len = serde_json::to_vec(&(
            domain.chain_id.as_str(),
            domain.genesis_hash.as_str(),
            domain.protocol_version,
            &all_transfers,
        ))
        .expect("full compact payload")
        .len();
        assert!(
            full_compact_len > postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES,
            "test fixture must exceed 1 MiB compact payload limit (got {full_compact_len} bytes)"
        );

        let original_ids: Vec<String> = mempool
            .pending
            .iter()
            .map(|entry| entry.tx_id.clone())
            .collect();
        store.write_mempool(&mempool).expect("write mempool");

        // Call with DEFAULT_MAX_BLOCK_BYTES (2_000_000): before the fix, the
        // escaped byte limit did not stop before 1 MiB compact JSON and
        // `build_mixed_transaction_batch_with_atomic_swaps` crashed.
        let batch_one_file = data_dir.join("compact-cap-1.batch.json");
        let batch_one = create_mempool_batch_with_max_bytes(
            MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: batch_one_file.clone(),
                max_transactions: MAX_BATCH_TRANSACTIONS,
            },
            Some(2_000_000),
        )
        .expect("first chunk must succeed under 1 MiB compact payload cap");
        let batch_one_count = batch_one.transactions.len();
        assert!(batch_one_count > 0 && batch_one_count < total_transfers);

        let batch_one_compact_len = serde_json::to_vec(&(
            domain.chain_id.as_str(),
            domain.genesis_hash.as_str(),
            domain.protocol_version,
            &batch_one.transactions,
        ))
        .expect("batch one compact payload")
        .len();
        assert!(
            batch_one_compact_len <= postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES,
            "batch one compact payload {batch_one_compact_len} exceeded {}",
            postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES
        );
        postfiat_mempool_dag::reference_for_batch(&domain, &batch_one)
            .expect("batch one must pass mempool_dag reference check");

        let remaining_after_one = store.read_mempool().expect("remaining mempool");
        assert_eq!(
            batch_one_count + remaining_after_one.pending.len(),
            total_transfers
        );
        let remaining_ids: Vec<String> = remaining_after_one
            .pending
            .iter()
            .map(|entry| entry.tx_id.clone())
            .collect();
        assert_eq!(
            remaining_ids,
            original_ids[batch_one_count..],
            "deferred entries must stay in original consecutive order"
        );

        let receipts_one = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_one_file,
            certificate_file: None,
        })
        .expect("apply batch one");
        assert_eq!(receipts_one.len(), batch_one_count);
        assert!(receipts_one.iter().all(|receipt| receipt.accepted));

        // Second call cleanly batches the remaining queued transfers.
        let batch_two_file = data_dir.join("compact-cap-2.batch.json");
        let batch_two = create_mempool_batch_with_max_bytes(
            MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: batch_two_file.clone(),
                max_transactions: MAX_BATCH_TRANSACTIONS,
            },
            Some(2_000_000),
        )
        .expect("second chunk must batch the remainder");
        assert_eq!(
            batch_two.transactions.len(),
            total_transfers - batch_one_count
        );
        assert!(store.read_mempool().expect("mempool after two").is_empty());

        let receipts_two = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_two_file,
            certificate_file: None,
        })
        .expect("apply batch two");
        assert_eq!(receipts_two.len(), batch_two.transactions.len());
        assert!(receipts_two.iter().all(|receipt| receipt.accepted));

        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn same_sender_out_of_order_sequences_batch_in_order_with_cumulative_balance_check() {
        let data_dir = init_single_node("out-of-order-seq");
        let store = NodeStore::new(&data_dir);
        // Fund sink first so transfers do not pay account-creation fees.
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: None,
            to: SINK_RECIPIENT.to_string(),
            amount: 10_000,
        })
        .expect("fund sink");
        let sink_batch = data_dir.join("fund-sink.batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: sink_batch.clone(),
            max_transactions: 8,
        })
        .expect("batch sink");
        apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: sink_batch,
            certificate_file: None,
        })
        .expect("apply sink");

        let alice = create_funded_key(&data_dir, "alice", 200_000);
        let bob = create_funded_key(&data_dir, "bob", 200_000);

        let genesis = store.read_genesis().expect("genesis");
        let block_height = next_block_height_from_chain_tip(&store, &genesis).expect("height");
        let bridge_governance = store.read_governance().expect("compat");
        let compatibility =
            asset_execution_compatibility_from_store(&store, &bridge_governance).expect("compat");
        let mut dry_run_ledger = read_fastpay_ledger(&store).expect("ledger");

        let mut alice_entries = Vec::new();
        for seq in 1..=3u64 {
            let tx = build_signed_transfer_for_key(
                &genesis,
                &dry_run_ledger,
                &alice,
                SINK_RECIPIENT.to_string(),
                1_000,
                seq,
            )
            .expect("sign alice transfer");
            let receipt = execute_transfer_with_compatibility(
                &genesis,
                &mut dry_run_ledger,
                &tx,
                block_height,
                compatibility,
            );
            assert!(receipt.accepted, "{receipt:?}");
            alice_entries.push(MempoolEntry::new(transfer_tx_id(&tx), tx));
        }
        // Alice seq 4 asks for 198_000 (< initial 200_000 balance, but exceeding
        // her remaining balance/reserve after seq 1..=3 execute cumulatively).
        let alice_overdraft = build_signed_transfer_for_key(
            &genesis,
            &dry_run_ledger,
            &alice,
            SINK_RECIPIENT.to_string(),
            198_000,
            4,
        )
        .expect("sign alice overdraft");
        let alice_overdraft_entry =
            MempoolEntry::new(transfer_tx_id(&alice_overdraft), alice_overdraft);

        let mut bob_entries = Vec::new();
        for seq in 1..=2u64 {
            let tx = build_signed_transfer_for_key(
                &genesis,
                &dry_run_ledger,
                &bob,
                SINK_RECIPIENT.to_string(),
                500,
                seq,
            )
            .expect("sign bob transfer");
            let receipt = execute_transfer_with_compatibility(
                &genesis,
                &mut dry_run_ledger,
                &tx,
                block_height,
                compatibility,
            );
            assert!(receipt.accepted, "{receipt:?}");
            bob_entries.push(MempoolEntry::new(transfer_tx_id(&tx), tx));
        }

        // Deliberately scramble each sender's sequences while interleaving alice and bob:
        // [alice:3, bob:2, alice:1, bob:1, alice:4(overdraft), alice:2]
        let mut mempool = MempoolState::empty();
        mempool.pending.push(alice_entries[2].clone());
        mempool.pending.push(bob_entries[1].clone());
        mempool.pending.push(alice_entries[0].clone());
        mempool.pending.push(bob_entries[0].clone());
        mempool.pending.push(alice_overdraft_entry);
        mempool.pending.push(alice_entries[1].clone());
        store
            .write_mempool(&mempool)
            .expect("write scrambled mempool");

        let batch_file = data_dir.join("ordered.batch.json");
        let batch = create_mempool_batch_with_max_bytes(
            MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: batch_file.clone(),
                max_transactions: 16,
            },
            Some(2_000_000),
        )
        .expect("batch scrambled sequences");

        // All 5 valid transfers execute in one block in slot-preserving ascending
        // sequence order, and alice:4 is rejected by cumulative balance checks.
        let ordered_pairs: Vec<(String, u64)> = batch
            .transactions
            .iter()
            .map(|tx| (tx.unsigned.from.clone(), tx.unsigned.sequence))
            .collect();
        assert_eq!(
            ordered_pairs,
            vec![
                (alice.address.clone(), 1),
                (bob.address.clone(), 1),
                (alice.address.clone(), 2),
                (bob.address.clone(), 2),
                (alice.address.clone(), 3),
            ]
        );
        assert!(
            store
                .read_mempool()
                .expect("mempool after batch")
                .is_empty(),
            "accepted and overdraft entries should both be removed from mempool"
        );

        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .expect("apply ordered batch");
        assert_eq!(receipts.len(), 5);
        assert!(receipts.iter().all(|receipt| receipt.accepted));

        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn prune_unexecutable_sorts_same_sender_sequences_without_dropping_valid_entries() {
        let data_dir = init_single_node("prune-sort");
        let store = NodeStore::new(&data_dir);
        let alice = create_funded_key(&data_dir, "alice", 500_000);
        let bob = create_funded_key(&data_dir, "bob", 500_000);

        let genesis = store.read_genesis().expect("genesis");
        let block_height = next_block_height_from_chain_tip(&store, &genesis).expect("height");
        let bridge_governance = store.read_governance().expect("compat");
        let compatibility =
            asset_execution_compatibility_from_store(&store, &bridge_governance).expect("compat");
        let mut dry_run_ledger = read_fastpay_ledger(&store).expect("ledger");

        let a1 = build_signed_transfer_for_key(
            &genesis,
            &dry_run_ledger,
            &alice,
            SINK_RECIPIENT.to_string(),
            1_000,
            1,
        )
        .expect("a1");
        assert!(
            execute_transfer_with_compatibility(
                &genesis,
                &mut dry_run_ledger,
                &a1,
                block_height,
                compatibility,
            )
            .accepted
        );
        let a2 = build_signed_transfer_for_key(
            &genesis,
            &dry_run_ledger,
            &alice,
            SINK_RECIPIENT.to_string(),
            1_000,
            2,
        )
        .expect("a2");
        assert!(
            execute_transfer_with_compatibility(
                &genesis,
                &mut dry_run_ledger,
                &a2,
                block_height,
                compatibility,
            )
            .accepted
        );
        let b1 = build_signed_transfer_for_key(
            &genesis,
            &dry_run_ledger,
            &bob,
            SINK_RECIPIENT.to_string(),
            1_000,
            1,
        )
        .expect("b1");
        assert!(
            execute_transfer_with_compatibility(
                &genesis,
                &mut dry_run_ledger,
                &b1,
                block_height,
                compatibility,
            )
            .accepted
        );

        let mut mempool = MempoolState::empty();
        mempool
            .pending
            .push(MempoolEntry::new(transfer_tx_id(&a2), a2));
        mempool
            .pending
            .push(MempoolEntry::new(transfer_tx_id(&b1), b1));
        mempool
            .pending
            .push(MempoolEntry::new(transfer_tx_id(&a1), a1));
        store
            .write_mempool(&mempool)
            .expect("write scrambled mempool");

        let removed = prune_unexecutable_mempool_entries(&data_dir).expect("prune");
        assert_eq!(removed, 0, "valid out-of-order entries must not be dropped");

        let repaired = store.read_mempool().expect("repaired mempool");
        let ordered_pairs: Vec<(String, u64)> = repaired
            .pending
            .iter()
            .map(|entry| {
                (
                    entry.transfer.unsigned.from.clone(),
                    entry.transfer.unsigned.sequence,
                )
            })
            .collect();
        assert_eq!(
            ordered_pairs,
            vec![
                (alice.address.clone(), 1),
                (bob.address.clone(), 1),
                (alice.address.clone(), 2),
            ]
        );
        verify_mempool(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("repaired mempool must verify cleanly");

        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn byte_cap_overflow_preserves_remaining_entries_across_families() {
        let data_dir = init_single_node("cross-family-cap");
        let store = NodeStore::new(&data_dir);
        let alice = create_funded_key(&data_dir, "alice", 500_000);
        let bob = create_funded_key(&data_dir, "bob", 500_000);

        let genesis = store.read_genesis().expect("genesis");
        let block_height = next_block_height_from_chain_tip(&store, &genesis).expect("height");
        let bridge_governance = store.read_governance().expect("compat");
        let compatibility =
            asset_execution_compatibility_from_store(&store, &bridge_governance).expect("compat");
        let mut dry_run_ledger = read_fastpay_ledger(&store).expect("ledger");

        // Queue 2 plain transfers for alice (seq 1, 2) and 2 payment_v2 entries for
        // bob (seq 1, 2) in the same mempool.
        let mut mempool = MempoolState::empty();
        for seq in 1..=2u64 {
            let tx = build_signed_transfer_for_key(
                &genesis,
                &dry_run_ledger,
                &alice,
                SINK_RECIPIENT.to_string(),
                1_000,
                seq,
            )
            .expect("alice transfer");
            assert!(
                execute_transfer_with_compatibility(
                    &genesis,
                    &mut dry_run_ledger,
                    &tx,
                    block_height,
                    compatibility,
                )
                .accepted
            );
            mempool
                .pending
                .push(MempoolEntry::new(transfer_tx_id(&tx), tx));
        }
        for seq in 1..=2u64 {
            let payment = sign_payment_v2(
                &genesis,
                &dry_run_ledger,
                &bob,
                SINK_RECIPIENT,
                1_000,
                seq,
                "aabbccdd",
            );
            assert!(
                execute_payment_v2_with_compatibility(
                    &genesis,
                    &mut dry_run_ledger,
                    &payment,
                    block_height,
                    compatibility,
                )
                .accepted
            );
            mempool.pending_payment_v2.push(MempoolPaymentV2Entry::new(
                payment_v2_tx_id(&payment),
                payment,
            ));
        }
        store.write_mempool(&mempool).expect("write mixed mempool");

        // First, overflow inside the `pending` transfer family (cap fits only 1
        // transfer): verify both the second transfer AND both payment_v2 entries
        // remain intact in mempool, then restore the full mixed mempool.
        let t1_bytes = escaped_json_entry_bytes(&mempool.pending[0].transfer).expect("t1 bytes");
        let cap_for_one = 1024 + t1_bytes;
        let single_family_overflow_file = data_dir.join("mixed-overflow-transfer.batch.json");
        let batch_zero = create_mempool_batch_with_max_bytes(
            MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: single_family_overflow_file,
                max_transactions: 16,
            },
            Some(cap_for_one),
        )
        .expect("single transfer cap batch");
        assert_eq!(batch_zero.transactions.len(), 1);
        assert!(batch_zero.payments_v2.is_empty());
        let after_zero = store
            .read_mempool()
            .expect("mempool after transfer-family overflow");
        assert_eq!(
            after_zero.pending.len(),
            1,
            "second transfer must remain queued after byte-cap overflow"
        );
        assert_eq!(after_zero.pending[0].transfer.unsigned.sequence, 2);
        assert_eq!(
            after_zero.pending_payment_v2.len(),
            2,
            "all payment_v2 entries must remain queued when transfer family overflows byte cap"
        );
        store
            .write_mempool(&mempool)
            .expect("restore mixed mempool");

        // Next, pick a byte cap that fits both transfers + 1 payment_v2,
        // overflowing on the second payment_v2.
        let t2_bytes = escaped_json_entry_bytes(&mempool.pending[1].transfer).expect("t2 bytes");
        let p1_bytes =
            escaped_json_entry_bytes(&mempool.pending_payment_v2[0].payment).expect("p1 bytes");
        let cap_for_three = 1024 + t1_bytes + t2_bytes + p1_bytes;

        let batch_one_file = data_dir.join("mixed-1.batch.json");
        let batch_one = create_mempool_batch_with_max_bytes(
            MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: batch_one_file.clone(),
                max_transactions: 16,
            },
            Some(cap_for_three),
        )
        .expect("mixed batch one");
        assert_eq!(batch_one.transactions.len(), 2);
        assert_eq!(batch_one.payments_v2.len(), 1);

        let after_one = store.read_mempool().expect("mempool after batch one");
        assert!(after_one.pending.is_empty());
        assert_eq!(
            after_one.pending_payment_v2.len(),
            1,
            "overflowing payment_v2 entry must remain queued"
        );
        assert_eq!(after_one.pending_payment_v2[0].payment.unsigned.sequence, 2);

        let receipts_one = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_one_file,
            certificate_file: None,
        })
        .expect("apply mixed batch one");
        assert_eq!(receipts_one.len(), 3);
        assert!(receipts_one.iter().all(|receipt| receipt.accepted));

        // Now verify the second payment_v2 batches and applies cleanly.
        let batch_two_file = data_dir.join("mixed-2.batch.json");
        let batch_two = create_mempool_batch_with_max_bytes(
            MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: batch_two_file.clone(),
                max_transactions: 16,
            },
            Some(cap_for_three),
        )
        .expect("mixed batch two");
        assert!(batch_two.transactions.is_empty());
        assert_eq!(batch_two.payments_v2.len(), 1);
        assert_eq!(batch_two.payments_v2[0].unsigned.sequence, 2);
        assert!(store.read_mempool().expect("final mempool").is_empty());

        let receipts_two = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_two_file,
            certificate_file: None,
        })
        .expect("apply mixed batch two");
        assert_eq!(receipts_two.len(), 1);
        assert!(receipts_two[0].accepted);

        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn retaining_mempool_batch_keeps_selected_entries_and_admits_next_sender_sequence() {
        let data_dir = init_single_node("retain-pending");
        let store = NodeStore::new(&data_dir);
        let alice = create_funded_key(&data_dir, "alice", 500_000);
        let quote = |from: &str| {
            transfer_fee_quote(TransferFeeQuoteOptions {
                data_dir: data_dir.clone(),
                from: from.to_string(),
                to: SINK_RECIPIENT.to_string(),
                amount: 1_000,
                sequence: None,
                memo_type: None,
                memo_format: None,
                memo_data: None,
            })
        };
        let alice_key_file = data_dir.join("alice.key.json");

        let tx1 = submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(alice_key_file.clone()),
            to: SINK_RECIPIENT.to_string(),
            amount: 1_000,
        })
        .expect("admit tx1");
        assert_eq!(tx1.transfer.unsigned.sequence, 1);

        // Inject an unexecutable entry (sequence gap) alongside tx1 to verify
        // retaining batch selection still prunes invalid entries while keeping
        // selected in-flight entries.
        let genesis = store.read_genesis().expect("genesis");
        let ledger = read_fastpay_ledger(&store).expect("ledger");
        let invalid_tx = build_signed_transfer_for_key(
            &genesis,
            &ledger,
            &alice,
            SINK_RECIPIENT.to_string(),
            1_000,
            99,
        )
        .expect("build invalid seq 99");
        let invalid_tx_id = transfer_tx_id(&invalid_tx);
        let mut seeded = store.read_mempool().expect("mempool");
        seeded
            .pending
            .push(MempoolEntry::new(invalid_tx_id.clone(), invalid_tx));
        store.write_mempool(&seeded).expect("write seeded mempool");

        let gap = quote(&alice.address).expect_err("sequence 99 is still a gap");
        assert!(gap.to_string().contains(&invalid_tx_id), "{gap}");

        let batch_file = data_dir.join("retained.batch.json");
        let batch = create_mempool_batch_with_max_bytes_retaining_pending(
            MempoolBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: batch_file.clone(),
                max_transactions: 8,
            },
            Some(2_000_000),
        )
        .expect("create retaining batch");
        assert_eq!(batch.transactions.len(), 1);
        assert_eq!(transfer_tx_id(&batch.transactions[0]), tx1.tx_id);

        let after_batch = store.read_mempool().expect("mempool after retaining batch");
        assert_eq!(
            after_batch.pending.len(),
            1,
            "selected tx1 must stay pending while invalid seq 99 is dropped"
        );
        assert_eq!(after_batch.pending[0].tx_id, tx1.tx_id);
        let base_seq = ledger
            .account(&alice.address)
            .expect("alice account")
            .sequence;
        assert_eq!(
            next_pending_sender_sequence(&after_batch, &alice.address, base_seq)
                .expect("next pending sequence"),
            2
        );

        // While tx1 is still in-flight, admitting tx2 uses sequence 2 cleanly.
        let tx2 = submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(alice_key_file),
            to: SINK_RECIPIENT.to_string(),
            amount: 1_000,
        })
        .expect("admit tx2 while tx1 is in-flight");
        assert_eq!(tx2.transfer.unsigned.sequence, 2);

        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .expect("apply batch containing tx1");
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted);

        // A quote can see the new ledger before the validator prunes tx1.
        let alice_quote = quote(&alice.address).expect("quote with tx1 still listed");
        assert_eq!(alice_quote.sender_sequence, 1);
        assert_eq!(alice_quote.sequence, 3);
        assert_eq!(alice_quote.mempool_pending_for_sender, 1);
        let faucet = read_transfer_key_file(&data_dir, None).expect("faucet key");
        let other_quote = quote(&faucet.address).expect("quote for an unrelated sender");

        let pruned = prune_unexecutable_mempool_entries(&data_dir).expect("post-commit prune");
        assert_eq!(pruned, 1, "post-commit prune must drop committed tx1");
        let after_prune = store.read_mempool().expect("mempool after prune");
        assert_eq!(after_prune.pending.len(), 1);
        assert_eq!(after_prune.pending[0].tx_id, tx2.tx_id);
        assert_eq!(
            alice_quote,
            quote(&alice.address).expect("quote after prune")
        );
        assert_eq!(
            other_quote,
            quote(&faucet.address).expect("other quote after prune")
        );
        verify_mempool(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("remaining mempool must verify cleanly");

        // Even when tx1 is skipped, a later gap must still block the quote.
        store
            .write_mempool(&seeded)
            .expect("restore tx1 and sequence 99");
        let gap = quote(&alice.address).expect_err("gap after committed tx1");
        assert!(gap.to_string().contains(&invalid_tx_id), "{gap}");

        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn prune_unexecutable_mempool_entries_purges_committed_idempotent_fastlane_primary() {
        for (label, transactional) in [
            ("fastlane-idempotent-legacy", false),
            ("fastlane-idempotent-redb", true),
        ] {
            let data_dir = fresh_mempool_test_dir(label);
            // Exercise pre-activation idempotence. After activation the sponsor
            // sequence itself makes the committed transaction non-replayable.
            let mut genesis = Genesis::for_new_chain("postfiat-mempool-fastlane-test", 4);
            genesis.fee_schedule_v1_activation_height = Some(100);
            if transactional {
                genesis.consensus_v2_activation_height = Some(100);
                genesis.ordered_history_v2_activation_height = Some(1);
            }
            crate::lifecycle_queries::init_with_genesis(
                data_dir.clone(),
                "validator-0".into(),
                genesis,
            )
            .expect("init pre-activation node");

            let store = NodeStore::new(&data_dir);
            let genesis = store.read_genesis().expect("genesis");
            let genesis_digest: [u8; 48] = hex_to_bytes(&genesis_hash(&genesis))
                .expect("genesis hash bytes")
                .try_into()
                .expect("48-byte genesis hash");
            let keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE))
                .expect("validator keys");
            let mut validators = keys
                .validators
                .iter()
                .map(|record| postfiat_types::FastSwapValidatorV1 {
                    validator_id: record.node_id.clone(),
                    public_key: hex_to_bytes(&record.public_key_hex).expect("pubkey"),
                })
                .collect::<Vec<_>>();
            validators.sort_by(|left, right| left.validator_id.cmp(&right.validator_id));
            let mut committee = postfiat_types::FastSwapCommitteeV1 {
                domain: postfiat_types::FastSwapCommitteeDomainV1 {
                    chain: postfiat_types::FastSwapChainDomainV1 {
                        chain_id: genesis.chain_id.clone(),
                        genesis_hash: postfiat_types::FastSwapOpaqueHashV1(genesis_digest),
                        protocol_version: genesis.protocol_version,
                    },
                    fastswap_schema_version: postfiat_types::FASTSWAP_SCHEMA_VERSION_V1,
                    committee_epoch: 1,
                    committee_root: postfiat_types::FastSwapCommitteeRootV1::ZERO,
                    validator_count: 4,
                    quorum: 3,
                },
                validators,
            };
            committee.domain.committee_root = committee.computed_root().expect("committee root");

            if transactional {
                let payload = postfiat_types::FastSwapGovernanceBootstrapPayloadV1 {
                    issuer_approvals: Vec::new(),
                    committee: committee.clone(),
                    asset_rules: Vec::new(),
                    policies: Vec::new(),
                    activation_height: 20,
                };
                let payload_file = data_dir.join("fastswap-bootstrap-payload.json");
                fs::write(
                    &payload_file,
                    serde_json::to_vec_pretty(&payload).expect("serialize bootstrap payload"),
                )
                .expect("write bootstrap payload");
                let amendment_file = data_dir.join("fastswap-bootstrap-amendment.json");
                let gov_batch_file = data_dir.join("fastswap-bootstrap-batch.json");
                let validator_ids = (0..4)
                    .map(|index| format!("validator-{index}"))
                    .collect::<Vec<_>>();
                create_fastswap_governance_bootstrap(FastSwapGovernanceBootstrapOptions {
                    data_dir: data_dir.clone(),
                    validators: validator_ids.clone(),
                    support: validator_ids,
                    activation_height: 1,
                    veto_until_height: 0,
                    paused: false,
                    payload_file,
                    amendment_file,
                    batch_file: gov_batch_file.clone(),
                })
                .expect("create fastswap bootstrap batch");
                let gov_receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
                    data_dir: data_dir.clone(),
                    batch_file: gov_batch_file,
                    certificate_file: None,
                })
                .expect("apply fastswap bootstrap");
                assert!(
                    gov_receipts.iter().all(|receipt| receipt.accepted),
                    "{label}: bootstrap receipts must succeed: {gov_receipts:?}"
                );
                assert!(
                    store
                        .transactional_storage_active()
                        .expect("transactional active check"),
                    "{label}: redb transactional storage must be active after block 1"
                );
            } else {
                let mut ledger = store.read_ledger().expect("ledger");
                ledger.fastswap_committees.push(committee.clone());
                store.write_ledger(&ledger).expect("write committee ledger");
            }

            let action = postfiat_types::FastLaneControlActionV1::ActivateProtocol {
                activation_height: 20,
            };
            let action_digest = action.digest().expect("action digest");
            let votes = keys
                .validators
                .iter()
                .take(3)
                .map(|record| {
                    let mut vote = postfiat_types::FastLaneControlVoteV1 {
                        committee: committee.domain.clone(),
                        action_digest,
                        validator_id: record.node_id.clone(),
                        signature: Vec::new(),
                    };
                    let private_key = hex_to_bytes(&record.private_key_hex).expect("privkey");
                    vote.signature = ml_dsa_65_sign_with_context(
                        &private_key,
                        &vote.signing_bytes().expect("vote bytes"),
                        postfiat_types::FASTLANE_CONTROL_CONTEXT_V1,
                    )
                    .expect("sign control vote");
                    vote
                })
                .collect();
            let tx = postfiat_types::FastLanePrimaryTransactionV1 {
                operation: postfiat_types::FastLanePrimaryOperationV1::Control {
                    submission_fee: None,
                    certificate: postfiat_types::FastLaneControlCertificateV1 { action, votes },
                },
            };

            let entry =
                admit_fastlane_primary_to_mempool(&data_dir, tx.clone()).expect("admit control tx");
            let batch_file = data_dir.join("fastlane-control.batch.json");
            let batch = create_mempool_batch_with_max_bytes_retaining_pending(
                MempoolBatchOptions {
                    data_dir: data_dir.clone(),
                    batch_file: batch_file.clone(),
                    max_transactions: 8,
                },
                Some(2_000_000),
            )
            .expect("create retaining batch for fastlane control");
            assert_eq!(batch.fastlane_primary_transactions.len(), 1);
            assert_eq!(
                store
                    .read_mempool()
                    .expect("mempool after retaining batch")
                    .pending_fastlane_primary
                    .len(),
                1,
                "{label}: retaining batch must leave fastlane entry pending until commit"
            );

            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file,
                certificate_file: None,
            })
            .expect("commit fastlane control batch");
            assert_eq!(receipts.len(), 1);
            assert!(receipts[0].accepted, "{label}: {receipts:?}");
            assert_eq!(receipts[0].tx_id, entry.tx_id);

            // Prove dry-run execution alone still accepts this idempotent op on
            // the post-commit ledger, so committed-receipt pruning is required.
            let mut post_commit_ledger = admission_base_ledger(&store).expect("post-commit ledger");
            let next_height =
                next_block_height_from_chain_tip(&store, &genesis).expect("next height");
            let bridge_governance = store.read_governance().expect("compat");
            let compat = asset_execution_compatibility_from_store(&store, &bridge_governance)
                .expect("compat");
            let dry_run = execute_fastlane_primary_for_chain_with_compatibility(
                &genesis,
                &mut post_commit_ledger,
                &tx,
                next_height,
                compat,
            );
            assert!(
                dry_run.accepted,
                "{label}: ActivateProtocol must remain dry-run idempotent after commit"
            );

            // 1. prune_unexecutable_mempool_entries must purge the committed entry.
            let removed = prune_unexecutable_mempool_entries(&data_dir).expect("prune committed");
            assert_eq!(
                removed, 1,
                "{label}: committed idempotent FastLane entry must be pruned"
            );
            assert!(
                store
                    .read_mempool()
                    .expect("mempool after prune")
                    .is_empty(),
                "{label}: mempool must be empty after pruning committed FastLane entry"
            );

            // 2. If re-inserted into mempool.json, retaining batch selection must
            // refuse to re-select it and drop it as consumed.
            let mut stale_mempool = MempoolState::empty();
            stale_mempool.pending_fastlane_primary.push(entry);
            store
                .write_mempool(&stale_mempool)
                .expect("re-insert committed entry");
            let retry = create_mempool_batch_with_max_bytes_retaining_pending(
                MempoolBatchOptions {
                    data_dir: data_dir.clone(),
                    batch_file: data_dir.join("fastlane-retry.batch.json"),
                    max_transactions: 8,
                },
                Some(2_000_000),
            );
            assert!(
                retry
                    .as_ref()
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound),
                "{label}: already-committed FastLane entry must not be re-selected: {retry:?}"
            );
            assert!(
                store
                    .read_mempool()
                    .expect("mempool after skipped re-selection")
                    .is_empty(),
                "{label}: skipped committed entry must be purged from mempool"
            );

            let _ = fs::remove_dir_all(&data_dir);
        }
    }

    #[test]
    fn is_tx_committed_handles_missing_legacy_receipts_only_when_receipt_count_is_zero() {
        let data_dir = init_single_node("missing-legacy-receipts");
        let store = NodeStore::new(&data_dir);
        let receipts_path = data_dir.join(RECEIPTS_FILE);
        let _ = fs::remove_file(&receipts_path);
        assert!(!receipts_path.exists());

        // With chain_tip.receipt_count == 0, missing receipts.json is treated as empty.
        let mut legacy_ids = None;
        assert!(
            !is_tx_committed(&store, None, &mut legacy_ids, "tx-zero-receipts")
                .expect("zero-receipt store without receipts.json must succeed")
        );

        // With chain_tip.receipt_count > 0, missing receipts.json must fail closed.
        let mut tip = store.read_chain_tip().expect("read chain tip");
        tip.receipt_count = 1;
        store.write_chain_tip(&tip).expect("write nonzero tip");
        let mut legacy_ids = None;
        let error = is_tx_committed(&store, None, &mut legacy_ids, "tx-nonzero-receipts")
            .expect_err("nonzero-receipt store without receipts.json must fail closed");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);

        let _ = fs::remove_dir_all(&data_dir);
    }
}

#[cfg(test)]
mod filing_form_height_tests {
    use super::*;

    /// The admission's one height decides the form: a compact filing is
    /// refused at 7 and passes at the switch-on height 8; without the field it
    /// is refused at 8.
    #[test]
    fn filing_form_check_takes_the_admission_height() {
        let mut genesis = Genesis::new_with_validator_count("form-height", 4);
        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        genesis.fastpay_compact_recovery_activation_height = Some(8);
        let compact = postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal {
                compact: vec![0; 4],
            },
        };
        assert!(check_fastlane_primary_filing_form_at(&genesis, &compact, 7).is_err());
        assert!(check_fastlane_primary_filing_form_at(&genesis, &compact, 8).is_ok());
        genesis.fastpay_compact_recovery_activation_height = None;
        assert!(check_fastlane_primary_filing_form_at(&genesis, &compact, 8).is_err());
    }
}
