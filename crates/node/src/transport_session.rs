//! A profile vote connection authenticates its ephemeral ML-KEM exchange
//! with the registered SLH link keys. Prepare and Precommit share that session.
use super::*;
use aws_lc_rs::{aead, digest, hkdf, kem};
use base64::engine::general_purpose::STANDARD;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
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
const HELLO_RATE_PER_SECOND: u64 = 2;
const HELLO_RATE_BURST: u64 = 32;
/// The allowance is kept as nanoseconds of monotonic time, so refill is exact
/// integer arithmetic: one hello costs this much credit.
const HELLO_COST_NS: u64 = 1_000_000_000 / HELLO_RATE_PER_SECOND;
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
///
/// The memory is per responder process: a process that restarts within the
/// window can accept a still-valid copy once more. That costs one reply
/// signature per restart and gives the sender no session.
///
/// `pruned_through_ms` is the largest expiry actually pruned. Every hello
/// whose expiry is at or below it is refused. Whatever the scheduling of
/// threads, a pruned id cannot be admitted again as long as the clock reads
/// no more than the window below its largest earlier reading. The watermark
/// follows real hello times, not the responder's clock. After a forward step
/// that is corrected without a reset, the watermark can be up to the window
/// ahead of the corrected clock, so hellos signed before the correction (a
/// peer whose clock is behind, or delayed in transit) can be refused for up
/// to one window.
///
/// If the watermark is more than the window ahead of the clock (only after a
/// backward jump larger than the window, or several steps adding up to it),
/// the watermark is cleared. Copies of hellos pruned before the jump can then
/// be accepted once more inside the new window, like after a restart: one
/// reply signature each, charged to the peer's allowance, and no session for
/// the sender. Ids still remembered stay refused; they leave by expiry as
/// usual.
///
/// `in_flight` holds ids between the early check and admission, so copies
/// arriving together cost one verification; every exit path releases the id.
struct Seen {
    ids: HashSet<String>,
    in_flight: HashSet<String>,
    expiry: BTreeSet<(u64, String)>,
    /// Per peer: credit in nanoseconds and the monotonic time it was counted.
    buckets: HashMap<String, (u64, Instant)>,
    pruned_through_ms: u64,
    max: usize,
    burst: u64,
}

impl Seen {
    fn new(max: usize) -> Self {
        Self {
            ids: HashSet::new(),
            in_flight: HashSet::new(),
            expiry: BTreeSet::new(),
            buckets: HashMap::new(),
            pruned_through_ms: 0,
            max,
            burst: HELLO_RATE_BURST,
        }
    }

    fn capacity_ns(&self) -> u64 {
        self.burst.saturating_mul(HELLO_COST_NS)
    }

    /// Drops expired ids, raising the watermark, and buckets that are full
    /// again.
    fn forget_expired(&mut self, now_ms: u64, mono: Instant) {
        if self.pruned_through_ms > now_ms.saturating_add(HELLO_MAX_SKEW_MS) {
            self.pruned_through_ms = 0;
        }
        while let Some(first) = self.expiry.first().filter(|(at, _)| *at < now_ms).cloned() {
            self.pruned_through_ms = self.pruned_through_ms.max(first.0);
            self.expiry.remove(&first);
            self.ids.remove(&first.1);
        }
        let capacity = self.capacity_ns();
        self.buckets
            .retain(|_, (credit, last)| refilled(*credit, *last, mono, capacity) < capacity);
    }

    /// Refuses a hello whose window is already pruned, or one already
    /// admitted.
    fn refuse_seen(
        &mut self,
        id: &str,
        sent_ms: u64,
        now_ms: u64,
        mono: Instant,
    ) -> Result<(), String> {
        self.forget_expired(now_ms, mono);
        if sent_ms.saturating_add(HELLO_MAX_SKEW_MS) <= self.pruned_through_ms {
            return Err(format!(
                "validator session hello sent at {sent_ms} ms is outside the window: \
                 this node has pruned hellos through {} ms",
                self.pruned_through_ms
            ));
        }
        if self.ids.contains(id) {
            return Err("validator session hello replayed".into());
        }
        Ok(())
    }

    /// The early check: also refuses a copy of a hello still being verified,
    /// and marks this one as in flight until its `InFlight` is dropped.
    fn begin(&mut self, id: &str, sent_ms: u64, now_ms: u64, mono: Instant) -> Result<(), String> {
        self.refuse_seen(id, sent_ms, now_ms, mono)?;
        if !self.in_flight.insert(id.to_owned()) {
            return Err("validator session hello replayed".into());
        }
        Ok(())
    }

