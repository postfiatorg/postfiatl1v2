//! Decoded reads belong to one exclusive redb handle and an authenticated
//! metadata record. The metadata and each miss are read in one MVCC snapshot.
//! Commit advances the entry only after durability. Pruning changes metadata,
//! and a reopened handle starts cold unless the idle handoff proves continuity.
use super::*;

pub(super) struct BlockReads {
    meta: TransactionalStoreMetaV1,
    ledger: Option<Arc<LedgerState>>,
    governance: Option<Arc<GovernanceState>>,
    shielded: Option<Arc<ShieldedState>>,
    bridge: Option<Arc<BridgeState>>,
    additional_raw: HashMap<String, Arc<[u8]>>,
    tip_block: Option<Arc<BlockRecord>>,
    #[cfg(feature = "ledger-engine")]
    epoch: Arc<()>,
    // Only IDs in a locally executed ledger enter this map.
    anchors: HashMap<String, FastPayVersionFenceV1>,
    missing: BTreeSet<String>,
    base_pending: Option<Vec<FastPayVersionFenceV1>>,
}

impl BlockReads {
    fn at<'a>(guard: &'a mut Option<Self>, meta: &TransactionalStoreMetaV1) -> &'a mut Self {
        if guard.as_ref().is_some_and(|state| state.meta != *meta) {
            *guard = None;
        }
        guard.get_or_insert_with(|| BlockReads {
            meta: meta.clone(),
            ledger: None,
            governance: None,
            shielded: None,
            bridge: None,
            additional_raw: HashMap::new(),
            tip_block: None,
            #[cfg(feature = "ledger-engine")]
            epoch: Arc::new(()),
            anchors: HashMap::new(),
            missing: BTreeSet::new(),
            base_pending: None,
        })
    }
}

impl TransactionalStore {
    /// An opaque continuity token for the engine's verified domain reads.
    /// A cold open or unproven idle handoff always creates a fresh token,
    /// even if another writer left the tip identifiers unchanged.
    #[cfg(feature = "ledger-engine")]
    pub fn block_read_epoch(&self, snapshot: &TransactionalReadSnapshot) -> Arc<()> {
        let mut guard = self.block_reads.lock().unwrap_or_else(|e| e.into_inner());
        BlockReads::at(&mut guard, snapshot.meta()).epoch.clone()
    }

    pub fn block(&self, height: u64) -> StorageResult<Option<BlockRecord>> {
        let block = self.with_block_reads(|snapshot, state| {
            if height != state.meta.finalized_height {
                return Ok((None, snapshot.block(height)?));
            }
            if state.tip_block.is_none() {
                state.tip_block = snapshot.block(height)?.map(Arc::new);
            }
            Ok((state.tip_block.clone(), None))
        })?;
        Ok(match block {
            (Some(cached), _) => Some((*cached).clone()),
            (None, uncached) => uncached,
        })
    }

    pub fn current_state_raw(&self, domain: &str) -> StorageResult<Option<Vec<u8>>> {
        validate_state_domain(domain, false)?;
        if !ALLOWED_ADDITIONAL_STATE_DOMAINS.contains(&domain) {
            let transaction = self.published_read()?;
            self.counters
                .read_transactions
                .fetch_add(1, Ordering::Relaxed);
            let table = transaction
                .open_table(CURRENT_STATE)
                .map_err(database_error)?;
            return read_authenticated(
                &table,
                CURRENT_STATE_TABLE,
                domain.as_bytes(),
                MAX_CURRENT_STATE_BYTES,
                &self.integrity_key,
                &self.counters,
            );
        }
        let raw = self.with_block_reads(|snapshot, state| {
            if let Some(raw) = state.additional_raw.get(domain) {
                return Ok((Some(Arc::clone(raw)), None));
            }
            let raw = snapshot.current_state_raw(domain)?;
            if let Some(bytes) = &raw {
                state
                    .additional_raw
                    .insert(domain.to_owned(), Arc::from(bytes.as_slice()));
            }
            Ok((None, raw))
        })?;
        Ok(match raw {
            (Some(cached), _) => Some(cached.to_vec()),
            (None, uncached) => uncached,
        })
    }

    pub fn governance(&self) -> StorageResult<Option<GovernanceState>> {
        let cached = self.with_block_reads(|snapshot, state| {
            if state.governance.is_none() {
                state.governance = snapshot.current_state(STATE_GOVERNANCE)?.map(Arc::new);
            }
            Ok(state.governance.clone())
        })?;
        Ok(cached.map(|value| (*value).clone()))
    }

