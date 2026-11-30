//! `pflink/1`: the encrypted, mutually authenticated validator link.
//!
//! Every validator-to-validator TCP connection can run this handshake before
//! any transport frame. The shape is SIGMA-I ("sign and MAC", the pattern of
//! the TLS 1.3 and IKEv2 handshakes) with the TLS 1.3 key schedule
//! (HKDF-Extract and HKDF-Expand-Label over a running transcript hash):
//!
//! 1. `InitiatorHello` (dialer to listener): chain domain hash, clock time,
//!    a fresh nonce, both node ids, an ephemeral X25519 public key, an
//!    ephemeral ML-KEM-768 encapsulation key, and the dialer's ML-DSA-65
//!    signature over all of it. The listener checks everything cheap first
//!    (sizes, chain, names, clock window, replay cache), then verifies the
//!    signature against the key registered for the claimed node id. Only then
//!    does it do any key exchange or signing of its own: the dialer pays
//!    first.
//! 2. `ResponderHello`: the listener's ephemeral X25519 key, the ML-KEM
//!    ciphertext encapsulated to the dialer's key, the listener's ML-DSA-65
//!    signature over the transcript so far, and a Finished MAC.
//! 3. `InitiatorFinished`: the dialer's Finished MAC over the whole transcript.
//!
//! The hybrid shared secret is `ML-KEM-768 secret || X25519 secret`, in the
//! order of the `X25519MLKEM768` TLS group. Records are ChaCha20-Poly1305
//! with one key and IV per direction and the TLS 1.3 nonce construction.
//! There is no rekey: a session ends at a hard record, byte or age limit and
//! the caller dials again. The plain-English specification is
//! `docs/specs/validator-link-encryption-v1.md`.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fips203::ml_kem_768;
use fips203::traits::{Decaps, Encaps, KeyGen, SerDes};
use postfiat_crypto_provider::{
    ml_dsa_65_verify_with_context, ML_DSA_65_PUBLIC_KEY_BYTES, ML_DSA_65_SIGNATURE_BYTES,
};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::digest::{self, SHA256};
use ring::hkdf::{KeyType, Prk, Salt, HKDF_SHA256};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// The first eight bytes of every handshake message. The newline makes a
/// listener that only speaks plaintext JSON lines answer at once with a
/// parse error, so a dialer in mixed mode learns quickly that it must fall
/// back.
pub const LINK_MAGIC: &[u8; 8] = b"PFLINK1\n";
pub const LINK_PROTOCOL_VERSION: u8 = 1;
/// The ML-DSA context of both handshake signatures. A validator's signer
/// signs nothing under it but the two message shapes `is_link_signing_message`
/// accepts.
pub const LINK_SIGNATURE_CONTEXT: &[u8] = b"postfiat-l1-v2/transport-link/v1";
pub const LINK_INITIATOR_SIGN_PREFIX: &[u8] = b"postfiat-link/v1 initiator hello\0";
pub const LINK_RESPONDER_SIGN_PREFIX: &[u8] = b"postfiat-link/v1 responder hello\0";
const DOMAIN_LABEL: &[u8] = b"postfiat-link/v1 domain\0";
const KEY_SCHEDULE_SALT_LABEL: &[u8] = b"postfiat-link/v1 handshake salt";
const HKDF_LABEL_PREFIX: &[u8] = b"pflink1 ";

const MSG_INITIATOR_HELLO: u8 = 1;
const MSG_RESPONDER_HELLO: u8 = 2;
const MSG_INITIATOR_FINISHED: u8 = 3;
const HEADER_BYTES: usize = 8 + 1 + 1 + 4;
pub const MAX_NODE_ID_BYTES: usize = 64;
const X25519_PUBLIC_BYTES: usize = 32;
const HASH_BYTES: usize = 32;
const NONCE_BYTES: usize = 32;
const MLKEM_EK_BYTES: usize = ml_kem_768::EK_LEN;
const MLKEM_CT_BYTES: usize = ml_kem_768::CT_LEN;
const INITIATOR_HELLO_FIXED_BYTES: usize = HASH_BYTES
    + 8
    + NONCE_BYTES
    + 1
    + 1
    + X25519_PUBLIC_BYTES
    + MLKEM_EK_BYTES
    + ML_DSA_65_SIGNATURE_BYTES;
const INITIATOR_HELLO_MAX_BYTES: usize = INITIATOR_HELLO_FIXED_BYTES + 2 * MAX_NODE_ID_BYTES;
const RESPONDER_HELLO_BYTES: usize =
    X25519_PUBLIC_BYTES + MLKEM_CT_BYTES + ML_DSA_65_SIGNATURE_BYTES + HASH_BYTES;
const INITIATOR_FINISHED_BYTES: usize = HASH_BYTES;

/// Largest plaintext carried by one record, as in TLS.
pub const MAX_RECORD_PLAINTEXT: usize = 16 * 1024;
const RECORD_HEADER_BYTES: usize = 4;
const RECORD_TAG_BYTES: usize = 16;
const MAX_RECORD_CIPHERTEXT: usize = MAX_RECORD_PLAINTEXT + 1 + RECORD_TAG_BYTES;
const MIN_RECORD_CIPHERTEXT: usize = 1 + RECORD_TAG_BYTES;
const CONTENT_DATA: u8 = 0x17;
const CONTENT_CLOSE: u8 = 0x15;

/// How a node uses the link. `Off` is the plaintext protocol of every
/// release before this one. `Mixed` is for one release while a network
/// moves: a listener accepts both, a dialer tries the link first and falls
/// back to plaintext only when the peer answers in plaintext. `Required`
/// accepts and dials nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkMode {
    #[default]
    Off,
    Mixed,
    Required,
}

impl LinkMode {
    pub fn is_off(&self) -> bool {
        *self == LinkMode::Off
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            LinkMode::Off => "off",
            LinkMode::Mixed => "mixed",
            LinkMode::Required => "required",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(LinkMode::Off),
            "mixed" => Ok(LinkMode::Mixed),
            "required" => Ok(LinkMode::Required),
            other => Err(format!(
                "link encryption mode `{other}` is not one of off, mixed, required"
            )),
        }
    }
}

/// Hard limits of one session. The session refuses to seal or open a record
/// past any of them; the caller drops the connection and dials again, which
/// runs a fresh handshake with fresh ephemeral keys.
#[derive(Debug, Clone, Copy)]
pub struct LinkSessionLimits {
    pub max_records_per_direction: u64,
    pub max_bytes_per_direction: u64,
    pub max_age: Duration,
}

