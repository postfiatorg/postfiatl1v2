use super::*;

const FASTPAY_V3_TRANSFER_ORDER_HASH_DOMAIN: &str = "postfiat.fastpay.transfer-order.v3";
const FASTPAY_V3_UNWRAP_ORDER_HASH_DOMAIN: &str = "postfiat.fastpay.unwrap-order.v3";
const FASTPAY_SPECULATIVE_JOURNAL_SCHEMA_V1: &str = "postfiat.fastpay.speculative-effects.v1";
const CHAIN_TIP_GENERATION_SIDECAR_SCHEMA_V1: &str = "postfiat.chain-tip-generation.v1";
const FASTPAY_LEDGER_SNAPSHOT_SIDECAR_SCHEMA_V1: &str = "postfiat.fastpay.ledger-snapshot.v1";
const FASTPAY_SPECULATIVE_WAL_MAGIC_V2: u32 = 0x5046_5732; // "PFW2"
const FASTPAY_SPECULATIVE_WAL_HEADER_LEN: usize = 12;
const FASTPAY_SPECULATIVE_WAL_MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
pub(super) const FASTPAY_HELD_EFFECT_SCHEMA_V1: &str = "postfiat-fastpay-held-effect-v1";

#[derive(Debug, Clone, Default)]
pub struct FastPayRpcMetrics {
    pub phases: FastPayPhases,
    pub redb_lease_wait_ms: Option<f64>,
    pub wal_fdatasync_ms: Option<f64>,
    pub ledger_cache_hit: Option<bool>,
    pub redb_opened: Option<bool>,
    pub order_lru_hit: Option<bool>,
}

/// Monotonic handler durations, including failed attempts. The sync time
/// is part of lock_ms. Verification includes admission or certificate execution.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct FastPayPhases {
    pub load_state_ms: f64,
    pub verify_ms: f64,
    pub sign_ms: f64,
    pub lock_ms: f64,
    pub lock_fsync_ms: f64,
    pub journal_ms: f64,
    pub total_ms: f64,
}

pub(super) struct PhaseTimer(std::time::Instant, fn(&mut FastPayPhases) -> &mut f64);
impl PhaseTimer {
    pub(super) fn start(field: fn(&mut FastPayPhases) -> &mut f64) -> Self {
        Self(std::time::Instant::now(), field)
    }
}
impl Drop for PhaseTimer {
    fn drop(&mut self) {
        let ms = self.0.elapsed().as_secs_f64() * 1000.0;
        update_fastpay_rpc_metrics(|metrics| *(self.1)(&mut metrics.phases) += ms);
    }
}

thread_local! {
    static FASTPAY_RPC_METRICS: std::cell::RefCell<Option<FastPayRpcMetrics>> =
        const { std::cell::RefCell::new(None) };
}

fn begin_fastpay_rpc_metrics() {
    FASTPAY_RPC_METRICS.with(|slot| {
        *slot.borrow_mut() = Some(FastPayRpcMetrics {
            phases: FastPayPhases::default(),
            redb_lease_wait_ms: Some(0.0),
            wal_fdatasync_ms: None,
            ledger_cache_hit: Some(false),
            redb_opened: Some(false),
            order_lru_hit: None,
        });
    });
}

fn update_fastpay_rpc_metrics(f: impl FnOnce(&mut FastPayRpcMetrics)) {
    FASTPAY_RPC_METRICS.with(|slot| {
        if let Some(metrics) = slot.borrow_mut().as_mut() {
            f(metrics);
        }
    });
}

pub fn take_fastpay_rpc_metrics() -> Option<FastPayRpcMetrics> {
    FASTPAY_RPC_METRICS.with(|slot| slot.borrow_mut().take())
}

fn crc32c_checksum(bytes: &[u8]) -> u32 {
    const POLY: u32 = 0x82F6_3B78;
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (POLY & mask);
        }
    }
    !crc
}

fn fastpay_wal_shadow_verify_enabled() -> bool {
    std::env::var("POSTFIAT_FASTPAY_WAL_SHADOW_VERIFY")
        .map(|val| matches!(val.trim(), "1" | "true" | "TRUE" | "yes"))
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChainTipGenerationSidecarV1 {
    schema: String,
    pub(super) generation: String,
    pub(super) finalized_height: u64,
    pub(super) finalized_block_hash: String,
    pub(super) finalized_state_root: String,
    pub(super) ordered_history_accumulator: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) scheduled_activation_height: Option<u64>,
    db_path: PathBuf,
    db_len: u64,
    #[cfg(unix)]
    db_ino: u64,
}

impl ChainTipGenerationSidecarV1 {
    /// The database file the sidecar was written from: canonical path and
    /// inode (0 where inodes do not exist).
    pub(super) fn database_identity(&self) -> (&std::path::Path, u64) {
        #[cfg(unix)]
        let ino = self.db_ino;
        #[cfg(not(unix))]
        let ino = 0;
        (&self.db_path, ino)
    }
}

/// The canonical path and inode (0 where inodes do not exist) of the database
/// file at `db_path`, as the tip sidecar records them.
pub(super) fn transactional_database_identity(
    db_path: &std::path::Path,
) -> io::Result<(PathBuf, u64)> {
    let identity = fastpay_db_identity(db_path)?;
    #[cfg(unix)]
    let ino = identity.ino;
    #[cfg(not(unix))]
    let ino = 0;
    Ok((identity.path, ino))
}

pub(super) fn write_chain_tip_generation_sidecar(
    data_dir: &std::path::Path,
    meta: &postfiat_storage::TransactionalStoreMetaV1,
    db_path: &std::path::Path,
) -> io::Result<()> {
    let db_identity = fastpay_db_identity(db_path)?;
    let db_len = std::fs::metadata(db_path)?.len();
    let sidecar = ChainTipGenerationSidecarV1 {
        schema: CHAIN_TIP_GENERATION_SIDECAR_SCHEMA_V1.to_string(),
        generation: meta.generation.clone(),
        finalized_height: meta.finalized_height,
        finalized_block_hash: meta.finalized_block_hash.clone(),
        finalized_state_root: meta.finalized_state_root.clone(),
        ordered_history_accumulator: meta.ordered_history_accumulator.clone(),
        scheduled_activation_height: meta.scheduled_activation_height,
        db_path: db_identity.path,
        db_len,
        #[cfg(unix)]
        db_ino: db_identity.ino,
    };
    let bytes = serde_json::to_vec(&sidecar).map_err(invalid_data)?;
    postfiat_storage::atomic_write_nosync(data_dir.join(CHAIN_TIP_GENERATION_SIDECAR_FILE), bytes)
}

fn read_chain_tip_generation_sidecar(
    data_dir: &std::path::Path,
) -> Option<ChainTipGenerationSidecarV1> {
    let path = data_dir.join(CHAIN_TIP_GENERATION_SIDECAR_FILE);
    let raw = std::fs::read(&path).ok()?;
    if raw.len() > 4096 {
        return None;
    }
    let sidecar: ChainTipGenerationSidecarV1 = serde_json::from_slice(&raw).ok()?;
    if sidecar.schema != CHAIN_TIP_GENERATION_SIDECAR_SCHEMA_V1 {
        return None;
    }
    Some(sidecar)
}

fn expected_transactional_db_path(store: &NodeStore) -> Option<PathBuf> {
    if !store.storage_backend_mode().ok()?.is_transactional() {
        return None;
    }
    let dir = store
        .transactional_generation_pointer()
        .ok()?
        .map(|pointer| pointer.database_directory)
        .unwrap_or_else(|| store.data_dir().to_path_buf());
    Some(dir.join(postfiat_storage::transactional::TRANSACTIONAL_DATABASE_FILE))
}

/// Lock-free read of the atomic `chain_tip_generation.v1` sidecar written after
/// every transactional block commit. Returns `Some((height, block_hash))` only
/// when transactional storage is active and the on-disk database file path and
/// inode still match the sidecar; fails open to `None` otherwise.
pub fn read_transactional_tip_sidecar(data_dir: &std::path::Path) -> Option<(u64, String)> {
    validated_chain_tip_generation_sidecar(data_dir)
        .map(|sidecar| (sidecar.finalized_height, sidecar.finalized_block_hash))
}

/// The `chain_tip_generation.v1` sidecar when transactional storage is active
/// and the database file it names (path and inode) is the live one; `None`
/// otherwise. Reads no database.
pub(super) fn validated_chain_tip_generation_sidecar(
    data_dir: &std::path::Path,
) -> Option<ChainTipGenerationSidecarV1> {
    let store = NodeStore::new(data_dir);
    let expected_db_path = expected_transactional_db_path(&store)?;
    let expected_canonical = canonical_fastpay_cache_dir(&expected_db_path);
    let sidecar = read_chain_tip_generation_sidecar(data_dir)?;
    let active = sidecar
        .scheduled_activation_height
        .is_some_and(|activation| sidecar.finalized_height >= activation);
    if !active {
        return None;
    }
    let db_identity = fastpay_db_identity(&sidecar.db_path).ok()?;
    let db_matches =
        db_identity.path == sidecar.db_path && db_identity.path == expected_canonical && {
            #[cfg(unix)]
            {
                db_identity.ino == sidecar.db_ino
            }
            #[cfg(not(unix))]
            {
                true
            }
        };
    if !db_matches {
        return None;
    }
    Some(sidecar)
}

/// Lock-free check for whether `data_dir` currently has an on-disk
/// transactional `redb` database file (for example before block 1 has written
/// the first `chain_tip_generation.v1` sidecar).
pub fn transactional_database_present(data_dir: &std::path::Path) -> bool {
    let store = NodeStore::new(data_dir);
    expected_transactional_db_path(&store).is_some_and(|path| path.is_file())
}

/// Reconciles `chain_tip_generation.v1` from `redb` when transactional storage
/// is active and the sidecar is missing or behind the database tip (for example
/// after a crash or power loss, since `write_chain_tip_generation_sidecar` uses
/// an unsynced atomic rename and may lag by one or more commits until startup).
/// Returns `Ok(Some(finalized_height))` when transactional storage is active,
/// or `Ok(None)` in legacy JSON / pre-activation mode.
pub fn reconcile_transactional_tip_sidecar(data_dir: &std::path::Path) -> io::Result<Option<u64>> {
    let store = NodeStore::new(data_dir);
    let (needs_refresh, height) = {
        let _lease = store.transactional_store_lease()?;
        if !store.transactional_storage_active()? {
            return Ok(None);
        }
        let transactional = store.transactional_store()?;
        let meta = transactional.meta()?;
        let needs_refresh = match read_transactional_tip_sidecar(data_dir) {
            Some((sidecar_height, sidecar_hash)) => {
                sidecar_height != meta.finalized_height || sidecar_hash != meta.finalized_block_hash
            }
            None => true,
        };
        (needs_refresh, meta.finalized_height)
    };
    if !needs_refresh {
        return Ok(Some(height));
    }
    let _lease = store.transactional_store_lease()?;
    let _commit_lock = store.lock_ordered_commit()?;
    if !store.transactional_storage_active()? {
        return Ok(None);
    }
    let transactional = store.transactional_store()?;
    let meta = transactional.meta()?;
    let db_path = transactional.database_path().to_path_buf();
    write_chain_tip_generation_sidecar(data_dir, &meta, &db_path)?;
    Ok(Some(meta.finalized_height))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct FastPayLedgerSnapshotSidecarV1<L = LedgerState> {
    schema: String,
    generation: String,
    finalized_height: u64,
    finalized_block_hash: String,
    finalized_state_root: String,
    ordered_history_accumulator: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scheduled_activation_height: Option<u64>,
    ledger: L,
    genesis: Genesis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fastpay_fee_v1_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fastpay_strict_votes_v1_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fee_schedule_v1_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fee_schedule_v2_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fastpay_pruning_v1_activation_height: Option<u64>,
    base_pending_unanchored_count: usize,
}

#[derive(serde::Serialize)]
#[serde(untagged)]
pub(super) enum SidecarLedger<'a> {
    Decoded(&'a LedgerState),
    Encoded(&'a serde_json::value::RawValue),
}

pub(super) fn write_fastpay_ledger_snapshot_sidecar(
    data_dir: &std::path::Path,
    meta: &postfiat_storage::TransactionalStoreMetaV1,
    ledger: SidecarLedger<'_>,
    genesis: &Genesis,
    governance: &GovernanceState,
    base_pending_unanchored_count: usize,
) -> io::Result<()> {
    // The keyed engine already supplies the authenticated ledger on a cold read.
    if genesis.ledger_engine_activation_height.is_some() {
        return Ok(());
    }
    #[cfg(test)]
    if matches!(&ledger, SidecarLedger::Decoded(_)) {
        postfiat_storage::transactional::block_work_counts::ledger_encoded();
    }
    let snapshot = FastPayLedgerSnapshotSidecarV1 {
        schema: FASTPAY_LEDGER_SNAPSHOT_SIDECAR_SCHEMA_V1.to_string(),
        generation: meta.generation.clone(),
        finalized_height: meta.finalized_height,
        finalized_block_hash: meta.finalized_block_hash.clone(),
        finalized_state_root: meta.finalized_state_root.clone(),
        ordered_history_accumulator: meta.ordered_history_accumulator.clone(),
        scheduled_activation_height: meta.scheduled_activation_height,
        ledger,
        genesis: genesis.clone(),
        fastpay_fee_v1_activation_height: governance.fastpay_fee_v1_activation_height(),
        fastpay_strict_votes_v1_activation_height: governance
            .fastpay_strict_votes_v1_activation_height(),
        fee_schedule_v2_activation_height: governance.fee_schedule_v2_activation_height(),
        fee_schedule_v1_activation_height: postfiat_types::fee_schedule_v1_activation_height(
            genesis, governance,
        ),
        fastpay_pruning_v1_activation_height: postfiat_types::fastpay_pruning_v1_activation_height(
            genesis, governance,
        ),
        base_pending_unanchored_count,
    };

    static SNAPSHOT_TMP_COUNTER: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);
    let seq = SNAPSHOT_TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = data_dir.join(format!(
        "{FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE}.tmp.{}.{seq}",
        std::process::id()
    ));
    let final_path = data_dir.join(FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE);
    let result = (|| {
        use std::io::Write;
        let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp_path)?);
        serde_json::to_writer(&mut out, &snapshot).map_err(invalid_data)?;
        out.flush()
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error);
    }
    if let Err(err) = std::fs::rename(&tmp_path, &final_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    #[cfg(test)]
    postfiat_storage::transactional::block_work_counts::sidecar_published();
    Ok(())
}

#[cfg(test)]
pub(super) fn assert_fastpay_sidecar_matches_ledger(dir: &std::path::Path, ledger: &LedgerState) {
    let bytes = std::fs::read(dir.join(FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE)).unwrap();
    let snapshot: FastPayLedgerSnapshotSidecarV1 = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(&snapshot.ledger, ledger);
    assert_eq!(serde_json::to_vec(&snapshot).unwrap(), bytes);
}

fn read_fastpay_ledger_snapshot_sidecar(
    data_dir: &std::path::Path,
    expected_sidecar: &ChainTipGenerationSidecarV1,
) -> Option<FastPayLedgerSnapshotSidecarV1> {
    let path = data_dir.join(FASTPAY_LEDGER_SNAPSHOT_SIDECAR_FILE);
    let raw = std::fs::read(&path).ok()?;
    let snapshot: FastPayLedgerSnapshotSidecarV1 = serde_json::from_slice(&raw).ok()?;
    // The snapshot embeds a genesis; trust it only when it is the store's.
    let store_genesis = NodeStore::new(data_dir).read_genesis().ok()?;
    if genesis_hash(&snapshot.genesis) != genesis_hash(&store_genesis)
        || snapshot.genesis.ledger_engine_activation_height.is_some()
        || snapshot.schema != FASTPAY_LEDGER_SNAPSHOT_SIDECAR_SCHEMA_V1
        || snapshot.generation != expected_sidecar.generation
        || snapshot.finalized_height != expected_sidecar.finalized_height
        || snapshot.finalized_block_hash != expected_sidecar.finalized_block_hash
        || snapshot.finalized_state_root != expected_sidecar.finalized_state_root
        || snapshot.ordered_history_accumulator != expected_sidecar.ordered_history_accumulator
        || snapshot.scheduled_activation_height != expected_sidecar.scheduled_activation_height
    {
        return None;
    }
    Some(snapshot)
}

fn hydrate_fastpay_state_from_snapshot_sidecar(
    data_dir: &std::path::Path,
    sidecar: &ChainTipGenerationSidecarV1,
    key: &FastPayLedgerCacheKey,
    take_ownership: bool,
    outer_lease_held: bool,
) -> io::Result<Option<LoadedFastPayState>> {
    let Some(mut snapshot) = read_fastpay_ledger_snapshot_sidecar(data_dir, sidecar) else {
        return Ok(None);
    };
    let journal = read_fastpay_speculative_journal(data_dir)?;
    let mut pending = Vec::new();
    let mut legacy_pending = 0usize;
    for record in &journal.effects {
        if snapshot
            .ledger
            .fastpay_fence(&record.fence.lock_id)
            .is_some()
        {
            continue;
        }
        let (height, sequence) = match &record.retained_tip {
            Some(base) => {
                if base.height == sidecar.finalized_height
                    && (base.block_hash != sidecar.finalized_block_hash
                        || base.state_root != sidecar.finalized_state_root)
                {
                    return Err(fastpay_invalid_data(
                        "FastPay journal is bound to a different finalized tip",
                    ));
                }
                (base.height, base.application_sequence)
            }
            None => (record.fence.decided_at_height, 0),
        };
        if height > sidecar.finalized_height {
            return Err(fastpay_invalid_data(
                "FastPay journal is ahead of the finalized tip",
            ));
        }
        if height < sidecar.finalized_height {
            continue;
        }
        if record.retained_tip.is_none() {
            legacy_pending += 1;
        }
        pending.push((sequence, record.fence.clone()));
    }
    if pending.len() > postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK || legacy_pending > 1
    {
        return Err(fastpay_invalid_data(
            "FastPay pending journal is oversized or has ambiguous legacy application order",
        ));
    }
    pending.sort_by_key(|(sequence, _)| *sequence);
    if pending.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(fastpay_invalid_data(
            "FastPay journal has duplicate application sequence",
        ));
    }
    let effects: Vec<_> = pending.into_iter().map(|(_, fence)| fence).collect();
    let replayed_count = effects.len();
    if !effects.is_empty() {
        let empty_shielded = ShieldedState::empty();
        for fence in &effects {
            check_pending_fastpay_window(&snapshot.ledger, fence, sidecar.finalized_height)?;
        }
        replay_confirmed_fastpay_fences_dependency_ordered(
            &mut snapshot.ledger,
            &empty_shielded,
            &effects,
            crate::block_replay_wallet::FastPayFenceRules::with_fees(
                &snapshot.genesis,
                snapshot.fastpay_fee_v1_activation_height,
                snapshot.fastpay_strict_votes_v1_activation_height,
                postfiat_execution::FastPayFeeSchedule {
                    activation: snapshot.fee_schedule_v1_activation_height,
                    corrections: snapshot.fee_schedule_v2_activation_height,
                    pruning: snapshot.fastpay_pruning_v1_activation_height,
                },
                sidecar.finalized_height.saturating_add(1),
            ),
        )?;
    }
    // Verify the finalized tip sidecar did not advance concurrently while reading WAL.
    if read_chain_tip_generation_sidecar(data_dir).as_ref() != Some(sidecar) {
        return Ok(None);
    }
    let pending_unanchored_count = snapshot.base_pending_unanchored_count + replayed_count;
    let fee_v1_active = snapshot
        .fastpay_fee_v1_activation_height
        .is_some_and(|activation| activation > 0 && key.height >= activation);
    let ledger = std::sync::Arc::new(snapshot.ledger);
    if !take_ownership {
        store_cached_fastpay_state(CachedFastPayState {
            key: key.clone(),
            ledger: std::sync::Arc::clone(&ledger),
            genesis: snapshot.genesis.clone(),
            pending_unanchored_count,
            fee_v1_active,
        });
    }
    update_fastpay_rpc_metrics(|m| {
        m.ledger_cache_hit = Some(false);
        if !outer_lease_held {
            m.redb_opened = Some(false);
            m.redb_lease_wait_ms = Some(0.0);
        }
    });
    Ok(Some(LoadedFastPayState {
        height: key.height,
        cache_key: Some(key.clone()),
        ledger,
        genesis: snapshot.genesis,
        pending_unanchored_count,
        fee_v1_active,
    }))
}

/// The finalized tip (height, block hash, state root) last prewarmed, by data directory.
type FastPayPrewarmedTips = std::sync::Mutex<BTreeMap<std::path::PathBuf, (u64, String, String)>>;

fn fastpay_prewarmed_tip_tracker() -> &'static FastPayPrewarmedTips {
    static TRACKER: std::sync::OnceLock<FastPayPrewarmedTips> = std::sync::OnceLock::new();
    TRACKER.get_or_init(|| std::sync::Mutex::new(BTreeMap::new()))
}

fn cache_has_tip(data_dir: &std::path::Path, tip: &(u64, String, String)) -> bool {
    let dir = canonical_fastpay_cache_dir(data_dir);
    let cache = fastpay_ledger_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.iter().any(|entry| {
        entry.key.data_dir == dir
            && entry.key.height == tip.0
            && entry.key.block_hash == tip.1
            && entry.key.state_root == tip.2
    })
}

/// Lock-free background pre-warmer called by `rpc-serve` once per newly committed
/// finalized tip so post-block `owned_sign_v3` RPCs hit an already-warm in-process
/// cache with zero `redb` opens. Parses the snapshot sidecar off-lock, then
/// acquires the ordered-commit lock briefly to read the WAL and install the cache
/// entry without racing concurrent `owned_apply_v3` writes or evicting newer state.
pub fn prewarm_fastpay_ledger_cache_from_sidecar(data_dir: &std::path::Path) -> bool {
    let Some(sidecar) = read_chain_tip_generation_sidecar(data_dir) else {
        return false;
    };
    let active = sidecar
        .scheduled_activation_height
        .is_some_and(|activation| sidecar.finalized_height >= activation);
    if !active {
        return false;
    }
    let Ok(db_identity) = fastpay_db_identity(&sidecar.db_path) else {
        return false;
    };
    let db_matches = db_identity.path == sidecar.db_path && {
        #[cfg(unix)]
        {
            db_identity.ino == sidecar.db_ino
        }
        #[cfg(not(unix))]
        {
            true
        }
    };
    if !db_matches {
        return false;
    }

    let dir = canonical_fastpay_cache_dir(data_dir);
    let tip_sig = (
        sidecar.finalized_height,
        sidecar.finalized_block_hash.clone(),
        sidecar.finalized_state_root.clone(),
    );
    {
        let tracker = fastpay_prewarmed_tip_tracker()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if tracker.get(&dir) == Some(&tip_sig) {
            return false;
        }
    }
    if cache_has_tip(data_dir, &tip_sig) {
        let mut tracker = fastpay_prewarmed_tip_tracker()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        tracker.insert(dir, tip_sig);
        return false;
    }

    // Parse snapshot sidecar off-lock so we never stall live FastPay RPCs.
    let Some(mut snapshot) = read_fastpay_ledger_snapshot_sidecar(data_dir, &sidecar) else {
        return false;
    };

    // Synchronize WAL reads and cache installation with `owned_apply_v3` / block commits.
    let store = NodeStore::new(data_dir);
    let Ok(_mutation_lock) = store.lock_ordered_commit() else {
        return false;
    };
    if read_chain_tip_generation_sidecar(data_dir).as_ref() != Some(&sidecar) {
        return false;
    }
    if cache_has_tip(data_dir, &tip_sig) {
        let mut tracker = fastpay_prewarmed_tip_tracker()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        tracker.insert(dir, tip_sig);
        return false;
    }
    let Ok(journal_bytes_hash) = fastpay_speculative_journal_hash(data_dir) else {
        return false;
    };
    let Ok(journal) = read_fastpay_speculative_journal(data_dir) else {
        return false;
    };
    let mut pending = Vec::new();
    let mut legacy_pending = 0usize;
    for record in &journal.effects {
        if snapshot
            .ledger
            .fastpay_fence(&record.fence.lock_id)
            .is_some()
        {
            continue;
        }
        let (height, sequence) = match &record.retained_tip {
            Some(base) => {
                if base.height == sidecar.finalized_height
                    && (base.block_hash != sidecar.finalized_block_hash
                        || base.state_root != sidecar.finalized_state_root)
                {
                    return false;
                }
                (base.height, base.application_sequence)
            }
            None => (record.fence.decided_at_height, 0),
        };
        if height > sidecar.finalized_height {
            return false;
        }
        if height < sidecar.finalized_height {
            continue;
        }
        if record.retained_tip.is_none() {
            legacy_pending += 1;
        }
        pending.push((sequence, record.fence.clone()));
    }
    if pending.len() > postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK || legacy_pending > 1
    {
        return false;
    }
    pending.sort_by_key(|(sequence, _)| *sequence);
    if pending.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return false;
    }
    let effects: Vec<_> = pending.into_iter().map(|(_, fence)| fence).collect();
    let replayed_count = effects.len();
    if !effects.is_empty() {
        let empty_shielded = ShieldedState::empty();
        if effects.iter().any(|f| {
            check_pending_fastpay_window(&snapshot.ledger, f, sidecar.finalized_height).is_err()
        }) {
            return false;
        }
        if replay_confirmed_fastpay_fences_dependency_ordered(
            &mut snapshot.ledger,
            &empty_shielded,
            &effects,
            crate::block_replay_wallet::FastPayFenceRules::with_fees(
                &snapshot.genesis,
                snapshot.fastpay_fee_v1_activation_height,
                snapshot.fastpay_strict_votes_v1_activation_height,
                postfiat_execution::FastPayFeeSchedule {
                    activation: snapshot.fee_schedule_v1_activation_height,
                    corrections: snapshot.fee_schedule_v2_activation_height,
                    pruning: snapshot.fastpay_pruning_v1_activation_height,
                },
                sidecar.finalized_height.saturating_add(1),
            ),
        )
        .is_err()
        {
            return false;
        }
    }
    let key = FastPayLedgerCacheKey {
        data_dir: dir.clone(),
        generation: sidecar.generation.clone(),
        height: sidecar.finalized_height,
        block_hash: sidecar.finalized_block_hash.clone(),
        state_root: sidecar.finalized_state_root.clone(),
        ordered_history_accumulator: sidecar.ordered_history_accumulator.clone(),
        db_identity,
        journal_bytes_hash,
    };
    let pending_unanchored_count = snapshot.base_pending_unanchored_count + replayed_count;
    let fee_v1_active = snapshot
        .fastpay_fee_v1_activation_height
        .is_some_and(|activation| activation > 0 && key.height >= activation);
    store_cached_fastpay_state(CachedFastPayState {
        key,
        ledger: std::sync::Arc::new(snapshot.ledger),
        genesis: snapshot.genesis,
        pending_unanchored_count,
        fee_v1_active,
    });
    let mut tracker = fastpay_prewarmed_tip_tracker()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    tracker.insert(dir, tip_sig);
    true
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FastPayPriorObjectV1 {
    index: u64,
    object: postfiat_types::OwnedObject,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FastPaySpeculativeEffectV1 {
    fence: postfiat_types::FastPayVersionFenceV1,
    prior_objects: Vec<FastPayPriorObjectV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prior_unwrap_account: Option<postfiat_types::Account>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prior_issued_line: Option<postfiat_types::TrustLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retained_tip: Option<FastPaySpeculativeTipV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FastPaySpeculativeTipV1 {
    height: u64,
    block_hash: String,
    state_root: String,
    application_sequence: u64,
}

/// Process-local FastPay ledger cache for transactional stores.
///
/// Keyed by `(canonical_data_dir, db_identity, chain_tip, store_meta_commitment,
/// journal_bytes_hash)`. Intentionally omits file `mtime`/`ctime` because `redb`
/// updates file timestamps on every read-write `Database::open` even when no
/// write transaction occurs; cryptographic tip/meta commitments plus file inode
/// and byte length detect any database write or file replacement without
/// false cache misses. Never retains a `redb` handle across RPCs so sibling
/// services (`transport-validator-serve`) are never starved.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FastPayDbIdentity {
    path: std::path::PathBuf,
    #[cfg(unix)]
    ino: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FastPayLedgerCacheKey {
    data_dir: std::path::PathBuf,
    generation: String,
    height: u64,
    block_hash: String,
    state_root: String,
    ordered_history_accumulator: String,
    db_identity: FastPayDbIdentity,
    journal_bytes_hash: [u8; 32],
}

#[derive(Clone)]
struct CachedFastPayState {
    key: FastPayLedgerCacheKey,
    ledger: std::sync::Arc<LedgerState>,
    genesis: Genesis,
    pending_unanchored_count: usize,
    fee_v1_active: bool,
}

struct LoadedFastPayState {
    cache_key: Option<FastPayLedgerCacheKey>,
    height: u64,
    ledger: std::sync::Arc<LedgerState>,
    genesis: Genesis,
    pending_unanchored_count: usize,
    fee_v1_active: bool,
}

const MAX_FASTPAY_LEDGER_CACHE_ENTRIES: usize = 64;
const MAX_FASTPAY_SIGNED_ORDER_LRU_ENTRIES: usize = 256;

#[derive(Debug, Clone)]
pub enum FastPayApplyOutcomeV3 {
    Ack(postfiat_types::FastPayApplyAckV1),
    Held {
        validator_id: String,
        lock_id: String,
        certificate_digest: String,
    },
}

impl FastPayApplyOutcomeV3 {
    pub fn to_json_string(&self) -> io::Result<String> {
        match self {
            Self::Ack(ack) => serde_json::to_string(ack).map_err(invalid_data),
            Self::Held {
                validator_id,
                lock_id,
                certificate_digest,
            } => serde_json::to_string(&serde_json::json!({
                "schema": FASTPAY_HELD_EFFECT_SCHEMA_V1,
                "validator_id": validator_id,
                "lock_id": lock_id,
                "certificate_digest": certificate_digest,
                "signed": false,
            }))
            .map_err(invalid_data),
        }
    }
}

struct FastPayOrderLruCache {
    entries: std::collections::VecDeque<(
        (PathBuf, String),
        postfiat_types::SignedOwnedTransferOrderV3,
    )>,
}

impl FastPayOrderLruCache {
    fn new() -> Self {
        Self {
            entries: std::collections::VecDeque::with_capacity(
                MAX_FASTPAY_SIGNED_ORDER_LRU_ENTRIES,
            ),
        }
    }

    fn put(
        &mut self,
        dir: PathBuf,
        lock_id: String,
        order: postfiat_types::SignedOwnedTransferOrderV3,
    ) {
        let key = (dir, lock_id);
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        } else if self.entries.len() >= MAX_FASTPAY_SIGNED_ORDER_LRU_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back((key, order));
    }

    fn get(
        &mut self,
        dir: &std::path::Path,
        lock_id: &str,
    ) -> Option<postfiat_types::SignedOwnedTransferOrderV3> {
        let pos = self
            .entries
            .iter()
            .position(|((d, l), _)| d.as_path() == dir && l == lock_id)?;
        let (key, order) = self.entries.remove(pos)?;
        self.entries.push_back((key, order.clone()));
        Some(order)
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.entries.clear();
    }
}

fn fastpay_signed_order_lru() -> &'static std::sync::Mutex<FastPayOrderLruCache> {
    static LRU: std::sync::OnceLock<std::sync::Mutex<FastPayOrderLruCache>> =
        std::sync::OnceLock::new();
    LRU.get_or_init(|| std::sync::Mutex::new(FastPayOrderLruCache::new()))
}