    /// Called only once the hello's signature has verified.
    fn admit(
        &mut self,
        peer: &str,
        id: &str,
        sent_ms: u64,
        now_ms: u64,
        mono: Instant,
    ) -> Result<(), String> {
        self.refuse_seen(id, sent_ms, now_ms, mono)?;
        if self.ids.len() >= self.max {
            return Err("validator session hello memory is full; retry later".into());
        }
        let capacity = self.capacity_ns();
        let (credit, last) = self
            .buckets
            .entry(peer.to_owned())
            .or_insert((capacity, mono));
        *credit = refilled(*credit, *last, mono, capacity);
        *last = (*last).max(mono);
        if *credit < HELLO_COST_NS {
            return Err(format!(
                "validator session hellos from `{}` exceed {HELLO_RATE_PER_SECOND} per second",
                transport_text(peer, TRANSPORT_KIND_BYTES)
            ));
        }
        *credit -= HELLO_COST_NS;
        self.ids.insert(id.to_owned());
        self.expiry
            .insert((sent_ms.saturating_add(HELLO_MAX_SKEW_MS), id.to_owned()));
        Ok(())
    }
}

/// Releases a hello's in-flight mark on every exit from `accept_at`.
struct InFlight<'a> {
    seen: &'a Mutex<Seen>,
    id: &'a str,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        lock(self.seen).in_flight.remove(self.id);
    }
}

fn refilled(credit: u64, last: Instant, mono: Instant, capacity: u64) -> u64 {
    let elapsed = mono.saturating_duration_since(last).as_nanos();
    u64::try_from(u128::from(credit).saturating_add(elapsed))
        .unwrap_or(u64::MAX)
        .min(capacity)
}

fn outside_window(sent_ms: u64, now_ms: u64) -> String {
    format!(
        "validator session hello sent at {sent_ms} ms is more than \
         {HELLO_MAX_SKEW_MS} ms from this node's clock {now_ms} ms"
    )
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
    accept_at(dir, topology, local, line, unix_ms_now, Instant::now)
}