impl Default for LinkSessionLimits {
    fn default() -> Self {
        Self {
            // ChaCha20-Poly1305 has a 96-bit nonce; this stays far inside it.
            max_records_per_direction: 1 << 32,
            max_bytes_per_direction: 1 << 40,
            max_age: Duration::from_secs(24 * 60 * 60),
        }
    }
}

/// Signs as the local validator with ML-DSA-65 under
/// `LINK_SIGNATURE_CONTEXT`. Implemented by the node over its validator
/// signer, so a node run with a separate signer process never loads the key.
pub trait LinkSigner: Send + Sync {
    fn sign_link(&self, message: &[u8]) -> Result<Vec<u8>, String>;
}

/// What both sides must agree on before any key exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDomain {
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
}

impl LinkDomain {
    pub fn hash(&self) -> [u8; HASH_BYTES] {
        let mut context = digest::Context::new(&SHA256);
        context.update(DOMAIN_LABEL);
        for part in [self.chain_id.as_bytes(), self.genesis_hash.as_bytes()] {
            context.update(&(part.len() as u32).to_be_bytes());
            context.update(part);
        }
        context.update(&self.protocol_version.to_be_bytes());
        let mut out = [0u8; HASH_BYTES];
        out.copy_from_slice(context.finish().as_ref());
        out
    }
}

/// The local side of a handshake.
pub struct LinkConfig<'a> {
    pub domain: &'a LinkDomain,
    pub local_node_id: &'a str,
    pub signer: &'a dyn LinkSigner,
    /// The validators this node talks to, by node id, with the ML-DSA-65
    /// public key registered for each. Anyone else is refused.
    pub peer_keys: &'a BTreeMap<String, Vec<u8>>,
    pub limits: LinkSessionLimits,
    /// Whole-handshake deadline.
    pub handshake_timeout: Duration,
    /// How far the dialer's clock may be from the listener's.
    pub max_clock_skew: Duration,
}

pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_MAX_CLOCK_SKEW: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkErrorKind {
    /// The peer answered with a plaintext JSON line: it does not speak the
    /// link. Only a mixed-mode dialer acts on this.
    PeerSpokePlaintext,
    /// The peer is not who it must be, or broke the protocol.
    Refused,
    /// The listener's admission limits turned the connection away.
    Throttled,
    /// The socket failed or the deadline passed.
    Io,
    /// A local failure: randomness, the signer.
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkError {
    pub kind: LinkErrorKind,
    pub message: String,
}

impl LinkError {
    fn new(kind: LinkErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    fn refused(message: impl Into<String>) -> Self {
        Self::new(LinkErrorKind::Refused, message)
    }
    fn io(context: &str, error: io::Error) -> Self {
        Self::new(LinkErrorKind::Io, format!("{context}: {error}"))
    }
    fn local(message: impl Into<String>) -> Self {
        Self::new(LinkErrorKind::Local, message)
    }
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "validator link: {}", self.message)
    }
}

impl std::error::Error for LinkError {}

/// The signer accepts exactly these messages under `LINK_SIGNATURE_CONTEXT`:
/// one of the two role prefixes followed by a 32-byte transcript hash.
pub fn is_link_signing_message(message: &[u8]) -> bool {
    [LINK_INITIATOR_SIGN_PREFIX, LINK_RESPONDER_SIGN_PREFIX]
        .iter()
        .any(|prefix| message.len() == prefix.len() + HASH_BYTES && message.starts_with(prefix))
}

/// A socket the handshake can put a deadline on.
pub trait LinkTransport: Read + Write {
    fn set_io_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl LinkTransport for TcpStream {
    fn set_io_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(timeout)?;
        self.set_write_timeout(timeout)
    }
}

struct Deadline(Instant);

impl Deadline {
    fn remaining(&self) -> Result<Duration, LinkError> {
        let left = self.0.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(LinkError::new(
                LinkErrorKind::Io,
                "handshake deadline passed",
            ));
        }
        Ok(left)
    }
}

/// Reads exactly `out.len()` bytes, re-arming the socket timeout to what is
/// left of the deadline before every read, so a peer that trickles bytes
/// cannot stretch the handshake past it.
fn read_exact_by<S: LinkTransport>(
    stream: &mut S,
    out: &mut [u8],
    deadline: &Deadline,
    context: &str,
) -> Result<(), LinkError> {
    let mut filled = 0;
    while filled < out.len() {
        stream
            .set_io_timeout(Some(deadline.remaining()?))
            .map_err(|error| LinkError::io(context, error))?;
        match stream.read(&mut out[filled..]) {
            Ok(0) => {
                return Err(LinkError::new(
                    LinkErrorKind::Io,
                    format!("{context}: peer closed the connection"),
                ))
            }
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(LinkError::io(context, error)),
        }
    }
    Ok(())
}

fn write_all_by<S: LinkTransport>(
    stream: &mut S,
    bytes: &[u8],
    deadline: &Deadline,
    context: &str,
) -> Result<(), LinkError> {
    stream
        .set_io_timeout(Some(deadline.remaining()?))
        .map_err(|error| LinkError::io(context, error))?;
    stream
        .write_all(bytes)
        .and_then(|_| stream.flush())
        .map_err(|error| LinkError::io(context, error))
}

fn header(message_type: u8, body_len: usize) -> [u8; HEADER_BYTES] {
    let mut out = [0u8; HEADER_BYTES];
    out[..8].copy_from_slice(LINK_MAGIC);
    out[8] = LINK_PROTOCOL_VERSION;
    out[9] = message_type;
    out[10..].copy_from_slice(&(body_len as u32).to_be_bytes());
    out
}

/// Reads one handshake message and returns its full bytes (header and body).
/// The body length must lie in `min..=max` before anything is allocated.
fn read_message<S: LinkTransport>(
    stream: &mut S,
    expected_type: u8,
    min: usize,
    max: usize,
    deadline: &Deadline,
    context: &str,
) -> Result<Vec<u8>, LinkError> {
    let mut head = [0u8; HEADER_BYTES];
    read_exact_by(stream, &mut head[..1], deadline, context)?;
    if head[0] == b'{' {
        return Err(LinkError::new(
            LinkErrorKind::PeerSpokePlaintext,
            format!("{context}: peer answered with a plaintext frame"),
        ));
    }
    read_exact_by(stream, &mut head[1..], deadline, context)?;
    if &head[..8] != LINK_MAGIC {
        return Err(LinkError::refused(format!("{context}: not a link message")));
    }
    if head[8] != LINK_PROTOCOL_VERSION {
        return Err(LinkError::refused(format!(
            "{context}: link version {} is not supported",
            head[8]
        )));
    }
    if head[9] != expected_type {
        return Err(LinkError::refused(format!(
            "{context}: expected message type {expected_type}, got {}",
            head[9]
        )));
    }
    let len = u32::from_be_bytes([head[10], head[11], head[12], head[13]]) as usize;
    if len < min || len > max {
        return Err(LinkError::refused(format!(
            "{context}: message body of {len} bytes is out of bounds"
        )));
    }
    let mut message = vec![0u8; HEADER_BYTES + len];
    message[..HEADER_BYTES].copy_from_slice(&head);
    read_exact_by(stream, &mut message[HEADER_BYTES..], deadline, context)?;
    Ok(message)
}

