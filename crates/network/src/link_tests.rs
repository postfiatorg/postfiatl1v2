use super::*;
use postfiat_crypto_provider::{
    hex_to_bytes, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
    ml_dsa_65_sign_with_context_seed, MlDsa65KeyPair,
};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::AtomicU64 as TestAtomicU64;
use std::thread;

/// Signs hedged (random), as a real signer does.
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

/// Signs deterministically, for the known-answer test.
struct SeededSigner(MlDsa65KeyPair);

impl LinkSigner for SeededSigner {
    fn sign_link(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        ml_dsa_65_sign_with_context_seed(
            &self.0.private_key,
            message,
            LINK_SIGNATURE_CONTEXT,
            &[0x5a; 32],
        )
        .map_err(|error| error.to_string())
    }
}

/// A deterministic byte stream: SHA-256(seed || counter) blocks.
struct FixedRandom {
    seed: u8,
    counter: Mutex<u64>,
}

impl FixedRandom {
    fn new(seed: u8) -> Self {
        Self {
            seed,
            counter: Mutex::new(0),
        }
    }
}

impl LinkRandom for FixedRandom {
    fn fill(&self, out: &mut [u8]) -> Result<(), String> {
        let mut counter = self.counter.lock().unwrap();
        for chunk in out.chunks_mut(32) {
            let block = sha256(&[b"pflink1 test random", &[self.seed], &counter.to_be_bytes()]);
            chunk.copy_from_slice(&block[..chunk.len()]);
            *counter += 1;
        }
        Ok(())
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
    signer: Box<dyn LinkSigner>,
    peers: BTreeMap<String, Vec<u8>>,
    domain: LinkDomain,
    limits: LinkSessionLimits,
    random: Box<dyn LinkRandom>,
}

impl Node {
    fn config(&self) -> LinkConfig<'_> {
        LinkConfig {
            domain: &self.domain,
            local_node_id: &self.id,
            signer: &*self.signer,
            peer_keys: &self.peers,
            limits: self.limits,
            handshake_timeout: Duration::from_secs(5),
            random: &*self.random,
        }
    }
}

fn set_of(seeds: &[(&str, u8)]) -> BTreeMap<String, Vec<u8>> {
    seeds
        .iter()
        .map(|(id, seed)| (id.to_string(), key(*seed).public_key))
        .collect()
}

fn node(id: &str, seed: u8, peers: &BTreeMap<String, Vec<u8>>) -> Node {
    Node {
        id: id.to_string(),
        signer: Box::new(KeySigner(key(seed))),
        peers: peers.clone(),
        domain: domain(),
        limits: LinkSessionLimits::default(),
        random: Box::new(SystemRandom),
    }
}

/// validator-0 and validator-1 that know each other's registered keys.
fn pair() -> (Node, Node) {
    let peers = set_of(&[("validator-0", 10), ("validator-1", 11)]);
    (
        node("validator-0", 10, &peers),
        node("validator-1", 11, &peers),
    )
}

fn guard() -> Arc<LinkResponderGuard> {
    LinkResponderGuard::new(LinkAdmissionLimits::default())
}

fn listen() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    (listener, address)
}

/// Accepts one connection and runs the listener side with `guard`.
fn accept_one(
    socket: &TcpListener,
    responder: &Node,
    guard: &Arc<LinkResponderGuard>,
) -> Result<LinkSession<TcpStream>, LinkError> {
    let (stream, peer) = socket.accept().expect("accept");
    let permit = guard
        .admit(peer.ip(), stream.shutdown_handle())
        .expect("admitted");
    respond(stream, &responder.config(), guard, peer.ip(), permit)
}

type ServerResult = Result<(String, String, Vec<u8>), LinkError>;