pub fn cache_fastpay_signed_order_v3(
    data_dir: &std::path::Path,
    signed: &postfiat_types::SignedOwnedTransferOrderV3,
) {
    let dir = canonical_fastpay_cache_dir(data_dir);
    let mut lru = fastpay_signed_order_lru()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    lru.put(dir, signed.order.recovery.lock_id.clone(), signed.clone());
}

pub fn lookup_cached_fastpay_signed_order_v3(
    data_dir: &std::path::Path,
    lock_id: &str,
) -> Option<postfiat_types::SignedOwnedTransferOrderV3> {
    let dir = canonical_fastpay_cache_dir(data_dir);
    let mut lru = fastpay_signed_order_lru()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    lru.get(&dir, lock_id)
}

#[cfg(test)]
pub fn clear_fastpay_signed_order_lru_for_test() {
    fastpay_signed_order_lru()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();
}

#[cfg(test)]
pub(super) static FASTPAY_LEDGER_CACHE_HITS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
pub(super) static FASTPAY_REDB_OPENS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
struct FastPayWalFileIdentity {
    len: u64,
    #[cfg(unix)]
    ino: u64,
    mtime_nanos: u128,
}

#[derive(Clone)]
struct FastPayWalHead {
    identity: FastPayWalFileIdentity,
    chain_hash: [u8; 32],
    journal: FastPaySpeculativeJournalV1,
}

fn fastpay_wal_tracker() -> &'static std::sync::Mutex<HashMap<PathBuf, FastPayWalHead>> {
    static TRACKER: std::sync::OnceLock<std::sync::Mutex<HashMap<PathBuf, FastPayWalHead>>> =
        std::sync::OnceLock::new();
    TRACKER.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn fastpay_wal_file_identity(path: &std::path::Path) -> io::Result<FastPayWalFileIdentity> {
    let meta = std::fs::metadata(path)?;
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Ok(FastPayWalFileIdentity {
        len: meta.len(),
        #[cfg(unix)]
        ino,
        mtime_nanos,
    })
}

fn invalidate_fastpay_wal_tracker(data_dir: &std::path::Path) {
    let dir = canonical_fastpay_cache_dir(data_dir);
    let mut tracker = fastpay_wal_tracker()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    tracker.remove(&dir);
}

fn fastpay_ledger_cache() -> &'static std::sync::Mutex<Vec<CachedFastPayState>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Vec<CachedFastPayState>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn canonical_fastpay_cache_dir(data_dir: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf())
}

pub(super) fn invalidate_fastpay_ledger_cache(data_dir: &std::path::Path) {
    let dir = canonical_fastpay_cache_dir(data_dir);
    let mut cache = fastpay_ledger_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.retain(|entry| entry.key.data_dir != dir);
    drop(cache);
    let mut prewarmed = fastpay_prewarmed_tip_tracker()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    prewarmed.remove(&dir);
    drop(prewarmed);
    invalidate_fastpay_wal_tracker(data_dir);
}

fn fastpay_db_identity(db_path: &std::path::Path) -> io::Result<FastPayDbIdentity> {
    let meta = std::fs::metadata(db_path)?;
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    Ok(FastPayDbIdentity {
        path: canonical_fastpay_cache_dir(db_path),
        #[cfg(unix)]
        ino,
    })
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

fn rolling_wal_chain_hash(prev: [u8; 32], frame_bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(prev);
    hasher.update(frame_bytes);
    hasher.finalize().into()
}

fn fastpay_journal_limit(
    data_dir: &Path,
    size: u64,
    legacy_limit: u64,
    root_limit: u64,
) -> io::Result<u64> {
    if size > legacy_limit
        && cfg!(feature = "new-devnet-accounts")
        && NodeStore::new(data_dir)
            .read_genesis()?
            .root_account_hash
            .is_some()
    {
        Ok(root_limit)
    } else {
        Ok(legacy_limit)
    }
}

fn fastpay_wal_frame_fits(data_dir: &Path, bytes: usize) -> io::Result<bool> {
    let bytes = bytes as u64;
    Ok(bytes
        <= fastpay_journal_limit(
            data_dir,
            bytes,
            FASTPAY_SPECULATIVE_WAL_MAX_FRAME_BYTES as u64,
            32 * 1024 * 1024,
        )?)
}

fn read_fastpay_journal_text(path: &Path) -> io::Result<String> {
    let limit = fastpay_journal_limit(
        path.parent()
            .ok_or_else(|| fastpay_invalid_data("missing journal directory"))?,
        std::fs::metadata(path)?.len(),
        MAX_LOCAL_JSON_FILE_BYTES,
        postfiat_storage::MAX_STATE_FILE_BYTES,
    )?;
    use std::io::Read;
    let mut raw = String::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut raw)?;
    if raw.len() as u64 > limit {
        return Err(fastpay_invalid_data(
            "FastPay speculative-effect journal exceeds size limit",
        ));
    }
    Ok(raw)
}

fn encode_fastpay_wal_frame(
    data_dir: &Path,
    effect: &FastPaySpeculativeEffectV1,
) -> io::Result<Vec<u8>> {
    let payload = serde_cbor::to_vec(effect).map_err(invalid_data)?;
    if !fastpay_wal_frame_fits(data_dir, payload.len())? {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "FastPay speculative WAL frame exceeds size limit",
        ));
    }
    let crc = crc32c_checksum(&payload);
    let mut frame = Vec::with_capacity(FASTPAY_SPECULATIVE_WAL_HEADER_LEN + payload.len());
    frame.extend_from_slice(&FASTPAY_SPECULATIVE_WAL_MAGIC_V2.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&crc.to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

fn decode_fastpay_wal_file(
    path: &std::path::Path,
    truncate_torn_tail: bool,
) -> io::Result<(FastPaySpeculativeJournalV1, [u8; 32])> {
    let bytes = std::fs::read(path)?;
    let mut offset = 0usize;
    let mut chain_hash = [0u8; 32];
    let mut by_lock: BTreeMap<String, FastPaySpeculativeEffectV1> = BTreeMap::new();
    let mut torn_tail = false;

    while offset < bytes.len() {
        let remaining = bytes.len() - offset;
        if remaining < FASTPAY_SPECULATIVE_WAL_HEADER_LEN {
            torn_tail = true;
            break;
        }
        let magic = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]);
        if magic != FASTPAY_SPECULATIVE_WAL_MAGIC_V2 {
            if offset == 0 {
                return Err(fastpay_invalid_data(
                    "FastPay speculative WAL has invalid frame magic",
                ));
            }
            return Err(fastpay_invalid_data(
                "FastPay speculative WAL has corrupt mid-stream frame magic",
            ));
        }
        let payload_len = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let expected_crc = u32::from_le_bytes([
            bytes[offset + 8],
            bytes[offset + 9],
            bytes[offset + 10],
            bytes[offset + 11],
        ]);
        if payload_len == 0
            || !fastpay_wal_frame_fits(
                path.parent()
                    .ok_or_else(|| fastpay_invalid_data("missing WAL directory"))?,
                payload_len,
            )?
        {
            return Err(fastpay_invalid_data(
                "FastPay speculative WAL frame length is out of bounds",
            ));
        }
        let Some(frame_end) = offset
            .checked_add(FASTPAY_SPECULATIVE_WAL_HEADER_LEN)
            .and_then(|v| v.checked_add(payload_len))
        else {
            return Err(fastpay_invalid_data(
                "FastPay speculative WAL frame offset overflow",
            ));
        };
        if frame_end > bytes.len() {
            torn_tail = true;
            break;
        }
        let payload = &bytes[offset + FASTPAY_SPECULATIVE_WAL_HEADER_LEN..frame_end];
        let actual_crc = crc32c_checksum(payload);
        if actual_crc != expected_crc {
            if frame_end == bytes.len() {
                torn_tail = true;
                break;
            }
            return Err(fastpay_invalid_data(
                "FastPay speculative WAL CRC32C mismatch in non-tail frame",
            ));
        }
        let effect: FastPaySpeculativeEffectV1 = match serde_cbor::from_slice(payload) {
            Ok(effect) => effect,
            Err(_) if frame_end == bytes.len() => {
                torn_tail = true;
                break;
            }
            Err(error) => return Err(invalid_data(error)),
        };
        effect
            .fence
            .validate_shape()
            .map_err(fastpay_invalid_data)?;
        if effect.fence.origin != postfiat_types::FastPayFenceOriginV1::Consensusless {
            return Err(fastpay_invalid_data(
                "FastPay speculative WAL contains non-consensusless effect",
            ));
        }
        if let Some(existing) = by_lock.get(&effect.fence.lock_id) {
            if existing != &effect {
                return Err(fastpay_invalid_data(
                    "FastPay speculative WAL contains a conflicting duplicate lock",
                ));
            }
        } else {
            by_lock.insert(effect.fence.lock_id.clone(), effect);
        }
        chain_hash = rolling_wal_chain_hash(chain_hash, &bytes[offset..frame_end]);
        offset = frame_end;
    }

    if torn_tail && truncate_torn_tail {
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
            let _ = file.set_len(offset as u64);
            let _ = file.sync_data();
        }
    }

    let journal = FastPaySpeculativeJournalV1 {
        schema: FASTPAY_SPECULATIVE_JOURNAL_SCHEMA_V1.to_string(),
        effects: by_lock.into_values().collect(),
    };
    Ok((journal, chain_hash))
}

pub(super) fn fastpay_hot_path_enabled() -> bool {
    std::env::var("POSTFIAT_FASTPAY_HOT_PATH").as_deref() == Ok("1")
}

fn load_or_refresh_fastpay_wal_head(data_dir: &Path) -> io::Result<Option<FastPayWalHead>> {
    read_fastpay_wal_head(data_dir, Clone::clone)
}

fn read_fastpay_wal_head<T>(
    data_dir: &Path,
    select: impl FnOnce(&FastPayWalHead) -> T,
) -> io::Result<Option<T>> {
    let wal_path = data_dir.join(FASTPAY_SPECULATIVE_WAL_FILE);
    if !wal_path.exists() {
        return Ok(None);
    }
    let dir_key = canonical_fastpay_cache_dir(data_dir);
    let identity = fastpay_wal_file_identity(&wal_path)?;
    {
        let tracker = fastpay_wal_tracker()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(head) = tracker.get(&dir_key) {
            if head.identity == identity {
                return Ok(Some(select(head)));
            }
        }
    }
    let (journal, chain_hash) = decode_fastpay_wal_file(&wal_path, true)?;
    let post_identity = fastpay_wal_file_identity(&wal_path)?;
    let head = FastPayWalHead {
        identity: post_identity,
        chain_hash,
        journal,
    };
    let mut tracker = fastpay_wal_tracker()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let result = select(&head);
    tracker.insert(dir_key, head);
    Ok(Some(result))
}

fn fastpay_speculative_journal_hash(data_dir: &std::path::Path) -> io::Result<[u8; 32]> {
    let v1_path = data_dir.join(FASTPAY_SPECULATIVE_JOURNAL_FILE);
    let v2_path = data_dir.join(FASTPAY_SPECULATIVE_WAL_FILE);
    // Cache validation only needs the digest, not a deep copy of every
    // pending certificate and its signatures.
    let chain_hash = || {
        if fastpay_hot_path_enabled() {
            read_fastpay_wal_head(data_dir, |head| head.chain_hash)
        } else {
            Ok(load_or_refresh_fastpay_wal_head(data_dir)?.map(|head| head.chain_hash))
        }
    };
    let shadow = fastpay_wal_shadow_verify_enabled();

    if !shadow && v1_path.exists() {
        let raw = read_fastpay_journal_text(&v1_path)?;
        let v1_hash = sha256_bytes(raw.as_bytes());
        if v2_path.exists() {
            if let Some(head) = chain_hash()? {
                return Ok(rolling_wal_chain_hash(head, &v1_hash));
            }
        }
        return Ok(v1_hash);
    }
    if let Some(head) = chain_hash()? {
        return Ok(head);
    }
    if v1_path.exists() {
        let raw = read_fastpay_journal_text(&v1_path)?;
        return Ok(sha256_bytes(raw.as_bytes()));
    }
    Ok([0u8; 32])
}

fn take_cached_fastpay_state(key: &FastPayLedgerCacheKey) -> Option<CachedFastPayState> {
    let mut cache = fastpay_ledger_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let pos = cache.iter().position(|entry| &entry.key == key)?;
    Some(cache.remove(pos))
}

fn peek_cached_fastpay_state(key: &FastPayLedgerCacheKey) -> Option<CachedFastPayState> {
    let cache = fastpay_ledger_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.iter().find(|entry| &entry.key == key).cloned()
}

fn store_cached_fastpay_state(state: CachedFastPayState) {
    let mut cache = fastpay_ledger_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.retain(|entry| entry.key.data_dir != state.key.data_dir);
    if cache.len() >= MAX_FASTPAY_LEDGER_CACHE_ENTRIES {
        cache.remove(0);
    }
    cache.push(state);
}

struct FastPayOperationGuard {
    // Field drop order is declaration order: release `.ordered-commit.lock`
    // before the transactional redb lease (LIFO relative to canonical order).
    _mutation_lock: StorageMutationLock,
    _store_lease: Option<std::sync::Arc<postfiat_storage::transactional::TransactionalStore>>,
}

fn try_load_fastpay_state_cached(
    store: &NodeStore,
    take_ownership: bool,
    outer_lease: Option<&std::sync::Arc<postfiat_storage::transactional::TransactionalStore>>,
) -> io::Result<Option<LoadedFastPayState>> {
    // Check the <256 B tip-generation sidecar + stat(db_path) + O(1) WAL head
    // hash. This helper opens no redb handle itself; its caller
    // `lock_and_load_fastpay_state` has already taken the redb lease when a
    // transactional database exists.
    let outer_lease_held = outer_lease.is_some();
    let Some(sidecar) = read_chain_tip_generation_sidecar(store.data_dir()) else {
        return Ok(None);
    };
    // A crash between the database commit and the sidecar refresh leaves the
    // sidecar behind the durable tip: trust it only when it names that tip.
    let Some(transactional) = outer_lease else {
        return Ok(None);
    };
    let meta = transactional.meta()?;
    if meta.generation != sidecar.generation
        || meta.finalized_height != sidecar.finalized_height
        || meta.finalized_block_hash != sidecar.finalized_block_hash
        || meta.finalized_state_root != sidecar.finalized_state_root
        || meta.ordered_history_accumulator != sidecar.ordered_history_accumulator
        || meta.scheduled_activation_height != sidecar.scheduled_activation_height
    {
        return Ok(None);
    }
    let active = sidecar
        .scheduled_activation_height
        .is_some_and(|activation| sidecar.finalized_height >= activation);
    if !active {
        return Ok(None);
    }
    let Ok(db_identity) = fastpay_db_identity(&sidecar.db_path) else {
        return Ok(None);
    };
    // Match on canonical path + inode rather than byte length because redb
    // shrinks/expands unused trailing pages on open/close without changing state.
    let db_matches = db_identity.path == sidecar.db_path && {
        #[cfg(unix)]
        {
            db_identity.ino == sidecar.db_ino
        }
        #[cfg(not(unix))]
        {
            true
        }
    };
    if !db_matches {
        return Ok(None);
    }
    let journal_bytes_hash = fastpay_speculative_journal_hash(store.data_dir())?;
    let key = FastPayLedgerCacheKey {
        data_dir: canonical_fastpay_cache_dir(store.data_dir()),
        generation: sidecar.generation.clone(),
        height: sidecar.finalized_height,
        block_hash: sidecar.finalized_block_hash.clone(),
        state_root: sidecar.finalized_state_root.clone(),
        ordered_history_accumulator: sidecar.ordered_history_accumulator.clone(),
        db_identity,
        journal_bytes_hash,
    };
    let hit = if take_ownership {
        take_cached_fastpay_state(&key)
    } else {
        peek_cached_fastpay_state(&key)
    };
    if let Some(cached) = hit {
        #[cfg(test)]
        FASTPAY_LEDGER_CACHE_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        update_fastpay_rpc_metrics(|m| {
            m.ledger_cache_hit = Some(true);
            if !outer_lease_held {
                m.redb_opened = Some(false);
                m.redb_lease_wait_ms = Some(0.0);
            }
        });
        return Ok(Some(LoadedFastPayState {
            height: cached.key.height,
            cache_key: Some(cached.key),
            ledger: cached.ledger,
            genesis: cached.genesis,
            pending_unanchored_count: cached.pending_unanchored_count,
            fee_v1_active: cached.fee_v1_active,
        }));
    }
    hydrate_fastpay_state_from_snapshot_sidecar(
        store.data_dir(),
        &sidecar,
        &key,
        take_ownership,
        outer_lease_held,
    )
}

/// The height and genesis hash a FastPay operation would act on.
#[cfg(test)]
pub(crate) fn loaded_fastpay_height_and_genesis_hash(
    store: &NodeStore,
) -> io::Result<(u64, String)> {
    let (_guard, state) = lock_and_load_fastpay_state(store, false)?;
    Ok((state.height, genesis_hash(&state.genesis)))
}

fn lock_and_load_fastpay_state(
    store: &NodeStore,
    take_ownership: bool,
) -> io::Result<(FastPayOperationGuard, LoadedFastPayState)> {
    #[cfg(feature = "keyed-ledger")]
    let uses_keyed_ledger = store
        .read_genesis()?
        .ledger_engine_activation_height
        .is_some();
    #[cfg(not(feature = "keyed-ledger"))]
    let uses_keyed_ledger = false;

    let transactional_mode = store.storage_backend_mode()?.is_transactional();
    // Take the redb lease before `.ordered-commit.lock` even on a ledger cache
    // hit: every caller checks its signer through the validator registry and
    // governance under the guard, and those reads open redb.
    let lease_start = std::time::Instant::now();
    let store_lease = if uses_keyed_ledger {
        // Keyed-ledger always requires the transactional store; surface any
        // open error directly before taking `.ordered-commit.lock`.
        Some(store.transactional_store()?)
    } else if transactional_mode {
        match store.transactional_store_lease()? {
            Some(lease) => Some(lease),
            None if store.transactional_storage_configured()? => Some(store.transactional_store()?),
            None => None,
        }
    } else {
        None
    };
    let lease_wait_ms = lease_start.elapsed().as_secs_f64() * 1000.0;
    if store_lease.is_some() {
        #[cfg(test)]
        FASTPAY_REDB_OPENS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        update_fastpay_rpc_metrics(|m| {
            m.redb_lease_wait_ms = Some(lease_wait_ms);
            m.redb_opened = Some(true);
        });
    }
    let mutation_lock = store.lock_ordered_commit()?;
    let state = load_fastpay_state(store, take_ownership, store_lease.as_ref())?;
    Ok((
        FastPayOperationGuard {
            _mutation_lock: mutation_lock,
            _store_lease: store_lease,
        },
        state,
    ))
}

fn load_fastpay_state(
    store: &NodeStore,
    take_ownership: bool,
    outer_lease: Option<&std::sync::Arc<postfiat_storage::transactional::TransactionalStore>>,
) -> io::Result<LoadedFastPayState> {
    #[cfg(feature = "keyed-ledger")]
    if store
        .read_genesis()?
        .ledger_engine_activation_height
        .is_some()
    {
        let genesis = store.read_genesis()?;
        let (ledger, tip) = read_shared_fastpay_ledger_with_tip(store)?;
        let height = match tip {
            Some(height) => height,
            None => fastpay_height(store)?,
        };
        let pending_unanchored_count =
            fastpay_pre_state_effects_for_next_block(store, &ledger)?.len();
        let fee_v1_active = store
            .read_governance()?
            .fastpay_fee_v1_activation_height()
            .is_some_and(|h| h > 0 && height >= h);
        return Ok(LoadedFastPayState {
            genesis,
            ledger,
            height,
            pending_unanchored_count,
            fee_v1_active,
            cache_key: None,
        });
    }
    if store.storage_backend_mode()?.is_transactional() {
        if let Some(cached) = try_load_fastpay_state_cached(store, take_ownership, outer_lease)? {
            return Ok(cached);
        }

        // Cold miss or sidecar stale/missing: only access redb through the
        // `outer_lease` acquired before `.ordered-commit.lock`, never opening
        // a new redb writer lease while holding `.ordered-commit.lock`.
        if let Some(transactional) = outer_lease {
            let meta = transactional.meta()?;
            if meta
                .scheduled_activation_height
                .is_some_and(|activation| meta.finalized_height >= activation)
            {
                let db_identity = fastpay_db_identity(transactional.database_path())?;
                let _ = write_chain_tip_generation_sidecar(
                    store.data_dir(),
                    &meta,
                    transactional.database_path(),
                );
                let journal_bytes_hash = fastpay_speculative_journal_hash(store.data_dir())?;
                let key = FastPayLedgerCacheKey {
                    data_dir: canonical_fastpay_cache_dir(store.data_dir()),
                    generation: meta.generation.clone(),
                    height: meta.finalized_height,
                    block_hash: meta.finalized_block_hash.clone(),
                    state_root: meta.finalized_state_root.clone(),
                    ordered_history_accumulator: meta.ordered_history_accumulator.clone(),
                    db_identity,
                    journal_bytes_hash,
                };
                let hit = if take_ownership {
                    take_cached_fastpay_state(&key)
                } else {
                    peek_cached_fastpay_state(&key)
                };
                if let Some(cached) = hit {
                    #[cfg(test)]
                    FASTPAY_LEDGER_CACHE_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    update_fastpay_rpc_metrics(|m| {
                        m.ledger_cache_hit = Some(true);
                    });
                    return Ok(LoadedFastPayState {
                        height: cached.key.height,
                        cache_key: Some(cached.key),
                        ledger: cached.ledger,
                        genesis: cached.genesis,
                        pending_unanchored_count: cached.pending_unanchored_count,
                        fee_v1_active: cached.fee_v1_active,
                    });
                }

                let base_ledger = store.read_ledger()?;
                let genesis = store.read_genesis()?;
                let governance = store.read_governance()?;
                let fee_v1_activation = governance.fastpay_fee_v1_activation_height();
                let base_pending_unanchored_count =
                    fastpay_pre_state_effects_for_next_block(store, &base_ledger)?.len();
                let _ = write_fastpay_ledger_snapshot_sidecar(
                    store.data_dir(),
                    &meta,
                    SidecarLedger::Decoded(&base_ledger),
                    &genesis,
                    &governance,
                    base_pending_unanchored_count,
                );
                let _ = write_chain_tip_generation_sidecar(
                    store.data_dir(),
                    &meta,
                    transactional.database_path(),
                );
                let ledger = std::sync::Arc::new(read_fastpay_ledger(store)?);
                let pending_unanchored_count =
                    fastpay_pre_state_effects_for_next_block(store, &ledger)?.len();
                let fee_v1_active = fee_v1_activation
                    .is_some_and(|activation| activation > 0 && key.height >= activation);
                if !take_ownership {
                    store_cached_fastpay_state(CachedFastPayState {
                        key: key.clone(),
                        ledger: std::sync::Arc::clone(&ledger),
                        genesis: genesis.clone(),
                        pending_unanchored_count,
                        fee_v1_active,
                    });
                }
                return Ok(LoadedFastPayState {
                    height: key.height,
                    cache_key: Some(key),
                    ledger,
                    genesis,
                    pending_unanchored_count,
                    fee_v1_active,
                });
            }
        }
    }

    let ledger = std::sync::Arc::new(read_fastpay_ledger(store)?);
    let height = fastpay_height(store)?;
    let pending_unanchored_count = fastpay_pre_state_effects_for_next_block(store, &ledger)?.len();
    let genesis = store.read_genesis()?;
    let fee_v1_active = store
        .read_governance()?
        .fastpay_fee_v1_activation_height()
        .is_some_and(|activation| activation > 0 && height >= activation);
    Ok(LoadedFastPayState {
        cache_key: None,
        height,
        ledger,
        genesis,
        pending_unanchored_count,
        fee_v1_active,
    })
}

