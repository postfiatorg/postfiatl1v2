//! Opt-in per-block cost profile of `verify-blocks`.
//!
//! On only when `POSTFIAT_REPLAY_PROFILE_DIR` names a folder. Then every
//! replayed block adds one row to `blocks.tsv`: its execution and state-root
//! time, and for each current-state record (ledger, governance, shielded,
//! bridge) its size and the cost to encode, decode and write it the way the
//! store does. Every `POSTFIAT_REPLAY_PROFILE_FIELDS_EVERY` blocks (default
//! 25) and at the last block, `fields.tsv` gets the count and encoded size of
//! every top-level ledger field. After the replay, `tip.tsv` times the
//! validator's whole-ledger operations on the store at its tip. The profile
//! only reads the replayed state and the store.
//!
//! The variable is meant for `verify-blocks`, but while it is set every
//! replay in the process reads it (payment finality, export proofs and
//! storage migration replay too). So the profile takes only a folder that does
//! not exist or is empty, refuses a node's data folder by name, and names its
//! own files apart from a node's (`record-ledger.json`, `current-state-probe.*`,
//! the tip's FastPay sidecar under `sidecar-probe/`). With the profile on, an
//! error inside the profile fails the replay.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use postfiat_storage::transactional::CurrentStateRecordProbe;
use postfiat_storage::NodeStore;
use postfiat_types::{
    BlockRecord, BridgeState, FastPayFenceOriginV1, FastPayRecoveryCommitmentVersion,
    FastPayRecoveryDecisionV1, GovernanceState, LedgerState, ShieldedState,
};
use serde::{de::DeserializeOwned, Serialize};

pub(crate) const PROFILE_DIR_ENV: &str = "POSTFIAT_REPLAY_PROFILE_DIR";
pub(crate) const FIELDS_EVERY_ENV: &str = "POSTFIAT_REPLAY_PROFILE_FIELDS_EVERY";
const DEFAULT_FIELDS_EVERY: u64 = 25;
const BLOCKS_FILE: &str = "blocks.tsv";
const FIELDS_FILE: &str = "fields.tsv";
const TIP_FILE: &str = "tip.tsv";
const RECORD_FILE_PREFIX: &str = "record-";
const SIDECAR_DIR: &str = "sidecar-probe";
/// Files of a node's data folder: a profile folder holding one is refused by
/// name (any other non-empty folder is refused too).
const NODE_STORE_FILES: [&str; 10] = [
    postfiat_storage::GENESIS_FILE,
    postfiat_storage::LEDGER_FILE,
    postfiat_storage::GOVERNANCE_FILE,
    postfiat_storage::SHIELDED_FILE,
    postfiat_storage::BRIDGE_FILE,
    postfiat_storage::NODE_STATE_FILE,
    postfiat_storage::CHAIN_TIP_FILE,
    postfiat_storage::BLOCKS_FILE,
    postfiat_storage::transactional::TRANSACTIONAL_GENERATION_POINTER_FILE,
    postfiat_storage::backend_mode::STORAGE_BACKEND_MODE_FILE,
];
const TIP_REPEATS: usize = 5;
const RECORDS: [&str; 4] = ["ledger", "governance", "shielded", "bridge"];
const RECORD_COLUMNS: [&str; 5] = [
    "bytes",
    "encode_ms",
    "decode_ms",
    "redb_write_ms",
    "file_write_ms",
];

