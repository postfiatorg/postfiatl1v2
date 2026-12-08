//! Decoded reads belong to one exclusive redb handle and an authenticated
//! metadata record. The metadata and each miss are read in one MVCC snapshot.
//! Commit advances the entry only after durability. Pruning changes metadata,
//! and a reopened handle starts cold unless the idle handoff proves continuity.
use super::*;

pub(super) struct BlockReads {
    meta: TransactionalStoreMetaV1,
    ledger: Option<Arc<LedgerState>>,
    // Only IDs in a locally executed ledger enter this map.
    anchors: HashMap<String, FastPayVersionFenceV1>,
    missing: BTreeSet<String>,
    base_pending: Option<Vec<FastPayVersionFenceV1>>,
}

impl TransactionalStore {
    fn with_block_reads<T>(
        &self,
        read: impl FnOnce(&TransactionalReadSnapshot, &mut BlockReads) -> StorageResult<T>,
    ) -> StorageResult<T> {
        // Barrier, then cache: a checkpoint install commits, and so takes the
        // cache, while it holds the barrier. The snapshot is opened under both.
        #[cfg(feature = "ledger-engine")]
        let barrier = self.checkpoint_publication.read().map_err(database_error)?;
        let mut guard = self.block_reads.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = self.snapshot_from(self.published_read_in_barrier()?)?;
        #[cfg(feature = "ledger-engine")]
        drop(barrier);
        let state = match guard.as_mut() {
            Some(state) if state.meta == *snapshot.meta() => state,
            _ => guard.insert(BlockReads {
                meta: snapshot.meta().clone(),
                ledger: None,
                anchors: HashMap::new(),
                missing: BTreeSet::new(),
                base_pending: None,
            }),
        };
        read(&snapshot, state)
    }

    pub fn shared_ledger(&self) -> StorageResult<Option<Arc<LedgerState>>> {
        self.with_block_reads(|snapshot, state| {
            if state.ledger.is_none() {
                state.ledger = snapshot.current_state(STATE_LEDGER)?.map(Arc::new);
            }
            Ok(state.ledger.clone())
        })
    }

    /// Check a freshly authenticated signing read against the execution cache
    /// for this parent. A cold guard has no cached execution value to compare.
    pub fn conflicts_with_cached_ledger(
        &self,
        parent: &TransactionalStoreMetaV1,
        durable: &LedgerState,
    ) -> bool {
        let reads = self.block_reads.lock().unwrap_or_else(|e| e.into_inner());
        reads
            .as_ref()
            .filter(|state| &state.meta == parent)
            .and_then(|state| state.ledger.as_deref())
            .is_some_and(|cached| cached != durable)
    }

    /// Compare each supplied consensusless, confirmed ledger fence to its
    /// durable anchor. Also compare on hits: a local execution can change the
    /// decision or the evidence while retaining the same lock ID.
    pub fn unanchored_block_fences(
        &self,
        fences: &[FastPayVersionFenceV1],
    ) -> StorageResult<Vec<FastPayVersionFenceV1>> {
        self.with_block_reads(|snapshot, state| {
            let is_base = state
                .ledger
                .as_ref()
                .is_some_and(|ledger| ledger.fastpay_version_fences.as_slice() == fences);
            if let Some(result) = state.base_pending.as_ref().filter(|_| is_base) {
                return Ok(result.clone());
            }
            let mut pending = Vec::new();
            let mut missing = BTreeSet::new();
            for fence in fences.iter().filter(|fence| {
                fence.origin == postfiat_types::FastPayFenceOriginV1::Consensusless
                    && matches!(
                        fence.decision,
                        postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }
                    )
            }) {
                if !state.anchors.contains_key(&fence.lock_id)
                    && !state.missing.contains(&fence.lock_id)
                {
                    if let Some((_, anchor)) = snapshot.anchor_at(&fence.lock_id)? {
                        state.anchors.insert(fence.lock_id.clone(), anchor);
                    }
                }
                match state.anchors.get(&fence.lock_id) {
                    Some(anchor) if anchor == fence => {}
                    Some(_) => {
                        return Err(StorageError::new(
                            StorageErrorCode::IntegrityFailure,
                            format!(
                                "anchored FastPay effect `{}` conflicts with live ledger evidence",
                                fence.lock_id
                            ),
                        ))
                    }
                    None => {
                        missing.insert(fence.lock_id.clone());
                        pending.push(fence.clone());
                    }
                }
            }
            // Replace, rather than accumulate, negative lookups from proposals.
            state.missing = missing;
            if is_base {
                state.base_pending = Some(pending.clone());
            }
            Ok(pending)
        })
    }

    pub(super) fn advance_block_reads(
        &self,
        parent: &TransactionalStoreMetaV1,
        next: &TransactionalStoreMetaV1,
        commit: &CommitFinalizedBlock<'_>,
    ) {
        let mut guard = self.block_reads.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(state) = guard.as_mut().filter(|state| &state.meta == parent) {
            state.meta = next.clone();
            state.base_pending = None;
            if let Some(ledger) = commit.current_state.ledger {
                state.ledger = Some(Arc::new(ledger.clone()));
            }
            for effect in &commit.block.fastpay_pre_state_effects {
                state.missing.remove(&effect.lock_id);
                state.anchors.insert(effect.lock_id.clone(), effect.clone());
            }
        }
    }
}
