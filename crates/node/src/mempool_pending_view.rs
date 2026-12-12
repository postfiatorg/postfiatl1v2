//! Pending view of the ledger used by mempool admission and the fee quotes.
//!
//! Admission and the quotes need the ledger a new transaction would execute
//! on: the admission base ledger plus the pending entries that run before it.
//! Rebuilding that ledger from scratch on every call executes every pending
//! entry again, so the work per call grows with the size of the mempool.
//!
//! This module keeps the result of that work in memory. A view holds the
//! ledger after each pending family, in execution order: plain transfers,
//! `payment_v2`, asset transactions, atomic swaps, FastLane primary, escrow,
//! NFT, offers. A call asks for the ledger after one of those families and
//! gets the stored one when nothing it depends on has changed.
//!
//! Nothing here is trusted on its own word. A stored ledger is reused only
//! when every input that produced it is equal to the caller's input: the
//! genesis, the base ledger, the block height, the execution compatibility,
//! the Orchard balances the asset family ran with and the pending entries
//! themselves, by authenticated snapshot identity or field-by-field equality. A block commit, a rollback, a pruned,
//! evicted or expired entry, or a mempool file written by another process all
//! show up as a changed input, and the affected families are executed again
//! through the ordinary executors. The view lives in process memory only, so
//! a restarted node starts with no view and builds one on first use.
//!
//! The view never changes what a block contains or how it executes. It only
//! saves executor runs that would repeat a run with identical inputs.

use super::*;
use std::sync::{Arc, Mutex};

/// A pending entry the executor refused while the view was being built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StalePending {
    pub(super) tx_id: String,
    pub(super) code: String,
    pub(super) message: String,
}

impl StalePending {
    /// `{context} blocked by stale pending `id`: message`.
    pub(super) fn into_error(self, context: &str) -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{context} blocked by stale pending `{}`: {}",
                self.tx_id, self.message
            ),
        )
    }

    /// `{context} blocked by stale pending `id`: code: message`.
    pub(super) fn into_error_with_code(self, context: &str) -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{context} blocked by stale pending `{}`: {}: {}",
                self.tx_id, self.code, self.message
            ),
        )
    }
}

/// The pending families in execution order. `pending_checkpoint` returns the
/// ledger after every family up to and including the one named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum PendingStage {
    Transfers,
    PaymentV2,
    Assets,
    AtomicSwaps,
    FastLane,
    Escrows,
    Nfts,
    Offers,
}

/// What the executors need besides the ledger and the transaction.
pub(super) struct PendingExecution<'a> {
    pub(super) genesis: &'a Genesis,
    pub(super) block_height: u64,
    pub(super) compatibility: AssetExecutionCompatibility<'a>,
    /// Orchard balances for the asset family. Ignored when the mempool holds
    /// no asset transaction, as no executor reads them then.
    pub(super) orchard_balances: &'a [AssetOrchardAssetBalance],
}

/// One pending family: where its entries live and how one entry executes.
pub(super) trait PendingFamily: Clone + PartialEq + Sized {
    const STAGE: PendingStage;
    fn entries(mempool: &MempoolState) -> &[Self];
    fn tx_id(&self) -> &str;
    /// Runs the entry. `None` means the family does not execute at this
    /// height and the entry is skipped.
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt>;
    fn slot(view: &PendingView) -> &StageSlot<Self>;
}

