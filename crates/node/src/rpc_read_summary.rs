//! The read summary `rpc_read_summary.v1`: what `status`, `server_info` and
//! `fastpay_recovery_committee` need from the committed state, written at
//! every transactional block commit, so rpc-serve answers them without
//! opening redb, taking the cross-process writer lease or decoding the ledger.
//!
//! The summary is node-local and derived: it is not hashed, signed or part of
//! any block or state root. It is bound to the commit by the store meta it
//! carries, which must equal the `chain_tip_generation.v1` sidecar of the
//! live database. It is written before that sidecar, so a reader that sees
//! the sidecar of a commit sees that commit's summary or none. A missing,
//! unreadable or older summary is never answered: the reader falls back to
//! the store read.

use super::*;

pub(super) const RPC_READ_SUMMARY_FILE: &str =
    postfiat_storage::transactional::RPC_READ_SUMMARY_FILE;
const RPC_READ_SUMMARY_SCHEMA_V1: &str = "postfiat.rpc-read-summary.v1";
/// Far above any real summary (a few committees of ML-DSA keys); a larger
/// file is not read.
const RPC_READ_SUMMARY_MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RpcReadSummaryV1 {
    schema: String,
    /// The store meta after the commit; binds the summary to the tip.
    meta: postfiat_storage::TransactionalStoreMetaV1,
    /// The database file the commit wrote (canonical path and inode); binds
    /// the summary to that store instance, as the tip sidecar is bound.
    db_path: PathBuf,
    db_ino: u64,
    block_tip_time_ms: Option<u64>,
    validator_count: u32,
    validator_registry_update_count: u64,
    storage_commitment_activation_height: Option<u64>,
    /// Required when read (`null` when unset): a summary written before this
    /// field would read as unset, so it is not answered and the store is read.
    #[serde(deserialize_with = "present_option")]
    orchard_deposit_binding_v1_activation_height: Option<u64>,
    orchard_ingress_binding_v1_activation_height: Option<u64>,
    /// Required when read (`null` when unset): a summary written before this
    /// field would read as unset, so it is not answered and the store is read.
    #[serde(deserialize_with = "present_option")]
    asset_orchard_sound_circuits_v1_activation_height: Option<u64>,
    active_nav_profiles: Vec<postfiat_types::ActiveNavProfileStatus>,
    fastpay_committee: Option<postfiat_types::FastPayCommitteeHealthV1>,
    pub(super) fastpay_recovery_policy: Option<postfiat_types::FastPayRecoveryPolicyV1>,
    pub(super) fastpay_recovery_committees: Vec<postfiat_types::FastPayRecoveryCommitteeV1>,
}

/// An `Option` field that must be present; `null` reads as `None`.
fn present_option<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u64>, D::Error> {
    <Option<u64> as serde::Deserialize>::deserialize(deserializer)
}

impl RpcReadSummaryV1 {
    pub(super) fn tip_height(&self) -> u64 {
        self.meta.finalized_height
    }

    fn names(&self, sidecar: &crate::fastpay_recovery_node::ChainTipGenerationSidecarV1) -> bool {
        self.schema == RPC_READ_SUMMARY_SCHEMA_V1
            && self.meta.generation == sidecar.generation
            && self.meta.finalized_height == sidecar.finalized_height
            && self.meta.finalized_block_hash == sidecar.finalized_block_hash
            && self.meta.finalized_state_root == sidecar.finalized_state_root
            && self.meta.ordered_history_accumulator == sidecar.ordered_history_accumulator
            && self.meta.scheduled_activation_height == sidecar.scheduled_activation_height
            && sidecar.database_identity() == (self.db_path.as_path(), self.db_ino)
    }
}

/// Writes the summary of the commit that produced `meta`. Called by the
/// committer, after the database commit and before the tip sidecar. A summary
/// that cannot be built or is over the read limit is not written (the commit
/// removed the previous one), so readers fall back to the store.
#[allow(clippy::too_many_arguments)]
pub(super) fn write_rpc_read_summary(
    store: &NodeStore,
    genesis: &Genesis,
    meta: &postfiat_storage::TransactionalStoreMetaV1,
    db_path: &Path,
    tip_block_time_ms: Option<u64>,
    ledger: &LedgerState,
    governance: &GovernanceState,
    committed_registry: Option<&ValidatorRegistry>,
) {
    let path = store.data_dir().join(RPC_READ_SUMMARY_FILE);
    let written = build_rpc_read_summary(
        store,
        genesis,
        meta,
        db_path,
        tip_block_time_ms,
        ledger,
        governance,
        committed_registry,
    )
    .and_then(|summary| serde_json::to_vec(&summary).map_err(invalid_data))
    .and_then(|bytes| {
        // A summary the reader would refuse is not written: readers fall
        // back to the store, and the commit saves the write.
        if bytes.len() as u64 > RPC_READ_SUMMARY_MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "read summary over the size limit",
            ));
        }
        postfiat_storage::atomic_write_nosync(&path, bytes)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&path);
    }
}