#[cfg(test)]
thread_local! {
    /// Test-only profile folder for the current thread, so a test does not
    /// set the process environment under other tests.
    pub(crate) static TEST_PROFILE_DIR: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// The profile of one replay; does nothing when off.
pub(crate) struct ReplayProfile(Option<Recorder>);

struct Recorder {
    dir: PathBuf,
    probe: CurrentStateRecordProbe,
    blocks: BufWriter<File>,
    fields: BufWriter<File>,
    fields_every: u64,
    last_height: u64,
    row: Option<BlockRow>,
}

struct BlockRow {
    height: u64,
    receipts: usize,
    fastpay_effects: usize,
    started: Instant,
    execute: Duration,
    state_root_started: Option<Instant>,
    state_root: Duration,
    root_version: u8,
    profile: Duration,
    records: Vec<String>,
}

impl ReplayProfile {
    pub(crate) fn from_env(last_height: u64) -> io::Result<Self> {
        let Some(dir) = configured_dir() else {
            return Ok(Self(None));
        };
        let fields_every = match std::env::var(FIELDS_EVERY_ENV) {
            Ok(value) => value
                .parse::<u64>()
                .ok()
                .filter(|every| *every > 0)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{FIELDS_EVERY_ENV} must be a positive integer"),
                    )
                })?,
            Err(_) => DEFAULT_FIELDS_EVERY,
        };
        claim_empty_dir(&dir)?;
        let mut blocks = BufWriter::new(File::create(dir.join(BLOCKS_FILE))?);
        let record_columns = RECORDS.iter().flat_map(|record| {
            RECORD_COLUMNS
                .iter()
                .map(move |column| format!("{record}_{column}"))
        });
        let header = [
            "height",
            "receipts",
            "fastpay_effects",
            "root_version",
            "execute_ms",
            "state_root_ms",
            "loop_ms",
            "profile_ms",
        ]
        .map(String::from)
        .into_iter()
        .chain(record_columns)
        .collect::<Vec<_>>();
        writeln!(blocks, "{}", header.join("\t"))?;
        let mut fields = BufWriter::new(File::create(dir.join(FIELDS_FILE))?);
        writeln!(fields, "height\tfield\tcount\tbytes")?;
        Ok(Self(Some(Recorder {
            probe: CurrentStateRecordProbe::create(&dir)?,
            dir,
            blocks,
            fields,
            fields_every,
            last_height,
            row: None,
        })))
    }

    /// Start a block; the previous block's row is complete.
    pub(crate) fn begin_block(&mut self, block: &BlockRecord) -> io::Result<()> {
        let Some(recorder) = self.0.as_mut() else {
            return Ok(());
        };
        recorder.write_row()?;
        recorder.row = Some(BlockRow {
            height: block.header.height,
            receipts: block.receipt_ids.len(),
            fastpay_effects: block.fastpay_pre_state_effects.len(),
            started: Instant::now(),
            execute: Duration::ZERO,
            state_root_started: None,
            state_root: Duration::ZERO,
            root_version: 0,
            profile: Duration::ZERO,
            records: Vec::new(),
        });
        Ok(())
    }

    /// The block's FastPay pre-state effects and transactions are applied.
    pub(crate) fn executed(&mut self) {
        if let Some(row) = self.row() {
            row.execute = row.started.elapsed();
        }
    }

    pub(crate) fn state_root_started(&mut self) {
        if let Some(row) = self.row() {
            row.state_root_started = Some(Instant::now());
        }
    }

    /// The block's state root is computed: measure the records it covers.
    pub(crate) fn state_root_done(
        &mut self,
        root_version: u8,
        ledger: &LedgerState,
        governance: &GovernanceState,
        shielded: &ShieldedState,
        bridge: &BridgeState,
    ) -> io::Result<()> {
        let Some(recorder) = self.0.as_mut() else {
            return Ok(());
        };
        let Some(row) = recorder.row.as_mut() else {
            return Ok(());
        };
        let started = Instant::now();
        row.state_root = row
            .state_root_started
            .map_or(Duration::ZERO, |root_started| started - root_started);
        row.root_version = root_version;
        let height = row.height;
        let mut records = recorder.measure(RECORDS[0], ledger)?;
        records.extend(recorder.measure(RECORDS[1], governance)?);
        records.extend(recorder.measure(RECORDS[2], shielded)?);
        records.extend(recorder.measure(RECORDS[3], bridge)?);
        if height % recorder.fields_every == 0 || height == recorder.last_height {
            recorder.write_fields(height, ledger)?;
        }
        let row = recorder.row.as_mut().expect("row of the current block");
        row.records = records;
        row.profile = started.elapsed();
        Ok(())
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        let Some(mut recorder) = self.0 else {
            return Ok(());
        };
        recorder.write_row()?;
        recorder.blocks.flush()?;
        recorder.fields.flush()
    }

    fn row(&mut self) -> Option<&mut BlockRow> {
        self.0.as_mut().and_then(|recorder| recorder.row.as_mut())
    }
}

