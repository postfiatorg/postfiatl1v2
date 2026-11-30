use super::*;
use postfiat_crypto_provider::{
    hex_to_bytes, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context, MlDsa65KeyPair,
};
use std::net::{SocketAddr, TcpListener};
use std::thread;

struct KeySigner(MlDsa65KeyPair);

impl LinkSigner for KeySigner {
    fn sign_link(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        assert!(
            is_link_signing_message(message),
            "signer asked to sign a non-link message"
        );
        ml_dsa_65_sign_with_context(&self.0.private_key, message, LINK_SIGNATURE_CONTEXT)
            .map_err(|error| error.to_string())
    }
}

fn key(seed: u8) -> MlDsa65KeyPair {
    ml_dsa_65_keygen_from_seed(&[seed; 32])
}

fn domain() -> LinkDomain {
    LinkDomain {
        chain_id: "postfiat-link-test".to_string(),
        genesis_hash: "ab".repeat(32),
        protocol_version: 1,
    }
}

struct Node {
    id: String,
    signer: KeySigner,
    peers: BTreeMap<String, Vec<u8>>,
    domain: LinkDomain,
    limits: LinkSessionLimits,
}

impl Node {
    fn config(&self) -> LinkConfig<'_> {
        LinkConfig {
            domain: &self.domain,
            local_node_id: &self.id,
            signer: &self.signer,
            peer_keys: &self.peers,
            limits: self.limits,
            handshake_timeout: Duration::from_secs(5),
            max_clock_skew: DEFAULT_MAX_CLOCK_SKEW,
        }
    }
}

/// validator-0 and validator-1 that know each other's registered keys.
fn pair() -> (Node, Node) {
    let mut peers = BTreeMap::new();
    peers.insert("validator-0".to_string(), key(10).public_key);
    peers.insert("validator-1".to_string(), key(11).public_key);
    let node = |id: &str, seed: u8| Node {
        id: id.to_string(),
        signer: KeySigner(key(seed)),
        peers: peers.clone(),
        domain: domain(),
        limits: LinkSessionLimits::default(),
    };
    (node("validator-0", 10), node("validator-1", 11))
}

type ServerResult = Result<(String, String, Vec<u8>), LinkError>;

/// A listener that runs one responder handshake, then reads one line and
/// echoes it back. Returns the authenticated peer id, the session id, and
/// the line it read.
fn serve_once(
    responder: Node,
    guard: Arc<LinkResponderGuard>,
) -> (SocketAddr, thread::JoinHandle<ServerResult>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let handle = thread::spawn(move || {
        let (stream, peer) = listener.accept().expect("accept");
        let _permit = guard.admit(peer.ip(), true).expect("admitted");
        let mut session = respond(stream, &responder.config(), &guard, peer.ip())?;
        let line = session
            .read_line_bounded(1 << 20)
            .map_err(|error| LinkError::io("read", error))?
            .unwrap_or_default();
        session
            .write_all(&line)
            .and_then(|_| session.flush())
            .map_err(|error| LinkError::io("write", error))?;
        Ok((
            session.peer_node_id().to_string(),
            session.session_id_hex(),
            line,
        ))
    });
    (address, handle)
}

#[test]
fn ml_kem_768_matches_nist_acvp_vectors() {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/vectors/ml-kem-768-acvp.json"
    ))
    .expect("vector file");
    let vectors: serde_json::Value = serde_json::from_str(&raw).expect("vector json");
    let hex = |value: &serde_json::Value| hex_to_bytes(value.as_str().expect("hex")).expect("hex");
    let mut checked = 0;
    for test in vectors["keyGen"].as_array().expect("keyGen") {
        let (ek, dk) = ml_kem_768::KG::keygen_from_seed(
            hex(&test["d"]).try_into().expect("d"),
            hex(&test["z"]).try_into().expect("z"),
        );
        assert_eq!(
            ek.into_bytes().to_vec(),
            hex(&test["ek"]),
            "keyGen tcId {}",
            test["tcId"]
        );
        assert_eq!(
            dk.into_bytes().to_vec(),
            hex(&test["dk"]),
            "keyGen tcId {}",
            test["tcId"]
        );
        checked += 1;
    }
    for test in vectors["encapsulation"].as_array().expect("encapsulation") {
        let ek = ml_kem_768::EncapsKey::try_from_bytes(hex(&test["ek"]).try_into().expect("ek"))
            .expect("valid ek");
        let (shared, ciphertext) = ek.encaps_from_seed(&hex(&test["m"]).try_into().expect("m"));
        assert_eq!(
            ciphertext.into_bytes().to_vec(),
            hex(&test["c"]),
            "encap tcId {}",
            test["tcId"]
        );
        assert_eq!(
            shared.into_bytes().to_vec(),
            hex(&test["k"]),
            "encap tcId {}",
            test["tcId"]
        );
        checked += 1;
    }
    for test in vectors["decapsulation"].as_array().expect("decapsulation") {
        let dk = ml_kem_768::DecapsKey::try_from_bytes(hex(&test["dk"]).try_into().expect("dk"))
            .expect("valid dk");
        let ciphertext =
            ml_kem_768::CipherText::try_from_bytes(hex(&test["c"]).try_into().expect("c"))
                .expect("ciphertext");
        let shared = dk.try_decaps(&ciphertext).expect("decaps");
        // Includes "modify ciphertext" cases: implicit rejection must yield
        // exactly NIST's pseudo-random key.
        assert_eq!(
            shared.into_bytes().to_vec(),
            hex(&test["k"]),
            "decap tcId {}",
            test["tcId"]
        );
        checked += 1;
    }
    assert_eq!(checked, 30);
}

