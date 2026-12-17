//! Local tests of the send-path timers and test-only switches. The only
//! sockets are loopback listeners owned by the test.

use super::*;
use std::io::{BufRead, BufReader};
use std::time::{SystemTime, UNIX_EPOCH};

const LOCAL: &str = "validator-0";
const PEER: &str = "validator-1";
const TEST_CHAIN: &str = "perf-rig-unit";
const PUBLIC_CHAIN: &str = "postfiat-testnet-1";

struct Fixture {
    root: PathBuf,
    data_dir: PathBuf,
    topology: NetworkTopology,
    listener: Option<TcpListener>,
}

impl Fixture {
    /// One initialised validator and a topology that adds a second peer on a
    /// loopback port this test owns.
    fn new(label: &str, chain_id: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "postfiat-send-path-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("create temp dir");
        let data_dir = root.join(LOCAL);
        postfiat_node::init_consensus_v2_with_heartbeat_activation(
            InitConsensusV2Options {
                data_dir: data_dir.clone(),
                chain_id: chain_id.to_string(),
                node_id: LOCAL.to_string(),
                validator_count: 4,
                activation_height: 1,
                storage_activation_height: None,
            },
            Some(1),
        )
        .expect("init validator chain");
        let local = status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("status");
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("address").port();
        let peer = |node_id: &str, port: u16| postfiat_network::PeerInfo {
            node_id: node_id.to_string(),
            host: "127.0.0.1".to_string(),
            p2p_port: port,
            rpc_port: port.saturating_add(1),
            p2p_address: format!("127.0.0.1:{port}"),
        };
        let topology = NetworkTopology {
            topology_id: "send-path-unit-topology".to_string(),
            chain_id: local.chain_id,
            genesis_hash: local.genesis_hash,
            protocol_version: local.protocol_version,
            peers: vec![peer(LOCAL, 1), peer(PEER, port)],
        };
        Self {
            root,
            data_dir,
            topology,
            listener: Some(listener),
        }
    }