fn sha256(parts: &[&[u8]]) -> [u8; HASH_BYTES] {
    let mut context = digest::Context::new(&SHA256);
    for part in parts {
        context.update(part);
    }
    let mut out = [0u8; HASH_BYTES];
    out.copy_from_slice(context.finish().as_ref());
    out
}

struct OutLen(usize);

impl KeyType for OutLen {
    fn len(&self) -> usize {
        self.0
    }
}

/// HKDF-Expand-Label of RFC 8446 section 7.1, with the label prefix
/// `pflink1 ` in place of `tls13 `.
fn expand_label(
    secret: &Prk,
    label: &[u8],
    context: &[u8],
    out: &mut [u8],
) -> Result<(), LinkError> {
    let length = (out.len() as u16).to_be_bytes();
    let label_len = [(HKDF_LABEL_PREFIX.len() + label.len()) as u8];
    let context_len = [context.len() as u8];
    let info: [&[u8]; 6] = [
        &length,
        &label_len,
        HKDF_LABEL_PREFIX,
        label,
        &context_len,
        context,
    ];
    secret
        .expand(&info, OutLen(out.len()))
        .and_then(|okm| okm.fill(out))
        .map_err(|_| LinkError::local("HKDF expand failed"))
}

/// Derive-Secret of RFC 8446 section 7.1, as bytes.
fn derive_secret_bytes(
    secret: &Prk,
    label: &[u8],
    transcript_hash: &[u8],
) -> Result<Zeroizing<[u8; HASH_BYTES]>, LinkError> {
    let mut out = Zeroizing::new([0u8; HASH_BYTES]);
    expand_label(secret, label, transcript_hash, &mut out[..])?;
    Ok(out)
}

fn derive_secret(secret: &Prk, label: &[u8], transcript_hash: &[u8]) -> Result<Prk, LinkError> {
    let out = derive_secret_bytes(secret, label, transcript_hash)?;
    Ok(Prk::new_less_safe(HKDF_SHA256, &out[..]))
}

struct HandshakeSecrets {
    initiator_finished: hmac::Key,
    responder_finished: hmac::Key,
    master: Prk,
}

/// The TLS 1.3 shaped schedule:
/// `hs = HKDF-Extract(salt, mlkem_ss || x25519_ss)`;
/// `i hs`, `r hs` = Derive-Secret(hs, label, TH_kex);
/// Finished keys from those; `master = HKDF-Extract(Derive-Secret(hs,
/// "derived", ""), 0)`.
fn handshake_secrets(
    mlkem_secret: &[u8; 32],
    x25519_secret: &[u8],
    th_kex: &[u8; HASH_BYTES],
) -> Result<HandshakeSecrets, LinkError> {
    let mut ikm = Zeroizing::new(Vec::with_capacity(64));
    ikm.extend_from_slice(mlkem_secret);
    ikm.extend_from_slice(x25519_secret);
    let salt = sha256(&[KEY_SCHEDULE_SALT_LABEL]);
    let handshake = Salt::new(HKDF_SHA256, &salt).extract(&ikm);
    let initiator_hs = derive_secret(&handshake, b"i hs", th_kex)?;
    let responder_hs = derive_secret(&handshake, b"r hs", th_kex)?;
    let mut key = Zeroizing::new([0u8; HASH_BYTES]);
    expand_label(&initiator_hs, b"finished", &[], &mut key[..])?;
    let initiator_finished = hmac::Key::new(hmac::HMAC_SHA256, &key[..]);
    expand_label(&responder_hs, b"finished", &[], &mut key[..])?;
    let responder_finished = hmac::Key::new(hmac::HMAC_SHA256, &key[..]);
    let empty_hash = sha256(&[]);
    let derived = derive_secret_bytes(&handshake, b"derived", &empty_hash)?;
    let master = Salt::new(HKDF_SHA256, &derived[..]).extract(&[0u8; HASH_BYTES]);
    Ok(HandshakeSecrets {
        initiator_finished,
        responder_finished,
        master,
    })
}

struct Direction {
    key: LessSafeKey,
    iv: [u8; 12],
    records: u64,
    bytes: u64,
}

impl Direction {
    fn from_secret(secret: &Prk) -> Result<Self, LinkError> {
        let mut key = Zeroizing::new([0u8; 32]);
        expand_label(secret, b"key", &[], &mut key[..])?;
        let mut iv = [0u8; 12];
        expand_label(secret, b"iv", &[], &mut iv)?;
        let unbound = UnboundKey::new(&CHACHA20_POLY1305, &key[..])
            .map_err(|_| LinkError::local("record key setup failed"))?;
        Ok(Self {
            key: LessSafeKey::new(unbound),
            iv,
            records: 0,
            bytes: 0,
        })
    }

    /// TLS 1.3 per-record nonce: the IV XOR the 64-bit record number.
    fn nonce(&self) -> Nonce {
        let mut nonce = self.iv;
        for (byte, seq) in nonce[4..].iter_mut().zip(self.records.to_be_bytes()) {
            *byte ^= seq;
        }
        Nonce::assume_unique_for_key(nonce)
    }
}

fn traffic_directions(
    master: &Prk,
    th_final: &[u8; HASH_BYTES],
) -> Result<(Direction, Direction, [u8; HASH_BYTES]), LinkError> {
    let initiator = Direction::from_secret(&derive_secret(master, b"i ap traffic", th_final)?)?;
    let responder = Direction::from_secret(&derive_secret(master, b"r ap traffic", th_final)?)?;
    let mut session_id = [0u8; HASH_BYTES];
    expand_label(master, b"session id", th_final, &mut session_id)?;
    Ok((initiator, responder, session_id))
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            elapsed.as_millis().min(u128::from(u64::MAX)) as u64
        })
}

fn random_bytes<const N: usize>(rng: &SystemRandom) -> Result<[u8; N], LinkError> {
    let mut out = [0u8; N];
    rng.fill(&mut out)
        .map_err(|_| LinkError::local("system randomness failed"))?;
    Ok(out)
}