/// Business-state view. The transactional database remains the finalized base;
/// pending, certified FastPay effects live in the existing durable journal.
pub(super) fn read_fastpay_ledger(store: &NodeStore) -> io::Result<LedgerState> {
    read_fastpay_ledger_with_tip(store).map(|(ledger, _)| ledger)
}

/// Only transactional snapshots have a journal bound to a finalized tip.
/// Reading a legacy file ledger must not reconstruct a tip from the block log.
pub(super) fn read_fastpay_ledger_with_tip(
    store: &NodeStore,
) -> io::Result<(LedgerState, Option<u64>)> {
    read_shared_fastpay_ledger_with_tip(store)
        .map(|(ledger, tip_height)| (std::sync::Arc::unwrap_or_clone(ledger), tip_height))
}

fn read_shared_fastpay_ledger_with_tip(
    store: &NodeStore,
) -> io::Result<(std::sync::Arc<LedgerState>, Option<u64>)> {
    if !store.transactional_storage_active()? {
        return store
            .read_ledger()
            .map(|ledger| (std::sync::Arc::new(ledger), None));
    }
    let _db_lease = store.transactional_store_lease()?;
    for _ in 0..3 {
        let tip = store.read_chain_tip()?;
        let mut ledger = store.read_block_ledger()?;
        let journal = read_fastpay_speculative_journal(store.data_dir())?;
        let mut pending = Vec::new();
        let mut legacy_pending = 0;
        for record in &journal.effects {
            // Finalized ordered recovery/cancellation always wins over an old
            // local certificate retained for recovery and audit.
            if ledger.fastpay_fence(&record.fence.lock_id).is_some() {
                continue;
            }
            let (height, sequence) = match &record.retained_tip {
                Some(base) => {
                    if base.height == tip.height
                        && (base.block_hash != tip.block_hash || base.state_root != tip.state_root)
                    {
                        return Err(fastpay_invalid_data(
                            "FastPay journal is bound to a different finalized tip",
                        ));
                    }
                    (base.height, base.application_sequence)
                }
                None => (record.fence.decided_at_height, 0),
            };
            if height > tip.height {
                return Err(fastpay_invalid_data(
                    "FastPay journal is ahead of the finalized tip",
                ));
            }
            if height < tip.height {
                // An intervening certified block omitted this minority effect.
                // Keep its certificate retrievable, but never resurrect it.
                continue;
            }
            if record.retained_tip.is_none() {
                legacy_pending += 1;
            }
            pending.push((sequence, record.fence.clone()));
        }
        if pending.len() > postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK
            || legacy_pending > 1
        {
            return Err(fastpay_invalid_data(
                "FastPay pending journal is oversized or has ambiguous legacy application order",
            ));
        }
        pending.sort_by_key(|(sequence, _)| *sequence);
        if pending.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(fastpay_invalid_data(
                "FastPay journal has duplicate application sequence",
            ));
        }
        let effects = pending
            .into_iter()
            .map(|(_, fence)| fence)
            .collect::<Vec<_>>();
        if effects.is_empty() {
            if store.read_chain_tip()? == tip {
                return Ok((ledger, Some(tip.height)));
            }
            continue;
        }
        let governance = store.read_governance()?;
        if store.read_chain_tip()? != tip {
            continue;
        }
        // FastPay transfers and unwraps do not mutate ShieldedState, so native
        // supply conservation (`supply_after + fee == supply_before`) is
        // invariant to the constant shielded reserve and needs no shielded read.
        let empty_shielded = ShieldedState::empty();
        for fence in &effects {
            check_pending_fastpay_window(&ledger, fence, tip.height)?;
        }
        replay_confirmed_fastpay_fences_dependency_ordered(
            std::sync::Arc::make_mut(&mut ledger),
            &empty_shielded,
            &effects,
            crate::block_replay_wallet::FastPayFenceRules::at(
                &store.read_genesis()?,
                &governance,
                tip.height.saturating_add(1),
            ),
        )?;
        if store.read_chain_tip()? == tip {
            return Ok((ledger, Some(tip.height)));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::WouldBlock,
        "finalized tip changed while reading FastPay state",
    ))
}

/// Journal effects an intervening certified block left out that a later block
/// can still carry: never settled, the order window is open and every input is
/// still at its signed version. The reads above keep them out of the FastPay
/// view, so no validator demands them; a proposer offers them. A quorum may
/// have applied such an effect after voting for the block that omitted it.
pub(super) fn carried_over_fastpay_effects(
    store: &NodeStore,
    ledger: &LedgerState,
) -> io::Result<Vec<postfiat_types::FastPayVersionFenceV1>> {
    if !store.transactional_storage_active()? {
        return Ok(Vec::new());
    }
    let _db_lease = store.transactional_store_lease()?;
    let journal = read_fastpay_speculative_journal(store.data_dir())?;
    if journal.effects.is_empty() {
        return Ok(Vec::new());
    }
    let tip = store.read_chain_tip()?;
    let mut effects = Vec::new();
    for record in journal.effects {
        let retained_height = record
            .retained_tip
            .as_ref()
            .map_or(record.fence.decided_at_height, |base| base.height);
        let fence = record.fence;
        // The height tests first: on most proposals every record is at the tip.
        let window_open = fence
            .certificate
            .as_ref()
            .is_some_and(|certificate| tip.height <= certificate.recovery().expires_at_height);
        if retained_height >= tip.height
            || !window_open
            || ledger.fastpay_fence(&fence.lock_id).is_some()
        {
            continue;
        }
        let inputs_unspent = fence.inputs.iter().all(|input| {
            ledger
                .owned_object(&input.id)
                .is_some_and(|object| object.version == input.version)
        });
        if inputs_unspent
            && store
                .transactional_store()?
                .anchored_fastpay_effect(&fence.lock_id)?
                .is_none()
        {
            effects.push(fence);
        }
    }
    effects.sort_by(|left, right| left.lock_id.cmp(&right.lock_id));
    Ok(effects)
}

fn format_fastpay_owned_transfer_error(
    prefix: &str,
    error: postfiat_execution::OwnedTransferError,
) -> String {
    match error {
        postfiat_execution::OwnedTransferError::InsufficientFee { fee, required } => {
            format!("fastpay_insufficient_fee: {prefix}: minimum {required}, provided {fee}")
        }
        postfiat_execution::OwnedTransferError::AccountOwnedObjectCapExceeded {
            owner_pubkey_hex,
            current,
            limit,
        } => {
            format!(
                "fastpay_account_object_cap_exceeded: {prefix}: owner {owner_pubkey_hex} current {current} cap {limit}"
            )
        }
        postfiat_execution::OwnedTransferError::ResourceLimitExceeded => {
            format!("fastpay_global_object_cap_exceeded: {prefix}: resource limit exceeded")
        }
        other => format!("{prefix}: {other:?}"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FastPaySpeculativeJournalV1 {
    schema: String,
    effects: Vec<FastPaySpeculativeEffectV1>,
}

impl Default for FastPaySpeculativeJournalV1 {
    fn default() -> Self {
        Self {
            schema: FASTPAY_SPECULATIVE_JOURNAL_SCHEMA_V1.to_string(),
            effects: Vec::new(),
        }
    }
}

fn fastpay_invalid_data(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn read_fastpay_speculative_journal_v1_file(
    path: &std::path::Path,
) -> io::Result<FastPaySpeculativeJournalV1> {
    let raw = read_fastpay_journal_text(path)?;
    let journal: FastPaySpeculativeJournalV1 = serde_json::from_str(&raw).map_err(invalid_data)?;
    if journal.schema != FASTPAY_SPECULATIVE_JOURNAL_SCHEMA_V1 {
        return Err(fastpay_invalid_data(
            "FastPay speculative-effect journal schema mismatch",
        ));
    }
    let mut prior_lock_id: Option<&str> = None;
    for effect in &journal.effects {
        effect
            .fence
            .validate_shape()
            .map_err(fastpay_invalid_data)?;
        if effect.fence.origin != postfiat_types::FastPayFenceOriginV1::Consensusless
            || prior_lock_id.is_some_and(|prior| prior >= effect.fence.lock_id.as_str())
        {
            return Err(fastpay_invalid_data(
                "FastPay speculative-effect journal is not canonical",
            ));
        }
        prior_lock_id = Some(&effect.fence.lock_id);
    }
    Ok(journal)
}

fn read_fastpay_speculative_journal(
    data_dir: &std::path::Path,
) -> io::Result<FastPaySpeculativeJournalV1> {
    let v1_path = data_dir.join(FASTPAY_SPECULATIVE_JOURNAL_FILE);
    let v2_path = data_dir.join(FASTPAY_SPECULATIVE_WAL_FILE);
    let shadow = fastpay_wal_shadow_verify_enabled();

    if !shadow && v1_path.exists() {
        let v1_journal = read_fastpay_speculative_journal_v1_file(&v1_path)?;
        if v2_path.exists() {
            let head = load_or_refresh_fastpay_wal_head(data_dir)?
                .ok_or_else(|| fastpay_invalid_data("FastPay WAL vanished during read"))?;
            if head.journal != v1_journal {
                return Err(fastpay_invalid_data(
                    "FastPay speculative v1 JSON and v2 WAL journals disagree",
                ));
            }
        }
        return Ok(v1_journal);
    }
    if let Some(head) = load_or_refresh_fastpay_wal_head(data_dir)? {
        return Ok(head.journal);
    }
    if v1_path.exists() {
        return read_fastpay_speculative_journal_v1_file(&v1_path);
    }
    Ok(FastPaySpeculativeJournalV1::default())
}

fn write_fastpay_speculative_journal(
    data_dir: &std::path::Path,
    journal: &FastPaySpeculativeJournalV1,
) -> io::Result<[u8; 32]> {
    let bytes = format!(
        "{}\n",
        serde_json::to_string_pretty(journal).map_err(invalid_data)?
    );
    let size = bytes.len() as u64;
    if size
        > fastpay_journal_limit(
            data_dir,
            size,
            MAX_LOCAL_JSON_FILE_BYTES,
            postfiat_storage::MAX_STATE_FILE_BYTES,
        )?
    {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "FastPay speculative-effect journal is full; settle existing recovery windows",
        ));
    }
    let hash = sha256_bytes(bytes.as_bytes());
    atomic_write(data_dir.join(FASTPAY_SPECULATIVE_JOURNAL_FILE), bytes)?;
    Ok(hash)
}

fn append_fastpay_wal_frame(
    data_dir: &std::path::Path,
    effect: FastPaySpeculativeEffectV1,
    mut journal: FastPaySpeculativeJournalV1,
    prev_chain_hash: [u8; 32],
) -> io::Result<[u8; 32]> {
    use std::io::Write;
    let frame = encode_fastpay_wal_frame(data_dir, &effect)?;
    let wal_path = data_dir.join(FASTPAY_SPECULATIVE_WAL_FILE);
    let sync_start = std::time::Instant::now();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&wal_path)?;
    file.write_all(&frame)?;
    file.sync_data()?;
    let sync_ms = sync_start.elapsed().as_secs_f64() * 1000.0;
    update_fastpay_rpc_metrics(|m| {
        m.wal_fdatasync_ms = Some(sync_ms);
    });
    let new_chain_hash = rolling_wal_chain_hash(prev_chain_hash, &frame);
    journal.effects.push(effect);
    journal
        .effects
        .sort_by(|left, right| left.fence.lock_id.cmp(&right.fence.lock_id));
    let identity = fastpay_wal_file_identity(&wal_path)?;
    let dir_key = canonical_fastpay_cache_dir(data_dir);
    let mut tracker = fastpay_wal_tracker()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    tracker.insert(
        dir_key,
        FastPayWalHead {
            identity,
            chain_hash: new_chain_hash,
            journal,
        },
    );
    Ok(new_chain_hash)
}

fn rewrite_fastpay_wal_compacted(
    data_dir: &std::path::Path,
    journal: &FastPaySpeculativeJournalV1,
) -> io::Result<[u8; 32]> {
    let mut buf = Vec::new();
    let mut chain_hash = [0u8; 32];
    for effect in &journal.effects {
        let frame = encode_fastpay_wal_frame(data_dir, effect)?;
        chain_hash = rolling_wal_chain_hash(chain_hash, &frame);
        buf.extend_from_slice(&frame);
    }
    let wal_path = data_dir.join(FASTPAY_SPECULATIVE_WAL_FILE);
    let sync_start = std::time::Instant::now();
    atomic_write(&wal_path, buf)?;
    let sync_ms = sync_start.elapsed().as_secs_f64() * 1000.0;
    update_fastpay_rpc_metrics(|m| {
        m.wal_fdatasync_ms = Some(sync_ms);
    });
    let identity = fastpay_wal_file_identity(&wal_path)?;
    let dir_key = canonical_fastpay_cache_dir(data_dir);
    let mut tracker = fastpay_wal_tracker()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    tracker.insert(
        dir_key,
        FastPayWalHead {
            identity,
            chain_hash,
            journal: journal.clone(),
        },
    );
    Ok(chain_hash)
}

pub fn fastpay_wal_export_v1(options: NodeOptions) -> io::Result<String> {
    let store = NodeStore::new(&options.data_dir);
    let _mutation_lock = store.lock_ordered_commit()?;
    let journal = read_fastpay_speculative_journal(&options.data_dir)?;
    let v1_hash = write_fastpay_speculative_journal(&options.data_dir, &journal)?;
    invalidate_fastpay_ledger_cache(&options.data_dir);
    serde_json::to_string(&serde_json::json!({
        "schema": "postfiat-fastpay-wal-export-v1",
        "exported_effects": journal.effects.len(),
        "v1_path": options.data_dir.join(FASTPAY_SPECULATIVE_JOURNAL_FILE),
        "v1_sha256": bytes_to_hex(&v1_hash),
    }))
    .map_err(invalid_data)
}

pub(super) fn fastpay_speculative_journal_snapshot_bytes(
    data_dir: &std::path::Path,
) -> io::Result<Vec<u8>> {
    let journal = read_fastpay_speculative_journal(data_dir)?;
    Ok(format!(
        "{}\n",
        serde_json::to_string_pretty(&journal).map_err(invalid_data)?
    )
    .into_bytes())
}

fn prior_objects_for_fastpay_inputs(
    ledger: &LedgerState,
    inputs: &[postfiat_types::OwnedObjectRef],
) -> io::Result<Vec<FastPayPriorObjectV1>> {
    let mut prior = Vec::with_capacity(inputs.len());
    for input in inputs {
        let (index, object) = ledger
            .owned_objects
            .iter()
            .enumerate()
            .find(|(_, object)| object.id == input.id && object.version == input.version)
            .ok_or_else(|| fastpay_invalid_data("FastPay speculative input is absent"))?;
        prior.push(FastPayPriorObjectV1 {
            index: u64::try_from(index).map_err(invalid_data)?,
            object: object.clone(),
        });
    }
    prior.sort_by_key(|entry| entry.index);
    if prior.windows(2).any(|pair| pair[0].index >= pair[1].index) {
        return Err(fastpay_invalid_data(
            "FastPay speculative input indexes are not unique",
        ));
    }
    Ok(prior)
}

fn retain_fastpay_speculative_effect(
    store: &NodeStore,
    ledger: &LedgerState,
    mut effect: FastPaySpeculativeEffectV1,
    tip_hint: Option<&FastPayLedgerCacheKey>,
) -> io::Result<[u8; 32]> {
    let transactional_active = match tip_hint {
        Some(_) => true,
        None => store.transactional_storage_active()?,
    };
    let track_tip = transactional_active || ledger.everyday_key_owners.is_some();
    let tip_height = if track_tip {
        let (height, block_hash, state_root) = match tip_hint {
            Some(key) => (key.height, key.block_hash.clone(), key.state_root.clone()),
            None => {
                let tip = store.read_chain_tip()?;
                (tip.height, tip.block_hash, tip.state_root)
            }
        };
        effect.retained_tip = Some(FastPaySpeculativeTipV1 {
            height,
            block_hash,
            state_root,
            application_sequence: ledger.fastpay_version_fences.len() as u64,
        });
        height
    } else {
        fastpay_height(store)?
    };
    let replace_stale = |journal: &mut FastPaySpeculativeJournalV1| -> io::Result<bool> {
        let Some(index) = journal
            .effects
            .iter()
            .position(|r| r.fence.lock_id == effect.fence.lock_id)
        else {
            return Ok(false);
        };
        let prior = &journal.effects[index];
        if prior == &effect {
            return Ok(true);
        }
        if prior.fence == effect.fence
            && prior
                .retained_tip
                .as_ref()
                .map_or(prior.fence.decided_at_height, |tip| tip.height)
                < tip_height
        {
            journal.effects.remove(index);
            return Ok(false);
        }
        Err(fastpay_invalid_data(
            "FastPay speculative journal contains a conflicting lock",
        ))
    };

    if !transactional_active {
        // Legacy non-transactional JSON storage retains v1 JSON journal.
        let mut journal = read_fastpay_speculative_journal(store.data_dir())?;
        if replace_stale(&mut journal)? {
            return fastpay_speculative_journal_hash(store.data_dir());
        }
        let anchored = store
            .read_blocks()?
            .blocks
            .into_iter()
            .flat_map(|block| block.fastpay_pre_state_effects)
            .map(|fence| fence.lock_id)
            .collect::<BTreeSet<_>>();
        journal.effects.retain(|record| {
            let recovery = record
                .fence
                .certificate
                .as_ref()
                .map(postfiat_types::FastPayCertificateV1::recovery);
            let ordered_terminal =
                ledger
                    .fastpay_fence(&record.fence.lock_id)
                    .is_some_and(|fence| {
                        fence.origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery
                    });
            !anchored.contains(&record.fence.lock_id)
                && !ordered_terminal
                && (ledger.fastpay_fence(&record.fence.lock_id) == Some(&record.fence)
                    || recovery.is_some_and(|window| tip_height < window.recovery_closes_at_height))
        });
        journal.effects.push(effect);
        journal
            .effects
            .sort_by(|left, right| left.fence.lock_id.cmp(&right.fence.lock_id));
        return write_fastpay_speculative_journal(store.data_dir(), &journal);
    }

    // Transactional storage uses append-only framed CRC32C WAL (`v2.wal`).
    let shadow = fastpay_wal_shadow_verify_enabled();
    let v1_path = store.data_dir().join(FASTPAY_SPECULATIVE_JOURNAL_FILE);
    let v2_path = store.data_dir().join(FASTPAY_SPECULATIVE_WAL_FILE);
    let v1_needs_migration = v1_path.exists() && !v2_path.exists();

    let (mut journal, prev_chain_hash) =
        if let Some(head) = load_or_refresh_fastpay_wal_head(store.data_dir())? {
            if !shadow && v1_path.exists() {
                let v1 = read_fastpay_speculative_journal_v1_file(&v1_path)?;
                if v1 != head.journal {
                    return Err(fastpay_invalid_data(
                        "FastPay speculative v1 JSON and v2 WAL journals disagree",
                    ));
                }
            }
            (head.journal, head.chain_hash)
        } else if v1_path.exists() {
            (
                read_fastpay_speculative_journal_v1_file(&v1_path)?,
                [0u8; 32],
            )
        } else {
            (FastPaySpeculativeJournalV1::default(), [0u8; 32])
        };

    let previous_len = journal.effects.len();
    if replace_stale(&mut journal)? {
        return fastpay_speculative_journal_hash(store.data_dir());
    }
    let replaced = journal.effects.len() != previous_len;

    // Records appended at the current finalized tip height cannot be anchored in
    // finalized redb history yet; avoid opening redb and perform O(1) WAL append.
    let has_older_height_records = journal.effects.iter().any(|record| {
        record
            .retained_tip
            .as_ref()
            .map_or(true, |retained| retained.height != tip_height)
    });
    let has_ordered_terminal = journal.effects.iter().any(|record| {
        ledger
            .fastpay_fence(&record.fence.lock_id)
            .is_some_and(|fence| {
                fence.origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery
            })
    });

    let new_chain_hash =
        if !replaced && !v1_needs_migration && !has_older_height_records && !has_ordered_terminal {
            append_fastpay_wal_frame(store.data_dir(), effect, journal, prev_chain_hash)?
        } else {
            let anchored = if has_older_height_records {
                let _db_lease = store.transactional_store_lease()?;
                let transactional = store.transactional_store()?;
                let mut anchored = BTreeSet::new();
                for record in &journal.effects {
                    if transactional
                        .anchored_fastpay_effect(&record.fence.lock_id)?
                        .is_some()
                    {
                        anchored.insert(record.fence.lock_id.clone());
                    }
                }
                anchored
            } else {
                BTreeSet::new()
            };
            journal.effects.retain(|record| {
                let recovery = record
                    .fence
                    .certificate
                    .as_ref()
                    .map(postfiat_types::FastPayCertificateV1::recovery);
                let ordered_terminal =
                    ledger
                        .fastpay_fence(&record.fence.lock_id)
                        .is_some_and(|fence| {
                            fence.origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery
                        });
                !anchored.contains(&record.fence.lock_id)
                    && !ordered_terminal
                    && (ledger.fastpay_fence(&record.fence.lock_id) == Some(&record.fence)
                        || recovery
                            .is_some_and(|window| tip_height < window.recovery_closes_at_height))
            });
            journal.effects.push(effect);
            journal
                .effects
                .sort_by(|left, right| left.fence.lock_id.cmp(&right.fence.lock_id));
            rewrite_fastpay_wal_compacted(store.data_dir(), &journal)?
        };

    if shadow {
        let wal_head = load_or_refresh_fastpay_wal_head(store.data_dir())?
            .ok_or_else(|| fastpay_invalid_data("FastPay WAL missing during shadow verify"))?;
        write_fastpay_speculative_journal(store.data_dir(), &wal_head.journal)?;
        let v1_readback = read_fastpay_speculative_journal_v1_file(&v1_path)?;
        let (v2_readback, _) = decode_fastpay_wal_file(&v2_path, false)?;
        if v1_readback != v2_readback {
            return Err(fastpay_invalid_data(
                "POSTFIAT_FASTPAY_WAL_SHADOW_VERIFY mismatch between v1.json and v2.wal",
            ));
        }
    } else if v1_path.exists() {
        let _ = std::fs::remove_file(&v1_path);
    }

    Ok(new_chain_hash)
}

/// Prune anchored/terminal speculative WAL records inside a transactional block
/// commit while `transactional` (`redb`) is already open under the ordered-commit
/// lock. This keeps post-block `owned_apply_v3` on the O(1) append-only WAL path
/// without re-opening `redb` or contending for the transactional writer lease.
pub(super) fn prune_fastpay_speculative_wal_after_block_commit(
    data_dir: &std::path::Path,
    transactional: &postfiat_storage::TransactionalStore,
    tip_height: u64,
    ledger: &LedgerState,
) -> io::Result<()> {
    let Some(head) = load_or_refresh_fastpay_wal_head(data_dir)? else {
        return Ok(());
    };
    if head.journal.effects.is_empty() {
        return Ok(());
    }
    let has_older_height_records = head.journal.effects.iter().any(|record| {
        record
            .retained_tip
            .as_ref()
            .map_or(true, |retained| retained.height != tip_height)
    });
    let has_ordered_terminal = head.journal.effects.iter().any(|record| {
        ledger
            .fastpay_fence(&record.fence.lock_id)
            .is_some_and(|fence| {
                fence.origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery
            })
    });
    if !has_older_height_records && !has_ordered_terminal {
        return Ok(());
    }

    let mut anchored = BTreeSet::new();
    if has_older_height_records {
        for record in &head.journal.effects {
            if transactional
                .anchored_fastpay_effect(&record.fence.lock_id)?
                .is_some()
            {
                anchored.insert(record.fence.lock_id.clone());
            }
        }
    }

    let mut journal = head.journal;
    let before_len = journal.effects.len();
    journal.effects.retain(|record| {
        let recovery = record
            .fence
            .certificate
            .as_ref()
            .map(postfiat_types::FastPayCertificateV1::recovery);
        let ordered_terminal = ledger
            .fastpay_fence(&record.fence.lock_id)
            .is_some_and(|fence| {
                fence.origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery
            });
        !anchored.contains(&record.fence.lock_id)
            && !ordered_terminal
            && (ledger.fastpay_fence(&record.fence.lock_id) == Some(&record.fence)
                || recovery.is_some_and(|window| tip_height < window.recovery_closes_at_height))
    });
    if journal.effects.len() == before_len {
        return Ok(());
    }
    journal
        .effects
        .sort_by(|left, right| left.fence.lock_id.cmp(&right.fence.lock_id));
    rewrite_fastpay_wal_compacted(data_dir, &journal)?;
    let shadow = fastpay_wal_shadow_verify_enabled();
    let v1_path = data_dir.join(FASTPAY_SPECULATIVE_JOURNAL_FILE);
    if shadow {
        write_fastpay_speculative_journal(data_dir, &journal)?;
    } else if v1_path.exists() {
        let _ = std::fs::remove_file(&v1_path);
    }
    Ok(())
}

pub(super) fn fastpay_height(store: &NodeStore) -> io::Result<u64> {
    store
        .read_chain_tip()
        .map(|tip| tip.height)
        .or_else(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                crate::lifecycle_queries::logical_tip_height(store, &store.read_blocks()?)
            } else {
                Err(error)
            }
        })
}

fn fastpay_recovery_policy(
    ledger: &LedgerState,
) -> io::Result<postfiat_types::FastPayRecoveryPolicyV1> {
    let policy = ledger.fastpay_recovery_policy.clone().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "FastPay v3 recovery policy is not active",
        )
    })?;
    policy.validate().map_err(fastpay_invalid_data)?;
    Ok(policy)
}

fn fastpay_recovery_committee(
    ledger: &LedgerState,
    committee_epoch: u64,
    registry_root: &str,
) -> io::Result<postfiat_types::FastPayRecoveryCommitteeV1> {
    let committee = ledger
        .fastpay_recovery_committees
        .iter()
        .find(|committee| {
            committee.committee_epoch == committee_epoch && committee.registry_root == registry_root
        })
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "FastPay v3 recovery committee is not active",
            )
        })?;
    committee.validate().map_err(fastpay_invalid_data)?;
    Ok(committee)
}

fn active_fastpay_recovery_committee(
    ledger: &LedgerState,
    height: u64,
) -> io::Result<postfiat_types::FastPayRecoveryCommitteeV1> {
    let committee = ledger
        .fastpay_recovery_committees
        .iter()
        .filter(|committee| {
            committee.valid_from_height <= height && height <= committee.new_orders_through_height
        })
        .max_by_key(|committee| committee.committee_epoch)
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "no FastPay v3 committee admits new orders at the current height",
            )
        })?;
    committee.validate().map_err(fastpay_invalid_data)?;
    Ok(committee)
}

pub(crate) fn local_fastpay_signer_public_key(
    data_dir: &std::path::Path,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    validator_id: &str,
) -> io::Result<Vec<u8>> {
    // The replicated epoch pins certificate authority. The current registry can
    // revoke this signer, but rotating another member must not revoke this one.
    let expected = committee
        .validator_public_keys()
        .into_iter()
        .find(|(id, _)| id == validator_id)
        .ok_or_else(|| fastpay_invalid_data("local signer is not in the FastPay committee"))?;
    if !load_lane_registry_keys(data_dir)?.contains(&expected) {
        return Err(fastpay_invalid_data(
            "local signer key does not match the replicated FastPay committee",
        ));
    }
    hex_to_bytes(&expected.1).map_err(invalid_data)
}