impl PendingFamily for MempoolEntry {
    const STAGE: PendingStage = PendingStage::Transfers;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        Some(admission_exec::transfer(
            execution.genesis,
            ledger,
            &self.transfer,
            execution.block_height,
            execution.compatibility,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.transfers
    }
}

impl PendingFamily for MempoolPaymentV2Entry {
    const STAGE: PendingStage = PendingStage::PaymentV2;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending_payment_v2
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        Some(admission_exec::payment_v2(
            execution.genesis,
            ledger,
            &self.payment,
            execution.block_height,
            execution.compatibility,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.payment_v2
    }
}

impl PendingFamily for MempoolAssetTransactionEntry {
    const STAGE: PendingStage = PendingStage::Assets;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending_asset_transactions
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        Some(admission_exec::asset(
            execution.genesis,
            ledger,
            &self.transaction,
            execution.block_height,
            execution.compatibility,
            execution.orchard_balances,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.assets
    }
}

impl PendingFamily for MempoolAtomicSwapEntry {
    const STAGE: PendingStage = PendingStage::AtomicSwaps;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending_atomic_swaps
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        if !execution
            .compatibility
            .atomic_swap_active(execution.block_height)
        {
            return None;
        }
        Some(admission_exec::atomic_swap(
            execution.genesis,
            ledger,
            &self.transaction,
            execution.block_height,
            execution.compatibility,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.atomic_swaps
    }
}

impl PendingFamily for MempoolFastLanePrimaryEntry {
    const STAGE: PendingStage = PendingStage::FastLane;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending_fastlane_primary
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        Some(admission_exec::fastlane_primary(
            execution.genesis,
            ledger,
            &self.transaction,
            execution.block_height,
            execution.compatibility,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.fastlane
    }
}

impl PendingFamily for MempoolEscrowTransactionEntry {
    const STAGE: PendingStage = PendingStage::Escrows;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending_escrow_transactions
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        Some(admission_exec::escrow(
            execution.genesis,
            ledger,
            &self.transaction,
            execution.block_height,
            execution.compatibility,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.escrows
    }
}

impl PendingFamily for MempoolNftTransactionEntry {
    const STAGE: PendingStage = PendingStage::Nfts;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending_nft_transactions
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        Some(admission_exec::nft(
            execution.genesis,
            ledger,
            &self.transaction,
            execution.block_height,
            execution.compatibility,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.nfts
    }
}

impl PendingFamily for MempoolOfferTransactionEntry {
    const STAGE: PendingStage = PendingStage::Offers;
    fn entries(mempool: &MempoolState) -> &[Self] {
        &mempool.pending_offer_transactions
    }
    fn tx_id(&self) -> &str {
        &self.tx_id
    }
    fn run(&self, execution: &PendingExecution<'_>, ledger: &mut LedgerState) -> Option<Receipt> {
        Some(admission_exec::offer(
            execution.genesis,
            ledger,
            &self.transaction,
            execution.block_height,
            execution.compatibility,
        ))
    }
    fn slot(view: &PendingView) -> &StageSlot<Self> {
        &view.offers
    }
}

/// The stored outcome of one family: the ledger it started from, the entries
/// it executed and the ledger after them, or the entry that was refused.
pub(super) struct FamilyCheckpoint<E> {
    /// The ledger this family started from. The checkpoint is valid only for
    /// this exact ledger object, so a rebuilt earlier family invalidates it.
    input: Arc<LedgerState>,
    entries: Vec<E>,
    orchard_balances: Vec<AssetOrchardAssetBalance>,
    version: std::sync::Weak<MempoolState>,
    result: Result<Arc<LedgerState>, StalePending>,
}

type StageSlot<E> = Mutex<Option<FamilyCheckpoint<E>>>;

/// The stored ledgers for one base ledger.
pub(super) struct PendingView {
    base: Arc<LedgerState>,
    transfers: StageSlot<MempoolEntry>,
    payment_v2: StageSlot<MempoolPaymentV2Entry>,
    assets: StageSlot<MempoolAssetTransactionEntry>,
    atomic_swaps: StageSlot<MempoolAtomicSwapEntry>,
    fastlane: StageSlot<MempoolFastLanePrimaryEntry>,
    escrows: StageSlot<MempoolEscrowTransactionEntry>,
    nfts: StageSlot<MempoolNftTransactionEntry>,
    offers: StageSlot<MempoolOfferTransactionEntry>,
}

impl PendingView {
    fn new(base: Arc<LedgerState>) -> Self {
        Self {
            base,
            transfers: Mutex::default(),
            payment_v2: Mutex::default(),
            assets: Mutex::default(),
            atomic_swaps: Mutex::default(),
            fastlane: Mutex::default(),
            escrows: Mutex::default(),
            nfts: Mutex::default(),
            offers: Mutex::default(),
        }
    }
}

struct ViewSlot {
    genesis: Genesis,
    base: Arc<LedgerState>,
    block_height: u64,
    compatibility: postfiat_execution::AssetExecutionCacheKey,
    checkpoints: Arc<PendingView>,
    store_path: Option<PathBuf>,
    last_used: u64,
}

impl ViewSlot {
    fn matches(&self, base: &LedgerState, execution: &PendingExecution<'_>) -> bool {
        self.block_height == execution.block_height
            && self.compatibility == execution.compatibility.cache_key()
            && self.genesis == *execution.genesis
            && *self.base == *base
    }
}

/// How many base ledgers keep a view. A node admits against one base ledger at
/// a time; the older views are the ones a commit has just replaced.
#[cfg(not(test))]
const MAX_PENDING_VIEWS: usize = 4;
/// The tests of this crate run many chains in one process, in parallel.
#[cfg(test)]
const MAX_PENDING_VIEWS: usize = 512;

struct PendingViews {
    views: Vec<ViewSlot>,
    clock: u64,
}

static PENDING_VIEWS: Mutex<PendingViews> = Mutex::new(PendingViews {
    views: Vec::new(),
    clock: 0,
});

fn lock_pending_views() -> std::sync::MutexGuard<'static, PendingViews> {
    // A panic while the lock is held leaves stored ledgers that still match
    // their recorded inputs or are rebuilt, so the content stays usable.
    PENDING_VIEWS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The Orchard balances the asset executor can observe: none when the mempool
/// holds no asset transaction.
fn effective_orchard_balances<'a>(
    mempool: &MempoolState,
    orchard_balances: &'a [AssetOrchardAssetBalance],
) -> &'a [AssetOrchardAssetBalance] {
    if mempool.pending_asset_transactions.is_empty() {
        &[]
    } else {
        orchard_balances
    }
}

pub(super) fn run_entries<E: PendingFamily>(
    entries: &[E],
    execution: &PendingExecution<'_>,
    ledger: &mut LedgerState,
) -> Result<(), StalePending> {
    for entry in entries {
        let Some(receipt) = entry.run(execution, ledger) else {
            continue;
        };
        if !receipt.accepted {
            return Err(StalePending {
                tx_id: entry.tx_id().to_string(),
                code: receipt.code,
                message: receipt.message,
            });
        }
    }
    Ok(())
}

/// Returns the ledger after family `E`, given the ledger before it. Reuses the
/// stored checkpoint when it started from the same ledger object and executed
/// the same entries; executes only the new entries when the stored ones are a
/// leading part of the current ones; executes the whole family otherwise.
fn resolve_family<E: PendingFamily>(
    view: &PendingView,
    input: &Arc<LedgerState>,
    mempool: &MempoolState,
    version: Option<&Arc<MempoolState>>,
    execution: &PendingExecution<'_>,
) -> Result<Arc<LedgerState>, StalePending> {
    let current = E::entries(mempool);
    let mut executed = 0;
    let mut start = Arc::clone(input);
    let mut slot = E::slot(view)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let balances = if E::STAGE == PendingStage::Assets {
        execution.orchard_balances
    } else {
        &[]
    };
    if let Some(stored) = slot.as_mut() {
        if Arc::ptr_eq(&stored.input, input) && stored.orchard_balances == balances {
            if version.is_some_and(|current| stored.version.as_ptr() == Arc::as_ptr(current)) {
                return stored.result.clone();
            }
            #[cfg(test)]
            test_support::ENTRY_COMPARISONS.with(|n| n.set(n.get() + 1));
            if stored.entries.as_slice() == current {
                if let Some(version) = version {
                    stored.version = Arc::downgrade(version);
                }
                return stored.result.clone();
            }
            if let Ok(ledger) = &stored.result {
                if stored.entries.len() < current.len()
                    && stored.entries.as_slice() == &current[..stored.entries.len()]
                {
                    executed = stored.entries.len();
                    start = Arc::clone(ledger);
                }
            }
        }
    }
    let remaining = &current[executed..];
    let result = if remaining.is_empty() {
        Ok(start)
    } else {
        let mut ledger = (*start).clone();
        run_entries(remaining, execution, &mut ledger).map(|()| Arc::new(ledger))
    };
    *slot = Some(FamilyCheckpoint {
        input: Arc::clone(input),
        orchard_balances: balances.to_vec(),
        entries: current.to_vec(),
        version: version.map(Arc::downgrade).unwrap_or_default(),
        result: result.clone(),
    });
    result
}

fn resolve_checkpoint(
    view: &PendingView,
    mempool: &MempoolState,
    version: Option<&Arc<MempoolState>>,
    execution: &PendingExecution<'_>,
    upto: PendingStage,
) -> Result<Arc<LedgerState>, StalePending> {
    let base = Arc::clone(&view.base);
    let mut ledger = resolve_family::<MempoolEntry>(view, &base, mempool, version, execution)?;
    if upto == PendingStage::Transfers {
        return Ok(ledger);
    }
    ledger = resolve_family::<MempoolPaymentV2Entry>(view, &ledger, mempool, version, execution)?;
    if upto == PendingStage::PaymentV2 {
        return Ok(ledger);
    }
    ledger =
        resolve_family::<MempoolAssetTransactionEntry>(view, &ledger, mempool, version, execution)?;
    if upto == PendingStage::Assets {
        return Ok(ledger);
    }
    ledger = resolve_family::<MempoolAtomicSwapEntry>(view, &ledger, mempool, version, execution)?;
    if upto == PendingStage::AtomicSwaps {
        return Ok(ledger);
    }
    ledger =
        resolve_family::<MempoolFastLanePrimaryEntry>(view, &ledger, mempool, version, execution)?;
    if upto == PendingStage::FastLane {
        return Ok(ledger);
    }
    ledger = resolve_family::<MempoolEscrowTransactionEntry>(
        view, &ledger, mempool, version, execution,
    )?;
    if upto == PendingStage::Escrows {
        return Ok(ledger);
    }
    ledger =
        resolve_family::<MempoolNftTransactionEntry>(view, &ledger, mempool, version, execution)?;
    if upto == PendingStage::Nfts {
        return Ok(ledger);
    }
    resolve_family::<MempoolOfferTransactionEntry>(view, &ledger, mempool, version, execution)
}

/// The ledger after the pending families up to and including `upto`, executed
/// in order on `base`. The families after `upto` are not read. The first
/// refused entry is returned as the error, as a from-scratch run reports it.
pub(super) fn pending_checkpoint(
    base: &LedgerState,
    mempool: &MempoolState,
    execution: &PendingExecution<'_>,
    upto: PendingStage,
) -> Result<Arc<LedgerState>, StalePending> {
    pending_checkpoint_inner(base, mempool, execution, upto, None, None)
}

pub(super) fn snapshot_checkpoint(
    path: &Path,
    base: &LedgerState,
    mempool: &Arc<MempoolState>,
    execution: &PendingExecution<'_>,
    upto: PendingStage,
) -> Result<Arc<LedgerState>, StalePending> {
    pending_checkpoint_inner(base, mempool, execution, upto, Some(mempool), Some(path))
}

fn pending_checkpoint_inner(
    base: &LedgerState,
    mempool: &MempoolState,
    execution: &PendingExecution<'_>,
    upto: PendingStage,
    version: Option<&Arc<MempoolState>>,
    path: Option<&Path>,
) -> Result<Arc<LedgerState>, StalePending> {
    if execution.genesis.root_account_hash.is_some()
        && mempool
            .pending_asset_transactions
            .iter()
            .any(|e| e.transaction.unsigned.uses_root_authority())
    {
        let mut pending = mempool.clone();
        let (controls, ordinary) = pending
            .pending_asset_transactions
            .into_iter()
            .partition::<Vec<_>, _>(|e| e.transaction.unsigned.uses_root_authority());
        pending.pending_asset_transactions = ordinary;
        let mut overlay = base.clone();
        run_entries(&controls, execution, &mut overlay)?;
        return pending_checkpoint_inner(&overlay, &pending, execution, upto, None, None);
    }
    let execution = PendingExecution {
        genesis: execution.genesis,
        block_height: execution.block_height,
        compatibility: execution.compatibility,
        orchard_balances: effective_orchard_balances(mempool, execution.orchard_balances),
    };
    #[cfg(test)]
    if test_support::view_disabled() {
        return test_support::checkpoint_from_scratch(base, mempool, &execution, upto);
    }
    let checkpoints = {
        let mut views = lock_pending_views();
        views.clock += 1;
        let clock = views.clock;
        let index = match views
            .views
            .iter()
            .position(|view| view.matches(base, &execution))
        {
            Some(index) => index,
            None => {
                if let Some(path) = path {
                    views.views.retain(|v| {
                        !(v.store_path.as_deref() == Some(path)
                            && v.genesis == *execution.genesis
                            && v.block_height < execution.block_height)
                    });
                }
                if views.views.len() >= MAX_PENDING_VIEWS {
                    if let Some(oldest) = views
                        .views
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, view)| view.last_used)
                        .map(|(index, _)| index)
                    {
                        views.views.swap_remove(oldest);
                    }
                }
                let base = Arc::new(base.clone());
                views.views.push(ViewSlot {
                    store_path: path.map(Path::to_owned),
                    checkpoints: Arc::new(PendingView::new(base.clone())),
                    base,
                    genesis: execution.genesis.clone(),
                    block_height: execution.block_height,
                    compatibility: execution.compatibility.cache_key(),
                    last_used: clock,
                });
                views.views.len() - 1
            }
        };
        let view = &mut views.views[index];
        if view.store_path.is_none() {
            view.store_path = path.map(Path::to_owned);
        }
        view.last_used = clock;
        Arc::clone(&view.checkpoints)
    };
    let result = resolve_checkpoint(&checkpoints, mempool, version, &execution, upto);
    #[cfg(test)]
    test_support::assert_matches_from_scratch(base, mempool, &execution, upto, &result);
    result
}

/// Extend the checkpoint only if its result is still the candidate's input.
pub(super) fn record_admitted_entry<E: PendingFamily>(
    base: &LedgerState,
    execution: &PendingExecution<'_>,
    before: &Arc<LedgerState>,
    previous: &Arc<MempoolState>,
    updated: &Arc<MempoolState>,
    entry: &E,
    after: LedgerState,
) {
    #[cfg(test)]
    if test_support::view_disabled() {
        return;
    }
    let view = lock_pending_views()
        .views
        .iter()
        .find(|s| s.matches(base, execution))
        .map(|s| Arc::clone(&s.checkpoints));
    let Some(view) = view else { return };
    let mut slot = E::slot(&view)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(stored) = slot.as_mut() {
        if stored
            .result
            .as_ref()
            .is_ok_and(|ledger| Arc::ptr_eq(ledger, before))
            && (stored.version.as_ptr() == Arc::as_ptr(previous)
                || stored.entries.as_slice() == E::entries(previous))
        {
            stored.version = Arc::downgrade(updated);
            stored.entries.push(entry.clone());
            stored.result = Ok(Arc::new(after));
        }
    }
    drop(slot);
    // The append changed only E. Carry the identity of unchanged entries
    // forward. Each lookup still checks its input ledger and Orchard balances.
    fn advance<F: PendingFamily>(
        view: &PendingView,
        previous: &Arc<MempoolState>,
        updated: &Arc<MempoolState>,
        changed: PendingStage,
    ) {
        if F::STAGE == changed {
            return;
        }
        let Ok(mut slot) = F::slot(view).try_lock() else {
            return;
        };
        if let Some(stored) = slot
            .as_mut()
            .filter(|c| c.version.as_ptr() == Arc::as_ptr(previous))
        {
            stored.version = Arc::downgrade(updated);
        }
    }
    advance::<MempoolEntry>(&view, previous, updated, E::STAGE);
    advance::<MempoolPaymentV2Entry>(&view, previous, updated, E::STAGE);
    advance::<MempoolAssetTransactionEntry>(&view, previous, updated, E::STAGE);
    advance::<MempoolAtomicSwapEntry>(&view, previous, updated, E::STAGE);
    advance::<MempoolFastLanePrimaryEntry>(&view, previous, updated, E::STAGE);
    advance::<MempoolEscrowTransactionEntry>(&view, previous, updated, E::STAGE);
    advance::<MempoolNftTransactionEntry>(&view, previous, updated, E::STAGE);
    advance::<MempoolOfferTransactionEntry>(&view, previous, updated, E::STAGE);
}

/// The executors admission runs, each behind a counter that exists only in
/// test builds. Admission, the pending view and the from-scratch path kept for
/// tests all call through here, so a test can compare how many executor runs
/// each of them needs. Every run of a well-formed signed transaction verifies
/// its signature once (an atomic swap verifies one per leg).
pub(super) mod admission_exec {
    use super::*;

