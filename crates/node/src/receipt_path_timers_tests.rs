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

fn receipt_event() -> serde_json::Value {
    serde_json::json!({
        "tx_id": "ab12", "receipt_confirmed_ms": 1_000u64,
        "height": 7, "view": 0, "elapsed_ms": 12.5,
    })
}

fn finished_round(enabled: bool) -> Option<ReceiptPathRoundTimers> {
    let mut marks = RoundMarks::with_setting(enabled);
    let round_start = Instant::now();
    marks.proposal_built();
    marks.certified(round_start);
    marks.durable_delivery_jobs_written(Instant::now(), 24, 1);
    marks.precommit_voter("validator-2", &request_timings(Some(voter_reply_timings())));
    marks.finish_with(
        || {
            vec![VoterRoundTimers::from_request(
                "validator-1",
                &request_timings(None),
            )]
        },
        || RoundPhases {
            total_ms: 2900.0,
            post_apply_status_ms: 3.5,
            ..Default::default()
        },
    )
}

fn keys(value: &serde_json::Value) -> Vec<String> {
    value.as_object().expect("object").keys().cloned().collect()
}

#[test]
fn the_setting_is_on_only_when_it_is_one() {
    assert!(!setting_is_on(None));
    assert!(!setting_is_on(Some("")));
    assert!(!setting_is_on(Some("0")));
    assert!(!setting_is_on(Some("true")));
    assert!(setting_is_on(Some("1")));
    assert!(setting_is_on(Some(" 1\n")));
    assert_eq!(RECEIPT_PATH_TIMERS_ENV, "POSTFIAT_VALIDATOR_SEND_TIMERS");
}

#[test]
fn with_the_setting_off_a_round_reports_nothing_and_events_do_not_change() {
    let mut marks = RoundMarks::with_setting(false);
    marks.proposal_built();
    marks.certified(Instant::now());
    marks.durable_delivery_jobs_written(Instant::now(), 24, 0);
    marks.precommit_voter("validator-2", &request_timings(Some(voter_reply_timings())));
    let round = marks.finish_with(
        || panic!("first-round voters are not read when the setting is off"),
        || panic!("round phases are not read when the setting is off"),
    );
    assert_eq!(round, None);

    // The round report leaves the field out, as it did before the field existed.
    #[derive(serde::Serialize)]
    struct Report {
        #[serde(skip_serializing_if = "Option::is_none")]
        receipt_path: Option<ReceiptPathRoundTimers>,
    }
    assert_eq!(
        serde_json::to_string(&Report {
            receipt_path: round.clone()
        })
        .unwrap(),
        "{}"
    );

    for (kind, transactions) in [("heartbeat", 0), ("transparent", 1)] {
        let before = block_event(kind, transactions);
        let mut after = before.clone();
        extend_block_event(
            &mut after,
            round.as_ref(),
            LoopRoundMarks {
                round_start_unix_ms: 5,
                post_round_tip_read_ms: 1.0,
                post_round_mempool_prune_ms: 2.0,
            },
            9,
        );
        assert_eq!(after, before);
        assert_eq!(after.to_string(), before.to_string());
    }

    let mut wait = ReceiptWaitTimers::default();
    wait.poll();
    wait.store_probe(Instant::now());
    wait.busy_sleep(Instant::now(), 750, 750);
    let before = receipt_event();
    let mut after = before.clone();
    wait.extend_receipt_event(false, &mut after, 800.0, false);
    assert_eq!(after, before);
    assert_eq!(after.to_string(), before.to_string());
}

