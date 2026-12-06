//! The typed engine parent shared by proposal, vote, commit and signing reads.
use super::{certified::*, engine_changes};
use crate::*;
use postfiat_state_engine::{bare_root, wrap, Config, Engine, Hash, Limits, Origin};
use postfiat_types::keyed_ledger::Mirror;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Serialize, Deserialize)]
struct RestartAnchor {
    height: u64,
    block_hash: String,
    domains: Domains,
    clock: Vec<BlockRecord>,
}

impl RestartAnchor {
    fn load(store: &NodeStore, manifest: &[u8; 32]) -> io::Result<Option<Self>> {
        let Some(bytes) = store.read_engine_anchor(manifest)? else {
            return Ok(None);
        };
        let mut anchor: Self = serde_json::from_slice(&bytes)?;
        postfiat_storage::pq_pool::hydrate(store.data_dir(), &mut anchor.domains.shielded)?;
        Ok(Some(anchor))
    }
}

/// Redb commits these already checked values atomically with its certified tip.
/// Only the missing transition needs recovery. The MAC covers both key and value.
#[derive(Serialize, Deserialize)]
struct Redo {
    evidence: Vec<u8>,
    changes: postfiat_types::keyed_ledger::Changes,
    receipts: Vec<Receipt>,
}

impl Redo {
    fn load(
        snapshot: &postfiat_storage::transactional::TransactionalReadSnapshot,
    ) -> io::Result<Option<Self>> {
        snapshot
            .engine_redo()?
            .map(|bytes| serde_cbor::from_slice(&bytes).map_err(invalid_data))
            .transpose()
    }

    fn restore(
        &self,
        store: &NodeStore,
        verifier: &Verifier,
        view: &postfiat_state_engine::View,
        bytes: &[u8],
    ) -> io::Result<(Execution, Mirror)> {
        if self.evidence != bytes {
            return Err(invalid("restart evidence differs from live commit"));
        }
        let evidence: Evidence = serde_json::from_slice(bytes)?;
        let (snapshot, pending) = store.transactional_store()?.engine_recovery_snapshot()?;
        let meta = snapshot.meta();
        let h = evidence.block.header.height;
        if !pending
            || view.height().checked_add(1) != Some(h)
            || meta.finalized_height != h
            || snapshot.block(h)?.as_ref() != Some(&evidence.block)
        {
            return Err(invalid("restart evidence differs from durable tip"));
        }
        let mut domains = verifier.domains(view.id())?;
        evidence.check_parent(&domains)?;
        domains.registry = snapshot
            .current_state("validator_registry")?
            .ok_or_else(|| invalid("missing registry"))?;
        domains.governance = snapshot
            .current_state("governance")?
            .ok_or_else(|| invalid("missing governance"))?;
        domains.bridge = snapshot
            .current_state("bridge")?
            .ok_or_else(|| invalid("missing bridge"))?;
        domains.shielded = snapshot
            .current_state("shielded")?
            .ok_or_else(|| invalid("missing shielded state"))?;
        postfiat_storage::pq_pool::hydrate(store.data_dir(), &mut domains.shielded)?;
        domains.history = meta.ordered_history_commitment();
        let mut rows = postfiat_types::keyed_ledger::Rows::new();
        view.visit(|k, v| {
            rows.insert(k.to_vec(), v.to_vec());
            Ok(())
        })?;
        for (k, v) in &self.changes {
            match v {
                Some(v) => {
                    rows.insert(k.clone(), v.clone());
                }
                None => {
                    rows.remove(k);
                }
            }
        }
        let (ledger, mirror) = Mirror::from_rows(rows)?;
        let execution = Execution {
            ledger,
            domains,
            changes: self.changes.clone(),
            receipts: self.receipts.clone(),
        };
        evidence.checked_block(&verifier.genesis, view, &execution)?;
        Ok((execution, mirror))
    }
}

struct Runtime {
    db: Engine,
    verifier: Arc<Verifier>,
    ledger: Arc<LedgerState>,
    mirror: Mirror,
    domains: Domains,
    genesis_state_root: String,
    needs_restart_anchor: bool,
    prepared: Option<(BlockRecord, BatchArchiveEntry, Execution)>,
    signed_tip: Option<(Hash, Hash, String)>,
}

static STORES: LazyLock<Mutex<BTreeMap<PathBuf, Runtime>>> = LazyLock::new(Default::default);

