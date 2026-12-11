//! The validator signer that `rpc-serve` signs finality with.
//!
//! `KeyFileSigner` reads the plaintext key file (`--finality-key-file`) in the
//! signing process. `SocketSigner` asks a separate process,
//! `postfiat-node validator-signer-serve`, over a Unix socket, so the serving
//! process never holds the key. Both implement `ValidatorSigner`, and every
//! finality signing site resolves its signer with `validator_signer_for`:
//! the socket signer `rpc-serve --finality-signer-socket` registered for that
//! path, otherwise the key file. A registered socket never falls back to a
//! file.
//!
//! The protocol is one request per connection: a 4-byte big-endian length,
//! then that many bytes of JSON, answered the same way. The server checks the
//! connecting peer's uid against its allow-list before it reads anything,
//! bounds the request size and gives each request a deadline. It signs only
//! the message kinds the key-file signer signs, chosen by ML-DSA context, and
//! never returns key material.

use super::*;
use postfiat_ordering_fast::{
    CONSENSUS_V2_PROPOSAL_CONTEXT, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, CONSENSUS_V2_VOTE_CONTEXT,
};
use std::io::Read;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub use crate::validator_signer_guard::{
    lower_validator_signer_marks, ConsensusSignerExportV1, ConsensusSignerMarkV1,
    FastSwapSignerExportSwapV1, FastSwapSignerExportV1, FastSwapSigningPayloadV1,
    LowerMarksConsensusExport, LoweredMarkV1, CONSENSUS_SIGNER_EXPORT_SCHEMA_V1,
    FASTSWAP_SIGNER_EXPORT_SCHEMA_V1,
};

pub const VALIDATOR_SIGNER_REQUEST_SCHEMA: &str = "postfiat.validator_signer.request.v1";
pub const VALIDATOR_SIGNER_RESPONSE_SCHEMA: &str = "postfiat.validator_signer.response.v1";
/// The largest messages signed are a block proposal and its block-certificate
/// vote: both carry the block's receipt ids and its FastPay pre-state effects
/// in full (`block_proposal_signature_message`, `block_certificate_vote_message`).
/// Consensus-v2 messages, timeout votes and the transport authentication
/// message (the frame's metadata and payload hash) are under 7 KB.
///
/// Guarantee: the block proposal and certificate vote of every block the
/// chain can store, and every request up to
/// `VALIDATOR_SIGNER_MAX_REQUEST_BYTES`, fit the signer's frame-size limit.
/// A key-file validator signs any block the chain can store, so the bound
/// comes from the largest legal block record, not from today's effect caps.
/// It is not a guarantee for every request a key-file validator can sign: an
/// oversized legacy input without its own bound (a typed field such as a
/// non-root unwrap destination, or a legacy timeout vote's `high_qc_id`) can
/// exceed any finite limit, and such a request is refused by the client
/// with an error that names the limit. A record is limited by its encoded JSON:
/// `MAX_JSONL_RECORD_BYTES` (16 MiB) by default and `MAX_PROFILE_BLOCK_BYTES`
/// (64 MiB) on the root-key profile. The per-effect caps are not used as the
/// bound. The larger of the two limits is used whatever this build's
/// features, so one wire limit serves a signer and a node built differently.
pub const VALIDATOR_SIGNER_MAX_BLOCK_RECORD_BYTES: usize = {
    let default = postfiat_storage::MAX_JSONL_RECORD_BYTES;
    let profile = postfiat_types::validator_profile::MAX_PROFILE_BLOCK_BYTES;
    if profile > default {
        profile
    } else {
        default
    }
};
/// What a proposal or vote message adds beyond the record's receipt ids,
/// effects and header strings: its version tag, chain id, genesis hash,
/// registry root, payload hash, protocol version, the voter's id, `accept` and
/// JSON punctuation, under 1 KB with a 64-byte chain id (the ledger engine's
/// limit). 64 KiB is the budget; a chain or validator id that alone exceeds it
/// is outside the bound.
pub const VALIDATOR_SIGNER_BLOCK_MESSAGE_EXTRA_BYTES: usize = 64 * 1024;
/// Invariant, asserted by the tests: no proposal or certificate-vote message
/// of a storable block exceeds `VALIDATOR_SIGNER_MAX_MESSAGE_BYTES` =
/// 64 MiB + 64 KiB = 67,174,400 bytes. It does not depend on #604's effect
/// caps; the synthetic sizing test does, and is re-run after #604.
pub const VALIDATOR_SIGNER_MAX_MESSAGE_BYTES: usize =
    VALIDATOR_SIGNER_MAX_BLOCK_RECORD_BYTES + VALIDATOR_SIGNER_BLOCK_MESSAGE_EXTRA_BYTES;
/// The request's fixed fields (schema, method, validator id, context) and its
/// JSON framing are under 1 KB; 64 KiB is the margin above them.
const VALIDATOR_SIGNER_REQUEST_MARGIN_BYTES: usize = 64 * 1024;
/// One limit for every request body (the 4-byte length prefix excluded): the
/// request carries the message as hex, so 2 × 67,174,400 + 64 KiB =
/// 134,414,336 bytes.
///
/// A typed request (`payload_json`) carries the message hex and the payload's
/// JSON as an escaped string: 2 × message + escaped payload + fixed fields
/// must fit. Every typed payload the node builds is hundreds of KB at most,
/// except a legacy field with no bound of its own, such as a non-root unwrap
/// destination: a request it pushes beyond this limit is not signed through
/// the socket; the client refuses it with `validator_signer_request_too_large`
/// naming the limit (`refuse_oversized_request`), before it builds the body
/// when the message hex and payload alone exceed it, otherwise before it
/// writes any byte.
pub const VALIDATOR_SIGNER_MAX_REQUEST_BYTES: usize =
    2 * VALIDATOR_SIGNER_MAX_MESSAGE_BYTES + VALIDATOR_SIGNER_REQUEST_MARGIN_BYTES;
/// A request body above this size is large: the former request limit.
const VALIDATOR_SIGNER_LARGE_REQUEST_BYTES: usize = 1024 * 1024;
/// At most this many large request bodies are allocated at once. Another one
/// waits for a free slot, the signer having read only its 4-byte length
/// prefix, and is answered `validator_signer_busy` if its connection's read
/// deadline passes first. A body of exactly
/// `VALIDATOR_SIGNER_LARGE_REQUEST_BYTES` needs no slot.
///
/// This bounds the request frame buffers only, not process memory (a request's
/// strings, its decoded message and the guard's parse of it come on top):
/// 4 × 134,414,336 + 28 × 1 MiB = 567,017,472 bytes (about 541 MiB) with
/// `VALIDATOR_SIGNER_MAX_CONNECTIONS` (32) connections, against
/// 32 × 33,619,968 = 1,075,838,976 bytes before this bound.
const VALIDATOR_SIGNER_MAX_LARGE_REQUESTS: usize = 4;
/// At most this many large requests wait for a slot; another one is answered
/// `validator_signer_busy` at once. A waiter keeps its connection place, so at
/// most eight connection places are occupied by admitted large bodies and
/// their registered waiters, leaving capacity for 24 other connections (a
/// place is taken on accept, before the length prefix is read).
const VALIDATOR_SIGNER_MAX_LARGE_WAITERS: usize = 4;
const _: () = assert!(
    VALIDATOR_SIGNER_MAX_CONNECTIONS
        >= VALIDATOR_SIGNER_MAX_LARGE_REQUESTS + VALIDATOR_SIGNER_MAX_LARGE_WAITERS + 24
);
pub const VALIDATOR_SIGNER_MAX_RESPONSE_BYTES: usize = 64 * 1024;
pub const VALIDATOR_SIGNER_DEFAULT_DEADLINE_MS: u64 = 15_000;
pub const VALIDATOR_SIGNER_MAX_CLIENT_DEADLINE_MS: u64 = 120_000;
const VALIDATOR_SIGNER_MAX_CONNECTIONS: usize = 32;
/// The socket's mode after bind. On Linux a connect to a Unix stream socket
/// needs write permission on the socket file, so the serving user reaches it
/// through the socket's group; the peer-uid allow-list is the real gate.
pub const VALIDATOR_SIGNER_SOCKET_MODE: u32 = 0o660;
/// The context of the authentication on every transport envelope a node
/// sends its peers (`sign_transport_envelope_auth`).
pub const TRANSPORT_AUTH_CONTEXT: &[u8] = b"postfiat-l1-v2/transport-auth/v1";
/// Context of the one-time proof that binds a validator to a Task Node account.
/// The message is the exact challenge Task Node issued.
pub const TASKNODE_VALIDATOR_BINDING_CONTEXT: &[u8] =
    b"postfiat-l1-v2/tasknode-validator-binding/v1";
/// The longest Task Node challenge the signer signs, in bytes.
pub const TASKNODE_CHALLENGE_MAX_BYTES: usize = 512;

/// A Task Node challenge is `pf-tasknode:<nonce>:<account>:<expiry unix>`, at
/// most 30 minutes from now. The signer signs nothing else under the binding
/// context, so the context cannot be used to obtain a signature over other bytes.
pub fn validate_tasknode_challenge(challenge: &str, now_unix: u64) -> Result<(), &'static str> {
    let token = |part: &str, min: usize, max: usize| {
        (min..=max).contains(&part.len())
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    // The length first, then at most five fields: a fifth means too many.
    if challenge.len() > TASKNODE_CHALLENGE_MAX_BYTES {
        return Err("not a Task Node challenge");
    }
    let mut fields = challenge.splitn(5, ':');
    let mut parts = [""; 4];
    for part in &mut parts {
        *part = fields.next().ok_or("not a Task Node challenge")?;
    }
    if fields.next().is_some()
        || parts[0] != "pf-tasknode"
        || !token(parts[1], 32, 128)
        || !token(parts[2], 1, 200)
        || parts[3].is_empty()
        || parts[3].len() > 20
        || !parts[3].bytes().all(|b| b.is_ascii_digit())
    {
        return Err("not a Task Node challenge");
    }
    let expires = parts[3]
        .parse::<u64>()
        .map_err(|_| "not a Task Node challenge")?;
    if expires <= now_unix {
        return Err("the Task Node challenge has expired");
    }
    if expires > now_unix.saturating_add(1_860) {
        return Err("the Task Node challenge is valid for longer than 30 minutes");
    }
    Ok(())
}

/// The proof Task Node's `connect/complete` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TasknodeBindingProof {
    pub validator_id: String,
    pub ml_dsa_public_key: String,
    pub signature: String,
}

/// Which key signs a message: the vote key (`--finality-key-file`, `--key-file`)
/// or the proposal key (`--finality-proposal-key-file`, `--proposal-key-file`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidatorSignerKey {
    Committee,
    Link,
    Vote,
    Proposal,
}

fn signer_key_for_roles(context: &[u8], committee_configured: bool) -> Option<ValidatorSignerKey> {
    if committee_configured
        && (crate::validator_signer_guard::is_fastpay_context(context)
            || crate::validator_signer_guard::is_fastswap_context(context))
    {
        Some(ValidatorSignerKey::Committee)
    } else {
        validator_signer_key_for_context(context)
    }
}

