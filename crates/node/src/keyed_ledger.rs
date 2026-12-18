//! Keyed ledger projection and certified storage for the genesis-selected v3 profile.
use postfiat_state_engine::{bare_root, Change, Hash, View};
use postfiat_types::{
    keyed_ledger::{entries, Changes, Mirror, Rows},
    LedgerState,
};
use std::io;

#[cfg(test)]
pub(crate) static FULL_RESTORES: std::sync::Mutex<std::collections::BTreeMap<String, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Reconstruct the typed ledger from one pinned, authenticated engine view.
/// Raw identities and explicit order links reconstruct the execution collections.
pub fn restore_ledger(view: &View) -> io::Result<(LedgerState, Mirror)> {
    #[cfg(test)]
    if let Some(count) = FULL_RESTORES
        .lock()
        .unwrap()
        .get_mut(&postfiat_crypto_provider::bytes_to_hex(&view.id()))
    {
        *count += 1;
    }
    let mut rows = Rows::new();
    view.visit(|k, v| {
        rows.insert(k.to_vec(), v.to_vec());
        Ok(())
    })?;
    Mirror::from_rows(rows)
}

/// Rebuild pending FastPay state from a pinned block parent after a cache miss.
/// The caller supplies the verified pending fences selected for this parent and
/// the parent shielded state and its fee activation for the supply check.
pub fn restore_fastpay_candidate(
    view: &View,
    shielded: &crate::ShieldedState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
    fee_activation: crate::block_replay_wallet::FastPayFenceRules,
) -> io::Result<(LedgerState, Mirror)> {
    let (mut ledger, mirror) = restore_ledger(view)?;
    crate::block_replay_wallet::replay_confirmed_fastpay_fences_dependency_ordered(
        &mut ledger,
        shielded,
        effects,
        fee_activation,
    )?;
    Ok((ledger, mirror))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_sbk1_root_for_utf8_fee_and_activation_height() {
        let mut ledger = LedgerState::empty();
        ledger.collected_private_fees.insert("é".into(), 7);
        ledger.fastswap_activation_height = Some(9);
        let rows = entries(&ledger).unwrap();
        assert_eq!(
            rows.into_iter().collect::<Vec<_>>(),
            [(vec![25, 0xc3, 0xa9], vec![b'7']), (vec![41], vec![b'9'])]
        );
        // Independently folded using SHA3-384 and the SBK1 tags.
        let expected = postfiat_crypto_provider::hex_to_bytes(
            "2683d6e7d8cfbe9e5014efc628b3853d268eeaa976d3f9390835786021b2c895e5d8fb845a72abbac115e73a3de3822c",
        )
        .unwrap();
        assert_eq!(full_root(&ledger).unwrap().as_slice(), expected);
    }
}

#[cfg(test)]
mod engine_reload_tests;

#[cfg(test)]
mod commitment_coverage {
    use super::*;
    use crate::state_commitment::append_ledger_state;

    fn v2(ledger: &LedgerState) -> io::Result<Vec<u8>> {
        let mut preimage = Vec::new();
        append_ledger_state(
            &mut preimage,
            ledger,
            true,
            true,
            false,
            false,
            true,
            false,
            false,
        )?;
        Ok(preimage)
    }

    #[test]
    fn frozen_nav_row_preserves_execution_height_outside_v2_coverage() -> io::Result<()> {
        let mut ledger = LedgerState::empty();
        let mut asset = postfiat_types::NavTrackedAsset::new(
            "11".repeat(48),
            "issuer",
            "reserve",
            "proof",
            "USD",
            "redeemer",
        )
        .map_err(io::Error::other)?;
        asset.finalized_at_height = 7;
        ledger.nav_assets.push(asset);
        let before = entries(&ledger)?;
        let committed = v2(&ledger)?;
        ledger.nav_assets[0].finalized_at_height = 8;
        ledger.nav_assets[0].validate().map_err(io::Error::other)?;
        let after = entries(&ledger)?;
        assert_eq!(v2(&ledger)?, committed);
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        assert_eq!(before.len(), 1);
        assert_ne!(bare_root(before)?, bare_root(after)?);
        Ok(())
    }

