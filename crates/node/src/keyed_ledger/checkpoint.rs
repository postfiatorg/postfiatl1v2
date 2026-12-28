//! Portable certified evidence. The receiver pins genesis, the faucet, the
//! public committee and the expected state root independently of the archive.
use super::{certified::invalid, runtime};
use crate::*;
use std::io::Read;

fn stage<T>(target: &Path, run: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    if target.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let staging =
        crate::batch_snapshot::create_private_import_staging_dir(target, "engine-checkpoint")?;
    let result = run(&staging).and_then(|value| {
        crate::batch_snapshot::publish_private_import_staging_dir(&staging, target)?;
        Ok(value)
    });
    if result.is_err() {
        let _ = runtime::forget(&staging);
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

pub fn export_checkpoint(data: &Path, dest: &Path) -> io::Result<ChainTipState> {
    let store = NodeStore::try_new(data)?;
    let _store_lease = store.transactional_store_lease()?;
    let _lock = store.lock_ordered_commit()?;
    let genesis = store.read_genesis()?;
    if genesis.ledger_engine_activation_height != Some(1) {
        return Err(invalid("engine checkpoint requires activated genesis"));
    }
    stage(dest, |staging| {
        runtime::checkpoint(&store, &genesis, Some(staging.to_owned()))?;
        let tip = store.read_chain_tip()?;
        atomic_write(staging.join("cut.json"), serde_json::to_vec(&tip)?)?;
        Ok(tip)
    })
}

fn bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(invalid("invalid checkpoint input size"));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(invalid("checkpoint changed during read"));
    }
    Ok(bytes)
}

pub fn import_checkpoint(
    dest: &Path,
    source: &Path,
    node_id: &str,
    genesis_file: &Path,
    faucet_file: &Path,
    registry_file: &Path,
    expected_root: &str,
) -> io::Result<ChainTipState> {
    let cut: ChainTipState = serde_json::from_slice(&bounded(&source.join("cut.json"), 8192)?)?;
    if cut.state_root != expected_root {
        return Err(invalid("unexpected checkpoint state root"));
    }
    stage(dest, |staging| {
        let genesis = crate::lifecycle_queries::init_engine_checkpoint_receiver(
            staging,
            node_id,
            genesis_file,
            faucet_file,
            registry_file,
        )?;
        if cut.genesis_hash != genesis_hash(&genesis) {
            return Err(invalid("checkpoint genesis mismatch"));
        }
        let store = NodeStore::try_new(staging)?;
        for height in 1..=cut.height {
            let bytes = bounded(&source.join(format!("{height:016x}.json")), 128 << 20)?;
            let journal = runtime::verified_journal(&store, &genesis, &bytes)?;
            if journal.height != height {
                return Err(invalid("checkpoint height mismatch"));
            }
            if let Some(shielded) = &journal.shielded {
                postfiat_storage::pq_pool::persist_pending(staging, shielded)?;
            }
            crate::storage_commit::apply_transactional_ordered_commit_delta(
                &store,
                &genesis,
                &journal,
                Some(1),
            )?;
            write_validator_registry_file(
                &staging.join(VALIDATOR_REGISTRY_FILE),
                journal.validator_registry.as_ref().unwrap(),
            )?;
        }
        runtime::checkpoint(&store, &genesis, None)?;
        runtime::forget(staging)?;
        // Reopen both sides and authenticate this exact height before publication.
        runtime::parent(&store, &genesis)?;
        let actual = store.read_chain_tip()?;
        if actual != cut {
            return Err(invalid("checkpoint tip or history differs after replay"));
        }
        runtime::forget(staging)?;
        store.prepare_transactional_generation_for_data_dir_move(
            crate::batch_snapshot::prospective_absolute_import_target(dest)?,
        )?;
        postfiat_storage::transactional::release_inactive_shared_transactional_stores()?;
        Ok(actual)
    })
}
