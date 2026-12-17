//! Timers for the path from a block's certificate to the client's receipt.
//!
//! Measurement only. Nothing here changes a write, a sleep, a timeout or a
//! message. The setting `POSTFIAT_VALIDATOR_SEND_TIMERS` is read from the
//! environment once per process and then held. It is on only when its trimmed
//! value is exactly `1`.
//!
//! With the setting off no timer value exists: every call site holds `None`
//! and reads no clock, and the validator emits exactly the events and report
//! fields it emitted before. With it on, the round report, the `block` event
//! and the `receipt_confirmed` event gain the fields below. `rpc-serve` and
//! the validator loop are commonly separate processes and each reads the
//! setting for itself.
//!
//! Every interval is the difference of two monotonic instants taken in this
//! process and cannot be negative. Unix times are carried beside them only so
//! that events of different machines can be matched.

use super::*;

/// One setting for every timer on the payment path.
pub(crate) const RECEIPT_PATH_TIMERS_ENV: &str = "POSTFIAT_VALIDATOR_SEND_TIMERS";

pub(crate) fn setting_is_on(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// The setting of this process: read from the environment on first use, never
/// again.
pub(crate) fn enabled() -> bool {
    #[cfg(test)]
    if let Some(on) = test_hooks::setting_override() {
        return on;
    }
    static SETTING: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SETTING.get_or_init(|| setting_is_on(std::env::var(RECEIPT_PATH_TIMERS_ENV).ok().as_deref()))
}

/// Every clock read the timers add is made here or in `unix_ms_now`, so a
/// test can count them.
pub(crate) fn now() -> Instant {
    #[cfg(test)]
    test_hooks::count_clock_read();
    Instant::now()
}

fn unix_ms_now() -> u64 {
    #[cfg(test)]
    test_hooks::count_clock_read();
    crate::validator_loop::unix_ms()
}

fn ms_between(from: Instant, to: Instant) -> f64 {
    to.saturating_duration_since(from).as_secs_f64() * 1000.0
}

/// Milliseconds from `start` to now.
pub(crate) fn ms_since(start: Instant) -> f64 {
    ms_between(start, now())
}

/// One milestone of a round: the monotonic instant intervals are taken from,
/// and the Unix time of the same moment for matching across machines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Boundary {
    at: Instant,
    unix_ms: u64,
}

impl Boundary {
    pub(crate) fn now() -> Self {
        Self {
            at: now(),
            unix_ms: unix_ms_now(),
        }
    }

    /// The Unix time of the milestone.
    pub(crate) fn unix_ms(self) -> u64 {
        self.unix_ms
    }

    /// A milestone at a given instant and Unix time.
    #[cfg(test)]
    pub(crate) fn from_existing(at: Instant, unix_ms: u64) -> Self {
        Self { at, unix_ms }
    }
}

/// What one voter reported about its own handling of one vote request. These
/// are the numbers the voter already returns in its reply.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct VoterSideTimers {
    total_ms: f64,
    transport_read_ms: f64,
    request_parse_ms: f64,
    request_validate_ms: f64,
    auth_validate_ms: f64,
    signed_proposal_policy_ms: f64,
    request_dir_ms: f64,
    batch_file_write_ms: f64,
    proposal_file_write_ms: f64,
    vote_creation_ms: f64,
    vote_lock_reservation_ms: f64,
    vote_signing_ms: f64,
    response_build_ms: f64,
    response_json_serde_ms: f64,
}

/// One vote request of one approval round: the proposer's own clock for the
/// request, and the voter's clock for handling it when the reply carried one.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct VoterRoundTimers {
    voter: String,
    request_ms: f64,
    connect_ms: f64,
    write_ms: f64,
    read_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    voter_side: Option<VoterSideTimers>,
}