/// One responder handshake, then read one line and echo it back.
fn serve_once(
    responder: Node,
    guard: Arc<LinkResponderGuard>,
) -> (SocketAddr, thread::JoinHandle<ServerResult>) {
    let (socket, address) = listen();
    let handle = thread::spawn(move || {
        let mut session = accept_one(&socket, &responder, &guard)?;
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

/// `count` responder handshakes on one listener and one guard; sessions are
/// kept open until the thread ends.
fn serve_many(
    responder: Node,
    guard: Arc<LinkResponderGuard>,
    count: usize,
) -> (
    SocketAddr,
    thread::JoinHandle<Vec<Result<String, LinkError>>>,
) {
    let (socket, address) = listen();
    let handle = thread::spawn(move || {
        let mut sessions = Vec::new();
        let results = (0..count)
            .map(|_| {
                accept_one(&socket, &responder, &guard).map(|session| {
                    let peer = session.peer_node_id().to_string();
                    sessions.push(session);
                    peer
                })
            })
            .collect();
        drop(sessions);
        results
    });
    (address, handle)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// ---------------------------------------------------------------- primitives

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
fn x25519_matches_rfc_7748() {
    // RFC 7748 section 5.2, first vector.
    let scalar: [u8; 32] =
        hex_to_bytes("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4")
            .unwrap()
            .try_into()
            .unwrap();
    let u: [u8; 32] =
        hex_to_bytes("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c")
            .unwrap()
            .try_into()
            .unwrap();
    assert_eq!(
        hex(&x25519_dalek::x25519(scalar, u)),
        "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552"
    );
}

#[test]
fn hkdf_matches_rfc_5869() {
    // RFC 5869 test case 1.
    let ikm = [0x0b; 22];
    let salt = hex_to_bytes("000102030405060708090a0b0c").unwrap();
    let info = hex_to_bytes("f0f1f2f3f4f5f6f7f8f9").unwrap();
    let prk = hkdf_extract(&salt, &ikm);
    assert_eq!(
        hex(&prk[..]),
        "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5"
    );
    let mut okm = [0u8; 42];
    Hkdf::<Sha256>::from_prk(&prk[..])
        .unwrap()
        .expand(&info, &mut okm)
        .unwrap();
    assert_eq!(
        hex(&okm),
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
    );
}

// ------------------------------------------------------- known-answer test

const KAT_CLOCK: u64 = 1_764_500_000;

/// Runs one handshake with fixed keys, fixed randomness, a fixed cookie key
/// and a fixed clock, exchanges one line each way, and returns both sides'
/// traces.
fn kat_run() -> (Trace, Trace) {
    let peers = set_of(&[("validator-0", 10), ("validator-1", 11)]);
    let mut dialer = node("validator-0", 10, &peers);
    dialer.signer = Box::new(SeededSigner(key(10)));
    dialer.random = Box::new(FixedRandom::new(1));
    let mut listener = node("validator-1", 11, &peers);
    listener.signer = Box::new(SeededSigner(key(11)));
    listener.random = Box::new(FixedRandom::new(2));
    let guard = LinkResponderGuard::with(
        LinkAdmissionLimits::default(),
        Zeroizing::new([0x42; 32]),
        Box::new(|| KAT_CLOCK),
    );
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        start_trace();
        let mut session = accept_one(&socket, &listener, &guard).expect("listener handshake");
        let line = session.read_line_bounded(1024).unwrap().unwrap();
        assert_eq!(line, b"ping\n");
        session.write_all(b"pong\n").unwrap();
        session.flush().unwrap();
        take_trace()
    });
    start_trace();
    let mut session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    session.write_all(b"ping\n").unwrap();
    session.flush().unwrap();
    assert_eq!(session.read_line_bounded(1024).unwrap().unwrap(), b"pong\n");
    (take_trace(), server.join().unwrap())
}

fn value(trace: &Trace, label: &str, index: usize) -> String {
    let values = trace
        .iter()
        .filter(|(name, _)| *name == label)
        .map(|(_, bytes)| hex(bytes))
        .collect::<Vec<_>>();
    values
        .get(index)
        .cloned()
        .unwrap_or_else(|| panic!("no {label}[{index}] in trace"))
}

/// The expected values; also printed in the specification.
const KAT: &[(&str, usize, &str)] = &[
    ("m1_hash", 0, "87ee82e26c450a1d124f2e554c72bd90c319b77ea06209631784ef701be037c3"),
    ("m2", 0, "50464c494e4b310a010200000040d5d2dcf7642b47090cd62592487b6eb642509845d46ce154a94af145127483eaac010c0cb40586a4a725f354736ef284019b73ec2637f7d25f788dee5ea06e97"),
    ("th_auth", 0, "988e26c258225f34724c9d1356017fe79df2678f354647952c886f67b5f03488"),
    ("th_kex", 0, "03663aab56910f6f884bfe51b6093f6f78ea09b84625203244fc24ba61d207f5"),
    ("mlkem_shared_secret", 0, "8dff12a58ef1e6e44ff7695ee48c0d154486be046e201c214578d26df102679b"),
    ("x25519_shared_secret", 0, "1604de47405352a0bc7334ac8957136052faf874ee0dd4a1486b4bf35976f175"),
    ("handshake_secret", 0, "43a10f678c523023536472318a73d2e376428855b4288449317974dd9e4e34c9"),
    ("initiator_handshake_secret", 0, "739862cdbd145ffdd74d408cd0c0b1f28b23496aa1c72baff14e75375a749e5a"),
    ("responder_handshake_secret", 0, "e4ecb5e14852632fed7f75cf02a85e81368797bc5a9894743d447fbb43343961"),
    ("initiator_finished_key", 0, "94016f3d56f6097acb1c8847da50b8844559e78c37f83dcff5fe0c046ec9b005"),
    ("responder_finished_key", 0, "c33f56e87b30e3f50ce5ae68729fb92fb0923f92790274dd54df90698a2f8b03"),
    ("master_secret", 0, "fa8a72342009ef487864bc20c0e19fed62f59d4fdb34c30a4fbd4682e87e221c"),
    ("th_final", 0, "b6133ff8227c72aa6eab1a2115409cc929ee37a9079d7fe29ac38dd51f122ef9"),
    ("initiator_traffic_secret", 0, "e654f0010466628bee5236ccbac46ec87ad9eb8adb0af1fc9e916a4eb68234f6"),
    ("responder_traffic_secret", 0, "e33d928bf29d2c6221c09129a041f42298b4a455807f251ce2ac4e3b1cd4b56e"),
    ("initiator_key_iv", 0, "ab5132454dd95757f94586b072fc4050d5b96d9d74fde3f79c8f5c0e6f467190"),
    ("initiator_key_iv", 1, "a50dde6573fde44bfa97cf0f"),
    ("responder_key_iv", 0, "fc823ba317c9c178ddff5dac9b67c8db715acd389b5587be627b8e273e568851"),
    ("responder_key_iv", 1, "10d34d51cfa3a7ecd199a7c8"),
    ("session_id", 0, "3a8cce4814cf4dea4439473d6b54512362fb3b359319251e93b281f6f52db063"),
];

#[test]
fn known_answer_handshake_and_key_schedule() {
    let (dialer, listener) = kat_run();
    // Both sides computed the same values.
    for (label, index, _) in KAT {
        assert_eq!(
            value(&dialer, label, *index),
            value(&listener, label, *index),
            "{label}[{index}] differs between the two sides"
        );
    }
    let first_dialer_record = value(&dialer, "record", 0);
    let first_listener_record = value(&listener, "record", 0);
    let print = std::env::var("PFLINK_PRINT_KAT").is_ok();
    let mut mismatches = Vec::new();
    for (label, index, expected) in KAT {
        let actual = value(&dialer, label, *index);
        if print {
            println!("{label}[{index}] = {actual}");
        }
        if actual != *expected {
            mismatches.push(format!("{label}[{index}]"));
        }
    }
    if print {
        println!("first dialer record = {first_dialer_record}");
        println!("first listener record = {first_listener_record}");
    }
    assert_eq!(
        first_dialer_record, KAT_FIRST_DIALER_RECORD,
        "first dialer record"
    );
    assert_eq!(
        first_listener_record, KAT_FIRST_LISTENER_RECORD,
        "first listener record"
    );
    assert!(
        mismatches.is_empty(),
        "known-answer mismatches: {mismatches:?}"
    );
    // The run is deterministic.
    let (again, _) = kat_run();
    assert_eq!(
        value(&again, "session_id", 0),
        value(&dialer, "session_id", 0)
    );
}

const KAT_FIRST_DIALER_RECORD: &str = "00000016cee3e6f3cfea0be740133ac800e9b079c57c0f200554";
const KAT_FIRST_LISTENER_RECORD: &str = "00000016017bc3eb1a854ff08a47d91b9a60e1127033173b96f8";

#[test]
fn each_shared_secret_contributes_and_the_directions_use_different_keys() {
    let th = [7u8; 32];
    let base = handshake_secrets(&[1; 32], &[2; 32], &th).unwrap();
    let other_kem = handshake_secrets(&[3; 32], &[2; 32], &th).unwrap();
    let other_dh = handshake_secrets(&[1; 32], &[4; 32], &th).unwrap();
    let other_th = handshake_secrets(&[1; 32], &[2; 32], &[8; 32]).unwrap();
    // The master secret depends on the key exchange only; the transcript
    // enters through Derive-Secret, as in TLS 1.3.
    assert_ne!(base.master[..], other_kem.master[..]);
    assert_ne!(base.master[..], other_dh.master[..]);
    for other in [&other_kem, &other_dh, &other_th] {
        assert_ne!(base.initiator_finished[..], other.initiator_finished[..]);
        assert_ne!(base.responder_finished[..], other.responder_finished[..]);
    }
    assert_ne!(base.initiator_finished[..], base.responder_finished[..]);
    let (initiator, responder, _) = traffic_directions(&base.master[..], &th).unwrap();
    assert_ne!(initiator.iv, responder.iv);
    // A record sealed for one direction does not open in the other.
    let mut body = b"x\x17".to_vec();
    let nonce = initiator.nonce();
    initiator
        .cipher
        .encrypt_in_place(&nonce, b"aad!", &mut body)
        .unwrap();
    assert!(responder
        .cipher
        .decrypt_in_place(&nonce, b"aad!", &mut body.clone())
        .is_err());
    assert!(initiator
        .cipher
        .decrypt_in_place(&nonce, b"aad!", &mut body)
        .is_ok());
}

// ---------------------------------------------------------- the handshake

#[test]
fn handshake_completes_and_carries_lines_both_ways() {
    let (dialer, listener) = pair();
    let guard = guard();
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
    assert_eq!(guard.stats.signatures_made.load(Ordering::Relaxed), 1);
}

fn expect_listener_refuses(
    dialer: &Node,
    target: &str,
    listener: Node,
) -> (LinkError, Arc<LinkResponderGuard>) {
    let guard = guard();
    let (address, server) = serve_once(listener, Arc::clone(&guard));
    let stream = TcpStream::connect(address).expect("connect");
    assert!(initiate(stream, &dialer.config(), target).is_err());
    let error = server
        .join()
        .expect("server")
        .expect_err("listener refused");
    assert_eq!(guard.stats.sessions.load(Ordering::Relaxed), 0);
    (error, guard)
}

#[test]
fn a_node_outside_the_validator_set_is_refused_before_any_signature_check() {
    let (_, listener) = pair();
    let mut stranger = node("validator-9", 99, &listener.peers);
    stranger
        .peers
        .insert("validator-9".to_string(), key(99).public_key);
    let (error, guard) = expect_listener_refuses(&stranger, "validator-1", listener);
    assert!(
        error.message.contains("not in the active validator set"),
        "{error}"
    );
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 0);
    assert_eq!(guard.stats.signatures_made.load(Ordering::Relaxed), 0);
}

#[test]
fn a_peer_claiming_a_validator_id_with_another_key_is_refused() {
    let (_, listener) = pair();
    let mut impostor = node("validator-0", 77, &listener.peers);
    impostor
        .peers
        .insert("validator-1".to_string(), key(11).public_key);
    let (error, guard) = expect_listener_refuses(&impostor, "validator-1", listener);
    assert!(
        error.message.contains("dialer signature does not verify"),
        "{error}"
    );
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 1);
    assert_eq!(guard.stats.signatures_made.load(Ordering::Relaxed), 0);
}

