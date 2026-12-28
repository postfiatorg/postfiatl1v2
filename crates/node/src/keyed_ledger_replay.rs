//! Paired, offline measurements on the same locally executed historical block.
use super::*;
use postfiat_state_engine::{bare_root, wrap, Block, Config, Engine, Hash, Limits, Origin};
use postfiat_storage::transactional::block_work_counts::LedgerWorkFixture;
use postfiat_types::keyed_ledger::{entries, Mirror};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static REVERSE: Cell<bool> = const { Cell::new(false) };
    static APPLICATION_ORDER: std::cell::RefCell<BTreeMap<u64,Vec<String>>> = const {std::cell::RefCell::new(BTreeMap::new())};
    static RECEIPTS: std::cell::RefCell<BTreeMap<u64, Vec<Receipt>>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    static REORDERED_BLOCKS: Cell<usize> = const { Cell::new(0) };
    static ROOTS: std::cell::RefCell<Vec<Hash>> = const {std::cell::RefCell::new(Vec::new())};
}
pub(super) fn reversed() -> bool {
    REVERSE.get()
}

/// Observe the sequence at successful certificate application, before the
/// historical transaction batch or projection can change a local vector.
pub(super) fn compare_effect_order(height: u64, sequence: Vec<String>) {
    if sequence.len() < 2 {
        return;
    }
    APPLICATION_ORDER.with_borrow_mut(|orders| {
        if reversed() {
            let forward = orders.remove(&height).expect("forward application order");
            let changed = forward != sequence;
            println!("LEDGER_ORDER {height},{}", u8::from(changed));
            if changed {
                REORDERED_BLOCKS.set(REORDERED_BLOCKS.get() + 1);
            }
        } else {
            assert!(orders.insert(height, sequence).is_none());
        }
    });
}

const EVENTS: [&str; 7] = [
    "interpreter finished",
    "parent paths checked",
    "parent values checked",
    "record encoded",
    "tree staged",
    "journal append",
    "journal sync",
];

