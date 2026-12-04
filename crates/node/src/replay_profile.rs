//! Opt-in per-block cost profile of `verify-blocks`.
//!
//! On only when `POSTFIAT_REPLAY_PROFILE_DIR` names a folder. Then every
//! replayed block adds one row to `blocks.tsv`: its execution and state-root
//! time, and for each current-state record (ledger, governance, shielded,
//! bridge) its size and the cost to encode, decode and write it the way the
//! store does. Every `POSTFIAT_REPLAY_PROFILE_FIELDS_EVERY` blocks (default
//! 25) and at the last block, `fields.tsv` gets the count and encoded size of
//! every top-level ledger field. The profile only reads the replayed state.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use postfiat_storage::transactional::CurrentStateRecordProbe;
use postfiat_types::{BlockRecord, BridgeState, GovernanceState, LedgerState, ShieldedState};
use serde::{de::DeserializeOwned, Serialize};

pub(crate) const PROFILE_DIR_ENV: &str = "POSTFIAT_REPLAY_PROFILE_DIR";
pub(crate) const FIELDS_EVERY_ENV: &str = "POSTFIAT_REPLAY_PROFILE_FIELDS_EVERY";
const DEFAULT_FIELDS_EVERY: u64 = 25;
const BLOCKS_FILE: &str = "blocks.tsv";
const FIELDS_FILE: &str = "fields.tsv";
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
        fs::create_dir_all(&dir)?;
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
        postfiat_storage::atomic_write(self.dir.join(format!("{name}.json")), &bytes)?;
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