    #[inline]
    fn count() {
        #[cfg(test)]
        test_support::count_executor_run();
    }

    #[inline]
    pub(in super::super) fn transfer(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        transfer: &SignedTransfer,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Receipt {
        count();
        execute_transfer_with_compatibility(genesis, ledger, transfer, block_height, compatibility)
    }

    #[inline]
    pub(in super::super) fn payment_v2(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        payment: &SignedPaymentV2,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Receipt {
        count();
        execute_payment_v2_with_compatibility(genesis, ledger, payment, block_height, compatibility)
    }

    #[inline]
    pub(in super::super) fn asset(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        transaction: &SignedAssetTransaction,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
        orchard_balances: &[AssetOrchardAssetBalance],
    ) -> Receipt {
        count();
        execute_asset_transaction_with_compatibility_and_orchard(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
            orchard_balances,
        )
    }

    #[inline]
    pub(in super::super) fn atomic_swap(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        transaction: &SignedAtomicSwapTransaction,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Receipt {
        count();
        execute_atomic_swap_transaction_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        )
    }

    #[inline]
    pub(in super::super) fn fastlane_primary(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        transaction: &postfiat_types::FastLanePrimaryTransactionV1,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Receipt {
        count();
        super::super::execution_actions::execute_fastlane_primary_for_chain_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        )
    }

    #[inline]
    pub(in super::super) fn escrow(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        transaction: &SignedEscrowTransaction,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Receipt {
        count();
        execute_escrow_transaction_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        )
    }

    #[inline]
    pub(in super::super) fn nft(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        transaction: &SignedNftTransaction,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Receipt {
        count();
        execute_nft_transaction_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        )
    }

    #[inline]
    pub(in super::super) fn offer(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        transaction: &SignedOfferTransaction,
        block_height: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Receipt {
        count();
        execute_offer_transaction_with_compatibility(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        )
    }
}

/// Cheap checks on the account that signs a new transaction, made on the
/// pending view before the executor verifies the signature. They are the
/// checks every executor makes right after the signature, in the same order
/// and with the same codes and messages, so a transaction refused here is one
/// the executor refuses on the same ledger.
pub(super) fn precheck_signer_account<'a>(
    ledger: &'a LedgerState,
    address: &str,
    public_key_hex: &str,
    sequence: u64,
    role: SignerRole,
) -> Result<&'a Account, (&'static str, String)> {
    let (noun, missing) = match role {
        SignerRole::Sender => ("sender", "sender account does not exist"),
        SignerRole::Source | SignerRole::Root => ("source", "source account does not exist"),
    };
    let Some(account) = ledger.account(address) else {
        return Err(("missing_sender", missing.to_string()));
    };
    let bound = match role {
        SignerRole::Root => account
            .root_authority
            .as_ref()
            .map(|a| a.root_public_key_hex.as_str()),
        _ => account.public_key_hex.as_deref(),
    };
    if let Some(account_public_key_hex) = bound {
        if account_public_key_hex != public_key_hex {
            return Err((
                "sender_key_mismatch",
                format!("{noun} public key does not match ledger account"),
            ));
        }
    }
    let counter = if role == SignerRole::Root {
        account
            .root_authority
            .as_ref()
            .map_or(0, |a| a.root_sequence())
    } else {
        account.sequence
    };
    let Some(expected_sequence) = counter.checked_add(1) else {
        return Err(("sequence_overflow", format!("{noun} sequence is exhausted")));
    };
    if sequence != expected_sequence {
        return Err((
            "bad_sequence",
            format!("expected sequence {expected_sequence}, got {sequence}"),
        ));
    }
    Ok(account)
}

/// The word the executors use for the signing account in their messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SignerRole {
    Root,
    /// Plain transfers and `payment_v2`.
    Sender,
    /// Asset, escrow, NFT and offer transactions.
    Source,
}

/// The refusal admission returns for a failed cheap check: the same text as
/// for an executor receipt with that code and message.
pub(super) fn precheck_refusal((code, message): (&'static str, String)) -> io::Error {
    #[cfg(test)]
    test_support::count_precheck_refusal();
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("mempool admission rejected `{code}`: {message}"),
    )
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        pub(in super::super) static BEFORE_NEXT_EXECUTOR: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
        pub(in super::super) static ENTRY_COMPARISONS: Cell<u64> = const { Cell::new(0) };
        static EXECUTOR_RUNS: Cell<u64> = const { Cell::new(0) };
        static PRECHECK_REFUSALS: Cell<u64> = const { Cell::new(0) };
        static COUNTING_PAUSED: Cell<bool> = const { Cell::new(false) };
        static VIEW_DISABLED: Cell<bool> = const { Cell::new(false) };
        static SHADOW_CHECK: Cell<bool> = const { Cell::new(true) };
    }