impl Recorder {
    /// Bytes, encode, decode, redb write and file write of one record.
    fn measure<T: Serialize + DeserializeOwned>(
        &self,
        name: &str,
        value: &T,
    ) -> io::Result<Vec<String>> {
        let started = Instant::now();
        let bytes = CurrentStateRecordProbe::encode(value)?;
        let encode = started.elapsed();
        let started = Instant::now();
        let decoded = CurrentStateRecordProbe::decode::<T>(&bytes)?;
        let decode = started.elapsed();
        drop(decoded);
        let started = Instant::now();
        self.probe.write(name, &bytes)?;
        let redb_write = started.elapsed();
        let started = Instant::now();
        let file = self.dir.join(format!("{RECORD_FILE_PREFIX}{name}.json"));
        postfiat_storage::atomic_write(file, &bytes)?;
        let file_write = started.elapsed();
        Ok(vec![
            bytes.len().to_string(),
            ms(encode),
            ms(decode),
            ms(redb_write),
            ms(file_write),
        ])
    }

    fn write_fields(&mut self, height: u64, ledger: &LedgerState) -> io::Result<()> {
        let serde_json::Value::Object(fields) = serde_json::to_value(ledger)? else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ledger is not a JSON object",
            ));
        };
        for (field, value) in &fields {
            let count = match value {
                serde_json::Value::Array(items) => items.len(),
                serde_json::Value::Object(entries) => entries.len(),
                serde_json::Value::Null => 0,
                _ => 1,
            };
            let bytes = serde_json::to_vec(value)?.len();
            writeln!(self.fields, "{height}\t{field}\t{count}\t{bytes}")?;
        }
        Ok(())
    }

    fn write_row(&mut self) -> io::Result<()> {
        let Some(row) = self.row.take() else {
            return Ok(());
        };
        let looped = row.started.elapsed().saturating_sub(row.profile);
        writeln!(
            self.blocks,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.height,
            row.receipts,
            row.fastpay_effects,
            row.root_version,
            ms(row.execute),
            ms(row.state_root),
            ms(looped),
            ms(row.profile),
            row.records.join("\t"),
        )
    }
}