#[derive(Default)]
struct PhaseTimes(Arc<Mutex<Vec<(&'static str, Instant)>>>);

impl PhaseTimes {
    fn observe(&self, config: Config) -> Config {
        let log = self.0.clone();
        config.with_io_hook(move |event| {
            if EVENTS.contains(&event) {
                log.lock().unwrap().push((event, Instant::now()));
            }
            Ok(())
        })
    }
    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
    fn microseconds_since(&self, mut previous: Instant) -> String {
        let mut times = self.0.lock().unwrap();
        assert!(times.iter().map(|(name, _)| *name).eq(EVENTS));
        times
            .drain(..)
            .map(|(_, t)| {
                let us = (t - previous).as_micros();
                previous = t;
                us.to_string()
            })
            .collect::<Vec<_>>()
            .join(",")
    }
}

pub(super) struct Probe {
    mirror: Mirror,
    engine: Engine,
    pending: Arc<Mutex<Option<Block>>>,
    baseline: Option<LedgerWorkFixture>,
    capture: Option<PathBuf>,
    phases: PhaseTimes,
    _directory: tempfile::TempDir,
}

fn hash(s: &str) -> io::Result<Hash> {
    postfiat_crypto_provider::hex_to_bytes(s)
        .map_err(invalid_data)?
        .try_into()
        .map_err(|_| io::Error::other("invalid digest length"))
}

impl Probe {
    pub(super) fn start(genesis: &Genesis, ledger: &mut LedgerState) -> io::Result<Option<Self>> {
        if !ENABLED.get() {
            return Ok(None);
        }
        let directory = tempfile::tempdir()?;
        let capture = std::env::var_os("POSTFIAT_LEDGER_HEIGHT_2000_CAPTURE")
            .map(PathBuf::from)
            .filter(|_| !reversed());
        // Do not put a full redb ledger write and sync between timed engine commits.
        // Historical paired measurements can still be reproduced explicitly.
        let baseline =
            if std::env::var_os("POSTFIAT_LEDGER_PAIRED_BASELINE").is_some() && !reversed() {
                Some(LedgerWorkFixture::create(
                    &directory.path().join("whole"),
                    ledger,
                )?)
            } else {
                None
            };
        let rows = entries(ledger)?;
        let digest = hash(&genesis_hash(genesis))?;
        let root = bare_root(&rows)?;
        let config = Config::new(
            Origin {
                chain_id: genesis.chain_id.as_bytes().to_vec(),
                genesis_digest: digest,
                version: genesis.protocol_version,
                parent_id: digest,
                wrapped_root: wrap(
                    genesis.chain_id.as_bytes(),
                    &digest,
                    genesis.protocol_version,
                    &root,
                )?,
            },
            Limits {
                record: 128 << 20,
                stage: 256 << 20,
                // The verifier keeps the imported block log and certificates resident.
                resident: 8usize << 30,
                leases: 8,
                disk_reserve: 0,
            },
            &[0; 32],
        )?;
        let phases = PhaseTimes::default();
        let config = if !reversed() {
            phases.observe(config)
        } else {
            config
        };
        let pending: Arc<Mutex<Option<Block>>> = Arc::default();
        let slot = pending.clone();
        // The replay verifier supplies execution. Historical certificates sign
        // the old root; this probe never interprets them as signatures on SBK1.
        let engine = Engine::create(
            &directory.path().join("rows"),
            config,
            rows.into_iter(),
            move |_, e| {
                let block = slot
                    .lock()
                    .unwrap()
                    .take()
                    .ok_or_else(|| io::Error::other("no locally executed block"))?;
                if e != block.id {
                    return Err(io::Error::other("archive block ID mismatch"));
                }
                Ok(block)
            },
            None,
        )?;
        let (restored, _) = crate::keyed_ledger::restore_ledger(&engine.view()?)?;
        if entries(&restored)? != entries(ledger)? {
            return Err(io::Error::other(
                "restored genesis differs from replay origin",
            ));
        }
        // Retain the historical execution layout for byte-exact legacy replay.
        let mirror = Mirror::new(ledger)?;
        Ok(Some(Self {
            mirror,
            engine,
            pending,
            baseline,
            capture,
            phases,
            _directory: directory,
        }))
    }

    pub(super) fn reload_parent(&mut self) -> io::Result<LedgerState> {
        let (ledger, mirror) = crate::keyed_ledger::restore_ledger(&self.engine.view()?)?;
        self.mirror = mirror;
        Ok(ledger)
    }

    pub(super) fn compare_receipts(&self, height: u64, receipts: &[Receipt]) {
        RECEIPTS.with_borrow_mut(|saved| {
            if reversed() {
                assert_eq!(
                    saved.remove(&height).as_deref(),
                    Some(receipts),
                    "reloaded receipts at height {height}"
                );
            } else {
                assert!(saved.insert(height, receipts.to_vec()).is_none());
            }
        });
    }

    pub(super) fn restored_effects(
        &self,
        shielded: &ShieldedState,
        effects: &[postfiat_types::FastPayVersionFenceV1],
        fee_activation: crate::block_replay_wallet::FastPayFenceRules,
    ) -> io::Result<LedgerState> {
        let (child, parent) = crate::keyed_ledger::restore_fastpay_candidate(
            &self.engine.view()?,
            shielded,
            effects,
            fee_activation,
        )?;
        let delta = parent.pending_attached(&child)?;
        let mut applied = parent.rows().clone();
        for (key, change) in delta {
            match change {
                Some(v) => {
                    applied.insert(key, v);
                }
                None => {
                    applied.remove(&key);
                }
            }
        }
        assert!(
            applied == entries(&child)?,
            "recovered epoch omitted FastPay writes"
        );
        Ok(child)
    }

    pub(super) fn check_archive_tip(&self, live: &LedgerState) -> io::Result<()> {
        let rows = entries(live)?;
        let view = self.engine.view()?;
        assert!(
            &rows == self.mirror.rows(),
            "archive producer rows differ from replay tip"
        );
        assert_eq!(
            bare_root(rows)?,
            view.root(),
            "archive producer root differs from replay tip"
        );
        println!(
            "LEDGER_ARCHIVE_TIP {} {} {}",
            view.height(),
            view.rows(),
            postfiat_crypto_provider::bytes_to_hex(&view.root())
        );
        Ok(())
    }

    pub(super) fn block(
        &mut self,
        block: &BlockRecord,
        ledger: &mut LedgerState,
        root_time: Duration,
    ) -> io::Result<()> {
        let height = block.header.height;
        let id = hash(&block.header.block_hash)?;
        let view = self.engine.view()?;
        let parent = if height == 1 {
            view.id()
        } else {
            hash(&block.header.parent_hash)?
        };
        // Save the actual parent and executed delta for repeated warm commits.
        // Capture I/O is outside the timed interval.
        if let Some(path) = self.capture.as_ref().filter(|_| height == 2000) {
            let mut file = io::BufWriter::new(std::fs::File::create_new(path.join("parent.cbor"))?);
            serde_cbor::to_writer(&mut file, self.mirror.rows()).map_err(invalid_data)?;
            io::Write::flush(&mut file)?;
        }
        let sample_root = [100, 1000, 2000, 2259].contains(&height);
        let predicted =
            if sample_root {
                let delta = self.mirror.pending(ledger)?;
                Some(self.engine.preview_wrapped_root(
                    view.version(),
                    crate::keyed_ledger::engine_changes(delta),
                )?)
            } else {
                None
            };
        // Preview is an independent proposal calculation outside the submit timer.
        self.phases.clear();
        let started = Instant::now();
        let mut projected = started;
        let mut captured = Duration::ZERO;
        let delta = self.mirror.advance_after(ledger, |delta| {
            projected = Instant::now();
            if let Some(path) = self.capture.as_ref().filter(|_| height == 2000) {
                let mut file =
                    io::BufWriter::new(std::fs::File::create_new(path.join("changes.cbor"))?);
                serde_cbor::to_writer(&mut file, delta).map_err(invalid_data)?;
                io::Write::flush(&mut file)?;
                captured = projected.elapsed();
            }
            *self.pending.lock().unwrap() = Some(Block {
                height,
                parent,
                id,
                version: view.version(),
                prior: view.checkpoint(),
                due: false,
                signed_root: None,
                receipts: vec![],
                changes: crate::keyed_ledger::engine_changes(delta.clone()),
            });
            drop(view);
            self.engine.submit(height, id, &id)?;
            Ok(())
        })?;
        let count = delta.len();
        let fields: std::collections::BTreeSet<u8> = delta.keys().map(|k| k[0]).collect();
        let keyed = started.elapsed() - captured;
        if !reversed() {
            let times = self.phases.microseconds_since(projected + captured);
            println!(
                "LEDGER_PHASE_US {height},{count},{},{},{}",
                (projected - started).as_micros(),
                times,
                keyed.as_micros()
            );
        }
        let started = Instant::now();
        if let Some(baseline) = &self.baseline {
            baseline.step(ledger)?;
        }
        let whole = started.elapsed();

        let view = self.engine.view()?;
        let actual = view.root();
        if reversed() {
            ROOTS.with_borrow(|roots| {
                assert_eq!(
                    roots[height as usize - 1],
                    actual,
                    "different arrival-order post-block root at {height}"
                )
            });
            println!(
                "LEDGER_REVERSE {height},{}",
                postfiat_crypto_provider::bytes_to_hex(&actual)
            );
            return Ok(());
        }
        ROOTS.with_borrow_mut(|roots| roots.push(actual));
        println!(
            "LEDGER_ROOT {height},{},{}",
            block.fastpay_pre_state_effects.len(),
            postfiat_crypto_provider::bytes_to_hex(&actual)
        );
        let full = entries(ledger)?;
        assert_eq!(view.rows(), full.len() as u64, "row count at {height}");
        view.visit(|k, v| {
            if full.get(k).map(Vec::as_slice) != Some(v) {
                return Err(io::Error::other(format!(
                    "different row at height {height}, key {k:?}"
                )));
            }
            Ok(())
        })?;
        if let Some(predicted) = predicted {
            assert_eq!(
                predicted,
                view.wrapped(),
                "unsigned proposal root at {height}"
            );
            assert_eq!(
                crate::keyed_ledger::full_root(ledger)?,
                view.root(),
                "full root at {height}"
            );
            assert!(
                entries(&postfiat_types::keyed_ledger::decode(&full)?)? == full,
                "round trip at {height}"
            );
        }
        if self.baseline.is_none() {
            return Ok(());
        }
        let fields = fields
            .into_iter()
            .map(|tag| {
                postfiat_types::keyed_ledger::FIELDS
                    .iter()
                    .find(|f| f.0 == (tag & 127))
                    .unwrap()
                    .1
            })
            .collect::<Vec<_>>()
            .join("|");
        println!(
            "LEDGER_ROW {height},{count},{},{},{},{fields}",
            keyed.as_micros(),
            whole.as_micros(),
            root_time.as_micros()
        );
        Ok(())
    }
}

#[test]
#[ignore = "requires the imported 2259-block public archive"]
fn archived_ledger_rows() {
    let path = std::env::var_os("POSTFIAT_LEDGER_ARCHIVE").expect("imported archive path");
    let store = NodeStore::try_new_read_only(PathBuf::from(path)).unwrap();
    ENABLED.set(true);
    ROOTS.with_borrow_mut(Vec::clear);
    REORDERED_BLOCKS.set(0);
    APPLICATION_ORDER.with_borrow_mut(BTreeMap::clear);
    for reverse in [false, true] {
        REVERSE.set(reverse);
        let report = crate::block_replay_wallet::verify_blocks_read_only(&store).unwrap();
        assert!(report.verified);
        assert_eq!(report.block_count, 2259);
    }
    assert!(RECEIPTS.with_borrow(BTreeMap::is_empty));
    assert_eq!(ROOTS.with_borrow(Vec::len), 2259);
    assert!(APPLICATION_ORDER.with_borrow(BTreeMap::is_empty));
    assert!(
        REORDERED_BLOCKS.get() > 0,
        "neither history changed any actual application order"
    );
    REVERSE.set(false);
    ENABLED.set(false);
}

#[test]
#[ignore = "requires real parent.cbor and changes.cbor saved by the archive test"]
fn repeated_height_2000_storage() -> io::Result<()> {
    use postfiat_types::keyed_ledger::{Changes, Rows};
    let capture = PathBuf::from(
        std::env::var_os("POSTFIAT_LEDGER_HEIGHT_2000_CAPTURE").expect("capture directory"),
    );
    let read = |file| std::fs::File::open(capture.join(file)).map(io::BufReader::new);
    let parent: Rows = serde_cbor::from_reader(read("parent.cbor")?).map_err(invalid_data)?;
    let forward: Changes = serde_cbor::from_reader(read("changes.cbor")?).map_err(invalid_data)?;
    assert_eq!(forward.len(), 2);
    assert_eq!(forward.keys().map(|k| k[0]).collect::<Vec<_>>(), [1, 27]);
    let undo: Changes = forward
        .keys()
        .map(|k| (k.clone(), parent.get(k).cloned()))
        .collect();
    let genesis = [0; 48];
    let chain = b"height-2000-storage-fixture";
    let initial = wrap(chain, &genesis, 1, &bare_root(&parent)?)?;
    let mut next = parent.clone();
    for (key, value) in &forward {
        if let Some(v) = value {
            next.insert(key.clone(), v.clone());
        } else {
            next.remove(key);
        }
    }
    let updated = wrap(chain, &genesis, 1, &bare_root(next)?)?;
    let phases = PhaseTimes::default();
    let config = Config::new(
        Origin {
            chain_id: chain.to_vec(),
            genesis_digest: genesis,
            version: 1,
            parent_id: genesis,
            wrapped_root: initial,
        },
        Limits {
            record: 1 << 20,
            stage: 8 << 20,
            resident: 2usize << 30,
            leases: 8,
            disk_reserve: 0,
        },
        &[0; 32],
    )?;
    let config = phases.observe(config);
    let dir = tempfile::tempdir()?;
    let mut db = Engine::create(
        &dir.path().join("rows"),
        config,
        parent.into_iter(),
        move |view, evidence| {
            let h = view.height() + 1;
            if evidence != h.to_be_bytes() {
                return Err(io::Error::other("unexpected fixture height"));
            }
            let (delta, root) = if h % 2 == 1 {
                (&forward, updated)
            } else {
                (&undo, initial)
            };
            Ok(Block {
                height: h,
                parent: view.id(),
                id: [h as u8; 48],
                version: 1,
                prior: view.checkpoint(),
                due: true,
                receipts: vec![],
                signed_root: Some(root),
                changes: crate::keyed_ledger::engine_changes(delta.clone()),
            })
        },
        None,
    )?;
    for h in 1..=120u64 {
        let start = Instant::now();
        db.submit(h, [h as u8; 48], &h.to_be_bytes())?;
        let total = start.elapsed();
        let durations = phases.microseconds_since(start);
        if h % 2 == 1 {
            println!("STORAGE_REPEAT_US {h},{},{}", durations, total.as_micros());
        }
    }
    Ok(())
}
