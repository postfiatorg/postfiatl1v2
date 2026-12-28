//! The timer arithmetic and field layout. The tests that drive the validator's
//! own round, event writer and receipt wait loop are in
//! `validator_loop_receipt_path_tests.rs`.

use super::*;

fn voter_reply_timings() -> TransportBlockVoteHandlingTimingReport {
    TransportBlockVoteHandlingTimingReport {
        schema: "postfiat-transport-block-vote-handling-timings-v1".to_string(),
        total_ms: 41.0,
        transport_read_ms: 1.0,
        request_parse_ms: 2.0,
        request_validate_ms: 3.0,
        auth_validate_ms: 4.0,
        signed_proposal_policy_ms: 5.0,
        request_dir_ms: 6.0,
        batch_file_write_ms: 7.0,
        proposal_file_write_ms: 8.0,
        vote_creation_ms: 9.0,
        response_build_ms: 10.0,
        response_json_serde_ms: 11.0,
        transport_write_ms: 12.0,
        process_spawn_ms: 13.0,
        block_vote_breakdown: BlockVoteCreationTimingReport {
            vote_lock_reservation_ms: 14.0,
            mldsa_signing_ms: 15.0,
            ..Default::default()
        },
    }
}

fn request_timings(
    remote_handling: Option<TransportBlockVoteHandlingTimingReport>,
) -> TransportBlockVoteRequestTimingReport {
    TransportBlockVoteRequestTimingReport {
        schema: "postfiat-transport-block-vote-request-timings-v1".to_string(),
        total_ms: 120.0,
        attempt_loop_ms: 120.0,
        retry_sleep_ms: 0.0,
        topology_read_ms: 0.1,
        status_ms: 0.2,
        peer_lookup_ms: 0.3,
        payload_read_ms: 0.4,
        request_json_serde_ms: 0.5,
        request_frame_ms: 0.6,
        transport_connect_ms: 20.0,
        transport_write_ms: 30.0,
        transport_read_ms: 60.0,
        response_json_serde_ms: 0.7,
        response_validate_ms: 0.8,
        vote_json_serde_ms: 0.9,
        vote_file_write_ms: 1.0,
        remote_handling,
    }
}

fn block_event(kind: &str, transactions: u64) -> serde_json::Value {
    serde_json::json!({
        "height": 7,
        "view": 0,
        "kind": kind,
        "transactions": transactions,
        "round_ms": 3000,
        "round_timings_ms": {
            "outbox_resume_ms": 1.0,
            "proposal_ms": 2.0,
            "vote_requests_ms": 3.0,
            "certificate_ms": 4.0,
            "consensus_v2_precommit_votes_ms": 5.0,
            "local_apply_ms": 6.0,
            "certified_sends_ms": 7.0,
        },
    })
}

fn keys(value: &serde_json::Value) -> Vec<String> {
    value.as_object().expect("object").keys().cloned().collect()
}

/// Four boundaries 40, 100 and 30 ms apart on the monotonic clock, with the
/// Unix times given.
fn round_with_unix_times(unix_ms: [u64; 4]) -> (ReceiptPathRoundTimers, LoopRoundMarks) {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut marks = RoundMarks {
        built: Some(Boundary::from_existing(at(40), unix_ms[1])),
        certified: Some(Boundary::from_existing(at(140), unix_ms[2])),
        durable_delivery_jobs: 24,
        durable_delivery_jobs_failed: 1,
        durable_delivery_jobs_ms: 12.5,
        ..Default::default()
    };
    marks.precommit_voter("validator-2", &request_timings(Some(voter_reply_timings())));
    let round = marks.finish_with(
        vec![VoterRoundTimers::from_request(
            "validator-1",
            &request_timings(None),
        )],
        RoundPhases {
            total_ms: 2900.0,
            post_apply_status_ms: 3.5,
            ..Default::default()
        },
    );
    let loop_marks = LoopRoundMarks {
        round_start: Boundary::from_existing(at(0), unix_ms[0]),
        block_logged: Boundary::from_existing(at(170), unix_ms[3]),
        post_round_tip_read_ms: Some(1.5),
        post_round_mempool_prune_ms: None,
    };
    (round, loop_marks)
}

#[test]
fn the_setting_is_on_only_when_its_trimmed_value_is_one() {
    assert!(!setting_is_on(None));
    assert!(!setting_is_on(Some("")));
    assert!(!setting_is_on(Some("0")));
    assert!(!setting_is_on(Some("true")));
    assert!(!setting_is_on(Some("11")));
    assert!(setting_is_on(Some("1")));
    assert!(setting_is_on(Some(" 1\n")));
    assert_eq!(RECEIPT_PATH_TIMERS_ENV, "POSTFIAT_VALIDATOR_SEND_TIMERS");
}

