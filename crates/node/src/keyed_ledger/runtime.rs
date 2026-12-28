//! The typed engine parent shared by proposal, vote, commit and signing reads.
use super::{certified::*, engine_changes};
use crate::*;
use postfiat_state_engine::{bare_root, wrap, Config, Engine, Hash, Limits, Origin};
use postfiat_types::keyed_ledger::Mirror;
use std::collections::btree_map::Entry;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Serialize, Deserialize)]
struct OriginRoots {
    genesis: String,
    faucet: String,
    wrapped: String,
    state: String,
}

#[derive(Serialize, Deserialize)]
struct RestartAnchor {
    height: u64,
    block_hash: String,
    #[serde(serialize_with = "Domains::serialize_v1")]
    domains: Domains,
    clock: Vec<BlockRecord>,
    #[serde(default)]
    origin: Option<OriginRoots>,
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

    fn check(&self, bytes: &[u8], block: &postfiat_state_engine::Block) -> io::Result<()> {
        let field = if self.evidence != bytes {
            "evidence"
        } else if !self
            .changes
            .iter()
            .map(|(k, v)| (k, v.as_ref()))
            .eq(block.changes.iter().map(|change| match change {
                postfiat_state_engine::Change::Put(key, value) => (key, Some(value)),
                postfiat_state_engine::Change::Delete(key) => (key, None),
            }))
        {
            "ledger changes"
        } else if self
            .receipts
            .iter()
            .map(serde_json::to_vec)
            .collect::<Result<Vec<_>, _>>()?
            != block.receipts
        {
            "receipts"
        } else {
            return Ok(());
        };
        Err(invalid(format!(
            "restart recovery at height {} differs in {field}",
            block.height
        )))
    }
}

/// Bytes of engine state resident in the node: the mirror's byte image, the
/// decoded ledger charged at the size of the rows it decodes from, and the
/// encoded non-ledger domains. The engine adds its own index and its live
/// reservations (staging, WAL records, reads, compaction).
///
/// This replaces a whole-process `VmRSS` sample, which also counted verifying
/// keys, caches and network buffers and halted `submit`, `apply` and reopen
/// once the process, not the engine, neared the limit.
pub(super) fn host_state_bytes(mirror: &Mirror, domains: &Domains) -> io::Result<usize> {
    Ok(host_bytes(mirror.row_bytes(), domains.encoded_bytes()?))
}

fn host_bytes(row_bytes: usize, domain_bytes: usize) -> usize {
    row_bytes.saturating_mul(2).saturating_add(domain_bytes)
}

struct VerifiedTip {
    height: u64,
    block_hash: String,
    state_root: String,
    read_epoch: Arc<()>,
}

struct Runtime {
    db: Engine,
    verifier: Arc<Verifier>,
    ledger: Arc<LedgerState>,
    mirror: Mirror,
    domains: Domains,
    origin: OriginRoots,
    job: Option<Arc<CutJob>>,
    needs_restart_anchor: bool,
    check_publication_on_open: bool,
    last_verified_tip: Option<VerifiedTip>,
    prepared: Option<(BlockRecord, BatchArchiveEntry, Execution)>,
    signed_tip: Option<(Hash, Hash, String)>,
}

/// A reopen replays and re-executes every block after the installed cut, and
/// a sibling process that writes to the engine forces the validator to reopen.
/// Cut every 32 blocks, and cut synchronously once a background cut is 8
/// blocks late, so that replay never covers more than `CUT_REPLAY_BOUND_BLOCKS`.
/// A background cut that is still running at that point is joined first.
pub(crate) const CUT_INTERVAL_BLOCKS: u64 = 32;
pub(crate) const CUT_SYNC_LAG_BLOCKS: u64 = 8;
pub(crate) const CUT_REPLAY_BOUND_BLOCKS: u64 = CUT_INTERVAL_BLOCKS + CUT_SYNC_LAG_BLOCKS;
/// How long an overdue commit waits for the running background cut.
const CUT_JOIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Retries of an overdue synchronous cut while another holder has the archive lock.
const CUT_BUSY_RETRIES: u32 = 5;
const CUT_BUSY_BACKOFF: std::time::Duration = std::time::Duration::from_millis(10);

static STORES: LazyLock<Mutex<BTreeMap<PathBuf, Runtime>>> = LazyLock::new(Default::default);

#[derive(Default)]
struct CutJob {
    #[cfg(test)]
    joining: Option<std::sync::mpsc::Sender<()>>,
    result: Mutex<Option<Result<(), String>>>,
    ready: std::sync::Condvar,
}

impl CutJob {
    fn wait(&self) -> io::Result<()> {
        self.ready
            .wait_while(self.result.lock().unwrap(), |r| r.is_none())
            .unwrap()
            .as_ref()
            .unwrap()
            .clone()
            .map_err(io::Error::other)
    }

    /// Whether the job finished within `limit`.
    fn wait_for(&self, limit: std::time::Duration) -> bool {
        #[cfg(test)]
        if let Some(joining) = &self.joining {
            let _ = joining.send(());
        }
        self.ready
            .wait_timeout_while(self.result.lock().unwrap(), limit, |r| r.is_none())
            .unwrap()
            .0
            .is_some()
    }

