//! A profile vote connection authenticates its ephemeral ML-KEM exchange
//! with the registered SLH link keys. Prepare and Precommit share that session.
use super::*;
use aws_lc_rs::{aead, digest, hkdf, kem};
use base64::engine::general_purpose::STANDARD;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// v2 signs the initiator's clock and a random value into the hello.
pub(super) const HELLO: &str = "postfiat-validator-session-mlkem1024-v2";
const HELLO_FAMILY: &str = "postfiat-validator-session-mlkem1024-";
const REPLY: &str = "postfiat-validator-session-accept-v1";
/// A hello or its reply: an ML-KEM-1024 key or ciphertext and one
/// SLH-DSA-SHA2-256s signature in hex, about 62 KiB.
pub(super) const MAX_HANDSHAKE_BYTES: usize = 96 * 1024;
/// A hello is accepted while its signed time is this close to the
/// responder's clock, either way. Validators already stay within
/// `BLOCK_TIME_MAX_FUTURE_DRIFT_MS` (10 s) of each other or refuse blocks;
/// the rest covers the initiator's SLH signature, transit and a wait for a
/// request slot. A copy is refused by the seen-hello memory inside the window
/// and as stale after it.
pub(super) const HELLO_MAX_SKEW_MS: u64 = 60_000;
/// Hellos remembered per node. Entries come only from verified hellos within
/// the per-peer rate, so this holds a full window for about 240 peers; when
/// it is full, new hellos are refused rather than older entries dropped.
const HELLO_SEEN_MAX: usize = 65_536;
/// Verified hellos each peer may open per second, and the burst. A session
/// carries up to 4,096 requests and lives until 10 s idle, so a genuine
/// peer needs far fewer; each one costs the responder an SLH signature.
const HELLO_RATE_PER_SECOND: f64 = 2.0;
const HELLO_RATE_BURST: f64 = 32.0;
const HELLO_NONCE_HEX: usize = 64;

