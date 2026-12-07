//! Thread-local probes for the validator path regression.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Counts {
    pub ledger_reads: usize,
    pub decodes: usize,
    pub encodes: usize,
    pub sidecar_writes: usize,
    pub anchor_reads: usize,
    pub writes: usize,
}
thread_local! {
    static COUNTS: std::cell::Cell<Counts> = std::cell::Cell::default();
}
pub(super) fn increment(field: impl FnOnce(&mut Counts) -> &mut usize) {
    COUNTS.with(|counts| {
        let mut next = counts.get();
        *field(&mut next) += 1;
        counts.set(next);
    });
}
pub fn take() -> Counts {
    COUNTS.with(|counts| counts.take())
}

pub fn ledger_encoded() {
    increment(|c| &mut c.encodes);
}

pub fn sidecar_published() {
    increment(|c| &mut c.sidecar_writes);
}

/// Isolate main's current-ledger operations on a newly created scratch database.
/// No block indexes, sidecars or other state domains participate in this timer.
pub struct LedgerWorkFixture(super::TransactionalStore);

impl LedgerWorkFixture {
    pub fn create(
        directory: &std::path::Path,
        genesis: &postfiat_types::LedgerState,
    ) -> std::io::Result<Self> {
        std::fs::create_dir(directory)?;
        let fixture = Self(super::TransactionalStore::open(directory)?);
        fixture.write(genesis)?;
        Ok(fixture)
    }

    pub fn step(&self, ledger: &postfiat_types::LedgerState) -> std::io::Result<()> {
        let parent = self
            .0
            .ledger()?
            .ok_or_else(|| std::io::Error::other("missing benchmark parent"))?;
        drop(std::hint::black_box(parent));
        self.write(ledger)
    }

    fn write(&self, ledger: &postfiat_types::LedgerState) -> std::io::Result<()> {
        let prepared = crate::PreparedLedger::new(ledger)?;
        let tx = self.0.begin_durable_write()?;
        super::write_current_state(
            &tx,
            super::CurrentStateUpdate {
                ledger: Some(ledger),
                ..Default::default()
            },
            Some(&prepared),
            &self.0.integrity_key,
            &self.0.counters,
        )?;
        self.0.commit_durable_write(tx)?;
        Ok(())
    }
}

/// Exact persisted key and sealed value lengths in one pinned read transaction.
impl super::TransactionalStore {
    pub fn block_row_size(&self, height: u64) -> super::StorageResult<(usize, usize)> {
        let tx = self.published_read()?;
        let blocks = tx
            .open_table(super::BLOCKS_BY_HEIGHT)
            .map_err(super::database_error)?;
        let key = super::ordered_u64_key(height);
        let value = blocks
            .get(key.as_slice())
            .map_err(super::database_error)?
            .ok_or_else(|| super::database_error("missing fixture block"))?;
        Ok((key.len(), value.value().len()))
    }

    pub fn fastpay_storage_row_sizes(&self) -> super::StorageResult<Vec<(Vec<u8>, usize)>> {
        use redb::ReadableTable;
        let tx = self.published_read()?;
        let table = tx
            .open_table(super::HISTORY_INDEXES)
            .map_err(super::database_error)?;
        table
            .iter()
            .map_err(super::database_error)?
            .map(|row| {
                let (k, v) = row.map_err(super::database_error)?;
                Ok((k.value().to_vec(), v.value().len()))
            })
            .collect()
    }
}
