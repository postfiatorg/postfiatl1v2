//! Local tests of the send-path timers and test-only switches. The only
//! sockets are loopback listeners owned by the test.

use super::*;
use std::io::{BufRead, BufReader, ErrorKind};
use std::time::{SystemTime, UNIX_EPOCH};

const LOCAL: &str = "validator-0";
const PEER: &str = "validator-1";
const TEST_CHAIN: &str = "perf-rig-unit";
const PUBLIC_CHAIN: &str = "postfiat-testnet-1";
/// Every wait in these tests ends by this limit.
const LIMIT: Duration = Duration::from_secs(20);
const MISSING_AUTH: &str = "transport envelope is missing authentication";

fn settings(
    timers: Option<&str>,
    no_tx_share: Option<&str>,
    unsigned_tx_share: Option<&str>,
    chain_id: &str,
) -> SendPathSettings {
    SendPathSettings::from_values(
        timers,
        no_tx_share,
        unsigned_tx_share,
        chain_id,
        &mut std::io::sink(),
    )
}

/// The peer end: accepts one connection, reads one envelope and answers with
/// a well-formed ack. Every step is bounded by `LIMIT`.
fn serve_one_envelope(listener: TcpListener) -> Result<String, String> {
    let text = |error: std::io::Error| error.to_string();
    listener.set_nonblocking(true).map_err(text)?;
    let deadline = Instant::now() + LIMIT;
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("no connection arrived".to_string());
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(error) => return Err(text(error)),
        }
    };
    stream.set_nonblocking(false).map_err(text)?;
    stream.set_read_timeout(Some(LIMIT)).map_err(text)?;
    stream.set_write_timeout(Some(LIMIT)).map_err(text)?;
    let mut line = String::new();
    BufReader::new(stream.try_clone().map_err(text)?)
        .read_line(&mut line)
        .map_err(text)?;
    let envelope: ValidatorLoopEnvelope =
        serde_json::from_str(&line).map_err(|error| error.to_string())?;
    let ack = ValidatorLoopAck {
        schema: VALIDATOR_LOOP_ACK_SCHEMA.to_string(),
        from: PEER.to_string(),
        to: LOCAL.to_string(),
        message_id: envelope.frame.message_id,
        ..ValidatorLoopAck::default()
    };
    let reply = serde_json::to_string(&ack).map_err(|error| error.to_string())?;
    stream
        .write_all(format!("{reply}\n").as_bytes())
        .map_err(text)?;
    Ok(line)
}

/// The wire line of a validator-loop envelope, written out field by field.
/// It uses neither the envelope type nor the signing code, so it is an
/// independent statement of the format that was sent before this module.
fn wire_line(
    topology_id: &str,
    schema: &str,
    frame: &FramedMessage,
    auth: &str,
    body: &str,
) -> String {
    let q = |text: &str| serde_json::to_string(text).expect("json string");
    format!(
        "{{\"schema\":{},\"topology_id\":{},\"frame\":{{\"message_id\":{},\"from\":{},\
         \"to\":{},\"topic\":{},\"payload_hash\":{},\"payload_len\":{}}},\"auth\":{auth},\
         \"body_json\":{}}}\n",
        q(schema),
        q(topology_id),
        q(&frame.message_id),
        q(&frame.from),
        q(frame.to.as_deref().expect("addressed frame")),
        q(&frame.topic),
        q(&frame.payload_hash),
        frame.payload_len,
        q(body),
    )
}

fn events_named(path: &Path, name: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["event"] == name)
        .collect()
}