/// The message kinds rpc-serve signs as its validator, by ML-DSA context.
/// With the vote key: block certificate votes, block timeout votes,
/// consensus-v2 prepare, precommit and timeout votes, the transport
/// envelope that carries them to peers, and FastPay and owned-lane votes,
/// apply acknowledgements and fence statuses (the FastPay committee key is
/// the validator key). With the proposal key: block proposal signatures and
/// consensus-v2 proposals. Every other context is refused.
pub fn validator_signer_key_for_context(context: &[u8]) -> Option<ValidatorSignerKey> {
    if cfg!(feature = "new-devnet-accounts")
        && context == postfiat_types::validator_profile::LINK_ENVELOPE_CONTEXT
    {
        return Some(ValidatorSignerKey::Link);
    }
    if crate::validator_signer_guard::is_fastpay_context(context)
        || crate::validator_signer_guard::is_fastswap_context(context)
    {
        return Some(ValidatorSignerKey::Vote);
    }
    if [
        BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
        BLOCK_TIMEOUT_SIGNATURE_CONTEXT,
        CONSENSUS_V2_VOTE_CONTEXT,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        TRANSPORT_AUTH_CONTEXT,
        TASKNODE_VALIDATOR_BINDING_CONTEXT,
        postfiat_types::BLOCK_ATTENDANCE_SIGNATURE_CONTEXT,
    ]
    .contains(&context)
    {
        Some(ValidatorSignerKey::Vote)
    } else if [
        BLOCK_PROPOSAL_SIGNATURE_CONTEXT,
        CONSENSUS_V2_PROPOSAL_CONTEXT,
    ]
    .contains(&context)
    {
        Some(ValidatorSignerKey::Proposal)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorPublicKey {
    pub node_id: String,
    pub algorithm_id: String,
    pub public_key_hex: String,
}

impl From<&ValidatorKeyRecord> for ValidatorPublicKey {
    fn from(record: &ValidatorKeyRecord) -> Self {
        Self {
            node_id: record.node_id.clone(),
            algorithm_id: record.algorithm_id.clone(),
            public_key_hex: record.public_key_hex.clone(),
        }
    }
}

/// Signs as the validator. `validator_id` `None` selects the only key.
pub trait ValidatorSigner: Send + Sync {
    /// The public key that signs messages under `context`.
    fn validator_key(
        &self,
        context: &[u8],
        validator_id: Option<&str>,
    ) -> io::Result<ValidatorPublicKey>;
    fn sign(&self, validator_id: &str, context: &[u8], message: &[u8]) -> io::Result<Vec<u8>>;
}

/// The plaintext key file, read into the signing process.
pub struct KeyFileSigner {
    keys: ValidatorKeyFile,
}

impl KeyFileSigner {
    pub fn open(path: &Path) -> io::Result<Self> {
        let keys = read_validator_key_file(path)?;
        validate_validator_key_file(&keys)?;
        Ok(Self { keys })
    }
}

impl ValidatorSigner for KeyFileSigner {
    fn validator_key(
        &self,
        _context: &[u8],
        validator_id: Option<&str>,
    ) -> io::Result<ValidatorPublicKey> {
        select_validator_key_record(&self.keys, validator_id).map(ValidatorPublicKey::from)
    }

    fn sign(&self, validator_id: &str, context: &[u8], message: &[u8]) -> io::Result<Vec<u8>> {
        let record = select_validator_key_record(&self.keys, Some(validator_id))?;
        #[cfg(feature = "new-devnet-accounts")]
        if record.algorithm_id != ML_DSA_65_ALGORITHM {
            let scheme = postfiat_types::validator_profile::signer_scheme(&record.algorithm_id)
                .map_err(invalid_data)?;
            let secret =
                Zeroizing::new(hex_to_bytes(&record.private_key_hex).map_err(invalid_data)?);
            return postfiat_crypto_provider::signature::sign(scheme, &secret, context, message)
                .map_err(invalid_data);
        }
        sign_for_context(&record.private_key_hex, context, message)
    }
}

/// Signs as the key-file code always has: block votes, timeout votes and
/// proposals with a seed derived from the message, the rest hedged.
fn sign_for_context(private_key_hex: &str, context: &[u8], message: &[u8]) -> io::Result<Vec<u8>> {
    let private_key = Zeroizing::new(hex_to_bytes(private_key_hex).map_err(invalid_data)?);
    let seed = if context == BLOCK_CERTIFICATE_SIGNATURE_CONTEXT {
        Some(block_certificate_signature_seed(message)?)
    } else if context == BLOCK_TIMEOUT_SIGNATURE_CONTEXT {
        Some(block_timeout_signature_seed(message)?)
    } else if context == BLOCK_PROPOSAL_SIGNATURE_CONTEXT {
        Some(block_proposal_signature_seed(message)?)
    } else {
        None
    };
    match seed {
        Some(seed) => ml_dsa_65_sign_with_context_seed(&private_key, message, context, &seed),
        None => ml_dsa_65_sign_with_context(&private_key, message, context),
    }
    .map_err(invalid_data)
}

/// A typed refusal: `<code>: <detail>`, with the code first so the request
/// that failed carries it.
fn signer_error(kind: io::ErrorKind, code: &str, detail: impl std::fmt::Display) -> io::Error {
    io::Error::new(kind, format!("{code}: {detail}"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorSignerRequest {
    pub schema: String,
    /// `describe` or `sign`.
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validator_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_hex: Option<String>,
    /// FastPay and owned-lane contexts only: the typed message as JSON. The
    /// signer re-encodes it, requires the signed bytes, and checks its own
    /// FastPay record against it before signing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorSignerDescription {
    /// The signer process's own uid and pid.
    pub uid: u32,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub link_keys: Vec<ValidatorPublicKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub committee_keys: Vec<ValidatorPublicKey>,
    pub vote_keys: Vec<ValidatorPublicKey>,
    pub proposal_keys: Vec<ValidatorPublicKey>,
    #[serde(default)]
    pub durable_double_sign_protection: bool,
    /// Entries in the signer's FastPay record (input versions and locks it
    /// has signed for).
    #[serde(default)]
    pub fastpay_entries: usize,
    /// The highest consensus height the signer has signed at. Far above the
    /// chain's tip, a caller has pushed the floor out of reach (see the
    /// separate-signer guide).
    #[serde(default)]
    pub highest_signed_height: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorSignerFailure {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorSignerResponse {
    pub schema: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub describe: Option<ValidatorSignerDescription>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ValidatorSignerFailure>,
}

impl ValidatorSignerResponse {
    fn refusal(code: &str, message: impl std::fmt::Display) -> Self {
        Self {
            schema: VALIDATOR_SIGNER_RESPONSE_SCHEMA.to_string(),
            ok: false,
            describe: None,
            public_key_hex: None,
            signature_hex: None,
            error: Some(ValidatorSignerFailure {
                code: code.to_string(),
                message: message.to_string(),
            }),
        }
    }
}

fn write_frame(stream: &mut UnixStream, body: &[u8]) -> io::Result<()> {
    let length = u32::try_from(body.len()).map_err(invalid_data)?;
    stream.write_all(&length.to_be_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

/// Fills `buffer`, every read bounded by `deadline`.
fn read_exact_by(stream: &mut UnixStream, buffer: &mut [u8], deadline: Instant) -> io::Result<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(signer_error(
                io::ErrorKind::TimedOut,
                "validator_signer_timeout",
                "request deadline passed",
            ));
        }
        stream.set_read_timeout(Some(remaining))?;
        match stream.read(&mut buffer[filled..]) {
            Ok(0) => {
                return Err(signer_error(
                    io::ErrorKind::UnexpectedEof,
                    "validator_signer_protocol",
                    "connection closed mid-frame",
                ))
            }
            Ok(read) => filled += read,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(signer_error(
                    io::ErrorKind::TimedOut,
                    "validator_signer_timeout",
                    "request deadline passed",
                ))
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Reads a frame's length prefix and refuses one above `max_bytes`.
fn read_frame_length(
    stream: &mut UnixStream,
    max_bytes: usize,
    deadline: Instant,
) -> io::Result<usize> {
    let mut length = [0u8; 4];
    read_exact_by(stream, &mut length, deadline)?;
    let length = u32::from_be_bytes(length) as usize;
    if length > max_bytes {
        return Err(signer_error(
            io::ErrorKind::InvalidData,
            "validator_signer_request_too_large",
            format!("frame of {length} bytes exceeds {max_bytes}"),
        ));
    }
    Ok(length)
}

fn read_frame_body(
    stream: &mut UnixStream,
    length: usize,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
    let mut body = vec![0u8; length];
    read_exact_by(stream, &mut body, deadline)?;
    Ok(body)
}

/// Reads one frame of at most `max_bytes`, every read bounded by `deadline`.
fn read_frame(stream: &mut UnixStream, max_bytes: usize, deadline: Instant) -> io::Result<Vec<u8>> {
    let length = read_frame_length(stream, max_bytes, deadline)?;
    read_frame_body(stream, length, deadline)
}

#[derive(Debug, Default)]
struct LargeRequestState {
    held: usize,
    waiting: usize,
}

/// The large-request slots in use and waited for, and the signal a waiting
/// request waits on.
#[derive(Debug, Default)]
struct LargeRequestSlots {
    state: Mutex<LargeRequestState>,
    freed: Condvar,
}

impl LargeRequestSlots {
    fn lock(&self) -> std::sync::MutexGuard<'_, LargeRequestState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// (held, waiting). A waiter is counted under the mutex it releases only
    /// when it starts waiting, so a count seen here is a waiter in the wait.
    #[cfg(test)]
    fn counts(&self) -> (usize, usize) {
        let state = self.lock();
        (state.held, state.waiting)
    }
}

/// One of `VALIDATOR_SIGNER_MAX_LARGE_REQUESTS` large-request slots, released
/// on drop.
struct LargeRequestSlot(Arc<LargeRequestSlots>);

impl LargeRequestSlot {
    /// A free slot, waiting for one until `deadline`. Refused at once when
    /// `VALIDATOR_SIGNER_MAX_LARGE_WAITERS` already wait, and whenever the
    /// deadline has passed: it is checked under the mutex before every grant.
    fn take(slots: &Arc<LargeRequestSlots>, deadline: Instant) -> Result<Self, &'static str> {
        let mut state = slots.lock();
        let grantable = |state: &LargeRequestState| {
            state.held < VALIDATOR_SIGNER_MAX_LARGE_REQUESTS && Instant::now() < deadline
        };
        if !grantable(&state) {
            if Instant::now() >= deadline {
                return Err("the deadline passed");
            }
            if state.waiting >= VALIDATOR_SIGNER_MAX_LARGE_WAITERS {
                return Err("too many requests wait");
            }
            state.waiting += 1;
            while !grantable(&state) {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    state.waiting -= 1;
                    return Err("the deadline passed");
                }
                state = slots
                    .freed
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            state.waiting -= 1;
        }
        state.held += 1;
        Ok(Self(slots.clone()))
    }
}

impl Drop for LargeRequestSlot {
    /// Wakes every waiter (at most `VALIDATOR_SIGNER_MAX_LARGE_WAITERS`), so
    /// an expired waiter that leaves cannot strand the freed slot.
    fn drop(&mut self) {
        self.0.lock().held -= 1;
        self.0.freed.notify_all();
    }
}

/// One of `VALIDATOR_SIGNER_MAX_CONNECTIONS` connection places, released on
/// drop.
struct ConnectionPlace(Arc<AtomicUsize>);

impl ConnectionPlace {
    fn take(active: &Arc<AtomicUsize>) -> Option<Self> {
        if active.fetch_add(1, Ordering::SeqCst) >= VALIDATOR_SIGNER_MAX_CONNECTIONS {
            active.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Self(active.clone()))
    }
}

impl Drop for ConnectionPlace {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Reads and parses one request. A body above
/// `VALIDATOR_SIGNER_LARGE_REQUEST_BYTES` needs a large-request slot before it
/// is allocated, waiting for one until `deadline`; the slot is held until the
/// request is answered. The raw body
/// is dropped as soon as it is parsed.
fn read_request(
    stream: &mut UnixStream,
    deadline: Instant,
    large_slots: &Arc<LargeRequestSlots>,
) -> Result<(ValidatorSignerRequest, Option<LargeRequestSlot>), Box<ValidatorSignerResponse>> {
    let refuse =
        |code: &str, message: String| Box::new(ValidatorSignerResponse::refusal(code, message));
    let io_refusal = |error: io::Error| {
        let message = error.to_string();
        let code = message
            .split(':')
            .next()
            .unwrap_or("validator_signer_protocol")
            .to_string();
        refuse(&code, message)
    };
    let length = read_frame_length(stream, VALIDATOR_SIGNER_MAX_REQUEST_BYTES, deadline)
        .map_err(io_refusal)?;
    let slot = if length > VALIDATOR_SIGNER_LARGE_REQUEST_BYTES {
        Some(LargeRequestSlot::take(large_slots, deadline).map_err(|reason| {
            refuse(
                "validator_signer_busy",
                format!(
                    "no slot for a request over {VALIDATOR_SIGNER_LARGE_REQUEST_BYTES} bytes: {reason}"
                ),
            )
        })?)
    } else {
        None
    };
    let body = read_frame_body(stream, length, deadline).map_err(io_refusal)?;
    let request = serde_json::from_slice::<ValidatorSignerRequest>(&body)
        .map_err(|error| refuse("validator_signer_protocol", error.to_string()));
    drop(body);
    Ok((request?, slot))
}

/// The uid of the process at the other end of `stream`, from the kernel.
#[cfg(target_os = "linux")]
pub fn unix_peer_uid(stream: &UnixStream) -> io::Result<u32> {
    use std::os::unix::io::AsRawFd;
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the fd is open for the life of `stream`, and the out-pointer
    // and its length describe one `ucred`.
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut length,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(credentials.uid)
}

#[cfg(all(unix, not(target_os = "linux")))]
pub fn unix_peer_uid(stream: &UnixStream) -> io::Result<u32> {
    use std::os::unix::io::AsRawFd;
    let mut uid = 0;
    let mut gid = 0;
    // SAFETY: the fd is open for the life of `stream`; both out-pointers are valid.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

fn current_euid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatorSignerServeOptions {
    /// Signer-owned durable state; never shared with the RPC user or restored.
    pub state_dir: PathBuf,
    /// First use only: refuses an existing directory. Omit on every restart.
    pub initialize_state: bool,
    /// `--chain-id` and `--genesis-hash`: the one chain domain the guard
    /// signs for. Required with `initialize_state`; on a restart, when given,
    /// they must equal the domain stored in the guard state.
    pub chain_id: Option<String>,
    pub genesis_hash: Option<String>,
    /// `--min-height`: every consensus round below this height is refused.
    /// Set at initialization; on a restart it may only raise the floor.
    pub min_height: Option<u64>,
    /// `--genesis-file`: the chain's genesis (its hash must be the guard
    /// domain's); FastPay limits follow its rules, legacy ones without it.
    pub genesis_file: Option<PathBuf>,
    /// `--import-owned-locks DIR`: a copy of the node's FastPay and
    /// owned-lane lock table (`owned_locks.json`, `owned_locks.wal`), written
    /// into the signer's record so the votes the key made before the move
    /// count. Add-only: also on an existing record.
    pub import_owned_locks: Option<PathBuf>,
    /// `--import-fastswap-state FILE`: the node's FastSwap state as
    /// `postfiat-node fastswap-signer-export` wrote it. Add-only.
    pub import_fastswap_state: Option<PathBuf>,
    /// `--import-consensus-marks FILE`: the consensus rounds the node
    /// recorded signing, as `postfiat-node consensus-signer-export` wrote
    /// them. Raise-only.
    pub import_consensus_marks: Option<PathBuf>,
    pub key_file: PathBuf,
    /// Defaults to `key_file`.
    pub proposal_key_file: Option<PathBuf>,
    pub socket: PathBuf,
    pub allowed_peer_uids: Vec<u32>,
    /// `--socket-group`: the group, by name or gid, the socket is given so
    /// the serving user can connect; `None` keeps the signer's primary group.
    pub socket_group: Option<String>,
    pub deadline_ms: u64,
    /// Stop after this many connections (tests); `None` serves forever.
    pub max_connections: Option<usize>,
}

/// The keys the signer process holds, by role.
struct HeldKeys {
    committee: Option<KeyFileSigner>,
    link: Option<KeyFileSigner>,
    vote: KeyFileSigner,
    proposal: KeyFileSigner,
    /// Has its own locks: one for consensus marks, one for the lane record.
    guard: crate::validator_signer_guard::SignerGuard,
}

impl HeldKeys {
    fn for_key(&self, key: ValidatorSignerKey) -> Option<&KeyFileSigner> {
        match key {
            ValidatorSignerKey::Committee => self.committee.as_ref(),
            ValidatorSignerKey::Link => self.link.as_ref(),
            ValidatorSignerKey::Vote => Some(&self.vote),
            ValidatorSignerKey::Proposal => Some(&self.proposal),
        }
    }

    fn describe(&self) -> ValidatorSignerDescription {
        let public = |signer: &KeyFileSigner| {
            signer
                .keys
                .validators
                .iter()
                .map(ValidatorPublicKey::from)
                .collect()
        };
        ValidatorSignerDescription {
            uid: current_euid(),
            pid: std::process::id(),
            committee_keys: self.committee.as_ref().map(public).unwrap_or_default(),
            link_keys: self.link.as_ref().map(public).unwrap_or_default(),
            vote_keys: public(&self.vote),
            proposal_keys: public(&self.proposal),
            durable_double_sign_protection: self.guard.available(),
            fastpay_entries: self.guard.fastpay_entries(),
            highest_signed_height: self.guard.highest_signed_height(),
        }
    }

    fn answer(&self, request: &ValidatorSignerRequest) -> ValidatorSignerResponse {
        if request.schema != VALIDATOR_SIGNER_REQUEST_SCHEMA {
            return ValidatorSignerResponse::refusal(
                "validator_signer_protocol",
                format!("unknown request schema `{}`", request.schema),
            );
        }
        let mut response = ValidatorSignerResponse {
            schema: VALIDATOR_SIGNER_RESPONSE_SCHEMA.to_string(),
            ok: true,
            describe: None,
            public_key_hex: None,
            signature_hex: None,
            error: None,
        };
        match request.method.as_str() {
            "describe" => response.describe = Some(self.describe()),
            "sign" => {
                let (Some(validator_id), Some(context), Some(message_hex)) = (
                    request.validator_id.as_deref(),
                    request.context.as_deref(),
                    request.message_hex.as_deref(),
                ) else {
                    return ValidatorSignerResponse::refusal(
                        "validator_signer_protocol",
                        "sign needs validator_id, context and message_hex",
                    );
                };
                let Some(key) = signer_key_for_roles(context.as_bytes(), self.committee.is_some())
                else {
                    return ValidatorSignerResponse::refusal(
                        "validator_signer_context_refused",
                        format!("the signer does not sign under `{context}`"),
                    );
                };
                // A binding challenge longer than its bound is refused before
                // its hex is decoded.
                if context.as_bytes() == TASKNODE_VALIDATOR_BINDING_CONTEXT
                    && message_hex.len() > 2 * TASKNODE_CHALLENGE_MAX_BYTES
                {
                    return ValidatorSignerResponse::refusal(
                        "validator_signer_binding_refused",
                        "not a Task Node challenge",
                    );
                }
                let Ok(message) = hex_to_bytes(message_hex) else {
                    return ValidatorSignerResponse::refusal(
                        "validator_signer_protocol",
                        "message_hex is not hex",
                    );
                };
                // Under the binding context the signer signs a current Task
                // Node challenge and nothing else.
                if context.as_bytes() == TASKNODE_VALIDATOR_BINDING_CONTEXT {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |elapsed| elapsed.as_secs());
                    let checked = std::str::from_utf8(&message)
                        .map_err(|_| "not a Task Node challenge")
                        .and_then(|challenge| validate_tasknode_challenge(challenge, now));
                    if let Err(reason) = checked {
                        return ValidatorSignerResponse::refusal(
                            "validator_signer_binding_refused",
                            reason,
                        );
                    }
                }
                let Some(signer) = self.for_key(key) else {
                    return ValidatorSignerResponse::refusal(
                        "validator_signer_key_mismatch",
                        "link key is not configured",
                    );
                };
                let signed = signer
                    .validator_key(context.as_bytes(), Some(validator_id))
                    .and_then(|public| {
                        // Transport and binding signatures take no guard
                        // lock; consensus and lane requests take only their
                        // own record's lock.
                        let guard = &self.guard;
                        if crate::validator_signer_guard::is_fastpay_context(context.as_bytes()) {
                            guard.reserve_fastpay(
                                &public,
                                context.as_bytes(),
                                &message,
                                request.payload_json.as_deref(),
                            )?;
                        } else if crate::validator_signer_guard::is_fastswap_context(
                            context.as_bytes(),
                        ) {
                            guard.reserve_fastswap(
                                &public,
                                context.as_bytes(),
                                &message,
                                request.payload_json.as_deref(),
                            )?;
                        } else {
                            guard.reserve(&public, context.as_bytes(), &message)?;
                        }
                        signer
                            .sign(validator_id, context.as_bytes(), &message)
                            .map(|signature| (public, signature))
                    });
                match signed {
                    Ok((public, signature)) => {
                        response.public_key_hex = Some(public.public_key_hex);
                        response.signature_hex = Some(bytes_to_hex(&signature));
                    }
                    Err(error) => {
                        return ValidatorSignerResponse::refusal(
                            "validator_signer_sign_failed",
                            error,
                        )
                    }
                }
            }
            other => {
                return ValidatorSignerResponse::refusal(
                    "validator_signer_protocol",
                    format!("unknown method `{other}`"),
                )
            }
        }
        response
    }
}

/// The gid of `group`: a number, or a name looked up in the group database.
fn resolve_socket_group(group: &str) -> io::Result<u32> {
    if let Ok(gid) = group.parse::<u32>() {
        return Ok(gid);
    }
    let name = std::ffi::CString::new(group).map_err(invalid_data)?;
    // SAFETY: `name` is a NUL-terminated string; the returned record is read
    // before any other group-database call on this thread.
    let record = unsafe { libc::getgrnam(name.as_ptr()) };
    if record.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("--socket-group `{group}` is not a known group"),
        ));
    }
    // SAFETY: `record` is non-null and points to a valid `group`.
    Ok(unsafe { (*record).gr_gid })
}

/// Binds `socket` with mode `VALIDATOR_SIGNER_SOCKET_MODE` and, with
/// `group`, that group. An existing socket is replaced only when stale; a
/// live one is `validator_signer_socket_in_use`, and anything else is kept.
fn bind_signer_socket(socket: &Path, group: Option<u32>) -> io::Result<UnixListener> {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    match std::fs::symlink_metadata(socket) {
        // Probe before unlinking: a socket something still listens on
        // belongs to a live signer; only a stale file is replaced.
        Ok(metadata) if metadata.file_type().is_socket() => match UnixStream::connect(socket) {
            Ok(_) => {
                return Err(signer_error(
                    io::ErrorKind::AddrInUse,
                    "validator_signer_socket_in_use",
                    format!("a live signer answers on {}", socket.display()),
                ))
            }
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(socket)?
            }
            Err(error) => return Err(error),
        },
        Ok(_) => {
            return Err(signer_error(
                io::ErrorKind::AlreadyExists,
                "validator_signer_socket_path_not_a_socket",
                format!("{} exists and is not a socket", socket.display()),
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = UnixListener::bind(socket)?;
    if let Some(gid) = group {
        std::os::unix::fs::chown(socket, None, Some(gid))?;
    }
    std::fs::set_permissions(
        socket,
        std::fs::Permissions::from_mode(VALIDATOR_SIGNER_SOCKET_MODE),
    )?;
    Ok(listener)
}

type LoadedSignerKeyFiles = (
    KeyFileSigner,
    KeyFileSigner,
    Vec<String>,
    Vec<ValidatorPublicKey>,
    Vec<ValidatorPublicKey>,
);

fn load_signer_key_files(
    key_file: &Path,
    proposal_key_file: Option<&Path>,
) -> io::Result<LoadedSignerKeyFiles> {
    let vote = KeyFileSigner::open(key_file)?;
    let proposal = KeyFileSigner::open(proposal_key_file.unwrap_or(key_file))?;
    let fingerprints = vote
        .keys
        .validators
        .iter()
        .chain(&proposal.keys.validators)
        .map(|key| key_fingerprint(&key.public_key_hex))
        .collect::<io::Result<Vec<_>>>()?;
    let vote_keys = vote
        .keys
        .validators
        .iter()
        .map(ValidatorPublicKey::from)
        .collect::<Vec<_>>();
    let proposal_keys = proposal
        .keys
        .validators
        .iter()
        .map(ValidatorPublicKey::from)
        .collect::<Vec<_>>();
    Ok((vote, proposal, fingerprints, vote_keys, proposal_keys))
}

/// Loads the signer's key file (and optional split proposal key file) and
/// returns `(key_fingerprints, vote_keys)` matching the guard's stored key set.
pub fn load_validator_signer_key_binding(
    key_file: &Path,
    proposal_key_file: Option<&Path>,
) -> io::Result<(Vec<String>, Vec<ValidatorPublicKey>)> {
    load_validator_signer_role_binding(key_file, proposal_key_file, None)
}

pub fn load_validator_signer_role_binding(
    key_file: &Path,
    proposal_key_file: Option<&Path>,
    committee_file: Option<&Path>,
) -> io::Result<(Vec<String>, Vec<ValidatorPublicKey>)> {
    let (_vote, _proposal, mut fingerprints, vote_keys, _proposal_keys) =
        load_signer_key_files(key_file, proposal_key_file)?;
    if let Some(path) = committee_file {
        let committee = KeyFileSigner::open(path)?;
        for record in &committee.keys.validators {
            fingerprints.push(key_fingerprint(&record.public_key_hex)?);
        }
    }
    Ok((fingerprints, vote_keys))
}

fn key_fingerprint(public_key: &str) -> io::Result<String> {
    hex_to_bytes(public_key)
        .map(|bytes| hash_hex("postfiat.validator-signer.key.v1", &bytes))
        .map_err(invalid_data)
}

/// Loads the keys, binds the socket and calls `on_ready` once it accepts.
pub fn validator_signer_serve(
    options: ValidatorSignerServeOptions,
    on_ready: impl FnOnce(&ValidatorSignerDescription),
) -> io::Result<()> {
    validator_signer_serve_with_link(options, None, on_ready)
}

pub fn validator_signer_serve_with_link(
    options: ValidatorSignerServeOptions,
    link_file: Option<&Path>,
    on_ready: impl FnOnce(&ValidatorSignerDescription),
) -> io::Result<()> {
    validator_signer_serve_with_roles(options, link_file, None, on_ready)
}

pub fn validator_signer_serve_with_roles(
    options: ValidatorSignerServeOptions,
    link_file: Option<&Path>,
    committee_file: Option<&Path>,
    on_ready: impl FnOnce(&ValidatorSignerDescription),
) -> io::Result<()> {
    if options.allowed_peer_uids.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "validator-signer-serve needs at least one --allow-peer-uid",
        ));
    }
    if options.deadline_ms == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "validator-signer-serve --deadline-ms must be positive",
        ));
    }
    let (vote, proposal, mut fingerprints, vote_keys, proposal_keys) =
        load_signer_key_files(&options.key_file, options.proposal_key_file.as_deref())?;
    let committee = committee_file.map(KeyFileSigner::open).transpose()?;
    let committee_keys = committee.as_ref().map(|signer| {
        signer
            .keys
            .validators
            .iter()
            .map(ValidatorPublicKey::from)
            .collect::<Vec<_>>()
    });
    if let Some(keys) = &committee_keys {
        if !cfg!(feature = "new-devnet-accounts")
            || keys.is_empty()
            || keys.iter().any(|key| {
                key.algorithm_id != postfiat_types::validator_profile::ACTIVE.algorithm_id()
                    || !vote_keys.iter().any(|vote| {
                        vote.node_id == key.node_id && vote.algorithm_id != ML_DSA_65_ALGORITHM
                    })
            })
        {
            return Err(invalid_data(
                "committee signer needs profiled validators and ML-DSA-87 keys",
            ));
        }
        for key in keys {
            fingerprints.push(key_fingerprint(&key.public_key_hex)?);
        }
    }
    let lane_keys = committee_keys.as_deref().unwrap_or(&vote_keys);
    let link = link_file.map(KeyFileSigner::open).transpose()?;
    if let Some(link) = &link {
        let public: std::collections::BTreeSet<_> = link
            .keys
            .validators
            .iter()
            .map(|k| &k.public_key_hex)
            .collect();
        if !cfg!(feature = "new-devnet-accounts")
            || link.keys.validators.is_empty()
            || public.len() != link.keys.validators.len()
            || link.keys.validators.iter().any(|k| {
                k.algorithm_id != postfiat_types::validator_profile::EMERGENCY.algorithm_id()
                    || !vote_keys
                        .iter()
                        .any(|v| v.node_id == k.node_id && v.algorithm_id != ML_DSA_65_ALGORITHM)
            })
            || vote_keys
                .iter()
                .chain(&proposal_keys)
                .any(|v| public.contains(&v.public_key_hex))
        {
            return Err(invalid_data(
                "link key must be distinct and registered for a profile validator",
            ));
        }
    }
    let domain = match (&options.chain_id, &options.genesis_hash) {
        (Some(chain_id), Some(genesis_hash)) => Some(crate::validator_signer_guard::GuardDomain {
            chain_id: chain_id.clone(),
            genesis_hash: genesis_hash.clone(),
        }),
        (None, None) => None,
        _ => {
            return Err(signer_error(
                io::ErrorKind::InvalidInput,
                "validator_signer_state_invalid",
                "--chain-id and --genesis-hash go together",
            ))
        }
    };
    // Every import file is read and checked before the guard directory is
    // created or opened: a wrong path or a damaged file creates nothing.
    let owned_locks = options
        .import_owned_locks
        .as_deref()
        .map(|path| {
            let metadata = std::fs::metadata(path).map_err(|error| {
                signer_error(
                    error.kind(),
                    "validator_signer_state_invalid",
                    format!(
                        "--import-owned-locks directory `{}` is unreadable: {error}",
                        path.display()
                    ),
                )
            })?;
            if !metadata.is_dir() {
                return Err(signer_error(
                    io::ErrorKind::InvalidInput,
                    "validator_signer_state_invalid",
                    format!(
                        "--import-owned-locks path `{}` is not a directory",
                        path.display()
                    ),
                ));
            }
            crate::consensus_artifacts::load_owned_input_locks_for_snapshot(path)
        })
        .transpose()?;
    let fastswap_export = options
        .import_fastswap_state
        .as_deref()
        .map(
            |file| -> io::Result<crate::validator_signer_guard::FastSwapSignerExportV1> {
                let export = serde_json::from_slice(&std::fs::read(file)?).map_err(invalid_data)?;
                crate::validator_signer_guard::fastswap_export_keys(lane_keys, &export)?;
                Ok(export)
            },
        )
        .transpose()?;
    let consensus_export = options
        .import_consensus_marks
        .as_deref()
        .map(|file| -> io::Result<crate::validator_signer_guard::ConsensusSignerExportV1> {
            let export: crate::validator_signer_guard::ConsensusSignerExportV1 =
                serde_json::from_slice(&std::fs::read(file)?).map_err(invalid_data)?;
            if !vote_keys.iter().any(|key| key.node_id == export.validator_id) {
                return Err(signer_error(
                    io::ErrorKind::InvalidInput,
                    "validator_signer_import_empty",
                    format!(
                        "the consensus export is for `{}`, a validator whose key this signer does not hold",
                        export.validator_id
                    ),
                ));
            }
            Ok(export)
        })
        .transpose()?;
    // The genesis file is read and checked before any guard state is
    // created or changed.
    let genesis = options
        .genesis_file
        .as_deref()
        .map(|file| -> io::Result<postfiat_types::Genesis> {
            let json = std::fs::read_to_string(file)?;
            postfiat_types::Genesis::from_json(&json).map_err(|error| {
                signer_error(
                    io::ErrorKind::InvalidInput,
                    "validator_signer_state_invalid",
                    format!("--genesis-file: {error}"),
                )
            })
        })
        .transpose()?;
    let guard = crate::validator_signer_guard::SignerGuard::open_with_genesis(
        &options.state_dir,
        options.initialize_state,
        fingerprints,
        domain,
        options.min_height,
        genesis.as_ref(),
    )?;
    if let Some(export) = &consensus_export {
        let count = guard.import_consensus_marks(&vote_keys, &proposal_keys, export)?;
        eprintln!(
            "validator-signer-serve: consensus marks: read {} families, raised {} (committed height {})",
            count.read, count.added, export.committed_height
        );
    }
    if let Some(locks) = &owned_locks {
        let count = guard.import_owned_locks(lane_keys, locks)?;
        eprintln!(
            "validator-signer-serve: owned locks: {} in the copy, {} entries read, {} added",
            locks.len(),
            count.read,
            count.added
        );
    }
    if let Some(export) = &fastswap_export {
        let count = guard.import_fastswap_state(lane_keys, export)?;
        eprintln!(
            "validator-signer-serve: FastSwap: {} swaps, {} exits, {} reservations, {} controls in the export; {} entries read, {} added",
            export.swaps.len(),
            export.exits.len(),
            export.reservations.len(),
            export.controls.len(),
            count.read,
            count.added
        );
    }
    let keys = Arc::new(HeldKeys {
        committee,
        link,
        vote,
        proposal,
        guard,
    });
    let group = options
        .socket_group
        .as_deref()
        .map(resolve_socket_group)
        .transpose()?;
    let listener = bind_signer_socket(&options.socket, group)?;
    on_ready(&keys.describe());
    let active = Arc::new(AtomicUsize::new(0));
    let large_slots = Arc::new(LargeRequestSlots::default());
    let allowed = Arc::new(options.allowed_peer_uids.clone());
    let deadline = Duration::from_millis(options.deadline_ms);
    let mut handles = Vec::new();
    let mut accept_errors = AcceptErrorLog::default();
    for (served, stream) in listener.incoming().enumerate() {
        let Some(mut stream) =
            accepted_or_back_off(stream, &mut accept_errors, Instant::now(), &mut |line| {
                eprintln!("{line}")
            })
        else {
            continue;
        };
        if let Some(place) = ConnectionPlace::take(&active) {
            let (keys, allowed, large_slots) = (keys.clone(), allowed.clone(), large_slots.clone());
            let spawned = std::thread::Builder::new()
                .name("validator-signer-conn".to_string())
                .spawn(move || {
                    let _place = place;
                    handle_validator_signer_connection(
                        &keys,
                        &allowed,
                        stream,
                        deadline,
                        &large_slots,
                    );
                });
            match spawned {
                Ok(handle) => handles.push(handle),
                // The system refused a thread (`TasksMax`, memory): the
                // unstarted closure is dropped, closing that connection and
                // releasing its place; the signer keeps accepting.
                Err(error) => {
                    eprintln!(
                        "validator-signer-serve: connection dropped, no thread: {error}; retrying"
                    );
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        } else {
            let refusal =
                ValidatorSignerResponse::refusal("validator_signer_busy", "too many connections");
            let _ = serde_json::to_vec(&refusal).map(|body| write_frame(&mut stream, &body));
        }
        handles.retain(|handle| !handle.is_finished());
        if options.max_connections.is_some_and(|max| served + 1 >= max) {
            break;
        }
    }
    for handle in handles {
        let _ = handle.join();
    }
    Ok(())
}

/// Tells systemd (`Type=notify`) the signer is ready: sends `READY=1` to
/// `$NOTIFY_SOCKET` when it is set. Without it, nothing happens.
pub fn notify_systemd_ready() -> io::Result<()> {
    let Some(target) = std::env::var_os("NOTIFY_SOCKET") else {
        return Ok(());
    };
    let socket = std::os::unix::net::UnixDatagram::unbound()?;
    let target = target.to_string_lossy().into_owned();
    if let Some(name) = target.strip_prefix('@') {
        #[cfg(target_os = "linux")]
        {
            use std::os::linux::net::SocketAddrExt;
            let address = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())?;
            socket.send_to_addr(b"READY=1", &address)?;
            return Ok(());
        }
        #[cfg(not(target_os = "linux"))]
        return Err(io::Error::other(format!("abstract NOTIFY_SOCKET {name}")));
    }
    socket.send_to(b"READY=1", target)?;
    Ok(())
}

/// The accept error log's rate: the first error, then at most one line per
/// `ACCEPT_ERROR_LOG_INTERVAL`, which counts the errors it did not log.
const ACCEPT_ERROR_LOG_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
struct AcceptErrorLog {
    last_logged: Option<Instant>,
    unlogged: u64,
}

/// The accepted stream, or `None` after an accept error and a 50 ms
/// back-off: an accept error (`EMFILE`, `ECONNABORTED`, ...) never ends the
/// serve loop. `emit` receives the first error and then at most one line per
/// second, so a sustained error does not flood the log.
fn accepted_or_back_off(
    accepted: io::Result<UnixStream>,
    log: &mut AcceptErrorLog,
    now: Instant,
    emit: &mut dyn FnMut(&str),
) -> Option<UnixStream> {
    match accepted {
        Ok(stream) => Some(stream),
        Err(error) => {
            let due = log
                .last_logged
                .is_none_or(|last| now.duration_since(last) >= ACCEPT_ERROR_LOG_INTERVAL);
            if due {
                let unlogged = std::mem::take(&mut log.unlogged);
                emit(&if unlogged == 0 {
                    format!("validator-signer-serve: accept failed: {error}; retrying")
                } else {
                    format!(
                        "validator-signer-serve: accept failed: {error}; retrying ({unlogged} more since the last line)"
                    )
                });
                log.last_logged = Some(now);
            } else {
                log.unlogged += 1;
            }
            std::thread::sleep(Duration::from_millis(50));
            None
        }
    }
}

/// Answers one request. A peer whose uid is not allowed gets
/// `validator_signer_peer_refused` before its request is read.
fn handle_validator_signer_connection(
    keys: &HeldKeys,
    allowed_peer_uids: &[u32],
    mut stream: UnixStream,
    deadline: Duration,
    large_slots: &Arc<LargeRequestSlots>,
) {
    let deadline = Instant::now() + deadline;
    let _ = stream.set_write_timeout(Some(deadline.saturating_duration_since(Instant::now())));
    let mut _slot = None;
    let response = match unix_peer_uid(&stream) {
        Ok(uid) if allowed_peer_uids.contains(&uid) => {
            match read_request(&mut stream, deadline, large_slots) {
                Ok((request, slot)) => {
                    _slot = slot;
                    keys.answer(&request)
                }
                Err(refusal) => *refusal,
            }
        }
        Ok(uid) => ValidatorSignerResponse::refusal(
            "validator_signer_peer_refused",
            format!("peer uid {uid} is not allowed"),
        ),
        Err(error) => ValidatorSignerResponse::refusal("validator_signer_peer_refused", error),
    };
    if let Ok(body) = serde_json::to_vec(&response) {
        let _ = write_frame(&mut stream, &body);
    }
}

/// The socket signer client: one connection per request, every request
/// bounded by `deadline`. Built by `describe`, which also records the uid of
/// the process that answered.
#[derive(Debug, Clone)]
pub struct SocketSigner {
    socket: PathBuf,
    deadline: Duration,
    description: ValidatorSignerDescription,
    peer_uid: u32,
}

impl SocketSigner {
    pub fn connect(socket: &Path, deadline: Duration) -> io::Result<Self> {
        let (description, peer_uid) = describe_validator_signer(socket, deadline)?;
        if !description.durable_double_sign_protection {
            return Err(signer_error(
                io::ErrorKind::Other,
                "validator_signer_guard_unavailable",
                "signer does not attest an available durable guard",
            ));
        }
        Ok(Self {
            socket: socket.to_path_buf(),
            deadline,
            description,
            peer_uid,
        })
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn description(&self) -> &ValidatorSignerDescription {
        &self.description
    }

    /// The uid the kernel reported for the signer when it described itself.
    pub fn peer_uid(&self) -> u32 {
        self.peer_uid
    }

    fn keys(&self, key: ValidatorSignerKey) -> &[ValidatorPublicKey] {
        match key {
            ValidatorSignerKey::Committee => &self.description.committee_keys,
            ValidatorSignerKey::Link => &self.description.link_keys,
            ValidatorSignerKey::Vote => &self.description.vote_keys,
            ValidatorSignerKey::Proposal => &self.description.proposal_keys,
        }
    }
}

/// Writes one request frame and reads the response frame before `deadline`.
/// When the server refuses a connection before reading the request (for
/// example, a disallowed peer uid or the connection limit), it writes its
/// refusal frame and closes the socket immediately; `write_frame` can then
/// observe `BrokenPipe` or `ConnectionReset` while the refusal frame is
/// already queued to be read. In that case try `read_frame`, falling back to
/// the original write error if no response frame was sent.
fn exchange_frame(
    stream: &mut UnixStream,
    request_body: &[u8],
    max_response_bytes: usize,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(signer_error(
            io::ErrorKind::TimedOut,
            "validator_signer_timeout",
            "request deadline passed",
        ));
    }
    stream.set_write_timeout(Some(remaining))?;
    match write_frame(stream, request_body) {
        Ok(()) => read_frame(stream, max_response_bytes, deadline),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
            ) =>
        {
            read_frame(stream, max_response_bytes, deadline).map_err(|_| {
                signer_error(
                    io::ErrorKind::BrokenPipe,
                    "validator_signer_unreachable",
                    error,
                )
            })
        }
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Err(signer_error(
                io::ErrorKind::TimedOut,
                "validator_signer_timeout",
                error,
            ))
        }
        Err(error) => Err(signer_error(
            io::ErrorKind::BrokenPipe,
            "validator_signer_unreachable",
            error,
        )),
    }
}

/// Refuses a request body (or a lower bound of it) above
/// `VALIDATOR_SIGNER_MAX_REQUEST_BYTES`; the error names the limit.
fn refuse_oversized_request(body_bytes: usize) -> io::Result<()> {
    if body_bytes > VALIDATOR_SIGNER_MAX_REQUEST_BYTES {
        return Err(signer_error(
            io::ErrorKind::InvalidInput,
            "validator_signer_request_too_large",
            format!(
                "request of at least {body_bytes} bytes exceeds the signer's request limit of {VALIDATOR_SIGNER_MAX_REQUEST_BYTES} bytes"
            ),
        ));
    }
    Ok(())
}

fn exchange_on_stream(
    stream: &mut UnixStream,
    deadline: Instant,
    request: &ValidatorSignerRequest,
) -> io::Result<ValidatorSignerResponse> {
    let body = serde_json::to_vec(request).map_err(invalid_data)?;
    refuse_oversized_request(body.len())?;
    let body = exchange_frame(stream, &body, VALIDATOR_SIGNER_MAX_RESPONSE_BYTES, deadline)?;
    let response: ValidatorSignerResponse = serde_json::from_slice(&body).map_err(|error| {
        signer_error(
            io::ErrorKind::InvalidData,
            "validator_signer_protocol",
            error,
        )
    })?;
    if response.schema != VALIDATOR_SIGNER_RESPONSE_SCHEMA {
        return Err(signer_error(
            io::ErrorKind::InvalidData,
            "validator_signer_protocol",
            format!("unknown response schema `{}`", response.schema),
        ));
    }
    if !response.ok {
        let failure = response.error.unwrap_or(ValidatorSignerFailure {
            code: "validator_signer_protocol".to_string(),
            message: "refused without an error".to_string(),
        });
        return Err(signer_error(
            io::ErrorKind::PermissionDenied,
            &failure.code,
            failure.message,
        ));
    }
    Ok(response)
}

fn exchange(
    socket: &Path,
    deadline: Duration,
    request: &ValidatorSignerRequest,
) -> io::Result<(ValidatorSignerResponse, u32)> {
    let deadline = Instant::now() + deadline;
    let mut stream = UnixStream::connect(socket).map_err(|error| {
        signer_error(
            io::ErrorKind::NotConnected,
            "validator_signer_unreachable",
            format!("connect failed: {error}"),
        )
    })?;
    let peer_uid = unix_peer_uid(&stream)?;
    let response = exchange_on_stream(&mut stream, deadline, request)?;
    Ok((response, peer_uid))
}

/// Asks the signer at `socket` to sign a Task Node challenge for
/// `validator_id`. The signer checks the challenge itself.
pub fn tasknode_binding_proof_via_socket(
    socket: &Path,
    deadline: Duration,
    validator_id: &str,
    challenge: &str,
) -> io::Result<TasknodeBindingProof> {
    let request = ValidatorSignerRequest {
        schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
        method: "sign".to_string(),
        validator_id: Some(validator_id.to_string()),
        context: Some(String::from_utf8_lossy(TASKNODE_VALIDATOR_BINDING_CONTEXT).into_owned()),
        message_hex: Some(bytes_to_hex(challenge.as_bytes())),
        payload_json: None,
    };
    let (response, _) = exchange(socket, deadline, &request)?;
    match (response.public_key_hex, response.signature_hex) {
        (Some(ml_dsa_public_key), Some(signature)) => Ok(TasknodeBindingProof {
            validator_id: validator_id.to_string(),
            ml_dsa_public_key,
            signature,
        }),
        _ => Err(signer_error(
            io::ErrorKind::InvalidData,
            "validator_signer_protocol",
            "sign answered without a key and a signature",
        )),
    }
}

/// Signs a Task Node challenge with the key file a validator without a
/// separate signer process uses. The file must be private to its owner.
pub fn tasknode_binding_proof_from_key_file(
    key_file: &Path,
    validator_id: &str,
    challenge: &str,
    now_unix: u64,
) -> io::Result<TasknodeBindingProof> {
    let refuse =
        |detail: &str| signer_error(io::ErrorKind::InvalidInput, "tasknode_bind_refused", detail);
    refuse_key_file_in_socket_mode(key_file)?;
    validate_tasknode_challenge(challenge, now_unix).map_err(refuse)?;
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(key_file)?;
        if !metadata.is_file() || metadata.mode() & 0o077 != 0 || metadata.len() > 1_048_576 {
            return Err(refuse(
                "the key file must be a private regular file (mode 600 or 400)",
            ));
        }
    }
    let keys: ValidatorKeyFile = serde_json::from_slice(&std::fs::read(key_file)?)
        .map_err(|_| refuse("the key file is not a validator key file"))?;
    let mut records = keys
        .validators
        .iter()
        .filter(|record| record.node_id == validator_id);
    let (Some(record), None) = (records.next(), records.next()) else {
        return Err(refuse("the validator id must match exactly one key record"));
    };
    let scheme = postfiat_types::validator_profile::signer_scheme(&record.algorithm_id)
        .map_err(|_| refuse("unsupported validator binding scheme"))?;
    let private = zeroize::Zeroizing::new(
        hex_to_bytes(&record.private_key_hex).map_err(|_| refuse("invalid private key"))?,
    );
    let public = hex_to_bytes(&record.public_key_hex).map_err(|_| refuse("invalid public key"))?;
    let signature = postfiat_crypto_provider::signature::sign(
        scheme,
        &private,
        TASKNODE_VALIDATOR_BINDING_CONTEXT,
        challenge.as_bytes(),
    )
    .map_err(|_| refuse("validator binding signing failed"))?;
    if postfiat_crypto_provider::signature::verify(
        scheme,
        &public,
        TASKNODE_VALIDATOR_BINDING_CONTEXT,
        challenge.as_bytes(),
        &signature,
    )
    .is_err()
    {
        return Err(refuse(
            "the public and private key of the record do not match",
        ));
    }
    Ok(TasknodeBindingProof {
        validator_id: validator_id.to_string(),
        ml_dsa_public_key: record.public_key_hex.clone(),
        signature: bytes_to_hex(&signature),
    })
}

/// Asks the signer at `socket` to describe itself; returns its description
/// and the uid the kernel reports for the process that answered.
pub fn describe_validator_signer(
    socket: &Path,
    deadline: Duration,
) -> io::Result<(ValidatorSignerDescription, u32)> {
    let request = ValidatorSignerRequest {
        schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
        method: "describe".to_string(),
        validator_id: None,
        context: None,
        message_hex: None,
        payload_json: None,
    };
    let (response, peer_uid) = exchange(socket, deadline, &request)?;
    let description = response.describe.ok_or_else(|| {
        signer_error(
            io::ErrorKind::InvalidData,
            "validator_signer_protocol",
            "describe answered without a description",
        )
    })?;
    Ok((description, peer_uid))
}

fn select_public_key<'a>(
    keys: &'a [ValidatorPublicKey],
    validator_id: Option<&str>,
) -> io::Result<&'a ValidatorPublicKey> {
    match (validator_id.filter(|id| !id.is_empty()), keys) {
        (Some(id), keys) => keys.iter().find(|key| key.node_id == id),
        (None, [key]) => Some(key),
        (None, _) => None,
    }
    .ok_or_else(|| {
        signer_error(
            io::ErrorKind::InvalidInput,
            "validator_signer_key_missing",
            format!(
                "the signer holds no single key for `{}`",
                validator_id.unwrap_or("")
            ),
        )
    })
}

