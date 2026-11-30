//! `pflink/1`: the encrypted, mutually authenticated validator link.
//!
//! A custom handshake modelled on the TLS 1.3 key schedule. It has had one
//! internal security review; before outside validators rely on it, it needs
//! an outside cryptographic review and a formal model. The plain-English
//! specification, with test vectors, is
//! `docs/specs/validator-link-encryption-v1.md`.
//!
//! Five messages, dialer (D) and listener (L):
//!
//! 1. `Hello` D->L: chain domain hash, highest version D speaks, D's nonce,
//!    both node ids, D's ephemeral X25519 and ML-KEM-768 public keys. No
//!    signature. L checks only cheap things (sizes, chain, names).
//! 2. `Challenge` L->D: L's fresh nonce and a cookie, an HMAC under L's
//!    secret over D's address, a 30-second time bucket, the nonce and the
//!    hash of message 1. L keeps no table entry for it.
//! 3. `Auth` D->L: the nonce and cookie echoed, and D's ML-DSA-65 signature
//!    over the transcript so far (messages 1 and 2, and the echo). L checks
//!    the cookie, then one signature check. Only after that does L do key
//!    exchange or sign: the dialer pays first.
//! 4. `Accept` L->D: L's ephemeral X25519 key, the ML-KEM ciphertext to D's
//!    key, L's signature over the transcript through the ciphertext, and L's
//!    Finished MAC.
//! 5. `Finished` D->L: D's Finished MAC over messages 1 to 4.
//!
//! The pattern is a signed ephemeral Diffie-Hellman with a listener
//! challenge (the IKEv2 cookie / TLS HelloRetryRequest cookie idea),
//! signatures over the running transcript and key-confirmation MACs, with
//! the TLS 1.3 key schedule. It is not SIGMA-I: node ids travel in clear.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv6Addr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use fips203::ml_kem_768;
use fips203::traits::{Decaps, Encaps, KeyGen, SerDes};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use postfiat_crypto_provider::{
    ml_dsa_65_verify_with_context, ML_DSA_65_PUBLIC_KEY_BYTES, ML_DSA_65_SIGNATURE_BYTES,
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret as X25519Secret};
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;

/// The first eight bytes of every handshake message. The newline makes a
/// listener that only speaks plaintext JSON lines answer at once with a
/// parse error, so a dialer in mixed mode learns quickly that it must fall
/// back.
pub const LINK_MAGIC: &[u8; 8] = b"PFLINK1\n";
/// The handshake version this code speaks, and the highest it speaks.
pub const LINK_PROTOCOL_VERSION: u8 = 1;
pub const LINK_MAX_SUPPORTED_VERSION: u8 = 1;
/// The ML-DSA context of both handshake signatures. A validator's signer
/// signs nothing under it but the two message shapes `is_link_signing_message`
/// accepts.
pub const LINK_SIGNATURE_CONTEXT: &[u8] = b"postfiat-l1-v2/transport-link/v1";
pub const LINK_INITIATOR_SIGN_PREFIX: &[u8] = b"postfiat-link/v1 initiator hello\0";
pub const LINK_RESPONDER_SIGN_PREFIX: &[u8] = b"postfiat-link/v1 responder hello\0";
const DOMAIN_LABEL: &[u8] = b"postfiat-link/v1 domain\0";
const KEY_SCHEDULE_SALT_LABEL: &[u8] = b"postfiat-link/v1 handshake salt";
const COOKIE_LABEL: &[u8] = b"pflink1 cookie";
const HKDF_LABEL_PREFIX: &[u8] = b"pflink1 ";

const MSG_HELLO: u8 = 1;
const MSG_CHALLENGE: u8 = 2;
const MSG_AUTH: u8 = 3;
const MSG_ACCEPT: u8 = 4;
const MSG_FINISHED: u8 = 5;
const MSG_VERSION_REFUSED: u8 = 0x7f;
const HEADER_BYTES: usize = 8 + 1 + 1 + 4;
pub const MAX_NODE_ID_BYTES: usize = 64;
const X25519_PUBLIC_BYTES: usize = 32;
const HASH_BYTES: usize = 32;
const NONCE_BYTES: usize = 32;
const COOKIE_BYTES: usize = 32;
const MLKEM_EK_BYTES: usize = ml_kem_768::EK_LEN;
const MLKEM_CT_BYTES: usize = ml_kem_768::CT_LEN;
const HELLO_FIXED_BYTES: usize =
    HASH_BYTES + 1 + NONCE_BYTES + 1 + 1 + X25519_PUBLIC_BYTES + MLKEM_EK_BYTES;
const HELLO_MAX_BYTES: usize = HELLO_FIXED_BYTES + 2 * MAX_NODE_ID_BYTES;
const CHALLENGE_BYTES: usize = NONCE_BYTES + COOKIE_BYTES;
const AUTH_BYTES: usize = NONCE_BYTES + COOKIE_BYTES + ML_DSA_65_SIGNATURE_BYTES;
const ACCEPT_BYTES: usize =
    X25519_PUBLIC_BYTES + MLKEM_CT_BYTES + ML_DSA_65_SIGNATURE_BYTES + HASH_BYTES;
const FINISHED_BYTES: usize = HASH_BYTES;
const VERSION_REFUSED_BYTES: usize = 2;
const PLAINTEXT_DRAIN_MAX_BYTES: usize = 64 * 1024;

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
/// back to plaintext only when the peer answers in plaintext and has never
/// spoken the link before. `Required` accepts and dials nothing else.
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

/// Where the handshake's randomness comes from. Production uses the OS;
/// the known-answer test injects fixed bytes.
pub trait LinkRandom: Send + Sync {
    fn fill(&self, out: &mut [u8]) -> Result<(), String>;
}

/// The operating system's randomness.
pub struct SystemRandom;

impl LinkRandom for SystemRandom {
    fn fill(&self, out: &mut [u8]) -> Result<(), String> {
        OsRng.try_fill_bytes(out).map_err(|error| error.to_string())
    }
}

pub static SYSTEM_RANDOM: SystemRandom = SystemRandom;

/// What both sides must agree on before any key exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDomain {
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
}

impl LinkDomain {
    pub fn hash(&self) -> [u8; HASH_BYTES] {
        let mut hasher = Sha256::new();
        hasher.update(DOMAIN_LABEL);
        for part in [self.chain_id.as_bytes(), self.genesis_hash.as_bytes()] {
            hasher.update((part.len() as u32).to_be_bytes());
            hasher.update(part);
        }
        hasher.update(self.protocol_version.to_be_bytes());
        hasher.finalize().into()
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
    /// Whole-handshake deadline (the listener's pre-authentication part has
    /// its own, shorter, deadline in `LinkAdmissionLimits`).
    pub handshake_timeout: Duration,
    pub random: &'a dyn LinkRandom,
}

pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkErrorKind {
    /// The peer answered with a plaintext JSON line: it does not speak the
    /// link. Only a mixed-mode dialer acts on this.
    PeerSpokePlaintext,
    /// The listener does not speak the version the dialer asked for.
    VersionMismatch,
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

/// Closes the underlying socket from another thread.
pub type ShutdownHandle = Box<dyn Fn() + Send + Sync>;

/// A socket the handshake can put a deadline on.
pub trait LinkTransport: Read + Write {
    fn set_io_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    /// A handle that closes this connection, used to evict it.
    fn shutdown_handle(&self) -> Option<ShutdownHandle> {
        None
    }
}

impl LinkTransport for TcpStream {
    fn set_io_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(timeout)?;
        self.set_write_timeout(timeout)
    }

    fn shutdown_handle(&self) -> Option<ShutdownHandle> {
        let clone = self.try_clone().ok()?;
        Some(Box::new(move || {
            let _ = clone.shutdown(std::net::Shutdown::Both);
        }))
    }
}

/// IPv4 addresses seen through a dual-stack (`::`) socket arrive as
/// `::ffff:a.b.c.d`; this turns them back into IPv4.
pub fn normalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    }
}