fn check_node_id(label: &str, node_id: &str) -> Result<(), LinkError> {
    if node_id.is_empty() || node_id.len() > MAX_NODE_ID_BYTES {
        return Err(LinkError::refused(format!(
            "{label} node id must be 1 to {MAX_NODE_ID_BYTES} bytes"
        )));
    }
    Ok(())
}

fn peer_key<'a>(
    peer_keys: &'a BTreeMap<String, Vec<u8>>,
    node_id: &str,
) -> Result<&'a [u8], LinkError> {
    let key = peer_keys.get(node_id).ok_or_else(|| {
        LinkError::refused(format!("`{node_id}` is not in the active validator set"))
    })?;
    if key.len() != ML_DSA_65_PUBLIC_KEY_BYTES {
        return Err(LinkError::refused(format!(
            "registered key for `{node_id}` is not an ML-DSA-65 public key"
        )));
    }
    Ok(key)
}

fn sign(
    signer: &dyn LinkSigner,
    prefix: &[u8],
    hash: &[u8; HASH_BYTES],
) -> Result<Vec<u8>, LinkError> {
    let mut message = Vec::with_capacity(prefix.len() + HASH_BYTES);
    message.extend_from_slice(prefix);
    message.extend_from_slice(hash);
    let signature = signer
        .sign_link(&message)
        .map_err(|error| LinkError::local(format!("link signer failed: {error}")))?;
    if signature.len() != ML_DSA_65_SIGNATURE_BYTES {
        return Err(LinkError::local(
            "link signer returned a signature of the wrong size",
        ));
    }
    Ok(signature)
}

fn verify(public_key: &[u8], prefix: &[u8], hash: &[u8; HASH_BYTES], signature: &[u8]) -> bool {
    let mut message = Vec::with_capacity(prefix.len() + HASH_BYTES);
    message.extend_from_slice(prefix);
    message.extend_from_slice(hash);
    ml_dsa_65_verify_with_context(public_key, &message, signature, LINK_SIGNATURE_CONTEXT)
}

/// The parsed `InitiatorHello`.
struct InitiatorHello<'a> {
    domain_hash: &'a [u8],
    timestamp_ms: u64,
    initiator_id: &'a str,
    responder_id: &'a str,
    x25519_public: &'a [u8],
    mlkem_ek: &'a [u8],
    /// Everything before the signature; what the signature covers.
    signed_part: &'a [u8],
    signature: &'a [u8],
}

struct Cursor<'a> {
    body: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], LinkError> {
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.body.len())
            .ok_or_else(|| LinkError::refused("initiator hello is truncated"))?;
        let slice = &self.body[self.at..end];
        self.at = end;
        Ok(slice)
    }
}

fn parse_initiator_hello(message: &[u8]) -> Result<InitiatorHello<'_>, LinkError> {
    let mut cursor = Cursor {
        body: &message[HEADER_BYTES..],
        at: 0,
    };
    let domain_hash = cursor.take(HASH_BYTES)?;
    let timestamp_ms = u64::from_be_bytes(cursor.take(8)?.try_into().expect("8 bytes"));
    let _nonce = cursor.take(NONCE_BYTES)?;
    let initiator_len = cursor.take(1)?[0] as usize;
    let initiator_id = cursor.take(initiator_len)?;
    let responder_len = cursor.take(1)?[0] as usize;
    let responder_id = cursor.take(responder_len)?;
    let x25519_public = cursor.take(X25519_PUBLIC_BYTES)?;
    let mlkem_ek = cursor.take(MLKEM_EK_BYTES)?;
    let signature = cursor.take(ML_DSA_65_SIGNATURE_BYTES)?;
    if cursor.at != cursor.body.len() {
        return Err(LinkError::refused("initiator hello has trailing bytes"));
    }
    let initiator_id = std::str::from_utf8(initiator_id)
        .map_err(|_| LinkError::refused("initiator node id is not UTF-8"))?;
    let responder_id = std::str::from_utf8(responder_id)
        .map_err(|_| LinkError::refused("responder node id is not UTF-8"))?;
    check_node_id("initiator", initiator_id)?;
    check_node_id("responder", responder_id)?;
    Ok(InitiatorHello {
        domain_hash,
        timestamp_ms,
        initiator_id,
        responder_id,
        x25519_public,
        mlkem_ek,
        signed_part: &message[..message.len() - ML_DSA_65_SIGNATURE_BYTES],
        signature,
    })
}