    pub(in super::super) fn count_executor_run() {
        if let Some(hook) = BEFORE_NEXT_EXECUTOR.with(Cell::take) {
            hook();
        }
        if !COUNTING_PAUSED.with(Cell::get) {
            EXECUTOR_RUNS.with(|runs| runs.set(runs.get() + 1));
        }
    }

    pub(in super::super) fn count_precheck_refusal() {
        PRECHECK_REFUSALS.with(|count| count.set(count.get() + 1));
    }

    /// Executor runs made by admission on this thread since the last call.
    pub(in super::super) fn take_executor_runs() -> u64 {
        EXECUTOR_RUNS.with(|runs| runs.replace(0))
    }

    /// Cheap-check refusals on this thread since the last call.
    pub(in super::super) fn take_precheck_refusals() -> u64 {
        PRECHECK_REFUSALS.with(|count| count.replace(0))
    }

    pub(in super::super) fn view_disabled() -> bool {
        VIEW_DISABLED.with(Cell::get)
    }

    /// Makes `pending_checkpoint` execute from scratch on this thread, as the
    /// code did before the view existed.
    #[allow(dead_code)]
    pub(in super::super) fn set_view_disabled(disabled: bool) {
        VIEW_DISABLED.with(|flag| flag.set(disabled));
    }