/// Removes the summary and flushes the removal; readers fall back to the
/// store until the next commit writes one. A missing summary is not an error
/// (its directory is still flushed); any other failure, or a failed flush,
/// is, and names the file, so the transactional database commit does not
/// start when the summary cannot be removed.
pub(super) fn remove_rpc_read_summary(data_dir: &Path) -> io::Result<()> {
    postfiat_storage::transactional::remove_rpc_read_summary(data_dir).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "read summary `{}` cannot be removed, or its removal cannot be flushed: {error}",
                data_dir.join(RPC_READ_SUMMARY_FILE).display()
            ),
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn build_rpc_read_summary(
    store: &NodeStore,
    genesis: &Genesis,
    meta: &postfiat_storage::TransactionalStoreMetaV1,
    db_path: &Path,
    tip_block_time_ms: Option<u64>,
    ledger: &LedgerState,
    governance: &GovernanceState,
    committed_registry: Option<&ValidatorRegistry>,
) -> io::Result<RpcReadSummaryV1> {
    let height = meta.finalized_height;
    let (db_path, db_ino) = crate::fastpay_recovery_node::transactional_database_identity(db_path)?;
    Ok(RpcReadSummaryV1 {
        schema: RPC_READ_SUMMARY_SCHEMA_V1.to_string(),
        meta: meta.clone(),
        db_path,
        db_ino,
        // `status` reads the tip block's time only from the activation on.
        block_tip_time_ms: postfiat_types::block_clock_active_at(genesis, height)
            .then_some(tip_block_time_ms)
            .flatten(),
        validator_count: governance.active_validator_count,
        validator_registry_update_count: governance.validator_registry_updates.len() as u64,
        storage_commitment_activation_height: effective_storage_commitment_activation_height(
            genesis, governance,
        ),
        orchard_deposit_binding_v1_activation_height:
            postfiat_types::orchard_deposit_binding_v1_activation_height(genesis, governance),
        orchard_ingress_binding_v1_activation_height:
            postfiat_types::orchard_ingress_binding_v1_activation_height(genesis, governance),
        asset_orchard_sound_circuits_v1_activation_height:
            postfiat_types::asset_orchard_sound_circuits_v1_activation_height(genesis, governance),
        active_nav_profiles: active_nav_profile_statuses(ledger)?,
        // The registry this commit writes: `validator_registry.json` mirrors
        // it only after the commit, and a key rotation reaches the health
        // check through the registry alone.
        fastpay_committee: fastpay_committee_health_from(
            store.data_dir(),
            ledger,
            governance,
            height,
            committed_registry,
        ),
        fastpay_recovery_policy: ledger.fastpay_recovery_policy.clone(),
        fastpay_recovery_committees: ledger.fastpay_recovery_committees.to_vec(),
    })
}

/// The summary when it names the live database's current tip sidecar and no
/// interrupted ordered commit waits for recovery; `None` otherwise. Opens no
/// database and takes no lock.
pub(super) fn current_rpc_read_summary(store: &NodeStore) -> Option<RpcReadSummaryV1> {
    if !store.storage_backend_mode().ok()?.is_transactional() {
        return None;
    }
    // `status` completes an interrupted commit before it reads; leave that to it.
    if store.read_ordered_commit_journal_raw().ok()?.is_some() {
        return None;
    }
    let sidecar =
        crate::fastpay_recovery_node::validated_chain_tip_generation_sidecar(store.data_dir())?;
    let path = store.data_dir().join(RPC_READ_SUMMARY_FILE);
    if std::fs::metadata(&path).ok()?.len() > RPC_READ_SUMMARY_MAX_BYTES {
        return None;
    }
    let summary: RpcReadSummaryV1 = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    summary.names(&sidecar).then_some(summary)
}