/// Signing needs this validator's registered key in the replicated committee.
/// A registered validator without that key (rotated or not a member) is a
/// holder: it verifies and journals certified effects so its own proposal
/// anchors them, but it never signs. Unknown validator IDs fail closed.
pub(crate) fn fastpay_local_signer_eligible(
    data_dir: &std::path::Path,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    validator_id: &str,
) -> io::Result<bool> {
    let roster = load_next_validator_keys(data_dir, None, true)?;
    if !roster.active_ids.iter().any(|id| id == validator_id) {
        return Err(fastpay_invalid_data(
            "validator is not in the local validator registry",
        ));
    }
    Ok(committee
        .validator_public_keys()
        .into_iter()
        .any(|member| member.0 == validator_id && roster.public_keys.contains(&member)))
}

/// The apply response, built before any durable write: a signed
/// acknowledgement from a signer, or an unsigned held-effect receipt that no
/// client can count toward FastPay finality.
fn fastpay_apply_response(
    options: &NodeOptions,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    validator_id: &str,
    signer: bool,
    domain: postfiat_types::OwnedCertificateDomain,
    fence: &postfiat_types::FastPayVersionFenceV1,
) -> io::Result<String> {
    if signer {
        let acknowledgement =
            fastpay_ack_for_fence(options, committee, validator_id, domain, fence)?;
        return serde_json::to_string(&acknowledgement).map_err(invalid_data);
    }
    let postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
        certificate_digest, ..
    } = &fence.decision
    else {
        return Err(fastpay_invalid_data(
            "cancelled FastPay fence cannot be held as an effect",
        ));
    };
    serde_json::to_string(&serde_json::json!({
        "schema": FASTPAY_HELD_EFFECT_SCHEMA_V1,
        "validator_id": validator_id,
        "lock_id": fence.lock_id,
        "certificate_digest": certificate_digest,
        "signed": false,
    }))
    .map_err(invalid_data)
}

/// Signs a FastPay message for `committee` as `validator_id`. With a validator
/// signer registered for `data_dir` the signer process signs after checking
/// `payload_json` against the message and against its own durable FastPay
/// record (`validator_signer_guard/fastpay.rs`); the signature is checked to
/// come from the committee's key for this validator. Otherwise the key file
/// signs, which socket mode refuses to read.
fn sign_for_fastpay_committee(
    data_dir: &std::path::Path,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    validator_id: &str,
    message: &[u8],
    context: &[u8],
    payload_json: &str,
) -> io::Result<Vec<u8>> {
    if let Some(signer) = crate::registered_validator_signer_for_data_dir(data_dir) {
        // The signer verified its signature under the key it described. That
        // key must be this member's key in the replicated committee and this
        // validator's record in the current validator registry
        // (`validator_registry.json`, whatever the genesis validator count),
        // so a validator admitted after genesis signs here too.
        let (_, committee_key) = committee
            .validator_public_keys()
            .into_iter()
            .find(|(id, _)| id == validator_id)
            .ok_or_else(|| fastpay_invalid_data("local signer is not in the FastPay committee"))?;
        let described =
            crate::ValidatorSigner::validator_key(&*signer, context, Some(validator_id))?;
        let registered_key = if NodeStore::new(data_dir)
            .read_genesis()?
            .validator_profile
            .is_some()
        {
            bytes_to_hex(&local_fastpay_signer_public_key(
                data_dir,
                committee,
                validator_id,
            )?)
        } else {
            let registry =
                read_validator_registry_file(&data_dir.join(crate::VALIDATOR_REGISTRY_FILE))?;
            validator_registry_record(&registry, validator_id)?
                .public_key_hex
                .clone()
        };
        if described.public_key_hex != committee_key || registered_key != committee_key {
            return Err(fastpay_invalid_data(
                "the validator signer's key does not match the replicated FastPay committee and the current registry",
            ));
        }
        return signer.sign_with_payload(validator_id, context, message, Some(payload_json));
    }
    let public_key = local_fastpay_signer_public_key(data_dir, committee, validator_id)?;
    let scheme = committee.scheme().map_err(fastpay_invalid_data)?;
    let signature = if scheme == postfiat_types::validator_profile::ACTIVE {
        let signer = validator_signer_for(&local_lane_key_path(data_dir))?;
        signer.sign(validator_id, context, message)?
    } else {
        let secret_key = load_owned_validator_secret_key(data_dir, validator_id)?;
        postfiat_crypto_provider::signature::sign(scheme, &secret_key, context, message)
            .map_err(|error| io::Error::other(format!("FastPay committee sign failed: {error}")))?
    };
    // Public metadata in validator_keys.json does not prove the private key's
    // identity. Verify the actual signature before reserving locks or applying.
    if postfiat_crypto_provider::signature::verify(
        scheme,
        &public_key,
        context,
        message,
        &signature,
    )
    .is_err()
    {
        return Err(fastpay_invalid_data(
            "local signing key cannot sign for the replicated FastPay committee",
        ));
    }
    Ok(signature)
}

fn ensure_fastpay_unanchored_capacity(store: &NodeStore, ledger: &LedgerState) -> io::Result<()> {
    let pending = fastpay_pre_state_effects_for_next_block(store, ledger)?.len();
    if pending >= postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "FastPay unanchored-effect window is full; wait for the next certified block",
        ));
    }
    Ok(())
}

pub fn owned_certificate_domain_v3(
    data_dir: &std::path::Path,
) -> io::Result<postfiat_types::OwnedCertificateDomain> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let ledger = read_fastpay_ledger(&store)?;
    let committee = active_fastpay_recovery_committee(&ledger, fastpay_height(&store)?)?;
    let domain = committee.certificate_domain();
    if domain.chain_id != genesis.chain_id
        || domain.genesis_hash != postfiat_execution::genesis_hash(&genesis)
        || domain.protocol_version != genesis.protocol_version
    {
        return Err(fastpay_invalid_data(
            "replicated FastPay committee does not match local genesis",
        ));
    }
    Ok(domain)
}

fn fastpay_domain_for_committee(
    data_dir: &std::path::Path,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
) -> io::Result<postfiat_types::OwnedCertificateDomain> {
    let genesis = NodeStore::new(data_dir).read_genesis()?;
    let domain = committee.certificate_domain();
    if domain.chain_id != genesis.chain_id
        || domain.genesis_hash != postfiat_execution::genesis_hash(&genesis)
        || domain.protocol_version != genesis.protocol_version
    {
        return Err(fastpay_invalid_data(
            "replicated FastPay committee does not match local genesis",
        ));
    }
    Ok(domain)
}

pub fn owned_recovery_capabilities_v3(options: NodeOptions) -> io::Result<String> {
    let store = NodeStore::new(&options.data_dir);
    let _store_lease = store.transactional_store_lease()?;
    let read_lock = store.lock_ordered_commit()?;
    let report = owned_recovery_capabilities_v3_locked(&store, &read_lock)?;
    serde_json::to_string(&report).map_err(invalid_data)
}

/// `owned_recovery_capabilities_v3` for a caller that already holds the
/// ordered-commit lock (the lock is not re-entrant).
pub(super) fn owned_recovery_capabilities_v3_locked(
    store: &NodeStore,
    _commit_lock: &StorageMutationLock,
) -> io::Result<postfiat_types::FastPayRecoveryCapabilitiesV1> {
    let ledger = read_fastpay_ledger(store)?;
    ensure_fastpay_unanchored_capacity(store, &ledger)?;
    let height = fastpay_height(store)?;
    let committee = active_fastpay_recovery_committee(&ledger, height)?;
    let report = postfiat_types::FastPayRecoveryCapabilitiesV1 {
        mint_version: ledger.fastpay_mint_version,
        schema: postfiat_types::FASTPAY_RECOVERY_CAPABILITIES_SCHEMA_V1.to_string(),
        domain: owned_certificate_domain_v3(store.data_dir())?,
        committee_epoch: committee.committee_epoch,
        current_height: height,
        validator_count: committee.validators.len(),
        quorum: committee.quorum,
        policy: fastpay_recovery_policy(&ledger)?,
    };
    report.validate().map_err(fastpay_invalid_data)?;
    Ok(report)
}

fn fastpay_domain_for_committee_with_genesis(
    genesis: &Genesis,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
) -> io::Result<postfiat_types::OwnedCertificateDomain> {
    let domain = committee.certificate_domain();
    if committee.scheme().map_err(fastpay_invalid_data)?
        != if genesis.validator_profile.is_some() {
            postfiat_types::validator_profile::ACTIVE
        } else {
            postfiat_crypto_provider::SignatureScheme::MlDsa65
        }
        || domain.chain_id != genesis.chain_id
        || domain.genesis_hash != postfiat_execution::genesis_hash(genesis)
        || domain.protocol_version != genesis.protocol_version
    {
        return Err(fastpay_invalid_data(
            "replicated FastPay committee does not match local genesis",
        ));
    }
    Ok(domain)
}

fn reserve_fastpay_vote_capacity(
    store: &NodeStore,
    ledger: &LedgerState,
    lock: &str,
) -> io::Result<()> {
    if ledger.everyday_key_owners.is_none() {
        return Ok(());
    }
    let locks = load_owned_input_locks_for_snapshot(store.data_dir())?;
    // Inputs still present at their reserved version are outstanding. The
    // execution check deduplicates an order's several inputs and retries.
    let live: BTreeSet<_> = ledger
        .owned_objects
        .iter()
        .map(|o| (o.id.as_str(), o.version))
        .collect();
    let obligations = locks.iter().filter_map(|(key, value)| {
        let (versioned, _) = key.rsplit_once(':')?;
        let (id, version) = versioned.rsplit_once(':')?;
        live.contains(&(id, version.parse().ok()?))
            .then(|| value.as_str())
            .flatten()
    });
    let mut pending: BTreeSet<_> = obligations.chain(std::iter::once(lock)).collect();
    for reveal in &ledger.fastpay_recovery_reveals {
        pending.remove(reveal.lock_id.as_str());
    }
    for fence in &ledger.fastpay_version_fences {
        pending.remove(fence.lock_id.as_str());
    }
    if pending
        .len()
        .saturating_add(ledger.fastpay_recovery_reveals.len())
        > postfiat_types::MAX_FASTPAY_RECOVERY_REVEALS
    {
        return Err(fastpay_invalid_data(
            "FastPay recovery filing capacity is reserved",
        ));
    }
    postfiat_execution::ensure_fastpay_obligation_capacity(ledger, lock, pending.into_iter())
        .map_err(|e| fastpay_invalid_data(format!("FastPay settlement capacity: {e:?}")))
}

fn check_direct_account_capacity(
    store: &NodeStore,
    state: &LoadedFastPayState,
    signature_hex_len: usize,
    votes: usize,
    inputs: &[postfiat_types::OwnedObjectRef],
) -> io::Result<()> {
    if state.genesis.root_account_hash.is_some() {
        let pending = fastpay_pre_state_effects_for_next_block(store, &state.ledger)?;
        let units = crate::account_block_budget::owner_and_votes(signature_hex_len, votes);
        crate::account_block_budget::check_direct_capacity(&state.genesis, &pending, units)?;
        let created = crate::account_block_budget::provisional_object_ids(&state.ledger, &pending)?;
        if inputs.iter().any(|input| created.contains(&input.id)) {
            return Err(fastpay_invalid_data(
                "FastPay input is waiting for its first certified block",
            ));
        }
    }
    Ok(())
}

fn ensure_fastpay_unanchored_count(pending: usize) -> io::Result<()> {
    if pending >= postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "FastPay unanchored-effect window is full; wait for the next certified block",
        ));
    }
    Ok(())
}

/// Call with the ordered-commit lock held so retirement cannot race signing.
fn check_fastpay_signing_height(
    store: &NodeStore,
    genesis: &Genesis,
    ledger: &LedgerState,
    height: u64,
) -> io::Result<()> {
    if genesis.validator_profile.is_none() {
        return Ok(());
    }
    let scheme = postfiat_types::root_accounts::EVERYDAY;
    let policy = fastpay_recovery_policy(ledger)?;
    if policy
        .retired_schemes
        .get(scheme.algorithm_id())
        .is_some_and(|stop| height >= *stop)
        || crate::cobalt_authority::effective_epoch(genesis, &store.read_governance()?, height)
            .map_err(fastpay_invalid_data)?
            .scheme
            != scheme
    {
        return Err(fastpay_invalid_data(
            "FastPay signing stopped at everyday suite retirement",
        ));
    }
    Ok(())
}

pub fn owned_sign_v3(
    options: NodeOptions,
    signed_order_json: &str,
    validator_id: &str,
) -> io::Result<String> {
    let signed: postfiat_types::SignedOwnedTransferOrderV3 =
        serde_json::from_str(signed_order_json).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("signed FastPay v3 transfer parse failed: {error}"),
            )
        })?;
    let vote = owned_sign_v3_typed(options, signed, validator_id)?;
    serde_json::to_string(&vote).map_err(invalid_data)
}

/// A vote has a fixed-width hex signature. The longest JSON-encoded member
/// IDs bound every quorum, regardless of which validators respond first.
fn fastpay_quorum_votes<T>(
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    vote: impl Fn(String, String) -> T,
) -> io::Result<Vec<T>> {
    let signature = "0".repeat(
        committee
            .scheme()
            .map_err(fastpay_invalid_data)?
            .signature_len()
            * 2,
    );
    let mut ids: Vec<_> = committee
        .validators
        .iter()
        .map(|v| &v.validator_id)
        .collect();
    ids.sort_by_cached_key(|id| {
        std::cmp::Reverse(serde_json::to_string(id).expect("JSON string").len())
    });
    Ok(ids
        .into_iter()
        .take(committee.quorum)
        .map(|id| vote(id.clone(), signature.clone()))
        .collect())
}

pub fn owned_sign_v3_typed(
    options: NodeOptions,
    signed: postfiat_types::SignedOwnedTransferOrderV3,
    validator_id: &str,
) -> io::Result<postfiat_types::OwnedTransferVote> {
    begin_fastpay_rpc_metrics();
    let _total = PhaseTimer::start(|p| &mut p.total_ms);
    let _load_state = PhaseTimer::start(|p| &mut p.load_state_ms);
    let store = NodeStore::new(&options.data_dir);
    let (_guard, state) = lock_and_load_fastpay_state(&store, false)?;
    drop(_load_state);
    let _verify = PhaseTimer::start(|p| &mut p.verify_ms);
    ensure_fastpay_unanchored_count(state.pending_unanchored_count)?;
    let height = state.height;
    check_fastpay_signing_height(
        &store,
        &state.genesis,
        &state.ledger,
        height.max(signed.order.recovery.recovery_closes_at_height),
    )?;
    let committee = fastpay_recovery_committee(
        &state.ledger,
        signed.order.recovery.committee_epoch,
        &signed.order.domain.registry_id,
    )?;
    check_direct_account_capacity(
        &store,
        &state,
        signed.owner_signature_hex.len(),
        committee.quorum,
        &signed.order.inputs,
    )?;
    if height < committee.valid_from_height
        || height > committee.new_orders_through_height
        || (state.ledger.everyday_key_owners.is_some()
            && signed.order.recovery.valid_from_height < committee.valid_from_height)
        || signed.order.recovery.valid_from_height > committee.new_orders_through_height
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "FastPay v3 transfer is outside the committee admission window",
        ));
    }
    let committee_epoch = committee.committee_epoch;
    let domain = fastpay_domain_for_committee_with_genesis(&state.genesis, &committee)?;
    let policy = fastpay_recovery_policy(&state.ledger)?;
    postfiat_execution::validate_owned_transfer_v3_admission_with_fee_v1(
        &state.ledger,
        &signed,
        &domain,
        committee_epoch,
        &policy,
        height,
        state.fee_v1_active,
        state
            .genesis
            .fastpay_profile_rules_at(next_block_height(height)),
    )
    .map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format_fastpay_owned_transfer_error("FastPay v3 transfer admission failed", error),
        )
    })?;
    let governance = store.read_governance()?;
    let settlement_height = next_block_height(height);
    if crate::fee_schedule_v1::active(&state.genesis, &governance, settlement_height) {
        let certificate = postfiat_types::OwnedTransferCertificateV3 {
            order: signed.order.clone(),
            owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
            owner_signature_hex: signed.owner_signature_hex.clone(),
            votes: fastpay_quorum_votes(&committee, |validator_id, signature_hex| {
                postfiat_types::OwnedTransferVote {
                    validator_id,
                    signature_hex,
                }
            })?,
        };
        postfiat_execution::FastPayFeeSchedule::resolve(&state.genesis, &governance)
            .for_vote()
            .check_transfer(&certificate, settlement_height)
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format_fastpay_owned_transfer_error(
                        "FastPay v3 transfer admission failed",
                        error,
                    ),
                )
            })?;
    }
    let signing_bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&signed.order);
    let order_digest = bytes_to_hex(&hash_bytes(
        FASTPAY_V3_TRANSFER_ORDER_HASH_DOMAIN,
        &signing_bytes,
    ));
    if order_digest != postfiat_execution::fastpay_transfer_order_digest_v3(&signed.order) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay v3 transfer order digest mismatch",
        ));
    }
    reserve_fastpay_vote_capacity(&store, &state.ledger, &signed.order.recovery.lock_id)?;
    drop(_verify);
    let _sign = PhaseTimer::start(|p| &mut p.sign_ms);
    let signature = sign_for_fastpay_committee(
        &options.data_dir,
        &committee,
        validator_id,
        &signing_bytes,
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        &serde_json::to_string(&signed.order).map_err(invalid_data)?,
    )?;
    drop(_sign);
    let _lock = PhaseTimer::start(|p| &mut p.lock_ms);
    reserve_owned_input_locks(
        &options.data_dir,
        &signed.order.inputs,
        &domain.registry_id,
        &signed.order.recovery.lock_id,
        "owned-sign-v3",
    )?;
    drop(_lock);
    cache_fastpay_signed_order_v3(&options.data_dir, &signed);
    Ok(postfiat_types::OwnedTransferVote {
        validator_id: validator_id.to_string(),
        signature_hex: bytes_to_hex(&signature),
    })
}

pub fn owned_unwrap_sign_v3(
    options: NodeOptions,
    signed_order_json: &str,
    validator_id: &str,
) -> io::Result<String> {
    let signed: postfiat_types::SignedOwnedUnwrapOrderV3 = serde_json::from_str(signed_order_json)
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("signed FastPay v3 unwrap parse failed: {error}"),
            )
        })?;
    begin_fastpay_rpc_metrics();
    let store = NodeStore::new(&options.data_dir);
    let (_guard, state) = lock_and_load_fastpay_state(&store, false)?;
    let height = state.height;
    check_fastpay_signing_height(
        &store,
        &state.genesis,
        &state.ledger,
        height.max(signed.order.recovery.recovery_closes_at_height),
    )?;
    let committee = fastpay_recovery_committee(
        &state.ledger,
        signed.order.recovery.committee_epoch,
        &signed.order.domain.registry_id,
    )?;
    check_direct_account_capacity(
        &store,
        &state,
        signed.owner_signature_hex.len(),
        committee.quorum,
        &signed.order.inputs,
    )?;
    if height < committee.valid_from_height
        || height > committee.new_orders_through_height
        || (state.ledger.everyday_key_owners.is_some()
            && signed.order.recovery.valid_from_height < committee.valid_from_height)
        || signed.order.recovery.valid_from_height > committee.new_orders_through_height
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "FastPay v3 unwrap is outside the committee admission window",
        ));
    }
    let committee_epoch = committee.committee_epoch;
    let domain = fastpay_domain_for_committee_with_genesis(&state.genesis, &committee)?;
    let policy = fastpay_recovery_policy(&state.ledger)?;
    postfiat_execution::validate_owned_unwrap_v3_admission_with_fee_v1(
        &state.ledger,
        &signed,
        &domain,
        committee_epoch,
        &policy,
        height,
        state.fee_v1_active,
        state
            .genesis
            .fastpay_profile_rules_at(next_block_height(height)),
    )
    .map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format_fastpay_owned_transfer_error("FastPay v3 unwrap admission failed", error),
        )
    })?;
    let governance = store.read_governance()?;
    let settlement_height = next_block_height(height);
    if crate::fee_schedule_v1::active(&state.genesis, &governance, settlement_height) {
        let certificate = postfiat_types::OwnedUnwrapCertificateV3 {
            order: signed.order.clone(),
            owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
            owner_signature_hex: signed.owner_signature_hex.clone(),
            votes: fastpay_quorum_votes(&committee, |validator_id, signature_hex| {
                postfiat_types::OwnedUnwrapVote {
                    validator_id,
                    signature_hex,
                }
            })?,
        };
        postfiat_execution::FastPayFeeSchedule::resolve(&state.genesis, &governance)
            .for_vote()
            .check_unwrap(&certificate, settlement_height)
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format_fastpay_owned_transfer_error(
                        "FastPay v3 unwrap admission failed",
                        error,
                    ),
                )
            })?;
    }
    let signing_bytes = postfiat_execution::owned_unwrap_v3_signing_bytes(&signed.order);
    let order_digest = bytes_to_hex(&hash_bytes(
        FASTPAY_V3_UNWRAP_ORDER_HASH_DOMAIN,
        &signing_bytes,
    ));
    if order_digest != postfiat_execution::fastpay_unwrap_order_digest_v3(&signed.order) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay v3 unwrap order digest mismatch",
        ));
    }
    reserve_fastpay_vote_capacity(&store, &state.ledger, &signed.order.recovery.lock_id)?;
    let signature = sign_for_fastpay_committee(
        &options.data_dir,
        &committee,
        validator_id,
        &signing_bytes,
        postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
        &serde_json::to_string(&signed.order).map_err(invalid_data)?,
    )?;
    reserve_owned_input_locks(
        &options.data_dir,
        &signed.order.inputs,
        &domain.registry_id,
        &signed.order.recovery.lock_id,
        "owned-unwrap-sign-v3",
    )?;
    serde_json::to_string(&postfiat_types::OwnedUnwrapVote {
        validator_id: validator_id.to_string(),
        signature_hex: bytes_to_hex(&signature),
    })
    .map_err(invalid_data)
}

/// Signs a FastPay cancel attestation for an expired owner-signed order
/// (`FastPaySignedOrderV1` JSON). The attestation is itself a lock: before
/// the signature leaves this node, the order's inputs are durably locked to
/// its reservation under the attesting committee's registry, and the request is
/// refused if any input is already locked to another order. So this
/// validator never both votes for a conflicting order and attests this
/// cancellation (see `postfiat_types::FastPayCancelAttestationV1`).
pub fn owned_cancel_attest_v3(
    options: NodeOptions,
    signed_order_json: &str,
    validator_id: &str,
) -> io::Result<String> {
    let signed: postfiat_types::FastPaySignedOrderV1 = serde_json::from_str(signed_order_json)
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("signed FastPay v3 order parse failed: {error}"),
            )
        })?;
    let attestation = owned_cancel_attest_v3_typed(options, signed, validator_id)?;
    serde_json::to_string(&attestation).map_err(invalid_data)
}

pub fn owned_cancel_attest_v3_typed(
    options: NodeOptions,
    signed: postfiat_types::FastPaySignedOrderV1,
    validator_id: &str,
) -> io::Result<postfiat_types::FastPayCancelAttestationV1> {
    begin_fastpay_rpc_metrics();
    let store = NodeStore::new(&options.data_dir);
    let (_guard, state) = lock_and_load_fastpay_state(&store, false)?;
    let height = state.height;
    // An attestation cannot be ordered at the already finalized tip. At
    // activation, an old reservation would also block the correct retry.
    let earliest = next_block_height(height).max(signed.recovery().recovery_closes_at_height);
    let permanent = store
        .read_governance()?
        .fastpay_redemption_v1_activation_height()
        .is_some_and(|h| h > 0 && earliest >= h);
    let decision_height = if permanent {
        earliest
    } else {
        height.max(signed.recovery().recovery_closes_at_height)
    };
    check_fastpay_signing_height(&store, &state.genesis, &state.ledger, decision_height)?;
    let policy = fastpay_recovery_policy(&state.ledger)?;
    let recovery = signed.recovery().clone();
    let order_committee = fastpay_recovery_committee(
        &state.ledger,
        recovery.committee_epoch,
        &signed.domain().registry_id,
    )?;
    let order_domain = fastpay_domain_for_committee_with_genesis(&state.genesis, &order_committee)?;
    postfiat_execution::validate_fastpay_cancel_attestation_request_v1(
        &state.ledger,
        &signed,
        &order_domain,
        order_committee.committee_epoch,
        &policy,
        height,
        state
            .genesis
            .fastpay_profile_rules_at(next_block_height(height)),
    )
    .map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format_fastpay_owned_transfer_error("FastPay cancel attestation refused", error),
        )
    })?;
    let (committee, lock_id) = if permanent {
        let committee =
            postfiat_execution::fastpay_redemption_cancel_committee(&state.ledger, decision_height)
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "FastPay cancellation lacks a common witness roster",
                    )
                })?;
        (
            committee,
            postfiat_execution::fastpay_cancel_reservation_id(&recovery.lock_id),
        )
    } else {
        let relevant = postfiat_execution::fastpay_cancel_relevant_committees(
            &state.ledger,
            &policy,
            decision_height,
        );
        let [committee] = relevant.as_slice() else {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "FastPay cancellation must wait until exactly one committee can certify these inputs",
            ));
        };
        (*committee, recovery.lock_id.clone())
    };
    committee.validate().map_err(fastpay_invalid_data)?;
    let domain = fastpay_domain_for_committee_with_genesis(&state.genesis, committee)?;
    let mut attestation = postfiat_types::FastPayCancelAttestationV1 {
        schema: postfiat_types::FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string(),
        domain,
        committee_epoch: committee.committee_epoch,
        lock_id,
        inputs: signed.inputs().to_vec(),
        validator_id: validator_id.to_string(),
        signature_hex: String::new(),
    };
    let signing_bytes = attestation.signing_bytes().map_err(fastpay_invalid_data)?;
    let payload_json = serde_json::to_string(&attestation).map_err(fastpay_invalid_data)?;
    reserve_fastpay_vote_capacity(&store, &state.ledger, &attestation.lock_id)?;
    let signature = sign_for_fastpay_committee(
        &options.data_dir,
        committee,
        validator_id,
        &signing_bytes,
        postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
        &payload_json,
    )?;
    // Same lock table and key as a vote: refuses if any input is locked to a
    // different order, and is durable before the signature is returned.
    reserve_owned_input_locks(
        &options.data_dir,
        &attestation.inputs,
        &attestation.domain.registry_id,
        &attestation.lock_id,
        "owned-cancel-attest-v3",
    )?;
    // Compact filings carry the original order lock. Both the SDK and the
    // active executor derive the signed reservation from it.
    attestation.lock_id = recovery.lock_id;
    attestation.signature_hex = bytes_to_hex(&signature);
    Ok(attestation)
}

fn fastpay_ack_for_fence(
    options: &NodeOptions,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    validator_id: &str,
    domain: postfiat_types::OwnedCertificateDomain,
    fence: &postfiat_types::FastPayVersionFenceV1,
) -> io::Result<postfiat_types::FastPayApplyAckV1> {
    let (order_digest, certificate_digest) = match &fence.decision {
        postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest,
            certificate_digest,
        } => (order_digest.clone(), certificate_digest.clone()),
        postfiat_types::FastPayRecoveryDecisionV1::Cancelled => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cancelled FastPay fence cannot produce an apply acknowledgement",
            ));
        }
    };
    let terminal_bytes = fence
        .state_commitment_bytes()
        .map_err(fastpay_invalid_data)?;
    let mut acknowledgement = postfiat_types::FastPayApplyAckV1 {
        schema: postfiat_types::FASTPAY_APPLY_ACK_SCHEMA_V1.to_string(),
        domain,
        committee_epoch: fence.committee_epoch,
        lock_id: fence.lock_id.clone(),
        order_digest,
        certificate_digest,
        terminal_state_digest: bytes_to_hex(&hash_bytes(
            "postfiat.fastpay.terminal-state.v1",
            &terminal_bytes,
        )),
        validator_id: validator_id.to_string(),
        signature_hex: String::new(),
    };
    let signing_bytes = postfiat_execution::fastpay_apply_ack_signing_bytes_v1(&acknowledgement)
        .map_err(|error| fastpay_invalid_data(format!("FastPay apply ack encoding: {error:?}")))?;
    acknowledgement.signature_hex = bytes_to_hex(&sign_for_fastpay_committee(
        &options.data_dir,
        committee,
        validator_id,
        &signing_bytes,
        postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
        &serde_json::to_string(&acknowledgement).map_err(invalid_data)?,
    )?);
    acknowledgement
        .validate_shape()
        .map_err(fastpay_invalid_data)?;
    Ok(acknowledgement)
}

