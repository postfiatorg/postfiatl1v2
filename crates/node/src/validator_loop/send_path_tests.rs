//! Local tests of the send-path timers and test-only switches. The only
//! sockets are loopback listeners owned by the test.

use super::*;
use std::io::{ErrorKind, Read};
use std::time::{SystemTime, UNIX_EPOCH};

const LOCAL: &str = "validator-0";
const PEER: &str = "validator-1";
const TEST_CHAIN: &str = "perf-rig-unit";
const PUBLIC_CHAIN: &str = "postfiat-testnet-1";
/// Every wait in these tests ends by this limit.
const LIMIT: Duration = Duration::from_secs(20);
/// The largest envelope the test peer reads.
const MAX_FRAME_BYTES: usize = 1 << 20;

// One fixed envelope. The frame, the bytes that are signed and the signing
// context below were printed by a build of public main at dcbd7e583, before
// this module existed, for: topology id `send-path-unit-topology`, chain id
// `perf-rig-unit`, genesis hash `ab` x 48, protocol version 1, from
// `validator-0` to `validator-1`, and the two bodies below.
const FIXED_GENESIS_HASH: &str =
    "abababababababababababababababababababababababababababababababababababababababababababababababab";
const FIXED_SHARE_BODY: &str = r#"{"entries":{"pending":[]}}"#;
const FIXED_SHARE_MESSAGE_ID: &str =
    "8f6c3de9838d122004a2c6694585cfa20175cdab3339ac067e15cf42a7bd54efa66aac585353d5e88db1cbb5cea17652";
const FIXED_SHARE_FRAME: &str = r#"{"message_id":"8f6c3de9838d122004a2c6694585cfa20175cdab3339ac067e15cf42a7bd54efa66aac585353d5e88db1cbb5cea17652","from":"validator-0","to":"validator-1","topic":"validator_loop_tx_share","payload_hash":"6c9a73a803833e9e40c64a344d2e51919f1ab7d340da9f614707bb49988a391303bc174df0ea8651bd69c5f75962e53b","payload_len":26}"#;
const FIXED_SHARE_SIGNED_BYTES: &str = r#"["postfiat-transport-auth-v1","send-path-unit-topology","perf-rig-unit","abababababababababababababababababababababababababababababababababababababababababababababababab",1,{"message_id":"8f6c3de9838d122004a2c6694585cfa20175cdab3339ac067e15cf42a7bd54efa66aac585353d5e88db1cbb5cea17652","from":"validator-0","to":"validator-1","topic":"validator_loop_tx_share","payload_hash":"6c9a73a803833e9e40c64a344d2e51919f1ab7d340da9f614707bb49988a391303bc174df0ea8651bd69c5f75962e53b","payload_len":26}]"#;
const FIXED_TIMEOUT_BODY: &str = r#"{"votes":[],"certificate":null}"#;
const FIXED_TIMEOUT_FRAME: &str = r#"{"message_id":"bdee8b6fb9a16fa1e8fe9e8beeba0b26afd183454e273c7159d9982a8b6e1ad2396cde183e22b4202e2cdb16274a53dc","from":"validator-0","to":"validator-1","topic":"validator_loop_timeout","payload_hash":"381fb79293754c8813ef9dc42e957b0002e8f2c23a2c1c2fa17a8fa186d6ff222a313f5bb5f2a2537717a2a4d2f93463","payload_len":31}"#;
const FIXED_TIMEOUT_SIGNED_BYTES: &str = r#"["postfiat-transport-auth-v1","send-path-unit-topology","perf-rig-unit","abababababababababababababababababababababababababababababababababababababababababababababababab",1,{"message_id":"bdee8b6fb9a16fa1e8fe9e8beeba0b26afd183454e273c7159d9982a8b6e1ad2396cde183e22b4202e2cdb16274a53dc","from":"validator-0","to":"validator-1","topic":"validator_loop_timeout","payload_hash":"381fb79293754c8813ef9dc42e957b0002e8f2c23a2c1c2fa17a8fa186d6ff222a313f5bb5f2a2537717a2a4d2f93463","payload_len":31}]"#;
const FIXED_SIGNING_CONTEXT: &[u8] = b"postfiat-l1-v2/transport-auth/v1";

/// The wire line of a fixed envelope, from the literals above.
fn fixed_wire_line(schema: &str, frame: &str, auth: &str, body: &str) -> String {
    format!(
        "{{\"schema\":\"{schema}\",\"topology_id\":\"send-path-unit-topology\",\"frame\":{frame},\
         \"auth\":{auth},\"body_json\":{}}}\n",
        serde_json::to_string(body).expect("json string"),
    )
}

fn peer_info(node_id: &str, port: u16) -> postfiat_network::PeerInfo {
    postfiat_network::PeerInfo {
        node_id: node_id.to_string(),
        host: "127.0.0.1".to_string(),
        p2p_port: port,
        rpc_port: port.saturating_add(1),
        p2p_address: format!("127.0.0.1:{port}"),
    }
}

/// Stops the workers and fails the test if they do not stop within `LIMIT`.
fn stop_bounded(workers: PeerWorkers) {
    let (done, stopped) = mpsc::channel();
    thread::spawn(move || {
        workers.stop();
        let _ = done.send(());
    });
    stopped
        .recv_timeout(LIMIT)
        .expect("peer workers stopped within the limit");
}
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