fn wait_for_event(path: &Path, name: &str) -> Vec<serde_json::Value> {
    let deadline = Instant::now() + LIMIT;
    loop {
        let events = events_named(path, name);
        if !events.is_empty() || Instant::now() >= deadline {
            return events;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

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
        let peer = |node_id: &str| postfiat_network::PeerInfo {
            node_id: node_id.to_string(),
            host: "127.0.0.1".to_string(),
            p2p_port: 1,
            rpc_port: 2,
            p2p_address: "127.0.0.1:1".to_string(),
        };
        let mut fixture = Self {
            root,
            data_dir,
            topology: NetworkTopology {
                topology_id: "send-path-unit-topology".to_string(),
                chain_id: local.chain_id,
                genesis_hash: local.genesis_hash,
                protocol_version: local.protocol_version,
                peers: vec![peer(LOCAL), peer(PEER)],
            },
            listener: None,
        };
        fixture.listen();
        fixture
    }

    /// Binds a fresh loopback port for the peer and points the topology at it.
    fn listen(&mut self) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("address").port();
        let peer = &mut self.topology.peers[1];
        peer.p2p_port = port;
        peer.rpc_port = port.saturating_add(1);
        peer.p2p_address = format!("127.0.0.1:{port}");
        self.listener = Some(listener);
        port
    }

    /// Starts the peer end. The result arrives on the channel within `LIMIT`.
    fn serve_one(&mut self) -> mpsc::Receiver<Result<String, String>> {
        let listener = self.listener.take().expect("listener");
        let (done, result) = mpsc::channel();
        thread::spawn(move || {
            let _ = done.send(serve_one_envelope(listener));
        });
        result
    }

    fn one_transaction(&self) -> postfiat_types::MempoolState {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: self.data_dir.clone(),
            key_file: Some(self.data_dir.join("faucet_key.json")),
            to: format!("pf{}", "1".repeat(40)),
            amount: 100,
        })
        .expect("submit transfer");
        self.mempool()
    }

    fn mempool(&self) -> postfiat_types::MempoolState {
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
    /// the peer's, with a validator loop that started with `resolved`
    /// (`None`: no loop is running). Returns the result, the reply and the
    /// loop's inbox.
    fn receive(
        &self,
        line: &str,
        resolved: Option<SendPathSettings>,
    ) -> (Result<(), String>, String, Option<Arc<ValidatorLoopInbox>>) {
        unregister_inbox(&self.data_dir);
        let inbox = resolved.map(|resolved| {
            let inbox = register_inbox(&self.data_dir, 1_000, 0).expect("inbox");
            inbox.send_path.set(resolved).expect("settings set once");
            inbox
        });
        let mut local = status(NodeOptions {
            data_dir: self.data_dir.clone(),
        })
        .expect("status");
        local.node_id = PEER.to_string();
        let mut out = Vec::new();
        let result =
            handle_validator_loop_line(&mut out, &self.data_dir, &self.topology, &local, line);
        (result, String::from_utf8(out).expect("utf8 reply"), inbox)
    }

    fn unsigned_wire(&self, schema: &str, body: &str) -> String {
        let frame = self.frame(topic_for_schema(schema).expect("topic"), body);
        wire_line(&self.topology.topology_id, schema, &frame, "null", body)
    }

    /// Checks a sent signature with the registry file and the signature
    /// primitive directly, and returns the wire text of that `auth` object.
    fn independently_verified_auth(&self, sent: &ValidatorLoopEnvelope) -> String {
        let auth = sent.auth.as_ref().expect("the envelope is signed");
        let registry = read_transport_validator_registry(&self.data_dir).expect("registry");
        let record = transport_validator_registry_record(&registry, LOCAL).expect("record");
        assert_eq!(record.algorithm_id, ML_DSA_65_ALGORITHM);
        let key = decode_transport_hex("key", &record.public_key_hex, None).expect("key hex");
        let signature = decode_transport_hex("sig", &auth.signature_hex, None).expect("sig hex");
        assert_eq!(signature.len(), ML_DSA_65_SIGNATURE_BYTES);
        let message = transport_auth_message(&self.topology, &sent.frame).expect("message");
        assert!(ml_dsa_65_verify_with_context(
            &key,
            &message,
            &signature,
            TRANSPORT_AUTH_CONTEXT
        ));
        let q = |text: &str| serde_json::to_string(text).expect("json string");
        format!(
            "{{\"schema\":\"postfiat-transport-auth-v1\",\"signer\":{},\"algorithm_id\":{},\
             \"public_key_hex\":{},\"signature_hex\":{}}}",
            q(LOCAL),
            q(&record.algorithm_id),
            q(&record.public_key_hex),
            q(&auth.signature_hex),
        )
    }

    fn events_file(&self, label: &str) -> (PathBuf, LoopEventLog) {
        let path = self.root.join(format!("events-{label}.jsonl"));
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .expect("events file");
        (path, Arc::new(Mutex::new(Some(file))))
    }

    fn workers(&self, resolved: SendPathSettings, events: LoopEventLog) -> PeerWorkers {
        PeerWorkers::start(
            &self.data_dir,
            &self.topology,
            LOCAL,
            &[PEER.to_string()],
            5_000,
            events,
            resolved,
        )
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
    // A setting is on only when its trimmed value is exactly `1`.
    for value in [Some("1"), Some(" 1"), Some("1\n"), Some("\t1 ")] {
        assert_eq!(decide_test_switch(value, TEST_CHAIN), TestSwitch::On);
        assert_eq!(decide_test_switch(value, PUBLIC_CHAIN), TestSwitch::Refused);
        assert!(settings(value, None, None, PUBLIC_CHAIN).timers);
    }
    for value in [
        None,
        Some(""),
        Some("0"),
        Some("true"),
        Some("yes"),
        Some("11"),
        Some("1 1"),
        Some("01"),
    ] {
        assert_eq!(decide_test_switch(value, TEST_CHAIN), TestSwitch::Off);
        assert_eq!(decide_test_switch(value, PUBLIC_CHAIN), TestSwitch::Off);
        assert!(!settings(value, None, None, TEST_CHAIN).timers);
    }
}

#[test]
fn public_testnet_refuses_both_test_switches_and_keeps_timers() {
    let one = Some("1");
    let mut report = Vec::new();
    assert_eq!(
        SendPathSettings::from_values(one, one, one, PUBLIC_CHAIN, &mut report),
        SendPathSettings {
            timers: true,
            no_tx_share: false,
            unsigned_tx_share: false,
        }
    );
    // One line per refused switch, written where start-up was told to.
    let report = String::from_utf8(report).expect("utf8");
    assert_eq!(report.lines().count(), 2, "{report}");
    for name in [TEST_NO_TX_SHARE_ENV, TEST_UNSIGNED_TX_SHARE_ENV] {
        let line = report.lines().find(|line| line.contains(name)).expect(name);
        assert!(line.contains("REFUSED") && line.contains(PUBLIC_CHAIN));
    }
    // A report that cannot be written does not change the outcome or panic.
    struct Broken;
    impl std::io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("closed"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("closed"))
        }
    }
    assert_eq!(
        SendPathSettings::from_values(one, one, one, PUBLIC_CHAIN, &mut Broken),
        settings(one, None, None, PUBLIC_CHAIN)
    );

    let mut report = Vec::new();
    assert_eq!(
        SendPathSettings::from_values(one, one, one, TEST_CHAIN, &mut report),
        SendPathSettings {
            timers: true,
            no_tx_share: true,
            unsigned_tx_share: true,
        }
    );
    assert_eq!(report.iter().filter(|byte| **byte == b'\n').count(), 2);
    let mut report = Vec::new();
    assert_eq!(
        SendPathSettings::from_values(None, None, None, TEST_CHAIN, &mut report),
        SendPathSettings::default()
    );
    assert!(report.is_empty());

    let share = VALIDATOR_LOOP_TX_SHARE_SCHEMA;
    let on = SendPathSettings {
        unsigned_tx_share: true,
        ..SendPathSettings::default()
    };
    assert!(unsigned_tx_share_accepted(share, false, TEST_CHAIN, || {
        Some(on)
    }));
    // Even settings that say on are refused for a chain that is not a test chain.
    assert!(!unsigned_tx_share_accepted(
        share,
        false,
        PUBLIC_CHAIN,
        || Some(on)
    ));
    assert!(!unsigned_tx_share_accepted(
        share,
        false,
        TEST_CHAIN,
        || None
    ));
    assert!(!unsigned_tx_share_accepted(
        share,
        false,
        TEST_CHAIN,
        || { Some(SendPathSettings::default()) }
    ));
    // A signed share, and any other schema, never looks the settings up.
    let unread = || -> Option<SendPathSettings> { panic!("settings must not be read") };
    assert!(!unsigned_tx_share_accepted(share, true, TEST_CHAIN, unread));
    for schema in [VALIDATOR_LOOP_TIMEOUT_SCHEMA, PULL_SCHEMA] {
        assert!(!unsigned_tx_share_accepted(
            schema, false, TEST_CHAIN, unread
        ));
    }
}