/// Removes the read summary; `rpc-serve` calls it once at start-up. Reads
/// fall back to the store until the validator's next commit writes a fresh
/// one, so the removal is always safe, and it also drops a summary of a
/// database replaced in place (same path, inode and tip), which the
/// tip-sidecar binding cannot tell apart. Opens no database and takes no
/// lock. A summary that cannot be removed is an error that names it.
pub fn remove_rpc_read_summary_at_start_up(data_dir: &Path) -> io::Result<()> {
    remove_rpc_read_summary(data_dir)
}

/// `status` from the read summary, with the validator-registry update count
/// for `server_info`; `None` when the summary cannot answer. In normal
/// operation the report equals [`status`]'s except the storage work counters,
/// which count this read's database work: none. Its FastPay committee health
/// is the one computed at the commit, so an error there is answered until the
/// next block, where [`status`] computes it again at each call.
pub fn status_from_rpc_read_summary(data_dir: &Path) -> io::Result<Option<(StatusReport, u64)>> {
    summary_with_pending_count(data_dir, |s| Ok(s.read_mempool()?.len()))
}

fn summary_with_pending_count(
    data_dir: &Path,
    pending_count: impl FnOnce(&NodeStore) -> io::Result<usize>,
) -> io::Result<Option<(StatusReport, u64)>> {
    let store = NodeStore::new(data_dir);
    let Some(summary) = current_rpc_read_summary(&store) else {
        return Ok(None);
    };
    let genesis = store.read_genesis()?;
    let state = store.read_node_state()?;
    let mempool_pending = pending_count(&store)? as u64;
    let deployment_identity = deployment_runtime_identity_for_node(&state.node_id)?;
    let RpcReadSummaryV1 {
        meta,
        block_tip_time_ms,
        validator_count,
        validator_registry_update_count,
        storage_commitment_activation_height,
        orchard_deposit_binding_v1_activation_height,
        orchard_ingress_binding_v1_activation_height,
        asset_orchard_sound_circuits_v1_activation_height,
        active_nav_profiles,
        fastpay_committee,
        ..
    } = summary;
    let block_height = meta.finalized_height;
    let block_tip_hash = meta.finalized_block_hash.clone();
    let state_root = meta.finalized_state_root.clone();
    let storage = transactional_storage_status_report(
        meta,
        storage_commitment_version(&genesis, storage_commitment_activation_height, block_height),
        postfiat_storage::transactional::TransactionalWorkCounters::default(),
    );
    let report = status_report_from_parts(StatusReportParts {
        genesis: &genesis,
        governance_orchard_deposit_binding_activation_height:
            orchard_deposit_binding_v1_activation_height,
        governance_orchard_activation_height: orchard_ingress_binding_v1_activation_height,
        governance_sound_circuits_activation_height:
            asset_orchard_sound_circuits_v1_activation_height,
        state,
        deployment_identity,
        active_nav_profiles,
        validator_count,
        block_height,
        block_tip_hash,
        state_root,
        block_tip_time_ms,
        mempool_pending,
        storage,
        fastpay_committee,
    });
    Ok(Some((report, validator_registry_update_count)))
}

/// [`status`] for readers that must not hold the store: answered from the read
/// summary when it names the current tip, otherwise by [`status`] itself.
pub fn read_status(options: NodeOptions) -> io::Result<StatusReport> {
    match status_from_rpc_read_summary(&options.data_dir) {
        Ok(Some((report, _))) => Ok(report),
        Ok(None) | Err(_) => status(options),
    }
}

