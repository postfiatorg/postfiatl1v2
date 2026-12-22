//! The receipt-path timers, driven through the validator's own code: the
//! round, the loop's `block` event, the trace events and the thread that
//! answers a waiting client all run on the test's thread.
//!
//! The key lists below are what `public/main` at dcbd7e583 writes for the same
//! inputs. With the setting off the events must have exactly those keys and
//! the timers must read no clock.

use super::*;
use crate::receipt_path_timers::test_hooks;

const MAIN_BLOCK_EVENT_KEYS: [&str; 10] = [
    "event",
    "height",
    "kind",
    "node_id",
    "round_ms",
    "round_timings_ms",
    "schema",
    "transactions",
    "unix_ms",
    "view",
];
const MAIN_BLOCK_ROUND_TIMINGS_KEYS: [&str; 7] = [
    "certificate_ms",
    "certified_sends_ms",
    "consensus_v2_precommit_votes_ms",
    "local_apply_ms",
    "outbox_resume_ms",
    "proposal_ms",
    "vote_requests_ms",
];
const MAIN_PROPOSAL_BUILT_KEYS: [&str; 8] = [
    "batch_id",
    "event",
    "height",
    "node_id",
    "proposal_built_ms",
    "schema",
    "unix_ms",
    "view",
];
const MAIN_CERTIFIED_KEYS: [&str; 8] = [
    "batch_id",
    "certified_ms",
    "event",
    "height",
    "node_id",
    "schema",
    "unix_ms",
    "view",
];
const MAIN_RECEIPT_CONFIRMED_KEYS: [&str; 9] = [
    "elapsed_ms",
    "event",
    "height",
    "node_id",
    "receipt_confirmed_ms",
    "schema",
    "tx_id",
    "unix_ms",
    "view",
];
/// The serialized round timings of `public/main`. `local_apply_breakdown` is
/// left out by a round that did not apply locally.
const MAIN_ROUND_REPORT_TIMINGS_KEYS: [&str; 38] = [
    "certificate_ms",
    "certified_send_targets",
    "certified_sends_ms",
    "client_visible_finality_ms",
    "consensus_v2_commit_assembly_ms",
    "consensus_v2_commit_attach_write_ms",
    "consensus_v2_precommit_qc_ms",
    "consensus_v2_precommit_votes_ms",
    "consensus_v2_prepare_qc_ms",
    "legacy_certificate_ms",
    "local_apply_breakdown",
    "local_apply_ms",
    "local_commit_publish_ms",
    "local_vote_ms",
    "outbox_bytes_hashed",
    "outbox_compaction_ms",
    "outbox_completed_entries_enumerated",
    "outbox_files_read",
    "outbox_index_bytes_read",
    "outbox_index_files_read",
    "outbox_index_migration_performed",
    "outbox_jobs_compacted",
    "outbox_jobs_pruned",
    "outbox_prune_ms",
    "outbox_resume_ms",
    "outbox_resume_node_id",
    "outbox_tombstones_validated",
    "outbox_validation_ms",
    "post_apply_status_ms",
    "proposal_breakdown",
    "proposal_ms",
    "setup_ms",
    "shielded_verifier_prewarm",
    "target_selection_ms",
    "total_ms",
    "verification_ms",
    "vote_request_targets",
    "vote_requests_ms",
];
const NEW_FIELD_NAMES: [&str; 6] = [
    "phase_split",
    "prepare_voters",
    "precommit_voters",
    "durable_delivery_jobs",
    "receipt_wait",
    "receipt_path",
];

fn keys(value: &serde_json::Value) -> Vec<String> {
    value.as_object().expect("object").keys().cloned().collect()
}

fn read_events(data_dir: &Path) -> (String, Vec<serde_json::Value>) {
    let raw =
        std::fs::read_to_string(validator_loop_dir(data_dir).join(VALIDATOR_LOOP_EVENTS_FILE))
            .expect("events file");
    let events = raw
        .lines()
        .map(|line| serde_json::from_str(line).expect("event line"))
        .collect();
    (raw, events)
}

fn event<'a>(events: &'a [serde_json::Value], name: &str) -> &'a serde_json::Value {
    events
        .iter()
        .find(|event| event["event"] == name)
        .unwrap_or_else(|| panic!("no `{name}` event in {events:?}"))
}

/// The raw lines the event log holds for `name`, as written. Every line of
/// the log must end in exactly one LF, which is all that is taken off: a CR
/// before it stays in the bytes that are compared.
fn raw_event_lines<'a>(raw: &'a str, name: &str) -> Vec<&'a str> {
    let marker = format!(r#""event":"{name}""#);
    raw.split_inclusive('\n')
        .map(|line| {
            line.strip_suffix('\n')
                .unwrap_or_else(|| panic!("event line without a trailing LF: {line:?}"))
        })
        .filter(|line| line.contains(&marker))
        .collect()
}

fn raw_event_line<'a>(raw: &'a str, name: &str) -> &'a str {
    let lines = raw_event_lines(raw, name);
    assert_eq!(lines.len(), 1, "`{name}` lines in {raw}");
    lines[0]
}

