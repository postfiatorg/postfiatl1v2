//! When a proposer may start the next block.
//!
//! Before this module a node refused to propose while any durable certified
//! delivery job was still pending. A job is owed per peer, so one switched-off
//! peer that never acknowledges stopped the chain.
//!
//! The rule now: a node may propose once a quorum of the active validators
//! (counting itself) holds every block this node still owes to someone. It
//! keeps delivering to the others in the background, and a peer that falls
//! more than [`CERTIFIED_SEND_MAX_PUSH_LAG_BLOCKS`] blocks behind gets no more
//! per-block pushes for the old blocks: it pulls them when it returns
//! (`validator_catch_up.rs`).
//!
//! How "a quorum holds block h" is known, for a block h this node owes:
//!
//! - `h` below the local tip: the local node applied the certified block
//!   `h + 1`. Its certificate carries a quorum of votes, and a validator signs
//!   a vote for `h + 1` only on top of its own block `h` (the vote executes the
//!   batch on the voter's state at `h`). So a quorum holds `h`.
//! - `h` equal to the local tip: one durable acknowledgement per peer, read
//!   from this node's own delivery records (an active job marked completed, or
//!   its tombstone under `completed/`), plus the local node itself.
//!
//! None of this is consensus. It decides when a node starts a proposal; every
//! vote is still checked by the same rules (`ordering_fast::consensus_v2`).
use super::*;

/// A peer more than this many blocks behind the local tip is no longer pushed
/// the older blocks one job at a time; they are retired and the peer pulls
/// them. Worst case one peer has 34 active jobs in an outbox: the 33 blocks
/// from tip - 32 to the tip, and the block being added. With
/// `CERTIFIED_SEND_OUTBOX_MAX_JOBS = 1024` that is (n - 1) x 34: 170 at 6
/// validators, 510 at 16, 816 at 25, 1,020 at 31. At 32 validators or more a
/// round can reach the bound; that does not lose the block (the round applies
/// it and the peer pulls), but the window should then be lowered.
pub(super) const CERTIFIED_SEND_MAX_PUSH_LAG_BLOCKS: u64 = 32;
const CERTIFIED_DELIVERY_GATE_POLL_MS: u64 = 20;
const CERTIFIED_DELIVERY_GATE_RESPAWN_MS: u64 = 250;
const CERTIFIED_DELIVERY_GATE_SCHEMA: &str = "postfiat-certified-delivery-quorum-gate-v1";

#[cfg(test)]
thread_local! {
    static PUSH_LAG_OVERRIDE_FOR_TEST: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
    static OUTBOX_MAX_JOBS_OVERRIDE_FOR_TEST: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// Lowers the push window and the outbox bound for rounds run on the calling
/// thread, so a test can show a long absence without making a thousand blocks.
#[cfg(test)]
pub(super) fn set_certified_delivery_bounds_for_test(
    push_lag_blocks: Option<u64>,
    outbox_max_jobs: Option<usize>,
) {
    PUSH_LAG_OVERRIDE_FOR_TEST.with(|cell| cell.set(push_lag_blocks));
    OUTBOX_MAX_JOBS_OVERRIDE_FOR_TEST.with(|cell| cell.set(outbox_max_jobs));
}

pub(super) fn certified_send_max_push_lag_blocks() -> u64 {
    #[cfg(test)]
    if let Some(value) = PUSH_LAG_OVERRIDE_FOR_TEST.with(std::cell::Cell::get) {
        return value;
    }
    CERTIFIED_SEND_MAX_PUSH_LAG_BLOCKS
}

/// The bound on active jobs in one outbox (`CERTIFIED_SEND_OUTBOX_MAX_JOBS`).
pub(super) fn certified_send_outbox_max_jobs() -> usize {
    #[cfg(test)]
    if let Some(value) = OUTBOX_MAX_JOBS_OVERRIDE_FOR_TEST.with(std::cell::Cell::get) {
        return value;
    }
    CERTIFIED_SEND_OUTBOX_MAX_JOBS
}

// ---------------------------------------------------------------------------
// One sender per job and one background worker per peer, in this process.
// ---------------------------------------------------------------------------

fn certified_send_jobs_in_flight() -> &'static Mutex<BTreeSet<PathBuf>> {
    static IN_FLIGHT: std::sync::OnceLock<Mutex<BTreeSet<PathBuf>>> = std::sync::OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(BTreeSet::new()))
}