/// The peer end: accepts one connection, reads one envelope and, unless
/// `withhold` is given, answers with a well-formed ack. With `withhold` it
/// keeps the connection open and silent until the test drops its end of the
/// channel. One absolute deadline, `limit` from now, covers the whole exchange.
fn serve_one_envelope(
    listener: TcpListener,
    withhold: Option<mpsc::Receiver<()>>,
    limit: Duration,
) -> Result<String, String> {
    let text = |error: std::io::Error| error.to_string();
    let deadline = Instant::now() + limit;
    let remaining = || deadline.saturating_duration_since(Instant::now());
    listener.set_nonblocking(true).map_err(text)?;
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                if remaining().is_zero() {
                    return Err("no connection arrived".to_string());
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(error) => return Err(text(error)),
        }
    };
    stream.set_nonblocking(true).map_err(text)?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    while bytes.last() != Some(&b'\n') {
        if remaining().is_zero() {
            return Err("the envelope did not arrive by the deadline".to_string());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err("the sender closed before a full envelope".to_string()),
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(1));
            }
            Err(error) => return Err(text(error)),
        }
        if bytes.len() > MAX_FRAME_BYTES {
            return Err("the envelope is larger than the test frame limit".to_string());
        }
    }
    let line = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    if let Some(withhold) = withhold {
        let _ = withhold.recv_timeout(remaining());
        return Ok(line);
    }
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
    // The socket stays non-blocking: every write attempt is made only while
    // the absolute deadline of the exchange has not passed.
    let reply = format!("{reply}\n").into_bytes();
    let mut written = 0;
    while written < reply.len() {
        if remaining().is_zero() {
            return Err("the answer was not written by the deadline".to_string());
        }
        match stream.write(&reply[written..]) {
            Ok(0) => return Err("the sender closed before the answer".to_string()),
            Ok(count) => written += count,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(1));
            }
            Err(error) => return Err(text(error)),
        }
    }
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
        let mut fixture = Self {
            root,
            data_dir,
            topology: NetworkTopology {
                topology_id: "send-path-unit-topology".to_string(),
                chain_id: local.chain_id,
                genesis_hash: local.genesis_hash,
                protocol_version: local.protocol_version,
                peers: vec![peer_info(LOCAL, 1), peer_info(PEER, 1)],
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
        self.topology.peers[1] = peer_info(PEER, port);
        self.listener = Some(listener);
        port
    }

    /// The fixture with the topology of the fixed envelope: only the peer's
    /// port differs from run to run, and the port is not signed or sent.
    fn fixed(label: &str) -> Self {
        let mut fixture = Self::new(label, TEST_CHAIN);
        fixture.topology.genesis_hash = FIXED_GENESIS_HASH.to_string();
        fixture.topology.protocol_version = 1;
        fixture
    }

    /// Starts the peer end. The result arrives on the channel within `LIMIT`.
    fn serve_one(&mut self) -> mpsc::Receiver<Result<String, String>> {
        self.serve(None)
    }

    /// A peer that reads the envelope and then stays silent until the
    /// returned sender is dropped.
    fn serve_silent(&mut self) -> (mpsc::Receiver<Result<String, String>>, mpsc::Sender<()>) {
        let (release, withhold) = mpsc::channel();
        (self.serve(Some(withhold)), release)
    }

    fn serve(
        &mut self,
        withhold: Option<mpsc::Receiver<()>>,
    ) -> mpsc::Receiver<Result<String, String>> {
        let listener = self.listener.take().expect("listener");
        let (done, result) = mpsc::channel();
        thread::spawn(move || {
            let _ = done.send(serve_one_envelope(listener, withhold, LIMIT));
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
        self.receive_from(line, resolved, None)
    }

    /// As `receive`; with `session_peer`, as if the line arrived on a
    /// validator session whose authenticated peer has that name.
    fn receive_from(
        &self,
        line: &str,
        resolved: Option<SendPathSettings>,
        session_peer: Option<&str>,
    ) -> (Result<(), String>, String, Option<Arc<ValidatorLoopInbox>>) {
        unregister_inbox(&self.data_dir);
        let inbox = resolved.map(|resolved| {
            let inbox = register_inbox(&self.data_dir, 1_000, 0).expect("inbox");
            inbox.send_path.set(resolved).expect("settings set once");
            resolved.announce();
            inbox
        });
        let mut local = status(NodeOptions {
            data_dir: self.data_dir.clone(),
        })
        .expect("status");
        local.node_id = PEER.to_string();
        let mut out = Vec::new();
        let result = handle_validator_loop_line(
            &mut out,
            &self.data_dir,
            &self.topology,
            &local,
            line,
            session_peer,
        );
        (result, String::from_utf8(out).expect("utf8 reply"), inbox)
    }

    fn unsigned_wire(&self, schema: &str, body: &str) -> String {
        let frame = self.frame(topic_for_schema(schema).expect("topic"), body);
        wire_line(&self.topology.topology_id, schema, &frame, "null", body)
    }

    /// Checks a sent signature against the frozen signed bytes and context,
    /// with the key from the registry file and the signature primitive, and
    /// returns the wire text of that `auth` object.
    fn independently_verified_auth(&self, sent: &ValidatorLoopEnvelope, signed: &str) -> String {
        let auth = sent.auth.as_ref().expect("the envelope is signed");
        let registry = read_transport_validator_registry(&self.data_dir).expect("registry");
        let record = transport_validator_registry_record(&registry, LOCAL).expect("record");
        assert_eq!(record.algorithm_id, "ML-DSA-65");
        let key = decode_transport_hex("key", &record.public_key_hex, None).expect("key hex");
        let signature = decode_transport_hex("sig", &auth.signature_hex, None).expect("sig hex");
        assert_eq!(signature.len(), 3309);
        assert!(ml_dsa_65_verify_with_context(
            &key,
            signed.as_bytes(),
            &signature,
            FIXED_SIGNING_CONTEXT
        ));
        let q = |text: &str| serde_json::to_string(text).expect("json string");
        format!(
            "{{\"schema\":\"postfiat-transport-auth-v1\",\"signer\":\"validator-0\",\
             \"algorithm_id\":\"ML-DSA-65\",\"public_key_hex\":{},\"signature_hex\":{}}}",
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
        self.workers_with_timeout(resolved, events, 5_000)
    }

    fn workers_with_timeout(
        &self,
        resolved: SendPathSettings,
        events: LoopEventLog,
        timeout_ms: u64,
    ) -> PeerWorkers {
        PeerWorkers::start(
            &self.data_dir,
            &self.topology,
            LOCAL,
            &[PEER.to_string()],
            timeout_ms,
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
            ..SendPathSettings::default()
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
            ..SendPathSettings::default()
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
    on.announce();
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
    // A chain that is not a test chain refuses before any lookup or flag read.
    assert!(!unsigned_tx_share_accepted(
        share,
        false,
        PUBLIC_CHAIN,
        unread
    ));
    let flag_unread = || -> bool { panic!("the flag must not be read") };
    assert!(!unsigned_tx_share_decision(
        share,
        false,
        PUBLIC_CHAIN,
        flag_unread,
        unread
    ));
    // A test chain where the switch was never on refuses without the lookup.
    assert!(!unsigned_tx_share_decision(
        share,
        false,
        TEST_CHAIN,
        || false,
        unread
    ));
    assert!(unsigned_tx_share_decision(
        share,
        false,
        TEST_CHAIN,
        || true,
        || Some(on)
    ));
    assert!(!unsigned_tx_share_decision(
        share,
        true,
        TEST_CHAIN,
        flag_unread,
        unread
    ));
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

    let mut fixture = Fixture::fixed("default");
    let body = FIXED_SHARE_BODY;
    let peer = fixture.serve_one();
    let mut options = SendOptions::default();
    let ack = fixture.send(body, &mut options).expect("send");
    let wire = peer
        .recv_timeout(LIMIT)
        .expect("peer answered")
        .expect("peer");
    assert!(options.timings.is_none());
    assert!(options.event_fields(PEER, true).is_none());

    // Independent baseline: the frame, the signed bytes and the context are
    // the literals captured from public main; the key comes from the
    // registry file and the signature is checked with the primitive.
    // Signing may be randomised, so the signature bytes are the only part of
    // the expected line taken from what was sent.
    let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
    assert_eq!(ack.message_id, FIXED_SHARE_MESSAGE_ID);
    let auth = fixture.independently_verified_auth(&sent, FIXED_SHARE_SIGNED_BYTES);
    assert_eq!(
        wire,
        fixed_wire_line(
            "postfiat-validator-loop-tx-share-v1",
            FIXED_SHARE_FRAME,
            &auth,
            body,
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
    assert_eq!(ack.message_id, FIXED_SHARE_MESSAGE_ID);

    // The same copy without its signature is refused.
    let unsigned = fixed_wire_line(
        "postfiat-validator-loop-tx-share-v1",
        FIXED_SHARE_FRAME,
        "null",
        body,
    );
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
    let mut fixture = Fixture::fixed("no-share");
    let mempool = fixture.one_transaction();
    let timeout = ValidatorLoopTimeoutBody {
        votes: Vec::new(),
        certificate: None,
    };
    let timeout_json = FIXED_TIMEOUT_BODY;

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
        Ok(PeerJob::Share(entries, _)) => {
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
    stop_bounded(workers);
    let wire = wire.expect("peer");
    let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
    let auth = fixture.independently_verified_auth(&sent, FIXED_TIMEOUT_SIGNED_BYTES);
    assert_eq!(
        wire,
        fixed_wire_line(
            "postfiat-validator-loop-timeout-v1",
            FIXED_TIMEOUT_FRAME,
            &auth,
            timeout_json,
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
    stop_bounded(workers);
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
    stop_bounded(workers);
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
    // The peer's port is held by a socket that is bound and never listens,
    // until the workers have stopped: every connection to it is refused and
    // no other test can be given the port in the meantime.
    fixture.listener = None;
    let held =
        socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).expect("socket");
    held.bind(&std::net::SocketAddr::from(([127, 0, 0, 1], 0)).into())
        .expect("bind without listening");
    let port = held
        .local_addr()
        .expect("address")
        .as_socket()
        .expect("inet address")
        .port();
    fixture.topology.peers[1] = peer_info(PEER, port);
    let (path, events) = fixture.events_file("failed");
    let workers = fixture.workers(settings(Some("1"), None, None, TEST_CHAIN), events);
    workers.share_all(&mempool);
    let events = wait_for_event(&path, SEND_TIMINGS_EVENT);
    stop_bounded(workers);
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
    drop(held);
}

#[test]
fn withheld_answer_fails_the_send_within_its_timeout_and_writes_one_timer_event() {
    let mut fixture = Fixture::new("withheld", TEST_CHAIN);
    let mempool = fixture.one_transaction();
    let tx_ids = mempool_tx_ids(&mempool);
    let (path, events) = fixture.events_file("withheld");
    let (peer, release) = fixture.serve_silent();
    let started = Instant::now();
    let workers =
        fixture.workers_with_timeout(settings(Some("1"), None, None, TEST_CHAIN), events, 300);
    workers.share_all(&mempool);
    let events = wait_for_event(&path, SEND_TIMINGS_EVENT);
    assert!(started.elapsed() < LIMIT, "the send did not end in time");
    assert_eq!(wait_for_event(&path, "peer_send_failed").len(), 1);
    stop_bounded(workers);
    // The peer held the connection, silent, until now.
    drop(release);
    let wire = peer
        .recv_timeout(LIMIT)
        .expect("peer finished")
        .expect("peer read the envelope");
    let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events_named(&path, SEND_TIMINGS_EVENT).len(), 1);
    let event = &events[0];
    assert_eq!(event["ok"], false);
    assert_eq!(event["to"], PEER);
    assert_eq!(event["tx_ids"], serde_json::json!(tx_ids));
    assert_eq!(event["message_id"], sent.frame.message_id);
    let timings = &event["send_timings_ms"];
    for name in ["sign_ms", "connect_ms", "write_ms"] {
        assert!(timings[name].as_f64().expect("ms") > 0.0, "{name}");
    }
    // The wait for the answer lasted about the 300 ms timeout, not the limit.
    let answer_ms = timings["answer_ms"].as_f64().expect("ms");
    assert!((200.0..10_000.0).contains(&answer_ms), "{answer_ms}");
}

/// A chain whose validators have registered SLH-DSA link keys, so the send
/// goes through the production link-key lookup and its timing hook.
#[cfg(all(unix, feature = "new-devnet-accounts"))]
mod registered_link_key {
    use super::*;
    use std::os::unix::fs::OpenOptionsExt;

    /// An unoptimised SLH-DSA signature takes seconds before the dial.
    const SLOW_LIMIT: Duration = Duration::from_secs(180);

    mod registrations {
        include!("../../../types/test_support/validator_registrations.rs");
    }

    fn write_key(
        path: &Path,
        node_id: &str,
        key: &postfiat_crypto_provider::signature::SignatureKeyPair,
    ) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .expect("key file");
        serde_json::to_writer(
            file,
            &ValidatorKeyFile {
                validators: vec![ValidatorKeyRecord {
                    node_id: node_id.to_string(),
                    algorithm_id: key.scheme.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&key.public_key),
                    private_key_hex: bytes_to_hex(&key.private_key),
                }],
            },
        )
        .expect("write key");
    }

    #[test]
    fn production_key_lookup_is_timed_for_a_registered_link_key() {
        use postfiat_types::root_accounts;
        let root = tempfile::tempdir().expect("temp dir");
        let mut genesis = postfiat_types::Genesis::new_with_validator_count("perf-rig-link-key", 2);
        genesis.root_account_hash = Some(root_accounts::ChainHash::Sha3_384);
        let (_, members) = registrations::register(&mut genesis).expect("register");
        let genesis_file = root.path().join("genesis.json");
        std::fs::write(&genesis_file, serde_json::to_vec(&genesis).expect("json"))
            .expect("genesis file");
        let faucet = root.path().join("faucet-public.json");
        let public = postfiat_crypto_provider::signature::keygen(root_accounts::ROOT)
            .expect("faucet key")
            .public_key;
        std::fs::write(
            &faucet,
            serde_json::json!({"public_key_hex": bytes_to_hex(&public)}).to_string(),
        )
        .expect("faucet file");
        for (i, (active, _, link)) in members.iter().enumerate() {
            let node_id = format!("validator-{i}");
            let data_dir = root.path().join(&node_id);
            postfiat_node::init_chain_from_genesis_file(
                postfiat_node::InitFromGenesisFileOptions {
                    data_dir: data_dir.clone(),
                    node_id: node_id.clone(),
                    genesis_file: genesis_file.clone(),
                },
                postfiat_node::GenesisFaucetKeyTarget::PublicAccountFile(faucet.clone()),
            )
            .expect("init chain");
            write_key(&data_dir.join(VALIDATOR_KEYS_FILE), &node_id, active);
            write_key(&data_dir.join("validator_link_keys.json"), &node_id, link);
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("address").port();
        let topology = NetworkTopology {
            topology_id: "send-path-link-key-topology".to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            peers: vec![peer_info(LOCAL, 1), peer_info(PEER, port)],
        };
        let (done, peer) = mpsc::channel();
        thread::spawn(move || {
            let _ = done.send(serve_one_envelope(listener, None, SLOW_LIMIT));
        });
        let timed = settings(Some("1"), None, None, &topology.chain_id);
        let mut options =
            SendOptions::for_message(timed, VALIDATOR_LOOP_TX_SHARE_SCHEMA, Some(Vec::new()));
        send_validator_loop_message(
            &root.path().join(LOCAL),
            &topology,
            LOCAL,
            PEER,
            VALIDATOR_LOOP_TX_SHARE_SCHEMA,
            FIXED_SHARE_BODY,
            5_000,
            &AtomicBool::new(false),
            &mut options,
        )
        .expect("send");
        let wire = peer
            .recv_timeout(SLOW_LIMIT)
            .expect("peer answered")
            .expect("peer");
        let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
        let auth = sent.auth.as_ref().expect("signed");
        assert_eq!(
            auth.algorithm_id,
            postfiat_types::validator_profile::EMERGENCY.algorithm_id()
        );
        assert_eq!(auth.signature_hex.len(), 2 * 29_792);
        // The receiving validator accepts the signature with its own store.
        validate_transport_envelope_auth(
            Some(auth),
            &root.path().join(PEER),
            &topology,
            &sent.frame,
        )
        .expect("the link signature verifies");
        // Both durations come from the production signing call: the store
        // read of the lookup, and the SLH-DSA signature.
        let timings = options.timings.expect("timings");
        assert!(timings.key_lookup_ms > 0.0, "{timings:?}");
        assert!(timings.sign_ms > 0.0, "{timings:?}");
        assert!(timings.connect_ms > 0.0 && timings.write_ms > 0.0 && timings.answer_ms > 0.0);
    }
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

// ---------------------------------------------------------------------------
// The two settings for real networks (docs/specs/tx-share-over-session-v1.md):
// `POSTFIAT_VALIDATOR_TX_SHARE=session` and
// `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session`. The tests that need a
// validator session are in `validator_loop_session_share_tests.rs`.
// ---------------------------------------------------------------------------

fn network_settings(tx_share: Option<&str>, accept: Option<&str>) -> SendPathSettings {
    SendPathSettings::default().with_network_settings(tx_share, accept)
}

/// A receiver that takes session copies and does not send them.
fn accepting() -> SendPathSettings {
    network_settings(None, Some("session"))
}

#[test]
fn network_settings_are_on_only_for_their_exact_values() {
    for (value, on) in [
        (None, false),
        (Some("session"), true),
        (Some(" session\n"), true),
        (Some("Session"), false),
        (Some("sessions"), false),
        (Some("signed"), false),
        (Some("one-shot"), false),
        (Some("1"), false),
        (Some(""), false),
    ] {
        // The send setting: on means sending and accepting.
        let send = network_settings(value, None);
        assert_eq!(
            (send.tx_share_session, send.tx_share_accept),
            (on, on),
            "{value:?}"
        );
        // The accept setting: on means accepting, and never sending.
        let accept = network_settings(None, value);
        assert_eq!(
            (accept.tx_share_session, accept.tx_share_accept),
            (false, on),
            "{value:?}"
        );
    }
    // Unset, or set to something else, a validator runs with the settings of
    // a build that does not know these two names.
    assert_eq!(network_settings(None, None), SendPathSettings::default());
    assert_eq!(
        network_settings(Some("SESSION"), Some("yes")),
        SendPathSettings::default()
    );
    assert_eq!(SendPathSettings::default().session_setting(), None);
    assert_eq!(
        accepting().session_setting().as_deref(),
        Some("POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session")
    );
    assert_eq!(
        network_settings(Some("session"), None)
            .session_setting()
            .as_deref(),
        Some("POSTFIAT_VALIDATOR_TX_SHARE=session")
    );
    // They are for real networks: a chain id that is not a test name does
    // not switch them off, and they leave the other settings alone.
    let public = settings(Some("1"), Some("1"), Some("1"), PUBLIC_CHAIN)
        .with_network_settings(Some("session"), None);
    assert_eq!(
        public,
        SendPathSettings {
            timers: true,
            no_tx_share: false,
            unsigned_tx_share: false,
            tx_share_session: true,
            tx_share_accept: true,
        }
    );
    // Neither setting takes the signature off a copy sent the signed way.
    let options = SendOptions::for_message(public, VALIDATOR_LOOP_TX_SHARE_SCHEMA, None);
    assert!(!options.skip_signature);
    assert_eq!(options.path, SharePath::Signed);
}

/// Every line of the table on `SessionShareState`, one assertion each.
#[test]
fn the_fallback_state_machine_follows_its_table() {
    use ShareOutcome::{Answered, NoAnswer, NotTaken};
    use SharePeerState::{Session, Signed};
    let recheck = Duration::from_secs(600);
    assert_eq!(SESSION_SHARE_RECHECK, recheck);
    assert_eq!(SESSION_SHARE_NOT_TAKEN_LIMIT, 2);
    let t0 = Instant::now();
    let after = |start: SharePeerState, outcome| {
        let mut state = SessionShareState::in_state(start);
        let judged = state.record(outcome, t0);
        (state.state(), judged)
    };
    let until = t0 + recheck;
    // Session(0)
    assert_eq!(
        after(Session { closes: 0 }, Answered),
        (Session { closes: 0 }, false)
    );
    assert_eq!(
        after(Session { closes: 0 }, NoAnswer),
        (Session { closes: 0 }, false)
    );
    assert_eq!(
        after(Session { closes: 0 }, NotTaken),
        (Session { closes: 1 }, false)
    );
    // Session(1)
    assert_eq!(
        after(Session { closes: 1 }, Answered),
        (Session { closes: 0 }, false)
    );
    assert_eq!(
        after(Session { closes: 1 }, NoAnswer),
        (Session { closes: 0 }, false)
    );
    assert_eq!(
        after(Session { closes: 1 }, NotTaken),
        (Signed { until }, true)
    );
    // Signed: the result of a signed copy does not move the state.
    for outcome in [Answered, NoAnswer, NotTaken] {
        assert_eq!(after(Signed { until }, outcome), (Signed { until }, false));
    }
    // Signed: the next copy before and at the recheck time.
    let mut state = SessionShareState::in_state(Signed { until });
    assert_eq!(state.route(t0), SharePath::SignedFallback);
    assert_eq!(
        state.route(until - Duration::from_millis(1)),
        SharePath::SignedFallback
    );
    assert_eq!(state.state(), Signed { until });
    assert_eq!(state.route(until), SharePath::Session);
    assert_eq!(state.state(), Session { closes: 0 });
    // A process that starts again knows nothing of its peers.
    assert_eq!(SessionShareState::default().state(), Session { closes: 0 });
    assert_eq!(SessionShareState::default().route(t0), SharePath::Session);

    // An interrupted sequence: a close, then a peer that cannot be reached,
    // then a close. Not two in a row, so the peer is not judged old.
    let mut state = SessionShareState::default();
    assert!(!state.record(NotTaken, t0));
    assert!(!state.record(NoAnswer, t0));
    assert!(!state.record(NotTaken, t0));
    assert_eq!(state.state(), Session { closes: 1 });
    assert_eq!(state.route(t0), SharePath::Session);
    // Recovery: judged old, the time passes, the peer answers on a session.
    assert!(state.record(NotTaken, t0));
    assert_eq!(state.route(t0), SharePath::SignedFallback);
    assert_eq!(state.route(until), SharePath::Session);
    assert!(!state.record(Answered, until));
    assert_eq!(state.state(), Session { closes: 0 });
    // Still old at the recheck: one close is not enough again, two are.
    let mut state = SessionShareState::in_state(Signed { until });
    assert_eq!(state.route(until), SharePath::Session);
    assert!(!state.record(NotTaken, until));
    assert!(state.record(NotTaken, until));
    assert_eq!(
        state.state(),
        Signed {
            until: until + recheck
        }
    );

    // What each failure of a session copy means for the state and for the
    // copy: which are tried again, which end it.
    let text = String::new;
    for (error, outcome, transient) in [
        (SessionSendError::Unreachable(text()), NoAnswer, true),
        (SessionSendError::Failed(text()), NoAnswer, true),
        (SessionSendError::NotTaken(text()), NotTaken, true),
        (SessionSendError::Busy(text()), Answered, true),
        (SessionSendError::Refused(text()), Answered, false),
        (SessionSendError::Protocol(text()), Answered, false),
    ] {
        assert_eq!(
            (error.outcome(), error.transient()),
            (outcome, transient),
            "{error:?}"
        );
    }
}

/// A sealed answer to a session copy: an ack for this copy, a refusal that
/// ends the copy, a busy store that does not, and everything else, which is
/// a protocol error.
#[test]
fn answers_to_a_session_copy_are_an_ack_a_refusal_or_a_protocol_error() {
    let ack = |from: &str, to: &str, message_id: &str| {
        serde_json::to_string(&ValidatorLoopAck {
            schema: VALIDATOR_LOOP_ACK_SCHEMA.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            message_id: message_id.to_string(),
            ..ValidatorLoopAck::default()
        })
        .expect("ack")
    };
    let answer = |line: &str| session_copy_answer(line, PEER, LOCAL, "m1");
    assert!(answer(&ack(PEER, LOCAL, "m1")).is_ok());
    let refusal = |error: &str| {
        serde_json::json!({
            "schema": "postfiat-transport-validator-serve-rejection-v1", "error": error,
        })
        .to_string()
    };
    assert!(matches!(
        answer(&refusal("validator loop is not running on this validator")),
        Err(SessionSendError::Refused(_))
    ));
    assert!(matches!(
        answer(&refusal("storage_writer_busy: try again")),
        Err(SessionSendError::Busy(_))
    ));
    // A busy refusal so long that the text kept for the log is cut before
    // its reason: the reason is read from the refusal's own field.
    let long_busy = serde_json::json!({
        "schema": "postfiat-transport-validator-serve-rejection-v1",
        "node_id": "v".repeat(4 * TRANSPORT_DETAIL_BYTES),
        "error": format!("{}storage_writer_busy: try again", " ".repeat(TRANSPORT_DETAIL_BYTES)),
    })
    .to_string();
    match answer(&long_busy) {
        Err(SessionSendError::Busy(message)) => {
            assert!(
                !message.contains("storage_writer_busy"),
                "the kept text was not cut"
            );
        }
        other => panic!("a long busy refusal was read as {other:?}"),
    }
    // The word in another field does not make a refusal a busy one.
    let named_busy = serde_json::json!({
        "schema": "postfiat-transport-validator-serve-rejection-v1",
        "node_id": "storage_writer_busy",
        "error": "validator loop is not running on this validator",
    })
    .to_string();
    assert!(matches!(
        answer(&named_busy),
        Err(SessionSendError::Refused(_))
    ));
    for malformed in [
        ack(PEER, LOCAL, "another-message"),
        ack("validator-2", LOCAL, "m1"),
        ack(PEER, "validator-2", "m1"),
        r#"{"schema":"something-else"}"#.to_string(),
        "not json".to_string(),
        String::new(),
    ] {
        assert!(
            matches!(answer(&malformed), Err(SessionSendError::Protocol(_))),
            "{malformed}"
        );
    }
}

#[test]
fn a_session_copy_needs_no_signature_and_must_name_the_session_peer() {
    let share = VALIDATOR_LOOP_TX_SHARE_SCHEMA;
    let fixture = Fixture::new("session-copy", PUBLIC_CHAIN);
    let body = fixture.share_body();
    let wire = fixture.unsigned_wire(share, &body);
    // A receiver with every setting unset does not take a copy on a
    // session. (Its listener closes the connection before this handler, as
    // the program before the setting did; the handler refuses as well.)
    let (result, reply, inbox) =
        fixture.receive_from(&wire, Some(SendPathSettings::default()), Some(LOCAL));
    assert_eq!(
        result.expect_err("accept unset"),
        "this validator does not take transaction copies on a session"
    );
    assert!(reply.is_empty());
    assert!(inbox
        .expect("inbox")
        .shared_entries
        .lock()
        .expect("inbox")
        .is_empty());
    // Sending on sessions implies accepting; the accept setting alone does
    // not send.
    assert!(accepting().tx_share_accept && !accepting().tx_share_session);
    assert!(!SendPathSettings::default().tx_share_accept);
    let off = Some(accepting());

    // Outside a session the unsigned copy is refused, as today.
    assert_eq!(
        fixture.receive(&wire, off).0.expect_err("no session"),
        MISSING_AUTH
    );
    // On the sender's own session it is accepted and queued under the
    // sender's name, by an accept-only receiver: one that takes session
    // copies and does not send them.
    let (result, reply, inbox) = fixture.receive_from(&wire, off, Some(LOCAL));
    result.expect("session copy accepted");
    let ack: ValidatorLoopAck = serde_json::from_str(&reply).expect("ack");
    assert_eq!((ack.admitted, ack.refused), (1, 0));
    let inbox = inbox.expect("inbox");
    assert_eq!(inbox.shared_entries.lock().expect("inbox")[LOCAL].len(), 1);

    // On another validator's session the same copy is refused: a validator
    // cannot send a copy under another validator's name.
    let (result, reply, inbox) = fixture.receive_from(&wire, off, Some("validator-2"));
    assert_eq!(
        result.expect_err("another validator's session"),
        "validator loop tx share sender is not the session peer"
    );
    assert!(reply.is_empty());
    assert!(inbox
        .expect("inbox")
        .shared_entries
        .lock()
        .expect("inbox")
        .is_empty());

    // A copy that also carries a signature is refused on a session, even a
    // valid one: a session request is not checked against a signature.
    let mut signed: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("envelope");
    signed.auth = Some(
        sign_transport_envelope_auth(&fixture.data_dir, &fixture.topology, LOCAL, &signed.frame)
            .expect("sign"),
    );
    let signed = serde_json::to_string(&signed).expect("json");
    fixture
        .receive(&signed, off)
        .0
        .expect("signed copy accepted outside a session");
    assert_eq!(
        fixture
            .receive_from(&signed, off, Some(LOCAL))
            .0
            .expect_err("signed copy on a session"),
        "request differs from authenticated validator session"
    );

    // A timeout message keeps its signature: unsigned, it is refused on a
    // session as it is outside one.
    let timeout_body = serde_json::to_string(&ValidatorLoopTimeoutBody {
        votes: Vec::new(),
        certificate: None,
    })
    .expect("timeout body");
    let timeout = fixture.unsigned_wire(VALIDATOR_LOOP_TIMEOUT_SCHEMA, &timeout_body);
    assert_eq!(
        fixture
            .receive_from(&timeout, off, Some(LOCAL))
            .0
            .expect_err("timeout on a session"),
        "only a transaction copy travels on a validator session"
    );
    assert!(session_carries(share));
    assert!(!session_carries(VALIDATOR_LOOP_TIMEOUT_SCHEMA));
    assert!(!session_carries(PULL_SCHEMA));

    // The checks made before the sender is authenticated still apply on a
    // session: a body that does not match its frame is refused.
    let mut altered: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("envelope");
    altered.body_json = r#"{"entries":{"pending":[]}}"#.to_string();
    let altered = serde_json::to_string(&altered).expect("json");
    assert_eq!(
        fixture
            .receive_from(&altered, off, Some(LOCAL))
            .0
            .expect_err("altered body"),
        "validator loop envelope payload does not match its frame"
    );
}

#[test]
fn workers_with_both_settings_unset_send_the_frozen_signed_envelope() {
    let mut fixture = Fixture::fixed("workers-default");
    let (path, events) = fixture.events_file("default");
    let peer = fixture.serve_one();
    let workers = fixture.workers(network_settings(Some("signed"), Some("0")), events);
    workers.send(
        PEER,
        PeerJob::Share(fixture_empty_mempool(), Instant::now()),
    );
    let wire = peer
        .recv_timeout(LIMIT)
        .expect("peer answered")
        .expect("peer");
    stop_bounded(workers);
    // The line on the wire is the one frozen from public main: same frame,
    // same signed bytes, a link signature that verifies, nothing added.
    let sent: ValidatorLoopEnvelope = serde_json::from_str(&wire).expect("sent envelope");
    let auth = fixture.independently_verified_auth(&sent, FIXED_SHARE_SIGNED_BYTES);
    assert_eq!(
        wire,
        fixed_wire_line(
            "postfiat-validator-loop-tx-share-v1",
            FIXED_SHARE_FRAME,
            &auth,
            FIXED_SHARE_BODY,
        )
    );
    assert_eq!(share_signatures(&fixture.data_dir), 1);
    for event in [
        "tx_share_session_unsupported",
        "tx_share_protocol_error",
        SEND_TIMINGS_EVENT,
        "peer_send_failed",
    ] {
        assert!(events_named(&path, event).is_empty(), "{event}");
    }
}

fn fixture_empty_mempool() -> postfiat_types::MempoolState {
    postfiat_types::MempoolState::empty()
}

/// The fallback gate is one for the process: tests that take turns at it
/// run one at a time.
static GATE_TESTS: Mutex<()> = Mutex::new(());

/// Several copies wait at the gate. Some reach their deadline about when the
/// gate is freed and leave without the turn. Every copy that still has time
/// gets its turn at once; none sleeps on beside a free gate.
#[test]
fn a_freed_gate_reaches_every_waiter_that_still_has_time() {
    let _alone = GATE_TESTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let turn = FallbackTurn::take(None).expect("a free gate");
    let start = Instant::now();
    let release_at = Duration::from_millis(400);
    let long = Duration::from_secs(60);
    // Deadlines just before, at and just after the release, and long ones.
    let deadlines = [380, 390, 395, 400, 400, 405, 410, 420]
        .map(Duration::from_millis)
        .into_iter()
        .chain([long; 6])
        .collect::<Vec<_>>();
    let waiters = deadlines
        .iter()
        .map(|deadline| {
            let deadline = start + *deadline;
            thread::spawn(move || {
                let got = FallbackTurn::take(Some(deadline)).map(|turn| {
                    // Hold the turn as long as a short signature.
                    thread::sleep(Duration::from_millis(20));
                    drop(turn);
                });
                (got.is_ok(), start.elapsed(), Instant::now() >= deadline)
            })
        })
        .collect::<Vec<_>>();
    thread::sleep(release_at.saturating_sub(start.elapsed()));
    drop(turn);
    let results = waiters
        .into_iter()
        .map(|waiter| waiter.join().expect("waiter"))
        .collect::<Vec<_>>();
    for ((got, finished, _), deadline) in results.iter().zip(&deadlines) {
        if *deadline == long {
            assert!(*got, "a waiter with time left did not get the turn");
            // Six turns of 20 ms after the release, with a wide margin: far
            // less than the 60 s such a waiter would sleep if it were not
            // woken.
            assert!(
                *finished < release_at + Duration::from_secs(5),
                "a waiter with time left slept {finished:?} beside a free gate"
            );
        } else if !*got {
            assert!(*finished < Duration::from_secs(5), "{finished:?}");
        }
    }
    // The gate is free at the end.
    assert!(FallbackTurn::take(Some(Instant::now() + Duration::from_secs(5))).is_ok());
}

#[test]
fn a_copy_with_a_deadline_gives_each_step_what_is_left_of_it() {
    let _alone = GATE_TESTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // No deadline: every step gets the timeout it got before.
    let mut options = SendOptions::default();
    assert_eq!(options.step_timeout_ms(5_000), Ok(5_000));
    // A deadline: no step gets more than what is left, and none starts
    // once it has passed.
    options.deadline = Some(Instant::now() + Duration::from_millis(300));
    let left = options.step_timeout_ms(5_000).expect("time left");
    assert!((1..=300).contains(&left), "{left}");
    assert_eq!(options.step_timeout_ms(100), Ok(100));
    options.deadline = Some(Instant::now());
    assert_eq!(
        options.step_timeout_ms(5_000),
        Err("the copy's deadline passed".to_string())
    );

    // Signing is refused when a deadline check sees the deadline passed.
    // Four checks, in the order a copy meets them.
    let dir = PathBuf::from("/nonexistent/fallback-gate-deadline");
    let never = || -> Result<(), String> { panic!("the signing call was made") };
    let fallback = |deadline: Instant| {
        let mut options = SendOptions::default().on_path(SharePath::SignedFallback);
        options.deadline = Some(deadline);
        options
    };

    // 1. While the copy waits for its turn: it stops waiting at the
    //    deadline.
    let turn = FallbackTurn::take(None).expect("a free gate");
    let started = Instant::now();
    let mut waited_out = fallback(Instant::now() + Duration::from_millis(200));
    assert_eq!(
        waited_out.sign_copy(&dir, never),
        Err("the copy's deadline passed while it waited to be signed".to_string())
    );
    assert!(started.elapsed() >= Duration::from_millis(200));
    // The wait is reported although the copy was never signed.
    assert!(
        waited_out.gate_wait >= Duration::from_millis(200),
        "{:?}",
        waited_out.gate_wait
    );
    assert!(waited_out
        .event_fields(PEER, false)
        .is_none_or(|event| event["gate_wait_ms"].as_f64() >= Some(200.0)));
    drop(turn);

    // 2. At the moment the turn would be granted: the gate is free and the
    //    deadline has passed, so no turn is given.
    assert_eq!(
        fallback(Instant::now()).sign_copy(&dir, never),
        Err("the copy's deadline passed while it waited to be signed".to_string())
    );
    assert!(
        FallbackTurn::take(Some(Instant::now() + Duration::from_secs(30))).is_ok(),
        "the refused copy kept the gate"
    );

    // 3. Immediately before the signature: the turn was granted in time,
    //    the deadline passed before the signature would start.
    TEST_PAUSE_BEFORE_SIGNATURE.with(|pause| pause.set(Duration::from_millis(300)));
    let late = fallback(Instant::now() + Duration::from_millis(100)).sign_copy(&dir, never);
    TEST_PAUSE_BEFORE_SIGNATURE.with(|pause| pause.set(Duration::ZERO));
    assert_eq!(
        late,
        Err("the copy's deadline passed before its signature".to_string())
    );
    assert_eq!(share_signatures(&dir), 0, "a signature was counted");
    // The gate is free again after each refusal.

    // 4. After the key lookup, on the line before the signing call: the
    //    production signing code is entered in time, the lookup outlasts
    //    the deadline, and the signature is not made.
    let fixture = Fixture::new("deadline-after-lookup", PUBLIC_CHAIN);
    let frame = fixture.frame(VALIDATOR_LOOP_TX_SHARE_TOPIC, FIXED_SHARE_BODY);
    let production = || {
        sign_transport_envelope_auth(&fixture.data_dir, &fixture.topology, LOCAL, &frame)
            .map(|auth| auth.signature_hex.len())
    };
    TEST_PAUSE_AFTER_KEY_LOOKUP.with(|pause| pause.set(Duration::from_millis(400)));
    let late = fallback(Instant::now() + Duration::from_millis(150)).sign_copy(&dir, production);
    TEST_PAUSE_AFTER_KEY_LOOKUP.with(|pause| pause.set(Duration::ZERO));
    assert_eq!(
        late,
        Err("the copy's deadline passed after the key lookup, before its signature".to_string())
    );
    // In time, the same call signs; and a message with no deadline is never
    // stopped there, however long its lookup took.
    // The signature refused at the last check was not counted as made.
    assert_eq!(share_signatures(&dir), 0);
    assert!(fallback(Instant::now() + Duration::from_secs(60))
        .sign_copy(&dir, production)
        .is_ok_and(|hex| hex > 0));
    assert_eq!(share_signatures(&dir), 1);
    TEST_PAUSE_AFTER_KEY_LOOKUP.with(|pause| pause.set(Duration::from_millis(50)));
    let undated = SendOptions::default().sign_copy(&dir, production);
    TEST_PAUSE_AFTER_KEY_LOOKUP.with(|pause| pause.set(Duration::ZERO));
    assert!(undated.is_ok());
    assert_eq!(share_signatures(&dir), 2);
    assert_eq!(signature_may_start(), Ok(()));

    // A signing call that panics leaves no deadline behind on its thread:
    // the next signature there, of any message, is not refused for it.
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut options = fallback(Instant::now() + Duration::from_millis(1));
        // Granted and entered in time; the deadline passes inside.
        options.deadline = Some(Instant::now() + Duration::from_millis(50));
        options.sign_copy(&dir, || -> Result<(), String> {
            thread::sleep(Duration::from_millis(100));
            assert!(signature_may_start().is_err(), "the deadline was not set");
            panic!("test: the signing call panics")
        })
    }));
    assert!(panicked.is_err());
    assert_eq!(signature_may_start(), Ok(()));
    assert!(production().is_ok(), "a later signature was refused");
    // Refused at the last check and then panicked: nothing was counted, as
    // made or as in progress. Nor is a signature outside a copy counted.
    assert_eq!(share_signatures(&dir), 2);
    assert_eq!(FALLBACK_IN_PROGRESS.load(Ordering::SeqCst), 0);
    // A signing call that passes the last check and then panics is counted
    // as made, and is no longer in progress afterwards.
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fallback(Instant::now() + Duration::from_secs(60)).sign_copy(
            &dir,
            || -> Result<(), String> {
                signature_may_start()?;
                assert_eq!(FALLBACK_IN_PROGRESS.load(Ordering::SeqCst), 1);
                panic!("test: the signing call panics after its last check")
            },
        )
    }));
    assert!(panicked.is_err());
    assert_eq!(share_signatures(&dir), 3);
    assert_eq!(FALLBACK_IN_PROGRESS.load(Ordering::SeqCst), 0);
    // The panic also gave the gate back.
    assert!(FallbackTurn::take(Some(Instant::now() + Duration::from_secs(5))).is_ok());
    // A scope inside a scope puts the outer deadline back.
    {
        let outer = Instant::now() - Duration::from_secs(1);
        let _outer = SignatureDeadlineScope::enter(Some(outer));
        {
            let _inner = SignatureDeadlineScope::enter(None);
            assert_eq!(signature_may_start(), Ok(()));
        }
        assert!(signature_may_start().is_err());
    }
    assert_eq!(signature_may_start(), Ok(()));

    // In time at every check, it signs, and the wait at the gate is
    // reported. The signing call is not interrupted when the deadline
    // passes during it.
    let mut signing = fallback(Instant::now() + Duration::from_millis(150));
    let signed = signing.sign_copy(&dir, || {
        signature_may_start()?;
        thread::sleep(Duration::from_millis(300));
        Ok(7)
    });
    assert_eq!(signed, Ok(7));
    assert_eq!(share_signatures(&dir), 4);
    assert_eq!(FALLBACK_IN_PROGRESS.load(Ordering::SeqCst), 0);
    assert!(signing.gate_wait < Duration::from_millis(150));
}

#[test]
fn the_timing_event_reports_queue_wait_gate_wait_and_total() {
    let mut fixture = Fixture::new("timing-total", PUBLIC_CHAIN);
    let mempool = fixture.one_transaction();
    let (path, events) = fixture.events_file("total");
    let peer = fixture.serve_one();
    let workers = fixture.workers(settings(Some("1"), None, None, PUBLIC_CHAIN), events);
    workers.share_all(&mempool);
    peer.recv_timeout(LIMIT)
        .expect("peer answered")
        .expect("peer");
    let sent = wait_for_event(&path, SEND_TIMINGS_EVENT);
    stop_bounded(workers);
    let event = &sent[0];
    assert_eq!(
        (&event["path"], &event["attempt"]),
        (&"signed".into(), &1.into())
    );
    // Default signed copies share the local signer queue, so the wait is measured, not zero.
    let gate_wait = event["gate_wait_ms"].as_f64().expect("gate wait");
    assert!(gate_wait >= 0.0);
    let queue_wait = event["queue_wait_ms"].as_f64().expect("queue wait");
    let total = event["total_ms"].as_f64().expect("total");
    let steps = event["send_timings_ms"]
        .as_object()
        .expect("steps")
        .values()
        .map(|ms| ms.as_f64().expect("ms"))
        .sum::<f64>();
    assert!(queue_wait >= 0.0);
    assert!(total >= queue_wait + steps, "{event}");
}

/// A copy on the session path does not wait for the pause left by earlier
/// failures past its own deadline, and is given up unsent once that
/// deadline has come. Signed messages of a validator with nothing set wait
/// out the pause as before.
#[test]
fn a_session_copy_does_not_outwait_its_deadline_behind_the_reconnect_pause() {
    const DEADLINE_MS: u64 = 300;
    let mut fixture = Fixture::new("copy-deadline-pause", PUBLIC_CHAIN);
    let mempool = fixture.one_transaction();
    // Nothing listens on the peer's port: every copy fails, and the pause
    // before the next one doubles until it is longer than a copy's deadline.
    drop(fixture.listener.take());
    let (path, events) = fixture.events_file("pause");
    let workers =
        fixture.workers_with_timeout(network_settings(Some("session"), None), events, DEADLINE_MS);
    let copies = 8;
    let started = Instant::now();
    for _ in 0..copies {
        workers.share_all(&mempool);
    }
    let given_up = "the copy's deadline passed before it was sent";
    let failed = || events_named(&path, "peer_send_failed");
    let deadline = Instant::now() + LIMIT;
    while failed().len() < copies && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let elapsed = started.elapsed();
    stop_bounded(workers);
    let failed = failed();
    assert_eq!(failed.len(), copies, "{failed:?}");
    assert!(
        failed.iter().any(|event| event["error"] == given_up),
        "no copy was given up at its deadline: {failed:?}"
    );
    // Each copy took at most its deadline, however long the pause had grown:
    // the eighth pause alone would be 12.8 s.
    assert!(
        elapsed < Duration::from_millis(copies as u64 * (DEADLINE_MS + 250)),
        "{copies} copies took {elapsed:?}"
    );
    // No link-key signature was made for any of them.
    assert_eq!(share_signatures(&fixture.data_dir), 0);
}

#[test]
fn default_tx_share_queues_all_24_peer_signatures() {
    let _alone = GATE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let start = std::sync::Barrier::new(24);
    let active = std::sync::atomic::AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..24 {
            scope.spawn(|| {
                start.wait();
                SendOptions::default()
                    .sign_copy(std::path::Path::new("default-share"), || {
                        assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0);
                        thread::sleep(Duration::from_millis(2));
                        active.fetch_sub(1, Ordering::SeqCst);
                        Ok(())
                    })
                    .unwrap();
            });
        }
    });
}