fn check_pending_fastpay_window(
    ledger: &LedgerState,
    fence: &postfiat_types::FastPayVersionFenceV1,
    height: u64,
) -> io::Result<()> {
    if ledger.everyday_key_owners.is_none() {
        return Ok(());
    }
    let cert = fence
        .certificate
        .as_ref()
        .ok_or_else(|| fastpay_invalid_data("pending FastPay effect omitted its certificate"))?;
    postfiat_execution::check_fastpay_direct_window(ledger, cert, height, height.saturating_add(1))
        .map_err(|e| fastpay_invalid_data(format!("ineligible pending FastPay certificate: {e:?}")))
}

fn matching_confirmed_fence<'a>(
    ledger: &'a LedgerState,
    lock_id: &str,
    certificate_digest: &str,
) -> Option<&'a postfiat_types::FastPayVersionFenceV1> {
    ledger.fastpay_version_fences.iter().find(|fence| {
        fence.lock_id == lock_id
            && matches!(
                &fence.decision,
                postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
                    certificate_digest: existing,
                    ..
                } if existing == certificate_digest
            )
    })
}

fn restore_fastpay_swap_removed_inputs(
    owned_objects: &mut postfiat_types::LedgerVec<postfiat_types::OwnedObject>,
    prior_objects: &[FastPayPriorObjectV1],
) -> io::Result<()> {
    for prior in prior_objects {
        let index = usize::try_from(prior.index).map_err(invalid_data)?;
        let prior_len = owned_objects
            .len()
            .checked_add(1)
            .ok_or_else(|| fastpay_invalid_data("FastPay rollback length overflow"))?;
        if index >= prior_len
            || owned_objects
                .iter()
                .any(|object| object.id == prior.object.id)
        {
            return Err(fastpay_invalid_data(
                "FastPay rollback input position or identity mismatch",
            ));
        }
        if index == owned_objects.len() {
            owned_objects.push(prior.object.clone());
        } else {
            let swapped_tail = owned_objects[index].clone();
            owned_objects.push(swapped_tail);
            owned_objects[index] = prior.object.clone();
        }
    }
    Ok(())
}

fn rollback_fastpay_speculative_effect(
    ledger: &mut LedgerState,
    record: &FastPaySpeculativeEffectV1,
) -> io::Result<()> {
    if ledger.fastpay_version_fences.last() != Some(&record.fence) {
        return Err(fastpay_invalid_data(
            "FastPay speculative rollback is not in reverse application order",
        ));
    }
    let certificate =
        record.fence.certificate.as_ref().ok_or_else(|| {
            fastpay_invalid_data("FastPay speculative rollback omitted certificate")
        })?;
    let input_refs = certificate.inputs();
    // The journal preserves ledger-position order for inverse swap-removal;
    // certificate inputs need not have that same order.
    let expected_inputs = input_refs
        .iter()
        .map(|input| (input.id.as_str(), input.version))
        .collect::<BTreeSet<_>>();
    let prior_inputs = record
        .prior_objects
        .iter()
        .map(|prior| (prior.object.id.as_str(), prior.object.version))
        .collect::<BTreeSet<_>>();
    if record.prior_objects.len() != input_refs.len()
        || expected_inputs.len() != input_refs.len()
        || prior_inputs.len() != record.prior_objects.len()
        || prior_inputs != expected_inputs
        || record
            .prior_objects
            .windows(2)
            .any(|pair| pair[0].index >= pair[1].index)
    {
        return Err(fastpay_invalid_data(
            "FastPay speculative rollback inputs do not match certificate",
        ));
    }

    let issued = match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(c) => {
            c.order.outputs.iter().any(|o| o.asset != "PFT")
        }
        postfiat_types::FastPayCertificateV1::Unwrap(c) => c.order.asset != "PFT",
    };
    if issued && ledger.everyday_key_owners.is_some() {
        return rollback_issued_fastpay_effect(ledger, record, certificate);
    }
    if record.prior_issued_line.is_some() {
        return Err(fastpay_invalid_data(
            "unexpected issued trustline in FastPay journal",
        ));
    }
    let mut scratch = LedgerState::empty();
    scratch.fastpay_mint_version = ledger.fastpay_mint_version;
    if scratch.fastpay_mint_version.is_some() {
        // Reconstruct the live fences the mint saw before this effect was recorded.
        scratch
            .fastpay_version_fences
            .clone_from(&ledger.fastpay_version_fences);
        scratch.fastpay_version_fences.pop();
    }
    if ledger.everyday_key_owners.is_some() {
        // Invert the journal using the same account authority as the forward
        // execution. The legacy scratch ledger intentionally has no accounts.
        scratch
            .everyday_key_owners
            .clone_from(&ledger.everyday_key_owners);
        scratch.accounts.clone_from(&ledger.accounts);
    }
    scratch.owned_objects = record
        .prior_objects
        .iter()
        .map(|entry| entry.object.clone())
        .collect();
    match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(certificate) => {
            if record.prior_unwrap_account.is_some() {
                return Err(fastpay_invalid_data(
                    "FastPay transfer rollback unexpectedly contains account state",
                ));
            }
            let outcome = postfiat_execution::apply_fastpay_transfer_v3_outputs(
                &mut scratch,
                &certificate.order,
                &certificate.owner_pubkey_hex,
                false,
                true,
                None,
                // Re-derives an effect this node already accepted under the cap of
                // its height; the cap only gates admission, so the largest applies.
                postfiat_types::FastPayProfileRules::COMPACT,
            )
            .map_err(|error| {
                fastpay_invalid_data(format!("FastPay transfer rollback model: {error:?}"))
            })?;
            if ledger.owned_objects.len() < outcome.created.len()
                || !ledger
                    .owned_objects
                    .iter()
                    .rev()
                    .take(outcome.created.len())
                    .eq(outcome.created.iter().rev())
            {
                return Err(fastpay_invalid_data(
                    "FastPay transfer rollback outputs were changed or reordered",
                ));
            }
            ledger
                .owned_objects
                .truncate(ledger.owned_objects.len() - outcome.created.len());
        }
        postfiat_types::FastPayCertificateV1::Unwrap(certificate) => {
            scratch
                .accounts
                .retain(|a| a.address != certificate.order.to_address);
            if let Some(account) = &record.prior_unwrap_account {
                scratch.accounts.push(account.clone());
            }
            let outcome = postfiat_execution::apply_fastpay_unwrap_v3_outputs(
                &mut scratch,
                &certificate.order,
                &certificate.owner_pubkey_hex,
                false,
                true,
                None,
                // Re-derives an effect this node already accepted under the cap of
                // its height; the cap only gates admission, so the largest applies.
                postfiat_types::FastPayProfileRules::COMPACT,
            )
            .map_err(|error| {
                fastpay_invalid_data(format!("FastPay unwrap rollback model: {error:?}"))
            })?;
            if let Some(change) = outcome.change_object {
                if ledger.owned_objects.last() != Some(&change) {
                    return Err(fastpay_invalid_data(
                        "FastPay unwrap rollback change object was changed or reordered",
                    ));
                }
                ledger.owned_objects.pop();
            }
            let expected_account = scratch
                .account(&certificate.order.to_address)
                .ok_or_else(|| fastpay_invalid_data("FastPay unwrap rollback account missing"))?;
            if ledger.account(&certificate.order.to_address) != Some(expected_account) {
                return Err(fastpay_invalid_data(
                    "FastPay unwrap rollback account was changed after speculative apply",
                ));
            }
            match &record.prior_unwrap_account {
                Some(prior) => {
                    *ledger
                        .account_mut(&certificate.order.to_address)
                        .ok_or_else(|| fastpay_invalid_data("FastPay unwrap account missing"))? =
                        prior.clone();
                }
                None => ledger
                    .accounts
                    .retain(|account| account.address != certificate.order.to_address),
            }
        }
    }
    restore_fastpay_swap_removed_inputs(&mut ledger.owned_objects, &record.prior_objects)?;
    ledger.fastpay_version_fences.pop();
    Ok(())
}

/// Rebuild the complete prior inventory, then replay both currencies before installing it.
fn rollback_issued_fastpay_effect(
    ledger: &mut LedgerState,
    record: &FastPaySpeculativeEffectV1,
    certificate: &postfiat_types::FastPayCertificateV1,
) -> io::Result<()> {
    use postfiat_types::FastPayCertificateV1;
    let mut prior = ledger.clone();
    let created = match certificate {
        FastPayCertificateV1::Transfer(c) => {
            if record.prior_unwrap_account.is_some() || record.prior_issued_line.is_some() {
                return Err(fastpay_invalid_data(
                    "account state in issued FastPay transfer journal",
                ));
            }
            c.order.outputs.len()
        }
        FastPayCertificateV1::Unwrap(c) => {
            let order = &c.order;
            if ledger.account(&order.to_address) != record.prior_unwrap_account.as_ref() {
                return Err(fastpay_invalid_data(
                    "native account changed in issued FastPay unwrap",
                ));
            }
            let matches_line = |line: &postfiat_types::TrustLine| {
                line.account == order.to_address && line.asset_id == order.asset
            };
            if let Some(line) = &record.prior_issued_line {
                if !matches_line(line) {
                    return Err(fastpay_invalid_data(
                        "FastPay prior trustline does not match the order",
                    ));
                }
                let existing = prior
                    .trustlines
                    .iter_mut()
                    .find(|row| matches_line(row))
                    .ok_or_else(|| {
                        fastpay_invalid_data("FastPay issued recipient trustline missing")
                    })?;
                *existing = line.clone();
            } else {
                prior.trustlines.retain(|row| !matches_line(row));
            }
            let principal = record
                .prior_objects
                .iter()
                .filter(|i| i.object.asset == order.asset)
                .try_fold(0u64, |sum, i| sum.checked_add(i.object.value))
                .ok_or_else(|| fastpay_invalid_data("FastPay issued input overflow"))?;
            usize::from(principal > order.amount)
        }
    };
    let retained = prior
        .owned_objects
        .len()
        .checked_sub(created)
        .ok_or_else(|| fastpay_invalid_data("FastPay issued rollback outputs missing"))?;
    prior.owned_objects.truncate(retained);
    restore_fastpay_swap_removed_inputs(&mut prior.owned_objects, &record.prior_objects)?;
    prior.fastpay_version_fences.pop();
    let mut replay = prior.clone();
    let height = Some(
        record
            .retained_tip
            .as_ref()
            .map_or(record.fence.decided_at_height, |tip| tip.height)
            .saturating_add(1),
    );
    let result = match certificate {
        FastPayCertificateV1::Transfer(c) => postfiat_execution::apply_fastpay_transfer_v3_outputs(
            &mut replay,
            &c.order,
            &c.owner_pubkey_hex,
            false,
            true,
            height,
            // Re-derives an effect this node already accepted under the cap of
            // its height; the cap only gates admission, so the largest applies.
            postfiat_types::FastPayProfileRules::COMPACT,
        )
        .map(|_| ()),
        FastPayCertificateV1::Unwrap(c) => postfiat_execution::apply_fastpay_unwrap_v3_outputs(
            &mut replay,
            &c.order,
            &c.owner_pubkey_hex,
            false,
            true,
            height,
            // Re-derives an effect this node already accepted under the cap of
            // its height; the cap only gates admission, so the largest applies.
            postfiat_types::FastPayProfileRules::COMPACT,
        )
        .map(|_| ()),
    };
    result.map_err(|error| {
        fastpay_invalid_data(format!("FastPay issued rollback replay: {error:?}"))
    })?;
    replay.fastpay_version_fences.push(record.fence.clone());
    if replay != *ledger {
        return Err(fastpay_invalid_data(
            "FastPay issued rollback replay differs from recorded ledger",
        ));
    }
    *ledger = prior;
    Ok(())
}

/// Whether the order of `LedgerState::owned_objects` is local to this process.
///
/// A ledger-engine chain commits owned objects by identity. Each process
/// derives the order of the list for itself (sorted by identity where it
/// decoded the rows, then changed by the blocks it executed), so two processes
/// sharing one data directory hold the same objects in different orders, and
/// a position one of them wrote to the speculative journal names another
/// object in the other.
///
/// This is the test `NodeStore::read_block_ledger` and the state commitment
/// use to take the ledger and its root from the engine. `Genesis::validate`
/// accepts the engine only from block one (`Some(1)`), so a chain cannot have
/// it configured and not yet active: the engine supplies the ledger for every
/// parent, the genesis parent included.
///
/// The caller passes the genesis it already holds, so a chain without the
/// engine reads nothing more than it did before.
fn fastpay_owned_object_order_is_process_local(genesis: &Genesis) -> bool {
    genesis.ledger_engine_activation_height.is_some()
}

/// One pass over this process's list for a rollback by identity. Returns the
/// position of every created object, in the order of `created_ids`.
///
/// Refused before anything is written: an object named twice by the record,
/// a created object that is absent or present more than once, and an input
/// that is still in the ledger.
fn fastpay_identity_rollback_positions(
    owned_objects: &postfiat_types::LedgerVec<postfiat_types::OwnedObject>,
    created_ids: &[&str],
    prior_objects: &[FastPayPriorObjectV1],
) -> io::Result<Vec<usize>> {
    let mut wanted = BTreeSet::new();
    for id in created_ids
        .iter()
        .copied()
        .chain(prior_objects.iter().map(|prior| prior.object.id.as_str()))
    {
        if !wanted.insert(id) {
            return Err(fastpay_invalid_data(
                "FastPay rollback names one object more than once",
            ));
        }
    }
    let mut found = BTreeMap::<&str, Vec<usize>>::new();
    for (position, object) in owned_objects.iter().enumerate() {
        if let Some(id) = wanted.get(object.id.as_str()) {
            found.entry(*id).or_default().push(position);
        }
    }
    if prior_objects
        .iter()
        .any(|prior| found.contains_key(prior.object.id.as_str()))
    {
        return Err(fastpay_invalid_data(
            "FastPay rollback input is still in the ledger",
        ));
    }
    created_ids
        .iter()
        .map(|id| match found.get(id).map(Vec::as_slice) {
            Some([position]) => Ok(*position),
            _ => Err(fastpay_invalid_data(
                "FastPay rollback output is missing or present more than once",
            )),
        })
        .collect()
}

fn swap_remove_fastpay_positions(
    owned_objects: &mut postfiat_types::LedgerVec<postfiat_types::OwnedObject>,
    mut positions: Vec<usize>,
) {
    // Descending, so a removal never moves an object still to be removed.
    positions.sort_unstable_by(|left, right| right.cmp(left));
    for position in positions {
        owned_objects.swap_remove(position);
    }
}

/// Undo one effect on a chain where the object order is local to the process.
///
/// The positional rule runs first, on a copy, and its result is taken whenever
/// it succeeds. Only when it fails is the effect undone by identity. Returns
/// whether identity was used.
///
/// Neither rule compares the recorded prior account of an unwrap with the
/// recipient's address: the recomputation replaces whatever account the
/// record names, and the rollback then installs it as the recipient. That is
/// refused here before either rule runs.
fn rollback_fastpay_speculative_effect_in_local_order(
    ledger: &mut LedgerState,
    record: &FastPaySpeculativeEffectV1,
) -> io::Result<bool> {
    if let (Some(postfiat_types::FastPayCertificateV1::Unwrap(certificate)), Some(prior)) = (
        record.fence.certificate.as_ref(),
        record.prior_unwrap_account.as_ref(),
    ) {
        if prior.address != certificate.order.to_address {
            return Err(fastpay_invalid_data(
                "FastPay unwrap rollback account belongs to another address",
            ));
        }
    }
    let mut by_position = ledger.clone();
    if rollback_fastpay_speculative_effect(&mut by_position, record).is_ok() {
        *ledger = by_position;
        return Ok(false);
    }
    rollback_fastpay_speculative_effect_by_identity(ledger, record)?;
    Ok(true)
}

/// `rollback_fastpay_speculative_effect` with every stored position ignored:
/// the same certificate, the same recomputation of the effect, the created
/// objects found by their IDs and compared in full, the inputs put back at
/// the end of the list. Every check comes before the first write.
fn rollback_fastpay_speculative_effect_by_identity(
    ledger: &mut LedgerState,
    record: &FastPaySpeculativeEffectV1,
) -> io::Result<()> {
    if ledger.fastpay_version_fences.last() != Some(&record.fence) {
        return Err(fastpay_invalid_data(
            "FastPay speculative rollback is not in reverse application order",
        ));
    }
    let certificate =
        record.fence.certificate.as_ref().ok_or_else(|| {
            fastpay_invalid_data("FastPay speculative rollback omitted certificate")
        })?;
    let input_refs = certificate.inputs();
    let expected_inputs = input_refs
        .iter()
        .map(|input| (input.id.as_str(), input.version))
        .collect::<BTreeSet<_>>();
    let prior_inputs = record
        .prior_objects
        .iter()
        .map(|prior| (prior.object.id.as_str(), prior.object.version))
        .collect::<BTreeSet<_>>();
    if record.prior_objects.len() != input_refs.len()
        || expected_inputs.len() != input_refs.len()
        || prior_inputs.len() != record.prior_objects.len()
        || prior_inputs != expected_inputs
    {
        return Err(fastpay_invalid_data(
            "FastPay speculative rollback inputs do not match certificate",
        ));
    }

    let issued = match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(c) => {
            c.order.outputs.iter().any(|o| o.asset != "PFT")
        }
        postfiat_types::FastPayCertificateV1::Unwrap(c) => c.order.asset != "PFT",
    };
    if issued && ledger.everyday_key_owners.is_some() {
        return rollback_issued_fastpay_effect_by_identity(ledger, record, certificate);
    }
    if record.prior_issued_line.is_some() {
        return Err(fastpay_invalid_data(
            "unexpected issued trustline in FastPay journal",
        ));
    }
    let mut scratch = LedgerState::empty();
    scratch.fastpay_mint_version = ledger.fastpay_mint_version;
    if scratch.fastpay_mint_version.is_some() {
        scratch
            .fastpay_version_fences
            .clone_from(&ledger.fastpay_version_fences);
        scratch.fastpay_version_fences.pop();
    }
    if ledger.everyday_key_owners.is_some() {
        scratch
            .everyday_key_owners
            .clone_from(&ledger.everyday_key_owners);
        scratch.accounts.clone_from(&ledger.accounts);
    }
    scratch.owned_objects = record
        .prior_objects
        .iter()
        .map(|entry| entry.object.clone())
        .collect();
    let created = match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(certificate) => {
            if record.prior_unwrap_account.is_some() {
                return Err(fastpay_invalid_data(
                    "FastPay transfer rollback unexpectedly contains account state",
                ));
            }
            postfiat_execution::apply_fastpay_transfer_v3_outputs(
                &mut scratch,
                &certificate.order,
                &certificate.owner_pubkey_hex,
                false,
                true,
                None,
                postfiat_types::FastPayProfileRules::COMPACT,
            )
            .map_err(|error| {
                fastpay_invalid_data(format!("FastPay transfer rollback model: {error:?}"))
            })?
            .created
        }
        postfiat_types::FastPayCertificateV1::Unwrap(certificate) => {
            scratch
                .accounts
                .retain(|a| a.address != certificate.order.to_address);
            if let Some(account) = &record.prior_unwrap_account {
                scratch.accounts.push(account.clone());
            }
            let outcome = postfiat_execution::apply_fastpay_unwrap_v3_outputs(
                &mut scratch,
                &certificate.order,
                &certificate.owner_pubkey_hex,
                false,
                true,
                None,
                postfiat_types::FastPayProfileRules::COMPACT,
            )
            .map_err(|error| {
                fastpay_invalid_data(format!("FastPay unwrap rollback model: {error:?}"))
            })?;
            let expected_account = scratch
                .account(&certificate.order.to_address)
                .ok_or_else(|| fastpay_invalid_data("FastPay unwrap rollback account missing"))?;
            if ledger.account(&certificate.order.to_address) != Some(expected_account) {
                return Err(fastpay_invalid_data(
                    "FastPay unwrap rollback account was changed after speculative apply",
                ));
            }
            outcome.change_object.into_iter().collect()
        }
    };
    let created_ids = created
        .iter()
        .map(|object| object.id.as_str())
        .collect::<Vec<_>>();
    let positions = fastpay_identity_rollback_positions(
        &ledger.owned_objects,
        &created_ids,
        &record.prior_objects,
    )?;
    if positions
        .iter()
        .zip(&created)
        .any(|(position, expected)| ledger.owned_objects[*position] != *expected)
    {
        return Err(fastpay_invalid_data("FastPay rollback output was changed"));
    }

    // Every check passed; nothing below can fail.
    swap_remove_fastpay_positions(&mut ledger.owned_objects, positions);
    if let postfiat_types::FastPayCertificateV1::Unwrap(certificate) = certificate {
        // The account is present: it was compared with the recomputed one above.
        match &record.prior_unwrap_account {
            Some(prior) => {
                if let Some(account) = ledger.account_mut(&certificate.order.to_address) {
                    *account = prior.clone();
                }
            }
            None => ledger
                .accounts
                .retain(|account| account.address != certificate.order.to_address),
        }
    }
    for prior in &record.prior_objects {
        ledger.owned_objects.push(prior.object.clone());
    }
    ledger.fastpay_version_fences.pop();
    Ok(())
}

fn same_owned_objects(left: &LedgerState, right: &LedgerState) -> bool {
    fn sorted(ledger: &LedgerState) -> Vec<&postfiat_types::OwnedObject> {
        let mut objects = ledger.owned_objects.iter().collect::<Vec<_>>();
        objects.sort_by(|a, b| a.id.cmp(&b.id));
        objects
    }
    left.owned_objects.len() == right.owned_objects.len() && sorted(left) == sorted(right)
}

/// `rollback_issued_fastpay_effect` with every stored position ignored. The
/// created objects are found by the IDs the certificate derives, the inputs
/// go back at the end of the list, and the replay of the certificate on the
/// result must give the recorded ledger: the same owned objects, each exactly
/// once and equal in full, and every other field equal.
fn rollback_issued_fastpay_effect_by_identity(
    ledger: &mut LedgerState,
    record: &FastPaySpeculativeEffectV1,
    certificate: &postfiat_types::FastPayCertificateV1,
) -> io::Result<()> {
    use postfiat_types::FastPayCertificateV1;
    let mut prior = ledger.clone();
    let created = match certificate {
        FastPayCertificateV1::Transfer(c) => {
            if record.prior_unwrap_account.is_some() || record.prior_issued_line.is_some() {
                return Err(fastpay_invalid_data(
                    "account state in issued FastPay transfer journal",
                ));
            }
            c.order.outputs.len()
        }
        FastPayCertificateV1::Unwrap(c) => {
            let order = &c.order;
            if ledger.account(&order.to_address) != record.prior_unwrap_account.as_ref() {
                return Err(fastpay_invalid_data(
                    "native account changed in issued FastPay unwrap",
                ));
            }
            let matches_line = |line: &postfiat_types::TrustLine| {
                line.account == order.to_address && line.asset_id == order.asset
            };
            if let Some(line) = &record.prior_issued_line {
                if !matches_line(line) {
                    return Err(fastpay_invalid_data(
                        "FastPay prior trustline does not match the order",
                    ));
                }
                let existing = prior
                    .trustlines
                    .iter_mut()
                    .find(|row| matches_line(row))
                    .ok_or_else(|| {
                        fastpay_invalid_data("FastPay issued recipient trustline missing")
                    })?;
                *existing = line.clone();
            } else {
                prior.trustlines.retain(|row| !matches_line(row));
            }
            let principal = record
                .prior_objects
                .iter()
                .filter(|i| i.object.asset == order.asset)
                .try_fold(0u64, |sum, i| sum.checked_add(i.object.value))
                .ok_or_else(|| fastpay_invalid_data("FastPay issued input overflow"))?;
            usize::from(principal > order.amount)
        }
    };
    let ids = postfiat_execution::account_fastpay_certificate_outputs(ledger, certificate)
        .map_err(|error| {
            fastpay_invalid_data(format!("FastPay issued rollback outputs: {error:?}"))
        })?;
    if ids.len() < created {
        return Err(fastpay_invalid_data(
            "FastPay issued rollback outputs missing",
        ));
    }
    let created_ids = ids
        .iter()
        .take(created)
        .map(String::as_str)
        .collect::<Vec<_>>();
    let positions = fastpay_identity_rollback_positions(
        &prior.owned_objects,
        &created_ids,
        &record.prior_objects,
    )?;
    swap_remove_fastpay_positions(&mut prior.owned_objects, positions);
    for input in &record.prior_objects {
        prior.owned_objects.push(input.object.clone());
    }
    prior.fastpay_version_fences.pop();
    let mut replay = prior.clone();
    let height = Some(
        record
            .retained_tip
            .as_ref()
            .map_or(record.fence.decided_at_height, |tip| tip.height)
            .saturating_add(1),
    );
    let result = match certificate {
        FastPayCertificateV1::Transfer(c) => postfiat_execution::apply_fastpay_transfer_v3_outputs(
            &mut replay,
            &c.order,
            &c.owner_pubkey_hex,
            false,
            true,
            height,
            postfiat_types::FastPayProfileRules::COMPACT,
        )
        .map(|_| ()),
        FastPayCertificateV1::Unwrap(c) => postfiat_execution::apply_fastpay_unwrap_v3_outputs(
            &mut replay,
            &c.order,
            &c.owner_pubkey_hex,
            false,
            true,
            height,
            postfiat_types::FastPayProfileRules::COMPACT,
        )
        .map(|_| ()),
    };
    result.map_err(|error| {
        fastpay_invalid_data(format!("FastPay issued rollback replay: {error:?}"))
    })?;
    replay.fastpay_version_fences.push(record.fence.clone());
    if !same_owned_objects(&replay, ledger) {
        return Err(fastpay_invalid_data(
            "FastPay issued rollback replay differs from recorded ledger",
        ));
    }
    // The owned objects are equal as a set; every other field is compared exactly.
    replay.owned_objects = ledger.owned_objects.clone();
    if replay != *ledger {
        return Err(fastpay_invalid_data(
            "FastPay issued rollback replay differs from recorded ledger",
        ));
    }
    *ledger = prior;
    Ok(())
}

/// After the whole unanchored suffix is undone, the account of every unwrap
/// recipient is the committed parent's again, or absent as it is there, and
/// no account was added or lost.
fn require_committed_parent_accounts(
    ledger: &LedgerState,
    parent: &LedgerState,
    recipients: &BTreeSet<&str>,
) -> io::Result<()> {
    if ledger.accounts.len() == parent.accounts.len()
        && recipients
            .iter()
            .all(|address| ledger.account(address) == parent.account(address))
    {
        return Ok(());
    }
    Err(fastpay_invalid_data(
        "FastPay rollback does not restore the committed parent's recipient account",
    ))
}