#[test]
fn with_the_setting_off_no_timer_exists_and_no_clock_is_read() {
    let _setting = test_hooks::with_setting(false);
    let reads = test_hooks::clock_reads();
    assert!(RoundMarks::start().is_none());
    assert!(ReceiptWaitTimers::start(|| panic!("not asked when the setting is off")).is_none());
    assert_eq!(test_hooks::clock_reads(), reads);
}

#[test]
fn with_the_setting_on_the_marks_read_the_clock() {
    let _setting = test_hooks::with_setting(true);
    let reads = test_hooks::clock_reads();
    let mut marks = RoundMarks::start().expect("the setting is on");
    let round_start = Instant::now();
    let built_unix_ms = marks.proposal_built();
    let certified_unix_ms = marks.certified(round_start);
    // Order is asserted on the monotonic instants; a corrected wall clock
    // may put the Unix times in either order.
    let (built, certified) = (
        marks.built.expect("built"),
        marks.certified.expect("certified"),
    );
    assert!(certified.at >= built.at);
    assert!(built.at >= round_start);
    assert_eq!(built.unix_ms, built_unix_ms);
    assert_eq!(certified.unix_ms, certified_unix_ms);
    assert!(marks.round_start_to_certified_ms.expect("certified") >= 0.0);
    assert_eq!(test_hooks::clock_reads(), reads + 4);
    assert!(
        ReceiptWaitTimers::start(|| true)
            .expect("the setting is on")
            .already_final
    );
}

#[test]
fn a_block_event_carries_the_receipt_path_fields_and_keeps_its_own() {
    let (round, loop_marks) = round_with_unix_times([1_000, 1_040, 1_140, 1_170]);
    let before = block_event("transparent", 1);
    let mut event = before.clone();
    extend_block_event(&mut event, &round, loop_marks);

    for (key, value) in before.as_object().unwrap() {
        if key != "round_timings_ms" {
            assert_eq!(&event[key], value, "{key}");
        }
    }
    let timings = &event["round_timings_ms"];
    for (key, value) in before["round_timings_ms"].as_object().unwrap() {
        assert_eq!(&timings[key], value, "{key}");
    }
    assert_eq!(timings["durable_delivery_jobs_ms"], 12.5);
    assert_eq!(timings["durable_delivery_jobs"], 24);
    assert_eq!(timings["durable_delivery_jobs_failed"], 1);
    assert_eq!(timings["post_round_tip_read_ms"], 1.5);
    assert!(timings["post_round_mempool_prune_ms"].is_null());
    assert_eq!(timings["total_ms"], 2900.0);
    assert_eq!(timings["post_apply_status_ms"], 3.5);

    // A voter whose reply carried no timings has the proposer's clock only.
    let prepare = &timings["prepare_voters"][0];
    assert_eq!(prepare["voter"], "validator-1");
    assert_eq!(prepare["request_ms"], 120.0);
    assert_eq!(prepare["connect_ms"], 20.0);
    assert_eq!(prepare["write_ms"], 30.0);
    assert_eq!(prepare["read_ms"], 60.0);
    assert!(prepare.get("voter_side").is_none());

    let voter_side = &timings["precommit_voters"][0]["voter_side"];
    assert_eq!(timings["precommit_voters"][0]["voter"], "validator-2");
    for (field, value) in [
        ("total_ms", 41.0),
        ("transport_read_ms", 1.0),
        ("request_parse_ms", 2.0),
        ("request_validate_ms", 3.0),
        ("auth_validate_ms", 4.0),
        ("signed_proposal_policy_ms", 5.0),
        ("request_dir_ms", 6.0),
        ("batch_file_write_ms", 7.0),
        ("proposal_file_write_ms", 8.0),
        ("vote_creation_ms", 9.0),
        ("response_build_ms", 10.0),
        ("response_json_serde_ms", 11.0),
        ("vote_lock_reservation_ms", 14.0),
        ("vote_signing_ms", 15.0),
    ] {
        assert_eq!(voter_side[field], value, "{field}");
    }

    let split = &event["phase_split"];
    assert_eq!(split["interval_ms"]["build"], 40.0);
    assert_eq!(split["interval_ms"]["votes"], 100.0);
    assert_eq!(split["interval_ms"]["post_cert"], 30.0);
    assert_eq!(split["interval_ms"]["round"], 170.0);
    assert_eq!(split["unix_ms"]["round_start"], 1_000);
    assert_eq!(split["unix_ms"]["built"], 1_040);
    assert_eq!(split["unix_ms"]["certified"], 1_140);
    assert_eq!(split["unix_ms"]["block_logged"], 1_170);
}