#[test]
fn handshake_completes_and_carries_lines_both_ways() {
    let (dialer, listener) = pair();
    let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, server) = serve_once(listener, Arc::clone(&guard));
    let stream = TcpStream::connect(address).expect("connect");
    let mut session = initiate(stream, &dialer.config(), "validator-1").expect("handshake");
    assert_eq!(session.peer_node_id(), "validator-1");
    let big = format!(
        "{{\"payload\":\"{}\"}}\n",
        "x".repeat(3 * MAX_RECORD_PLAINTEXT)
    );
    session.write_all(big.as_bytes()).expect("write");
    session.flush().expect("flush");
    let echoed = session
        .read_line_bounded(1 << 20)
        .expect("read")
        .expect("line");
    assert_eq!(echoed, big.as_bytes());
    let (peer, server_session_id, line) = server.join().expect("server").expect("server session");
    assert_eq!(peer, "validator-0");
    assert_eq!(line, big.as_bytes());
    assert_eq!(server_session_id, session.session_id_hex());
    assert_eq!(guard.stats.sessions.load(Ordering::Relaxed), 1);
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 1);
}

fn expect_refused_without_reply(address: SocketAddr, dialer: &Node, target: &str) -> LinkError {
    let stream = TcpStream::connect(address).expect("connect");
    let error = initiate(stream, &dialer.config(), target).expect_err("must be refused");
    // The listener sent no ResponderHello: it closed after reading the hello.
    assert_eq!(error.kind, LinkErrorKind::Io, "{error}");
    error
}

#[test]
fn a_node_outside_the_validator_set_is_refused_before_any_signature_check() {
    let (_, listener) = pair();
    let mut stranger = Node {
        id: "validator-9".to_string(),
        signer: KeySigner(key(99)),
        peers: listener.peers.clone(),
        domain: domain(),
        limits: LinkSessionLimits::default(),
    };
    stranger
        .peers
        .insert("validator-9".to_string(), key(99).public_key);
    let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, server) = serve_once(listener, Arc::clone(&guard));
    expect_refused_without_reply(address, &stranger, "validator-1");
    let error = server.join().expect("server").expect_err("server refused");
    assert!(
        error.message.contains("not in the active validator set"),
        "{error}"
    );
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 0);
    assert_eq!(guard.stats.refused_at_handshake.load(Ordering::Relaxed), 1);
}

#[test]
fn a_peer_claiming_a_validator_id_with_another_key_is_refused() {
    let (_, listener) = pair();
    let mut impostor = Node {
        id: "validator-0".to_string(),
        signer: KeySigner(key(77)),
        peers: listener.peers.clone(),
        domain: domain(),
        limits: LinkSessionLimits::default(),
    };
    impostor
        .peers
        .insert("validator-1".to_string(), key(11).public_key);
    let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, server) = serve_once(listener, Arc::clone(&guard));
    expect_refused_without_reply(address, &impostor, "validator-1");
    let error = server.join().expect("server").expect_err("server refused");
    assert!(
        error
            .message
            .contains("initiator signature does not verify"),
        "{error}"
    );
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 1);
    assert_eq!(guard.stats.sessions.load(Ordering::Relaxed), 0);
}

#[test]
fn a_listener_with_the_wrong_key_is_refused_by_the_dialer() {
    let (dialer, mut listener) = pair();
    listener.signer = KeySigner(key(55));
    let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, server) = serve_once(listener, guard);
    let stream = TcpStream::connect(address).expect("connect");
    let error = initiate(stream, &dialer.config(), "validator-1").expect_err("refused");
    assert_eq!(error.kind, LinkErrorKind::Refused);
    assert!(
        error
            .message
            .contains("responder signature does not verify"),
        "{error}"
    );
    assert!(server.join().expect("server").is_err());
}