    fn with_writer<T>(
        &self,
        path: &Path,
        run: impl FnOnce(&mut Runtime) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        let mut stores = STORES.lock().unwrap();
        let Some(runtime) = stores.get_mut(path) else {
            return Ok(None);
        };
        if !runtime
            .job
            .as_deref()
            .is_some_and(|job| std::ptr::eq(job, self))
            || !runtime.resume_writer()?
        {
            return Ok(None);
        }
        runtime.run_and_park(run).map(Some)
    }
}

struct CapturedCut {
    parent: ReplayParent,
    anchor: RestartAnchor,
    checkpoint: Option<postfiat_state_engine::Checkpoint>,
    installed: [u8; 32],
    _archive_guard: Option<std::fs::File>,
}

struct BuiltCut {
    parent: ReplayParent,
    anchor: RestartAnchor,
    built: Option<postfiat_state_engine::BuiltCheckpoint>,
    manifest: [u8; 32],
    _guard: Option<std::fs::File>,
}

impl CapturedCut {
    fn build(self, store: &NodeStore) -> io::Result<BuiltCut> {
        let built = self.checkpoint.map(|cut| cut.build()).transpose()?;
        let manifest = built
            .as_ref()
            .map_or(self.installed, |cut| cut.manifest_digest());
        store.write_engine_anchor(&manifest, &serde_json::to_vec(&self.anchor)?)?;
        Ok(BuiltCut {
            parent: self.parent,
            anchor: self.anchor,
            built,
            manifest,
            _guard: self._archive_guard,
        })
    }

    fn run(self, store: &NodeStore, path: &Path, job: &CutJob) -> io::Result<()> {
        let BuiltCut {
            parent,
            anchor,
            built,
            manifest,
            _guard,
        } = self.build(store)?;
        let barrier = store.transactional_store()?;
        let retirement = job.with_writer(path, |runtime| {
            barrier.with_checkpoint_publication(|| {
                if let Some(built) = built {
                    runtime.db.finish_checkpoint(built)?;
                }
                barrier.publish_checkpoint_tip(&runtime.db.publication()?)?;
                Ok(())
            })?;
            runtime
                .verifier
                .set_base(digest(&anchor.block_hash)?, anchor.domains, Some(parent))?;
            runtime.needs_restart_anchor = false;
            store.prune_engine_anchors(&manifest)?;
            Ok(runtime.db.take_index_retirement())
        })?;
        drop(barrier);
        if let Some(retire) = retirement {
            retire()?;
            job.with_writer(path, |runtime| runtime.db.collect())?;
        }
        Ok(())
    }
}

impl Runtime {
    fn resume_writer(&mut self) -> io::Result<bool> {
        let resumed = self.db.resume_writer();
        if !matches!(resumed, Ok(true)) {
            self.last_verified_tip = None;
        }
        resumed
    }

    fn run_and_park<T>(&mut self, run: impl FnOnce(&mut Self) -> io::Result<T>) -> io::Result<T> {
        let result = run(self);
        if result.is_err() {
            self.check_publication_on_open = true;
        }
        let parked = self.db.park_writer();
        result.and_then(|value| parked.map(|()| value))
    }