/// With the profile on, time on `store` (the replayed store, at its tip) the
/// whole-ledger operations of a validator's block path, `TIP_REPEATS` times
/// each, through the node's own functions. The sidecar goes to the profile
/// folder; nothing is written to the store.
pub(crate) fn probe_tip(store: &NodeStore) -> io::Result<()> {
    let Some(dir) = configured_dir() else {
        return Ok(());
    };
    if !dir.join(BLOCKS_FILE).is_file() {
        return Err(profile_dir_error(&dir, "holds no profile of this replay"));
    }
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let ledger = store.read_ledger()?;
    let shielded = store.read_shielded()?;
    let bridge = store.read_bridge()?;
    let tip_root = store.read_chain_tip()?.state_root;
    let anchored_scan = ledger
        .fastpay_version_fences
        .iter()
        .filter(|fence| {
            fence.origin == FastPayFenceOriginV1::Consensusless
                && matches!(fence.decision, FastPayRecoveryDecisionV1::Confirmed { .. })
        })
        .count();
    let unanchored =
        crate::block_replay_wallet::fastpay_pre_state_effects_for_next_block(store, &ledger)?.len();
    let version =
        FastPayRecoveryCommitmentVersion::for_committees(&ledger.fastpay_recovery_committees)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let fits = postfiat_storage::validate_state_file_value_size("ledger", &ledger).is_ok();
    let mut tip = BufWriter::new(File::create(dir.join(TIP_FILE))?);
    writeln!(tip, "operation\trepeats\tmedian_ms\tmin_ms\tmax_ms\tnote")?;
    timed(
        &mut tip,
        "read_fastpay_ledger",
        "lease, tip, redb get + HMAC check + decode, speculative journal",
        || crate::fastpay_recovery_node::read_fastpay_ledger(store),
    )?;
    timed(
        &mut tip,
        "NodeStore::read_ledger",
        "redb get + HMAC check + decode",
        || store.read_ledger(),
    )?;
    timed(
        &mut tip,
        "fastpay_pre_state_effects_for_next_block",
        &format!(
            "one call: {anchored_scan} anchor reads (Consensusless + Confirmed) of {} fences; {unanchored} unanchored",
            ledger.fastpay_version_fences.len()
        ),
        || crate::block_replay_wallet::fastpay_pre_state_effects_for_next_block(store, &ledger),
    )?;
    timed(
        &mut tip,
        "validate_state_file_value_size",
        &format!("ledger, pretty JSON into a byte counter; fits: {fits}"),
        || Ok(postfiat_storage::validate_state_file_value_size("ledger", &ledger).is_ok()),
    )?;
    if store.transactional_storage_active()? {
        let meta = store.transactional_store()?.meta()?;
        let sidecar_dir = dir.join(SIDECAR_DIR);
        fs::create_dir(&sidecar_dir)?;
        timed(
            &mut tip,
            "write_fastpay_ledger_snapshot_sidecar",
            "the commit path's function, into the profile's sidecar-probe folder",
            || {
                crate::fastpay_recovery_node::write_fastpay_ledger_snapshot_sidecar(
                    &sidecar_dir,
                    &meta,
                    &ledger,
                    &genesis,
                    governance.fastpay_fee_v1_activation_height(),
                    unanchored,
                )
            },
        )?;
    } else {
        writeln!(
            tip,
            "write_fastpay_ledger_snapshot_sidecar\t0\t\t\t\tnot run: no transactional store"
        )?;
    }
    let mut root = String::new();
    timed(
        &mut tip,
        "replicated_state_root_of_parts",
        &format!("tip state; FastPay recovery commitment {version:?} (V2 hashes each fence's full certificate)"),
        || {
            root = crate::lifecycle_queries::replicated_state_root_of_parts(
                store,
                &genesis,
                &governance,
                &ledger,
                &shielded,
                &bridge,
            )?;
            Ok(())
        },
    )?;
    if root != tip_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "tip probe state root differs from the chain tip",
        ));
    }
    tip.flush()
}

/// Run `operation` `TIP_REPEATS` times; drop each result outside the timing.
fn timed<T>(
    out: &mut impl Write,
    name: &str,
    note: &str,
    mut operation: impl FnMut() -> io::Result<T>,
) -> io::Result<()> {
    let mut samples = Vec::with_capacity(TIP_REPEATS);
    for _ in 0..TIP_REPEATS {
        let started = Instant::now();
        let result = operation()?;
        samples.push(started.elapsed());
        drop(result);
    }
    samples.sort();
    writeln!(
        out,
        "{name}\t{TIP_REPEATS}\t{}\t{}\t{}\t{note}",
        ms(samples[TIP_REPEATS / 2]),
        ms(samples[0]),
        ms(samples[TIP_REPEATS - 1])
    )
}

/// Create the profile folder, or take it if it exists and is empty.
fn claim_empty_dir(dir: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return fs::create_dir_all(dir),
        Err(error) => return Err(error),
    };
    if let Some(node_file) = entries
        .iter()
        .find(|name| NODE_STORE_FILES.iter().any(|node_file| name == node_file))
    {
        return Err(profile_dir_error(
            dir,
            &format!("holds `{}`, a node store file", node_file.to_string_lossy()),
        ));
    }
    if !entries.is_empty() {
        return Err(profile_dir_error(dir, "is not empty"));
    }
    Ok(())
}

fn profile_dir_error(dir: &Path, problem: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "{PROFILE_DIR_ENV} `{}` {problem}; name a new or empty folder",
            dir.display()
        ),
    )
}

fn configured_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_PROFILE_DIR.with(|dir| dir.borrow().clone()) {
        return Some(dir);
    }
    std::env::var_os(PROFILE_DIR_ENV)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

fn ms(duration: Duration) -> String {
    format!("{:.3}", duration.as_secs_f64() * 1e3)
}