/// Runs the dialer side over a connected stream. On success every later
/// byte on `stream` goes through the returned session.
pub fn initiate<S: LinkTransport>(
    mut stream: S,
    config: &LinkConfig<'_>,
    responder_id: &str,
) -> Result<LinkSession<S>, LinkError> {
    let deadline = Deadline(Instant::now() + config.handshake_timeout);
    check_node_id("local", config.local_node_id)?;
    check_node_id("responder", responder_id)?;
    let responder_key = peer_key(config.peer_keys, responder_id)?.to_vec();
    let rng = SystemRandom::new();
    let x25519_private = EphemeralPrivateKey::generate(&X25519, &rng)
        .map_err(|_| LinkError::local("X25519 key generation failed"))?;
    let x25519_public = x25519_private
        .compute_public_key()
        .map_err(|_| LinkError::local("X25519 public key failed"))?;
    let (mlkem_ek, mlkem_dk) = ml_kem_768::KG::try_keygen()
        .map_err(|error| LinkError::local(format!("ML-KEM key generation failed: {error}")))?;
    let nonce: [u8; NONCE_BYTES] = random_bytes(&rng)?;

    let local_id = config.local_node_id.as_bytes();
    let body_len = INITIATOR_HELLO_FIXED_BYTES + local_id.len() + responder_id.len();
    let mut hello = Vec::with_capacity(HEADER_BYTES + body_len);
    hello.extend_from_slice(&header(MSG_INITIATOR_HELLO, body_len));
    hello.extend_from_slice(&config.domain.hash());
    hello.extend_from_slice(&now_unix_ms().to_be_bytes());
    hello.extend_from_slice(&nonce);
    hello.push(local_id.len() as u8);
    hello.extend_from_slice(local_id);
    hello.push(responder_id.len() as u8);
    hello.extend_from_slice(responder_id.as_bytes());
    hello.extend_from_slice(x25519_public.as_ref());
    hello.extend_from_slice(&mlkem_ek.into_bytes());
    let hello_hash = sha256(&[&hello]);
    let signature = sign(config.signer, LINK_INITIATOR_SIGN_PREFIX, &hello_hash)?;
    hello.extend_from_slice(&signature);
    debug_assert_eq!(hello.len(), HEADER_BYTES + body_len);
    write_all_by(&mut stream, &hello, &deadline, "send initiator hello")?;

    let reply = read_message(
        &mut stream,
        MSG_RESPONDER_HELLO,
        RESPONDER_HELLO_BYTES,
        RESPONDER_HELLO_BYTES,
        &deadline,
        "read responder hello",
    )?;
    let body = &reply[HEADER_BYTES..];
    let (peer_x25519, rest) = body.split_at(X25519_PUBLIC_BYTES);
    let (ciphertext, rest) = rest.split_at(MLKEM_CT_BYTES);
    let (responder_signature, responder_finished) = rest.split_at(ML_DSA_65_SIGNATURE_BYTES);
    let kex_end = HEADER_BYTES + X25519_PUBLIC_BYTES + MLKEM_CT_BYTES;
    let th_kex = sha256(&[&hello, &reply[..kex_end]]);
    if !verify(
        &responder_key,
        LINK_RESPONDER_SIGN_PREFIX,
        &th_kex,
        responder_signature,
    ) {
        return Err(LinkError::refused(format!(
            "responder signature does not verify under the key registered for `{responder_id}`"
        )));
    }
    let ciphertext = ml_kem_768::CipherText::try_from_bytes(
        ciphertext.try_into().expect("fixed ciphertext length"),
    )
    .map_err(|error| LinkError::refused(format!("ML-KEM ciphertext invalid: {error}")))?;
    let mlkem_secret = Zeroizing::new(
        mlkem_dk
            .try_decaps(&ciphertext)
            .map_err(|error| LinkError::refused(format!("ML-KEM decapsulation failed: {error}")))?
            .into_bytes(),
    );
    let x25519_secret = agreement::agree_ephemeral(
        x25519_private,
        &UnparsedPublicKey::new(&X25519, peer_x25519),
        |secret| Zeroizing::new(secret.to_vec()),
    )
    .map_err(|_| LinkError::refused("X25519 agreement failed"))?;
    let secrets = handshake_secrets(&mlkem_secret, &x25519_secret, &th_kex)?;
    let th_signed = sha256(&[&hello, &reply[..reply.len() - HASH_BYTES]]);
    hmac::verify(&secrets.responder_finished, &th_signed, responder_finished)
        .map_err(|_| LinkError::refused("responder Finished MAC does not verify"))?;

    let th_final = sha256(&[&hello, &reply]);
    let finished = hmac::sign(&secrets.initiator_finished, &th_final);
    let mut message = Vec::with_capacity(HEADER_BYTES + INITIATOR_FINISHED_BYTES);
    message.extend_from_slice(&header(MSG_INITIATOR_FINISHED, INITIATOR_FINISHED_BYTES));
    message.extend_from_slice(finished.as_ref());
    write_all_by(&mut stream, &message, &deadline, "send initiator finished")?;

    let (send, recv, session_id) = traffic_directions(&secrets.master, &th_final)?;
    Ok(LinkSession::new(
        stream,
        send,
        recv,
        responder_id.to_string(),
        session_id,
        config.limits,
    ))
}

/// Admission and flood limits for the listening side.
#[derive(Debug, Clone, Copy)]
pub struct LinkAdmissionLimits {
    /// Unauthenticated connections in progress from sources that are listed
    /// in the topology.
    pub max_pending_listed: usize,
    /// Unauthenticated connections in progress from every other source.
    pub max_pending_unlisted: usize,
    /// Unauthenticated connections in progress from one source address.
    pub max_pending_per_source: usize,
    /// ML-DSA verifications running at once, across all sources.
    pub max_concurrent_verifications: usize,
    /// A source may fail this many signature checks in a burst ...
    pub failure_burst: f64,
    /// ... and earns back this many per second.
    pub failure_refill_per_second: f64,
    /// Sources tracked for failures; beyond it an unknown unlisted source is
    /// refused verification until entries age out.
    pub max_tracked_sources: usize,
    /// Accepted hellos remembered to refuse a replay.
    pub max_replay_entries: usize,
}

impl Default for LinkAdmissionLimits {
    fn default() -> Self {
        Self {
            max_pending_listed: 64,
            max_pending_unlisted: 32,
            max_pending_per_source: 8,
            max_concurrent_verifications: 4,
            failure_burst: 8.0,
            failure_refill_per_second: 1.0,
            max_tracked_sources: 4096,
            max_replay_entries: 262_144,
        }
    }
}

#[derive(Debug, Default)]
struct SourceState {
    pending: usize,
    failure_tokens: f64,
    refilled_at: Option<Instant>,
}

#[derive(Debug, Default)]
struct GuardState {
    pending_listed: usize,
    pending_unlisted: usize,
    sources: HashMap<IpAddr, SourceState>,
    /// Hash of an accepted initiator hello (without its signature) and when
    /// it may be forgotten (unix ms).
    replay: HashMap<[u8; HASH_BYTES], u64>,
}

/// Counters a listener reports.
#[derive(Debug, Default)]
pub struct LinkGuardStats {
    pub refused_at_admission: AtomicU64,
    pub refused_at_handshake: AtomicU64,
    pub signature_checks: AtomicU64,
    pub sessions: AtomicU64,
}

/// Shared by every accepted connection of one listener.
pub struct LinkResponderGuard {
    limits: LinkAdmissionLimits,
    state: Mutex<GuardState>,
    verifications: (Mutex<usize>, Condvar),
    pub stats: LinkGuardStats,
}

/// Holds one unauthenticated-connection slot until dropped.
pub struct PendingPermit {
    guard: Arc<LinkResponderGuard>,
    source: IpAddr,
    listed: bool,
}

impl Drop for PendingPermit {
    fn drop(&mut self) {
        if let Ok(mut state) = self.guard.state.lock() {
            if self.listed {
                state.pending_listed = state.pending_listed.saturating_sub(1);
            } else {
                state.pending_unlisted = state.pending_unlisted.saturating_sub(1);
            }
            if let Some(source) = state.sources.get_mut(&self.source) {
                source.pending = source.pending.saturating_sub(1);
            }
        }
    }
}

struct VerifyPermit<'a> {
    guard: &'a LinkResponderGuard,
}

impl Drop for VerifyPermit<'_> {
    fn drop(&mut self) {
        let (slots, available) = &self.guard.verifications;
        if let Ok(mut slots) = slots.lock() {
            *slots += 1;
            available.notify_one();
        }
    }
}

impl LinkResponderGuard {
    pub fn new(limits: LinkAdmissionLimits) -> Arc<Self> {
        Arc::new(Self {
            limits,
            state: Mutex::new(GuardState::default()),
            verifications: (
                Mutex::new(limits.max_concurrent_verifications.max(1)),
                Condvar::new(),
            ),
            stats: LinkGuardStats::default(),
        })
    }