#[test]
fn with_the_setting_on_a_block_event_carries_the_receipt_path_fields() {
    let round = finished_round(true).expect("the setting is on");
    let before = block_event("transparent", 1);
    let mut event = before.clone();
    extend_block_event(
        &mut event,
        Some(&round),
        LoopRoundMarks {
            round_start_unix_ms: round.proposal_built_unix_ms - 40,
            post_round_tip_read_ms: 1.5,
            post_round_mempool_prune_ms: 2.5,
        },
        round.certified_unix_ms + 300,
    );

    // Every field the event had is still there with the same value.
    for (key, value) in before.as_object().unwrap() {
        if key != "round_timings_ms" {
            assert_eq!(&event[key], value, "{key}");
        }
    }
    let timings = &event["round_timings_ms"];
    for (key, value) in before["round_timings_ms"].as_object().unwrap() {
        assert_eq!(&timings[key], value, "{key}");
    }

    assert!(timings["durable_delivery_jobs_ms"].as_f64().unwrap() >= 0.0);
    assert_eq!(timings["durable_delivery_jobs"], 24);
    assert_eq!(timings["durable_delivery_jobs_failed"], 1);
    assert_eq!(timings["post_round_tip_read_ms"], 1.5);
    assert_eq!(timings["post_round_mempool_prune_ms"], 2.5);
    assert_eq!(timings["total_ms"], 2900.0);
    assert_eq!(timings["post_apply_status_ms"], 3.5);
    for phase in [
        "setup_ms",
        "target_selection_ms",
        "local_vote_ms",
        "consensus_v2_prepare_qc_ms",
        "consensus_v2_precommit_qc_ms",
        "consensus_v2_commit_assembly_ms",
        "consensus_v2_commit_attach_write_ms",
        "local_commit_publish_ms",
        "client_visible_finality_ms",
        "verification_ms",
    ] {
        assert!(timings[phase].is_number(), "{phase}");
    }

    let prepare = &timings["prepare_voters"][0];
    assert_eq!(prepare["voter"], "validator-1");
    assert_eq!(prepare["request_ms"], 120.0);
    assert_eq!(prepare["connect_ms"], 20.0);
    assert_eq!(prepare["write_ms"], 30.0);
    assert_eq!(prepare["read_ms"], 60.0);
    assert!(prepare.get("voter_side").is_none());

    let precommit = &timings["precommit_voters"][0];
    assert_eq!(precommit["voter"], "validator-2");
    let voter_side = &precommit["voter_side"];
    assert_eq!(voter_side["total_ms"], 41.0);
    assert_eq!(voter_side["transport_read_ms"], 1.0);
    assert_eq!(voter_side["request_parse_ms"], 2.0);
    assert_eq!(voter_side["request_validate_ms"], 3.0);
    assert_eq!(voter_side["auth_validate_ms"], 4.0);
    assert_eq!(voter_side["signed_proposal_policy_ms"], 5.0);
    assert_eq!(voter_side["request_dir_ms"], 6.0);
    assert_eq!(voter_side["batch_file_write_ms"], 7.0);
    assert_eq!(voter_side["proposal_file_write_ms"], 8.0);
    assert_eq!(voter_side["vote_creation_ms"], 9.0);
    assert_eq!(voter_side["response_build_ms"], 10.0);
    assert_eq!(voter_side["response_json_serde_ms"], 11.0);
    assert_eq!(voter_side["vote_lock_reservation_ms"], 14.0);
    assert_eq!(voter_side["vote_signing_ms"], 15.0);

    let split = &event["phase_split"];
    assert_eq!(split["interval_ms"]["build"], 40);
    assert_eq!(
        split["interval_ms"]["votes"].as_i64().unwrap(),
        (round.certified_unix_ms - round.proposal_built_unix_ms) as i64
    );
    assert_eq!(split["interval_ms"]["post_cert"], 300);
    assert_eq!(
        split["interval_ms"]["round"].as_i64().unwrap(),
        split["interval_ms"]["build"].as_i64().unwrap()
            + split["interval_ms"]["votes"].as_i64().unwrap()
            + split["interval_ms"]["post_cert"].as_i64().unwrap()
    );
    assert_eq!(
        keys(&split["unix_ms"]),
        ["block_logged", "built", "certified", "round_start"]
    );
}

#[test]
fn an_empty_round_gets_the_same_phase_split_as_a_payment_round() {
    let round = finished_round(true).expect("the setting is on");
    let marks = LoopRoundMarks::default();
    let mut empty = block_event("heartbeat", 0);
    let mut payment = block_event("transparent", 1);
    extend_block_event(&mut empty, Some(&round), marks, 10);
    extend_block_event(&mut payment, Some(&round), marks, 10);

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
fn with_the_setting_on_a_receipt_event_carries_the_wait_counters() {
    let mut wait = ReceiptWaitTimers::default();
    for _ in 0..5 {
        wait.poll();
    }
    wait.store_probe(Instant::now());
    wait.store_probe(Instant::now());
    // The long busy backoff counts; the short poll taken on the same branch
    // before a database exists does not.
    wait.busy_sleep(Instant::now(), 750, 750);
    wait.busy_sleep(Instant::now(), 50, 750);

    let before = receipt_event();
    let mut event = before.clone();
    wait.extend_receipt_event(true, &mut event, 812.0, false);
    for (key, value) in before.as_object().unwrap() {
        assert_eq!(&event[key], value, "{key}");
    }
    assert_eq!(event["tx_id"], "ab12");
    let wait = &event["receipt_wait"];
    assert_eq!(wait["wait_ms"], 812.0);
    assert_eq!(wait["already_final"], false);
    assert_eq!(wait["polls"], 5);
    assert_eq!(wait["store_probes"], 2);
    assert_eq!(wait["busy_sleeps"], 1);
    assert!(wait["store_probe_ms"].as_f64().unwrap() >= 0.0);
    assert!(
        wait["store_probe_max_ms"].as_f64().unwrap() <= wait["store_probe_ms"].as_f64().unwrap()
    );
    assert!(wait["busy_sleep_ms"].as_f64().unwrap() >= 0.0);
}