pub(super) fn is_hello(schema: &str) -> bool {
    schema.starts_with(HELLO_FAMILY)
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Fresh {
    sent_unix_ms: u64,
    nonce: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Handshake {
    schema: String,
    from: String,
    material: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fresh: Option<Fresh>,
    auth: TransportEnvelopeAuth,
}

#[cfg(test)]
thread_local! {
    /// Signature work done on this thread: (verifications, signatures).
    static WORK: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

fn handshake_frame(
    topology: &NetworkTopology,
    from: &str,
    to: &str,
    topic: &str,
    parent: &str,
    material: &str,
    fresh: Option<&Fresh>,
) -> Result<FramedMessage, String> {
    let id = &topology.topology_id;
    let payload = match fresh {
        Some(f) => serde_json::to_vec(&(topic, id, parent, material, f.sent_unix_ms, &f.nonce)),
        None => serde_json::to_vec(&(topic, id, parent, material)),
    }
    .map_err(|e| e.to_string())?;
    frame_message(
        &network_domain_from_topology(topology),
        from,
        Some(to.to_owned()),
        topic,
        &payload,
    )
    .map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn signed(
    dir: &Path,
    topology: &NetworkTopology,
    from: &str,
    to: &str,
    topic: &str,
    parent: &str,
    bytes: &[u8],
    fresh: Option<Fresh>,
) -> Result<(Handshake, String), String> {
    let material = STANDARD.encode(bytes);
    let frame = handshake_frame(topology, from, to, topic, parent, &material, fresh.as_ref())?;
    #[cfg(test)]
    WORK.with(|w| w.set((w.get().0, w.get().1 + 1)));
    let auth = sign_transport_envelope_auth(dir, topology, from, &frame)?;
    Ok((
        Handshake {
            schema: topic.into(),
            from: from.into(),
            material,
            fresh,
            auth,
        },
        frame.message_id,
    ))
}

fn unix_ms_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Verified hellos inside the window and each peer's hello allowance.
struct Seen {
    ids: HashSet<String>,
    expiry: BTreeSet<(u64, String)>,
    buckets: HashMap<String, (f64, u64)>,
    max: usize,
}

impl Seen {
    fn new(max: usize) -> Self {
        Self {
            ids: HashSet::new(),
            expiry: BTreeSet::new(),
            buckets: HashMap::new(),
            max,
        }
    }

    fn forget_expired(&mut self, now_ms: u64) {
        while let Some(first) = self.expiry.first().filter(|(at, _)| *at < now_ms).cloned() {
            self.expiry.remove(&first);
            self.ids.remove(&first.1);
        }
    }

    fn refuse_seen(&mut self, id: &str, now_ms: u64) -> Result<(), String> {
        self.forget_expired(now_ms);
        if self.ids.contains(id) {
            return Err("validator session hello replayed".into());
        }
        Ok(())
    }

    /// Called only once the hello's signature has verified.
    fn admit(&mut self, peer: &str, id: &str, sent_ms: u64, now_ms: u64) -> Result<(), String> {
        self.refuse_seen(id, now_ms)?;
        if self.ids.len() >= self.max {
            return Err("validator session hello memory is full; retry later".into());
        }
        let (tokens, last) = self
            .buckets
            .entry(peer.to_owned())
            .or_insert((HELLO_RATE_BURST, now_ms));
        let elapsed = now_ms.saturating_sub(*last) as f64 / 1_000.0;
        *tokens = (*tokens + elapsed * HELLO_RATE_PER_SECOND).min(HELLO_RATE_BURST);
        *last = (*last).max(now_ms);
        if *tokens < 1.0 {
            return Err(format!(
                "validator session hellos from `{}` exceed {HELLO_RATE_PER_SECOND} per second",
                transport_text(peer, TRANSPORT_KIND_BYTES)
            ));
        }
        *tokens -= 1.0;
        self.ids.insert(id.to_owned());
        self.expiry
            .insert((sent_ms.saturating_add(HELLO_MAX_SKEW_MS), id.to_owned()));
        Ok(())
    }
}

fn seen_hellos(dir: &Path) -> Arc<Mutex<Seen>> {
    static STATES: std::sync::OnceLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<Seen>>>>> =
        std::sync::OnceLock::new();
    let mut states = STATES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(
        states
            .entry(dir.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(Seen::new(HELLO_SEEN_MAX)))),
    )
}

fn lock(seen: &Mutex<Seen>) -> std::sync::MutexGuard<'_, Seen> {
    seen.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Direction {
    key: aead::LessSafeKey,
    seq: u64,
}

impl Direction {
    fn new(prk: &hkdf::Prk, label: &[u8]) -> Result<Self, String> {
        let info = [HELLO.as_bytes(), label];
        let okm = prk
            .expand(&info, &aead::AES_256_GCM)
            .map_err(|e| e.to_string())?;
        let key = aead::UnboundKey::from(okm);
        Ok(Self {
            key: aead::LessSafeKey::new(key),
            seq: 0,
        })
    }
    fn next(&mut self) -> Result<aead::Nonce, String> {
        let seq = self.seq;
        self.seq = seq.checked_add(1).ok_or("validator session exhausted")?;
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&seq.to_be_bytes());
        Ok(aead::Nonce::assume_unique_for_key(nonce))
    }
}

pub(super) struct Session {
    pub(super) peer: String,
    link: String,
    outgoing: Direction,
    incoming: Direction,
}

impl Session {
    fn new(
        secret: &[u8],
        transcript: &str,
        peer: String,
        link: String,
        client: bool,
    ) -> Result<Self, String> {
        let salt = digest::digest(&digest::SHA384, transcript.as_bytes());
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA384, salt.as_ref()).extract(secret);
        let client_key = Direction::new(&prk, b"initiator")?;
        let server_key = Direction::new(&prk, b"responder")?;
        let (outgoing, incoming) = if client {
            (client_key, server_key)
        } else {
            (server_key, client_key)
        };
        Ok(Self {
            peer,
            link,
            outgoing,
            incoming,
        })
    }

    pub(super) fn check_peer(&self, dir: &Path, topology: &NetworkTopology) -> Result<(), String> {
        if super::transport_protocol::current_session_link(dir, topology, &self.peer)? != self.link
        {
            return Err("peer link changed since session establishment".into());
        }
        Ok(())
    }

    pub(super) fn seal(&mut self, plaintext: &[u8], limit: u64) -> Result<String, String> {
        if plaintext.len() as u64 > limit {
            return Err("validator session plaintext exceeds limit".into());
        }
        let nonce = self.outgoing.next()?;
        let mut record = plaintext.to_vec();
        self.outgoing
            .key
            .seal_in_place_append_tag(nonce, aead::Aad::from(HELLO.as_bytes()), &mut record)
            .map_err(|_| "validator session seal failed")?;
        Ok(STANDARD.encode(record))
    }
    pub(super) fn open(&mut self, line: &str, limit: u64) -> Result<String, String> {
        let mut record = STANDARD
            .decode(line.trim_end())
            .map_err(|_| "invalid validator session record")?;
        if record.len() as u64 > limit.saturating_add(16) {
            return Err("validator session plaintext exceeds limit".into());
        }
        let nonce = self.incoming.next()?;
        let plaintext = self
            .incoming
            .key
            .open_in_place(nonce, aead::Aad::from(HELLO.as_bytes()), &mut record)
            .map_err(|_| "validator session authentication failed")?;
        String::from_utf8(plaintext.to_vec())
            .map_err(|_| "invalid validator session plaintext".into())
    }
}

pub(super) fn wire_limit(limit: u64) -> u64 {
    limit.saturating_add(16).div_ceil(3).saturating_mul(4) + 2
}

pub(super) fn accept(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    line: &str,
) -> Result<(Handshake, Session), String> {
    accept_at(dir, topology, local, line, unix_ms_now())
}

/// Everything before the signature check is cheap: size, schema, the time
/// window and the seen-hello memory. Only a verified hello is remembered and
/// counted against its peer, before the responder signs its reply.
fn accept_at(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    line: &str,
    now_ms: u64,
) -> Result<(Handshake, Session), String> {
    if line.len() > MAX_HANDSHAKE_BYTES {
        return Err("validator session hello exceeds limit".into());
    }
    let hello: Handshake = serde_json::from_str(line).map_err(|e| e.to_string())?;
    if hello.schema != HELLO {
        return Err(format!(
            "validator session hello `{}` is not supported; this node accepts `{HELLO}`",
            transport_text(&hello.schema, TRANSPORT_KIND_BYTES)
        ));
    }
    if hello.from == local {
        return Err("invalid validator session hello".into());
    }
    let fresh = hello
        .fresh
        .as_ref()
        .ok_or("validator session hello has no time and nonce")?;
    if now_ms.abs_diff(fresh.sent_unix_ms) > HELLO_MAX_SKEW_MS {
        return Err(format!(
            "validator session hello sent at {} ms is more than {HELLO_MAX_SKEW_MS} ms from this node's clock {now_ms} ms",
            fresh.sent_unix_ms
        ));
    }
    if fresh.nonce.len() != HELLO_NONCE_HEX || !fresh.nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("validator session hello has an invalid nonce".into());
    }
    let frame = handshake_frame(
        topology,
        &hello.from,
        local,
        HELLO,
        "",
        &hello.material,
        Some(fresh),
    )?;
    let seen = seen_hellos(dir);
    lock(&seen).refuse_seen(&frame.message_id, now_ms)?;
    let link = super::transport_protocol::current_session_link(dir, topology, &hello.from)?;
    #[cfg(test)]
    WORK.with(|w| w.set((w.get().0 + 1, w.get().1)));
    validate_transport_envelope_auth(Some(&hello.auth), dir, topology, &frame)?;
    lock(&seen).admit(&hello.from, &frame.message_id, fresh.sent_unix_ms, now_ms)?;
    let material = STANDARD
        .decode(&hello.material)
        .map_err(|e| e.to_string())?;
    let key =
        kem::EncapsulationKey::new(&kem::ML_KEM_1024, &material).map_err(|e| e.to_string())?;
    let (ciphertext, secret) = key.encapsulate().map_err(|e| e.to_string())?;
    let (reply, transcript) = signed(
        dir,
        topology,
        local,
        &hello.from,
        REPLY,
        &frame.message_id,
        ciphertext.as_ref(),
        None,
    )?;
    Ok((
        reply,
        Session::new(secret.as_ref(), &transcript, hello.from, link, false)?,
    ))
}