impl VoterRoundTimers {
    pub(crate) fn from_request(
        voter: &str,
        request: &TransportBlockVoteRequestTimingReport,
    ) -> Self {
        Self {
            voter: voter.to_string(),
            request_ms: request.total_ms,
            connect_ms: request.transport_connect_ms,
            write_ms: request.transport_write_ms,
            read_ms: request.transport_read_ms,
            voter_side: request
                .remote_handling
                .as_ref()
                .map(|remote| VoterSideTimers {
                    total_ms: remote.total_ms,
                    transport_read_ms: remote.transport_read_ms,
                    request_parse_ms: remote.request_parse_ms,
                    request_validate_ms: remote.request_validate_ms,
                    auth_validate_ms: remote.auth_validate_ms,
                    signed_proposal_policy_ms: remote.signed_proposal_policy_ms,
                    request_dir_ms: remote.request_dir_ms,
                    batch_file_write_ms: remote.batch_file_write_ms,
                    proposal_file_write_ms: remote.proposal_file_write_ms,
                    vote_creation_ms: remote.vote_creation_ms,
                    vote_lock_reservation_ms: remote.block_vote_breakdown.vote_lock_reservation_ms,
                    vote_signing_ms: remote.block_vote_breakdown.mldsa_signing_ms,
                    response_build_ms: remote.response_build_ms,
                    response_json_serde_ms: remote.response_json_serde_ms,
                }),
        }
    }
}

/// The phases of a round the report already times and the `block` event does
/// not carry.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub(crate) struct RoundPhases {
    pub(crate) total_ms: f64,
    pub(crate) setup_ms: f64,
    pub(crate) target_selection_ms: f64,
    pub(crate) local_vote_ms: f64,
    pub(crate) consensus_v2_prepare_qc_ms: f64,
    pub(crate) consensus_v2_precommit_qc_ms: f64,
    pub(crate) consensus_v2_commit_assembly_ms: f64,
    pub(crate) consensus_v2_commit_attach_write_ms: f64,
    pub(crate) post_apply_status_ms: f64,
    pub(crate) local_commit_publish_ms: f64,
    pub(crate) client_visible_finality_ms: f64,
    pub(crate) verification_ms: f64,
}

/// The receipt-path timers of one round. A round report holds one only when
/// the setting is on.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct ReceiptPathRoundTimers {
    #[serde(skip)]
    built: Option<Boundary>,
    #[serde(skip)]
    certified: Option<Boundary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proposal_built_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    certified_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    round_start_to_certified_ms: Option<f64>,
    durable_delivery_jobs_ms: f64,
    durable_delivery_jobs: u64,
    durable_delivery_jobs_failed: u64,
    phases: RoundPhases,
    prepare_voters: Vec<VoterRoundTimers>,
    precommit_voters: Vec<VoterRoundTimers>,
}

/// Collects the marks of one round as it runs. A round holds one only when
/// the setting is on; every method reads a clock or copies numbers the round
/// already holds.
#[derive(Debug, Default)]
pub(crate) struct RoundMarks {
    built: Option<Boundary>,
    certified: Option<Boundary>,
    round_start_to_certified_ms: Option<f64>,
    durable_delivery_jobs_ms: f64,
    durable_delivery_jobs: u64,
    durable_delivery_jobs_failed: u64,
    precommit_voters: Vec<VoterRoundTimers>,
}

impl RoundMarks {
    /// `None` when the setting is off.
    pub(crate) fn start() -> Option<Self> {
        enabled().then(Self::default)
    }

    /// The proposal is built. Returns the Unix time of the mark, which the
    /// caller's own trace of the same moment reuses.
    pub(crate) fn proposal_built(&mut self) -> u64 {
        let boundary = Boundary::now();
        self.built = Some(boundary);
        boundary.unix_ms
    }

    /// The block's certificate exists. Returns the Unix time of the mark.
    pub(crate) fn certified(&mut self, round_start: Instant) -> u64 {
        let boundary = Boundary::now();
        self.certified = Some(boundary);
        self.round_start_to_certified_ms = Some(ms_between(round_start, boundary.at));
        boundary.unix_ms
    }

    /// The per-peer durable delivery jobs were written: how long the batch
    /// write took, how many jobs it queued and how many it could not queue.
    pub(crate) fn durable_delivery_jobs_written(
        &mut self,
        write_start: Instant,
        queued: usize,
        failed: usize,
    ) {
        self.durable_delivery_jobs_ms = ms_since(write_start);
        self.durable_delivery_jobs = queued as u64;
        self.durable_delivery_jobs_failed = failed as u64;
    }

    pub(crate) fn precommit_voter(
        &mut self,
        voter: &str,
        request: &TransportBlockVoteRequestTimingReport,
    ) {
        self.precommit_voters
            .push(VoterRoundTimers::from_request(voter, request));
    }