struct CertifiedSendJobClaim(PathBuf);

impl CertifiedSendJobClaim {
    fn try_claim(job_file: &Path) -> Option<Self> {
        let mut in_flight = certified_send_jobs_in_flight()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        in_flight
            .insert(job_file.to_path_buf())
            .then(|| Self(job_file.to_path_buf()))
    }
}

impl Drop for CertifiedSendJobClaim {
    fn drop(&mut self) {
        certified_send_jobs_in_flight()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.0);
    }
}

/// `send_durable_certified_send_job`, unless another thread of this process
/// is already delivering the same job. Two writers of one job file could
/// otherwise put a completed job back to pending.
pub(super) fn send_durable_certified_send_job_exclusive(
    job_file: &Path,
    data_dir: &Path,
    topology_file: &Path,
) -> Result<TransportBatchSendReport, String> {
    let Some(_claim) = CertifiedSendJobClaim::try_claim(job_file) else {
        return Err(format!(
            "certified send job `{}` is already being delivered by this process",
            job_file.display()
        ));
    };
    send_durable_certified_send_job(job_file, data_dir, topology_file)
}

fn certified_send_target_workers() -> &'static Mutex<BTreeSet<(PathBuf, String)>> {
    static WORKERS: std::sync::OnceLock<Mutex<BTreeSet<(PathBuf, String)>>> =
        std::sync::OnceLock::new();
    WORKERS.get_or_init(|| Mutex::new(BTreeSet::new()))
}

/// Delivers one peer's owed blocks in height order on a background thread,
/// stopping at the first failure: the peer cannot apply a later block before
/// an earlier one. Returns false when a worker for this peer already runs.
fn spawn_certified_send_target_worker(
    data_dir: &Path,
    topology_file: &Path,
    target: &str,
    job_files: Vec<PathBuf>,
) -> Result<bool, String> {
    let key = (data_dir.to_path_buf(), target.to_string());
    {
        let mut workers = certified_send_target_workers()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !workers.insert(key.clone()) {
            return Ok(false);
        }
    }
    let release_key = key.clone();
    let data_dir = data_dir.to_path_buf();
    let topology_file = topology_file.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name(format!(
            "certified-delivery-{}",
            transport_artifact_component(target)
        ))
        .spawn(move || {
            struct Release((PathBuf, String));
            impl Drop for Release {
                fn drop(&mut self) {
                    certified_send_target_workers()
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&self.0);
                }
            }
            let _release = Release(key);
            for job_file in job_files {
                if send_durable_certified_send_job_exclusive(&job_file, &data_dir, &topology_file)
                    .is_err()
                {
                    break;
                }
            }
        });
    match spawned {
        Ok(_) => Ok(true),
        Err(error) => {
            certified_send_target_workers()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&release_key);
            Err(format!(
                "certified delivery worker spawn for `{target}` failed: {error}"
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// What this node still owes.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct QuarantinedCertifiedSend {
    job_id: String,
    /// None when neither the active job nor the record's job file can be read.
    block_height: Option<u64>,
    /// The job directory still in the outbox root, if any.
    active_job_file: Option<PathBuf>,
}

#[derive(Debug, Default)]
struct CertifiedSendObligations {
    /// Active jobs not completed and not set aside, sorted by target, height.
    pending: Vec<(PathBuf, DurableCertifiedSendJob)>,
    /// Jobs set aside as bad. Only a recoverable rotated-topology ack is not
    /// here: it is resent like a pending job, as the resume always did.
    quarantined: Vec<QuarantinedCertifiedSend>,
    /// Every active job id that has a quarantine marker, recoverable or not.
    marked_job_ids: BTreeSet<String>,
}

pub(super) fn read_published_certified_send_jobs(
    outbox_dir: &Path,
) -> Result<Vec<(PathBuf, DurableCertifiedSendJob)>, String> {
    // Only canonical job directories: a staging directory (an interrupted
    // enqueue or retirement) is not a job.
    let mut job_files = std::fs::read_dir(outbox_dir)
        .map_err(|error| format!("certified send outbox read failed: {error}"))?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(certified_send_job_id_is_canonical)
        })
        .map(|entry| entry.path().join("job.json"))
        .filter(|path| path.is_file())
        .take(CERTIFIED_SEND_OUTBOX_MAX_JOBS + 1)
        .collect::<Vec<_>>();
    if job_files.len() > CERTIFIED_SEND_OUTBOX_MAX_JOBS {
        return Err(format!(
            "certified send outbox contains more than {CERTIFIED_SEND_OUTBOX_MAX_JOBS} active jobs"
        ));
    }
    job_files.sort();
    let mut jobs = Vec::with_capacity(job_files.len());
    for job_file in job_files {
        let job = read_durable_certified_send_job(&job_file)?;
        jobs.push((job_file, job));
    }
    sort_durable_certified_send_jobs_for_resume(&mut jobs);
    Ok(jobs)
}