    fn open(store: &NodeStore, genesis: &Genesis, initialize: bool) -> io::Result<Self> {
        genesis.validate().map_err(invalid)?;
        let genesis_digest = digest(&genesis_hash(genesis))?;
        let faucet = read_genesis_faucet_account_file(store.data_dir(), genesis)?;
        let chain = genesis.chain_id.as_bytes();
        let dir = store.data_dir().join("ledger-engine");
        let create = initialize || !dir.try_exists()?;
        let anchor = if create {
            None
        } else {
            let current = std::fs::read(dir.join("CURRENT"))?
                .try_into()
                .map_err(|_| invalid("invalid engine manifest pointer"))?;
            RestartAnchor::load(store, &current)?.map(|anchor| (current, anchor))
        };
        let registry =
            read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_GENESIS_FILE))?;
        let domains = Domains::genesis(genesis, registry)?;
        let faucet_digest = hash_hex(
            "postfiat.ledger_engine.origin_faucet.v1",
            &serde_json::to_vec(&faucet)?,
        );
        let (roots, seed) = match anchor.as_ref().and_then(|(_, a)| a.origin.as_ref()) {
            Some(roots) => {
                if roots.genesis != bytes_to_hex(&genesis_digest) || roots.faucet != faucet_digest {
                    return Err(invalid("restart origin differs from genesis or faucet"));
                }
                digest(&roots.state)?;
                (roots.clone(), None)
            }
            None => {
                let mut ledger = genesis_ledger_state(genesis, faucet)?;
                let mirror = Mirror::new(&mut ledger)?;
                let wrapped = wrap(
                    chain,
                    &genesis_digest,
                    genesis.protocol_version,
                    &bare_root(mirror.rows())?,
                )?;
                let state = replicated_state_root(
                    genesis,
                    &domains.governance,
                    &ledger,
                    &[],
                    &domains.shielded,
                    &domains.bridge,
                )?;
                (
                    OriginRoots {
                        genesis: bytes_to_hex(&genesis_digest),
                        faucet: faucet_digest,
                        wrapped: bytes_to_hex(&wrapped),
                        state,
                    },
                    Some((ledger, mirror)),
                )
            }
        };
        let genesis_wrapped = digest(&roots.wrapped)?;
        let origin = Origin {
            chain_id: chain.to_vec(),
            genesis_digest,
            version: genesis.protocol_version,
            parent_id: genesis_digest,
            wrapped_root: genesis_wrapped,
        };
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
        )?
        .with_work_limits(postfiat_state_engine::WorkLimits {
            raw_changes: 262_144,
            patch_bytes: 128 << 20,
            final_paths: 8192,
            compaction_slice_bytes: 4 << 20,
        })?;
        #[cfg(test)]
        let config = config.with_io_hook(|stage| {
            postfiat_storage::transactional::test_ledger_faults::checkpoint_boundary(stage);
            crash_boundary();
            Ok(())
        });
        let verifier = Arc::new(Verifier::new(
            genesis.clone(),
            genesis_digest,
            domains.clone(),
        )?);
        let redo = if !create {
            let (snapshot, pending) = store.transactional_store()?.engine_recovery_snapshot()?;
            if pending {
                Some((
                    snapshot.meta().finalized_height,
                    Redo::load(&snapshot)?
                        .ok_or_else(|| invalid("missing committed engine transition"))?,
                ))
            } else {
                None
            }
        } else {
            None
        };
        let pending_height = redo.as_ref().map(|(h, _)| *h);
        let opening_redo = Arc::new(Mutex::new(redo));

        let wal_redo = Arc::clone(&opening_redo);
        let shared = verifier.clone();
        // Clones of the configuration share the engine's memory accounting.
        // While the engine replays its journal on open, the state the
        // verifier rebuilds is reported block by block, so the replay runs
        // under the same budget as live submission.
        let meter = config.clone();
        let restoring = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let replaying = Arc::clone(&restoring);
        let verify = move |view: &postfiat_state_engine::View, bytes: &[u8]| {
            let height = view.height().saturating_add(1);
            let checked = shared
                .verify(view, bytes)
                .map_err(|e| invalid(format!("execution at height {height}: {e}")))?;
            if replaying.load(std::sync::atomic::Ordering::Acquire) {
                if let Some(bytes) = shared.replayed_host_state_bytes()? {
                    meter.set_host_state_bytes(bytes);
                }
            }
            if let Some((_, redo)) = wal_redo
                .lock()
                .unwrap()
                .as_ref()
                .filter(|(h, _)| *h == height)
            {
                redo.check(bytes, &checked)?;
            }
            Ok(checked)
        };
        let mut needs_restart_anchor = false;
        let (db, ledger, mirror) = if create {
            let (ledger, mirror) = seed.ok_or_else(|| invalid("missing genesis rows"))?;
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
            let config = match anchor {
                Some((current, anchor)) if Some(anchor.height) != pending_height => {
                    let tip_id = digest(&anchor.block_hash)?;
                    verifier.set_base(tip_id, anchor.domains, None)?;
                    verifier.restore_clock(anchor.clock);
                    config.with_anchor(postfiat_state_engine::Anchor {
                        chain_id: chain.to_vec(),
                        genesis_digest,
                        height: anchor.height,
                        tip_id,
                        manifest: current,
                    })
                }
                _ => {
                    needs_restart_anchor = true;
                    config
                }
            };
            if let Some((ledger, mirror)) = seed {
                verifier.remember_parent(genesis_digest, genesis_wrapped, ledger, mirror);
            }
            let db = Engine::open_wait(&dir, config, verify, None)?;
            let (ledger, mirror) = verifier.take_parent(&db.view()?)?;
            (db, ledger, mirror)
        };
        restoring.store(false, std::sync::atomic::Ordering::Release);
        verifier.remember_installed_parent(&db.view()?, &ledger, &mirror);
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
        let runtime = Self {
            db,
            verifier,
            ledger: Arc::new(ledger),
            mirror,
            domains,
            origin: roots,
            job: None,
            needs_restart_anchor,
            check_publication_on_open: true,
            last_verified_tip: None,
            signed_tip,
            prepared: None,
        };
        runtime.account_state()?;
        Ok(runtime)
    }

    /// Report the state this runtime holds for the engine, so that the
    /// engine's memory budget follows engine-owned bytes and nothing else.
    fn account_state(&self) -> io::Result<()> {
        self.account_state_with_domain_bytes(self.domains.encoded_bytes()?);
        Ok(())
    }

    fn account_state_with_domain_bytes(&self, domain_bytes: usize) {
        self.db
            .set_host_state_bytes(host_bytes(self.mirror.row_bytes(), domain_bytes));
    }

    fn capture(&mut self, store: &NodeStore) -> io::Result<CapturedCut> {
        let view = self.db.view()?;
        let installed = self.db.installed_manifest();
        let anchor = RestartAnchor {
            height: view.height(),
            block_hash: bytes_to_hex(&view.id()),
            domains: self.domains.clone(),
            clock: self.verifier.clock(),
            origin: Some(self.origin.clone()),
        };
        let (checkpoint, guard) = if view.height() == self.db.installed_height() {
            let file = std::fs::File::open(store.data_dir().join("ledger-engine/archive"))?;
            file.try_lock()?;
            (None, Some(file))
        } else {
            let cut = self.db.begin_checkpoint(0)?;
            let verifier = self.verifier.for_checkpoint();
            #[cfg(test)]
            let manifest = crate::policy::TestManifest::capture();
            let cut = cut.with_verifier(move |view, bytes| {
                #[cfg(test)]
                return manifest.run(|| verifier.verify(view, bytes));
                #[cfg(not(test))]
                verifier.verify(view, bytes)
            });
            (Some(cut), None)
        };
        Ok(CapturedCut {
            parent: ReplayParent::snapshot(&view, &self.ledger, &self.mirror),
            anchor,
            checkpoint,
            installed,
            _archive_guard: guard,
        })
    }

    fn active_cut(&self) -> Option<Arc<CutJob>> {
        self.job
            .as_ref()
            .filter(|job| job.result.lock().unwrap().is_none())
            .cloned()
    }

    /// Schedule or install a cut. Returns the running background cut when the
    /// installed cut is overdue: the caller joins it after releasing the engine
    /// and calls this again, because that job needs the engine to finish.
    fn schedule_cut(&mut self, store: &NodeStore, path: &Path) -> io::Result<Option<Arc<CutJob>>> {
        let height = self.domains.history.count;
        let installed = self.db.installed_height();
        let target = (height / CUT_INTERVAL_BLOCKS * CUT_INTERVAL_BLOCKS).max(1);
        if height == 0
            || store.require_engine_writer().is_err()
            || (!self.needs_restart_anchor && installed >= target)
        {
            return Ok(None);
        }
        // A background cut can be slow, and a sibling process that writes to
        // the engine while one is in flight invalidates it before
        // `finish_checkpoint` can run. Fall back to a synchronous cut once the
        // WAL falls behind so `CURRENT` always advances and restart replay
        // stays within `CUT_REPLAY_BOUND_BLOCKS`.
        let lag = height.saturating_sub(installed);
        let sync_fallback = (installed == 0 && height >= 4)
            || (installed < target && height.saturating_sub(target) >= CUT_SYNC_LAG_BLOCKS)
            || lag >= CUT_REPLAY_BOUND_BLOCKS
            || (self.needs_restart_anchor && lag >= 4);
        if let Some(job) = self.active_cut() {
            return Ok(sync_fallback.then_some(job));
        }
        if sync_fallback {
            let mut attempt = 0;
            loop {
                match self.install_cut(store) {
                    Ok(()) => break,
                    // Another holder of the archive lock is building a cut.
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        if attempt == CUT_BUSY_RETRIES {
                            eprintln!(
                                "synchronous checkpoint fallback: archive lock busy at height \
                                 {height}; installed cut {installed} is {lag} blocks behind, \
                                 retrying on the next commit"
                            );
                            break;
                        }
                        attempt += 1;
                        std::thread::sleep(CUT_BUSY_BACKOFF);
                    }
                    Err(e) => {
                        eprintln!("synchronous checkpoint fallback: {e}");
                        self.check_publication_on_open = true;
                        break;
                    }
                }
            }
            return Ok(None);
        }
        let capture = match self.capture(store) {
            Ok(cut) => cut,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        };
        let job = Arc::new(CutJob::default());
        let worker = Arc::clone(&job);
        let store = store.clone();
        let path = path.to_owned();
        std::thread::Builder::new()
            .name("background checkpoint".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    capture.run(&store, &path, &worker)
                }))
                .unwrap_or_else(|_| Err(io::Error::other("background checkpoint worker panicked")));
                if let Err(e) = &result {
                    eprintln!("background checkpoint: {e}");
                }
                *worker.result.lock().unwrap() = Some(result.map_err(|e| e.to_string()));
                worker.ready.notify_all();
            })?;
        self.job = Some(job);
        Ok(None)
    }

    fn install_cut(&mut self, store: &NodeStore) -> io::Result<()> {
        let height = self.domains.history.count;
        if height == 0 || (height == self.db.installed_height() && !self.needs_restart_anchor) {
            return Ok(());
        }
        let BuiltCut {
            parent,
            anchor,
            built,
            manifest,
            _guard,
        } = self.capture(store)?.build(store)?;
        let writer = store.transactional_store()?;
        writer.with_checkpoint_publication(|| {
            #[cfg(test)]
            checkpoint_race_test::inside_install();
            if let Some(built) = built {
                self.db.finish_checkpoint(built)?;
            }
            writer.publish_checkpoint_tip(&self.db.publication()?)?;
            Ok(())
        })?;
        self.verifier
            .set_base(digest(&anchor.block_hash)?, anchor.domains, Some(parent))?;
        self.needs_restart_anchor = false;
        self.db.collect()?;
        store.prune_engine_anchors(&manifest)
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
        if meta.genesis_hash != self.verifier.genesis_hash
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
        // A same-height replacement of redb invalidates the read epoch even
        // if the engine itself resumed and the tip identifiers still match.
        let read_epoch = writer.block_read_epoch(&redb);
        let domains_verified = height == meta.finalized_height
            && !pending
            && !self.check_publication_on_open
            && self.last_verified_tip.as_ref().is_some_and(|tip| {
                tip.height == meta.finalized_height
                    && tip.block_hash == meta.finalized_block_hash
                    && tip.state_root == meta.finalized_state_root
                    && Arc::ptr_eq(&tip.read_epoch, &read_epoch)
            });
        if !domains_verified {
            self.last_verified_tip = None;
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
            let mut execution = match self.prepared.take() {
                Some((candidate, payload, result)) if candidate == block && payload == archive => {
                    result
                }
                _ => execute(
                    &self.verifier,
                    &view,
                    &self.domains,
                    (*self.ledger).clone(),
                    &self.mirror,
                    &block,
                    &archive,
                )
                .map_err(|e| invalid(format!("execution at height {height}: {e}")))?,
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
                    return Err(invalid(format!(
                        "restart recovery at height {height} differs in receipts"
                    )));
                }
            }
            let wrapped = self.db.preview_wrapped_root(
                genesis.protocol_version,
                engine_changes(execution.changes.clone()),
            )?;
            let evidence =
                Evidence::new(&self.domains, block, archive, &execution.domains, wrapped)?;
            let checked = evidence
                .checked_block(genesis, &view, &execution)
                .map_err(|e| invalid(format!("restart recovery at height {height}: {e}")))?;
            let id = checked.id;
            let bytes = serde_json::to_vec(&evidence)?;
            if pending && height == meta.finalized_height {
                Redo::load(&redb)?
                    .ok_or_else(|| invalid(format!("missing restart record at height {height}")))?
                    .check(&bytes, &checked)?;
            }
            self.verifier
                .prepare(&view, &bytes, checked, execution.domains.clone())?;
            drop(view);
            // The engine checks the state this block leaves resident before
            // it writes: a block that grows it past the budget fails here
            // with nothing committed, and an empty or shrinking block passes.
            let domain_bytes = execution.domains.encoded_bytes()?;
            let db = &mut self.db;
            self.mirror
                .advance_after_sized(&mut execution.ledger, |_, row_bytes| {
                    db.submit_with_host_state(
                        height,
                        id,
                        &bytes,
                        host_bytes(row_bytes, domain_bytes),
                    )?;
                    Ok(())
                })?;
            self.signed_tip = Some((id, wrapped, evidence.block.header.state_root));
            self.domains = execution.domains;
            self.ledger = Arc::new(execution.ledger);
            self.account_state_with_domain_bytes(domain_bytes);
        }
        if !domains_verified {
            for (agrees, field) in [
                (
                    redb.current_state_raw("validator_registry")?.as_deref()
                        == Some(serde_json::to_vec(&self.domains.registry)?.as_slice()),
                    "registry",
                ),
                (
                    self.domains.history == meta.ordered_history_commitment(),
                    "history",
                ),
                (
                    redb.current_state("governance")?.as_ref() == Some(&self.domains.governance),
                    "governance",
                ),
                (
                    redb.current_state("shielded")?.as_ref() == Some(&self.domains.shielded),
                    "shielded",
                ),
                (
                    redb.current_state("bridge")?.as_ref() == Some(&self.domains.bridge),
                    "bridge",
                ),
            ] {
                if !agrees {
                    return Err(invalid(format!(
                        "restart recovery at height {} differs in {field}",
                        meta.finalized_height
                    )));
                }
            }
        }
        if meta.finalized_height == 0
            && (meta.finalized_block_hash != "genesis"
                || self.origin.state != meta.finalized_state_root)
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
        self.needs_restart_anchor |= cold_recovery;
        if pending {
            store.require_engine_writer()?;
            let path = store.data_dir().join(VALIDATOR_REGISTRY_FILE);
            if read_validator_registry_file(&path).ok().as_ref() != Some(&self.domains.registry) {
                write_validator_registry_file(&path, &self.domains.registry)?;
            }
        }
        if pending || self.check_publication_on_open {
            let publication = self.db.publication()?;
            if pending || !redb.matches_publication(&publication)? {
                store.require_engine_writer()?;
                writer.publish_engine_tip(&publication, pending)?;
            }
            self.check_publication_on_open = false;
        }
        if !domains_verified {
            self.last_verified_tip = Some(VerifiedTip {
                height: meta.finalized_height,
                block_hash: meta.finalized_block_hash.clone(),
                state_root: meta.finalized_state_root.clone(),
                read_epoch,
            });
        }
        Ok(())
    }
}