impl Runtime {
    fn open(store: &NodeStore, genesis: &Genesis, initialize: bool) -> io::Result<Self> {
        genesis.validate().map_err(invalid)?;
        let genesis_digest = digest(&genesis_hash(genesis))?;
        let faucet = read_genesis_faucet_account_file(store.data_dir(), genesis)?;
        let mut ledger = genesis_ledger_state(genesis, faucet)?;
        let mirror = Mirror::new(&mut ledger)?;
        let chain = genesis.chain_id.as_bytes();
        let origin = Origin {
            chain_id: chain.to_vec(),
            genesis_digest,
            version: genesis.protocol_version,
            parent_id: genesis_digest,
            wrapped_root: wrap(
                chain,
                &genesis_digest,
                genesis.protocol_version,
                &bare_root(mirror.rows())?,
            )?,
        };
        let genesis_wrapped = origin.wrapped_root;
        let config = Config::new(
            origin,
            Limits {
                record: 128 << 20,
                stage: 256 << 20,
                resident: 8usize << 30,
                leases: 16,
                disk_reserve: 256 << 20,
            },
            &store.ledger_engine_seal_key(),
        )?;
        #[cfg(test)]
        let config = config.with_io_hook(|_| {
            crash_boundary();
            Ok(())
        });
        let dir = store.data_dir().join("ledger-engine");
        let registry =
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_GENESIS_FILE))?;
        let domains = Domains::genesis(genesis, registry)?;
        let genesis_state_root = replicated_state_root(
            genesis,
            &domains.governance,
            &ledger,
            &[],
            &domains.shielded,
            &domains.bridge,
        )?;
        let verifier = Arc::new(Verifier::new(
            genesis.clone(),
            genesis_digest,
            domains.clone(),
        )?);
        // A durable pending WAL tip must match the locally preflighted receipt
        // bytes as well as the signed roots. Use redb's authenticated transition
        // while scanning that record, including an interrupted append.
        let redo = if !initialize && dir.try_exists()? {
            let (snapshot, _) = store.transactional_store()?.engine_recovery_snapshot()?;
            Redo::load(&snapshot)?
        } else {
            None
        };
        let opening_redo = Arc::new(Mutex::new(redo));
        let wal_redo = Arc::clone(&opening_redo);
        let shared = verifier.clone();
        let recovery_store = store.clone();
        let verify = move |view: &postfiat_state_engine::View, bytes: &[u8]| {
            let redo = wal_redo
                .lock()
                .unwrap()
                .take_if(|record| record.evidence == bytes);
            if let Some(redo) = redo {
                let (execution, mirror) = redo.restore(&recovery_store, &shared, view, bytes)?;
                let evidence: Evidence = serde_json::from_slice(bytes)?;
                let checked = evidence.checked_block(&shared.genesis, view, &execution)?;
                shared.remember_parent(
                    checked.id,
                    checked.signed_root.unwrap(),
                    execution.ledger,
                    mirror,
                );
                shared.prepare(view, bytes, checked, execution.domains)?;
                shared.record_recovered_clock(&evidence.block);
            }
            shared.verify(view, bytes)
        };
        let mut needs_restart_anchor = false;
        let (db, ledger, mirror) = if initialize || !dir.try_exists()? {
            store.require_engine_writer()?;
            let db = Engine::create(
                &dir,
                config,
                mirror.rows().iter().map(|(k, v)| (k.clone(), v.clone())),
                verify,
                None,
            )?;
            (db, ledger, mirror)
        } else {
            let current: [u8; 32] = std::fs::read(dir.join("CURRENT"))?
                .try_into()
                .map_err(|_| invalid("invalid engine manifest pointer"))?;
            let config = match RestartAnchor::load(store, &current)? {
                Some(anchor) => {
                    let tip_id = digest(&anchor.block_hash)?;
                    verifier.set_base(tip_id, anchor.domains)?;
                    verifier.restore_clock(anchor.clock);
                    config.with_anchor(postfiat_state_engine::Anchor {
                        chain_id: chain.to_vec(),
                        genesis_digest,
                        height: anchor.height,
                        tip_id,
                        manifest: current,
                    })
                }
                None => {
                    needs_restart_anchor = true;
                    config
                }
            };
            verifier.remember_parent(genesis_digest, genesis_wrapped, ledger, mirror);
            let db = Engine::open_wait(&dir, config, verify, None)?;
            let (ledger, mirror) = verifier.take_parent(&db.view()?)?;
            (db, ledger, mirror)
        };
        // A missing record is reconstructed by catch_up using live execution.
        opening_redo.lock().unwrap().take();
        let (domains, signed_tip) = match db.tip_evidence() {
            Some(bytes) => {
                let evidence: Evidence = serde_json::from_slice(bytes)?;
                let view = db.view()?;
                (
                    verifier.domains(view.id())?,
                    Some((view.id(), view.wrapped(), evidence.block.header.state_root)),
                )
            }
            None if db.view()?.height() == 0 => (domains, None),
            None => return Err(invalid("missing published tip evidence")),
        };
        Ok(Self {
            db,
            verifier,
            ledger: Arc::new(ledger),
            mirror,
            domains,
            genesis_state_root,
            needs_restart_anchor,
            signed_tip,
            prepared: None,
        })
    }

    fn install_cut(&mut self, store: &NodeStore) -> io::Result<()> {
        let view = self.db.view()?;
        if view.height() == 0
            || (view.height() == self.db.installed_height() && !self.needs_restart_anchor)
        {
            return Ok(());
        }
        let anchor = RestartAnchor {
            height: view.height(),
            block_hash: bytes_to_hex(&view.id()),
            domains: self.domains.clone(),
            clock: self.verifier.clock(),
        };
        let bytes = serde_json::to_vec(&anchor)?;
        if view.height() == self.db.installed_height() {
            store.write_engine_anchor(&self.db.installed_manifest(), &bytes)?;
        } else {
            let built = self.db.begin_checkpoint(0)?.build()?;
            store.write_engine_anchor(&built.manifest_digest(), &bytes)?;
            self.db.finish_checkpoint(built)?;
        }
        self.needs_restart_anchor = false;
        self.verifier.set_base(view.id(), self.domains.clone())?;
        Ok(())
    }

    fn catch_up(&mut self, store: &NodeStore) -> io::Result<()> {
        if !store.storage_backend_mode()?.is_transactional() {
            return Err(invalid(
                "engine profile requires transactional redb storage",
            ));
        }
        let writer = store.transactional_store()?;
        let (redb, pending) = writer.engine_recovery_snapshot()?;
        let meta = redb.meta();
        let genesis = &self.verifier.genesis;
        if meta.genesis_hash != genesis_hash(genesis)
            || meta.chain_id != genesis.chain_id
            || meta.protocol_version != genesis.protocol_version
            || meta.scheduled_activation_height != Some(1)
        {
            return Err(invalid("redb genesis differs from the engine origin"));
        }
        let (height, id, _) = self.db.verify_durable_tip()?;
        if height > meta.finalized_height
            || (height > 0
                && redb.block(height)?.map(|b| b.header.block_hash) != Some(bytes_to_hex(&id)))
        {
            return Err(invalid("redb and ledger engine have conflicting tips"));
        }
        if height < meta.finalized_height {
            store.require_engine_writer()?;
        }
        let cold_recovery = pending && self.prepared.is_none();
        for height in height + 1..=meta.finalized_height {
            let block = redb
                .block(height)?
                .ok_or_else(|| invalid("missing certified block in redb suffix"))?;
            let archive = redb
                .archived_batch(&block.header.batch_kind, &block.header.batch_id)?
                .ok_or_else(|| invalid("missing replay payload in redb suffix"))?;
            let view = self.db.view()?;
            let mut recovered_mirror = None;
            let mut execution = match self.prepared.take() {
                Some((candidate, payload, result)) if candidate == block && payload == archive => {
                    result
                }
                _ => {
                    let replay = execute(
                        &self.verifier,
                        &view,
                        &self.domains,
                        (*self.ledger).clone(),
                        &self.mirror,
                        &block,
                        &archive,
                    );
                    if pending && height == meta.finalized_height {
                        let redo = Redo::load(&redb)?
                            .ok_or_else(|| invalid("missing committed engine transition"))?;
                        let evidence: Evidence = serde_json::from_slice(&redo.evidence)?;
                        if evidence.block != block || evidence.archive != archive {
                            return Err(invalid("restart payload differs from live commit"));
                        }
                        match replay {
                            Ok(result)
                                if result.changes == redo.changes
                                    && result.receipts == redo.receipts
                                    && evidence.checked_block(genesis, &view, &result).is_ok() =>
                            {
                                result
                            }
                            _ => {
                                let (result, mirror) =
                                    redo.restore(store, &self.verifier, &view, &redo.evidence)?;
                                self.verifier.record_recovered_clock(&block);
                                recovered_mirror = Some(mirror);
                                result
                            }
                        }
                    } else {
                        replay?
                    }
                }
            };
            for receipt in &execution.receipts {
                if redb
                    .receipt_occurrences_for_tx_id(&receipt.tx_id)?
                    .into_iter()
                    .find(|(h, _)| *h == height)
                    .map(|(_, r)| r)
                    .as_ref()
                    != Some(receipt)
                {
                    return Err(invalid("redb receipt differs from certified block replay"));
                }
            }
            let wrapped = self.db.preview_wrapped_root(
                genesis.protocol_version,
                engine_changes(execution.changes.clone()),
            )?;
            let evidence =
                Evidence::new(&self.domains, block, archive, &execution.domains, wrapped)?;
            let checked = evidence.checked_block(genesis, &view, &execution)?;
            let id = checked.id;
            let bytes = serde_json::to_vec(&evidence)?;
            self.verifier
                .prepare(&view, &bytes, checked, execution.domains.clone())?;
            drop(view);
            if let Some(mirror) = recovered_mirror {
                self.db.submit(height, id, &bytes)?;
                self.mirror = mirror;
            } else {
                self.mirror.advance_after(&mut execution.ledger, |_| {
                    self.db.submit(height, id, &bytes)?;
                    Ok(())
                })?;
            }
            self.signed_tip = Some((id, wrapped, evidence.block.header.state_root));
            self.domains = execution.domains;
            self.ledger = Arc::new(execution.ledger);
        }
        if redb.current_state_raw("validator_registry")?.as_deref()
            != Some(serde_json::to_vec(&self.domains.registry)?.as_slice())
            || self.domains.history != meta.ordered_history_commitment()
            || redb.current_state("governance")?.as_ref() != Some(&self.domains.governance)
            || redb.current_state("shielded")?.as_ref() != Some(&self.domains.shielded)
            || redb.current_state("bridge")?.as_ref() != Some(&self.domains.bridge)
        {
            return Err(invalid(
                "redb domains differ from independently replayed engine tip",
            ));
        }
        if meta.finalized_height == 0
            && (meta.finalized_block_hash != "genesis"
                || self.genesis_state_root != meta.finalized_state_root)
        {
            return Err(invalid("redb height-zero root differs from pinned genesis"));
        }
        if meta.finalized_height > 0 {
            let view = self.db.view()?;
            if bytes_to_hex(&view.id()) != meta.finalized_block_hash
                || self.signed_tip.as_ref()
                    != Some(&(view.id(), view.wrapped(), meta.finalized_state_root.clone()))
            {
                return Err(invalid("certified engine tip differs from redb metadata"));
            }
        }
        let scheduled_cut = pending
            && (cold_recovery
                || meta.finalized_height == 1
                || meta.finalized_height.is_multiple_of(256));
        let legacy_cut = self.needs_restart_anchor
            && meta.finalized_height > 0
            && store.require_engine_writer().is_ok();
        if scheduled_cut || legacy_cut {
            self.install_cut(store)?;
        }
        if pending {
            store.require_engine_writer()?;
            let path = store.data_dir().join(VALIDATOR_REGISTRY_FILE);
            if read_validator_registry_file(&path).ok().as_ref() != Some(&self.domains.registry) {
                write_validator_registry_file(&path, &self.domains.registry)?;
            }
            writer.publish_engine_tip(meta.finalized_height, &meta.finalized_block_hash)?;
        }
        Ok(())
    }
}