impl ValidatorSigner for SocketSigner {
    fn validator_key(
        &self,
        context: &[u8],
        validator_id: Option<&str>,
    ) -> io::Result<ValidatorPublicKey> {
        let key = signer_key_for_roles(context, !self.description.committee_keys.is_empty())
            .ok_or_else(|| {
                signer_error(
                    io::ErrorKind::InvalidInput,
                    "validator_signer_context_refused",
                    String::from_utf8_lossy(context),
                )
            })?;
        select_public_key(self.keys(key), validator_id).cloned()
    }

    /// Signs over the socket and checks the answer: the public key the signer
    /// described and a signature that verifies under it.
    fn sign(&self, validator_id: &str, context: &[u8], message: &[u8]) -> io::Result<Vec<u8>> {
        self.sign_with_payload(validator_id, context, message, None)
    }
}

impl SocketSigner {
    /// `sign` with the typed message a FastPay or owned-lane context needs
    /// (`ValidatorSignerRequest::payload_json`).
    pub fn sign_with_payload(
        &self,
        validator_id: &str,
        context: &[u8],
        message: &[u8],
        payload_json: Option<&str>,
    ) -> io::Result<Vec<u8>> {
        let expected = self.validator_key(context, Some(validator_id))?;
        // The message hex and the payload (escaping only adds) are a lower
        // bound of the body: refuse before building it.
        refuse_oversized_request(
            message
                .len()
                .saturating_mul(2)
                .saturating_add(payload_json.map_or(0, str::len)),
        )?;
        let request = ValidatorSignerRequest {
            schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
            method: "sign".to_string(),
            validator_id: Some(validator_id.to_string()),
            context: Some(String::from_utf8_lossy(context).into_owned()),
            message_hex: Some(bytes_to_hex(message)),
            payload_json: payload_json.map(str::to_string),
        };
        let (response, _) = exchange(&self.socket, self.deadline, &request)?;
        if response.public_key_hex.as_deref() != Some(expected.public_key_hex.as_str()) {
            return Err(signer_error(
                io::ErrorKind::InvalidData,
                "validator_signer_key_mismatch",
                "the signer answered with a key it did not describe",
            ));
        }
        let signature = response
            .signature_hex
            .as_deref()
            .map(hex_to_bytes)
            .transpose()
            .map_err(invalid_data)?
            .unwrap_or_default();
        let public_key = hex_to_bytes(&expected.public_key_hex).map_err(invalid_data)?;
        let scheme = postfiat_types::validator_profile::signer_scheme(&expected.algorithm_id)
            .map_err(invalid_data)?;
        if postfiat_crypto_provider::signature::verify(
            scheme,
            &public_key,
            context,
            message,
            &signature,
        )
        .is_err()
        {
            return Err(signer_error(
                io::ErrorKind::InvalidData,
                "validator_signer_bad_signature",
                "the signer's signature does not verify",
            ));
        }
        Ok(signature)
    }
}