#[test]
fn a_listener_with_the_wrong_key_is_refused_by_the_dialer() {
    let (dialer, mut listener) = pair();
    listener.signer = Box::new(KeySigner(key(55)));
    let (address, server) = serve_once(listener, guard());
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
    let (error, guard) = expect_listener_refuses(&dialer, "validator-1", listener);
    assert!(error.message.contains("different chain"), "{error}");
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 0);
}

#[test]
fn a_hello_for_another_validator_is_refused_without_signing() {
    let peers = set_of(&[
        ("validator-0", 10),
        ("validator-1", 11),
        ("validator-2", 12),
    ]);
    let dialer = node("validator-0", 10, &peers);
    // validator-1 listens; the dialer asks for validator-2.
    let listener = node("validator-1", 11, &peers);
    let (error, guard) = expect_listener_refuses(&dialer, "validator-2", listener);
    assert!(
        error.message.contains("dialer asked for `validator-2`"),
        "{error}"
    );
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 0);
    assert_eq!(guard.stats.signatures_made.load(Ordering::Relaxed), 0);
}

#[test]
fn a_dialer_claiming_the_listeners_own_id_is_refused() {
    // A reflection: someone holding validator-1's key dials validator-1 as
    // validator-1.
    let (_, listener) = pair();
    let reflected = node("validator-1", 11, &listener.peers);
    let (error, guard) = expect_listener_refuses(&reflected, "validator-1", listener);
    assert!(error.message.contains("own id"), "{error}");
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 0);
}