pub(crate) fn initialize(store: &NodeStore, genesis: &Genesis) -> io::Result<()> {
    let mut runtime = Runtime::open(store, genesis, true)?;
    runtime.db.park_writer()?;
    STORES
        .lock()
        .unwrap()
        .insert(std::fs::canonicalize(store.data_dir())?, runtime);
    Ok(())
}

fn with_runtime<T>(
    store: &NodeStore,
    genesis: &Genesis,
    run: impl FnOnce(&mut Runtime) -> io::Result<T>,
) -> io::Result<T> {
    // All callers acquire redb before the engine. The lease lasts through
    // catch-up, which also uses redb to authenticate the receipt occurrences.
    let _redb = store.transactional_store()?;
    let path = std::fs::canonicalize(store.data_dir())?;
    let mut stores = STORES.lock().unwrap();
    let mut runtime = match stores.remove(&path) {
        Some(mut cached) => {
            if cached.db.resume_writer()? {
                cached
            } else {
                let Runtime {
                    db,
                    ledger,
                    mirror,
                    signed_tip,
                    genesis_state_root,
                    ..
                } = cached;
                drop(db);
                let mut reopened = Runtime::open(store, genesis, false)?;
                // An RPC reader can take the writer lease without advancing the block.
                // Preserve candidate journals only when both authenticated bases match.
                if signed_tip == reopened.signed_tip
                    && genesis_state_root == reopened.genesis_state_root
                {
                    reopened.ledger = ledger;
                    reopened.mirror = mirror;
                }
                reopened
            }
        }
        None => Runtime::open(store, genesis, false)?,
    };
    if runtime.verifier.genesis != *genesis {
        return Err(invalid("engine cache bound to different genesis"));
    }
    runtime.catch_up(store)?;
    let result = run(&mut runtime)?;
    runtime.db.park_writer()?;
    stores.insert(path, runtime);
    Ok(result)
}