fn socket_signers() -> &'static Mutex<BTreeMap<PathBuf, Arc<SocketSigner>>> {
    static SIGNERS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<SocketSigner>>>> = OnceLock::new();
    SIGNERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn data_dir_signers() -> &'static Mutex<BTreeMap<PathBuf, Arc<SocketSigner>>> {
    static SIGNERS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<SocketSigner>>>> = OnceLock::new();
    SIGNERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// The `--key-file` a file-mode validator over each data directory signs with.
/// Each entry is a guard id and the configured path, in registration order.
type KeyFileEntries = Vec<(u64, PathBuf)>;

fn data_dir_key_files() -> &'static Mutex<BTreeMap<PathBuf, KeyFileEntries>> {
    static KEY_FILES: OnceLock<Mutex<BTreeMap<PathBuf, KeyFileEntries>>> = OnceLock::new();
    KEY_FILES.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn registry_lock<T>(
    registry: &'static Mutex<BTreeMap<PathBuf, T>>,
) -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, T>> {
    registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The environment variable that carries socket mode to child processes.
pub const VALIDATOR_SIGNER_SOCKET_MODE_ENV: &str = "POSTFIAT_VALIDATOR_SIGNER_SOCKET_MODE";
static SOCKET_SIGNER_MODE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Puts this process, and the child processes it starts, in socket mode:
/// from now on no signing path reads a key file. `rpc-serve
/// --finality-signer-socket` enters it before it serves.
pub fn enter_validator_signer_socket_mode() {
    SOCKET_SIGNER_MODE.store(true, Ordering::SeqCst);
    // Called from the CLI before rpc-serve starts its threads.
    std::env::set_var(VALIDATOR_SIGNER_SOCKET_MODE_ENV, "1");
}

/// `path` with symlinks and `.`/`..` resolved when it exists, else as given.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Refuses to read the key file at `path` in socket mode: the process (or
/// its parent rpc-serve) is in socket mode, or `path` lies inside the data
/// directory of a registered socket signer.
pub fn refuse_key_file_in_socket_mode(path: &Path) -> io::Result<()> {
    let process_mode = SOCKET_SIGNER_MODE.load(Ordering::SeqCst)
        || std::env::var_os(VALIDATOR_SIGNER_SOCKET_MODE_ENV).is_some();
    let resolved = canonical(path);
    let in_registered_data_dir = registry_lock(data_dir_signers())
        .keys()
        .any(|data_dir| resolved.starts_with(data_dir));
    if process_mode || in_registered_data_dir {
        return Err(signer_error(
            io::ErrorKind::PermissionDenied,
            "validator_signer_file_refused_in_socket_mode",
            format!(
                "a validator signer socket is in use; the key file {} is not read",
                path.display()
            ),
        ));
    }
    Ok(())
}

/// The signer behind a key path: the socket signer registered for it, else
/// the key file at that path, which socket mode refuses.
pub fn validator_signer_for(key_file: &Path) -> io::Result<Arc<dyn ValidatorSigner>> {
    if let Some(signer) = registry_lock(socket_signers()).get(&canonical(key_file)) {
        return Ok(signer.clone());
    }
    refuse_key_file_in_socket_mode(key_file)?;
    Ok(Arc::new(KeyFileSigner::open(key_file)?))
}

/// The socket signer registered for `rpc-serve` over `data_dir`, which also
/// signs its transport envelopes.
pub fn registered_validator_signer_for_data_dir(data_dir: &Path) -> Option<Arc<SocketSigner>> {
    registry_lock(data_dir_signers())
        .get(&canonical(data_dir))
        .cloned()
}

pub fn registered_socket_signer(socket: &Path) -> Option<Arc<SocketSigner>> {
    registry_lock(socket_signers())
        .get(&canonical(socket))
        .cloned()
}

/// Keeps a configured vote-key file registered for its data directory; the
/// CLI holds it until the process exits. Dropping it removes only its own entry.
#[must_use = "the key file is registered only while the guard lives"]
#[derive(Debug)]
pub struct ValidatorKeyFileRegistration {
    data_dir: PathBuf,
    id: u64,
}

impl Drop for ValidatorKeyFileRegistration {
    fn drop(&mut self) {
        let mut registry = registry_lock(data_dir_key_files());
        if let Some(entries) = registry.get_mut(&self.data_dir) {
            entries.retain(|(id, _)| *id != self.id);
            if entries.is_empty() {
                registry.remove(&self.data_dir);
            }
        }
    }
}

/// Records that the process over `data_dir` signs with `key_file`, so code
/// given only the data directory (the session hello) signs with that key.
/// The path is made absolute but symlinks are kept, so each use opens the
/// configured pathname afresh, as votes do. A second live registration of the
/// same path is counted; a different path for the same data directory is
/// refused.
pub fn register_validator_key_file_for_data_dir(
    data_dir: &Path,
    key_file: &Path,
) -> io::Result<ValidatorKeyFileRegistration> {
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let data_dir = canonical(data_dir);
    let key_file = std::path::absolute(key_file)?;
    let mut registry = registry_lock(data_dir_key_files());
    let entries = registry.entry(data_dir.clone()).or_default();
    if let Some((_, live)) = entries.first() {
        if *live != key_file {
            return Err(signer_error(
                io::ErrorKind::AlreadyExists,
                "validator_key_file_registration_conflict",
                format!(
                    "data directory {} already signs with {}, not {}",
                    data_dir.display(),
                    live.display(),
                    key_file.display()
                ),
            ));
        }
    }
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    entries.push((id, key_file));
    Ok(ValidatorKeyFileRegistration { data_dir, id })
}

/// The key file registered for `data_dir` and still live, if any.
pub fn registered_validator_key_file_for_data_dir(data_dir: &Path) -> Option<PathBuf> {
    registry_lock(data_dir_key_files())
        .get(&canonical(data_dir))
        .and_then(|entries| entries.first())
        .map(|(_, path)| path.clone())
}

/// Keeps a socket signer registered while `rpc-serve` runs.
#[derive(Debug)]
pub struct SocketSignerRegistration {
    socket: PathBuf,
    data_dir: PathBuf,
}

impl Drop for SocketSignerRegistration {
    fn drop(&mut self) {
        // `socket` and `data_dir` are the canonical paths registered.
        registry_lock(socket_signers()).remove(&self.socket);
        registry_lock(data_dir_signers()).remove(&self.data_dir);
    }
}

struct ExpectedSignerIdentity {
    registry_record: ValidatorRegistryRecord,
    profile_link_key: Option<String>,
}

fn next_signer_identity(data_dir: &Path, node_id: &str) -> io::Result<ExpectedSignerIdentity> {
    let registry = read_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE))?;
    #[cfg(feature = "new-devnet-accounts")]
    if data_dir.join(postfiat_storage::GENESIS_FILE).try_exists()? {
        let genesis = NodeStore::try_new_read_only(data_dir)?.read_genesis()?;
        if let Some(profile) = &genesis.validator_profile {
            // Use a live store with the bounded transactional writer lease rather
            // than `try_new_read_only`: read-only redb opens fail immediately on
            // sibling-process contention during concurrent startup and readiness.
            // Resolve vote/proposal and profile link keys from the same single
            // epoch snapshot so a concurrent rotation cannot split them.
            let store = NodeStore::try_new(data_dir)?;
            let _store_lease = store.transactional_store_lease()?;
            let governance = store.read_governance()?;
            let next_height =
                read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?
                    .height
                    .checked_add(1)
                    .ok_or_else(|| invalid_data("block height overflow"))?;
            let (_, next) = consensus_artifacts::vote_registry_at(
                &genesis,
                &governance,
                &registry,
                next_height,
            )?;
            let registry_record = validator_registry_record(&next, node_id)?.clone();
            let link_key = profile
                .epoch_at(&governance.validator_changes, next_height)
                .map_err(invalid_data)?
                .members
                .into_iter()
                .find(|member| member.validator_id == node_id)
                .map(|member| member.link_key)
                .ok_or_else(|| {
                    signer_error(
                        io::ErrorKind::InvalidData,
                        "validator_signer_key_mismatch",
                        format!(
                            "validator `{node_id}` is not registered in the active validator profile"
                        ),
                    )
                })?;
            return Ok(ExpectedSignerIdentity {
                registry_record,
                profile_link_key: Some(link_key),
            });
        }
    }
    Ok(ExpectedSignerIdentity {
        registry_record: validator_registry_record(&registry, node_id)?.clone(),
        profile_link_key: None,
    })
}

fn description_holds_link_key(
    description: &ValidatorSignerDescription,
    registered_link_key: &str,
    node_id: &str,
) -> io::Result<()> {
    #[cfg(not(feature = "new-devnet-accounts"))]
    {
        let _ = (description, registered_link_key, node_id);
        Ok(())
    }
    #[cfg(feature = "new-devnet-accounts")]
    {
        let held = select_public_key(&description.link_keys, Some(node_id)).map_err(|_| {
            signer_error(
                io::ErrorKind::InvalidData,
                "validator_signer_link_key_missing",
                format!(
                    "the signer holds no Link key for `{node_id}` (start validator-signer-serve with --link-key-file)"
                ),
            )
        })?;
        if held.algorithm_id != postfiat_types::validator_profile::EMERGENCY.algorithm_id()
            || held.public_key_hex != registered_link_key
        {
            return Err(signer_error(
                io::ErrorKind::InvalidData,
                "validator_signer_key_mismatch",
                format!(
                    "the signer's Link key for `{node_id}` is not the registered profile link key"
                ),
            ));
        }
        Ok(())
    }
}

/// Whether a signer that described itself as `description` holds the active
/// validator-profile link key recorded in `data_dir` for `node_id`.
/// On non-profile chains this is a no-op.
pub fn validator_signer_holds_registered_link_key(
    description: &ValidatorSignerDescription,
    data_dir: &Path,
    node_id: &str,
) -> io::Result<()> {
    let expected = next_signer_identity(data_dir, node_id)?;
    if let Some(link_key) = expected.profile_link_key.as_deref() {
        description_holds_link_key(description, link_key, node_id)?;
    }
    Ok(())
}

/// Atomically verifies from a single epoch snapshot that `description` holds
/// the registered vote, proposal, and (on validator-profile chains) link keys
/// for `node_id`.
pub fn validator_signer_holds_registered_profile_keys(
    description: &ValidatorSignerDescription,
    data_dir: &Path,
    node_id: &str,
) -> io::Result<()> {
    let expected = next_signer_identity(data_dir, node_id)?;
    description_holds_key(description, &expected.registry_record, node_id)?;
    if let Some(link_key) = expected.profile_link_key.as_deref() {
        description_holds_link_key(description, link_key, node_id)?;
    }
    Ok(())
}

/// The readiness form of [`validator_signer_holds_registered_profile_keys`]:
/// `Ok(false)` when any required role key (vote, proposal, or profile link)
/// does not match the active epoch snapshot, and an error only when the
/// registry/profile state cannot be read or does not record `node_id`.
pub fn validator_signer_profile_keys_match_registry(
    description: &ValidatorSignerDescription,
    data_dir: &Path,
    node_id: &str,
) -> io::Result<bool> {
    let expected = next_signer_identity(data_dir, node_id)?;
    let vote_ok = description_holds_key(description, &expected.registry_record, node_id).is_ok();
    let link_ok = match expected.profile_link_key.as_deref() {
        Some(link_key) => description_holds_link_key(description, link_key, node_id).is_ok(),
        None => true,
    };
    Ok(vote_ok && link_ok)
}

/// Whether a signer that described itself as `description` holds, for both
/// roles, the key the validator registry in `data_dir` records for
/// `node_id`. rpc-serve checks it at startup and on every readiness read.
pub fn validator_signer_holds_registered_key(
    description: &ValidatorSignerDescription,
    data_dir: &Path,
    node_id: &str,
) -> io::Result<()> {
    let expected = next_signer_identity(data_dir, node_id)?;
    description_holds_key(description, &expected.registry_record, node_id)
}

/// The readiness form of [`validator_signer_holds_registered_key`]:
/// `Ok(false)` when the signer holds another key (or none) for `node_id`,
/// and an error only when the registry cannot be read or does not record
/// `node_id`, so an unreadable registry is never reported as a key mismatch.
pub fn validator_signer_key_matches_registry(
    description: &ValidatorSignerDescription,
    data_dir: &Path,
    node_id: &str,
) -> io::Result<bool> {
    let expected = next_signer_identity(data_dir, node_id)?;
    Ok(description_holds_key(description, &expected.registry_record, node_id).is_ok())
}

/// Whether `description` holds, for both roles, exactly `registered`.
fn description_holds_key(
    description: &ValidatorSignerDescription,
    registered: &ValidatorRegistryRecord,
    node_id: &str,
) -> io::Result<()> {
    for (key, held) in [
        (ValidatorSignerKey::Vote, &description.vote_keys),
        (ValidatorSignerKey::Proposal, &description.proposal_keys),
    ] {
        let held = select_public_key(held, Some(node_id))?;
        if held.algorithm_id != registered.algorithm_id
            || held.public_key_hex != registered.public_key_hex
        {
            return Err(signer_error(
                io::ErrorKind::InvalidData,
                "validator_signer_key_mismatch",
                format!("the signer's {key:?} key for `{node_id}` is not the registered key"),
            ));
        }
    }
    Ok(())
}

/// The consensus rounds the node in `data_dir` recorded signing as
/// `validator_id`, for `validator-signer-serve --import-consensus-marks`:
/// its committed height, the rounds of its block-proposal vote locks (votes,
/// and a proposer's own proposals, legacy and consensus v2) and the highest
/// prepare, precommit and timeout rounds of its consensus-v2 safety files.
/// Read-only; run with the validator's units stopped.
pub fn consensus_signer_export(
    data_dir: &Path,
    validator_id: &str,
) -> io::Result<ConsensusSignerExportV1> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let genesis_hash = genesis_hash(&genesis);
    let committed_height = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })?
    .block_height;
    let mut marks = Vec::new();
    let mark = |family: &str, height: u64, view: u64| ConsensusSignerMarkV1 {
        family: family.to_string(),
        height,
        view,
    };
    if let Some((height, view)) =
        crate::vote_locks::recorded_vote_lock_rounds(data_dir, validator_id)?
            .into_iter()
            .max()
    {
        for family in ["block_vote", "block_proposal", "v2_proposal"] {
            marks.push(mark(family, height, view));
        }
    }
    let [prepare, precommit, timeout] =
        recorded_consensus_v2_rounds(data_dir, &genesis.chain_id, &genesis_hash)?;
    for (family, round) in [
        ("v2_prepare", prepare),
        ("v2_precommit", precommit),
        ("v2_timeout", timeout),
    ] {
        if let Some(round) = round {
            marks.push(mark(family, round.height, round.view));
        }
    }
    if let Some(round) = prepare {
        // A proposer prepares its own proposal: no other proposal at or
        // below that round.
        marks.push(mark("v2_proposal", round.height, round.view));
    }
    Ok(ConsensusSignerExportV1 {
        schema: CONSENSUS_SIGNER_EXPORT_SCHEMA_V1.to_string(),
        validator_id: validator_id.to_string(),
        chain_id: genesis.chain_id,
        genesis_hash,
        committed_height,
        marks,
    })
}