    /// The peer end: reads one envelope, answers with a well-formed ack and
    /// returns the exact line it received.
    fn serve_one(&mut self) -> thread::JoinHandle<String> {
        let listener = self.listener.take().expect("listener");
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut line = String::new();
            BufReader::new(stream.try_clone().expect("clone"))
                .read_line(&mut line)
                .expect("read envelope");
            let envelope: ValidatorLoopEnvelope = serde_json::from_str(&line).expect("envelope");
            let ack = ValidatorLoopAck {
                schema: VALIDATOR_LOOP_ACK_SCHEMA.to_string(),
                from: PEER.to_string(),
                to: LOCAL.to_string(),
                message_id: envelope.frame.message_id,
                ..ValidatorLoopAck::default()
            };
            let reply = format!("{}\n", serde_json::to_string(&ack).expect("ack json"));
            stream.write_all(reply.as_bytes()).expect("write ack");
            line
        })
    }

    fn one_transaction(&self) -> postfiat_types::MempoolState {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: self.data_dir.clone(),
            key_file: Some(self.data_dir.join("faucet_key.json")),
            to: format!("pf{}", "1".repeat(40)),
            amount: 100,
        })
        .expect("submit transfer");
        let mempool = NodeStore::new(&self.data_dir)
            .read_mempool()
            .expect("mempool");
        assert_eq!(mempool.len(), 1);
        mempool
    }

    fn share_body(&self) -> String {
        serde_json::to_string(&ValidatorLoopTxShareBody {
            entries: self.one_transaction(),
        })
        .expect("share body")
    }

    fn frame(&self, topic: &str, body: &str) -> FramedMessage {
        frame_message(
            &network_domain_from_topology(&self.topology),
            LOCAL.to_string(),
            Some(PEER.to_string()),
            topic,
            body.as_bytes(),
        )
        .expect("frame")
    }

    fn send(&self, body: &str, options: &mut SendOptions) -> Result<ValidatorLoopAck, String> {
        send_validator_loop_message(
            &self.data_dir,
            &self.topology,
            LOCAL,
            PEER,
            VALIDATOR_LOOP_TX_SHARE_SCHEMA,
            body,
            5_000,
            &AtomicBool::new(false),
            options,
        )
    }

    /// Hands `line` to the receiving handler as if this data directory were
    /// the peer's. Returns the handler's result and what it wrote back.
    fn receive(&self, line: &str, unsigned_setting: Option<&str>) -> (Result<(), String>, String) {
        let mut local = status(NodeOptions {
            data_dir: self.data_dir.clone(),
        })
        .expect("status");
        local.node_id = PEER.to_string();
        let mut out = Vec::new();
        let result = handle_validator_loop_line_with(
            &mut out,
            &self.data_dir,
            &self.topology,
            &local,
            line,
            &|| unsigned_setting.map(str::to_string),
        );
        (result, String::from_utf8(out).expect("utf8 reply"))
    }

    fn unsigned_envelope(&self, schema: &str, body: &str) -> String {
        serde_json::to_string(&ValidatorLoopEnvelope {
            schema: schema.to_string(),
            topology_id: self.topology.topology_id.clone(),
            frame: self.frame(topic_for_schema(schema).expect("topic"), body),
            auth: None,
            body_json: body.to_string(),
        })
        .expect("envelope json")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        unregister_inbox(&self.data_dir);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn test_switches_are_honoured_only_on_test_chain_ids() {
    for chain_id in [
        "perf-rig-1",
        "perf-rig-25-validators",
        "local-six",
        "local-1",
    ] {
        assert!(test_chain_id(chain_id), "{chain_id}");
        assert_eq!(decide_test_switch(Some("1"), chain_id), TestSwitch::On);
    }
    for chain_id in [
        PUBLIC_CHAIN,
        "postfiat-local",
        "postfiat-wan-devnet-2",
        "postfiat-testnet-1-local-",
        "postfiat-perf-rig-1",
        "xlocal-1",
        "PERF-RIG-1",
        "Local-1",
        " perf-rig-1",
        "perf-rig-",
        "local-",
        "perf-rig",
        "local",
        "",
    ] {
        assert!(!test_chain_id(chain_id), "{chain_id}");
        assert_eq!(
            decide_test_switch(Some("1"), chain_id),
            TestSwitch::Refused,
            "{chain_id}"
        );
    }
    // Only the exact value `1` asks for a switch.
    for value in [
        None,
        Some(""),
        Some("0"),
        Some("true"),
        Some("yes"),
        Some("11"),
    ] {
        assert_eq!(decide_test_switch(value, TEST_CHAIN), TestSwitch::Off);
        assert_eq!(decide_test_switch(value, PUBLIC_CHAIN), TestSwitch::Off);
    }
}

#[test]
fn public_testnet_refuses_both_test_switches_and_keeps_timers() {
    let one = Some("1");
    assert_eq!(
        SendPathSettings::from_values(one, one, one, PUBLIC_CHAIN),
        SendPathSettings {
            timers: true,
            no_tx_share: false,
            unsigned_tx_share: false,
        }
    );
    assert_eq!(
        SendPathSettings::from_values(one, one, one, TEST_CHAIN),
        SendPathSettings {
            timers: true,
            no_tx_share: true,
            unsigned_tx_share: true,
        }
    );
    assert_eq!(
        SendPathSettings::from_values(None, None, None, TEST_CHAIN),
        SendPathSettings::default()
    );
    let share = VALIDATOR_LOOP_TX_SHARE_SCHEMA;
    let on = || Some("1".to_string());
    assert!(!unsigned_tx_share_accepted(share, false, PUBLIC_CHAIN, &on));
    assert!(unsigned_tx_share_accepted(share, false, TEST_CHAIN, &on));
    assert!(!unsigned_tx_share_accepted(
        share,
        false,
        TEST_CHAIN,
        &|| None
    ));
    // A signed share, and any other schema, never consults the setting.
    let unread = || -> Option<String> { panic!("setting must not be read") };
    assert!(!unsigned_tx_share_accepted(
        share, true, TEST_CHAIN, &unread
    ));
    for schema in [VALIDATOR_LOOP_TIMEOUT_SCHEMA, PULL_SCHEMA] {
        assert!(!unsigned_tx_share_accepted(
            schema, false, TEST_CHAIN, &unread
        ));
    }
}

#[test]
fn default_options_send_the_same_signed_envelope_as_before() {
    assert_eq!(
        SendPathSettings::from_values(None, None, None, TEST_CHAIN),
        SendPathSettings::default()
    );
    let default_options = SendOptions::for_message(
        SendPathSettings::default(),
        VALIDATOR_LOOP_TX_SHARE_SCHEMA,
        None,
    );
    assert!(!default_options.skip_signature && default_options.timings.is_none());

    let mut fixture = Fixture::new("default", TEST_CHAIN);
    let body = fixture.share_body();
    let peer = fixture.serve_one();
    let mut options = SendOptions::default();
    let ack = fixture.send(&body, &mut options).expect("send");
    let wire = peer.join().expect("peer thread");
    assert!(options.timings.is_none());
    assert!(options.event_fields(PEER, true).is_none());

    // The envelope the code built before this module existed.
    let frame = fixture.frame(VALIDATOR_LOOP_TX_SHARE_TOPIC, &body);
    assert_eq!(ack.message_id, frame.message_id);
    let auth = sign_transport_envelope_auth(&fixture.data_dir, &fixture.topology, LOCAL, &frame)
        .expect("sign");
    let mut expected = ValidatorLoopEnvelope {
        schema: VALIDATOR_LOOP_TX_SHARE_SCHEMA.to_string(),
        topology_id: fixture.topology.topology_id.clone(),
        frame,
        auth: Some(auth),
        body_json: body.clone(),
    };
    let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
    let sent_auth = sent.auth.clone().expect("the copy is signed");
    validate_transport_envelope_auth(
        Some(&sent_auth),
        &fixture.data_dir,
        &fixture.topology,
        &sent.frame,
    )
    .expect("the sent signature verifies");
    // Signing may be randomised: every byte but the signature must match,
    // and the signature has the same length.
    let expected_signature = expected.auth.as_ref().expect("auth").signature_hex.clone();
    assert_eq!(sent_auth.signature_hex.len(), expected_signature.len());
    if let Some(auth) = expected.auth.as_mut() {
        auth.signature_hex = sent_auth.signature_hex;
    }
    assert_eq!(
        wire,
        format!("{}\n", serde_json::to_string(&expected).expect("json"))
    );

    // The receiver still refuses the same copy without its signature.
    let unsigned = fixture.unsigned_envelope(VALIDATOR_LOOP_TX_SHARE_SCHEMA, &body);
    let (result, _) = fixture.receive(&unsigned, None);
    assert_eq!(
        result.expect_err("unsigned copy"),
        "transport envelope is missing authentication"
    );
}

#[test]
fn unsigned_copy_is_sent_and_accepted_only_under_the_switch_on_a_test_chain() {
    let mut fixture = Fixture::new("unsigned", TEST_CHAIN);
    let body = fixture.share_body();
    let settings = SendPathSettings::from_values(None, None, Some("1"), TEST_CHAIN);
    assert!(settings.unsigned_tx_share);
    // Timeout votes keep their signature under the switch.
    assert!(
        !SendOptions::for_message(settings, VALIDATOR_LOOP_TIMEOUT_SCHEMA, None).skip_signature
    );
    let mut options = SendOptions::for_message(settings, VALIDATOR_LOOP_TX_SHARE_SCHEMA, None);
    assert!(options.skip_signature);
    let peer = fixture.serve_one();
    fixture.send(&body, &mut options).expect("send");
    let wire = peer.join().expect("peer thread");
    assert_eq!(
        wire,
        format!(
            "{}\n",
            fixture.unsigned_envelope(VALIDATOR_LOOP_TX_SHARE_SCHEMA, &body)
        )
    );
    assert!(wire.contains("\"auth\":null"));

    let missing = "transport envelope is missing authentication";
    // Receiver without the switch: refused.
    assert_eq!(fixture.receive(&wire, None).0.expect_err("off"), missing);
    assert_eq!(fixture.receive(&wire, Some("0")).0.expect_err("0"), missing);
    // Receiver with the switch on a test chain: the copy reaches the inbox.
    let inbox = register_inbox(&fixture.data_dir, 1_000, 0).expect("inbox");
    let (result, reply) = fixture.receive(&wire, Some("1"));
    result.expect("unsigned copy accepted");
    let ack: ValidatorLoopAck = serde_json::from_str(&reply).expect("ack");
    assert_eq!((ack.admitted, ack.refused), (1, 0));
    assert_eq!(inbox.shared_entries.lock().expect("inbox")[LOCAL].len(), 1);
    // The switch never admits a copy with a bad signature, or an unsigned
    // timeout message.
    let mut forged: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("envelope");
    let mut auth =
        sign_transport_envelope_auth(&fixture.data_dir, &fixture.topology, LOCAL, &forged.frame)
            .expect("sign");
    auth.signature_hex = "00".repeat(auth.signature_hex.len() / 2);
    forged.auth = Some(auth);
    let forged = serde_json::to_string(&forged).expect("json");
    assert!(fixture.receive(&forged, Some("1")).0.is_err());
    let timeout_body = serde_json::to_string(&ValidatorLoopTimeoutBody {
        votes: Vec::new(),
        certificate: None,
    })
    .expect("timeout body");
    let timeout = fixture.unsigned_envelope(VALIDATOR_LOOP_TIMEOUT_SCHEMA, &timeout_body);
    assert_eq!(
        fixture.receive(&timeout, Some("1")).0.expect_err("timeout"),
        missing
    );
}

#[test]
fn public_testnet_receiver_refuses_an_unsigned_copy_with_the_switch_set() {
    let fixture = Fixture::new("public", PUBLIC_CHAIN);
    assert_eq!(fixture.topology.chain_id, PUBLIC_CHAIN);
    let settings = SendPathSettings::from_values(None, Some("1"), Some("1"), PUBLIC_CHAIN);
    assert_eq!(settings, SendPathSettings::default());
    assert!(
        !SendOptions::for_message(settings, VALIDATOR_LOOP_TX_SHARE_SCHEMA, None).skip_signature
    );
    let body = fixture.share_body();
    let unsigned = fixture.unsigned_envelope(VALIDATOR_LOOP_TX_SHARE_SCHEMA, &body);
    let _inbox = register_inbox(&fixture.data_dir, 1_000, 0).expect("inbox");
    let (result, reply) = fixture.receive(&unsigned, Some("1"));
    assert_eq!(
        result.expect_err("refused"),
        "transport envelope is missing authentication"
    );
    assert!(reply.is_empty());
}

fn worker_set(sender: mpsc::SyncSender<PeerJob>, tx_share_off: bool) -> PeerWorkers {
    PeerWorkers {
        senders: BTreeMap::from([(PEER.to_string(), sender)]),
        tx_share_off,
        ..PeerWorkers::default()
    }
}

#[test]
fn no_tx_share_switch_queues_no_copy_and_leaves_timeout_messages() {
    let fixture = Fixture::new("no-share", TEST_CHAIN);
    let mempool = fixture.one_transaction();

    let (sender, receiver) = mpsc::sync_channel::<PeerJob>(4);
    let off = worker_set(sender, true);
    off.share_all(&mempool);
    off.share(PEER, &mempool);
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    off.send(PEER, PeerJob::Share(mempool.clone()));
    assert!(matches!(receiver.try_recv(), Ok(PeerJob::Share(_))));

    let (sender, receiver) = mpsc::sync_channel::<PeerJob>(4);
    let on = worker_set(sender, false);
    on.share_all(&mempool);
    match receiver.try_recv() {
        Ok(PeerJob::Share(entries)) => {
            assert_eq!(mempool_tx_ids(&entries), mempool_tx_ids(&mempool));
        }
        _ => panic!("the default shares the transaction with the peer"),
    }
}

fn timing_events(path: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["event"] == SEND_TIMINGS_EVENT)
        .collect()
}