/// Everything before the signature check is cheap: size, schema, the time
/// window and the seen-hello memory. Only a verified hello is remembered and
/// counted against its peer, before the responder signs its reply.
///
/// The first arrival of a hello wins: a copy delivered before the genuine one
/// takes its place, the genuine one is refused as replayed, and the initiator
/// retries with a new hello. The same holds for a copy that arrives while the
/// first is still being verified: it is refused as replayed without its own
/// verification, and if the first fails, a later copy is checked again.
///
/// `wall` and `mono` are read under the lock for the memory and the
/// allowance; the stateless skew check reads `wall` once before.
fn accept_at(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    line: &str,
    wall: impl Fn() -> u64,
    mono: impl Fn() -> Instant,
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
    let now_ms = wall();
    if now_ms.abs_diff(fresh.sent_unix_ms) > HELLO_MAX_SKEW_MS {
        return Err(outside_window(fresh.sent_unix_ms, now_ms));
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
    {
        let mut state = lock(&seen);
        let (now_ms, mono) = (wall(), mono());
        state.begin(&frame.message_id, fresh.sent_unix_ms, now_ms, mono)?;
    }
    let flight = InFlight {
        seen: &seen,
        id: &frame.message_id,
    };
    let link = super::transport_protocol::current_session_link(dir, topology, &hello.from)?;
    #[cfg(test)]
    WORK.with(|w| w.set((w.get().0 + 1, w.get().1)));
    validate_transport_envelope_auth(Some(&hello.auth), dir, topology, &frame)?;
    let admitted = {
        let mut state = lock(&seen);
        let (now_ms, mono) = (wall(), mono());
        state.admit(
            &hello.from,
            &frame.message_id,
            fresh.sent_unix_ms,
            now_ms,
            mono,
        )
    };
    drop(flight);
    admitted?;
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
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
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

    /// The monotonic clock moves with the injected wall time.
    fn mono_at(now: u64) -> Instant {
        static BASE: std::sync::OnceLock<(Instant, u64)> = std::sync::OnceLock::new();
        let (base, t0) =
            BASE.get_or_init(|| (Instant::now(), unix_ms_now() - 10 * HELLO_MAX_SKEW_MS));
        *base + std::time::Duration::from_millis(now - t0)
    }

    fn ms(n: u64) -> std::time::Duration {
        std::time::Duration::from_millis(n)
    }

    fn respond(dir: &Path, topology: &NetworkTopology, line: &str, now: u64) -> Result<(), String> {
        accept_at(dir, topology, "validator-1", line, || now, || mono_at(now)).map(|_| ())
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
        let (t, m) = (1_000_000, Instant::now());
        seen.admit("validator-0", "a", t, t, m).unwrap();
        seen.admit("validator-0", "b", t + 10, t, m).unwrap();
        let error = seen.admit("validator-0", "c", t, t, m).unwrap_err();
        assert!(error.contains("full"), "{error}");
        let error = seen
            .refuse_seen("a", t, t + HELLO_MAX_SKEW_MS, m)
            .unwrap_err();
        assert!(error.contains("replayed"), "{error}");
        let later = t + HELLO_MAX_SKEW_MS + 1;
        seen.refuse_seen("x", later, later, m).unwrap();
        assert_eq!(seen.ids.len(), 1, "only the entry past its window left");
        let later = t + HELLO_MAX_SKEW_MS + 11;
        seen.refuse_seen("x", later, later, m).unwrap();
        assert!(seen.ids.is_empty() && seen.expiry.is_empty());
        seen.admit("validator-0", "c", later, later, m).unwrap();
    }

    #[test]
    fn per_peer_hello_rate_counts_admitted_hellos_only() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let (t, m) = (1_000_000, Instant::now());
        for i in 0..HELLO_RATE_BURST {
            seen.admit("validator-0", &i.to_string(), t, t, m).unwrap();
        }
        // A replayed id is refused before it reaches the allowance.
        assert!(seen
            .admit("validator-0", "0", t, t, m)
            .unwrap_err()
            .contains("replayed"));
        let error = seen.admit("validator-0", "next", t, t, m).unwrap_err();
        assert!(error.contains("per second"), "{error}");
        seen.admit("validator-1", "other", t, t, m).unwrap();
        seen.admit("validator-0", "next", t, t, m + ms(500))
            .unwrap();
    }

    #[test]
    fn admit_after_a_prune_cannot_readmit_a_copy() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let (t, m) = (1_000_000, Instant::now());
        seen.admit("validator-0", "h", t, t, m).unwrap();
        // One thread, its clock past the window of `h`, prunes it while another
        // thread that read its clock at the last moment of the window is still
        // verifying a copy of `h`.
        let past = t + HELLO_MAX_SKEW_MS + 1;
        seen.refuse_seen("other", past, past, m).unwrap();
        assert!(seen.ids.is_empty(), "`h` was pruned");
        let error = seen
            .admit("validator-0", "h", t, t + HELLO_MAX_SKEW_MS, m)
            .unwrap_err();
        assert!(error.contains("outside the window"), "{error}");
        assert!(seen.ids.is_empty());
    }

    #[test]
    fn backward_clock_step_cannot_reopen_a_pruned_hello() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let (t, m) = (1_000_000, Instant::now());
        seen.admit("validator-0", "h", t, t, m).unwrap();
        let past = t + HELLO_MAX_SKEW_MS + 1;
        seen.refuse_seen("other", past, past, m).unwrap();
        // The wall clock steps back to inside the window of `h`.
        let stepped = t + 1_000;
        let error = seen.refuse_seen("h", t, stepped, m).unwrap_err();
        assert!(error.contains("outside the window"), "{error}");
        let error = seen
            .admit("validator-0", "h", t, stepped, m + ms(1))
            .unwrap_err();
        assert!(error.contains("outside the window"), "{error}");
    }

    #[test]
    fn forward_clock_step_then_correction_accepts_new_hellos() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let (t, m) = (1_000_000, Instant::now());
        seen.admit("validator-0", "h", t, t, m).unwrap();
        // The clock is an hour ahead: `h` is pruned.
        let wrong = t + 3_600_000;
        seen.refuse_seen("other", wrong, wrong, m).unwrap();
        assert!(seen.ids.is_empty(), "`h` was pruned");
        // Corrected: a new hello is accepted, the copy of `h` is not.
        let corrected = t + 5_000;
        seen.admit("validator-0", "new", corrected, corrected, m + ms(1))
            .unwrap();
        let error = seen
            .admit("validator-0", "h", t, corrected, m + ms(2))
            .unwrap_err();
        assert!(error.contains("outside the window"), "{error}");
    }

    #[test]
    fn clock_correction_larger_than_the_window_resets_the_memory() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let (t, m) = (1_000_000, Instant::now());
        // The clock, and the peer's, are an hour ahead: a hello signed at that
        // time is admitted and then pruned against the wrong clock.
        let wrong = t + 3_600_000;
        seen.admit("validator-0", "w", wrong, wrong, m).unwrap();
        let later = wrong + HELLO_MAX_SKEW_MS + 1;
        seen.refuse_seen("other", later, later, m).unwrap();
        assert_eq!(seen.pruned_through_ms, wrong + HELLO_MAX_SKEW_MS);
        // Corrected: a new genuine hello is accepted at once.
        let corrected = t + 5_000;
        seen.admit("validator-0", "new", corrected, corrected, m + ms(1))
            .unwrap();
        assert_eq!(seen.pruned_through_ms, 0, "reset like a restart");
    }

    #[test]
    fn backward_jump_larger_than_the_window_keeps_unexpired_ids() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let (t, m) = (1_000_000, Instant::now());
        let wrong = t + HELLO_MAX_SKEW_MS + 10_000;
        seen.admit("validator-0", "a", wrong, wrong, m).unwrap();
        // Later on the wrong clock: `a` is pruned, `h` is admitted.
        let later = wrong + HELLO_MAX_SKEW_MS + 1;
        seen.admit("validator-0", "h", wrong + 1, later, m + ms(1))
            .unwrap();
        assert!(seen.pruned_through_ms > 0 && seen.ids.contains("h"));
        // Corrected by between one and two windows: the watermark is
        // cleared, `h` is still remembered and its copy, which would also
        // pass the skew check, is refused.
        let corrected = t + 15_000;
        assert!(later - corrected > HELLO_MAX_SKEW_MS && later - corrected < 2 * HELLO_MAX_SKEW_MS);
        assert!(wrong + 1 - corrected <= HELLO_MAX_SKEW_MS);
        let error = seen
            .admit("validator-0", "h", wrong + 1, corrected, m + ms(2))
            .unwrap_err();
        assert!(error.contains("replayed"), "{error}");
        assert_eq!(seen.pruned_through_ms, 0);
        seen.admit("validator-0", "new", corrected, corrected, m + ms(3))
            .unwrap();
    }

    #[test]
    fn stalled_admit_reads_a_fresh_clock() {
        let (root, topology) = net("hello-stall");
        let dir = root.path();
        let t = unix_ms_now();
        let line = hello_line(dir, &topology, fresh(t + HELLO_MAX_SKEW_MS, 41));
        let seen = seen_hellos(dir);
        let watermark = t + HELLO_MAX_SKEW_MS * 3 / 2;
        let reads = std::cell::Cell::new(0);
        // The first read is taken before a stall; meanwhile another thread,
        // on the same correct clock, prunes through `watermark`.
        let wall = || {
            reads.set(reads.get() + 1);
            if reads.get() > 1 {
                return watermark + 2;
            }
            let mut state = lock(&seen);
            let sent = t + HELLO_MAX_SKEW_MS / 2;
            state
                .admit("validator-2", "p", sent, sent, mono_at(sent))
                .unwrap();
            state
                .refuse_seen("x", watermark + 1, watermark + 1, mono_at(watermark + 1))
                .unwrap();
            t
        };
        accept_at(dir, &topology, "validator-1", &line, wall, || {
            mono_at(watermark + 2)
        })
        .unwrap();
        assert_eq!(
            lock(&seen).pruned_through_ms,
            watermark,
            "no reset with a correct clock"
        );
        assert_eq!(reads.get(), 3, "read under the lock in `begin` and `admit`");
    }

    #[test]
    fn copy_of_a_hello_in_flight_is_refused_before_verification() {
        let (root, topology) = net("hello-in-flight");
        let dir = root.path();
        let now = unix_ms_now();
        let line = hello_line(dir, &topology, fresh(now, 40));
        let hello: Handshake = serde_json::from_str(&line).unwrap();
        let id = handshake_frame(
            &topology,
            "validator-0",
            "validator-1",
            HELLO,
            "",
            &hello.material,
            hello.fresh.as_ref(),
        )
        .unwrap()
        .message_id;
        let seen = seen_hellos(dir);
        // The first copy is held between the early check and admission.
        lock(&seen).begin(&id, now, now, mono_at(now)).unwrap();
        let first = InFlight {
            seen: &seen,
            id: &id,
        };
        take_work();
        let error = respond(dir, &topology, &line, now).unwrap_err();
        assert!(error.contains("replayed"), "{error}");
        assert_eq!(take_work(), (0, 0), "the second copy is not verified");
        // The first fails verification and releases the id.
        drop(first);
        assert!(lock(&seen).in_flight.is_empty());
        // A copy with a broken signature releases it too.
        let mut broken: serde_json::Value = serde_json::from_str(&line).unwrap();
        broken["auth"]["signature_hex"] = "00".into();
        respond(dir, &topology, &broken.to_string(), now).unwrap_err();
        assert!(lock(&seen).in_flight.is_empty() && lock(&seen).ids.is_empty());
        respond(dir, &topology, &line, now).unwrap();
        assert_eq!(take_work(), (2, 1));
        assert!(lock(&seen).in_flight.is_empty());
    }

    #[test]
    fn refill_from_short_intervals_is_exact() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        seen.burst = 1;
        let (t, m) = (1_000_000, Instant::now());
        seen.admit("validator-0", "0", t, t, m).unwrap();
        // Ten steps of 50 ms make exactly one hello at 2 per second; as f64
        // tokens of 0.1 each they sum to 0.999...
        for i in 1..10 {
            let error = seen
                .admit("validator-0", &i.to_string(), t, t, m + ms(50 * i))
                .unwrap_err();
            assert!(error.contains("per second"), "{error}");
        }
        seen.admit("validator-0", "10", t, t, m + ms(500)).unwrap();
    }

    #[test]
    fn buckets_full_again_are_dropped() {
        let mut seen = Seen::new(HELLO_SEEN_MAX);
        let (t, m) = (1_000_000, Instant::now());
        seen.admit("validator-0", "a", t, t, m).unwrap();
        seen.admit("validator-1", "b", t, t, m + ms(400)).unwrap();
        seen.refuse_seen("x", t, t, m + ms(499)).unwrap();
        assert_eq!(seen.buckets.len(), 2, "neither bucket is full yet");
        seen.refuse_seen("x", t, t, m + ms(500)).unwrap();
        assert_eq!(
            seen.buckets.keys().collect::<Vec<_>>(),
            ["validator-1"],
            "a full bucket holds nothing"
        );
        seen.refuse_seen("x", t, t, m + ms(900)).unwrap();
        assert!(seen.buckets.is_empty());
    }

    #[test]
    fn window_edges_are_inclusive_for_a_first_hello() {
        let (root, topology) = net("hello-edges");
        let dir = root.path();
        let now = unix_ms_now();
        let cases = [
            (now - HELLO_MAX_SKEW_MS, true),
            (now + HELLO_MAX_SKEW_MS, true),
            (now - HELLO_MAX_SKEW_MS - 1, false),
            (now + HELLO_MAX_SKEW_MS + 1, false),
        ];
        for (i, (sent, accepted)) in cases.into_iter().enumerate() {
            let line = hello_line(dir, &topology, fresh(sent, 20 + i as u8));
            let result = respond(dir, &topology, &line, now);
            assert_eq!(
                result.is_ok(),
                accepted,
                "sent {sent}, now {now}: {result:?}"
            );
        }
    }

    #[test]
    fn per_peer_limit_verifies_but_does_not_sign_beyond_the_burst() {
        let (root, topology) = net("hello-limit");
        let dir = root.path();
        let now = unix_ms_now();
        lock(&seen_hellos(dir)).burst = 2;
        let lines: Vec<_> = (0..3)
            .map(|i| hello_line(dir, &topology, fresh(now, 30 + i)))
            .collect();
        for line in &lines[..2] {
            take_work();
            respond(dir, &topology, line, now).unwrap();
            assert_eq!(take_work(), (1, 1));
        }
        take_work();
        let error = respond(dir, &topology, &lines[2], now).unwrap_err();
        assert!(error.contains("per second"), "{error}");
        assert_eq!(take_work(), (1, 0), "verified, not answered");
        let later = now + 1_000 / HELLO_RATE_PER_SECOND;
        let next = hello_line(dir, &topology, fresh(later, 33));
        take_work();
        respond(dir, &topology, &next, later).unwrap();
        assert_eq!(take_work(), (1, 1), "accepted after the refill time");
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
        let credit = lock(&seen_hellos(dir)).buckets["validator-0"].0;
        assert_eq!(
            credit,
            (HELLO_RATE_BURST - 1) * HELLO_COST_NS,
            "copies are not counted"
        );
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
                let (answer, session) =
                    accept_at(dir, &topology, "validator-1", line, || now, || mono_at(now))?;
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
            error.contains(
                "mlkem1024-v1` is not supported; \
                 this node accepts `postfiat-validator-session-mlkem1024-v2`"
            ),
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
}