// --------------------------------------------------- in-flight rewrites

/// Sits between dialer and listener, parses the first five handshake
/// messages, and flips one byte at `offset` (from the start of the message,
/// header included) of message `target` (1 to 5). After the handshake it
/// passes bytes through.
fn rewriting_proxy(listener: SocketAddr, target: usize, offset: usize) -> SocketAddr {
    let (front, address) = listen();
    thread::spawn(move || {
        let Ok((mut client, _)) = front.accept() else {
            return;
        };
        let Ok(mut server) = TcpStream::connect(listener) else {
            return;
        };
        for number in 1..=5usize {
            let (from, to) = if number % 2 == 1 {
                (&mut client, &mut server)
            } else {
                (&mut server, &mut client)
            };
            let mut head = [0u8; HEADER_BYTES];
            if from.read_exact(&mut head).is_err() {
                return;
            }
            let len = u32::from_be_bytes(head[10..14].try_into().unwrap()) as usize;
            let mut message = head.to_vec();
            message.resize(HEADER_BYTES + len, 0);
            if from.read_exact(&mut message[HEADER_BYTES..]).is_err() {
                return;
            }
            if number == target {
                message[offset] ^= 0x01;
            }
            if to.write_all(&message).is_err() {
                return;
            }
        }
        let mut server_copy = server.try_clone().unwrap();
        let mut client_copy = client.try_clone().unwrap();
        thread::spawn(move || {
            let _ = io::copy(&mut server_copy, &mut client_copy);
        });
        let _ = io::copy(&mut client, &mut server);
    });
    address
}

/// Field offsets of every message, header included.
fn message_fields() -> Vec<(usize, &'static str, usize)> {
    let h = HEADER_BYTES;
    let ids = 1 + "validator-0".len() + 1 + "validator-1".len();
    let x = h + 32 + 1 + 32 + ids;
    vec![
        (1, "hello header version", 8),
        (1, "hello domain hash", h),
        (1, "hello highest version", h + 32),
        (1, "hello nonce", h + 33),
        (1, "hello dialer id", h + 33 + 32 + 1),
        (1, "hello listener id", h + 33 + 32 + 1 + 11 + 1),
        (1, "hello x25519 key", x),
        (1, "hello ML-KEM key", x + 32 + 5),
        (2, "challenge nonce", h + 3),
        (2, "challenge cookie", h + 32 + 3),
        (3, "auth echoed nonce", h + 1),
        (3, "auth echoed cookie", h + 33),
        (3, "auth signature", h + 64 + 100),
        (4, "accept x25519 key", h + 1),
        (4, "accept ML-KEM ciphertext", h + 32 + 9),
        (4, "accept signature", h + 32 + MLKEM_CT_BYTES + 50),
        (
            4,
            "accept Finished",
            h + 32 + MLKEM_CT_BYTES + ML_DSA_65_SIGNATURE_BYTES + 3,
        ),
        (5, "finished MAC", h + 7),
    ]
}

#[test]
fn changing_any_handshake_field_in_flight_fails_the_handshake() {
    for (message, field, offset) in message_fields() {
        let (dialer, listener) = pair();
        let guard = guard();
        let (address, server) = serve_once(listener, Arc::clone(&guard));
        let proxy = rewriting_proxy(address, message, offset);
        let dialed = initiate(
            TcpStream::connect(proxy).unwrap(),
            &dialer.config(),
            "validator-1",
        );
        let served = server.join().expect("server");
        assert!(
            dialed.is_err() || served.is_err(),
            "{field}: a session was established"
        );
        assert!(served.is_err(), "{field}: the listener accepted a session");
        assert_eq!(guard.stats.sessions.load(Ordering::Relaxed), 0, "{field}");
        // Nothing before the Auth signature makes the listener sign.
        if message < 3 || field.starts_with("auth echoed") {
            assert_eq!(
                guard.stats.signatures_made.load(Ordering::Relaxed),
                0,
                "{field}: the listener signed"
            );
        }
        if field == "accept Finished" {
            let error = dialed.expect_err("dialer refuses");
            assert!(
                error.message.contains("responder Finished"),
                "{field}: {error}"
            );
        }
        if field == "finished MAC" {
            let error = served.expect_err("listener refuses");
            assert!(
                error.message.contains("dialer Finished"),
                "{field}: {error}"
            );
        }
    }
}

// ------------------------------------------------------ cookie and replay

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

#[test]
fn a_recorded_handshake_replayed_makes_the_listener_neither_verify_nor_sign() {
    let (dialer, listener) = pair();
    let guard = guard();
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

    // Replay the dialer's whole side (Hello, Auth, Finished) at once on a
    // new connection, from the same address and within the cookie window.
    let mut replay = TcpStream::connect(address).expect("connect replay");
    replay
        .write_all(&recorded)
        .expect("send recorded handshake");
    replay
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut reply = Vec::new();
    let _ = replay.read_to_end(&mut reply);
    let results = server.join().expect("server");
    assert_eq!(results[0].as_deref(), Ok("validator-0"));
    let error = results[1].as_ref().expect_err("replay refused");
    assert!(
        error
            .message
            .contains("challenge this connection was not given"),
        "{error}"
    );
    // The listener sent only a fresh Challenge: no Accept, no signature.
    assert_eq!(reply.len(), HEADER_BYTES + CHALLENGE_BYTES);
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 1);
    assert_eq!(guard.stats.signatures_made.load(Ordering::Relaxed), 1);
}