pub(crate) fn initialize(store: &NodeStore, genesis: &Genesis) -> io::Result<()> {
    let path = std::fs::canonicalize(store.data_dir())?;
    let mut runtime = Runtime::open(store, genesis, true)?;
    let result = runtime.run_and_park(|runtime| runtime.catch_up(store));
    STORES.lock().unwrap().insert(path, runtime);
    result
}

fn with_runtime<T>(
    store: &NodeStore,
    genesis: &Genesis,
    run: impl FnOnce(&mut Runtime) -> io::Result<T>,
) -> io::Result<T> {
    with_runtime_inner(store, genesis, false, run)
}

fn with_runtime_inner<T>(
    store: &NodeStore,
    genesis: &Genesis,
    allow_cut: bool,
    run: impl FnOnce(&mut Runtime) -> io::Result<T>,
) -> io::Result<T> {
    // All callers acquire redb before the engine. The lease lasts through
    // catch-up, which also uses redb to authenticate the receipt occurrences.
    let redb = store.transactional_store()?;
    let path = std::fs::canonicalize(store.data_dir())?;
    let mut stores = STORES.lock().unwrap();
    let runtime = match stores.entry(path.clone()) {
        Entry::Occupied(entry) => {
            let cached = entry.into_mut();
            // A sibling that only read the engine leaves the durable state as
            // this runtime parked it, and the engine then resumes in place. A
            // full open authenticates every packed row, so it is kept for a
            // store that another writer changed.
            if !cached.resume_writer()? {
                #[cfg(test)]
                REOPENS.with(|count| count.set(count.get() + 1));
                let mut reopened = Runtime::open(store, genesis, false)?;
                // A different writer may have taken the lease without advancing the block.
                if cached.signed_tip == reopened.signed_tip
                    && cached.origin.state == reopened.origin.state
                {
                    std::mem::swap(&mut reopened.ledger, &mut cached.ledger);
                    std::mem::swap(&mut reopened.mirror, &mut cached.mirror);
                }
                *cached = reopened;
            }
            cached
        }
        Entry::Vacant(entry) => entry.insert(Runtime::open(store, genesis, false)?),
    };
    let (result, overdue) = runtime.run_and_park(|runtime| {
        if runtime.verifier.genesis != *genesis {
            return Err(invalid("engine cache bound to different genesis"));
        }
        runtime.catch_up(store)?;
        let result = run(runtime)?;
        let overdue = if allow_cut {
            runtime.schedule_cut(store, &path)?
        } else {
            None
        };
        Ok((result, overdue))
    })?;
    drop(stores);
    drop(redb);
    if let Some(job) = overdue {
        // The commit is durable. A failed overdue cut is retried by the next one.
        if let Err(e) = finish_overdue_cut(store, &path, &job) {
            eprintln!("overdue checkpoint: {e}");
        }
    }
    Ok(result)
}