fn fresh_now() -> Result<Fresh, String> {
    let mut nonce = [0u8; HELLO_NONCE_HEX / 2];
    aws_lc_rs::rand::fill(&mut nonce).map_err(|_| "validator session nonce failed")?;
    Ok(Fresh {
        sent_unix_ms: unix_ms_now(),
        nonce: bytes_to_hex(&nonce),
    })
}

pub(super) fn initiate(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    peer: &str,
    exchange: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Session, String> {
    initiate_with(dir, topology, local, peer, fresh_now()?, exchange)
}

fn initiate_with(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    peer: &str,
    fresh: Fresh,
    exchange: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Session, String> {
    let link = super::transport_protocol::current_session_link(dir, topology, peer)?;
    let private = kem::DecapsulationKey::generate(&kem::ML_KEM_1024).map_err(|e| e.to_string())?;
    let public = private
        .encapsulation_key()
        .and_then(|k| k.key_bytes())
        .map_err(|e| e.to_string())?;
    let (hello, parent) = signed(
        dir,
        topology,
        local,
        peer,
        HELLO,
        "",
        public.as_ref(),
        Some(fresh),
    )?;
    let answer = exchange(&serde_json::to_string(&hello).map_err(|e| e.to_string())?)?;
    let reply: Handshake = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
    if reply.from != peer || reply.schema != REPLY || reply.fresh.is_some() {
        return Err("unexpected validator session responder".into());
    }
    let frame = handshake_frame(topology, peer, local, REPLY, &parent, &reply.material, None)?;
    validate_transport_envelope_auth(Some(&reply.auth), dir, topology, &frame)?;
    let ciphertext = STANDARD
        .decode(&reply.material)
        .map_err(|e| e.to_string())?;
    let secret = private
        .decapsulate(ciphertext.as_slice().into())
        .map_err(|e| e.to_string())?;
    Session::new(secret.as_ref(), &frame.message_id, peer.into(), link, true)
}

/// The existing handlers produce newline-delimited JSON. Seal each complete
/// answer, including typed rejections, under the connection's response key.
pub(super) struct Answer<'a, W> {
    pub(super) writer: W,
    pub(super) channel: Option<&'a mut Session>,
    pub(super) pending: Vec<u8>,
    pub(super) limit: u64,
}
impl<W: std::io::Write> std::io::Write for Answer<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let Some(channel) = self.channel.as_mut() else {
            return self.writer.write(bytes);
        };
        for part in bytes.split_inclusive(|byte| *byte == b'\n') {
            let message = part.strip_suffix(b"\n").unwrap_or(part);
            if self.pending.len().saturating_add(message.len()) as u64 > self.limit {
                return Err(std::io::Error::other(
                    "validator session answer exceeds limit",
                ));
            }
            self.pending.extend_from_slice(message);
            if part.ends_with(b"\n") {
                let encoded = channel
                    .seal(&self.pending, self.limit)
                    .map_err(std::io::Error::other)?;
                self.pending.clear();
                writeln!(self.writer, "{encoded}")?;
            }
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    mod registrations {
        include!("../../types/test_support/validator_registrations.rs");
    }

    /// One data directory holds both validators' link keys: validator-0
    /// initiates, validator-1 responds. The SLH keys are made once.
    fn net(name: &str) -> (tempfile::TempDir, NetworkTopology) {
        use std::os::unix::fs::OpenOptionsExt;
        static KEYS: std::sync::OnceLock<(postfiat_types::Genesis, ValidatorKeyFile)> =
            std::sync::OnceLock::new();
        let (genesis, keys) = KEYS.get_or_init(|| {
            let mut genesis = postfiat_types::Genesis::new_with_validator_count("hello", 2);
            genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
            let (_, members) = registrations::register(&mut genesis).unwrap();
            let validators = members
                .into_iter()
                .enumerate()
                .map(|(i, (_, _, link))| ValidatorKeyRecord {
                    node_id: format!("validator-{i}"),
                    algorithm_id: link.scheme.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&link.public_key),
                    private_key_hex: bytes_to_hex(&link.private_key),
                })
                .collect();
            (genesis, ValidatorKeyFile { validators })
        });
        let root = tempfile::Builder::new().prefix(name).tempdir().unwrap();
        let store = postfiat_storage::NodeStore::new(root.path());
        store.write_genesis(genesis).unwrap();
        store
            .write_governance(&genesis.initial_governance())
            .unwrap();
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(root.path().join("validator_link_keys.json"))
            .unwrap();
        serde_json::to_writer(file, keys).unwrap();
        let topology = NetworkTopology {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: postfiat_execution::genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            topology_id: "test".into(),
            peers: vec![],
        };
        (root, topology)
    }

    fn fresh(sent_unix_ms: u64, nonce: u8) -> Fresh {
        Fresh {
            sent_unix_ms,
            nonce: bytes_to_hex(&[nonce; HELLO_NONCE_HEX / 2]),
        }
    }

    fn hello_line(dir: &Path, topology: &NetworkTopology, fresh: Fresh) -> String {
        let mut line = None;
        let result = initiate_with(
            dir,
            topology,
            "validator-0",
            "validator-1",
            fresh,
            |hello| {
                line = Some(hello.to_owned());
                Err("captured".into())
            },
        );
        line.unwrap_or_else(|| panic!("no hello: {:?}", result.err()))
    }

    fn take_work() -> (u32, u32) {
        WORK.with(|w| w.replace((0, 0)))
    }

    fn respond(dir: &Path, topology: &NetworkTopology, line: &str, now: u64) -> Result<(), String> {
        accept_at(dir, topology, "validator-1", line, now).map(|_| ())
    }

    #[test]
    fn copied_hello_is_refused_before_any_signature_work() {
        let (root, topology) = net("hello-copy");
        let now = unix_ms_now();
        let line = hello_line(root.path(), &topology, fresh(now, 1));
        take_work();
        respond(root.path(), &topology, &line, now).unwrap();
        assert_eq!(
            take_work(),
            (1, 1),
            "the first hello is verified and answered"
        );
        for later in [now, now + 1_000, now + HELLO_MAX_SKEW_MS] {
            let error = respond(root.path(), &topology, &line, later).unwrap_err();
            assert!(error.contains("replayed"), "{error}");
            assert_eq!(
                take_work(),
                (0, 0),
                "a copy costs no verification or signature"
            );
        }
        let error =
            respond(root.path(), &topology, &line, now + HELLO_MAX_SKEW_MS + 1).unwrap_err();
        assert!(error.contains("from this node's clock"), "{error}");
    }

    #[test]
    fn hello_outside_the_window_is_refused_before_signature_work() {
        let (root, topology) = net("hello-window");
        let now = unix_ms_now();
        for sent in [now - HELLO_MAX_SKEW_MS - 1, now + HELLO_MAX_SKEW_MS + 1] {
            let line = hello_line(root.path(), &topology, fresh(sent, 2));
            take_work();
            let error = respond(root.path(), &topology, &line, now).unwrap_err();
            assert!(error.contains("from this node's clock"), "{error}");
            assert_eq!(take_work(), (0, 0));
        }
    }

    #[test]
    fn seen_hellos_are_bounded_and_expire_with_the_window() {
        let mut seen = Seen::new(2);
        let t = 1_000_000;
        seen.admit("validator-0", "a", t, t).unwrap();
        seen.admit("validator-0", "b", t + 10, t).unwrap();
        let error = seen.admit("validator-0", "c", t, t).unwrap_err();
        assert!(error.contains("full"), "{error}");
        assert!(seen.refuse_seen("a", t + HELLO_MAX_SKEW_MS).is_err());
        seen.refuse_seen("a", t + HELLO_MAX_SKEW_MS + 1).unwrap();
        assert_eq!(seen.ids.len(), 1, "only the entry past its window left");
        seen.refuse_seen("b", t + HELLO_MAX_SKEW_MS + 11).unwrap();
        assert!(seen.ids.is_empty() && seen.expiry.is_empty());
        seen.admit("validator-0", "c", t + 20, t + 20).unwrap();
    }

    #[test]
    fn per_peer_hello_rate_counts_admitted_hellos_only() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let t = 1_000_000;
        for i in 0..HELLO_RATE_BURST as u32 {
            seen.admit("validator-0", &i.to_string(), t, t).unwrap();
        }
        // A replayed id is refused before it reaches the allowance.
        assert!(seen
            .admit("validator-0", "0", t, t)
            .unwrap_err()
            .contains("replayed"));
        let error = seen.admit("validator-0", "next", t, t).unwrap_err();
        assert!(error.contains("per second"), "{error}");
        seen.admit("validator-1", "other", t, t).unwrap();
        seen.admit("validator-0", "next", t, t + 500).unwrap();
    }

    #[test]
    fn forged_hellos_do_not_use_a_peers_allowance() {
        let (root, topology) = net("hello-forged");
        let dir = root.path();
        let now = unix_ms_now();
        let line = hello_line(dir, &topology, fresh(now, 3));
        for i in 0..=HELLO_RATE_BURST as u8 {
            let mut forged: serde_json::Value = serde_json::from_str(&line).unwrap();
            forged["fresh"]["nonce"] = bytes_to_hex(&[0x80 + i; HELLO_NONCE_HEX / 2]).into();
            let error = respond(dir, &topology, &forged.to_string(), now).unwrap_err();
            assert!(error.contains("signature"), "{error}");
        }
        {
            let seen = seen_hellos(dir);
            let seen = lock(&seen);
            assert!(seen.ids.is_empty() && seen.buckets.is_empty());
        }
        take_work();
        respond(dir, &topology, &line, now).unwrap();
        for _ in 0..=HELLO_RATE_BURST as u8 {
            assert!(respond(dir, &topology, &line, now)
                .unwrap_err()
                .contains("replayed"));
        }
        assert_eq!(take_work(), (1, 1));
        let tokens = lock(&seen_hellos(dir)).buckets["validator-0"].0;
        assert_eq!(tokens, HELLO_RATE_BURST - 1.0, "copies are not counted");
        let next = hello_line(dir, &topology, fresh(now, 4));
        respond(dir, &topology, &next, now).unwrap();
    }

    #[test]
    fn reply_and_session_bind_the_whole_hello() {
        let (root, topology) = net("hello-binding");
        let dir = root.path();
        let now = unix_ms_now();
        let mut responder = None;
        let mut hello = String::new();
        let mut reply = String::new();
        let mut initiator = initiate_with(
            dir,
            &topology,
            "validator-0",
            "validator-1",
            fresh(now, 5),
            |line| {
                hello = line.to_owned();
                let (answer, session) = accept_at(dir, &topology, "validator-1", line, now)?;
                responder = Some(session);
                reply = serde_json::to_string(&answer).unwrap();
                Ok(reply.clone())
            },
        )
        .unwrap();
        let mut responder = responder.unwrap();
        let sealed = initiator.seal(b"Prepare", 100).unwrap();
        assert_eq!(responder.open(&sealed, 100).unwrap(), "Prepare");

        let hello: Handshake = serde_json::from_str(&hello).unwrap();
        let reply: Handshake = serde_json::from_str(&reply).unwrap();
        let parent = |fresh: &Fresh| {
            handshake_frame(
                &topology,
                "validator-0",
                "validator-1",
                HELLO,
                "",
                &hello.material,
                Some(fresh),
            )
            .unwrap()
            .message_id
        };
        let verify = |parent: &str| {
            let frame = handshake_frame(
                &topology,
                "validator-1",
                "validator-0",
                REPLY,
                parent,
                &reply.material,
                None,
            )
            .unwrap();
            validate_transport_envelope_auth(Some(&reply.auth), dir, &topology, &frame)
        };
        let signed = hello.fresh.clone().unwrap();
        verify(&parent(&signed)).unwrap();
        for changed in [
            Fresh {
                sent_unix_ms: signed.sent_unix_ms + 1,
                ..signed.clone()
            },
            Fresh {
                nonce: bytes_to_hex(&[6; HELLO_NONCE_HEX / 2]),
                ..signed.clone()
            },
        ] {
            assert!(
                verify(&parent(&changed)).is_err(),
                "the reply binds the hello's time and nonce"
            );
        }
    }

    #[test]
    fn old_format_hello_is_refused_with_a_clear_error() {
        let (root, topology) = net("hello-old");
        let now = unix_ms_now();
        let mut old: serde_json::Value =
            serde_json::from_str(&hello_line(root.path(), &topology, fresh(now, 7))).unwrap();
        old["schema"] = "postfiat-validator-session-mlkem1024-v1".into();
        old.as_object_mut().unwrap().remove("fresh");
        assert!(
            is_hello(old["schema"].as_str().unwrap()),
            "routed to the hello check"
        );
        take_work();
        let error = respond(root.path(), &topology, &old.to_string(), now).unwrap_err();
        assert!(
            error.contains("mlkem1024-v1` is not supported; this node accepts `postfiat-validator-session-mlkem1024-v2`"),
            "{error}"
        );
        assert_eq!(take_work(), (0, 0));
    }

    #[test]
    fn directional_records_bind_sequence_and_transcript() {
        let make =
            |client, t| Session::new(&[3; 32], t, "peer".into(), "public".into(), client).unwrap();
        let mut a = make(true, "transcript");
        let first = a.seal(b"Prepare", 100).unwrap();
        let second = a.seal(b"Precommit", 100).unwrap();
        let mut b = make(false, "transcript");
        assert_eq!(b.open(&first, 100).unwrap(), "Prepare");
        assert_eq!(b.open(&second, 100).unwrap(), "Precommit");
        assert!(b.open(&first, 100).is_err());
        assert!(make(true, "transcript").open(&first, 100).is_err());
        assert!(make(false, "different").open(&first, 100).is_err());
        assert!(make(false, "transcript").open(&second, 100).is_err());
    }

    /// The hello `from` sends to `to`, captured before any reply.
    fn hello_from(dir: &Path, topology: &NetworkTopology, from: &str, to: &str) -> String {
        let mut line = None;
        let result = initiate_with(dir, topology, from, to, fresh(unix_ms_now(), 8), |hello| {
            line = Some(hello.to_owned());
            Err("captured".into())
        });
        line.unwrap_or_else(|| panic!("no hello: {:?}", result.err()))
    }

    /// validator-0 initiates; validator-1's genuine reply is changed by
    /// `change` before validator-0 reads it.
    fn initiate_with_reply(
        dir: &Path,
        topology: &NetworkTopology,
        change: impl FnOnce(&mut serde_json::Value),
    ) -> Result<Session, String> {
        let now = unix_ms_now();
        initiate_with(
            dir,
            topology,
            "validator-0",
            "validator-1",
            fresh(now, 9),
            |line| {
                let (reply, _) = accept_at(dir, topology, "validator-1", line, now)?;
                let mut reply = serde_json::to_value(&reply).unwrap();
                change(&mut reply);
                Ok(reply.to_string())
            },
        )
    }

    #[test]
    fn hello_from_the_responder_itself_is_refused() {
        let (root, topology) = net("hello-self");
        let line = hello_from(root.path(), &topology, "validator-1", "validator-1");
        take_work();
        assert_eq!(
            respond(root.path(), &topology, &line, unix_ms_now()).unwrap_err(),
            "invalid validator session hello"
        );
        assert_eq!(take_work(), (0, 0));
    }

    #[test]
    fn oversized_hello_is_refused_before_it_is_parsed() {
        let (root, topology) = net("hello-oversized");
        let line = hello_from(root.path(), &topology, "validator-0", "validator-1");
        // Trailing whitespace keeps the JSON valid: only the size refuses it.
        let padded = format!("{line}{}", " ".repeat(MAX_HANDSHAKE_BYTES + 1 - line.len()));
        take_work();
        assert_eq!(
            respond(root.path(), &topology, &padded, unix_ms_now()).unwrap_err(),
            "validator session hello exceeds limit"
        );
        assert_eq!(take_work(), (0, 0));
        let at_limit = format!("{line}{}", " ".repeat(MAX_HANDSHAKE_BYTES - line.len()));
        respond(root.path(), &topology, &at_limit, unix_ms_now()).unwrap();
    }

    #[test]
    fn reply_whose_signature_does_not_verify_is_refused() {
        let (root, topology) = net("reply-signature");
        let error = initiate_with_reply(root.path(), &topology, |reply| {
            // Another well-formed ciphertext under the same signature.
            let mut material = STANDARD
                .decode(reply["material"].as_str().unwrap())
                .unwrap();
            material[0] ^= 1;
            reply["material"] = STANDARD.encode(material).into();
        })
        .err()
        .unwrap();
        assert_eq!(error, "transport link signature mismatch");
    }

    #[test]
    fn reply_from_another_sender_or_of_another_kind_is_refused() {
        let (root, topology) = net("reply-sender");
        type Change = fn(&mut serde_json::Value);
        let rows: [(&str, Change); 3] = [
            ("another sender", |reply| {
                reply["from"] = "validator-9".into()
            }),
            ("another schema", |reply| reply["schema"] = HELLO.into()),
            ("a hello's time and nonce", |reply| {
                reply["fresh"] = serde_json::to_value(fresh(0, 1)).unwrap()
            }),
        ];
        for (row, change) in rows {
            let error = initiate_with_reply(root.path(), &topology, change).err();
            assert_eq!(
                error.as_deref(),
                Some("unexpected validator session responder"),
                "{row}"
            );
        }
    }

    #[test]
    fn check_peer_refuses_a_peer_outside_the_roster_and_a_changed_link() {
        let (root, topology) = net("check-peer");
        let link =
            super::transport_protocol::current_session_link(root.path(), &topology, "validator-0")
                .unwrap();
        let session = |peer: &str, link: &str| {
            Session::new(&[3; 32], "t", peer.into(), link.into(), false)
                .unwrap()
                .check_peer(root.path(), &topology)
        };
        session("validator-0", &link).unwrap();
        assert_eq!(
            session("validator-9", &link).unwrap_err(),
            "transport signer is not a registered link identity"
        );
        let other =
            super::transport_protocol::current_session_link(root.path(), &topology, "validator-1")
                .unwrap();
        assert_eq!(
            session("validator-0", &other).unwrap_err(),
            "peer link changed since session establishment"
        );
    }

    #[test]
    fn link_lookup_refuses_a_topology_of_another_genesis() {
        let (root, mut topology) = net("link-domain");
        topology.genesis_hash = "0".repeat(96);
        assert_eq!(
            super::transport_protocol::current_session_link(root.path(), &topology, "validator-0")
                .unwrap_err(),
            "transport domain differs from registered link domain"
        );
    }
}
