//! The validator block loop: founder decisions 2 and 3 of the network-scaling
//! milestone (big_milestone/pillars/11-network-scaling-and-expanded-testing.md).
//!
//! Every validator runs this loop next to its transport service
//! (`transport-validator-node`). No outside coordinator is involved:
//!
//! * Transactions. A signed transaction may be submitted to any validator. The
//!   validator that admitted it pushes it, in mempool order, to every peer over
//!   the validator transport (`validator_loop_tx_share`). Every validator then
//!   holds it, so whichever validator is proposer can include it, including the
//!   proposer of a later view after a dead one.
//! * Blocks. When this validator is the proposer for (height, view) and
//!   transactions are waiting, it builds one block with up to
//!   `--max-block-transactions` of them and runs the existing certified round.
//!   When nothing has been finalised for the heartbeat interval it proposes an
//!   empty heartbeat block.
//! * View change. A validator that expects a block (transactions waiting, a
//!   heartbeat due, or a view above 0) and sees none finalised within the view
//!   timeout signs a consensus-v2 timeout vote for (height, view) with the
//!   existing durable safety rules and sends it to every peer
//!   (`validator_loop_timeout`). Any validator holding a quorum of timeout votes
//!   for one (height, view) aggregates the timeout certificate, moves to view + 1
//!   and sends the certificate on. The proposer of view + 1 proposes with it.
//!   The view timeout doubles with each view: `view_timeout(v) =
//!   min(base * 2^v, optional operator cap)`.
//!
//! The consensus rules (prepare/precommit, durable locks, timeout
//! certificates) are untouched: this module only decides when to call them.

use super::*;
use std::collections::VecDeque;
use std::io;
use std::ops::Bound;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::OnceLock;

fn fast_forward_enabled() -> bool {
    std::env::var("POSTFIAT_VALIDATOR_FAST_FORWARD").as_deref() == Ok("1")
}

/// Atomic replacements can come from this process or a sibling. Events
/// only interrupt sleeps. The mempool and finality checks remain authoritative.
#[cfg(target_os = "linux")]
struct FileWake {
    file: std::fs::File,
    name: &'static [u8],
}

#[cfg(target_os = "linux")]
impl FileWake {
    fn replacement(dir: &Path, name: &'static str) -> io::Result<Self> {
        Self::open(dir, libc::IN_MOVED_TO, name.as_bytes())
    }

    fn open(path: &Path, mask: u32, name: &'static [u8]) -> io::Result<Self> {
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: init returns a new owned descriptor on success.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the valid descriptor is transferred to exactly one File.
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        // SAFETY: path is NUL terminated and both arguments live through the call.
        if unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { file, name })
    }

    fn wait(&mut self, interval: Duration) -> io::Result<()> {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let start = Instant::now();
        let mut poll = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        while start.elapsed() < interval {
            let ms = interval
                .saturating_sub(start.elapsed())
                .as_millis()
                .clamp(1, i32::MAX as u128);
            // SAFETY: poll points to one initialized, writable pollfd.
            let ready = unsafe { libc::poll(&mut poll, 1, ms as i32) };
            if ready < 0 {
                return Err(io::Error::last_os_error());
            }
            if ready == 0 {
                break;
            }
            let mut buf = [0u8; 4096];
            let count = self.file.read(&mut buf)?;
            let mut events = &buf[..count];
            while events.len() >= size_of::<libc::inotify_event>() {
                // SAFETY: the slice holds at least one full header, with
                // no alignment assumption about the byte buffer.
                let header = unsafe {
                    events
                        .as_ptr()
                        .cast::<libc::inotify_event>()
                        .read_unaligned()
                };
                let names = &events[size_of::<libc::inotify_event>()..];
                let Some((name, rest)) = names.split_at_checked(header.len as usize) else {
                    return Err(io::Error::other("short inotify event"));
                };
                if header.mask & libc::IN_IGNORED != 0 {
                    return Err(io::Error::other("file watch removed"));
                }
                if header.mask & libc::IN_Q_OVERFLOW != 0
                    || (header.mask & libc::IN_MOVED_TO != 0
                        && name.split(|b| *b == 0).next() == Some(self.name))
                    // Only the watched directory itself. Reading its children
                    // (including the tip) must never wake this waiter.
                    || (header.mask & libc::IN_CLOSE_NOWRITE != 0 && name.is_empty())
                {
                    return Ok(());
                }
                events = rest;
            }
        }
        Ok(())
    }
}

/// Folder under the data directory that holds the loop's artifacts, its
/// heartbeat file and its event log.
pub(crate) const VALIDATOR_LOOP_DIR: &str = "validator-loop";
const VALIDATOR_LOOP_HEARTBEAT_FILE: &str = "heartbeat.json";
const VALIDATOR_LOOP_EVENTS_FILE: &str = "events.jsonl";
/// Decision 3: an empty heartbeat block after five idle minutes.
pub(crate) const DEFAULT_HEARTBEAT_INTERVAL_MS: u64 = 300_000;
/// View-0 timeout. Must be well above one certified round (live rounds took
/// 6.7 to 21.1 s on 28 November); it doubles with each further view.
pub(crate) const DEFAULT_VIEW_TIMEOUT_MS: u64 = 30_000;
pub(crate) const DEFAULT_MAX_VIEW_TIMEOUT_MS: u64 = u64::MAX;
const DEFAULT_LOOP_POLL_MS: u64 = 100;
const DEFAULT_LOOP_ROUND_TIMEOUT_MS: u64 = 15_000;
/// Connections one `transport-validator-serve` pass accepts before the node
/// command starts the next pass on the same listener.
const DEFAULT_NODE_SERVE_CONNECTIONS_PER_PASS: usize = 100_000;
/// The heartbeat file is rewritten at least this often while the loop runs.
const HEARTBEAT_FILE_REFRESH_MS: u64 = 1_000;
/// rpc-serve treats the loop as running while its heartbeat file is younger
/// than this. It is above one certified round, during which the loop does
/// not refresh the file.
const VALIDATOR_LOOP_STALE_AFTER_MS: u64 = 60_000;
/// How long a finality RPC waits for the loop to finalise its transaction,
/// unless `POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS` sets another value.
const VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS: u64 = 120_000;
const VALIDATOR_LOOP_RPC_FINALITY_WAIT_ENV: &str = "POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS";

fn validator_loop_rpc_finality_wait_ms() -> u64 {
    std::env::var(VALIDATOR_LOOP_RPC_FINALITY_WAIT_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS)
}
const VALIDATOR_LOOP_RPC_FINALITY_POLL_MS: u64 = 50;
/// Defensive fallback probe interval when the `chain_tip_generation.v1` sidecar
/// is active and unchanged, in case a sidecar update ever lags.
const VALIDATOR_LOOP_RPC_FINALITY_SIDECAR_FALLBACK_PROBE_MS: u64 = 5_000;
/// Minimum interval between `redb` finality probes when a transactional
/// database exists without a `chain_tip_generation.v1` sidecar yet (above
/// `WRITER_LEASE_MAX_BACKOFF` so sibling commits are never starved pre-block-1).
const VALIDATOR_LOOP_RPC_FINALITY_PRE_SIDECAR_REDB_POLL_MS: u64 = 1_000;
/// Bounded writer-lease wait for a single RPC finality probe.
const VALIDATOR_LOOP_RPC_FINALITY_LEASE_DEADLINE_MS: u64 = 500;
/// Sleep after a transient/busy finality probe error so a sibling writer's
/// backoff wins cleanly.
const VALIDATOR_LOOP_RPC_FINALITY_BUSY_BACKOFF_MS: u64 = 750;
/// Upper bound on the views of one height whose timeout votes are held.
const MAX_TIMEOUT_VIEWS_HELD: usize = 64;
/// Reject timeout votes further ahead than this many views from the current view.
const MAX_TIMEOUT_VIEW_LOOKAHEAD: u64 = 64;
/// Per-peer inbox caps so one sender cannot starve other validators.
const MAX_TIMEOUT_VOTES_PER_PEER: usize = 64;
const MAX_CERTIFICATES_PER_PEER: usize = 4;
const MAX_SHARED_ENTRIES_PER_PEER: usize = 16;
/// Bound on tracked received tx ids so memory stays capped under churn.
const MAX_RECEIVED_TX_IDS: usize = 16_384;
/// Default serialized byte cap per proposed block batch (below the 4 MB transport frame limit).
pub(crate) const DEFAULT_MAX_BLOCK_BYTES: usize = 2_000_000;
/// Maximum configurable `--max-block-bytes`, reserving over 1 MB of transport
/// frame headroom for proposals, QCs, TCs, and envelope framing.
pub(crate) use postfiat_node::MAX_VALIDATOR_LOOP_BLOCK_BYTES;
/// Serialized byte cap per tx-share message (below the 4 MB transport frame limit).
const MAX_SHARE_BODY_BYTES: usize = 2_000_000;
/// How many past heights of timeout/round artifacts to keep on disk.
const VALIDATOR_LOOP_ARTIFACT_RETENTION_HEIGHTS: u64 = 16;
/// Maximum proposal file size read while pruning `<vote-dir>/requests/`.
const MAX_VOTE_REQUEST_PROPOSAL_BYTES: u64 = 1024 * 1024;
/// Grace window before an orphan `.batch.json` or `.timeout-certificate.json`
/// without a sibling `.proposal.json` can be removed.
const STALE_VOTE_REQUEST_ORPHAN_AGE: Duration = Duration::from_secs(3_600);
/// Mempool entries per share message (the mempool itself holds at most 1,024).
const MAX_SHARE_ENTRIES_PER_MESSAGE: usize = 256;
const SHARE_QUEUE_DEPTH: usize = 64;
const MAX_REPROPOSAL_REQUEST_FILES_SCANNED: usize = 512;

pub(crate) mod batch_pull;
pub(crate) mod send_path;
const PULL_SCHEMA: &str = "postfiat-validator-loop-pull-v1";
pub(crate) fn priority_lane(schema: &str) -> Option<usize> {
    match schema {
        VALIDATOR_LOOP_TIMEOUT_SCHEMA => Some(0),
        PULL_SCHEMA => Some(1),
        _ => None,
    }
}
const VALIDATOR_LOOP_TX_SHARE_SCHEMA: &str = "postfiat-validator-loop-tx-share-v1";
const VALIDATOR_LOOP_TIMEOUT_SCHEMA: &str = "postfiat-validator-loop-timeout-v1";
const VALIDATOR_LOOP_ACK_SCHEMA: &str = "postfiat-validator-loop-ack-v1";
const VALIDATOR_LOOP_TX_SHARE_TOPIC: &str = "validator_loop_tx_share";
const VALIDATOR_LOOP_TIMEOUT_TOPIC: &str = "validator_loop_timeout";

#[derive(Debug, Clone)]
pub(crate) struct ValidatorLoopConfig {
    pub(crate) data_dir: PathBuf,
    pub(crate) topology_file: PathBuf,
    pub(crate) key_file: PathBuf,
    /// The transport service's vote directory: re-proposals look up batches
    /// this validator was asked to vote on there.
    pub(crate) vote_dir: PathBuf,
    pub(crate) heartbeat_interval_ms: u64,
    pub(crate) view_timeout_ms: u64,
    pub(crate) max_view_timeout_ms: u64,
    pub(crate) poll_ms: u64,
    pub(crate) max_block_transactions: usize,
    pub(crate) max_block_bytes: usize,
    pub(crate) round_timeout_ms: u64,
    pub(crate) send_retries: usize,
    pub(crate) retry_backoff_ms: u64,
    pub(crate) quorum_early_full_propagation: bool,
}

impl ValidatorLoopConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.heartbeat_interval_ms == 0 {
            return Err("--heartbeat-ms must be positive".to_string());
        }
        if self.view_timeout_ms == 0 {
            return Err("--view-timeout-ms must be positive".to_string());
        }
        if self.max_view_timeout_ms < self.view_timeout_ms {
            return Err("--max-view-timeout-ms must be at least --view-timeout-ms".to_string());
        }
        if self.poll_ms == 0 {
            return Err("--poll-ms must be positive".to_string());
        }
        if self.max_block_transactions == 0
            || self.max_block_transactions > postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS
        {
            return Err(format!(
                "--max-block-transactions must be in 1..={}",
                postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS
            ));
        }
        if self.max_block_bytes == 0 || self.max_block_bytes > MAX_VALIDATOR_LOOP_BLOCK_BYTES {
            return Err(format!(
                "--max-block-bytes must be in 1..={MAX_VALIDATOR_LOOP_BLOCK_BYTES}"
            ));
        }
        if self.send_retries > MAX_TRANSPORT_SEND_RETRIES {
            return Err(format!(
                "--send-retries must be <= {MAX_TRANSPORT_SEND_RETRIES}"
            ));
        }
        Ok(())
    }
}

/// The view timeout rule: `base * 2^view`, saturating at the clock representation or explicit cap.
pub(crate) fn validator_loop_view_timeout_ms(base: u64, max: u64, view: u64) -> u64 {
    let factor = 1u64.checked_shl(view.min(64) as u32).unwrap_or(u64::MAX);
    base.saturating_mul(factor).min(max.max(base))
}

/// Scales the per-round transport timeout and vote-phase deadline with view,
/// doubling each view and capping at `max_view_timeout_ms` (at least the base).
pub(crate) fn scaled_round_deadlines_ms(
    round_timeout_ms: u64,
    base_vote_phase_deadline_ms: u64,
    max_view_timeout_ms: u64,
    view: u64,
) -> (u64, u64) {
    let scaled_round_timeout = validator_loop_view_timeout_ms(
        round_timeout_ms,
        max_view_timeout_ms.max(round_timeout_ms),
        view,
    );
    let scaled_vote_phase = validator_loop_view_timeout_ms(
        base_vote_phase_deadline_ms,
        max_view_timeout_ms.max(base_vote_phase_deadline_ms),
        view,
    );
    (scaled_round_timeout, scaled_vote_phase)
}

/// Shrinks non-reproposal batch limits by `2^min(max(view, failures), 16)`
/// with a floor of one transaction.
pub(crate) fn effective_batch_limits(
    max_transactions: usize,
    max_bytes: usize,
    view: u64,
    consecutive_failures: u32,
) -> (usize, usize) {
    let shift = view.max(u64::from(consecutive_failures)).min(16) as u32;
    let divisor = 1usize << shift;
    (
        (max_transactions / divisor).max(1),
        (max_bytes / divisor).max(1),
    )
}

/// Minimum wait a voter enforces locally before signing a prepare vote on a
/// fresh empty heartbeat block. Allows a proportional clock/delivery margin.
pub(crate) fn heartbeat_prepare_min_interval_ms(heartbeat_interval_ms: u64) -> u64 {
    let tolerance = (heartbeat_interval_ms / 10).min(5_000);
    heartbeat_interval_ms.saturating_sub(tolerance)
}

pub(crate) fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Inbox shared by the transport service threads and the loop thread.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct BoundedTxIdSet {
    order: VecDeque<String>,
    set: BTreeSet<String>,
}

impl BoundedTxIdSet {
    fn extend_bounded(&mut self, ids: impl IntoIterator<Item = String>, max_len: usize) {
        for id in ids {
            if self.set.insert(id.clone()) {
                self.order.push_back(id);
                while self.order.len() > max_len {
                    if let Some(evicted) = self.order.pop_front() {
                        self.set.remove(&evicted);
                    }
                }
            }
        }
    }

    fn take_all(&mut self) -> BTreeSet<String> {
        self.order.clear();
        std::mem::take(&mut self.set)
    }
}

struct HeartbeatVotePolicy {
    min_interval: Duration,
    last_block_seen: Mutex<(u64, Instant)>,
}

impl HeartbeatVotePolicy {
    fn new(heartbeat_interval_ms: u64, initial_tip_height: u64) -> Self {
        Self {
            min_interval: Duration::from_millis(heartbeat_prepare_min_interval_ms(
                heartbeat_interval_ms,
            )),
            last_block_seen: Mutex::new((initial_tip_height, Instant::now())),
        }
    }
}

type LoopEventLog = Arc<Mutex<Option<std::fs::File>>>;

struct ValidatorLoopInbox {
    events: OnceLock<(LoopEventLog, String)>,
    /// Send-path settings resolved when the loop started; never re-read.
    send_path: OnceLock<send_path::SendPathSettings>,
    /// Last fresh signed prepare refused for a missing, locally applied payment.
    omitted_payment: Mutex<Option<(u64, u64)>>,
    /// Timeout votes received from peers, keyed by authenticated sender.
    timeout_votes: Mutex<BTreeMap<String, VecDeque<BlockTimeoutVoteFile>>>,
    /// Timeout certificates received from peers, keyed by authenticated sender.
    certificates: Mutex<BTreeMap<String, VecDeque<BlockTimeoutCertificateFile>>>,
    /// Transactions peers already pushed here; the loop does not push them on.
    received_tx_ids: Mutex<BoundedTxIdSet>,
    /// Shared transactions waiting for the admission thread, keyed by
    /// authenticated sender so one peer cannot starve others.
    shared_entries: Mutex<BTreeMap<String, VecDeque<postfiat_types::MempoolState>>>,
    shared_entries_ready: Condvar,
    /// Local prepare-vote heartbeat interval policy while the loop is running.
    heartbeat_policy: HeartbeatVotePolicy,
}

impl ValidatorLoopInbox {
    fn new(heartbeat_interval_ms: u64, initial_tip_height: u64) -> Self {
        Self {
            events: OnceLock::new(),
            send_path: OnceLock::new(),
            omitted_payment: Mutex::new(None),
            timeout_votes: Mutex::new(BTreeMap::new()),
            certificates: Mutex::new(BTreeMap::new()),
            received_tx_ids: Mutex::new(BoundedTxIdSet::default()),
            shared_entries: Mutex::new(BTreeMap::new()),
            shared_entries_ready: Condvar::new(),
            heartbeat_policy: HeartbeatVotePolicy::new(heartbeat_interval_ms, initial_tip_height),
        }
    }
}

/// Keyed by data directory: test networks run several validators in one
/// process.
fn inbox_registry() -> &'static Mutex<BTreeMap<PathBuf, Arc<ValidatorLoopInbox>>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<PathBuf, Arc<ValidatorLoopInbox>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn inbox_key(data_dir: &Path) -> PathBuf {
    std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf())
}

fn register_inbox(
    data_dir: &Path,
    heartbeat_interval_ms: u64,
    initial_tip_height: u64,
) -> Result<Arc<ValidatorLoopInbox>, String> {
    let inbox = Arc::new(ValidatorLoopInbox::new(
        heartbeat_interval_ms,
        initial_tip_height,
    ));
    inbox_registry()
        .lock()
        .map_err(|_| "validator loop inbox registry poisoned".to_string())?
        .insert(inbox_key(data_dir), Arc::clone(&inbox));
    Ok(inbox)
}

fn unregister_inbox(data_dir: &Path) {
    if let Ok(mut registry) = inbox_registry().lock() {
        registry.remove(&inbox_key(data_dir));
    }
}

fn lookup_inbox(data_dir: &Path) -> Option<Arc<ValidatorLoopInbox>> {
    inbox_registry()
        .lock()
        .ok()
        .and_then(|registry| registry.get(&inbox_key(data_dir)).cloned())
}

pub(crate) fn note_omitted_payment(data_dir: &Path, height: u64, view: u64) {
    if let Some(inbox) = lookup_inbox(data_dir) {
        if let Ok(mut last) = inbox.omitted_payment.lock() {
            *last = (*last).max(Some((height, view)));
        }
    }
}

// n - q + 1 distinct, verified timeouts are enough to leave fewer than
// a quorum waiting. Only the usual full certificate can advance the view.
fn blocking_timeouts(n: usize, quorum: usize, reports: usize) -> bool {
    reports > n.saturating_sub(quorum)
}

/// Do not let selective delivery turn a sequence of fresh proposals into
/// unbounded rapid retries. The first refusal is immediate. Subsequent
/// views at this height get progressively more time before acceleration.
/// The normal timer, timeout certificates and high-QC rules are unchanged.
fn acceleration_ready(view: u64, elapsed: Duration) -> bool {
    let delay = if view == 0 {
        0
    } else {
        1u64 << (view - 1).min(3)
    };
    elapsed >= Duration::from_secs(delay)
}