/// The highest height the node's own records say this validator signed at
/// (vote locks and consensus-v2 safety files), or `None`.
pub fn node_recorded_signed_height(data_dir: &Path, validator_id: &str) -> io::Result<Option<u64>> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let genesis_hash = genesis_hash(&genesis);
    let locks = crate::vote_locks::recorded_vote_lock_rounds(data_dir, validator_id)?
        .into_iter()
        .map(|(height, _)| height)
        .max();
    let rounds = recorded_consensus_v2_rounds(data_dir, &genesis.chain_id, &genesis_hash)?;
    Ok(rounds
        .into_iter()
        .flatten()
        .map(|round| round.height)
        .chain(locks)
        .max())
}

/// How far the signer's highest signed height may trail the node's own
/// records: the node records a round before it asks the signer, so a few
/// rounds in flight (or refused) are normal. A signer further behind was
/// restored from an older copy, or is not the one this key signed with.
pub const VALIDATOR_SIGNER_BEHIND_SLACK: u64 = 64;

/// Refuses a signer whose highest signed height is more than
/// `VALIDATOR_SIGNER_BEHIND_SLACK` below what the node itself recorded.
pub fn refuse_validator_signer_behind(
    description: &ValidatorSignerDescription,
    node_highest: Option<u64>,
) -> io::Result<()> {
    let Some(node_highest) = node_highest else {
        return Ok(());
    };
    let signer = description.highest_signed_height.unwrap_or(0);
    if signer.saturating_add(VALIDATOR_SIGNER_BEHIND_SLACK) < node_highest {
        return Err(signer_error(
            io::ErrorKind::InvalidData,
            "validator_signer_state_behind",
            format!(
                "the signer's highest signed height is {signer}, the node recorded signing at {node_highest}: \
                 the signer state is older than the key's history (restored from a copy, or another signer). \
                 Never run two signers for one key; import the node's consensus marks \
                 (`consensus-signer-export`, then `--import-consensus-marks`) only if this is the key's one signer"
            ),
        ));
    }
    Ok(())
}

/// Per-request client deadline when talking to a validator signer over its
/// Unix socket: `POSTFIAT_VALIDATOR_SIGNER_DEADLINE_MS`,
/// [`VALIDATOR_SIGNER_DEFAULT_DEADLINE_MS`] (15 s) by default, bounded to
/// [`VALIDATOR_SIGNER_MAX_CLIENT_DEADLINE_MS`] (120 s).
pub fn validator_signer_client_deadline() -> Duration {
    std::env::var("POSTFIAT_VALIDATOR_SIGNER_DEADLINE_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map_or(
            Duration::from_millis(VALIDATOR_SIGNER_DEFAULT_DEADLINE_MS),
            |ms| Duration::from_millis(ms.min(VALIDATOR_SIGNER_MAX_CLIENT_DEADLINE_MS)),
        )
}

/// How long `register_validator_signer_socket` keeps trying to reach a
/// signer that is not answering yet (starting, or restarting):
/// `POSTFIAT_VALIDATOR_SIGNER_PATIENCE_MS`, 60 s by default.
pub fn validator_signer_register_patience() -> Duration {
    std::env::var("POSTFIAT_VALIDATOR_SIGNER_PATIENCE_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(Duration::from_secs(60), Duration::from_millis)
}

/// Connects `rpc-serve` over `data_dir` to the signer at `socket`: the signer
/// must answer `describe` and hold, for both roles, the key the validator
/// registry records for `node_id`, and must not be behind the node's own
/// records. A signer that does not answer yet is retried with backoff for
/// `patience`; a key or state refusal is final.
/// Nothing is registered on a refusal.
pub fn register_validator_signer_socket(
    socket: &Path,
    data_dir: &Path,
    node_id: &str,
    deadline: Duration,
    patience: Duration,
) -> io::Result<SocketSignerRegistration> {
    let started = Instant::now();
    let mut backoff = Duration::from_millis(100);
    let signer = loop {
        match SocketSigner::connect(socket, deadline) {
            Ok(signer) => break signer,
            Err(error)
                if started.elapsed() < patience
                    && error
                        .to_string()
                        .starts_with("validator_signer_unreachable") =>
            {
                eprintln!(
                    "validator signer at {} not answering yet ({error}); retrying in {} ms",
                    socket.display(),
                    backoff.as_millis()
                );
                std::thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(2));
            }
            Err(error) => return Err(error),
        }
    };
    validator_signer_holds_registered_profile_keys(signer.description(), data_dir, node_id)?;
    refuse_validator_signer_behind(
        signer.description(),
        node_recorded_signed_height(data_dir, node_id)?,
    )?;
    let signer = Arc::new(signer);
    let (socket, data_dir) = (canonical(socket), canonical(data_dir));
    registry_lock(socket_signers()).insert(socket.clone(), signer.clone());
    registry_lock(data_dir_signers()).insert(data_dir.clone(), signer);
    Ok(SocketSignerRegistration { socket, data_dir })
}