pub fn parent(store: &NodeStore, genesis: &Genesis) -> io::Result<Arc<LedgerState>> {
    with_runtime(store, genesis, |runtime| Ok(runtime.ledger.clone()))
}

pub(crate) fn prepare_commit(
    store: &NodeStore,
    genesis: &Genesis,
    journal: &OrderedCommitDeltaJournal,
) -> io::Result<Vec<u8>> {
    with_runtime(store, genesis, |runtime| {
        let view = runtime.db.view()?;
        if view.height() == journal.height && view.id() == digest(&journal.block.header.block_hash)?
        {
            return Ok(Vec::new());
        }
        // An in-memory candidate retains its parent epoch. A recovered JSON journal
        // has no epoch and must be independently executed against the current parent.
        let attached = journal
            .ledger
            .as_ref()
            .is_none_or(|ledger| runtime.mirror.is_attached(ledger));
        let execution = execute_or_check_candidate(
            &runtime.verifier,
            &view,
            &runtime.domains,
            (*runtime.ledger).clone(),
            &runtime.mirror,
            &journal.block,
            &journal.archive_entry,
            attached.then_some(journal),
        )?;
        let parent = &runtime.domains;
        let post = &execution.domains;
        if &post.governance != journal.governance.as_ref().unwrap_or(&parent.governance)
            || &post.bridge != journal.bridge.as_ref().unwrap_or(&parent.bridge)
            || &post.shielded != journal.shielded.as_ref().unwrap_or(&parent.shielded)
            || &post.registry
                != journal
                    .validator_registry
                    .as_ref()
                    .unwrap_or(&parent.registry)
            || journal.ordered_batch_id != journal.block.header.batch_id
            || journal.height != journal.block.header.height
            || execution.receipts != journal.receipt_delta
            || (!attached && journal.ledger.as_ref() != Some(&execution.ledger))
        {
            return Err(invalid("candidate differs from the certified execution"));
        }
        let wrapped = runtime.db.preview_wrapped_root(
            genesis.protocol_version,
            engine_changes(execution.changes.clone()),
        )?;
        let evidence = Evidence::new(
            &runtime.domains,
            journal.block.clone(),
            journal.archive_entry.clone(),
            &execution.domains,
            wrapped,
        )?;
        let checked = evidence.checked_block(genesis, &view, &execution)?;
        let bytes = serde_json::to_vec(&evidence)?;
        runtime.db.preflight(&bytes, checked)?;
        let redo = serde_cbor::to_vec(&Redo {
            evidence: bytes,
            changes: execution.changes.clone(),
            receipts: execution.receipts.clone(),
        })
        .map_err(invalid_data)?;
        runtime.prepared = Some((
            journal.block.clone(),
            journal.archive_entry.clone(),
            execution,
        ));
        Ok(redo)
    })
}