#[test]
fn default_options_send_the_same_signed_envelope_as_before() {
    assert_eq!(
        settings(None, None, None, TEST_CHAIN),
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
    let wire = peer
        .recv_timeout(LIMIT)
        .expect("peer answered")
        .expect("peer");
    assert!(options.timings.is_none());
    assert!(options.event_fields(PEER, true).is_none());

    // Independent baseline: the frame comes from the network crate, the key
    // from the registry file, the signature is checked with the primitive,
    // and the line is written out by hand. Signing may be randomised, so the
    // signature bytes are the only part taken from what was sent.
    let frame = fixture.frame("validator_loop_tx_share", &body);
    assert_eq!(ack.message_id, frame.message_id);
    let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
    assert_eq!(sent.frame, frame);
    let auth = fixture.independently_verified_auth(&sent);
    assert_eq!(
        wire,
        wire_line(
            "send-path-unit-topology",
            "postfiat-validator-loop-tx-share-v1",
            &frame,
            &auth,
            &body,
        )
    );
    // The receiving code accepts what was sent, with or without a loop
    // whose settings are all off, up to the point where it needs the loop.
    let not_running = "validator loop is not running on this validator; transactions not held";
    assert_eq!(
        fixture.receive(&wire, None).0.expect_err("no loop"),
        not_running
    );
    let (result, reply, _) = fixture.receive(&wire, Some(SendPathSettings::default()));
    result.expect("signed copy accepted");
    let ack: ValidatorLoopAck = serde_json::from_str(&reply).expect("ack");
    assert_eq!((ack.admitted, ack.refused), (1, 0));

    // The same copy without its signature is refused.
    let unsigned = fixture.unsigned_wire(VALIDATOR_LOOP_TX_SHARE_SCHEMA, &body);
    for resolved in [None, Some(SendPathSettings::default())] {
        let (result, reply, _) = fixture.receive(&unsigned, resolved);
        assert_eq!(result.expect_err("unsigned copy"), MISSING_AUTH);
        assert!(reply.is_empty());
    }
}

#[test]
fn unsigned_copy_is_sent_and_accepted_only_under_the_switch_on_a_test_chain() {
    let mut fixture = Fixture::new("unsigned", TEST_CHAIN);
    let body = fixture.share_body();
    let resolved = settings(None, None, Some("1"), TEST_CHAIN);
    assert!(resolved.unsigned_tx_share);
    // Timeout votes keep their signature under the switch.
    assert!(
        !SendOptions::for_message(resolved, VALIDATOR_LOOP_TIMEOUT_SCHEMA, None).skip_signature
    );
    let mut options = SendOptions::for_message(resolved, VALIDATOR_LOOP_TX_SHARE_SCHEMA, None);
    assert!(options.skip_signature);
    let peer = fixture.serve_one();
    fixture.send(&body, &mut options).expect("send");
    let wire = peer
        .recv_timeout(LIMIT)
        .expect("peer answered")
        .expect("peer");
    assert_eq!(
        wire,
        fixture.unsigned_wire(VALIDATOR_LOOP_TX_SHARE_SCHEMA, &body)
    );
    assert!(wire.contains("\"auth\":null"));

    // Receiver whose loop started without the switch, or with no loop: refused.
    for off in [None, Some(SendPathSettings::default())] {
        assert_eq!(
            fixture.receive(&wire, off).0.expect_err("off"),
            MISSING_AUTH
        );
    }
    // Receiver whose loop started with the switch on a test chain: the copy
    // reaches the inbox.
    let (result, reply, inbox) = fixture.receive(&wire, Some(resolved));
    result.expect("unsigned copy accepted");
    let ack: ValidatorLoopAck = serde_json::from_str(&reply).expect("ack");
    assert_eq!((ack.admitted, ack.refused), (1, 0));
    let inbox = inbox.expect("inbox");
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
    assert!(fixture.receive(&forged, Some(resolved)).0.is_err());
    let timeout_body = serde_json::to_string(&ValidatorLoopTimeoutBody {
        votes: Vec::new(),
        certificate: None,
    })
    .expect("timeout body");
    let timeout = fixture.unsigned_wire(VALIDATOR_LOOP_TIMEOUT_SCHEMA, &timeout_body);
    assert_eq!(
        fixture
            .receive(&timeout, Some(resolved))
            .0
            .expect_err("timeout"),
        MISSING_AUTH
    );
}

#[test]
fn public_testnet_receiver_refuses_an_unsigned_copy_with_the_switch_set() {
    let fixture = Fixture::new("public", PUBLIC_CHAIN);
    assert_eq!(fixture.topology.chain_id, PUBLIC_CHAIN);
    let resolved = settings(None, Some("1"), Some("1"), PUBLIC_CHAIN);
    assert_eq!(resolved, SendPathSettings::default());
    assert!(
        !SendOptions::for_message(resolved, VALIDATOR_LOOP_TX_SHARE_SCHEMA, None).skip_signature
    );
    let body = fixture.share_body();
    let unsigned = fixture.unsigned_wire(VALIDATOR_LOOP_TX_SHARE_SCHEMA, &body);
    // Refused with the settings start-up resolves, and even if the stored
    // settings were somehow on.
    let forced = SendPathSettings {
        unsigned_tx_share: true,
        ..SendPathSettings::default()
    };
    for stored in [resolved, forced] {
        let (result, reply, _) = fixture.receive(&unsigned, Some(stored));
        assert_eq!(result.expect_err("refused"), MISSING_AUTH);
        assert!(reply.is_empty());
    }
}

#[test]
fn no_tx_share_switch_queues_no_copy_and_leaves_timeout_messages() {
    let mut fixture = Fixture::new("no-share", TEST_CHAIN);
    let mempool = fixture.one_transaction();
    let timeout = ValidatorLoopTimeoutBody {
        votes: Vec::new(),
        certificate: None,
    };
    let timeout_json = serde_json::to_string(&timeout).expect("timeout body");

    // The queues alone: sharing queues nothing, the timeout is still queued.
    let (share_sender, share_queue) = mpsc::sync_channel::<PeerJob>(4);
    let (priority_sender, priority_queue) = mpsc::sync_channel::<PeerJob>(4);
    let off = PeerWorkers {
        senders: BTreeMap::from([(PEER.to_string(), share_sender)]),
        priority: BTreeMap::from([(PEER.to_string(), priority_sender)]),
        tx_share_off: true,
        ..PeerWorkers::default()
    };
    off.share_all(&mempool);
    off.share(PEER, &mempool);
    off.broadcast_timeout(&timeout);
    assert!(matches!(
        share_queue.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    match priority_queue.try_recv() {
        Ok(PeerJob::Timeout(body)) => assert_eq!(body, timeout_json),
        _ => panic!("the timeout message is still queued"),
    }
    let (share_sender, share_queue) = mpsc::sync_channel::<PeerJob>(4);
    let on = PeerWorkers {
        senders: BTreeMap::from([(PEER.to_string(), share_sender)]),
        ..PeerWorkers::default()
    };
    on.share_all(&mempool);
    match share_queue.try_recv() {
        Ok(PeerJob::Share(entries)) => {
            assert_eq!(mempool_tx_ids(&entries), mempool_tx_ids(&mempool));
        }
        _ => panic!("the default shares the transaction with the peer"),
    }

    // Real workers with every setting on: the only message that reaches the
    // peer is the timeout, and it carries a signature that verifies.
    let resolved = settings(Some("1"), Some("1"), Some("1"), TEST_CHAIN);
    assert!(resolved.no_tx_share && resolved.unsigned_tx_share && resolved.timers);
    let (path, events) = fixture.events_file("no-share");
    let peer = fixture.serve_one();
    let workers = fixture.workers(resolved, events);
    workers.share_all(&mempool);
    workers.broadcast_timeout(&timeout);
    let wire = peer.recv_timeout(LIMIT).expect("peer answered");
    workers.stop();
    let wire = wire.expect("peer");
    let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
    assert_eq!(sent.schema, VALIDATOR_LOOP_TIMEOUT_SCHEMA);
    assert_eq!(sent.body_json, timeout_json);
    let auth = fixture.independently_verified_auth(&sent);
    let frame = fixture.frame("validator_loop_timeout", &timeout_json);
    assert_eq!(
        wire,
        wire_line(
            "send-path-unit-topology",
            "postfiat-validator-loop-timeout-v1",
            &frame,
            &auth,
            &timeout_json,
        )
    );
    // The workers have stopped: with timers on, any attempted copy would
    // have left a timing event, and a failed send a failure event.
    assert!(events_named(&path, SEND_TIMINGS_EVENT).is_empty());
    assert!(events_named(&path, "peer_send_failed").is_empty());
}

#[test]
fn timer_event_carries_the_transaction_id_and_five_durations() {
    let mut fixture = Fixture::new("timers", TEST_CHAIN);
    let mempool = fixture.one_transaction();
    let tx_ids = mempool_tx_ids(&mempool);
    assert_eq!(tx_ids.len(), 1);

    // Timers off: the copy is sent and no event is written.
    let (quiet, events) = fixture.events_file("off");
    let peer = fixture.serve_one();
    let workers = fixture.workers(SendPathSettings::default(), events);
    workers.share_all(&mempool);
    let sent = peer.recv_timeout(LIMIT).expect("peer answered");
    workers.stop();
    sent.expect("peer");
    assert!(events_named(&quiet, SEND_TIMINGS_EVENT).is_empty());

    // Timers on, on a chain that is not a test chain.
    let timed = settings(Some("1"), None, None, PUBLIC_CHAIN);
    let (path, events) = fixture.events_file("on");
    fixture.listen();
    let peer = fixture.serve_one();
    let workers = fixture.workers(timed, events);
    workers.share_all(&mempool);
    let sent = peer.recv_timeout(LIMIT).expect("peer answered");
    let events = wait_for_event(&path, SEND_TIMINGS_EVENT);
    workers.stop();
    sent.expect("peer");
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(event["schema"], "postfiat-validator-loop-event-v1");
    assert_eq!(event["node_id"], LOCAL);
    assert_eq!(event["to"], PEER);
    assert_eq!(event["ok"], true);
    assert_eq!(event["tx_ids"], serde_json::json!(tx_ids));
    let body = serde_json::to_string(&ValidatorLoopTxShareBody {
        entries: fixture.mempool(),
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

#[test]
fn failed_send_still_writes_the_timer_event() {
    let mut fixture = Fixture::new("failed", TEST_CHAIN);
    let mempool = fixture.one_transaction();
    let tx_ids = mempool_tx_ids(&mempool);
    // Nothing listens on the peer's port: the connection is refused.
    fixture.listener = None;
    let (path, events) = fixture.events_file("failed");
    let workers = fixture.workers(settings(Some("1"), None, None, TEST_CHAIN), events);
    workers.share_all(&mempool);
    let events = wait_for_event(&path, SEND_TIMINGS_EVENT);
    workers.stop();
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(event["ok"], false);
    assert_eq!(event["to"], PEER);
    assert_eq!(event["tx_ids"], serde_json::json!(tx_ids));
    assert_eq!(event["message_id"].as_str().map(str::len), Some(96));
    let timings = &event["send_timings_ms"];
    // The copy was signed and the dial was tried; nothing was written or read.
    assert!(timings["sign_ms"].as_f64().expect("ms") > 0.0);
    assert!(timings["connect_ms"].as_f64().expect("ms") > 0.0);
    assert_eq!(timings["write_ms"], 0.0);
    assert_eq!(timings["answer_ms"], 0.0);
    assert_eq!(wait_for_event(&path, "peer_send_failed").len(), 1);
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn key_lookup_is_timed_only_inside_a_timed_send() {
    // Outside a timed send the hook reads no clock and records nothing.
    assert!(key_lookup_started().is_none());
    let mut untimed = SendOptions::default();
    untimed.timed_sign(|| assert!(key_lookup_started().is_none()));

    let resolved = settings(Some("1"), None, None, PUBLIC_CHAIN);
    let mut options =
        SendOptions::for_message(resolved, VALIDATOR_LOOP_TX_SHARE_SCHEMA, Some(Vec::new()));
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
