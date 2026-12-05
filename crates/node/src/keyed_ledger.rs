//! Projection helpers for a new-chain ledger. The live node still uses its
//! configured historical commitment and transactional storage.
use postfiat_state_engine::{bare_root, Change, Hash};
use postfiat_types::{
    keyed_ledger::{entries, Changes},
    LedgerState,
};
use std::io;

/// Independent full SBK1 fold for genesis and verification.
pub fn full_root(ledger: &LedgerState) -> io::Result<Hash> {
    bare_root(entries(ledger)?)
}

/// Preserve the canonical raw-key order of the projected net writes.
pub fn engine_changes(changes: Changes) -> Vec<Change> {
    changes
        .into_iter()
        .map(|(key, value)| match value {
            Some(bytes) => Change::Put(key, bytes),
            None => Change::Delete(key),
        })
        .collect()
}
