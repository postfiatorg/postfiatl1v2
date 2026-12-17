//! Timers for the path from a block's certificate to the client's receipt.
//!
//! Measurement only. Nothing here changes a write, a sleep, a timeout or a
//! message. With `POSTFIAT_VALIDATOR_SEND_TIMERS` unset the validator emits
//! exactly the events and report fields it emitted before; with it set to `1`
//! the round report, the `block` event and the `receipt_confirmed` event gain
//! the fields below. `rpc-serve` and the validator loop are commonly separate
//! processes and each reads the setting for itself.

use super::*;

/// One setting for every timer on the payment path, off unless set to `1`.
pub(crate) const RECEIPT_PATH_TIMERS_ENV: &str = "POSTFIAT_VALIDATOR_SEND_TIMERS";

pub(crate) fn setting_is_on(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(crate) fn enabled() -> bool {
    setting_is_on(std::env::var(RECEIPT_PATH_TIMERS_ENV).ok().as_deref())
}

fn unix_ms_now() -> u64 {
    crate::validator_loop::unix_ms()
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

/// The receipt-path timers of one round, present in the round report only when
/// the setting is on.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct ReceiptPathRoundTimers {
    proposal_built_unix_ms: u64,
    certified_unix_ms: u64,
    round_start_to_certified_ms: f64,
    durable_delivery_jobs_ms: f64,
    durable_delivery_jobs: u64,
    durable_delivery_jobs_failed: u64,
    phases: RoundPhases,
    prepare_voters: Vec<VoterRoundTimers>,
    precommit_voters: Vec<VoterRoundTimers>,
}

/// Collects the marks of one round as it runs. Every method only reads a
/// clock or copies numbers the round already holds.
#[derive(Debug)]
pub(crate) struct RoundMarks {
    enabled: bool,
    proposal_built_unix_ms: u64,
    certified_unix_ms: u64,
    round_start_to_certified_ms: f64,
    durable_delivery_jobs_ms: f64,
    durable_delivery_jobs: u64,
    durable_delivery_jobs_failed: u64,
    precommit_voters: Vec<VoterRoundTimers>,
}

impl RoundMarks {
    pub(crate) fn start() -> Self {
        Self::with_setting(enabled())
    }

    pub(crate) fn with_setting(enabled: bool) -> Self {
        Self {
            enabled,
            proposal_built_unix_ms: 0,
            certified_unix_ms: 0,
            round_start_to_certified_ms: 0.0,
            durable_delivery_jobs_ms: 0.0,
            durable_delivery_jobs: 0,
            durable_delivery_jobs_failed: 0,
            precommit_voters: Vec::new(),
        }
    }

    pub(crate) fn proposal_built(&mut self) {
        if self.enabled {
            self.proposal_built_unix_ms = unix_ms_now();
        }
    }

    pub(crate) fn certified(&mut self, round_start: Instant) {
        if self.enabled {
            self.certified_unix_ms = unix_ms_now();
            self.round_start_to_certified_ms = monotonic_elapsed_ms(round_start);
        }
    }

    /// The per-peer durable delivery jobs were written: how long the batch
    /// write took, how many jobs it queued and how many it could not queue.
    pub(crate) fn durable_delivery_jobs_written(
        &mut self,
        write_start: Instant,
        queued: usize,
        failed: usize,
    ) {
        if self.enabled {
            self.durable_delivery_jobs_ms = monotonic_elapsed_ms(write_start);
            self.durable_delivery_jobs = queued as u64;
            self.durable_delivery_jobs_failed = failed as u64;
        }
    }

    pub(crate) fn precommit_voter(
        &mut self,
        voter: &str,
        request: &TransportBlockVoteRequestTimingReport,
    ) {
        if self.enabled {
            self.precommit_voters
                .push(VoterRoundTimers::from_request(voter, request));
        }
    }

    pub(crate) fn finish_with(
        self,
        prepare_voters: impl FnOnce() -> Vec<VoterRoundTimers>,
        phases: impl FnOnce() -> RoundPhases,
    ) -> Option<ReceiptPathRoundTimers> {
        self.enabled.then(|| ReceiptPathRoundTimers {
            proposal_built_unix_ms: self.proposal_built_unix_ms,
            certified_unix_ms: self.certified_unix_ms,
            round_start_to_certified_ms: self.round_start_to_certified_ms,
            durable_delivery_jobs_ms: self.durable_delivery_jobs_ms,
            durable_delivery_jobs: self.durable_delivery_jobs,
            durable_delivery_jobs_failed: self.durable_delivery_jobs_failed,
            phases: phases(),
            prepare_voters: prepare_voters(),
            precommit_voters: self.precommit_voters,
        })
    }

    /// Reads the first-round voters and the untimed-in-the-event phases out of
    /// the finished round timings.
    pub(crate) fn finish(
        self,
        timings: &TransportPeerCertifiedBatchRoundTimingsReport,
    ) -> Option<ReceiptPathRoundTimers> {
        self.finish_with(
            || {
                timings
                    .vote_request_targets
                    .iter()
                    .filter_map(|target| {
                        target
                            .vote_request_breakdown
                            .as_ref()
                            .map(|request| VoterRoundTimers::from_request(&target.target, request))
                    })
                    .collect()
            },
            || RoundPhases {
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

/// What the validator loop measured around one round, outside the round.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LoopRoundMarks {
    pub(crate) round_start_unix_ms: u64,
    pub(crate) post_round_tip_read_ms: f64,
    pub(crate) post_round_mempool_prune_ms: f64,
}

/// Adds the receipt-path fields to a `block` event. The event is left exactly
/// as it was when the round carried no receipt-path timers (the setting is
/// off). An empty round and a payment round get the same fields.
pub(crate) fn extend_block_event(
    event: &mut serde_json::Value,
    round: Option<&ReceiptPathRoundTimers>,
    marks: LoopRoundMarks,
    block_logged_unix_ms: u64,
) {
    let Some(round) = round else {
        return;
    };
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
    let between = |from: u64, to: u64| to as i64 - from as i64;
    event.insert(
        "phase_split".into(),
        serde_json::json!({
            "unix_ms": {
                "round_start": marks.round_start_unix_ms,
                "built": round.proposal_built_unix_ms,
                "certified": round.certified_unix_ms,
                "block_logged": block_logged_unix_ms,
            },
            "interval_ms": {
                "build": between(marks.round_start_unix_ms, round.proposal_built_unix_ms),
                "votes": between(round.proposal_built_unix_ms, round.certified_unix_ms),
                "post_cert": between(round.certified_unix_ms, block_logged_unix_ms),
                "round": between(marks.round_start_unix_ms, block_logged_unix_ms),
            },
        }),
    );
}

/// Counters of the thread that answers one waiting client.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ReceiptWaitTimers {
    polls: u64,
    store_probes: u64,
    store_probe_ms: f64,
    store_probe_max_ms: f64,
    busy_sleeps: u64,
    busy_sleep_ms: f64,
}

impl ReceiptWaitTimers {
    /// One pass of the wait loop.
    pub(crate) fn poll(&mut self) {
        self.polls += 1;
    }

    /// One read of the store for the receipt, which includes its wait for the
    /// database file.
    pub(crate) fn store_probe(&mut self, probe_start: Instant) {
        let elapsed = monotonic_elapsed_ms(probe_start);
        self.store_probes += 1;
        self.store_probe_ms += elapsed;
        self.store_probe_max_ms = self.store_probe_max_ms.max(elapsed);
    }

    /// One sleep taken after the store answered busy. Only the long busy
    /// backoff counts; `busy_backoff_ms` is that backoff.
    pub(crate) fn busy_sleep(&mut self, sleep_start: Instant, slept_ms: u64, busy_backoff_ms: u64) {
        if slept_ms == busy_backoff_ms {
            self.busy_sleeps += 1;
            self.busy_sleep_ms += monotonic_elapsed_ms(sleep_start);
        }
    }

    /// Adds `receipt_wait` to a `receipt_confirmed` event when the setting is
    /// on. The event already carries the transaction id.
    pub(crate) fn extend_receipt_event(
        &self,
        enabled: bool,
        event: &mut serde_json::Value,
        wait_ms: f64,
        already_final: bool,
    ) {
        if !enabled {
            return;
        }
        if let Some(event) = event.as_object_mut() {
            event.insert(
                "receipt_wait".into(),
                serde_json::json!({
                    "wait_ms": wait_ms,
                    "already_final": already_final,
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

#[cfg(test)]
#[path = "receipt_path_timers_tests.rs"]
mod tests;
