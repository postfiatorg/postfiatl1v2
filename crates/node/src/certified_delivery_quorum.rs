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
/// them. With `CERTIFIED_SEND_OUTBOX_MAX_JOBS = 1024` this keeps every peer's
/// share of the outbox below the bound up to 31 peers.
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
    block_height: Option<u64>,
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

fn read_certified_send_obligations(
    data_dir: &Path,
    topology_file: &Path,
) -> Result<CertifiedSendObligations, String> {
    let outbox_dir = certified_send_outbox_dir(data_dir);
    let mut obligations = CertifiedSendObligations::default();
    if !outbox_dir.exists() {
        return Ok(obligations);
    }
    let mut job_files = std::fs::read_dir(&outbox_dir)
        .map_err(|error| format!("certified send outbox read failed: {error}"))?
        .filter_map(Result::ok)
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
    let current_topology = read_topology_file(&topology_file.to_path_buf()).ok();

    let quarantine_dir = certified_send_quarantine_dir(data_dir);
    let mut quarantine_entries = if quarantine_dir.exists() {
        let entries = std::fs::read_dir(&quarantine_dir)
            .map_err(|error| format!("certified send quarantine read failed: {error}"))?
            .take(CERTIFIED_SEND_OUTBOX_MAX_JOBS + 1)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("certified send quarantine entry failed: {error}"))?;
        if entries.len() > CERTIFIED_SEND_OUTBOX_MAX_JOBS {
            return Err(format!(
                "certified send outbox contains more than {CERTIFIED_SEND_OUTBOX_MAX_JOBS} quarantine entries"
            ));
        }
        entries
            .into_iter()
            .filter(|entry| entry.path().is_dir())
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
/// removed. A crash between the two leaves only an orphan staging directory.
fn retire_lagging_certified_send_job(
    data_dir: &Path,
    job_file: &Path,
    job: &DurableCertifiedSendJob,
) -> Result<(), String> {
    let job_dir = job_file
        .parent()
        .ok_or_else(|| "certified send job has no parent directory".to_string())?;
    let outbox_dir = certified_send_outbox_dir(data_dir);
    let staging_dir = next_certified_send_staging_dir(&outbox_dir, &job.job_id)?;
    std::fs::rename(job_dir, &staging_dir).map_err(|error| {
        format!(
            "certified send retire `{}` -> `{}` failed: {error}",
            job_dir.display(),
            staging_dir.display()
        )
    })?;
    sync_certified_send_directory(&outbox_dir, "outbox directory after retire")?;
    remove_certified_send_disposable_job_dir(&staging_dir, &job.job_id)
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
    pub(super) background_targets: Vec<String>,
    pub(super) waited_ms: f64,
    pub(super) outbox_resume_ms: f64,
    #[serde(skip)]
    pub(super) work: DurableCertifiedSendWorkReport,
}

/// The proposal precondition. Ok means a quorum (counting this node) holds
/// every block this node still owes; deliveries still owed carry on in the
/// background. Err refuses the proposal, as the old outbox check did.
pub(super) fn certified_delivery_quorum_gate(
    data_dir: &Path,
    topology_file: &Path,
    wait_ms: u64,
) -> Result<CertifiedDeliveryGateReport, String> {
    let start = Instant::now();
    let mut report = CertifiedDeliveryGateReport {
        schema: CERTIFIED_DELIVERY_GATE_SCHEMA.to_string(),
        ..CertifiedDeliveryGateReport::default()
    };
    let mut obligations = read_certified_send_obligations(data_dir, topology_file)?;
    if obligations.pending.is_empty() && obligations.quarantined.is_empty() {
        report.outbox_resume_ms = monotonic_elapsed_ms(start);
        return Ok(report);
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

    // Heights still owed. A marker whose job cannot be read is assumed to be
    // for the tip: every job this node ever made is for a block at or below it.
    let owed_heights = obligations
        .pending
        .iter()
        .map(|(_, job)| job.block_height)
        .chain(
            obligations
                .quarantined
                .iter()
                .map(|record| record.block_height.unwrap_or(tip.height)),
        )
        .collect::<BTreeSet<_>>();
    if let Some(above) = owed_heights.iter().find(|height| **height > tip.height) {
        return Err(format!(
            "certified delivery owes block {above} above the local tip {}; refusing a new proposal",
            tip.height
        ));
    }

    // Peers far behind: retire their old per-block jobs; they pull instead.
    let push_lag = certified_send_max_push_lag_blocks();
    let mut kept = Vec::with_capacity(obligations.pending.len());
    for (job_file, job) in std::mem::take(&mut obligations.pending) {
        let lagging = job.block_height.saturating_add(push_lag) < tip.height;
        // Holding the job's claim keeps a running worker from opening it
        // while it is moved away; a job being sent right now is kept.
        let claim = (lagging && !obligations.marked_job_ids.contains(&job.job_id))
            .then(|| CertifiedSendJobClaim::try_claim(&job_file))
            .flatten();
        if claim.is_some() {
            retire_lagging_certified_send_job(data_dir, &job_file, &job)?;
            report.retired_jobs = report.retired_jobs.saturating_add(1);
        } else {
            kept.push((job_file, job));
        }
    }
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
        return Ok(report);
    }

    let active_validators = active_validator_ids_for_node(NodeOptions {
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
            return Err(format!(
                "certified delivery: block {} is held by {holders} of {} validators, below the quorum of {quorum}; {} delivery job(s) still owed ({} set aside); refusing a new proposal",
                tip.height,
                active_validators.len(),
                report.pending + report.quarantined,
                report.quarantined,
            ));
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
    Ok(report)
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
        .filter(|record| record.block_height.unwrap_or(tip.height) == tip.height)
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
