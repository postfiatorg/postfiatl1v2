//! COB-5 and COB-20. Authenticate the connection, then exchange original
//! signed frames. A forwarder's identity does not authenticate a vote.

mod handshake;
mod requests;
mod session;
#[cfg(test)]
mod tests;

use handshake::{Handshake, Identity};
use postfiat_consensus_cobalt::v2::{
    slots::SlotsEngine,
    sync::PortionFrame,
    wire::{CheckedFrame, Message, MessageBody},
};
use postfiat_crypto_provider::{SignatureKeyPair, ML_DSA_87_PUBLIC_KEY_BYTES};
use requests::{Reply, Request, Requests};
pub use requests::{SingleTarget, MAX_OPEN_SINGLES};
use session::{FrameReader, Session, TAG_BYTES};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const COBALT_V2_MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
pub const COBALT_V2_MAX_CONFIRM_FRAME_BYTES: usize = 1024 * 1024;
const STRANGER_MEMORY: Duration = Duration::from_secs(60);
const CARRYOVER_MEMORY: Duration = Duration::from_secs(60);
const MAX_STRANGER_IPS: usize = 4096;
// COB-20 (3): cap over-limit point excess so a member is never locked out for
// good (4 seconds of decay matches the default 512 / 128 burst-to-decay ratio
// across every active coin-key count K).
const MAX_EXCESS_DECAY_SECS: u64 = 4;
// Per connection, for accounting only. Keep lookups independent of history size.
const RECENT_LIVE_VOTES: usize = 4096;
type VoteDigest = [u8; 16];
const PREFIX: usize = 4;
pub const COBALT_V2_MAX_WIRE_BYTES: usize = PREFIX + COBALT_V2_MAX_FRAME_BYTES + TAG_BYTES;

fn invalid(_: impl std::fmt::Debug) -> io::Error {
    ErrorKind::InvalidData.into()
}

const QUANTUM: usize = 64 * 1024;
const PEER_IO_BUDGET_PER_POLL: usize = 4 * 1024 * 1024;
const POLL_WRITE_BUDGET: usize = 16 * 1024 * 1024;
const POLL_READ_BUDGET: usize = 16 * 1024 * 1024;
const POLL_RECEIVED_BYTES_BUDGET: usize = 16 * 1024 * 1024;
/// Portion of each poll budget reserved for non-priority peers (strangers)
/// when any are connected, so a catching-up validator can always make
/// forward progress even while priority peers saturate their share.
const STRANGER_POLL_BUDGET_RESERVE: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TurnResult {
    /// Peer could not start because remaining class I/O budget was zero.
    Exhausted,
    /// Peer was disconnected before or during this turn; still bills any I/O
    /// and received bytes already consumed before the error/disconnect.
    Disconnected {
        io_used: usize,
        received_bytes: usize,
    },
    /// Peer ran its turn cleanly.
    Served {
        io_used: usize,
        received_bytes: usize,
    },
}

fn class_poll_budgets(total_budget: usize, has_others: bool) -> (usize, usize) {
    let reserve = if has_others {
        STRANGER_POLL_BUDGET_RESERVE.min(total_budget)
    } else {
        0
    };
    (total_budget - reserve, reserve)
}

fn sync_class_queue<K: Ord + Copy>(queue: &mut VecDeque<K>, active: &[K]) {
    let active_set: BTreeSet<K> = active.iter().copied().collect();
    queue.retain(|k| active_set.contains(k));
    let mut queued: BTreeSet<K> = queue.iter().copied().collect();
    for &k in active {
        if queued.insert(k) {
            queue.push_back(k);
        }
    }
}

fn run_class_pass<K: Ord + Copy>(
    active_keys: &[K],
    queue: &mut VecDeque<K>,
    io_budget: &mut usize,
    received_cap: usize,
    peer_io_limit: usize,
    mut serve: impl FnMut(K, usize, usize) -> TurnResult,
) -> usize {
    sync_class_queue(queue, active_keys);
    let turns = queue.len();
    let turn_cap = peer_io_limit.min(*io_budget);
    let mut received_used = 0usize;
    for _ in 0..turns {
        let Some(&key) = queue.front() else {
            break;
        };
        if received_used >= received_cap {
            break;
        }
        let peer_cap = peer_io_limit.min(*io_budget);
        let received_rem = received_cap.saturating_sub(received_used);
        match serve(key, peer_cap, received_rem) {
            TurnResult::Exhausted => break,
            TurnResult::Disconnected {
                io_used,
                received_bytes,
            } => {
                *io_budget = io_budget.saturating_sub(io_used);
                received_used = received_used.saturating_add(received_bytes);
                queue.pop_front();
            }
            TurnResult::Served {
                io_used,
                received_bytes,
            } => {
                *io_budget = io_budget.saturating_sub(io_used);
                received_used = received_used.saturating_add(received_bytes);
                if io_used >= peer_cap && peer_cap < turn_cap {
                    // Somebody before this peer (including a disconnected peer)
                    // spent budget and cut this turn short: keep it at the front.
                    break;
                }
                queue.pop_front();
                queue.push_back(key);
            }
        }
    }
    received_used
}

/// Shared two-class FIFO budgeted turn scheduler used by both `poll_inner`
/// (for the separate write and read passes) and the 1..=32 peer fairness
/// simulation. Newly connected or reconnecting peers enter at the back of
/// their queue, so no peer can jump ahead of a waiting peer regardless of
/// address.
#[allow(clippy::too_many_arguments)]
fn run_two_class_budgeted_pass<K: Ord + Copy>(
    priority_keys: &[K],
    other_keys: &[K],
    priority_queue: &mut VecDeque<K>,
    other_queue: &mut VecDeque<K>,
    total_io_budget: usize,
    total_received_cap: Option<usize>,
    peer_io_limit: usize,
    mut serve: impl FnMut(K, usize, usize, bool) -> TurnResult,
) {
    let has_others = !other_keys.is_empty();
    let (mut prio_io, other_io_reserve) = class_poll_budgets(total_io_budget, has_others);
    let (prio_recv_cap, other_recv_reserve) = match total_received_cap {
        Some(cap) => class_poll_budgets(cap, has_others),
        None => (usize::MAX, 0),
    };
    let prio_recv_used = run_class_pass(
        priority_keys,
        priority_queue,
        &mut prio_io,
        prio_recv_cap,
        peer_io_limit,
        |key, peer_cap, recv_rem| serve(key, peer_cap, recv_rem, true),
    );
    let mut other_io = other_io_reserve + prio_io;
    let other_recv_cap = match total_received_cap {
        Some(_) => other_recv_reserve + prio_recv_cap.saturating_sub(prio_recv_used),
        None => usize::MAX,
    };
    run_class_pass(
        other_keys,
        other_queue,
        &mut other_io,
        other_recv_cap,
        peer_io_limit,
        |key, peer_cap, recv_rem| serve(key, peer_cap, recv_rem, false),
    );
}

/// COB-5 (1): once a frame begins, allow at least timeout (10s) plus 1 second
/// per 65,536 bytes of declared plaintext length to finish it.
fn frame_total_timeout(base: Duration, declared_len: usize) -> Duration {
    let extra_secs = (declared_len as u64).div_ceil(65_536);
    base.saturating_add(Duration::from_secs(extra_secs))
}

fn check_len(n: usize) -> io::Result<usize> {
    if !(1..=COBALT_V2_MAX_FRAME_BYTES).contains(&n) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "invalid Cobalt frame length",
        ));
    }
    Ok(n)
}

fn body_len(prefix: &[u8]) -> io::Result<usize> {
    let bytes = prefix.try_into().map_err(|_| ErrorKind::UnexpectedEof)?;
    check_len(u32::from_be_bytes(bytes) as usize)
}

/// Build a length-prefixed plaintext for try_send. Session encryption
/// and the authentication tag are applied when queuing it.
pub fn write_frame(writer: &mut (impl Write + ?Sized), body: &[u8]) -> io::Result<()> {
    let n = check_len(body.len())? as u32;
    writer.write_all(&n.to_be_bytes())?;
    writer.write_all(body)
}