#[test]
fn a_different_chain_is_refused() {
    let (mut dialer, listener) = pair();
    dialer.domain.genesis_hash = "cd".repeat(32);
    let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, server) = serve_once(listener, Arc::clone(&guard));
    expect_refused_without_reply(address, &dialer, "validator-1");
    let error = server.join().expect("server").expect_err("server refused");
    assert!(error.message.contains("different chain"), "{error}");
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 0);
}

/// Records everything written through it, so a test can replay it.
struct Recorder {
    inner: TcpStream,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Read for Recorder {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.inner.read(out)
    }
}

impl Write for Recorder {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(data)?;
        self.written
            .lock()
            .unwrap()
            .extend_from_slice(&data[..written]);
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl LinkTransport for Recorder {
    fn set_io_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.inner.set_io_timeout(timeout)
    }
}

/// Serves responder handshakes on one listener with one guard until
/// `count` connections were handled.
fn serve_many(
    responder: Node,
    guard: Arc<LinkResponderGuard>,
    count: usize,
) -> (
    SocketAddr,
    thread::JoinHandle<Vec<Result<String, LinkError>>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let handle = thread::spawn(move || {
        (0..count)
            .map(|_| {
                let (stream, peer) = listener.accept().expect("accept");
                let _permit = guard.admit(peer.ip(), true).expect("admitted");
                respond(stream, &responder.config(), &guard, peer.ip())
                    .map(|session| session.peer_node_id().to_string())
            })
            .collect()
    });
    (address, handle)
}

#[test]
fn a_recorded_handshake_replayed_is_refused() {
    let (dialer, listener) = pair();
    let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, server) = serve_many(listener, Arc::clone(&guard), 2);
    let written = Arc::new(Mutex::new(Vec::new()));
    let recorder = Recorder {
        inner: TcpStream::connect(address).expect("connect"),
        written: Arc::clone(&written),
    };
    let session = initiate(recorder, &dialer.config(), "validator-1").expect("real handshake");
    drop(session);
    let recorded = written.lock().unwrap().clone();
    assert!(recorded.starts_with(LINK_MAGIC));

    // Replay the dialer's whole side (hello and Finished) on a new connection.
    let mut replay = TcpStream::connect(address).expect("connect replay");
    replay
        .write_all(&recorded)
        .expect("send recorded handshake");
    replay
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut reply = Vec::new();
    let _ = replay.read_to_end(&mut reply);
    assert!(
        reply.is_empty(),
        "the listener must not answer a replayed hello"
    );
    let results = server.join().expect("server");
    assert_eq!(results[0].as_deref(), Ok("validator-0"));
    let error = results[1].as_ref().expect_err("replay refused");
    assert!(error.message.contains("replay"), "{error}");
    // Refused by the replay cache before a second signature check.
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 1);

    // A listener that has forgotten the hello (a restart) answers it, but
    // the replayed Finished cannot match its fresh key exchange.
    let (_, listener) = pair();
    let fresh_guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, server) = serve_many(listener, Arc::clone(&fresh_guard), 1);
    let mut replay = TcpStream::connect(address).expect("connect replay");
    replay
        .write_all(&recorded)
        .expect("send recorded handshake");
    let results = server.join().expect("server");
    let error = results[0]
        .as_ref()
        .expect_err("replay refused after restart");
    assert!(
        error.message.contains("Finished MAC does not verify"),
        "{error}"
    );
    assert_eq!(fresh_guard.stats.sessions.load(Ordering::Relaxed), 0);
}

/// Flips one byte of what the dialer writes, at `offset` counted from the
/// first byte after the handshake.
struct Tamper {
    inner: TcpStream,
    handshake_done: bool,
    after_handshake: usize,
    offset: usize,
}

impl Read for Tamper {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.inner.read(out)
    }
}

impl Write for Tamper {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if !self.handshake_done {
            return self.inner.write(data);
        }
        let mut data = data.to_vec();
        let start = self.after_handshake;
        if (start..start + data.len()).contains(&self.offset) {
            data[self.offset - start] ^= 0x01;
        }
        let written = self.inner.write(&data)?;
        self.after_handshake += written;
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl LinkTransport for Tamper {
    fn set_io_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.inner.set_io_timeout(timeout)
    }
}

