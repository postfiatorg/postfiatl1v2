use super::*;
use crate::mempool_pending_view::{
    snapshot_checkpoint, PendingExecution, PendingStage, StalePending,
};
use postfiat_storage::AdmissionMempoolFile;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

pub(super) struct AdmissionSnapshot {
    path: PathBuf,
    file: AdmissionMempoolFile,
    pub state: Arc<MempoolState>,
    pub(super) ids: HashSet<String>,
    pub(super) sorted: std::sync::OnceLock<bool>,
    pub(super) checked_receipts: Mutex<Option<ReceiptVersion>>,
    tolerant_escrow: Mutex<Option<EscrowPrefix>>,
    root_prefix: Mutex<Option<VerifiedControlPrefix>>,
    ordinary_count: usize,
    senders: HashMap<String, SenderPending>,
}

struct VerifiedControlPrefix {
    base: LedgerState,
    genesis: Genesis,
    height: u64,
    compatibility: postfiat_execution::AssetExecutionCacheKey,
    ledger: Arc<LedgerState>,
    ordinary: Arc<MempoolState>,
}

impl VerifiedControlPrefix {
    fn new(
        base: &LedgerState,
        execution: &PendingExecution<'_>,
        ledger: LedgerState,
        ordinary: MempoolState,
    ) -> Self {
        Self {
            base: base.clone(),
            genesis: execution.genesis.clone(),
            height: execution.block_height,
            compatibility: execution.compatibility.cache_key(),
            ledger: Arc::new(ledger),
            ordinary: Arc::new(ordinary),
        }
    }

    fn matches(&self, base: &LedgerState, execution: &PendingExecution<'_>) -> bool {
        self.height == execution.block_height
            && self.compatibility == execution.compatibility.cache_key()
            && self.genesis == *execution.genesis
            && self.base == *base
    }
}

fn ordinary_pending(state: &MempoolState) -> MempoolState {
    let mut ordinary = state.clone();
    ordinary
        .pending_asset_transactions
        .retain(|e| !e.transaction.unsigned.uses_root_authority());
    ordinary
}

pub(super) enum ReceiptVersion {
    Transactional(Box<postfiat_storage::TransactionalStoreMetaV1>),
    Legacy(Box<postfiat_storage::AdmissionReceiptFiles>),
}

impl ReceiptVersion {
    pub fn same_version(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Transactional(a), Self::Transactional(b)) => a == b,
            (Self::Legacy(a), Self::Legacy(b)) => a.same_version(b),
            _ => false,
        }
    }
}

struct EscrowPrefix {
    after_assets: Arc<LedgerState>,
    result: Result<Arc<LedgerState>, (io::ErrorKind, String)>,
}

#[derive(Default)]
struct SenderPending {
    count: u64,
    sequences: HashSet<u64>,
    root_sequences: HashSet<u64>,
    max_sequence: u64,
    swap: bool,
}