    /// Called right after `accept`, before reading a byte. Never blocks.
    /// `listed` is whether the source address is a peer's address in the
    /// topology; listed and unlisted sources have separate pools so that
    /// strangers cannot fill the slots validators need.
    pub fn admit(self: &Arc<Self>, source: IpAddr, listed: bool) -> Option<PendingPermit> {
        let mut state = self.state.lock().ok()?;
        let pool_full = if listed {
            state.pending_listed >= self.limits.max_pending_listed
        } else {
            state.pending_unlisted >= self.limits.max_pending_unlisted
        };
        let source_pending = state.sources.get(&source).map_or(0, |entry| entry.pending);
        if pool_full || source_pending >= self.limits.max_pending_per_source {
            drop(state);
            self.stats
                .refused_at_admission
                .fetch_add(1, Ordering::Relaxed);
            return None;
        }
        if !state.sources.contains_key(&source) {
            if state.sources.len() >= self.limits.max_tracked_sources {
                Self::prune_sources(&mut state, &self.limits);
            }
            if state.sources.len() >= self.limits.max_tracked_sources && !listed {
                drop(state);
                self.stats
                    .refused_at_admission
                    .fetch_add(1, Ordering::Relaxed);
                return None;
            }
            state.sources.insert(
                source,
                SourceState {
                    failure_tokens: self.limits.failure_burst,
                    ..SourceState::default()
                },
            );
        }
        if listed {
            state.pending_listed += 1;
        } else {
            state.pending_unlisted += 1;
        }
        if let Some(entry) = state.sources.get_mut(&source) {
            entry.pending += 1;
        }
        Some(PendingPermit {
            guard: Arc::clone(self),
            source,
            listed,
        })
    }

    fn prune_sources(state: &mut GuardState, limits: &LinkAdmissionLimits) {
        let now = Instant::now();
        state.sources.retain(|_, entry| {
            let refilled = entry.refilled_at.map_or(limits.failure_burst, |at| {
                entry.failure_tokens
                    + now.duration_since(at).as_secs_f64() * limits.failure_refill_per_second
            });
            entry.pending > 0 || refilled < limits.failure_burst
        });
    }

    fn has_failure_budget(&self, source: IpAddr) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let Some(entry) = state.sources.get_mut(&source) else {
            // Not admitted through `admit` (a direct caller): nothing failed yet.
            return true;
        };
        if let Some(at) = entry.refilled_at {
            let now = Instant::now();
            entry.failure_tokens = (entry.failure_tokens
                + now.duration_since(at).as_secs_f64() * self.limits.failure_refill_per_second)
                .min(self.limits.failure_burst);
            entry.refilled_at = Some(now);
        }
        entry.failure_tokens >= 1.0
    }

    fn record_failure(&self, source: IpAddr) {
        if let Ok(mut state) = self.state.lock() {
            if let Some(entry) = state.sources.get_mut(&source) {
                entry.failure_tokens = (entry.failure_tokens - 1.0).max(0.0);
                entry.refilled_at = Some(Instant::now());
            }
        }
    }

    fn begin_verification(&self, deadline: &Deadline) -> Result<VerifyPermit<'_>, LinkError> {
        let (slots, available) = &self.verifications;
        let mut slots = slots
            .lock()
            .map_err(|_| LinkError::local("verification slots poisoned"))?;
        while *slots == 0 {
            let (next, _) = available
                .wait_timeout(slots, deadline.remaining()?)
                .map_err(|_| LinkError::local("verification slots poisoned"))?;
            slots = next;
        }
        *slots -= 1;
        Ok(VerifyPermit { guard: self })
    }

    /// True if this hello is new; remembers it until its timestamp leaves
    /// the clock window.
    fn remember_hello(
        &self,
        hello_hash: [u8; HASH_BYTES],
        forget_at_ms: u64,
        now_ms: u64,
    ) -> Result<bool, LinkError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| LinkError::local("replay cache poisoned"))?;
        if state.replay.contains_key(&hello_hash) {
            return Ok(false);
        }
        if state.replay.len() >= self.limits.max_replay_entries {
            state.replay.retain(|_, forget_at| *forget_at > now_ms);
            if state.replay.len() >= self.limits.max_replay_entries {
                return Err(LinkError::new(
                    LinkErrorKind::Throttled,
                    "replay cache is full",
                ));
            }
        }
        state.replay.insert(hello_hash, forget_at_ms);
        Ok(true)
    }
}

/// Runs the listener side over an accepted stream. `permit` comes from
/// `LinkResponderGuard::admit`; the caller drops it once this returns.
pub fn respond<S: LinkTransport>(
    mut stream: S,
    config: &LinkConfig<'_>,
    guard: &LinkResponderGuard,
    source: IpAddr,
) -> Result<LinkSession<S>, LinkError> {
    let result = respond_inner(&mut stream, config, guard, source);
    match result {
        Ok((send, recv, peer, session_id)) => {
            guard.stats.sessions.fetch_add(1, Ordering::Relaxed);
            Ok(LinkSession::new(
                stream,
                send,
                recv,
                peer,
                session_id,
                config.limits,
            ))
        }
        Err(error) => {
            guard
                .stats
                .refused_at_handshake
                .fetch_add(1, Ordering::Relaxed);
            Err(error)
        }
    }
}