fn run_workers(fixture: &mut Fixture, settings: SendPathSettings, label: &str) -> PathBuf {
    let mempool = NodeStore::new(&fixture.data_dir)
        .read_mempool()
        .expect("mempool");
    let path = fixture.root.join(format!("events-{label}.jsonl"));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .expect("events file");
    fixture.listener = Some(TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback"));
    fixture.topology.peers[1].p2p_port = fixture
        .listener
        .as_ref()
        .and_then(|listener| listener.local_addr().ok())
        .expect("address")
        .port();
    let peer = fixture.serve_one();
    let workers = PeerWorkers::start_with(
        &fixture.data_dir,
        &fixture.topology,
        LOCAL,
        &[PEER.to_string()],
        5_000,
        Arc::new(Mutex::new(Some(file))),
        settings,
    );
    workers.share_all(&mempool);
    peer.join().expect("peer thread");
    if settings.timers {
        let deadline = Instant::now() + Duration::from_secs(10);
        while timing_events(&path).is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
    }
    workers.stop();
    path
}

#[test]
fn timer_event_carries_the_transaction_id_and_five_durations() {
    let mut fixture = Fixture::new("timers", TEST_CHAIN);
    let tx_ids = mempool_tx_ids(&fixture.one_transaction());
    assert_eq!(tx_ids.len(), 1);

    // Timers off: no event.
    let quiet = run_workers(&mut fixture, SendPathSettings::default(), "off");
    assert!(timing_events(&quiet).is_empty());

    let timed = SendPathSettings::from_values(Some("1"), None, None, PUBLIC_CHAIN);
    let events = timing_events(&run_workers(&mut fixture, timed, "on"));
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(event["schema"], "postfiat-validator-loop-event-v1");
    assert_eq!(event["node_id"], LOCAL);
    assert_eq!(event["to"], PEER);
    assert_eq!(event["ok"], true);
    assert_eq!(event["tx_ids"], serde_json::json!(tx_ids));
    let body = serde_json::to_string(&ValidatorLoopTxShareBody {
        entries: NodeStore::new(&fixture.data_dir)
            .read_mempool()
            .expect("mempool"),
    })
    .expect("share body");
    assert_eq!(
        event["message_id"],
        fixture
            .frame(VALIDATOR_LOOP_TX_SHARE_TOPIC, &body)
            .message_id
    );
    let timings = event["send_timings_ms"].as_object().expect("timings");
    let mut names = timings.keys().map(String::as_str).collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "answer_ms",
            "connect_ms",
            "key_lookup_ms",
            "sign_ms",
            "write_ms"
        ]
    );
    for (name, value) in timings {
        let ms = value.as_f64().expect("milliseconds");
        assert!((0.0..60_000.0).contains(&ms), "{name}={ms}");
    }
    for name in ["sign_ms", "connect_ms", "write_ms", "answer_ms"] {
        assert!(timings[name].as_f64().expect("ms") > 0.0, "{name}");
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn key_lookup_is_timed_only_inside_a_timed_send() {
    // Outside a timed send the hook reads no clock and records nothing.
    assert!(key_lookup_started().is_none());
    let mut untimed = SendOptions::default();
    untimed.timed_sign(|| assert!(key_lookup_started().is_none()));

    let settings = SendPathSettings::from_values(Some("1"), None, None, PUBLIC_CHAIN);
    let mut options =
        SendOptions::for_message(settings, VALIDATOR_LOOP_TX_SHARE_SCHEMA, Some(Vec::new()));
    options.timed_sign(|| {
        let started = key_lookup_started();
        assert!(started.is_some());
        thread::sleep(Duration::from_millis(2));
        key_lookup_finished(started);
        thread::sleep(Duration::from_millis(2));
    });
    let timings = options.timings.expect("timings");
    assert!(timings.key_lookup_ms >= 2.0, "{timings:?}");
    assert!(timings.sign_ms >= 2.0, "{timings:?}");
    assert!(key_lookup_started().is_none());
}