#[test]
fn an_old_auth_signature_with_a_fresh_echo_is_refused() {
    // Someone who recorded a handshake (and even learned its ephemeral
    // secrets) answers a new challenge by echoing it correctly and reusing
    // the old signature. The signature covers the old listener nonce, so it
    // does not verify, and the listener never signs.
    let (dialer, listener) = pair();
    let guard = guard();
    let (address, server) = serve_many(listener, Arc::clone(&guard), 2);
    let written = Arc::new(Mutex::new(Vec::new()));
    let recorder = Recorder {
        inner: TcpStream::connect(address).expect("connect"),
        written: Arc::clone(&written),
    };
    drop(initiate(recorder, &dialer.config(), "validator-1").expect("real handshake"));
    let recorded = written.lock().unwrap().clone();
    let hello_len =
        HEADER_BYTES + u32::from_be_bytes(recorded[10..14].try_into().unwrap()) as usize;
    let hello = &recorded[..hello_len];
    let old_auth = &recorded[hello_len..hello_len + HEADER_BYTES + AUTH_BYTES];
    let old_signature = &old_auth[HEADER_BYTES + CHALLENGE_BYTES..];

    let mut stream = TcpStream::connect(address).expect("connect");
    stream.write_all(hello).unwrap();
    let mut challenge = vec![0u8; HEADER_BYTES + CHALLENGE_BYTES];
    stream.read_exact(&mut challenge).unwrap();
    assert_ne!(
        &challenge[HEADER_BYTES..],
        &old_auth[HEADER_BYTES..HEADER_BYTES + CHALLENGE_BYTES]
    );
    let mut auth = header(LINK_PROTOCOL_VERSION, MSG_AUTH, AUTH_BYTES).to_vec();
    auth.extend_from_slice(&challenge[HEADER_BYTES..]);
    auth.extend_from_slice(old_signature);
    stream.write_all(&auth).unwrap();
    let results = server.join().expect("server");
    let error = results[1].as_ref().expect_err("refused");
    assert!(
        error.message.contains("dialer signature does not verify"),
        "{error}"
    );
    assert_eq!(guard.stats.signatures_made.load(Ordering::Relaxed), 1);
}

#[test]
fn a_cookie_is_bound_to_source_hello_nonce_and_time() {
    let clock = Arc::new(TestAtomicU64::new(KAT_CLOCK));
    let clock_for_guard = Arc::clone(&clock);
    let guard = LinkResponderGuard::with(
        LinkAdmissionLimits::default(),
        Zeroizing::new([9; 32]),
        Box::new(move || clock_for_guard.load(Ordering::Relaxed)),
    );
    let source: IpAddr = "198.51.100.7".parse().unwrap();
    let (nonce, th) = ([1u8; 32], [2u8; 32]);
    let cookie = guard.cookie(source, guard.bucket(), &nonce, &th);
    assert!(guard.cookie_is_valid(source, &nonce, &th, &cookie));
    assert!(!guard.cookie_is_valid("198.51.100.8".parse().unwrap(), &nonce, &th, &cookie));
    assert!(!guard.cookie_is_valid(source, &[3; 32], &th, &cookie));
    assert!(!guard.cookie_is_valid(source, &nonce, &[4; 32], &cookie));
    // The same address seen through a dual-stack socket.
    assert!(guard.cookie_is_valid("::ffff:198.51.100.7".parse().unwrap(), &nonce, &th, &cookie));
    // Good in its bucket and the next, not after.
    clock.fetch_add(30, Ordering::Relaxed);
    assert!(guard.cookie_is_valid(source, &nonce, &th, &cookie));
    clock.fetch_add(30, Ordering::Relaxed);
    assert!(!guard.cookie_is_valid(source, &nonce, &th, &cookie));
}

/// Like `rewriting_proxy`, but instead of editing it advances the guard's
/// clock after the Challenge has passed.
fn clock_jumping_proxy(listener: SocketAddr, clock: Arc<TestAtomicU64>, jump: u64) -> SocketAddr {
    let (front, address) = listen();
    thread::spawn(move || {
        let (mut client, _) = front.accept().unwrap();
        let mut server = TcpStream::connect(listener).unwrap();
        let mut client_copy = client.try_clone().unwrap();
        let mut server_copy = server.try_clone().unwrap();
        thread::spawn(move || {
            let _ = io::copy(&mut client_copy, &mut server_copy);
        });
        let mut head = [0u8; HEADER_BYTES];
        server.read_exact(&mut head).unwrap();
        let len = u32::from_be_bytes(head[10..14].try_into().unwrap()) as usize;
        let mut body = vec![0u8; len];
        server.read_exact(&mut body).unwrap();
        clock.fetch_add(jump, Ordering::Relaxed);
        client.write_all(&head).unwrap();
        client.write_all(&body).unwrap();
        let _ = io::copy(&mut server, &mut client);
    });
    address
}

#[test]
fn attack_stale_hello_is_refused() {
    // The old design had a dialer timestamp; now freshness is the cookie's
    // time bucket on the listener's own clock. An Auth answering a cookie
    // from two buckets ago is refused before any signature check.
    let (dialer, listener) = pair();
    let clock = Arc::new(TestAtomicU64::new(KAT_CLOCK));
    let clock_for_guard = Arc::clone(&clock);
    let guard = LinkResponderGuard::with(
        LinkAdmissionLimits::default(),
        Zeroizing::new([9; 32]),
        Box::new(move || clock_for_guard.load(Ordering::Relaxed)),
    );
    let (address, server) = serve_once(listener, Arc::clone(&guard));
    let proxy = clock_jumping_proxy(address, clock, 61);
    let _ = initiate(
        TcpStream::connect(proxy).unwrap(),
        &dialer.config(),
        "validator-1",
    );
    let error = server.join().unwrap().expect_err("refused");
    assert!(error.message.contains("cookie is not valid"), "{error}");
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 0);
}

// ------------------------------------------------------------ admission