#[test]
fn tampering_with_any_record_byte_fails_and_closes_the_session() {
    // Record layout: 4-byte length, then ciphertext, then the 16-byte tag.
    let line = b"{\"vote\":\"tamper test\"}\n";
    let record_len = RECORD_HEADER_BYTES + line.len() + 1 + RECORD_TAG_BYTES;
    for offset in [
        0,
        3,
        RECORD_HEADER_BYTES,
        RECORD_HEADER_BYTES + 5,
        record_len - 1,
    ] {
        let (dialer, listener) = pair();
        let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
        let (address, server) = serve_once(listener, guard);
        let tamper = Tamper {
            inner: TcpStream::connect(address).expect("connect"),
            handshake_done: false,
            after_handshake: 0,
            offset,
        };
        let mut session = initiate(tamper, &dialer.config(), "validator-1").expect("handshake");
        session.get_mut().handshake_done = true;
        session.write_all(line).expect("write");
        session.flush().expect("flush");
        // Closing our side lets a listener waiting for a longer (tampered)
        // record length see the end of stream.
        let _ = session.get_ref().inner.shutdown(std::net::Shutdown::Write);
        let error = server
            .join()
            .expect("server")
            .expect_err("tampered record refused");
        assert_eq!(error.kind, LinkErrorKind::Io, "offset {offset}: {error}");
        assert!(
            error.message.contains("record failed authentication")
                || error.message.contains("record length out of bounds")
                || error.message.contains("closed inside a record"),
            "offset {offset}: {error}"
        );
        // The listener dropped the connection: the dialer reads end of stream.
        assert!(matches!(session.read_line_bounded(1024), Ok(None) | Err(_)));
    }
}

#[test]
fn a_session_refuses_every_operation_after_a_failed_record() {
    let (dialer, listener) = pair();
    let listener_socket = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener_socket.local_addr().expect("address");
    let server = thread::spawn(move || {
        let (stream, peer) = listener_socket.accept().expect("accept");
        let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
        let mut session =
            respond(stream, &listener.config(), &guard, peer.ip()).expect("handshake");
        let first = session
            .read_line_bounded(1024)
            .expect_err("tampered record");
        let second = session.read_line_bounded(1024).expect_err("still refused");
        let write = session
            .write_all(b"x\n")
            .and_then(|_| session.flush())
            .err();
        (
            first.to_string(),
            second.to_string(),
            write.map(|error| error.to_string()),
        )
    });
    let tamper = Tamper {
        inner: TcpStream::connect(address).expect("connect"),
        handshake_done: false,
        after_handshake: 0,
        offset: RECORD_HEADER_BYTES + 1,
    };
    let mut session = initiate(tamper, &dialer.config(), "validator-1").expect("handshake");
    session.get_mut().handshake_done = true;
    session.write_all(b"{\"a\":1}\n{\"b\":2}\n").expect("write");
    session.flush().expect("flush");
    let (first, second, write) = server.join().expect("server");
    assert!(first.contains("record failed authentication"), "{first}");
    assert!(second.contains("session is closed"), "{second}");
    assert!(write.expect("write refused").contains("session is closed"));
}

#[test]
fn a_reordered_or_repeated_record_fails_authentication() {
    let (dialer, listener) = pair();
    let listener_socket = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener_socket.local_addr().expect("address");
    let server = thread::spawn(move || {
        let (stream, peer) = listener_socket.accept().expect("accept");
        let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
        let mut session =
            respond(stream, &listener.config(), &guard, peer.ip()).expect("handshake");
        let first = session
            .read_line_bounded(1024)
            .expect("first")
            .expect("line");
        let second = session.read_line_bounded(1024);
        (first, second.map_err(|error| error.to_string()))
    });
    let written = Arc::new(Mutex::new(Vec::new()));
    let recorder = Recorder {
        inner: TcpStream::connect(address).expect("connect"),
        written: Arc::clone(&written),
    };
    let mut session = initiate(recorder, &dialer.config(), "validator-1").expect("handshake");
    let handshake_len = written.lock().unwrap().len();
    session.write_all(b"{\"n\":1}\n").expect("write");
    session.flush().expect("flush");
    let record = written.lock().unwrap()[handshake_len..].to_vec();
    // Send the same record again, as an attacker on the path would.
    session
        .get_mut()
        .inner
        .write_all(&record)
        .expect("repeat record");
    let (first, second) = server.join().expect("server");
    assert_eq!(first, b"{\"n\":1}\n");
    assert!(second
        .expect_err("repeat refused")
        .contains("record failed authentication"));
}