impl std::ops::Deref for AdmissionSnapshot {
    type Target = MempoolState;
    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl AdmissionSnapshot {
    fn new(path: &Path, state: Arc<MempoolState>, file: AdmissionMempoolFile) -> Self {
        let mut senders = HashMap::<String, SenderPending>::new();
        let mut ids = HashSet::new();
        let mut add = |sender: &str, sequence, swap, count, root| {
            let item = senders.entry(sender.to_owned()).or_default();
            item.count += count;
            if root {
                item.root_sequences.insert(sequence);
                return;
            }
            item.sequences.insert(sequence);
            item.max_sequence = item.max_sequence.max(sequence);
            item.swap |= swap;
        };
        for e in &state.pending {
            ids.insert(e.tx_id.clone());
            add(
                &e.transfer.unsigned.from,
                e.transfer.unsigned.sequence,
                false,
                1,
                false,
            );
        }
        for e in &state.pending_payment_v2 {
            ids.insert(e.tx_id.clone());
            add(
                &e.payment.unsigned.from,
                e.payment.unsigned.sequence,
                false,
                1,
                false,
            );
        }
        macro_rules! source_family {
            ($entries:expr) => {
                for e in $entries {
                    ids.insert(e.tx_id.clone());
                    add(
                        &e.transaction.unsigned.source,
                        e.transaction.unsigned.sequence,
                        false,
                        1,
                        e.transaction.unsigned.root_business.is_some(),
                    );
                }
            };
        }
        for e in &state.pending_asset_transactions {
            ids.insert(e.tx_id.clone());
            let root = e.transaction.unsigned.uses_root_authority();
            add(
                &e.transaction.unsigned.source,
                e.transaction.unsigned.sequence,
                false,
                u64::from(!e.transaction.unsigned.operation.is_key_edit()),
                root,
            );
        }
        source_family!(&state.pending_escrow_transactions);
        source_family!(&state.pending_nft_transactions);
        source_family!(&state.pending_offer_transactions);
        for e in &state.pending_atomic_swaps {
            ids.insert(e.tx_id.clone());
            let a = &e.transaction.unsigned.leg_0;
            let b = &e.transaction.unsigned.leg_1;
            add(&a.owner, a.sequence, true, 1, a.root_authority.is_some());
            add(
                &b.owner,
                b.sequence,
                true,
                u64::from(a.owner != b.owner),
                b.root_authority.is_some(),
            );
        }
        for e in &state.pending_fastlane_primary {
            ids.insert(e.tx_id.clone());
            match &e.transaction.operation {
                postfiat_types::FastLanePrimaryOperationV1::Deposit { signed } => add(
                    &signed.deposit.source_address,
                    signed.deposit.sequence,
                    false,
                    1,
                    signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id(),
                ),
                postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } => add(
                    &signed.deposit.source_address,
                    signed.deposit.sequence,
                    false,
                    1,
                    signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id(),
                ),
                op => {
                    if let Some(fee) = op.submission_fee() {
                        add(&fee.fee_payer, fee.sequence, false, 1, false);
                    }
                }
            }
        }
        Self {
            ordinary_count: state.ordinary_count(),
            file,
            state,
            path: path.to_owned(),
            senders,
            ids,
            tolerant_escrow: Mutex::default(),
            root_prefix: Mutex::default(),
            sorted: Default::default(),
            checked_receipts: Default::default(),
        }
    }
    pub fn count(&self, sender: &str) -> u64 {
        self.senders.get(sender).map_or(0, |s| s.count)
    }
    pub fn next_sequence(&self, sender: &str, committed: u64) -> io::Result<u64> {
        self.senders
            .get(sender)
            .map_or(committed, |s| s.max_sequence.max(committed))
            .checked_add(1)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("sender `{sender}` sequence is exhausted"),
                )
            })
    }
    // A concurrent process may have changed the file during the dry run. Never
    // publish against a different version, even if only its order changed.
    pub fn append(
        &self,
        store: &NodeStore,
        add: impl FnOnce(&mut MempoolState),
    ) -> io::Result<Arc<MempoolState>> {
        self.append_with_prefix(store, add, None)
    }

    pub fn append_control(
        &self,
        store: &NodeStore,
        updated: MempoolState,
        base: &LedgerState,
        execution: &PendingExecution<'_>,
        overlay: LedgerState,
    ) -> io::Result<Arc<MempoolState>> {
        let prefix =
            VerifiedControlPrefix::new(base, execution, overlay, ordinary_pending(&updated));
        self.append_with_prefix(store, |state| *state = updated, Some(prefix))
    }

    fn append_with_prefix(
        &self,
        store: &NodeStore,
        add: impl FnOnce(&mut MempoolState),
        prefix: Option<VerifiedControlPrefix>,
    ) -> io::Result<Arc<MempoolState>> {
        let _lock = store.lock_mempool_mutation()?;
        let current = store.open_admission_mempool()?;
        #[cfg(unix)]
        let matches = self.file.same_version(&current);
        #[cfg(not(unix))]
        let matches = *self.state == store.read_admission_mempool(&mut { current })?;
        if !matches {
            return Err(postfiat_storage::admission_version_conflict(
                "pending file changed during admission; retry submission",
            ));
        }
        let mut updated = (*self.state).clone();
        add(&mut updated);
        let file = store.write_admission_mempool_unlocked(&updated)?;
        let updated = Arc::new(updated);
        if let Some(file) = file {
            let mut snapshot = AdmissionSnapshot::new(store.data_dir(), updated.clone(), file);
            snapshot.root_prefix = Mutex::new(prefix);
            let snapshot = Arc::new(snapshot);
            let mut files = FILES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cache_snapshot(&mut files, snapshot);
        }
        Ok(updated)
    }
    pub fn contains_tx(&self, id: &str) -> bool {
        self.ids.contains(id)
    }
    pub fn has_sender_sequence(&self, sender: &str, sequence: u64) -> bool {
        self.senders
            .get(sender)
            .is_some_and(|s| s.sequences.contains(&sequence))
    }
    pub fn has_account_sequence(&self, sender: &str, sequence: u64, root: bool) -> bool {
        if root {
            return self
                .senders
                .get(sender)
                .is_some_and(|s| s.root_sequences.contains(&sequence));
        }
        self.has_sender_sequence(sender, sequence)
    }
    pub fn limit_refusal(&self, sender: &str) -> Option<(io::ErrorKind, &'static str, String)> {
        crate::mempool_proposals::admission_limit_refusal(
            self.ordinary_count,
            sender,
            self.count(sender),
            self.senders.get(sender).is_some_and(|s| s.swap),
        )
    }
    pub fn enforce_limits(&self, sender: &str) -> io::Result<()> {
        match self.limit_refusal(sender) {
            Some((kind, _, msg)) => Err(io::Error::new(kind, msg)),
            None => Ok(()),
        }
    }
    // The earlier checkpoint pins all execution inputs (including height and
    // compatibility). Its allocation stays alive while the result is cached.
    pub fn tolerant_escrow(
        &self,
        after_assets: Arc<LedgerState>,
        build: impl FnOnce(&LedgerState) -> io::Result<LedgerState>,
    ) -> io::Result<Arc<LedgerState>> {
        let mut slot = self
            .tolerant_escrow
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !slot
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(&s.after_assets, &after_assets))
        {
            let result = build(&after_assets)
                .map(Arc::new)
                .map_err(|e| (e.kind(), e.to_string()));
            *slot = Some(EscrowPrefix {
                after_assets,
                result,
            });
        }
        slot.as_ref()
            .unwrap()
            .result
            .clone()
            .map_err(|(kind, message)| io::Error::new(kind, message))
    }
    pub fn checkpoint(
        &self,
        base: &LedgerState,
        execution: &PendingExecution<'_>,
        stage: PendingStage,
    ) -> Result<Arc<LedgerState>, StalePending> {
        if execution.genesis.root_account_hash.is_some() && self.state.len() != self.ordinary_count
        {
            let (overlay, ordinary) = {
                let mut slot = self
                    .root_prefix
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !slot
                    .as_ref()
                    .is_some_and(|prefix| prefix.matches(base, execution))
                {
                    let mut ledger = base.clone();
                    for control in self
                        .pending_asset_transactions
                        .iter()
                        .filter(|e| e.transaction.unsigned.uses_root_authority())
                    {
                        crate::mempool_pending_view::run_entries(
                            std::slice::from_ref(control),
                            execution,
                            &mut ledger,
                        )?;
                    }
                    *slot = Some(VerifiedControlPrefix::new(
                        base,
                        execution,
                        ledger,
                        ordinary_pending(self),
                    ));
                }
                let prefix = slot.as_ref().expect("verified root controls");
                (prefix.ledger.clone(), prefix.ordinary.clone())
            };
            return snapshot_checkpoint(&self.path, &overlay, &ordinary, execution, stage);
        }
        snapshot_checkpoint(&self.path, base, &self.state, execution, stage)
    }
}