#[test]
fn preauth_slots_are_capped_per_source_group_and_evict_the_largest_group() {
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        max_preauth: 6,
        max_preauth_per_group: 4,
        ..LinkAdmissionLimits::default()
    });
    let evicted = Arc::new(TestAtomicU64::new(0));
    let handle = |evicted: &Arc<TestAtomicU64>| -> Option<ShutdownHandle> {
        let evicted = Arc::clone(evicted);
        Some(Box::new(move || {
            evicted.fetch_add(1, Ordering::Relaxed);
        }))
    };
    // One /24 takes its 4; a fifth from the same /24 displaces that group's
    // oldest, not anyone else's.
    let mut held = (1..=4)
        .map(|host| {
            guard.admit(
                format!("203.0.113.{host}").parse().unwrap(),
                handle(&evicted),
            )
        })
        .collect::<Option<Vec<_>>>()
        .expect("under the group cap");
    held.push(
        guard
            .admit("203.0.113.99".parse().unwrap(), handle(&evicted))
            .unwrap(),
    );
    assert_eq!(evicted.load(Ordering::Relaxed), 1);
    assert_eq!(guard.preauth_count(), 4);
    // An IPv6 /64 counts as one group too.
    held.push(guard.admit("2001:db8::1".parse().unwrap(), None).unwrap());
    held.push(
        guard
            .admit("2001:db8::ffff".parse().unwrap(), None)
            .unwrap(),
    );
    assert_eq!(guard.preauth_count(), 6);
    // The table is full: a validator from elsewhere still gets in, and the
    // oldest connection of the largest group (the /24 holding 4) goes.
    let validator = guard.admit("192.0.2.10".parse().unwrap(), None);
    assert!(validator.is_some());
    assert_eq!(evicted.load(Ordering::Relaxed), 2);
    assert_eq!(guard.preauth_count(), 6);
    drop(held);
    assert_eq!(guard.preauth_count(), 1);
}

#[test]
fn an_address_a_validator_authenticated_from_keeps_a_lane_strangers_cannot_take() {
    // A stranger in the validator's own /24 floods; the validator's address,
    // trusted after one handshake, still gets slots and is never evicted.
    let (dialer, listener) = pair();
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        max_preauth: 4,
        max_preauth_per_group: 2,
        ..LinkAdmissionLimits::default()
    });
    let (address, server) = serve_many(listener, Arc::clone(&guard), 1);
    drop(
        initiate(
            TcpStream::connect(address).unwrap(),
            &dialer.config(),
            "validator-1",
        )
        .unwrap(),
    );
    assert_eq!(server.join().unwrap()[0].as_deref(), Ok("validator-0"));
    let evicted = Arc::new(TestAtomicU64::new(0));
    let mark = |evicted: &Arc<TestAtomicU64>| -> Option<ShutdownHandle> {
        let evicted = Arc::clone(evicted);
        Some(Box::new(move || {
            evicted.fetch_add(1, Ordering::Relaxed);
        }))
    };
    let validator_slots = (0..3)
        .map(|_| {
            guard
                .admit("127.0.0.1".parse().unwrap(), mark(&evicted))
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(guard.preauth_trusted_count(), 3);
    let flood = (0..50)
        .filter_map(|_| guard.admit("127.0.0.66".parse().unwrap(), None))
        .collect::<Vec<_>>();
    assert_eq!(
        evicted.load(Ordering::Relaxed),
        0,
        "a trusted slot was evicted"
    );
    assert_eq!(guard.preauth_trusted_count(), 3);
    drop((validator_slots, flood));
    // The same address seen through a dual-stack socket is the same address.
    let mapped = guard
        .admit("::ffff:127.0.0.1".parse().unwrap(), None)
        .unwrap();
    assert_eq!(guard.preauth_trusted_count(), 1);
    drop(mapped);
}

#[test]
fn attack_failing_strangers_fill_source_table_and_lock_out_unlisted_validator() {
    // Old design: a full source table refused every new address. Now the
    // table forgets its least recently seen group instead.
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        max_tracked_groups: 16,
        ..LinkAdmissionLimits::default()
    });
    for i in 0..64u32 {
        let ip: IpAddr = format!("2001:db8:{i:x}::1").parse().unwrap();
        let permit = guard.admit(ip, None).expect("admitted");
        for _ in 0..8 {
            guard.record_failure(ip);
        }
        drop(permit);
    }
    assert!(guard.failures.lock().unwrap().len() <= 16);
    // A real validator from an address nobody listed (NAT, second NIC).
    let validator_behind_nat: IpAddr = "198.51.100.77".parse().unwrap();
    assert!(guard.admit(validator_behind_nat, None).is_some());
    assert!(guard.has_failure_budget(validator_behind_nat));
}

#[test]
fn attack_dual_stack_bind_reports_ipv4_peers_as_mapped_v6() {
    // A `::` listener sees IPv4 peers as `::ffff:a.b.c.d`; normalisation
    // turns them back, so they match IPv4 addresses and share IPv4 groups.
    let Ok(socket) = TcpListener::bind("[::]:0") else {
        return;
    };
    let port = socket.local_addr().unwrap().port();
    let _client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (_, peer) = socket.accept().unwrap();
    let listed: IpAddr = "127.0.0.1".parse().unwrap();
    assert_eq!(normalize_ip(peer.ip()), listed, "seen as {}", peer.ip());
    assert_eq!(source_group(peer.ip()), source_group(listed));
}

#[test]
fn repeated_signature_failures_from_one_group_stop_its_verifications() {
    let (_, listener) = pair();
    let impostor = node("validator-0", 66, &listener.peers);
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
    assert_eq!(guard.stats.signature_checks.load(Ordering::Relaxed), 2);
    let last = results[3].as_ref().expect_err("throttled");
    assert_eq!(last.kind, LinkErrorKind::Throttled, "{last}");
}