#[cfg(test)]
mod validator_signer_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "pf-vsig-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("root");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))
            .expect("private test root");
        crate::validator_signer_guard::test_roots::register(&root);
        root
    }

    fn key_file(root: &Path, name: &str, node_id: &str) -> (PathBuf, ValidatorKeyRecord) {
        let pair = ml_dsa_65_keygen_from_seed(&[name.len() as u8; 32]);
        let record = ValidatorKeyRecord {
            node_id: node_id.to_string(),
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: bytes_to_hex(&pair.public_key),
            private_key_hex: bytes_to_hex(&pair.private_key),
        };
        let path = root.join(name);
        write_validator_key_file(
            &path,
            &ValidatorKeyFile {
                validators: vec![record.clone()],
            },
        )
        .expect("write key file");
        (path, record)
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn file_binding_challenge_uses_registered_voting_scheme() {
        use postfiat_crypto_provider::signature::{self, SignatureScheme};
        use postfiat_types::validator_profile::{ACTIVE, EMERGENCY};
        let root = temp_root("binding-schemes");
        let challenge = format!("pf-tasknode:{}:offline-fixture:1200", "a".repeat(32));
        for scheme in [SignatureScheme::MlDsa65, ACTIVE, EMERGENCY] {
            let key = signature::keygen(scheme).unwrap();
            let path = root.join("vote.json");
            let record = ValidatorKeyRecord {
                node_id: "validator-0".into(),
                algorithm_id: scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            };
            write_validator_key_file(
                &path,
                &ValidatorKeyFile {
                    validators: vec![record],
                },
            )
            .unwrap();
            let proof =
                tasknode_binding_proof_from_key_file(&path, "validator-0", &challenge, 1000)
                    .unwrap();
            signature::verify(
                scheme,
                &key.public_key,
                TASKNODE_VALIDATOR_BINDING_CONTEXT,
                challenge.as_bytes(),
                &hex_to_bytes(&proof.signature).unwrap(),
            )
            .unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    fn serve(root: &Path, allowed: Vec<u32>, deadline_ms: u64) -> (PathBuf, ValidatorKeyRecord) {
        let (socket, record, _) = serve_domain(
            root,
            allowed,
            deadline_ms,
            "signer-test",
            &"a".repeat(96),
            None,
        );
        (socket, record)
    }

    /// Serves until `max_connections` connections were accepted; join the
    /// handle before removing `root`.
    fn serve_domain(
        root: &Path,
        allowed: Vec<u32>,
        deadline_ms: u64,
        chain_id: &str,
        genesis_hash: &str,
        max_connections: Option<usize>,
    ) -> (PathBuf, ValidatorKeyRecord, std::thread::JoinHandle<()>) {
        let (key, record) = key_file(root, "vote.json", "validator-0");
        let socket = root.join("signer.sock");
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let options = ValidatorSignerServeOptions {
            state_dir: root.join("guard"),
            initialize_state: true,
            chain_id: Some(chain_id.to_string()),
            genesis_hash: Some(genesis_hash.to_string()),
            min_height: None,
            genesis_file: None,
            import_owned_locks: None,
            import_fastswap_state: None,
            import_consensus_marks: None,
            key_file: key,
            proposal_key_file: None,
            socket: socket.clone(),
            allowed_peer_uids: allowed,
            socket_group: None,
            deadline_ms,
            max_connections,
        };
        let server = std::thread::spawn(move || {
            validator_signer_serve(options, |_| ready_tx.send(()).expect("ready"))
                .expect("signer serve")
        });
        ready_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("signer ready");
        (socket, record, server)
    }

    fn raw_request(socket: &Path, body: &[u8]) -> ValidatorSignerResponse {
        let mut stream = UnixStream::connect(socket).expect("connect");
        let body = exchange_frame(
            &mut stream,
            body,
            VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
            Instant::now() + Duration::from_secs(10),
        )
        .expect("response");
        serde_json::from_slice(&body).expect("response json")
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn profile_socket_uses_an_independent_link_identity() {
        use postfiat_crypto_provider::signature;
        use postfiat_types::validator_profile::{ACTIVE, EMERGENCY, LINK_ENVELOPE_CONTEXT};
        let root = temp_root("profile-link");
        let make_key = |name: &str, scheme| {
            let key = signature::keygen(scheme).expect("profile key");
            let record = ValidatorKeyRecord {
                node_id: "validator-0".into(),
                algorithm_id: scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            };
            let path = root.join(name);
            write_validator_key_file(
                &path,
                &ValidatorKeyFile {
                    validators: vec![record],
                },
            )
            .unwrap();
            (path, key.public_key)
        };
        let (active_file, active) = make_key("vote.json", EMERGENCY);
        let (committee_file, committee) = make_key("committee.json", ACTIVE);
        let (link_file, link) = make_key("link.json", EMERGENCY);
        let socket = root.join("signer.sock");
        let options = ValidatorSignerServeOptions {
            state_dir: root.join("guard"),
            initialize_state: true,
            chain_id: Some("profile-signer".into()),
            genesis_hash: Some("a".repeat(96)),
            min_height: None,
            genesis_file: None,
            import_owned_locks: None,
            import_fastswap_state: None,
            import_consensus_marks: None,
            key_file: active_file,
            proposal_key_file: None,
            socket: socket.clone(),
            allowed_peer_uids: vec![current_euid()],
            socket_group: None,
            deadline_ms: 10000,
            max_connections: Some(2),
        };
        let mut reused = options.clone();
        reused.key_file = link_file.clone();
        assert!(validator_signer_serve_with_link(reused, Some(&link_file), |_| {}).is_err());
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            validator_signer_serve_with_roles(
                options,
                Some(&link_file),
                Some(&committee_file),
                |_| tx.send(()).unwrap(),
            )
        });
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let client = SocketSigner::connect(&socket, Duration::from_secs(10)).unwrap();
        assert_eq!(
            client.description().vote_keys[0].public_key_hex,
            bytes_to_hex(&active)
        );
        assert_eq!(
            client.description().link_keys[0].public_key_hex,
            bytes_to_hex(&link)
        );
        assert_eq!(
            client
                .validator_key(
                    postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
                    Some("validator-0")
                )
                .unwrap()
                .public_key_hex,
            bytes_to_hex(&committee)
        );
        assert_eq!(
            client
                .validator_key(CONSENSUS_V2_VOTE_CONTEXT, Some("validator-0"))
                .unwrap()
                .public_key_hex,
            bytes_to_hex(&active)
        );
        let signature = client
            .sign("validator-0", LINK_ENVELOPE_CONTEXT, b"frame")
            .unwrap();
        signature::verify(
            EMERGENCY,
            &link,
            LINK_ENVELOPE_CONTEXT,
            b"frame",
            &signature,
        )
        .unwrap();
        handle.join().unwrap().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn signer_describes_its_public_key_and_uid_and_never_returns_key_material() {
        let root = temp_root("describe");
        let (socket, record) = serve(&root, vec![current_euid()], 5_000);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&socket)
            .expect("socket")
            .permissions()
            .mode();
        // Owner and group read-write: a peer of another user needs write
        // permission on the socket to connect.
        assert_eq!(mode & 0o777, 0o660, "socket mode {:o}", mode & 0o777);
        assert_eq!(VALIDATOR_SIGNER_SOCKET_MODE, 0o660);
        let (description, peer_uid) =
            describe_validator_signer(&socket, Duration::from_secs(5)).expect("describe");
        assert_eq!(peer_uid, current_euid());
        assert_eq!(description.uid, current_euid());
        assert_eq!(
            description.vote_keys,
            vec![ValidatorPublicKey::from(&record)]
        );
        assert_eq!(
            description.proposal_keys,
            vec![ValidatorPublicKey::from(&record)]
        );
        let raw = serde_json::to_string(&raw_request(
            &socket,
            br#"{"schema":"postfiat.validator_signer.request.v1","method":"describe"}"#,
        ))
        .expect("json");
        assert!(
            !raw.contains(&record.private_key_hex),
            "describe leaked the key"
        );
        assert!(!raw.contains("private_key"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_registered_data_directory_refuses_every_key_file_read() {
        let root = temp_root("socket-mode");
        let (socket, _) = serve(&root, vec![current_euid()], 5_000);
        let data_dir = root.join("node");
        std::fs::create_dir_all(&data_dir).expect("data dir");
        let signer =
            Arc::new(SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect"));
        registry_lock(data_dir_signers()).insert(canonical(&data_dir), signer);
        let refused = |error: io::Error| {
            assert!(
                error
                    .to_string()
                    .starts_with("validator_signer_file_refused_in_socket_mode"),
                "{error}"
            )
        };
        refused(
            validator_signer_for(&data_dir.join(VALIDATOR_KEYS_FILE))
                .err()
                .expect("refused"),
        );
        refused(
            validator_signer_for(&data_dir.join(".").join(VALIDATOR_KEYS_FILE))
                .err()
                .expect("refused"),
        );
        // The local-certificate path that reads or creates every validator
        // key in the data directory.
        refused(
            crate::storage_commit::ensure_validator_keys_for_validators(
                &NodeStore::new(&data_dir),
                &["validator-0".to_string()],
            )
            .expect_err("refused"),
        );
        assert!(!data_dir.join(VALIDATOR_KEYS_FILE).exists());
        registry_lock(data_dir_signers()).remove(&canonical(&data_dir));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_accept_error_backs_off_and_keeps_serving() {
        let mut log = AcceptErrorLog::default();
        let mut lines = Vec::new();
        for errno in [libc::EMFILE, libc::ECONNABORTED, libc::ENFILE] {
            let started = Instant::now();
            let accepted = accepted_or_back_off(
                Err(io::Error::from_raw_os_error(errno)),
                &mut log,
                started,
                &mut |line| lines.push(line.to_string()),
            );
            assert!(accepted.is_none());
            assert!(started.elapsed() >= Duration::from_millis(50));
        }
        assert_eq!(
            lines.len(),
            1,
            "three errors within a second log one line: {lines:?}"
        );
        let (stream, _peer) = UnixStream::pair().expect("pair");
        assert!(accepted_or_back_off(Ok(stream), &mut log, Instant::now(), &mut |_| {}).is_some());
    }

    #[test]
    fn a_sustained_accept_error_logs_the_first_line_and_then_one_per_second() {
        let mut log = AcceptErrorLog::default();
        let mut lines = Vec::new();
        let start = Instant::now();
        // 45 EMFILE errors 50 ms apart, as the back-off spaces them: 2.2 s.
        for step in 0..45 {
            let now = start + Duration::from_millis(50 * step);
            let accepted = accepted_or_back_off(
                Err(io::Error::from_raw_os_error(libc::EMFILE)),
                &mut log,
                now,
                &mut |line| lines.push(line.to_string()),
            );
            assert!(accepted.is_none());
        }
        // At 0 s, 1 s and 2 s: three lines, not 45.
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(!lines[0].contains("more since"), "{}", lines[0]);
        assert!(
            lines[1].ends_with("(19 more since the last line)"),
            "{}",
            lines[1]
        );
        assert!(
            lines[2].ends_with("(19 more since the last line)"),
            "{}",
            lines[2]
        );
        assert_eq!(log.unlogged, 4);
    }

    #[test]
    fn readiness_separates_an_unreadable_registry_from_a_key_mismatch() {
        let root = temp_root("registry");
        let (_, record) = key_file(&root, "vote.json", "validator-0");
        let (_, other) = key_file(&root, "another.json", "validator-0");
        let describe = |key: &ValidatorKeyRecord| ValidatorSignerDescription {
            uid: current_euid(),
            pid: std::process::id(),
            durable_double_sign_protection: true,
            fastpay_entries: 0,
            highest_signed_height: None,
            link_keys: vec![],
            committee_keys: vec![],
            vote_keys: vec![ValidatorPublicKey::from(key)],
            proposal_keys: vec![ValidatorPublicKey::from(key)],
        };
        let data_dir = root.join("node");
        std::fs::create_dir_all(&data_dir).expect("data dir");
        let registry = data_dir.join(VALIDATOR_REGISTRY_FILE);
        std::fs::write(
            &registry,
            serde_json::to_vec(&ValidatorRegistry {
                validators: vec![ValidatorRegistryRecord {
                    node_id: "validator-0".to_string(),
                    algorithm_id: record.algorithm_id.clone(),
                    public_key_hex: record.public_key_hex.clone(),
                }],
            })
            .expect("registry json"),
        )
        .expect("write registry");
        let matches =
            |key| validator_signer_key_matches_registry(&describe(key), &data_dir, "validator-0");
        assert!(matches(&record).expect("readable registry"));
        // A signer holding another key: a key mismatch, not a read failure.
        assert!(!matches(&other).expect("readable registry"));
        // An unreadable registry is an error, never a mismatch.
        std::fs::write(&registry, b"{ not a registry").expect("corrupt registry");
        assert!(matches(&record).is_err());
        std::fs::remove_file(&registry).expect("remove registry");
        assert!(matches(&record).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_live_signer_keeps_its_socket_and_a_stale_socket_is_replaced() {
        let root = temp_root("in-use");
        let (socket, _) = serve(&root, vec![current_euid()], 5_000);
        let (key, _) = key_file(&root, "second.json", "validator-0");
        let second = ValidatorSignerServeOptions {
            state_dir: root.join("second-guard"),
            initialize_state: true,
            chain_id: Some("signer-test".to_string()),
            genesis_hash: Some("a".repeat(96)),
            min_height: None,
            genesis_file: None,
            import_owned_locks: None,
            import_fastswap_state: None,
            import_consensus_marks: None,
            key_file: key.clone(),
            proposal_key_file: None,
            socket: socket.clone(),
            allowed_peer_uids: vec![current_euid()],
            socket_group: None,
            deadline_ms: 5_000,
            max_connections: Some(1),
        };
        let error = validator_signer_serve(second, |_| {}).expect_err("the socket is in use");
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_socket_in_use"),
            "{error}"
        );
        describe_validator_signer(&socket, Duration::from_secs(5))
            .expect("the first signer still answers");
        // A socket file with no listener is stale and is replaced.
        let stale = root.join("stale.sock");
        drop(UnixListener::bind(&stale).expect("stale listener"));
        assert!(stale.exists());
        let _listener = bind_signer_socket(&stale, None).expect("replace the stale socket");
        // A file that is not a socket is never replaced.
        let regular = root.join("regular.sock");
        std::fs::write(&regular, b"not a socket").expect("regular file");
        let error = bind_signer_socket(&regular, None).expect_err("a regular file is kept");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_socket_path_not_a_socket"),
            "{error}"
        );
        assert_eq!(
            std::fs::read(&regular).expect("regular file"),
            b"not a socket"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signer_socket_takes_the_named_group() {
        use std::os::unix::fs::MetadataExt;
        let root = temp_root("group");
        // SAFETY: getegid has no preconditions and cannot fail.
        let egid = unsafe { libc::getegid() };
        let gid = resolve_socket_group(&egid.to_string()).expect("numeric group");
        let socket = root.join("group.sock");
        let _listener = bind_signer_socket(&socket, Some(gid)).expect("bind");
        let metadata = std::fs::metadata(&socket).expect("socket");
        assert_eq!((metadata.gid(), metadata.mode() & 0o777), (egid, 0o660));
        let error = resolve_socket_group("pf-no-such-group").expect_err("unknown group");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signer_signs_only_the_finality_contexts_and_matches_the_key_file_signer() {
        let root = temp_root("sign");
        let (socket, record) = serve(&root, vec![current_euid()], 5_000);
        let signer = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect");
        let file = KeyFileSigner::open(&root.join("vote.json")).expect("file signer");
        let encoded = serde_json::to_vec(&serde_json::json!([
            "signer-test",
            "a".repeat(96),
            1,
            1,
            0,
            "b".repeat(96),
            "validator-0",
            "transparent",
            "c".repeat(96),
            "d".repeat(96),
            [],
            "validator-0",
            true
        ]))
        .expect("legacy message");
        let message = encoded.as_slice();
        let signature = signer
            .sign("validator-0", BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, message)
            .expect("socket sign");
        // Seeded contexts sign byte-identically to the key-file signer.
        assert_eq!(
            signature,
            file.sign("validator-0", BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, message)
                .expect("file sign")
        );
        let public_key = hex_to_bytes(&record.public_key_hex).expect("public key");
        assert!(ml_dsa_65_verify_with_context(
            &public_key,
            message,
            &signature,
            BLOCK_CERTIFICATE_SIGNATURE_CONTEXT
        ));
        let mut conflict: serde_json::Value = serde_json::from_slice(message).expect("tuple");
        conflict[12] = false.into();
        let conflict = serde_json::to_vec(&conflict).expect("tuple");
        assert!(signer
            .sign(
                "validator-0",
                BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                &conflict
            )
            .expect_err("conflicting vote refused")
            .to_string()
            .contains("validator_signer_double_sign"));
        assert_eq!(
            signature,
            signer
                .sign("validator-0", BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, message)
                .expect("identical retry")
        );
        let refused = raw_request(
            &socket,
            serde_json::to_vec(&ValidatorSignerRequest {
                schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
                method: "sign".to_string(),
                validator_id: Some("validator-0".to_string()),
                context: Some("postfiat-l1-v2/tx/v1".to_string()),
                message_hex: Some(bytes_to_hex(message)),
                payload_json: None,
            })
            .expect("json")
            .as_slice(),
        );
        assert_eq!(
            refused.error.expect("refusal").code,
            "validator_signer_context_refused"
        );
        assert!(refused.signature_hex.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    fn fastpay_order(input: &str, to: &str) -> postfiat_types::OwnedTransferOrderV3 {
        let mut order = postfiat_types::OwnedTransferOrderV3 {
            domain: postfiat_types::OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
                chain_id: "signer-test".to_string(),
                genesis_hash: "a".repeat(96),
                protocol_version: 1,
                registry_id: "b".repeat(96),
            },
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 1,
                lock_id: String::new(),
                valid_from_height: 2,
                expires_at_height: 6,
                recovery_closes_at_height: 10,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: input.to_string(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: to.to_string(),
                value: 99,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        order
    }

    /// FastPay and owned-lane contexts sign with the vote key, only with the
    /// typed payload, and the signer process keeps one order per input
    /// version itself.
    #[test]
    fn fastpay_votes_sign_through_the_socket_and_a_conflicting_order_is_refused() {
        let root = temp_root("fastpay");
        let (socket, record) = serve(&root, vec![current_euid()], 5_000);
        for context in [
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
            postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
            postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
            postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
            postfiat_execution::OWNED_TRANSFER_CONTEXT,
            postfiat_execution::OWNED_UNWRAP_CONTEXT,
        ] {
            assert_eq!(
                validator_signer_key_for_context(context),
                Some(ValidatorSignerKey::Vote)
            );
        }
        let signer = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect");
        let context = postfiat_execution::OWNED_TRANSFER_CONTEXT_V3;
        let first = fastpay_order("obj-1", "alice");
        let bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&first);
        let error = signer.sign("validator-0", context, &bytes).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("validator_signer_payload_missing"),
            "{error}"
        );
        let payload = serde_json::to_string(&first).expect("json");
        let signature = signer
            .sign_with_payload("validator-0", context, &bytes, Some(&payload))
            .expect("vote");
        let public = hex_to_bytes(&record.public_key_hex).expect("public key");
        assert!(ml_dsa_65_verify_with_context(
            &public, &bytes, &signature, context
        ));
        signer
            .sign_with_payload("validator-0", context, &bytes, Some(&payload))
            .expect("the identical vote again");
        let conflict = fastpay_order("obj-1", "mallory");
        let error = signer
            .sign_with_payload(
                "validator-0",
                context,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&conflict),
                Some(&serde_json::to_string(&conflict).expect("json")),
            )
            .unwrap_err();
        assert!(
            error.to_string().contains("validator_signer_double_sign"),
            "{error}"
        );
        let (description, _) =
            describe_validator_signer(&socket, Duration::from_secs(5)).expect("describe");
        assert_eq!(description.fastpay_entries, 2);
        // Cancel attestation over the socket: allowed on a fresh input, refused
        // when another lock already holds that input.
        let cancel_ctx = postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1;
        let fresh_order = fastpay_order("obj-2", "alice");
        let cancel_fresh = postfiat_types::FastPayCancelAttestationV1 {
            schema: postfiat_types::FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string(),
            domain: fresh_order.domain.clone(),
            committee_epoch: 1,
            lock_id: fresh_order.recovery.lock_id.clone(),
            inputs: fresh_order.inputs.clone(),
            validator_id: "validator-0".to_string(),
            signature_hex: String::new(),
        };
        let cancel_bytes = cancel_fresh.signing_bytes().expect("cancel bytes");
        let cancel_sig = signer
            .sign_with_payload(
                "validator-0",
                cancel_ctx,
                &cancel_bytes,
                Some(&serde_json::to_string(&cancel_fresh).expect("cancel json")),
            )
            .expect("cancel attestation");
        assert!(ml_dsa_65_verify_with_context(
            &public,
            &cancel_bytes,
            &cancel_sig,
            cancel_ctx
        ));
        let cancel_conflict = postfiat_types::FastPayCancelAttestationV1 {
            schema: postfiat_types::FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string(),
            domain: conflict.domain.clone(),
            committee_epoch: 1,
            lock_id: conflict.recovery.lock_id.clone(),
            inputs: conflict.inputs.clone(),
            validator_id: "validator-0".to_string(),
            signature_hex: String::new(),
        };
        let cancel_err = signer
            .sign_with_payload(
                "validator-0",
                cancel_ctx,
                &cancel_conflict.signing_bytes().expect("conflict bytes"),
                Some(&serde_json::to_string(&cancel_conflict).expect("conflict json")),
            )
            .unwrap_err();
        assert!(
            cancel_err
                .to_string()
                .contains("validator_signer_double_sign"),
            "{cancel_err}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// Signature latency over the socket for FastPay votes: each new order
    /// appends and syncs one record before signing; a repeat does not write.
    /// Run with `--ignored --nocapture`; it prints the numbers.
    #[test]
    #[ignore = "latency measurement; run with --ignored --nocapture"]
    fn fastpay_signature_latency_over_the_socket() {
        let root = temp_root("fastpay-latency");
        let (socket, _) = serve(&root, vec![current_euid()], 5_000);
        let (key_path, _) = key_file(&root, "file.json", "validator-0");
        let file_signer = KeyFileSigner::open(&key_path).expect("key file signer");
        let signer = SocketSigner::connect(&socket, Duration::from_secs(5)).expect("connect");
        let context = postfiat_execution::OWNED_TRANSFER_CONTEXT_V3;
        let rounds = 300;
        let orders = (0..rounds)
            .map(|index| fastpay_order(&format!("obj-{index}"), "alice"))
            .collect::<Vec<_>>();
        let summary = |label: &str, mut micros: Vec<u128>| {
            micros.sort_unstable();
            let mean = micros.iter().sum::<u128>() / micros.len() as u128;
            eprintln!(
                "fastpay_signature_latency {label}: n={} p50_us={} p95_us={} p99_us={} mean_us={mean}",
                micros.len(),
                micros[micros.len() / 2],
                micros[micros.len() * 95 / 100],
                micros[micros.len() * 99 / 100],
            );
        };
        let mut file_times = Vec::new();
        let mut new_times = Vec::new();
        let mut repeat_times = Vec::new();
        for order in &orders {
            let bytes = postfiat_execution::owned_transfer_v3_signing_bytes(order);
            let payload = serde_json::to_string(order).expect("json");
            let started = Instant::now();
            file_signer
                .sign("validator-0", context, &bytes)
                .expect("file sign");
            file_times.push(started.elapsed().as_micros());
            let started = Instant::now();
            signer
                .sign_with_payload("validator-0", context, &bytes, Some(&payload))
                .expect("socket sign, new order");
            new_times.push(started.elapsed().as_micros());
            let started = Instant::now();
            signer
                .sign_with_payload("validator-0", context, &bytes, Some(&payload))
                .expect("socket sign, repeat");
            repeat_times.push(started.elapsed().as_micros());
        }
        summary("key_file_in_process", file_times);
        summary("socket_new_order_with_sync", new_times);
        summary("socket_repeat_no_write", repeat_times);
        let record_bytes = std::fs::metadata(root.join("guard").join("lanes.wal"))
            .expect("lane record")
            .len();
        let (description, _) =
            describe_validator_signer(&socket, Duration::from_secs(5)).expect("describe");
        eprintln!(
            "fastpay_record_growth orders={rounds} entries={} bytes={record_bytes} bytes_per_order={}",
            description.fastpay_entries,
            record_bytes / rounds as u64
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn two_different_same_slot_requests_at_once_get_one_signature_and_one_refusal() {
        let root = temp_root("concurrent");
        let (socket, _) = serve(&root, vec![current_euid()], 5_000);
        for height in 1..=8u64 {
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let handles: Vec<_> = [true, false]
                .into_iter()
                .map(|accept| {
                    let (socket, barrier) = (socket.clone(), barrier.clone());
                    std::thread::spawn(move || {
                        let message = serde_json::to_vec(&serde_json::json!([
                            "signer-test",
                            "a".repeat(96),
                            1,
                            height,
                            0,
                            "b".repeat(96),
                            "validator-0",
                            "transparent",
                            "c".repeat(96),
                            "d".repeat(96),
                            [],
                            "validator-0",
                            accept
                        ]))
                        .expect("legacy message");
                        let request = serde_json::to_vec(&ValidatorSignerRequest {
                            schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
                            method: "sign".to_string(),
                            validator_id: Some("validator-0".to_string()),
                            context: Some(
                                String::from_utf8_lossy(BLOCK_CERTIFICATE_SIGNATURE_CONTEXT)
                                    .into_owned(),
                            ),
                            message_hex: Some(bytes_to_hex(&message)),
                            payload_json: None,
                        })
                        .expect("json");
                        barrier.wait();
                        raw_request(&socket, &request)
                    })
                })
                .collect();
            let answers: Vec<_> = handles
                .into_iter()
                .map(|handle| handle.join().expect("request thread"))
                .collect();
            let signed = answers
                .iter()
                .filter(|answer| answer.ok && answer.signature_hex.is_some())
                .count();
            let refused: Vec<_> = answers
                .iter()
                .filter_map(|answer| answer.error.as_ref())
                .map(|error| error.message.clone())
                .collect();
            assert_eq!(signed, 1, "height {height}: {refused:?}");
            assert_eq!(refused.len(), 1, "height {height}");
            assert!(
                refused[0].contains("validator_signer_double_sign"),
                "height {height}: {refused:?}"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// A block that carries the external-lane export root is signed through
    /// the signer as a `.v5` proposal and a `.v5` vote, and a conflicting
    /// second vote for the same height and view is still a double sign.
    #[test]
    fn signer_signs_v5_messages_of_a_block_with_the_export_root_and_refuses_a_double_vote() {
        let root = temp_root("export-root");
        let (socket, _) = serve(&root, vec![current_euid()], 5_000);
        let sign = |context: &[u8], message: serde_json::Value| {
            let request = serde_json::to_vec(&ValidatorSignerRequest {
                schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
                method: "sign".to_string(),
                validator_id: Some("validator-0".to_string()),
                context: Some(String::from_utf8_lossy(context).into_owned()),
                message_hex: Some(bytes_to_hex(&serde_json::to_vec(&message).expect("json"))),
                payload_json: None,
            })
            .expect("json");
            raw_request(&socket, &request)
        };
        let export_root = "e".repeat(96);
        let proposal = sign(
            BLOCK_PROPOSAL_SIGNATURE_CONTEXT,
            serde_json::json!([
                "postfiat.block_proposal.signature-message.v5",
                "signer-test",
                "a".repeat(96),
                1,
                5,
                0,
                "b".repeat(96),
                "validator-0",
                "transparent",
                "c".repeat(96),
                "d".repeat(96),
                "f".repeat(96),
                [null, null, export_root],
                [],
                []
            ]),
        );
        assert!(
            proposal.ok && proposal.signature_hex.is_some(),
            "{:?}",
            proposal.error
        );
        let vote = |accept: bool, state_root: &str| {
            sign(
                BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                serde_json::json!([
                    "postfiat.block_certificate_vote.message.v5",
                    [
                        "signer-test",
                        "a".repeat(96),
                        1,
                        "",
                        6,
                        0,
                        "b".repeat(96),
                        "validator-0",
                        "transparent",
                        "c".repeat(96),
                        state_root,
                        null,
                        null,
                        export_root
                    ],
                    [[], [], "validator-0", accept]
                ]),
            )
        };
        let first = vote(true, &"f".repeat(96));
        assert!(
            first.ok && first.signature_hex.is_some(),
            "{:?}",
            first.error
        );
        let conflicting = vote(true, &"0".repeat(96));
        assert!(!conflicting.ok && conflicting.signature_hex.is_none());
        let message = conflicting.error.expect("refusal").message;
        assert!(
            message.contains("validator_signer_double_sign"),
            "{message}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// The shape of one FastPay pre-state effect: a confirmed transfer fence
    /// that retains its complete certificate.
    struct FenceShape {
        inputs: usize,
        votes: usize,
        outputs: usize,
        memos: bool,
        owner_signature_bytes: usize,
        validator_id_len: usize,
    }

    fn fence(index: usize, shape: &FenceShape) -> postfiat_types::FastPayVersionFenceV1 {
        use postfiat_crypto_provider::signature::SignatureScheme;
        use postfiat_types::{
            FastPayCertificateV1, FastPayFenceOriginV1, FastPayOperationKindV1,
            FastPayOrderRecoveryV1, FastPayRecoveryDecisionV1, FastPayVersionFenceV1,
            OwnedCertificateDomain, OwnedObjectRef, OwnedOutputSpec, OwnedTransferCertificateV3,
            OwnedTransferOrderV3, OwnedTransferVote, PaymentMemo,
        };
        let lock_id = format!("{index:096x}");
        let inputs: Vec<OwnedObjectRef> = (0..shape.inputs)
            .map(|input| OwnedObjectRef {
                id: format!("{:064x}", index * 4096 + input),
                version: u64::MAX - 1,
            })
            .collect();
        let next_versions = inputs
            .iter()
            .map(|input| OwnedObjectRef {
                id: input.id.clone(),
                version: input.version + 1,
            })
            .collect();
        let owner_key = "ab".repeat(SignatureScheme::MlDsa87.public_key_len());
        let order = OwnedTransferOrderV3 {
            domain: OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
                chain_id: "signer-test".to_string(),
                genesis_hash: "a".repeat(96),
                protocol_version: u32::MAX,
                registry_id: "c".repeat(96),
            },
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: Some(u64::MAX),
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: u64::MAX,
                lock_id: lock_id.clone(),
                valid_from_height: u64::MAX,
                expires_at_height: u64::MAX,
                recovery_closes_at_height: u64::MAX,
            },
            inputs: inputs.clone(),
            outputs: (0..shape.outputs)
                .map(|_| OwnedOutputSpec {
                    owner_pubkey_hex: owner_key.clone(),
                    value: u64::MAX,
                    asset: "PFT".to_string(),
                })
                .collect(),
            fee: u64::MAX,
            nonce: u64::MAX,
            // `MAX_PAYMENT_MEMOS` memos of 128 bytes: `MAX_PAYMENT_MEMO_TOTAL_BYTES`.
            memos: if shape.memos {
                (0..postfiat_types::MAX_PAYMENT_MEMOS)
                    .map(|_| PaymentMemo {
                        memo_type: "11".repeat(32),
                        memo_format: "22".repeat(32),
                        memo_data: "33".repeat(64),
                    })
                    .collect()
            } else {
                Vec::new()
            },
        };
        let votes = (0..shape.votes)
            .map(|vote| OwnedTransferVote {
                validator_id: format!("{vote}{}", "v".repeat(shape.validator_id_len - 1)),
                signature_hex: "cd".repeat(SignatureScheme::MlDsa87.signature_len()),
            })
            .collect();
        let fence = FastPayVersionFenceV1 {
            schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
            operation: FastPayOperationKindV1::Transfer,
            origin: FastPayFenceOriginV1::OrderedRecovery,
            committee_epoch: u64::MAX,
            registry_root: "d".repeat(96),
            lock_id,
            inputs,
            decision: FastPayRecoveryDecisionV1::Confirmed {
                order_digest: "e".repeat(96),
                certificate_digest: "f".repeat(96),
            },
            certificate: Some(FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                order,
                owner_pubkey_hex: owner_key,
                owner_signature_hex: "ef".repeat(shape.owner_signature_bytes),
                votes,
            })),
            decided_at_height: u64::MAX,
            next_versions,
        };
        fence.validate_shape().expect("a legal fence shape");
        fence
    }

    /// A `.v6` proposal (a block time is set) carrying `effects` and
    /// `receipts` receipt ids.
    fn effect_proposal(
        genesis: &Genesis,
        effects: Vec<postfiat_types::FastPayVersionFenceV1>,
        receipts: usize,
    ) -> BlockProposalFile {
        let root = "a".repeat(96);
        BlockProposalFile {
            schema: "postfiat-block-proposal-v1".into(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            block_height: 9,
            view: 3,
            parent_hash: root.clone(),
            proposer: "validator-0".into(),
            batch_kind: "transparent".into(),
            batch_id: root.clone(),
            payload_hash: root.clone(),
            state_root: root.clone(),
            bridge_exit_root: Some(root.clone()),
            pftl_uniswap_receipt_root: Some(root.clone()),
            external_lane_export_root: Some(root.clone()),
            block_time_ms: Some(u64::MAX),
            late_votes: Vec::new(),
            receipt_count: receipts as u64,
            receipt_ids: (0..receipts).map(|id| format!("{id:096x}")).collect(),
            fastpay_pre_state_effects: effects,
            signature: None,
        }
    }

    /// The proposal's signing message and the block-certificate vote message
    /// of the same block.
    fn effect_messages(genesis: &Genesis, proposal: &BlockProposalFile) -> (Vec<u8>, Vec<u8>) {
        let time_root = postfiat_types::block_time_and_late_votes_root_for(
            proposal.block_time_ms,
            &proposal.late_votes,
        );
        let evidence = crate::storage_commit::BlockEvidence {
            height: proposal.block_height,
            view: proposal.view,
            parent_hash: &proposal.parent_hash,
            proposer: &proposal.proposer,
            batch_kind: &proposal.batch_kind,
            batch_id: &proposal.batch_id,
            state_root: &proposal.state_root,
            bridge_exit_root: proposal.bridge_exit_root.as_deref(),
            pftl_uniswap_receipt_root: proposal.pftl_uniswap_receipt_root.as_deref(),
            external_lane_export_root: proposal.external_lane_export_root.as_deref(),
            time_and_late_votes_root: time_root,
            receipt_ids: &proposal.receipt_ids,
            fastpay_pre_state_effects: &proposal.fastpay_pre_state_effects,
        };
        let proposal_message =
            crate::consensus_artifacts::block_proposal_signature_message(proposal).unwrap();
        let vote_message = crate::consensus_artifacts::block_certificate_vote_message(
            genesis,
            &evidence,
            "validator-0",
            true,
            &"c".repeat(96),
        )
        .unwrap();
        (proposal_message, vote_message)
    }

    /// The request `SocketSigner::sign` sends for `message`.
    fn sign_request_len(context: &[u8], message: &[u8]) -> usize {
        serde_json::to_vec(&ValidatorSignerRequest {
            schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
            method: "sign".to_string(),
            validator_id: Some("validator-0".to_string()),
            context: Some(String::from_utf8_lossy(context).into_owned()),
            message_hex: Some(bytes_to_hex(message)),
            payload_json: None,
        })
        .expect("json")
        .len()
    }

    /// Ten root-profile fences at today's caps: 16 inputs, a quorum of 5
    /// ML-DSA-87 votes, an ML-DSA-87 owner and one output.
    fn ten_fence_block() -> (Genesis, Vec<u8>, Vec<u8>) {
        let shape = FenceShape {
            inputs: 16,
            votes: 5,
            outputs: 1,
            memos: false,
            owner_signature_bytes: postfiat_crypto_provider::signature::SignatureScheme::MlDsa87
                .signature_len(),
            validator_id_len: "validator-0".len(),
        };
        let genesis = Genesis::new("signer-test");
        let effects = (0..10).map(|index| fence(index, &shape)).collect();
        let (proposal, vote) = effect_messages(&genesis, &effect_proposal(&genesis, effects, 0));
        (genesis, proposal, vote)
    }

    fn sign_effect_message(context: &[u8], pick_vote: bool) {
        let root = temp_root(if pick_vote {
            "big-vote"
        } else {
            "big-proposal"
        });
        let (genesis, proposal, vote) = ten_fence_block();
        let message = if pick_vote { vote } else { proposal };
        let request_len = sign_request_len(context, &message);
        assert!(request_len > 1_048_576, "request of {request_len} bytes");
        // `describe` and `sign`, then the server stops.
        let (socket, record, server) = serve_domain(
            &root,
            vec![current_euid()],
            30_000,
            &genesis.chain_id,
            &genesis_hash(&genesis),
            Some(2),
        );
        let signer = SocketSigner::connect(&socket, Duration::from_secs(30)).expect("connect");
        let signature = signer
            .sign("validator-0", context, &message)
            .unwrap_or_else(|error| panic!("request of {request_len} bytes: {error}"));
        postfiat_crypto_provider::signature::verify(
            postfiat_crypto_provider::signature::SignatureScheme::MlDsa65,
            &hex_to_bytes(&record.public_key_hex).unwrap(),
            context,
            &message,
            &signature,
        )
        .expect("signature verifies");
        server.join().expect("server stops");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A block proposal message over 1 MiB of request (ten fences) is signed
    /// through the socket and its signature verifies.
    #[test]
    fn signer_signs_a_block_proposal_whose_effects_exceed_one_mib_of_request() {
        sign_effect_message(BLOCK_PROPOSAL_SIGNATURE_CONTEXT, false);
    }

    /// The block-certificate vote of the same block carries the same effects
    /// and is signed too.
    #[test]
    fn signer_signs_a_block_certificate_vote_whose_effects_exceed_one_mib_of_request() {
        sign_effect_message(BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, true);
    }

    /// A synthetic sizing case at today's root-profile effect caps, not a
    /// block-admissible fixture: its fences use `OrderedRecovery` (a block
    /// takes only `Consensusless` ones) and over-approximate a few fields.
    /// 64 effects of 16 inputs, 7 votes, 8 outputs, 4 memos, the longest owner
    /// signature of any scheme and 255-character validator ids, with 1,024
    /// receipt ids: both signing requests (about 23.4 MB) stay under half the
    /// request limit. Re-run at 25 validators and 64 inputs after #604.
    #[test]
    fn synthetic_capped_effect_block_requests_stay_under_half_the_request_limit() {
        use postfiat_crypto_provider::signature::SignatureScheme;
        let shape = FenceShape {
            inputs: postfiat_types::fastpay_input_limit(true),
            votes: postfiat_types::FASTPAY_PROFILE_COMMITTEE_CEILING,
            outputs: postfiat_types::MAX_OWNED_OUTPUTS_PER_TRANSFER,
            memos: true,
            owner_signature_bytes: SignatureScheme::ALL
                .into_iter()
                .map(SignatureScheme::signature_len)
                .max()
                .unwrap(),
            validator_id_len: 255,
        };
        let genesis = Genesis::new("signer-test");
        let effects = (0..postfiat_types::MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK)
            .map(|index| fence(index, &shape))
            .collect();
        let proposal = effect_proposal(&genesis, effects, MAX_BATCH_TRANSACTIONS);
        let (proposal_message, vote_message) = effect_messages(&genesis, &proposal);
        for (context, message) in [
            (BLOCK_PROPOSAL_SIGNATURE_CONTEXT, proposal_message),
            (BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, vote_message),
        ] {
            let request_len = sign_request_len(context, &message);
            eprintln!(
                "{}: message {} B, request {request_len} B, limit {VALIDATOR_SIGNER_MAX_REQUEST_BYTES} B",
                String::from_utf8_lossy(context),
                message.len()
            );
            assert!(
                request_len <= VALIDATOR_SIGNER_MAX_REQUEST_BYTES / 2,
                "request of {request_len} bytes exceeds half of {VALIDATOR_SIGNER_MAX_REQUEST_BYTES}"
            );
            assert!(message.len() <= VALIDATOR_SIGNER_MAX_MESSAGE_BYTES);
        }
    }

    /// The message bound is derived from the largest block record, and a
    /// message of that size with a 255-character validator id fits the
    /// request limit under every context.
    #[test]
    fn a_message_at_the_root_profile_block_record_bound_fits_the_request_limit() {
        assert_eq!(
            VALIDATOR_SIGNER_MAX_BLOCK_RECORD_BYTES,
            postfiat_storage::MAX_JSONL_RECORD_BYTES
                .max(postfiat_types::validator_profile::MAX_PROFILE_BLOCK_BYTES)
        );
        assert_eq!(VALIDATOR_SIGNER_MAX_MESSAGE_BYTES, 67_174_400);
        assert_eq!(VALIDATOR_SIGNER_MAX_REQUEST_BYTES, 134_414_336);
        let message = vec![0xff; VALIDATOR_SIGNER_MAX_MESSAGE_BYTES];
        for context in [
            BLOCK_PROPOSAL_SIGNATURE_CONTEXT,
            BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
        ] {
            let request_len = serde_json::to_vec(&ValidatorSignerRequest {
                schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
                method: "sign".to_string(),
                validator_id: Some("v".repeat(255)),
                context: Some(String::from_utf8_lossy(context).into_owned()),
                message_hex: Some(bytes_to_hex(&message)),
                payload_json: None,
            })
            .expect("json")
            .len();
            assert!(
                request_len <= VALIDATOR_SIGNER_MAX_REQUEST_BYTES,
                "request of {request_len} bytes exceeds {VALIDATOR_SIGNER_MAX_REQUEST_BYTES}"
            );
        }
    }

    /// A sign request whose serialized body is exactly `len` bytes, under a
    /// context the signer refuses before it decodes the message.
    fn unknown_context_request() -> ValidatorSignerRequest {
        ValidatorSignerRequest {
            schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
            method: "sign".to_string(),
            validator_id: Some("validator-0".to_string()),
            context: Some("postfiat-test/unknown-context".to_string()),
            message_hex: Some(String::new()),
            payload_json: None,
        }
    }

    fn request_of_len(len: usize) -> ValidatorSignerRequest {
        let mut request = unknown_context_request();
        let base = serde_json::to_vec(&request).expect("json").len();
        request.message_hex = Some("0".repeat(len - base));
        assert_eq!(serde_json::to_vec(&request).expect("json").len(), len);
        request
    }

    /// Writes the frame of `request_of_len(len)` in 1 MiB chunks without
    /// holding its body.
    fn stream_request_of_len(stream: &mut UnixStream, len: usize) -> io::Result<()> {
        let empty = serde_json::to_vec(&unknown_context_request()).expect("json");
        let marker = br#""message_hex":""#;
        let split = empty
            .windows(marker.len())
            .position(|window| window == marker)
            .expect("message_hex")
            + marker.len();
        stream.write_all(&u32::try_from(len).expect("u32").to_be_bytes())?;
        stream.write_all(&empty[..split])?;
        let chunk = vec![b'0'; VALIDATOR_SIGNER_LARGE_REQUEST_BYTES];
        let mut pad = len - empty.len();
        while pad > 0 {
            let part = pad.min(chunk.len());
            stream.write_all(&chunk[..part])?;
            pad -= part;
        }
        stream.write_all(&empty[split..])
    }

    /// A body of exactly the limit passes the client's size check and is read
    /// by the server; one byte more is refused by the client, which writes
    /// nothing. The body is streamed so only the server holds it (about
    /// 270 MB at peak with its parse).
    #[test]
    fn a_request_of_exactly_the_limit_is_exchanged_and_one_byte_more_is_not_sent() {
        refuse_oversized_request(VALIDATOR_SIGNER_MAX_REQUEST_BYTES).expect("at the limit");
        let root = temp_root("exact-limit");
        let (socket, _, server) = serve_domain(
            &root,
            vec![current_euid()],
            60_000,
            "signer-test",
            &"a".repeat(96),
            Some(1),
        );
        let mut stream = UnixStream::connect(&socket).expect("connect");
        stream
            .set_write_timeout(Some(Duration::from_secs(60)))
            .expect("timeout");
        let sent = stream_request_of_len(&mut stream, VALIDATOR_SIGNER_MAX_REQUEST_BYTES);
        let answer = read_frame(
            &mut stream,
            VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
            Instant::now() + Duration::from_secs(60),
        );
        drop(stream);
        server.join().expect("server stops");
        sent.expect("sent");
        let response: ValidatorSignerResponse =
            serde_json::from_slice(&answer.expect("answer")).expect("json");
        assert_eq!(
            response.error.expect("refusal").code,
            "validator_signer_context_refused"
        );
        let (mut client, mut peer) = UnixStream::pair().expect("pair");
        let error = exchange_on_stream(
            &mut client,
            Instant::now() + Duration::from_secs(10),
            &request_of_len(VALIDATOR_SIGNER_MAX_REQUEST_BYTES + 1),
        )
        .expect_err("one byte over is not sent");
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_request_too_large"),
            "{error}"
        );
        drop(client);
        let mut sent = Vec::new();
        peer.read_to_end(&mut sent).expect("read");
        assert!(sent.is_empty(), "{} bytes sent", sent.len());
        let _ = std::fs::remove_dir_all(root);
    }

    /// `sign_with_payload` refuses a message and payload that cannot fit
    /// before it builds the request, and names the limit.
    #[test]
    fn a_typed_request_over_the_limit_is_refused_before_it_is_built() {
        let error = refuse_oversized_request(VALIDATOR_SIGNER_MAX_REQUEST_BYTES + 1)
            .expect_err("over the limit");
        assert!(
            error
                .to_string()
                .contains(&VALIDATOR_SIGNER_MAX_REQUEST_BYTES.to_string()),
            "{error}"
        );
        refuse_oversized_request(VALIDATOR_SIGNER_MAX_REQUEST_BYTES).expect("at the limit");
        let root = temp_root("typed-limit");
        let (socket, _, server) = serve_domain(
            &root,
            vec![current_euid()],
            30_000,
            "signer-test",
            &"a".repeat(96),
            Some(1),
        );
        let signer = SocketSigner::connect(&socket, Duration::from_secs(30)).expect("connect");
        server.join().expect("server stops after describe");
        let payload = "p".repeat(VALIDATOR_SIGNER_MAX_REQUEST_BYTES / 2);
        let message = vec![0u8; VALIDATOR_SIGNER_MAX_REQUEST_BYTES / 4 + 1];
        let error = signer
            .sign_with_payload(
                "validator-0",
                TRANSPORT_AUTH_CONTEXT,
                &message,
                Some(&payload),
            )
            .expect_err("refused before it is sent");
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_request_too_large"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// Whether `n` requests wait for a slot within 10 s. Counted under the
    /// slot mutex, which a waiter releases only by entering its wait, so a
    /// release after this returns true cannot race ahead of the waiters.
    fn wait_for_waiters(slots: &LargeRequestSlots, n: usize) -> bool {
        let until = Instant::now() + Duration::from_secs(10);
        while slots.counts().1 != n {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// At most `VALIDATOR_SIGNER_MAX_LARGE_REQUESTS` large bodies are read at
    /// once. A body of exactly `VALIDATOR_SIGNER_LARGE_REQUEST_BYTES` needs no
    /// slot; a larger one waits for a slot, is read once one is released, and
    /// is busy, without its body read, only when its deadline passes. Tested on
    /// `read_request` with the slots held directly; waiters are observed under
    /// the slot mutex, so no sleep decides it.
    #[test]
    fn a_large_request_waits_for_a_slot_and_is_busy_only_after_its_deadline() {
        let slots = Arc::new(LargeRequestSlots::default());
        let far = || Instant::now() + Duration::from_secs(30);
        let mut held: Vec<LargeRequestSlot> = (0..VALIDATOR_SIGNER_MAX_LARGE_REQUESTS)
            .map(|_| LargeRequestSlot::take(&slots, far()).expect("slot"))
            .collect();
        assert_eq!(slots.counts().0, VALIDATOR_SIGNER_MAX_LARGE_REQUESTS);
        let send = |len: usize| {
            let (mut client, server) = UnixStream::pair().expect("pair");
            let writer = std::thread::spawn(move || {
                let _ = stream_request_of_len(&mut client, len);
                client
            });
            (server, writer)
        };

        let (mut server, writer) = send(VALIDATOR_SIGNER_LARGE_REQUEST_BYTES);
        let read = read_request(&mut server, far(), &slots);
        drop(server);
        let _ = writer.join();
        let (request, slot) = read.expect("read without a slot");
        assert!(slot.is_none());
        assert_eq!(request.method, "sign");

        let (mut client, mut server) = UnixStream::pair().expect("pair");
        client
            .write_all(&((VALIDATOR_SIGNER_LARGE_REQUEST_BYTES + 1) as u32).to_be_bytes())
            .expect("prefix");
        let started = Instant::now();
        let refusal = read_request(&mut server, started + Duration::from_millis(300), &slots)
            .err()
            .expect("busy");
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert_eq!(
            refusal.error.expect("refusal").code,
            "validator_signer_busy"
        );
        assert_eq!(slots.counts().0, VALIDATOR_SIGNER_MAX_LARGE_REQUESTS);

        let (mut server, writer) = send(VALIDATOR_SIGNER_LARGE_REQUEST_BYTES + 1);
        let waiting = std::thread::spawn({
            let slots = slots.clone();
            move || {
                read_request(
                    &mut server,
                    Instant::now() + Duration::from_secs(30),
                    &slots,
                )
                .map(|(_, slot)| slot)
            }
        });
        let registered = wait_for_waiters(&slots, 1);
        drop(held.pop());
        let read = waiting.join().expect("reader");
        let _ = writer.join();
        assert!(registered, "the reader never waited");
        let slot = read
            .map_err(|refusal| refusal.error)
            .expect("read after a release");
        assert!(slot.is_some());
        assert_eq!(slots.counts().0, VALIDATOR_SIGNER_MAX_LARGE_REQUESTS);
        drop(slot);
        drop(held);
        assert_eq!(slots.counts().0, 0);
    }

    /// Beyond `VALIDATOR_SIGNER_MAX_LARGE_WAITERS` waiters a large request is
    /// busy at once; a passed deadline gets no slot even when one is free; a
    /// waiter that expires leaves the next freed slot to the other, live waiter.
    #[test]
    fn large_request_waiters_are_bounded_and_an_expired_one_gets_no_slot() {
        let far = || Instant::now() + Duration::from_secs(30);
        let wait_in = |slots: &Arc<LargeRequestSlots>, deadline: Instant| {
            let slots = slots.clone();
            std::thread::spawn(move || LargeRequestSlot::take(&slots, deadline))
        };

        let slots = Arc::new(LargeRequestSlots::default());
        assert_eq!(
            LargeRequestSlot::take(&slots, Instant::now()).err(),
            Some("the deadline passed")
        );
        assert_eq!(slots.counts(), (0, 0));

        let held: Vec<LargeRequestSlot> = (0..VALIDATOR_SIGNER_MAX_LARGE_REQUESTS)
            .map(|_| LargeRequestSlot::take(&slots, far()).expect("slot"))
            .collect();
        let waiters: Vec<_> = (0..VALIDATOR_SIGNER_MAX_LARGE_WAITERS)
            .map(|_| wait_in(&slots, far()))
            .collect();
        let registered = wait_for_waiters(&slots, VALIDATOR_SIGNER_MAX_LARGE_WAITERS);
        let refused = LargeRequestSlot::take(&slots, far()).err();
        drop(held);
        let granted: Vec<_> = waiters
            .into_iter()
            .map(|waiter| waiter.join().expect("waiter").is_ok())
            .collect();
        assert!(registered, "the waiters never waited");
        // The reason shows the refusal did not wait: a waiter's is "the
        // deadline passed", 30 s later.
        assert_eq!(refused, Some("too many requests wait"));
        assert!(granted.iter().all(|granted| *granted), "{granted:?}");
        assert_eq!(slots.counts(), (0, 0));

        let mut held: Vec<LargeRequestSlot> = (0..VALIDATOR_SIGNER_MAX_LARGE_REQUESTS)
            .map(|_| LargeRequestSlot::take(&slots, far()).expect("slot"))
            .collect();
        // The long waiter registers first; the short one computes its 5 s
        // deadline in its own thread, so a late start cannot expire it early;
        // 5 s against the 1 ms poll leaves a stalled main thread a wide window.
        let long = wait_in(&slots, far());
        let long_registered = wait_for_waiters(&slots, 1);
        let short = {
            let slots = slots.clone();
            std::thread::spawn(move || {
                LargeRequestSlot::take(&slots, Instant::now() + Duration::from_secs(5))
            })
        };
        let both = long_registered && wait_for_waiters(&slots, 2);
        let short = short.join().expect("short waiter");
        let one_left = slots.counts().1 == 1;
        drop(held.pop());
        let long = long.join().expect("long waiter");
        assert!(both && one_left, "both {both}, one left {one_left}");
        assert_eq!(short.err(), Some("the deadline passed"));
        let long = long.expect("the freed slot reaches the live waiter");
        assert_eq!(slots.counts(), (VALIDATOR_SIGNER_MAX_LARGE_REQUESTS, 0));
        drop(long);
        drop(held);
        assert_eq!(slots.counts(), (0, 0));
    }

    /// What a large request's connection was answered: busy at once (no
    /// waiting), busy at its deadline, the body-read timeout, or anything
    /// else, kept verbatim.
    fn large_request_outcome(answer: io::Result<Vec<u8>>) -> String {
        let response = match answer {
            Ok(body) => match serde_json::from_slice::<ValidatorSignerResponse>(&body) {
                Ok(response) => response,
                Err(error) => return format!("malformed: {error}"),
            },
            Err(error) => return format!("read error: {error}"),
        };
        match response.error {
            None => "ok".to_string(),
            Some(error) if error.code == "validator_signer_busy" => {
                if error.message.ends_with("too many requests wait") {
                    "busy at once".to_string()
                } else if error.message.ends_with("the deadline passed") {
                    "busy at deadline".to_string()
                } else {
                    format!("busy: {}", error.message)
                }
            }
            Some(error) if error.code == "validator_signer_timeout" => "timeout".to_string(),
            Some(error) => format!("{}: {}", error.code, error.message),
        }
    }

    /// With every large slot held and every waiter place taken through a real
    /// listener, the next large request is busy at once and a small request
    /// (`describe`) is still served. The order of the answers shows it: the
    /// busy one first, then `describe`, then the eight held and waiting ones,
    /// which the server answers only at their 15 s deadlines since their
    /// clients stay connected and silent.
    #[test]
    fn with_large_slots_and_waiters_full_a_small_request_is_still_served() {
        let root = temp_root("large-waiters-full");
        let large = VALIDATOR_SIGNER_MAX_LARGE_REQUESTS + VALIDATOR_SIGNER_MAX_LARGE_WAITERS + 1;
        let (socket, _, server) = serve_domain(
            &root,
            vec![current_euid()],
            15_000,
            "signer-test",
            &"a".repeat(96),
            Some(large + 1),
        );
        let prefix = ((VALIDATOR_SIGNER_LARGE_REQUEST_BYTES + 1) as u32).to_be_bytes();
        let (tx, rx) = std::sync::mpsc::channel();
        let readers: Vec<_> = (0..large)
            .map(|_| {
                let mut stream = UnixStream::connect(&socket).expect("connect");
                stream.write_all(&prefix).expect("prefix");
                let tx = tx.clone();
                std::thread::spawn(move || {
                    // A bound only; the server answers within its deadline.
                    let answer = read_frame(
                        &mut stream,
                        VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
                        Instant::now() + Duration::from_secs(60),
                    );
                    let _ = tx.send(large_request_outcome(answer));
                })
            })
            .collect();
        let first = rx.recv_timeout(Duration::from_secs(60));
        let described = SocketSigner::connect(&socket, Duration::from_secs(10));
        let _ = tx.send(match &described {
            Ok(_) => "describe served".to_string(),
            Err(error) => format!("describe failed: {error}"),
        });
        drop(tx);
        for reader in readers {
            let _ = reader.join();
        }
        let mut rest: Vec<String> = rx.iter().collect();
        // Checked before the join: a describe that never connected would
        // leave the listener waiting for its last accept.
        assert_eq!(first.as_deref().ok(), Some("busy at once"));
        assert_eq!(rest.first().map(String::as_str), Some("describe served"));
        rest.remove(0);
        // A holder times out reading its body; a waiter is busy at its
        // deadline, or, if a holder's slot frees just before it, times out.
        let timeouts = rest.iter().filter(|outcome| *outcome == "timeout").count();
        assert_eq!(rest.len(), large - 1, "{rest:?}");
        assert!(
            timeouts >= VALIDATOR_SIGNER_MAX_LARGE_REQUESTS
                && rest
                    .iter()
                    .all(|outcome| outcome == "timeout" || outcome == "busy at deadline"),
            "{rest:?}"
        );
        server.join().expect("server stops");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A binding challenge longer than its bound, or with too many fields, is
    /// refused; one at the bound is checked on its content.
    #[test]
    fn an_oversized_binding_challenge_is_refused() {
        let now = 1_000;
        let challenge = |account: &str| format!("pf-tasknode:{}:{account}:1200", "a".repeat(32));
        validate_tasknode_challenge(&challenge("acct"), now).expect("a challenge");
        let fixed = challenge("").len();
        let at_bound = challenge(&"b".repeat(TASKNODE_CHALLENGE_MAX_BYTES - fixed));
        assert_eq!(at_bound.len(), TASKNODE_CHALLENGE_MAX_BYTES);
        // 200 characters is the account's own limit.
        assert!(validate_tasknode_challenge(&at_bound, now).is_err());
        let over = challenge(&"b".repeat(TASKNODE_CHALLENGE_MAX_BYTES - fixed + 1));
        assert!(validate_tasknode_challenge(&over, now).is_err());
        assert!(validate_tasknode_challenge(&format!("{}:x", challenge("acct")), now).is_err());
        assert!(validate_tasknode_challenge(&":".repeat(400), now).is_err());
        let root = temp_root("binding-size");
        let (socket, _, server) = serve_domain(
            &root,
            vec![current_euid()],
            10_000,
            "signer-test",
            &"a".repeat(96),
            Some(2),
        );
        let request = |message_hex: String| ValidatorSignerRequest {
            schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
            method: "sign".to_string(),
            validator_id: Some("validator-0".to_string()),
            context: Some(String::from_utf8_lossy(TASKNODE_VALIDATOR_BINDING_CONTEXT).into_owned()),
            message_hex: Some(message_hex),
            payload_json: None,
        };
        // Not hex at all, but over the bound: refused before decoding.
        let body = serde_json::to_vec(&request(
            "z".repeat(VALIDATOR_SIGNER_LARGE_REQUEST_BYTES / 2),
        ))
        .expect("json");
        let not_hex = raw_request(&socket, &body);
        let body = serde_json::to_vec(&request(bytes_to_hex(over.as_bytes()))).expect("json");
        let too_long = raw_request(&socket, &body);
        server.join().expect("server stops");
        for refused in [not_hex, too_long] {
            assert_eq!(
                refused.error.expect("refusal").code,
                "validator_signer_binding_refused"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signer_refuses_a_peer_uid_outside_the_allow_list_and_signs_nothing() {
        let root = temp_root("peer");
        let other = current_euid().wrapping_add(1);
        let (socket, _) = serve(&root, vec![other], 5_000);
        let refused = raw_request(
            &socket,
            serde_json::to_vec(&ValidatorSignerRequest {
                schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
                method: "sign".to_string(),
                validator_id: Some("validator-0".to_string()),
                context: Some(String::from_utf8_lossy(CONSENSUS_V2_VOTE_CONTEXT).into_owned()),
                message_hex: Some("00".to_string()),
                payload_json: None,
            })
            .expect("json")
            .as_slice(),
        );
        assert!(!refused.ok);
        assert_eq!(
            refused.error.expect("refusal").code,
            "validator_signer_peer_refused"
        );
        assert!(refused.signature_hex.is_none() && refused.describe.is_none());
        let error = SocketSigner::connect(&socket, Duration::from_secs(5))
            .expect_err("a refused peer cannot describe");
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_peer_refused"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn early_server_refusal_before_client_write_returns_refusal_instead_of_broken_pipe() {
        let refusal = ValidatorSignerResponse::refusal(
            "validator_signer_peer_refused",
            "peer uid 42 is not allowed",
        );
        let refusal_body = serde_json::to_vec(&refusal).expect("refusal json");
        let request = ValidatorSignerRequest {
            schema: VALIDATOR_SIGNER_REQUEST_SCHEMA.to_string(),
            method: "describe".to_string(),
            validator_id: None,
            context: None,
            message_hex: None,
            payload_json: None,
        };
        let request_body = serde_json::to_vec(&request).expect("request json");
        let deadline = Instant::now() + Duration::from_secs(5);

        // 1. Server writes the refusal frame and closes the stream before the
        // client starts writing (simulating the SO_PEERCRED fast-reject race).
        let (mut client, mut server) = UnixStream::pair().expect("pair");
        write_frame(&mut server, &refusal_body).expect("server refusal write");
        drop(server);
        let raw = exchange_frame(
            &mut client,
            &request_body,
            VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
            deadline,
        )
        .expect("exchange_frame should read the queued refusal after BrokenPipe");
        let decoded: ValidatorSignerResponse = serde_json::from_slice(&raw).expect("response json");
        assert_eq!(decoded, refusal);

        // 2. Production client path (`exchange_on_stream`) also returns the
        // structured refusal instead of `validator_signer_unreachable`.
        let (mut client, mut server) = UnixStream::pair().expect("pair");
        write_frame(&mut server, &refusal_body).expect("server refusal write");
        drop(server);
        let error = exchange_on_stream(&mut client, deadline, &request)
            .expect_err("refused peer should return structured refusal");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_peer_refused: peer uid 42 is not allowed"),
            "{error}"
        );

        // 3. Mid-write race: client already queued unread bytes before the
        // server writes its refusal and closes without reading them.
        let (mut client, mut server) = UnixStream::pair().expect("pair");
        client.write_all(&[0u8; 4]).expect("partial client write");
        write_frame(&mut server, &refusal_body).expect("server refusal write");
        drop(server);
        let raw = exchange_frame(
            &mut client,
            &request_body,
            VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
            deadline,
        )
        .expect("exchange_frame should still read the queued refusal");
        let decoded: ValidatorSignerResponse = serde_json::from_slice(&raw).expect("response json");
        assert_eq!(decoded, refusal);

        // 4. If the server closes without writing a response frame, the
        // original write failure is preserved as `validator_signer_unreachable`.
        let (mut client, server) = UnixStream::pair().expect("pair");
        drop(server);
        let error = exchange_on_stream(&mut client, deadline, &request)
            .expect_err("closed socket without refusal must fail");
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe, "{error}");
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_unreachable"),
            "{error}"
        );
    }

    #[test]
    fn signer_bounds_the_request_size_and_its_deadline() {
        let root = temp_root("bounds");
        let (socket, _) = serve(&root, vec![current_euid()], 300);
        // An oversized length prefix is refused before any body is read.
        let mut stream = UnixStream::connect(&socket).expect("connect");
        stream
            .write_all(&((VALIDATOR_SIGNER_MAX_REQUEST_BYTES + 1) as u32).to_be_bytes())
            .expect("prefix");
        let body = read_frame(
            &mut stream,
            VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
            Instant::now() + Duration::from_secs(10),
        )
        .expect("refusal");
        let refused: ValidatorSignerResponse = serde_json::from_slice(&body).expect("json");
        assert_eq!(
            refused.error.expect("refusal").code,
            "validator_signer_request_too_large"
        );
        // A request above the former 1 MiB limit is read, not refused for its
        // size: with no body sent it runs into the deadline instead. The
        // exact-limit and limit + 1 bodies are in
        // `a_request_of_exactly_the_limit_is_exchanged_and_one_byte_more_is_not_sent`.
        let mut stream = UnixStream::connect(&socket).expect("connect");
        stream
            .write_all(&((1024 * 1024 + 1) as u32).to_be_bytes())
            .expect("prefix");
        let body = read_frame(
            &mut stream,
            VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
            Instant::now() + Duration::from_secs(10),
        )
        .expect("refusal");
        let refused: ValidatorSignerResponse = serde_json::from_slice(&body).expect("json");
        assert_eq!(
            refused.error.expect("refusal").code,
            "validator_signer_timeout"
        );
        // A client that stalls mid-request is cut off at the deadline.
        let mut stalled = UnixStream::connect(&socket).expect("connect");
        stalled.write_all(&100u32.to_be_bytes()).expect("prefix");
        let started = Instant::now();
        let body = read_frame(
            &mut stalled,
            VALIDATOR_SIGNER_MAX_RESPONSE_BYTES,
            Instant::now() + Duration::from_secs(10),
        )
        .expect("timeout refusal");
        let refused: ValidatorSignerResponse = serde_json::from_slice(&body).expect("json");
        assert_eq!(
            refused.error.expect("refusal").code,
            "validator_signer_timeout"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        // The client side has its own deadline: a server that never answers
        // is a typed timeout, not a hang.
        let silent = root.join("silent.sock");
        let _listener = UnixListener::bind(&silent).expect("silent listener");
        let error = describe_validator_signer(&silent, Duration::from_millis(200))
            .expect_err("silent signer");
        assert!(
            error.to_string().starts_with("validator_signer_timeout"),
            "{error}"
        );
        let error =
            describe_validator_signer(&root.join("absent.sock"), Duration::from_millis(200))
                .expect_err("absent signer");
        assert!(
            error
                .to_string()
                .starts_with("validator_signer_unreachable"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_owned_locks_rejects_missing_or_non_directory_path() {
        let root = temp_root("import-owned-locks-missing");
        let (key, _) = key_file(&root, "vote.json", "validator-0");
        let state_dir = root.join("guard");
        let missing_dir = root.join("does-not-exist");
        let make_options = |import_path: PathBuf| ValidatorSignerServeOptions {
            state_dir: state_dir.clone(),
            initialize_state: true,
            chain_id: Some("signer-test".to_string()),
            genesis_hash: Some("a".repeat(96)),
            min_height: None,
            genesis_file: None,
            import_owned_locks: Some(import_path),
            import_fastswap_state: None,
            import_consensus_marks: None,
            key_file: key.clone(),
            proposal_key_file: None,
            socket: root.join("signer.sock"),
            allowed_peer_uids: vec![current_euid()],
            socket_group: None,
            deadline_ms: 5_000,
            max_connections: Some(1),
        };
        let error = validator_signer_serve(make_options(missing_dir), |_| {})
            .expect_err("nonexistent --import-owned-locks directory must fail");
        assert_eq!(error.kind(), io::ErrorKind::NotFound, "{error}");
        assert!(
            error.to_string().contains("validator_signer_state_invalid"),
            "{error}"
        );
        assert!(
            !state_dir.exists(),
            "failed import must not create guard state"
        );

        let regular_file = root.join("owned_locks.json");
        std::fs::write(&regular_file, b"{}").expect("write regular file");
        let error = validator_signer_serve(make_options(regular_file), |_| {})
            .expect_err("regular file --import-owned-locks path must fail");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{error}");
        assert!(
            error.to_string().contains("validator_signer_state_invalid"),
            "{error}"
        );
        assert!(
            !state_dir.exists(),
            "failed import must not create guard state"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn validator_signer_holds_registered_link_key_enforces_profile_link_key() {
        mod validator_registrations {
            include!("../../types/test_support/validator_registrations.rs");
        }

        let root = temp_root("profile-link-key");
        let data_dir = root.join("node");
        let mut genesis = Genesis::new_with_validator_count("profile-link-test", 4);
        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        let (gov, account_gov, keys) =
            validator_registrations::register_with_account_governor(&mut genesis)
                .expect("register profile");
        let account_gov = account_gov.expect("root-account genesis returns account governor key");
        assert_eq!(
            genesis
                .account_governance
                .as_ref()
                .expect("account governance")
                .members[0]
                .public_key_hex,
            bytes_to_hex(&account_gov.public_key)
        );
        assert_eq!(
            genesis
                .validator_profile
                .as_ref()
                .expect("validator profile")
                .governance[0]
                .public_key,
            bytes_to_hex(&gov.public_key)
        );
        crate::init_with_genesis(data_dir.clone(), "validator-0".to_string(), genesis.clone())
            .expect("init profile node");

        let (active, _, link) = &keys[0];
        let base_description = |link_keys: Vec<ValidatorPublicKey>| ValidatorSignerDescription {
            uid: current_euid(),
            pid: std::process::id(),
            vote_keys: vec![ValidatorPublicKey {
                node_id: "validator-0".to_string(),
                algorithm_id: active.scheme.algorithm_id().to_string(),
                public_key_hex: bytes_to_hex(&active.public_key),
            }],
            proposal_keys: vec![ValidatorPublicKey {
                node_id: "validator-0".to_string(),
                algorithm_id: active.scheme.algorithm_id().to_string(),
                public_key_hex: bytes_to_hex(&active.public_key),
            }],
            committee_keys: vec![],
            link_keys,
            durable_double_sign_protection: true,
            fastpay_entries: 0,
            highest_signed_height: None,
        };

        let missing = validator_signer_holds_registered_profile_keys(
            &base_description(vec![]),
            &data_dir,
            "validator-0",
        )
        .expect_err("profile chain must reject signer without link key");
        assert!(
            missing
                .to_string()
                .starts_with("validator_signer_link_key_missing"),
            "{missing}"
        );
        assert!(
            !validator_signer_profile_keys_match_registry(
                &base_description(vec![]),
                &data_dir,
                "validator-0",
            )
            .expect("readiness check readable"),
            "readiness must report false when profile link key is missing"
        );

        let wrong_desc = base_description(vec![ValidatorPublicKey {
            node_id: "validator-0".to_string(),
            algorithm_id: keys[1].2.scheme.algorithm_id().to_string(),
            public_key_hex: bytes_to_hex(&keys[1].2.public_key),
        }]);
        let wrong_link =
            validator_signer_holds_registered_profile_keys(&wrong_desc, &data_dir, "validator-0")
                .expect_err("profile chain must reject mismatched link key");
        assert!(
            wrong_link
                .to_string()
                .starts_with("validator_signer_key_mismatch"),
            "{wrong_link}"
        );
        assert!(
            !validator_signer_profile_keys_match_registry(&wrong_desc, &data_dir, "validator-0")
                .expect("readiness check readable"),
            "readiness must report false when profile link key mismatches"
        );

        let valid_desc = base_description(vec![ValidatorPublicKey {
            node_id: "validator-0".to_string(),
            algorithm_id: link.scheme.algorithm_id().to_string(),
            public_key_hex: bytes_to_hex(&link.public_key),
        }]);
        validator_signer_holds_registered_profile_keys(&valid_desc, &data_dir, "validator-0")
            .expect("profile chain accepts registered vote, proposal, and link keys");
        assert!(
            validator_signer_profile_keys_match_registry(&valid_desc, &data_dir, "validator-0")
                .expect("readiness check readable"),
            "readiness must report true when vote, proposal, and profile link keys match"
        );
        validator_signer_holds_registered_link_key(&valid_desc, &data_dir, "validator-0")
            .expect("standalone link key check accepts registered link key");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A start with a genesis file of another chain fails before any guard
    /// state is created or changed.
    #[test]
    fn validator_signer_wrong_genesis_leaves_the_guard_state_as_it_was() {
        let root = temp_root("wrong-genesis");
        let (key, _) = key_file(&root, "vote.json", "validator-0");
        let wrong = root.join("wrong-genesis.json");
        std::fs::write(
            &wrong,
            serde_json::to_vec(&postfiat_types::Genesis::new("another-chain")).unwrap(),
        )
        .unwrap();
        let options = ValidatorSignerServeOptions {
            state_dir: root.join("guard"),
            initialize_state: true,
            chain_id: Some("signer-test".to_string()),
            genesis_hash: Some("a".repeat(96)),
            min_height: None,
            genesis_file: Some(wrong.clone()),
            import_owned_locks: None,
            import_fastswap_state: None,
            import_consensus_marks: None,
            key_file: key,
            proposal_key_file: None,
            // No such directory: a start that gets this far fails at the bind.
            socket: root.join("missing").join("signer.sock"),
            allowed_peer_uids: vec![current_euid()],
            socket_group: None,
            deadline_ms: 1000,
            max_connections: Some(1),
        };
        let error = validator_signer_serve(options.clone(), |_| {}).unwrap_err();
        assert!(error.to_string().contains("domain_mismatch"), "{error}");
        assert!(!options.state_dir.exists(), "no state directory is left");

        // An initialized guard; this start fails at the bind, after the state.
        let mut first = options.clone();
        first.genesis_file = None;
        assert!(validator_signer_serve(first, |_| {}).is_err());
        let snapshot = |dir: &Path| {
            let mut files = std::collections::BTreeMap::new();
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_file() {
                    files.insert(path.clone(), std::fs::read(&path).unwrap());
                }
            }
            files
        };
        let before = snapshot(&options.state_dir);
        assert!(!before.is_empty());
        let mut raised = options.clone();
        raised.initialize_state = false;
        raised.chain_id = None;
        raised.genesis_hash = None;
        raised.min_height = Some(50);
        let error = validator_signer_serve(raised, |_| {}).unwrap_err();
        assert!(error.to_string().contains("domain_mismatch"), "{error}");
        assert_eq!(
            snapshot(&options.state_dir),
            before,
            "the floor is not raised"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