/// After the whole unanchored suffix is undone, the trustline of every issued
/// unwrap's recipient and asset is the committed parent's again, or absent as
/// it is there.
fn require_committed_parent_trustlines(
    ledger: &LedgerState,
    parent: &LedgerState,
    lines: &BTreeSet<(&str, &str)>,
) -> io::Result<()> {
    if lines.iter().all(|(account, asset)| {
        ledger.trustline_for_account_asset(account, asset)
            == parent.trustline_for_account_asset(account, asset)
    }) {
        return Ok(());
    }
    Err(fastpay_invalid_data(
        "FastPay rollback does not restore the committed parent's recipient trustline",
    ))
}

/// After the whole unanchored suffix is undone, what is left is the committed
/// parent. Its owned objects authenticate, in full, every input the journal
/// put back, and show an object that is missing or was added.
fn require_committed_parent_owned_objects(
    ledger: &LedgerState,
    parent: &LedgerState,
) -> io::Result<()> {
    if same_owned_objects(ledger, parent) {
        return Ok(());
    }
    Err(fastpay_invalid_data(
        "FastPay rollback does not restore the committed parent's owned objects",
    ))
}

/// The committed prefix must still protect exactly the same spent versions,
/// including the mint floor left by pruned fences, and retain the exact same
/// recovery reveals. `fastpay_recovery_policy` and `fastpay_recovery_committees`
/// are intentionally excluded because `policy_cutover::project` may already have
/// projected pending governance cutovers onto `ledger` before block proposal
/// rolls back the speculative suffix, and speculative FastPay effects never
/// mutate policy or committee records.
fn require_committed_parent_fastpay(ledger: &LedgerState, parent: &LedgerState) -> io::Result<()> {
    // Match each full fence exactly once. Consuming the entries also rejects
    // duplicate lock IDs on either side, even if the lengths agree.
    let mut fences = parent
        .fastpay_version_fences
        .iter()
        .map(|fence| (fence.lock_id.as_str(), fence))
        .collect::<BTreeMap<_, _>>();
    if fences.len() != parent.fastpay_version_fences.len()
        || fences.len() != ledger.fastpay_version_fences.len()
        || ledger
            .fastpay_version_fences
            .iter()
            .any(|fence| fences.remove(fence.lock_id.as_str()) != Some(fence))
        || ledger.fastpay_mint_version != parent.fastpay_mint_version
        || ledger.fastpay_recovery_reveals != parent.fastpay_recovery_reveals
    {
        return Err(fastpay_invalid_data(
            "FastPay rollback does not restore the committed parent's FastPay state",
        ));
    }
    Ok(())
}

pub(super) fn rollback_unanchored_fastpay_effects_for_certified_block(
    store: &NodeStore,
    genesis: &Genesis,
    ledger: &mut LedgerState,
    local_unanchored: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<()> {
    rollback_unanchored_fastpay_effects_for_certified_block_at_tip(
        store,
        genesis,
        ledger,
        local_unanchored,
        None,
    )
}

pub(super) fn rollback_unanchored_fastpay_effects_for_certified_block_at_tip(
    store: &NodeStore,
    genesis: &Genesis,
    ledger: &mut LedgerState,
    local_unanchored: &[postfiat_types::FastPayVersionFenceV1],
    snapshot_tip_height: Option<u64>,
) -> io::Result<()> {
    rollback_unanchored_fastpay_effects_with_order_rule_at_tip(
        store,
        ledger,
        local_unanchored,
        fastpay_owned_object_order_is_process_local(genesis),
        snapshot_tip_height,
    )
}

/// `order_is_process_local` is the chain's rule. A caller that only a chain
/// without the ledger engine reaches passes `false` and gets the positional
/// rule alone, as before; tests pass `false` to show what that rule does with
/// another process's journal.
pub(super) fn rollback_unanchored_fastpay_effects_with_order_rule(
    store: &NodeStore,
    ledger: &mut LedgerState,
    local_unanchored: &[postfiat_types::FastPayVersionFenceV1],
    order_is_process_local: bool,
) -> io::Result<()> {
    rollback_unanchored_fastpay_effects_with_order_rule_at_tip(
        store,
        ledger,
        local_unanchored,
        order_is_process_local,
        None,
    )
}

pub(super) fn rollback_unanchored_fastpay_effects_with_order_rule_at_tip(
    store: &NodeStore,
    ledger: &mut LedgerState,
    local_unanchored: &[postfiat_types::FastPayVersionFenceV1],
    order_is_process_local: bool,
    snapshot_tip_height: Option<u64>,
) -> io::Result<()> {
    if local_unanchored.is_empty() {
        return Ok(());
    }
    let journal = read_fastpay_speculative_journal(store.data_dir())?;
    let local_locks = local_unanchored
        .iter()
        .map(|fence| fence.lock_id.as_str())
        .collect::<BTreeSet<_>>();
    let mut records = ledger
        .fastpay_version_fences
        .iter()
        .rev()
        .filter(|fence| local_locks.contains(fence.lock_id.as_str()))
        .map(|fence| {
            journal
                .effects
                .iter()
                .find(|record| record.fence == *fence)
                .cloned()
                .ok_or_else(|| {
                    fastpay_invalid_data(
                        "certified FastPay rollback is missing its durable inverse journal",
                    )
                })
        })
        .collect::<io::Result<Vec<_>>>()?;
    if records.len() != local_unanchored.len() {
        return Err(fastpay_invalid_data(
            "certified FastPay rollback did not resolve every unanchored effect",
        ));
    }
    if !order_is_process_local {
        for record in records.drain(..) {
            rollback_fastpay_speculative_effect(ledger, &record)?;
        }
        invalidate_fastpay_ledger_cache(store.data_dir());
        return Ok(());
    }
    // On a ledger-engine chain the whole suffix is undone on a copy. What is
    // left is the committed parent, which the engine holds: the copy replaces
    // the caller's ledger only when its owned objects are the parent's, each
    // equal in full, and every unwrap recipient's account and issued
    // trustline and the complete FastPay state are the parent's.
    // An error leaves the caller's ledger and its fences as they were.
    let mut undone = ledger.clone();
    let check = (|| -> io::Result<()> {
        for record in &records {
            rollback_fastpay_speculative_effect_in_local_order(&mut undone, record)?;
        }
        let recipients = records
            .iter()
            .filter_map(|record| match record.fence.certificate.as_ref() {
                Some(postfiat_types::FastPayCertificateV1::Unwrap(certificate)) => {
                    Some(certificate.order.to_address.as_str())
                }
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let lines = records
            .iter()
            .filter_map(|record| match record.fence.certificate.as_ref() {
                Some(postfiat_types::FastPayCertificateV1::Unwrap(certificate))
                    if certificate.order.asset != "PFT" =>
                {
                    Some((
                        certificate.order.to_address.as_str(),
                        certificate.order.asset.as_str(),
                    ))
                }
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let parent = store.read_block_ledger()?;
        require_committed_parent_owned_objects(&undone, &parent)?;
        require_committed_parent_accounts(&undone, &parent, &recipients)?;
        require_committed_parent_trustlines(&undone, &parent, &lines)?;
        require_committed_parent_fastpay(&undone, &parent)
    })();
    if let Err(error) = check {
        // Prefer the caller's preserved snapshot tip height when available so
        // an omitted certificate reapplied at the newer tip (which replaces
        // its journal binding or changes inverse balance expectations) still
        // classifies as a concurrent tip advance. Fall back to the journal
        // record bindings for callers that did not thread a snapshot height.
        let record_height = records
            .iter()
            .map(|record| {
                record
                    .retained_tip
                    .as_ref()
                    .map_or(record.fence.decided_at_height, |tip| tip.height)
            })
            .max()
            .unwrap_or(0);
        let baseline_height = snapshot_tip_height.unwrap_or(record_height);
        if store.read_chain_tip()?.height > baseline_height {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "finalized tip advanced while checking FastPay rollback",
            ));
        }
        return Err(error);
    }
    *ledger = undone;
    invalidate_fastpay_ledger_cache(store.data_dir());
    Ok(())
}

fn fastpay_apply_outcome(
    options: &NodeOptions,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    validator_id: &str,
    signer: bool,
    domain: postfiat_types::OwnedCertificateDomain,
    fence: &postfiat_types::FastPayVersionFenceV1,
) -> io::Result<FastPayApplyOutcomeV3> {
    if signer {
        let acknowledgement =
            fastpay_ack_for_fence(options, committee, validator_id, domain, fence)?;
        return Ok(FastPayApplyOutcomeV3::Ack(acknowledgement));
    }
    let postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
        certificate_digest, ..
    } = &fence.decision
    else {
        return Err(fastpay_invalid_data(
            "cancelled FastPay fence cannot be held as an effect",
        ));
    };
    Ok(FastPayApplyOutcomeV3::Held {
        validator_id: validator_id.to_string(),
        lock_id: fence.lock_id.clone(),
        certificate_digest: certificate_digest.clone(),
    })
}

pub fn owned_apply_v3(
    options: NodeOptions,
    cert_json: &str,
    validator_id: &str,
) -> io::Result<String> {
    let certificate: postfiat_types::OwnedTransferCertificateV3 = serde_json::from_str(cert_json)
        .map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("FastPay v3 transfer certificate parse failed: {error}"),
        )
    })?;
    owned_apply_v3_typed(options, certificate, validator_id)?.to_json_string()
}

pub fn owned_apply_v3_fast_typed(
    options: NodeOptions,
    lock_id: &str,
    votes: Vec<postfiat_types::OwnedTransferVote>,
    validator_id: &str,
) -> io::Result<FastPayApplyOutcomeV3> {
    let Some(signed) = lookup_cached_fastpay_signed_order_v3(&options.data_dir, lock_id) else {
        begin_fastpay_rpc_metrics();
        update_fastpay_rpc_metrics(|m| {
            m.order_lru_hit = Some(false);
        });
        return Err(io::Error::new(io::ErrorKind::NotFound, "OrderNotCached"));
    };
    let certificate = postfiat_types::OwnedTransferCertificateV3 {
        order: signed.order,
        owner_pubkey_hex: signed.owner_pubkey_hex,
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    };
    let outcome = owned_apply_v3_typed(options, certificate, validator_id)?;
    update_fastpay_rpc_metrics(|m| {
        m.order_lru_hit = Some(true);
    });
    Ok(outcome)
}

pub(super) struct LocalApply<R, E> {
    pub response: R,
    pub effect: Option<E>,
    pub quorum: usize,
    pub validator_count: usize,
}

pub fn owned_apply_v3_typed(
    options: NodeOptions,
    certificate: postfiat_types::OwnedTransferCertificateV3,
    validator_id: &str,
) -> io::Result<FastPayApplyOutcomeV3> {
    Ok(owned_apply_v3_with_result(options, certificate, validator_id)?.response)
}

pub(super) fn owned_apply_v3_with_result(
    options: NodeOptions,
    certificate: postfiat_types::OwnedTransferCertificateV3,
    validator_id: &str,
) -> io::Result<LocalApply<FastPayApplyOutcomeV3, postfiat_execution::OwnedTransferOutcome>> {
    owned_apply_at_parent(options, certificate, validator_id, None)
}

fn owned_apply_at_parent(
    options: NodeOptions,
    certificate: postfiat_types::OwnedTransferCertificateV3,
    validator_id: &str,
    expected_parent: Option<&str>,
) -> io::Result<LocalApply<FastPayApplyOutcomeV3, postfiat_execution::OwnedTransferOutcome>> {
    begin_fastpay_rpc_metrics();
    let _total = PhaseTimer::start(|p| &mut p.total_ms);
    let certificate_digest = postfiat_execution::fastpay_transfer_certificate_digest_v3(
        &certificate,
    )
    .map_err(|error| fastpay_invalid_data(format!("FastPay v3 certificate digest: {error:?}")))?;
    let _load_state = PhaseTimer::start(|p| &mut p.load_state_ms);
    let store = NodeStore::new(&options.data_dir);
    let (_guard, state) = lock_and_load_fastpay_state(&store, true)?;
    if let Some(parent) = expected_parent {
        if peer_parent(&store, &state.genesis)? != parent {
            return Err(fastpay_invalid_data("FastPay parent changed"));
        }
    }
    drop(_load_state);
    let _verify = PhaseTimer::start(|p| &mut p.verify_ms);
    let height = state.height;
    check_fastpay_signing_height(&store, &state.genesis, &state.ledger, height)?;
    let committee = fastpay_recovery_committee(
        &state.ledger,
        certificate.order.recovery.committee_epoch,
        &certificate.order.domain.registry_id,
    )?;
    if state.ledger.everyday_key_owners.is_some()
        && !(committee.valid_from_height..=committee.new_orders_through_height)
            .contains(&certificate.order.recovery.valid_from_height)
    {
        return Err(fastpay_invalid_data(
            "order start outside the recorded committee window",
        ));
    }
    let signer = fastpay_local_signer_eligible(&options.data_dir, &committee, validator_id)?;
    // Eligibility already matched the committee key to the active roster
    // under the ordered-commit guard. The signer still checks the actual key
    // and signature when constructing the acknowledgement.
    if signer && !fastpay_hot_path_enabled() {
        local_fastpay_signer_public_key(&options.data_dir, &committee, validator_id)?;
    }
    let domain = fastpay_domain_for_committee_with_genesis(&state.genesis, &committee)?;
    let policy = fastpay_recovery_policy(&state.ledger)?;
    let (response, effect) = if let Some(existing) = matching_confirmed_fence(
        &state.ledger,
        &certificate.order.recovery.lock_id,
        &certificate_digest,
    ) {
        if state.ledger.everyday_key_owners.is_some()
            && check_pending_fastpay_window(&state.ledger, existing, height).is_err()
            && certified_fastpay_fence(&store, &state.ledger, &existing.lock_id)?.is_none()
        {
            return Err(fastpay_invalid_data(
                "unanchored FastPay certificate is no longer eligible",
            ));
        }
        drop(_verify);
        let _sign = PhaseTimer::start(|p| &mut p.sign_ms);
        let response =
            fastpay_apply_outcome(&options, &committee, validator_id, signer, domain, existing)?;
        drop(_sign);
        if let Some(cache_key) = state.cache_key {
            store_cached_fastpay_state(CachedFastPayState {
                key: cache_key,
                ledger: state.ledger,
                genesis: state.genesis,
                pending_unanchored_count: state.pending_unanchored_count,
                fee_v1_active: state.fee_v1_active,
            });
        }
        (response, None)
    } else {
        ensure_fastpay_unanchored_count(state.pending_unanchored_count)?;
        check_direct_account_capacity(
            &store,
            &state,
            certificate.owner_signature_hex.len(),
            certificate.votes.len(),
            &certificate.order.inputs,
        )?;
        let validator_pks = committee.validator_public_keys();
        let rules = crate::block_replay_wallet::FastPayFenceRules::at(
            &state.genesis,
            &store.read_governance()?,
            next_block_height(height),
        );
        let context = postfiat_execution::FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &domain,
            committee_epoch: committee.committee_epoch,
            policy: &policy,
            quorum: committee.quorum,
            strict_votes: rules
                .strict_votes_for_direct_apply(certificate.order.recovery.expires_at_height),
            profile_rules: rules.profile,
        };
        let mut next_ledger = std::sync::Arc::unwrap_or_clone(state.ledger);
        let prior_objects_opt =
            prior_objects_for_fastpay_inputs(&next_ledger, &certificate.order.inputs).ok();
        rules
            .fees
            .check_transfer(&certificate, rules.anchor_height)
            .map_err(|error| fastpay_invalid_data(format!("FastPay fee: {error:?}")))?;
        let effect = postfiat_execution::apply_owned_transfer_certificate_v3_with_fee_v1(
            &mut next_ledger,
            &certificate,
            context,
            height,
            state.fee_v1_active,
        )
        .map_err(|error| {
            io::Error::other(format_fastpay_owned_transfer_error(
                "FastPay v3 transfer apply failed",
                error,
            ))
        })?;
        let prior_objects = prior_objects_opt
            .ok_or_else(|| fastpay_invalid_data("FastPay speculative input is absent"))?;
        let fence = next_ledger
            .fastpay_version_fences
            .last()
            .cloned()
            .ok_or_else(|| fastpay_invalid_data("FastPay v3 transfer apply omitted its fence"))?;
        // Construct and verify the response before any durable writes.
        drop(_verify);
        let _sign = PhaseTimer::start(|p| &mut p.sign_ms);
        let response =
            fastpay_apply_outcome(&options, &committee, validator_id, signer, domain, &fence)?;
        drop(_sign);
        let _journal = PhaseTimer::start(|p| &mut p.journal_ms);

        let new_journal_hash = retain_fastpay_speculative_effect(
            &store,
            &next_ledger,
            FastPaySpeculativeEffectV1 {
                fence: fence.clone(),
                prior_objects,
                prior_unwrap_account: None,
                prior_issued_line: None,
                retained_tip: None,
            },
            state.cache_key.as_ref(),
        )?;
        if state.cache_key.is_none() && !store.transactional_storage_active()? {
            store.write_ledger(&next_ledger)?;
        } else if let Some(mut cache_key) = state.cache_key {
            cache_key.journal_bytes_hash = new_journal_hash;
            store_cached_fastpay_state(CachedFastPayState {
                key: cache_key,
                ledger: std::sync::Arc::new(next_ledger),
                genesis: state.genesis,
                pending_unanchored_count: state.pending_unanchored_count.saturating_add(1),
                fee_v1_active: state.fee_v1_active,
            });
        }
        (response, Some(effect))
    };
    Ok(LocalApply {
        response,
        effect,
        quorum: committee.quorum,
        validator_count: committee.validators.len(),
    })
}

pub fn owned_unwrap_apply_v3(
    options: NodeOptions,
    cert_json: &str,
    validator_id: &str,
) -> io::Result<String> {
    let certificate: postfiat_types::OwnedUnwrapCertificateV3 = serde_json::from_str(cert_json)
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("FastPay v3 unwrap certificate parse failed: {error}"),
            )
        })?;
    Ok(owned_unwrap_apply_v3_with_result(options, certificate, validator_id)?.response)
}

pub(super) fn owned_unwrap_apply_v3_with_result(
    options: NodeOptions,
    certificate: postfiat_types::OwnedUnwrapCertificateV3,
    validator_id: &str,
) -> io::Result<LocalApply<String, postfiat_execution::OwnedUnwrapOutcome>> {
    owned_unwrap_apply_at_parent(options, certificate, validator_id, None)
}

fn owned_unwrap_apply_at_parent(
    options: NodeOptions,
    certificate: postfiat_types::OwnedUnwrapCertificateV3,
    validator_id: &str,
    expected_parent: Option<&str>,
) -> io::Result<LocalApply<String, postfiat_execution::OwnedUnwrapOutcome>> {
    let certificate_digest = postfiat_execution::fastpay_unwrap_certificate_digest_v3(&certificate)
        .map_err(|error| {
            fastpay_invalid_data(format!("FastPay v3 certificate digest: {error:?}"))
        })?;
    begin_fastpay_rpc_metrics();
    let store = NodeStore::new(&options.data_dir);
    let (_guard, state) = lock_and_load_fastpay_state(&store, true)?;
    if let Some(parent) = expected_parent {
        if peer_parent(&store, &state.genesis)? != parent {
            return Err(fastpay_invalid_data("FastPay parent changed"));
        }
    }
    let height = state.height;
    check_fastpay_signing_height(&store, &state.genesis, &state.ledger, height)?;
    let committee = fastpay_recovery_committee(
        &state.ledger,
        certificate.order.recovery.committee_epoch,
        &certificate.order.domain.registry_id,
    )?;
    if state.ledger.everyday_key_owners.is_some()
        && !(committee.valid_from_height..=committee.new_orders_through_height)
            .contains(&certificate.order.recovery.valid_from_height)
    {
        return Err(fastpay_invalid_data(
            "order start outside the recorded committee window",
        ));
    }
    let signer = fastpay_local_signer_eligible(&options.data_dir, &committee, validator_id)?;
    if signer {
        local_fastpay_signer_public_key(&options.data_dir, &committee, validator_id)?;
    }
    let domain = fastpay_domain_for_committee_with_genesis(&state.genesis, &committee)?;
    let policy = fastpay_recovery_policy(&state.ledger)?;
    let (response, effect) = if let Some(existing) = matching_confirmed_fence(
        &state.ledger,
        &certificate.order.recovery.lock_id,
        &certificate_digest,
    ) {
        if state.ledger.everyday_key_owners.is_some()
            && check_pending_fastpay_window(&state.ledger, existing, height).is_err()
            && certified_fastpay_fence(&store, &state.ledger, &existing.lock_id)?.is_none()
        {
            return Err(fastpay_invalid_data(
                "unanchored FastPay certificate is no longer eligible",
            ));
        }
        let response =
            fastpay_apply_response(&options, &committee, validator_id, signer, domain, existing)?;
        if let Some(cache_key) = state.cache_key {
            store_cached_fastpay_state(CachedFastPayState {
                key: cache_key,
                ledger: state.ledger,
                genesis: state.genesis,
                pending_unanchored_count: state.pending_unanchored_count,
                fee_v1_active: state.fee_v1_active,
            });
        }
        (response, None)
    } else {
        ensure_fastpay_unanchored_count(state.pending_unanchored_count)?;
        check_direct_account_capacity(
            &store,
            &state,
            certificate.owner_signature_hex.len(),
            certificate.votes.len(),
            &certificate.order.inputs,
        )?;
        let validator_pks = committee.validator_public_keys();
        let rules = crate::block_replay_wallet::FastPayFenceRules::at(
            &state.genesis,
            &store.read_governance()?,
            next_block_height(height),
        );
        let context = postfiat_execution::FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &domain,
            committee_epoch: committee.committee_epoch,
            policy: &policy,
            quorum: committee.quorum,
            strict_votes: rules
                .strict_votes_for_direct_apply(certificate.order.recovery.expires_at_height),
            profile_rules: rules.profile,
        };
        let mut next_ledger = std::sync::Arc::unwrap_or_clone(state.ledger);
        let prior_objects_opt =
            prior_objects_for_fastpay_inputs(&next_ledger, &certificate.order.inputs).ok();
        let prior_unwrap_account = next_ledger.account(&certificate.order.to_address).cloned();
        let prior_issued_line = next_ledger
            .trustline_for_account_asset(&certificate.order.to_address, &certificate.order.asset)
            .cloned();
        rules
            .fees
            .check_unwrap(&certificate, rules.anchor_height)
            .map_err(|error| fastpay_invalid_data(format!("FastPay fee: {error:?}")))?;
        let effect = postfiat_execution::apply_owned_unwrap_certificate_v3_with_fee_v1(
            &mut next_ledger,
            &certificate,
            context,
            height,
            state.fee_v1_active,
        )
        .map_err(|error| {
            io::Error::other(format_fastpay_owned_transfer_error(
                "FastPay v3 unwrap apply failed",
                error,
            ))
        })?;
        let prior_objects = prior_objects_opt
            .ok_or_else(|| fastpay_invalid_data("FastPay speculative input is absent"))?;
        let fence = next_ledger
            .fastpay_version_fences
            .last()
            .cloned()
            .ok_or_else(|| fastpay_invalid_data("FastPay v3 unwrap apply omitted its fence"))?;
        // Construct and verify the response before any durable writes.
        let response =
            fastpay_apply_response(&options, &committee, validator_id, signer, domain, &fence)?;
        let new_journal_hash = retain_fastpay_speculative_effect(
            &store,
            &next_ledger,
            FastPaySpeculativeEffectV1 {
                fence: fence.clone(),
                prior_objects,
                prior_unwrap_account,
                prior_issued_line,
                retained_tip: None,
            },
            state.cache_key.as_ref(),
        )?;
        if state.cache_key.is_none() && !store.transactional_storage_active()? {
            store.write_ledger(&next_ledger)?;
        } else if let Some(mut cache_key) = state.cache_key {
            cache_key.journal_bytes_hash = new_journal_hash;
            store_cached_fastpay_state(CachedFastPayState {
                key: cache_key,
                ledger: std::sync::Arc::new(next_ledger),
                genesis: state.genesis,
                pending_unanchored_count: state.pending_unanchored_count.saturating_add(1),
                fee_v1_active: state.fee_v1_active,
            });
        }
        (response, Some(effect))
    };
    Ok(LocalApply {
        response,
        effect,
        quorum: committee.quorum,
        validator_count: committee.validators.len(),
    })
}

fn peer_parent(store: &NodeStore, genesis: &Genesis) -> io::Result<String> {
    match store.read_chain_tip() {
        Ok(tip) => Ok(tip.block_hash),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Ok(read_chain_tip_or_reconstruct_for_genesis_read_only(store, genesis)?.block_hash)
        }
        Err(e) => Err(e),
    }
}

/// Pending certificates in local apply order, including durable speculative
/// effects. Do not keep a commit lock across a network operation.
pub fn pending_fastpay_for_peers(
    dir: &Path,
) -> io::Result<(String, Vec<postfiat_types::FastPayVersionFenceV1>)> {
    let store = NodeStore::try_new(dir)?;
    let (_guard, state) = lock_and_load_fastpay_state(&store, false)?;
    let parent = peer_parent(&store, &state.genesis)?;
    let mut pending = fastpay_pre_state_effects_for_next_block(&store, &state.ledger)?
        .into_iter()
        .map(|f| (f.lock_id.clone(), f))
        .collect::<BTreeMap<_, _>>();
    let ordered = state
        .ledger
        .fastpay_version_fences
        .iter()
        .filter_map(|f| pending.remove(&f.lock_id))
        .collect();
    Ok((parent, ordered))
}

/// Direct application still checks the order, committee, signatures and
/// inputs. Check the inventory parent again under the same commit lock.
pub fn apply_fastpay_from_peer(
    dir: &Path,
    validator: &str,
    parent: &str,
    certificate: postfiat_types::FastPayCertificateV1,
) -> io::Result<()> {
    use postfiat_types::FastPayCertificateV1::*;
    let options = NodeOptions {
        data_dir: dir.into(),
    };
    match certificate {
        Transfer(c) => {
            owned_apply_at_parent(options, c, validator, Some(parent))?;
        }
        Unwrap(c) => {
            owned_unwrap_apply_at_parent(options, c, validator, Some(parent))?;
        }
    }
    Ok(())
}

pub fn owned_certificate_v3(options: NodeOptions, selector: &str) -> io::Result<String> {
    validate_hex_string("FastPay certificate selector", selector, Some(96))?;
    let ledger = NodeStore::new(&options.data_dir).read_ledger()?;
    let mut certificate = ledger
        .fastpay_version_fences
        .iter()
        .find(|fence| {
            fence.lock_id == selector
                || matches!(
                    &fence.decision,
                    postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
                        certificate_digest,
                        ..
                    } if certificate_digest == selector
                )
        })
        .and_then(|fence| fence.certificate.clone())
        .or_else(|| {
            ledger
                .fastpay_recovery_reveals
                .iter()
                .find(|reveal| reveal.lock_id == selector || reveal.certificate_digest == selector)
                .map(|reveal| reveal.certificate.clone())
        });
    if certificate.is_none() {
        certificate = read_fastpay_speculative_journal(&options.data_dir)?
            .effects
            .into_iter()
            .find(|record| {
                record.fence.lock_id == selector
                    || matches!(
                        &record.fence.decision,
                        postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
                            certificate_digest,
                            ..
                        } if certificate_digest == selector
                    )
            })
            .and_then(|record| record.fence.certificate);
    }
    let certificate = certificate
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "FastPay certificate not found"))?;
    serde_json::to_string(&certificate).map_err(invalid_data)
}