    #[test]
    #[ignore = "requires the imported 2259-block public archive"]
    fn historical_nav_height_is_in_the_engine_row_and_outside_v2() -> io::Result<()> {
        let path = std::env::var_os("POSTFIAT_LEDGER_ARCHIVE").expect("archive store");
        let store = postfiat_storage::NodeStore::try_new_read_only(std::path::PathBuf::from(path))?;
        assert_eq!(store.read_chain_tip()?.height, 2259);
        let mut ledger = store.read_ledger()?;
        let legacy = v2(&ledger)?;
        let original = full_root(&ledger)?;
        let asset = ledger
            .nav_assets
            .iter_mut()
            .find(|a| a.finalized_at_height > 0)
            .expect("finalized NAV asset in archive");
        let height = asset.finalized_at_height;
        asset.finalized_at_height = 0;
        asset.validate().map_err(io::Error::other)?;
        assert_eq!(v2(&ledger)?, legacy);
        let modified = full_root(&ledger)?;
        assert_ne!(original, modified);
        println!(
            "NAV finalization height {height} to 0. Original bare {}. Modified bare {}.",
            postfiat_crypto_provider::bytes_to_hex(&original),
            postfiat_crypto_provider::bytes_to_hex(&modified)
        );
        Ok(())
    }
}

#[cfg(test)]
mod growth_tests;

mod certified;
pub(crate) mod runtime;
pub(crate) mod validation;

pub fn install_ledger_reader() {
    postfiat_storage::install_engine_ledger_reader(runtime::parent);
}

pub(crate) fn wrapped_ledger_root(
    genesis: &crate::Genesis,
    ledger: &LedgerState,
) -> io::Result<Hash> {
    postfiat_state_engine::wrap(
        genesis.chain_id.as_bytes(),
        &certified::digest(&crate::genesis_hash(genesis))?,
        genesis.protocol_version,
        &full_root(ledger)?,
    )
}

mod checkpoint;
pub use checkpoint::{export_checkpoint, import_checkpoint};

#[cfg(test)]
pub(crate) mod fixture_audit;

/// An engine genesis still requires publication checks when its files are missing.
pub fn uses_engine_publication(data_dir: &std::path::Path) -> io::Result<bool> {
    if data_dir.join("ledger-engine").try_exists()? {
        return Ok(true);
    }
    if !data_dir.join(postfiat_storage::GENESIS_FILE).try_exists()? {
        return Ok(false);
    }
    let store = postfiat_storage::NodeStore::try_new_read_only(data_dir)?;
    Ok(store
        .read_genesis()?
        .ledger_engine_activation_height
        .is_some())
}

/// Check request admission, including requests answered from a process-local cache.
pub fn check_service_publication(data_dir: &std::path::Path) -> io::Result<()> {
    if uses_engine_publication(data_dir)? {
        postfiat_storage::NodeStore::published_transactional_meta(data_dir)?;
    }
    Ok(())
}

/// Reconcile the two durable stores before opening any serving sockets.
pub fn recover_before_service(data_dir: &std::path::Path) -> io::Result<()> {
    let store = postfiat_storage::NodeStore::try_new(data_dir)?;
    let genesis = store.read_genesis()?;
    if genesis.ledger_engine_activation_height.is_some() {
        // Canonical lock order: acquire the transactional redb lease before
        // `.ordered-commit.lock` so concurrent `status()` / service startup
        // cannot invert with this recovery path and deadlock on writer_busy.
        let _store_lease = store.transactional_store_lease()?;
        let _lock = store.lock_ordered_commit()?;
        runtime::commit_parent(&store, &genesis)?;
        let bytes = store
            .transactional_store()?
            .current_state_raw("validator_registry")?
            .ok_or_else(|| io::Error::other("missing committed validator registry"))?;
        let registry = serde_json::from_slice(&bytes)?;
        let path = data_dir.join(crate::VALIDATOR_REGISTRY_FILE);
        if crate::read_validator_registry_file(&path).ok().as_ref() != Some(&registry) {
            crate::write_validator_registry_file(&path, &registry)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) use certified::trace_executions;

#[cfg(test)]
pub(crate) fn forget_test_parent(path: &std::path::Path) -> io::Result<()> {
    runtime::forget(path)
}

#[cfg(test)]
pub(crate) fn set_owned_object_order_for_test(
    path: &std::path::Path,
    ids: &[String],
) -> io::Result<()> {
    let store = postfiat_storage::NodeStore::try_new(path)?;
    let genesis = store.read_genesis()?;
    runtime::set_owned_object_order_for_test(&store, &genesis, ids)
}