fn respond_inner<S: LinkTransport>(
    stream: &mut S,
    config: &LinkConfig<'_>,
    guard: &LinkResponderGuard,
    source: IpAddr,
) -> Result<(Direction, Direction, String, [u8; HASH_BYTES]), LinkError> {
    let deadline = Deadline(Instant::now() + config.handshake_timeout);
    // Cheap checks, in order, before any public-key operation.
    let hello = read_message(
        stream,
        MSG_INITIATOR_HELLO,
        INITIATOR_HELLO_FIXED_BYTES + 2,
        INITIATOR_HELLO_MAX_BYTES,
        &deadline,
        "read initiator hello",
    )?;
    let parsed = parse_initiator_hello(&hello)?;
    if parsed.domain_hash != config.domain.hash() {
        return Err(LinkError::refused(
            "initiator is on a different chain, genesis or protocol version",
        ));
    }
    if parsed.responder_id != config.local_node_id {
        return Err(LinkError::refused(format!(
            "initiator dialed `{}`, this is `{}`",
            parsed.responder_id, config.local_node_id
        )));
    }
    if parsed.initiator_id == config.local_node_id {
        return Err(LinkError::refused("initiator claims this node's own id"));
    }
    let initiator_key = peer_key(config.peer_keys, parsed.initiator_id)?;
    let now_ms = now_unix_ms();
    let skew_ms = config.max_clock_skew.as_millis().min(u128::from(u64::MAX)) as u64;
    if parsed.timestamp_ms.abs_diff(now_ms) > skew_ms {
        return Err(LinkError::refused(
            "initiator hello time is outside the clock window",
        ));
    }
    let hello_hash = sha256(&[parsed.signed_part]);
    if guard
        .state
        .lock()
        .map_err(|_| LinkError::local("replay cache poisoned"))?
        .replay
        .contains_key(&hello_hash)
    {
        return Err(LinkError::refused("initiator hello is a replay"));
    }
    if !guard.has_failure_budget(source) {
        return Err(LinkError::new(
            LinkErrorKind::Throttled,
            "source has failed too many signature checks",
        ));
    }
    // The first expensive step: one ML-DSA verification, bounded in
    // concurrency and, per source, in failures.
    {
        let _permit = guard.begin_verification(&deadline)?;
        guard.stats.signature_checks.fetch_add(1, Ordering::Relaxed);
        if !verify(
            initiator_key,
            LINK_INITIATOR_SIGN_PREFIX,
            &hello_hash,
            parsed.signature,
        ) {
            guard.record_failure(source);
            return Err(LinkError::refused(format!(
                "initiator signature does not verify under the key registered for `{}`",
                parsed.initiator_id
            )));
        }
    }
    if !guard.remember_hello(
        hello_hash,
        parsed.timestamp_ms.saturating_add(skew_ms),
        now_ms,
    )? {
        return Err(LinkError::refused("initiator hello is a replay"));
    }
    let initiator_id = parsed.initiator_id.to_string();

    // The initiator has proven who it is. Now do the key exchange.
    let encaps_key = ml_kem_768::EncapsKey::try_from_bytes(
        parsed
            .mlkem_ek
            .try_into()
            .expect("fixed encapsulation key length"),
    )
    .map_err(|error| LinkError::refused(format!("ML-KEM encapsulation key invalid: {error}")))?;
    let (mlkem_secret, ciphertext) = encaps_key
        .try_encaps()
        .map_err(|error| LinkError::local(format!("ML-KEM encapsulation failed: {error}")))?;
    let mlkem_secret = Zeroizing::new(mlkem_secret.into_bytes());
    let rng = SystemRandom::new();
    let x25519_private = EphemeralPrivateKey::generate(&X25519, &rng)
        .map_err(|_| LinkError::local("X25519 key generation failed"))?;
    let x25519_public = x25519_private
        .compute_public_key()
        .map_err(|_| LinkError::local("X25519 public key failed"))?;
    let x25519_secret = agreement::agree_ephemeral(
        x25519_private,
        &UnparsedPublicKey::new(&X25519, parsed.x25519_public),
        |secret| Zeroizing::new(secret.to_vec()),
    )
    .map_err(|_| LinkError::refused("X25519 agreement failed"))?;

    let mut reply = Vec::with_capacity(HEADER_BYTES + RESPONDER_HELLO_BYTES);
    reply.extend_from_slice(&header(MSG_RESPONDER_HELLO, RESPONDER_HELLO_BYTES));
    reply.extend_from_slice(x25519_public.as_ref());
    reply.extend_from_slice(&ciphertext.into_bytes());
    let th_kex = sha256(&[&hello, &reply]);
    let secrets = handshake_secrets(&mlkem_secret, &x25519_secret, &th_kex)?;
    let signature = sign(config.signer, LINK_RESPONDER_SIGN_PREFIX, &th_kex)?;
    reply.extend_from_slice(&signature);
    let th_signed = sha256(&[&hello, &reply]);
    reply.extend_from_slice(hmac::sign(&secrets.responder_finished, &th_signed).as_ref());
    write_all_by(stream, &reply, &deadline, "send responder hello")?;

    let finished = read_message(
        stream,
        MSG_INITIATOR_FINISHED,
        INITIATOR_FINISHED_BYTES,
        INITIATOR_FINISHED_BYTES,
        &deadline,
        "read initiator finished",
    )?;
    let th_final = sha256(&[&hello, &reply]);
    hmac::verify(
        &secrets.initiator_finished,
        &th_final,
        &finished[HEADER_BYTES..],
    )
    .map_err(|_| LinkError::refused("initiator Finished MAC does not verify"))?;
    let (initiator_dir, responder_dir, session_id) =
        traffic_directions(&secrets.master, &th_final)?;
    Ok((responder_dir, initiator_dir, initiator_id, session_id))
}

/// An established session: a `Read + Write` stream of plaintext over
/// authenticated, encrypted records. Writes are buffered until `flush` or a
/// full record. Any record that fails authentication poisons the session:
/// every later read and write fails and the caller must drop the connection.
pub struct LinkSession<S> {
    inner: S,
    send: Direction,
    recv: Direction,
    peer_node_id: String,
    session_id: [u8; HASH_BYTES],
    limits: LinkSessionLimits,
    started: Instant,
    raw: Vec<u8>,
    plain: Vec<u8>,
    plain_at: usize,
    pending_write: Vec<u8>,
    peer_closed: bool,
    poisoned: Option<String>,
}

/// Shows who the session is with and its public id, never key material.
impl<S> std::fmt::Debug for LinkSession<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkSession")
            .field("peer_node_id", &self.peer_node_id)
            .field("poisoned", &self.poisoned)
            .finish_non_exhaustive()
    }
}

impl<S: Read + Write> LinkSession<S> {
    fn new(
        inner: S,
        send: Direction,
        recv: Direction,
        peer_node_id: String,
        session_id: [u8; HASH_BYTES],
        limits: LinkSessionLimits,
    ) -> Self {
        Self {
            inner,
            send,
            recv,
            peer_node_id,
            session_id,
            limits,
            started: Instant::now(),
            raw: Vec::new(),
            plain: Vec::new(),
            plain_at: 0,
            pending_write: Vec::new(),
            peer_closed: false,
            poisoned: None,
        }
    }

    /// The authenticated node id of the other side.
    pub fn peer_node_id(&self) -> &str {
        &self.peer_node_id
    }

    /// A public, per-session identifier for logs (derived from the master
    /// secret and transcript; reveals nothing about the keys).
    pub fn session_id_hex(&self) -> String {
        self.session_id
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub fn get_ref(&self) -> &S {
        &self.inner
    }

    pub fn get_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    fn poison(&mut self, reason: &str) -> io::Error {
        self.poisoned = Some(reason.to_string());
        self.pending_write.clear();
        self.plain.clear();
        self.plain_at = 0;
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("validator link: {reason}"),
        )
    }