static FILES: Mutex<VecDeque<Arc<AdmissionSnapshot>>> = Mutex::new(VecDeque::new());

pub(super) fn admission_snapshot(store: &NodeStore) -> io::Result<Arc<AdmissionSnapshot>> {
    let prior = FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|s| s.path == store.data_dir())
        .cloned();
    let mut opened = store.open_admission_mempool()?;
    if let Some(hit) = prior.as_ref().filter(|s| s.file.same_version(&opened)) {
        return Ok(hit.clone());
    }
    let state = store.read_admission_mempool(&mut opened)?;
    let snapshot = Arc::new(AdmissionSnapshot::new(
        store.data_dir(),
        Arc::new(state),
        opened,
    ));
    let mut files = FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(current) = files.iter().find(|s| s.path == store.data_dir()) {
        if current.file.same_version(&snapshot.file) {
            return Ok(current.clone());
        }
        if !prior.as_ref().is_some_and(|old| Arc::ptr_eq(old, current)) {
            return Ok(snapshot);
        }
    }
    cache_snapshot(&mut files, snapshot.clone());
    Ok(snapshot)
}

fn cache_snapshot(files: &mut VecDeque<Arc<AdmissionSnapshot>>, snapshot: Arc<AdmissionSnapshot>) {
    files.retain(|s| s.path != snapshot.path);
    if files.len() >= if cfg!(test) { 512 } else { 4 } {
        files.pop_front();
    }
    files.push_back(snapshot);
}

/// Load the pending ledger once before a long-lived RPC reader starts serving.
/// A stale entry is cached at its family, so earlier prefixes remain usable.
pub fn warm_admission_quotes(data_dir: &Path) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    let _lease = store.transactional_store_lease()?;
    let snapshot = admission_snapshot(&store)?;
    if snapshot.is_empty() {
        return Ok(());
    }
    let genesis = store.read_genesis()?;
    let base = admission_base_ledger(&store)?;
    let bridge_governance = store.read_governance()?;
    let execution = PendingExecution {
        genesis: &genesis,
        block_height: next_block_height_from_chain_tip(&store, &genesis)?,
        compatibility: asset_execution_compatibility_from_store(&store, &bridge_governance)?,
        orchard_balances: &crate::mempool_proposals::pending_asset_orchard_balances(
            &store, &snapshot,
        )?,
    };
    let _ = snapshot.checkpoint(&base, &execution, PendingStage::Offers);
    Ok(())
}

/// Re-run an operation against the current admission inputs after a snapshot version change.
pub fn retry_admission_version<T>(mut run: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for delay_ms in [2, 8] {
        match run() {
            Err(error) if postfiat_storage::is_admission_version_conflict(&error) => {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            result => return result,
        }
    }
    run()
}