pub fn owned_recovery_status_v3(options: NodeOptions, lock_id: &str) -> io::Result<String> {
    validate_hex_string("FastPay lock ID", lock_id, Some(96))?;
    let ledger = read_fastpay_ledger(&NodeStore::new(&options.data_dir))?;
    let fence = ledger.fastpay_fence(&lock_id);
    let reveals = ledger
        .fastpay_recovery_reveals
        .iter()
        .filter(|reveal| reveal.lock_id == lock_id)
        .count();
    serde_json::to_string(&serde_json::json!({
        "schema": "postfiat-fastpay-recovery-status-v1",
        "lock_id": lock_id,
        "status": match fence.map(|value| &value.decision) {
            Some(postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }) => "confirmed",
            Some(postfiat_types::FastPayRecoveryDecisionV1::Cancelled) => "cancelled",
            None if reveals > 0 => "certificate_revealed",
            None => "open_or_unknown",
        },
        "reveal_count": reveals,
        "fence": fence,
    }))
    .map_err(invalid_data)
}

pub const FASTPAY_FENCE_STATUS_SIGNER_UNAVAILABLE: &str = "fastpay_fence_status_signer_unavailable";
pub const FASTPAY_FENCE_STATUS_NOT_A_SIGNER: &str = "fastpay_fence_status_not_a_signer";
/// Distinct (data dir, validator, lock) answers kept per process. An entry is
/// served only while the certified tip it was signed at is still the tip and
/// the history base is unchanged: a prune or checkpoint restore at the same
/// tip changes the height this validator can show an effect anchored at.
const FASTPAY_FENCE_STATUS_CACHE_ENTRIES: usize = 4096;

type FastPayFenceStatusCache =
    BTreeMap<(PathBuf, String, String), (FenceStatusTipMark, postfiat_types::FastPayFenceStatusV2)>;

/// Certified tip height, its block hash and the retained-history base.
type FenceStatusTipMark = (u64, String, u64);

fn fastpay_fence_status_cache() -> &'static std::sync::Mutex<FastPayFenceStatusCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<FastPayFenceStatusCache>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

#[cfg(test)]
pub(super) fn clear_fastpay_fence_status_cache_for_data_dirs<I, P>(data_dirs: I)
where
    I: IntoIterator<Item = P>,
    P: AsRef<std::path::Path>,
{
    let targets = data_dirs
        .into_iter()
        .map(|data_dir| canonical_fastpay_cache_dir(data_dir.as_ref()))
        .collect::<std::collections::BTreeSet<_>>();
    fastpay_fence_status_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .retain(|(data_dir, _, _), _| !targets.contains(data_dir));
}

pub fn fastpay_fence_status_error_code(message: &str) -> Option<&'static str> {
    [
        FASTPAY_FENCE_STATUS_SIGNER_UNAVAILABLE,
        FASTPAY_FENCE_STATUS_NOT_A_SIGNER,
    ]
    .into_iter()
    .find(|code| message.contains(&format!("{code}: ")))
}

/// The certified fence for `lock_id` and the height of the certified block
/// that made it terminal. An ordered recovery (a cancellation, or a
/// confirmation of a revealed certificate) exists only by executing a
/// certified block, at its `decided_at_height`. A consensusless effect counts
/// only once a certified block's `fastpay_pre_state_effects` anchored it; a
/// speculative effect, applied or rolled back, never does.
///
/// FastPay pruning retires an anchored effect from the ledger one block after
/// its anchor once its inputs are spent; its anchor answers while the
/// anchoring block is retained. A retired ordered recovery has no anchor and
/// reads as not terminal.
fn certified_fastpay_fence(
    store: &NodeStore,
    ledger: &LedgerState,
    lock_id: &str,
) -> io::Result<Option<(postfiat_types::FastPayVersionFenceV1, u64)>> {
    let fence = ledger.fastpay_fence(&lock_id);
    if let Some(fence) =
        fence.filter(|fence| fence.origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery)
    {
        return Ok(Some((fence.clone(), fence.decided_at_height)));
    }
    let anchored = if store.transactional_storage_active()? {
        store
            .transactional_store()?
            .anchored_fastpay_effect_at(lock_id)?
    } else {
        // Legacy storage keeps speculative effects in the ledger file, so
        // the block log is the only certified evidence.
        let mut found = store.read_blocks()?.blocks.into_iter().find_map(|block| {
            let height = block.header.height;
            block
                .fastpay_pre_state_effects
                .into_iter()
                .find(|effect| effect.lock_id == lock_id)
                .map(|effect| (height, effect))
        });
        if found.is_none() {
            found = read_history_checkpoint_state_optional(store)?.and_then(|checkpoint| {
                let height = checkpoint.pruned_up_to_height;
                checkpoint
                    .ledger
                    .fastpay_version_fences
                    .into_iter()
                    .find(|effect| {
                        effect.lock_id == lock_id
                            && effect.origin == postfiat_types::FastPayFenceOriginV1::Consensusless
                    })
                    .map(|effect| (height, effect))
            });
        }
        found
    };
    match (anchored, fence) {
        (Some((height, effect)), Some(fence)) if effect == *fence => Ok(Some((effect, height))),
        (Some(_), Some(_)) => Err(fastpay_invalid_data(
            "anchored FastPay effect conflicts with the certified ledger",
        )),
        (Some((height, effect)), None) => Ok(Some((effect, height))),
        (None, _) => Ok(None),
    }
}

/// A fence status this validator signs from its certified state only: the
/// finalized ledger and the certified blocks at the certified tip, never the
/// speculative journal or the mempool. The caller chooses only the lock; the
/// validator is the serving node and every signed byte comes from that state.
///
/// The FastPay committee key is the validator key. With a validator signer
/// registered for the data directory (`rpc-serve --finality-signer-socket`)
/// the signer process signs the status after checking it against its own
/// FastPay record; a signer that refuses or does not answer is reported as
/// `fastpay_fence_status_signer_unavailable`. Otherwise the key file
/// `<data-dir>/validator_keys.json` signs in this process; a process in
/// socket mode without a registered signer refuses by the same name instead
/// of reading a key file.
///
/// Cost: under the ordered-commit lock, one ledger read and one anchor lookup
/// (one index read; a block-log scan on legacy storage); then, outside it,
/// one ML-DSA-65 signature and its self-check. A repeat for the same lock at
/// the same certified tip is served from a bounded per-process cache
/// (4,096 answers) without signing.
pub fn owned_fence_status_v3(
    options: NodeOptions,
    validator_id: &str,
    lock_id: &str,
) -> io::Result<postfiat_types::FastPayFenceStatusV2> {
    validate_hex_string("FastPay lock ID", lock_id, Some(96))?;
    if crate::registered_validator_signer_for_data_dir(&options.data_dir).is_none() {
        crate::validator_signer::refuse_key_file_in_socket_mode(
            &options.data_dir.join(VALIDATOR_KEYS_FILE),
        )
    } else {
        Ok(())
    }
    .map_err(|error| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{FASTPAY_FENCE_STATUS_SIGNER_UNAVAILABLE}: {error}"),
        )
    })?;
    let store = NodeStore::new(&options.data_dir);
    let _store_lease = store.transactional_store_lease()?;
    let commit_lock = store.lock_ordered_commit()?;
    let genesis = store.read_genesis()?;
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
    let cache_key = (
        canonical_fastpay_cache_dir(&options.data_dir),
        validator_id.to_string(),
        lock_id.to_string(),
    );
    let tip_mark: FenceStatusTipMark =
        (tip.height, tip.block_hash.clone(), tip.history_base_height);
    if let Some((mark, status)) = fastpay_fence_status_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&cache_key)
    {
        if *mark == tip_mark {
            return Ok(status.clone());
        }
    }
    let ledger = store.read_ledger()?;
    check_fastpay_signing_height(&store, &genesis, &ledger, tip.height)?;
    let certified = certified_fastpay_fence(&store, &ledger, lock_id)?;
    let committee = match &certified {
        Some((fence, _)) => {
            fastpay_recovery_committee(&ledger, fence.committee_epoch, &fence.registry_root)?
        }
        None => active_fastpay_recovery_committee(&ledger, tip.height)?,
    };
    let domain = fastpay_domain_for_committee(&options.data_dir, &committee)?;
    if !fastpay_local_signer_eligible(&options.data_dir, &committee, validator_id)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{FASTPAY_FENCE_STATUS_NOT_A_SIGNER}: validator {validator_id} holds no key of FastPay committee epoch {}",
                committee.committee_epoch
            ),
        ));
    }
    let mut status = postfiat_types::FastPayFenceStatusV2 {
        schema: postfiat_types::FASTPAY_FENCE_STATUS_SCHEMA_V2.to_string(),
        chain_id: domain.chain_id,
        genesis_hash: domain.genesis_hash,
        protocol_version: domain.protocol_version,
        committee_epoch: committee.committee_epoch,
        registry_root: committee.registry_root.clone(),
        lock_id: lock_id.to_string(),
        decision: None,
        operation: None,
        fence_digest: None,
        anchored_at_or_before_height: None,
        observed_height: tip.height,
        validator_id: validator_id.to_string(),
        signature_hex: String::new(),
    };
    if let Some((fence, height)) = certified {
        if height == 0 || height > tip.height {
            return Err(fastpay_invalid_data(
                "certified FastPay fence height is outside the certified chain",
            ));
        }
        let terminal_bytes = fence
            .state_commitment_bytes()
            .map_err(fastpay_invalid_data)?;
        status.fence_digest = Some(bytes_to_hex(&hash_bytes(
            "postfiat.fastpay.terminal-state.v1",
            &terminal_bytes,
        )));
        status.decision = Some(fence.decision);
        status.operation = Some(fence.operation);
        status.anchored_at_or_before_height = Some(height);
    }
    let signing_bytes = status.signing_bytes().map_err(fastpay_invalid_data)?;
    let payload = serde_json::to_string(&status).map_err(invalid_data)?;
    status.signature_hex = bytes_to_hex(
        &sign_for_fastpay_committee(
            &options.data_dir,
            &committee,
            validator_id,
            &signing_bytes,
            postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
            &payload,
        )
        .map_err(|error| {
            // A signer that refuses or does not answer: the read names it.
            if crate::registered_validator_signer_for_data_dir(&options.data_dir).is_some() {
                io::Error::new(
                    error.kind(),
                    format!("{FASTPAY_FENCE_STATUS_SIGNER_UNAVAILABLE}: {error}"),
                )
            } else {
                error
            }
        })?,
    );
    drop(commit_lock);
    status.validate_shape().map_err(fastpay_invalid_data)?;
    let mut cache = fastpay_fence_status_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.len() >= FASTPAY_FENCE_STATUS_CACHE_ENTRIES {
        cache.retain(|_, (mark, _)| *mark == tip_mark);
        if cache.len() >= FASTPAY_FENCE_STATUS_CACHE_ENTRIES {
            cache.clear();
        }
    }
    cache.insert(cache_key, (tip_mark, status.clone()));
    Ok(status)
}

#[cfg(test)]
pub(crate) fn fastpay_local_signer_eligible_for_test(
    data_dir: &std::path::Path,
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    validator_id: &str,
) -> io::Result<bool> {
    fastpay_local_signer_eligible(data_dir, committee, validator_id)
}

/// The FastPay signer endpoints judge an order by the rules of the next
/// block, as mempool admission and execution do: an order signed at tip
/// `h` settles at `h + 1` at the earliest.
fn next_block_height(tip: u64) -> u64 {
    tip.saturating_add(1)
}

#[cfg(test)]
mod burn5_recovery_tests {
    use super::*;

    #[test]
    fn burn5_multi_input_rollback_restores_ledger_order() {
        let keypair = ml_dsa_65_keygen_from_seed(&[71_u8; 32]);
        let owner = bytes_to_hex(&keypair.public_key);
        let object = postfiat_types::OwnedObject {
            owner_address: None,
            id: "11".repeat(48),
            version: 0,
            owner_pubkey_hex: owner.clone(),
            asset: "PFT".to_string(),
            value: 1_000_000,
        };
        let mut ledger = LedgerState::empty();
        let mut other = object.clone();
        other.id = "22".repeat(48);
        ledger.owned_objects = postfiat_types::ledger_vec(vec![other.clone(), object.clone()]);
        let inputs = vec![
            postfiat_types::OwnedObjectRef {
                id: object.id.clone(),
                version: 0,
            },
            postfiat_types::OwnedObjectRef {
                id: other.id.clone(),
                version: 0,
            },
        ];
        let mut spare_1 = object.clone();
        spare_1.id = "88".repeat(48);
        let mut spare_2 = object.clone();
        spare_2.id = "99".repeat(48);
        for objects in [
            vec![
                other.clone(),
                spare_1.clone(),
                object.clone(),
                spare_2.clone(),
            ],
            vec![
                object.clone(),
                spare_1.clone(),
                other.clone(),
                spare_2.clone(),
            ],
        ] {
            ledger.owned_objects = postfiat_types::ledger_vec(objects);
            let certificate = postfiat_types::OwnedTransferCertificateV3 {
                order: postfiat_types::OwnedTransferOrderV3 {
                    domain: postfiat_types::OwnedCertificateDomain {
                        schema: "postfiat-owned-certificate-domain-v1".to_string(),
                        chain_id: "burn5".to_string(),
                        genesis_hash: "33".repeat(48),
                        protocol_version: 1,
                        registry_id: "44".repeat(48),
                    },
                    inputs: inputs.clone(),
                    outputs: vec![serde_json::from_value(serde_json::json!({
                        "owner_pubkey_hex": owner, "asset": "PFT", "value": 1_999_999,
                    }))
                    .expect("output")],
                    fee: 1,
                    nonce: 1,
                    memos: Vec::new(),
                    recovery: postfiat_types::FastPayOrderRecoveryV1 {
                        owner_key_epoch: None,
                        committee_epoch: 1,
                        expires_at_height: 10,
                        lock_id: "55".repeat(48),
                        recovery_closes_at_height: 20,
                        valid_from_height: 1,
                        schema: "postfiat.fastpay.order-recovery.v1".to_string(),
                    },
                },
                owner_pubkey_hex: owner.clone(),
                owner_signature_hex: String::new(),
                votes: Vec::new(),
            };
            let fence = postfiat_types::FastPayVersionFenceV1 {
                certificate: Some(postfiat_types::FastPayCertificateV1::Transfer(
                    certificate.clone(),
                )),
                committee_epoch: 1,
                decided_at_height: 1,
                decision: postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
                    order_digest: "66".repeat(48),
                    certificate_digest: "77".repeat(48),
                },
                inputs: inputs.clone(),
                lock_id: "55".repeat(48),
                schema: "postfiat.fastpay.version-fence.v1".to_string(),
                registry_root: "44".repeat(48),
                next_versions: Vec::new(),
                operation: postfiat_types::FastPayOperationKindV1::Transfer,
                origin: postfiat_types::FastPayFenceOriginV1::Consensusless,
            };
            let record = FastPaySpeculativeEffectV1 {
                fence,
                prior_objects: prior_objects_for_fastpay_inputs(&ledger, &inputs).unwrap(),
                prior_unwrap_account: None,
                prior_issued_line: None,
                retained_tip: None,
            };
            let original = ledger.clone();
            let legacy = postfiat_types::OwnedTransferOrder {
                domain: certificate.order.domain.clone(),
                inputs: certificate.order.inputs.clone(),
                outputs: certificate.order.outputs.clone(),
                fee: certificate.order.fee,
                nonce: certificate.order.nonce,
                memos: certificate.order.memos.clone(),
            };
            postfiat_execution::apply_owned_transfer(&mut ledger, &legacy, &owner)
                .expect("apply model");
            ledger.fastpay_version_fences.push(record.fence.clone());
            for case in 0..4 {
                let mut invalid = record.clone();
                match case {
                    0 => invalid.prior_objects[0].object.version += 1,
                    1 => invalid.prior_objects[1].object = invalid.prior_objects[0].object.clone(),
                    2 => invalid.prior_objects.swap(0, 1),
                    _ => invalid.prior_objects[1].index = invalid.prior_objects[0].index,
                }
                let mut unchanged = ledger.clone();
                assert!(rollback_fastpay_speculative_effect(&mut unchanged, &invalid).is_err());
                assert_eq!(unchanged, ledger);
            }
            rollback_fastpay_speculative_effect(&mut ledger, &record).expect("rollback");
            assert_eq!(ledger, original);
        }
    }
}

#[cfg(test)]
mod process_local_order_rollback_tests {
    use super::*;

    fn object(id: u8, owner: &str) -> postfiat_types::OwnedObject {
        postfiat_types::OwnedObject {
            owner_address: None,
            id: format!("{id:02x}").repeat(32),
            version: 0,
            owner_pubkey_hex: owner.to_string(),
            asset: "PFT".to_string(),
            value: 1_000_000,
        }
    }

