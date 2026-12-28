//! Deterministic store faults and pause points for tests.
use super::*;

#[derive(Clone, Copy)]
pub enum LedgerFault {
    OneDamagedByte,
    DifferentBalance,
}

impl TransactionalStore {
    /// Commit a test record at the same tip without notifying BlockReads.
    /// Keeping the writer lease open isolates the signing check from file watches.
    pub fn inject_fixture_ledger_fault(&self, fault: LedgerFault) {
        if let Err(error) = self.try_inject_fixture_ledger_fault(fault) {
            panic!("fixture ledger fault injection failed: {error}");
        }
    }

    fn try_inject_fixture_ledger_fault(&self, fault: LedgerFault) -> StorageResult<()> {
        assert_eq!(self.meta()?.chain_id, "fastpay-active-storage-test");
        let tx = self.begin_durable_write()?;
        match fault {
            LedgerFault::OneDamagedByte => {
                let mut table = tx.open_table(CURRENT_STATE).map_err(database_error)?;
                let key = STATE_LEDGER.as_bytes();
                let mut record = table
                    .get(key)
                    .map_err(database_error)?
                    .ok_or_else(|| database_error("missing ledger record for fault injection"))?
                    .value()
                    .to_vec();
                let last = record
                    .last_mut()
                    .ok_or_else(|| database_error("empty ledger record for fault injection"))?;
                *last ^= 1;
                table
                    .insert(key, record.as_slice())
                    .map_err(database_error)?;
            }
            LedgerFault::DifferentBalance => {
                let mut ledger = self
                    .ledger()?
                    .ok_or_else(|| database_error("missing ledger for fault injection"))?;
                ledger.accounts[0].balance += 1;
                write_current_state(
                    &tx,
                    CurrentStateUpdate {
                        ledger: Some(&ledger),
                        ..Default::default()
                    },
                    None,
                    &self.integrity_key,
                    &self.counters,
                )?;
            }
        }
        tx.commit().map_err(database_error)?;
        Ok(())
    }
}

#[cfg(feature = "ledger-engine")]
pub fn checkpoint_boundary(stage: &str) {
    if std::env::var("POSTFIAT_TEST_CHECKPOINT_STAGE").as_deref() == Ok(stage) {
        assert!(std::env::var_os("POSTFIAT_TEST_ENGINE_CHILD_DIR").is_some());
        unsafe { libc::raise(libc::SIGKILL) };
        unreachable!();
    }
}

#[cfg(feature = "ledger-engine")]
thread_local! {
    static BARRIER_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run once when this thread next asks for the checkpoint barrier for reading.
#[cfg(feature = "ledger-engine")]
pub fn before_checkpoint_barrier_read(run: impl FnOnce() + 'static) {
    BARRIER_READ.with(|slot| *slot.borrow_mut() = Some(Box::new(run)));
}

#[cfg(feature = "ledger-engine")]
pub(super) fn checkpoint_barrier_read() {
    if let Some(run) = BARRIER_READ.take() {
        run();
    }
}

impl TransactionalStore {
    /// Whether another thread holds the decoded block-read cache.
    pub fn block_reads_held(&self) -> bool {
        matches!(
            self.block_reads.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }
}