    pub(crate) fn finish_with(
        self,
        prepare_voters: Vec<VoterRoundTimers>,
        phases: RoundPhases,
    ) -> ReceiptPathRoundTimers {
        ReceiptPathRoundTimers {
            built: self.built,
            certified: self.certified,
            proposal_built_unix_ms: self.built.map(|boundary| boundary.unix_ms),
            certified_unix_ms: self.certified.map(|boundary| boundary.unix_ms),
            round_start_to_certified_ms: self.round_start_to_certified_ms,
            durable_delivery_jobs_ms: self.durable_delivery_jobs_ms,
            durable_delivery_jobs: self.durable_delivery_jobs,
            durable_delivery_jobs_failed: self.durable_delivery_jobs_failed,
            phases,
            prepare_voters,
            precommit_voters: self.precommit_voters,
        }
    }

    /// Reads the first-round voters and the phases the event does not carry
    /// out of the finished round timings.
    pub(crate) fn finish(
        self,
        timings: &TransportPeerCertifiedBatchRoundTimingsReport,
    ) -> ReceiptPathRoundTimers {
        self.finish_with(
            timings
                .vote_request_targets
                .iter()
                .filter_map(|target| {
                    target
                        .vote_request_breakdown
                        .as_ref()
                        .map(|request| VoterRoundTimers::from_request(&target.target, request))
                })
                .collect(),
            RoundPhases {
                total_ms: timings.total_ms,
                setup_ms: timings.setup_ms,
                target_selection_ms: timings.target_selection_ms,
                local_vote_ms: timings.local_vote_ms,
                consensus_v2_prepare_qc_ms: timings.consensus_v2_prepare_qc_ms,
                consensus_v2_precommit_qc_ms: timings.consensus_v2_precommit_qc_ms,
                consensus_v2_commit_assembly_ms: timings.consensus_v2_commit_assembly_ms,
                consensus_v2_commit_attach_write_ms: timings.consensus_v2_commit_attach_write_ms,
                post_apply_status_ms: timings.post_apply_status_ms,
                local_commit_publish_ms: timings.local_commit_publish_ms,
                client_visible_finality_ms: timings.client_visible_finality_ms,
                verification_ms: timings.verification_ms,
            },
        )
    }
}

/// What the validator loop holds around one round, outside the round.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoopRoundMarks {
    pub(crate) round_start: Boundary,
    pub(crate) block_logged: Boundary,
    pub(crate) post_round_tip_read_ms: Option<f64>,
    pub(crate) post_round_mempool_prune_ms: Option<f64>,
}

/// Adds the receipt-path fields to a `block` event. It is called only for a
/// round that carried receipt-path timers, so only when the setting is on. An
/// empty round and a payment round get the same fields.
pub(crate) fn extend_block_event(
    event: &mut serde_json::Value,
    round: &ReceiptPathRoundTimers,
    marks: LoopRoundMarks,
) {
    let Some(event) = event.as_object_mut() else {
        return;
    };
    if let Some(timings) = event
        .get_mut("round_timings_ms")
        .and_then(serde_json::Value::as_object_mut)
    {
        if let Ok(serde_json::Value::Object(phases)) = serde_json::to_value(&round.phases) {
            timings.extend(phases);
        }
        timings.insert(
            "durable_delivery_jobs_ms".into(),
            round.durable_delivery_jobs_ms.into(),
        );
        timings.insert(
            "durable_delivery_jobs".into(),
            round.durable_delivery_jobs.into(),
        );
        timings.insert(
            "durable_delivery_jobs_failed".into(),
            round.durable_delivery_jobs_failed.into(),
        );
        timings.insert(
            "post_round_tip_read_ms".into(),
            marks.post_round_tip_read_ms.into(),
        );
        timings.insert(
            "post_round_mempool_prune_ms".into(),
            marks.post_round_mempool_prune_ms.into(),
        );
        timings.insert(
            "prepare_voters".into(),
            serde_json::to_value(&round.prepare_voters).unwrap_or_default(),
        );
        timings.insert(
            "precommit_voters".into(),
            serde_json::to_value(&round.precommit_voters).unwrap_or_default(),
        );
    }
    let interval = |from: Option<Boundary>, to: Option<Boundary>| {
        from.zip(to).map(|(from, to)| ms_between(from.at, to.at))
    };
    let (start, logged) = (Some(marks.round_start), Some(marks.block_logged));
    event.insert(
        "phase_split".into(),
        serde_json::json!({
            "unix_ms": {
                "round_start": marks.round_start.unix_ms,
                "built": round.built.map(|boundary| boundary.unix_ms),
                "certified": round.certified.map(|boundary| boundary.unix_ms),
                "block_logged": marks.block_logged.unix_ms,
            },
            "interval_ms": {
                "build": interval(start, round.built),
                "votes": interval(round.built, round.certified),
                "post_cert": interval(round.certified, logged),
                "round": interval(start, logged),
            },
        }),
    );
}