#[test]
fn a_session_stops_at_its_record_limit() {
    let (mut dialer, listener) = pair();
    dialer.limits.max_records_per_direction = 2;
    let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
    let (address, _server) = serve_once(listener, guard);
    let stream = TcpStream::connect(address).expect("connect");
    let mut session = initiate(stream, &dialer.config(), "validator-1").expect("handshake");
    for _ in 0..2 {
        session.write_all(b"{}\n").expect("write");
        session.flush().expect("flush within limit");
    }
    session.write_all(b"{}\n").expect("buffered");
    let error = session.flush().expect_err("third record refused");
    assert!(
        error.to_string().contains("session limit reached"),
        "{error}"
    );
}

#[test]
fn a_plaintext_peer_is_detected() {
    let (dialer, _) = pair();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut first_line = [0u8; 8];
        stream.read_exact(&mut first_line).expect("read magic");
        stream
            .write_all(b"{\"schema\":\"rejection\"}\n")
            .expect("plaintext answer");
        first_line
    });
    let stream = TcpStream::connect(address).expect("connect");
    let error = initiate(stream, &dialer.config(), "validator-1").expect_err("fallback signal");
    assert_eq!(error.kind, LinkErrorKind::PeerSpokePlaintext);
    assert_eq!(&server.join().expect("server"), LINK_MAGIC);
}

#[test]
fn admission_caps_pending_connections_per_source_and_per_pool() {
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        max_pending_listed: 3,
        max_pending_unlisted: 4,
        max_pending_per_source: 2,
        ..LinkAdmissionLimits::default()
    });
    let stranger: IpAddr = "203.0.113.7".parse().unwrap();
    let held = (0..2)
        .map(|_| guard.admit(stranger, false).expect("under cap"))
        .collect::<Vec<_>>();
    assert!(guard.admit(stranger, false).is_none(), "per-source cap");
    let others = ["203.0.113.8", "203.0.113.9"]
        .iter()
        .map(|ip| {
            guard
                .admit(ip.parse().unwrap(), false)
                .expect("pool has room")
        })
        .collect::<Vec<_>>();
    assert!(
        guard
            .admit("203.0.113.10".parse().unwrap(), false)
            .is_none(),
        "unlisted pool full"
    );
    // Validators' own addresses have their own pool.
    let validator: IpAddr = "198.51.100.1".parse().unwrap();
    let listed = guard
        .admit(validator, true)
        .expect("listed pool is separate");
    drop(held);
    assert!(
        guard.admit(stranger, false).is_some(),
        "slots come back on drop"
    );
    drop((others, listed));
    assert_eq!(guard.stats.refused_at_admission.load(Ordering::Relaxed), 2);
}

#[test]
fn repeated_signature_failures_from_one_source_stop_its_verifications() {
    let (_, listener) = pair();
    let impostor = Node {
        id: "validator-0".to_string(),
        signer: KeySigner(key(66)),
        peers: listener.peers.clone(),
        domain: domain(),
        limits: LinkSessionLimits::default(),
    };
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        failure_burst: 2.0,
        failure_refill_per_second: 0.001,
        ..LinkAdmissionLimits::default()
    });
    let (address, server) = serve_many(listener, Arc::clone(&guard), 4);
    for _ in 0..4 {
        let stream = TcpStream::connect(address).expect("connect");
        assert!(initiate(stream, &impostor.config(), "validator-1").is_err());
    }
    let results = server.join().expect("server");
    assert!(results.iter().all(Result::is_err));
    // Two signatures checked, then the source is out of budget.
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 2);
    let last = results[3].as_ref().expect_err("throttled");
    assert_eq!(last.kind, LinkErrorKind::Throttled, "{last}");
}

#[test]
fn the_signer_accepts_only_link_message_shapes() {
    let hash = [7u8; HASH_BYTES];
    let mut initiator = LINK_INITIATOR_SIGN_PREFIX.to_vec();
    initiator.extend_from_slice(&hash);
    let mut responder = LINK_RESPONDER_SIGN_PREFIX.to_vec();
    responder.extend_from_slice(&hash);
    assert!(is_link_signing_message(&initiator));
    assert!(is_link_signing_message(&responder));
    assert!(!is_link_signing_message(&initiator[..initiator.len() - 1]));
    assert!(!is_link_signing_message(b"{\"block\":1}"));
    let mut other = b"postfiat-link/v1 something else\0".to_vec();
    other.extend_from_slice(&hash);
    assert!(!is_link_signing_message(&other));
}

#[test]
fn link_modes_parse_and_order() {
    assert_eq!(LinkMode::parse("Required").unwrap(), LinkMode::Required);
    assert!(LinkMode::parse("on").is_err());
    assert!(LinkMode::Off < LinkMode::Mixed && LinkMode::Mixed < LinkMode::Required);
}