    fn check_poisoned(&self) -> io::Result<()> {
        match &self.poisoned {
            Some(reason) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("validator link session is closed: {reason}"),
            )),
            None => Ok(()),
        }
    }

    fn within_limits(&self, direction: &Direction, plaintext_len: usize) -> bool {
        direction.records < self.limits.max_records_per_direction
            && direction.bytes.saturating_add(plaintext_len as u64)
                <= self.limits.max_bytes_per_direction
            && self.started.elapsed() <= self.limits.max_age
    }

    fn seal_record(&mut self, content_type: u8, data_len: usize) -> io::Result<()> {
        if !self.within_limits(&self.send, data_len) {
            return Err(self.poison("session limit reached; open a new connection"));
        }
        let mut record = Vec::with_capacity(RECORD_HEADER_BYTES + data_len + 1 + RECORD_TAG_BYTES);
        let ciphertext_len = data_len + 1 + RECORD_TAG_BYTES;
        let head = (ciphertext_len as u32).to_be_bytes();
        record.extend_from_slice(&head);
        record.extend_from_slice(&self.pending_write[..data_len]);
        record.push(content_type);
        let mut body = record.split_off(RECORD_HEADER_BYTES);
        let nonce = self.send.nonce();
        let sealed = self
            .send
            .key
            .seal_in_place_append_tag(nonce, Aad::from(head), &mut body);
        if sealed.is_err() {
            return Err(self.poison("record seal failed"));
        }
        record.extend_from_slice(&body);
        self.send.records += 1;
        self.send.bytes += data_len as u64;
        self.pending_write.drain(..data_len);
        self.inner.write_all(&record)
    }

    /// Reads and opens one record into the plaintext buffer. `Ok(false)` is
    /// a clean end of stream at a record boundary. A timeout keeps the bytes
    /// already read, so the record can be finished by a later call.
    fn fill_record(&mut self) -> io::Result<bool> {
        loop {
            if self.raw.len() >= RECORD_HEADER_BYTES {
                let head: [u8; RECORD_HEADER_BYTES] =
                    self.raw[..RECORD_HEADER_BYTES].try_into().expect("header");
                let len = u32::from_be_bytes(head) as usize;
                if !(MIN_RECORD_CIPHERTEXT..=MAX_RECORD_CIPHERTEXT).contains(&len) {
                    return Err(self.poison("record length out of bounds"));
                }
                if self.raw.len() >= RECORD_HEADER_BYTES + len {
                    let mut body: Vec<u8> =
                        self.raw[RECORD_HEADER_BYTES..RECORD_HEADER_BYTES + len].to_vec();
                    self.raw.drain(..RECORD_HEADER_BYTES + len);
                    let plaintext_len = len - RECORD_TAG_BYTES - 1;
                    if !self.within_limits(&self.recv, plaintext_len) {
                        return Err(self.poison("peer exceeded the session limit"));
                    }
                    let nonce = self.recv.nonce();
                    let opened =
                        match self
                            .recv
                            .key
                            .open_in_place(nonce, Aad::from(head), &mut body)
                        {
                            Ok(opened) => opened.len(),
                            Err(_) => return Err(self.poison("record failed authentication")),
                        };
                    body.truncate(opened);
                    self.recv.records += 1;
                    self.recv.bytes += plaintext_len as u64;
                    let content_type = body.pop().expect("content type byte");
                    match content_type {
                        CONTENT_DATA => {
                            // Drop what was already read so the buffer holds
                            // at most the unread data of the current line.
                            self.plain.drain(..self.plain_at);
                            self.plain_at = 0;
                            self.plain.extend_from_slice(&body);
                            return Ok(true);
                        }
                        CONTENT_CLOSE => {
                            self.peer_closed = true;
                            return Ok(false);
                        }
                        _ => return Err(self.poison("unknown record content type")),
                    }
                }
            }
            let mut chunk = [0u8; 8192];
            let want = if self.raw.len() < RECORD_HEADER_BYTES {
                RECORD_HEADER_BYTES - self.raw.len()
            } else {
                let len = u32::from_be_bytes(self.raw[..4].try_into().expect("header")) as usize;
                (RECORD_HEADER_BYTES + len - self.raw.len()).min(chunk.len())
            };
            match self.inner.read(&mut chunk[..want]) {
                Ok(0) if self.raw.is_empty() => return Ok(false),
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "validator link: connection closed inside a record",
                    ))
                }
                Ok(read) => self.raw.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// Reads one newline-terminated line, at most `max_bytes` long, leaving
    /// anything after the newline buffered. `Ok(None)` is end of stream
    /// before any byte of a line.
    pub fn read_line_bounded(&mut self, max_bytes: u64) -> io::Result<Option<Vec<u8>>> {
        self.check_poisoned()?;
        loop {
            let buffered = &self.plain[self.plain_at..];
            if let Some(newline) = buffered.iter().position(|byte| *byte == b'\n') {
                if newline as u64 + 1 > max_bytes {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("exceeded {max_bytes} bytes"),
                    ));
                }
                let line = buffered[..=newline].to_vec();
                self.plain_at += newline + 1;
                return Ok(Some(line));
            }
            if buffered.len() as u64 > max_bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("exceeded {max_bytes} bytes"),
                ));
            }
            if self.peer_closed || !self.fill_record()? {
                if self.plain_at == self.plain.len() {
                    return Ok(None);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "missing newline terminator",
                ));
            }
        }
    }

    /// Sends a close record so the peer can tell a clean end from a cut.
    pub fn close(&mut self) -> io::Result<()> {
        self.check_poisoned()?;
        self.flush()?;
        self.seal_record(CONTENT_CLOSE, 0)?;
        self.inner.flush()
    }
}

impl<S: Read + Write> Read for LinkSession<S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.check_poisoned()?;
        if self.plain_at == self.plain.len() && (self.peer_closed || !self.fill_record()?) {
            return Ok(0);
        }
        let available = &self.plain[self.plain_at..];
        let count = available.len().min(out.len());
        out[..count].copy_from_slice(&available[..count]);
        self.plain_at += count;
        Ok(count)
    }
}

impl<S: Read + Write> Write for LinkSession<S> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.check_poisoned()?;
        self.pending_write.extend_from_slice(data);
        while self.pending_write.len() >= MAX_RECORD_PLAINTEXT {
            self.seal_record(CONTENT_DATA, MAX_RECORD_PLAINTEXT)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.check_poisoned()?;
        while !self.pending_write.is_empty() {
            let len = self.pending_write.len().min(MAX_RECORD_PLAINTEXT);
            self.seal_record(CONTENT_DATA, len)?;
        }
        self.inner.flush()
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