    /// Turns the from-scratch comparison of every checkpoint on or off on this
    /// thread. It is on by default, so every test that reaches admission also
    /// checks the view against a from-scratch run.
    pub(in super::super) fn set_shadow_check(enabled: bool) {
        SHADOW_CHECK.with(|flag| flag.set(enabled));
    }

    /// Drops the stored view for this base ledger, as a restart of the node
    /// holding it does. (The chains of this crate's tests share one genesis,
    /// so the base ledger is what tells them apart.)
    pub(in super::super) fn drop_view(base: &LedgerState) {
        lock_pending_views()
            .views
            .retain(|view| *view.base != *base);
    }

    pub(in super::super) fn checkpoint_from_scratch(
        base: &LedgerState,
        mempool: &MempoolState,
        execution: &PendingExecution<'_>,
        upto: PendingStage,
    ) -> Result<Arc<LedgerState>, StalePending> {
        let mut ledger = base.clone();
        run_entries(&mempool.pending, execution, &mut ledger)?;
        if upto >= PendingStage::PaymentV2 {
            run_entries(&mempool.pending_payment_v2, execution, &mut ledger)?;
        }
        if upto >= PendingStage::Assets {
            run_entries(&mempool.pending_asset_transactions, execution, &mut ledger)?;
        }
        if upto >= PendingStage::AtomicSwaps {
            run_entries(&mempool.pending_atomic_swaps, execution, &mut ledger)?;
        }
        if upto >= PendingStage::FastLane {
            run_entries(&mempool.pending_fastlane_primary, execution, &mut ledger)?;
        }
        if upto >= PendingStage::Escrows {
            run_entries(&mempool.pending_escrow_transactions, execution, &mut ledger)?;
        }
        if upto >= PendingStage::Nfts {
            run_entries(&mempool.pending_nft_transactions, execution, &mut ledger)?;
        }
        if upto >= PendingStage::Offers {
            run_entries(&mempool.pending_offer_transactions, execution, &mut ledger)?;
        }
        Ok(Arc::new(ledger))
    }

    pub(in super::super) fn assert_matches_from_scratch(
        base: &LedgerState,
        mempool: &MempoolState,
        execution: &PendingExecution<'_>,
        upto: PendingStage,
        result: &Result<Arc<LedgerState>, StalePending>,
    ) {
        if !SHADOW_CHECK.with(Cell::get) {
            return;
        }
        let paused = COUNTING_PAUSED.with(|flag| flag.replace(true));
        let expected = checkpoint_from_scratch(base, mempool, execution, upto);
        COUNTING_PAUSED.with(|flag| flag.set(paused));
        assert_eq!(
            result, &expected,
            "pending view differs from a from-scratch run up to {upto:?}"
        );
    }
}