#[test]
fn attack_one_validator_fills_replay_cache_and_locks_out_others() {
    // Old design: one validator filled a global replay cache and locked out
    // everyone. Now there is no cache; an authenticated validator is
    // limited by its own handshake rate, and others are untouched.
    let peers = set_of(&[
        ("validator-0", 10),
        ("validator-1", 11),
        ("validator-2", 12),
    ]);
    let listener = node("validator-1", 11, &peers);
    let insider = node("validator-0", 10, &peers);
    let honest = node("validator-2", 12, &peers);
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        peer_handshake_burst: 4.0,
        peer_handshake_refill_per_second: 0.001,
        ..LinkAdmissionLimits::default()
    });
    let (address, server) = serve_many(listener, Arc::clone(&guard), 7);
    let mut insider_sessions = Vec::new();
    for _ in 0..6 {
        if let Ok(session) = initiate(
            TcpStream::connect(address).unwrap(),
            &insider.config(),
            "validator-1",
        ) {
            insider_sessions.push(session);
        }
    }
    let honest_session = initiate(
        TcpStream::connect(address).unwrap(),
        &honest.config(),
        "validator-1",
    );
    assert!(honest_session.is_ok(), "{:?}", honest_session.err());
    let results = server.join().unwrap();
    assert_eq!(insider_sessions.len(), 4);
    let throttled = results[4].as_ref().expect_err("insider throttled");
    assert!(
        throttled.message.contains("over its handshake rate"),
        "{throttled}"
    );
    assert_eq!(results[6].as_deref(), Ok("validator-2"));
}

#[test]
fn a_validator_over_its_session_cap_loses_its_oldest_session() {
    let (dialer, listener) = pair();
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        max_sessions_per_peer: 2,
        ..LinkAdmissionLimits::default()
    });
    let (socket, address) = listen();
    let guard_for_server = Arc::clone(&guard);
    let server = thread::spawn(move || {
        (0..3)
            .map(|_| accept_one(&socket, &listener, &guard_for_server).expect("session"))
            .collect::<Vec<_>>()
    });
    let mut dialed = (0..3)
        .map(|_| {
            initiate(
                TcpStream::connect(address).unwrap(),
                &dialer.config(),
                "validator-1",
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let served = server.join().unwrap();
    assert_eq!(guard.peer_sessions("validator-0"), 2);
    assert_eq!(guard.stats.evicted_sessions.load(Ordering::Relaxed), 1);
    // The first session's socket was shut down by the listener.
    dialed[0]
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    assert!(dialed[0].read_line_bounded(64).is_err());
    drop(served);
}

#[test]
fn a_validator_removed_from_the_set_loses_its_sessions() {
    let (dialer, listener) = pair();
    let guard = guard();
    let (socket, address) = listen();
    let guard_for_server = Arc::clone(&guard);
    let server = thread::spawn(move || accept_one(&socket, &listener, &guard_for_server).unwrap());
    let mut session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    let served = server.join().unwrap();
    let remaining = set_of(&[("validator-1", 11)]);
    assert_eq!(guard.retain_peers(&remaining), 1);
    session
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    assert!(session.read_line_bounded(64).is_err());
    drop(served);
    // A rotated key closes sessions the same way.
    assert_eq!(guard.retain_peers(&set_of(&[("validator-0", 99)])), 0);
}

// ---------------------------------------------------------- record layer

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
        let (address, server) = serve_once(listener, guard());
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
        let _ = session.get_ref().inner.shutdown(std::net::Shutdown::Write);
        let error = server
            .join()
            .expect("server")
            .expect_err("tampered record refused");
        assert_eq!(error.kind, LinkErrorKind::Io, "offset {offset}: {error}");
        assert!(
            error.message.contains("record failed authentication")
                || error.message.contains("record length out of bounds")
                || error.message.contains("without a close record"),
            "offset {offset}: {error}"
        );
        assert!(session.read_line_bounded(1024).is_err());
    }
}

#[test]
fn a_session_refuses_every_operation_after_a_failed_record() {
    let (dialer, listener) = pair();
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).expect("handshake");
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
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).expect("handshake");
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
fn attack_reflect_own_record_back_fails() {
    // A record the dialer sent, reflected back to the dialer, must not open.
    let (dialer, listener) = pair();
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).unwrap();
        let mut raw = vec![0u8; 4 + 8 + 1 + 16];
        session.get_mut().read_exact(&mut raw).unwrap();
        session.get_mut().write_all(&raw).unwrap();
        thread::sleep(Duration::from_millis(200));
    });
    let mut session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    session.write_all(b"{\"a\":1}\n").unwrap();
    session.flush().unwrap();
    let error = session
        .read_line_bounded(1024)
        .expect_err("reflected record refused");
    assert!(
        error.to_string().contains("record failed authentication"),
        "{error}"
    );
    server.join().unwrap();
}

#[test]
fn a_session_stops_at_its_send_limit() {
    let (mut dialer, listener) = pair();
    dialer.limits.max_records_per_direction = 2;
    let (address, _server) = serve_once(listener, guard());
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
fn a_session_refuses_a_peer_past_its_receive_limit() {
    let (dialer, mut listener) = pair();
    listener.limits.max_records_per_direction = 2;
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).expect("handshake");
        let lines = (0..2)
            .map(|_| session.read_line_bounded(64).unwrap().unwrap())
            .collect::<Vec<_>>();
        (
            lines,
            session
                .read_line_bounded(64)
                .map_err(|error| error.to_string()),
        )
    });
    let mut session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    for _ in 0..3 {
        session.write_all(b"{}\n").unwrap();
        session.flush().unwrap();
    }
    let (lines, third) = server.join().unwrap();
    assert_eq!(lines.len(), 2);
    assert!(third
        .expect_err("over the limit")
        .contains("peer exceeded the session limit"));
}

