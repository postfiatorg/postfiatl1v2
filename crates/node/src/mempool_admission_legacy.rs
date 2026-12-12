//! The admission path as it was before the pending view, kept for tests.
//!
//! These functions are the bodies `mempool_proposals.rs` had for plain
//! transfer, `payment_v2` and escrow admission and the helpers they used,
//! unchanged except that each function name ends in `_legacy` and each
//! executor is called through `admission_exec`, which counts the run. The
//! tests in `tests/mempool_admission_pending_view.rs` compare the current
//! admission path with this one.

use super::mempool_pending_view::admission_exec;
use super::mempool_proposals::{
    admission_base_ledger, admission_genesis_for_destinations, enforce_mempool_admission_limits,
    mempool_has_tx_id, pending_asset_orchard_balances, PendingPrefix,
};
use super::*;

pub(super) fn admit_signed_transfer_to_mempool_legacy(
    data_dir: &Path,
    signed: SignedTransfer,
) -> io::Result<MempoolEntry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(data_dir);
    let genesis =
        admission_genesis_for_destinations(&store, &transfer_destination_addresses(&signed))?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != genesis_hash(&genesis)
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed transfer chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = store.read_mempool()?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    enforce_mempool_admission_limits(&mempool, &signed.unsigned.from)?;
    let tx_id = transfer_tx_id(&signed);
    if mempool_has_tx_id(&mempool, &tx_id) {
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
    let mut dry_run_ledger = ledger.clone();
    apply_pending_before_new_transfer_legacy(
        &genesis,
        &mut dry_run_ledger,
        &mempool,
        block_height,
        asset_execution_compatibility,
        PendingPrefix::Transfer,
        "mempool admission",
    )?;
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
    apply_pending_payment_v2_legacy(
        &genesis,
        &mut dry_run_ledger,
        &mempool,
        block_height,
        asset_execution_compatibility,
        "mempool admission",
    )?;
    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    for pending in &mempool.pending_asset_transactions {
        let pending_receipt = admission_exec::asset(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
            &orchard_balances,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    apply_pending_atomic_and_fastlane_legacy(
        &genesis,
        &ledger,
        &mut dry_run_ledger,
        &mempool,
        block_height,
        asset_execution_compatibility,
        &orchard_balances,
    )?;
    for pending in &mempool.pending_escrow_transactions {
        let pending_receipt = admission_exec::escrow(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    for pending in &mempool.pending_nft_transactions {
        let pending_receipt = admission_exec::nft(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    for pending in &mempool.pending_offer_transactions {
        let pending_receipt = admission_exec::offer(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    let entry = MempoolEntry::new(tx_id, signed);
    store.append_mempool_entry(entry.clone())?;
    Ok(entry)
}

pub(super) fn admit_signed_payment_v2_to_mempool_legacy(
    data_dir: &Path,
    signed: SignedPaymentV2,
) -> io::Result<MempoolPaymentV2Entry> {
    signed
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(data_dir);
    let genesis =
        admission_genesis_for_destinations(&store, &payment_v2_destination_addresses(&signed))?;
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != genesis_hash(&genesis)
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed payment_v2 chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = store.read_mempool()?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    enforce_mempool_admission_limits(&mempool, &signed.unsigned.from)?;
    let tx_id = payment_v2_tx_id(&signed);
    if mempool_has_tx_id(&mempool, &tx_id) {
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
    let mut dry_run_ledger = ledger.clone();
    apply_pending_before_new_transfer_legacy(
        &genesis,
        &mut dry_run_ledger,
        &mempool,
        block_height,
        asset_execution_compatibility,
        PendingPrefix::PaymentV2,
        "mempool admission",
    )?;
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
    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    for pending in &mempool.pending_asset_transactions {
        let pending_receipt = admission_exec::asset(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
            &orchard_balances,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    apply_pending_atomic_and_fastlane_legacy(
        &genesis,
        &ledger,
        &mut dry_run_ledger,
        &mempool,
        block_height,
        asset_execution_compatibility,
        &orchard_balances,
    )?;
    for pending in &mempool.pending_escrow_transactions {
        let pending_receipt = admission_exec::escrow(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    for pending in &mempool.pending_nft_transactions {
        let pending_receipt = admission_exec::nft(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    for pending in &mempool.pending_offer_transactions {
        let pending_receipt = admission_exec::offer(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    let entry = MempoolPaymentV2Entry::new(tx_id, signed);
    store.append_mempool_payment_v2_entry(entry.clone())?;
    Ok(entry)
}

pub(super) fn admit_signed_escrow_transaction_to_mempool_legacy(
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
    if signed.unsigned.chain_id != genesis.chain_id
        || signed.unsigned.genesis_hash != genesis_hash(&genesis)
        || signed.unsigned.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signed escrow transaction chain domain does not match local node",
        ));
    }
    let ledger = admission_base_ledger(&store)?;
    let mempool = store.read_mempool()?;
    let block_height = next_block_height_from_chain_tip(&store, &genesis)?;
    let bridge_governance = store.read_governance()?;
    let asset_execution_compatibility =
        asset_execution_compatibility_from_store(&store, &bridge_governance)?;
    enforce_mempool_admission_limits(&mempool, &signed.unsigned.source)?;
    let tx_id = escrow_transaction_tx_id(&signed);
    if mempool_has_tx_id(&mempool, &tx_id) {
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
    let mut dry_run_ledger = ledger.clone();
    for pending in &mempool.pending {
        let pending_receipt = admission_exec::transfer(
            &genesis,
            &mut dry_run_ledger,
            &pending.transfer,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    for pending in &mempool.pending_payment_v2 {
        let pending_receipt = admission_exec::payment_v2(
            &genesis,
            &mut dry_run_ledger,
            &pending.payment,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    let orchard_balances = pending_asset_orchard_balances(&store, &mempool)?;
    for pending in &mempool.pending_asset_transactions {
        let pending_receipt = admission_exec::asset(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
            &orchard_balances,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    apply_pending_atomic_and_fastlane_legacy(
        &genesis,
        &ledger,
        &mut dry_run_ledger,
        &mempool,
        block_height,
        asset_execution_compatibility,
        &orchard_balances,
    )?;
    for pending in &mempool.pending_escrow_transactions {
        let pending_receipt = admission_exec::escrow(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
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
    for pending in &mempool.pending_nft_transactions {
        let pending_receipt = admission_exec::nft(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    for pending in &mempool.pending_offer_transactions {
        let pending_receipt = admission_exec::offer(
            &genesis,
            &mut dry_run_ledger,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "mempool admission blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    let entry = MempoolEscrowTransactionEntry::new(tx_id, signed);
    store.append_mempool_escrow_transaction_entry(entry.clone())?;
    Ok(entry)
}

pub(super) fn apply_pending_before_new_transfer_legacy(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    mempool: &MempoolState,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    prefix: PendingPrefix,
    context: &str,
) -> io::Result<()> {
    for pending in &mempool.pending {
        let pending_receipt = admission_exec::transfer(
            genesis,
            ledger,
            &pending.transfer,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{context} blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    if prefix == PendingPrefix::PaymentV2 {
        apply_pending_payment_v2_legacy(
            genesis,
            ledger,
            mempool,
            block_height,
            asset_execution_compatibility,
            context,
        )?;
    }
    Ok(())
}

pub(super) fn apply_pending_payment_v2_legacy(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    mempool: &MempoolState,
    block_height: u64,
    asset_execution_compatibility: AssetExecutionCompatibility,
    context: &str,
) -> io::Result<()> {
    for pending in &mempool.pending_payment_v2 {
        let pending_receipt = admission_exec::payment_v2(
            genesis,
            ledger,
            &pending.payment,
            block_height,
            asset_execution_compatibility,
        );
        if !pending_receipt.accepted {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{context} blocked by stale pending `{}`: {}",
                    pending.tx_id, pending_receipt.message
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn apply_pending_atomic_and_fastlane_legacy(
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
    let mut without_candidate = base_ledger.clone();
    for pending in &mempool.pending {
        let receipt = admission_exec::transfer(
            genesis,
            &mut without_candidate,
            &pending.transfer,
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
    for pending in &mempool.pending_payment_v2 {
        let receipt = admission_exec::payment_v2(
            genesis,
            &mut without_candidate,
            &pending.payment,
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
    for pending in &mempool.pending_asset_transactions {
        let receipt = admission_exec::asset(
            genesis,
            &mut without_candidate,
            &pending.transaction,
            block_height,
            asset_execution_compatibility,
            orchard_balances,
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