/// The unit admission counts by: an IPv4 /24 or an IPv6 /64, so one host
/// cannot multiply itself by using many addresses of its own network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceGroup([u8; 9]);

pub fn source_group(ip: IpAddr) -> SourceGroup {
    let mut out = [0u8; 9];
    match normalize_ip(ip) {
        IpAddr::V4(v4) => {
            out[0] = 4;
            out[1..4].copy_from_slice(&v4.octets()[..3]);
        }
        IpAddr::V6(v6) => {
            out[0] = 6;
            out[1..9].copy_from_slice(&v6.octets()[..8]);
        }
    }
    SourceGroup(out)
}

fn ip_bytes(ip: IpAddr) -> [u8; 16] {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => v4.to_ipv6_mapped().octets(),
        IpAddr::V6(v6) => v6.octets(),
    }
}

/// Labelled intermediate values recorded by the known-answer test.
#[cfg(test)]
pub(crate) type Trace = Vec<(&'static str, Vec<u8>)>;

#[cfg(test)]
thread_local! {
    static TRACE: std::cell::RefCell<Option<Trace>> =
        const { std::cell::RefCell::new(None) };
}

/// Records intermediate values for the known-answer test; nothing in
/// normal builds.
#[cfg(test)]
fn trace(label: &'static str, bytes: &[u8]) {
    TRACE.with(|trace| {
        if let Some(trace) = trace.borrow_mut().as_mut() {
            trace.push((label, bytes.to_vec()));
        }
    });
}

#[cfg(not(test))]
#[inline(always)]
fn trace(_label: &'static str, _bytes: &[u8]) {}

#[cfg(test)]
pub(crate) fn start_trace() {
    TRACE.with(|trace| *trace.borrow_mut() = Some(Vec::new()));
}

#[cfg(test)]
pub(crate) fn take_trace() -> Trace {
    TRACE.with(|trace| trace.borrow_mut().take().unwrap_or_default())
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

fn header(version: u8, message_type: u8, body_len: usize) -> [u8; HEADER_BYTES] {
    let mut out = [0u8; HEADER_BYTES];
    out[..8].copy_from_slice(LINK_MAGIC);
    out[8] = version;
    out[9] = message_type;
    out[10..].copy_from_slice(&(body_len as u32).to_be_bytes());
    out
}

/// Reads a message header. A plaintext JSON line is reported as such.
fn read_header<S: LinkTransport>(
    stream: &mut S,
    deadline: &Deadline,
    context: &str,
) -> Result<[u8; HEADER_BYTES], LinkError> {
    let mut head = [0u8; HEADER_BYTES];
    read_exact_by(stream, &mut head[..1], deadline, context)?;
    if head[0] == b'{' {
        // Read the plaintext line to its end (bounded, within the deadline)
        // so the peer finishes writing it before this side closes.
        let mut byte = [0u8; 1];
        for _ in 0..PLAINTEXT_DRAIN_MAX_BYTES {
            if read_exact_by(stream, &mut byte, deadline, context).is_err() || byte[0] == b'\n' {
                break;
            }
        }
        return Err(LinkError::new(
            LinkErrorKind::PeerSpokePlaintext,
            format!("{context}: peer answered with a plaintext frame"),
        ));
    }
    read_exact_by(stream, &mut head[1..], deadline, context)?;
    if &head[..8] != LINK_MAGIC {
        return Err(LinkError::refused(format!("{context}: not a link message")));
    }
    Ok(head)
}

/// Reads the body of a message whose header is `head`, after checking the
/// type and that the length lies in `min..=max` (nothing is allocated
/// before).
fn read_body<S: LinkTransport>(
    stream: &mut S,
    head: [u8; HEADER_BYTES],
    expected_type: u8,
    min: usize,
    max: usize,
    deadline: &Deadline,
    context: &str,
) -> Result<Vec<u8>, LinkError> {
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

/// Reads one message of the agreed version 1.
fn read_message<S: LinkTransport>(
    stream: &mut S,
    expected_type: u8,
    min: usize,
    max: usize,
    deadline: &Deadline,
    context: &str,
) -> Result<Vec<u8>, LinkError> {
    let head = read_header(stream, deadline, context)?;
    if head[8] == LINK_PROTOCOL_VERSION && head[9] == MSG_VERSION_REFUSED {
        let body = read_body(
            stream,
            head,
            MSG_VERSION_REFUSED,
            VERSION_REFUSED_BYTES,
            VERSION_REFUSED_BYTES,
            deadline,
            context,
        )?;
        return Err(LinkError::new(
            LinkErrorKind::VersionMismatch,
            format!(
                "{context}: the peer speaks link versions {} to {}",
                body[HEADER_BYTES],
                body[HEADER_BYTES + 1]
            ),
        ));
    }
    if head[8] != LINK_PROTOCOL_VERSION {
        return Err(LinkError::refused(format!(
            "{context}: link version {} in an established version 1 exchange",
            head[8]
        )));
    }
    read_body(stream, head, expected_type, min, max, deadline, context)
}

fn sha256(parts: &[&[u8]]) -> [u8; HASH_BYTES] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

type Secret = Zeroizing<[u8; HASH_BYTES]>;

fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; HASH_BYTES] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn hmac_verify(key: &[u8], data: &[u8], tag: &[u8]) -> bool {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(data);
    // Constant time.
    mac.verify_slice(tag).is_ok()
}

fn hkdf_extract(salt: &[u8], ikm: &[u8]) -> Secret {
    let (prk, _) = Hkdf::<Sha256>::extract(Some(salt), ikm);
    let mut out = Zeroizing::new([0u8; HASH_BYTES]);
    out.copy_from_slice(&prk);
    out
}

/// HKDF-Expand-Label of RFC 8446 section 7.1, with the label prefix
/// `pflink1 ` in place of `tls13 `.
fn expand_label(
    secret: &[u8],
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
    Hkdf::<Sha256>::from_prk(secret)
        .map_err(|_| LinkError::local("HKDF key is too short"))?
        .expand_multi_info(&info, out)
        .map_err(|_| LinkError::local("HKDF expand failed"))
}

/// Derive-Secret of RFC 8446 section 7.1.
fn derive_secret(secret: &[u8], label: &[u8], transcript_hash: &[u8]) -> Result<Secret, LinkError> {
    let mut out = Zeroizing::new([0u8; HASH_BYTES]);
    expand_label(secret, label, transcript_hash, &mut out[..])?;
    Ok(out)
}

struct HandshakeSecrets {
    initiator_finished: Secret,
    responder_finished: Secret,
    master: Secret,
}

/// The TLS 1.3 shaped schedule:
/// `hs = HKDF-Extract(salt, mlkem_ss || x25519_ss)`;
/// `i hs`, `r hs` = Derive-Secret(hs, label, TH_kex);
/// Finished keys from those; `master = HKDF-Extract(Derive-Secret(hs,
/// "derived", ""), 0)`.
fn handshake_secrets(
    mlkem_secret: &[u8; 32],
    x25519_secret: &[u8; 32],
    th_kex: &[u8; HASH_BYTES],
) -> Result<HandshakeSecrets, LinkError> {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(mlkem_secret);
    ikm[32..].copy_from_slice(x25519_secret);
    let salt = sha256(&[KEY_SCHEDULE_SALT_LABEL]);
    let handshake = hkdf_extract(&salt, &ikm[..]);
    trace("handshake_secret", &handshake[..]);
    let initiator_hs = derive_secret(&handshake[..], b"i hs", th_kex)?;
    let responder_hs = derive_secret(&handshake[..], b"r hs", th_kex)?;
    trace("initiator_handshake_secret", &initiator_hs[..]);
    trace("responder_handshake_secret", &responder_hs[..]);
    let mut initiator_finished = Zeroizing::new([0u8; HASH_BYTES]);
    expand_label(
        &initiator_hs[..],
        b"finished",
        &[],
        &mut initiator_finished[..],
    )?;
    let mut responder_finished = Zeroizing::new([0u8; HASH_BYTES]);
    expand_label(
        &responder_hs[..],
        b"finished",
        &[],
        &mut responder_finished[..],
    )?;
    trace("initiator_finished_key", &initiator_finished[..]);
    trace("responder_finished_key", &responder_finished[..]);
    let empty_hash = sha256(&[]);
    let derived = derive_secret(&handshake[..], b"derived", &empty_hash)?;
    let master = hkdf_extract(&derived[..], &[0u8; HASH_BYTES]);
    trace("master_secret", &master[..]);
    Ok(HandshakeSecrets {
        initiator_finished,
        responder_finished,
        master,
    })
}

struct Direction {
    cipher: ChaCha20Poly1305,
    iv: [u8; 12],
    records: u64,
    bytes: u64,
}

impl Direction {
    fn from_secret(label: &'static str, secret: &[u8]) -> Result<Self, LinkError> {
        let mut key = Zeroizing::new([0u8; 32]);
        expand_label(secret, b"key", &[], &mut key[..])?;
        let mut iv = [0u8; 12];
        expand_label(secret, b"iv", &[], &mut iv)?;
        trace(label, &key[..]);
        trace(label, &iv);
        Ok(Self {
            // Zeroizes its key on drop.
            cipher: ChaCha20Poly1305::new(Key::from_slice(&key[..])),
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
        *Nonce::from_slice(&nonce)
    }
}

fn traffic_directions(
    master: &[u8],
    th_final: &[u8; HASH_BYTES],
) -> Result<(Direction, Direction, [u8; HASH_BYTES]), LinkError> {
    let initiator_secret = derive_secret(master, b"i ap traffic", th_final)?;
    let responder_secret = derive_secret(master, b"r ap traffic", th_final)?;
    trace("initiator_traffic_secret", &initiator_secret[..]);
    trace("responder_traffic_secret", &responder_secret[..]);
    let initiator = Direction::from_secret("initiator_key_iv", &initiator_secret[..])?;
    let responder = Direction::from_secret("responder_key_iv", &responder_secret[..])?;
    let mut session_id = [0u8; HASH_BYTES];
    expand_label(master, b"session id", th_final, &mut session_id)?;
    trace("session_id", &session_id);
    Ok((initiator, responder, session_id))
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

fn random_array<const N: usize>(random: &dyn LinkRandom) -> Result<Zeroizing<[u8; N]>, LinkError> {
    let mut out = Zeroizing::new([0u8; N]);
    random
        .fill(&mut out[..])
        .map_err(|error| LinkError::local(format!("randomness failed: {error}")))?;
    Ok(out)
}

/// The parsed `Hello`.
struct Hello<'a> {
    domain_hash: &'a [u8],
    max_version: u8,
    initiator_id: &'a str,
    responder_id: &'a str,
    x25519_public: &'a [u8],
    mlkem_ek: &'a [u8],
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
            .ok_or_else(|| LinkError::refused("hello is truncated"))?;
        let slice = &self.body[self.at..end];
        self.at = end;
        Ok(slice)
    }
}

fn parse_hello(message: &[u8]) -> Result<Hello<'_>, LinkError> {
    let mut cursor = Cursor {
        body: &message[HEADER_BYTES..],
        at: 0,
    };
    let domain_hash = cursor.take(HASH_BYTES)?;
    let max_version = cursor.take(1)?[0];
    let _nonce = cursor.take(NONCE_BYTES)?;
    let initiator_len = cursor.take(1)?[0] as usize;
    let initiator_id = cursor.take(initiator_len)?;
    let responder_len = cursor.take(1)?[0] as usize;
    let responder_id = cursor.take(responder_len)?;
    let x25519_public = cursor.take(X25519_PUBLIC_BYTES)?;
    let mlkem_ek = cursor.take(MLKEM_EK_BYTES)?;
    if cursor.at != cursor.body.len() {
        return Err(LinkError::refused("hello has trailing bytes"));
    }
    let initiator_id = std::str::from_utf8(initiator_id)
        .map_err(|_| LinkError::refused("initiator node id is not UTF-8"))?;
    let responder_id = std::str::from_utf8(responder_id)
        .map_err(|_| LinkError::refused("responder node id is not UTF-8"))?;
    check_node_id("initiator", initiator_id)?;
    check_node_id("responder", responder_id)?;
    Ok(Hello {
        domain_hash,
        max_version,
        initiator_id,
        responder_id,
        x25519_public,
        mlkem_ek,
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

    // Message 1: Hello.
    let nonce = random_array::<NONCE_BYTES>(config.random)?;
    let x25519_seed = random_array::<32>(config.random)?;
    let mlkem_d = random_array::<32>(config.random)?;
    let mlkem_z = random_array::<32>(config.random)?;
    let x25519_private = X25519Secret::from(*x25519_seed);
    let x25519_public = X25519Public::from(&x25519_private);
    let (mlkem_ek, mlkem_dk) = ml_kem_768::KG::keygen_from_seed(*mlkem_d, *mlkem_z);
    let local_id = config.local_node_id.as_bytes();
    let body_len = HELLO_FIXED_BYTES + local_id.len() + responder_id.len();
    let mut hello = Vec::with_capacity(HEADER_BYTES + body_len);
    hello.extend_from_slice(&header(LINK_PROTOCOL_VERSION, MSG_HELLO, body_len));
    hello.extend_from_slice(&config.domain.hash());
    hello.push(LINK_MAX_SUPPORTED_VERSION);
    hello.extend_from_slice(&nonce[..]);
    hello.push(local_id.len() as u8);
    hello.extend_from_slice(local_id);
    hello.push(responder_id.len() as u8);
    hello.extend_from_slice(responder_id.as_bytes());
    hello.extend_from_slice(x25519_public.as_bytes());
    hello.extend_from_slice(&mlkem_ek.into_bytes());
    debug_assert_eq!(hello.len(), HEADER_BYTES + body_len);
    trace("m1_hash", &sha256(&[&hello]));
    write_all_by(&mut stream, &hello, &deadline, "send hello")?;

    // Message 2: Challenge.
    let challenge = read_message(
        &mut stream,
        MSG_CHALLENGE,
        CHALLENGE_BYTES,
        CHALLENGE_BYTES,
        &deadline,
        "read challenge",
    )?;
    trace("m2", &challenge);

    // Message 3: Auth. The signature covers the listener's fresh nonce, so a
    // recorded Auth is worthless on any other connection.
    let mut auth = Vec::with_capacity(HEADER_BYTES + AUTH_BYTES);
    auth.extend_from_slice(&header(LINK_PROTOCOL_VERSION, MSG_AUTH, AUTH_BYTES));
    auth.extend_from_slice(&challenge[HEADER_BYTES..]);
    let th_auth = sha256(&[&hello, &challenge, &auth]);
    trace("th_auth", &th_auth);
    let signature = sign(config.signer, LINK_INITIATOR_SIGN_PREFIX, &th_auth)?;
    auth.extend_from_slice(&signature);
    write_all_by(&mut stream, &auth, &deadline, "send auth")?;

    // Message 4: Accept.
    let accept = read_message(
        &mut stream,
        MSG_ACCEPT,
        ACCEPT_BYTES,
        ACCEPT_BYTES,
        &deadline,
        "read accept",
    )?;
    let body = &accept[HEADER_BYTES..];
    let (peer_x25519, rest) = body.split_at(X25519_PUBLIC_BYTES);
    let (ciphertext, rest) = rest.split_at(MLKEM_CT_BYTES);
    let (responder_signature, responder_finished) = rest.split_at(ML_DSA_65_SIGNATURE_BYTES);
    let kex_end = HEADER_BYTES + X25519_PUBLIC_BYTES + MLKEM_CT_BYTES;
    let th_kex = sha256(&[&hello, &challenge, &auth, &accept[..kex_end]]);
    trace("th_kex", &th_kex);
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
    let peer_x25519: [u8; 32] = peer_x25519.try_into().expect("32 bytes");
    let shared = x25519_private.diffie_hellman(&X25519Public::from(peer_x25519));
    if !shared.was_contributory() {
        return Err(LinkError::refused(
            "X25519 agreement with a low-order point",
        ));
    }
    let x25519_secret = Zeroizing::new(shared.to_bytes());
    drop(x25519_private);
    trace("mlkem_shared_secret", &mlkem_secret[..]);
    trace("x25519_shared_secret", &x25519_secret[..]);
    let secrets = handshake_secrets(&mlkem_secret, &x25519_secret, &th_kex)?;
    let th_signed = sha256(&[
        &hello,
        &challenge,
        &auth,
        &accept[..accept.len() - HASH_BYTES],
    ]);
    if !hmac_verify(
        &secrets.responder_finished[..],
        &th_signed,
        responder_finished,
    ) {
        return Err(LinkError::refused("responder Finished MAC does not verify"));
    }

    // Message 5: Finished.
    let th_final = sha256(&[&hello, &challenge, &auth, &accept]);
    trace("th_final", &th_final);
    let finished = hmac_sha256(&secrets.initiator_finished[..], &[&th_final]);
    let mut message = Vec::with_capacity(HEADER_BYTES + FINISHED_BYTES);
    message.extend_from_slice(&header(LINK_PROTOCOL_VERSION, MSG_FINISHED, FINISHED_BYTES));
    message.extend_from_slice(&finished);
    write_all_by(&mut stream, &message, &deadline, "send finished")?;

    let (send, recv, session_id) = traffic_directions(&secrets.master[..], &th_final)?;
    Ok(LinkSession::new(
        stream,
        send,
        recv,
        responder_id.to_string(),
        session_id,
        config.limits,
        None,
    ))
}

/// Admission and flood limits for the listening side.
#[derive(Debug, Clone, Copy)]
pub struct LinkAdmissionLimits {
    /// Connections not yet past the dialer's signature from untrusted
    /// addresses, in total. When full, a new connection evicts the oldest
    /// one of the source group that holds the most.
    pub max_preauth: usize,
    /// ... and per source group (IPv4 /24, IPv6 /64); a group at its cap
    /// loses its own oldest connection to a new one.
    pub max_preauth_per_group: usize,
    /// From accept to a verified Auth message.
    pub preauth_timeout: Duration,
    /// ML-DSA verifications running at once, across all sources.
    pub max_concurrent_verifications: usize,
    /// A source group may fail this many signature checks in a burst ...
    pub failure_burst: f64,
    /// ... and earns back this many per second.
    pub failure_refill_per_second: f64,
    /// Source groups remembered for failures; when full the least recently
    /// seen is forgotten (nobody is refused for the table being full).
    pub max_tracked_groups: usize,
    /// Established sessions per authenticated validator. A new one closes
    /// that validator's oldest.
    pub max_sessions_per_peer: usize,
    /// Handshakes per authenticated validator: a burst ...
    pub peer_handshake_burst: f64,
    /// ... refilled at this rate per second.
    pub peer_handshake_refill_per_second: f64,
    /// Width of a cookie time bucket; a cookie is good for the bucket it was
    /// made in and the next one.
    pub cookie_bucket_secs: u64,
    /// Pre-authentication slots reserved for addresses from which a
    /// validator has recently completed a handshake. Strangers can neither
    /// take nor evict them.
    pub max_preauth_trusted: usize,
    /// How long such an address stays trusted after its last handshake ...
    pub trusted_source_ttl: Duration,
    /// ... and how many addresses one validator may have trusted at once.
    pub max_trusted_sources_per_peer: usize,
}

impl Default for LinkAdmissionLimits {
    fn default() -> Self {
        Self {
            max_preauth: 128,
            max_preauth_per_group: 8,
            preauth_timeout: Duration::from_secs(3),
            max_concurrent_verifications: 4,
            failure_burst: 8.0,
            failure_refill_per_second: 1.0,
            max_tracked_groups: 4096,
            max_sessions_per_peer: 8,
            peer_handshake_burst: 16.0,
            peer_handshake_refill_per_second: 4.0,
            cookie_bucket_secs: 30,
            max_preauth_trusted: 64,
            trusted_source_ttl: Duration::from_secs(24 * 60 * 60),
            max_trusted_sources_per_peer: 4,
        }
    }
}

struct PreauthEntry {
    /// `None` for a connection in the trusted lane.
    group: Option<SourceGroup>,
    admitted_at: Instant,
    shutdown: Option<ShutdownHandle>,
}

#[derive(Default)]
struct PreauthTable {
    entries: HashMap<u64, PreauthEntry>,
    groups: HashMap<SourceGroup, VecDeque<u64>>,
    trusted: usize,
}

impl PreauthTable {
    fn untrusted(&self) -> usize {
        self.entries.len() - self.trusted
    }

    /// Removes an entry; the caller decides whether to close it.
    fn take(&mut self, id: u64) -> Option<PreauthEntry> {
        let entry = self.entries.remove(&id)?;
        match entry.group {
            None => self.trusted -= 1,
            Some(group) => {
                if let Some(queue) = self.groups.get_mut(&group) {
                    queue.retain(|queued| *queued != id);
                    if queue.is_empty() {
                        self.groups.remove(&group);
                    }
                }
            }
        }
        Some(entry)
    }
}

struct FailureState {
    tokens: f64,
    at: Instant,
}

struct PeerState {
    key_hash: [u8; HASH_BYTES],
    tokens: f64,
    at: Instant,
    sessions: VecDeque<(u64, Option<ShutdownHandle>)>,
}

/// Counters a listener reports.
#[derive(Debug, Default)]
pub struct LinkGuardStats {
    /// Pre-authentication connections closed to make room.
    pub evicted_preauth: AtomicU64,
    pub refused_at_handshake: AtomicU64,
    pub signature_checks: AtomicU64,
    /// Signatures this listener made (each one after a verified dialer).
    pub signatures_made: AtomicU64,
    pub sessions: AtomicU64,
    pub evicted_sessions: AtomicU64,
}

/// Shared by every accepted connection of one listener.
pub struct LinkResponderGuard {
    limits: LinkAdmissionLimits,
    cookie_key: Zeroizing<[u8; 32]>,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    preauth: Mutex<PreauthTable>,
    failures: Mutex<HashMap<SourceGroup, FailureState>>,
    peers: Mutex<HashMap<String, PeerState>>,
    /// Addresses a validator recently authenticated from: address -> (peer,
    /// last handshake).
    trusted_sources: Mutex<HashMap<IpAddr, (String, Instant)>>,
    verifications: (Mutex<usize>, Condvar),
    next_id: AtomicU64,
    pub stats: LinkGuardStats,
}

/// Holds one pre-authentication slot until dropped or evicted.
pub struct PreauthPermit {
    guard: Arc<LinkResponderGuard>,
    id: u64,
    admitted_at: Instant,
}

impl PreauthPermit {
    /// When the connection was admitted; the pre-authentication deadline
    /// counts from here.
    pub fn admitted_at(&self) -> Instant {
        self.admitted_at
    }
}

impl Drop for PreauthPermit {
    fn drop(&mut self) {
        if let Ok(mut table) = self.guard.preauth.lock() {
            table.take(self.id);
        }
    }
}

/// One established session of an authenticated validator.
pub struct PeerSessionPermit {
    guard: Arc<LinkResponderGuard>,
    peer: String,
    id: u64,
}

impl Drop for PeerSessionPermit {
    fn drop(&mut self) {
        if let Ok(mut peers) = self.guard.peers.lock() {
            if let Some(state) = peers.get_mut(&self.peer) {
                state.sessions.retain(|(id, _)| *id != self.id);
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

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl LinkResponderGuard {
    pub fn new(limits: LinkAdmissionLimits) -> Arc<Self> {
        let mut cookie_key = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut cookie_key[..]);
        Self::with(limits, cookie_key, Box::new(unix_secs))
    }

    /// A guard with a given cookie key and clock (unix seconds), for tests.
    pub fn with(
        limits: LinkAdmissionLimits,
        cookie_key: Zeroizing<[u8; 32]>,
        clock: Box<dyn Fn() -> u64 + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            limits,
            cookie_key,
            clock,
            preauth: Mutex::new(PreauthTable::default()),
            failures: Mutex::new(HashMap::new()),
            peers: Mutex::new(HashMap::new()),
            trusted_sources: Mutex::new(HashMap::new()),
            verifications: (
                Mutex::new(limits.max_concurrent_verifications.max(1)),
                Condvar::new(),
            ),
            next_id: AtomicU64::new(1),
            stats: LinkGuardStats::default(),
        })
    }

    pub fn limits(&self) -> &LinkAdmissionLimits {
        &self.limits
    }

    /// Called right after `accept`, before reading a byte. Never blocks and
    /// does no I/O. An address a validator recently authenticated from goes
    /// to the reserved lane. Anyone else: a source group at its cap loses
    /// its own oldest connection; a full table loses the oldest connection
    /// of the group that holds the most. Nobody is refused outright, so an
    /// attacker can only displace its own group's connections, or (with
    /// more connections than everyone else) the largest group's.
    pub fn admit(
        self: &Arc<Self>,
        source: IpAddr,
        shutdown: Option<ShutdownHandle>,
    ) -> Option<PreauthPermit> {
        let source = normalize_ip(source);
        let trusted = self.is_trusted_source(source);
        let mut table = self.preauth.lock().ok()?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let admitted_at = Instant::now();
        if trusted && table.trusted < self.limits.max_preauth_trusted {
            table.trusted += 1;
            table.entries.insert(
                id,
                PreauthEntry {
                    group: None,
                    admitted_at,
                    shutdown,
                },
            );
            return Some(PreauthPermit {
                guard: Arc::clone(self),
                id,
                admitted_at,
            });
        }
        let group = source_group(source);
        let in_group = table.groups.get(&group).map_or(0, VecDeque::len);
        let victim = if in_group >= self.limits.max_preauth_per_group.max(1) {
            table
                .groups
                .get(&group)
                .and_then(|queue| queue.front().copied())
        } else if table.untrusted() >= self.limits.max_preauth.max(1) {
            table
                .groups
                .iter()
                .filter_map(|(group, queue)| {
                    let oldest = *queue.front()?;
                    let at = table.entries.get(&oldest)?.admitted_at;
                    Some((queue.len(), std::cmp::Reverse(at), *group, oldest))
                })
                .max()
                .map(|(_, _, _, oldest)| oldest)
        } else {
            None
        };
        if let Some(victim) = victim {
            if let Some(entry) = table.take(victim) {
                if let Some(shutdown) = entry.shutdown {
                    shutdown();
                }
            }
            self.stats.evicted_preauth.fetch_add(1, Ordering::Relaxed);
        }
        table.entries.insert(
            id,
            PreauthEntry {
                group: Some(group),
                admitted_at,
                shutdown,
            },
        );
        table.groups.entry(group).or_default().push_back(id);
        Some(PreauthPermit {
            guard: Arc::clone(self),
            id,
            admitted_at,
        })
    }

    fn is_trusted_source(&self, source: IpAddr) -> bool {
        self.trusted_sources.lock().is_ok_and(|trusted| {
            trusted
                .get(&source)
                .is_some_and(|(_, at)| at.elapsed() < self.limits.trusted_source_ttl)
        })
    }

    fn remember_trusted_source(&self, peer: &str, source: IpAddr) {
        let Ok(mut trusted) = self.trusted_sources.lock() else {
            return;
        };
        let now = Instant::now();
        let ttl = self.limits.trusted_source_ttl;
        trusted.retain(|_, (_, at)| at.elapsed() < ttl);
        trusted.insert(normalize_ip(source), (peer.to_string(), now));
        let mut own = trusted
            .iter()
            .filter(|(_, (owner, _))| owner == peer)
            .map(|(ip, (_, at))| (*at, *ip))
            .collect::<Vec<_>>();
        own.sort();
        let excess = own
            .len()
            .saturating_sub(self.limits.max_trusted_sources_per_peer.max(1));
        for (_, ip) in own.into_iter().take(excess) {
            trusted.remove(&ip);
        }
    }

    /// Connections not yet past the dialer's signature.
    pub fn preauth_count(&self) -> usize {
        self.preauth.lock().map_or(0, |table| table.entries.len())
    }

    /// Of those, the ones in the trusted lane.
    pub fn preauth_trusted_count(&self) -> usize {
        self.preauth.lock().map_or(0, |table| table.trusted)
    }

    fn bucket(&self) -> u64 {
        (self.clock)() / self.limits.cookie_bucket_secs.max(1)
    }

    fn cookie(
        &self,
        source: IpAddr,
        bucket: u64,
        nonce: &[u8],
        th_hello: &[u8],
    ) -> [u8; COOKIE_BYTES] {
        hmac_sha256(
            &self.cookie_key[..],
            &[
                COOKIE_LABEL,
                &ip_bytes(source),
                &bucket.to_be_bytes(),
                nonce,
                th_hello,
            ],
        )
    }

    fn cookie_is_valid(
        &self,
        source: IpAddr,
        nonce: &[u8],
        th_hello: &[u8],
        cookie: &[u8],
    ) -> bool {
        let now = self.bucket();
        [now, now.saturating_sub(1)].iter().any(|bucket| {
            hmac_verify(
                &self.cookie_key[..],
                &[
                    COOKIE_LABEL,
                    &ip_bytes(source)[..],
                    &bucket.to_be_bytes()[..],
                    nonce,
                    th_hello,
                ]
                .concat(),
                cookie,
            )
        })
    }

    fn has_failure_budget(&self, source: IpAddr) -> bool {
        let Ok(mut failures) = self.failures.lock() else {
            return false;
        };
        let Some(entry) = failures.get_mut(&source_group(source)) else {
            return true;
        };
        let now = Instant::now();
        entry.tokens = (entry.tokens
            + now.duration_since(entry.at).as_secs_f64() * self.limits.failure_refill_per_second)
            .min(self.limits.failure_burst);
        entry.at = now;
        entry.tokens >= 1.0
    }

    fn record_failure(&self, source: IpAddr) {
        let Ok(mut failures) = self.failures.lock() else {
            return;
        };
        let group = source_group(source);
        if !failures.contains_key(&group) && failures.len() >= self.limits.max_tracked_groups {
            // Forget the least recently seen group; never refuse because the
            // table is full.
            if let Some(oldest) = failures
                .iter()
                .min_by_key(|(_, state)| state.at)
                .map(|(group, _)| *group)
            {
                failures.remove(&oldest);
            }
        }
        let now = Instant::now();
        let entry = failures.entry(group).or_insert(FailureState {
            tokens: self.limits.failure_burst,
            at: now,
        });
        entry.tokens = (entry.tokens
            + now.duration_since(entry.at).as_secs_f64() * self.limits.failure_refill_per_second)
            .min(self.limits.failure_burst);
        entry.tokens = (entry.tokens - 1.0).max(0.0);
        entry.at = now;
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

    /// After the dialer's signature verified: its handshake rate, and a
    /// session slot that closes its oldest session when it has too many.
    fn authorize_peer(
        self: &Arc<Self>,
        peer: &str,
        key: &[u8],
        source: IpAddr,
        shutdown: Option<ShutdownHandle>,
    ) -> Result<PeerSessionPermit, LinkError> {
        let mut peers = self
            .peers
            .lock()
            .map_err(|_| LinkError::local("peer table poisoned"))?;
        let key_hash = sha256(&[key]);
        let now = Instant::now();
        let state = peers.entry(peer.to_string()).or_insert_with(|| PeerState {
            key_hash,
            tokens: self.limits.peer_handshake_burst,
            at: now,
            sessions: VecDeque::new(),
        });
        if state.key_hash != key_hash {
            // The validator's key changed: its old sessions end now.
            for (_, shutdown) in state.sessions.drain(..) {
                if let Some(shutdown) = shutdown {
                    shutdown();
                }
            }
            state.key_hash = key_hash;
        }
        state.tokens = (state.tokens
            + now.duration_since(state.at).as_secs_f64()
                * self.limits.peer_handshake_refill_per_second)
            .min(self.limits.peer_handshake_burst);
        state.at = now;
        if state.tokens < 1.0 {
            return Err(LinkError::new(
                LinkErrorKind::Throttled,
                format!("`{peer}` is over its handshake rate"),
            ));
        }
        state.tokens -= 1.0;
        while state.sessions.len() >= self.limits.max_sessions_per_peer.max(1) {
            if let Some((_, Some(shutdown))) = state.sessions.pop_front() {
                shutdown();
            }
            self.stats.evicted_sessions.fetch_add(1, Ordering::Relaxed);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        state.sessions.push_back((id, shutdown));
        drop(peers);
        self.remember_trusted_source(peer, source);
        Ok(PeerSessionPermit {
            guard: Arc::clone(self),
            peer: peer.to_string(),
            id,
        })
    }

    /// Ends every session of a validator that left the set or whose key
    /// changed. Called when membership is refreshed.
    pub fn retain_peers(&self, peer_keys: &BTreeMap<String, Vec<u8>>) -> usize {
        let Ok(mut peers) = self.peers.lock() else {
            return 0;
        };
        let mut closed = 0;
        peers.retain(|peer, state| {
            let keep = peer_keys
                .get(peer)
                .is_some_and(|key| sha256(&[key]) == state.key_hash);
            if !keep {
                for (_, shutdown) in state.sessions.drain(..) {
                    if let Some(shutdown) = shutdown {
                        shutdown();
                    }
                    closed += 1;
                }
            }
            keep
        });
        drop(peers);
        if let Ok(mut trusted) = self.trusted_sources.lock() {
            trusted.retain(|_, (owner, _)| peer_keys.contains_key(owner));
        }
        closed
    }

    /// Established sessions of one validator.
    pub fn peer_sessions(&self, peer: &str) -> usize {
        self.peers
            .lock()
            .ok()
            .and_then(|peers| peers.get(peer).map(|state| state.sessions.len()))
            .unwrap_or(0)
    }
}

/// Runs the listener side over an accepted stream that holds `permit`
/// from `LinkResponderGuard::admit`. The pre-authentication deadline counts
/// from admission.
pub fn respond<S: LinkTransport>(
    mut stream: S,
    config: &LinkConfig<'_>,
    guard: &Arc<LinkResponderGuard>,
    source: IpAddr,
    permit: PreauthPermit,
) -> Result<LinkSession<S>, LinkError> {
    let result = respond_inner(&mut stream, config, guard, source, permit);
    match result {
        Ok((send, recv, peer, session_id, peer_permit)) => {
            guard.stats.sessions.fetch_add(1, Ordering::Relaxed);
            Ok(LinkSession::new(
                stream,
                send,
                recv,
                peer,
                session_id,
                config.limits,
                Some(peer_permit),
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

type Established = (
    Direction,
    Direction,
    String,
    [u8; HASH_BYTES],
    PeerSessionPermit,
);

fn respond_inner<S: LinkTransport>(
    stream: &mut S,
    config: &LinkConfig<'_>,
    guard: &Arc<LinkResponderGuard>,
    source: IpAddr,
    permit: PreauthPermit,
) -> Result<Established, LinkError> {
    let preauth_deadline = Deadline(permit.admitted_at + guard.limits.preauth_timeout);

    // Message 1: Hello. Cheap checks only.
    let head = read_header(stream, &preauth_deadline, "read hello")?;
    if head[8] != LINK_PROTOCOL_VERSION {
        // Tell the dialer which versions this listener speaks. Not
        // authenticated (there are no keys yet); the dialer's next Hello
        // carries its highest version inside the signed transcript, which
        // is how a forged refusal is caught (see the downgrade check).
        let mut refusal = header(
            LINK_PROTOCOL_VERSION,
            MSG_VERSION_REFUSED,
            VERSION_REFUSED_BYTES,
        )
        .to_vec();
        refusal.extend_from_slice(&[LINK_PROTOCOL_VERSION, LINK_MAX_SUPPORTED_VERSION]);
        let _ = write_all_by(stream, &refusal, &preauth_deadline, "send version refusal");
        return Err(LinkError::new(
            LinkErrorKind::VersionMismatch,
            format!("dialer asked for link version {}", head[8]),
        ));
    }
    let hello = read_body(
        stream,
        head,
        MSG_HELLO,
        HELLO_FIXED_BYTES + 2,
        HELLO_MAX_BYTES,
        &preauth_deadline,
        "read hello",
    )?;
    let parsed = parse_hello(&hello)?;
    if parsed.domain_hash != config.domain.hash() {
        return Err(LinkError::refused(
            "dialer is on a different chain, genesis or protocol version",
        ));
    }
    if parsed.max_version < LINK_PROTOCOL_VERSION {
        return Err(LinkError::refused(
            "dialer's highest version is below the one it used",
        ));
    }
    // Downgrade check: a dialer that speaks a higher version this listener
    // also speaks must not be talking an older one.
    if parsed.max_version > LINK_PROTOCOL_VERSION
        && LINK_MAX_SUPPORTED_VERSION > LINK_PROTOCOL_VERSION
    {
        return Err(LinkError::refused("version downgrade"));
    }
    if parsed.responder_id != config.local_node_id {
        return Err(LinkError::refused(format!(
            "dialer asked for `{}`, this is `{}`",
            parsed.responder_id, config.local_node_id
        )));
    }
    if parsed.initiator_id == config.local_node_id {
        return Err(LinkError::refused("dialer claims this node's own id"));
    }
    let initiator_key = peer_key(config.peer_keys, parsed.initiator_id)?.to_vec();
    let initiator_id = parsed.initiator_id.to_string();
    let th_hello = sha256(&[&hello]);
    trace("m1_hash", &th_hello);

    // Message 2: Challenge. A fresh nonce and a cookie; no table entry.
    let nonce = random_array::<NONCE_BYTES>(config.random)?;
    let cookie = guard.cookie(source, guard.bucket(), &nonce[..], &th_hello);
    let mut challenge = Vec::with_capacity(HEADER_BYTES + CHALLENGE_BYTES);
    challenge.extend_from_slice(&header(
        LINK_PROTOCOL_VERSION,
        MSG_CHALLENGE,
        CHALLENGE_BYTES,
    ));
    challenge.extend_from_slice(&nonce[..]);
    challenge.extend_from_slice(&cookie);
    trace("m2", &challenge);
    write_all_by(stream, &challenge, &preauth_deadline, "send challenge")?;

    // Message 3: Auth.
    let auth = read_message(
        stream,
        MSG_AUTH,
        AUTH_BYTES,
        AUTH_BYTES,
        &preauth_deadline,
        "read auth",
    )?;
    let echoed = &auth[HEADER_BYTES..HEADER_BYTES + CHALLENGE_BYTES];
    let (echoed_nonce, echoed_cookie) = echoed.split_at(NONCE_BYTES);
    if !guard.cookie_is_valid(source, echoed_nonce, &th_hello, echoed_cookie) {
        return Err(LinkError::refused(
            "cookie is not valid for this source, hello and time",
        ));
    }
    // Over TCP the listener still has the challenge it issued on this
    // connection; the echo must be exactly that one. This is what makes a
    // recorded Hello and Auth worthless on a new connection: its signature
    // covers an old nonce.
    if echoed != &challenge[HEADER_BYTES..] {
        return Err(LinkError::refused(
            "auth answers a challenge this connection was not given",
        ));
    }
    // The transcript uses the echoed challenge, which the cookie just
    // proved is the one this listener issued.
    let mut echoed_challenge =
        header(LINK_PROTOCOL_VERSION, MSG_CHALLENGE, CHALLENGE_BYTES).to_vec();
    echoed_challenge.extend_from_slice(echoed);
    let signed_len = HEADER_BYTES + CHALLENGE_BYTES;
    let th_auth = sha256(&[&hello, &echoed_challenge, &auth[..signed_len]]);
    trace("th_auth", &th_auth);
    // A source a validator recently authenticated from is not held to its
    // group's failure budget, which a stranger sharing the group could
    // otherwise spend.
    if !guard.is_trusted_source(normalize_ip(source)) && !guard.has_failure_budget(source) {
        return Err(LinkError::new(
            LinkErrorKind::Throttled,
            "source group has failed too many signature checks",
        ));
    }
    // The first expensive step: one ML-DSA verification, bounded in
    // concurrency and, per source group, in failures.
    {
        let _permit = guard.begin_verification(&preauth_deadline)?;
        guard.stats.signature_checks.fetch_add(1, Ordering::Relaxed);
        if !verify(
            &initiator_key,
            LINK_INITIATOR_SIGN_PREFIX,
            &th_auth,
            &auth[signed_len..],
        ) {
            guard.record_failure(source);
            return Err(LinkError::refused(format!(
                "dialer signature does not verify under the key registered for `{initiator_id}`"
            )));
        }
    }
    // Authenticated: leave the pre-authentication pool, take a slot of this
    // validator's own.
    drop(permit);
    let peer_permit = guard.authorize_peer(
        &initiator_id,
        &initiator_key,
        source,
        stream.shutdown_handle(),
    )?;
    let deadline = Deadline(Instant::now() + config.handshake_timeout);

    // Message 4: Accept.
    let encaps_key = ml_kem_768::EncapsKey::try_from_bytes(
        parsed
            .mlkem_ek
            .try_into()
            .expect("fixed encapsulation key length"),
    )
    .map_err(|error| LinkError::refused(format!("ML-KEM encapsulation key invalid: {error}")))?;
    let mlkem_m = random_array::<32>(config.random)?;
    let (mlkem_secret, ciphertext) = encaps_key.encaps_from_seed(&mlkem_m);
    let mlkem_secret = Zeroizing::new(mlkem_secret.into_bytes());
    let x25519_seed = random_array::<32>(config.random)?;
    let x25519_private = X25519Secret::from(*x25519_seed);
    let x25519_public = X25519Public::from(&x25519_private);
    let peer_x25519: [u8; 32] = parsed.x25519_public.try_into().expect("32 bytes");
    let shared = x25519_private.diffie_hellman(&X25519Public::from(peer_x25519));
    if !shared.was_contributory() {
        return Err(LinkError::refused(
            "X25519 agreement with a low-order point",
        ));
    }
    let x25519_secret = Zeroizing::new(shared.to_bytes());
    drop(x25519_private);
    trace("mlkem_shared_secret", &mlkem_secret[..]);
    trace("x25519_shared_secret", &x25519_secret[..]);

    let mut accept = Vec::with_capacity(HEADER_BYTES + ACCEPT_BYTES);
    accept.extend_from_slice(&header(LINK_PROTOCOL_VERSION, MSG_ACCEPT, ACCEPT_BYTES));
    accept.extend_from_slice(x25519_public.as_bytes());
    accept.extend_from_slice(&ciphertext.into_bytes());
    let th_kex = sha256(&[&hello, &echoed_challenge, &auth, &accept]);
    trace("th_kex", &th_kex);
    let secrets = handshake_secrets(&mlkem_secret, &x25519_secret, &th_kex)?;
    let signature = sign(config.signer, LINK_RESPONDER_SIGN_PREFIX, &th_kex)?;
    guard.stats.signatures_made.fetch_add(1, Ordering::Relaxed);
    accept.extend_from_slice(&signature);
    let th_signed = sha256(&[&hello, &echoed_challenge, &auth, &accept]);
    accept.extend_from_slice(&hmac_sha256(&secrets.responder_finished[..], &[&th_signed]));
    write_all_by(stream, &accept, &deadline, "send accept")?;

    // Message 5: Finished.
    let finished = read_message(
        stream,
        MSG_FINISHED,
        FINISHED_BYTES,
        FINISHED_BYTES,
        &deadline,
        "read finished",
    )?;
    let th_final = sha256(&[&hello, &echoed_challenge, &auth, &accept]);
    trace("th_final", &th_final);
    if !hmac_verify(
        &secrets.initiator_finished[..],
        &th_final,
        &finished[HEADER_BYTES..],
    ) {
        return Err(LinkError::refused("dialer Finished MAC does not verify"));
    }
    let (initiator_dir, responder_dir, session_id) =
        traffic_directions(&secrets.master[..], &th_final)?;
    Ok((
        responder_dir,
        initiator_dir,
        initiator_id,
        session_id,
        peer_permit,
    ))
}

/// An established session: a `Read + Write` stream of plaintext over
/// authenticated, encrypted records. Writes are buffered until `flush` or a
/// full record. Any record that fails authentication poisons the session:
/// every later read and write fails and the caller must drop the connection.
/// A clean end is a close record (`close`); an end of stream without one is
/// reported as an error.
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
    idle_timeout: Option<Duration>,
    request_timeout: Option<Duration>,
    _peer_permit: Option<PeerSessionPermit>,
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

/// The error text of an end of stream without a close record.
pub const LINK_CUT_MESSAGE: &str = "validator link: connection ended without a close record";

impl<S: LinkTransport> LinkSession<S> {
    fn new(
        inner: S,
        send: Direction,
        recv: Direction,
        peer_node_id: String,
        session_id: [u8; HASH_BYTES],
        limits: LinkSessionLimits,
        peer_permit: Option<PeerSessionPermit>,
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
            idle_timeout: None,
            request_timeout: None,
            _peer_permit: peer_permit,
        }
    }

    /// The authenticated node id of the other side.
    pub fn peer_node_id(&self) -> &str {
        &self.peer_node_id
    }

    /// A public, per-session identifier for logs, `HKDF-Expand-Label(master,
    /// "session id", TH_final, 32)`; reveals nothing about the traffic keys.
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

    /// Waiting for the first byte of a line may take up to `idle` (None:
    /// whatever the socket has); once a line has started, all of it must
    /// arrive within `request`, however it is trickled.
    pub fn set_line_timeouts(&mut self, idle: Option<Duration>, request: Option<Duration>) {
        self.idle_timeout = idle;
        self.request_timeout = request;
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
        let ciphertext_len = data_len + 1 + RECORD_TAG_BYTES;
        let head = (ciphertext_len as u32).to_be_bytes();
        let mut body = Vec::with_capacity(ciphertext_len);
        body.extend_from_slice(&self.pending_write[..data_len]);
        body.push(content_type);
        let nonce = self.send.nonce();
        if self
            .send
            .cipher
            .encrypt_in_place(&nonce, &head, &mut body)
            .is_err()
        {
            return Err(self.poison("record seal failed"));
        }
        let mut record = Vec::with_capacity(RECORD_HEADER_BYTES + body.len());
        record.extend_from_slice(&head);
        record.extend_from_slice(&body);
        self.send.records += 1;
        self.send.bytes += data_len as u64;
        self.pending_write.drain(..data_len);
        #[cfg(test)]
        trace("record", &record);
        self.inner.write_all(&record)
    }

    /// Reads and opens one record. `Ok(true)` means data was appended,
    /// `Ok(false)` that the peer sent a close record. An end of stream
    /// without one is an error. A timeout keeps the bytes already read, so
    /// the record can be finished by a later call.
    fn fill_record(&mut self, line_deadline: Option<Instant>) -> io::Result<bool> {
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
                    if self
                        .recv
                        .cipher
                        .decrypt_in_place(&nonce, &head, &mut body)
                        .is_err()
                    {
                        return Err(self.poison("record failed authentication"));
                    }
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
                            if !body.is_empty() {
                                return Err(self.poison("close record carries data"));
                            }
                            self.peer_closed = true;
                            return Ok(false);
                        }
                        _ => return Err(self.poison("unknown record content type")),
                    }
                }
            }
            if let Some(deadline) = line_deadline {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "validator link: request deadline passed (timed out)",
                    ));
                }
                self.inner.set_io_timeout(Some(left))?;
            }
            let mut chunk = [0u8; 8192];
            let want = if self.raw.len() < RECORD_HEADER_BYTES {
                RECORD_HEADER_BYTES - self.raw.len()
            } else {
                let len = u32::from_be_bytes(self.raw[..4].try_into().expect("header")) as usize;
                (RECORD_HEADER_BYTES + len - self.raw.len()).min(chunk.len())
            };
            match self.inner.read(&mut chunk[..want]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        LINK_CUT_MESSAGE,
                    ))
                }
                Ok(read) => self.raw.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error)
                    if line_deadline.is_some()
                        && matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "validator link: request deadline passed (timed out)",
                    ))
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Reads one newline-terminated line, at most `max_bytes` long, leaving
    /// anything after the newline buffered. `Ok(None)` is a clean end (a
    /// close record) before any byte of a line.
    pub fn read_line_bounded(&mut self, max_bytes: u64) -> io::Result<Option<Vec<u8>>> {
        self.check_poisoned()?;
        let mut line_deadline: Option<Instant> = None;
        let result = loop {
            let buffered = &self.plain[self.plain_at..];
            if let Some(newline) = buffered.iter().position(|byte| *byte == b'\n') {
                if newline as u64 + 1 > max_bytes {
                    break Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("exceeded {max_bytes} bytes"),
                    ));
                }
                let line = buffered[..=newline].to_vec();
                self.plain_at += newline + 1;
                break Ok(Some(line));
            }
            if buffered.len() as u64 > max_bytes {
                break Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("exceeded {max_bytes} bytes"),
                ));
            }
            if line_deadline.is_none() && (!buffered.is_empty() || !self.raw.is_empty()) {
                line_deadline = self.request_timeout.map(|limit| Instant::now() + limit);
            }
            if self.peer_closed {
                break if buffered.is_empty() {
                    Ok(None)
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "missing newline terminator",
                    ))
                };
            }
            if line_deadline.is_none() {
                if let Some(idle) = self.idle_timeout {
                    if let Err(error) = self.inner.set_io_timeout(Some(idle)) {
                        break Err(error);
                    }
                }
            }
            match self.fill_record(line_deadline) {
                Ok(_) => {
                    if line_deadline.is_none() {
                        line_deadline = self.request_timeout.map(|limit| Instant::now() + limit);
                    }
                }
                Err(error) => break Err(error),
            }
        };
        if line_deadline.is_some() {
            if let Some(idle) = self.idle_timeout {
                let _ = self.inner.set_io_timeout(Some(idle));
            }
        }
        result
    }

    /// Sends a close record so the peer can tell a clean end from a cut.
    pub fn close(&mut self) -> io::Result<()> {
        self.check_poisoned()?;
        self.flush()?;
        self.seal_record(CONTENT_CLOSE, 0)?;
        self.inner.flush()
    }
}

impl<S: LinkTransport> Read for LinkSession<S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.check_poisoned()?;
        if out.is_empty() {
            return Ok(0);
        }
        // An empty data record carries nothing; keep reading rather than
        // report an end of stream.
        while self.plain_at == self.plain.len() {
            if self.peer_closed || !self.fill_record(None)? {
                return Ok(0);
            }
        }
        let available = &self.plain[self.plain_at..];
        let count = available.len().min(out.len());
        out[..count].copy_from_slice(&available[..count]);
        self.plain_at += count;
        Ok(count)
    }
}

impl<S: LinkTransport> Write for LinkSession<S> {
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

/// The address a peer appears to come from, for logs: v4-mapped addresses
/// shown as IPv4.
pub fn display_source(ip: IpAddr) -> String {
    match normalize_ip(ip) {
        IpAddr::V6(v6) if v6 == Ipv6Addr::UNSPECIFIED => "unknown".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