    pub fn shielded(&self) -> StorageResult<Option<ShieldedState>> {
        let cached = self.with_block_reads(|snapshot, state| {
            if state.shielded.is_none() {
                state.shielded = snapshot.current_state(STATE_SHIELDED)?.map(Arc::new);
            }
            Ok(state.shielded.clone())
        })?;
        Ok(cached.map(|value| (*value).clone()))
    }

    pub fn bridge(&self) -> StorageResult<Option<BridgeState>> {
        let cached = self.with_block_reads(|snapshot, state| {
            if state.bridge.is_none() {
                state.bridge = snapshot.current_state(STATE_BRIDGE)?.map(Arc::new);
            }
            Ok(state.bridge.clone())
        })?;
        Ok(cached.map(|value| (*value).clone()))
    }

    fn with_block_reads<T>(
        &self,
        read: impl FnOnce(&TransactionalReadSnapshot, &mut BlockReads) -> StorageResult<T>,
    ) -> StorageResult<T> {
        // Barrier, then cache: a checkpoint install commits, and so takes the
        // cache, while it holds the barrier. The snapshot is opened under both.
        #[cfg(feature = "ledger-engine")]
        let barrier = self.read_checkpoint_publication()?;
        let mut guard = self.block_reads.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = self.snapshot_from(self.published_read_in_barrier()?)?;
        #[cfg(feature = "ledger-engine")]
        drop(barrier);
        let state = BlockReads::at(&mut guard, snapshot.meta());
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
        let cached = {
            let reads = self.block_reads.lock().unwrap_or_else(|e| e.into_inner());
            reads
                .as_ref()
                .filter(|state| &state.meta == parent)
                .and_then(|state| state.ledger.clone())
        };
        cached.is_some_and(|cached| cached.as_ref() != durable)
    }

    /// Check freshly authenticated signing-guard reads against every cached
    /// domain and tip block for `parent`. Any divergence between the in-memory
    /// cache and the freshly authenticated on-disk snapshot blocks voting.
    #[allow(clippy::too_many_arguments)]
    pub fn conflicts_with_cached_vote_parent(
        &self,
        parent: &TransactionalStoreMetaV1,
        tip_block: Option<&BlockRecord>,
        ledger: Option<&LedgerState>,
        governance: Option<&GovernanceState>,
        shielded: Option<&ShieldedState>,
        bridge: Option<&BridgeState>,
        validator_registry_raw: Option<&[u8]>,
    ) -> bool {
        let cached = {
            let reads = self.block_reads.lock().unwrap_or_else(|e| e.into_inner());
            reads
                .as_ref()
                .filter(|state| &state.meta == parent)
                .map(|state| {
                    (
                        state.tip_block.clone(),
                        state.ledger.clone(),
                        state.governance.clone(),
                        state.shielded.clone(),
                        state.bridge.clone(),
                        state.additional_raw.get("validator_registry").cloned(),
                    )
                })
        };
        let Some((
            cached_tip_block,
            cached_ledger,
            cached_governance,
            cached_shielded,
            cached_bridge,
            cached_registry,
        )) = cached
        else {
            return false;
        };
        if let (Some(cached), Some(durable)) = (cached_tip_block, tip_block) {
            if cached.as_ref() != durable {
                return true;
            }
        }
        if let (Some(cached), Some(durable)) = (cached_ledger, ledger) {
            if cached.as_ref() != durable {
                return true;
            }
        }
        if let (Some(cached), Some(durable)) = (cached_governance, governance) {
            if cached.as_ref() != durable {
                return true;
            }
        }
        if let (Some(cached), Some(durable)) = (cached_shielded, shielded) {
            if cached.as_ref() != durable {
                return true;
            }
        }
        if let (Some(cached), Some(durable)) = (cached_bridge, bridge) {
            if cached.as_ref() != durable {
                return true;
            }
        }
        if let (Some(cached), Some(durable)) = (cached_registry, validator_registry_raw) {
            if cached.as_ref() != durable {
                return true;
            }
        }
        false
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
            // write_current_state only replaces supplied rows.
            if let Some(value) = commit.current_state.governance {
                state.governance = Some(Arc::new(value.clone()));
            }
            if let Some(value) = commit.current_state.shielded {
                state.shielded = Some(Arc::new(value.clone()));
            }
            if let Some(value) = commit.current_state.bridge {
                state.bridge = Some(Arc::new(value.clone()));
            }
            for value in commit.current_state.additional {
                state.additional_raw.insert(
                    value.domain.clone(),
                    Arc::from(value.canonical_bytes.as_slice()),
                );
            }
            state.tip_block = Some(Arc::new(commit.block.clone()));
            for effect in &commit.block.fastpay_pre_state_effects {
                state.missing.remove(&effect.lock_id);
                state.anchors.insert(effect.lock_id.clone(), effect.clone());
            }
        }
    }
}