/// The same parent and lag status used by other readers, with the authenticated
/// pending count already maintained for admission and quotes.
pub fn read_admission_status(options: NodeOptions) -> io::Result<StatusReport> {
    let count = |s: &NodeStore| Ok(admission_snapshot(s)?.len());
    match summary_with_pending_count(&options.data_dir, count) {
        Ok(Some((report, _))) => Ok(report),
        Ok(None) | Err(_) => crate::lifecycle_queries::status_with_pending_count(options, count),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK_COUNTERS: [&str; 14] = [
        "read_transactions",
        "write_transactions",
        "committed_write_transactions",
        "records_read",
        "records_written",
        "bytes_read",
        "bytes_written",
        "pages_read",
        "pages_written",
        "full_history_scans",
        "full_history_records_read",
        "full_history_bytes_read",
        "fsync_count",
        "durable_commit_micros",
    ];

    fn without_work_counters(report: &StatusReport) -> serde_json::Value {
        let mut value = serde_json::to_value(report).expect("status json");
        if let Some(storage) = value
            .get_mut("storage")
            .and_then(serde_json::Value::as_object_mut)
        {
            for key in WORK_COUNTERS {
                storage.remove(key);
            }
        }
        value
    }

    /// On a copy of a real transactional store (`POSTFIAT_READ_SUMMARY_STORE`;
    /// it is modified): the summary built from the committed state, as a commit
    /// builds it, answers `status` and `fastpay_recovery_committee` exactly as
    /// the store does, with its FastPay committees and NAV assets.
    #[test]
    #[ignore = "needs POSTFIAT_READ_SUMMARY_STORE, a copy of a transactional store"]
    fn summary_answers_equal_the_store_on_a_copy_of_a_real_store() {
        let data_dir = std::path::PathBuf::from(
            std::env::var_os("POSTFIAT_READ_SUMMARY_STORE").expect("POSTFIAT_READ_SUMMARY_STORE"),
        );
        let store = NodeStore::new(&data_dir);
        reconcile_transactional_tip_sidecar(&data_dir)
            .expect("tip sidecar")
            .expect("transactional storage active");
        {
            let _lease = store.transactional_store_lease().expect("lease");
            let meta = store
                .transactional_store()
                .expect("store")
                .meta()
                .expect("meta");
            let genesis = store.read_genesis().expect("genesis");
            let tip_time = store
                .read_blocks_window(Some(meta.finalized_height), 1)
                .expect("tip block")
                .first()
                .and_then(|block| block.header.block_time_ms);
            let transactional = store.transactional_store().expect("store");
            let ledger = store.read_ledger().expect("ledger");
            let governance = store.read_governance().expect("governance");
            // What a commit adds: the removal before it and the write after it.
            let started = std::time::Instant::now();
            remove_rpc_read_summary(&data_dir).expect("remove summary");
            let removed = started.elapsed();
            write_rpc_read_summary(
                &store,
                &genesis,
                &meta,
                transactional.database_path(),
                tip_time,
                &ledger,
                &governance,
                None,
            );
            println!(
                "summary removal {:.3} ms, write {:.3} ms",
                removed.as_secs_f64() * 1000.0,
                (started.elapsed() - removed).as_secs_f64() * 1000.0
            );
        }
        let bytes = std::fs::metadata(data_dir.join(RPC_READ_SUMMARY_FILE))
            .expect("summary written")
            .len();
        let (from_summary, count) = status_from_rpc_read_summary(&data_dir)
            .expect("summary read")
            .expect("summary names the tip");
        let from_store = status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("store status");
        println!(
            "rpc_read_summary.v1: {bytes} bytes; height {}; active_nav_profiles {}; fastpay_committee {}",
            from_store.block_height,
            from_store.active_nav_profiles.len(),
            from_store.fastpay_committee.is_some()
        );
        assert_eq!(
            without_work_counters(&from_summary),
            without_work_counters(&from_store)
        );
        assert_eq!(
            count,
            store
                .read_governance()
                .expect("governance")
                .validator_registry_updates
                .len() as u64
        );
        let summary = current_rpc_read_summary(&store).expect("summary");
        let epochs = std::iter::once(None)
            .chain(
                summary
                    .fastpay_recovery_committees
                    .iter()
                    .map(|committee| Some(committee.committee_epoch)),
            )
            .chain([Some(u64::MAX)])
            .collect::<Vec<_>>();
        let committee = |epoch| {
            fastpay_recovery_committee(&data_dir, epoch)
                .map(|report| serde_json::to_value(report).expect("committee json"))
                .map_err(|error| (error.kind(), error.to_string()))
        };
        let answers = epochs
            .iter()
            .map(|epoch| committee(*epoch))
            .collect::<Vec<_>>();
        println!(
            "fastpay_recovery_committee answers compared: {}",
            answers.len()
        );
        remove_rpc_read_summary(&data_dir).expect("remove summary");
        assert!(current_rpc_read_summary(&store).is_none());
        let from_store_answers = epochs
            .iter()
            .map(|epoch| committee(*epoch))
            .collect::<Vec<_>>();
        assert_eq!(answers, from_store_answers);
    }
}
