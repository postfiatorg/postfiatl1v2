//! The typed engine parent shared by proposal, vote, commit and signing reads.
use super::{certified::*, engine_changes};
use crate::*;
use postfiat_state_engine::{bare_root, wrap, Config, Engine, Hash, Limits, Origin};
use postfiat_types::keyed_ledger::Mirror;
use std::sync::{Arc, LazyLock, Mutex};

struct Runtime {
    db: Engine,
    verifier: Arc<Verifier>,
    ledger: Arc<LedgerState>,
    mirror: Mirror,
    domains: Domains,
    genesis_state_root: String,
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
        let shared = verifier.clone();
        let verify =
            move |view: &postfiat_state_engine::View, bytes: &[u8]| shared.verify(view, bytes);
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
            verifier.remember_parent(genesis_digest, genesis_wrapped, ledger, mirror);
            let db = Engine::open_wait(&dir, config, verify, None)?;
            let (ledger, mirror) = verifier.take_parent(&db.view()?)?;
            (db, ledger, mirror)
        };
        let (domains, signed_tip) = match db.tip_evidence() {
            Some(bytes) => {
                let evidence: Evidence = serde_json::from_slice(bytes)?;
                let view = db.view()?;
                (
                    evidence.post,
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
            signed_tip,
        })
    }

    fn catch_up(&mut self, store: &NodeStore) -> io::Result<()> {
        if !store.storage_backend_mode()?.is_transactional() {
            return Err(invalid(
                "engine profile requires transactional redb storage",
            ));
        }
        let redb = store.transactional_store()?;
        let meta = redb.meta()?;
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
        for height in height + 1..=meta.finalized_height {
            let block = redb
                .block(height)?
                .ok_or_else(|| invalid("missing certified block in redb suffix"))?;
            let archive = redb
                .archived_batch(&block.header.batch_kind, &block.header.batch_id)?
                .ok_or_else(|| invalid("missing replay payload in redb suffix"))?;
            let view = self.db.view()?;
            let mut execution = execute(
                &self.verifier,
                &view,
                &self.domains,
                (*self.ledger).clone(),
                &self.mirror,
                &block,
                &archive,
            )?;
            for receipt in &execution.receipts {
                if redb.receipt_at_height(&receipt.tx_id, height)?.as_ref() != Some(receipt) {
                    return Err(invalid("redb receipt differs from certified block replay"));
                }
            }
            let wrapped = self.db.preview_wrapped_root(
                genesis.protocol_version,
                engine_changes(execution.changes.clone()),
            )?;
            let evidence = Evidence::new(
                self.domains.clone(),
                block,
                archive,
                execution.domains.clone(),
                wrapped,
            );
            let checked = evidence.checked_block(genesis, &view, &execution)?;
            let id = checked.id;
            let bytes = serde_json::to_vec(&evidence)?;
            self.verifier.prepare(&view, &bytes, checked)?;
            drop(view);
            self.mirror.advance_after(&mut execution.ledger, |_| {
                self.db.submit(height, id, &bytes)?;
                Ok(())
            })?;
            self.signed_tip = Some((id, wrapped, evidence.block.header.state_root));
            self.domains = execution.domains;
            self.ledger = Arc::new(execution.ledger);
        }
        if redb.current_state_raw("validator_registry")?.as_deref()
            != Some(serde_json::to_vec(&self.domains.registry)?.as_slice())
            || self.domains.history != meta.ordered_history_commitment()
            || redb.governance()?.as_ref() != Some(&self.domains.governance)
            || redb.shielded()?.as_ref() != Some(&self.domains.shielded)
            || redb.bridge()?.as_ref() != Some(&self.domains.bridge)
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
        if runtime.db.view()?.height() > runtime.db.installed_height() {
            let built = runtime.db.begin_checkpoint(0)?.build()?;
            runtime.db.finish_checkpoint(built)?;
        }
        runtime.db.visit_checkpoint_evidence(move |height, bytes| {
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
        if evidence.parent != runtime.domains {
            return Err(invalid("checkpoint parent domains mismatch"));
        }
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
            ledger: None,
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