/// The raw line with the number after each of `time_keys` replaced in place
/// by `T`. Those are the time values `public/main` writes; each key must be
/// there once and be followed by a number. No other byte is touched and the
/// line is never parsed, so whitespace, key order, escaping and every other
/// value are compared with main's line as written.
fn with_times_replaced(line: &str, time_keys: &[&str]) -> String {
    let mut line = line.to_string();
    for key in time_keys {
        let quoted = format!(r#""{key}":"#);
        assert_eq!(line.matches(&quoted).count(), 1, "`{key}` in {line}");
        let start = line.find(&quoted).expect("key") + quoted.len();
        let digits = line[start..]
            .bytes()
            .take_while(|byte| byte.is_ascii_digit() || b".eE+-".contains(byte))
            .count();
        assert!(
            line[start..start + digits].parse::<f64>().is_ok(),
            "`{key}` is not followed by a number in {line}"
        );
        line.replace_range(start..start + digits, "T");
    }
    line
}

fn assert_no_new_field(raw: &str) {
    for name in NEW_FIELD_NAMES {
        assert!(!raw.contains(name), "`{name}` written with the setting off");
    }
}

// ---------------------------------------------------------------------------
// A round: four validators, the height-1 leader on the test's thread, two
// peers serving votes and the fourth validator down.
// ---------------------------------------------------------------------------

const ROUND_VALIDATORS: usize = 4;

struct RoundNet {
    root: PathBuf,
    data_dirs: Vec<PathBuf>,
    topology_file: PathBuf,
    leader: String,
    leader_dir: PathBuf,
    live_peers: Vec<String>,
    stop: Arc<AtomicBool>,
    peers: Vec<thread::JoinHandle<()>>,
}

impl RoundNet {
    fn start(label: &str) -> Self {
        Self::with_peers(label, ROUND_VALIDATORS, 2)
    }

    fn with_peers(label: &str, validators: usize, live_peers: usize) -> Self {
        const CHAIN: &str = "postfiat-vloop-receipt-path";
        let ids = (0..validators)
            .map(|index| format!("validator-{index}"))
            .collect::<Vec<_>>();
        let leader = postfiat_ordering_fast::leader_for_view(&ids, 1, 0).expect("leader");
        let leader_index = ids
            .iter()
            .position(|id| id == &leader)
            .expect("leader index");
        let root = fresh_temp_dir(label);
        let data_dirs = (0..validators)
            .map(|index| {
                let data_dir = root.join(format!("validator-{index}"));
                postfiat_node::init_consensus_v2_with_heartbeat_activation(
                    InitConsensusV2Options {
                        data_dir: data_dir.clone(),
                        chain_id: CHAIN.to_string(),
                        node_id: format!("validator-{index}"),
                        validator_count: validators as u32,
                        activation_height: 1,
                        storage_activation_height: None,
                    },
                    Some(1),
                )
                .expect("init validator");
                data_dir
            })
            .collect::<Vec<_>>();
        let shared_keys = std::fs::read(data_dirs[0].join(VALIDATOR_KEYS_FILE)).expect("keys");
        let snapshot = root.join("bootstrap-snapshot");
        export_snapshot(SnapshotExportOptions {
            data_dir: data_dirs[0].clone(),
            snapshot_dir: snapshot.clone(),
        })
        .expect("export snapshot");
        for (index, data_dir) in data_dirs.iter().enumerate().skip(1) {
            std::fs::remove_dir_all(data_dir).expect("clear replica");
            import_snapshot(SnapshotImportOptions {
                data_dir: data_dir.clone(),
                snapshot_dir: snapshot.clone(),
                node_id: Some(format!("validator-{index}")),
            })
            .expect("import snapshot");
        }
        let key_file: ValidatorKeyFile = serde_json::from_slice(&shared_keys).expect("key file");
        for (index, data_dir) in data_dirs.iter().enumerate() {
            let record = key_file
                .validators
                .iter()
                .find(|record| record.node_id == ids[index])
                .expect("validator key")
                .clone();
            let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
            std::fs::write(
                &key_path,
                serde_json::to_vec_pretty(&ValidatorKeyFile {
                    validators: vec![record],
                })
                .expect("key json"),
            )
            .expect("write key");
            #[cfg(unix)]
            std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))
                .expect("protect key");
        }
        let (base_port, listeners, _rpc_listeners) = reserve_ports(validators);
        let topology_file = root.join("topology.json");
        postfiat_node::write_consensus_v2_topology_with_heartbeat_activation(
            TopologyConsensusV2Options {
                chain_id: CHAIN.to_string(),
                validators: validators as u32,
                base_port,
                rpc_base_port: Some(base_port.saturating_add(100)),
                hosts: Some(vec!["127.0.0.1".to_string(); validators]),
                output_file: topology_file.clone(),
                activation_height: 1,
                storage_activation_height: None,
            },
            Some(1),
        )
        .expect("write topology");

        let stop = Arc::new(AtomicBool::new(false));
        let mut listeners = listeners.into_iter().map(Some).collect::<Vec<_>>();
        let live = (0..validators)
            .filter(|index| *index != leader_index)
            .take(live_peers)
            .collect::<Vec<_>>();
        let peers = live
            .iter()
            .map(|&index| {
                let listener = listeners[index].take().expect("peer listener");
                let (dir, topology, stop) = (
                    data_dirs[index].clone(),
                    topology_file.clone(),
                    stop.clone(),
                );
                thread::spawn(move || {
                    let _ = crate::transport_runtime::transport_validator_serve_inner(
                        dir.clone(),
                        topology,
                        dir.join(VALIDATOR_KEYS_FILE),
                        dir.join("transport-votes"),
                        Some("127.0.0.1".to_string()),
                        100_000,
                        10_000,
                        None,
                        true,
                        Some(TransportShieldedVerifierPrewarmReport {
                            schema: "postfiat-transport-shielded-verifier-prewarm-v1".to_string(),
                            requested: true,
                            total_ms: 0.0,
                            asset_orchard_swap_verifier_warm: true,
                            asset_orchard_swap_verifier_ms: Some(0.0),
                            asset_orchard_private_egress_verifier_warm: true,
                            asset_orchard_private_egress_verifier_ms: Some(0.0),
                            asset_orchard_private_egress_verifier_breakdown: None,
                        }),
                        false,
                        &mut Some(listener),
                        &stop,
                    );
                })
            })
            .collect();
        // The remaining listeners close here: any unserved validators are down.
        drop(listeners);
        Self {
            leader_dir: data_dirs[leader_index].clone(),
            live_peers: live.iter().map(|&index| ids[index].clone()).collect(),
            root,
            data_dirs,
            topology_file,
            leader,
            stop,
            peers,
        }
    }

    fn admit_payment(&self) {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: self.leader_dir.clone(),
            key_file: Some(self.data_dirs[0].join("faucet_key.json")),
            to: dummy_recipient(1),
            amount: 100,
        })
        .expect("admit payment");
    }

    /// Runs the loop's own `propose` for height 1 on this thread and returns
    /// what it wrote to the event log.
    fn propose(&self, heartbeat: bool) -> (String, Vec<serde_json::Value>) {
        let loop_dir = validator_loop_dir(&self.leader_dir);
        std::fs::create_dir_all(loop_dir.join("rounds")).expect("rounds dir");
        let log: LoopEventLog = Arc::new(Mutex::new(Some(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(loop_dir.join(VALIDATOR_LOOP_EVENTS_FILE))
                .expect("event log"),
        )));
        let config = ValidatorLoopConfig {
            data_dir: self.leader_dir.clone(),
            topology_file: self.topology_file.clone(),
            key_file: self.leader_dir.join(VALIDATOR_KEYS_FILE),
            vote_dir: self.leader_dir.join("votes"),
            heartbeat_interval_ms: 300_000,
            view_timeout_ms: 30_000,
            max_view_timeout_ms: 300_000,
            poll_ms: 50,
            max_block_transactions: 1,
            max_block_bytes: DEFAULT_MAX_BLOCK_BYTES,
            round_timeout_ms: 10_000,
            send_retries: 1,
            retry_backoff_ms: 25,
            quorum_early_full_propagation: true,
        };
        let inbox = register_inbox(&self.leader_dir, 300_000, 0).expect("register inbox");
        let _ = inbox.events.set((log.clone(), self.leader.clone()));
        let mut runtime = LoopRuntime {
            config: &config,
            node_id: self.leader.clone(),
            loop_dir,
            events: log,
            workers: PeerWorkers::default(),
            inbox,
            heartbeat_height: Arc::new(AtomicU64::new(1)),
            heartbeat_view: Arc::new(AtomicU64::new(0)),
            report: ValidatorLoopReport::default(),
        };
        let now = Instant::now();
        let mut state = LoopState {
            height: 1,
            view: 0,
            consecutive_failures: 0,
            timeout_certificate: None,
            view_entered: now,
            expected_since: Some(now),
            last_block_at: now,
            proposed: BTreeSet::new(),
            timeout_sent_at: BTreeMap::new(),
            leader_reshared: BTreeSet::new(),
            timer_extended: BTreeSet::new(),
            verified_votes: BTreeMap::new(),
            failed_aggregations: BTreeSet::new(),
            shared_tx_ids: BTreeSet::new(),
            context: Some(height_context(&self.leader_dir, 1).expect("height 1 context")),
        };
        assert!(propose(&mut runtime, &mut state, heartbeat).expect("propose"));
        let (raw, events) = read_events(&self.leader_dir);
        assert_eq!(runtime.report.blocks_proposed, 1, "round failed: {raw}");
        unregister_inbox(&self.leader_dir);
        (raw, events)
    }

    /// Runs the certified round itself on this thread, as `propose` calls it,
    /// and returns its serialized timings.
    fn round_report_timings(&self) -> serde_json::Value {
        self.admit_payment();
        let work = self.root.join("direct-round");
        std::fs::create_dir_all(&work).expect("work dir");
        let batch_file = work.join("batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: self.leader_dir.clone(),
            batch_file: batch_file.clone(),
            max_transactions: 1,
        })
        .expect("batch");
        let key_file = self.leader_dir.join(VALIDATOR_KEYS_FILE);
        let report =
            transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
                data_dir: self.leader_dir.clone(),
                topology_file: self.topology_file.clone(),
                batch_kind: Some("transparent".to_string()),
                batch_file,
                key_file: key_file.clone(),
                proposal_key_file: Some(key_file),
                require_local_proposer: true,
                require_signed_proposal: true,
                allow_peer_failures: false,
                quorum_early_full_propagation: true,
                artifact_dir: work.join("round"),
                block_height: Some(1),
                view: Some(0),
                timeout_certificate_file: None,
                timeout_ms: 10_000,
                send_retries: 1,
                retry_backoff_ms: 25,
                vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                local_apply_before_certified_send: true,
                defer_certified_sends: true,
                commit_processed_dir: None,
                required_parent: None,
            })
            .expect("certified round");
        serde_json::to_value(&report.timings).expect("timings json")
    }
}