pub(crate) fn preview(
    genesis: &Genesis,
    height: u64,
    parent: &str,
    ledger: &LedgerState,
) -> io::Result<Hash> {
    let path = STORES
        .lock()
        .unwrap()
        .iter()
        .find(|(_, runtime)| {
            runtime.verifier.genesis == *genesis && runtime.mirror.is_attached(ledger)
        })
        .map(|(path, _)| path.clone())
        .ok_or_else(|| invalid("candidate ledger has no authenticated engine parent"))?;
    with_runtime(&NodeStore::try_new(&path)?, genesis, |runtime| {
        if !runtime.mirror.is_attached(ledger) {
            return Err(invalid("candidate parent advanced during execution"));
        }

        let (durable_height, durable_id, _) = runtime.db.verify_durable_tip()?;
        if durable_height.checked_add(1) != Some(height)
            || (if height == 1 {
                parent != "genesis"
            } else {
                digest(parent)? != durable_id
            })
        {
            return Err(invalid(
                "candidate ledger is attached to another engine parent",
            ));
        }
        runtime.db.preview_wrapped_root(
            genesis.protocol_version,
            engine_changes(runtime.mirror.pending_attached(ledger)?),
        )
    })
}

#[cfg(test)]
pub(crate) fn verify_pending_redo_for_test(store: &NodeStore, genesis: &Genesis) -> io::Result<()> {
    let db = store.transactional_store()?;
    let (snapshot, pending) = db.engine_recovery_snapshot()?;
    assert!(pending);
    let redo = Redo::load(&snapshot)?.unwrap();
    let mut opened = None;
    let heights = trace_executions(|| {
        opened = Some(Runtime::open(store, genesis, false)?);
        Ok(())
    })?;
    let runtime = opened.unwrap();
    let view = runtime.db.view()?;
    if view.height() == snapshot.meta().finalized_height {
        assert!(
            !heights.contains(&view.height()),
            "restart must use the stored live transition for the pending WAL tip"
        );
    }
    if view.height() < snapshot.meta().finalized_height {
        let (execution, _) = redo.restore(store, &runtime.verifier, &view, &redo.evidence)?;
        let evidence: Evidence = serde_json::from_slice(&redo.evidence)?;
        let checked = evidence.checked_block(genesis, &view, &execution)?;
        runtime.db.preflight(&redo.evidence, checked)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn crash_boundary() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static EVENTS: AtomicUsize = AtomicUsize::new(0);
    if let Ok(target) = std::env::var("POSTFIAT_TEST_ENGINE_COMMIT_CUT") {
        if EVENTS.fetch_add(1, Ordering::SeqCst) + 1 == target.parse::<usize>().unwrap() {
            assert!(std::env::var_os("POSTFIAT_TEST_ENGINE_CHILD_DIR").is_some());
            // Only the disposable subprocess that armed this boundary can reach it.
            unsafe { libc::raise(libc::SIGKILL) };
            unreachable!("SIGKILL must terminate the test child");
        }
    }
}

pub(super) fn forget(path: &Path) -> io::Result<()> {
    STORES.lock().unwrap().remove(&std::fs::canonicalize(path)?);
    Ok(())
}

pub(super) fn checkpoint(
    store: &NodeStore,
    genesis: &Genesis,
    output: Option<PathBuf>,
) -> io::Result<()> {
    with_runtime(store, genesis, |runtime| {
        runtime.install_cut(store)?;
        if output.is_none() {
            return Ok(());
        }
        runtime.db.copy_checkpoint_evidence(move |height, bytes| {
            if let Some(dir) = &output {
                atomic_write(dir.join(format!("{height:016x}.json")), bytes)?;
            }
            Ok(())
        })
    })
}

pub(super) fn verified_journal(
    store: &NodeStore,
    genesis: &Genesis,
    bytes: &[u8],
) -> io::Result<OrderedCommitDeltaJournal> {
    with_runtime(store, genesis, |runtime| {
        let view = runtime.db.view()?;
        let evidence: Evidence = serde_json::from_slice(bytes)?;
        evidence.check_parent(&runtime.domains)?;
        let execution = execute(
            &runtime.verifier,
            &view,
            &runtime.domains,
            (*runtime.ledger).clone(),
            &runtime.mirror,
            &evidence.block,
            &evidence.archive,
        )?;
        let checked = evidence.checked_block(genesis, &view, &execution)?;
        let wrapped = runtime
            .db
            .preview_wrapped_root(genesis.protocol_version, checked.changes)?;
        if checked.signed_root != Some(wrapped) {
            return Err(invalid("checkpoint wrapped root mismatch"));
        }
        Ok(OrderedCommitDeltaJournal {
            schema: "postfiat-ordered-commit-delta-journal-v1".into(),
            height: checked.height,
            ledger: Some(execution.ledger),
            governance: Some(execution.domains.governance),
            shielded: Some(execution.domains.shielded),
            bridge: Some(execution.domains.bridge),
            receipt_delta: execution.receipts,
            ordered_batch_id: evidence.block.header.batch_id.clone(),
            archive_entry: evidence.archive,
            block: evidence.block,
            validator_registry: Some(execution.domains.registry),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_format_round_trips_execution_domains() -> io::Result<()> {
        use postfiat_types::pq_payment::{Chain, PqPayment, PqPool};
        let dir = tempfile::tempdir()?;
        let store = NodeStore::try_new(dir.path())?;
        let genesis = Genesis::new("checkpoint-format");
        let records = crate::create_validator_key_record("validator-0".into())?;
        let registry = ValidatorRegistry {
            validators: vec![ValidatorRegistryRecord {
                node_id: records.node_id,
                public_key_hex: records.public_key_hex,
                algorithm_id: records.algorithm_id,
            }],
        };
        let mut domains = Domains::genesis(&genesis, registry)?;
        // Exhaustive patterns make additions to the checkpoint domains visible here.
        let ShieldedState {
            next_note_position: _,
            notes: _,
            nullifiers: _,
            turnstile_events: _,
            orchard: _,
            pq_fixture: _,
            pq_pool_v1: _,
        } = &domains.shielded;
        let BridgeState {
            domains: _,
            transfers: _,
            replay_cache: _,
        } = &domains.bridge;
        let GovernanceState {
            active_validator_count: _,
            active_validators: _,
            crypto_policy_version: _,
            bridge_witness_epoch: _,
            authority_mode: _,
            orchard_pool_paused: _,
            atomic_swap_paused: _,
            validator_registry_updates: _,
            cobalt_authority_transitions: _,
            amendment_activation_records: _,
            amendment_supersession_records: _,
            amendment_rollback_records: _,
            governance_agent_dry_run_records: _,
            vault_bridge_route_profiles: _,
            storage_commitment_activations: _,
            storage_commitment_cancellations: _,
            amendments: _,
        } = &domains.governance;
        let ValidatorRegistry { validators: _ } = &domains.registry;
        let postfiat_storage::OrderedHistoryCommitment {
            schema: _,
            chain_id: _,
            genesis_hash: _,
            protocol_version: _,
            count: _,
            accumulator: _,
        } = &domains.history;
        let payment = PqPayment::from_bytes(std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/pft-binius-shielded-pq/l1-vectors/pft-shield.bin"),
        )?)
        .map_err(invalid)?;
        let chain = Chain {
            id: pq_payment_fixture::CHAIN_ID,
            genesis: digest(pq_payment_fixture::GENESIS_HASH)?,
            protocol: 1,
        };
        let (pool, _) = crate::pq_pool_state::prepare_pair(&PqPool::default(), &payment, chain, 1)
            .map_err(invalid)?;
        domains.shielded.pq_pool_v1 = Some(pool);
        domains.bridge.replay_cache.push("checkpoint-test".into());
        domains.governance.orchard_pool_paused = true;
        domains.history = domains.history.append("batch-1")?;
        postfiat_storage::pq_pool::persist_pending(dir.path(), &domains.shielded)?;
        let anchor = RestartAnchor {
            height: 1,
            block_hash: "01".repeat(48),
            domains,
            clock: Vec::new(),
        };
        let manifest = [7; 32];
        store.write_engine_anchor(&manifest, &serde_json::to_vec(&anchor)?)?;
        let restored = RestartAnchor::load(&store, &manifest)?.unwrap();
        assert!(anchor.domains == restored.domains);
        let PqPool {
            head,
            indexes,
            pending,
        } = restored.domains.shielded.pq_pool_v1.unwrap();
        let original = anchor.domains.shielded.pq_pool_v1.unwrap();
        assert_eq!(head, original.head);
        assert_eq!(indexes, original.indexes);
        assert!(pending.is_empty());
        Ok(())
    }
}