#[test]
fn a_whole_line_must_arrive_within_the_request_deadline() {
    let (dialer, listener) = pair();
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).expect("handshake");
        session.set_line_timeouts(
            Some(Duration::from_secs(10)),
            Some(Duration::from_millis(300)),
        );
        let started = Instant::now();
        let result = session.read_line_bounded(1024);
        (result.map_err(|error| error.to_string()), started.elapsed())
    });
    let mut session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    // Trickle a line one record at a time, never sending the newline soon
    // enough.
    // (Writes start failing once the listener gives up and closes.)
    for _ in 0..10 {
        if session
            .write_all(b"x")
            .and_then(|_| session.flush())
            .is_err()
        {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let (result, elapsed) = server.join().unwrap();
    assert!(result.expect_err("deadline").contains("timed out"));
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}

#[test]
fn an_empty_record_is_not_an_end_and_a_cut_is_not_a_clean_close() {
    let (dialer, listener) = pair();
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).expect("handshake");
        let mut byte = [0u8; 1];
        let read = session.read(&mut byte).expect("read past an empty record");
        let line = session.read_line_bounded(64).expect("line").expect("some");
        let closed = session.read_line_bounded(64).expect("clean close");
        (read, byte[0], line, closed)
    });
    let mut session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    session.seal_record(CONTENT_DATA, 0).unwrap();
    session.write_all(b"ab\n").unwrap();
    session.flush().unwrap();
    session.close().unwrap();
    let (read, byte, line, closed) = server.join().unwrap();
    assert_eq!((read, byte), (1, b'a'));
    assert_eq!(line, b"b\n");
    assert_eq!(closed, None);

    // Without a close record the end of stream is an error, not a close.
    let (dialer, listener) = pair();
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).expect("handshake");
        session
            .read_line_bounded(64)
            .map_err(|error| error.to_string())
    });
    let session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    drop(session);
    assert!(server
        .join()
        .unwrap()
        .expect_err("cut")
        .contains("without a close record"));

    // A close record with data in it poisons the session.
    let (dialer, listener) = pair();
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let guard = guard();
        let mut session = accept_one(&socket, &listener, &guard).expect("handshake");
        session
            .read_line_bounded(64)
            .map_err(|error| error.to_string())
    });
    let mut session = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .unwrap();
    session.pending_write.extend_from_slice(b"zz");
    session.seal_record(CONTENT_CLOSE, 2).unwrap();
    assert!(server
        .join()
        .unwrap()
        .expect_err("bad close")
        .contains("close record carries data"));
}

// ------------------------------------------------- versions and plaintext

#[test]
fn a_plaintext_peer_is_detected() {
    let (dialer, _) = pair();
    let (socket, address) = listen();
    let server = thread::spawn(move || {
        let (mut stream, _) = socket.accept().expect("accept");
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
fn an_unknown_version_gets_a_version_refusal_the_dialer_can_read() {
    let (_, listener) = pair();
    let guard = guard();
    let (socket, address) = listen();
    let guard_for_server = Arc::clone(&guard);
    let server =
        thread::spawn(move || accept_one(&socket, &listener, &guard_for_server).map(|_| ()));
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(&header(2, MSG_HELLO, 10)).unwrap();
    stream.write_all(&[0u8; 10]).unwrap();
    let mut reply = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let _ = stream.read_to_end(&mut reply);
    let error = server.join().unwrap().expect_err("refused");
    assert_eq!(error.kind, LinkErrorKind::VersionMismatch);
    assert_eq!(reply[9], MSG_VERSION_REFUSED);
    assert_eq!(&reply[HEADER_BYTES..], &[1, 1]);

    // A dialer that gets the refusal reports a version mismatch.
    let (dialer, _) = pair();
    let (socket, address) = listen();
    thread::spawn(move || {
        let (mut stream, _) = socket.accept().unwrap();
        let mut refusal = header(1, MSG_VERSION_REFUSED, 2).to_vec();
        refusal.extend_from_slice(&[2, 3]);
        stream.write_all(&refusal).unwrap();
        thread::sleep(Duration::from_millis(200));
    });
    let error = initiate(
        TcpStream::connect(address).unwrap(),
        &dialer.config(),
        "validator-1",
    )
    .expect_err("mismatch");
    assert_eq!(error.kind, LinkErrorKind::VersionMismatch);
    assert!(error.message.contains("versions 2 to 3"), "{error}");
}

#[test]
fn attack_mitm_swaps_ephemeral_x25519_in_hello_is_refused_by_signature() {
    let (dialer, listener) = pair();
    let guard = guard();
    let (address, server) = serve_once(listener, Arc::clone(&guard));
    let ids = 1 + "validator-0".len() + 1 + "validator-1".len();
    let x25519 = HEADER_BYTES + 32 + 1 + 32 + ids;
    let proxy = rewriting_proxy(address, 1, x25519);
    let result = initiate(
        TcpStream::connect(proxy).unwrap(),
        &dialer.config(),
        "validator-1",
    );
    assert!(result.is_err());
    let error = server.join().unwrap().expect_err("refused");
    assert!(
        error.message.contains("dialer signature does not verify"),
        "{error}"
    );
    assert_eq!(guard.stats.signatures_made.load(Ordering::Relaxed), 0);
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

#[test]
fn handshake_cost_on_loopback() {
    // Measured, not asserted beyond a generous bound: prints the median.
    let (dialer, listener) = pair();
    let guard = LinkResponderGuard::new(LinkAdmissionLimits {
        peer_handshake_burst: 1000.0,
        max_sessions_per_peer: 1000,
        ..LinkAdmissionLimits::default()
    });
    let rounds = 20;
    let (address, server) = serve_many(listener, Arc::clone(&guard), rounds);
    let mut times = (0..rounds)
        .map(|_| {
            let started = Instant::now();
            let stream = TcpStream::connect(address).unwrap();
            let session = initiate(stream, &dialer.config(), "validator-1").unwrap();
            let elapsed = started.elapsed();
            drop(session);
            elapsed
        })
        .collect::<Vec<_>>();
    server.join().unwrap();
    times.sort();
    println!(
        "pflink/1 handshake on loopback ({} build): median {:?}, min {:?}, max {:?} over {rounds}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        times[rounds / 2],
        times[0],
        times[rounds - 1]
    );
    assert!(times[rounds / 2] < Duration::from_secs(5));
}