impl Drop for RoundNet {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for peer in self.peers.drain(..) {
            let _ = peer.join();
        }
        let _ = crate::transport_runtime::clear_transport_vote_stream_pool_for_test(
            &self.topology_file,
        );
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn with_the_setting_off_a_round_writes_what_main_writes_and_reads_no_clock() {
    let _setting = test_hooks::with_setting(false);
    let net = RoundNet::start("receipt-path-round-off");
    net.admit_payment();
    let reads = test_hooks::clock_reads();
    let (raw, _) = net.propose(false);
    assert_eq!(test_hooks::clock_reads(), reads, "the timers read a clock");

    assert_no_new_field(&raw);
    // Each line is main's line once main's own time values are replaced.
    let leader = net.leader.as_str();
    let batch_id = NodeStore::new(&net.leader_dir)
        .read_blocks()
        .expect("blocks")
        .blocks
        .into_iter()
        .find(|block| block.header.height == 1)
        .expect("block 1")
        .header
        .batch_id;
    let schema = "postfiat-validator-loop-event-v1";
    assert_eq!(
        with_times_replaced(
            raw_event_line(&raw, "round_start"),
            &["unix_ms", "round_start_ms"]
        ),
        format!(
            r#"{{"event":"round_start","height":1,"node_id":"{leader}","round_start_ms":T,"schema":"{schema}","unix_ms":T,"view":0}}"#
        )
    );
    assert_eq!(
        with_times_replaced(
            raw_event_line(&raw, "proposal_built"),
            &["unix_ms", "proposal_built_ms"]
        ),
        format!(
            r#"{{"batch_id":"{batch_id}","event":"proposal_built","height":1,"node_id":"{leader}","proposal_built_ms":T,"schema":"{schema}","unix_ms":T,"view":0}}"#
        )
    );
    assert_eq!(
        with_times_replaced(
            raw_event_line(&raw, "certified"),
            &["unix_ms", "certified_ms"]
        ),
        format!(
            r#"{{"batch_id":"{batch_id}","certified_ms":T,"event":"certified","height":1,"node_id":"{leader}","schema":"{schema}","unix_ms":T,"view":0}}"#
        )
    );
    assert_eq!(
        with_times_replaced(
            raw_event_line(&raw, "block"),
            &[
                "unix_ms",
                "round_ms",
                "certificate_ms",
                "certified_sends_ms",
                "consensus_v2_precommit_votes_ms",
                "local_apply_ms",
                "outbox_resume_ms",
                "proposal_ms",
                "vote_requests_ms"
            ]
        ),
        format!(
            r#"{{"event":"block","height":1,"kind":"transactions","node_id":"{leader}","round_ms":T,"round_timings_ms":{{"certificate_ms":T,"certified_sends_ms":T,"consensus_v2_precommit_votes_ms":T,"local_apply_ms":T,"outbox_resume_ms":T,"proposal_ms":T,"vote_requests_ms":T}},"schema":"{schema}","transactions":1,"unix_ms":T,"view":0}}"#
        )
    );
}

#[test]
fn with_the_setting_off_the_round_report_is_the_report_of_main() {
    let _setting = test_hooks::with_setting(false);
    let net = RoundNet::start("receipt-path-report-off");
    let reads = test_hooks::clock_reads();
    let timings = net.round_report_timings();
    assert_eq!(test_hooks::clock_reads(), reads, "the timers read a clock");
    assert_eq!(keys(&timings), MAIN_ROUND_REPORT_TIMINGS_KEYS);
    assert_no_new_field(&timings.to_string());
}

#[test]
fn with_the_setting_on_the_round_report_carries_the_receipt_path() {
    let _setting = test_hooks::with_setting(true);
    let net = RoundNet::start("receipt-path-report-on");
    let timings = net.round_report_timings();
    let mut expected = MAIN_ROUND_REPORT_TIMINGS_KEYS.to_vec();
    expected.push("receipt_path");
    expected.sort_unstable();
    assert_eq!(keys(&timings), expected);
    let receipt_path = &timings["receipt_path"];
    assert_eq!(
        keys(receipt_path),
        [
            "certified_unix_ms",
            "durable_delivery_jobs",
            "durable_delivery_jobs_failed",
            "durable_delivery_jobs_ms",
            "phases",
            "precommit_voters",
            "prepare_voters",
            "proposal_built_unix_ms",
            "round_start_to_certified_ms",
        ]
    );
    assert!(
        receipt_path["round_start_to_certified_ms"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert_eq!(receipt_path["phases"]["total_ms"], timings["total_ms"]);
}

#[test]
fn with_the_setting_on_a_payment_round_and_an_empty_round_carry_the_same_split() {
    let _setting = test_hooks::with_setting(true);
    let payment_net = RoundNet::start("receipt-path-round-on-payment");
    payment_net.admit_payment();
    let (_, payment_events) = payment_net.propose(false);
    let empty_net = RoundNet::start("receipt-path-round-on-empty");
    let (_, empty_events) = empty_net.propose(true);

    let payment = event(&payment_events, "block");
    let empty = event(&empty_events, "block");
    assert_eq!(payment["kind"], "transactions");
    assert_eq!(empty["kind"], "heartbeat");
    assert_eq!(keys(payment), keys(empty));
    assert_eq!(
        keys(&payment["round_timings_ms"]),
        keys(&empty["round_timings_ms"])
    );
    assert_eq!(keys(&payment["phase_split"]), keys(&empty["phase_split"]));

    for (net, events, block) in [
        (&payment_net, &payment_events, payment),
        (&empty_net, &empty_events, empty),
    ] {
        // Everything main writes is still there.
        for key in MAIN_BLOCK_EVENT_KEYS {
            assert!(block.get(key).is_some(), "{key}");
        }
        let timings = &block["round_timings_ms"];
        for key in MAIN_BLOCK_ROUND_TIMINGS_KEYS {
            assert!(timings[key].is_f64(), "{key}");
        }

        // One durable delivery job per peer, the down one included.
        assert!(timings["durable_delivery_jobs_ms"].as_f64().unwrap() > 0.0);
        assert_eq!(
            timings["durable_delivery_jobs"].as_u64().unwrap()
                + timings["durable_delivery_jobs_failed"].as_u64().unwrap(),
            (ROUND_VALIDATORS - 1) as u64
        );
        assert!(timings["post_round_tip_read_ms"].is_f64());
        assert!(timings["post_round_mempool_prune_ms"].is_f64());

        // The two live voters report their own timings in the first round;
        // the validator that is down has no entry in either round.
        let prepare = timings["prepare_voters"].as_array().unwrap();
        let mut voters = prepare
            .iter()
            .map(|voter| voter["voter"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        voters.sort();
        let mut live = net.live_peers.clone();
        live.sort();
        assert_eq!(voters, live);
        for voter in prepare {
            assert!(voter["request_ms"].as_f64().unwrap() > 0.0);
            assert!(voter["voter_side"]["total_ms"].as_f64().unwrap() > 0.0);
            assert!(voter["voter_side"]["vote_creation_ms"].is_f64());
        }
        let precommit = timings["precommit_voters"].as_array().unwrap();
        assert!(!precommit.is_empty() && precommit.len() <= 2);
        for voter in precommit {
            assert!(live.iter().any(|id| voter["voter"] == id.as_str()));
            assert!(voter["voter_side"]["total_ms"].as_f64().unwrap() > 0.0);
        }

        // The split is monotonic: no part is negative and the parts add up.
        let split = &block["phase_split"];
        let part = |name: &str| split["interval_ms"][name].as_f64().unwrap();
        for name in ["build", "votes", "post_cert", "round"] {
            assert!(part(name) >= 0.0, "{name}");
        }
        assert!((part("build") + part("votes") + part("post_cert") - part("round")).abs() < 0.001);
        // The split starts before the `round_start` trace is written and the
        // legacy `round_ms` after it, so the split's round is the longer one.
        assert!(part("round") >= block["round_ms"].as_f64().unwrap());

        // The Unix times are the ones the existing trace events carry.
        assert_eq!(
            split["unix_ms"]["round_start"],
            event(events, "round_start")["round_start_ms"]
        );
        assert_eq!(
            split["unix_ms"]["built"],
            event(events, "proposal_built")["proposal_built_ms"]
        );
        assert_eq!(
            split["unix_ms"]["certified"],
            event(events, "certified")["certified_ms"]
        );
        assert_eq!(
            keys(event(events, "proposal_built")),
            MAIN_PROPOSAL_BUILT_KEYS
        );
        assert_eq!(keys(event(events, "certified")), MAIN_CERTIFIED_KEYS);
    }
}

// ---------------------------------------------------------------------------
// The thread that answers a waiting client, on a one-validator chain.
// ---------------------------------------------------------------------------

struct ReceiptChain {
    root: PathBuf,
    data_dir: PathBuf,
    faucet: DevKeyFile,
    context: RpcServeConnectionContext,
}

impl ReceiptChain {
    /// A chain at height 1, so its store and tip sidecar exist, with a live
    /// loop heartbeat and an event log.
    fn start(label: &str) -> Self {
        let root = fresh_temp_dir(label);
        let data_dir = init_single_validator_redb_chain(&root);
        let faucet_file = data_dir.join("faucet_key.json");
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: Some(faucet_file.clone()),
            to: dummy_recipient(1),
            amount: 100,
        })
        .expect("admit first transfer");
        commit_single_validator_mempool_block(&root.join("blocks"), &data_dir, 1, 1)
            .expect("commit block 1");
        assert!(data_dir.join("chain_tip_generation.v1").is_file());
        let loop_dir = validator_loop_dir(&data_dir);
        std::fs::create_dir_all(&loop_dir).expect("loop dir");
        std::fs::write(loop_dir.join(VALIDATOR_LOOP_EVENTS_FILE), b"").expect("event log");
        write_heartbeat(
            &data_dir,
            &ValidatorLoopHeartbeat {
                schema: "postfiat-validator-loop-heartbeat-v1".to_string(),
                node_id: "validator-0".to_string(),
                pid: std::process::id(),
                unix_ms: unix_ms(),
                height: 2,
                view: 0,
            },
        );
        assert!(validator_loop_is_live(&data_dir));
        let mut context = crate::child_dispatch_limit_tests::child_dispatch_test_context(1, 1);
        context.data_dir = data_dir.clone();
        context.node_id = "validator-0".to_string();
        let faucet = serde_json::from_slice(&std::fs::read(&faucet_file).expect("faucet key"))
            .expect("faucet key json");
        Self {
            root,
            data_dir,
            faucet,
            context,
        }
    }

    fn request(&self) -> (String, RpcRequest) {
        let signed =
            sign_transfer_from_data_dir(&self.data_dir, &self.faucet, &dummy_recipient(2), 250, 2);
        let tx_id = postfiat_execution::transfer_tx_id(&signed);
        let request = RpcRequest::new(
            "receipt-path",
            "mempool_submit_signed_transfer_finality",
            serde_json::json!({
                "signed_transfer_json": serde_json::to_string(&signed).expect("transfer json")
            }),
        );
        (tx_id, request)
    }

    /// Commits the block that carries the payment `delay_ms` after it is
    /// admitted.
    fn commit_after_admission(&self, delay_ms: u64) -> thread::JoinHandle<()> {
        let (root, data_dir) = (self.root.clone(), self.data_dir.clone());
        thread::spawn(move || {
            let store = NodeStore::new(&data_dir);
            let deadline = Instant::now() + Duration::from_secs(30);
            while store
                .read_mempool()
                .map_or(0, |mempool| mempool.pending.len())
                == 0
            {
                assert!(Instant::now() < deadline, "the payment was never admitted");
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(Duration::from_millis(delay_ms));
            commit_single_validator_mempool_block(&root.join("blocks"), &data_dir, 2, 1)
                .expect("commit block 2");
        })
    }

    /// The production answer path, on this thread.
    fn submit(&self, request: &RpcRequest) -> RpcResponse {
        rpc_submit_via_validator_loop(request, &self.context).expect("the loop is live")
    }
}

impl Drop for ReceiptChain {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn with_the_setting_off_a_receipt_is_answered_as_main_answers_it_and_reads_no_clock() {
    let _setting = test_hooks::with_setting(false);
    let chain = ReceiptChain::start("receipt-path-wait-off");
    let (tx_id, request) = chain.request();
    let committer = chain.commit_after_admission(300);
    let reads = test_hooks::clock_reads();
    let response = chain.submit(&request);
    assert_eq!(test_hooks::clock_reads(), reads, "the timers read a clock");
    committer.join().expect("committer");
    assert!(response.ok, "{:?}", response.error);

    // A second submit of the same payment finds it final at once.
    let again = chain.submit(&request);
    assert!(again.ok, "{:?}", again.error);
    assert_eq!(test_hooks::clock_reads(), reads, "the timers read a clock");

    let (raw, _) = read_events(&chain.data_dir);
    assert_no_new_field(&raw);
    let receipts = raw_event_lines(&raw, "receipt_confirmed");
    assert_eq!(receipts.len(), 2);
    // Each line is main's line once main's own time values are replaced.
    for receipt in receipts {
        assert_eq!(
            with_times_replaced(receipt, &["unix_ms", "receipt_confirmed_ms", "elapsed_ms"]),
            format!(
                r#"{{"elapsed_ms":T,"event":"receipt_confirmed","height":2,"node_id":"validator-0","receipt_confirmed_ms":T,"schema":"postfiat-validator-loop-event-v1","tx_id":"{tx_id}","unix_ms":T,"view":0}}"#
            )
        );
    }
}

#[test]
fn with_the_setting_on_a_receipt_carries_its_wait_and_the_store_is_read_as_before() {
    let _setting = test_hooks::with_setting(true);
    let chain = ReceiptChain::start("receipt-path-wait-on");
    let (tx_id, request) = chain.request();
    let committer = chain.commit_after_admission(400);
    let response = chain.submit(&request);
    committer.join().expect("committer");
    assert!(response.ok, "{:?}", response.error);
    let again = chain.submit(&request);
    assert!(again.ok, "{:?}", again.error);

    let (_, events) = read_events(&chain.data_dir);
    let receipts = events
        .iter()
        .filter(|event| event["event"] == "receipt_confirmed")
        .collect::<Vec<_>>();
    assert_eq!(receipts.len(), 2);
    let mut expected = MAIN_RECEIPT_CONFIRMED_KEYS.to_vec();
    expected.push("receipt_wait");
    expected.sort_unstable();
    for receipt in &receipts {
        assert_eq!(keys(receipt), expected);
        assert_eq!(receipt["tx_id"], tx_id.as_str());
    }

    // The waited receipt. The tip sidecar did not move for 400 ms, so the
    // loop polled it several times and read the store only once it moved:
    // the timers did not change when the store is read.
    let waited = &receipts[0]["receipt_wait"];
    assert_eq!(waited["already_final"], false);
    let polls = waited["polls"].as_u64().unwrap();
    let probes = waited["store_probes"].as_u64().unwrap();
    assert!(polls >= 4, "polls {polls}");
    assert!((1..=2).contains(&probes), "store probes {probes}");
    assert_eq!(waited["busy_sleeps"], 0);
    assert_eq!(waited["busy_sleep_ms"], 0.0);
    assert!(waited["store_probe_ms"].as_f64().unwrap() > 0.0);
    assert!(
        waited["store_probe_max_ms"].as_f64().unwrap()
            <= waited["store_probe_ms"].as_f64().unwrap()
    );
    // No lower bound on the wait: the committer's delay starts when it sees
    // the payment admitted, which can be before the wait itself starts.
    let wait_ms = waited["wait_ms"].as_f64().unwrap();
    assert!(wait_ms > 0.0, "wait {wait_ms}");
    // The wait ended at confirmation, before the event was built.
    assert!(wait_ms <= receipts[0]["elapsed_ms"].as_f64().unwrap());

    // The receipt that was already final: no poll, no store read in the loop.
    let immediate = &receipts[1]["receipt_wait"];
    assert_eq!(immediate["already_final"], true);
    assert_eq!(immediate["polls"], 0);
    assert_eq!(immediate["store_probes"], 0);
    assert_eq!(immediate["busy_sleeps"], 0);
    assert!(immediate["wait_ms"].as_f64().unwrap() <= receipts[1]["elapsed_ms"].as_f64().unwrap());
}

// ---------------------------------------------------------------------------
// The deadline of the wait, in a child process that reads the real setting
// from its environment.
// ---------------------------------------------------------------------------

const DEADLINE_CHILD_ENV: &str = "POSTFIAT_RECEIPT_PATH_DEADLINE_CHILD";
const DEADLINE_CHILD_WAIT_MS: u64 = 700;

#[test]
#[ignore = "started as a child process by the receipt wait deadline test"]
fn receipt_wait_deadline_child() {
    // The variable only says this is the child. The chain's directory is
    // made here and removed here.
    if std::env::var_os(DEADLINE_CHILD_ENV).is_none() {
        return;
    }
    let chain = ReceiptChain::start("receipt-path-deadline-child");
    let (_, request) = chain.request();
    let reads = test_hooks::clock_reads();
    let started = Instant::now();
    let response = chain.submit(&request);
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let (raw, _) = read_events(&chain.data_dir);
    println!(
        "DEADLINE_CHILD {}",
        serde_json::json!({
            "setting_on": crate::receipt_path_timers::enabled(),
            "ok": response.ok,
            "error": response.error.map(|error| error.code),
            "elapsed_ms": elapsed_ms,
            "timer_clock_reads": test_hooks::clock_reads() - reads,
            "receipt_events": raw.matches("receipt_confirmed").count(),
        })
    );
}

fn run_deadline_child(setting: Option<&str>) -> serde_json::Value {
    let mut command = std::process::Command::new(std::env::current_exe().expect("test binary"));
    command
        .args([
            "--exact",
            "validator_loop::tests::receipt_path::receipt_wait_deadline_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(DEADLINE_CHILD_ENV, "1")
        .env(
            VALIDATOR_LOOP_RPC_FINALITY_WAIT_ENV,
            DEADLINE_CHILD_WAIT_MS.to_string(),
        )
        .env("POSTFIAT_VALIDATOR_LOOP_QUIET", "1")
        .env_remove(crate::receipt_path_timers::RECEIPT_PATH_TIMERS_ENV);
    if let Some(setting) = setting {
        command.env(crate::receipt_path_timers::RECEIPT_PATH_TIMERS_ENV, setting);
    }
    let output = command.output().expect("child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "child failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let line = stdout
        .lines()
        .find_map(|line| line.split("DEADLINE_CHILD ").nth(1))
        .unwrap_or_else(|| panic!("no child result in:\n{stdout}"));
    serde_json::from_str(line).expect("child result")
}

#[test]
fn the_wait_gives_up_at_the_same_deadline_with_the_setting_off_and_on() {
    let off = run_deadline_child(None);
    let zero = run_deadline_child(Some("0"));
    let on = run_deadline_child(Some(" 1 "));
    assert_eq!(off["setting_on"], false);
    assert_eq!(zero["setting_on"], false);
    assert_eq!(on["setting_on"], true);
    assert_eq!(off["timer_clock_reads"], 0);
    assert_eq!(zero["timer_clock_reads"], 0);
    for run in [&off, &zero, &on] {
        // The block never comes: the wait ends at its deadline, not a poll
        // or a backoff later, and nothing is logged as a receipt.
        assert_eq!(run["ok"], false, "{run}");
        assert_eq!(run["error"], "rpc_finality_timeout", "{run}");
        assert_eq!(run["receipt_events"], 0, "{run}");
        let elapsed = run["elapsed_ms"].as_u64().unwrap();
        assert!(
            (DEADLINE_CHILD_WAIT_MS..DEADLINE_CHILD_WAIT_MS + 400).contains(&elapsed),
            "{run}"
        );
    }
}

// ---------------------------------------------------------------------------
// A busy store: a second process holds the database while the answering
// thread reads it.
// ---------------------------------------------------------------------------

const STORE_HOLDER_CHILD_ENV: &str = "POSTFIAT_RECEIPT_PATH_STORE_HOLDER_CHILD";
/// Longer than the wait loop's five-second fallback read of an unchanged tip,
/// so that read finds the store held.
const STORE_HOLD_MS: u64 = 6_500;

#[test]
#[ignore = "started as a child process by the busy store test"]
fn receipt_wait_store_holder_child() {
    let Ok(data_dir) = std::env::var(STORE_HOLDER_CHILD_ENV) else {
        return;
    };
    let lease = postfiat_node::hold_transactional_store(Path::new(&data_dir))
        .expect("open the store")
        .expect("the store is active");
    thread::sleep(Duration::from_millis(STORE_HOLD_MS));
    drop(lease);
}

#[test]
fn with_the_setting_on_a_busy_store_is_counted_with_its_sleep() {
    let _setting = test_hooks::with_setting(true);
    let chain = ReceiptChain::start("receipt-path-busy-store");
    let (_, request) = chain.request();
    let (root, data_dir) = (chain.root.clone(), chain.data_dir.clone());
    let holder_then_commit = thread::spawn(move || {
        let store = NodeStore::new(&data_dir);
        let deadline = Instant::now() + Duration::from_secs(30);
        while store
            .read_mempool()
            .map_or(0, |mempool| mempool.pending.len())
            == 0
        {
            assert!(Instant::now() < deadline, "the payment was never admitted");
            thread::sleep(Duration::from_millis(5));
        }
        let holder = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "validator_loop::tests::receipt_path::receipt_wait_store_holder_child",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(STORE_HOLDER_CHILD_ENV, &data_dir)
            .output()
            .expect("store holder");
        assert!(
            holder.status.success(),
            "store holder failed:\n{}\n{}",
            String::from_utf8_lossy(&holder.stdout),
            String::from_utf8_lossy(&holder.stderr)
        );
        commit_single_validator_mempool_block(&root.join("blocks"), &data_dir, 2, 1)
            .expect("commit block 2");
    });
    // Disable notifications here to measure the full fallback sleep.
    let response = submit_with_receipt_wake(&request, &chain.context, |_| ReceiptWake::default())
        .expect("live loop");
    holder_then_commit.join().expect("holder and committer");
    assert!(response.ok, "{:?}", response.error);

    let (_, events) = read_events(&chain.data_dir);
    let wait = &event(&events, "receipt_confirmed")["receipt_wait"];
    let busy_sleeps = wait["busy_sleeps"].as_u64().unwrap();
    assert!(busy_sleeps >= 1, "{wait}");
    let busy_sleep_ms = wait["busy_sleep_ms"].as_f64().unwrap();
    let backoff = VALIDATOR_LOOP_RPC_FINALITY_BUSY_BACKOFF_MS as f64;
    assert!(busy_sleep_ms >= backoff * busy_sleeps as f64, "{wait}");
    assert!(
        busy_sleep_ms < (backoff + 250.0) * busy_sleeps as f64,
        "{wait}"
    );
    // The busy read waited for the database file before it gave up.
    assert!(
        wait["store_probes"].as_u64().unwrap() > busy_sleeps,
        "{wait}"
    );
    assert!(
        wait["store_probe_max_ms"].as_f64().unwrap() >= 400.0,
        "{wait}"
    );
    assert!(wait["wait_ms"].as_f64().unwrap() >= busy_sleep_ms, "{wait}");
}

#[test]
fn receipt_wait_missed_notification() {
    let _setting = test_hooks::with_setting(true);
    let chain = ReceiptChain::start("receipt-missed-wake");
    let (tx_id, request) = chain.request();
    let committer = chain.commit_after_admission(300);
    let response = submit_with_receipt_wake(&request, &chain.context, |_| ReceiptWake::default())
        .expect("live loop");
    committer.join().unwrap();
    let result = response.result.expect("receipt through poll fallback");
    assert_eq!(result["tx_id"], tx_id);
    assert_eq!(result["finality"]["receipt"]["accepted"], true);
    let (_, events) = read_events(&chain.data_dir);
    let wait = &event(&events, "receipt_confirmed")["receipt_wait"];
    assert!(wait["polls"].as_u64().unwrap() > 1, "{wait}");
}

#[cfg(target_os = "linux")]
#[test]
fn receipt_wait_wakes_on_tip_and_close() {
    let chain = ReceiptChain::start("receipt-file-wake");
    let mut wake = ReceiptWake::open(&chain.data_dir);
    assert!(wake.tip.is_some());
    // Queue a replacement before the wait, as when publication races a read.
    let tip = chain.data_dir.join("chain_tip_generation.v1");
    postfiat_storage::atomic_write_nosync(&tip, std::fs::read(&tip).unwrap()).unwrap();
    let start = Instant::now();
    wake.wait(Duration::from_secs(5));
    assert!(start.elapsed() < Duration::from_secs(1));
    let lease = NodeStore::new(&chain.data_dir)
        .transactional_store_lease()
        .unwrap()
        .unwrap();
    lease.notify_after_commit_close(&chain.data_dir);
    drop(lease);
    let start = Instant::now();
    wake.wait(Duration::from_secs(5));
    assert!(start.elapsed() < Duration::from_secs(1));
}

/// Fresh stores per sample. Startup, admission and teardown are outside the
/// monotonic proposer intervals. No timing threshold on shared CI hardware.
#[test]
#[ignore = "six-validator loopback measurement"]
fn six_validator_approval_round_timings() {
    let _setting = test_hooks::with_setting(true);
    for _ in 0..10 {
        for heartbeat in [false, true] {
            let net = RoundNet::with_peers("approval-timings", 6, 5);
            if !heartbeat {
                net.admit_payment();
            }
            let (_, events) = net.propose(heartbeat);
            let block = event(&events, "block");
            assert_eq!(block["transactions"], usize::from(!heartbeat));
            println!("A3 {block}");
        }
    }
}

#[test]
fn both_vote_phases_match_the_original_envelope_bytes() {
    use postfiat_types::ConsensusV2Phase::{Precommit, Prepare};

    let net = RoundNet::start("vote-envelope-bytes");
    net.round_report_timings();
    let work = net.root.join("direct-round");
    let read = |path: &str| std::fs::read_to_string(work.join(path)).unwrap();
    let certificate: postfiat_node::BlockCertificateFile =
        serde_json::from_str(&read("round/block-certificate.json")).unwrap();
    let commit = certificate.consensus_v2_commit.unwrap();
    let topology = read_topology_file(&net.topology_file).unwrap();
    let domain = network_domain_from_topology(&topology);
    let batch = read("batch.json");
    let proposal = read("round/block-proposal.json");
    for phase in [Prepare, Precommit] {
        let mut v2 = TransportConsensusV2VoteRequest {
            prior_qcs: vec![],
            phase,
            proposal: commit.proposal.clone(),
            timeout_certificate: None,
            prepare_qc: (phase == Precommit).then(|| commit.prepare_qc.clone()),
        };
        let bytes = transport_block_vote_request_payload(
            1,
            0,
            "transparent",
            &batch,
            &proposal,
            None,
            Some(&v2),
        )
        .unwrap();
        let prepared = postfiat_network::PreparedPayload::new(&domain, &bytes).unwrap();
        for target in &net.live_peers {
            let frame = prepared.frame(
                &net.leader,
                Some(target.clone()),
                TRANSPORT_BLOCK_VOTE_TOPIC,
            );
            let signed =
                sign_transport_envelope_auth(&net.leader_dir, &topology, &net.leader, &frame)
                    .unwrap();
            for auth in [None, Some(signed)] {
                let original = TransportBlockVoteRequestEnvelope {
                    schema: TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA.into(),
                    topology_id: topology.topology_id.clone(),
                    frame: frame.clone(),
                    auth: auth.clone(),
                    block_height: 1,
                    view: 0,
                    batch_kind: "transparent".into(),
                    batch_json: batch.clone(),
                    proposal_json: proposal.clone(),
                    timeout_certificate_json: None,
                    consensus_v2: Some(v2.clone()),
                };
                let routed = crate::transport_runtime::routed_vote_envelope(
                    std::str::from_utf8(&bytes).unwrap(),
                    &topology.topology_id,
                    &frame,
                    auth,
                )
                .unwrap();
                assert_eq!(routed, serde_json::to_string(&original).unwrap());
            }
        }
        // This chain has no compact-vote activation.
        v2.proposal.round.height += 1;
        assert_eq!(
            crate::transport_runtime::check_request_vote_sets(
                &net.leader_dir,
                1,
                0,
                None,
                Some(&v2)
            ),
            Err("consensus proposal height mismatch".into())
        );
    }
}