/// Join the background cut that left the installed cut overdue, then install
/// synchronously if it did not bring the installed cut up to date. The job
/// needs the engine to finish, so the caller must hold neither lock.
fn finish_overdue_cut(store: &NodeStore, path: &Path, job: &CutJob) -> io::Result<()> {
    if !job.wait_for(CUT_JOIN_TIMEOUT) {
        eprintln!(
            "overdue checkpoint: background cut still running after {CUT_JOIN_TIMEOUT:?}; \
             retrying on the next commit"
        );
        return Ok(());
    }
    let _redb = store.transactional_store()?;
    let mut stores = STORES.lock().unwrap();
    let Some(runtime) = stores.get_mut(path) else {
        return Ok(());
    };
    // A store that another writer changed is reopened by the next operation.
    if !runtime.resume_writer()? {
        return Ok(());
    }
    runtime.run_and_park(|runtime| runtime.schedule_cut(store, path).map(drop))
}

#[cfg(test)]
thread_local! {
    static REOPENS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Full reopens of a cached runtime performed on this thread.
#[cfg(test)]
pub(crate) fn reopen_count_for_test() -> u64 {
    REOPENS.get()
}

/// What a sibling process does to read the ledger: open its own engine handle,
/// catch up, and park. With `install_cut` it also writes, by installing a cut.
/// Returns the height it read.
#[cfg(test)]
pub(crate) fn sibling_read_for_test(
    store: &NodeStore,
    genesis: &Genesis,
    install_cut: bool,
) -> io::Result<u64> {
    let _redb = store.transactional_store()?;
    let mut sibling = Runtime::open(store, genesis, false)?;
    sibling.run_and_park(|runtime| {
        runtime.catch_up(store)?;
        if install_cut {
            runtime.install_cut(store)?;
        }
        Ok(runtime.domains.history.count)
    })
}

/// Stand in for a slow background cut that is then invalidated: capture a cut
/// now and hold the archive lock until the overdue commit joins this job.
#[cfg(test)]
pub(crate) fn abandon_slow_cut_for_test(store: &NodeStore, genesis: &Genesis) -> io::Result<()> {
    with_runtime(store, genesis, |runtime| {
        assert!(runtime.active_cut().is_none());
        let cut = runtime.capture(store)?;
        let (joining, joined) = std::sync::mpsc::channel();
        let job = Arc::new(CutJob {
            joining: Some(joining),
            ..Default::default()
        });
        runtime.job = Some(job.clone());
        std::thread::spawn(move || {
            let _ = joined.recv_timeout(CUT_JOIN_TIMEOUT);
            drop(cut);
            *job.result.lock().unwrap() = Some(Err("abandoned by fixture".into()));
            job.ready.notify_all();
        });
        Ok(())
    })
}

pub fn parent(store: &NodeStore, genesis: &Genesis) -> io::Result<Arc<LedgerState>> {
    with_runtime_inner(store, genesis, false, |runtime| Ok(runtime.ledger.clone()))
}

/// Pair a published redb snapshot with its immutable, certified ledger. A
/// commit or checkpoint may have advanced the engine since the read began.
pub(crate) fn parent_at_snapshot(
    store: &NodeStore,
    genesis: &Genesis,
    snapshot: &postfiat_storage::transactional::TransactionalReadSnapshot,
) -> io::Result<Arc<LedgerState>> {
    with_runtime(store, genesis, |runtime| {
        let meta = snapshot.meta();
        if !runtime.last_verified_tip.as_ref().is_some_and(|tip| {
            tip.height == meta.finalized_height
                && tip.block_hash == meta.finalized_block_hash
                && tip.state_root == meta.finalized_state_root
        }) || !snapshot.matches_publication(&runtime.db.publication()?)?
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "ledger engine publication changed during snapshot read",
            ));
        }
        Ok(Arc::clone(&runtime.ledger))
    })
}

