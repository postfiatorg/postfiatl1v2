//! Deterministic store faults for the node's synthetic signing tests.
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
        assert_eq!(self.meta().unwrap().chain_id, "fastpay-active-storage-test");
        let tx = self.begin_durable_write().unwrap();
        match fault {
            LedgerFault::OneDamagedByte => {
                let mut table = tx.open_table(CURRENT_STATE).unwrap();
                let key = STATE_LEDGER.as_bytes();
                let mut record = table.get(key).unwrap().unwrap().value().to_vec();
                *record.last_mut().unwrap() ^= 1;
                table.insert(key, record.as_slice()).unwrap();
            }
            LedgerFault::DifferentBalance => {
                let mut ledger = self.ledger().unwrap().unwrap();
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
                )
                .unwrap();
            }
        }
        tx.commit().unwrap();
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
