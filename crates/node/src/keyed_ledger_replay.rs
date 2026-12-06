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

thread_local! { static ENABLED: Cell<bool> = const { Cell::new(false) }; }

pub(super) struct Probe {
    mirror: Mirror,
    engine: Engine,
    pending: Arc<Mutex<Option<Block>>>,
    baseline: LedgerWorkFixture,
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
        let baseline = LedgerWorkFixture::create(&directory.path().join("whole"), ledger)?;
        let mirror = Mirror::new(ledger)?;
        let digest = hash(&genesis_hash(genesis))?;
        let root = bare_root(mirror.rows())?;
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
        let pending: Arc<Mutex<Option<Block>>> = Arc::default();
        let slot = pending.clone();
        // The replay verifier supplies execution. Historical certificates sign
        // the old root; this probe never interprets them as signatures on SBK1.
        let engine = Engine::create(
            &directory.path().join("rows"),
            config,
            mirror.rows().clone().into_iter(),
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
        Ok(Some(Self {
            mirror,
            engine,
            pending,
            baseline,
            _directory: directory,
        }))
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
        let started = Instant::now();
        let delta = self.mirror.advance(ledger)?;
        let count = delta.len();
        let fields: std::collections::BTreeSet<u8> = delta.keys().map(|k| k[0]).collect();
        let changes = crate::keyed_ledger::engine_changes(delta);
        *self.pending.lock().unwrap() = Some(Block {
            height,
            parent,
            id,
            version: view.version(),
            prior: view.checkpoint(),
            due: false,
            signed_root: None,
            receipts: vec![],
            changes,
        });
        drop(view);
        self.engine.submit(height, id, &id)?;
        let keyed = started.elapsed();
        let started = Instant::now();
        self.baseline.step(ledger)?;
        let whole = started.elapsed();

        let full = entries(ledger)?;
        let view = self.engine.view()?;
        assert_eq!(view.rows(), full.len() as u64, "row count at {height}");
        view.visit(|k, v| {
            if full.get(k).map(Vec::as_slice) != Some(v) {
                return Err(io::Error::other(format!(
                    "different row at height {height}, key {k:?}"
                )));
            }
            Ok(())
        })?;
        if [100, 1000, 2000, 2259].contains(&height) {
            assert_eq!(
                crate::keyed_ledger::full_root(ledger)?,
                view.root(),
                "full root at {height}"
            );
            assert_eq!(
                postfiat_types::keyed_ledger::decode(&full)?,
                *ledger,
                "round trip at {height}"
            );
        }
        let fields = fields
            .into_iter()
            .map(|tag| {
                postfiat_types::keyed_ledger::FIELDS
                    .iter()
                    .find(|f| f.0 == tag)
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
    let result = crate::block_replay_wallet::verify_blocks_read_only(&store);
    ENABLED.set(false);
    let report = result.unwrap();
    assert!(report.verified);
    assert_eq!(report.block_count, 2259);
}