fn early_timeout_relay(expected: Option<Duration>, extended: bool, timeout_ms: u64) -> bool {
    // A blocking set of verified current-view timeouts is itself evidence
    // of a round even if this node has not seen the transaction yet.
    !extended && expected.is_none_or(|wait| wait < Duration::from_millis(timeout_ms / 2))
}

/// Records the first moment this validator observed chain tip `tip_height`,
/// used solely for the local prepare-vote heartbeat interval policy.
pub(crate) fn note_tip_height_observed(data_dir: &Path, tip_height: u64) {
    if let Some(inbox) = lookup_inbox(data_dir) {
        if let Ok(mut guard) = inbox.heartbeat_policy.last_block_seen.lock() {
            if tip_height > guard.0 {
                *guard = (tip_height, Instant::now());
            }
        }
    }
}

/// Local prepare-vote policy: while the validator loop is running, refuse to
/// sign a fresh prepare vote for an empty heartbeat block before the minimum
/// heartbeat interval has elapsed since the previous block was observed.
/// Never called for precommits, high_qc re-proposals, replay, or catch-up.
pub(crate) fn check_heartbeat_prepare_vote_allowed(
    data_dir: &Path,
    block_height: u64,
) -> Result<(), String> {
    let Some(inbox) = lookup_inbox(data_dir) else {
        return Ok(());
    };
    let (last_height, last_at) = inbox
        .heartbeat_policy
        .last_block_seen
        .lock()
        .map(|guard| *guard)
        .map_err(|_| "validator loop heartbeat policy poisoned".to_string())?;
    let elapsed = last_at.elapsed();
    if elapsed < inbox.heartbeat_policy.min_interval {
        return Err(format!(
            "heartbeat block at height {block_height} (last block height {last_height}) arrived after {} ms, before minimum voter interval {} ms",
            elapsed.as_millis(),
            inbox.heartbeat_policy.min_interval.as_millis()
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Transport messages.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopEnvelope {
    schema: String,
    topology_id: String,
    frame: FramedMessage,
    auth: Option<TransportEnvelopeAuth>,
    /// The framed payload: the frame's payload hash is over these bytes.
    body_json: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopTxShareBody {
    entries: postfiat_types::MempoolState,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopTimeoutBody {
    votes: Vec<BlockTimeoutVoteFile>,
    /// The certificate that justifies the sender's current view, if any.
    certificate: Option<BlockTimeoutCertificateFile>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopAck {
    schema: String,
    from: String,
    to: String,
    message_id: String,
    admitted: u64,
    already_known: u64,
    refused: u64,
    detail: Vec<String>,
}

pub(crate) fn is_validator_loop_schema(schema: &str) -> bool {
    matches!(
        schema,
        VALIDATOR_LOOP_TX_SHARE_SCHEMA | VALIDATOR_LOOP_TIMEOUT_SCHEMA | PULL_SCHEMA
    )
}

/// The one validator-loop message a validator session carries: a transaction
/// copy. Timeout votes and batch pulls keep their link-key signature.
#[cfg(any(test, feature = "new-devnet-accounts"))]
pub(crate) fn session_carries(schema: &str) -> bool {
    schema == VALIDATOR_LOOP_TX_SHARE_SCHEMA
}

/// Whether this validator takes a transaction copy on a session: its loop
/// runs and started with `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session`, or
/// sends copies on sessions itself. Unset, the answer is no, and the
/// listener treats such a copy as it did before the setting existed.
#[cfg(feature = "new-devnet-accounts")]
pub(crate) fn session_copies_accepted(data_dir: &Path) -> bool {
    lookup_inbox(data_dir)
        .and_then(|inbox| inbox.send_path.get().copied())
        .is_some_and(|settings| settings.tx_share_accept)
}

fn topic_for_schema(schema: &str) -> Option<&'static str> {
    match schema {
        PULL_SCHEMA => Some("validator_loop_batch_pull"),
        VALIDATOR_LOOP_TX_SHARE_SCHEMA => Some(VALIDATOR_LOOP_TX_SHARE_TOPIC),
        VALIDATOR_LOOP_TIMEOUT_SCHEMA => Some(VALIDATOR_LOOP_TIMEOUT_TOPIC),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn send_validator_loop_message(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_node_id: &str,
    target: &str,
    schema: &str,
    body_json: &str,
    timeout_ms: u64,
    stopping: &std::sync::atomic::AtomicBool,
    options: &mut send_path::SendOptions,
) -> Result<ValidatorLoopAck, String> {
    let topic = topic_for_schema(schema)
        .ok_or_else(|| format!("validator loop schema `{schema}` has no topic"))?;
    let peer = topology
        .peer(target)
        .ok_or_else(|| format!("validator loop target `{target}` is not in topology"))?;
    let address = socket_address(&peer.host, peer.p2p_port);
    let frame = frame_message(
        &network_domain_from_topology(topology),
        local_node_id.to_string(),
        Some(target.to_string()),
        topic,
        body_json.as_bytes(),
    )
    .map_err(|error| format!("validator loop frame failed: {error}"))?;
    options.note_message_id(&frame.message_id);
    let auth = if options.skip_signature {
        None
    } else {
        let sign = || sign_transport_envelope_auth(data_dir, topology, local_node_id, &frame);
        Some(if schema == VALIDATOR_LOOP_TX_SHARE_SCHEMA {
            options.sign_copy(data_dir, sign)?
        } else {
            options.timed_sign(sign)?
        })
    };
    let envelope = ValidatorLoopEnvelope {
        schema: schema.to_string(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth,
        body_json: body_json.to_string(),
    };
    let envelope_json = serde_json::to_string(&envelope)
        .map_err(|error| format!("validator loop envelope serialization failed: {error}"))?;
    #[cfg(all(debug_assertions, target_os = "linux"))]
    if schema == VALIDATOR_LOOP_TIMEOUT_SCHEMA {
        if let Ok(parsed) = serde_json::from_str::<ValidatorLoopTimeoutBody>(body_json) {
            let (height, view) = parsed
                .votes
                .first()
                .map(|v| (v.block_height, v.view))
                .or_else(|| {
                    parsed
                        .certificate
                        .as_ref()
                        .map(|c| (c.block_height, c.view))
                })
                .unwrap_or((0, 0));
            if postfiat_node::crash_timeout_barrier(!parsed.votes.is_empty(), height, view, target)
                == postfiat_node::CrashBarrierOutcome::Drop
            {
                return Err("validator loop timeout send dropped by crash barrier".to_string());
            }
        }
    }
    // A copy with a deadline of its own gets what is left of it at each
    // step; without one these are `timeout_ms`, as before.
    let dial_ms = options.step_timeout_ms(timeout_ms)?;
    let stream = options.timed(send_path::SendStep::Connect, || {
        connect_transport_stream(&address, dial_ms, "validator loop dial")
    })?;
    set_stream_timeout(&stream, options.step_timeout_ms(timeout_ms)?)?;
    options.timed(send_path::SendStep::Write, || {
        write_transport_frame(&mut standalone_transport_writer(&stream)?, &envelope_json)
    })?;
    if schema == VALIDATOR_LOOP_TX_SHARE_SCHEMA {
        trace_hop(
            data_dir,
            local_node_id,
            "forward_sent",
            serde_json::json!({
                "to": target, "message_id": envelope.frame.message_id, "forward_sent_ms": unix_ms()
            }),
        );
    }
    let read_deadline = options.deadline;
    let line = options
        .timed(send_path::SendStep::Answer, || {
            read_transport_line_detailed(
                &stream,
                "validator loop ack read",
                read_deadline,
                Some(stopping),
            )
        })
        .map_err(TransportLineReadError::into_message)?;
    let _ = stream.shutdown(std::net::Shutdown::Both);
    validator_loop_ack_from_line(&line, target, local_node_id, &envelope.frame.message_id)
        .map_err(AckError::into_message)
}

/// Why a peer's answer is not an ack for the message it answers.
enum AckError {
    /// The service's typed refusal line. `busy` is read from the refusal's
    /// own `error` field, in full: the peer's store had another writer.
    Refused {
        message: String,
        #[cfg_attr(
            all(not(test), not(feature = "new-devnet-accounts")),
            expect(dead_code, reason = "only a session copy acts on a busy refusal")
        )]
        busy: bool,
    },
    /// Another JSON line that is not an ack.
    NotAnAck(String),
    /// Not JSON, not an ack, or an ack for another message or validator.
    Malformed(String),
}

impl AckError {
    fn into_message(self) -> String {
        match self {
            Self::Refused { message, .. } | Self::NotAnAck(message) | Self::Malformed(message) => {
                message
            }
        }
    }
}

/// The peer's one-line answer to a validator-loop message: its ack, checked
/// against the message it answers, or why it is not one.
fn validator_loop_ack_from_line(
    line: &str,
    target: &str,
    local_node_id: &str,
    message_id: &str,
) -> Result<ValidatorLoopAck, AckError> {
    if let Ok(error) = serde_json::from_str::<serde_json::Value>(line) {
        let schema = error.get("schema").and_then(serde_json::Value::as_str);
        if schema != Some(VALIDATOR_LOOP_ACK_SCHEMA) {
            let message = format!(
                "validator loop peer `{target}` refused: {}",
                transport_text(line.trim(), TRANSPORT_DETAIL_BYTES)
            );
            return Err(
                if schema == Some("postfiat-transport-validator-serve-rejection-v1") {
                    // The field itself, not the shortened text above: the
                    // listener marks a busy store by this name in `error`
                    // (`transport_store_busy`).
                    let busy = error
                        .get("error")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|reason| reason.contains("storage_writer_busy"));
                    AckError::Refused { message, busy }
                } else {
                    AckError::NotAnAck(message)
                },
            );
        }
    }
    let mut ack: ValidatorLoopAck = serde_json::from_str(line).map_err(|error| {
        AckError::Malformed(format!("validator loop ack parse failed: {error}"))
    })?;
    if ack.from != target || ack.to != local_node_id || ack.message_id != message_id {
        return Err(AckError::Malformed(format!(
            "validator loop ack from `{}` is misaddressed",
            transport_text(&ack.from, TRANSPORT_KIND_BYTES)
        )));
    }
    ack.detail.truncate(4);
    for detail in &mut ack.detail {
        *detail = transport_text(detail, TRANSPORT_DETAIL_BYTES).to_owned();
    }
    ack.message_id = transport_text(&ack.message_id, TRANSPORT_KIND_BYTES).to_owned();
    Ok(ack)
}

/// What a sealed answer to a session copy means for the sender: a typed
/// refusal is terminal unless it says the peer's store is busy; anything
/// else that is not an ack for this copy is a protocol error.
#[cfg(any(test, feature = "new-devnet-accounts"))]
fn session_copy_answer(
    line: &str,
    target: &str,
    local_node_id: &str,
    message_id: &str,
) -> Result<ValidatorLoopAck, send_path::SessionSendError> {
    use send_path::SessionSendError;
    validator_loop_ack_from_line(line, target, local_node_id, message_id).map_err(|error| {
        match error {
            AckError::Refused {
                message,
                busy: true,
            } => SessionSendError::Busy(message),
            AckError::Refused { message, .. } => SessionSendError::Refused(message),
            AckError::NotAnAck(message) | AckError::Malformed(message) => {
                SessionSendError::Protocol(message)
            }
        }
    })
}

/// Sends one transaction copy to `target` over the copies' validator session
/// (`POSTFIAT_VALIDATOR_TX_SHARE=session`). The envelope is the one the
/// signed path sends, without its signature: the session authenticates the
/// sender (docs/specs/tx-share-over-session-v1.md). No link-key signature is
/// made here. No connection is opened when a usable kept session to the
/// peer exists; otherwise one is dialled and a session set up.
/// `options.deadline` is the budget of the socket steps (dial, write,
/// read). It is not a completion time: waiting for the session pool's lock
/// and the computation of the handshake can run past it.
#[cfg(feature = "new-devnet-accounts")]
fn send_tx_share_on_session(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_node_id: &str,
    target: &str,
    body_json: &str,
    options: &mut send_path::SendOptions,
) -> Result<ValidatorLoopAck, send_path::SessionSendError> {
    use send_path::SessionSendError;
    let deadline = options
        .deadline
        .ok_or_else(|| SessionSendError::Failed("a session copy needs a deadline".to_string()))?;
    let frame = frame_message(
        &network_domain_from_topology(topology),
        local_node_id.to_string(),
        Some(target.to_string()),
        VALIDATOR_LOOP_TX_SHARE_TOPIC,
        body_json.as_bytes(),
    )
    .map_err(|error| SessionSendError::Failed(format!("validator loop frame failed: {error}")))?;
    options.note_message_id(&frame.message_id);
    let message_id = frame.message_id.clone();
    let envelope = ValidatorLoopEnvelope {
        schema: VALIDATOR_LOOP_TX_SHARE_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth: None,
        body_json: body_json.to_string(),
    };
    let envelope_json = serde_json::to_string(&envelope).map_err(|error| {
        SessionSendError::Failed(format!(
            "validator loop envelope serialization failed: {error}"
        ))
    })?;
    trace_hop(
        data_dir,
        local_node_id,
        "forward_sent",
        serde_json::json!({
            "to": target, "message_id": message_id, "forward_sent_ms": unix_ms()
        }),
    );
    let (line, connect_ms, write_ms, read_ms) = crate::transport_runtime::tx_share_on_session(
        data_dir,
        topology,
        local_node_id,
        target,
        &envelope_json,
        deadline,
    )
    .map_err(|error| match error {
        crate::transport_runtime::SessionExchangeError::Unreachable(message) => {
            SessionSendError::Unreachable(message)
        }
        crate::transport_runtime::SessionExchangeError::NotTaken(message) => {
            SessionSendError::NotTaken(message)
        }
        crate::transport_runtime::SessionExchangeError::Failed(message) => {
            SessionSendError::Failed(message)
        }
    })?;
    options.note_session_exchange(connect_ms, write_ms, read_ms);
    session_copy_answer(&line, target, local_node_id, &message_id)
}

#[cfg(not(feature = "new-devnet-accounts"))]
fn send_tx_share_on_session(
    _: &Path,
    _: &NetworkTopology,
    _: &str,
    _: &str,
    _: &str,
    _: &mut send_path::SendOptions,
) -> Result<ValidatorLoopAck, send_path::SessionSendError> {
    Err(send_path::SessionSendError::Failed(
        "validator sessions need the new-devnet-accounts build".to_string(),
    ))
}

/// What a sending thread needs for one copy.
struct CopyTarget<'a> {
    data_dir: &'a Path,
    topology: &'a NetworkTopology,
    local: &'a str,
    target: &'a str,
    timeout_ms: u64,
    stopping: &'a AtomicBool,
    events: &'a LoopEventLog,
    settings: send_path::SendPathSettings,
    /// When the job was put in the queue and when this thread took it.
    queued: (Instant, Instant),
}

impl CopyTarget<'_> {
    fn timing_event(&self, options: &send_path::SendOptions, ok: bool) {
        if let Some(fields) = options.event_fields(self.target, ok) {
            write_loop_event(
                self.events,
                self.local,
                send_path::SEND_TIMINGS_EVENT,
                fields,
            );
        }
    }

    /// Waits before the next try and asks to wait no longer than `deadline`
    /// (the thread may be woken a little late); false when the workers are
    /// stopping or the deadline has come.
    fn pause(&self, delay: Duration, deadline: Instant) -> bool {
        let until = (Instant::now() + delay).min(deadline);
        while Instant::now() < until && !self.stopping.load(Ordering::Acquire) {
            thread::park_timeout(until.saturating_duration_since(Instant::now()));
        }
        !self.stopping.load(Ordering::Acquire) && Instant::now() < deadline
    }

    /// One transaction copy under `POSTFIAT_VALIDATOR_TX_SHARE=session`.
    ///
    /// The copy has one deadline, `timeout_ms` from the moment its thread
    /// takes it from the queue, before any pause left by an earlier failed
    /// copy. That pause, every session exchange, every pause between tries
    /// and the signed fallback get what is left of it.
    ///
    /// The copy goes on the session, up to `SESSION_SHARE_ATTEMPTS` times
    /// while the failure is transient and the deadline has not been seen to
    /// pass. A terminal refusal and a protocol error end it without another
    /// try. While the peer's state is `Session`, a peer
    /// that is down, slow, or refuses costs no link-key signature. A peer in
    /// the `Signed` state of `SessionShareState` gets the signed copy of
    /// today: it is signed before the peer is dialled, so a signature is
    /// made even if that peer has since become unreachable. Those
    /// signatures are made one at a time across all peers
    /// (`SendOptions::sign_copy`).
    fn send_share_session_first(
        &self,
        body: &str,
        tx_ids: Option<Vec<String>>,
        state: &mut send_path::SessionShareState,
    ) -> Result<ValidatorLoopAck, String> {
        use send_path::{SessionSendError, SharePath};
        let schema = VALIDATOR_LOOP_TX_SHARE_SCHEMA;
        let deadline = self.queued.1 + Duration::from_millis(self.timeout_ms);
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let mut options =
                send_path::SendOptions::for_message(self.settings, schema, tx_ids.clone())
                    .on_path(state.route(Instant::now()));
            options.deadline = Some(deadline);
            options.queued = Some(self.queued);
            options.attempt = attempt;
            if options.path == SharePath::SignedFallback {
                let result = send_validator_loop_message(
                    self.data_dir,
                    self.topology,
                    self.local,
                    self.target,
                    schema,
                    body,
                    self.timeout_ms,
                    self.stopping,
                    &mut options,
                );
                self.timing_event(&options, result.is_ok());
                return result;
            }
            let sent = send_tx_share_on_session(
                self.data_dir,
                self.topology,
                self.local,
                self.target,
                body,
                &mut options,
            );
            self.timing_event(&options, sent.is_ok());
            let error = match sent {
                Ok(ack) => {
                    state.record(send_path::ShareOutcome::Answered, Instant::now());
                    return Ok(ack);
                }
                Err(error) => error,
            };
            let judged_old = state.record(error.outcome(), Instant::now());
            if let SessionSendError::Protocol(message) = &error {
                write_loop_event(
                    self.events,
                    self.local,
                    "tx_share_protocol_error",
                    serde_json::json!({ "to": self.target, "error": message }),
                );
            }
            if !error.transient() {
                return Err(error.message().to_string());
            }
            if judged_old {
                write_loop_event(
                    self.events,
                    self.local,
                    "tx_share_session_unsupported",
                    serde_json::json!({ "to": self.target, "error": error.message() }),
                );
                // The next pass sends this copy the signed way.
                continue;
            }
            if attempt >= send_path::SESSION_SHARE_ATTEMPTS
                || !self.pause(reconnect_delay(attempt), deadline)
            {
                return Err(error.message().to_string());
            }
        }
    }
}

/// Called by the transport service for the three validator-loop schemas:
/// transaction copy, timeout message and batch pull. The envelope must be
/// addressed here and name a peer of the topology as its sender.
///
/// Outside a session (`session_peer` is `None`) the envelope must carry that
/// validator's signature; the one exception is the test-only unsigned copy
/// switch on a test chain.
///
/// `session_peer` is the authenticated peer of the validator session that
/// carried the line, if one did. Then only a transaction copy is taken, it
/// must carry no envelope signature, its sender must be the session peer,
/// this validator must accept session copies, and it must pass the size
/// check (`send_path::check_session_copy`, `check_session_copy_size`). The
/// queue and the admission after these checks are the same either way.
pub(crate) fn handle_validator_loop_line(
    stream: &mut impl std::io::Write,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
    session_peer: Option<&str>,
) -> Result<(), String> {
    let envelope: ValidatorLoopEnvelope = serde_json::from_str(line)
        .map_err(|error| format!("validator loop envelope parse failed: {error}"))?;
    let topic = topic_for_schema(&envelope.schema).ok_or_else(|| {
        format!(
            "validator loop schema `{}` is not supported",
            envelope.schema
        )
    })?;
    if envelope.topology_id != topology.topology_id {
        return Err("validator loop envelope topology id mismatch".to_string());
    }
    if envelope.frame.topic != topic {
        return Err(format!(
            "validator loop envelope topic `{}` does not match its schema",
            envelope.frame.topic
        ));
    }
    if envelope.frame.to.as_deref() != Some(local_status.node_id.as_str()) {
        return Err("validator loop envelope is not addressed to this validator".to_string());
    }
    if envelope.frame.from == local_status.node_id || topology.peer(&envelope.frame.from).is_none()
    {
        return Err(format!(
            "validator loop sender `{}` is not a peer in topology",
            envelope.frame.from
        ));
    }
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &envelope.frame,
        envelope.body_json.as_bytes(),
    ) {
        return Err("validator loop envelope payload does not match its frame".to_string());
    }
    if let Some(session_peer) = session_peer {
        send_path::check_session_copy(
            &envelope.schema,
            envelope.auth.is_some(),
            &envelope.frame.from,
            session_peer,
            lookup_inbox(data_dir)
                .and_then(|inbox| inbox.send_path.get().copied())
                .is_some_and(|settings| settings.tx_share_accept),
        )?;
        send_path::check_session_copy_size(
            line.len(),
            &envelope.frame.from,
            transport_frame_limit(data_dir),
        )?;
    } else if !send_path::unsigned_tx_share_accepted(
        &envelope.schema,
        envelope.auth.is_some(),
        &topology.chain_id,
        || lookup_inbox(data_dir).and_then(|inbox| inbox.send_path.get().copied()),
    ) {
        validate_transport_envelope_auth(
            envelope.auth.as_ref(),
            data_dir,
            topology,
            &envelope.frame,
        )?;
    }
    let mut ack = ValidatorLoopAck {
        schema: VALIDATOR_LOOP_ACK_SCHEMA.to_string(),
        from: local_status.node_id.clone(),
        to: envelope.frame.from.clone(),
        message_id: envelope.frame.message_id.clone(),
        ..ValidatorLoopAck::default()
    };
    match envelope.schema.as_str() {
        PULL_SCHEMA => {
            return batch_pull::serve(stream, data_dir, topology, &local_status.node_id, &envelope)
        }
        VALIDATOR_LOOP_TX_SHARE_SCHEMA => {
            let body: ValidatorLoopTxShareBody = serde_json::from_str(&envelope.body_json)
                .map_err(|error| format!("validator loop tx share parse failed: {error}"))?;
            if body.entries.len() > MAX_SHARE_ENTRIES_PER_MESSAGE {
                return Err(format!(
                    "validator loop tx share carries {} entries, above {MAX_SHARE_ENTRIES_PER_MESSAGE}",
                    body.entries.len()
                ));
            }
            let inbox = lookup_inbox(data_dir).ok_or_else(|| {
                "validator loop is not running on this validator; transactions not held".to_string()
            })?;
            let entries = body.entries.len() as u64;
            // Only trace bounded public transaction ids from the authenticated frame.
            let ids: Vec<_> = body
                .entries
                .pending
                .iter()
                .map(|entry| entry.tx_id.as_str())
                .filter(|id| id.len() <= 128 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                .collect();
            trace_hop(
                data_dir,
                &local_status.node_id,
                "forward_received",
                serde_json::json!({
                    "from": envelope.frame.from, "message_id": envelope.frame.message_id,
                    "tx_ids": ids, "forward_received_ms": unix_ms()
                }),
            );
            let mut queues = inbox
                .shared_entries
                .lock()
                .map_err(|_| "validator loop inbox poisoned".to_string())?;
            let peer_queue = queues.entry(envelope.frame.from.clone()).or_default();
            if peer_queue.len() < MAX_SHARED_ENTRIES_PER_PEER {
                peer_queue.push_back(body.entries);
                ack.admitted = entries;
                inbox.shared_entries_ready.notify_one();
            } else {
                // The sender keeps its copy and pushes it again on a timeout.
                ack.refused = entries;
                ack.detail
                    .push("peer shared transaction queue is full".to_string());
            }
        }
        VALIDATOR_LOOP_TIMEOUT_SCHEMA => {
            let body: ValidatorLoopTimeoutBody = serde_json::from_str(&envelope.body_json)
                .map_err(|error| format!("validator loop timeout parse failed: {error}"))?;
            let inbox = lookup_inbox(data_dir).ok_or_else(|| {
                "validator loop is not running on this validator; timeout vote not held".to_string()
            })?;
            if body.votes.len() > topology.peers.len() {
                return Err("validator loop timeout message carries too many votes".to_string());
            }
            {
                let mut votes = inbox
                    .timeout_votes
                    .lock()
                    .map_err(|_| "validator loop inbox poisoned".to_string())?;
                let peer_votes = votes.entry(envelope.frame.from.clone()).or_default();
                let room = MAX_TIMEOUT_VOTES_PER_PEER.saturating_sub(peer_votes.len());
                let take = body.votes.len().min(room);
                ack.admitted = take as u64;
                ack.refused = body.votes.len().saturating_sub(take) as u64;
                peer_votes.extend(body.votes.into_iter().take(take));
            }
            if let Some(certificate) = body.certificate {
                let mut certificates = inbox
                    .certificates
                    .lock()
                    .map_err(|_| "validator loop inbox poisoned".to_string())?;
                let peer_certs = certificates.entry(envelope.frame.from.clone()).or_default();
                if peer_certs.len() < MAX_CERTIFICATES_PER_PEER {
                    peer_certs.push_back(certificate);
                }
            }
        }
        other => return Err(format!("validator loop schema `{other}` is not supported")),
    }
    write_json_line(stream, &ack)?;
    stream
        .flush()
        .map_err(|error| format!("validator loop ack write failed: {error}"))
}

// ---------------------------------------------------------------------------
// Mempool helpers.
// ---------------------------------------------------------------------------

fn mempool_tx_ids(mempool: &postfiat_types::MempoolState) -> Vec<String> {
    let mut ids = Vec::with_capacity(mempool.len());
    ids.extend(mempool.pending.iter().map(|entry| entry.tx_id.clone()));
    ids.extend(
        mempool
            .pending_payment_v2
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_asset_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_atomic_swaps
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_fastlane_primary
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_escrow_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_nft_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_offer_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids
}

/// The entries of `mempool` whose tx id `keep` accepts, in mempool order.
fn filter_mempool(
    mempool: &postfiat_types::MempoolState,
    mut keep: impl FnMut(&str) -> bool,
) -> postfiat_types::MempoolState {
    let mut out = postfiat_types::MempoolState::empty();
    out.pending = mempool
        .pending
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_payment_v2 = mempool
        .pending_payment_v2
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_asset_transactions = mempool
        .pending_asset_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_atomic_swaps = mempool
        .pending_atomic_swaps
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_fastlane_primary = mempool
        .pending_fastlane_primary
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_escrow_transactions = mempool
        .pending_escrow_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_nft_transactions = mempool
        .pending_nft_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_offer_transactions = mempool
        .pending_offer_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out
}

fn escaped_share_entry_bytes<T: serde::Serialize>(entry: &T) -> usize {
    serde_json::to_string(entry)
        .ok()
        .and_then(|raw| serde_json::to_string(&raw).ok())
        .map(|escaped| escaped.len().saturating_add(2))
        .unwrap_or(0)
}

/// Splits `mempool` into messages of at most `MAX_SHARE_ENTRIES_PER_MESSAGE`
/// entries and at most `max_body_bytes` escaped serialized bytes, keeping
/// mempool order (a sender's later sequence never goes before its earlier one).
fn chunk_mempool_bounded(
    mempool: &postfiat_types::MempoolState,
    max_entries: usize,
    max_body_bytes: usize,
) -> Vec<postfiat_types::MempoolState> {
    let mut chunks = Vec::new();
    let mut current = postfiat_types::MempoolState::empty();
    let mut current_count = 0usize;
    let mut current_bytes = 256usize;

    macro_rules! push_family {
        ($src:expr, $field:ident) => {
            for entry in &$src {
                let entry_bytes = escaped_share_entry_bytes(entry);
                if current_count > 0
                    && (current_count >= max_entries
                        || current_bytes.saturating_add(entry_bytes) > max_body_bytes)
                {
                    chunks.push(std::mem::replace(
                        &mut current,
                        postfiat_types::MempoolState::empty(),
                    ));
                    current_count = 0;
                    current_bytes = 256;
                }
                current.$field.push(entry.clone());
                current_count = current_count.saturating_add(1);
                current_bytes = current_bytes.saturating_add(entry_bytes);
            }
        };
    }

    push_family!(mempool.pending, pending);
    push_family!(mempool.pending_payment_v2, pending_payment_v2);
    push_family!(
        mempool.pending_asset_transactions,
        pending_asset_transactions
    );
    push_family!(mempool.pending_atomic_swaps, pending_atomic_swaps);
    push_family!(mempool.pending_fastlane_primary, pending_fastlane_primary);
    push_family!(
        mempool.pending_escrow_transactions,
        pending_escrow_transactions
    );
    push_family!(mempool.pending_nft_transactions, pending_nft_transactions);
    push_family!(
        mempool.pending_offer_transactions,
        pending_offer_transactions
    );

    if current_count > 0 {
        chunks.push(current);
    }
    chunks
}

fn chunk_mempool(mempool: &postfiat_types::MempoolState) -> Vec<postfiat_types::MempoolState> {
    chunk_mempool_bounded(mempool, MAX_SHARE_ENTRIES_PER_MESSAGE, MAX_SHARE_BODY_BYTES)
}

/// Attempts and the pause between them when admission meets a committed or
/// conflicting entry it needs to prune first: a validator can see a block's
/// ledger before its receipts, or hold a conflicting transaction from another
/// peer at the same sender sequence.
const STALE_ADMISSION_ATTEMPTS: usize = 20;
const STALE_ADMISSION_PAUSE_MS: u64 = 100;

/// Runs `admit`; on a "stale pending" refusal prunes unexecutable entries and
/// tries again, for at most `STALE_ADMISSION_ATTEMPTS` attempts.
fn admit_with_stale_retry(data_dir: &Path, admit: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let mut lease = None;
    admit_with_stale_retry_with_lease(data_dir, &mut lease, admit)
}

fn admit_with_stale_retry_with_lease(
    data_dir: &Path,
    store_lease: &mut Option<Arc<postfiat_storage::TransactionalStore>>,
    mut admit: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let mut attempt = 1;
    loop {
        match admit() {
            Err(error)
                if postfiat_storage::is_admission_version_conflict(&error)
                    && attempt < STALE_ADMISSION_ATTEMPTS =>
            {
                // A concurrent durable write invalidated the dry run. Reopen the
                // current version and check the candidate on its ledger again.
                attempt += 1;
                drop(store_lease.take());
                thread::sleep(Duration::from_millis(STALE_ADMISSION_PAUSE_MS));
            }
            Err(error)
                if error.kind() == io::ErrorKind::InvalidInput
                    && error.to_string().contains("stale pending")
                    && attempt < STALE_ADMISSION_ATTEMPTS =>
            {
                attempt += 1;
                let removed = postfiat_node::prune_unexecutable_mempool_entries(data_dir)?;
                if removed == 0 {
                    // Never hold an exclusive redb writer lease across a sleep:
                    // the sibling validator process may need redb to commit the
                    // block that clears the stale entry.
                    drop(store_lease.take());
                    thread::sleep(Duration::from_millis(STALE_ADMISSION_PAUSE_MS));
                }
            }
            other => return other,
        }
    }
}

fn admit_one<T: serde::Serialize>(
    data_dir: &Path,
    value: &T,
    admit: impl Fn(String) -> io::Result<()>,
) -> io::Result<()> {
    let json = serde_json::to_string(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    admit_with_stale_retry(data_dir, || {
        // Match local RPC admission. Each attempt reads the ledger, tip and
        // governance. Drop the lease before any stale retry sleep or peer I/O.
        let _lease = if fast_forward_enabled() {
            NodeStore::new(data_dir).transactional_store_lease()?
        } else {
            None
        };
        admit(json.clone())
    })
}

// Bound both the lifetime and memory cost of peer refusal records. If full,
// suppress new IDs until space expires instead of evicting unexpired IDs.
fn log_block_refusal(id: &str) {
    static SEEN: OnceLock<Mutex<BTreeMap<String, Instant>>> = OnceLock::new();
    if id.len() > 96 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let interval = Duration::from_secs(10 * 60);
    if seen
        .get(id)
        .is_some_and(|at| now.duration_since(*at) < interval)
    {
        return;
    }
    if seen.len() >= MAX_RECEIVED_TX_IDS {
        seen.retain(|_, at| now.duration_since(*at) < interval);
        if seen.len() >= MAX_RECEIVED_TX_IDS {
            return;
        }
    }
    seen.insert(id.to_owned(), now);
    eprintln!("mempool refused {id}: exceeds_block_limits");
}

/// Admits each entry in order. Refusals are counted, not fatal: the sender
/// keeps its copy and the transaction can still reach a proposer from there.
fn admit_shared_entries(
    data_dir: &Path,
    entries: &postfiat_types::MempoolState,
    ack: &mut ValidatorLoopAck,
) {
    let inbox = lookup_inbox(data_dir);
    let record = |tx_id: &str, result: io::Result<()>, ack: &mut ValidatorLoopAck| match result {
        Ok(()) => ack.admitted += 1,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => ack.already_known += 1,
        Err(error) => {
            ack.refused += 1;
            if error.to_string() == "exceeds_block_limits" {
                log_block_refusal(tx_id);
            }
            if ack.detail.len() < 4 {
                ack.detail.push(format!("{tx_id}: {error}"));
            }
        }
    };
    // Marked as received before admission: the loop must not push a
    // peer's transaction on to every peer again.
    if let Some(inbox) = inbox.as_ref() {
        if let Ok(mut received) = inbox.received_tx_ids.lock() {
            received.extend_bounded(mempool_tx_ids(entries), MAX_RECEIVED_TX_IDS);
        }
    }
    let mut existing_ids: BTreeSet<String> = NodeStore::new(data_dir)
        .read_mempool()
        .map(|mempool| mempool_tx_ids(&mempool).into_iter().collect())
        .unwrap_or_default();
    let data = data_dir.to_path_buf();
    for entry in &entries.pending {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let started = Instant::now();
        let result = admit_one(data_dir, &entry.transfer, |json| {
            postfiat_node::submit_signed_transfer_json_to_mempool(
                postfiat_node::SignedTransferJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_transfer_json: json,
                },
            )
            .map(|_| ())
        });
        if result.is_ok() {
            if let Some(inbox) = inbox.as_ref() {
                if let Some((events, node)) = inbox.events.get() {
                    write_loop_event(
                        events,
                        node,
                        "forward_admitted",
                        serde_json::json!({
                            "tx_id": postfiat_execution::transfer_tx_id(&entry.transfer),
                            "forward_admitted_ms": unix_ms(), "elapsed_ms": monotonic_elapsed_ms(started),
                        }),
                    );
                }
            }
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_payment_v2 {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let result = admit_one(data_dir, &entry.payment, |json| {
            postfiat_node::submit_signed_payment_v2_json_to_mempool(
                postfiat_node::SignedPaymentV2JsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_payment_v2_json: json,
                },
            )
            .map(|_| ())
        });
        if result.is_ok() {
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_asset_transactions {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_asset_transaction_json_to_mempool(
                postfiat_node::SignedAssetTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_asset_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        if result.is_ok() {
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_atomic_swaps {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_atomic_swap_transaction_json_to_mempool(
                postfiat_node::SignedAtomicSwapTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_atomic_swap_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        if result.is_ok() {
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_fastlane_primary {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let transaction = entry.transaction.clone();
        let result = admit_with_stale_retry(data_dir, || {
            admit_fastlane_primary_to_mempool(data_dir, transaction.clone()).map(|_| ())
        });
        if result.is_ok() {
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_escrow_transactions {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_escrow_transaction_json_to_mempool(
                postfiat_node::SignedEscrowTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_escrow_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        if result.is_ok() {
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_nft_transactions {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_nft_transaction_json_to_mempool(
                postfiat_node::SignedNftTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_nft_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        if result.is_ok() {
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_offer_transactions {
        if existing_ids.contains(&entry.tx_id) {
            ack.already_known += 1;
            continue;
        }
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_offer_transaction_json_to_mempool(
                postfiat_node::SignedOfferTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_offer_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        if result.is_ok() {
            existing_ids.insert(entry.tx_id.clone());
        }
        record(&entry.tx_id, result, ack);
    }
}

/// Pops one queued batch round-robin across peers, advancing `last_peer`.
fn pop_shared_entry_round_robin(
    queues: &mut BTreeMap<String, VecDeque<postfiat_types::MempoolState>>,
    last_peer: &mut Option<String>,
) -> Option<postfiat_types::MempoolState> {
    let next_peer = match last_peer.as_deref() {
        Some(prev) => queues
            .range((Bound::Excluded(prev.to_string()), Bound::Unbounded))
            .find_map(|(peer, queue)| (!queue.is_empty()).then(|| peer.clone()))
            .or_else(|| {
                queues
                    .iter()
                    .find_map(|(peer, queue)| (!queue.is_empty()).then(|| peer.clone()))
            }),
        None => queues
            .iter()
            .find_map(|(peer, queue)| (!queue.is_empty()).then(|| peer.clone())),
    }?;
    let entry = queues.get_mut(&next_peer)?.pop_front()?;
    if queues.get(&next_peer).is_some_and(VecDeque::is_empty) {
        queues.remove(&next_peer);
    }
    *last_peer = Some(next_peer);
    Some(entry)
}

/// Admits transactions peers shared, round-robin across peers, until `stop`.
fn run_shared_entry_admission(data_dir: &Path, inbox: &ValidatorLoopInbox, stop: &AtomicBool) {
    let mut last_peer: Option<String> = None;
    loop {
        let next = {
            let Ok(mut queues) = inbox.shared_entries.lock() else {
                return;
            };
            loop {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                if let Some(entries) = pop_shared_entry_round_robin(&mut queues, &mut last_peer) {
                    break entries;
                }
                queues = match inbox
                    .shared_entries_ready
                    .wait_timeout(queues, Duration::from_millis(200))
                {
                    Ok((queues, _)) => queues,
                    Err(_) => return,
                };
            }
        };
        let mut ack = ValidatorLoopAck::default();
        admit_shared_entries(data_dir, &next, &mut ack);
    }
}

// ---------------------------------------------------------------------------
// Separate FIFOs per peer and topic. Transactions reach each peer in the
// order this validator admitted them.
// ---------------------------------------------------------------------------

fn reconnect_delay(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    Duration::from_millis((100u64 << (failures - 1).min(9)).min(30_000))
}

enum PeerJob {
    /// The entries and the moment they were put in the queue.
    Share(postfiat_types::MempoolState, Instant),
    Timeout(String),
}

#[derive(Default)]
struct PeerWorkers {
    #[cfg(test)]
    in_process: Option<(String, Vec<PathBuf>)>,
    stopping: Arc<std::sync::atomic::AtomicBool>,
    senders: BTreeMap<String, mpsc::SyncSender<PeerJob>>,
    priority: BTreeMap<String, mpsc::SyncSender<PeerJob>>,
    handles: Vec<thread::JoinHandle<()>>,
    /// Test-only switch of `send_path`: transactions are not copied to peers.
    tx_share_off: bool,
}

impl PeerWorkers {
    fn start(
        data_dir: &Path,
        topology: &NetworkTopology,
        local_node_id: &str,
        peers: &[String],
        timeout_ms: u64,
        events: Arc<Mutex<Option<std::fs::File>>>,
        settings: send_path::SendPathSettings,
    ) -> Self {
        #[cfg(test)]
        if data_dir.join("in-process-timeouts").is_file() {
            let dirs = peers
                .iter()
                .map(|id| data_dir.parent().unwrap().join(id))
                .collect();
            return Self {
                in_process: Some((local_node_id.to_owned(), dirs)),
                ..Default::default()
            };
        }
        let stopping = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut senders = BTreeMap::new();
        let mut priority = BTreeMap::new();
        let mut handles = Vec::new();
        for peer in peers {
            for queue in [&mut senders, &mut priority] {
                let (sender, receiver) = mpsc::sync_channel::<PeerJob>(SHARE_QUEUE_DEPTH);
                let data_dir = data_dir.to_path_buf();
                let topology = topology.clone();
                let local = local_node_id.to_string();
                let target = peer.clone();
                let events = Arc::clone(&events);
                let stopping = Arc::clone(&stopping);
                handles.push(thread::spawn(move || {
                    let mut failures = 0u32;
                    let mut retry_at = Instant::now();
                    let mut session_state = send_path::SessionShareState::default();
                    while let Ok(job) = receiver.recv() {
                        // Taken now: the pause after an earlier failure
                        // counts against this copy's deadline.
                        let taken = Instant::now();
                        // A copy on the session path has a deadline of its
                        // own: it does not wait for the pause past it, and
                        // one whose deadline has come is given up here,
                        // before it is serialised. Every other message
                        // waits out the pause, as before.
                        let copy_deadline = (settings.tx_share_session
                            && matches!(job, PeerJob::Share(..)))
                        .then(|| taken + Duration::from_millis(timeout_ms));
                        let wait_until = copy_deadline.map_or(retry_at, |deadline| retry_at.min(deadline));
                        while Instant::now() < wait_until && !stopping.load(Ordering::Acquire) {
                            thread::park_timeout(
                                wait_until.saturating_duration_since(Instant::now()),
                            );
                        }
                        if stopping.load(Ordering::Acquire) {
                            break;
                        }
                        if copy_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                            write_loop_event(
                                &events,
                                &local,
                                "peer_send_failed",
                                serde_json::json!({
                                    "to": target,
                                    "message": "tx_share",
                                    "error": "the copy's deadline passed before it was sent",
                                }),
                            );
                            continue;
                        }
                        let queued = match &job {
                            PeerJob::Share(_, queued) => *queued,
                            PeerJob::Timeout(_) => taken,
                        };
                        let (schema, body, label, tx_ids) = match job {
                            PeerJob::Share(entries, _) => {
                                let count = entries.len();
                                let tx_ids = settings.timers.then(|| mempool_tx_ids(&entries));
                                match serde_json::to_string(&ValidatorLoopTxShareBody { entries }) {
                                    Ok(body) => (
                                        VALIDATOR_LOOP_TX_SHARE_SCHEMA,
                                        body,
                                        format!("tx_share entries={count}"),
                                        tx_ids,
                                    ),
                                    Err(_) => continue,
                                }
                            }
                            PeerJob::Timeout(body) => (
                                VALIDATOR_LOOP_TIMEOUT_SCHEMA,
                                body,
                                "timeout".to_string(),
                                None,
                            ),
                        };
                        let copy = CopyTarget {
                            data_dir: &data_dir,
                            topology: &topology,
                            local: &local,
                            target: &target,
                            timeout_ms,
                            stopping: &stopping,
                            events: &events,
                            settings,
                            queued: (queued, taken),
                        };
                        let result = if settings.tx_share_session
                            && schema == VALIDATOR_LOOP_TX_SHARE_SCHEMA
                        {
                            copy.send_share_session_first(&body, tx_ids, &mut session_state)
                        } else {
                            let mut options =
                                send_path::SendOptions::for_message(settings, schema, tx_ids);
                            options.queued = Some((queued, taken));
                            options.attempt = 1;
                            let result = send_validator_loop_message(
                                &data_dir,
                                &topology,
                                &local,
                                &target,
                                schema,
                                &body,
                                timeout_ms,
                                &stopping,
                                &mut options,
                            );
                            copy.timing_event(&options, result.is_ok());
                            result
                        };
                        if let Err(error) = result {
                            failures = failures.saturating_add(1);
                            retry_at = Instant::now() + reconnect_delay(failures);
                            write_loop_event(
                                &events,
                                &local,
                                "peer_send_failed",
                                serde_json::json!({ "to": target, "message": label, "error": error }),
                            );
                        } else {
                            failures = 0;
                        }
                    }
                }));
                queue.insert(peer.clone(), sender);
            }
        }
        Self {
            #[cfg(test)]
            in_process: None,
            stopping,
            senders,
            priority,
            handles,
            tx_share_off: settings.no_tx_share,
        }
    }

    fn send(&self, peer: &str, job: PeerJob) {
        let queue = match &job {
            PeerJob::Timeout(_) => &self.priority,
            PeerJob::Share(..) => &self.senders,
        };
        if let Some(sender) = queue.get(peer) {
            // A full queue drops the job: the peer is slow or down, and the
            // timeout path resends what matters.
            let _ = sender.try_send(job);
        }
    }

    fn share(&self, peer: &str, entries: &postfiat_types::MempoolState) {
        if self.tx_share_off {
            return;
        }
        for chunk in chunk_mempool(entries) {
            self.send(peer, PeerJob::Share(chunk, Instant::now()));
        }
    }

    fn share_all(&self, entries: &postfiat_types::MempoolState) {
        if entries.is_empty() {
            return;
        }
        for peer in self.senders.keys() {
            self.share(peer, entries);
        }
    }

    fn broadcast_timeout(&self, body: &ValidatorLoopTimeoutBody) {
        #[cfg(test)]
        if let Some((sender, dirs)) = &self.in_process {
            tests::race::broadcast(sender, dirs, body);
            return;
        }
        let Ok(json) = serde_json::to_string(body) else {
            return;
        };
        for peer in self.senders.keys() {
            self.send(peer, PeerJob::Timeout(json.clone()));
        }
    }

    fn stop(self) {
        self.stopping.store(true, Ordering::Release);
        drop(self.senders);
        drop(self.priority);
        for handle in &self.handles {
            handle.thread().unpark();
        }
        for handle in self.handles {
            let _ = handle.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Events and heartbeat file.
// ---------------------------------------------------------------------------

fn validator_loop_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(VALIDATOR_LOOP_DIR)
}

/// Unix milliseconds allow joining separate RPC and validator processes.
/// Use monotonic round_ms for durations. Never subtract unsynchronised hosts.
pub(crate) fn trace_hop(data_dir: &Path, node: &str, event: &str, fields: serde_json::Value) {
    if let Some(inbox) = lookup_inbox(data_dir) {
        if let Some((events, _)) = inbox.events.get() {
            write_loop_event(events, node, event, fields);
        }
    } else if matches!(event, "tx_admitted" | "receipt_confirmed") {
        // rpc-serve commonly runs in a separate process from the loop.
        if let Ok(file) = std::fs::OpenOptions::new()
            .append(true)
            .open(validator_loop_dir(data_dir).join(VALIDATOR_LOOP_EVENTS_FILE))
        {
            write_loop_event(&Arc::new(Mutex::new(Some(file))), node, event, fields);
        }
    }
}

fn write_loop_event(
    events: &Arc<Mutex<Option<std::fs::File>>>,
    node_id: &str,
    event: &str,
    fields: serde_json::Value,
) {
    let mut record = serde_json::json!({
        "schema": "postfiat-validator-loop-event-v1",
        "unix_ms": unix_ms(),
        "node_id": node_id,
        "event": event,
    });
    if let (Some(record), serde_json::Value::Object(fields)) = (record.as_object_mut(), fields) {
        record.extend(fields);
    }
    let line = record.to_string();
    if let Ok(mut file) = events.lock() {
        if let Some(file) = file.as_mut() {
            let _ = file.write_all(format!("{line}\n").as_bytes());
        }
    }
    if std::env::var_os("POSTFIAT_VALIDATOR_LOOP_QUIET").is_none() {
        eprintln!("validator-loop {line}");
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopHeartbeat {
    schema: String,
    node_id: String,
    pid: u32,
    unix_ms: u64,
    height: u64,
    view: u64,
}

fn write_heartbeat(data_dir: &Path, heartbeat: &ValidatorLoopHeartbeat) {
    let dir = validator_loop_dir(data_dir);
    let path = dir.join(VALIDATOR_LOOP_HEARTBEAT_FILE);
    let tmp = dir.join(format!("{VALIDATOR_LOOP_HEARTBEAT_FILE}.tmp"));
    if let Ok(json) = serde_json::to_vec(heartbeat) {
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn clear_heartbeat(data_dir: &Path) {
    let _ = std::fs::remove_file(validator_loop_dir(data_dir).join(VALIDATOR_LOOP_HEARTBEAT_FILE));
}

/// True while a validator loop runs on this data directory (its heartbeat file
/// is fresh). rpc-serve then leaves block production to the loop.
pub(crate) fn validator_loop_is_live(data_dir: &Path) -> bool {
    let path = validator_loop_dir(data_dir).join(VALIDATOR_LOOP_HEARTBEAT_FILE);
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Ok(heartbeat) = serde_json::from_slice::<ValidatorLoopHeartbeat>(&bytes) else {
        return false;
    };
    unix_ms().saturating_sub(heartbeat.unix_ms) <= VALIDATOR_LOOP_STALE_AFTER_MS
}

// ---------------------------------------------------------------------------
// The loop.
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone, serde::Serialize)]
pub(crate) struct ValidatorLoopReport {
    pub(crate) node_id: String,
    pub(crate) blocks_proposed: u64,
    pub(crate) heartbeat_blocks_proposed: u64,
    pub(crate) proposals_failed: u64,
    pub(crate) timeout_votes_signed: u64,
    pub(crate) timeout_certificates_formed: u64,
    pub(crate) view_changes: u64,
    pub(crate) final_height: u64,
}

struct HeightContext {
    validator_profile: bool,
    validator_ids: Vec<String>,
    quorum: usize,
    consensus_v2_active: bool,
    heartbeat_active: bool,
}

struct LoopState {
    height: u64,
    view: u64,
    consecutive_failures: u32,
    timeout_certificate: Option<(BlockTimeoutCertificateFile, PathBuf)>,
    view_entered: Instant,
    expected_since: Option<Instant>,
    last_block_at: Instant,
    proposed: BTreeSet<(u64, u64)>,
    timeout_sent_at: BTreeMap<(u64, u64), Instant>,
    leader_reshared: BTreeSet<(u64, u64)>,
    /// Rounds whose timer was restarted once because this validator had
    /// already prepare-voted on the proposal of that round.
    timer_extended: BTreeSet<(u64, u64)>,
    verified_votes: BTreeMap<(u64, u64), BTreeMap<String, BlockTimeoutVoteFile>>,
    failed_aggregations: BTreeSet<(u64, u64, usize)>,
    shared_tx_ids: BTreeSet<String>,
    context: Option<HeightContext>,
}

struct LoopRuntime<'a> {
    config: &'a ValidatorLoopConfig,
    node_id: String,
    loop_dir: PathBuf,
    events: Arc<Mutex<Option<std::fs::File>>>,
    workers: PeerWorkers,
    inbox: Arc<ValidatorLoopInbox>,
    heartbeat_height: Arc<AtomicU64>,
    heartbeat_view: Arc<AtomicU64>,
    report: ValidatorLoopReport,
}

impl LoopRuntime<'_> {
    fn event(&self, event: &str, fields: serde_json::Value) {
        write_loop_event(&self.events, &self.node_id, event, fields);
    }

    fn timeout_ms(&self, view: u64) -> u64 {
        validator_loop_view_timeout_ms(
            self.config.view_timeout_ms,
            self.config.max_view_timeout_ms,
            view,
        )
    }

    fn sync_heartbeat_position(&self, height: u64, view: u64) {
        self.heartbeat_height.store(height, Ordering::Release);
        self.heartbeat_view.store(view, Ordering::Release);
    }
}

fn read_tip_height(data_dir: &Path) -> Result<u64, String> {
    if let Some((height, _)) = postfiat_node::read_transactional_tip_sidecar(data_dir) {
        return Ok(height);
    }
    NodeStore::new(data_dir)
        .read_chain_tip()
        .map(|tip| tip.height)
        .map_err(|error| format!("validator loop chain tip read failed: {error}"))
}

/// Reads the authoritative chain tip directly from storage and reconciles a
/// missing or stale `chain_tip_generation.v1` sidecar when transactional
/// storage is active. Used at non-polling boundaries (startup, post-round
/// proposal check, shutdown) so a crash between `commit_finalized_block` and
/// the sidecar write can never wedge `read_tip_height`.
fn read_tip_height_authoritative(data_dir: &Path) -> Result<u64, String> {
    if let Some(height) = postfiat_node::reconcile_transactional_tip_sidecar(data_dir)
        .map_err(|error| format!("validator loop sidecar reconcile failed: {error}"))?
    {
        return Ok(height);
    }
    NodeStore::new(data_dir)
        .read_chain_tip()
        .map(|tip| tip.height)
        .map_err(|error| format!("validator loop chain tip read failed: {error}"))
}

fn height_context(data_dir: &Path, height: u64) -> Result<HeightContext, String> {
    let (_, validators) = live_consensus_v2_context(data_dir)
        .map_err(|error| format!("validator loop consensus context failed: {error}"))?;
    let genesis = NodeStore::new(data_dir)
        .read_genesis()
        .map_err(|error| format!("validator loop genesis read failed: {error}"))?;
    let consensus_v2_active = consensus_v2_active_at(&genesis, height);
    let heartbeat_active = genesis
        .heartbeat_block_activation_height
        .is_some_and(|activation| height >= activation)
        && consensus_v2_active;
    Ok(HeightContext {
        validator_profile: genesis.validator_profile.is_some(),
        validator_ids: validators.validator_ids(),
        quorum: validators.quorum,
        consensus_v2_active,
        heartbeat_active,
    })
}

/// Removes timeout and round artifact directories older than the retention
/// window so disk usage stays bounded across long chains.
fn prune_old_loop_artifacts(loop_dir: &Path, current_height: u64) {
    let keep_from = current_height.saturating_sub(VALIDATOR_LOOP_ARTIFACT_RETENTION_HEIGHTS);
    if keep_from == 0 {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(loop_dir.join("timeouts")) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(height) = name
                .to_str()
                .and_then(|s| s.strip_prefix('h'))
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            if height < keep_from {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(loop_dir.join("rounds")) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(height) = name
                .to_str()
                .and_then(|s| s.split('-').next())
                .and_then(|s| s.strip_prefix('h'))
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            if height < keep_from {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Removes old vote-request artifacts under `<vote-dir>/requests/` whose
/// proposal height falls below the retention window, and stale staging
/// directories under `<vote-dir>/proposal-requests/`.
///
/// Serve workers write `.batch.json` before `.proposal.json`, so fresh
/// orphan files and unparseable `.proposal.json` files are left untouched.
fn prune_old_vote_request_artifacts(vote_dir: &Path, current_height: u64, profile: bool) {
    #[derive(serde::Deserialize)]
    struct ProposalHeightOnly {
        block_height: u64,
    }

    // Proposal staging directories are removed by their owner when the request
    // ends; this only sweeps what a killed process left behind.
    crate::transport_runtime::prune_stale_transport_proposal_request_dirs(
        vote_dir,
        crate::transport_runtime::STALE_TRANSPORT_PROPOSAL_REQUEST_DIR_AGE,
    );

    let keep_from = current_height.saturating_sub(VALIDATOR_LOOP_ARTIFACT_RETENTION_HEIGHTS);
    if keep_from == 0 {
        return;
    }
    let requests_dir = vote_dir.join("requests");
    let Ok(entries) = std::fs::read_dir(&requests_dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let remove_regular_file = |path: &Path| {
        if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()) {
            let _ = std::fs::remove_file(path);
        }
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if let Some(stem) = name.strip_suffix(".proposal.json") {
            if stem.is_empty() {
                continue;
            }
            let Ok(raw) = read_bounded_transport_text(
                &entry.path(),
                if profile {
                    postfiat_types::validator_profile::MAX_PROFILE_BLOCK_BYTES as u64
                } else {
                    MAX_VOTE_REQUEST_PROPOSAL_BYTES
                },
                "vote request proposal",
            ) else {
                continue;
            };
            let Ok(proposal) = serde_json::from_str::<ProposalHeightOnly>(&raw) else {
                continue;
            };
            if proposal.block_height < keep_from {
                let _ = std::fs::remove_file(entry.path());
                remove_regular_file(&requests_dir.join(format!("{stem}.batch.json")));
                remove_regular_file(&requests_dir.join(format!("{stem}.timeout-certificate.json")));
            }
        } else if let Some(stem) = name
            .strip_suffix(".batch.json")
            .or_else(|| name.strip_suffix(".timeout-certificate.json"))
        {
            if stem.is_empty() {
                continue;
            }
            if requests_dir.join(format!("{stem}.proposal.json")).exists() {
                continue;
            }
            let is_stale = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age >= STALE_VOTE_REQUEST_ORPHAN_AGE);
            if is_stale {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn run_heartbeat_refresher(
    data_dir: &Path,
    node_id: &str,
    height: &AtomicU64,
    view: &AtomicU64,
    stop: &AtomicBool,
    shutdown: &AtomicBool,
) {
    let pid = std::process::id();
    let refresh = Duration::from_millis(HEARTBEAT_FILE_REFRESH_MS);
    let step = Duration::from_millis(50);
    let mut last_write = Instant::now()
        .checked_sub(refresh)
        .unwrap_or_else(Instant::now);
    while !stop.load(Ordering::Acquire) && !shutdown.load(Ordering::Acquire) {
        if last_write.elapsed() >= refresh {
            last_write = Instant::now();
            write_heartbeat(
                data_dir,
                &ValidatorLoopHeartbeat {
                    schema: "postfiat-validator-loop-heartbeat-v1".to_string(),
                    node_id: node_id.to_string(),
                    pid,
                    unix_ms: unix_ms(),
                    height: height.load(Ordering::Acquire),
                    view: view.load(Ordering::Acquire),
                },
            );
        }
        thread::sleep(step);
    }
}

/// RAII guard that stops and joins the background heartbeat-refresh and
/// shared-entry admission threads, clears `heartbeat.json`, and unregisters
/// the inbox on both normal exit and panic unwind.
struct LoopLifecycleGuard<'scope> {
    data_dir: PathBuf,
    inbox: Arc<ValidatorLoopInbox>,
    heartbeat_stop: Arc<AtomicBool>,
    heartbeat_refresher: Option<thread::ScopedJoinHandle<'scope, ()>>,
    admission_stop: Arc<AtomicBool>,
    admission: Option<thread::ScopedJoinHandle<'scope, ()>>,
}

impl Drop for LoopLifecycleGuard<'_> {
    fn drop(&mut self) {
        self.heartbeat_stop.store(true, Ordering::Release);
        if let Some(handle) = self.heartbeat_refresher.take() {
            let _ = handle.join();
        }
        clear_heartbeat(&self.data_dir);
        unregister_inbox(&self.data_dir);
        self.admission_stop.store(true, Ordering::Release);
        self.inbox.shared_entries_ready.notify_all();
        if let Some(handle) = self.admission.take() {
            let _ = handle.join();
        }
    }
}

/// Signals shutdown whenever a scope exits normally, with an error, or on panic.
struct ShutdownOnExit<'a>(&'a AtomicBool);

impl Drop for ShutdownOnExit<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Runs until `shutdown` is set. Returns what it did.
pub(crate) fn run_validator_loop(
    config: ValidatorLoopConfig,
    shutdown: &AtomicBool,
) -> Result<ValidatorLoopReport, String> {
    let _shutdown_on_exit = ShutdownOnExit(shutdown);
    config.validate()?;
    let topology = read_topology_file(&config.topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: config.data_dir.clone(),
    })
    .map_err(|error| format!("validator loop status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    postfiat_node::reconcile_transactional_tip_sidecar(&config.data_dir)
        .map_err(|error| format!("validator loop sidecar reconcile failed: {error}"))?;
    // The list never keeps a validator from voting: a failed check leaves every entry.
    if let Err(error) = postfiat_node::reconcile_terminal_mempool_entries(&config.data_dir) {
        eprintln!("WARN mempool startup check failed, no entry removed: {error}");
    }
    let loop_dir = validator_loop_dir(&config.data_dir);
    std::fs::create_dir_all(loop_dir.join("rounds"))
        .map_err(|error| format!("validator loop directory create failed: {error}"))?;
    let events_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(loop_dir.join(VALIDATOR_LOOP_EVENTS_FILE))
        .ok();
    let events = Arc::new(Mutex::new(events_file));
    let peers = active_transport_targets(
        &config.data_dir,
        &topology,
        &local_status,
        local_status.block_height.saturating_add(1),
        "validator loop",
    )?;
    // The send-path settings are resolved once, here, and the sending code
    // does not read them from the environment again. One setting is still
    // read later: opening a session reads the hello setting each time
    // (`HelloMode::from_env`), as it does for the rounds.
    let send_path_settings = send_path::SendPathSettings::from_env(&topology.chain_id);
    send_path_settings.announce();
    if let Some(setting) = send_path_settings.session_setting() {
        crate::transport_runtime::check_tx_share_session_fits_chain(
            &setting,
            &config.data_dir,
            &topology,
            &local_status.node_id,
        )?;
    }
    let inbox = register_inbox(
        &config.data_dir,
        config.heartbeat_interval_ms,
        local_status.block_height,
    )?;
    let _ = inbox.send_path.set(send_path_settings);
    let _ = inbox
        .events
        .set((Arc::clone(&events), local_status.node_id.clone()));
    let heartbeat_height = Arc::new(AtomicU64::new(local_status.block_height.saturating_add(1)));
    let heartbeat_view = Arc::new(AtomicU64::new(0));
    write_heartbeat(
        &config.data_dir,
        &ValidatorLoopHeartbeat {
            schema: "postfiat-validator-loop-heartbeat-v1".to_string(),
            node_id: local_status.node_id.clone(),
            pid: std::process::id(),
            unix_ms: unix_ms(),
            height: heartbeat_height.load(Ordering::Acquire),
            view: 0,
        },
    );
    // The large loopback test admits transactions locally and has no
    // FastPay policy or RPC server. Retain the transport and catch-up
    // threads, with no dedicated idle workers in that fixture.
    let background = !(cfg!(test) && config.data_dir.join("compact-loopback").is_file());
    thread::scope(|scope| {
        if background {
            scope.spawn(|| {
                crate::transport_runtime::fastpay_pull::run(
                    &config.data_dir,
                    &topology,
                    &local_status.node_id,
                    shutdown,
                );
            });
            // A node may go many heights without proposing. Keep delivery
            // maintenance off the vote and heartbeat threads, including startup.
            scope.spawn(|| {
                while !shutdown.load(Ordering::Acquire) {
                    let more = read_tip_height(&config.data_dir)
                        .and_then(|height| {
                            drain_certified_send_pass(
                                &config.data_dir,
                                &config.topology_file,
                                height,
                            )
                        })
                        .unwrap_or_else(|error| {
                            eprintln!("WARN certified send maintenance failed: {error}");
                            false
                        });
                    for _ in 0..if more { 1 } else { 100 } {
                        if shutdown.load(Ordering::Acquire) {
                            return;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                }
            });
        }
        let admission_stop = Arc::new(AtomicBool::new(false));
        let admission = background.then(|| {
            let inbox = Arc::clone(&inbox);
            let stop = Arc::clone(&admission_stop);
            let data_dir = config.data_dir.clone();
            scope.spawn(move || run_shared_entry_admission(&data_dir, &inbox, &stop))
        });
        let heartbeat_stop = Arc::new(AtomicBool::new(false));
        let heartbeat_refresher = background.then(|| {
            let data_dir = config.data_dir.clone();
            let node_id = local_status.node_id.clone();
            let height = Arc::clone(&heartbeat_height);
            let view = Arc::clone(&heartbeat_view);
            let stop = Arc::clone(&heartbeat_stop);
            scope.spawn(move || {
                run_heartbeat_refresher(&data_dir, &node_id, &height, &view, &stop, shutdown);
            })
        });
        let lifecycle = LoopLifecycleGuard {
            data_dir: config.data_dir.clone(),
            inbox: Arc::clone(&inbox),
            heartbeat_stop,
            heartbeat_refresher,
            admission_stop,
            admission,
        };
        let workers = PeerWorkers::start(
            &config.data_dir,
            &topology,
            &local_status.node_id,
            &peers,
            config.round_timeout_ms,
            Arc::clone(&events),
            send_path_settings,
        );
        let mut runtime = LoopRuntime {
            config: &config,
            node_id: local_status.node_id.clone(),
            loop_dir,
            events,
            workers,
            inbox,
            heartbeat_height,
            heartbeat_view,
            report: ValidatorLoopReport {
                node_id: local_status.node_id.clone(),
                ..ValidatorLoopReport::default()
            },
        };
        runtime.event(
            "started",
            serde_json::json!({
                "height": local_status.block_height,
                "heartbeat_ms": config.heartbeat_interval_ms,
                "view_timeout_ms": config.view_timeout_ms,
                "max_view_timeout_ms": config.max_view_timeout_ms,
                "max_block_transactions": config.max_block_transactions,
                "max_block_bytes": config.max_block_bytes,
            }),
        );
        if send_path_settings.tx_share_session || send_path_settings.tx_share_accept {
            runtime.event(
                "send_path_settings",
                serde_json::json!({
                    "tx_share": if send_path_settings.tx_share_session { "session" } else { "signed" },
                    "tx_share_accept": send_path_settings.tx_share_accept,
                }),
            );
        }
        // After a kill between commit and dispatch the mempool may already
        // be empty. Resume owed sends even if this node has no next proposal.
        // A zero wait starts the existing workers without waiting for quorum.
        // Only the normal proposal gate decides whether a proposal may start.
        if let Err(error) =
            certified_delivery_quorum_check(&config.data_dir, &config.topology_file, 0)
        {
            runtime.event(
                "delivery_recovery_error",
                serde_json::json!({ "error": error }),
            );
        }
        let now = Instant::now();
        let mut state = LoopState {
            height: 0,
            view: 0,
            consecutive_failures: 0,
            timeout_certificate: None,
            view_entered: now,
            expected_since: None,
            last_block_at: now,
            proposed: BTreeSet::new(),
            timeout_sent_at: BTreeMap::new(),
            leader_reshared: BTreeSet::new(),
            timer_extended: BTreeSet::new(),
            verified_votes: BTreeMap::new(),
            failed_aggregations: BTreeSet::new(),
            shared_tx_ids: BTreeSet::new(),
            context: None,
        };
        let poll = Duration::from_millis(config.poll_ms);
        #[cfg(target_os = "linux")]
        let mut wake = if fast_forward_enabled() {
            FileWake::replacement(&config.data_dir, postfiat_storage::MEMPOOL_FILE)
                .map_err(|error| {
                    runtime.event(
                        "mempool_watch_failed",
                        serde_json::json!({"error": error.to_string()}),
                    );
                })
                .ok()
        } else {
            None
        };
        let mut result = Ok(());
        while !shutdown.load(Ordering::Acquire) {
            if let Err(error) = loop_tick(&mut runtime, &mut state) {
                runtime.event("tick_error", serde_json::json!({ "error": error }));
            }
            runtime.sync_heartbeat_position(state.height, state.view);
            #[cfg(target_os = "linux")]
            if let Some(watch) = &mut wake {
                match watch.wait(poll) {
                    Ok(()) => continue,
                    Err(error) => {
                        runtime.event(
                            "mempool_watch_failed",
                            serde_json::json!({"error": error.to_string()}),
                        );
                        wake = None;
                    }
                }
            }
            thread::sleep(poll);
        }
        drop(lifecycle);
        runtime.report.final_height = match read_tip_height_authoritative(&config.data_dir) {
            Ok(height) => height,
            Err(error) => {
                result = Err(error);
                0
            }
        };
        runtime.event(
            "stopped",
            serde_json::to_value(&runtime.report).unwrap_or_default(),
        );
        let LoopRuntime {
            workers, report, ..
        } = runtime;
        workers.stop();
        result.map(|()| report)
    })
}

fn enter_height(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    height: u64,
) -> Result<(), String> {
    let previous = state.height;
    state.height = height;
    state.view = 0;
    state.consecutive_failures = 0;
    state.timeout_certificate = None;
    state.view_entered = Instant::now();
    state.expected_since = None;
    if previous != 0 {
        state.last_block_at = Instant::now();
    }
    runtime.sync_heartbeat_position(height, 0);
    note_tip_height_observed(&runtime.config.data_dir, height.saturating_sub(1));
    state.proposed.retain(|(h, _)| *h >= height);
    state.timeout_sent_at.retain(|(h, _), _| *h >= height);
    state.leader_reshared.retain(|(h, _)| *h >= height);
    state.timer_extended.retain(|(h, _)| *h >= height);
    state.verified_votes.retain(|(h, _), _| *h >= height);
    state.failed_aggregations.retain(|(h, _, _)| *h >= height);
    let context = height_context(&runtime.config.data_dir, height)?;
    let profile = context.validator_profile;
    state.context = Some(context);
    prune_old_loop_artifacts(&runtime.loop_dir, height);
    prune_old_vote_request_artifacts(&runtime.config.vote_dir, height, profile);
    let pruned = postfiat_node::prune_unexecutable_mempool_entries(&runtime.config.data_dir)
        .map_err(|error| format!("validator loop mempool prune failed: {error}"))?;
    runtime.event(
        "height",
        serde_json::json!({ "height": height, "pruned_unexecutable_entries": pruned }),
    );
    adopt_saved_timeout_certificates(runtime, state);
    Ok(())
}

/// Moves a validator that starts in the middle of a height to the view its
/// saved timeout certificates prove. A restart begins every height at view 0,
/// but the signer keeps its round floor on disk and refuses anything below
/// it: when all validators restart after the same view changes, none can sign
/// at view 0 and none holds a certificate in memory to move the others. The
/// certificates this loop formed or received are on disk under
/// `timeouts/h<height>/v<view>/`; each is verified again before it is used,
/// and `adopt_certificate` sends it to every peer.
fn adopt_saved_timeout_certificates(runtime: &mut LoopRuntime<'_>, state: &mut LoopState) {
    let dir = runtime
        .loop_dir
        .join("timeouts")
        .join(format!("h{}", state.height));
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut saved = Vec::new();
    for entry in entries.flatten() {
        let Some(view) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix('v'))
            .and_then(|view| view.parse::<u64>().ok())
        else {
            continue;
        };
        for name in ["certificate.json", "received-certificate.json"] {
            let path = entry.path().join(name);
            if path.is_file() {
                saved.push((view, path));
            }
        }
    }
    saved.sort();
    // Highest view first: one verified certificate is enough, and a lower one
    // is tried only when a higher file is unreadable or does not verify.
    for (view, path) in saved.into_iter().rev() {
        if view < state.view {
            break;
        }
        let certificate = std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                serde_json::from_slice::<BlockTimeoutCertificateFile>(&bytes)
                    .map_err(|error| error.to_string())
            })
            .and_then(|certificate| {
                if certificate.block_height != state.height || certificate.view != view {
                    return Err("certificate is for another height or view".to_owned());
                }
                postfiat_node::verify_block_timeout_certificate(
                    &runtime.config.data_dir,
                    &certificate,
                )
                .map_err(|error| error.to_string())?;
                Ok(certificate)
            });
        match certificate {
            Ok(certificate) => {
                adopt_certificate(runtime, state, certificate, path, "saved");
                return;
            }
            Err(error) => runtime.event(
                "saved_certificate_refused",
                serde_json::json!({ "height": state.height, "view": view, "error": error }),
            ),
        }
    }
}

fn loop_tick(runtime: &mut LoopRuntime<'_>, state: &mut LoopState) -> Result<(), String> {
    let next_height = read_tip_height(&runtime.config.data_dir)?.saturating_add(1);
    let height_changed = next_height != state.height || state.context.is_none();
    if height_changed {
        enter_height(runtime, state, next_height)?;
    }

    // 1. Push transactions this validator admitted (RPC or local) to every peer,
    // and on a height change refresh carryover pending entries to the new height's
    // view-0 leader so entries missed at an earlier height still reach the next proposer.
    let mempool = NodeStore::new(&runtime.config.data_dir)
        .read_mempool()
        .map_err(|error| format!("validator loop mempool read failed: {error}"))?;
    let ids = mempool_tx_ids(&mempool);
    let received = runtime
        .inbox
        .received_tx_ids
        .lock()
        .map(|mut received| received.take_all())
        .unwrap_or_default();
    state.shared_tx_ids.extend(received);
    let fresh = filter_mempool(&mempool, |tx_id| !state.shared_tx_ids.contains(tx_id));
    let fresh_ids = mempool_tx_ids(&fresh).into_iter().collect::<BTreeSet<_>>();
    if height_changed && !mempool.is_empty() {
        if let Some(context) = state.context.as_ref() {
            let leader =
                postfiat_ordering_fast::leader_for_view(&context.validator_ids, state.height, 0)
                    .map_err(|error| format!("validator loop leader selection failed: {error}"))?;
            if leader != runtime.node_id {
                let carryover = filter_mempool(&mempool, |tx_id| !fresh_ids.contains(tx_id));
                if !carryover.is_empty() && !runtime.workers.tx_share_off {
                    runtime.workers.share(&leader, &carryover);
                    runtime.event(
                        "leader_tx_refreshed",
                        serde_json::json!({
                            "height": state.height,
                            "leader": leader,
                            "entries": carryover.len(),
                        }),
                    );
                }
            }
        }
    }
    if !fresh.is_empty() && !runtime.workers.tx_share_off {
        if fast_forward_enabled() {
            let context = state
                .context
                .as_ref()
                .ok_or("missing validator loop context")?;
            let leader = postfiat_ordering_fast::leader_for_view(
                &context.validator_ids,
                state.height,
                state.view,
            )
            .map_err(|error| format!("validator loop leader selection failed: {error}"))?;
            // One enqueue per peer on its normal bounded FIFO. The leader
            // does not wait for serialization of all the other peers' chunks.
            if leader != runtime.node_id {
                runtime.workers.share(&leader, &fresh);
            }
            for peer in runtime
                .workers
                .senders
                .keys()
                .filter(|peer| **peer != leader)
            {
                runtime.workers.share(peer, &fresh);
            }
        } else {
            runtime.workers.share_all(&fresh);
        }
        runtime.event(
            "tx_shared",
            serde_json::json!({ "height": state.height, "entries": fresh.len() }),
        );
    }
    let live_ids = ids.iter().cloned().collect::<BTreeSet<_>>();
    state.shared_tx_ids = live_ids;

    // 2. Timeout votes and certificates from peers.
    absorb_inbox(runtime, state)?;
    try_form_timeout_certificate(runtime, state, &mempool)?;

    // 3. Propose when it is this validator's turn and a block is expected.
    let context = state
        .context
        .as_ref()
        .ok_or_else(|| "validator loop height context missing".to_string())?;
    let pending = !mempool.is_empty();
    let heartbeat_due = context.heartbeat_active
        && state.last_block_at.elapsed()
            >= Duration::from_millis(runtime.config.heartbeat_interval_ms);
    let has_required_reproposal = state
        .timeout_certificate
        .as_ref()
        .and_then(|(certificate, _)| certificate.consensus_v2_certificate.as_ref())
        .is_some_and(|tc| tc.high_qc.is_some());
    let round = (state.height, state.view);
    if context.consensus_v2_active
        && !has_required_reproposal
        && !state.timeout_sent_at.contains_key(&round)
    {
        let refused = runtime
            .inbox
            .omitted_payment
            .lock()
            .is_ok_and(|last| *last == Some(round));
        let reports = state.verified_votes.get(&round).map_or(0, BTreeMap::len);
        let relay = blocking_timeouts(context.validator_ids.len(), context.quorum, reports)
            && early_timeout_relay(
                state.expected_since.map(|since| since.elapsed()),
                state.timer_extended.contains(&round),
                runtime.timeout_ms(state.view),
            );
        if acceleration_ready(state.view, state.view_entered.elapsed())
            && (relay || (refused && !prepared_in_round(&runtime.config.data_dir, round)))
        {
            send_timeout_vote(runtime, state)?;
            return Ok(());
        }
    }
    let block_expected = has_required_reproposal || pending || heartbeat_due;
    if !block_expected {
        state.expected_since = None;
        return Ok(());
    }
    let consensus_v2_active = context.consensus_v2_active;
    let leader =
        postfiat_ordering_fast::leader_for_view(&context.validator_ids, state.height, state.view)
            .map_err(|error| format!("validator loop leader selection failed: {error}"))?;
    let expected_since = *state.expected_since.get_or_insert_with(Instant::now);
    if leader == runtime.node_id
        && !state.proposed.contains(&round)
        && !postfiat_node::crash_proposal_held(state.height, state.view)
    {
        if propose(runtime, state, heartbeat_due)? {
            state.proposed.insert(round);
        }
        return Ok(());
    }

    // 4. View timer. Only consensus v2 has views to move to.
    if !consensus_v2_active {
        return Ok(());
    }
    let timeout = Duration::from_millis(runtime.timeout_ms(state.view));
    let waited = expected_since.elapsed();
    if waited >= timeout
        && !state.timeout_sent_at.contains_key(&round)
        && !state.timer_extended.contains(&round)
        && prepared_in_round(&runtime.config.data_dir, round)
    {
        // This validator already voted for this view's proposal, so its
        // proposer is alive and the round is under way. Give it one more
        // full timeout before voting to leave the view: a view change while
        // its commit is still being delivered would re-commit the same block
        // at the next view under a different header.
        state.timer_extended.insert(round);
        state.expected_since = Some(Instant::now());
        runtime.event(
            "timer_extended",
            serde_json::json!({
                "height": state.height,
                "view": state.view,
                "waited_ms": waited.as_millis() as u64,
            }),
        );
        return Ok(());
    }
    if waited >= timeout {
        let resend_due = state
            .timeout_sent_at
            .get(&round)
            .is_none_or(|sent| sent.elapsed() >= timeout);
        if resend_due {
            send_timeout_vote(runtime, state)?;
            runtime.workers.share_all(&mempool);
        }
    } else if pending
        && leader != runtime.node_id
        && waited >= timeout / 2
        && state.leader_reshared.insert(round)
    {
        // The proposer may have refused a transaction it saw out of order.
        runtime.workers.share(&leader, &mempool);
    }
    Ok(())
}

/// Whether this validator's durable safety record shows a prepare vote at
/// exactly `round` (the proposal of that view reached it).
fn prepared_in_round(data_dir: &Path, (height, view): (u64, u64)) -> bool {
    let Ok((domain, _)) = live_consensus_v2_context(data_dir) else {
        return false;
    };
    postfiat_node::read_consensus_v2_safety_state(data_dir, &domain, height)
        .ok()
        .and_then(|state| state.highest_prepare_round)
        .is_some_and(|prepared| prepared.height == height && prepared.view == view)
}

fn drain_peer_queues<T>(queues: &mut BTreeMap<String, VecDeque<T>>) -> Vec<T> {
    let mut drained = Vec::new();
    let mut had_any = true;
    while had_any {
        had_any = false;
        for queue in queues.values_mut() {
            if let Some(item) = queue.pop_front() {
                drained.push(item);
                had_any = true;
            }
        }
    }
    queues.clear();
    drained
}

/// Inserts a verified timeout vote into `verified_votes`, respecting the view
/// lookahead cap and evicting the farthest-future held view when a nearer view
/// arrives at capacity.
fn insert_verified_timeout_vote_bounded(
    verified_votes: &mut BTreeMap<(u64, u64), BTreeMap<String, BlockTimeoutVoteFile>>,
    vote: BlockTimeoutVoteFile,
) -> bool {
    let key = (vote.block_height, vote.view);
    if !verified_votes.contains_key(&key) && verified_votes.len() >= MAX_TIMEOUT_VIEWS_HELD {
        let Some(highest_key) = verified_votes.keys().next_back().copied() else {
            return false;
        };
        if key >= highest_key {
            return false;
        }
        verified_votes.remove(&highest_key);
    }
    verified_votes
        .entry(key)
        .or_default()
        .insert(vote.vote.validator.clone(), vote);
    true
}

fn absorb_inbox(runtime: &mut LoopRuntime<'_>, state: &mut LoopState) -> Result<(), String> {
    let certificates = runtime
        .inbox
        .certificates
        .lock()
        .map(|mut held| drain_peer_queues(&mut held))
        .unwrap_or_default();
    for certificate in certificates {
        if certificate.block_height != state.height || certificate.view < state.view {
            continue;
        }
        // Verify in memory before touching disk so an unverified certificate
        // never creates directories or files.
        match postfiat_node::verify_block_timeout_certificate(
            &runtime.config.data_dir,
            &certificate,
        ) {
            Ok(()) => {
                let dir = runtime
                    .loop_dir
                    .join("timeouts")
                    .join(format!("h{}", certificate.block_height))
                    .join(format!("v{}", certificate.view));
                std::fs::create_dir_all(&dir)
                    .map_err(|error| format!("validator loop timeout directory failed: {error}"))?;
                let path = dir.join("received-certificate.json");
                let json = serde_json::to_vec_pretty(&certificate).map_err(|error| {
                    format!("validator loop certificate serialization failed: {error}")
                })?;
                if postfiat_node::crash_received(
                    &runtime.config.data_dir,
                    certificate.block_height,
                    certificate.view,
                    &path,
                    &json,
                )
                .map_err(|error| {
                    format!("validator loop certificate split write failed: {error}")
                })? {
                    continue;
                }
                std::fs::write(&path, json)
                    .map_err(|error| format!("validator loop certificate write failed: {error}"))?;
                adopt_certificate(runtime, state, certificate, path, "received");
            }
            Err(error) => runtime.event(
                "certificate_refused",
                serde_json::json!({
                    "height": certificate.block_height,
                    "view": certificate.view,
                    "error": error.to_string(),
                }),
            ),
        }
    }
    let votes = runtime
        .inbox
        .timeout_votes
        .lock()
        .map(|mut held| drain_peer_queues(&mut held))
        .unwrap_or_default();
    for vote in votes {
        if vote.block_height != state.height
            || vote.view < state.view
            || vote.view > state.view.saturating_add(MAX_TIMEOUT_VIEW_LOOKAHEAD)
        {
            continue;
        }
        let key = (vote.block_height, vote.view);
        if state
            .verified_votes
            .get(&key)
            .is_some_and(|votes| votes.contains_key(&vote.vote.validator))
        {
            continue;
        }
        if state.verified_votes.len() >= MAX_TIMEOUT_VIEWS_HELD
            && !state.verified_votes.contains_key(&key)
            && state
                .verified_votes
                .keys()
                .next_back()
                .copied()
                .is_none_or(|highest| key >= highest)
        {
            continue;
        }
        match postfiat_node::verify_block_timeout_vote_file(&runtime.config.data_dir, &vote) {
            Ok(()) => {
                insert_verified_timeout_vote_bounded(&mut state.verified_votes, vote);
            }
            Err(error) => runtime.event(
                "timeout_vote_refused",
                serde_json::json!({
                    "height": vote.block_height,
                    "view": vote.view,
                    "from": vote.vote.validator,
                    "error": error.to_string(),
                }),
            ),
        }
    }
    Ok(())
}

fn try_form_timeout_certificate(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    mempool: &postfiat_types::MempoolState,
) -> Result<(), String> {
    let Some(quorum) = state.context.as_ref().map(|context| context.quorum) else {
        return Ok(());
    };
    // Highest view first: one certificate is enough to move past all below.
    let candidates = state
        .verified_votes
        .iter()
        .filter(|((height, view), votes)| {
            *height == state.height && *view >= state.view && votes.len() >= quorum
        })
        .map(|(key, votes)| (*key, votes.values().cloned().collect::<Vec<_>>()))
        .rev()
        .collect::<Vec<_>>();
    for ((height, view), votes) in candidates {
        if state
            .failed_aggregations
            .contains(&(height, view, votes.len()))
        {
            continue;
        }
        let dir = runtime
            .loop_dir
            .join("timeouts")
            .join(format!("h{height}"))
            .join(format!("v{view}"));
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("validator loop timeout directory failed: {error}"))?;
        let mut vote_files = Vec::with_capacity(votes.len());
        for vote in &votes {
            let path = dir.join(format!(
                "vote-{}.json",
                transport_artifact_component(&vote.vote.validator)
            ));
            let json = serde_json::to_vec_pretty(vote)
                .map_err(|error| format!("validator loop vote serialization failed: {error}"))?;
            std::fs::write(&path, json)
                .map_err(|error| format!("validator loop vote write failed: {error}"))?;
            vote_files.push(path);
        }
        let certificate_file = dir.join("certificate.json");
        match aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
            data_dir: runtime.config.data_dir.clone(),
            verify_block_log: false,
            block_height: height,
            view,
            vote_files,
            certificate_file: certificate_file.clone(),
        }) {
            Ok(certificate) => {
                postfiat_node::crash_cut("C4c", &runtime.config.data_dir, Some(height), Some(view));
                postfiat_node::crash_cut(
                    "C4c-all",
                    &runtime.config.data_dir,
                    Some(height),
                    Some(view),
                );
                runtime.report.timeout_certificates_formed += 1;
                adopt_certificate(runtime, state, certificate, certificate_file, "formed");
                // The new proposer may have refused something out of order.
                if let Some(context) = state.context.as_ref() {
                    if let Ok(leader) = postfiat_ordering_fast::leader_for_view(
                        &context.validator_ids,
                        state.height,
                        state.view,
                    ) {
                        if leader != runtime.node_id {
                            runtime.workers.share(&leader, mempool);
                        }
                    }
                }
                return Ok(());
            }
            Err(error) => {
                state
                    .failed_aggregations
                    .insert((height, view, votes.len()));
                runtime.event(
                    "certificate_aggregation_failed",
                    serde_json::json!({
                        "height": height,
                        "view": view,
                        "votes": votes.len(),
                        "error": error.to_string(),
                    }),
                );
            }
        }
    }
    Ok(())
}

fn adopt_certificate(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    certificate: BlockTimeoutCertificateFile,
    path: PathBuf,
    how: &str,
) {
    if certificate.block_height != state.height || certificate.view < state.view {
        return;
    }
    let next_view = certificate.view.saturating_add(1);
    let high_qc = certificate
        .consensus_v2_certificate
        .as_ref()
        .and_then(|tc| tc.high_qc.as_ref())
        .map(|qc| qc.block.block_id.clone());
    runtime.report.view_changes += 1;
    runtime.event(
        "view_change",
        serde_json::json!({
            "height": state.height,
            "from_view": state.view,
            "to_view": next_view,
            "certificate": how,
            "certificate_votes": certificate.certificate.votes.len(),
            "high_qc_block": high_qc,
        }),
    );
    // Tell every peer, so a validator that missed some votes moves too.
    runtime
        .workers
        .broadcast_timeout(&ValidatorLoopTimeoutBody {
            votes: Vec::new(),
            certificate: Some(certificate.clone()),
        });
    state.view = next_view;
    state
        .verified_votes
        .retain(|(h, v), _| *h > state.height || (*h == state.height && *v >= next_view));
    state
        .failed_aggregations
        .retain(|(h, v, _)| *h > state.height || (*h == state.height && *v >= next_view));
    runtime.sync_heartbeat_position(state.height, next_view);
    state.timeout_certificate = Some((certificate, path));
    state.view_entered = Instant::now();
    state.expected_since = Some(state.view_entered);
    postfiat_node::crash_cut(
        "C3b",
        &runtime.config.data_dir,
        Some(state.height),
        Some(next_view),
    );
}

fn send_timeout_vote(runtime: &mut LoopRuntime<'_>, state: &mut LoopState) -> Result<(), String> {
    let round = (state.height, state.view);
    let dir = runtime
        .loop_dir
        .join("timeouts")
        .join(format!("h{}", state.height))
        .join(format!("v{}", state.view));
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("validator loop timeout directory failed: {error}"))?;
    let first = !state.timeout_sent_at.contains_key(&round);
    state.timeout_sent_at.insert(round, Instant::now());
    // Durable and idempotent per (height, view): asking again returns the
    // vote already signed.
    let vote = match create_block_timeout_vote(BlockTimeoutVoteOptions {
        data_dir: runtime.config.data_dir.clone(),
        verify_block_log: false,
        key_file: runtime.config.key_file.clone(),
        validator_id: Some(runtime.node_id.clone()),
        block_height: state.height,
        view: state.view,
        high_qc_id: RPC_FINALITY_TIMEOUT_HIGH_QC_COMPAT.to_string(),
        vote_file: dir.join(format!(
            "own-{}.json",
            transport_artifact_component(&runtime.node_id)
        )),
    }) {
        Ok(vote) => vote,
        Err(error) => {
            let error_text = error.to_string();
            runtime.event(
                "timeout_vote_failed",
                serde_json::json!({
                    "height": state.height,
                    "view": state.view,
                    "error": error_text,
                }),
            );
            // If the local tip moved ahead of a stale `chain_tip_generation.v1`
            // sidecar (e.g., after a crash between commit and sidecar write),
            // reconcile the sidecar immediately so the next tick advances height.
            if error_text.contains("storage_vote_blocked_ambiguous_local_state") {
                if let Err(reconcile_error) =
                    read_tip_height_authoritative(&runtime.config.data_dir)
                {
                    runtime.event(
                        "sidecar_reconcile_failed",
                        serde_json::json!({
                            "height": state.height,
                            "view": state.view,
                            "error": reconcile_error,
                        }),
                    );
                }
            }
            return Ok(());
        }
    };
    if first {
        runtime.report.timeout_votes_signed += 1;
    } else if let Some(ctx) = state.context.as_ref() {
        let reports = state.verified_votes.get(&round).map_or(0, BTreeMap::len);
        if reports < ctx.quorum {
            runtime.event("block_quorum_unavailable",serde_json::json!({
                "height":state.height,"view":state.view,"timeout_reports":reports,"required":ctx.quorum,
                "block_protocol":"consensus_v2","cobalt_can_finalize":false,
                "action":"continue view recovery; if quorum permanently lost, require offline governance and a new chain domain"
            }));
        }
    }
    runtime.event(
        if first {
            "timeout_vote"
        } else {
            "timeout_vote_resent"
        },
        serde_json::json!({
            "height": state.height,
            "view": state.view,
            "waited_ms": state.expected_since.map(|since| since.elapsed().as_millis() as u64),
            "view_timeout_ms": runtime.timeout_ms(state.view),
        }),
    );
    state
        .verified_votes
        .entry(round)
        .or_default()
        .insert(runtime.node_id.clone(), vote.clone());
    postfiat_node::crash_cut(
        "C4a",
        &runtime.config.data_dir,
        Some(state.height),
        Some(state.view),
    );
    runtime
        .workers
        .broadcast_timeout(&ValidatorLoopTimeoutBody {
            votes: vec![vote],
            certificate: state
                .timeout_certificate
                .as_ref()
                .map(|(certificate, _)| certificate.clone()),
        });
    Ok(())
}

/// The batch whose block a timeout certificate's prepare QC fixes for this
/// height: from this validator's own earlier proposal, or from a vote request
/// it answered (the transport service keeps those batches).
fn find_reproposal_batch(
    runtime: &LoopRuntime<'_>,
    height: u64,
    payload_hash: &str,
) -> Option<(PathBuf, String)> {
    let mut candidates = Vec::new();
    if let Ok(entries) = std::fs::read_dir(runtime.loop_dir.join("rounds")) {
        for entry in entries.flatten() {
            let dir = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&format!("h{height}-")) {
                candidates.push((
                    dir.join("round").join("block-proposal.json"),
                    dir.join("batch.json"),
                ));
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(runtime.config.vote_dir.join("requests")) {
        let mut proposals = entries
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".proposal.json")
            })
            .filter_map(|entry| {
                let modified = entry.metadata().and_then(|meta| meta.modified()).ok()?;
                Some((modified, entry.path()))
            })
            .collect::<Vec<_>>();
        proposals.sort_by_key(|proposal| std::cmp::Reverse(proposal.0));
        for (_, proposal) in proposals
            .into_iter()
            .take(MAX_REPROPOSAL_REQUEST_FILES_SCANNED)
        {
            let name = proposal.file_name()?.to_string_lossy().to_string();
            let stem = name.strip_suffix(".proposal.json")?.to_string();
            candidates.push((
                proposal.clone(),
                proposal.with_file_name(format!("{stem}.batch.json")),
            ));
        }
    }
    candidates
        .into_iter()
        .find_map(|(proposal_file, batch_file)| {
            let dir = &runtime.config.data_dir;
            let limit = transport_frame_limit(dir);
            let raw = read_bounded_transport_text(&proposal_file, limit, "saved proposal").ok()?;
            let proposal: BlockProposalFile = serde_json::from_str(&raw).ok()?;
            // Skip unrelated requests before reading the batch. A damaged local
            // copy must not prevent recovery from the certified voters.
            if proposal.block_height != height
                || postfiat_node::proposal_payload_commitment(dir, &proposal).ok()? != payload_hash
            {
                return None;
            }
            let batch = read_bounded_transport_text(&batch_file, limit, "saved batch").ok()?;
            let item = batch_pull::Retained { proposal, batch };
            batch_pull::check(dir, height, payload_hash, &item).ok()?;
            Some((batch_file, item.proposal.batch_kind))
        })
}

/// Writes the empty heartbeat batch for `height`. Returns false when the
/// chain has not activated heartbeat blocks at that height: an empty batch
/// without one would repeat a batch id and be refused.
fn write_heartbeat_batch(data_dir: &Path, height: u64, batch_file: &Path) -> Result<bool, String> {
    let genesis = NodeStore::new(data_dir)
        .read_genesis()
        .map_err(|error| format!("validator loop genesis read failed: {error}"))?;
    let active = genesis
        .heartbeat_block_activation_height
        .is_some_and(|activation| height >= activation)
        && consensus_v2_active_at(&genesis, height);
    if !active {
        return Ok(false);
    }
    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: postfiat_execution::genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        root_accounts: genesis.root_account_hash.is_some(),
        account_verification_units: genesis.account_verification_units,
        fastpay_compact_filings: genesis.root_account_hash.is_some()
            && genesis.fastpay_compact_recovery_activation_height.is_some(),
    };
    let batch = postfiat_mempool_dag::build_heartbeat_batch(&domain, height)
        .map_err(|error| format!("validator loop heartbeat batch failed: {error}"))?
        .batch;
    let json = serde_json::to_vec_pretty(&batch)
        .map_err(|error| format!("validator loop heartbeat batch serialization failed: {error}"))?;
    std::fs::write(batch_file, json)
        .map_err(|error| format!("validator loop heartbeat batch write failed: {error}"))?;
    Ok(true)
}

/// Runs one certified round as proposer for (state.height, state.view).
/// Returns whether a proposal was attempted (the view is then spent).
fn propose(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    heartbeat_due: bool,
) -> Result<bool, String> {
    let height = state.height;
    let view = state.view;
    let round_dir = runtime
        .loop_dir
        .join("rounds")
        .join(format!("h{height}-v{view}-{}", unix_ms()));
    std::fs::create_dir_all(&round_dir)
        .map_err(|error| format!("validator loop round directory failed: {error}"))?;
    let batch_file = round_dir.join("batch.json");
    let required_payload = state
        .timeout_certificate
        .as_ref()
        .and_then(|(certificate, _)| certificate.consensus_v2_certificate.as_ref())
        .and_then(|certificate| certificate.high_qc.as_ref())
        .map(|qc| qc.block.payload_hash.clone());
    let (batch_kind, transaction_count, kind) = if let Some(payload_hash) = required_payload {
        // The certificate's prepare QC fixes the block of this view.
        match find_reproposal_batch(runtime, height, &payload_hash).or_else(|| {
            let (tc, _) = state.timeout_certificate.as_ref()?;
            batch_pull::recover(runtime, tc, &round_dir)
        }) {
            Some((source, batch_kind)) => {
                std::fs::copy(&source, &batch_file)
                    .map_err(|error| format!("validator loop re-proposal copy failed: {error}"))?;
                (batch_kind, None, "reproposal")
            }
            None => {
                runtime.event(
                    "reproposal_batch_missing",
                    serde_json::json!({ "height": height, "view": view, "payload_hash": payload_hash }),
                );
                return Ok(true);
            }
        }
    } else {
        let (effective_max_transactions, effective_max_bytes) = effective_batch_limits(
            runtime.config.max_block_transactions,
            runtime.config.max_block_bytes,
            view,
            state.consecutive_failures,
        );
        match postfiat_node::create_mempool_batch_for_round(
            MempoolBatchOptions {
                data_dir: runtime.config.data_dir.clone(),
                batch_file: batch_file.clone(),
                max_transactions: effective_max_transactions,
            },
            Some(effective_max_bytes),
            view == 0 && state.consecutive_failures == 0,
        ) {
            Ok(batch) => (
                "transparent".to_string(),
                Some(batch.transaction_count()),
                "transactions",
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !heartbeat_due {
                    // Everything pending was already final or invalid.
                    return Ok(false);
                }
                if !write_heartbeat_batch(&runtime.config.data_dir, height, &batch_file)? {
                    runtime.event(
                        "heartbeat_not_active",
                        serde_json::json!({ "height": height, "view": view }),
                    );
                    return Ok(true);
                }
                ("transparent".to_string(), Some(0), "heartbeat")
            }
            Err(error) => {
                runtime.event(
                    "batch_failed",
                    serde_json::json!({ "height": height, "view": view, "error": error.to_string() }),
                );
                return Ok(true);
            }
        }
    };
    let (scaled_round_timeout_ms, scaled_vote_phase_deadline_ms) = scaled_round_deadlines_ms(
        runtime.config.round_timeout_ms,
        PEER_VOTE_PHASE_DEADLINE_MS,
        runtime.config.max_view_timeout_ms,
        view,
    );
    // With the timers on, the round starts at one moment: both clocks are
    // read here and the trace below carries this Unix time.
    let receipt_path_on = receipt_path_timers::enabled();
    let receipt_path_round_start = receipt_path_on.then(receipt_path_timers::Boundary::now);
    runtime.event(
        "round_start",
        serde_json::json!({
            "height": height, "view": view, "round_start_ms": receipt_path_round_start.map_or_else(unix_ms, |start| start.unix_ms())
        }),
    );
    let started = Instant::now();
    let result = transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
        data_dir: runtime.config.data_dir.clone(),
        topology_file: runtime.config.topology_file.clone(),
        batch_kind: Some(batch_kind),
        batch_file: batch_file.clone(),
        key_file: runtime.config.key_file.clone(),
        proposal_key_file: Some(runtime.config.key_file.clone()),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: runtime.config.quorum_early_full_propagation,
        artifact_dir: round_dir.join("round"),
        block_height: Some(height),
        view: Some(view),
        timeout_certificate_file: state
            .timeout_certificate
            .as_ref()
            .map(|(_, path)| path.clone()),
        timeout_ms: scaled_round_timeout_ms,
        send_retries: runtime.config.send_retries,
        retry_backoff_ms: runtime.config.retry_backoff_ms,
        vote_phase_deadline_ms: scaled_vote_phase_deadline_ms,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        commit_processed_dir: None,
        required_parent: None,
    });
    let round_ms = started.elapsed().as_millis() as u64;
    let tip_read_start = receipt_path_on.then(receipt_path_timers::now);
    let tip_after = read_tip_height_authoritative(&runtime.config.data_dir)?;
    let post_round_tip_read_ms = tip_read_start.map(receipt_path_timers::ms_since);
    let mut post_round_mempool_prune_ms = None;
    let finalized = tip_after >= height;
    if finalized {
        note_tip_height_observed(&runtime.config.data_dir, tip_after);
        let prune_start = receipt_path_on.then(receipt_path_timers::now);
        let pruned = postfiat_node::prune_unexecutable_mempool_entries(&runtime.config.data_dir);
        post_round_mempool_prune_ms = prune_start.map(receipt_path_timers::ms_since);
        if let Err(error) = pruned {
            runtime.event(
                "post_commit_mempool_prune_failed",
                serde_json::json!({
                    "height": height,
                    "view": view,
                    "error": error.to_string(),
                }),
            );
        }
    }
    let timings = result.as_ref().ok().map(|report| {
        serde_json::json!({
            "outbox_resume_ms": report.timings.outbox_resume_ms,
            "proposal_ms": report.timings.proposal_ms,
            "vote_requests_ms": report.timings.vote_requests_ms,
            "certificate_ms": report.timings.certificate_ms,
            "consensus_v2_precommit_votes_ms": report.timings.consensus_v2_precommit_votes_ms,
            "local_apply_ms": report.timings.local_apply_ms,
            "certified_sends_ms": report.timings.certified_sends_ms,
        })
    });
    match result {
        Ok(report) if finalized => {
            state.consecutive_failures = 0;
            runtime.report.blocks_proposed += 1;
            if transaction_count == Some(0) {
                runtime.report.heartbeat_blocks_proposed += 1;
            }
            // The block is about to be logged: the last boundary of the round.
            let block_logged = report
                .timings
                .receipt_path
                .as_ref()
                .map(|_| receipt_path_timers::Boundary::now());
            let mut block_event = serde_json::json!({
                "height": height,
                "view": view,
                "kind": kind,
                "transactions": transaction_count,
                "round_ms": round_ms,
                "round_timings_ms": timings,
            });
            if let (Some(round), Some(round_start), Some(block_logged)) = (
                report.timings.receipt_path.as_ref(),
                receipt_path_round_start,
                block_logged,
            ) {
                receipt_path_timers::extend_block_event(
                    &mut block_event,
                    round,
                    receipt_path_timers::LoopRoundMarks {
                        round_start,
                        block_logged,
                        post_round_tip_read_ms,
                        post_round_mempool_prune_ms,
                    },
                );
            }
            runtime.event("block", block_event);
        }
        other => {
            state.consecutive_failures = state.consecutive_failures.saturating_add(1);
            runtime.report.proposals_failed += 1;
            let error = match other {
                Ok(_) => "round returned without finalising the block locally".to_string(),
                Err(error) => error,
            };
            runtime.event(
                "proposal_failed",
                serde_json::json!({
                    "height": height,
                    "view": view,
                    "kind": kind,
                    "round_ms": round_ms,
                    "error": error,
                }),
            );
        }
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// RPC: finality submits become "admit, then wait for the loop".
// ---------------------------------------------------------------------------

/// Admits one parsed transaction into the mempool of a data directory.
type LoopAdmit = Box<dyn Fn(&Path) -> io::Result<()>>;

struct LoopSubmit {
    tx_id: String,
    schema: &'static str,
    event: &'static str,
    admit: LoopAdmit,
    /// The refusal of a text filing whose form the next block no longer
    /// accepts; answered only when the filing has no finality yet.
    form_refusal: Option<(String, String)>,
}

fn parse_loop_submit(
    request: &RpcRequest,
    data_dir: &std::path::Path,
) -> Option<Result<LoopSubmit, (String, String)>> {
    fn param<'a>(request: &'a RpcRequest, key: &str) -> Result<&'a str, (String, String)> {
        request
            .params
            .get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                (
                    "rpc_protocol_error".to_string(),
                    format!("missing or empty {key}"),
                )
            })
    }
    fn parsed<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, (String, String)> {
        serde_json::from_str(json).map_err(|error| {
            (
                "rpc_protocol_error".to_string(),
                format!("signed transaction JSON parse failed: {error}"),
            )
        })
    }
    let build = || -> Result<LoopSubmit, (String, String)> {
        match request.method.as_str() {
            "mempool_submit_signed_transfer_finality" => {
                let json = param(request, "signed_transfer_json")?.to_string();
                let signed: postfiat_types::SignedTransfer = parsed(&json)?;
                Ok(LoopSubmit {
                    form_refusal: None,
                    tx_id: postfiat_execution::transfer_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-transfer-finality-v1",
                    event: "mempool_submit_signed_transfer_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_transfer_json_to_mempool(
                            postfiat_node::SignedTransferJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_transfer_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_payment_v2_finality" => {
                let json = param(request, "signed_payment_v2_json")?.to_string();
                let signed: postfiat_types::SignedPaymentV2 = parsed(&json)?;
                Ok(LoopSubmit {
                    form_refusal: None,
                    tx_id: postfiat_execution::payment_v2_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-payment-v2-finality-v1",
                    event: "mempool_submit_signed_payment_v2_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_payment_v2_json_to_mempool(
                            postfiat_node::SignedPaymentV2JsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_payment_v2_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_asset_transaction_finality" => {
                let json = param(request, "signed_asset_transaction_json")?.to_string();
                let signed: postfiat_types::SignedAssetTransaction = parsed(&json)?;
                Ok(LoopSubmit {
                    form_refusal: None,
                    tx_id: postfiat_execution::asset_transaction_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-asset-transaction-finality-v1",
                    event: "mempool_submit_signed_asset_transaction_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_asset_transaction_json_to_mempool(
                            postfiat_node::SignedAssetTransactionJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_asset_transaction_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_escrow_transaction_finality" => {
                let json = param(request, "signed_escrow_transaction_json")?.to_string();
                let signed: postfiat_types::SignedEscrowTransaction = parsed(&json)?;
                Ok(LoopSubmit {
                    form_refusal: None,
                    tx_id: postfiat_execution::escrow_transaction_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-escrow-transaction-finality-v1",
                    event: "mempool_submit_signed_escrow_transaction_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_escrow_transaction_json_to_mempool(
                            postfiat_node::SignedEscrowTransactionJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_escrow_transaction_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            NFT_FINALITY_METHOD => {
                let json = param(request, "signed_nft_transaction_json")?.to_string();
                let signed: postfiat_types::SignedNftTransaction = parsed(&json)?;
                Ok(LoopSubmit {
                    form_refusal: None,
                    tx_id: postfiat_execution::nft_transaction_tx_id(&signed),
                    schema: NFT_FINALITY_SCHEMA,
                    event: NFT_FINALITY_METHOD,
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_nft_transaction_json_to_mempool(
                            postfiat_node::SignedNftTransactionJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_nft_transaction_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_atomic_swap_transaction_finality" => {
                let json = param(request, "signed_atomic_swap_transaction_json")?.to_string();
                let signed: postfiat_types::SignedAtomicSwapTransaction = parsed(&json)?;
                Ok(LoopSubmit {
                    form_refusal: None,
                    tx_id: postfiat_execution::atomic_swap_transaction_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-atomic-swap-finality-v1",
                    event: "mempool_submit_signed_atomic_swap_transaction_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_atomic_swap_transaction_json_to_mempool(
                            postfiat_node::SignedAtomicSwapTransactionJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_atomic_swap_transaction_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_fastlane_primary_finality" => {
                let json = param(request, "fastlane_primary_json")?.to_string();
                let signed: postfiat_types::FastLanePrimaryTransactionV1 = parsed(&json)?;
                // The form check before `tx_id`, which expands a compact filing.
                // A text filing is refused only after its finality lookup: a
                // retry of one committed before the switch gets its answer.
                let form_refusal = match postfiat_node::fastlane_primary_filing_form_refusal(
                    data_dir, &signed,
                ) {
                    Ok(None) => None,
                    Ok(Some(message)) => {
                        let refusal = ("rpc_protocol_error".to_string(), message);
                        if !matches!(
                                signed.operation,
                                postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. }
                                    | postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. }
                            ) {
                                return Err(refusal);
                            }
                        Some(refusal)
                    }
                    // A store error is no form refusal; the caller retries.
                    Err(error) => {
                        return Err((
                            "rpc_finality_submit_failed".to_string(),
                            format!("FastLane primary form check failed, retry: {error}"),
                        ))
                    }
                };
                let tx_id = postfiat_crypto_provider::bytes_to_hex(
                    &signed
                        .tx_id()
                        .map_err(|error| {
                            (
                                "rpc_protocol_error".to_string(),
                                format!("FastLane primary tx id failed: {error:?}"),
                            )
                        })?
                        .0,
                );
                Ok(LoopSubmit {
                    form_refusal,
                    tx_id,
                    schema: "postfiat-rpc-mempool-submit-fastlane-primary-finality-v1",
                    event: "mempool_submit_fastlane_primary_finality",
                    admit: Box::new(move |data_dir| {
                        admit_fastlane_primary_to_mempool(data_dir, signed.clone()).map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_offer_transaction_finality" => {
                let json = param(request, "signed_offer_transaction_json")?.to_string();
                let signed: postfiat_types::SignedOfferTransaction = parsed(&json)?;
                Ok(LoopSubmit {
                    form_refusal: None,
                    tx_id: postfiat_execution::offer_transaction_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-offer-transaction-finality-v1",
                    event: "mempool_submit_signed_offer_transaction_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_offer_transaction_json_to_mempool(
                            postfiat_node::SignedOfferTransactionJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_offer_transaction_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            _ => Err((String::new(), String::new())),
        }
    };
    match build() {
        Err((code, _)) if code.is_empty() => None,
        other => Some(other),
    }
}

fn request_carries_proxy_round_skip_params(request: &RpcRequest) -> bool {
    let Some(params) = request.params.as_object() else {
        return false;
    };
    if params
        .keys()
        .any(|key| key.starts_with("proxy_timeout_votes_"))
    {
        return true;
    }
    for key in ["proxy_consensus_view", "view"] {
        if let Some(view) = params.get(key) {
            if view.as_u64() != Some(0) {
                return true;
            }
        }
    }
    false
}

enum FinalityProbe {
    Confirmed(Box<TxFinalityReport>),
    NotFound,
    TransientError,
}

fn probe_confirmed_finality(data_dir: &Path, tx_id: &str) -> FinalityProbe {
    match tx_finality(TxFinalityQueryOptions {
        data_dir: data_dir.to_path_buf(),
        tx_id: tx_id.to_string(),
        audit_block_log: false,
    }) {
        Ok(finality) if finality.confirmed => FinalityProbe::Confirmed(Box::new(finality)),
        Ok(_) => FinalityProbe::NotFound,
        Err(error) if postfiat_node::tx_finality_error_is_transaction_not_found(&error) => {
            FinalityProbe::NotFound
        }
        Err(_) => FinalityProbe::TransientError,
    }
}

/// The finality probe of a submit, before admission and round preparation;
/// a submit with a form refusal and no finality is refused here.
fn committed_finality_or_form_refusal(
    data_dir: &Path,
    submit: &LoopSubmit,
) -> Result<FinalityProbe, (String, String)> {
    match (
        probe_confirmed_finality(data_dir, &submit.tx_id),
        &submit.form_refusal,
    ) {
        (FinalityProbe::Confirmed(finality), _) => Ok(FinalityProbe::Confirmed(finality)),
        (FinalityProbe::NotFound, Some(refusal)) => Err(refusal.clone()),
        // A failed lookup is no conclusive miss: retryable, not the refusal.
        (FinalityProbe::TransientError, Some(_)) => Err((
            "rpc_finality_submit_failed".to_string(),
            format!(
                "{} finality lookup for `{}` failed, retry",
                submit.event, submit.tx_id
            ),
        )),
        (probe, None) => Ok(probe),
    }
}

/// One watch per waiting RPC. Arm before sampling the tip, so a rename
/// between that read and poll is already queued. No writer lease spans a wait.
#[derive(Default)]
struct ReceiptWake {
    #[cfg(target_os = "linux")]
    tip: Option<FileWake>,
}

impl ReceiptWake {
    fn open(data_dir: &Path) -> Self {
        #[cfg(target_os = "linux")]
        return Self {
            tip: FileWake::open(
                data_dir,
                libc::IN_MOVED_TO | libc::IN_CLOSE_NOWRITE,
                b"chain_tip_generation.v1",
            )
            .ok(),
        };
        #[cfg(not(target_os = "linux"))]
        {
            let _ = data_dir;
            Self::default()
        }
    }

    fn wait(&mut self, interval: Duration) {
        #[cfg(target_os = "linux")]
        if let Some(watch) = &mut self.tip {
            if watch.wait(interval).is_ok() {
                return;
            }
            self.tip = None;
            return;
        }
        thread::sleep(interval);
    }

    /// A changed tip may precede the last writer releasing redb. Try the
    /// ordinary shared handle first (also covers in-process commits), then
    /// let the directory close wake us. Keep a bounded fallback for old
    /// binaries, missed events and a different writer winning the race.
    #[cfg(target_os = "linux")]
    fn lease_after_tip(
        &mut self,
        data_dir: &Path,
        remaining: impl Fn() -> Duration,
    ) -> Option<Arc<postfiat_storage::TransactionalStore>> {
        let store = NodeStore::new(data_dir);
        // Bound both elapsed waits and spurious retries. A busy lease can
        // span a full probe and backoff cycle (roughly 1.5 s).
        for _ in 0..6 {
            self.tip.as_ref()?;
            if remaining().is_zero() {
                return None;
            }
            let lease =
                postfiat_storage::transactional::with_writer_lease_deadline(Duration::ZERO, || {
                    store.transactional_store_lease()
                });
            match lease {
                Ok(handle) => return handle,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    self.wait(remaining().min(Duration::from_millis(250)));
                }
                Err(_) => return None,
            }
        }
        None
    }
}

/// When a validator loop runs on this node, mempool-backed transparent
/// finality submits admit the transaction and wait for the loop, while proxy
/// round-skipping parameters and non-loop finality RPCs are refused with
/// `rpc_validator_loop_active`. Returns `None` only when no loop is running,
/// or when the method is a plain non-finality mempool admission.
pub(crate) fn rpc_submit_via_validator_loop(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Option<RpcResponse> {
    submit_with_receipt_wake(request, context, ReceiptWake::open)
}

fn submit_with_receipt_wake(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
    open_wake: impl FnOnce(&Path) -> ReceiptWake,
) -> Option<RpcResponse> {
    if !validator_loop_is_live(&context.data_dir) {
        return None;
    }
    if !is_mempool_submit_signed_transfer_finality_method(&request.method) {
        return None;
    }
    if request.method == RPC_FINALITY_TIMEOUT_VOTE_METHOD
        || request.method == "shield_batch_finality"
    {
        return Some(rpc_serve_error_response(
            &request.id,
            "rpc_validator_loop_active",
            &format!(
                "method `{}` is disabled while the validator block loop is active",
                request.method
            ),
        ));
    }
    if request_carries_proxy_round_skip_params(request) {
        return Some(rpc_serve_error_response(
            &request.id,
            "rpc_validator_loop_active",
            "proxy timeout votes and nonzero view parameters are disabled while the validator block loop is active",
        ));
    }
    let submit = match parse_loop_submit(request, &context.data_dir) {
        Some(Ok(submit)) => submit,
        Some(Err((code, message))) => {
            return Some(rpc_serve_error_response(&request.id, &code, &message))
        }
        None => {
            return Some(rpc_serve_error_response(
                &request.id,
                "rpc_validator_loop_active",
                &format!(
                    "finality method `{}` cannot bypass the active validator block loop",
                    request.method
                ),
            ));
        }
    };
    let total_start = Instant::now();
    let result = (|| -> Result<RpcResponse, (String, String)> {
        let mut replay = false;
        let mut mempool_submit_ms = 0.0;
        let mut immediate_finality = None;
        let mut last_checked_tip: Option<(u64, String)> = None;
        let mut last_probe: Option<Instant> = None;
        {
            let _guard = context.mempool_mutation_lock.lock().map_err(|_| {
                (
                    "rpc_mempool_mutation_lock_poisoned".to_string(),
                    "mempool mutation lock poisoned".to_string(),
                )
            })?;
            let mut store_lease = NodeStore::new(&context.data_dir)
                .transactional_store_lease()
                .ok()
                .flatten();
            // Capture the sidecar before probing so a block commit racing with
            // this probe advances the sidecar past `last_checked_tip`.
            let sidecar_before = postfiat_node::read_transactional_tip_sidecar(&context.data_dir);
            match committed_finality_or_form_refusal(&context.data_dir, &submit)? {
                FinalityProbe::Confirmed(finality) => {
                    replay = true;
                    immediate_finality = Some(*finality);
                }
                FinalityProbe::NotFound => {
                    last_checked_tip = sidecar_before;
                    last_probe = Some(Instant::now());
                }
                FinalityProbe::TransientError => {}
            }
            if immediate_finality.is_none() {
                let admit_start = Instant::now();
                let _ = postfiat_node::prepare_finality_admission(&context.data_dir);
                let admitted =
                    admit_with_stale_retry_with_lease(&context.data_dir, &mut store_lease, || {
                        (submit.admit)(&context.data_dir)
                    });
                mempool_submit_ms = monotonic_elapsed_ms(admit_start);
                match admitted {
                    Ok(()) => {
                        trace_hop(
                            &context.data_dir,
                            &context.node_id,
                            "tx_admitted",
                            serde_json::json!({
                                "tx_id": submit.tx_id, "admission_ms": unix_ms(), "elapsed_ms": mempool_submit_ms
                            }),
                        );
                    }
                    // NFT admission also returns AlreadyExists for a different
                    // transaction occupying the same sender sequence.
                    Err(error)
                        if error.kind() == io::ErrorKind::AlreadyExists
                            && (submit.event != NFT_FINALITY_METHOD
                                || nft_is_pending(&context.data_dir, &submit.tx_id)) => {}
                    Err(error) => {
                        match probe_confirmed_finality(&context.data_dir, &submit.tx_id) {
                            FinalityProbe::Confirmed(finality) => {
                                immediate_finality = Some(*finality);
                            }
                            FinalityProbe::NotFound | FinalityProbe::TransientError => {
                                return Err((
                                    "rpc_finality_submit_failed".to_string(),
                                    format!("{} admission failed: {error}", submit.event),
                                ));
                            }
                        }
                    }
                }
            }
        }
        let wait_start = Instant::now();
        let mut receipt_wait =
            receipt_path_timers::ReceiptWaitTimers::start(|| immediate_finality.is_some());
        let wait_ms = validator_loop_rpc_finality_wait_ms();
        let deadline = Duration::from_millis(wait_ms);
        let fallback_probe_interval =
            Duration::from_millis(VALIDATOR_LOOP_RPC_FINALITY_SIDECAR_FALLBACK_PROBE_MS);
        let pre_sidecar_redb_interval =
            Duration::from_millis(VALIDATOR_LOOP_RPC_FINALITY_PRE_SIDECAR_REDB_POLL_MS);
        let probe_lease_deadline =
            Duration::from_millis(VALIDATOR_LOOP_RPC_FINALITY_LEASE_DEADLINE_MS);
        let finality = if let Some(finality) = immediate_finality {
            finality
        } else {
            let mut wake = open_wake(&context.data_dir);
            let poll = Duration::from_millis(VALIDATOR_LOOP_RPC_FINALITY_POLL_MS);
            let remaining = || deadline.saturating_sub(wait_start.elapsed());
            loop {
                if remaining().is_zero() {
                    return Err((
                        "rpc_finality_timeout".to_string(),
                        format!(
                            "transaction `{}` was admitted but is not final after {} ms; it stays pending",
                            submit.tx_id, wait_ms
                        ),
                    ));
                }
                if let Some(wait) = receipt_wait.as_mut() {
                    wait.poll();
                }
                let tip = postfiat_node::read_transactional_tip_sidecar(&context.data_dir);
                let redb = tip.is_some()
                    || postfiat_node::transactional_database_present(&context.data_dir);
                let advanced = tip.is_some() && tip != last_checked_tip;
                let probe_interval = if tip.is_some() {
                    fallback_probe_interval
                } else {
                    pre_sidecar_redb_interval
                };
                if redb && !advanced && last_probe.is_some_and(|at| at.elapsed() < probe_interval) {
                    wake.wait(poll.min(remaining()));
                    continue;
                }

                let probe_start = receipt_wait.as_ref().map(|_| receipt_path_timers::now());
                let probe = {
                    // Include acquisition in the probe timer. Drop the lease
                    // before any retry sleep or response serialization.
                    #[cfg(target_os = "linux")]
                    let _lease = if advanced {
                        wake.lease_after_tip(&context.data_dir, remaining)
                    } else {
                        None
                    };
                    postfiat_storage::transactional::with_writer_lease_deadline(
                        probe_lease_deadline.min(remaining()),
                        || probe_confirmed_finality(&context.data_dir, &submit.tx_id),
                    )
                };
                let end = Instant::now();
                // A failed probe did not check the unchanged tip. Retry after
                // the busy backoff, without adding another five-second delay
                // if the sidecar publication was lost. Keep the pre-sidecar
                // throttle so a sibling committing block one is not starved.
                if tip.is_none() || !matches!(probe, FinalityProbe::TransientError) {
                    last_probe = Some(end);
                }
                if let (Some(wait), Some(start)) = (receipt_wait.as_mut(), probe_start) {
                    wait.store_probe(start, end);
                }
                match probe {
                    FinalityProbe::Confirmed(finality) => break *finality,
                    FinalityProbe::NotFound => last_checked_tip = tip,
                    FinalityProbe::TransientError if redb => {
                        let start = receipt_wait.as_ref().map(|_| receipt_path_timers::now());
                        let backoff =
                            Duration::from_millis(VALIDATOR_LOOP_RPC_FINALITY_BUSY_BACKOFF_MS);
                        wake.wait(backoff.min(remaining()));
                        if let (Some(wait), Some(start)) = (receipt_wait.as_mut(), start) {
                            wait.busy_sleep(start);
                        }
                        continue;
                    }
                    FinalityProbe::TransientError => {}
                }
                wake.wait(poll.min(remaining()));
            }
        };
        // The wait ended here, when the receipt was confirmed.
        let receipt_wait_ms = receipt_wait
            .as_ref()
            .map(|_| receipt_path_timers::ms_since(wait_start));
        if !finality.receipt.accepted {
            return Err((
                "rpc_finality_submit_failed".to_string(),
                format!(
                    "transaction `{}` was final with rejected receipt `{}`: {}",
                    submit.tx_id, finality.receipt.code, finality.receipt.message
                ),
            ));
        }
        let mut receipt_event = serde_json::json!({
            "tx_id": submit.tx_id, "receipt_confirmed_ms": unix_ms(),
            "height": finality.block.header.height, "view": finality.block.header.view,
            "elapsed_ms": monotonic_elapsed_ms(total_start),
        });
        if let (Some(wait), Some(wait_ms)) = (receipt_wait.as_ref(), receipt_wait_ms) {
            wait.extend_receipt_event(&mut receipt_event, wait_ms);
        }
        trace_hop(
            &context.data_dir,
            &context.node_id,
            "receipt_confirmed",
            receipt_event,
        );
        let result = RpcMempoolSubmitSignedTransferFinalityReport {
            schema: submit.schema.to_string(),
            tx_id: submit.tx_id.clone(),
            finality,
            round_report_file: String::new(),
            artifact_dir: validator_loop_dir(&context.data_dir).display().to_string(),
            readiness_wait_ms: 0.0,
            mempool_submit_ms,
            mempool_batch_ms: 0.0,
            certified_round_ms: monotonic_elapsed_ms(wait_start),
            total_ms: monotonic_elapsed_ms(total_start),
            certified_sends_deferred: true,
            round_ok: true,
            idempotent_replay: replay,
            step_timings: RpcFinalityStepTimings::default(),
        };
        success_response(
            &request.id,
            &result,
            vec![RpcEvent::new(
                submit.event,
                submit.tx_id.clone(),
                "transaction finalized by the validator block loop",
            )],
        )
        .map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("finality RPC response serialization failed: {error}"),
            )
        })
    })();
    Some(match result {
        Ok(response) => response,
        Err((code, message))
            if submit.event == NFT_FINALITY_METHOD && code == "rpc_finality_timeout" =>
        {
            nft_pending_response(&request.id, &submit.tx_id, &message)
        }
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    })
}

// ---------------------------------------------------------------------------
// `transport-validator-node`: transport service plus block loop.
// ---------------------------------------------------------------------------

fn parse_u64_flag(flags: &[String], flag: &str, default: u64) -> Result<u64, String> {
    flag_value(flags, flag)
        .map(|value| {
            value
                .parse::<u64>()
                .map_err(|_| format!("{flag} must be a u64"))
        })
        .unwrap_or(Ok(default))
}

pub(crate) fn run_transport_validator_node_cli(flags: &[String]) -> Result<(), String> {
    let signer_socket = flag_value(flags, "--finality-signer-socket").map(PathBuf::from);
    if signer_socket.is_some()
        && (flag_present(flags, "--key-file") || flag_present(flags, "--unsafe-devnet-file-signer"))
    {
        return Err("validator_signer_flags_conflict: --finality-signer-socket replaces --key-file and --unsafe-devnet-file-signer".to_string());
    }
    if signer_socket.is_some() {
        postfiat_node::enter_validator_signer_socket_mode();
    } else {
        require_unsafe_devnet_file_signer(flags, "transport validator node")?;
    }
    require_transactional_or_unsafe_devnet_json_storage(flags, "transport validator node")?;
    let data_dir = PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
    let topology_file = PathBuf::from(flag_value(flags, "--topology").ok_or("missing --topology")?);
    let key_file = match &signer_socket {
        Some(socket) => socket.clone(),
        None => PathBuf::from(flag_value(flags, "--key-file").ok_or("missing --key-file")?),
    };
    let vote_dir = PathBuf::from(flag_value(flags, "--vote-dir").ok_or("missing --vote-dir")?);
    let connections_per_pass = flag_value(flags, "--max-connections")
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| "--max-connections must be a usize".to_string())
        })
        .unwrap_or(Ok(DEFAULT_NODE_SERVE_CONNECTIONS_PER_PASS))?;
    let timeout_ms = parse_u64_flag(flags, "--timeout-ms", 30_000)?;
    let bind_host = flag_value(flags, "--bind-host").map(str::to_string);
    let event_log = flag_value(flags, "--event-log").map(PathBuf::from);
    let require_signed_proposal = !flag_present(flags, "--allow-unsigned-proposal");
    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        key_file: key_file.clone(),
        vote_dir: vote_dir.clone(),
        heartbeat_interval_ms: parse_u64_flag(
            flags,
            "--heartbeat-ms",
            DEFAULT_HEARTBEAT_INTERVAL_MS,
        )?,
        view_timeout_ms: parse_u64_flag(flags, "--view-timeout-ms", DEFAULT_VIEW_TIMEOUT_MS)?,
        max_view_timeout_ms: parse_u64_flag(
            flags,
            "--max-view-timeout-ms",
            DEFAULT_MAX_VIEW_TIMEOUT_MS,
        )?,
        poll_ms: parse_u64_flag(flags, "--poll-ms", DEFAULT_LOOP_POLL_MS)?,
        max_block_transactions: parse_u64_flag(
            flags,
            "--max-block-transactions",
            postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS as u64,
        )? as usize,
        max_block_bytes: parse_u64_flag(flags, "--max-block-bytes", DEFAULT_MAX_BLOCK_BYTES as u64)?
            as usize,
        round_timeout_ms: parse_u64_flag(
            flags,
            "--round-timeout-ms",
            DEFAULT_LOOP_ROUND_TIMEOUT_MS,
        )?,
        send_retries: parse_u64_flag(flags, "--send-retries", 2)? as usize,
        retry_backoff_ms: parse_u64_flag(flags, "--retry-backoff-ms", 50)?,
        quorum_early_full_propagation: !flag_present(flags, "--no-quorum-early-full-propagation"),
    };
    config.validate()?;
    transport_runtime::announce_validator_session_hello(event_log.as_deref())?;
    transport_runtime::announce_attendance_relay_setting(event_log.as_deref())?;
    let guards = transport_runtime::prepare_transport_validator_serve_process(
        &data_dir,
        signer_socket.as_deref(),
    )?;
    let shutdown = transport_runtime::transport_validator_shutdown_flag();
    let mut pass_listener = None;
    let coordinated = run_coordinated_loop_and_serve(
        shutdown,
        move |shutdown| run_validator_loop(config, shutdown),
        |catch_up_on_start, shutdown| {
            transport_runtime::transport_validator_serve_inner(
                data_dir.clone(),
                topology_file.clone(),
                key_file.clone(),
                vote_dir.clone(),
                bind_host.clone(),
                connections_per_pass,
                timeout_ms,
                event_log.clone(),
                require_signed_proposal,
                None,
                catch_up_on_start,
                &mut pass_listener,
                shutdown,
            )
            .map(|_| ())
        },
    );
    drop(guards);
    let report = coordinated?;
    let json = serde_json::to_string_pretty(&report)
        .map_err(|error| format!("validator loop report serialization failed: {error}"))?;
    println!("{json}");
    Ok(())
}

/// Runs the validator loop thread and serve passes together against one
/// shutdown flag so any loop error or panic stops serving immediately.
fn run_coordinated_loop_and_serve<R, L, S>(
    shutdown: &AtomicBool,
    run_loop: L,
    mut run_serve_pass: S,
) -> Result<R, String>
where
    R: Send,
    L: FnOnce(&AtomicBool) -> Result<R, String> + Send,
    S: FnMut(bool, &AtomicBool) -> Result<(), String>,
{
    thread::scope(|scope| {
        let loop_handle = scope.spawn(|| {
            let _shutdown_on_exit = ShutdownOnExit(shutdown);
            run_loop(shutdown)
        });
        let _serve_shutdown_on_exit = ShutdownOnExit(shutdown);
        let mut first_pass = true;
        let serve_result = loop {
            if shutdown.load(Ordering::Acquire) {
                break Ok(());
            }
            let catch_up_on_start = first_pass;
            first_pass = false;
            let result = run_serve_pass(catch_up_on_start, shutdown);
            if result.is_err() || shutdown.load(Ordering::Acquire) {
                break result;
            }
        };
        shutdown.store(true, Ordering::Release);
        let loop_report = loop_handle
            .join()
            .map_err(|_| "validator loop thread panicked".to_string())?;
        serve_result?;
        loop_report
    })
}

#[cfg(test)]
#[path = "validator_loop_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
mod admission_route_tests {
    use super::*;
    use postfiat_crypto_provider::{
        address_from_public_key, bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign,
    };
    use postfiat_types::{Account, MempoolEntry, MempoolState, SignedTransfer, UnsignedTransfer};

    fn counts() -> (u64, u64) {
        (
            postfiat_crypto_provider::take_signature_verifications(),
            postfiat_storage::take_mempool_reads(),
        )
    }

    fn check_startup_and_replica(
        dir: &Path,
        context: &mut RpcServeConnectionContext,
        entry: &MempoolEntry,
    ) {
        // Start a real RPC reader with a populated durable queue.
        let mut initial = MempoolState::empty();
        initial.pending.push(entry.clone());
        NodeStore::new(dir).write_mempool(&initial).unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let options =
            crate::rpc_serve_request_tests::node_serving_read_only_options(dir, port, false);
        let server =
            thread::spawn(move || crate::rpc_serve_inner(options, Some(listener)).unwrap());
        let status = crate::rpc_serve_request_tests::send_loopback_rpc(
            port,
            &RpcRequest::new("ready", "status", serde_json::json!({})),
        );
        assert!(status.ok, "{:?}", status.error);
        server.join().unwrap();
        counts();
        let owner = &entry.transfer.unsigned.from;
        let request = RpcRequest::new(
            "first-quote",
            "offer_fee_quote",
            serde_json::json!({
                "source": owner,
                "operation_json": serde_json::json!({"operation":"offer_cancel", "offer_id":"cd".repeat(48), "owner":owner}).to_string(),
            }),
        );
        let response = crate::run_admission_rpc(&request, context);
        assert!(response.ok, "{:?}", response.error);
        assert_eq!(response.result.unwrap()["mempool_pending_for_sender"], 1);
        assert_eq!(counts(), (0, 0), "startup checkpoint");

        context.rpc_profile = crate::RpcServeProfile::PrivateReplica;
        context.health_cache = Default::default();
        counts();
        let _ = crate::rpc_replica_lag_refusal("escrow_fee_quote", "replica", context);
        assert_eq!(
            context
                .health_cache
                .lock()
                .unwrap()
                .status
                .as_ref()
                .unwrap()
                .mempool_pending,
            1
        );
        assert_eq!(counts(), (0, 0), "replica admission status");
        context.rpc_profile = crate::RpcServeProfile::Standard;
    }

    fn check_inline_parameters(context: &RpcServeConnectionContext) {
        for (method, key) in [
            ("mempool_submit_signed_transfer", "transfer_file"),
            ("mempool_submit_fastlane_primary", "fastlane_primary_file"),
        ] {
            let request =
                RpcRequest::new("inline", method, serde_json::json!({(key): "local-input"}));
            let response = crate::run_serialized_rpc_mempool_submit(1, &request, context);
            assert_eq!(response.error.unwrap().code, "rpc_protocol_error");
        }
    }

    fn check_concurrent_submits(
        dir: &Path,
        context: &RpcServeConnectionContext,
        entries: [&MempoolEntry; 2],
    ) {
        let store = NodeStore::new(dir);
        let share = |entry: &MempoolEntry| {
            let mut share = MempoolState::empty();
            share.pending.push(entry.clone());
            share
        };
        for peer in [false, true] {
            for same in [false, true] {
                store.write_mempool(&MempoolState::empty()).unwrap();
                let competing = share(entries[usize::from(!same)]);
                let path = dir.to_owned();
                postfiat_storage::BEFORE_MEMPOOL_MUTATION.with(|hook| {
                    hook.set(Some(Box::new(move || {
                        thread::spawn(move || {
                            let mut ack = ValidatorLoopAck::default();
                            admit_shared_entries(&path, &competing, &mut ack);
                            assert_eq!((ack.admitted, ack.refused), (1, 0), "{ack:?}");
                        })
                        .join()
                        .unwrap();
                    })))
                });
                counts();
                if peer {
                    let mut ack = ValidatorLoopAck::default();
                    admit_shared_entries(dir, &share(entries[0]), &mut ack);
                    assert_eq!(
                        (ack.admitted, ack.already_known, ack.refused),
                        (u64::from(!same), u64::from(same), 0),
                        "{ack:?}"
                    );
                } else {
                    let request = RpcRequest::new(
                        "admit",
                        "mempool_submit_signed_transfer",
                        serde_json::json!({"signed_transfer_json": serde_json::to_string(&entries[0].transfer).unwrap()}),
                    );
                    let response = crate::run_serialized_rpc_mempool_submit(1, &request, context);
                    assert_eq!(response.ok, !same, "{:?}", response.error);
                    if same {
                        assert!(response.error.unwrap().message.contains("already pending"));
                    }
                }
                assert!(
                    counts().0 > 0,
                    "signature verification ran on dispatch thread"
                );
                let actual = store.read_mempool().unwrap();
                assert_eq!(actual.pending.len(), if same { 1 } else { 2 });
                assert!(actual.pending.contains(entries[0]));
                if !same {
                    assert!(actual.pending.contains(entries[1]));
                }
            }
        }
    }

    #[test]
    fn rpc_admission_and_quote_use_the_current_snapshot() {
        // This measures a warm, single-store RPC server. Other node tests open
        // independent chains and legitimately evict the process-wide checkpoints.
        const CHILD: &str = "POSTFIAT_TEST_ADMISSION_SNAPSHOT_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "validator_loop::admission_route_tests::rpc_admission_and_quote_use_the_current_snapshot", "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let mut context = crate::child_dispatch_limit_tests::child_dispatch_test_context(2, 1);
        let dir = std::env::temp_dir().join(format!(
            "admission-route-{}-{}",
            std::process::id(),
            unix_ms()
        ));
        context.data_dir = dir.clone();
        postfiat_node::init(postfiat_node::InitOptions {
            data_dir: dir.clone(),
            chain_id: "postfiat-local".into(),
            node_id: "validator-0".into(),
            validator_count: 1,
        })
        .unwrap();
        let store = NodeStore::new(&dir);
        let genesis = store.read_genesis().unwrap();
        let mut ledger = store.read_ledger().unwrap();
        let mut pending = Vec::new();
        let mut candidate = None;
        for index in 0..17 {
            let key = ml_dsa_65_keygen_from_seed(&[80 + index; 32]);
            let sender = address_from_public_key(&key.public_key);
            ledger.accounts.push(Account::new(
                &sender,
                50_000_000,
                Some(bytes_to_hex(&key.public_key)),
            ));
            let sign = |sequence| {
                let unsigned = UnsignedTransfer {
                    everyday_intent: None,
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: postfiat_execution::genesis_hash(&genesis),
                    protocol_version: genesis.protocol_version,
                    address_namespace: postfiat_types::ADDRESS_NAMESPACE.into(),
                    transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.into(),
                    signature_algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.into(),
                    from: sender.clone(),
                    to: sender.clone(),
                    amount: 1,
                    fee: 100,
                    sequence,
                    orchard_deposit_binding: None,
                };
                SignedTransfer {
                    algorithm_id: unsigned.signature_algorithm_id.clone(),
                    public_key_hex: bytes_to_hex(&key.public_key),
                    signature_hex: bytes_to_hex(
                        &ml_dsa_65_sign(&key.private_key, &unsigned.signing_bytes()).unwrap(),
                    ),
                    unsigned,
                }
            };
            if index == 16 {
                candidate = Some(sign(2));
            } else {
                for seq in 1..=64 {
                    let signed = sign(seq);
                    pending.push(MempoolEntry::new(
                        postfiat_execution::transfer_tx_id(&signed),
                        signed,
                    ));
                }
            }
        }
        store.write_ledger(&ledger).unwrap();
        let candidate = candidate.unwrap();
        let signed = serde_json::to_string(&candidate).unwrap();
        std::fs::create_dir_all(validator_loop_dir(&dir)).unwrap();
        check_startup_and_replica(&dir, &mut context, &pending[0]);
        check_inline_parameters(&context);
        check_concurrent_submits(&dir, &context, [&pending[0], &pending[64]]);
        for n in [0, 256, 1023] {
            let mut pool = MempoolState::empty();
            pool.pending = pending[..n].to_vec();
            store.write_mempool(&pool).unwrap();
            postfiat_node::prepare_finality_admission(&dir).unwrap();
            write_heartbeat(
                &dir,
                &ValidatorLoopHeartbeat {
                    schema: "test".into(),
                    node_id: "validator-0".into(),
                    pid: std::process::id(),
                    unix_ms: unix_ms(),
                    height: 0,
                    view: 0,
                },
            );
            for method in [
                "mempool_submit_signed_transfer",
                "mempool_submit_signed_transfer_finality",
            ] {
                let request = RpcRequest::new(
                    "admit",
                    method,
                    serde_json::json!({"signed_transfer_json": signed}),
                );
                counts();
                crate::rpc_dispatch::ADMISSION_DISPATCHES.with(|n| n.set(0));
                let response = crate::run_serialized_rpc_mempool_submit(1, &request, &context);
                if method == "mempool_submit_signed_transfer" {
                    assert_eq!(
                        crate::rpc_dispatch::ADMISSION_DISPATCHES.with(|n| n.get()),
                        1
                    );
                }
                assert!(!response.ok, "{method}");
                assert!(
                    response.error.unwrap().message.contains("bad_sequence"),
                    "{method}"
                );
                assert_eq!(counts(), (0, 0), "{method} at {n}");
            }
            let op = postfiat_types::EscrowTransactionOperation::EscrowCreate(
                postfiat_types::EscrowCreateOperation {
                    owner: candidate.unsigned.from.clone(),
                    recipient: pending[0].transfer.unsigned.from.clone(),
                    asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.into(),
                    amount: 1,
                    condition: "admission-route".into(),
                    finish_after: 0,
                    cancel_after: 10000,
                },
            );
            let owner = &candidate.unsigned.from;
            let operations = [
                ("escrow_fee_quote", serde_json::to_value(&op).unwrap()),
                (
                    "asset_fee_quote",
                    serde_json::json!({"operation":"account_set", "account":owner, "set_flags":1}),
                ),
                (
                    "nft_fee_quote",
                    serde_json::json!({"operation":"nft_burn", "nft_id":"ab".repeat(48), "owner":owner}),
                ),
                (
                    "offer_fee_quote",
                    serde_json::json!({"operation":"offer_cancel", "offer_id":"cd".repeat(48), "owner":owner}),
                ),
            ];
            for (method, op) in operations {
                for pinned in [false, true] {
                    let mut params =
                        serde_json::json!({"source":owner, "operation_json":op.to_string()});
                    if pinned {
                        params["proxy_required_current_height"] = serde_json::json!(0);
                    }
                    let request = RpcRequest::new("quote", method, params);
                    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
                    let mut client =
                        std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
                    client
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let (stream, _) = listener.accept().unwrap();
                    crate::write_json_line(&mut client, &request).unwrap();
                    let mut server =
                        std::io::BufReader::new(crate::RpcServeDeadlineStream::new(stream, 5000));
                    counts();
                    let event = crate::handle_rpc_serve_connection(&mut server, 1, &mut context);
                    assert_eq!(counts(), (0, 0), "{method} at {n} (pinned={pinned})");
                    let mut line = String::new();
                    std::io::BufRead::read_line(&mut std::io::BufReader::new(client), &mut line)
                        .unwrap();
                    let response: RpcResponse = serde_json::from_str(&line).unwrap();
                    assert!(response.ok, "{method}: {:?}", response.error);
                    assert_eq!(event.handler_mode.as_deref(), Some("in_process_read"));
                    if let Some(reference) = std::env::var_os("POSTFIAT_ADMISSION_REFERENCE_NODE") {
                        let output = std::process::Command::new(reference)
                            .args(["rpc", "--id", "quote", "--method", method, "--data-dir"])
                            .arg(&dir)
                            .args(["--source", owner, "--operation-json", &op.to_string()])
                            .output()
                            .unwrap();
                        let expected: serde_json::Value =
                            serde_json::from_slice(&output.stdout).unwrap();
                        assert!(output.status.success(), "{method}: {expected}");
                        assert_eq!(
                            serde_json::to_value(&response).unwrap(),
                            expected,
                            "{method}"
                        );
                    }
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