pub(crate) fn commit_parent(store: &NodeStore, genesis: &Genesis) -> io::Result<Arc<LedgerState>> {
    with_runtime_inner(store, genesis, true, |runtime| Ok(runtime.ledger.clone()))
}

#[cfg(test)]
pub(crate) fn durable_view(
    store: &NodeStore,
    genesis: &Genesis,
) -> io::Result<postfiat_state_engine::View> {
    with_runtime(store, genesis, |runtime| runtime.db.view())
}

#[cfg(test)]
pub(crate) fn installed_height_for_test(store: &NodeStore, genesis: &Genesis) -> io::Result<u64> {
    with_runtime(store, genesis, |runtime| Ok(runtime.db.installed_height()))
}

/// Whether the durable redb publication row is the engine's current publication.
#[cfg(test)]
pub(crate) fn publication_is_durable_for_test(
    store: &NodeStore,
    genesis: &Genesis,
) -> io::Result<bool> {
    with_runtime(store, genesis, |runtime| {
        let publication = runtime.db.publication()?;
        store
            .transactional_store()?
            .read_snapshot()
            .and_then(|snapshot| snapshot.matches_publication(&publication))
            .map_err(io::Error::other)
    })
}

#[cfg(test)]
pub(crate) fn has_active_cut_for_test(path: &Path) -> io::Result<bool> {
    let path = std::fs::canonicalize(path)?;
    Ok(STORES
        .lock()
        .unwrap()
        .get(&path)
        .and_then(Runtime::active_cut)
        .is_some())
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
        let height = journal.height;
        let execution = execute(
            &runtime.verifier,
            &view,
            &runtime.domains,
            (*runtime.ledger).clone(),
            &runtime.mirror,
            &journal.block,
            &journal.archive_entry,
        )
        .map_err(|e| invalid(format!("execution at height {height}: {e}")))?;
        let parent = &runtime.domains;
        let post = &execution.domains;
        let same_ledger = match &journal.ledger {
            Some(ledger) if runtime.mirror.is_attached(ledger) => {
                runtime.mirror.pending_attached(ledger)? == execution.changes
            }
            Some(ledger) => ledger == &execution.ledger,
            None => execution.changes.is_empty(),
        };
        for (agrees, field) in [
            (same_ledger, "ledger changes"),
            (
                &post.governance == journal.governance.as_ref().unwrap_or(&parent.governance),
                "governance",
            ),
            (
                &post.bridge == journal.bridge.as_ref().unwrap_or(&parent.bridge),
                "bridge",
            ),
            (
                &post.shielded == journal.shielded.as_ref().unwrap_or(&parent.shielded),
                "shielded",
            ),
            (
                &post.registry
                    == journal
                        .validator_registry
                        .as_ref()
                        .unwrap_or(&parent.registry),
                "registry",
            ),
            (
                journal.ordered_batch_id == journal.block.header.batch_id,
                "batch id",
            ),
            (height == journal.block.header.height, "height"),
            (execution.receipts == journal.receipt_delta, "receipts"),
        ] {
            if !agrees {
                return Err(invalid(format!(
                    "live and replay execution parity at height {height} differs in {field}"
                )));
            }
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
    cached: Option<(&LedgerState, Hash)>,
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
        // Value equality alone does not prove the proposal was attached
        // to this mirror. Reuse only within the authenticated parent epoch.
        if let Some((candidate, wrapped)) = cached {
            if runtime.mirror.is_attached(candidate) {
                return Ok(wrapped);
            }
        }
        runtime.db.preview_wrapped_root(
            genesis.protocol_version,
            engine_changes(runtime.mirror.pending_attached(ledger)?),
        )
    })
}

