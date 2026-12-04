//! Offline cost probe for one current-state record (`verify-blocks` profile).
//!
//! It runs the commit path's encoder (`insert_state_json` -> `encode_json`),
//! the store read's decoder (`current_state` -> `decode_json`), and writes
//! the record into a scratch database the way a durable commit writes it:
//! the same authenticated envelope and the same write transaction settings.
//! It never opens a node's store.

use std::io;
use std::path::Path;

use redb::Database;
use serde::{de::DeserializeOwned, Serialize};

use super::{
    begin_durable_transaction, database_error, decode_json, encode_json, insert_authenticated,
    validate_state_domain, StorageResult, WorkCounterState, CURRENT_STATE, CURRENT_STATE_TABLE,
    MAX_CURRENT_STATE_BYTES,
};
use crate::integrity::IntegrityKey;

const PROBE_DATABASE_FILE: &str = "current-state-probe.redb";
const PROBE_KEY_FILE: &str = "current-state-probe.key";

pub struct CurrentStateRecordProbe {
    database: Database,
    integrity_key: IntegrityKey,
    counters: WorkCounterState,
}

impl CurrentStateRecordProbe {
    /// Create (or reopen) the scratch database and its integrity key in `dir`.
    pub fn create(dir: &Path) -> io::Result<Self> {
        let integrity_key = IntegrityKey::load_or_create_at(&dir.join(PROBE_KEY_FILE))?;
        let database = Database::create(dir.join(PROBE_DATABASE_FILE)).map_err(database_error)?;
        Ok(Self {
            database,
            integrity_key,
            counters: WorkCounterState::default(),
        })
    }

    /// The bytes a commit stores for a current-state record.
    pub fn encode<T: Serialize>(value: &T) -> StorageResult<Vec<u8>> {
        encode_json(value, MAX_CURRENT_STATE_BYTES)
    }

    /// The value a store read decodes from a current-state record.
    pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> StorageResult<T> {
        decode_json(bytes)
    }

    /// Write `payload` as record `domain` in one durable write transaction,
    /// replacing the previous value.
    pub fn write(&self, domain: &str, payload: &[u8]) -> StorageResult<()> {
        validate_state_domain(domain, false)?;
        let transaction = begin_durable_transaction(&self.database)?;
        {
            let mut table = transaction
                .open_table(CURRENT_STATE)
                .map_err(database_error)?;
            insert_authenticated(
                &mut table,
                CURRENT_STATE_TABLE,
                domain.as_bytes(),
                payload,
                MAX_CURRENT_STATE_BYTES,
                &self.integrity_key,
                &self.counters,
            )?;
        }
        transaction.commit().map_err(database_error)
    }
}