/// Counters of the thread that answers one waiting client. The thread holds
/// one only when the setting is on.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ReceiptWaitTimers {
    already_final: bool,
    polls: u64,
    store_probes: u64,
    store_probe_ms: f64,
    store_probe_max_ms: f64,
    busy_sleeps: u64,
    busy_sleep_ms: f64,
}

impl ReceiptWaitTimers {
    /// `None` when the setting is off. `already_final` says the receipt was
    /// found before any wait.
    pub(crate) fn start(already_final: impl FnOnce() -> bool) -> Option<Self> {
        enabled().then(|| Self {
            already_final: already_final(),
            ..Self::default()
        })
    }

    /// One pass of the wait loop.
    pub(crate) fn poll(&mut self) {
        self.polls += 1;
    }

    /// One read of the store for the receipt, which includes its wait for the
    /// database file. `probe_end` is the instant the wait loop itself took
    /// after the read.
    pub(crate) fn store_probe(&mut self, probe_start: Instant, probe_end: Instant) {
        let elapsed = ms_between(probe_start, probe_end);
        self.store_probes += 1;
        self.store_probe_ms += elapsed;
        self.store_probe_max_ms = self.store_probe_max_ms.max(elapsed);
    }

    /// One sleep of the long busy backoff, taken after the store answered
    /// busy.
    pub(crate) fn busy_sleep(&mut self, sleep_start: Instant) {
        self.busy_sleeps += 1;
        self.busy_sleep_ms += ms_since(sleep_start);
    }

    /// Adds `receipt_wait` to a `receipt_confirmed` event, which already
    /// carries the transaction id. `wait_ms` ended when the receipt was
    /// confirmed.
    pub(crate) fn extend_receipt_event(&self, event: &mut serde_json::Value, wait_ms: f64) {
        if let Some(event) = event.as_object_mut() {
            event.insert(
                "receipt_wait".into(),
                serde_json::json!({
                    "wait_ms": wait_ms,
                    "already_final": self.already_final,
                    "polls": self.polls,
                    "store_probes": self.store_probes,
                    "store_probe_ms": self.store_probe_ms,
                    "store_probe_max_ms": self.store_probe_max_ms,
                    "busy_sleeps": self.busy_sleeps,
                    "busy_sleep_ms": self.busy_sleep_ms,
                }),
            );
        }
    }
}

/// Test control of the setting and a count of the clock reads the timers
/// make, both per thread: a test drives the production code on its own thread
/// and no other test sees its setting.
#[cfg(test)]
pub(crate) mod test_hooks {
    use std::cell::Cell;

    thread_local! {
        static SETTING: Cell<Option<bool>> = const { Cell::new(None) };
        static CLOCK_READS: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn setting_override() -> Option<bool> {
        SETTING.with(Cell::get)
    }

    pub(super) fn count_clock_read() {
        CLOCK_READS.with(|reads| reads.set(reads.get() + 1));
    }

    /// Clock reads the timers made on this thread so far.
    pub(crate) fn clock_reads() -> u64 {
        CLOCK_READS.with(Cell::get)
    }

    /// Holds the setting on this thread until dropped.
    pub(crate) struct SettingGuard(Option<bool>);

    impl Drop for SettingGuard {
        fn drop(&mut self) {
            SETTING.with(|setting| setting.set(self.0));
        }
    }

    pub(crate) fn with_setting(on: bool) -> SettingGuard {
        SettingGuard(SETTING.with(|setting| setting.replace(Some(on))))
    }
}

#[cfg(test)]
#[path = "receipt_path_timers_tests.rs"]
mod tests;