#[test]
fn phase_intervals_do_not_follow_a_wall_clock_that_steps_backwards() {
    // The wall clock jumps back an hour during the round and to zero at the end.
    let (round, loop_marks) = round_with_unix_times([9_000_000, 5_400_040, 5_400_140, 0]);
    let mut event = block_event("transparent", 1);
    extend_block_event(&mut event, &round, loop_marks);
    let intervals = &event["phase_split"]["interval_ms"];
    assert_eq!(intervals["build"], 40.0);
    assert_eq!(intervals["votes"], 100.0);
    assert_eq!(intervals["post_cert"], 30.0);
    assert_eq!(intervals["round"], 170.0);

    // Boundaries out of order on the monotonic clock give zero, never less.
    let late = Instant::now();
    let early = late - Duration::from_millis(5);
    assert_eq!(ms_between(late, early), 0.0);
    let mut swapped = loop_marks;
    swapped.round_start = loop_marks.block_logged;
    swapped.block_logged = loop_marks.round_start;
    let mut event = block_event("transparent", 1);
    extend_block_event(&mut event, &round, swapped);
    for (name, value) in event["phase_split"]["interval_ms"].as_object().unwrap() {
        assert!(value.as_f64().unwrap() >= 0.0, "{name}");
    }
}

#[test]
fn a_round_that_never_reached_a_boundary_reports_no_interval_for_it() {
    let start = Instant::now();
    let round = RoundMarks::default().finish_with(Vec::new(), RoundPhases::default());
    let mut event = block_event("heartbeat", 0);
    extend_block_event(
        &mut event,
        &round,
        LoopRoundMarks {
            round_start: Boundary::from_existing(start, 10),
            block_logged: Boundary::from_existing(start + Duration::from_millis(7), 17),
            post_round_tip_read_ms: None,
            post_round_mempool_prune_ms: None,
        },
    );
    let split = &event["phase_split"];
    assert!(split["interval_ms"]["build"].is_null());
    assert!(split["interval_ms"]["votes"].is_null());
    assert!(split["interval_ms"]["post_cert"].is_null());
    assert_eq!(split["interval_ms"]["round"], 7.0);
    assert!(split["unix_ms"]["built"].is_null());
    let report = serde_json::to_value(&round).unwrap();
    assert!(report.get("proposal_built_unix_ms").is_none());
    assert!(report.get("built").is_none());
}

#[test]
fn an_empty_round_gets_the_same_fields_as_a_payment_round() {
    let (round, loop_marks) = round_with_unix_times([1, 2, 3, 4]);
    let mut empty = block_event("heartbeat", 0);
    let mut payment = block_event("transparent", 1);
    extend_block_event(&mut empty, &round, loop_marks);
    extend_block_event(&mut payment, &round, loop_marks);
    assert_eq!(keys(&empty), keys(&payment));
    assert_eq!(
        keys(&empty["round_timings_ms"]),
        keys(&payment["round_timings_ms"])
    );
    assert_eq!(empty["phase_split"], payment["phase_split"]);
    assert_eq!(
        keys(&empty["phase_split"]["interval_ms"]),
        ["build", "post_cert", "round", "votes"]
    );
}

#[test]
fn the_wait_counters_add_up() {
    let mut wait = ReceiptWaitTimers::default();
    for _ in 0..5 {
        wait.poll();
    }
    let start = Instant::now();
    wait.store_probe(start, start + Duration::from_millis(20));
    wait.store_probe(start, start + Duration::from_millis(90));
    wait.busy_sleep(Instant::now());
    let mut event = serde_json::json!({ "tx_id": "ab12", "elapsed_ms": 12.5 });
    wait.extend_receipt_event(&mut event, 812.0);
    assert_eq!(event["tx_id"], "ab12");
    assert_eq!(event["elapsed_ms"], 12.5);
    let wait = &event["receipt_wait"];
    assert_eq!(wait["wait_ms"], 812.0);
    assert_eq!(wait["already_final"], false);
    assert_eq!(wait["polls"], 5);
    assert_eq!(wait["store_probes"], 2);
    assert_eq!(wait["store_probe_ms"], 110.0);
    assert_eq!(wait["store_probe_max_ms"], 90.0);
    assert_eq!(wait["busy_sleeps"], 1);
    assert!(wait["busy_sleep_ms"].as_f64().unwrap() >= 0.0);
}
