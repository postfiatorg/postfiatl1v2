use super::*;
use crate::mempool_pending_view::{
    snapshot_checkpoint, PendingExecution, PendingStage, StalePending,
};
use postfiat_storage::AdmissionMempoolFile;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

pub(super) struct AdmissionSnapshot {
    file: AdmissionMempoolFile,
    pub state: Arc<MempoolState>,
    pub(super) ids: HashSet<String>,
    pub(super) sorted: std::sync::OnceLock<bool>,
    pub(super) checked_receipts: Mutex<Option<postfiat_storage::TransactionalStoreMetaV1>>,
    tolerant_escrow: Mutex<Option<EscrowPrefix>>,
    senders: HashMap<String, SenderPending>,
}

struct EscrowPrefix {
    after_assets: Arc<LedgerState>,
    result: Result<Arc<LedgerState>, (io::ErrorKind, String)>,
}

#[derive(Default)]
struct SenderPending {
    count: u64,
    sequences: HashSet<u64>,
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
    fn new(state: MempoolState, file: AdmissionMempoolFile) -> Self {
        let mut senders = HashMap::<String, SenderPending>::new();
        let mut ids = HashSet::new();
        let mut add = |sender: &str, sequence, swap, count| {
            let item = senders.entry(sender.to_owned()).or_default();
            item.count += count;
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
            );
        }
        for e in &state.pending_payment_v2 {
            ids.insert(e.tx_id.clone());
            add(
                &e.payment.unsigned.from,
                e.payment.unsigned.sequence,
                false,
                1,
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
                    );
                }
            };
        }
        source_family!(&state.pending_asset_transactions);
        source_family!(&state.pending_escrow_transactions);
        source_family!(&state.pending_nft_transactions);
        source_family!(&state.pending_offer_transactions);
        for e in &state.pending_atomic_swaps {
            ids.insert(e.tx_id.clone());
            let a = &e.transaction.unsigned.leg_0;
            let b = &e.transaction.unsigned.leg_1;
            add(&a.owner, a.sequence, true, 1);
            add(&b.owner, b.sequence, true, u64::from(a.owner != b.owner));
        }
        for e in &state.pending_fastlane_primary {
            ids.insert(e.tx_id.clone());
            match &e.transaction.operation {
                postfiat_types::FastLanePrimaryOperationV1::Deposit { signed } => add(
                    &signed.deposit.source_address,
                    signed.deposit.sequence,
                    false,
                    1,
                ),
                postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit { signed } => add(
                    &signed.deposit.source_address,
                    signed.deposit.sequence,
                    false,
                    1,
                ),
                _ => {}
            }
        }
        Self {
            file,
            state: Arc::new(state),
            senders,
            ids,
            tolerant_escrow: Mutex::default(),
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
            .map_or(committed, |s| s.max_sequence)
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
    pub fn append(&self, store: &NodeStore, add: impl FnOnce(&mut MempoolState)) -> io::Result<()> {
        let _lock = store.lock_mempool_mutation()?;
        let current = store.open_admission_mempool()?;
        #[cfg(unix)]
        let matches = self.file.same_version(&current);
        #[cfg(not(unix))]
        let matches = *self.state == store.read_admission_mempool(&mut { current })?;
        if !matches {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "pending file changed during admission; retry submission",
            ));
        }
        let mut updated = (*self.state).clone();
        add(&mut updated);
        store.write_mempool_unlocked(&updated)
    }
    pub fn contains_tx(&self, id: &str) -> bool {
        self.ids.contains(id)
    }
    pub fn has_sender_sequence(&self, sender: &str, sequence: u64) -> bool {
        self.senders
            .get(sender)
            .is_some_and(|s| s.sequences.contains(&sequence))
    }
    pub fn limit_refusal(&self, sender: &str) -> Option<(io::ErrorKind, &'static str, String)> {
        crate::mempool_proposals::admission_limit_refusal(
            self.len(),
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
        snapshot_checkpoint(base, &self.state, execution, stage)
    }
}

struct CachedFile {
    path: PathBuf,
    snapshot: Arc<AdmissionSnapshot>,
}

static FILES: Mutex<VecDeque<CachedFile>> = Mutex::new(VecDeque::new());

pub(super) fn admission_snapshot(store: &NodeStore) -> io::Result<Arc<AdmissionSnapshot>> {
    let mut opened = store.open_admission_mempool()?;
    {
        let files = FILES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(file) = files
            .iter()
            .find(|f| f.path == store.data_dir() && f.snapshot.file.same_version(&opened))
        {
            return Ok(file.snapshot.clone());
        }
    }
    let state = store.read_admission_mempool(&mut opened)?;
    let snapshot = Arc::new(AdmissionSnapshot::new(state, opened));
    let mut files = FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    files.retain(|f| f.path != store.data_dir());
    if files.len() >= if cfg!(test) { 512 } else { 4 } {
        files.pop_front();
    }
    files.push_back(CachedFile {
        path: store.data_dir().to_owned(),
        snapshot: snapshot.clone(),
    });
    Ok(snapshot)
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
    let execution = PendingExecution {
        genesis: &genesis,
        block_height: next_block_height_from_chain_tip(&store, &genesis)?,
        compatibility: asset_execution_compatibility_from_store(&store)?,
        orchard_balances: &crate::mempool_proposals::pending_asset_orchard_balances(
            &store, &snapshot,
        )?,
    };
    let _ = snapshot.checkpoint(&base, &execution, PendingStage::Offers);
    Ok(())
}