    fn payment(
        lock: u8,
        input: &postfiat_types::OwnedObject,
        owner: &str,
        recipient: &str,
        pay: u64,
    ) -> FastPaySpeculativeEffectV1 {
        let inputs = vec![postfiat_types::OwnedObjectRef {
            id: input.id.clone(),
            version: input.version,
        }];
        let output = |key: &str, value: u64| -> postfiat_types::OwnedOutputSpec {
            serde_json::from_value(serde_json::json!({
                "owner_pubkey_hex": key, "asset": "PFT", "value": value,
            }))
            .expect("output")
        };
        let lock_id = format!("{lock:02x}").repeat(48);
        let certificate = postfiat_types::OwnedTransferCertificateV3 {
            order: postfiat_types::OwnedTransferOrderV3 {
                domain: postfiat_types::OwnedCertificateDomain {
                    schema: "postfiat-owned-certificate-domain-v1".to_string(),
                    chain_id: "order-local".to_string(),
                    genesis_hash: "33".repeat(48),
                    protocol_version: 1,
                    registry_id: "44".repeat(48),
                },
                inputs: inputs.clone(),
                outputs: vec![output(recipient, pay), output(owner, input.value - pay - 1)],
                fee: 1,
                nonce: u64::from(lock),
                memos: Vec::new(),
                recovery: postfiat_types::FastPayOrderRecoveryV1 {
                    owner_key_epoch: None,
                    committee_epoch: 1,
                    expires_at_height: 10,
                    lock_id: lock_id.clone(),
                    recovery_closes_at_height: 20,
                    valid_from_height: 1,
                    schema: "postfiat.fastpay.order-recovery.v1".to_string(),
                },
            },
            owner_pubkey_hex: owner.to_string(),
            owner_signature_hex: String::new(),
            votes: Vec::new(),
        };
        FastPaySpeculativeEffectV1 {
            fence: postfiat_types::FastPayVersionFenceV1 {
                certificate: Some(postfiat_types::FastPayCertificateV1::Transfer(certificate)),
                committee_epoch: 1,
                decided_at_height: 1,
                decision: postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
                    order_digest: "66".repeat(48),
                    certificate_digest: format!("{lock:02x}").repeat(48),
                },
                inputs,
                lock_id,
                schema: "postfiat.fastpay.version-fence.v1".to_string(),
                registry_root: "44".repeat(48),
                next_versions: Vec::new(),
                operation: postfiat_types::FastPayOperationKindV1::Transfer,
                origin: postfiat_types::FastPayFenceOriginV1::Consensusless,
            },
            prior_objects: Vec::new(),
            prior_unwrap_account: None,
            prior_issued_line: None,
            retained_tip: None,
        }
    }

    fn apply(ledger: &mut LedgerState, record: &FastPaySpeculativeEffectV1) {
        let Some(postfiat_types::FastPayCertificateV1::Transfer(certificate)) =
            record.fence.certificate.as_ref()
        else {
            panic!("transfer certificate");
        };
        postfiat_execution::apply_fastpay_transfer_v3_outputs(
            ledger,
            &certificate.order,
            &certificate.owner_pubkey_hex,
            false,
            true,
            None,
            postfiat_types::FastPayProfileRules::COMPACT,
        )
        .expect("apply");
        ledger.fastpay_version_fences.push(record.fence.clone());
    }

    fn sorted(ledger: &LedgerState) -> Vec<postfiat_types::OwnedObject> {
        let mut objects = ledger.owned_objects.to_vec();
        objects.sort_by(|left, right| left.id.cmp(&right.id));
        objects
    }

    #[test]
    fn rollback_matches_complete_fences_by_lock_id() {
        let fence = |id| payment(id, &object(id, "owner"), "owner", "recipient", 5).fence;
        let mut parent = LedgerState::empty();
        parent.fastpay_version_fences = postfiat_types::ledger_vec(vec![fence(1), fence(2)]);
        let mut undone = parent.clone();
        undone.fastpay_version_fences = postfiat_types::ledger_vec(vec![fence(2), fence(1)]);
        require_committed_parent_fastpay(&undone, &parent).unwrap();

        undone.fastpay_version_fences[0].decided_at_height += 1;
        assert!(require_committed_parent_fastpay(&undone, &parent).is_err());
        undone.fastpay_version_fences[0] = fence(1);
        assert!(require_committed_parent_fastpay(&undone, &parent).is_err());
        assert!(require_committed_parent_fastpay(&parent, &undone).is_err());
    }

    /// Two processes share one data directory and hold the same owned objects
    /// in different orders. One applies three independent payments and writes
    /// the journal; the other replays the journal on its own order and undoes
    /// it. With the journal's positions taken as this process's positions, the
    /// second inverse step fails; by identity the same journal inverts.
    #[test]
    fn rollback_accepts_a_journal_written_under_another_object_order() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let objects = (1..=6).map(|id| object(id, &owner)).collect::<Vec<_>>();
        let mut writer = LedgerState::empty();
        writer.owned_objects = postfiat_types::ledger_vec(objects.clone());
        let mut reader = LedgerState::empty();
        reader.owned_objects = postfiat_types::ledger_vec(vec![
            objects[4].clone(),
            objects[0].clone(),
            objects[5].clone(),
            objects[2].clone(),
            objects[1].clone(),
            objects[3].clone(),
        ]);
        let writer_parent = writer.clone();
        let reader_parent = reader.clone();

        let mut records = Vec::new();
        for (lock, input, pay) in [(0x71, 5, 3_800), (0x72, 1, 2_250), (0x73, 3, 2_600)] {
            let mut record = payment(lock, &objects[input], &owner, &recipient, pay);
            record.prior_objects =
                prior_objects_for_fastpay_inputs(&writer, &record.fence.inputs).expect("prior");
            apply(&mut writer, &record);
            // The other process replays the same effects in the same sequence.
            apply(&mut reader, &record);
            records.push(record);
        }
        assert_eq!(sorted(&writer), sorted(&reader));

        // The writing process inverts its own journal by position, as before.
        let mut own = writer.clone();
        for record in records.iter().rev() {
            rollback_fastpay_speculative_effect(&mut own, record).expect("own order");
        }
        assert_eq!(own, writer_parent);

        // Positions taken as this process's positions.
        let mut positional = reader.clone();
        let error = records
            .iter()
            .rev()
            .try_for_each(|record| rollback_fastpay_speculative_effect(&mut positional, record))
            .expect_err("positions from another order cannot be inverted by position");
        assert_eq!(
            error.to_string(),
            "FastPay transfer rollback outputs were changed or reordered"
        );

        // Where the order is local to the process, the same journal inverts.
        let mut fixed = reader.clone();
        for record in records.iter().rev() {
            rollback_fastpay_speculative_effect_in_local_order(&mut fixed, record)
                .expect("rollback");
        }
        assert!(fixed.fastpay_version_fences.is_empty());
        assert_eq!(sorted(&fixed), sorted(&reader_parent));

        // A changed or missing output is still refused, and nothing is written.
        let mut tampered = reader.clone();
        let last = tampered.owned_objects.len() - 2;
        tampered.owned_objects[last].value += 1;
        let before = tampered.clone();
        assert!(rollback_fastpay_speculative_effect_in_local_order(
            &mut tampered,
            records.last().unwrap()
        )
        .is_err());
        assert_eq!(tampered, before);
    }

    fn unwrap_record(
        lock: u8,
        input: &postfiat_types::OwnedObject,
        owner: &str,
        to_address: &str,
        amount: u64,
    ) -> FastPaySpeculativeEffectV1 {
        let mut record = payment(lock, input, owner, owner, 1);
        let Some(postfiat_types::FastPayCertificateV1::Transfer(transfer)) =
            record.fence.certificate.take()
        else {
            panic!("transfer certificate");
        };
        record.fence.operation = postfiat_types::FastPayOperationKindV1::Unwrap;
        record.fence.certificate = Some(postfiat_types::FastPayCertificateV1::Unwrap(
            postfiat_types::OwnedUnwrapCertificateV3 {
                order: postfiat_types::OwnedUnwrapOrderV3 {
                    domain: transfer.order.domain,
                    recovery: transfer.order.recovery,
                    inputs: transfer.order.inputs,
                    to_address: to_address.to_string(),
                    amount,
                    asset: "PFT".to_string(),
                    fee: 1,
                    nonce: u64::from(lock),
                    memos: Vec::new(),
                },
                owner_pubkey_hex: owner.to_string(),
                owner_signature_hex: String::new(),
                votes: Vec::new(),
            },
        ));
        record
    }

    fn apply_unwrap(ledger: &mut LedgerState, record: &FastPaySpeculativeEffectV1) {
        let Some(postfiat_types::FastPayCertificateV1::Unwrap(certificate)) =
            record.fence.certificate.as_ref()
        else {
            panic!("unwrap certificate");
        };
        postfiat_execution::apply_fastpay_unwrap_v3_outputs(
            ledger,
            &certificate.order,
            &certificate.owner_pubkey_hex,
            false,
            true,
            None,
            postfiat_types::FastPayProfileRules::COMPACT,
        )
        .expect("apply unwrap");
        ledger.fastpay_version_fences.push(record.fence.clone());
    }

    /// An unwrap with change, then a payment. Undoing the payment by another
    /// process's position leaves the unwrap's change object off the tail.
    #[test]
    fn unwrap_rollback_accepts_a_journal_written_under_another_object_order() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let to_address = "pf".to_string() + &"cc".repeat(32);
        let objects = (1..=6).map(|id| object(id, &owner)).collect::<Vec<_>>();
        let mut writer = LedgerState::empty();
        writer.owned_objects = postfiat_types::ledger_vec(objects.clone());
        let mut reader = LedgerState::empty();
        reader.owned_objects = postfiat_types::ledger_vec(vec![
            objects[4].clone(),
            objects[0].clone(),
            objects[5].clone(),
            objects[2].clone(),
            objects[1].clone(),
            objects[3].clone(),
        ]);
        let writer_parent = writer.clone();
        let reader_parent = reader.clone();

        let mut unwrap = unwrap_record(0x81, &objects[1], &owner, &to_address, 400);
        unwrap.prior_objects =
            prior_objects_for_fastpay_inputs(&writer, &unwrap.fence.inputs).expect("prior");
        unwrap.prior_unwrap_account = writer.account(&to_address).cloned();
        apply_unwrap(&mut writer, &unwrap);
        apply_unwrap(&mut reader, &unwrap);
        let mut pay = payment(0x82, &objects[3], &owner, &recipient, 2_250);
        pay.prior_objects =
            prior_objects_for_fastpay_inputs(&writer, &pay.fence.inputs).expect("prior");
        apply(&mut writer, &pay);
        apply(&mut reader, &pay);
        let records = [unwrap, pay];
        assert_eq!(sorted(&writer), sorted(&reader));

        let mut own = writer.clone();
        for record in records.iter().rev() {
            rollback_fastpay_speculative_effect(&mut own, record).expect("own order");
        }
        assert_eq!(own, writer_parent);

        let mut positional = reader.clone();
        let error = records
            .iter()
            .rev()
            .try_for_each(|record| rollback_fastpay_speculative_effect(&mut positional, record))
            .expect_err("positions from another order cannot be inverted by position");
        assert_eq!(
            error.to_string(),
            "FastPay unwrap rollback change object was changed or reordered"
        );

        let mut fixed = reader.clone();
        for record in records.iter().rev() {
            rollback_fastpay_speculative_effect_in_local_order(&mut fixed, record)
                .expect("rollback");
        }
        assert!(fixed.fastpay_version_fences.is_empty());
        assert_eq!(sorted(&fixed), sorted(&reader_parent));
        assert_eq!(
            fixed.account(&to_address),
            reader_parent.account(&to_address)
        );
    }

    /// Six objects of one owner under two orders: the process that writes
    /// the journal and the process that undoes it.
    fn two_orders(owner: &str) -> (Vec<postfiat_types::OwnedObject>, LedgerState, LedgerState) {
        let objects = (1..=6).map(|id| object(id, owner)).collect::<Vec<_>>();
        let mut writer = LedgerState::empty();
        writer.owned_objects = postfiat_types::ledger_vec(objects.clone());
        let mut reader = LedgerState::empty();
        reader.owned_objects = postfiat_types::ledger_vec(vec![
            objects[4].clone(),
            objects[0].clone(),
            objects[5].clone(),
            objects[2].clone(),
            objects[1].clone(),
            objects[3].clone(),
        ]);
        (objects, writer, reader)
    }

    fn put_first(ledger: &mut LedgerState, object: postfiat_types::OwnedObject) {
        let mut objects = vec![object];
        objects.extend(ledger.owned_objects.iter().cloned());
        ledger.owned_objects = postfiat_types::ledger_vec(objects);
    }

    /// Record the positions in the writer, then apply in both processes.
    fn write(
        writer: &mut LedgerState,
        reader: &mut LedgerState,
        mut record: FastPaySpeculativeEffectV1,
    ) -> FastPaySpeculativeEffectV1 {
        record.prior_objects =
            prior_objects_for_fastpay_inputs(writer, &record.fence.inputs).expect("prior");
        apply(writer, &record);
        apply(reader, &record);
        record
    }

    fn undo_in_local_order(
        ledger: &mut LedgerState,
        records: &[FastPaySpeculativeEffectV1],
    ) -> io::Result<bool> {
        let mut by_identity = false;
        for record in records.iter().rev() {
            by_identity |= rollback_fastpay_speculative_effect_in_local_order(ledger, record)?;
        }
        Ok(by_identity)
    }

    fn transfer_order(
        record: &mut FastPaySpeculativeEffectV1,
    ) -> &mut postfiat_types::OwnedTransferOrderV3 {
        match record.fence.certificate.as_mut() {
            Some(postfiat_types::FastPayCertificateV1::Transfer(certificate)) => {
                &mut certificate.order
            }
            _ => panic!("transfer certificate"),
        }
    }

    /// A pending payment spends the change of an earlier pending payment.
    #[test]
    fn rollback_by_identity_undoes_a_payment_that_spent_a_pending_output() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let (objects, mut writer, mut reader) = two_orders(&owner);
        let reader_parent = reader.clone();
        let first = write(
            &mut writer,
            &mut reader,
            payment(0xa1, &objects[1], &owner, &recipient, 3_800),
        );
        let change = writer.owned_objects.last().cloned().expect("change");
        assert_eq!(change.owner_pubkey_hex, owner);
        let second = write(
            &mut writer,
            &mut reader,
            payment(0xa2, &change, &owner, &recipient, 500),
        );
        let third = write(
            &mut writer,
            &mut reader,
            payment(0xa3, &objects[3], &owner, &recipient, 2_600),
        );
        let records = [first, second, third];

        let mut by_position = reader.clone();
        assert!(records
            .iter()
            .rev()
            .try_for_each(|record| rollback_fastpay_speculative_effect(&mut by_position, record))
            .is_err());

        let mut fixed = reader.clone();
        assert!(undo_in_local_order(&mut fixed, &records).expect("rollback"));
        assert!(fixed.fastpay_version_fences.is_empty());
        assert_eq!(sorted(&fixed), sorted(&reader_parent));
        require_committed_parent_owned_objects(&fixed, &reader_parent).expect("parent");
    }

    /// Three outputs of one value to one recipient have three IDs.
    #[test]
    fn rollback_by_identity_tells_equal_value_outputs_apart() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let (objects, mut writer, mut reader) = two_orders(&owner);
        let reader_parent = reader.clone();
        let mut triple = payment(0xb1, &objects[1], &owner, &recipient, 1_000);
        let order = transfer_order(&mut triple);
        let equal = order.outputs[0].clone();
        order.outputs.insert(0, equal.clone());
        order.outputs.insert(0, equal);
        order.outputs[3].value -= 2_000;
        let triple = write(&mut writer, &mut reader, triple);
        let created = reader
            .owned_objects
            .iter()
            .filter(|object| object.owner_pubkey_hex == recipient)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(created.len(), 3);
        assert!(created.iter().all(|object| object.value == 1_000));
        assert_eq!(
            created
                .iter()
                .map(|object| &object.id)
                .collect::<BTreeSet<_>>()
                .len(),
            3
        );
        let later = write(
            &mut writer,
            &mut reader,
            payment(0xb2, &objects[3], &owner, &recipient, 2_600),
        );
        let records = [triple, later];

        let mut fixed = reader.clone();
        assert!(undo_in_local_order(&mut fixed, &records).expect("rollback"));
        assert_eq!(sorted(&fixed), sorted(&reader_parent));

        // One of the three equal outputs changed: refused, nothing written.
        let mut tampered = reader.clone();
        rollback_fastpay_speculative_effect_in_local_order(&mut tampered, &records[1])
            .expect("later payment");
        let position = tampered
            .owned_objects
            .iter()
            .position(|object| object.id == created[1].id)
            .expect("output");
        tampered.owned_objects[position].value += 1;
        let before = tampered.clone();
        let error = rollback_fastpay_speculative_effect_in_local_order(&mut tampered, &records[0])
            .expect_err("changed output");
        assert_eq!(error.to_string(), "FastPay rollback output was changed");
        assert_eq!(tampered, before);
    }

    /// A second object with a created object's ID, equal or changed, is refused.
    #[test]
    fn rollback_by_identity_refuses_a_duplicate_output_id() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let (objects, mut writer, mut reader) = two_orders(&owner);
        let first = write(
            &mut writer,
            &mut reader,
            payment(0xc1, &objects[1], &owner, &recipient, 3_800),
        );
        let second = write(
            &mut writer,
            &mut reader,
            payment(0xc2, &objects[3], &owner, &recipient, 2_600),
        );
        let output = reader
            .owned_objects
            .iter()
            .find(|object| object.value == 3_800)
            .cloned()
            .expect("output");
        for changed in [false, true] {
            let mut duplicated = reader.clone();
            rollback_fastpay_speculative_effect_in_local_order(&mut duplicated, &second)
                .expect("later payment");
            let mut copy = output.clone();
            if changed {
                copy.value += 1;
            }
            // Before and after the original, so no scan order hides it.
            duplicated.owned_objects.push(copy.clone());
            put_first(&mut duplicated, copy);
            let before = duplicated.clone();
            let error = rollback_fastpay_speculative_effect_in_local_order(&mut duplicated, &first)
                .expect_err("duplicate output");
            assert_eq!(
                error.to_string(),
                "FastPay rollback output is missing or present more than once"
            );
            assert_eq!(duplicated, before);
        }
    }

    #[test]
    fn rollback_by_identity_refuses_a_record_that_names_an_object_twice() {
        let owner = "aa".repeat(40);
        let (objects, writer, _) = two_orders(&owner);
        let prior = |object: &postfiat_types::OwnedObject, version| FastPayPriorObjectV1 {
            index: version,
            object: postfiat_types::OwnedObject {
                version,
                ..object.clone()
            },
        };
        // Two recorded inputs with one ID.
        let error = fastpay_identity_rollback_positions(
            &writer.owned_objects,
            &[],
            &[prior(&objects[1], 0), prior(&objects[1], 1)],
        )
        .expect_err("duplicate input");
        assert_eq!(
            error.to_string(),
            "FastPay rollback names one object more than once"
        );
        // One ID as an output twice, and as an output and an input.
        let id = "77".repeat(32);
        for (created, inputs) in [
            (vec![id.as_str(), id.as_str()], Vec::new()),
            (
                vec![id.as_str()],
                vec![prior(
                    &postfiat_types::OwnedObject {
                        id: id.clone(),
                        ..objects[0].clone()
                    },
                    0,
                )],
            ),
        ] {
            assert!(
                fastpay_identity_rollback_positions(&writer.owned_objects, &created, &inputs)
                    .is_err()
            );
        }
        // An input that is still in the ledger.
        let error = fastpay_identity_rollback_positions(
            &writer.owned_objects,
            &[],
            &[prior(&objects[2], 0)],
        )
        .expect_err("input present");
        assert_eq!(
            error.to_string(),
            "FastPay rollback input is still in the ledger"
        );
        // A positional rollback of such a record fails as it always did.
        let mut record = payment(0xc3, &objects[1], &owner, &owner, 10);
        let twice = postfiat_types::OwnedObjectRef {
            id: objects[1].id.clone(),
            version: 1,
        };
        transfer_order(&mut record).inputs.push(twice.clone());
        record.fence.inputs.push(twice);
        record.prior_objects = vec![prior(&objects[1], 0), prior(&objects[1], 1)];
        let mut ledger = writer.clone();
        ledger.fastpay_version_fences.push(record.fence.clone());
        let before = ledger.clone();
        assert!(rollback_fastpay_speculative_effect(&mut ledger.clone(), &record).is_err());
        assert!(rollback_fastpay_speculative_effect_in_local_order(&mut ledger, &record).is_err());
        assert_eq!(ledger, before);
    }

    /// An unrelated object is missing from the ledger. The positional rule
    /// sees a position beyond the list, on every chain, as before. By identity
    /// the record itself still inverts, and the committed parent shows the loss.
    #[test]
    fn a_missing_unrelated_object_is_refused_under_both_rules() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let (objects, mut writer, mut reader) = two_orders(&owner);
        let reader_parent = reader.clone();
        let position = reader
            .owned_objects
            .iter()
            .position(|object| object.id == objects[0].id)
            .expect("unrelated");
        reader.owned_objects.swap_remove(position);
        let last = write(
            &mut writer,
            &mut reader,
            payment(0xd1, &objects[5], &owner, &recipient, 3_800),
        );
        assert_eq!(last.prior_objects[0].index, 5);

        let mut by_position = reader.clone();
        let error = rollback_fastpay_speculative_effect(&mut by_position, &last)
            .expect_err("position beyond the list");
        assert_eq!(
            error.to_string(),
            "FastPay rollback input position or identity mismatch"
        );

        let mut by_identity = reader.clone();
        assert!(undo_in_local_order(&mut by_identity, &[last]).expect("record"));
        let error = require_committed_parent_owned_objects(&by_identity, &reader_parent)
            .expect_err("missing object");
        assert_eq!(
            error.to_string(),
            "FastPay rollback does not restore the committed parent's owned objects"
        );
    }

    #[test]
    fn rollback_by_identity_refuses_a_changed_unwrap_change_object() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let to_address = "pf".to_string() + &"cc".repeat(32);
        let (objects, mut writer, mut reader) = two_orders(&owner);
        let mut unwrap = unwrap_record(0xe1, &objects[1], &owner, &to_address, 400);
        unwrap.prior_objects =
            prior_objects_for_fastpay_inputs(&writer, &unwrap.fence.inputs).expect("prior");
        apply_unwrap(&mut writer, &unwrap);
        apply_unwrap(&mut reader, &unwrap);
        let change = reader.owned_objects.last().cloned().expect("change");
        let pay = write(
            &mut writer,
            &mut reader,
            payment(0xe2, &objects[3], &owner, &recipient, 2_250),
        );
        rollback_fastpay_speculative_effect_in_local_order(&mut reader, &pay).expect("payment");
        let position = reader
            .owned_objects
            .iter()
            .position(|object| object.id == change.id)
            .expect("change");
        assert_ne!(position, reader.owned_objects.len() - 1);
        for duplicate in [false, true] {
            let mut tampered = reader.clone();
            if duplicate {
                put_first(&mut tampered, change.clone());
            } else {
                tampered.owned_objects[position].value += 1;
            }
            let before = tampered.clone();
            let error = rollback_fastpay_speculative_effect_in_local_order(&mut tampered, &unwrap)
                .expect_err("changed change object");
            assert_eq!(
                error.to_string(),
                if duplicate {
                    "FastPay rollback output is missing or present more than once"
                } else {
                    "FastPay rollback output was changed"
                }
            );
            assert_eq!(tampered, before);
        }
    }

    /// The record of an unwrap that created its recipient names, as the prior
    /// account, an account of another address.
    #[test]
    fn unwrap_rollback_refuses_a_prior_account_of_another_address() {
        let owner = "aa".repeat(40);
        let to_address = "pf".to_string() + &"cc".repeat(32);
        let (objects, mut writer, mut reader) = two_orders(&owner);
        let writer_parent = writer.clone();
        let mut unwrap = unwrap_record(0xe5, &objects[1], &owner, &to_address, 400);
        unwrap.prior_objects =
            prior_objects_for_fastpay_inputs(&writer, &unwrap.fence.inputs).expect("prior");
        assert!(writer.account(&to_address).is_none());
        apply_unwrap(&mut writer, &unwrap);
        apply_unwrap(&mut reader, &unwrap);
        let mut other = writer.account(&to_address).cloned().expect("recipient");
        other.address = "pf".to_string() + &"dd".repeat(32);
        unwrap.prior_unwrap_account = Some(other.clone());

        // The positional rule alone installs the other account, as it always did.
        let mut by_position = writer.clone();
        rollback_fastpay_speculative_effect(&mut by_position, &unwrap).expect("positional rule");
        assert!(by_position.account(&other.address).is_some());
        let recipients = BTreeSet::from([to_address.as_str()]);
        assert_eq!(
            require_committed_parent_accounts(&by_position, &writer_parent, &recipients)
                .expect_err("added account")
                .to_string(),
            "FastPay rollback does not restore the committed parent's recipient account"
        );

        // On a ledger-engine chain it is refused before either rule runs.
        for ledger in [&writer, &reader] {
            let mut refused = ledger.clone();
            let error = rollback_fastpay_speculative_effect_in_local_order(&mut refused, &unwrap)
                .expect_err("account of another address");
            assert_eq!(
                error.to_string(),
                "FastPay unwrap rollback account belongs to another address"
            );
            assert_eq!(&refused, ledger);
        }

        // A recipient whose balance differs from the committed parent's.
        let mut parent = writer_parent.clone();
        let mut recipient = writer.account(&to_address).cloned().expect("recipient");
        parent.accounts.push(recipient.clone());
        recipient.balance += 1;
        let mut changed = writer_parent.clone();
        changed.accounts.push(recipient);
        assert!(require_committed_parent_accounts(&changed, &parent, &recipients).is_err());
        require_committed_parent_accounts(&parent, &parent, &recipients).expect("equal");
    }

    /// Two recorded inputs of one owner changed by opposite amounts. The
    /// recomputation of one effect conserves the total, so neither rule sees
    /// it in the record alone; that is how the positional rule has always
    /// been. Where a rollback goes by identity, the committed parent's
    /// objects are compared in full and the change is refused.
    #[test]
    fn opposite_changes_to_two_recorded_inputs_are_refused_against_the_parent() {
        let owner = "aa".repeat(40);
        let recipient = "bb".repeat(40);
        let (objects, mut writer, mut reader) = two_orders(&owner);
        let (writer_parent, reader_parent) = (writer.clone(), reader.clone());
        let mut two_inputs = payment(0xf1, &objects[1], &owner, &recipient, 3_800);
        let second = postfiat_types::OwnedObjectRef {
            id: objects[3].id.clone(),
            version: objects[3].version,
        };
        let order = transfer_order(&mut two_inputs);
        order.inputs.push(second.clone());
        order.outputs[1].value += objects[3].value;
        two_inputs.fence.inputs.push(second);
        let mut two_inputs = write(&mut writer, &mut reader, two_inputs);
        let later = write(
            &mut writer,
            &mut reader,
            payment(0xf2, &objects[5], &owner, &recipient, 2_600),
        );
        two_inputs.prior_objects[0].object.value += 5;
        two_inputs.prior_objects[1].object.value -= 5;
        let records = [two_inputs, later];

        // The positional rule alone, in the writer's own order.
        let mut by_position = writer.clone();
        records
            .iter()
            .rev()
            .try_for_each(|record| rollback_fastpay_speculative_effect(&mut by_position, record))
            .expect("the record alone conserves the total");
        assert_ne!(sorted(&by_position), sorted(&writer_parent));

        // By identity, in another order.
        let mut by_identity = reader.clone();
        assert!(undo_in_local_order(&mut by_identity, &records).expect("records"));
        assert!(require_committed_parent_owned_objects(&by_identity, &reader_parent).is_err());
    }

    /// The engine is active from block one or not configured at all, so no
    /// chain has it configured for a later height with another order rule
    /// before it.
    #[test]
    fn a_ledger_engine_height_other_than_block_one_is_not_a_valid_genesis() {
        for height in [0, 2, 1_000] {
            let mut genesis = Genesis::new_with_validator_count("order-rule", 6);
            genesis.ledger_engine_activation_height = Some(height);
            genesis.ledger_engine_row_version = Some(1);
            let error = genesis.validate().expect_err("height");
            assert_eq!(
                error,
                "unsupported ledger engine activation height or row version"
            );
        }
    }

    #[cfg(feature = "new-devnet-accounts")]
    fn issued_record(
        lock: u8,
        height: u64,
        certificate: postfiat_types::FastPayCertificateV1,
    ) -> FastPaySpeculativeEffectV1 {
        FastPaySpeculativeEffectV1 {
            fence: postfiat_types::FastPayVersionFenceV1 {
                committee_epoch: 1,
                decided_at_height: height - 1,
                decision: postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
                    order_digest: "66".repeat(48),
                    certificate_digest: format!("{lock:02x}").repeat(48),
                },
                inputs: certificate.inputs().to_vec(),
                lock_id: certificate.recovery().lock_id.clone(),
                schema: "postfiat.fastpay.version-fence.v1".to_string(),
                registry_root: "44".repeat(48),
                next_versions: Vec::new(),
                operation: match &certificate {
                    postfiat_types::FastPayCertificateV1::Transfer(_) => {
                        postfiat_types::FastPayOperationKindV1::Transfer
                    }
                    postfiat_types::FastPayCertificateV1::Unwrap(_) => {
                        postfiat_types::FastPayOperationKindV1::Unwrap
                    }
                },
                origin: postfiat_types::FastPayFenceOriginV1::Consensusless,
                certificate: Some(certificate),
            },
            prior_objects: Vec::new(),
            prior_unwrap_account: None,
            prior_issued_line: None,
            retained_tip: None,
        }
    }

    /// Called by the account-epoch fixture with a ledger that holds issued
    /// objects of one account. An issued transfer and an issued unwrap are
    /// applied in both sequences by a process holding one object order and
    /// undone by a process holding another.
    #[cfg(feature = "new-devnet-accounts")]
    pub(crate) fn assert_issued_rollback_accepts_another_object_order(
        parent: &LedgerState,
        transfer: &postfiat_types::OwnedTransferOrder,
        unwrap: &postfiat_types::OwnedUnwrapOrder,
        owner: &str,
        height: u64,
    ) {
        let recovery = |lock: u8| postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: Some(1),
            committee_epoch: 1,
            expires_at_height: height + 10,
            lock_id: format!("{lock:02x}").repeat(48),
            recovery_closes_at_height: height + 20,
            valid_from_height: height - 1,
            schema: "postfiat.fastpay.order-recovery.v1".to_string(),
        };
        let transfer = postfiat_types::FastPayCertificateV1::Transfer(
            postfiat_types::OwnedTransferCertificateV3 {
                order: postfiat_types::OwnedTransferOrderV3 {
                    domain: transfer.domain.clone(),
                    recovery: recovery(0x91),
                    inputs: transfer.inputs.clone(),
                    outputs: transfer.outputs.clone(),
                    fee: transfer.fee,
                    nonce: transfer.nonce,
                    memos: Vec::new(),
                },
                owner_pubkey_hex: owner.to_string(),
                owner_signature_hex: String::new(),
                votes: Vec::new(),
            },
        );
        let unwrap = postfiat_types::FastPayCertificateV1::Unwrap(
            postfiat_types::OwnedUnwrapCertificateV3 {
                order: postfiat_types::OwnedUnwrapOrderV3 {
                    domain: unwrap.domain.clone(),
                    recovery: recovery(0x92),
                    inputs: unwrap.inputs.clone(),
                    to_address: unwrap.to_address.clone(),
                    amount: unwrap.amount,
                    asset: unwrap.asset.clone(),
                    fee: unwrap.fee,
                    nonce: unwrap.nonce,
                    memos: Vec::new(),
                },
                owner_pubkey_hex: owner.to_string(),
                owner_signature_hex: String::new(),
                votes: Vec::new(),
            },
        );
        let forward = |ledger: &mut LedgerState, record: &FastPaySpeculativeEffectV1| {
            match record.fence.certificate.as_ref().expect("certificate") {
                postfiat_types::FastPayCertificateV1::Transfer(c) => {
                    postfiat_execution::apply_fastpay_transfer_v3_outputs(
                        ledger,
                        &c.order,
                        &c.owner_pubkey_hex,
                        false,
                        true,
                        Some(height),
                        postfiat_types::FastPayProfileRules::COMPACT,
                    )
                    .map(|_| ())
                }
                postfiat_types::FastPayCertificateV1::Unwrap(c) => {
                    postfiat_execution::apply_fastpay_unwrap_v3_outputs(
                        ledger,
                        &c.order,
                        &c.owner_pubkey_hex,
                        false,
                        true,
                        Some(height),
                        postfiat_types::FastPayProfileRules::COMPACT,
                    )
                    .map(|_| ())
                }
            }
            .expect("issued apply");
            ledger.fastpay_version_fences.push(record.fence.clone());
        };
        let mut old_rule_errors = Vec::new();
        for sequence in [[&transfer, &unwrap], [&unwrap, &transfer]] {
            let mut writer = parent.clone();
            let mut reader = parent.clone();
            reader.owned_objects = postfiat_types::ledger_vec(
                parent
                    .owned_objects
                    .iter()
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            let reader_parent = reader.clone();
            let mut records = Vec::new();
            for (lock, certificate) in sequence.into_iter().enumerate() {
                let mut record = issued_record(0x91 + lock as u8, height, certificate.clone());
                record.prior_objects =
                    prior_objects_for_fastpay_inputs(&writer, &record.fence.inputs).expect("prior");
                if let postfiat_types::FastPayCertificateV1::Unwrap(c) = certificate {
                    record.prior_unwrap_account = writer.account(&c.order.to_address).cloned();
                    record.prior_issued_line = writer
                        .trustlines
                        .iter()
                        .find(|line| {
                            line.account == c.order.to_address && line.asset_id == c.order.asset
                        })
                        .cloned();
                }
                forward(&mut writer, &record);
                forward(&mut reader, &record);
                records.push(record);
            }
            assert_eq!(sorted(&writer), sorted(&reader));

            let mut own = writer.clone();
            for record in records.iter().rev() {
                rollback_fastpay_speculative_effect(&mut own, record).expect("own order");
            }
            assert_eq!(own, *parent);

            let mut positional = reader.clone();
            let error = records
                .iter()
                .rev()
                .try_for_each(|record| rollback_fastpay_speculative_effect(&mut positional, record))
                .expect_err("positions from another order cannot be inverted by position");
            old_rule_errors.push(error.to_string());

            let mut fixed = reader.clone();
            for record in records.iter().rev() {
                rollback_fastpay_speculative_effect_in_local_order(&mut fixed, record)
                    .expect("rollback");
            }
            assert_eq!(sorted(&fixed), sorted(&reader_parent));
            // The recipient's trustline is the parent's again; another
            // balance, or a missing line, is refused.
            let postfiat_types::FastPayCertificateV1::Unwrap(unwrapped) = &unwrap else {
                unreachable!()
            };
            let line = (
                unwrapped.order.to_address.as_str(),
                unwrapped.order.asset.as_str(),
            );
            let lines = BTreeSet::from([line]);
            require_committed_parent_trustlines(&fixed, &reader_parent, &lines).expect("line");
            let position = fixed
                .trustline_for_account_asset_position(line.0, line.1)
                .expect("recipient trustline");
            let mut stale = fixed.clone();
            stale.trustlines[position].balance += 1;
            let mut absent = fixed.clone();
            absent.trustlines.remove(position);
            for wrong in [&stale, &absent] {
                assert_eq!(
                    require_committed_parent_trustlines(wrong, &reader_parent, &lines)
                        .expect_err("trustline")
                        .to_string(),
                    "FastPay rollback does not restore the committed parent's recipient trustline"
                );
            }
            fixed.owned_objects = reader_parent.owned_objects.clone();
            assert_eq!(fixed, reader_parent);

            // The last created object changed: refused, nothing written.
            let mut tampered = reader.clone();
            let last = tampered.owned_objects.len() - 1;
            tampered.owned_objects[last].value += 1;
            let before = tampered.clone();
            assert!(rollback_fastpay_speculative_effect_in_local_order(
                &mut tampered,
                records.last().unwrap()
            )
            .is_err());
            assert_eq!(tampered, before);
        }
        assert_eq!(
            old_rule_errors,
            ["FastPay issued rollback replay: DuplicateOutput"; 2]
        );
    }
}
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(crate) use process_local_order_rollback_tests::assert_issued_rollback_accepts_another_object_order;

/// Tests only: in the journal of `data_dir`, move `delta` atoms from the
/// second recorded input of the first two-input record to its first.
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(crate) fn shift_two_recorded_input_values_for_test(
    data_dir: &std::path::Path,
    delta: u64,
) -> io::Result<()> {
    let mut journal = read_fastpay_speculative_journal(data_dir)?;
    let record = journal
        .effects
        .iter_mut()
        .find(|record| record.prior_objects.len() == 2)
        .ok_or_else(|| fastpay_invalid_data("no two-input record"))?;
    record.prior_objects[0].object.value += delta;
    record.prior_objects[1].object.value -= delta;
    rewrite_fastpay_wal_compacted(data_dir, &journal).map(drop)
}

/// Model a retained journal from before direct admission required a certified
/// input. Verify and execute the signed child and persist its actual inverse.
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(crate) fn retain_pending_child_for_test(
    store: &NodeStore,
    cert: &postfiat_types::OwnedTransferCertificateV3,
) {
    let mut ledger = read_fastpay_ledger(store).unwrap();
    let prior_objects = prior_objects_for_fastpay_inputs(&ledger, &cert.order.inputs).unwrap();
    let height = fastpay_height(store).unwrap();
    let committee = active_fastpay_recovery_committee(&ledger, height).unwrap();
    let policy = fastpay_recovery_policy(&ledger).unwrap();
    let rules = crate::block_replay_wallet::FastPayFenceRules::at(
        &store.read_genesis().unwrap(),
        &store.read_governance().unwrap(),
        next_block_height(height),
    );
    let context = postfiat_execution::FastPayRecoveryVerificationContext {
        validator_public_keys: &committee.validator_public_keys(),
        expected_domain: &committee.certificate_domain(),
        committee_epoch: committee.committee_epoch,
        policy: &policy,
        quorum: committee.quorum,
        strict_votes: rules.strict_votes_for_direct_apply(cert.order.recovery.expires_at_height),
        profile_rules: rules.profile,
    };
    postfiat_execution::apply_owned_transfer_certificate_v3(&mut ledger, cert, context, height)
        .unwrap();
    let effect = FastPaySpeculativeEffectV1 {
        fence: ledger.fastpay_version_fences.last().unwrap().clone(),
        prior_objects,
        prior_unwrap_account: None,
        prior_issued_line: None,
        retained_tip: None,
    };
    retain_fastpay_speculative_effect(store, &ledger, effect, None).unwrap();
    invalidate_fastpay_ledger_cache(store.data_dir());
}