// Drive a captured height-one job at a precise foreground transaction boundary.
#[cfg(test)]
pub(crate) mod checkpoint_race_test {
    use super::*;

    thread_local! {
        static CUT: std::cell::RefCell<Option<(CapturedCut, Arc<CutJob>)>> = const { std::cell::RefCell::new(None) };
        static INSTALL: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    }

    /// Run once inside the next synchronous install on this thread, with the
    /// checkpoint barrier held and before the install commits.
    pub(crate) fn during_install(run: impl FnOnce() + 'static) {
        INSTALL.with(|slot| *slot.borrow_mut() = Some(Box::new(run)));
    }

    pub(super) fn inside_install() {
        if let Some(run) = INSTALL.take() {
            run();
        }
    }

    pub(crate) fn capture(store: &NodeStore, genesis: &Genesis) -> io::Result<()> {
        with_runtime(store, genesis, |runtime| {
            assert!(runtime.job.is_none());
            let cut = runtime.capture(store)?;
            let job = Arc::new(CutJob::default());
            runtime.job = Some(job.clone());
            CUT.with(|slot| *slot.borrow_mut() = Some((cut, job)));
            Ok(())
        })
    }

    pub(crate) fn after_domains(store: &NodeStore) -> io::Result<()> {
        let Some((cut, job)) = CUT.take() else {
            return Ok(());
        };
        let path = std::fs::canonicalize(store.data_dir())?;
        let (snapshot, pending) = store.transactional_store()?.engine_recovery_snapshot()?;
        assert!(pending);
        assert_eq!(snapshot.meta().finalized_height, 2);
        let wal = path.join("ledger-engine/wal/0000000000000001");
        assert!(wal.exists());
        let installed = std::fs::read(path.join("ledger-engine/CURRENT"))?;
        let result = cut.run(store, &path, &job);
        *job.result.lock().unwrap() =
            Some(result.as_ref().map(|_| ()).map_err(ToString::to_string));
        job.ready.notify_all();
        assert_ne!(
            installed,
            std::fs::read(path.join("ledger-engine/CURRENT"))?
        );
        let warm = STORES
            .lock()
            .unwrap()
            .get(&path)
            .is_some_and(|r| r.prepared.is_some());
        assert!(
            result.is_ok() && warm && !wal.exists(),
            "checkpoint={result:?}, prepared runtime resident={warm}, retired WAL exists={}",
            wal.exists()
        );
        // A real checkpoint I/O error must also leave the prepared writer resumable.
        let error = job.with_writer::<()>(&path, |_| Err(io::Error::other("fixture I/O error")));
        assert_eq!(error.unwrap_err().to_string(), "fixture I/O error");
        assert_eq!(
            job.with_writer(&path, |r| Ok(r.prepared.is_some()))?,
            Some(true)
        );
        assert!(store.transactional_store()?.engine_recovery_snapshot()?.1);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn verify_pending_redo_for_test(store: &NodeStore, genesis: &Genesis) -> io::Result<()> {
    let db = store.transactional_store()?;
    let (snapshot, pending) = db.engine_recovery_snapshot()?;
    assert!(pending);
    let mut opened = None;
    let heights = trace_executions(|| {
        opened = Some(Runtime::open(store, genesis, false)?);
        Ok(())
    })?;
    let runtime = opened.unwrap();
    let height = snapshot.meta().finalized_height;
    if runtime.db.view()?.height() == height {
        assert!(
            heights.contains(&height),
            "restart recovery at height {height}"
        );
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

/// Tests only: put this process's owned objects in the given order of
/// IDs, as a process that opened the engine at another height holds them.
/// The rows the engine commits are keyed by identity and do not change.
#[cfg(test)]
pub(super) fn set_owned_object_order_for_test(
    store: &NodeStore,
    genesis: &Genesis,
    ids: &[String],
) -> io::Result<()> {
    with_runtime(store, genesis, |runtime| {
        let ledger = Arc::make_mut(&mut runtime.ledger);
        if ids.len() != ledger.owned_objects.len() {
            return Err(invalid("order names another number of objects"));
        }
        // Moving each object to the end, in the wanted order, leaves that order.
        for id in ids {
            let position = ledger
                .owned_object_position(id)
                .ok_or_else(|| invalid("order names an unknown object"))?;
            let object = ledger.owned_objects.remove(position);
            ledger.owned_objects.push(object);
        }
        Ok(())
    })
}

pub(super) fn forget(path: &Path) -> io::Result<()> {
    let path = std::fs::canonicalize(path)?;
    loop {
        let mut stores = STORES.lock().unwrap();
        match stores.get(&path).and_then(Runtime::active_cut) {
            Some(job) => {
                drop(stores);
                job.wait()?;
            }
            None => {
                stores.remove(&path);
                break;
            }
        }
    }
    Ok(())
}

pub(super) fn checkpoint(
    store: &NodeStore,
    genesis: &Genesis,
    output: Option<PathBuf>,
) -> io::Result<()> {
    loop {
        let waiting = with_runtime(store, genesis, |runtime| {
            if let Some(job) = runtime.active_cut() {
                return Ok(Some(job));
            }
            runtime.install_cut(store)?;
            if let Some(dir) = &output {
                runtime.db.copy_checkpoint_evidence(|height, bytes| {
                    atomic_write(dir.join(format!("{height:016x}.json")), bytes)
                })?;
            }
            Ok(None)
        })?;
        match waiting {
            Some(job) => job.wait()?,
            None => return Ok(()),
        }
    }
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
        let mut legacy = serde_json::to_string(&domains)?;
        assert!(!legacy.contains("\"applied_updates\""));
        assert_eq!(legacy.pop(), Some('}'));
        legacy.push_str(r#","applied_updates":[]}"#);
        assert_eq!(
            domains.digest()?,
            digest(&hash_hex(
                "postfiat.ledger_engine.replay_inputs.v1",
                legacy.as_bytes()
            ))?
        );
        assert!(serde_json::from_str::<Domains>(
            &legacy.replace(r#""applied_updates":[]"#, r#""applied_updates":["x"]"#)
        )
        .is_err());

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
            validator_changes: _,
            profile_governance_nonce: _,
            policy_cutover: _,
            decision_history_v1: _,
            validator_registry_updates: _,
            cobalt_authority_transitions: _,
            amendment_activation_records: _,
            amendment_supersession_records: _,
            amendment_rollback_records: _,
            governance_agent_dry_run_records: _,
            vault_bridge_route_profiles: _,
            storage_commitment_activations: _,
            storage_commitment_cancellations: _,
            everyday_retirement_height: _,
            account_parameters: _,
            scheduled_lane_control: _,
            account_governance_roster: _,
            scheduled_account_roster: _,
            account_governance_nonce: _,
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
            origin: None,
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