/// Unpack one decrypted frame, excluding its length prefix.
pub fn read_frame(reader: &mut (impl Read + ?Sized)) -> io::Result<Vec<u8>> {
    let mut prefix = [0; PREFIX];
    reader.read_exact(&mut prefix)?;
    let mut body = vec![0; body_len(&prefix)?];
    reader.read_exact(&mut body)?;
    Ok(body)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerCharge {
    Valid,
    Duplicate,
    DuplicateBytes(usize),
    Malformed,
    Oversized,
    BadSignature,
    Requested,
    AnswerBytes(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeResult {
    Keep,
    ShouldDrop,
}

/// Provisional tuning, subject to measurement under part 10.
/// COB-20 (3): burst and fade allowances grow with the active coin-key count K
/// (one honest round can cost 2K points; default headroom is 4 honest rounds
/// fading over 4 seconds, matching the base 512 / 128 ratio).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerChargeConfig {
    pub drop_threshold: u64,
    pub decay_per_sec: u64,
    pub drop_threshold_per_coin_key: u64,
    pub decay_per_sec_per_coin_key: u64,
    pub valid: u64,
    pub duplicate: u64,
    pub malformed: u64,
    pub oversized: u64,
    pub bad_signature: u64,
    pub bytes_per_point: u64,
}

impl Default for PeerChargeConfig {
    fn default() -> Self {
        Self {
            drop_threshold: 512,
            decay_per_sec: 128,
            drop_threshold_per_coin_key: 8,
            decay_per_sec_per_coin_key: 2,
            valid: 1,
            duplicate: 16,
            malformed: 128,
            oversized: 513,
            bad_signature: 256,
            // A full 64 MiB answer costs about half the burst budget.
            bytes_per_point: 256 * 1024,
        }
    }
}

impl PeerChargeConfig {
    /// COB-20 (3): raise the connection point allowance with the number K of
    /// active coin keys while preserving explicit zero-threshold / zero-decay
    /// overrides and any single-shot fatal penalty (`weight > drop_threshold`).
    pub fn for_coin_keys(mut self, active_coin_keys: usize) -> Self {
        let base_threshold = self.drop_threshold;
        let extra_keys = active_coin_keys.saturating_sub(1) as u64;
        if self.drop_threshold > 0 {
            let scaled = self
                .drop_threshold
                .saturating_add(extra_keys.saturating_mul(self.drop_threshold_per_coin_key));
            self.drop_threshold = if base_threshold < u64::MAX {
                scaled.min(u64::MAX - 1)
            } else {
                u64::MAX
            };
        }
        if self.decay_per_sec > 0 {
            self.decay_per_sec = self
                .decay_per_sec
                .saturating_add(extra_keys.saturating_mul(self.decay_per_sec_per_coin_key));
        }
        let fatal = self.drop_threshold.saturating_add(1);
        for weight in [
            &mut self.duplicate,
            &mut self.malformed,
            &mut self.oversized,
            &mut self.bad_signature,
        ] {
            if *weight > base_threshold {
                *weight = (*weight).max(fatal);
            }
        }
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PeerChargeTracker {
    config: PeerChargeConfig,
    last_ms: u64,
    // Thousandths preserve decay even when arrivals are milliseconds apart.
    score: u128,
}

impl PeerChargeTracker {
    pub fn new(config: PeerChargeConfig) -> Self {
        Self {
            config,
            last_ms: 0,
            score: 0,
        }
    }

    pub fn config(&self) -> PeerChargeConfig {
        self.config
    }

    // Score is stored in thousandths of a point, so `elapsed_ms * decay_per_sec`
    // equals `(elapsed_ms / 1000) * (decay_per_sec * 1000)`.
    fn decay_to(&mut self, now_ms: u64) {
        let elapsed = now_ms.saturating_sub(self.last_ms);
        self.last_ms = now_ms.max(self.last_ms);
        self.score = self
            .score
            .saturating_sub(u128::from(elapsed) * u128::from(self.config.decay_per_sec));
    }

    fn threshold_milli(&self) -> u128 {
        u128::from(self.config.drop_threshold) * 1000
    }

    fn max_score_milli(&self) -> u128 {
        let cfg = self.config;
        let max_excess = if cfg.decay_per_sec > 0 {
            cfg.drop_threshold.max(1).min(
                cfg.decay_per_sec
                    .saturating_mul(MAX_EXCESS_DECAY_SECS)
                    .max(1),
            )
        } else {
            cfg.drop_threshold.max(1)
        };
        self.threshold_milli()
            .saturating_add(u128::from(max_excess) * 1000)
    }

    fn clamp_excess(&mut self) {
        let max_score = self.max_score_milli();
        if self.score > max_score {
            self.score = max_score;
        }
    }

    fn is_over_limit(&self) -> bool {
        self.score > self.threshold_milli()
    }

    /// Switch to a newly scaled allowance at `now_ms` without resetting prior
    /// penalty history: decay elapsed time up to `now_ms` at the previous rate,
    /// then apply the new allowance for all subsequent time and events. When
    /// the drop threshold shrinks (e.g. many coin keys removed in one block),
    /// rescale any positive score proportionally to the new threshold (rounding
    /// up) so an honest peer's in-budget usage keeps the same fraction and fade
    /// time instead of dropping on its next message, while over-budget peers
    /// remain strictly above the new threshold.
    pub fn update_config(&mut self, config: PeerChargeConfig, now_ms: u64) {
        self.decay_to(now_ms);
        let old_t = u128::from(self.config.drop_threshold);
        let new_t = u128::from(config.drop_threshold);
        if self.score > 0 && old_t > 0 && new_t > 0 && new_t < old_t {
            let q = self.score / old_t;
            let r = self.score % old_t;
            self.score = q
                .saturating_mul(new_t)
                .saturating_add(r.saturating_mul(new_t).div_ceil(old_t));
        }
        self.config = config;
        self.clamp_excess();
    }

    /// Transfer a remembered IP penalty across peers with different point
    /// allowances. Preserves fractional budget usage symmetrically in both
    /// directions (`div_ceil`) while leaving same-threshold transfers untouched.
    fn rescale_for_config(&mut self, config: PeerChargeConfig, now_ms: u64) {
        self.decay_to(now_ms);
        let old_t = u128::from(self.config.drop_threshold);
        let new_t = u128::from(config.drop_threshold);
        if self.score > 0 && old_t > 0 && new_t > 0 && new_t != old_t {
            let q = self.score / old_t;
            let r = self.score % old_t;
            self.score = q
                .saturating_mul(new_t)
                .saturating_add(r.saturating_mul(new_t).div_ceil(old_t));
        }
        self.config = config;
        self.clamp_excess();
    }

    fn add_event(&mut self, event: PeerCharge) {
        let cfg = self.config;
        let points = match event {
            PeerCharge::Valid => cfg.valid,
            PeerCharge::Duplicate => cfg.duplicate,
            PeerCharge::DuplicateBytes(n) => {
                let chunks = (n as u64).div_ceil(cfg.bytes_per_point.max(1)).max(1);
                cfg.duplicate.saturating_mul(chunks)
            }
            PeerCharge::Malformed => cfg.malformed,
            PeerCharge::Oversized => cfg.oversized,
            PeerCharge::BadSignature => cfg.bad_signature,
            PeerCharge::Requested => 0,
            PeerCharge::AnswerBytes(n) => {
                let cost = (n as u128 * 1000).div_ceil(u128::from(cfg.bytes_per_point.max(1)));
                self.score = self.score.saturating_add(cost);
                0
            }
        };
        self.score = self.score.saturating_add(u128::from(points) * 1000);
    }

    pub fn charge(&mut self, event: PeerCharge, now_ms: u64) -> ChargeResult {
        self.decay_to(now_ms);
        // COB-20 (3): close while the balance exceeds the limit without adding
        // points on an existing excess, and cap the excess so a member is never
        // locked out for good.
        if self.is_over_limit() {
            return ChargeResult::ShouldDrop;
        }
        self.add_event(event);
        self.clamp_excess();
        if self.is_over_limit() {
            ChargeResult::ShouldDrop
        } else {
            ChargeResult::Keep
        }
    }

    // Portion-resume pacer for trust-view members: slows down answers without
    // closing the connection, so excess continues to accumulate pacing delay.
    fn charge_pacer(&mut self, event: PeerCharge, now_ms: u64) -> ChargeResult {
        self.decay_to(now_ms);
        self.add_event(event);
        if self.is_over_limit() {
            ChargeResult::ShouldDrop
        } else {
            ChargeResult::Keep
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TransportConfig {
    pub max_strangers: usize,
    pub max_handshakes: usize,
    pub handshake_timeout: Duration,
    pub queue_depth: usize,
    pub max_queued_bytes: usize,
    pub timeout: Duration,
    pub idle_timeout: Duration,
    pub charges: PeerChargeConfig,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            max_strangers: 32,
            max_handshakes: 64,
            handshake_timeout: Duration::from_secs(10),
            queue_depth: 64,
            max_queued_bytes: COBALT_V2_MAX_WIRE_BYTES,
            timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(45),
            charges: PeerChargeConfig::default(),
        }
    }
}

/// Appendix A identity bytes.
pub type ValidatorId = [u8; 32];
pub type PublicKey = [u8; ML_DSA_87_PUBLIC_KEY_BYTES];

#[derive(Debug)]
pub struct ReceivedFrame {
    pub addr: SocketAddr,
    pub peer_id: ValidatorId,
    pub peer_key: Arc<PublicKey>,
    pub frame: Vec<u8>,
    pub requested: bool,
    /// Earlier deliveries in this poll can change the admission decision.
    /// Recheck them against the updated engine before charging Valid.
    pub deferred_charge: bool,
    repeated_live: bool,
    pub checked: Option<Box<CheckedFrame>>,
    pub answered: Option<SingleTarget>,
    pub portion_complete: bool,
    /// Present only on the last verified frame of a non-final portion.
    pub next_request: Option<Message>,
    delivery: Arc<()>,
    connection: Arc<()>,
}

impl ReceivedFrame {
    /// This connection already sent the same live vote payload. This
    /// accounting hint never authorizes skipping signature verification.
    pub fn repeated_live(&self) -> bool {
        self.repeated_live
    }
}

fn read_some(stream: &mut TcpStream, bytes: &mut [u8]) -> io::Result<usize> {
    match stream.read(bytes) {
        Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(0),
        result => result,
    }
}

fn write_some(stream: &mut TcpStream, bytes: &[u8]) -> io::Result<usize> {
    match stream.write(bytes) {
        Ok(0) => Err(ErrorKind::WriteZero.into()),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(0),
        result => result,
    }
}

struct Queued {
    wire: Vec<u8>,
    request: Option<Request>,
    not_before: Instant,
    // Keep replies outstanding until the last byte is written.
    answer_end: Option<u8>,
}

struct StrangerEntry {
    charges: PeerChargeTracker,
    seen: Instant,
    decay_key: u128,
}

/// Bounded stranger-IP penalty table (COB-20 (3)).
///
/// Zero-score entries are never stored (and removed once decayed to zero).
/// Because every entry shares `base_charges` (constant decay rate `D`),
/// `decay_key = score + last_ms * D` preserves exact ordering by current
/// decayed score over time without scanning the table: expired entries sit at
/// the front of `by_seen`, faded-to-0 entries sit at the front of `by_key`
/// (`decay_key <= ms * D`), and the lowest-score live entry is `by_key.first()`.
struct StrangerCharges {
    base_charges: PeerChargeConfig,
    entries: BTreeMap<IpAddr, StrangerEntry>,
    by_key: BTreeSet<(u128, Instant, IpAddr)>,
    by_seen: BTreeSet<(Instant, IpAddr)>,
}

impl StrangerCharges {
    fn new(base_charges: PeerChargeConfig) -> Self {
        Self {
            base_charges,
            entries: BTreeMap::new(),
            by_key: BTreeSet::new(),
            by_seen: BTreeSet::new(),
        }
    }

    fn decay_key(&self, charges: &PeerChargeTracker) -> u128 {
        debug_assert_eq!(charges.config, self.base_charges);
        charges.score.saturating_add(
            u128::from(charges.last_ms).saturating_mul(u128::from(self.base_charges.decay_per_sec)),
        )
    }

    fn faded_cutoff(&self, ms: u64) -> u128 {
        u128::from(ms).saturating_mul(u128::from(self.base_charges.decay_per_sec))
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.entries.clear();
        self.by_key.clear();
        self.by_seen.clear();
    }

    #[cfg(test)]
    fn contains_key(&self, ip: &IpAddr) -> bool {
        self.entries.contains_key(ip)
    }

    #[cfg(test)]
    fn get_raw(&self, ip: &IpAddr) -> Option<(PeerChargeTracker, Instant)> {
        self.entries.get(ip).map(|e| (e.charges, e.seen))
    }

    #[cfg(test)]
    fn debug_check_invariants(&self) {
        assert_eq!(self.entries.len(), self.by_key.len());
        assert_eq!(self.entries.len(), self.by_seen.len());
        for (&ip, entry) in &self.entries {
            assert_eq!(entry.charges.config, self.base_charges);
            assert!(entry.charges.score > 0);
            assert_eq!(entry.decay_key, self.decay_key(&entry.charges));
            assert!(self.by_key.contains(&(entry.decay_key, entry.seen, ip)));
            assert!(self.by_seen.contains(&(entry.seen, ip)));
        }
    }

    fn remove(&mut self, ip: IpAddr) -> Option<StrangerEntry> {
        let old = self.entries.remove(&ip)?;
        let removed_key = self.by_key.remove(&(old.decay_key, old.seen, ip));
        let removed_seen = self.by_seen.remove(&(old.seen, ip));
        debug_assert!(removed_key && removed_seen);
        Some(old)
    }

    fn prune(&mut self, now: Instant, ms: u64) {
        while let Some(&(seen, ip)) = self.by_seen.first() {
            if now.duration_since(seen) < STRANGER_MEMORY {
                break;
            }
            self.remove(ip);
        }
        let cutoff = self.faded_cutoff(ms);
        while let Some(&(key, _, ip)) = self.by_key.first() {
            if key > cutoff {
                break;
            }
            self.remove(ip);
        }
    }

    fn get_decayed(
        &mut self,
        ip: IpAddr,
        now: Instant,
        ms: u64,
    ) -> Option<(PeerChargeTracker, Instant)> {
        let (mut charges, seen) = {
            let entry = self.entries.get(&ip)?;
            (entry.charges, entry.seen)
        };
        if now.duration_since(seen) >= STRANGER_MEMORY {
            self.remove(ip);
            return None;
        }
        charges.decay_to(ms);
        if charges.score == 0 {
            self.remove(ip);
            return None;
        }
        Some((charges, seen))
    }

    fn insert_or_replace(
        &mut self,
        ip: IpAddr,
        mut charges: PeerChargeTracker,
        seen: Instant,
        now: Instant,
        ms: u64,
    ) {
        if charges.config != self.base_charges {
            charges.rescale_for_config(self.base_charges, ms);
        } else {
            charges.decay_to(ms);
        }
        if now.duration_since(seen) >= STRANGER_MEMORY || charges.score == 0 {
            self.remove(ip);
            return;
        }
        if self.entries.contains_key(&ip) {
            self.remove(ip);
        } else if self.entries.len() >= MAX_STRANGER_IPS {
            // Drop expired and faded-to-0 entries first (O(log N) amortized).
            self.prune(now, ms);
            if self.entries.len() >= MAX_STRANGER_IPS {
                let &(min_key, _, min_ip) = self.by_key.first().unwrap();
                let cutoff = self.faded_cutoff(ms);
                let min_score = min_key.saturating_sub(cutoff);
                // Drop the lowest live score only when strictly below the new
                // entry's score; never evict an entry with a higher (or equal)
                // score to make room for a lower-score IP.
                if min_score >= charges.score {
                    return;
                }
                self.remove(min_ip);
            }
        }
        let decay_key = self.decay_key(&charges);
        self.entries.insert(
            ip,
            StrangerEntry {
                charges,
                seen,
                decay_key,
            },
        );
        self.by_key.insert((decay_key, seen, ip));
        self.by_seen.insert((seen, ip));
    }

    fn merge_retired(
        &mut self,
        ip: IpAddr,
        mut charges: PeerChargeTracker,
        carried_seen: Instant,
        now: Instant,
        ms: u64,
    ) {
        if charges.score == 0 || now.duration_since(carried_seen) >= STRANGER_MEMORY {
            return;
        }
        let mut seen = carried_seen.min(now);
        if let Some((existing, existing_seen)) = self.get_decayed(ip, now, ms) {
            if existing.score > charges.score {
                charges.score = existing.score;
            }
            seen = seen.max(existing_seen);
        }
        self.insert_or_replace(ip, charges, seen, now, ms);
    }
}

/// COB-20 (3): per-confirmed-ID carryover for members of local trust views and
/// active coin participants, preserving both the fading point balance and the
/// bounded recent live history across disconnects and COB-5 (1) replacements.
struct IdCarryover {
    ip: IpAddr,
    charges: PeerChargeTracker,
    live_votes: VecDeque<VoteDigest>,
    live_vote_set: HashSet<VoteDigest>,
    seen: Instant,
}

type IdCarryovers = BTreeMap<ValidatorId, IdCarryover>;

// Keep the IP's current score across disconnects for non-tracked strangers
// (bounded IP table, no per-IP digest list, never storing zero scores).
fn meter_stranger(
    memory: &mut StrangerCharges,
    ip: IpAddr,
    charges: &mut PeerChargeTracker,
    event: PeerCharge,
    now: Instant,
    ms: u64,
) -> ChargeResult {
    let mut existing_seen = None;
    if let Some((previous, seen)) = memory.get_decayed(ip, now, ms) {
        charges.decay_to(ms);
        let mut carried = previous;
        carried.rescale_for_config(charges.config, ms);
        if carried.score > charges.score {
            charges.score = carried.score;
        }
        existing_seen = Some(seen);
    }
    let was_over_limit = charges.is_over_limit();
    let result = charges.charge(event, ms);
    let seen = if was_over_limit {
        existing_seen.unwrap_or(now)
    } else {
        now
    };
    memory.insert_or_replace(ip, *charges, seen, now, ms);
    result
}

struct Peer {
    client: bool,
    first_received: Option<Instant>,
    confirmed: Instant,
    session: Session,
    first: Option<Vec<u8>>,
    answering: Option<(Arc<()>, u32)>,
    member_answers: PeerChargeTracker,
    stream: TcpStream,
    id: ValidatorId,
    key: Arc<PublicKey>,
    connection: Arc<()>,
    charges: PeerChargeTracker,
    live_votes: VecDeque<VoteDigest>,
    live_vote_set: HashSet<VoteDigest>,
    requests: Requests,
    incoming: FrameReader,
    frame_started: Option<Instant>,
    last_read: Instant,
    outgoing: VecDeque<Queued>,
    queued_bytes: usize,
    written: usize,
    write_started: Option<Instant>,
    last_write: Option<Instant>,
}

impl Peer {
    fn repeated_live_vote(&mut self, frame: &[u8]) -> bool {
        // Re-signing a vote does not make it new. This history affects
        // accounting only, never signature verification or delivery.
        let payload = frame
            .len()
            .saturating_sub(postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES);
        let digest = postfiat_crypto_provider::sha3_256_bytes(&frame[..payload]);
        let short: VoteDigest = digest[..16].try_into().unwrap();
        if !self.live_vote_set.insert(short) {
            return true;
        }
        if self.live_votes.len() == RECENT_LIVE_VOTES {
            self.live_vote_set
                .remove(&self.live_votes.pop_front().unwrap());
        }
        self.live_votes.push_back(short);
        false
    }

    fn meter(
        &mut self,
        event: PeerCharge,
        now: Instant,
        start: Instant,
        stranger: Option<(&mut StrangerCharges, IpAddr)>,
    ) -> ChargeResult {
        let ms = now.duration_since(start).as_millis() as u64;
        if let Some((memory, ip)) = stranger {
            meter_stranger(memory, ip, &mut self.charges, event, now, ms)
        } else {
            self.charges.charge(event, ms)
        }
    }

    fn write_once(&mut self, now: Instant, write_budget: &mut usize) -> io::Result<()> {
        while *write_budget > 0 {
            let Some(queued) = self.outgoing.front() else {
                break;
            };
            if now < queued.not_before {
                break;
            }
            self.write_started.get_or_insert(now);
            let frame = &queued.wire;
            let end = frame.len().min(self.written + *write_budget);
            let n = write_some(&mut self.stream, &frame[self.written..end])?;
            if n == 0 {
                break;
            }
            *write_budget -= n;
            self.written += n;
            self.last_write = Some(now);
            // An ongoing write keeps an idle connection alive, but
            // cannot hide a stalled partial frame in the other direction.
            if self.incoming.len() == 0 {
                self.last_read = now;
            }
            if self.written < frame.len() {
                break;
            }
            self.queued_bytes -= frame.len();
            if let Some(request) = self.outgoing.pop_front().unwrap().request {
                self.requests.sent(request, now);
            }
            self.written = 0;
            self.write_started = None;
            self.last_write = self.outgoing.front().map(|_| now);
        }
        Ok(())
    }

    fn read_once(
        &mut self,
        now: Instant,
        buf: &mut [u8; QUANTUM],
        read_budget: &mut usize,
    ) -> io::Result<Option<Vec<u8>>> {
        if let Some(frame) = self.first.take() {
            self.last_read = now;
            self.frame_started = None;
            return Ok(Some(frame));
        }
        while *read_budget > 0 {
            let before = *read_budget;
            let frame = self.incoming.read_with_budget(
                &mut self.stream,
                &mut self.session,
                buf,
                COBALT_V2_MAX_FRAME_BYTES,
                read_budget,
            )?;
            if *read_budget == before {
                return Ok(None);
            }
            self.last_read = now;
            if frame.is_some() {
                self.frame_started = None;
                return Ok(frame);
            }
            self.requests.note_peer_activity(now);
            self.frame_started.get_or_insert(now);
        }
        Ok(None)
    }
}

struct Dial {
    expected: Option<ValidatorId>,
    start: Instant,
    worker: JoinHandle<io::Result<TcpStream>>,
    cancelled: bool,
}

/// One authenticated connection per identity. Inbound handshakes, outbound
/// dials and authenticated strangers have separate bounded pools. Each member
/// has its own place regardless of how many strangers already connected.
pub struct CobaltV2Transport<'a> {
    listener: TcpListener,
    local: Identity<'a>,
    view_members: BTreeSet<ValidatorId>,
    /// COB-9 (c)-(d) / COB-20 (3): dealers and named holders of active coin
    /// keys receive K-scaled point allowances even when outside `view_members`.
    coin_participants: BTreeSet<ValidatorId>,
    keys: BTreeMap<ValidatorId, Box<PublicKey>>,
    dials: BTreeMap<SocketAddr, Dial>,
    pending: BTreeMap<SocketAddr, Handshake>,
    peers: BTreeMap<SocketAddr, Peer>,
    config: TransportConfig,
    base_charges: PeerChargeConfig,
    active_coin_keys: usize,
    start: Instant,
    scratch: Box<[u8; QUANTUM]>,
    peer_io_budget_per_poll: usize,
    priority_write_queue: VecDeque<SocketAddr>,
    priority_read_queue: VecDeque<SocketAddr>,
    stranger_write_queue: VecDeque<SocketAddr>,
    stranger_read_queue: VecDeque<SocketAddr>,
    charge_drops: u64,
    id_carryover: IdCarryovers,
    stranger_charges: StrangerCharges,
    identity_mismatches: Vec<(SocketAddr, ValidatorId)>,
}

impl<'a> CobaltV2Transport<'a> {
    pub fn bind(
        addr: SocketAddr,
        config: TransportConfig,
        chain: impl Into<Vec<u8>>,
        signer: &'a SignatureKeyPair,
        view_members: BTreeSet<impl Into<ValidatorId>>,
    ) -> io::Result<Self> {
        if config.max_handshakes == 0
            || config.queue_depth == 0
            || config.max_queued_bytes <= PREFIX + TAG_BYTES
            || config.timeout.is_zero()
            || config.idle_timeout.is_zero()
            || config.handshake_timeout.is_zero()
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        let local = Identity::new(chain.into(), signer)?;
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let base_charges = config.charges.for_coin_keys(1);
        let active_coin_keys = 1;
        let mut config = config;
        config.charges = base_charges;
        Ok(Self {
            listener,
            local,
            view_members: view_members.into_iter().map(Into::into).collect(),
            coin_participants: BTreeSet::new(),
            config,
            base_charges,
            active_coin_keys,
            keys: BTreeMap::new(),
            dials: BTreeMap::new(),
            pending: BTreeMap::new(),
            peers: BTreeMap::new(),
            start: Instant::now(),
            scratch: Box::new([0; QUANTUM]),
            peer_io_budget_per_poll: PEER_IO_BUDGET_PER_POLL,
            priority_write_queue: VecDeque::new(),
            priority_read_queue: VecDeque::new(),
            stranger_write_queue: VecDeque::new(),
            stranger_read_queue: VecDeque::new(),
            charge_drops: 0,
            id_carryover: BTreeMap::new(),
            stranger_charges: StrangerCharges::new(base_charges),
            identity_mismatches: Vec::new(),
        })
    }

    fn gets_scaled_charges(&self, id: &ValidatorId) -> bool {
        self.view_members.contains(id) || self.coin_participants.contains(id)
    }

    fn retire_untracked_carryovers(&mut self, now: Instant) {
        let ms = now.duration_since(self.start).as_millis() as u64;
        let retired: Vec<ValidatorId> = self
            .id_carryover
            .keys()
            .copied()
            .filter(|id| !self.view_members.contains(id) && !self.coin_participants.contains(id))
            .collect();
        for id in retired {
            if let Some(mut carried) = self.id_carryover.remove(&id) {
                if now.duration_since(carried.seen) >= CARRYOVER_MEMORY {
                    continue;
                }
                carried.charges.update_config(self.base_charges, ms);
                if carried.charges.score > 0 {
                    self.stranger_charges.merge_retired(
                        carried.ip,
                        carried.charges,
                        carried.seen,
                        now,
                        ms,
                    );
                }
            }
        }
    }

    pub fn set_view_members(&mut self, members: BTreeSet<impl Into<ValidatorId>>) {
        self.view_members = members.into_iter().map(Into::into).collect();
        let now = Instant::now();
        self.retire_untracked_carryovers(now);
        let mut remaining = self.config.max_strangers;
        let ms = now.duration_since(self.start).as_millis() as u64;
        let member_cfg = self.config.charges;
        let base_cfg = self.base_charges;
        let mut evicted = Vec::new();
        for (&addr, p) in &mut self.peers {
            let scaled =
                self.view_members.contains(&p.id) || self.coin_participants.contains(&p.id);
            let target = if scaled { member_cfg } else { base_cfg };
            p.charges.update_config(target, ms);
            if self.view_members.contains(&p.id) {
                continue;
            }
            if remaining == 0 {
                evicted.push(addr);
            } else {
                remaining -= 1;
            }
        }
        for addr in evicted {
            self.remove_peer(addr, now);
        }
    }

    /// COB-9 (c)-(d) / COB-20 (3): dealers and named holders of active coin
    /// keys keep the K-scaled point allowance even when outside `view_members`.
    pub fn set_coin_participants(&mut self, participants: BTreeSet<impl Into<ValidatorId>>) {
        self.coin_participants = participants.into_iter().map(Into::into).collect();
        let now = Instant::now();
        self.retire_untracked_carryovers(now);
        let ms = now.duration_since(self.start).as_millis() as u64;
        let scaled = self.config.charges;
        let base = self.base_charges;
        for peer in self.peers.values_mut() {
            let target = if self.view_members.contains(&peer.id)
                || self.coin_participants.contains(&peer.id)
            {
                scaled
            } else {
                base
            };
            peer.charges.update_config(target, ms);
        }
    }

    pub fn active_coin_keys(&self) -> usize {
        self.active_coin_keys
    }

    pub fn effective_charges(&self) -> PeerChargeConfig {
        self.config.charges
    }

    /// COB-20 (3): scale connection point allowances to the active coin-key
    /// count `K` for view members and active coin dealers/holders. Unrelated
    /// strangers and `member_answers` keep the unscaled base allowance.
    pub fn set_active_coin_keys(&mut self, active_coin_keys: usize) {
        let active_coin_keys = active_coin_keys.max(1);
        if self.active_coin_keys == active_coin_keys {
            return;
        }
        self.active_coin_keys = active_coin_keys;
        let scaled = self.base_charges.for_coin_keys(active_coin_keys);
        self.config.charges = scaled;
        let ms = Instant::now().duration_since(self.start).as_millis() as u64;
        for peer in self.peers.values_mut() {
            if self.view_members.contains(&peer.id) || self.coin_participants.contains(&peer.id) {
                peer.charges.update_config(scaled, ms);
            }
        }
        for carried in self.id_carryover.values_mut() {
            carried.charges.update_config(scaled, ms);
        }
    }

    /// Keys used only to verify forwarded portion messages. No connection
    /// ever grants a new key membership in the local trust view.
    pub fn set_known_keys<'k>(
        &mut self,
        keys: impl IntoIterator<Item = &'k PublicKey>,
    ) -> io::Result<()> {
        let mut directory = BTreeMap::new();
        for key in keys {
            let id = postfiat_consensus_cobalt::v2::wire::ValidatorId::from_public_key(key)
                .map_err(invalid)?;
            directory.insert(id.0, Box::new(*key));
        }
        self.keys = directory;
        Ok(())
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
    pub fn peers(&self) -> impl Iterator<Item = SocketAddr> + '_ {
        self.peers.keys().copied()
    }
    pub fn peer_id(&self, addr: SocketAddr) -> Option<ValidatorId> {
        self.peers.get(&addr).map(|p| p.id)
    }

    /// Opaque identity token for the currently active connection at `addr`.
    /// Changes on every disconnect/reconnect or connection replacement, even
    /// when a peer reconnects on the same `SocketAddr`.
    pub fn connection_token(&self, addr: SocketAddr) -> Option<Arc<()>> {
        self.peers.get(&addr).map(|p| p.connection.clone())
    }

    pub fn same_connection(&self, addr: SocketAddr, token: &Arc<()>) -> bool {
        self.peers
            .get(&addr)
            .is_some_and(|p| Arc::ptr_eq(&p.connection, token))
    }

    /// For cancellation only. A pending identity is not an authenticated peer.
    pub fn connection_id(&self, addr: SocketAddr) -> Option<ValidatorId> {
        self.peer_id(addr)
            .or_else(|| {
                self.pending
                    .get(&addr)
                    .and_then(|h| h.expected.or(h.remote_id))
            })
            .or_else(|| {
                self.dials
                    .get(&addr)
                    .filter(|d| !d.cancelled)
                    .and_then(|d| d.expected)
            })
    }

    pub fn open_portion_request(&self, addr: SocketAddr) -> Option<Message> {
        self.peers.get(&addr)?.requests.open_portion_request()
    }

    /// Completed replies still waiting to leave the socket. A partially
    /// queued portion is also present in the node's answer queue.
    pub fn queued_answers(&self, addr: SocketAddr) -> (usize, bool) {
        let Some(peer) = self.peers.get(&addr) else {
            return (0, false);
        };
        let mut singles = 0;
        let mut portion = peer.answering.is_some();
        for code in peer.outgoing.iter().filter_map(|q| q.answer_end) {
            if code == 24 {
                portion = true
            } else {
                singles += 1
            }
        }
        (singles, portion)
    }

    /// Includes requests queued for writing and those awaiting a reply.
    pub fn has_open_portion(&self, addr: SocketAddr) -> bool {
        self.peers
            .get(&addr)
            .is_some_and(|p| p.requests.has_open_portion())
    }

    /// std has no nonblocking TCP dial. Keep bounded timeout workers off
    /// the poll thread and only join finished dials. Cancellation never waits.
    pub fn connect(&mut self, addr: SocketAddr) -> io::Result<SocketAddr> {
        self.dial(addr, None)
    }

    pub fn connect_expected(
        &mut self,
        addr: SocketAddr,
        expected: impl Into<ValidatorId>,
    ) -> io::Result<SocketAddr> {
        self.dial(addr, Some(expected.into()))
    }

    fn dial(&mut self, addr: SocketAddr, expected: Option<ValidatorId>) -> io::Result<SocketAddr> {
        let local = self.local_addr()?;
        if expected == Some(self.local.id)
            || addr == local
            || (local.ip().is_unspecified()
                && addr.port() == local.port()
                && addr.ip().is_loopback())
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        // WouldBlock lets the runtime register a matching target for later.
        // Never use that signal for a conflicting or unidentified occupant.
        if self.peers.contains_key(&addr)
            || self.pending.contains_key(&addr)
            || self.dials.get(&addr).is_some_and(|d| !d.cancelled)
        {
            return Err(
                if expected.is_some() && self.connection_id(addr) == expected {
                    ErrorKind::WouldBlock
                } else {
                    ErrorKind::AddrInUse
                }
                .into(),
            );
        }
        if let Some(id) = expected {
            if self.peers.values().any(|p| p.id == id)
                || self
                    .dials
                    .values()
                    .any(|d| !d.cancelled && d.expected == Some(id))
                || self.pending.values().any(|h| h.expected == Some(id))
            {
                return Err(ErrorKind::WouldBlock.into());
            }
        }
        if self.dials.len() + self.pending.values().filter(|p| p.client).count()
            >= self.config.max_handshakes
            || self.dials.contains_key(&addr)
        {
            return Err(ErrorKind::WouldBlock.into());
        }
        let start = Instant::now();
        let timeout = self.config.handshake_timeout;
        let worker = std::thread::Builder::new()
            .name("cobalt-dial".into())
            .spawn(move || TcpStream::connect_timeout(&addr, timeout))?;
        self.dials.insert(
            addr,
            Dial {
                expected,
                start,
                worker,
                cancelled: false,
            },
        );
        Ok(addr)
    }

    pub fn disconnect(&mut self, addr: SocketAddr) {
        if let Some(dial) = self.dials.get_mut(&addr) {
            dial.cancelled = true;
        }
        self.pending.remove(&addr);
        self.remove_peer(addr, Instant::now());
    }

    /// Cancel all known paths for an identity, including handshakes which
    /// have learned the remote key but have not received confirmation yet.
    pub fn disconnect_id(&mut self, id: ValidatorId) {
        for dial in self.dials.values_mut().filter(|d| d.expected == Some(id)) {
            dial.cancelled = true;
        }
        self.pending
            .retain(|_, h| h.expected != Some(id) && h.remote_id != Some(id));
        if let Some((&addr, _)) = self.peers.iter().find(|(_, p)| p.id == id) {
            self.remove_peer(addr, Instant::now());
        }
    }

    pub fn is_member(&self, id: ValidatorId) -> bool {
        self.view_members.contains(&id)
    }

    /// True for members of local trust views and active coin participants,
    /// whose COB-20 (3) balance and live history are keyed by confirmed ID.
    pub fn is_tracked_peer(&self, id: ValidatorId) -> bool {
        self.gets_scaled_charges(&id)
    }

    fn forget_peer_from_queues(&mut self, addr: SocketAddr) {
        self.priority_write_queue.retain(|&a| a != addr);
        self.priority_read_queue.retain(|&a| a != addr);
        self.stranger_write_queue.retain(|&a| a != addr);
        self.stranger_read_queue.retain(|&a| a != addr);
    }

    fn remove_peer(&mut self, addr: SocketAddr, now: Instant) {
        self.forget_peer_from_queues(addr);
        if let Some(mut peer) = self.peers.remove(&addr) {
            let ms = now.duration_since(self.start).as_millis() as u64;
            if self.gets_scaled_charges(&peer.id) {
                peer.charges.decay_to(ms);
                self.id_carryover.insert(
                    peer.id,
                    IdCarryover {
                        ip: addr.ip().to_canonical(),
                        charges: peer.charges,
                        live_votes: peer.live_votes,
                        live_vote_set: peer.live_vote_set,
                        seen: now,
                    },
                );
            } else {
                peer.meter(
                    PeerCharge::Requested,
                    now,
                    self.start,
                    Some((&mut self.stranger_charges, addr.ip().to_canonical())),
                );
            }
        }
    }

    fn accept(&mut self, now: Instant) -> io::Result<()> {
        for _ in 0..16 {
            match self.listener.accept() {
                Ok((stream, addr)) => {
                    if self.pending.contains_key(&addr) || self.peers.contains_key(&addr) {
                        continue;
                    }
                    let Ok(h) = Handshake::new(stream, now, false, None, &self.local) else {
                        continue;
                    };
                    // Partial keys have no priority over an arriving socket.
                    let inbound = self.pending.iter().filter(|(_, h)| !h.client);
                    if inbound.clone().count() >= self.config.max_handshakes {
                        let Some((&oldest, _)) = inbound
                            .filter(|(_, h)| h.progress_stage() == 0)
                            .min_by_key(|(_, h)| h.start)
                        else {
                            continue;
                        };
                        self.pending.remove(&oldest);
                    }
                    self.pending.insert(addr, h);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::Interrupted | ErrorKind::ConnectionAborted
                    ) =>
                {
                    continue
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Pinned dials rejected for a different identity during the last poll.
    pub fn take_identity_mismatches(
        &mut self,
    ) -> impl Iterator<Item = (SocketAddr, ValidatorId)> + '_ {
        self.identity_mismatches.drain(..)
    }

    fn authenticate(&mut self, now: Instant) {
        self.identity_mismatches.clear();
        let finished: Vec<_> = self
            .dials
            .iter()
            .filter_map(|(&addr, d)| d.worker.is_finished().then_some(addr))
            .collect();
        for addr in finished {
            let dial = self.dials.remove(&addr).unwrap();
            if dial.cancelled || now.duration_since(dial.start) >= self.config.handshake_timeout {
                continue;
            }
            if let Ok(Ok(stream)) = dial.worker.join() {
                if let Ok(h) = Handshake::new(stream, dial.start, true, dial.expected, &self.local)
                {
                    self.pending.insert(addr, h);
                }
            }
        }
        let mut ready = Vec::new();
        self.pending.retain(|&addr, h| {
            if h.expired(now, self.config.handshake_timeout) {
                return false;
            }
            match h.advance(&self.local, &mut self.scratch, now) {
                Ok(Some(peer)) => ready.push((addr, peer)),
                Ok(None) => {}
                Err(e) => {
                    if e.kind() == ErrorKind::PermissionDenied {
                        if let Some(expected) = h.expected {
                            self.identity_mismatches.push((addr, expected));
                        }
                    }
                    return false;
                }
            }
            true
        });
        for (addr, peer) in ready {
            let h = self.pending.remove(&addr).unwrap();
            let id = peer.id;
            let member = self.view_members.contains(&id);
            let tracked = self.gets_scaled_charges(&id);
            let target_cfg = if tracked {
                self.config.charges
            } else {
                self.base_charges
            };
            let ip = addr.ip().to_canonical();
            let ms = now.duration_since(self.start).as_millis() as u64;

            let existing = self
                .peers
                .iter()
                .find(|(_, p)| p.id == id)
                .map(|(&old_addr, old)| (old_addr, old.client, old.confirmed, old.first_received));
            if let Some((_, old_client, old_confirmed, old_first_received)) = existing {
                // COB-5 (1): our outbound handshake has no protected
                // confirmation yet. Only a confirmed inbound may replace.
                if h.client {
                    continue;
                }
                let simultaneous = old_client
                    && (h.start <= old_confirmed || old_first_received.is_none_or(|t| h.start < t));
                if simultaneous && self.local.id < id {
                    continue;
                }
            }

            // COB-20 (3): reject while balance exceeds the limit without adding
            // points or mutating `seen`, keyed by confirmed ID for view members
            // and active coin participants and by IP for everyone else.
            if !tracked {
                if let Some((previous, _)) = self.stranger_charges.get_decayed(ip, now, ms) {
                    let mut check = previous;
                    check.rescale_for_config(target_cfg, ms);
                    if check.is_over_limit() {
                        self.charge_drops += 1;
                        continue;
                    }
                }
            } else if existing.is_none() {
                if let Some(carried) = self.id_carryover.get_mut(&id) {
                    if now.duration_since(carried.seen) < CARRYOVER_MEMORY {
                        carried.charges.update_config(target_cfg, ms);
                        if carried.charges.is_over_limit() {
                            self.charge_drops += 1;
                            continue;
                        }
                    }
                }
            }

            if existing.is_none()
                && !member
                && self
                    .peers
                    .values()
                    .filter(|p| !self.view_members.contains(&p.id))
                    .count()
                    >= self.config.max_strangers
            {
                continue;
            }

            if let Some((old_addr, ..)) = existing {
                self.remove_peer(old_addr, now);
            }

            let mut charges = PeerChargeTracker::new(target_cfg);
            let mut live_votes = VecDeque::new();
            let mut live_vote_set = HashSet::new();
            if tracked {
                if let Some(mut carried) = self.id_carryover.remove(&id) {
                    if now.duration_since(carried.seen) < CARRYOVER_MEMORY {
                        carried.charges.update_config(target_cfg, ms);
                        if carried.charges.is_over_limit() {
                            self.id_carryover.insert(id, carried);
                            self.charge_drops += 1;
                            continue;
                        }
                        charges = carried.charges;
                        live_votes = carried.live_votes;
                        live_vote_set = carried.live_vote_set;
                    }
                }
            } else if let Some((previous, _)) = self.stranger_charges.get_decayed(ip, now, ms) {
                charges = previous;
                charges.rescale_for_config(target_cfg, ms);
                if charges.is_over_limit() {
                    self.charge_drops += 1;
                    continue;
                }
            }

            self.forget_peer_from_queues(addr);
            self.peers.insert(
                addr,
                Peer {
                    stream: h.stream,
                    client: h.client,
                    first_received: peer.first.is_some().then_some(now),
                    confirmed: now,
                    id,
                    key: peer.key,
                    session: peer.session,
                    first: peer.first,
                    answering: None,
                    member_answers: PeerChargeTracker::new(self.base_charges),
                    connection: Arc::new(()),
                    charges,
                    live_votes,
                    live_vote_set,
                    requests: Requests::default(),
                    incoming: FrameReader::default(),
                    frame_started: None,
                    last_read: now,
                    outgoing: VecDeque::new(),
                    queued_bytes: 0,
                    written: 0,
                    write_started: None,
                    last_write: None,
                },
            );
        }
    }

    /// Only authenticated sockets can queue frames. WouldBlock never
    /// consumes a partial frame or charges for an answer not queued.
    pub fn try_send(&mut self, addr: SocketAddr, frame: &[u8]) -> io::Result<()> {
        self.enqueue(addr, frame, None)
    }

    pub fn try_send_answer(&mut self, request: &ReceivedFrame, frame: &[u8]) -> io::Result<()> {
        self.enqueue(request.addr, frame, Some(request))
    }

    fn enqueue(
        &mut self,
        addr: SocketAddr,
        frame: &[u8],
        answer: Option<&ReceivedFrame>,
    ) -> io::Result<()> {
        let prefix = frame.get(..PREFIX).ok_or(ErrorKind::UnexpectedEof)?;
        if body_len(prefix)? != frame.len() - PREFIX {
            return Err(ErrorKind::InvalidData.into());
        }
        let peer = self.peers.get_mut(&addr).ok_or(ErrorKind::NotConnected)?;
        if answer.is_some_and(|n| !Arc::ptr_eq(&n.connection, &peer.connection)) {
            return Err(ErrorKind::NotConnected.into());
        }
        let size = frame.len() + TAG_BYTES;
        if peer.outgoing.len() >= self.config.queue_depth
            || size > self.config.max_queued_bytes - peer.queued_bytes
        {
            return Err(ErrorKind::WouldBlock.into());
        }
        let now = Instant::now();
        let ms = now.duration_since(self.start).as_millis() as u64;
        let mut not_before = now;
        let mut answering = None;
        if let Some((delivery, left)) = &peer.answering {
            if !answer.is_some_and(|a| Arc::ptr_eq(&a.delivery, delivery)) {
                return Err(ErrorKind::WouldBlock.into());
            }
            if !matches!(
                requests::kind(frame, &self.local.chain),
                Some(1..=13 | 15 | 16)
            ) {
                return Err(ErrorKind::InvalidData.into());
            }
            if *left > 1 {
                answering = Some((delivery.clone(), left - 1));
            }
        } else if let Some(a) =
            answer.filter(|a| requests::kind(&a.frame, &self.local.chain) == Some(24))
        {
            let header = Message::decode(frame, Some(&self.local.signer.public_key), &|_| false)
                .map_err(invalid)?;
            let MessageBody::Portion { count, .. } = header.body else {
                return Err(ErrorKind::InvalidData.into());
            };
            if count > 0 {
                answering = Some((a.delivery.clone(), count));
            }
        }
        if let Some(a) = answer {
            let cost = PeerCharge::AnswerBytes(size);
            let member = self.view_members.contains(&peer.id);
            let tracked = member || self.coin_participants.contains(&peer.id);
            if member && requests::is_portion_resume(&a.frame, &self.local.chain) {
                // Pace members' catch-up separately from invalid traffic.
                // Each queued answer waits for its excess points to decay.
                let meter = &mut peer.member_answers;
                if meter.charge_pacer(cost, ms) == ChargeResult::ShouldDrop {
                    let excess = meter.score - u128::from(meter.config.drop_threshold) * 1000;
                    let delay = excess.div_ceil(u128::from(meter.config.decay_per_sec.max(1)));
                    not_before += Duration::from_millis(delay.min(u128::from(u64::MAX)) as u64)
                        .min(self.config.timeout / 2);
                }
            } else if peer.meter(
                cost,
                now,
                self.start,
                (!tracked).then_some((&mut self.stranger_charges, addr.ip().to_canonical())),
            ) == ChargeResult::ShouldDrop
            {
                self.remove_peer(addr, now);
                self.charge_drops += 1;
                return Err(ErrorKind::ConnectionAborted.into());
            }
        }
        let request = peer.requests.queue(frame, &self.local, peer.id)?;
        let wire = match peer.session.seal(frame) {
            Ok(wire) => wire,
            Err(e) => {
                self.remove_peer(addr, now);
                return Err(e);
            }
        };
        peer.answering = answering;
        peer.queued_bytes += size;
        peer.outgoing.push_back(Queued {
            wire,
            request,
            not_before,
            answer_end: answer
                .filter(|_| peer.answering.is_none())
                .and_then(|a| requests::kind(&a.frame, &self.local.chain)),
        });
        peer.last_write.get_or_insert(now);
        Ok(())
    }

    pub fn charge_drops(&self) -> u64 {
        self.charge_drops
    }

    /// Apply the node's classification. Requested duplicates are free.
    /// Live SHARE and COIN already paid Valid, even if a portion won the race.
    /// Invalid signatures and malformed bodies are always chargeable.
    pub fn charge(
        &mut self,
        received: &ReceivedFrame,
        event: PeerCharge,
    ) -> io::Result<ChargeResult> {
        let peer = self
            .peers
            .get_mut(&received.addr)
            .filter(|p| Arc::ptr_eq(&p.connection, &received.connection))
            .ok_or(ErrorKind::NotConnected)?;
        let tracked =
            self.view_members.contains(&peer.id) || self.coin_participants.contains(&peer.id);
        let event = match event {
            PeerCharge::Valid if !received.deferred_charge => PeerCharge::Requested,
            PeerCharge::Duplicate if received.requested => PeerCharge::Requested,
            // COB-20 (3): tracked IDs carry recent live history across
            // disconnects and replacements, so only repeated live sends incur
            // DuplicateBytes (first live copy already paid Valid). Everyone
            // else has no per-IP digest list and is charged directly on any
            // unsolicited duplicate of a stored frame.
            PeerCharge::Duplicate if tracked && !received.repeated_live => PeerCharge::Requested,
            PeerCharge::Duplicate => PeerCharge::DuplicateBytes(received.frame.len()),
            other => other,
        };
        let now = Instant::now();
        let result = peer.meter(
            event,
            now,
            self.start,
            (!tracked).then_some((
                &mut self.stranger_charges,
                received.addr.ip().to_canonical(),
            )),
        );
        if result == ChargeResult::ShouldDrop {
            self.remove_peer(received.addr, now);
            self.charge_drops += 1;
        }
        Ok(result)
    }

    pub fn poll(&mut self) -> io::Result<Vec<ReceivedFrame>> {
        self.poll_at(Instant::now())
    }

    /// Apply the COB-20 window to non-coin member gossip. Unsolicited
    /// SHARE and COIN always pay the ordinary point, even when discarded.
    pub fn poll_for(&mut self, engine: &SlotsEngine<'_>) -> io::Result<Vec<ReceivedFrame>> {
        self.poll_for_with_check_times(engine, |_, _| {})
    }

    /// Observe the signer and T of verified CHECKs that may fall outside
    /// the local log window, from both discarded gossip and signed portions.
    /// Observation never changes admission or charging.
    pub fn poll_for_with_check_times(
        &mut self,
        engine: &SlotsEngine<'_>,
        mut observe: impl FnMut(ValidatorId, u64),
    ) -> io::Result<Vec<ReceivedFrame>> {
        self.poll_inner(Instant::now(), Some(engine), &mut observe)
    }

    fn poll_at(&mut self, now: Instant) -> io::Result<Vec<ReceivedFrame>> {
        self.poll_inner(now, None, &mut |_, _| {})
    }

    fn poll_inner(
        &mut self,
        now: Instant,
        engine: Option<&SlotsEngine<'_>>,
        observe: &mut dyn FnMut(ValidatorId, u64),
    ) -> io::Result<Vec<ReceivedFrame>> {
        let ms = now.duration_since(self.start).as_millis() as u64;
        self.stranger_charges.prune(now, ms);
        self.id_carryover
            .retain(|_, carried| now.duration_since(carried.seen) < CARRYOVER_MEMORY);
        self.accept(now)?;
        let mut received = Vec::new();
        let mut disconnected = BTreeSet::new();
        let mut priority_addrs = Vec::new();
        let mut other_addrs = Vec::new();
        for (&addr, p) in &self.peers {
            let in_frame = p.incoming.len() > 0;
            let read_limit = if in_frame {
                self.config.timeout
            } else {
                self.config.idle_timeout
            };
            let read_total_expired = p.frame_started.is_some_and(|started| {
                now.duration_since(started)
                    >= frame_total_timeout(
                        self.config.timeout,
                        p.incoming.declared_len().unwrap_or(0),
                    )
            });
            let write_total_expired = p.write_started.is_some_and(|started| {
                let declared = p
                    .outgoing
                    .front()
                    .map_or(0, |q| q.wire.len().saturating_sub(PREFIX + TAG_BYTES));
                now.duration_since(started) >= frame_total_timeout(self.config.timeout, declared)
            });
            // COB-5 (1) governs a partial frame, including a requested one.
            if (!in_frame && p.requests.expired(now, self.config.timeout))
                || now.duration_since(p.last_read) >= read_limit
                || read_total_expired
                || write_total_expired
                || p.last_write
                    .is_some_and(|t| now.duration_since(t) >= self.config.timeout)
            {
                disconnected.insert(addr);
                continue;
            }
            // COB-9 (c)-(d): dealers and active coin holders outside view_members
            // still belong in the priority service class (`gets_scaled_charges`),
            // while member-only charges below keep using `view_members`.
            if self.gets_scaled_charges(&p.id) {
                priority_addrs.push(addr);
            } else {
                other_addrs.push(addr);
            }
        }

        // 1. Write pass: separate write budget and FIFO queue per class,
        // reserving a slice for strangers so they can always progress.
        let peer_io_limit = self.peer_io_budget_per_poll;
        let mut pw_queue = std::mem::take(&mut self.priority_write_queue);
        let mut sw_queue = std::mem::take(&mut self.stranger_write_queue);
        run_two_class_budgeted_pass(
            &priority_addrs,
            &other_addrs,
            &mut pw_queue,
            &mut sw_queue,
            POLL_WRITE_BUDGET,
            None,
            peer_io_limit,
            |addr, peer_cap, _recv_rem, _is_priority| {
                if disconnected.contains(&addr) {
                    return TurnResult::Disconnected {
                        io_used: 0,
                        received_bytes: 0,
                    };
                }
                if peer_cap == 0 {
                    return TurnResult::Exhausted;
                }
                let p = self.peers.get_mut(&addr).unwrap();
                let mut peer_write_budget = peer_cap;
                let write_res = p.write_once(now, &mut peer_write_budget);
                let io_used = peer_cap - peer_write_budget;
                if write_res.is_err() {
                    disconnected.insert(addr);
                    TurnResult::Disconnected {
                        io_used,
                        received_bytes: 0,
                    }
                } else {
                    TurnResult::Served {
                        io_used,
                        received_bytes: 0,
                    }
                }
            },
        );
        self.priority_write_queue = pw_queue;
        self.stranger_write_queue = sw_queue;

        // 2. Read pass: separate read I/O and received-bytes budgets and FIFO
        // queues per class, independent of the write pass.
        let mut pr_queue = std::mem::take(&mut self.priority_read_queue);
        let mut sr_queue = std::mem::take(&mut self.stranger_read_queue);
        run_two_class_budgeted_pass(
            &priority_addrs,
            &other_addrs,
            &mut pr_queue,
            &mut sr_queue,
            POLL_READ_BUDGET,
            Some(POLL_RECEIVED_BYTES_BUDGET),
            peer_io_limit,
            |addr, peer_cap, recv_rem, _is_priority| {
                if disconnected.contains(&addr) {
                    return TurnResult::Disconnected {
                        io_used: 0,
                        received_bytes: 0,
                    };
                }
                let p = self.peers.get_mut(&addr).unwrap();
                if peer_cap == 0 && p.first.is_none() {
                    return TurnResult::Exhausted;
                }
                let member = self.view_members.contains(&p.id);
                let tracked = member || self.coin_participants.contains(&p.id);
                // Drain a bounded burst of small votes when a validator is
                // consuming them as one atomic batch. Share one read budget across
                // the inner loop and cap total bytes queued in `received`.
                let mut peer_read_budget = peer_cap;
                let mut peer_received = 0usize;
                let mut budget = QUANTUM;
                let mut peer_disconnected = false;
                for _ in 0..8 {
                    if peer_received >= recv_rem {
                        break;
                    }
                    if peer_read_budget == 0 && p.first.is_none() {
                        break;
                    }
                    let read = p.read_once(now, &mut self.scratch, &mut peer_read_budget);
                    match read {
                        Ok(Some(frame)) => {
                            p.first_received.get_or_insert(now);
                            let Ok(reply) = p.requests.consume(
                                &frame,
                                &self.local,
                                (p.id, &p.key),
                                &self.keys,
                                engine,
                            ) else {
                                disconnected.insert(addr);
                                peer_disconnected = true;
                                break;
                            };
                            // A frame in progress may finish under COB-5 (1). Only
                            // a verified PORTION starts the inter-frame deadline.
                            p.requests.note_peer_activity(now);
                            if p.requests.expired(now, self.config.timeout) {
                                disconnected.insert(addr);
                                peer_disconnected = true;
                                break;
                            }
                            let requested =
                                matches!(reply, Reply::Single(..) | Reply::Portion { .. });
                            let (answered, portion_complete, next_request, checked) = match reply {
                                Reply::Single(target, checked) => {
                                    (Some(target), false, None, Some(checked))
                                }
                                Reply::Portion {
                                    complete,
                                    next,
                                    item,
                                } => match item {
                                    PortionFrame::Checked(checked) => {
                                        let msg = checked.message();
                                        if let MessageBody::Check { time, .. } = msg.body {
                                            observe(msg.sender.0, time);
                                        }
                                        (None, complete, next.map(|m| *m), Some(checked))
                                    }
                                    PortionFrame::StoredCheck { sender, time } => {
                                        observe(sender.0, time);
                                        (None, complete, next.map(|m| *m), None)
                                    }
                                },
                                Reply::Coin(checked) => (None, false, None, Some(checked)),
                                Reply::Other => (None, false, None, None),
                            };
                            let live_vote = !requested
                                && matches!(
                                    requests::kind(&frame, &self.local.chain),
                                    Some(1..=13)
                                );
                            if member && live_vote {
                                if let Some(msg) = engine.and_then(|n| {
                                    n.discarded_gossip(
                                        postfiat_consensus_cobalt::v2::wire::ValidatorId(p.id),
                                        &frame,
                                    )
                                }) {
                                    if let MessageBody::Check { time, .. } = msg.body {
                                        observe(msg.sender.0, time);
                                    }
                                    budget = budget.saturating_sub(frame.len());
                                    if budget == 0 {
                                        break;
                                    }
                                    continue;
                                }
                            }
                            let resuming =
                                member && requests::is_portion_resume(&frame, &self.local.chain);
                            if resuming {
                                p.member_answers.charge_pacer(PeerCharge::Valid, ms);
                            }
                            // The engine is immutable for this whole poll. Another
                            // connection (or a portion) can fill the same signer's
                            // budget before the node reaches this frame.
                            let deferred_charge =
                                engine.is_some() && live_vote && member && !received.is_empty();
                            let charge = if requested || resuming || deferred_charge {
                                PeerCharge::Requested
                            } else {
                                PeerCharge::Valid
                            };
                            if p.meter(
                                charge,
                                now,
                                self.start,
                                (!tracked).then_some((
                                    &mut self.stranger_charges,
                                    addr.ip().to_canonical(),
                                )),
                            ) == ChargeResult::ShouldDrop
                            {
                                self.charge_drops += 1;
                                disconnected.insert(addr);
                                peer_disconnected = true;
                                break;
                            }
                            peer_received = peer_received.saturating_add(frame.len());
                            budget = budget.saturating_sub(frame.len());
                            let drain = engine.is_some()
                                && !portion_complete
                                && budget > 0
                                && peer_received < recv_rem
                                && matches!(
                                    requests::kind(&frame, &self.local.chain),
                                    Some(1..=13 | 15 | 16)
                                );
                            received.push(ReceivedFrame {
                                repeated_live: live_vote && p.repeated_live_vote(&frame),
                                addr,
                                peer_id: p.id,
                                peer_key: p.key.clone(),
                                frame,
                                requested,
                                deferred_charge,
                                checked,
                                answered,
                                portion_complete,
                                next_request,
                                delivery: Arc::new(()),
                                connection: p.connection.clone(),
                            });
                            if !drain {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(_) => {
                            disconnected.insert(addr);
                            peer_disconnected = true;
                            break;
                        }
                    }
                }
                if peer_disconnected {
                    TurnResult::Disconnected {
                        io_used: peer_cap - peer_read_budget,
                        received_bytes: peer_received,
                    }
                } else {
                    TurnResult::Served {
                        io_used: peer_cap - peer_read_budget,
                        received_bytes: peer_received,
                    }
                }
            },
        );
        self.priority_read_queue = pr_queue;
        self.stranger_read_queue = sr_queue;
        for addr in disconnected {
            self.remove_peer(addr, now);
        }
        // Retire closed sockets before deciding whether a newly
        // authenticated dial would displace a standing connection.
        self.authenticate(now);
        Ok(received)
    }
}