fn read_certified_send_obligations(
    data_dir: &Path,
    topology_file: &Path,
) -> Result<CertifiedSendObligations, String> {
    let outbox_dir = certified_send_outbox_dir(data_dir);
    let mut obligations = CertifiedSendObligations::default();
    if !outbox_dir.exists() {
        return Ok(obligations);
    }
    // Background compaction can rename a job between enumeration and read.
    let _guard = acquire_mutation_guard(data_dir)?;
    let jobs = read_published_certified_send_jobs(&outbox_dir)?;
    let current_topology = read_topology_file(&topology_file.to_path_buf()).ok();

    let quarantine_dir = certified_send_quarantine_dir(data_dir);
    // At most the bound per call: markers that are retired make room, so a
    // node that once gathered more than the bound drains them over a few
    // rounds instead of refusing every proposal.
    let mut quarantine_entries = if quarantine_dir.exists() {
        let entries = std::fs::read_dir(&quarantine_dir)
            .map_err(|error| format!("certified send quarantine read failed: {error}"))?
            .take(CERTIFIED_SEND_OUTBOX_MAX_JOBS)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("certified send quarantine entry failed: {error}"))?;
        entries
            .into_iter()
            .filter(|entry| {
                let Ok(file_type) = entry.file_type() else {
                    return false;
                };
                if file_type.is_symlink() || !file_type.is_dir() {
                    return false;
                }
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(certified_send_job_id_is_canonical)
            })
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    quarantine_entries.sort();

    let mut quarantined_job_ids = BTreeSet::new();
    for quarantine_entry in quarantine_entries {
        let Some(job_id) = quarantine_entry
            .file_name()
            .and_then(|value| value.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        obligations.marked_job_ids.insert(job_id.clone());
        let record = read_durable_certified_send_quarantine_record(
            &quarantine_entry.join("quarantine.json"),
        );
        let active_job = jobs.iter().find(|(_, job)| job.job_id == job_id);
        let recoverable = active_job
            .zip(record.as_ref().ok())
            .zip(current_topology.as_ref())
            .is_some_and(|(((job_file, job), record), topology)| {
                rotated_topology_ack_quarantine_is_recoverable(job_file, job, topology, record)
            });
        if recoverable {
            continue;
        }
        quarantined_job_ids.insert(job_id.clone());
        let job = active_job.map(|(_, job)| job.clone()).or_else(|| {
            record.as_ref().ok().and_then(|record| {
                read_durable_certified_send_job(Path::new(&record.job_file)).ok()
            })
        });
        obligations.quarantined.push(QuarantinedCertifiedSend {
            job_id,
            block_height: job.as_ref().map(|job| job.block_height),
            active_job_file: active_job.map(|(job_file, _)| job_file.clone()),
        });
    }
    obligations.pending = jobs
        .into_iter()
        .filter(|(_, job)| !job.completed && !quarantined_job_ids.contains(&job.job_id))
        .collect();
    Ok(obligations)
}

/// The identity of the local tip block as this node's delivery jobs name it.
#[derive(Debug, Clone)]
struct OwedTipBlock {
    topology_id: String,
    source: String,
    block_height: u64,
    certificate_id: String,
    block_hash: String,
}

fn completed_ack_matches(job: &DurableCertifiedSendJob, tip: &OwedTipBlock) -> bool {
    job.completed
        && job.block_height == tip.block_height
        && job.block_hash == tip.block_hash
        && job.ack.as_ref().is_some_and(|ack| {
            ack.block_height == tip.block_height && ack.block_tip_hash == tip.block_hash
        })
}

/// Peers with a durable acknowledgement of the tip block, from this node's
/// active jobs and tombstones of that block.
fn peers_holding_owed_tip(
    data_dir: &Path,
    tip: &OwedTipBlock,
    active_validators: &[String],
) -> BTreeSet<String> {
    let mut holders = BTreeSet::new();
    for target in active_validators {
        if target == &tip.source {
            continue;
        }
        let job_id = durable_certified_send_job_id(
            &tip.topology_id,
            &tip.source,
            target,
            tip.block_height,
            &tip.certificate_id,
            &tip.block_hash,
        );
        let candidates = [
            certified_send_outbox_dir(data_dir)
                .join(&job_id)
                .join("job.json"),
            certified_send_completed_dir(data_dir)
                .join(&job_id)
                .join("job.json"),
        ];
        let acknowledged = candidates.iter().any(|job_file| {
            job_file.is_file()
                && read_durable_certified_send_job(job_file)
                    .is_ok_and(|job| job.target == *target && completed_ack_matches(&job, tip))
        });
        if acknowledged {
            holders.insert(target.clone());
        }
    }
    holders
}

/// Moves a job aside the way an interrupted enqueue is cleaned up: renamed to
/// a staging directory, which the outbox already treats as disposable, then
/// removed. The directory is checked first: one holding a file the outbox does
/// not know (an operator's repair note, say) is left where it is, because a
/// staging directory that fails the cleanup check would stop every later
/// enqueue. Returns false when the job was left in place.
fn retire_certified_send_job_dir(
    data_dir: &Path,
    job_file: &Path,
    job_id: &str,
) -> Result<bool, String> {
    let job_dir = job_file
        .parent()
        .ok_or_else(|| "certified send job has no parent directory".to_string())?;
    let _guard = acquire_mutation_guard(data_dir)?;
    if job_dir != certified_send_outbox_dir(data_dir).join(job_id) {
        return Err("certified send directory does not match job identity".into());
    }
    if !require_certified_send_directory(job_dir, "retiring job")? {
        return Ok(false);
    }
    if let Err(error) = validate_certified_send_disposable_job_dir(job_dir, job_id) {
        static WARNED: std::sync::OnceLock<Mutex<BTreeSet<PathBuf>>> = std::sync::OnceLock::new();
        let first = WARNED
            .get_or_init(|| Mutex::new(BTreeSet::new()))
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(job_dir.to_path_buf());
        if first {
            eprintln!("WARN certified send job `{job_id}` left in place, not retired: {error}");
        }
        return Ok(false);
    }
    let outbox_dir = certified_send_outbox_dir(data_dir);
    let staging_dir = next_certified_send_staging_dir(&outbox_dir, job_id)?;
    std::fs::rename(job_dir, &staging_dir).map_err(|error| {
        format!(
            "certified send retire `{}` -> `{}` failed: {error}",
            job_dir.display(),
            staging_dir.display()
        )
    })?;
    sync_certified_send_directory(&outbox_dir, "outbox directory after retire")?;
    remove_certified_send_disposable_job_dir(&staging_dir, job_id)?;
    Ok(true)
}

/// Moves a quarantine marker to `resolved-quarantine/`, which keeps it for the
/// operator and takes it out of the count of jobs set aside.
fn retire_certified_send_quarantine_marker(data_dir: &Path, job_id: &str) -> Result<(), String> {
    let source = certified_send_quarantine_job_dir(data_dir, job_id);
    let root = certified_send_resolved_quarantine_dir(data_dir);
    std::fs::create_dir_all(&root).map_err(|error| {
        format!(
            "certified send resolved-quarantine root create `{}` failed: {error}",
            root.display()
        )
    })?;
    let destination = root.join(job_id);
    let result = if destination.exists() {
        std::fs::remove_dir_all(&source)
    } else {
        std::fs::rename(&source, &destination)
    };
    result.map_err(|error| {
        format!(
            "certified send quarantine retire `{}` failed: {error}",
            source.display()
        )
    })?;
    sync_certified_send_directory(
        &certified_send_quarantine_dir(data_dir),
        "quarantine directory after retire",
    )?;
    sync_certified_send_directory(&root, "resolved-quarantine directory after retire")
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub(super) struct CertifiedDeliveryGateReport {
    pub(super) schema: String,
    pub(super) pending: usize,
    pub(super) quarantined: usize,
    pub(super) local_tip_height: u64,
    pub(super) quorum: usize,
    /// Validators known to hold the local tip, when this node owes it.
    pub(super) tip_holders: Option<usize>,
    pub(super) retired_jobs: usize,
    /// Quarantine markers moved to `resolved-quarantine/`.
    pub(super) retired_quarantine_markers: usize,
    /// Jobs too old to push that hold unknown files and were left in place.
    pub(super) unretirable_jobs: usize,
    /// Markers whose job could not be read; they never block a proposal.
    pub(super) unreadable_quarantine_markers: usize,
    pub(super) background_targets: Vec<String>,
    pub(super) waited_ms: f64,
    pub(super) outbox_resume_ms: f64,
    #[serde(skip)]
    pub(super) work: DurableCertifiedSendWorkReport,
}

// Never discard a remaining push just because the height is old. Confirm
// the same block and its batch are available through the catch-up store.
fn catch_up_has_job(data_dir: &Path, job: &DurableCertifiedSendJob) -> bool {
    let store = postfiat_storage::NodeStore::new(data_dir);
    let Ok(blocks) = store.read_blocks_window(Some(job.block_height), 1) else {
        return false;
    };
    let Some(block) = blocks.first() else {
        return false;
    };
    let header = &block.header;
    if header.height != job.block_height
        || header.block_hash != job.block_hash
        || header.state_root != job.expected_state_root
        || header.batch_kind != job.batch_kind
    {
        return false;
    }
    match store.transactional_storage_active() {
        Ok(true) => store
            .transactional_store()
            .and_then(|store| store.archived_batch(&header.batch_kind, &header.batch_id))
            .is_ok_and(|batch| batch.is_some()),
        Ok(false) => store
            .read_batch_archive()
            .is_ok_and(|archive| archive.find(&header.batch_kind, &header.batch_id).is_some()),
        Err(_) => false,
    }
}

/// Run independently of proposals. Do not take the proposal gate, wait for
/// peers, or recover above-tip jobs here. A pass moves at most one intent
/// of acks and one small batch of stale pushes.
pub(super) fn drain_certified_send_pass(
    data_dir: &Path,
    topology_file: &Path,
    height: u64,
) -> Result<bool, String> {
    if !certified_send_outbox_dir(data_dir).exists() {
        return Ok(false);
    }
    let compacted = compact_delivery_batch(data_dir, DELIVERY_DRAIN_BATCH)?.compacted;
    let obligations = read_certified_send_obligations(data_dir, topology_file)?;
    let mut examined = 0;
    let mut retired = 0;
    // Keep the store open only during one bounded set of archive checks.
    let mut lease = None;
    let mut targets = BTreeMap::<String, Vec<PathBuf>>::new();
    for (path, job) in obligations.pending {
        if job.block_height > height {
            continue;
        }
        if job
            .block_height
            .saturating_add(certified_send_max_push_lag_blocks())
            < height
        {
            if obligations.marked_job_ids.contains(&job.job_id) {
                continue;
            }
            if examined == DELIVERY_DRAIN_BATCH {
                break;
            }
            examined += 1;
            if lease.is_none() {
                lease = postfiat_storage::NodeStore::new(data_dir)
                    .transactional_store_lease()
                    .map_err(|error| format!("delivery history unavailable: {error}"))?;
            }
            if let Some(_claim) = CertifiedSendJobClaim::try_claim(&path) {
                if catch_up_has_job(data_dir, &job)
                    && retire_certified_send_job_dir(data_dir, &path, &job.job_id)?
                {
                    retired += 1;
                }
            }
        } else {
            targets.entry(job.target).or_default().push(path);
        }
    }
    drop(lease);
    if (examined == DELIVERY_DRAIN_BATCH && retired > 0) || compacted == DELIVERY_DRAIN_BATCH {
        return Ok(true);
    }
    for (target, paths) in targets {
        spawn_certified_send_target_worker(data_dir, topology_file, &target, paths)?;
    }
    Ok(false)
}

/// The proposal precondition. Ok means a quorum (counting this node) holds
/// every block this node still owes; deliveries still owed carry on in the
/// background. Err refuses the proposal, as the old outbox check did.
pub(super) fn certified_delivery_quorum_gate(
    data_dir: &Path,
    topology_file: &Path,
    wait_ms: u64,
) -> Result<CertifiedDeliveryGateReport, String> {
    certified_delivery_quorum_check(data_dir, topology_file, wait_ms)?
}

/// A kill between peer directory renames can leave a valid job for only
/// part of the active set. Reconstruct the set while the parent is still
/// current. Re-enqueue validates existing jobs and completed tombstones.
pub(super) fn repair_interrupted_enqueue(
    data_dir: &Path,
    topology_file: &Path,
    local: &StatusReport,
    job_file: &Path,
    job: &DurableCertifiedSendJob,
) -> Result<(), String> {
    if job.batch_kind != "transparent" || job.block_height != local.block_height.saturating_add(1) {
        return Ok(());
    }
    let topology = read_topology_file(&topology_file.to_path_buf())?;
    validate_durable_certified_send_current_deployment(job, &topology, local)?;
    validate_durable_certified_send_payloads(job_file, job)?;
    let targets = active_transport_targets(
        data_dir,
        &topology,
        local,
        job.block_height,
        "certified recovery",
    )?;
    let dir = job_file.parent().ok_or("missing certified job directory")?;
    for (target, result) in enqueue_durable_certified_send_jobs_batch(
        data_dir,
        &topology,
        &local.node_id,
        &targets,
        &job.batch_kind,
        job.block_height,
        &job.certificate_id,
        &job.block_hash,
        &job.expected_state_root,
        &dir.join("batch.json"),
        &dir.join("certificate.json"),
        job.timeout_ms,
        job.send_retries,
        job.retry_backoff_ms,
    ) {
        result.map_err(|e| format!("cannot recover certified delivery to `{target}`: {e}"))?;
    }
    // All renames may have survived a crash immediately before the shared
    // sync. In that case the idempotent enqueue did no new writes.
    sync_certified_send_directory(&certified_send_outbox_dir(data_dir), "recovered outbox")
}

/// The gate with its two failures apart: the outer Err is a fault reading the
/// node's own records, the inner Err a refusal (no quorum holds an owed block).
pub(super) fn certified_delivery_quorum_check(
    data_dir: &Path,
    topology_file: &Path,
    wait_ms: u64,
) -> Result<Result<CertifiedDeliveryGateReport, String>, String> {
    let start = Instant::now();
    let mut report = CertifiedDeliveryGateReport {
        schema: CERTIFIED_DELIVERY_GATE_SCHEMA.to_string(),
        ..CertifiedDeliveryGateReport::default()
    };
    let mut obligations = read_certified_send_obligations(data_dir, topology_file)?;
    if obligations.pending.is_empty() && obligations.quarantined.is_empty() {
        report.outbox_resume_ms = monotonic_elapsed_ms(start);
        return Ok(Ok(report));
    }
    let store = postfiat_storage::NodeStore::new(data_dir);
    let mut tip = store
        .read_chain_tip()
        .map_err(|error| format!("certified delivery gate chain tip read failed: {error}"))?;

    // A job above the local tip means this node certified a block and stopped
    // before applying it. Apply it first, as a resume always did.
    if let Some((job_file, job)) = obligations
        .pending
        .iter()
        .filter(|(_, job)| job.block_height > tip.height)
        .min_by_key(|(_, job)| job.block_height)
    {
        let local_status = status(NodeOptions {
            data_dir: data_dir.to_path_buf(),
        })
        .map_err(|error| format!("certified delivery gate local status failed: {error}"))?;
        repair_interrupted_enqueue(data_dir, topology_file, &local_status, job_file, job)?;
        ensure_durable_certified_send_local_block(data_dir, job_file, job, &local_status).map_err(
            |error| format!("certified delivery gate could not apply owed block locally: {error}"),
        )?;
        tip = store
            .read_chain_tip()
            .map_err(|error| format!("certified delivery gate chain tip read failed: {error}"))?;
        obligations = read_certified_send_obligations(data_dir, topology_file)?;
    }
    report.pending = obligations.pending.len();
    report.quarantined = obligations.quarantined.len();
    report.local_tip_height = tip.height;

    let push_lag = certified_send_max_push_lag_blocks();
    // Jobs set aside as bad. One whose job cannot be read (its record names a
    // tombstone since compacted, say) has no height to check: it never blocks
    // and its marker is moved to resolved-quarantine/. One too old to push is
    // retired with its job directory, so markers never pile up to the bound.
    let mut quarantined = Vec::with_capacity(obligations.quarantined.len());
    for record in std::mem::take(&mut obligations.quarantined) {
        let retire = match record.block_height {
            None => {
                report.unreadable_quarantine_markers =
                    report.unreadable_quarantine_markers.saturating_add(1);
                record.active_job_file.is_none()
            }
            Some(height) => height.saturating_add(push_lag) < tip.height,
        };
        let job_dir_gone = match (retire, record.active_job_file.as_ref()) {
            (false, _) => false,
            (true, None) => true,
            (true, Some(job_file)) => match CertifiedSendJobClaim::try_claim(job_file) {
                Some(_claim) => {
                    let job = read_durable_certified_send_job(job_file)?;
                    catch_up_has_job(data_dir, &job)
                        && retire_certified_send_job_dir(data_dir, job_file, &record.job_id)?
                }
                None => false,
            },
        };
        if retire && job_dir_gone {
            retire_certified_send_quarantine_marker(data_dir, &record.job_id)?;
            report.retired_quarantine_markers = report.retired_quarantine_markers.saturating_add(1);
        } else {
            quarantined.push(record);
        }
    }
    obligations.quarantined = quarantined;
    report.quarantined = obligations.quarantined.len();

    // Heights still owed, from pending jobs and set-aside jobs of known height.
    let owed_heights = obligations
        .pending
        .iter()
        .map(|(_, job)| job.block_height)
        .chain(
            obligations
                .quarantined
                .iter()
                .filter_map(|record| record.block_height),
        )
        .collect::<BTreeSet<_>>();
    if let Some(above) = owed_heights.iter().find(|height| **height > tip.height) {
        return Ok(Err(format!(
            "certified delivery owes block {above} above the local tip {}; refusing a new proposal",
            tip.height
        )));
    }

    // Peers far behind: retire their old per-block jobs; they pull instead.
    let mut kept = Vec::with_capacity(obligations.pending.len());
    let mut lease = None;
    for (job_file, job) in std::mem::take(&mut obligations.pending) {
        let lagging = job.block_height.saturating_add(push_lag) < tip.height;
        // Holding the job's claim keeps a running worker from opening it
        // while it is moved away; a job being sent right now is kept.
        if lagging && report.retired_jobs + report.unretirable_jobs >= DELIVERY_DRAIN_BATCH {
            // The background pass continues these. Do not retransmit the backlog.
            continue;
        }
        let claim = lagging
            .then(|| CertifiedSendJobClaim::try_claim(&job_file))
            .flatten();
        match claim {
            None => kept.push((job_file, job)),
            Some(_claim) => {
                if lease.is_none() {
                    lease = store.transactional_store_lease().map_err(|error| {
                        format!("certified delivery history unavailable: {error}")
                    })?;
                }
                if catch_up_has_job(data_dir, &job)
                    && retire_certified_send_job_dir(data_dir, &job_file, &job.job_id)?
                {
                    if obligations.marked_job_ids.contains(&job.job_id) {
                        retire_certified_send_quarantine_marker(data_dir, &job.job_id)?;
                        report.retired_quarantine_markers += 1;
                    }
                    report.retired_jobs = report.retired_jobs.saturating_add(1);
                } else {
                    // Below the tip, so it never blocks; left for the operator.
                    report.unretirable_jobs = report.unretirable_jobs.saturating_add(1);
                }
            }
        }
    }
    drop(lease);
    obligations.pending = kept;

    // Background delivery, one worker per peer still owed something.
    let mut by_target = BTreeMap::<String, Vec<PathBuf>>::new();
    for (job_file, job) in &obligations.pending {
        by_target
            .entry(job.target.clone())
            .or_default()
            .push(job_file.clone());
    }
    for (target, job_files) in &by_target {
        if spawn_certified_send_target_worker(data_dir, topology_file, target, job_files.clone())? {
            report.background_targets.push(target.clone());
        }
    }

    if !owed_heights.contains(&tip.height) {
        // Everything owed is below the tip, so a quorum holds it.
        report.outbox_resume_ms = monotonic_elapsed_ms(start);
        return Ok(Ok(report));
    }

    let active_validators = postfiat_node::active_validator_ids_for_node(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| format!("certified delivery gate active validator read failed: {error}"))?;
    let quorum = bft_quorum_threshold(active_validators.len())
        .map_err(|error| format!("certified delivery gate quorum failed: {error}"))?;
    report.quorum = quorum;

    let owed_tip = obligations
        .pending
        .iter()
        .map(|(_, job)| job)
        .find(|job| job.block_height == tip.height && job.block_hash == tip.block_hash)
        .map(|job| OwedTipBlock {
            topology_id: job.topology_id.clone(),
            source: job.source.clone(),
            block_height: job.block_height,
            certificate_id: job.certificate_id.clone(),
            block_hash: job.block_hash.clone(),
        })
        .or_else(|| owed_tip_from_quarantine(data_dir, &obligations, &tip));
    let deadline = start + Duration::from_millis(wait_ms);
    let mut last_spawn = Instant::now();
    loop {
        let holders = 1 + owed_tip
            .as_ref()
            .map(|owed| peers_holding_owed_tip(data_dir, owed, &active_validators).len())
            .unwrap_or(0);
        report.tip_holders = Some(holders);
        if holders >= quorum {
            break;
        }
        if Instant::now() >= deadline {
            report.waited_ms = monotonic_elapsed_ms(start);
            return Ok(Err(format!(
                "certified delivery: block {} is held by {holders} of {} validators, below the quorum of {quorum}; {} delivery job(s) still owed ({} set aside); refusing a new proposal",
                tip.height,
                active_validators.len(),
                report.pending + report.quarantined,
                report.quarantined,
            )));
        }
        std::thread::sleep(Duration::from_millis(CERTIFIED_DELIVERY_GATE_POLL_MS));
        // A worker stops at its first failure; start it again while waiting.
        if last_spawn.elapsed() >= Duration::from_millis(CERTIFIED_DELIVERY_GATE_RESPAWN_MS) {
            last_spawn = Instant::now();
            for (target, job_files) in &by_target {
                spawn_certified_send_target_worker(
                    data_dir,
                    topology_file,
                    target,
                    job_files.clone(),
                )?;
            }
        }
    }
    report.waited_ms = monotonic_elapsed_ms(start);
    report.outbox_resume_ms = report.waited_ms;
    Ok(Ok(report))
}

/// The tip block's identity when the only job left for it is set aside.
fn owed_tip_from_quarantine(
    data_dir: &Path,
    obligations: &CertifiedSendObligations,
    tip: &postfiat_types::ChainTipState,
) -> Option<OwedTipBlock> {
    obligations
        .quarantined
        .iter()
        .filter(|record| record.block_height == Some(tip.height))
        .find_map(|record| {
            let candidates = [
                certified_send_outbox_dir(data_dir)
                    .join(&record.job_id)
                    .join("job.json"),
                certified_send_completed_dir(data_dir)
                    .join(&record.job_id)
                    .join("job.json"),
            ];
            candidates
                .iter()
                .find_map(|job_file| read_durable_certified_send_job(job_file).ok())
        })
        .filter(|job| job.block_height == tip.height && job.block_hash == tip.block_hash)
        .map(|job| OwedTipBlock {
            topology_id: job.topology_id,
            source: job.source,
            block_height: job.block_height,
            certificate_id: job.certificate_id,
            block_hash: job.block_hash,
        })
}
