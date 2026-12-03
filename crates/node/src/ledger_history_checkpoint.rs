//! Portable progress for the opt-in certified catch-up command.
use super::{BlockQueryOptions, StatusReport, blocks};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const SCHEMA: &str = "postfiat-ledger-history-checkpoint-v1";

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    schema: String,
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    height: u64,
    block_hash: String,
    state_root: String,
}

pub(super) struct Progress {
    file: PathBuf,
    _lock: File,
}

impl Progress {
    pub(super) fn open(dir: &Path) -> Result<Self, String> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("ledger-history-checkpoint.lock"))
            .map_err(|e| format!("opening history checkpoint lock: {e}"))?;
        lock.try_lock()
            .map_err(|e| format!("locking history checkpoint: {e}"))?;
        Ok(Self {
            file: dir.join("ledger-history-checkpoint.json"),
            _lock: lock,
        })
    }

    pub(super) fn reconcile(&self, dir: &Path, tip: &StatusReport) -> Result<(), String> {
        let saved: Checkpoint = match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("invalid history checkpoint: {e}"))?,
            Err(e) if e.kind() == ErrorKind::NotFound => return self.save(tip),
            Err(e) => return Err(format!("reading history checkpoint: {e}")),
        };
        if saved.schema != SCHEMA
            || saved.chain_id != tip.chain_id
            || saved.genesis_hash != tip.genesis_hash
            || saved.protocol_version != tip.protocol_version
            || saved.height == 0
            || saved.height > tip.block_height
        {
            return Err("history checkpoint domain or height mismatch".into());
        }
        if saved.height == tip.block_height {
            if saved.block_hash != tip.block_tip_hash || saved.state_root != tip.state_root {
                return Err("history checkpoint differs from local tip".into());
            }
            return Ok(());
        }
        // Ledger application can commit before the checkpoint rename. Only
        // fast-forward a stale cursor if its exact boundary is still retained.
        let retained = blocks(BlockQueryOptions {
            data_dir: dir.to_owned(),
            from_height: Some(saved.height),
            limit: Some(1),
        })
        .map_err(|e| format!("reading history checkpoint boundary: {e}"))?;
        if !retained.iter().any(|b| {
            b.header.height == saved.height
                && b.header.block_hash == saved.block_hash
                && b.header.state_root == saved.state_root
        }) {
            return Err("history checkpoint differs from retained local history".into());
        }
        self.save(tip)
    }

    pub(super) fn save(&self, tip: &StatusReport) -> Result<(), String> {
        if tip.block_height == 0 {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&Checkpoint {
            schema: SCHEMA.into(),
            chain_id: tip.chain_id.clone(),
            genesis_hash: tip.genesis_hash.clone(),
            protocol_version: tip.protocol_version,
            height: tip.block_height,
            block_hash: tip.block_tip_hash.clone(),
            state_root: tip.state_root.clone(),
        })
        .map_err(|e| format!("encoding history checkpoint: {e}"))?;
        postfiat_storage::atomic_write(&self.file, bytes)
            .map_err(|e| format!("saving history checkpoint: {e}"))
    }
}
