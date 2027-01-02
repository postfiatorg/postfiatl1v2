//! Single-writer Cobalt v2 validator. Drive TCP with `poll`; clock, finality,
//! operator decisions and optional coin configuration are explicit inputs. Drop and reopen on a
//! persistence error, including an ambiguous error after rename.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use postfiat_consensus_cobalt::v2::{
    binary::CoinDecision,
    coin::{CoinKeySpec, CoinWait},
    slots::{
        GenesisConfig, Outbound, SlotsEngine, StoredState, ValueCoins, DEFAULT_MAX_CLOCK_JUMP_MS,
        MAX_CHECKS_PER_BATCH,
    },
    sync::DEFAULT_GET_MESSAGES_PORTION_BYTES,
    value::ValueCoinDecision,
    view::{view_change_report, ViewLinkImpact},
    wire::{
        Amendment, CheckCoinKey, Digest, Error, MessageBody, PublicKey, SignedTrustView, TrustView,
        ValidatorId, Value,
    },
};
use postfiat_crypto_provider::{sha3_256_bytes, SignatureKeyPair, ML_DSA_87_SIGNATURE_BYTES};
use postfiat_network::cobalt_v2::{
    ChargeResult, CobaltV2Transport, PeerCharge, ReceivedFrame, SingleTarget, TransportConfig,
    MAX_OPEN_SINGLES,
};
use postfiat_storage::cobalt_v2_store::{CobaltV2DiskStore, CobaltV2Snapshot, Value as DiskValue};
use serde::{Deserialize, Serialize};

fn invalid(error: Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

// Local v1 snapshot records, all integers big endian. The outer map gives
// the slot. Tag 0: question, binary round, bit, frozen bit. Tag 1: value
// round, 48-byte coin, frozen Appendix A value. Never re-rank on reload.
fn encode_coins(coins: ValueCoins) -> Vec<Vec<u8>> {
    let mut records = Vec::new();
    for (question, d) in coins.binary {
        let mut record = vec![0];
        record.extend(question.to_be_bytes());
        record.extend(d.round.to_be_bytes());
        record.extend([d.coin as u8, d.est as u8]);
        records.push(record);
    }
    for d in coins.value {
        let mut record = vec![1];
        record.extend(d.round.to_be_bytes());
        record.extend(d.coin);
        record.extend(d.est.encode());
        records.push(record);
    }
    records
}

fn decode_coins(records: &[Vec<u8>]) -> Result<ValueCoins, Error> {
    let mut coins = ValueCoins::default();
    if records.is_empty() {
        return Err(Error::InconsistentLog);
    }
    for bytes in records {
        // Check exact widths before slicing.
        match bytes.as_slice() {
            [0, ..] if bytes.len() == 11 && coins.value.is_empty() => {
                if bytes[9] > 1 || bytes[10] > 1 {
                    return Err(Error::InvalidBit);
                }
                coins.binary.push((
                    u32::from_be_bytes(bytes[1..5].try_into().unwrap()),
                    CoinDecision {
                        round: u32::from_be_bytes(bytes[5..9].try_into().unwrap()),
                        coin: bytes[9] != 0,
                        est: bytes[10] != 0,
                    },
                ));
            }
            [1, ..] if bytes.len() == 109 => {
                coins.value.push(ValueCoinDecision {
                    round: u32::from_be_bytes(bytes[1..5].try_into().unwrap()),
                    coin: bytes[5..53].try_into().unwrap(),
                    est: Value {
                        amendment_digest: Digest(bytes[53..101].try_into().unwrap()),
                        time: u64::from_be_bytes(bytes[101..].try_into().unwrap()),
                    },
                });
            }
            _ => return Err(Error::InconsistentLog),
        }
    }
    Ok(coins)
}

pub fn encode_snapshot(state: StoredState) -> Result<CobaltV2Snapshot, Error> {
    Ok(CobaltV2Snapshot {
        frames: state.stored_frames,
        coins: state
            .stored_coins
            .into_iter()
            .map(|(k, c)| (k, encode_coins(c)))
            .collect(),
        views: state.views.iter().map(TrustView::encode).collect(),
        signed_views: state
            .signed_views
            .values()
            .map(SignedTrustView::encode)
            .collect(),
        known_keys: state.known_keys.values().map(|pk| pk.to_vec()).collect(),
        operator_yeses: state
            .operator_yeses
            .iter()
            .map(Amendment::encode)
            .collect::<Result<_, _>>()?,
        retained_texts: state
            .retained_texts
            .values()
            .map(Amendment::encode)
            .collect::<Result<_, _>>()?,
        used_through: state.used_through,
        pending: state.pending.into_iter().map(|(k, d)| (k, d.0)).collect(),
        slots_with_valid_value: state.slots_with_valid_value,
        final_block_z: state.final_block_z,
        final_block_x: state.final_x_ms,
        listed_amendments: state
            .listed_amendments
            .into_iter()
            .map(|(k, v)| (k, (v.amendment_digest.0, v.time)))
            .collect(),
        pruned_slots: state
            .pruned_slots
            .into_iter()
            .map(|(slot, (v, round))| {
                let value = DiskValue {
                    amendment_digest: v.amendment_digest.0,
                    time: v.time,
                };
                (slot, (value, round))
            })
            .collect(),
        pruned_checks_through: state.pruned_checks_through,
        last_pruned_check: state.last_pruned_check,
    })
}

fn unsigned_view(bytes: &[u8]) -> Result<TrustView, Error> {
    let end = bytes
        .len()
        .checked_sub(ML_DSA_87_SIGNATURE_BYTES)
        .ok_or(Error::Length)?;
    TrustView::decode(&bytes[..end])
}

pub fn decode_snapshot(
    snapshot: CobaltV2Snapshot,
    check: CheckCoinKey<'_>,
) -> Result<StoredState, Error> {
    if !snapshot.pending.is_sorted_by(|a, b| a < b) {
        return Err(Error::InconsistentLog);
    }
    let mut known_keys = BTreeMap::new();
    for bytes in snapshot.known_keys {
        let id = ValidatorId::from_public_key(&bytes)?;
        let key: Box<PublicKey> = bytes
            .into_boxed_slice()
            .try_into()
            .map_err(|_| Error::InvalidKey)?;
        if known_keys.insert(id, key).is_some() {
            return Err(Error::InconsistentLog);
        }
    }
    let mut signed_views = BTreeMap::new();
    for bytes in snapshot.signed_views {
        let id = unsigned_view(&bytes)?.owner;
        let pk = known_keys.get(&id).ok_or(Error::WrongSigner)?;
        let signed = SignedTrustView::decode(&bytes, pk.as_ref())?;
        if signed_views.insert(id, signed).is_some() {
            return Err(Error::InconsistentLog);
        }
    }
    let mut retained_texts = BTreeMap::new();
    for bytes in snapshot.retained_texts {
        let text = Amendment::decode(&bytes, check)?;
        if retained_texts.insert(text.digest()?, text).is_some() {
            return Err(Error::InconsistentLog);
        }
    }
    Ok(StoredState {
        views: snapshot
            .views
            .iter()
            .map(|b| TrustView::decode(b))
            .collect::<Result<_, _>>()?,
        known_keys,
        signed_views,
        retained_texts,
        stored_frames: snapshot.frames,
        stored_coins: snapshot
            .coins
            .into_iter()
            .map(|(k, c)| Ok((k, decode_coins(&c)?)))
            .collect::<Result<_, Error>>()?,
        operator_yeses: snapshot
            .operator_yeses
            .iter()
            .map(|b| Amendment::decode(b, check))
            .collect::<Result<_, _>>()?,
        used_through: snapshot.used_through,
        pending: snapshot
            .pending
            .into_iter()
            .map(|(k, d)| (k, Digest(d)))
            .collect(),
        slots_with_valid_value: snapshot.slots_with_valid_value,
        final_block_z: snapshot.final_block_z,
        final_x_ms: snapshot.final_block_x,
        listed_amendments: snapshot
            .listed_amendments
            .into_iter()
            .map(|(k, (digest, time))| {
                (
                    k,
                    Value {
                        amendment_digest: Digest(digest),
                        time,
                    },
                )
            })
            .collect(),
        pruned_slots: snapshot
            .pruned_slots
            .into_iter()
            .map(|(slot, (v, round))| {
                let value = Value {
                    amendment_digest: Digest(v.amendment_digest),
                    time: v.time,
                };
                (slot, (value, round))
            })
            .collect(),
        pruned_checks_through: snapshot.pruned_checks_through,
        last_pruned_check: snapshot.last_pruned_check,
    })
}

pub struct CoinNodeConfig {
    pub specs: Vec<CoinKeySpec>,
    pub store: crate::cobalt_v2_coin_store::CoinSecretStore,
}

pub const NEVER_RESTORE_OLD_STORE_WARNING: &str =
    "Never restore an older Cobalt store or backup under the same validator ID.";
pub const MAX_IN_FLIGHT_TEXTS: usize = 8;

pub struct NodeConfig {
    pub initial_now_ms: Option<u64>,
    pub max_clock_jump_ms: u64,
    pub portion_max_bytes: usize,
    pub coin: Option<CoinNodeConfig>,
    pub bind: SocketAddr,
    pub transport: TransportConfig,
    pub sync_interval: Duration,
    pub view: TrustView,
    pub genesis: GenesisConfig,
    pub known_keys: Vec<PublicKey>,
}

impl NodeConfig {
    pub(crate) fn coin_key_check<'a>(&self, check: CheckCoinKey<'a>) -> CheckCoinKey<'a> {
        if self.coin.is_some() {
            &postfiat_consensus_cobalt::v2::wire::check_cobalt_coin_key
        } else {
            check
        }
    }

    pub fn new(bind: SocketAddr, view: TrustView, genesis: GenesisConfig) -> Self {
        Self {
            initial_now_ms: None,
            max_clock_jump_ms: DEFAULT_MAX_CLOCK_JUMP_MS,
            portion_max_bytes: DEFAULT_GET_MESSAGES_PORTION_BYTES,
            bind,
            coin: None,
            view,
            genesis,
            known_keys: Vec::new(),
            sync_interval: Duration::from_secs(10),
            transport: TransportConfig::default(),
        }
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Traffic {
    pub sent: BTreeMap<u8, u64>,
    pub sync_answers: BTreeMap<u8, u64>,
    pub received: BTreeMap<u8, u64>,
    pub duplicates: u64,
    pub malformed: u64,
    pub bad_signatures: u64,
    pub unsolicited: u64,
    pub charge_drops: u64,
    pub disconnects: u64,
    pub backpressure: u64,
    pub resumed_portions: u64,
    pub continued_portions: u64,
    pub peak_text_fetches: usize,
}

pub type CommitHook<'a> = Box<dyn FnMut(&CobaltV2Snapshot, &[Outbound]) + 'a>;

/// Appendix A (`GET-MESSAGES`): per-connection memory duration for stored
/// `CHECK` message digests omitted from `Start` 0 and 1 answers.
const CHECK_MEMORY_TTL: Duration = Duration::from_secs(60);
/// Appendix A (`GET-MESSAGES`): fixed upper bound on remembered stored `CHECK`
/// digests per open connection; oldest entries are evicted first on overflow.
const MAX_REMEMBERED_CHECKS_PER_PEER: usize = 4096;

struct RecentChecks {
    // Ordered strictly by first-recorded timestamp (never renewed on repetition),
    // so expiry pops from the front in amortized O(1) and overflow drops oldest first.
    order: VecDeque<(Digest, Instant)>,
    set: BTreeSet<Digest>,
}

impl RecentChecks {
    fn new() -> Self {
        Self {
            order: VecDeque::new(),
            set: BTreeSet::new(),
        }
    }

    fn prune_expired(&mut self, now: Instant) {
        while let Some(&(_, seen)) = self.order.front() {
            if now.saturating_duration_since(seen) < CHECK_MEMORY_TTL {
                break;
            }
            let (digest, _) = self.order.pop_front().unwrap();
            self.set.remove(&digest);
        }
    }

    fn remember(&mut self, digest: Digest, now: Instant) {
        self.prune_expired(now);
        if self.set.contains(&digest) {
            // Count 60 seconds strictly from the first record; never renew.
            return;
        }
        if self.order.len() >= MAX_REMEMBERED_CHECKS_PER_PEER {
            if let Some((oldest, _)) = self.order.pop_front() {
                self.set.remove(&oldest);
            }
        }
        self.set.insert(digest);
        self.order.push_back((digest, now));
    }

    fn retain(&mut self, live: &BTreeSet<Digest>) {
        self.order.retain(|(d, _)| live.contains(d));
        self.set.retain(|d| live.contains(d));
    }

    #[cfg(test)]
    fn contains_key(&self, digest: &Digest) -> bool {
        self.set.contains(digest)
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        debug_assert_eq!(self.order.len(), self.set.len());
        self.set.is_empty()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        debug_assert_eq!(self.order.len(), self.set.len());
        self.set.len()
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.order.clear();
        self.set.clear();
    }

    #[cfg(test)]
    fn age(&mut self, by: Duration) {
        for (_, seen) in &mut self.order {
            if let Some(earlier) = seen.checked_sub(by) {
                *seen = earlier;
            }
        }
    }
}

struct Peer {
    id: ValidatorId,
    connection: std::sync::Arc<()>,
    resuming: bool,
    // Requests still owed, and completed attempts (including DONT-HAVE)
    // to skip until the next retry interval.
    open: BTreeSet<SingleTarget>,
    answered: BTreeSet<SingleTarget>,
    // Keep the authenticated request with each reply until it is queued.
    answers: VecDeque<(ReceivedFrame, VecDeque<Outbound>)>,
    // Appendix A (`GET-MESSAGES`): bounded per-connection memory of stored
    // CHECK message digests accepted for sending or received on this connection,
    // expiring 60 seconds from the first record.
    recent_checks: RecentChecks,
}

impl Peer {
    fn remember_check(&mut self, digest: Digest, now: Instant) {
        self.recent_checks.remember(digest, now);
    }

    fn retain_checks(&mut self, live: &BTreeSet<Digest>) {
        self.recent_checks.retain(live);
    }
}

struct PendingViewChange {
    proposed: TrustView,
    frontier: BTreeSet<ValidatorId>,
}

#[derive(Clone)]
struct PortionCursor {
    frame: Vec<u8>,
    first_slot: u64,
    stored_any: bool,
}

// A slow validator discards CHECKs more than two minutes ahead (COB-20).
// Keep just one verified mark per trusted signer for diagnostics. Never
// persist these samples or feed them back into agreement or catch-up.
#[derive(Default)]
struct PeerMarks {
    latest: BTreeMap<ValidatorId, (u64, Instant)>,
}

impl PeerMarks {
    const MAX_AGE: Duration = Duration::from_secs(120);

    fn observe(&mut self, view: &TrustView, sender: ValidatorId, t: u64) {
        if sender == view.owner || !view.trusts(sender) {
            return;
        }
        if self
            .latest
            .get(&sender)
            .is_none_or(|&(last, seen)| t > last || seen.elapsed() > Self::MAX_AGE)
        {
            self.latest.insert(sender, (t, Instant::now()));
        }
    }
}

struct ConfiguredPeer {
    listener: SocketAddr,
    // A removal may name a previous inbound socket even after reconnection.
    recent_sockets: BTreeMap<SocketAddr, Instant>,
    connection: Option<(SocketAddr, Instant)>,
    last_attempt: Instant,
    delay: Duration,
}

const REDIAL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_REDIAL_INTERVAL: Duration = Duration::from_secs(60);
const SOCKET_HISTORY: Duration = Duration::from_secs(60);

impl ConfiguredPeer {
    fn attempted(&mut self, now: Instant) {
        self.last_attempt = now;
        self.delay = (self.delay * 2).clamp(REDIAL_INTERVAL, MAX_REDIAL_INTERVAL);
    }

    fn lost(&mut self, now: Instant, timeout: Duration) {
        if let Some((addr, since)) = self.connection.take() {
            self.recent_sockets.insert(addr, now);
            // Count from the loss even when the previous dial was long ago.
            self.last_attempt = now;
            self.delay = if now.duration_since(since) >= timeout {
                REDIAL_INTERVAL
            } else {
                self.delay.max(REDIAL_INTERVAL)
            };
        }
    }

    fn due(&mut self, now: Instant) -> bool {
        self.recent_sockets
            .retain(|_, lost| now.duration_since(*lost) < SOCKET_HISTORY);
        self.connection.is_none() && now.duration_since(self.last_attempt) >= self.delay
    }

    fn matches(&self, addr: SocketAddr, now: Instant) -> bool {
        self.listener == addr
            || self
                .recent_sockets
                .get(&addr)
                .is_some_and(|lost| now.duration_since(*lost) < SOCKET_HISTORY)
    }
}

fn stored_payload_hash(frame: &[u8]) -> [u8; 32] {
    let sig_len = postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES;
    sha3_256_bytes(&frame[..frame.len().saturating_sub(sig_len)])
}

#[derive(Default)]
struct StoredFrameIndex {
    // Map exact stored frame hash -> optional unsigned payload hash.
    // CHECK (code 4) frames already have cached Appendix A digests and payload
    // matching in `SlotsEngine` (`check_frames` / `take_verified_check_digest`),
    // so they are never hashed a second time here. Only small non-CHECK
    // agreement frames (codes 1..=3, 5..=13) populate `payloads` for O(log N)
    // re-signed stored-duplicate detection on strangers.
    frames: BTreeMap<[u8; 32], Option<[u8; 32]>>,
    payloads: BTreeMap<[u8; 32], usize>,
}

impl StoredFrameIndex {
    fn clear(&mut self) {
        self.frames.clear();
        self.payloads.clear();
    }

    fn contains_frame(&self, frame_hash: &[u8; 32]) -> bool {
        self.frames.contains_key(frame_hash)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.frames.len()
    }

    #[cfg(test)]
    fn payload_len(&self) -> usize {
        self.payloads.len()
    }

    fn contains_payload(&self, frame: &[u8]) -> bool {
        self.payloads.contains_key(&stored_payload_hash(frame))
    }

    fn insert(&mut self, frame: &[u8], chain_len: usize) {
        let code = kind(frame, chain_len);
        // CHECK (code 4) frames already have cached Appendix A digests and
        // exact/payload matching in `SlotsEngine` (`stored_check_digest` /
        // `take_verified_check_digest`), so skip hashing them here altogether.
        if code == 4 {
            return;
        }
        let fh = sha3_256_bytes(frame);
        let ph = matches!(code, 1..=3 | 5..=13).then(|| stored_payload_hash(frame));
        if self.frames.insert(fh, ph).is_none() {
            if let Some(ph) = ph {
                *self.payloads.entry(ph).or_default() += 1;
            }
        }
    }

    fn extend<'f>(&mut self, frames: impl IntoIterator<Item = &'f Vec<u8>>, chain_len: usize) {
        for frame in frames {
            self.insert(frame, chain_len);
        }
    }

    fn remove_frame_hash(&mut self, frame_hash: &[u8; 32]) {
        if let Some(Some(ph)) = self.frames.remove(frame_hash) {
            if let Some(count) = self.payloads.get_mut(&ph) {
                *count -= 1;
                if *count == 0 {
                    self.payloads.remove(&ph);
                }
            }
        }
    }
}

pub struct CobaltV2Node<'a> {
    engine: SlotsEngine<'a>,
    peer_marks: PeerMarks,
    store: CobaltV2DiskStore,
    transport: CobaltV2Transport<'a>,
    peers: BTreeMap<SocketAddr, Peer>,
    // Only configured, ID-pinned listener addresses, never inbound TCP ports.
    configured_peers: BTreeMap<ValidatorId, ConfiguredPeer>,
    last_dialed: Option<ValidatorId>,
    peer_timeout: Duration,
    signer: &'a SignatureKeyPair,
    key_count: usize,
    check: CheckCoinKey<'a>,
    chain: Vec<u8>,
    genesis_first_time: u64,
    max_clock_jump_ms: u64,
    confirmed_clock_until: u64,
    pending_tick_target: Option<u64>,
    portion_max_bytes: usize,
    pending_view: Option<PendingViewChange>,
    interrupted_portions: BTreeMap<ValidatorId, PortionCursor>,
    interval: Duration,
    last_sync: Instant,
    halted: bool,
    // Only frames already authenticated and stored are safe to skip.
    stored: StoredFrameIndex,
    indexed_revision: u64,
    missing_keys: BTreeSet<ValidatorId>,
    in_flight_texts: BTreeMap<Digest, SocketAddr>,
    last_text: Option<Digest>,
    traffic: Traffic,
    /// Called synchronously after a full snapshot commit's directory fsync,
    /// before any batch dispatch (not invoked for 88-byte `FinalXOnly` sidecar writes).
    pub after_commit_before_send: Option<CommitHook<'a>>,
}

impl<'a> CobaltV2Node<'a> {
    /// Only for a new identity. Never roll back a previously used signing log.
    pub fn create_new(
        data_dir: impl Into<PathBuf>,
        config: NodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
    ) -> io::Result<Self> {
        Self::create_new_with(data_dir.into(), config, signer, check, |_| Ok(()))
    }

    /// The block adapter holds the same first-start reservation while it
    /// publishes the start anchor, before the runtime claims this identity.
    pub(crate) fn create_new_with(
        data_dir: PathBuf,
        config: NodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
        prepare: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<Self> {
        let store = CobaltV2DiskStore::create_new(&data_dir)?;
        prepare(&data_dir)?;
        Self::start(store, config, signer, check, None)
    }

    pub fn open_existing(
        data_dir: impl Into<PathBuf>,
        config: NodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
    ) -> io::Result<Self> {
        Self::open_existing_with(data_dir.into(), config, signer, check, |_, _| Ok(()))
    }

    /// The block adapter verifies the block store and snapshot compatibility
    /// under the exclusive directory lock before startup can rewrite the log.
    pub(crate) fn open_existing_with(
        data_dir: PathBuf,
        config: NodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
        verify: impl FnOnce(&Path, &StoredState) -> io::Result<()>,
    ) -> io::Result<Self> {
        if config.sync_interval.is_zero() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let store = CobaltV2DiskStore::open_existing(&data_dir)?;
        let snapshot = store.load_existing()?.ok_or(io::ErrorKind::NotFound)?;
        let state = decode_snapshot(snapshot, config.coin_key_check(check)).map_err(invalid)?;
        if state
            .views
            .first()
            .is_none_or(|v| v.chain != config.view.chain || v.owner != config.view.owner)
        {
            return Err(invalid(Error::InvalidView));
        }
        verify(&data_dir, &state)?;
        Self::start(store, config, signer, check, Some(state))
    }

    fn start(
        store: CobaltV2DiskStore,
        config: NodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
        existing: Option<StoredState>,
    ) -> io::Result<Self> {
        if config.sync_interval.is_zero() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let check = config.coin_key_check(check);
        let chain = config.view.chain.encode();
        let genesis_first_time = config.genesis.first_time;
        let now_ms = config.initial_now_ms.unwrap_or(genesis_first_time);
        let fresh = existing.is_none();
        let (mut engine, mut sends, loaded_keys, loaded_frames) = if let Some(state) = existing {
            let loaded_keys = state.known_keys.len();
            let loaded_frames = state.stored_frames.len();
            if state
                .views
                .first()
                .is_none_or(|v| v.chain != config.view.chain || v.owner != config.view.owner)
            {
                return Err(invalid(Error::InvalidView));
            }
            let (engine, sends) = SlotsEngine::from_stored_state_at(
                config.genesis,
                signer,
                &config.known_keys,
                &state,
                check,
                now_ms,
            )
            .map_err(invalid)?;
            (engine, sends, loaded_keys, loaded_frames)
        } else {
            let mut engine = SlotsEngine::new(
                config.view,
                signer,
                &config.known_keys,
                config.genesis,
                check,
            )
            .map_err(invalid)?;
            engine.advance_time(now_ms);
            (engine, Vec::new(), 0, 0)
        };
        if let Some(coin) = config.coin {
            let view = engine.view_for_slot(1);
            let secrets = coin.store.load(&view.chain, view.owner, &coin.specs)?;
            sends.extend(
                engine
                    .attach_coin_book(coin.specs, secrets)
                    .map_err(invalid)?,
            );
            for pk in engine.missing_local_coin_keys() {
                eprintln!("Cobalt warning: missing local holder share for coin key {}. COB-21 (2) counts a holder missing its share as faulty.", postfiat_crypto_provider::bytes_to_hex(pk.as_bytes()));
            }
        } else if engine
            .stored_messages()
            .iter()
            .any(|frame| matches!(kind(frame, chain.len()), 15 | 16))
        {
            return Err(invalid(Error::InvalidGenesis));
        }
        let mut transport = CobaltV2Transport::bind(
            config.bind,
            config.transport,
            chain.clone(),
            signer,
            engine.active_view_members(),
        )?;
        transport.set_active_coin_keys(engine.slot_state().coin_keys.len());
        transport.set_coin_participants(engine.active_coin_participants());
        // Only the first snapshot claims a new identity. Configuration,
        // coin loading and binding failures leave the reservation retryable.
        let mut node = Self {
            engine,
            peer_marks: PeerMarks::default(),
            store,
            check,
            chain,
            genesis_first_time,
            max_clock_jump_ms: config.max_clock_jump_ms,
            confirmed_clock_until: 0,
            pending_tick_target: None,
            pending_view: None,
            portion_max_bytes: config.portion_max_bytes,
            interrupted_portions: BTreeMap::new(),
            transport,
            peers: BTreeMap::new(),
            configured_peers: BTreeMap::new(),
            last_dialed: None,
            peer_timeout: config.transport.timeout,
            signer,
            key_count: 0,
            interval: config.sync_interval,
            last_sync: Instant::now(),
            halted: false,
            stored: StoredFrameIndex::default(),
            indexed_revision: 0,
            missing_keys: BTreeSet::new(),
            in_flight_texts: BTreeMap::new(),
            last_text: None,
            traffic: Traffic::default(),
            after_commit_before_send: None,
        };
        if fresh
            || node.engine.log_revision() != 0
            || node.engine.stored_messages().len() != loaded_frames
            || sends.iter().any(|s| s.recipient.is_none())
            || node.engine.known_keys().len() != loaded_keys
        {
            node.commit(sends, 0)?;
        } else {
            let keys = node.engine.known_keys();
            node.transport
                .set_known_keys(keys.values().map(Box::as_ref))?;
            node.key_count = keys.len();
            node.stored
                .extend(node.engine.stored_messages(), node.chain.len());
            node.fill_text_window()?;
        }
        if fresh {
            eprintln!("{NEVER_RESTORE_OLD_STORE_WARNING}");
        }
        Ok(node)
    }

    pub fn engine(&self) -> &SlotsEngine<'a> {
        &self.engine
    }
    pub fn store_written_bytes(&self) -> u64 {
        self.store.written_bytes()
    }
    pub fn traffic(&self) -> &Traffic {
        &self.traffic
    }
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.transport.local_addr()
    }
    pub fn peers(&self) -> impl Iterator<Item = (SocketAddr, ValidatorId)> + '_ {
        self.peers.iter().map(|(&addr, p)| (addr, p.id))
    }

    #[cfg(test)]
    fn age_recent_checks(&mut self, by: Duration) {
        for peer in self.peers.values_mut() {
            peer.recent_checks.age(by);
        }
    }

    pub(crate) fn running(&self) -> io::Result<()> {
        if self.halted {
            return Err(io::Error::other("Cobalt v2 commit failed, reload required"));
        }
        Ok(())
    }

    fn change(
        &mut self,
        apply: impl FnOnce(&mut SlotsEngine<'a>) -> Result<Vec<Outbound>, Error>,
    ) -> io::Result<()> {
        self.running()?;
        // Operator changes and coin decisions can be durable even without a
        // broadcast. Keep this comparison off the poll and tick hot paths.
        let before = self.engine.stored_state();
        let sends = apply(&mut self.engine).map_err(invalid)?;
        if sends.is_empty() && before == self.engine.stored_state() {
            return Ok(());
        }
        self.commit(sends, before.stored_frames.len())
    }

    // A round change or withdrawal may retire mail that no longer fits.
    // In that case the stored prefix is no longer an append-only index.
    fn index_start(&mut self, start: usize) -> usize {
        if self.indexed_revision == self.engine.log_revision() {
            return start;
        }
        self.stored.clear();
        self.indexed_revision = self.engine.log_revision();
        0
    }

    fn commit(&mut self, sends: Vec<Outbound>, start: usize) -> io::Result<()> {
        self.halted = true;
        let snapshot = encode_snapshot(self.engine.stored_state()).map_err(invalid)?;
        self.store.commit(&snapshot)?;
        self.transport
            .set_active_coin_keys(self.engine.slot_state().coin_keys.len());
        self.transport
            .set_coin_participants(self.engine.active_coin_participants());
        let keys = self.engine.known_keys();
        if self.key_count != keys.len() {
            self.transport
                .set_known_keys(keys.values().map(Box::as_ref))?;
            self.key_count = keys.len();
        }
        if let Some(hook) = &mut self.after_commit_before_send {
            hook(&snapshot, &sends);
        }
        self.halted = false;
        // Continuations have priority over newly generated agreement traffic.
        for addr in self.peers.keys().copied().collect::<Vec<_>>() {
            self.send_cursor(addr)?;
        }
        let start = self.index_start(start);
        self.stored
            .extend(&snapshot.frames[start..], self.chain.len());
        // The engine's directed outputs are text hints. Only the fetch
        // window below may turn them into requests on a live connection.
        for send in sends {
            if send.recipient.is_none() {
                self.broadcast(&send.frame)?;
            }
        }
        self.fill_text_window()?;
        Ok(())
    }

    fn commit_prepared(
        &mut self,
        prepared: postfiat_consensus_cobalt::v2::sync::PreparedMarkAndPrune<'a>,
    ) -> io::Result<()> {
        use postfiat_consensus_cobalt::v2::sync::{PreparedPersistence, PruneOutcome};
        match prepared.persistence() {
            PreparedPersistence::None => {
                let (outcome, dropped_hashes) = self.engine.apply_prepared_mark_and_prune(prepared);
                debug_assert_eq!(outcome, PruneOutcome::Unchanged);
                debug_assert!(dropped_hashes.is_empty());
                Ok(())
            }
            PreparedPersistence::FinalXOnly(final_x) if self.store.supports_final_x_sidecar() => {
                debug_assert!(prepared.sends().is_empty());
                self.halted = true;
                self.store.commit_final_x(*final_x)?;
                let (outcome, dropped_hashes) = self.engine.apply_prepared_mark_and_prune(prepared);
                debug_assert_eq!(outcome, PruneOutcome::Unchanged);
                debug_assert!(dropped_hashes.is_empty());
                self.halted = false;
                Ok(())
            }
            PreparedPersistence::FinalXOnly(_) | PreparedPersistence::Commit => {
                let snapshot =
                    encode_snapshot(prepared.full_stored_state(&self.engine)).map_err(invalid)?;
                let sends = prepared.sends().to_vec();
                self.halted = true;
                self.store.commit(&snapshot)?;
                let prev_rev = self.engine.log_revision();
                let (outcome, dropped_hashes) = self.engine.apply_prepared_mark_and_prune(prepared);
                debug_assert_eq!(snapshot.frames.len(), self.engine.stored_messages().len());
                self.transport
                    .set_active_coin_keys(self.engine.slot_state().coin_keys.len());
                self.transport
                    .set_coin_participants(self.engine.active_coin_participants());
                let keys = self.engine.known_keys();
                if self.key_count != keys.len() {
                    self.transport
                        .set_known_keys(keys.values().map(Box::as_ref))?;
                    self.key_count = keys.len();
                }
                if outcome == PruneOutcome::Compacted {
                    self.stored.clear();
                    self.indexed_revision = self.engine.log_revision();
                    self.stored.extend(&snapshot.frames, self.chain.len());
                } else if !dropped_hashes.is_empty() && self.indexed_revision == prev_rev {
                    for hash in dropped_hashes {
                        self.stored.remove_frame_hash(&hash);
                    }
                }
                if matches!(
                    outcome,
                    PruneOutcome::ChecksDropped | PruneOutcome::Compacted
                ) {
                    self.retain_peer_checks();
                }
                self.refresh_members();
                if let Some(hook) = &mut self.after_commit_before_send {
                    hook(&snapshot, &sends);
                }
                // Disk and in-memory engine now match; clear `halted` before
                // best-effort peer cursor/text dispatch (matching `self.commit`).
                self.halted = false;
                for addr in self.peers.keys().copied().collect::<Vec<_>>() {
                    self.send_cursor(addr)?;
                }
                for send in sends {
                    if send.recipient.is_none() {
                        self.broadcast(&send.frame)?;
                    }
                }
                self.fill_text_window()?;
                Ok(())
            }
        }
    }

    pub fn propose(&mut self, a: Amendment) -> io::Result<()> {
        self.change(|e| e.propose(a))
    }
    pub fn operator_yes(&mut self, a: Amendment) -> io::Result<()> {
        self.change(|e| e.operator_yes(a))
    }
    pub fn operator_withdraw_yes(&mut self, digest: Digest) -> io::Result<()> {
        self.change(|e| {
            e.operator_withdraw_yes(digest)?;
            Ok(Vec::new())
        })
    }
    pub fn tick(&mut self, now_ms: u64) -> io::Result<()> {
        self.running()?;
        let last = self
            .engine
            .last_own_check_time()
            .unwrap_or(self.genesis_first_time);
        if now_ms > last.saturating_add(self.max_clock_jump_ms)
            && now_ms > self.confirmed_clock_until
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "clock jump exceeds limit; operator confirmation required",
            ));
        }
        let start = self.engine.stored_messages().len();
        let before_non_tail = self.engine.non_tail_revision();
        let before_log = self.engine.log_revision();
        let sends = self.tick_step(now_ms)?;
        if sends.is_empty()
            && self.engine.stored_messages().len() == start
            && self.engine.non_tail_revision() == before_non_tail
            && self.engine.log_revision() == before_log
        {
            return Ok(());
        }
        self.commit(sends, start)
    }

    fn tick_step(&mut self, now_ms: u64) -> io::Result<Vec<Outbound>> {
        let target = self.pending_tick_target.unwrap_or(0).max(now_ms);
        let (sends, more) = self
            .engine
            .tick_batch(target, MAX_CHECKS_PER_BATCH)
            .map_err(invalid)?;
        self.pending_tick_target = more.then_some(target);
        Ok(sends)
    }

    pub fn advance_time(&mut self, now_ms: u64) -> io::Result<()> {
        self.running()?;
        self.engine.advance_time(now_ms);
        Ok(())
    }

    pub fn confirm_clock_jump(&mut self, now_ms: u64) -> io::Result<()> {
        self.running()?;
        self.confirmed_clock_until = self.confirmed_clock_until.max(now_ms);
        Ok(())
    }
    pub fn deliver_binary_coin(
        &mut self,
        slot: u64,
        question: u32,
        round: u32,
        bit: bool,
    ) -> io::Result<()> {
        self.change(|e| e.deliver_binary_coin(slot, question, round, bit))
    }
    pub fn deliver_value_coin(&mut self, slot: u64, round: u32, coin: [u8; 48]) -> io::Result<()> {
        self.change(|e| e.deliver_value_coin(slot, round, coin))
    }
    pub fn prepare_view_change(&mut self, proposed: TrustView) -> io::Result<()> {
        self.running()?;
        let current = self.engine.view_for_slot(u64::MAX);
        if proposed.chain != current.chain
            || proposed.owner != current.owner
            || proposed.number <= current.number
            || proposed.first_slot <= current.first_slot
            || proposed.first_slot <= self.engine.lowest_unratified_slot()
            || proposed.first_slot <= self.engine.used_through()
        {
            return Err(invalid(Error::InvalidView));
        }
        let frontier = &current.trusted_list() | &proposed.trusted_list();
        self.pending_view = Some(PendingViewChange { proposed, frontier });
        self.expand_frontier();
        self.discover()
    }

    fn expand_frontier(&mut self) {
        let Some(change) = &mut self.pending_view else {
            return;
        };
        let mut todo = change.frontier.clone();
        while let Some(id) = todo.pop_first() {
            if let Some(v) = self.engine.signed_views().get(&id) {
                for member in v.view().trusted_list() {
                    if change.frontier.insert(member) {
                        todo.insert(member);
                    }
                }
            }
        }
    }

    pub fn view_change_report(&self) -> io::Result<Option<Vec<ViewLinkImpact>>> {
        self.running()?;
        let Some(change) = &self.pending_view else {
            return Ok(None);
        };
        let views: Vec<_> = self
            .engine
            .signed_views()
            .values()
            .map(|v| v.view().clone())
            .collect();
        view_change_report(
            self.engine.view_for_slot(u64::MAX),
            &change.proposed,
            &views,
        )
        .map(Some)
        .map_err(invalid)
    }

    pub fn confirm_view_change(&mut self) -> io::Result<()> {
        let proposed = self
            .pending_view
            .as_ref()
            .ok_or_else(|| invalid(Error::InvalidView))?
            .proposed
            .clone();
        self.install_view(proposed)
    }

    pub fn install_view(&mut self, view: TrustView) -> io::Result<()> {
        self.running()?;
        let sends = self.engine.install_view(view).map_err(invalid)?;
        self.pending_view = None;
        self.refresh_members();
        self.replace_log(sends)?;
        self.discover()
    }

    fn refresh_members(&mut self) {
        let members = self.engine.active_view_members();
        self.peer_marks.latest.retain(|id, _| members.contains(id));
        // Update active coin keys & participants BEFORE `set_view_members`, so
        // any peer simultaneously retiring from both sets records its penalty
        // into `stranger_charges` if evicted.
        self.transport
            .set_active_coin_keys(self.engine.slot_state().coin_keys.len());
        self.transport
            .set_coin_participants(self.engine.active_coin_participants());
        self.transport.set_view_members(members.clone());
        self.configured_peers.retain(|id, target| {
            if members.contains(id) {
                return true;
            }
            self.transport.disconnect(target.listener);
            self.transport.disconnect_id(id.0);
            false
        });
        self.retain_cursors(members);
        self.retain_connected();
        self.missing_keys.extend(self.engine.missing_view_keys());
    }

    pub fn mark_block_final(
        &mut self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> io::Result<()> {
        self.running()?;
        let prepared = self
            .engine
            .prepare_mark_block_final(z, listed)
            .map_err(invalid)?;
        self.commit_prepared(prepared)
    }
    pub fn mark_block_final_at(
        &mut self,
        x: u64,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> io::Result<()> {
        self.running()?;
        let prepared = self
            .engine
            .prepare_mark_block_final_at(x, z, listed)
            .map_err(invalid)?;
        self.commit_prepared(prepared)
    }
    pub fn prune_finalized(&mut self) -> io::Result<()> {
        self.running()?;
        let prepared = self.engine.prepare_prune_finalized().map_err(invalid)?;
        self.commit_prepared(prepared)
    }
    pub fn mark_block_final_and_prune(
        &mut self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> io::Result<()> {
        self.running()?;
        let prepared = self
            .engine
            .prepare_mark_block_final_and_prune(z, listed)
            .map_err(invalid)?;
        self.commit_prepared(prepared)
    }
    pub fn mark_block_final_and_prune_at(
        &mut self,
        x: u64,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> io::Result<()> {
        self.running()?;
        let prepared = self
            .engine
            .prepare_mark_block_final_and_prune_at(x, z, listed)
            .map_err(invalid)?;
        self.commit_prepared(prepared)
    }

    fn retain_peer_checks(&mut self) {
        let live = self.engine.stored_check_digests();
        for peer in self.peers.values_mut() {
            peer.retain_checks(&live);
        }
    }

    fn replace_log(&mut self, sends: Vec<Outbound>) -> io::Result<()> {
        self.stored.clear();
        self.retain_peer_checks();
        // Already promised portions must finish even across pruning or
        // view changes. Their signed frames are owned by the answer queue.
        self.commit(sends, 0)
    }

    pub fn disconnect(&mut self, addr: SocketAddr) {
        let id = self
            .transport
            .connection_id(addr)
            .map(ValidatorId)
            .or_else(|| {
                let now = Instant::now();
                self.configured_peers
                    .iter()
                    .find_map(|(&id, p)| p.matches(addr, now).then_some(id))
            });
        if let Some(id) = id {
            self.disconnect_id(id);
        }
        self.transport.disconnect(addr);
        self.retain_connected();
    }

    pub fn disconnect_id(&mut self, id: ValidatorId) {
        if let Some(target) = self.configured_peers.remove(&id) {
            // An unpinned dial may not have learned the remote ID yet.
            self.transport.disconnect(target.listener);
        }
        self.transport.disconnect_id(id.0);
        self.retain_connected();
    }

    pub fn open_portion_request(
        &self,
        addr: SocketAddr,
    ) -> Option<postfiat_consensus_cobalt::v2::wire::Message> {
        self.transport.open_portion_request(addr)
    }

    /// Only pinned active members are retried. Other dials are one-shot.
    pub fn connect(&mut self, addr: SocketAddr, id: Option<ValidatorId>) -> io::Result<()> {
        self.running()?;
        if self
            .configured_peers
            .iter()
            .any(|(&who, p)| p.listener == addr && Some(who) != id)
            || self.peers.get(&addr).is_some_and(|p| Some(p.id) != id)
        {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        let Some(id) = id else {
            return self.transport.connect(addr).map(drop);
        };
        if !self.transport.is_member(id.0) {
            return self.transport.connect_expected(addr, id).map(drop);
        }
        let live = self
            .peers
            .iter()
            .find_map(|(&a, p)| (p.id == id).then_some(a));
        if self
            .configured_peers
            .get(&id)
            .is_some_and(|old| old.listener == addr)
        {
            return Ok(());
        }
        // Validate the address before retiring a previous listener.
        let now = Instant::now();
        let started = match self.transport.connect_expected(addr, id) {
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => false,
            Err(e) => return Err(e),
        };
        let mut target = self
            .configured_peers
            .remove(&id)
            .unwrap_or_else(|| ConfiguredPeer {
                listener: addr,
                recent_sockets: BTreeMap::new(),
                connection: live.map(|a| (a, now)),
                last_attempt: now,
                delay: if live.is_some() {
                    REDIAL_INTERVAL
                } else {
                    Duration::ZERO
                },
            });
        if target.listener != addr && live != Some(target.listener) {
            self.transport.disconnect(target.listener);
        }
        target.listener = addr;
        if started {
            target.attempted(now);
            self.last_dialed = Some(id);
        }
        self.configured_peers.insert(id, target);
        Ok(())
    }

    // COB-5 (3): reconnect independently of the message sync timer.
    // sync(&new) will resume any interrupted cursor on authentication.
    fn redial_missing(&mut self) {
        let now = Instant::now();
        for (addr, id) in self.transport.take_identity_mismatches() {
            if let Some(peer) = self.configured_peers.get_mut(&ValidatorId(id)) {
                if peer.listener == addr {
                    peer.last_attempt = now;
                    peer.delay = MAX_REDIAL_INTERVAL;
                }
            }
        }
        let mut due = Vec::new();
        for (&id, peer) in &mut self.configured_peers {
            if peer.due(now) {
                due.push(id);
            }
        }
        // Start after the last admitted dial. A busy handshake pool costs
        // neither an attempt nor a turn in the rotation.
        if let Some(last) = self.last_dialed {
            let split = due.partition_point(|&id| id <= last);
            due.rotate_left(split);
        }
        for id in due {
            let target = self.configured_peers.get_mut(&id).unwrap();
            match self.transport.connect_expected(target.listener, id) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                _ => {
                    self.last_dialed = Some(id);
                    target.attempted(now);
                }
            }
        }
    }

    fn retain_connected(&mut self) {
        let before = self.peers.len();
        let now = Instant::now();
        self.peers.retain(|&addr, peer| {
            if self.transport.peer_id(addr) == Some(peer.id.0)
                && self.transport.same_connection(addr, &peer.connection)
            {
                return true;
            }
            if let Some(target) = self.configured_peers.get_mut(&peer.id) {
                target.lost(now, self.peer_timeout);
            }
            false
        });
        if self.peers.len() != before {
            self.traffic.disconnects += (before - self.peers.len()) as u64;
            self.retain_cursors(self.engine.active_view_members());
        }
    }

    fn retain_cursors(&mut self, mut members: BTreeSet<ValidatorId>) {
        members.extend(
            self.transport
                .peers()
                .filter_map(|a| self.transport.peer_id(a).map(ValidatorId)),
        );
        self.interrupted_portions
            .retain(|id, _| members.contains(id));
    }

    // A cursor belongs to a validator, not its last socket. Install the
    // next cursor before trying to write it, including under backpressure.
    fn sync(&mut self, peers: &[SocketAddr]) -> io::Result<()> {
        if peers.is_empty() {
            return Ok(());
        }
        self.missing_keys.extend(self.engine.missing_view_keys());
        let mut fresh = None;
        for &addr in peers {
            if self.transport.has_open_portion(addr) {
                continue;
            }
            let id = self.peers[&addr].id;
            if let std::collections::btree_map::Entry::Vacant(entry) =
                self.interrupted_portions.entry(id)
            {
                if fresh.is_none() {
                    fresh = Some(PortionCursor {
                        frame: self.engine.get_messages_request().map_err(invalid)?,
                        first_slot: self.engine.lowest_unratified_slot(),
                        stored_any: false,
                    });
                }
                entry.insert(fresh.as_ref().unwrap().clone());
            }
            self.send_cursor(addr)?;
        }
        Ok(())
    }

    fn send_cursor(&mut self, addr: SocketAddr) -> io::Result<()> {
        if self.transport.has_open_portion(addr) {
            return Ok(());
        }
        let peer = self.peers.get_mut(&addr).unwrap();
        if let Some(cursor) = self.interrupted_portions.get_mut(&peer.id) {
            if enqueue(
                &mut self.transport,
                &mut self.traffic,
                addr,
                &cursor.frame,
                self.chain.len(),
            )? {
                cursor.stored_any = false;
                if std::mem::take(&mut peer.resuming) {
                    self.traffic.resumed_portions += 1;
                }
            }
        }
        Ok(())
    }

    fn single(&mut self, addr: SocketAddr, target: SingleTarget) -> io::Result<bool> {
        let peer = &self.peers[&addr];
        if peer.open.len() >= MAX_OPEN_SINGLES
            || peer.open.contains(&target)
            || peer.answered.contains(&target)
        {
            return Ok(false);
        }
        let frame = match target {
            SingleTarget::Key(id) => self.engine.get_key_request(ValidatorId(id)),
            SingleTarget::View(id) => self.engine.get_view_request(ValidatorId(id)),
            SingleTarget::Amendment(d) => self.engine.get_amendment_request(Digest(d)),
        }
        .map_err(invalid)?;
        if !self.queue(addr, &frame)? {
            return Ok(false);
        }
        self.peers.get_mut(&addr).unwrap().open.insert(target);
        Ok(true)
    }

    fn discover(&mut self) -> io::Result<()> {
        if self.peers.is_empty() {
            return Ok(());
        }
        let mut targets = BTreeSet::new();
        if let Some(change) = &self.pending_view {
            // A relay outside both lists also needs a directory key for
            // its outer VIEW signature. Any eligible peer can supply it.
            for peer in self.peers.values() {
                if !self.engine.known_keys().contains_key(&peer.id) {
                    targets.insert(SingleTarget::Key(peer.id.0));
                }
            }
            for &id in &change.frontier {
                if !self.engine.known_keys().contains_key(&id) {
                    targets.insert(SingleTarget::Key(id.0));
                } else if id != change.proposed.owner {
                    targets.insert(SingleTarget::View(id.0));
                }
            }
        }
        targets.extend(self.missing_keys.iter().map(|id| SingleTarget::Key(id.0)));
        if targets.is_empty() {
            return Ok(());
        }
        let mut peers: Vec<_> = self
            .peers
            .keys()
            .map(|&a| (self.transport.has_open_portion(a), a))
            .collect();
        peers.sort_unstable();
        let mut on_idle = BTreeSet::new();
        for (busy, addr) in peers {
            for &target in &targets {
                let peer = &self.peers[&addr];
                if peer.open.len() >= MAX_OPEN_SINGLES {
                    break;
                }
                if (busy && on_idle.contains(&target))
                    || peer.open.contains(&target)
                    || peer.answered.contains(&target)
                {
                    continue;
                }
                // We need the envelope signer's key as well as the owner key.
                if matches!(target, SingleTarget::View(_))
                    && !self.engine.known_keys().contains_key(&peer.id)
                {
                    continue;
                }
                if !self.single(addr, target)? {
                    break;
                }
            }
            if !busy {
                on_idle.extend(self.peers[&addr].open.iter().copied());
            }
        }
        Ok(())
    }

    fn fill_text_window(&mut self) -> io::Result<()> {
        let needed = self.engine.missing_amendment_requests();
        self.in_flight_texts
            .retain(|d, addr| needed.contains_key(d) && self.peers.contains_key(addr));
        for peer in self.peers.values_mut() {
            peer.answered.retain(|target| !matches!(target, SingleTarget::Amendment(d) if !needed.contains_key(&Digest(*d))));
        }
        if needed.is_empty() || self.peers.is_empty() {
            return Ok(());
        }
        // Rotate past unanswered texts so an unavailable prefix cannot
        // starve the rest of the queue. Prefer idle peers, then direct mentioners.
        let after = self.last_text;
        for (&digest, sources) in needed
            .iter()
            .filter(|(d, _)| Some(**d) > after)
            .chain(needed.iter().filter(|(d, _)| Some(**d) <= after))
        {
            if self.in_flight_texts.len() == MAX_IN_FLIGHT_TEXTS {
                break;
            }
            if self.in_flight_texts.contains_key(&digest) {
                continue;
            }
            let target = SingleTarget::Amendment(digest.0);
            let mut candidates: Vec<_> = self
                .peers
                .iter()
                .filter(|(_, p)| {
                    self.engine.known_keys().contains_key(&p.id)
                        && self.engine.trusts_in_any_view(p.id)
                })
                .map(|(&addr, p)| {
                    (
                        self.transport.has_open_portion(addr),
                        !sources.contains(&p.id),
                        addr,
                    )
                })
                .collect();
            candidates.sort();
            for (_, _, addr) in candidates {
                if self.single(addr, target)? {
                    self.in_flight_texts.insert(digest, addr);
                    self.last_text = Some(digest);
                    break;
                }
            }
        }
        self.traffic.peak_text_fetches = self
            .traffic
            .peak_text_fetches
            .max(self.in_flight_texts.len());
        Ok(())
    }

    fn queue(&mut self, addr: SocketAddr, frame: &[u8]) -> io::Result<bool> {
        enqueue(
            &mut self.transport,
            &mut self.traffic,
            addr,
            frame,
            self.chain.len(),
        )
    }

    fn broadcast(&mut self, frame: &[u8]) -> io::Result<()> {
        let check_digest = self.engine.stored_check_digest(frame);
        let now = Instant::now();
        for (&addr, peer) in &mut self.peers {
            if enqueue(
                &mut self.transport,
                &mut self.traffic,
                addr,
                frame,
                self.chain.len(),
            )? {
                if let Some(digest) = check_digest {
                    peer.remember_check(digest, now);
                }
            }
        }
        Ok(())
    }

    /// Service peers between batches of skipped CHECKs. No locally generated
    /// vote or answer can leave this cycle until the entire batch is durable.
    pub fn poll(&mut self) -> io::Result<()> {
        self.running()?;
        let view = self
            .engine
            .view_for_slot(self.engine.lowest_unratified_slot());
        let incoming = self
            .transport
            .poll_for_with_check_times(&self.engine, |id, t| {
                self.peer_marks.observe(view, ValidatorId(id), t);
            })?;
        self.retain_connected();
        let mut new = Vec::new();
        for addr in self.transport.peers() {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.peers.entry(addr) {
                let id = ValidatorId(self.transport.peer_id(addr).unwrap());
                let connection = self.transport.connection_token(addr).unwrap();
                if let Some(target) = self.configured_peers.get_mut(&id) {
                    target.connection = Some((addr, Instant::now()));
                }
                entry.insert(Peer {
                    id,
                    connection,
                    resuming: self.interrupted_portions.contains_key(&id),
                    open: BTreeSet::new(),
                    answered: BTreeSet::new(),
                    answers: VecDeque::new(),
                    recent_checks: RecentChecks::new(),
                });
                new.push(addr);
            }
        }
        // Both sides must send the interrupted or fresh cursor first.
        self.sync(&new)?;
        self.redial_missing();
        let mut dirty = false;
        let mut pending_sends = Vec::new();
        for mut received in incoming {
            if !self.peers.contains_key(&received.addr) {
                continue;
            }
            let id = ValidatorId(received.peer_id);
            let addr = received.addr;
            let portion = received.requested && received.answered.is_none();
            let complete = received.portion_complete;
            let next_request = received.next_request.take();
            if let Some(target) = received.answered {
                let p = self.peers.get_mut(&received.addr).unwrap();
                p.open.remove(&target);
                p.answered.insert(target);
                if let SingleTarget::Amendment(d) = target {
                    self.in_flight_texts.remove(&Digest(d));
                }
            }
            let changed = self.receive(received, &mut pending_sends)?;
            dirty |= changed;
            // A later local error must not expose an uncommitted prefix.
            self.halted = dirty || !pending_sends.is_empty();
            // The transport checks ordering and envelopes. Only the engine
            // can validate the contribution against the start commitments.
            // A failed page keeps the original request for reconnection.
            if portion && (changed || complete) && self.peers.contains_key(&addr) {
                let cursor = self
                    .interrupted_portions
                    .get_mut(&id)
                    .ok_or_else(|| invalid(Error::InconsistentLog))?;
                // Count only this answer's log changes, even across polls.
                // A late COB-19 proof still earns a continuation.
                cursor.stored_any |= changed;
                if !complete {
                    continue;
                }
                let stale =
                    cursor.first_slot < self.engine.lowest_unratified_slot() && !cursor.stored_any;
                if let Some(next) = next_request.filter(|_| !stale) {
                    let MessageBody::GetMessages { first_slot, .. } = next.body else {
                        return Err(invalid(Error::InconsistentLog));
                    };
                    cursor.frame = next.encode(Some(self.signer)).map_err(invalid)?;
                    cursor.first_slot = first_slot;
                    self.traffic.continued_portions += 1;
                } else {
                    self.interrupted_portions.remove(&id);
                }
            }
        }
        // receive already indexed each new frame for same-batch duplicates.
        let start = self.engine.stored_messages().len();
        if let Some(target) = self.pending_tick_target {
            pending_sends.extend(self.tick_step(target)?);
        }
        self.retain_connected();
        if dirty || !pending_sends.is_empty() {
            self.commit(pending_sends, start)?;
        } else {
            for addr in self.peers.keys().copied().collect::<Vec<_>>() {
                self.send_cursor(addr)?;
            }
        }
        let now = Instant::now();
        for peer in self.peers.values_mut() {
            while let Some((request, page)) = peer.answers.front_mut() {
                let frame = &page.front().unwrap().frame;
                if !send_answer(
                    &mut self.transport,
                    &mut self.traffic,
                    request,
                    frame,
                    self.chain.len(),
                )? {
                    break;
                }
                let sent = page.pop_front().unwrap();
                if page.is_empty() {
                    peer.answers.pop_front();
                }
                if let Some(digest) = self.engine.stored_check_digest(&sent.frame) {
                    peer.remember_check(digest, now);
                }
            }
        }
        self.retain_connected();
        if self.last_sync.elapsed() >= self.interval {
            self.last_sync = Instant::now();
            for peer in self.peers.values_mut() {
                peer.answered.clear();
            }
            let retry: Vec<_> = self
                .peers
                .keys()
                .copied()
                .filter(|a| !new.contains(a))
                .collect();
            self.sync(&retry)?;
        }
        self.fill_text_window()?;
        self.discover()?;
        self.traffic.charge_drops = self.transport.charge_drops();
        Ok(())
    }

    fn charge(&mut self, received: &ReceivedFrame, event: PeerCharge) -> io::Result<()> {
        match event {
            PeerCharge::Duplicate => self.traffic.duplicates += 1,
            PeerCharge::BadSignature => self.traffic.bad_signatures += 1,
            PeerCharge::Malformed => self.traffic.malformed += 1,
            _ => {}
        }
        let invalid_portion = received.requested
            && received.answered.is_none()
            && matches!(event, PeerCharge::BadSignature | PeerCharge::Malformed);
        if self.transport.charge(received, event)? == ChargeResult::ShouldDrop || invalid_portion {
            self.transport.disconnect(received.addr);
            self.retain_connected();
        }
        Ok(())
    }

    // The transport already metered this frame, including the exemption
    // for requested answers. Count ignored mail without a second charge.
    fn ignored(&mut self) -> io::Result<bool> {
        self.traffic.unsolicited += 1;
        Ok(false)
    }

    fn receive(
        &mut self,
        mut received: ReceivedFrame,
        sends: &mut Vec<Outbound>,
    ) -> io::Result<bool> {
        let addr = received.addr;
        let frame = &received.frame;
        let Some(header) = frame
            .get(4..)
            .and_then(|b| b.strip_prefix(self.chain.as_slice()))
            .filter(|h| h.len() >= 41)
        else {
            self.charge(&received, PeerCharge::Malformed)?;
            return Ok(false);
        };
        let sender = ValidatorId(header[..32].try_into().unwrap());
        let slot = u64::from_be_bytes(header[32..40].try_into().unwrap());
        let code = header[40];
        if matches!(code, 20..=27) && sender.0 != received.peer_id {
            self.charge(&received, PeerCharge::Malformed)?;
            return Ok(false);
        }
        // Exact repeats, including SHARE and COIN, already passed authentication.
        // Check before re-evaluating the budget for this batch's deferred gossip.
        // CHECK (code 4) reuses `SlotsEngine::stored_check_digest` instead of
        // hashing the full frame on receive.
        let exact_check_digest = if code == 4 {
            self.engine.stored_check_digest(frame)
        } else {
            None
        };
        let duplicate = if code == 4 {
            exact_check_digest.is_some()
        } else {
            matches!(code, 1..=3 | 5..=13 | 15 | 16 | 23)
                && self.stored.contains_frame(&sha3_256_bytes(frame))
        };
        if received.deferred_charge {
            if !duplicate {
                if let Some(msg) = self
                    .engine
                    .discarded_gossip(ValidatorId(received.peer_id), frame)
                {
                    if let MessageBody::Check { time, .. } = msg.body {
                        let view = self
                            .engine
                            .view_for_slot(self.engine.lowest_unratified_slot());
                        self.peer_marks.observe(view, msg.sender, time);
                    }
                    return Ok(false);
                }
            }
            self.charge(&received, PeerCharge::Valid)?;
            if !self.peers.contains_key(&addr) {
                return Ok(false);
            }
        }
        if duplicate {
            self.charge(&received, PeerCharge::Duplicate)?;
            if let Some(digest) = exact_check_digest {
                if let Some(peer) = self.peers.get_mut(&addr) {
                    peer.remember_check(digest, Instant::now());
                }
            }
            return Ok(false);
        }
        if code == 31 {
            *self.traffic.received.entry(code).or_default() += 1;
            return Ok(false);
        }
        if matches!(code, 20 | 22 | 24 | 26) {
            let pending = &self.peers[&addr].answers;
            let (queued, draining) = self.transport.queued_answers(addr);
            let portions = pending
                .iter()
                .filter(|(r, _)| kind(&r.frame, self.chain.len()) == 24)
                .count();
            if (code == 24 && (draining || portions != 0))
                || (code != 24 && queued + pending.len() - portions >= MAX_OPEN_SINGLES)
            {
                self.transport.disconnect(addr);
                return Ok(false);
            }
            if code == 24 {
                self.peers
                    .get_mut(&addr)
                    .unwrap()
                    .recent_checks
                    .prune_expired(Instant::now());
            }
            let empty_omit = BTreeSet::new();
            let omit_checks = if code == 24 {
                &self.peers[&addr].recent_checks.set
            } else {
                &empty_omit
            };
            match self.engine.receive_request_with_limit_omitting_checks(
                frame,
                sender,
                &received.peer_key,
                self.portion_max_bytes,
                omit_checks,
            ) {
                Ok(out) if !out.is_empty() => {
                    *self.traffic.received.entry(code).or_default() += 1;
                    self.peers
                        .get_mut(&addr)
                        .unwrap()
                        .answers
                        .push_back((received, out.into()));
                }
                result => {
                    let event = if matches!(result, Err(Error::Signature(_))) {
                        PeerCharge::BadSignature
                    } else {
                        PeerCharge::Malformed
                    };
                    self.charge(&received, event)?;
                    self.transport.disconnect(addr);
                }
            }
            return Ok(false);
        }

        // Peek only for cheap rejection and key selection. The engine is
        // the authoritative parser and signature verifier for agreement.
        if self.engine.is_pruned(slot) && !matches!(code, 5 | 8 | 12) {
            return self.ignored();
        }
        let keys = self.engine.known_keys();
        // The transport matched DONT-HAVE and verified it with the session peer's key.
        if !matches!(code, 25 | 27) && !keys.contains_key(&sender) {
            // A PORTION answerer's session key can authenticate the envelope
            // before GET-KEY. Its points were parsed, but we cannot store it.
            if matches!(code, 15 | 16) && received.checked.is_none() {
                self.charge(&received, PeerCharge::Malformed)?;
                return Ok(false);
            }
            if self.engine.trusts_in_any_view(sender)
                || (matches!(code, 15 | 16) && self.engine.is_coin_participant(sender))
            {
                self.missing_keys.insert(sender);
            }
            return self.ignored();
        }
        let mut prior_view = None;
        if let Some(SingleTarget::View(id)) = received.answered {
            let owner = ValidatorId(id);
            if code == 21 && !keys.contains_key(&owner) {
                self.missing_keys.insert(owner);
                return Ok(false);
            }
            prior_view = self
                .engine
                .signed_views()
                .get(&owner)
                .map(|s| s.view().number);
        }
        let key_count = keys.len();
        let start = self.engine.stored_messages().len();
        let result = match received.checked.take() {
            Some(checked) => self.engine.receive_checked(frame, *checked),
            None => self.engine.receive(frame),
        };
        let out = match result {
            Ok(out) => out,
            Err(Error::Duplicate) => {
                self.charge(&received, PeerCharge::Duplicate)?;
                return Ok(false);
            }
            Err(Error::WrongAmendment | Error::ConflictingInput | Error::ConflictingProposal) => {
                return self.ignored();
            }
            Err(err) => {
                let event = if matches!(err, Error::Signature(_) | Error::InvalidSignature) {
                    PeerCharge::BadSignature
                } else {
                    PeerCharge::Malformed
                };
                self.charge(&received, event)?;
                return Ok(false);
            }
        };
        let verified_check_digest = self.engine.take_verified_check_digest();
        // A fresh signature changes the stored-frame hash. Let the engine
        // process it normally before applying the same live repeat charge.
        let start = self.index_start(start);
        let added_empty = self.engine.stored_messages()[start..].is_empty();
        let stranger_resigned_stored_duplicate = !received.requested
            && !received.repeated_live()
            && added_empty
            && !self.transport.is_tracked_peer(received.peer_id)
            && match code {
                4 => {
                    verified_check_digest.is_some()
                        || self.engine.has_stored_check_payload(&received.frame)
                }
                1..=3 | 5..=13 => self.stored.contains_payload(&received.frame),
                _ => false,
            };
        if received.repeated_live() || stranger_resigned_stored_duplicate {
            self.charge(&received, PeerCharge::Duplicate)?;
        }
        if code == 4 && self.peers.contains_key(&addr) {
            if let Some(digest) = verified_check_digest {
                self.peers
                    .get_mut(&addr)
                    .unwrap()
                    .remember_check(digest, Instant::now());
            }
        }
        *self.traffic.received.entry(code).or_default() += 1;
        let keys_changed = self.engine.known_keys().len() != key_count;
        if keys_changed {
            self.missing_keys
                .retain(|id| !self.engine.known_keys().contains_key(id));
        }
        let view_changed = matches!(received.answered, Some(SingleTarget::View(id))
            if code == 21 && self.engine.signed_views().get(&ValidatorId(id)).map(|s| s.view().number) != prior_view);
        if view_changed {
            self.expand_frontier();
        }
        let dirty = !added_empty || keys_changed || view_changed;
        if !dirty
            && out.is_empty()
            && code != 25
            && !received.repeated_live()
            && !stranger_resigned_stored_duplicate
        {
            self.traffic.unsolicited += 1;
        }
        // Include newly authenticated frames in duplicate checks in this batch.
        self.stored
            .extend(&self.engine.stored_messages()[start..], self.chain.len());
        sends.extend(out);
        Ok(dirty)
    }
}

fn send_answer(
    transport: &mut CobaltV2Transport<'_>,
    traffic: &mut Traffic,
    request: &ReceivedFrame,
    frame: &[u8],
    chain_len: usize,
) -> io::Result<bool> {
    // try_send_answer binds the reply to this connection and meters
    // AnswerBytes only on successful admission to the outbound queue.
    match transport.try_send_answer(request, frame) {
        Ok(()) => {
            let code = kind(frame, chain_len);
            *traffic.sent.entry(code).or_default() += 1;
            if kind(&request.frame, chain_len) == 24 {
                *traffic.sync_answers.entry(code).or_default() += 1;
            }
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
            traffic.backpressure += 1;
            Ok(false)
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionAborted | io::ErrorKind::NotConnected
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

// Called only for locally encoded or authenticated, complete frames.
fn kind(frame: &[u8], chain_len: usize) -> u8 {
    frame[4 + chain_len + 32 + 8]
}

fn enqueue(
    transport: &mut CobaltV2Transport,
    traffic: &mut Traffic,
    addr: SocketAddr,
    frame: &[u8],
    chain_len: usize,
) -> io::Result<bool> {
    match transport.try_send(addr, frame) {
        Ok(()) => {
            *traffic.sent.entry(kind(frame, chain_len)).or_default() += 1;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
            traffic.backpressure += 1;
            Ok(false)
        }
        Err(e) if e.kind() == io::ErrorKind::NotConnected => Ok(false),
        Err(e) => Err(e),
    }
}

/// Local control protocol. One JSON command per line on a private control
/// pipe. Proposals, approvals and views carry canonical Appendix A bytes.
/// Do not expose this interface on the validator network.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Connect(SocketAddr, Option<[u8; 32]>),
    Disconnect(SocketAddr),
    DisconnectId([u8; 32]),
    Propose(Vec<u8>),
    OperatorYes(Vec<u8>),
    OperatorWithdrawYes(Vec<u8>),
    AdvanceTime(u64),
    ConfirmClockJump(u64),
    Tick(u64),
    BinaryCoin(u64, u32, u32, bool),
    ValueCoin(u64, u32, Vec<u8>),
    PrepareViewChange(Vec<u8>),
    ViewChangeReport,
    ConfirmViewChange,
    InstallView(Vec<u8>),
    /// Final block time X, final Z, and each listed (slot, amendment digest, time).
    MarkBlockFinal(u64, u64, Vec<(u64, Vec<u8>, u64)>),
    PruneFinalized,
    Status(u64),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Projection {
    pub applied_through: u64,
    pub previous: Vec<u8>,
    pub validators: Vec<([u8; 32], Vec<u8>)>,
    pub coin_keys: Vec<([u8; 32], Vec<u8>)>,
    pub switches: BTreeMap<String, bool>,
    pub settings: BTreeMap<String, u64>,
    pub rules_known: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Status {
    pub view_change_report: Option<Vec<ViewLinkImpact>>,
    pub address: SocketAddr,
    pub connections: usize,
    pub known_keys: usize,
    pub ratified: BTreeMap<u64, (Vec<u8>, u64)>,
    pub slot_state: Projection,
    pub pending: usize,
    pub complete: bool,
    pub last_check: Option<u64>,
    pub binary_coins: Vec<(u32, u32)>,
    pub value_coins: Vec<u32>,
    pub coin_shares_still_needed: bool,
    pub pending_coin_keys: Vec<CoinWait>,
    pub missing_local_coin_keys: Vec<String>,
    pub traffic: Traffic,
}

fn control_digest(bytes: Vec<u8>) -> io::Result<Digest> {
    Ok(Digest(
        bytes.try_into().map_err(|_| invalid(Error::Length))?,
    ))
}

impl CobaltV2Node<'_> {
    pub fn control(&mut self, command: Control) -> io::Result<Status> {
        use Control::*;
        match command {
            Connect(addr, id) => self.connect(addr, id.map(ValidatorId))?,
            Disconnect(addr) => self.disconnect(addr),
            DisconnectId(id) => self.disconnect_id(ValidatorId(id)),
            Propose(bytes) => {
                self.propose(Amendment::decode(&bytes, self.check).map_err(invalid)?)?
            }
            OperatorYes(bytes) => {
                self.operator_yes(Amendment::decode(&bytes, self.check).map_err(invalid)?)?
            }
            OperatorWithdrawYes(bytes) => self.operator_withdraw_yes(control_digest(bytes)?)?,
            AdvanceTime(now) => self.advance_time(now)?,
            ConfirmClockJump(now) => self.confirm_clock_jump(now)?,
            Tick(now) => self.tick(now)?,
            BinaryCoin(k, q, r, bit) => self.deliver_binary_coin(k, q, r, bit)?,
            ValueCoin(k, r, coin) => {
                self.deliver_value_coin(k, r, coin.try_into().map_err(|_| invalid(Error::Length))?)?
            }
            PrepareViewChange(bytes) => {
                self.prepare_view_change(TrustView::decode(&bytes).map_err(invalid)?)?
            }
            ViewChangeReport => {}
            ConfirmViewChange => self.confirm_view_change()?,
            InstallView(bytes) => self.install_view(TrustView::decode(&bytes).map_err(invalid)?)?,
            MarkBlockFinal(x, z, entries) => {
                let listed = entries
                    .into_iter()
                    .map(|(slot, digest, time)| {
                        Ok((
                            slot,
                            Value {
                                amendment_digest: control_digest(digest)?,
                                time,
                            },
                        ))
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                self.mark_block_final_at(x, z, listed)?;
            }
            PruneFinalized => self.prune_finalized()?,
            Status(z) => return self.status(z),
        }
        self.status(self.engine.last_check_t().unwrap_or(0))
    }

    /// Estimate local time minus the median latest CHECK of a strict majority
    /// of distinct peers in the open slot's view. Ignore marks more than two
    /// minutes behind X. Out-of-window observations also expire on receipt age.
    pub(crate) fn clock_offset_ms(&self, now_ms: u64) -> Option<i64> {
        if now_ms == 0 {
            return None;
        }
        let view = self
            .engine
            .view_for_slot(self.engine.lowest_unratified_slot());
        let mut peers = view.trusted_list();
        peers.remove(&view.owner);
        let since = now_ms.saturating_sub(PeerMarks::MAX_AGE.as_millis() as u64);
        let observed = self
            .peer_marks
            .latest
            .iter()
            .filter_map(|(&id, &(t, seen))| {
                (t >= since && seen.elapsed() <= PeerMarks::MAX_AGE).then_some((id, t))
            });
        let mut latest = BTreeMap::<ValidatorId, u64>::new();
        for (id, t) in self.engine.check_times_since(since).chain(observed) {
            if peers.contains(&id) {
                let entry = latest.entry(id).or_default();
                *entry = (*entry).max(t);
            }
        }
        if latest.len() <= peers.len() / 2 {
            return None;
        }
        let mut times: Vec<_> = latest.into_values().collect();
        times.sort_unstable();
        let median = times[(times.len() - 1) / 2].midpoint(times[times.len() / 2]);
        let offset = i128::from(now_ms) - i128::from(median);
        Some(offset.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64)
    }

    /// `through` is the requested COB-16 completeness target, not local time.
    pub fn status(&self, through: u64) -> io::Result<Status> {
        self.running()?;
        let e = &self.engine;
        let state = e.slot_state();
        let open = e.lowest_unratified_slot();
        Ok(Status {
            view_change_report: self.view_change_report()?,
            address: self.local_addr()?,
            connections: self.peers.len(),
            known_keys: e.known_keys().len(),
            ratified: e
                .ratified()
                .iter()
                .map(|(&k, v)| (k, (v.amendment_digest.0.to_vec(), v.time)))
                .collect(),
            slot_state: Projection {
                applied_through: state.applied_through,
                previous: state.previous.0.to_vec(),
                validators: state
                    .validators
                    .iter()
                    .map(|(id, keys)| (id.0, keys.block_key.to_vec()))
                    .collect(),
                coin_keys: state
                    .coin_keys
                    .iter()
                    .map(|(id, key)| (id.0, key.as_bytes().to_vec()))
                    .collect(),
                switches: state.switches.clone(),
                settings: state.settings.clone(),
                rules_known: state.rules_known,
            },
            pending: e.pending().len(),
            complete: e.is_complete_up_to(through),
            last_check: e.last_check_t(),
            binary_coins: e.awaiting_binary_coins(open),
            value_coins: e.awaiting_value_coins(open),
            coin_shares_still_needed: e.coin_shares_still_needed(),
            pending_coin_keys: e.pending_coin_keys(),
            missing_local_coin_keys: e
                .missing_local_coin_keys()
                .into_iter()
                .map(|pk| postfiat_crypto_provider::bytes_to_hex(pk.as_bytes()))
                .collect(),
            traffic: self.traffic.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_consensus_cobalt::v2::slots::{RuleCatalog, CHECK_INTERVAL_MS as STEP};
    use postfiat_consensus_cobalt::v2::wire::{
        AmendmentBody, Chain, CoinKey, EssentialSubset, Message,
    };
    use postfiat_crypto_provider::{
        cobalt_coin::take_coin_pairings, signature, SignatureScheme::MlDsa87,
    };

    fn signer(i: u8) -> SignatureKeyPair {
        signature::keygen_from_seed(MlDsa87, &[i; 32]).unwrap()
    }

    fn check(pk: &[u8; 96]) -> bool {
        *pk == [0x81; 96]
    }

    fn config(owner: &SignatureKeyPair) -> NodeConfig {
        let id = ValidatorId::from_public_key(&owner.public_key).unwrap();
        let subset = EssentialSubset::new(vec![id], 0, 1).unwrap();
        let view = TrustView::new(
            Chain::new("node", [1; 48], 2).unwrap(),
            id,
            1,
            1,
            vec![subset],
        )
        .unwrap();
        NodeConfig::new(
            "127.0.0.1:0".parse().unwrap(),
            view,
            GenesisConfig {
                start_digest: Digest([7; 48]),
                first_time: 2 * STEP,
                find_delay_ms: 0,
                rule_switch_delay_ms: 0,
                initial_validators: BTreeMap::from([(
                    id,
                    postfiat_consensus_cobalt::v2::wire::ValidatorKeys::new(
                        signer(3).public_key.as_slice().try_into().unwrap(),
                        [1; 64],
                    ),
                )]),
                initial_coin_subsets: BTreeMap::new(),
                initial_coin_keys: BTreeSet::from([(
                    id,
                    CoinKey::new([0x81; 96], &check).unwrap(),
                )]),
                catalog: RuleCatalog::default(),
            },
        )
    }

    fn peer<'a>(
        node: &mut CobaltV2Node<'_>,
        remote: &'a SignatureKeyPair,
    ) -> (CobaltV2Transport<'a>, ReceivedFrame) {
        let mut peer = CobaltV2Transport::bind(
            "127.0.0.1:0".parse().unwrap(),
            TransportConfig::default(),
            node.chain.clone(),
            remote,
            BTreeSet::<ValidatorId>::new(),
        )
        .unwrap();
        node.connect(peer.local_addr().unwrap(), None).unwrap();
        let request = next_request(node, &mut peer);
        (peer, request)
    }

    fn next_request(
        node: &mut CobaltV2Node<'_>,
        peer: &mut CobaltV2Transport<'_>,
    ) -> ReceivedFrame {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            node.poll().unwrap();
            if let Some(request) = peer.poll().unwrap().pop() {
                assert!(matches!(kind(&request.frame, node.chain.len()), 24 | 26));
                return request;
            }
            assert!(Instant::now() < end);
        }
    }

    #[test]
    fn lost_snapshot_cannot_restart_an_existing_validator_as_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let owner = signer(1);
        let open = || CobaltV2Node::open_existing(dir.path(), config(&owner), &owner, &check);
        assert_eq!(open().err().unwrap().kind(), io::ErrorKind::NotFound);
        let mut node =
            CobaltV2Node::create_new(dir.path(), config(&owner), &owner, &check).unwrap();
        node.tick(2 * STEP).unwrap();
        drop(node);
        let snapshot = dir.path().join("cobalt-v2.snapshot");
        std::fs::remove_file(&snapshot).unwrap();
        assert_eq!(open().err().unwrap().kind(), io::ErrorKind::NotFound);
        assert!(!snapshot.exists());
    }

    #[test]
    fn each_new_peer_gets_missing_key_and_messages_requests_with_a_one_frame_queue() {
        let dir = tempfile::tempdir().unwrap();
        let owner = signer(1);
        let mut cfg = config(&owner);
        cfg.transport.queue_depth = 1;
        let missing = ValidatorId::from_public_key(&signer(4).public_key).unwrap();
        cfg.view = TrustView::new(
            cfg.view.chain,
            cfg.view.owner,
            1,
            1,
            vec![EssentialSubset::new(vec![missing], 0, 1).unwrap()],
        )
        .unwrap();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        // Leave the first peer's GET-KEY unanswered across the next dial.
        for i in [2, 3] {
            let remote = signer(i);
            let (mut client, first) = peer(&mut node, &remote);
            let second = next_request(&mut node, &mut client);
            let decode = |request: &ReceivedFrame| {
                Message::decode(&request.frame, Some(&owner.public_key), &check)
                    .unwrap()
                    .body
            };
            assert_eq!(decode(&second), MessageBody::GetKey(missing));
            assert!(
                matches!(decode(&first), MessageBody::GetMessages { senders, .. } if senders.is_empty())
            );
            assert_eq!(node.interrupted_portions.len(), 1);
            if i == 3 {
                use postfiat_consensus_cobalt::v2::wire::DontHaveRequest;
                assert!(!node.engine.known_keys().contains_key(&id(&remote)));
                let answer = MessageBody::DontHave(DontHaveRequest::GetKey(missing));
                client
                    .try_send_answer(&second, &encoded(&remote, 0, answer))
                    .unwrap();
                drive_until(|| {
                    client.poll().unwrap();
                    node.poll().unwrap();
                    node.traffic.received.contains_key(&25)
                });
                assert_eq!(node.traffic.unsolicited, 0);
                let addr = client.local_addr().unwrap();
                let empty = portion_header(&owner, &remote, &first, 0, 0);
                client.try_send_answer(&first, &empty).unwrap();
                drive_until(|| {
                    client.poll().unwrap();
                    node.poll().unwrap();
                    !node.transport.has_open_portion(addr)
                });
                // Hold the only queue entry through two attempts to sync.
                assert!(node.single(addr, SingleTarget::Key(id(&remote).0)).unwrap());
                let before = node.traffic.backpressure;
                node.sync(&[addr]).unwrap();
                node.sync(&[addr]).unwrap();
                assert_eq!(node.traffic.backpressure, before + 2);
                assert_eq!(node.traffic.resumed_portions, 0);
            }
        }
    }

    #[test]
    fn failed_first_coin_start_leaves_store_unclaimed_for_retry() {
        use crate::cobalt_v2_coin_store::CoinSecretStore;
        use postfiat_consensus_cobalt::v2::coin::{CoinSubsetSpec, LocalCoinSecrets};
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;

        let dir = tempfile::tempdir().unwrap();
        let owner = signer(1);
        let key = CoinKey::coefficient(
            CoinSecretShare::from_bytes(&[1; 32])
                .unwrap()
                .public_key()
                .unwrap(),
        )
        .unwrap();
        let configured = || {
            let mut cfg = config(&owner);
            let dealer = cfg.view.owner;
            let subset = EssentialSubset::new(vec![dealer], 0, 1).unwrap();
            cfg.genesis.initial_coin_keys = BTreeSet::from([(dealer, key.clone())]);
            cfg.genesis.initial_coin_subsets =
                BTreeMap::from([(key.clone(), vec![subset.clone()])]);
            cfg.coin = Some(CoinNodeConfig {
                specs: vec![CoinKeySpec {
                    dealer,
                    public_key: key.clone(),
                    subsets: BTreeMap::from([(
                        subset.digest(&cfg.view.chain),
                        CoinSubsetSpec {
                            subset,
                            commitment: vec![key.clone()],
                        },
                    )]),
                }],
                store: CoinSecretStore::new(dir.path()),
            });
            cfg
        };
        let refuse = |cfg| {
            assert!(CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).is_err());
            for name in ["cobalt-v2.lock", "cobalt-v2.snapshot"] {
                assert!(!dir.path().join(name).exists());
            }
        };
        refuse(configured());
        let store = CoinSecretStore::new(dir.path());
        let mut wrong = LocalCoinSecrets::default();
        wrong
            .dealer_secrets
            .insert(key.clone(), CoinSecretShare::from_bytes(&[2; 32]).unwrap());
        store.save(&wrong).unwrap();
        refuse(configured());
        store.save(&LocalCoinSecrets::default()).unwrap();
        let mut mismatch = configured();
        mismatch.coin.as_mut().unwrap().specs[0].dealer = id(&signer(2));
        refuse(mismatch);
        let missing = postfiat_crypto_provider::bytes_to_hex(key.as_bytes());
        let node = CobaltV2Node::create_new(dir.path(), configured(), &owner, &check).unwrap();
        assert_eq!(
            node.status(0).unwrap().missing_local_coin_keys,
            std::slice::from_ref(&missing)
        );
        drop(node);
        let node = CobaltV2Node::open_existing(dir.path(), configured(), &owner, &check).unwrap();
        assert_eq!(node.status(0).unwrap().missing_local_coin_keys, [missing]);
        drop(node);
        let mut local = LocalCoinSecrets::default();
        let cfg = configured();
        let digest = *cfg.coin.as_ref().unwrap().specs[0]
            .subsets
            .keys()
            .next()
            .unwrap();
        local.holder_shares.insert(
            (key.clone(), digest, 1),
            CoinSecretShare::from_bytes(&[1; 32]).unwrap(),
        );
        store.save(&local).unwrap();
        let node = CobaltV2Node::open_existing(dir.path(), cfg, &owner, &check).unwrap();
        let status = node.status(0).unwrap();
        assert!(status.missing_local_coin_keys.is_empty());
        assert!(status.coin_shares_still_needed);
    }

    fn coin_config(
        owner: &SignatureKeyPair,
        remote: &SignatureKeyPair,
        dir: &std::path::Path,
        pk: &CoinKey,
    ) -> (NodeConfig, Digest) {
        use crate::cobalt_v2_coin_store::CoinSecretStore;
        use postfiat_consensus_cobalt::v2::coin::{CoinSubsetSpec, LocalCoinSecrets};

        let mut cfg = config(owner);
        let chain = cfg.view.chain.clone();
        let subset = EssentialSubset::new(vec![id(remote)], 0, 1).unwrap();
        let digest = subset.digest(&chain);
        let store = CoinSecretStore::new(dir);
        store.save(&LocalCoinSecrets::default()).unwrap();
        cfg.known_keys
            .push(remote.public_key.as_slice().try_into().unwrap());
        cfg.genesis.initial_coin_keys = BTreeSet::from([(cfg.view.owner, pk.clone())]);
        cfg.genesis.initial_coin_subsets = BTreeMap::from([(pk.clone(), vec![subset.clone()])]);
        cfg.coin = Some(CoinNodeConfig {
            specs: vec![CoinKeySpec {
                dealer: cfg.view.owner,
                public_key: pk.clone(),
                subsets: BTreeMap::from([(
                    digest,
                    CoinSubsetSpec {
                        subset,
                        commitment: vec![pk.clone()],
                    },
                )]),
            }],
            store,
        });
        (cfg, digest)
    }

    fn coin_page(
        remote: &SignatureKeyPair,
        slot: u64,
        tag: Digest,
        pk: &CoinKey,
        subset_digest: Digest,
        signature: [u8; 48],
    ) -> [Vec<u8>; 2] {
        use postfiat_consensus_cobalt::v2::wire::check_cobalt_coin_key;
        let mut page = [
            encoded(
                remote,
                slot,
                MessageBody::Share {
                    tag,
                    public_key: pk.clone(),
                    subset_digest,
                    place: 1,
                    share: signature,
                },
            ),
            encoded(
                remote,
                slot,
                MessageBody::Coin {
                    tag,
                    public_key: pk.clone(),
                    signature,
                },
            ),
        ];
        page.sort_by_cached_key(|f| {
            Message::decode(f, Some(&remote.public_key), &check_cobalt_coin_key)
                .unwrap()
                .digest()
                .unwrap()
        });
        page
    }

    #[test]
    fn later_round_gossip_and_portions_are_consumed_only_at_the_coin_step() {
        use postfiat_consensus_cobalt::v2::binary::BitSet;
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        use MessageBody::*;
        let (owner, remote) = (signer(1), signer(2));
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        for portion in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (mut cfg, digest) = coin_config(&owner, &remote, dir.path(), &pk);
            cfg.view = remote_config(&owner, &remote).view;
            let tag = Digest::coin_tag(&cfg.view.chain, 1, 7, Some(0));
            let page = coin_page(
                &remote,
                1,
                tag,
                &pk,
                digest,
                secret.sign_tag(&tag.0).unwrap(),
            );
            let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
            let (mut client, req) = peer(&mut node, &remote);
            if portion {
                client
                    .try_send_answer(&req, &portion_header(&owner, &remote, &req, 2, 0))
                    .unwrap();
            }
            for f in &page {
                if portion {
                    client.try_send_answer(&req, f).unwrap();
                } else {
                    client.try_send(req.addr, f).unwrap();
                }
            }
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.engine.stored_messages().len() == 2
            });
            assert_eq!(node.store.load().unwrap().frames, page);
            let charged: usize = page.iter().map(|f| f.len() - 4).sum();
            assert_eq!(node.engine.speculative_bytes(id(&remote)), charged);
            let value = Value {
                amendment_digest: Digest([8; 48]),
                time: 2 * STEP,
            };
            for body in [
                ValueFinish { round: 7, value },
                BinaryInit {
                    cob10_round: 7,
                    round: 0,
                    bit: true,
                },
                BinaryAux {
                    cob10_round: 7,
                    round: 0,
                    bit: true,
                },
            ] {
                client
                    .try_send(req.addr, &encoded(&remote, 1, body))
                    .unwrap();
            }
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.traffic.received.contains_key(&11)
            });
            assert!(!node.traffic.sent.keys().any(|t| matches!(t, 15 | 16)));
            let before = node.engine.speculative_bytes(id(&remote));
            let conf = encoded(
                &remote,
                1,
                BinaryConf {
                    cob10_round: 7,
                    round: 0,
                    set: BitSet::One,
                },
            );
            client.try_send(req.addr, &conf).unwrap();
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.engine.stored_coins().contains_key(&1)
            });
            assert_eq!(node.engine.stored_coins()[&1].binary[0].0, 7);
            assert_eq!(
                node.engine.speculative_bytes(id(&remote)),
                before + conf.len() - 4 - charged
            );
            assert_eq!(node.traffic.sent[&16], 1);
            assert_eq!(
                (node.traffic.malformed, node.traffic.bad_signatures),
                (0, 0)
            );
        }
    }

    #[test]
    fn later_round_and_repeated_start_gossip_each_cost_one_point() {
        use postfiat_consensus_cobalt::v2::wire::start_coin_tag;
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, remote) = (signer(1), signer(2));
        let dir = tempfile::tempdir().unwrap();
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        let (mut cfg, digest) = coin_config(&owner, &remote, dir.path(), &pk);
        cfg.view = remote_config(&owner, &remote).view;
        cfg.transport.charges.drop_threshold = 4;
        cfg.transport.charges.decay_per_sec = 0;
        let start = start_coin_tag(&cfg.view.chain, &pk);
        let tag = Digest::coin_tag(&cfg.view.chain, 1, 2, Some(3));
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, req) = peer(&mut node, &remote);
        let proof = encoded(
            &remote,
            0,
            MessageBody::Share {
                tag: start,
                public_key: pk.clone(),
                subset_digest: digest,
                place: 1,
                share: secret.sign_tag(&start.0).unwrap(),
            },
        );
        for _ in 0..2 {
            client.try_send(req.addr, &proof).unwrap();
        }
        let page = coin_page(
            &remote,
            1,
            tag,
            &pk,
            digest,
            secret.sign_tag(&tag.0).unwrap(),
        );
        for f in &page {
            client.try_send(req.addr, f).unwrap();
        }
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.engine.stored_messages().len() == 2
        });
        assert_eq!(node.traffic.charge_drops, 0);
        assert_eq!(node.store.load().unwrap().frames, page);
        assert_eq!(
            (node.traffic.malformed, node.traffic.bad_signatures),
            (0, 0)
        );
        client.try_send(req.addr, &proof).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.traffic.charge_drops == 1
        });
        assert_eq!(node.peers().count(), 0);
    }

    #[test]
    fn invalid_coin_portion_disconnects_and_preserves_the_original_request() {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, remote) = (signer(1), signer(2));
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        for case in 0..7 {
            let dir = tempfile::tempdir().unwrap();
            let (mut cfg, digest) = coin_config(&owner, &remote, dir.path(), &pk);
            cfg.view = remote_config(&owner, &remote).view;
            if case == 5 {
                cfg.known_keys.clear();
            }
            let tag = Digest::coin_tag(&cfg.view.chain, 1, 7, Some(0));
            let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
            let (mut client, req) = peer(&mut node, &remote);
            let mut point = secret.sign_tag(&tag.0).unwrap();
            match case {
                0 | 1 | 6 => point = secret.sign_tag(&[9; 48]).unwrap(),
                2 => point.fill(0),
                3 => {
                    point.fill(0);
                    point[0] = 0xc0;
                }
                _ => {}
            }
            let body = if case % 2 == 0 {
                MessageBody::Share {
                    tag,
                    public_key: pk.clone(),
                    subset_digest: digest,
                    place: 1,
                    share: point,
                }
            } else {
                MessageBody::Coin {
                    tag,
                    // Sign the malformed G2 with a valid session envelope.
                    public_key: if case == 5 {
                        CoinKey::new([0x81; 96], &check).unwrap()
                    } else {
                        pk.clone()
                    },
                    signature: point,
                }
            };
            // Slot zero cannot fall inside a GET-MESSAGES range. The
            // transport checks the envelope and leaves the cursor intact.
            let mut bad = encoded(&remote, u64::from(case != 6), body);
            if case == 4 {
                *bad.last_mut().unwrap() ^= 1;
            }
            take_coin_pairings();
            client
                .try_send_answer(&req, &portion_header(&owner, &remote, &req, 1, 1))
                .unwrap();
            client.try_send_answer(&req, &bad).unwrap();
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.peers().count() == 0
            });
            assert_eq!(take_coin_pairings(), usize::from(case <= 1));
            if case == 6 {
                assert_eq!(
                    (node.traffic.malformed, node.traffic.bad_signatures),
                    (0, 0)
                );
            }
            assert_eq!(node.traffic.continued_portions, 0);
            assert_eq!(node.interrupted_portions[&id(&remote)].frame, req.frame);
            assert!(node.engine.stored_messages().is_empty());
            let (_replacement, resumed) = peer(&mut node, &remote);
            assert_eq!(resumed.frame, req.frame);
        }
    }

    #[test]
    fn portion_before_directory_discovery_advances_the_mark_without_pairing() {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, remote) = (signer(1), signer(2));
        let dir = tempfile::tempdir().unwrap();
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        let (mut cfg, digest) = coin_config(&owner, &remote, dir.path(), &pk);
        cfg.known_keys.clear();
        let tag = Digest::coin_tag(&cfg.view.chain, 1, 7, None);
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, req) = peer(&mut node, &remote);
        // Canonical points for the wrong tag. The session authenticates the
        // answerer, but agreement still needs its directory entry.
        let page = coin_page(
            &remote,
            1,
            tag,
            &pk,
            digest,
            secret.sign_tag(&[9; 48]).unwrap(),
        );
        let mark = node
            .engine
            .check_coin_gossip(&page[1])
            .unwrap()
            .message()
            .digest()
            .unwrap();
        take_coin_pairings();
        client
            .try_send_answer(&req, &portion_header(&owner, &remote, &req, 2, 1))
            .unwrap();
        for f in page {
            client.try_send_answer(&req, &f).unwrap();
        }
        let next = loop {
            let next = next_request(&mut node, &mut client);
            if kind(&next.frame, node.chain.len()) == 24 {
                break next;
            }
        };
        assert!(matches!(
            Message::decode(&next.frame, Some(&owner.public_key), &check).unwrap().body,
            MessageBody::GetMessages { first_slot: 1, start: 1, mark: m, .. } if m == mark
        ));
        assert!(!node.engine.known_keys().contains_key(&id(&remote)));
        assert!(node.engine.stored_messages().is_empty());
        assert_eq!(take_coin_pairings(), 0);
        assert_eq!(node.traffic.malformed, 0);
    }

    fn holder_page(
        remote: &SignatureKeyPair,
        pk: &CoinKey,
        subset_digest: Digest,
        secret: &postfiat_crypto_provider::cobalt_coin::CoinSecretShare,
        shares_only: bool,
        proof: Option<MessageBody>,
    ) -> Vec<Vec<u8>> {
        let mut page = Vec::new();
        for i in 0..48 {
            let tag = Digest([i; 48]);
            let signature = secret.sign_tag(&tag.0).unwrap();
            let body = if shares_only || i % 2 == 0 {
                MessageBody::Share {
                    tag,
                    public_key: pk.clone(),
                    subset_digest,
                    place: 1,
                    share: signature,
                }
            } else {
                MessageBody::Coin {
                    tag,
                    public_key: pk.clone(),
                    signature,
                }
            };
            page.push(message(remote, 1, body));
        }
        page.extend(proof.map(|body| message(remote, 1, body)));
        page.sort_by_cached_key(|m| m.digest().unwrap());
        page.into_iter()
            .map(|m| m.encode(Some(remote)).unwrap())
            .collect()
    }

    #[test]
    fn ratified_slot_portion_stops_unless_it_stored_a_new_proof() {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, holder, a, b) = (signer(1), signer(2), signer(4), signer(5));
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        for (pruned, late_proof) in [(false, false), (true, false), (false, true)] {
            let dir = tempfile::tempdir().unwrap();
            let (mut cfg, digest) = coin_config(&owner, &holder, dir.path(), &pk);
            let mut ids = vec![id(&holder), id(&a), id(&b)];
            ids.sort();
            cfg.view = TrustView::new(
                cfg.view.chain,
                id(&owner),
                1,
                1,
                vec![EssentialSubset::new(ids, 0, 2).unwrap()],
            )
            .unwrap();
            for signer in [&a, &b] {
                cfg.known_keys
                    .push(signer.public_key.as_slice().try_into().unwrap());
            }
            let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
            let (mut client, req) = peer(&mut node, &holder);
            assert!(matches!(
                Message::decode(&req.frame, Some(&owner.public_key), &check)
                    .unwrap()
                    .body,
                MessageBody::GetMessages { first_slot: 1, .. }
            ));
            let amendment = Amendment {
                chain: node.engine.view_for_slot(1).chain.clone(),
                slot: 1,
                previous: Digest([7; 48]),
                body: AmendmentBody::RuleSwitch {
                    name: "flag".into(),
                    enabled: true,
                },
            };
            let value = Value {
                time: 2 * STEP,
                amendment_digest: amendment.digest().unwrap(),
            };
            node.propose(amendment).unwrap();
            let accept = MessageBody::Accept {
                time: value.time,
                amendment_digest: value.amendment_digest,
            };
            for body in [
                MessageBody::ValueFinish { round: 0, value },
                MessageBody::BinaryFinish {
                    cob10_round: 0,
                    round: 0,
                    bit: true,
                },
                accept.clone(),
            ] {
                for signer in [&a, &b] {
                    node.change(|e| e.receive(&encoded(signer, 1, body.clone())))
                        .unwrap();
                }
            }
            assert_eq!(node.engine.lowest_unratified_slot(), 2);
            if pruned {
                node.mark_block_final(value.time, [(1, value)]).unwrap();
                node.prune_finalized().unwrap();
                assert!(node.engine.is_pruned(1));
            }
            let before = node.engine.stored_messages().len();
            let ignored = node.traffic.unsolicited;
            let page = holder_page(
                &holder,
                &pk,
                digest,
                &secret,
                true,
                late_proof.then_some(accept),
            );
            take_coin_pairings();
            client
                .try_send_answer(
                    &req,
                    &portion_header(&owner, &holder, &req, page.len() as u32, 1),
                )
                .unwrap();
            for f in &page {
                client.try_send_answer(&req, f).unwrap();
            }
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                assert_eq!(node.peers().count(), 1);
                node.traffic.unsolicited == ignored + 48
                    && (!late_proof || node.traffic.continued_portions == 1)
            });
            assert_eq!(node.traffic.received.contains_key(&15), !pruned);
            assert_eq!(take_coin_pairings(), 0);
            assert_eq!(node.traffic.continued_portions, u64::from(late_proof));
            assert_eq!(node.traffic.sent[&24], 1 + u64::from(late_proof));
            assert_eq!(
                node.interrupted_portions.contains_key(&id(&holder)),
                late_proof
            );
            assert_eq!(
                node.transport
                    .has_open_portion(client.local_addr().unwrap()),
                late_proof
            );
            let added = &node.engine.stored_messages()[before..];
            if late_proof {
                assert_eq!(added.len(), 1);
                assert_eq!(kind(&added[0], node.chain.len()), 5);
                assert!(page.contains(&added[0]));
            } else {
                assert!(added.is_empty());
                node.sync(&[client.local_addr().unwrap()]).unwrap();
                assert_eq!(node.interrupted_portions[&id(&holder)].first_slot, 2);
            }
        }
    }

    #[test]
    fn live_copies_of_a_coin_portion_cost_one_point_each() {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, holder) = (signer(1), signer(2));
        let dir = tempfile::tempdir().unwrap();
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        let (mut cfg, digest) = coin_config(&owner, &holder, dir.path(), &pk);
        let page = holder_page(&holder, &pk, digest, &secret, false, None);
        cfg.transport.charges.decay_per_sec = 0;
        cfg.transport.charges.drop_threshold = page.len() as u64;
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, req) = peer(&mut node, &holder);
        take_coin_pairings();
        client
            .try_send_answer(
                &req,
                &portion_header(&owner, &holder, &req, page.len() as u32, 0),
            )
            .unwrap();
        for f in &page {
            client.try_send_answer(&req, f).unwrap();
        }
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.engine.stored_messages().len() == page.len()
        });
        assert_eq!(take_coin_pairings(), page.len());
        for f in &page {
            client.try_send(req.addr, f).unwrap();
        }
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            assert_eq!(node.peers().count(), 1);
            node.traffic.duplicates == page.len() as u64
        });
        assert_eq!(node.traffic.malformed, 0);
        assert_eq!(node.traffic.bad_signatures, 0);
        assert_eq!(node.traffic.charge_drops, 0);
        assert_eq!(take_coin_pairings(), 0);
        assert_eq!(node.store.load().unwrap().frames, page);
        // The first point beyond the budget proves the copies were metered.
        client.try_send(req.addr, &page[0]).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.traffic.charge_drops == 1
        });
    }

    // A two-point budget admits both unsolicited frames. The requested
    // page contains canonical points for the wrong tag and costs nothing.
    // Repeating either discarded frame must then exhaust the budget.
    fn check_discarded_coin_page(
        node: &mut CobaltV2Node<'_>,
        remote: &SignatureKeyPair,
        slot: u64,
        key: &CoinKey,
        digest: Digest,
        secret: &postfiat_crypto_provider::cobalt_coin::CoinSecretShare,
    ) {
        let before = node.engine.stored_messages().len();
        take_coin_pairings();
        let (mut client, req) = peer(node, remote);
        let tag = Digest::coin_tag(&node.engine.view_for_slot(slot).chain, slot, 1, None);
        let gossip = coin_page(
            remote,
            slot,
            tag,
            key,
            digest,
            secret.sign_tag(&tag.0).unwrap(),
        );
        for f in &gossip {
            client.try_send(req.addr, f).unwrap();
        }
        let header = portion_header(node.signer, remote, &req, 2, 0);
        client.try_send_answer(&req, &header).unwrap();
        for f in coin_page(
            remote,
            slot,
            tag,
            key,
            digest,
            secret.sign_tag(&[9; 48]).unwrap(),
        ) {
            client.try_send_answer(&req, &f).unwrap();
        }
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            assert_eq!(node.peers().count(), 1);
            !node.interrupted_portions.contains_key(&id(remote))
        });
        for code in [15, 16] {
            assert_eq!(node.traffic.received[&code], 2);
        }
        assert_eq!(node.engine.stored_messages().len(), before);
        assert_eq!(take_coin_pairings(), 0);
        assert_eq!(
            (node.traffic.malformed, node.traffic.bad_signatures),
            (0, 0)
        );
        assert_eq!(node.traffic.charge_drops, 0);
        client.try_send(req.addr, &gossip[0]).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.traffic.charge_drops == 1
        });
        assert_eq!(node.peers().count(), 0);
    }

    #[test]
    fn beyond_window_and_over_limit_coin_gossip_cost_one_point_without_pairing() {
        use postfiat_consensus_cobalt::v2::slots::MAX_SPECULATIVE_BYTES_PER_SIGNER;
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, remote) = (signer(1), signer(2));
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        for slot in [10, 1] {
            let dir = tempfile::tempdir().unwrap();
            let (mut cfg, digest) = coin_config(&owner, &remote, dir.path(), &pk);
            cfg.view = remote_config(&owner, &remote).view;
            cfg.transport.charges.drop_threshold = 2;
            cfg.transport.charges.decay_per_sec = 0;
            let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
            if slot == 1 {
                let limit = MAX_SPECULATIVE_BYTES_PER_SIGNER;
                let fixed =
                    node.chain.len() + 49 + postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES;
                let values = (0..(limit - fixed) / 56)
                    .map(|i| Value {
                        amendment_digest: Digest([7; 48]),
                        time: (i as u64 + 2) * STEP,
                    })
                    .collect();
                let cont = encoded(&remote, 9, MessageBody::ValueCont { round: 0, values });
                node.change(|engine| engine.receive(&cont)).unwrap();
                assert!(limit - node.engine.speculative_bytes(id(&remote)) < 56);
            }
            check_discarded_coin_page(&mut node, &remote, slot, &pk, digest, &secret);
        }
    }

    #[test]
    fn removed_key_gossip_costs_one_point_and_portions_skip_pairing() {
        use postfiat_crypto_provider::{bytes_to_hex, cobalt_coin::CoinSecretShare};
        let (owner, remote) = (signer(1), signer(2));
        let dir = tempfile::tempdir().unwrap();
        let secrets = [1, 2].map(|i| CoinSecretShare::from_bytes(&[i; 32]).unwrap());
        let keys = secrets
            .each_ref()
            .map(|s| CoinKey::coefficient(s.public_key().unwrap()).unwrap());
        let (mut cfg, digest) = coin_config(&owner, &remote, dir.path(), &keys[0]);
        let (other, _) = coin_config(&owner, &remote, dir.path(), &keys[1]);
        cfg.genesis
            .initial_coin_keys
            .extend(other.genesis.initial_coin_keys);
        cfg.genesis
            .initial_coin_subsets
            .extend(other.genesis.initial_coin_subsets);
        cfg.coin
            .as_mut()
            .unwrap()
            .specs
            .extend(other.coin.unwrap().specs);
        cfg.transport.charges.drop_threshold = 2;
        cfg.transport.charges.decay_per_sec = 0;
        let chain = cfg.view.chain.clone();
        let a = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: cfg.genesis.start_digest,
            body: AmendmentBody::RemoveCoinKey {
                dealer: id(&owner),
                key: keys[0].clone(),
            },
        };
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        node.propose(a.clone()).unwrap();
        node.operator_yes(a).unwrap();
        node.tick(2 * STEP).unwrap();
        for round in 0..32 {
            let tag = Digest::coin_tag(&chain, 1, 0, Some(round));
            for (i, pk) in keys.iter().enumerate() {
                let waits = node.status(0).unwrap().pending_coin_keys;
                assert_eq!(waits.len(), 2 - i);
                assert!(waits
                    .iter()
                    .any(|w| w.public_key == bytes_to_hex(pk.as_bytes())
                        && w.slot == 1
                        && w.tag == bytes_to_hex(&tag.0)
                        && (w.collected, w.required) == (0, 1)));
                let f = encoded(
                    &remote,
                    1,
                    MessageBody::Coin {
                        tag,
                        public_key: pk.clone(),
                        signature: secrets[i].sign_tag(&tag.0).unwrap(),
                    },
                );
                node.change(|e| e.receive(&f)).unwrap();
            }
            if node.engine.slot_state().applied_through == 1 {
                break;
            }
        }
        assert_eq!(node.engine.slot_state().coin_keys.len(), 1);
        let before = node.engine.stored_state();
        check_discarded_coin_page(&mut node, &remote, 2, &keys[0], digest, &secrets[0]);
        assert_eq!(node.engine.stored_state(), before);
    }

    #[test]
    fn exact_and_re_signed_coin_duplicates_pay_only_for_live_delivery() {
        use postfiat_consensus_cobalt::v2::wire::coin_tag;
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;

        let (owner, remote) = (signer(1), signer(2));
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        for (is_share, exact) in [(true, true), (false, true), (true, false), (false, false)] {
            let dir = tempfile::tempdir().unwrap();
            let (mut cfg, subset_digest) = coin_config(&owner, &remote, dir.path(), &pk);
            // Two live deliveries exactly fill the budget. The requested
            // duplicate between them is free even with a fresh envelope.
            cfg.transport.charges.decay_per_sec = 0;
            cfg.transport.charges.drop_threshold = 2;
            let tag = coin_tag(&cfg.view.chain, 2, 0, None).unwrap();
            let signature = secret.sign_tag(&tag.0).unwrap();
            let body = if is_share {
                MessageBody::Share {
                    tag,
                    public_key: pk.clone(),
                    subset_digest,
                    place: 1,
                    share: signature,
                }
            } else {
                MessageBody::Coin {
                    tag,
                    public_key: pk.clone(),
                    signature,
                }
            };
            let first = encoded(&remote, 2, body.clone());
            let [requested, gossip] = std::array::from_fn(|_| {
                if exact {
                    first.clone()
                } else {
                    let signed = encoded(&remote, 2, body.clone());
                    assert_ne!(first, signed);
                    signed
                }
            });
            let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
            let (mut client, request) = peer(&mut node, &remote);
            take_coin_pairings();
            client.try_send(request.addr, &first).unwrap();
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                !node.engine.stored_messages().is_empty()
            });
            assert_eq!(take_coin_pairings(), 1);
            let header = portion_header(&owner, &remote, &request, 1, 0);
            client.try_send_answer(&request, &header).unwrap();
            client.try_send_answer(&request, &requested).unwrap();
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.traffic.duplicates == 1
            });
            assert_eq!(node.traffic.charge_drops, 0);
            assert_eq!(node.peers().count(), 1);
            client.try_send(request.addr, &gossip).unwrap();
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.traffic.duplicates == 2
            });
            assert_eq!(take_coin_pairings(), 0);
            assert_eq!(node.traffic.charge_drops, 0);
            assert_eq!(node.peers().count(), 1);
            client.try_send(request.addr, &gossip).unwrap();
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.traffic.charge_drops == 1
            });
            assert_eq!(node.traffic.charge_drops, 1);
            assert_eq!(node.peers().count(), 0);
            assert_eq!(node.engine.stored_messages(), &[first]);
            assert_eq!(
                node.store.load().unwrap().frames,
                node.engine.stored_messages()
            );
        }
    }

    #[test]
    fn invalid_coin_gossip_is_charged_before_durable_threshold_progress() {
        use postfiat_consensus_cobalt::v2::wire::{check_cobalt_coin_key, coin_tag};
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;

        let (owner, remote) = (signer(1), signer(2));
        let sender = id(&remote);
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let pk = CoinKey::new(secret.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (mut cfg, digest) = coin_config(&owner, &remote, dir.path(), &pk);
        let chain = cfg.view.chain.clone();
        cfg.view = remote_config(&owner, &remote).view;
        cfg.transport.charges.drop_threshold = 4096;
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, request) = peer(&mut node, &remote);
        let slot = 1;
        let tag = coin_tag(&chain, slot, 0, Some(0)).unwrap();
        let sig = secret.sign_tag(&tag.0).unwrap();
        let signed = |slot, body| {
            Message {
                chain: chain.clone(),
                sender,
                slot,
                body,
            }
            .encode(Some(&remote))
            .unwrap()
        };
        let share = |subset_digest, place, share| {
            signed(
                slot,
                MessageBody::Share {
                    tag,
                    public_key: pk.clone(),
                    subset_digest,
                    place,
                    share,
                },
            )
        };
        let good = share(digest, 1, sig);
        let mut identity = [0; 48];
        identity[0] = 0xc0;
        let mut zero_place = good.clone();
        let offset = 4 + chain.encode().len() + 41 + 48 + 96 + 48;
        zero_place[offset..offset + 2].fill(0);
        for frame in [
            zero_place,
            share(digest, 2, sig),
            share(Digest([7; 48]), 1, sig),
            share(digest, 1, identity),
            share(digest, 1, secret.sign_tag(&[9; 48]).unwrap()),
            good.clone(),
            good,
        ] {
            client.try_send(request.addr, &frame).unwrap();
        }
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.traffic.duplicates == 1
        });
        assert_eq!(node.traffic.charge_drops, 0);
        let frames = node.store.load().unwrap().frames;
        assert_eq!(frames, node.engine.stored_messages());
        assert_eq!(node.traffic.malformed, 3);
        assert_eq!(node.traffic.bad_signatures, 2);
        assert_eq!(
            frames
                .iter()
                .map(|f| kind(f, chain.encode().len()))
                .collect::<Vec<_>>(),
            [15]
        );
    }

    #[test]
    fn signing_a_live_check_again_still_costs_the_duplicate_price() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let mut cfg = remote_config(&owner, &remote);
        cfg.transport.charges.decay_per_sec = 0;
        cfg.transport.charges.drop_threshold = 16;
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, request) = peer(&mut node, &remote);
        let check = message(
            &remote,
            0,
            MessageBody::Check {
                time: 3 * STEP,
                pairs: vec![],
            },
        );
        let [first, second] = std::array::from_fn(|_| check.encode(Some(&remote)).unwrap());
        assert_ne!(first, second);
        client.try_send(request.addr, &first).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.engine.stored_check_digest(&first).is_some()
        });
        assert_eq!(node.traffic.charge_drops, 0);
        let ignored = node.traffic.unsolicited;
        client.try_send(request.addr, &second).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.traffic.duplicates > 0 || node.traffic.unsolicited > ignored
        });
        assert_eq!(node.traffic.duplicates, 1);
        assert_eq!(node.traffic.charge_drops, 1);
    }

    #[test]
    fn requested_check_and_duplicate_are_free_even_with_no_point_budget() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let mut cfg = config(&owner);
        cfg.transport.charges.drop_threshold = 0;
        let sender = ValidatorId::from_public_key(&remote.public_key).unwrap();
        cfg.known_keys
            .push(remote.public_key.as_slice().try_into().unwrap());
        cfg.view = TrustView::new(
            cfg.view.chain,
            cfg.view.owner,
            1,
            1,
            vec![EssentialSubset::new(vec![sender], 0, 1).unwrap()],
        )
        .unwrap();
        let chain = cfg.view.chain.clone();
        let message = |body| Message {
            chain: chain.clone(),
            sender,
            slot: 0,
            body,
        };
        let vote = message(MessageBody::Check {
            time: 3 * STEP,
            pairs: vec![],
        });
        let frame = vote.encode(Some(&remote)).unwrap();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, first) = peer(&mut node, &remote);
        let answer = |client: &mut CobaltV2Transport<'_>, request: &ReceivedFrame, count, more| {
            let query = Message::decode(&request.frame, Some(&owner.public_key), &check).unwrap();
            let header = message(MessageBody::Portion {
                request_digest: query.digest().unwrap(),
                count,
                more,
            })
            .encode(Some(&remote))
            .unwrap();
            client.try_send_answer(request, &header).unwrap();
            if count > 0 {
                client.try_send_answer(request, &frame).unwrap();
            }
            query.body
        };
        // An interval cannot replace an open cursor. More resumes at the
        // last verified CHECK immediately, without advancing either clock.
        node.last_sync -= node.interval;
        node.poll().unwrap();
        assert_eq!(node.traffic.sent[&24], 1);
        // This unsolicited CHECK is outside COB-20. The following PORTION
        // can arrive on a zero-budget connection only if it cost no points.
        let future = message(MessageBody::Check {
            time: 11 * STEP,
            pairs: vec![],
        });
        client
            .try_send(first.addr, &future.encode(Some(&remote)).unwrap())
            .unwrap();
        answer(&mut client, &first, 1, 1);
        let second = next_request(&mut node, &mut client);
        assert!(matches!(answer(&mut client, &second, 0, 0),
            MessageBody::GetMessages { start: 2, first_time, mark, .. }
            if first_time == 3 * STEP && mark == vote.digest().unwrap()));
        let end = Instant::now() + Duration::from_secs(5);
        while node.traffic.received[&31] < 2 {
            client.poll().unwrap();
            node.poll().unwrap();
            assert!(Instant::now() < end);
        }
        node.last_sync -= node.interval;
        let retry = next_request(&mut node, &mut client);
        assert!(matches!(
            answer(&mut client, &retry, 1, 0),
            MessageBody::GetMessages { start: 0, .. }
        ));
        let end = Instant::now() + Duration::from_secs(5);
        while node.traffic.duplicates == 0 {
            client.poll().unwrap();
            node.poll().unwrap();
            assert_eq!(node.traffic.charge_drops, 0);
            assert!(Instant::now() < end);
        }
        assert_eq!(node.traffic.received[&4], 1);
        assert_eq!(node.peers().count(), 1);
    }

    #[test]
    fn a_one_frame_queue_drains_the_promised_portion_before_a_key_reply() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let mut cfg = config(&owner);
        cfg.transport.queue_depth = 1;
        let id = cfg.view.owner;
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        node.tick(5 * STEP).unwrap();
        let (mut client, first) = peer(&mut node, &remote);
        let sender = ValidatorId::from_public_key(&remote.public_key).unwrap();
        for body in [
            MessageBody::GetMessages {
                first_slot: 1,
                first_time: 2 * STEP,
                senders: vec![],
                start: 0,
                mark: Digest([0; 48]),
            },
            MessageBody::GetKey(id),
        ] {
            let request = Message {
                chain: chain.clone(),
                sender,
                slot: 0,
                body,
            }
            .encode(Some(&remote))
            .unwrap();
            client.try_send(first.addr, &request).unwrap();
        }
        let end = Instant::now() + Duration::from_secs(5);
        let mut codes = Vec::new();
        while codes.len() < 6 {
            node.poll().unwrap();
            for event in client.poll().unwrap() {
                assert!(event.requested);
                codes.push(kind(&event.frame, node.chain.len()));
                if codes == [31] {
                    // Replacing the durable log cannot retract a promised reply.
                    node.prune_finalized().unwrap();
                }
            }
            assert!(Instant::now() < end);
        }
        assert_eq!(codes, [31, 4, 4, 4, 4, 27]);
        assert!(node.traffic.backpressure > 0);
        assert_eq!(node.traffic.sync_answers, BTreeMap::from([(4, 4), (31, 1)]));
    }

    #[test]
    fn counts_a_disconnect_during_frame_receipt_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let owner = signer(1);
        let mut cfg = config(&owner);
        cfg.transport.charges.drop_threshold = 0;
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let remote = signer(2);
        let (mut stream, request) = peer(&mut node, &remote);
        stream
            .try_send(request.addr, &node.engine().get_messages_request().unwrap())
            .unwrap();
        let end = Instant::now() + Duration::from_secs(2);
        while node.traffic.disconnects == 0 {
            stream.poll().unwrap();
            node.poll().unwrap();
            assert!(Instant::now() < end);
        }
        node.poll().unwrap();
        assert_eq!(node.traffic.charge_drops, 1);
        assert_eq!(node.traffic.disconnects, 1);
    }

    #[test]
    fn failed_commit_sends_nothing_and_requires_reload() {
        let owner = signer(1);
        let dir = tempfile::tempdir().unwrap();
        let mut node =
            CobaltV2Node::create_new(dir.path(), config(&owner), &owner, &check).unwrap();
        let remote = signer(2);
        let (mut socket, _) = peer(&mut node, &remote);
        let old = node.store.load().unwrap();
        node.after_commit_before_send = Some(Box::new(|_, _| panic!("uncommitted batch")));
        std::fs::write(dir.path().join("cobalt-v2.snapshot.tmp"), b"busy").unwrap();
        assert!(node.tick(2 * STEP).is_err());
        assert!(node.poll().is_err());
        assert!(node.tick(3 * STEP).is_err());
        assert!(node.prune_finalized().is_err());
        assert!(!node.traffic.sent.contains_key(&4));
        assert_eq!(node.store.load().unwrap(), old);
        drop(node);
        let end = Instant::now() + Duration::from_secs(5);
        while socket.peers().next().is_some() {
            assert!(socket.poll().unwrap().is_empty());
            assert!(Instant::now() < end);
        }
        let mut node =
            CobaltV2Node::open_existing(dir.path(), config(&owner), &owner, &check).unwrap();
        assert_eq!(node.engine().last_check_t(), None);
        node.tick(2 * STEP).unwrap();
        assert_eq!(node.engine().last_check_t(), Some(2 * STEP));
    }

    #[test]
    fn disk_restores_local_decisions_even_without_peer_frames() {
        let owner = signer(1);
        let peer_key = signer(2);
        let id0 = ValidatorId::from_public_key(&owner.public_key).unwrap();
        let id1 = ValidatorId::from_public_key(&peer_key.public_key).unwrap();
        let make_cfg = || {
            let mut cfg = config(&owner);
            cfg.known_keys
                .push(peer_key.public_key.as_slice().try_into().unwrap());
            cfg.view = TrustView::new(
                cfg.view.chain.clone(),
                id0,
                1,
                1,
                vec![EssentialSubset::new(vec![id0, id1], 0, 2).unwrap()],
            )
            .unwrap();
            cfg
        };
        let dir = tempfile::tempdir().unwrap();
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let mut state = node.engine().stored_state();
        let chain = node.engine().view_for_slot(1).chain.clone();
        let sender = node.engine().view_for_slot(1).owner;
        let own = |slot, body| {
            postfiat_consensus_cobalt::v2::wire::Message {
                chain: chain.clone(),
                sender,
                slot,
                body,
            }
            .encode(Some(&owner))
            .unwrap()
        };
        state.stored_frames.extend([
            own(
                2,
                MessageBody::Ready {
                    proposer: sender,
                    amendment_digest: Digest([1; 48]),
                },
            ),
            own(
                2,
                MessageBody::Ready {
                    proposer: sender,
                    amendment_digest: Digest([2; 48]),
                },
            ),
            own(
                3,
                MessageBody::Accept {
                    amendment_digest: Digest([4; 48]),
                    time: 2 * STEP,
                },
            ),
        ]);
        state.used_through = 9;
        state.pending = BTreeSet::from([(2, Digest([1; 48])), (2, Digest([2; 48]))]);
        state.slots_with_valid_value.insert(3);
        state.final_block_z = Some(3 * STEP);
        state.final_x_ms = Some(3 * STEP);
        state.listed_amendments.insert(
            1,
            Value {
                amendment_digest: Digest([3; 48]),
                time: 2 * STEP,
            },
        );
        let mut snapshot = encode_snapshot(state.clone()).unwrap();
        node.store.commit(&snapshot).unwrap();
        drop(node);
        snapshot.pending.reverse();
        assert_eq!(
            decode_snapshot(snapshot, &check),
            Err(Error::InconsistentLog)
        );

        let mut node = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(node.engine().stored_state(), state);
        let proposed =
            TrustView::new(chain, id0, 2, 9, make_cfg().view.subsets().to_vec()).unwrap();
        assert!(node.prepare_view_change(proposed).is_err());
        assert!(node.pending_view.is_none());
    }

    #[test]
    fn control_persists_withdrawal_and_checks_digests_before_finality() {
        let owner = signer(1);
        let dir = tempfile::tempdir().unwrap();
        let make_cfg = || {
            let mut cfg = config(&owner);
            cfg.genesis.catalog.switches.insert("fee".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let a = Amendment {
            chain: node.engine().view_for_slot(1).chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "fee".into(),
                enabled: true,
            },
        };
        let digest = a.digest().unwrap();
        node.operator_yes(a.clone()).unwrap();
        assert!(node.engine().supports(&a));
        assert!(node
            .control(Control::OperatorWithdrawYes(vec![0; 47]))
            .is_err());
        assert!(node.engine().supports(&a));
        node.control(Control::OperatorWithdrawYes(digest.0.to_vec()))
            .unwrap();
        assert!(!node.engine().supports(&a));
        let entry = (1, digest.0.to_vec(), 2 * STEP);
        assert!(node
            .control(Control::MarkBlockFinal(
                4 * STEP,
                3 * STEP,
                vec![entry.clone(), (2, vec![0; 49], 3 * STEP)]
            ))
            .is_err());
        assert_eq!(node.engine().stored_state().final_block_z, None);
        assert_eq!(node.engine().stored_state().final_x_ms, None);
        node.control(Control::MarkBlockFinal(4 * STEP, 3 * STEP, vec![entry]))
            .unwrap();
        drop(node);

        let node = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        let state = node.engine().stored_state();
        assert!(state.operator_yeses.is_empty());
        assert!(!node.engine().supports(&a));
        assert_eq!(state.final_block_z, Some(3 * STEP));
        assert_eq!(state.final_x_ms, Some(4 * STEP));
        assert_eq!(
            state.listed_amendments[&1],
            Value {
                amendment_digest: digest,
                time: 2 * STEP
            }
        );
    }

    #[test]
    fn canonical_coin_records_keep_both_estimates_and_reject_junk() {
        let coins = ValueCoins {
            binary: vec![(
                7,
                CoinDecision {
                    round: 4,
                    coin: true,
                    est: false,
                },
            )],
            value: vec![ValueCoinDecision {
                round: 2,
                coin: [5; 48],
                est: Value {
                    amendment_digest: Digest([9; 48]),
                    time: 7 * STEP,
                },
            }],
        };
        let mut records = encode_coins(coins.clone());
        assert_eq!(records[0], [0, 0, 0, 0, 7, 0, 0, 0, 4, 1, 0]);
        assert_eq!(decode_coins(&records), Ok(coins));
        records[1].push(0);
        assert!(decode_coins(&records).is_err());
        records[0][9] = 2;
        assert_eq!(decode_coins(&records), Err(Error::InvalidBit));
    }

    fn poll_pair(left: &mut CobaltV2Node<'_>, right: &mut CobaltV2Node<'_>) {
        left.poll().unwrap();
        right.poll().unwrap();
    }

    fn assert_stays_removed(left: &mut CobaltV2Node<'_>, right: &mut CobaltV2Node<'_>) {
        assert!(left.configured_peers.is_empty());
        let until = Instant::now() + REDIAL_INTERVAL + Duration::from_millis(100);
        while Instant::now() < until {
            poll_pair(left, right);
            assert!(left.peers().next().is_none());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(right.peers().next().is_none());
    }

    #[test]
    fn removal_by_old_inbound_socket_survives_redial() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), remote_config(&a, &b), &a, &check)
                .unwrap();
        let mut right =
            CobaltV2Node::create_new(dir.path().join("b"), remote_config(&b, &a), &b, &check)
                .unwrap();
        let listener = right.local_addr().unwrap();
        right.connect(left.local_addr().unwrap(), None).unwrap();
        drive_until(|| {
            poll_pair(&mut left, &mut right);
            left.peers().next().is_some()
        });
        let old = left.peers().next().unwrap().0;
        left.connect(listener, Some(id(&b))).unwrap();
        let lost = Instant::now();
        right.disconnect(left.local_addr().unwrap());
        drive_until(|| {
            poll_pair(&mut left, &mut right);
            left.peers().any(|(addr, _)| addr == listener)
        });
        assert!(lost.elapsed() >= REDIAL_INTERVAL);
        left.disconnect(old);
        assert_stays_removed(&mut left, &mut right);
    }

    #[test]
    fn removal_by_id_stops_anonymous_dial_to_configured_listener() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), remote_config(&a, &b), &a, &check)
                .unwrap();
        let mut right =
            CobaltV2Node::create_new(dir.path().join("b"), remote_config(&b, &a), &b, &check)
                .unwrap();
        let addr = right.local_addr().unwrap();
        left.connect(addr, Some(id(&b))).unwrap();
        drive_until(|| {
            poll_pair(&mut left, &mut right);
            right.peers().next().is_some()
        });
        // Simulate a concurrent unpinned attempt below the runtime's address guard.
        left.transport.disconnect(addr);
        left.transport.connect(addr).unwrap();
        left.disconnect_id(id(&b));
        assert_stays_removed(&mut left, &mut right);
    }

    #[test]
    fn removal_rejects_a_listener_occupied_by_an_unidentified_or_different_dial() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (signer(1), signer(2), signer(3));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), remote_config(&a, &b), &a, &check)
                .unwrap();
        for (name, pin) in [("anonymous", None), ("other", Some(id(&c)))] {
            let mut right =
                CobaltV2Node::create_new(dir.path().join(name), remote_config(&c, &a), &c, &check)
                    .unwrap();
            let addr = right.local_addr().unwrap();
            left.connect(addr, pin).unwrap();
            assert_eq!(
                left.connect(addr, Some(id(&b))).unwrap_err().kind(),
                io::ErrorKind::AddrInUse
            );
            drive_until(|| {
                poll_pair(&mut left, &mut right);
                right.peers().next().is_some()
            });
            assert!(left.configured_peers.is_empty());
            left.disconnect(addr);
            assert_stays_removed(&mut left, &mut right);
        }
    }

    #[test]
    fn removal_by_pending_address_cancels_other_paths_for_a_nonmember() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), config(&a), &a, &check).unwrap();
        let mut right =
            CobaltV2Node::create_new(dir.path().join("b"), remote_config(&b, &a), &b, &check)
                .unwrap();
        let addr = right.local_addr().unwrap();
        right.connect(left.local_addr().unwrap(), None).unwrap();
        // Poll both transports up to the dialer's first protected request.
        // The listener has learned b's ID but has not confirmed it yet.
        drive_until(|| {
            poll_pair(&mut left, &mut right);
            right.peers().next().is_some()
        });
        assert!(left.peers().next().is_none());
        left.connect(addr, Some(id(&b))).unwrap();
        assert!(left.configured_peers.is_empty());
        left.disconnect(addr);
        assert_stays_removed(&mut left, &mut right);
    }

    #[test]
    fn removal_on_pruning_the_last_active_view_stops_retries() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let cfg = remote_config(&a, &b);
        assert!(cfg.transport.max_strangers > 0);
        let chain = cfg.view.chain.clone();
        let mut left = CobaltV2Node::create_new(dir.path().join("a"), cfg, &a, &check).unwrap();
        let mut right =
            CobaltV2Node::create_new(dir.path().join("b"), remote_config(&b, &a), &b, &check)
                .unwrap();
        let listener = right.local_addr().unwrap();
        left.connect(listener, Some(id(&b))).unwrap();
        drive_until(|| {
            poll_pair(&mut left, &mut right);
            left.traffic.received.contains_key(&31) && right.traffic.received.contains_key(&31)
        });
        left.install_view(
            TrustView::new(
                chain.clone(),
                id(&a),
                2,
                2,
                vec![EssentialSubset::new(vec![id(&a)], 0, 1).unwrap()],
            )
            .unwrap(),
        )
        .unwrap();
        let amendment = Amendment {
            chain,
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "flag".into(),
                enabled: true,
            },
        };
        let value = Value {
            time: 2 * STEP,
            amendment_digest: amendment.digest().unwrap(),
        };
        left.propose(amendment).unwrap();
        for body in [
            MessageBody::ValueFinish { round: 0, value },
            MessageBody::BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
            MessageBody::Accept {
                time: value.time,
                amendment_digest: value.amendment_digest,
            },
        ] {
            left.change(|e| e.receive(&encoded(&b, 1, body))).unwrap();
        }
        left.mark_block_final(value.time, [(1, value)]).unwrap();
        assert!(left.configured_peers.contains_key(&id(&b)));
        assert_eq!(left.peers().count(), 1);
        left.prune_finalized().unwrap();
        assert!(!left.transport.is_member(id(&b).0));
        assert_stays_removed(&mut left, &mut right);
    }

    #[test]
    fn configured_peer_survives_inbound_loss_until_removed_by_either_address() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), remote_config(&a, &b), &a, &check)
                .unwrap();
        let mut right =
            CobaltV2Node::create_new(dir.path().join("b"), remote_config(&b, &a), &b, &check)
                .unwrap();
        let listener = right.local_addr().unwrap();
        for lost in [false, true] {
            right.connect(left.local_addr().unwrap(), None).unwrap();
            drive_until(|| {
                right.poll().unwrap();
                left.poll().unwrap();
                left.peers().next().is_some()
            });
            let incoming = left.peers().next().unwrap().0;
            assert_ne!(incoming, listener);
            left.connect(listener, Some(id(&b))).unwrap();
            assert!(left.configured_peers.contains_key(&id(&b)));
            if lost {
                right.disconnect(left.local_addr().unwrap());
                drive_until(|| {
                    left.poll().unwrap();
                    left.peers().next().is_none()
                });
                assert!(left.configured_peers.contains_key(&id(&b)));
                left.disconnect(incoming);
            } else {
                left.disconnect(listener);
                drive_until(|| {
                    right.poll().unwrap();
                    right.peers().next().is_none()
                });
            }
            assert!(left.configured_peers.is_empty());
            assert!(left.peers().next().is_none());
        }
    }

    #[test]
    fn configured_addresses_are_unique_and_never_target_self() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (signer(1), signer(2), signer(3));
        let mut left =
            CobaltV2Node::create_new(dir.path(), remote_config(&a, &b), &a, &check).unwrap();
        let target = "127.0.0.1:0".parse().unwrap();
        assert!(left.connect(target, Some(id(&a))).is_err());
        assert!(left
            .connect(left.local_addr().unwrap(), Some(id(&b)))
            .is_err());
        assert!(left.connect(left.local_addr().unwrap(), None).is_err());
        assert!(left.configured_peers.is_empty());
        left.connect(target, Some(id(&b))).unwrap();
        assert!(left.connect(target, Some(id(&c))).is_err());
        assert_eq!(left.configured_peers.len(), 1);
    }

    #[test]
    fn a_different_identity_at_the_listener_delays_the_next_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (signer(1), signer(2), signer(3));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), remote_config(&a, &b), &a, &check)
                .unwrap();
        let mut wrong =
            CobaltV2Node::create_new(dir.path().join("c"), config(&c), &c, &check).unwrap();
        left.connect(wrong.local_addr().unwrap(), Some(id(&b)))
            .unwrap();
        drive_until(|| {
            wrong.poll().unwrap();
            left.poll().unwrap();
            left.configured_peers[&id(&b)].delay == MAX_REDIAL_INTERVAL
        });
        let target = left.configured_peers.get_mut(&id(&b)).unwrap();
        target.last_attempt -= Duration::from_secs(30);
        let previous = target.last_attempt;
        left.redial_missing();
        assert_eq!(left.configured_peers[&id(&b)].last_attempt, previous);
    }

    #[test]
    fn retries_double_until_a_connection_stands_for_a_timeout() {
        let mut now = Instant::now();
        let mut peer = ConfiguredPeer {
            listener: "127.0.0.1:1".parse().unwrap(),
            recent_sockets: BTreeMap::new(),
            connection: None,
            last_attempt: now,
            delay: Duration::ZERO,
        };
        let timeout = Duration::from_secs(5);
        for seconds in [2, 4, 8, 16, 32, 60, 60] {
            peer.attempted(now);
            now += Duration::from_secs(seconds);
            assert!(!peer.due(now - Duration::from_nanos(1)));
            assert!(peer.due(now));
        }
        peer.attempted(now);
        let first = "127.0.0.1:2".parse().unwrap();
        peer.connection = Some((first, now));
        assert!(!peer.due(now));
        now += timeout / 2;
        peer.lost(now, timeout);
        assert!(!peer.due(now));
        assert_eq!(peer.delay, MAX_REDIAL_INTERVAL);
        assert!(!peer.due(now + MAX_REDIAL_INTERVAL - Duration::from_secs(1)));
        peer.connection = Some((peer.listener, now));
        now += timeout;
        peer.lost(now, timeout);
        assert!(!peer.due(now));
        assert!(peer.due(now + REDIAL_INTERVAL));
        assert!(peer.matches(
            first,
            now + SOCKET_HISTORY - timeout - Duration::from_secs(1)
        ));
        assert!(!peer.matches(first, now + SOCKET_HISTORY - timeout));
    }

    #[test]
    fn one_handshake_slot_rotates_across_due_peers() {
        let dir = tempfile::tempdir().unwrap();
        let owner = signer(1);
        let mut cfg = config(&owner);
        cfg.transport.max_handshakes = 1;
        let mut ids = [id(&signer(2)), id(&signer(3)), id(&signer(4))];
        ids.sort();
        cfg.view = TrustView::new(
            cfg.view.chain,
            id(&owner),
            1,
            1,
            vec![EssentialSubset::new(ids.to_vec(), 0, 3).unwrap()],
        )
        .unwrap();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let sockets = ids.map(|_| std::net::TcpListener::bind("127.0.0.1:0").unwrap());
        for (id, socket) in ids.iter().zip(&sockets) {
            node.connect(socket.local_addr().unwrap(), Some(*id))
                .unwrap();
        }
        for current in ids {
            assert_eq!(node.last_dialed, Some(current));
            let target = node.configured_peers.get_mut(&current).unwrap();
            target.last_attempt -= MAX_REDIAL_INTERVAL;
            node.transport.disconnect(target.listener);
            drive_until(|| {
                node.transport.poll().unwrap();
                node.redial_missing();
                node.last_dialed != Some(current)
            });
        }
        assert_eq!(node.last_dialed, Some(ids[0]));
    }

    #[test]
    fn periodic_sync_redials_a_lost_member_and_resumes_the_interrupted_request() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), remote_config(&a, &b), &a, &check)
                .unwrap();
        let mut right =
            CobaltV2Node::create_new(dir.path().join("b"), remote_config(&b, &a), &b, &check)
                .unwrap();
        let target = right.local_addr().unwrap();
        left.connect(target, Some(id(&b))).unwrap();
        drive_until(|| {
            left.poll().unwrap();
            right.poll().unwrap();
            left.traffic.received.contains_key(&31) && right.traffic.received.contains_key(&31)
        });

        // Let the request reach the wire, then lose the connection before
        // the listener reads it. Only the dialer knows a listening address.
        left.last_sync -= left.interval;
        drive_until(|| {
            left.poll().unwrap();
            left.open_portion_request(target).is_some()
        });
        let incoming = right.peers().next().unwrap().0;
        right.disconnect(incoming);
        drive_until(|| {
            left.poll().unwrap();
            left.peers().next().is_none()
        });
        drive_until(|| {
            left.poll().unwrap();
            right.poll().unwrap();
            left.traffic.received[&31] == 2
        });
        assert_eq!(left.traffic.resumed_portions, 1);
        assert_eq!(left.peers().collect::<Vec<_>>(), [(target, id(&b))]);
        left.disconnect(target);
        assert!(left.configured_peers.is_empty());
    }

    #[test]
    fn immediate_and_periodic_sync_on_both_ends_without_clock_ticks() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let mut left =
            CobaltV2Node::create_new(dir.path().join("a"), config(&a), &a, &check).unwrap();
        let mut right =
            CobaltV2Node::create_new(dir.path().join("b"), config(&b), &b, &check).unwrap();
        assert_eq!(left.interval, Duration::from_secs(10));
        left.connect(right.local_addr().unwrap(), None).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !left.traffic.received.contains_key(&31) || !right.traffic.received.contains_key(&31)
        {
            left.poll().unwrap();
            right.poll().unwrap();
            assert!(Instant::now() < end);
        }
        assert_eq!(left.traffic.sent[&24], 1);
        assert_eq!(right.traffic.sent[&24], 1);
        for node in [&left, &right] {
            assert_eq!(
                node.store
                    .load_existing()
                    .unwrap()
                    .unwrap()
                    .known_keys
                    .len(),
                1
            );
            assert!(!node.traffic.sent.contains_key(&26));
        }
        let sent = left.traffic.sent[&24];
        left.last_sync -= left.interval;
        left.poll().unwrap();
        assert_eq!(left.traffic.sent[&24], sent + 1);
    }

    #[test]
    fn bad_time_and_unsolicited_text_are_rejected_without_changing_disk() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let mut cfg = config(&owner);
        let sender = ValidatorId::from_public_key(&remote.public_key).unwrap();
        cfg.known_keys
            .push(remote.public_key.as_slice().try_into().unwrap());
        cfg.view = TrustView::new(
            cfg.view.chain,
            cfg.view.owner,
            1,
            1,
            vec![EssentialSubset::new(vec![sender], 0, 1).unwrap()],
        )
        .unwrap();
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut socket, request) = peer(&mut node, &remote);
        let old = node.store.load().unwrap();
        let send = |socket: &mut CobaltV2Transport<'_>, body| {
            socket
                .try_send(
                    request.addr,
                    &Message {
                        chain: chain.clone(),
                        sender,
                        slot: 0,
                        body,
                    }
                    .encode(Some(&remote))
                    .unwrap(),
                )
                .unwrap();
        };
        let end = Instant::now() + Duration::from_secs(3);
        send(
            &mut socket,
            MessageBody::Check {
                time: STEP,
                pairs: vec![],
            },
        );
        while node.traffic.malformed == 0 {
            socket.poll().unwrap();
            node.poll().unwrap();
            assert!(Instant::now() < end);
        }
        assert_eq!(node.traffic.disconnects, 0);
        // The transport closes on a reply without a matching GET-AMENDMENT.
        send(
            &mut socket,
            MessageBody::Amendment(Amendment {
                chain: chain.clone(),
                slot: 1,
                previous: Digest([7; 48]),
                body: AmendmentBody::RuleSwitch {
                    name: "unrequested".into(),
                    enabled: true,
                },
            }),
        );
        while node.traffic.disconnects == 0 {
            socket.poll().unwrap();
            node.poll().unwrap();
            assert!(Instant::now() < end);
        }
        assert_eq!(node.traffic.malformed, 1);
        assert_eq!(node.store.load().unwrap(), old);
    }
    fn id(key: &SignatureKeyPair) -> ValidatorId {
        ValidatorId::from_public_key(&key.public_key).unwrap()
    }

    fn remote_config(owner: &SignatureKeyPair, remote: &SignatureKeyPair) -> NodeConfig {
        let mut cfg = config(owner);
        cfg.known_keys
            .push(remote.public_key.as_slice().try_into().unwrap());
        cfg.view = TrustView::new(
            cfg.view.chain,
            id(owner),
            1,
            1,
            vec![EssentialSubset::new(vec![id(remote)], 0, 1).unwrap()],
        )
        .unwrap();
        cfg
    }

    fn message(key: &SignatureKeyPair, slot: u64, body: MessageBody) -> Message {
        Message {
            chain: Chain::new("node", [1; 48], 2).unwrap(),
            sender: id(key),
            slot,
            body,
        }
    }

    fn encoded(key: &SignatureKeyPair, slot: u64, body: MessageBody) -> Vec<u8> {
        message(key, slot, body).encode(Some(key)).unwrap()
    }

    fn drive_until(mut f: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !f() {
            assert!(Instant::now() < end);
            std::thread::yield_now();
        }
    }

    #[test]
    fn first_start_refuses_either_store_file_and_existing_requires_snapshot() {
        let owner = signer(1);
        for name in ["cobalt-v2.snapshot", "cobalt-v2.lock"] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(name), b"existing").unwrap();
            let err = CobaltV2Node::create_new(dir.path(), config(&owner), &owner, &check)
                .err()
                .unwrap();
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read(dir.path().join(name)).unwrap(), b"existing");
        }
    }

    #[test]
    fn clock_confirmation_is_bounded_and_poll_drains_sixty_four_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let owner = signer(1);
        let mut node =
            CobaltV2Node::create_new(dir.path(), config(&owner), &owner, &check).unwrap();
        let jump = 3 * STEP + DEFAULT_MAX_CLOCK_JUMP_MS;
        assert_eq!(
            node.tick(jump).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(node.engine.last_own_check_time(), None);
        node.tick(2 * STEP).unwrap();
        assert_eq!(
            node.tick(jump).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(node.store.load().unwrap().frames.len(), 1);
        node.control(Control::ConfirmClockJump(jump)).unwrap();
        assert!(node.tick(jump + 1).is_err());
        node.tick(jump).unwrap();
        assert_eq!(node.engine.last_own_check_time(), Some(66 * STEP));
        node.poll().unwrap();
        assert_eq!(node.store.load().unwrap().frames.len(), 129);
        assert_eq!(node.pending_tick_target, Some(jump));
        // Finality can cover the rest of the gap without signing 5,000 checks.
        node.mark_block_final(jump - STEP, []).unwrap();
        node.poll().unwrap();
        assert_eq!(node.engine.last_own_check_time(), Some(jump));
        assert_eq!(node.pending_tick_target, None);
        node.prune_finalized().unwrap();
        assert_eq!(node.engine.last_own_check_time(), Some(jump));
    }

    #[test]
    fn supplied_time_admits_checks_before_tick_and_poll_commits_only_one_batch() {
        use std::{cell::Cell, rc::Rc};
        let dir = tempfile::tempdir().unwrap();
        let (owner, a, b) = (signer(1), signer(2), signer(4));
        for fresh in [true, false] {
            let mut cfg = remote_config(&owner, &a);
            cfg.known_keys
                .push(b.public_key.as_slice().try_into().unwrap());
            let mut ids = vec![id(&a), id(&b)];
            ids.sort();
            cfg.view = TrustView::new(
                cfg.view.chain,
                id(&owner),
                1,
                1,
                vec![EssentialSubset::new(ids, 0, 2).unwrap()],
            )
            .unwrap();
            let time = if fresh { 100 * STEP } else { 300 * STEP };
            cfg.initial_now_ms = Some(time);
            let mut node = if fresh {
                CobaltV2Node::create_new(dir.path(), cfg, &owner, &check)
            } else {
                CobaltV2Node::open_existing(dir.path(), cfg, &owner, &check)
            }
            .unwrap();
            let (mut left, l) = peer(&mut node, &a);
            let (mut right, r) = peer(&mut node, &b);
            let commits = Rc::new(Cell::new(0));
            let count = commits.clone();
            node.after_commit_before_send = Some(Box::new(move |_, _| count.set(count.get() + 1)));
            for (client, addr, key) in [(&mut left, l.addr, &a), (&mut right, r.addr, &b)] {
                let frame = encoded(
                    key,
                    0,
                    MessageBody::Check {
                        time,
                        pairs: vec![],
                    },
                );
                client.try_send(addr, &frame).unwrap();
                client.poll().unwrap();
            }
            let before = node.engine.stored_messages().len();
            drive_until(|| {
                node.poll().unwrap();
                node.engine.stored_messages().len() == before + 2
            });
            assert_eq!(commits.get(), 1);
            assert_eq!(node.engine.last_own_check_time(), None);
            node.control(Control::AdvanceTime(time + 100 * STEP))
                .unwrap();
            left.try_send(
                l.addr,
                &encoded(
                    &a,
                    0,
                    MessageBody::Check {
                        time: time + 100 * STEP + STEP,
                        pairs: vec![],
                    },
                ),
            )
            .unwrap();
            drive_until(|| {
                left.poll().unwrap();
                node.poll().unwrap();
                node.engine.stored_messages().len() == before + 3
            });
            assert_eq!(commits.get(), 2);
            node.tick(STEP).unwrap();
            node.poll().unwrap();
            assert_eq!(commits.get(), 2);
        }
    }

    fn portion_header(
        owner: &SignatureKeyPair,
        remote: &SignatureKeyPair,
        request: &ReceivedFrame,
        count: u32,
        more: u8,
    ) -> Vec<u8> {
        let msg = Message::decode(&request.frame, Some(&owner.public_key), &check).unwrap();
        encoded(
            remote,
            0,
            MessageBody::Portion {
                request_digest: msg.digest().unwrap(),
                count,
                more,
            },
        )
    }

    #[test]
    fn forged_future_votes_and_verified_coin_relays_cost_points() {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        use MessageBody::{BinaryFinish, Coin, Share, ValueCont};
        let dir = tempfile::tempdir().unwrap();
        let (owner, member, relay, stranger) = (signer(1), signer(2), signer(4), signer(5));
        let secret = CoinSecretShare::from_bytes(&[1; 32]).unwrap();
        let key = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        let (mut cfg, subset_digest) = coin_config(&owner, &member, dir.path(), &key);
        let tag = Digest::coin_tag(&cfg.view.chain, 10, 0, Some(0));
        let signature = secret.sign_tag(&tag.0).unwrap();
        cfg.known_keys
            .push(relay.public_key.as_slice().try_into().unwrap());
        let mut members = vec![id(&member), id(&relay)];
        members.sort();
        cfg.view = TrustView::new(
            cfg.view.chain,
            id(&owner),
            1,
            1,
            vec![EssentialSubset::new(members, 0, 2).unwrap()],
        )
        .unwrap();
        let future = [
            encoded(
                &member,
                10,
                Share {
                    tag,
                    public_key: key.clone(),
                    subset_digest,
                    place: 1,
                    share: signature,
                },
            ),
            encoded(
                &member,
                10,
                Coin {
                    tag,
                    public_key: key,
                    signature,
                },
            ),
            encoded(
                &member,
                10,
                BinaryFinish {
                    cob10_round: 0,
                    round: 0,
                    bit: true,
                },
            ),
            encoded(
                &member,
                10,
                ValueCont {
                    round: 0,
                    values: vec![Value {
                        amendment_digest: Digest([7; 48]),
                        time: 2 * STEP,
                    }],
                },
            ),
        ];
        // The two coin relays exactly fill this budget. Verified future
        // FINISH and CONT from a member are still free.
        cfg.transport.charges.drop_threshold = 2;
        cfg.transport.charges.decay_per_sec = 0;
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut good, request) = peer(&mut node, &relay);
        for f in &future {
            good.try_send(request.addr, f).unwrap();
        }
        // A verified PORTION following the votes proves they were drained.
        good.try_send_answer(&request, &portion_header(&owner, &relay, &request, 0, 0))
            .unwrap();
        drive_until(|| {
            good.poll().unwrap();
            node.poll().unwrap();
            node.traffic.received.contains_key(&31)
        });
        assert_eq!(node.transport.charge_drops(), 0);
        let (mut bad, other) = peer(&mut node, &stranger);
        for (socket, addr, peer_key) in [
            (&mut bad, other.addr, &stranger),
            (&mut good, request.addr, &relay),
        ] {
            let before = node.transport.charge_drops();
            for f in &future {
                let mut forged = f.clone();
                *forged.last_mut().unwrap() ^= 1;
                socket.try_send(addr, &forged).unwrap();
            }
            drive_until(|| {
                socket.poll().unwrap();
                node.poll().unwrap();
                node.transport.charge_drops() > before
            });
            assert!(!node.peers().any(|(_, who)| who == id(peer_key)));
        }
        assert_eq!(node.transport.charge_drops(), 2);
        assert_eq!(node.traffic.malformed, 0);
        assert!(node.engine.stored_messages().is_empty());
    }

    #[test]
    fn relayed_cross_slot_votes_and_excess_mail_cost_no_points_even_in_portions() {
        use postfiat_consensus_cobalt::v2::slots::MAX_SPECULATIVE_BYTES_PER_SIGNER;
        use MessageBody::{Echo, Ready, ValueCont, ValueElect};
        let dir = tempfile::tempdir().unwrap();
        // Separate signers ensure the ECHO/READY regression cannot pass
        // just because the signer of the excess ELECT is at the limit.
        let (owner, relay, original, other) = (signer(1), signer(2), signer(4), signer(5));
        let mut cfg = remote_config(&owner, &relay);
        cfg.known_keys
            .push(original.public_key.as_slice().try_into().unwrap());
        cfg.known_keys
            .push(other.public_key.as_slice().try_into().unwrap());
        let mut members = vec![id(&relay), id(&original), id(&other)];
        members.sort();
        cfg.view = TrustView::new(
            cfg.view.chain,
            id(&owner),
            1,
            1,
            vec![EssentialSubset::new(members, 0, 3).unwrap()],
        )
        .unwrap();
        cfg.transport.charges.drop_threshold = 0;
        cfg.transport.charges.decay_per_sec = 0;
        let a = Amendment {
            chain: cfg.view.chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "flag".into(),
                enabled: true,
            },
        };
        let d = a.digest().unwrap();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        node.propose(a).unwrap();
        let limit = MAX_SPECULATIVE_BYTES_PER_SIGNER;
        let fixed = node.chain.len() + 49 + postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES;
        let values = (0..(limit - fixed) / 56)
            .map(|i| Value {
                amendment_digest: d,
                time: (i as u64 + 2) * STEP,
            })
            .collect();
        let cont = encoded(&original, 9, ValueCont { round: 0, values });
        node.change(|engine| engine.receive(&cont)).unwrap();
        assert_eq!(node.engine.speculative_bytes(id(&original)), cont.len() - 4);
        drop(cont);
        let (mut socket, request) = peer(&mut node, &relay);
        let proposer = id(&other);
        let mut mail = [
            message(
                &other,
                2,
                Echo {
                    proposer,
                    amendment_digest: d,
                },
            ),
            message(
                &other,
                2,
                Ready {
                    proposer,
                    amendment_digest: d,
                },
            ),
            message(
                &original,
                9,
                ValueElect {
                    round: 1,
                    value: Value {
                        amendment_digest: d,
                        time: 2 * STEP,
                    },
                },
            ),
        ];
        mail.sort_by_key(|msg| (msg.slot, msg.digest().unwrap()));
        let frames = mail.map(|msg| {
            let signer = if msg.sender == proposer {
                &other
            } else {
                &original
            };
            msg.encode(Some(signer)).unwrap()
        });
        for frame in &frames {
            socket.try_send(request.addr, frame).unwrap();
        }
        let header = portion_header(&owner, &relay, &request, 3, 0);
        socket.try_send_answer(&request, &header).unwrap();
        for frame in &frames {
            socket.try_send_answer(&request, frame).unwrap();
        }
        drive_until(|| {
            socket.poll().unwrap();
            node.poll().unwrap();
            assert_eq!(node.traffic.disconnects, 0);
            !node
                .transport
                .has_open_portion(socket.local_addr().unwrap())
        });
        assert_eq!(node.traffic.charge_drops, 0);
        assert_eq!(node.traffic.malformed, 0);
        assert_eq!(node.traffic.duplicates, 0);
        assert_eq!(node.peers().count(), 1);
        for code in [2, 3, 7] {
            assert_eq!(node.traffic.received[&code], 1);
        }
        assert_eq!(node.engine.stored_messages().len(), 2);
        assert_eq!(node.stored.len(), 2);
        assert!(node.engine.value_run(9).unwrap().values(1).is_none());
        assert!(node.engine.pending().is_empty());
        assert_eq!(node.engine.speculative_bytes(id(&relay)), 0);
    }

    #[test]
    fn idle_relay_gets_key_view_and_text_ahead_of_busy_source() {
        use MessageBody::*;
        let dir = tempfile::tempdir().unwrap();
        let (owner, a, b) = (signer(1), signer(2), signer(4));
        let mut cfg = remote_config(&owner, &a);
        cfg.known_keys
            .push(b.public_key.as_slice().try_into().unwrap());
        let singleton = |who| EssentialSubset::new(vec![who], 0, 1).unwrap();
        cfg.view = TrustView::new(
            cfg.view.chain,
            id(&owner),
            1,
            1,
            vec![singleton(id(&a)), singleton(id(&b))],
        )
        .unwrap();
        let missing = id(&signer(5));
        let proposed = TrustView::new(
            cfg.view.chain.clone(),
            id(&owner),
            2,
            2,
            vec![singleton(missing)],
        )
        .unwrap();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut busy, first) = peer(&mut node, &a);
        let (mut idle, second) = peer(&mut node, &b);
        let empty = portion_header(&owner, &b, &second, 0, 0);
        idle.try_send_answer(&second, &empty).unwrap();
        drive_until(|| {
            idle.poll().unwrap();
            node.poll().unwrap();
            !node.transport.has_open_portion(idle.local_addr().unwrap())
        });
        node.prepare_view_change(proposed).unwrap();
        let digest = Digest([8; 48]);
        busy.try_send(
            first.addr,
            &encoded(
                &a,
                0,
                Check {
                    time: 2 * STEP,
                    pairs: vec![(1, digest)],
                },
            ),
        )
        .unwrap();
        let mut seen = Vec::new();
        drive_until(|| {
            node.poll().unwrap();
            for event in busy.poll().unwrap() {
                assert!(!matches!(
                    kind(&event.frame, node.chain.len()),
                    20 | 22 | 26
                ));
            }
            for event in idle.poll().unwrap() {
                let msg = Message::decode(&event.frame, Some(&owner.public_key), &check).unwrap();
                seen.push(msg.body);
            }
            seen.contains(&GetKey(missing))
                && seen.contains(&GetView(id(&a)))
                && seen.contains(&GetAmendment(digest))
        });
        let addr = busy.local_addr().unwrap();
        assert!(node.transport.has_open_portion(addr));
        assert!(node.peers[&addr].open.is_empty());
    }

    #[test]
    fn only_peer_answers_single_after_an_eleven_second_portion() {
        use MessageBody::*;
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote, other) = (signer(1), signer(2), signer(4));
        let mut cfg = remote_config(&owner, &remote);
        cfg.sync_interval = Duration::from_secs(60);
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, first) = peer(&mut node, &remote);
        let header = portion_header(&owner, &remote, &first, 1, 0);
        node.missing_keys.insert(id(&other));
        let single = next_request(&mut node, &mut client);
        assert_eq!(
            Message::decode(&single.frame, None, &check).unwrap().body,
            GetKey(id(&other))
        );
        let addr = client.local_addr().unwrap();
        let vote = encoded(
            &remote,
            1,
            BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        );
        for (frame, code) in [(header, 31), (vote, 12)] {
            std::thread::sleep(Duration::from_millis(5_500));
            node.poll().unwrap();
            assert!(node.transport.has_open_portion(addr));
            client.try_send_answer(&first, &frame).unwrap();
            drive_until(|| {
                client.poll().unwrap();
                node.poll().unwrap();
                node.traffic.received.contains_key(&code)
            });
        }
        assert!(!node.transport.has_open_portion(addr));
        let answer = Key(Box::new(other.public_key.as_slice().try_into().unwrap()));
        client
            .try_send_answer(&single, &encoded(&remote, 0, answer))
            .unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.engine.known_keys().contains_key(&id(&other))
        });
        assert_eq!(node.traffic.disconnects, 0);
    }

    #[test]
    fn directed_text_retry_on_reopen_keeps_the_existing_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let cfg = || remote_config(&owner, &remote);
        let mut node = CobaltV2Node::create_new(dir.path(), cfg(), &owner, &check).unwrap();
        let vote = encoded(
            &remote,
            1,
            MessageBody::ValueInit {
                round: 1,
                value: Value {
                    time: 2 * STEP,
                    amendment_digest: Digest([4; 48]),
                },
            },
        );
        node.change(|e| e.receive(&vote)).unwrap();
        drop(node);
        let path = dir.path().join("cobalt-v2.snapshot");
        let epoch = std::time::SystemTime::UNIX_EPOCH;
        std::fs::File::open(&path)
            .unwrap()
            .set_modified(epoch)
            .unwrap();
        let mut node = CobaltV2Node::open_existing(dir.path(), cfg(), &owner, &check).unwrap();
        assert!(!node.engine.retry_amendment_requests().unwrap().is_empty());
        assert_eq!(std::fs::metadata(path).unwrap().modified().unwrap(), epoch);
    }

    #[test]
    fn slot_mark_is_repeated_byte_for_byte_before_keys_on_reconnect() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let mut node =
            CobaltV2Node::create_new(dir.path(), remote_config(&owner, &remote), &owner, &check)
                .unwrap();
        let (mut client, first) = peer(&mut node, &remote);
        let vote = message(
            &remote,
            1,
            MessageBody::BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        );
        let header = |req: &ReceivedFrame| portion_header(&owner, &remote, req, 1, 1);
        client.try_send_answer(&first, &header(&first)).unwrap();
        client
            .try_send_answer(&first, &vote.encode(Some(&remote)).unwrap())
            .unwrap();
        let second = next_request(&mut node, &mut client);
        assert!(
            matches!(Message::decode(&second.frame,Some(&owner.public_key),&check).unwrap().body,
            MessageBody::GetMessages{start:1,mark,..} if mark==vote.digest().unwrap())
        );
        client.try_send_answer(&second, &header(&second)).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.traffic.received[&31] == 2
        });
        drop(client);
        drive_until(|| {
            node.poll().unwrap();
            node.peers.is_empty()
        });
        assert_eq!(node.interrupted_portions[&id(&remote)].frame, second.frame);
        node.missing_keys.insert(ValidatorId([42; 32]));
        let (_new, request) = peer(&mut node, &remote);
        assert_eq!(request.frame, second.frame);
        assert_eq!(node.traffic.resumed_portions, 1);
    }

    #[test]
    fn view_preparation_gets_keys_before_views_follows_links_and_reports_unknown_leaves() {
        use postfiat_consensus_cobalt::v2::{view::ViewStatus, wire::DontHaveRequest};
        let dir = tempfile::tempdir().unwrap();
        let (owner, relay, other, leaf) = (signer(1), signer(2), signer(4), signer(5));
        let cfg = remote_config(&owner, &relay);
        let chain = cfg.view.chain.clone();
        let singleton = |id| EssentialSubset::new(vec![id], 0, 1).unwrap();
        let proposed =
            TrustView::new(chain.clone(), id(&owner), 2, 2, vec![singleton(id(&other))]).unwrap();
        let old = cfg.view.subsets()[0].clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, _) = peer(&mut node, &relay);
        node.control(Control::PrepareViewChange(proposed.encode()))
            .unwrap();
        assert_eq!(node.engine.view_for_slot(2).number, 1);
        let mut seen = Vec::new();
        drive_until(|| {
            node.poll().unwrap();
            for request in client.poll().unwrap() {
                let m = Message::decode(&request.frame, Some(&owner.public_key), &check).unwrap();
                let reply = match &m.body {
                    MessageBody::GetKey(who) if *who == id(&other) => {
                        MessageBody::Key(Box::new(other.public_key.as_slice().try_into().unwrap()))
                    }
                    MessageBody::GetKey(who) if *who == id(&leaf) => {
                        MessageBody::DontHave(DontHaveRequest::GetKey(*who))
                    }
                    MessageBody::GetView(who) => {
                        assert!(node.engine.known_keys().contains_key(who));
                        let (key, subs) = if *who == id(&relay) {
                            (&relay, vec![old.clone()])
                        } else {
                            assert_eq!(*who, id(&other));
                            assert!(seen.contains(&MessageBody::GetKey(*who)));
                            (&other, vec![singleton(id(&other)), singleton(id(&leaf))])
                        };
                        MessageBody::View(
                            TrustView::new(chain.clone(), *who, 1, 1, subs)
                                .unwrap()
                                .sign(key)
                                .unwrap(),
                        )
                    }
                    _ => panic!("unexpected request {:?}", m.body),
                };
                seen.push(m.body);
                client
                    .try_send_answer(&request, &encoded(&relay, 0, reply))
                    .unwrap();
            }
            node.traffic.received.contains_key(&25)
        });
        let report = node
            .control(Control::ViewChangeReport)
            .unwrap()
            .view_change_report
            .unwrap();
        assert_eq!(report[0].peer, id(&relay));
        assert!(report[0].link_lost);
        assert_eq!(report[0].old_shared[0].liar_limit, 0);
        assert_eq!(report[0].old_shared[0].fail_limit, 0);
        assert!(report.iter().any(|p| p.peer == id(&other) && p.new_linked));
        assert!(report
            .iter()
            .any(|p| p.peer == id(&leaf) && p.status == ViewStatus::Unknown));
        assert!(!seen.contains(&MessageBody::GetView(id(&leaf))));
        node.control(Control::ConfirmViewChange).unwrap();
        assert_eq!(node.engine.view_for_slot(2), &proposed);
        assert!(node.view_change_report().unwrap().is_none());
    }

    #[test]
    fn twelve_missing_texts_refill_the_window_and_prune_forgets_losers() {
        use MessageBody::*;
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let mut cfg = remote_config(&owner, &remote);
        cfg.transport.max_strangers = 0;
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        node.install_view(
            TrustView::new(
                chain.clone(),
                id(&owner),
                2,
                2,
                vec![EssentialSubset::new(vec![id(&owner)], 0, 1).unwrap()],
            )
            .unwrap(),
        )
        .unwrap();
        let (mut client, first) = peer(&mut node, &remote);
        let texts: BTreeMap<_, _> = (0..12)
            .map(|i| {
                let a = postfiat_consensus_cobalt::v2::wire::Amendment {
                    chain: chain.clone(),
                    slot: 1,
                    previous: Digest([7; 48]),
                    body: AmendmentBody::RuleSwitch {
                        name: format!("flag{i}"),
                        enabled: true,
                    },
                };
                (a.digest().unwrap(), a)
            })
            .collect();
        let pairs = texts.keys().map(|&d| (1, d)).collect();
        client
            .try_send(
                first.addr,
                &encoded(
                    &remote,
                    0,
                    Check {
                        time: 2 * STEP,
                        pairs,
                    },
                ),
            )
            .unwrap();
        let mut seen = BTreeSet::new();
        drive_until(|| {
            node.poll().unwrap();
            assert!(node.in_flight_texts.len() <= 8);
            for request in client.poll().unwrap() {
                if let GetAmendment(d) =
                    Message::decode(&request.frame, Some(&owner.public_key), &check)
                        .unwrap()
                        .body
                {
                    assert!(seen.insert(d));
                    client
                        .try_send_answer(
                            &request,
                            &encoded(&remote, 0, Amendment(texts[&d].clone())),
                        )
                        .unwrap();
                }
            }
            seen.len() == 12 && node.in_flight_texts.is_empty()
        });
        assert_eq!(node.traffic.peak_text_fetches, 8);
        assert!(texts.keys().all(|d| node.engine.amendment(*d).is_some()));
        let loser = Digest([55; 48]);
        let value = Value {
            amendment_digest: *texts.keys().next().unwrap(),
            time: 2 * STEP,
        };
        for body in [
            Echo {
                proposer: id(&remote),
                amendment_digest: loser,
            },
            ValueFinish { round: 0, value },
            BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
            Accept {
                amendment_digest: value.amendment_digest,
                time: value.time,
            },
        ] {
            client
                .try_send(first.addr, &encoded(&remote, 1, body))
                .unwrap();
        }
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.engine.ratified().contains_key(&1)
        });
        assert!(node.in_flight_texts.contains_key(&loser));
        node.mark_block_final(value.time, [(1, value)]).unwrap();
        assert!(node.engine.active_view_members().contains(&id(&remote)));
        assert_eq!(node.peers().count(), 1);
        node.prune_finalized().unwrap();
        assert_eq!(node.peers().count(), 0);
        assert!(node.interrupted_portions.is_empty());
        assert!(node.engine.trusts_in_any_view(id(&remote)));
        assert!(!node.engine.active_view_members().contains(&id(&remote)));
        assert!(node.engine.missing_amendment_requests().is_empty());
        assert!(node.in_flight_texts.is_empty());
        assert!(node.engine.retry_amendment_requests().unwrap().is_empty());
    }

    #[test]
    fn check_from_an_intermediate_view_triggers_key_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, relay, other) = (signer(1), signer(2), signer(4));
        let cfg = remote_config(&owner, &relay);
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let (mut client, first) = peer(&mut node, &relay);
        for (slot, who) in [(2, id(&other)), (3, id(&owner))] {
            node.install_view(
                TrustView::new(
                    chain.clone(),
                    id(&owner),
                    slot,
                    slot,
                    vec![EssentialSubset::new(vec![who], 0, 1).unwrap()],
                )
                .unwrap(),
            )
            .unwrap();
        }
        // Isolate receive-triggered discovery from the installation scan.
        node.missing_keys.clear();
        let vote = encoded(
            &other,
            0,
            MessageBody::Check {
                time: 2 * STEP,
                pairs: vec![],
            },
        );
        client.try_send(first.addr, &vote).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            node.poll().unwrap();
            node.missing_keys.contains(&id(&other))
        });
        assert!(!node.engine.known_keys().contains_key(&id(&other)));
    }

    #[test]
    fn intermediate_view_keys_beyond_256_are_paced_and_replenished() {
        use postfiat_consensus_cobalt::v2::wire::DontHaveRequest;
        let dir = tempfile::tempdir().unwrap();
        let (owner, remote) = (signer(1), signer(2));
        let cfg = remote_config(&owner, &remote);
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        let ids: Vec<_> = (0u32..260)
            .map(|n| {
                let mut id = [0; 32];
                id[..4].copy_from_slice(&n.to_be_bytes());
                ValidatorId(id)
            })
            .collect();
        node.install_view(
            TrustView::new(
                chain.clone(),
                id(&owner),
                2,
                2,
                vec![EssentialSubset::new(ids.clone(), 1, 259).unwrap()],
            )
            .unwrap(),
        )
        .unwrap();
        node.install_view(
            TrustView::new(
                chain,
                id(&owner),
                3,
                3,
                vec![EssentialSubset::new(vec![id(&owner)], 0, 1).unwrap()],
            )
            .unwrap(),
        )
        .unwrap();
        let (mut client, first) = peer(&mut node, &remote);
        assert_eq!(node.missing_keys.len(), 260);
        assert_eq!(kind(&first.frame, node.chain.len()), 24);
        let mut seen = BTreeSet::new();
        drive_until(|| {
            node.poll().unwrap();
            assert!(node.peers.values().next().unwrap().open.len() <= 64);
            for request in client.poll().unwrap() {
                let MessageBody::GetKey(who) =
                    Message::decode(&request.frame, None, &check).unwrap().body
                else {
                    panic!()
                };
                assert!(seen.insert(who));
                let answer = MessageBody::DontHave(DontHaveRequest::GetKey(who));
                client
                    .try_send_answer(&request, &encoded(&remote, 0, answer))
                    .unwrap();
            }
            seen.len() == ids.len()
        });
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), ids);
    }

    #[test]
    fn answerer_closes_on_single_overflow_or_a_second_undrained_portion() {
        for single in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (owner, remote) = (signer(1), signer(2));
            let mut node =
                CobaltV2Node::create_new(dir.path(), config(&owner), &owner, &check).unwrap();
            let (mut client, first) = peer(&mut node, &remote);
            let addr = client.local_addr().unwrap();
            let get_key = encoded(&remote, 0, MessageBody::GetKey(id(&owner)));
            let get_messages = encoded(
                &remote,
                0,
                MessageBody::GetMessages {
                    first_slot: 1,
                    first_time: 2 * STEP,
                    senders: vec![],
                    start: 0,
                    mark: Digest([0; 48]),
                },
            );
            let limit = if single { 64 } else { 1 };
            for n in 0..=limit {
                // Exercise the receiving half independently of the sending
                // transport's own quota. Substitute the extra signed request
                // on a genuine delivery, leaving the answer queue undrained.
                client
                    .try_send(
                        first.addr,
                        if n == limit { &get_messages } else { &get_key },
                    )
                    .unwrap();
                drive_until(|| {
                    client.poll().unwrap();
                    let Some(mut delivery) = node.transport.poll().unwrap().pop() else {
                        return false;
                    };
                    delivery.frame = if single {
                        get_key.clone()
                    } else {
                        get_messages.clone()
                    };
                    assert!(!node.receive(delivery, &mut Vec::new()).unwrap());
                    true
                });
                assert_eq!(node.transport.peer_id(addr).is_some(), n < limit);
            }
        }
    }

    #[test]
    fn connection_point_allowances_scale_with_active_coin_keys_removal_and_restart() {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, remote) = (signer(1), signer(2));
        let dir = tempfile::tempdir().unwrap();
        let secrets = [1u8, 2, 3, 4].map(|i| CoinSecretShare::from_bytes(&[i; 32]).unwrap());
        let keys = secrets
            .each_ref()
            .map(|s| CoinKey::coefficient(s.public_key().unwrap()).unwrap());
        let make_cfg = || {
            let (mut cfg, _) = coin_config(&owner, &remote, dir.path(), &keys[0]);
            for key in &keys[1..] {
                let (other, _) = coin_config(&owner, &remote, dir.path(), key);
                cfg.genesis
                    .initial_coin_keys
                    .extend(other.genesis.initial_coin_keys);
                cfg.genesis
                    .initial_coin_subsets
                    .extend(other.genesis.initial_coin_subsets);
                cfg.coin
                    .as_mut()
                    .unwrap()
                    .specs
                    .extend(other.coin.unwrap().specs);
            }
            cfg
        };
        let cfg = make_cfg();
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        // 1. Startup synchronizes transport to K = 4 active coin keys.
        assert_eq!(node.engine.slot_state().coin_keys.len(), 4);
        assert_eq!(node.transport.active_coin_keys(), 4);
        let c4 = node.transport.effective_charges();
        assert_eq!(c4.drop_threshold, 512 + 8 * 3);
        assert_eq!(c4.decay_per_sec, 128 + 2 * 3);
        assert_eq!(c4.oversized, 512 + 8 * 3 + 1);

        // Connect a live peer and verify live connected-peer charge enforcement after
        // `K: 4 -> 3 -> 2` key removals.
        let (mut client, req) = peer(&mut node, &remote);
        assert_eq!(node.peers().count(), 1);

        // 2. Remove 2 coin keys in slots 1 and 2 (`K: 4 -> 3 -> 2`) and confirm live scaling.
        let mut prev = node.engine.slot_state().previous;
        for (slot_idx, key_idx) in [(1u64, 0usize), (2, 1)] {
            let a = Amendment {
                chain: chain.clone(),
                slot: slot_idx,
                previous: prev,
                body: AmendmentBody::RemoveCoinKey {
                    dealer: id(&owner),
                    key: keys[key_idx].clone(),
                },
            };
            prev = a.digest().unwrap();
            node.propose(a.clone()).unwrap();
            node.operator_yes(a).unwrap();
            node.tick((slot_idx + 1) * STEP).unwrap();
            let remaining_keys = &keys[key_idx..];
            let remaining_secrets = &secrets[key_idx..];
            for round in 0..32 {
                let tag = Digest::coin_tag(&chain, slot_idx, 0, Some(round));
                for (pk, sec) in remaining_keys.iter().zip(remaining_secrets.iter()) {
                    let f = encoded(
                        &remote,
                        slot_idx,
                        MessageBody::Coin {
                            tag,
                            public_key: pk.clone(),
                            signature: sec.sign_tag(&tag.0).unwrap(),
                        },
                    );
                    node.change(|e| e.receive(&f)).unwrap();
                }
                if node.engine.slot_state().applied_through == slot_idx {
                    break;
                }
            }
            let expected_k = 4 - slot_idx as usize;
            assert_eq!(node.engine.slot_state().coin_keys.len(), expected_k);
            assert_eq!(node.transport.active_coin_keys(), expected_k);
            let scaled = node.transport.effective_charges();
            let extra = (expected_k - 1) as u64;
            assert_eq!(scaled.drop_threshold, 512 + 8 * extra);
            assert_eq!(scaled.decay_per_sec, 128 + 2 * extra);
            assert_eq!(scaled.oversized, 512 + 8 * extra + 1);
        }

        // COB-9 (c)-(d) / COB-20 (3): `remote` is an active coin dealer/holder OUTSIDE
        // `active_view_members()`, so it MUST still receive the K = 2 scaled 520 budget
        // (`1 + 2 * 256 = 513 <= 520 -> Keep`, 3rd BadSignature -> ShouldDrop), while
        // an unrelated stranger (neither in view nor a coin dealer/holder) stays at 512!
        assert_eq!(node.peers().count(), 1);
        assert!(!node.transport.is_member(id(&remote).0));
        assert!(node
            .engine
            .active_coin_participants()
            .contains(&id(&remote)));
        let live_frame = encoded(
            &remote,
            99,
            MessageBody::Accept {
                amendment_digest: Digest([0xaa; 48]),
                time: STEP,
            },
        );
        client.try_send(req.addr, &live_frame).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            let mut got = node.transport.poll().unwrap();
            if let Some(f) = got.pop() {
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::Keep
                );
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::Keep
                );
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::ShouldDrop
                );
                true
            } else {
                false
            }
        });
        drop(client);

        // Now connect a view member at K = 2 and confirm it gets the scaled 520 budget.
        let member = signer(3);
        node.transport
            .set_view_members(BTreeSet::from([id(&owner).0, id(&member).0]));
        let (mut m_client, m_req) = peer(&mut node, &member);
        let member_frame = encoded(
            &member,
            99,
            MessageBody::Accept {
                amendment_digest: Digest([0xbb; 48]),
                time: STEP,
            },
        );
        m_client.try_send(m_req.addr, &member_frame).unwrap();
        drive_until(|| {
            m_client.poll().unwrap();
            let mut got = node.transport.poll().unwrap();
            if let Some(f) = got.pop() {
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::Keep
                );
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::Keep
                );
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::ShouldDrop
                );
                true
            } else {
                false
            }
        });
        drop(m_client);
        drop(node);

        // 3. Reopening from stored state restores K = 2 and exact scaled allowances!
        let mut reopened =
            CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(reopened.engine.slot_state().coin_keys.len(), 2);
        assert_eq!(reopened.transport.active_coin_keys(), 2);
        let c2 = reopened.transport.effective_charges();
        assert_eq!(c2.drop_threshold, 520);
        assert_eq!(c2.decay_per_sec, 130);
        assert_eq!(c2.oversized, 521);

        // An unrelated stranger (neither view member nor coin participant) stays on the
        // unscaled base 512 budget (`1 + 2 * 256 = 513 > 512 -> ShouldDrop`).
        let stranger = signer(4);
        assert!(!reopened.transport.is_member(id(&stranger).0));
        assert!(!reopened
            .engine
            .active_coin_participants()
            .contains(&id(&stranger)));
        let (mut s_client, s_req) = peer(&mut reopened, &stranger);
        let stranger_frame = encoded(
            &stranger,
            99,
            MessageBody::Accept {
                amendment_digest: Digest([0xcc; 48]),
                time: STEP,
            },
        );
        s_client.try_send(s_req.addr, &stranger_frame).unwrap();
        drive_until(|| {
            s_client.poll().unwrap();
            let mut got = reopened.transport.poll().unwrap();
            if let Some(f) = got.pop() {
                assert_eq!(
                    reopened
                        .transport
                        .charge(&f, PeerCharge::BadSignature)
                        .unwrap(),
                    ChargeResult::Keep
                );
                assert_eq!(
                    reopened
                        .transport
                        .charge(&f, PeerCharge::BadSignature)
                        .unwrap(),
                    ChargeResult::ShouldDrop
                );
                true
            } else {
                false
            }
        });
    }

    #[test]
    fn review_964_r2_point2b_runtime_drops_removed_coin_key_allowance_on_final_block_before_prune()
    {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        // owner is the sole view member; remote1 is the dealer of keys[0] (to be removed),
        // while owner holds keys[1] and keys[2] (so K = 2 remains after removal).
        let (owner, remote1, remote2) = (signer(1), signer(2), signer(3));
        let dir = tempfile::tempdir().unwrap();
        let secrets = [11u8, 12, 13].map(|i| CoinSecretShare::from_bytes(&[i; 32]).unwrap());
        let keys = secrets
            .each_ref()
            .map(|s| CoinKey::coefficient(s.public_key().unwrap()).unwrap());
        let make_cfg = || {
            // key[0] has non-view holder remote1; keys[1] and keys[2] have holder remote2
            // so removing key[0] leaves remote1 with zero active coin keys (while K = 2 remains).
            let (mut cfg, _) = coin_config(&owner, &remote1, dir.path(), &keys[0]);
            cfg.known_keys
                .push(remote2.public_key.as_slice().try_into().unwrap());
            for key in &keys[1..] {
                let (other, _) = coin_config(&owner, &remote2, dir.path(), key);
                cfg.genesis
                    .initial_coin_keys
                    .extend(other.genesis.initial_coin_keys);
                cfg.genesis
                    .initial_coin_subsets
                    .extend(other.genesis.initial_coin_subsets);
                cfg.coin
                    .as_mut()
                    .unwrap()
                    .specs
                    .extend(other.coin.unwrap().specs);
            }
            cfg
        };
        let cfg = make_cfg();
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        assert!(!node.transport.is_member(id(&remote1).0));
        assert!(node
            .engine
            .active_coin_participants()
            .contains(&id(&remote1)));

        // Ratify Slot 1 = RemoveCoinKey(owner, keys[0]) WITHOUT listing it in a final block.
        let remove = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: node.engine.slot_state().previous,
            body: AmendmentBody::RemoveCoinKey {
                dealer: id(&owner),
                key: keys[0].clone(),
            },
        };
        node.propose(remove.clone()).unwrap();
        node.operator_yes(remove.clone()).unwrap();
        node.tick(2 * STEP).unwrap();
        for round in 0..32 {
            let tag = Digest::coin_tag(&chain, 1, 0, Some(round));
            for (i, (pk, sec)) in keys.iter().zip(secrets.iter()).enumerate() {
                let sender = if i == 0 { &remote1 } else { &remote2 };
                let f = encoded(
                    sender,
                    1,
                    MessageBody::Coin {
                        tag,
                        public_key: pk.clone(),
                        signature: sec.sign_tag(&tag.0).unwrap(),
                    },
                );
                node.change(|e| e.receive(&f)).unwrap();
            }
            if node.engine.slot_state().applied_through == 1 {
                break;
            }
        }
        assert_eq!(node.engine.slot_state().applied_through, 1);
        assert_eq!(node.engine.slot_state().coin_keys.len(), 2);
        let v1 = node.engine.ratified()[&1];

        // Before mark_block_final lists Slot 1, remote1 STILL keeps the K = 2 scaled 520 budget.
        assert!(node
            .engine
            .active_coin_participants()
            .contains(&id(&remote1)));
        let (mut client, req) = peer(&mut node, &remote1);
        let f1 = encoded(
            &remote1,
            99,
            MessageBody::Accept {
                amendment_digest: Digest([0xaa; 48]),
                time: STEP,
            },
        );
        client.try_send(req.addr, &f1).unwrap();
        drive_until(|| {
            client.poll().unwrap();
            let mut got = node.transport.poll().unwrap();
            if let Some(f) = got.pop() {
                // 1 + 2 * 256 = 513 <= 520 -> Keep!
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::Keep
                );
                assert_eq!(
                    node.transport.charge(&f, PeerCharge::BadSignature).unwrap(),
                    ChargeResult::Keep
                );
                true
            } else {
                false
            }
        });
        drop(client);

        // Final block lists Slot 1 WITHOUT calling prune_finalized(): remote1 MUST lose the
        // larger allowance immediately (COB-9 (d)), both live and after reopen!
        node.mark_block_final(v1.time, [(1, v1)]).unwrap();
        assert!(!node.engine.is_pruned(1));
        assert!(
            !node
                .engine
                .active_coin_participants()
                .contains(&id(&remote1)),
            "removed coin key dealer must lose allowance as soon as final block lists removal"
        );
        drop(node);

        // Reopen (fresh stranger IP table, still unpruned slot 1) and prove remote1 now drops
        // at the base 512 budget (`1 + 2 * 256 = 513 > 512 -> ShouldDrop`) even though K = 2!
        let mut reopened =
            CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert!(!reopened.engine.is_pruned(1));
        assert_eq!(reopened.transport.active_coin_keys(), 2);
        assert_eq!(reopened.transport.effective_charges().drop_threshold, 520);
        assert!(!reopened
            .engine
            .active_coin_participants()
            .contains(&id(&remote1)));
        let (mut client2, req2) = peer(&mut reopened, &remote1);
        client2.try_send(req2.addr, &f1).unwrap();
        drive_until(|| {
            client2.poll().unwrap();
            let mut got = reopened.transport.poll().unwrap();
            if let Some(f) = got.pop() {
                assert_eq!(
                    reopened
                        .transport
                        .charge(&f, PeerCharge::BadSignature)
                        .unwrap(),
                    ChargeResult::Keep
                );
                assert_eq!(
                    reopened
                        .transport
                        .charge(&f, PeerCharge::BadSignature)
                        .unwrap(),
                    ChargeResult::ShouldDrop,
                    "after final block lists removal (before prune), remote1 must drop at base 512"
                );
                true
            } else {
                false
            }
        });
    }

    #[test]
    fn noop_mark_block_final_and_prune_skip_disk_commit() {
        let owner = signer(91);
        let dir = tempfile::tempdir().unwrap();
        let make_cfg = || {
            let mut cfg = config(&owner);
            cfg.genesis.catalog.switches.insert("flag".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let a = Amendment {
            chain: node.engine.view_for_slot(1).chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "flag".into(),
                enabled: true,
            },
        };
        let v = Value {
            amendment_digest: a.digest().unwrap(),
            time: 2 * STEP,
        };
        node.propose(a.clone()).unwrap();
        node.operator_yes(a).unwrap();
        node.tick(2 * STEP).unwrap();
        node.deliver_binary_coin(1, 0, 0, true).unwrap();
        assert_eq!(node.engine().ratified().get(&1), Some(&v));

        let commits = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let counter = commits.clone();
        node.after_commit_before_send = Some(Box::new(move |_, _| counter.set(counter.get() + 1)));

        // First finalization & prune each change durable state -> 1 commit each, 1 rebuild on slot prune.
        let rebuilds_before_slot_prune = node.engine().metrics().rebuilds;
        node.mark_block_final(2 * STEP, [(1, v)]).unwrap();
        assert_eq!(commits.get(), 1);
        assert_eq!(node.engine().metrics().rebuilds, rebuilds_before_slot_prune);
        node.prune_finalized().unwrap();
        assert_eq!(commits.get(), 2);
        assert_eq!(
            node.engine().metrics().rebuilds,
            rebuilds_before_slot_prune + 1
        );

        // Repeated no-op L1 blocks must perform ZERO rebuilds, ZERO parses, ZERO coin checks,
        // ZERO signature checks, and ZERO disk commits / written bytes.
        let metrics_before_noop = node.engine().metrics();
        let written_before_noop = node.store_written_bytes();
        for _ in 0..10 {
            node.mark_block_final(2 * STEP, []).unwrap();
            node.mark_block_final(2 * STEP, [(1, v)]).unwrap();
            node.prune_finalized().unwrap();
            node.mark_block_final_and_prune(2 * STEP, []).unwrap();
            node.mark_block_final_and_prune(2 * STEP, [(1, v)]).unwrap();
        }
        assert_eq!(commits.get(), 2);
        assert_eq!(node.engine().metrics(), metrics_before_noop);
        assert_eq!(node.store_written_bytes(), written_before_noop);

        // Advancing z with an expired CHECK via combined mark_block_final_and_prune does
        // 1 commit, 0 rebuilds, 0 parsed frames, 0 coin checks, and 0 signature checks.
        node.tick(3 * STEP).unwrap();
        let commits_before_z = commits.get();
        let metrics_before_z = node.engine().metrics();
        node.mark_block_final_and_prune(3 * STEP, []).unwrap();
        assert_eq!(commits.get(), commits_before_z + 1);
        assert_eq!(node.engine().metrics(), metrics_before_z);

        // Repeating at 3*STEP is a zero-work no-op.
        let written_after_z = node.store_written_bytes();
        node.mark_block_final(3 * STEP, []).unwrap();
        node.prune_finalized().unwrap();
        node.mark_block_final_and_prune(3 * STEP, []).unwrap();
        assert_eq!(commits.get(), commits_before_z + 1);
        assert_eq!(node.engine().metrics(), metrics_before_z);
        assert_eq!(node.store_written_bytes(), written_after_z);

        let expected = node.engine().stored_state();
        drop(node);
        let reopened = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(reopened.engine().stored_state(), expected);
    }

    #[test]
    fn per_block_work_is_constant_at_0_50_100_slots_with_z_advancing_and_coin_book() {
        use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
        let (owner, remote) = (signer(92), signer(93));
        let dir = tempfile::tempdir().unwrap();
        let secret = CoinSecretShare::from_bytes(&[7u8; 32]).unwrap();
        let key = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
        let (_cfg0, subset_digest) = coin_config(&owner, &remote, dir.path(), &key);
        let make_cfg = || {
            let (mut cfg, _) = coin_config(&owner, &remote, dir.path(), &key);
            cfg.view = TrustView::new(
                cfg.view.chain.clone(),
                id(&owner),
                1,
                1,
                vec![EssentialSubset::new(vec![id(&remote)], 0, 1).unwrap()],
            )
            .unwrap();
            cfg.genesis.catalog.switches.insert("flag".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let chain = node.engine().view_for_slot(1).chain.clone();

        let mut prev = node.engine().slot_state().previous;
        let mut next_slot = 1u64;
        let mut current_z = STEP;

        // Seed base finality at STEP so all three checkpoints exercise steady-state Z advances.
        node.mark_block_final_and_prune(current_z, []).unwrap();

        let mut measurements = Vec::new();
        for target_slots in [0usize, 50, 100] {
            let mut newly_listed = Vec::new();
            while node.engine().stored_state().pruned_slots.len() + newly_listed.len()
                < target_slots
            {
                let k = next_slot;
                next_slot += 1;
                current_z += STEP;
                let a = Amendment {
                    chain: chain.clone(),
                    slot: k,
                    previous: prev,
                    body: AmendmentBody::RuleSwitch {
                        name: "flag".into(),
                        enabled: k % 2 == 1,
                    },
                };
                let d = a.digest().unwrap();
                let v = Value {
                    amendment_digest: d,
                    time: current_z,
                };
                node.propose(a.clone()).unwrap();
                // Deliver a complete COB-19 proof for slot k so it ratifies and prunes cleanly.
                let accept = encoded(
                    &remote,
                    k,
                    MessageBody::Accept {
                        amendment_digest: d,
                        time: current_z,
                    },
                );
                let vfin = encoded(&remote, k, MessageBody::ValueFinish { round: 0, value: v });
                let bfin = encoded(
                    &remote,
                    k,
                    MessageBody::BinaryFinish {
                        cob10_round: 0,
                        round: 0,
                        bit: true,
                    },
                );
                node.change(|e| {
                    let mut out = e.receive(&accept)?;
                    out.extend(e.receive(&vfin)?);
                    out.extend(e.receive(&bfin)?);
                    Ok(out)
                })
                .unwrap();
                assert_eq!(node.engine().ratified().get(&k), Some(&v));
                newly_listed.push((k, v));
                prev = d;
            }
            if !newly_listed.is_empty() {
                node.mark_block_final_and_prune(current_z, newly_listed)
                    .unwrap();
            }
            assert_eq!(
                node.engine().stored_state().pruned_slots.len(),
                target_slots
            );

            // Store a genuine threshold coin Share on the current open slot so any engine
            // rebuild (`resume_coin_book`) would invoke BLS12-381 `book.verify` (`coin.rs:581`)
            // and increment `coin_checks > 0`.
            let open_slot = target_slots as u64 + 1;
            let open_tag = Digest::coin_tag(&chain, open_slot, 0, Some(0));
            let open_share = encoded(
                &remote,
                open_slot,
                MessageBody::Share {
                    tag: open_tag,
                    public_key: key.clone(),
                    subset_digest,
                    place: 1,
                    share: secret.sign_tag(&open_tag.0).unwrap(),
                },
            );
            let coins_before_share = node.engine().metrics().coin_checks;
            node.change(|e| e.receive(&open_share)).unwrap();
            assert_eq!(
                node.engine().metrics().coin_checks,
                coins_before_share + 1,
                "open-slot Share must exercise CoinBook::verify on ingestion"
            );

            // Emit an own CHECK and ingest a peer CHECK at `current_z + STEP`, then advance Z
            // and prune both expired CHECKs in a single `mark_block_final_and_prune` call.
            current_z += STEP;
            node.tick(current_z).unwrap();
            let peer_check = encoded(
                &remote,
                0,
                MessageBody::Check {
                    time: current_z,
                    pairs: vec![],
                },
            );
            node.change(|e| e.receive(&peer_check)).unwrap();

            let before_metrics = node.engine().metrics();
            let before_written = node.store_written_bytes();
            node.mark_block_final_and_prune(current_z, []).unwrap();
            let after_metrics = node.engine().metrics();
            let after_written = node.store_written_bytes();

            let parsed = after_metrics.parsed_frames - before_metrics.parsed_frames;
            let coin_checks = after_metrics.coin_checks - before_metrics.coin_checks;
            let sig_verifies = after_metrics.sig_verifies - before_metrics.sig_verifies;
            let rebuilds = after_metrics.rebuilds - before_metrics.rebuilds;
            let written = after_written - before_written;
            assert_eq!(
                parsed, 0,
                "at {target_slots} slots: parsed frames must be 0"
            );
            assert_eq!(
                coin_checks, 0,
                "at {target_slots} slots: coin checks must be 0"
            );
            assert_eq!(
                sig_verifies, 0,
                "at {target_slots} slots: sig verifies must be 0"
            );
            assert_eq!(rebuilds, 0, "at {target_slots} slots: rebuilds must be 0");
            assert!(
                written > 0,
                "at {target_slots} slots: single-piece snapshot commit must write > 0 bytes"
            );
            measurements.push((parsed, coin_checks, sig_verifies, rebuilds, written));

            // Verify cold restart loads the exact same StoredState at this checkpoint.
            let expected = node.engine().stored_state();
            drop(node);
            node = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
            assert_eq!(node.engine().stored_state(), expected);
        }
        // Single-piece v4 snapshot writes grow with retained finished-slot proofs, while
        // parsed_frames, coin_checks, sig_verifies, and rebuilds stay strictly 0.
        assert!(
            measurements[0].4 < measurements[1].4 && measurements[1].4 < measurements[2].4,
            "single-piece snapshot written bytes grow with finished slots: {:?}",
            measurements
        );
    }

    #[test]
    fn failed_prune_commit_halts_without_mutating_engine_or_disconnecting_peers() {
        let (owner, remote) = (signer(94), signer(95));
        let dir = tempfile::tempdir().unwrap();
        let make_cfg = || {
            let mut cfg = remote_config(&owner, &remote);
            cfg.genesis.catalog.switches.insert("flag".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let chain = node.engine().view_for_slot(1).chain.clone();
        // Install a view for slot 2 that drops `remote` so pruning slot 1 would remove `remote`
        // from `active_view_members()` and disconnect it in `refresh_members()`.
        node.install_view(
            TrustView::new(
                chain.clone(),
                id(&owner),
                2,
                2,
                vec![EssentialSubset::new(vec![id(&owner)], 0, 1).unwrap()],
            )
            .unwrap(),
        )
        .unwrap();
        let (_client, _) = peer(&mut node, &remote);
        assert_eq!(node.peers().count(), 1);

        let a = Amendment {
            chain,
            slot: 1,
            previous: node.engine().slot_state().previous,
            body: AmendmentBody::RuleSwitch {
                name: "flag".into(),
                enabled: true,
            },
        };
        let d = a.digest().unwrap();
        let v = Value {
            amendment_digest: d,
            time: 2 * STEP,
        };
        node.propose(a.clone()).unwrap();
        // `remote` is the sole member of slot 1's view; deliver its complete proof.
        let accept = encoded(
            &remote,
            1,
            MessageBody::Accept {
                amendment_digest: d,
                time: 2 * STEP,
            },
        );
        let vfin = encoded(&remote, 1, MessageBody::ValueFinish { round: 0, value: v });
        let bfin = encoded(
            &remote,
            1,
            MessageBody::BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        );
        node.change(|e| {
            let mut out = e.receive(&accept)?;
            out.extend(e.receive(&vfin)?);
            out.extend(e.receive(&bfin)?);
            Ok(out)
        })
        .unwrap();
        assert_eq!(node.engine().ratified().get(&1), Some(&v));
        node.mark_block_final(2 * STEP, [(1, v)]).unwrap();
        assert!(!node.engine().is_pruned(1));
        assert_eq!(node.peers().count(), 1);

        // 1. Fail `prune_finalized()` compaction commit: node must halt, engine() must still
        // show the pre-prune on-disk state, and the connected peer must not be disconnected.
        let disk_before = node.engine().stored_state();
        std::fs::write(dir.path().join("cobalt-v2.snapshot.tmp"), b"busy").unwrap();
        assert!(node.prune_finalized().is_err());
        assert!(node.running().is_err());
        assert_eq!(node.engine().stored_state(), disk_before);
        assert!(!node.engine().is_pruned(1));
        assert_eq!(node.peers().count(), 1);
        drop(node);

        // Reopen, prune cleanly, then test a failed `ChecksDropped` commit on `mark_block_final_and_prune`.
        let mut node = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(node.engine().stored_state(), disk_before);
        node.prune_finalized().unwrap();
        assert!(node.engine().is_pruned(1));
        node.tick(3 * STEP).unwrap();
        let before_drop_fail = node.engine().stored_state();
        std::fs::write(dir.path().join("cobalt-v2.snapshot.tmp"), b"busy").unwrap();
        assert!(node.mark_block_final_and_prune(3 * STEP, []).is_err());
        assert!(node.running().is_err());
        assert_eq!(node.engine().stored_state(), before_drop_fail);
        drop(node);

        let reopened = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(reopened.engine().stored_state(), before_drop_fail);
    }

    #[test]
    fn restart_with_deferred_late_proof_before_check_preserves_proof_across_in_place_prune() {
        let (owner, remote1, remote2) = (signer(96), signer(97), signer(98));
        let dir = tempfile::tempdir().unwrap();
        let make_cfg = || {
            let mut cfg = remote_config(&owner, &remote1);
            cfg.known_keys
                .push(remote2.public_key.as_slice().try_into().unwrap());
            cfg.genesis.catalog.switches.insert("flag".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let chain = node.engine().view_for_slot(1).chain.clone();

        // Install View 2 (first_slot = 2) trusting remote2, then ratify Slot 1 under View 1 (remote1).
        node.install_view(
            TrustView::new(
                chain.clone(),
                id(&owner),
                2,
                2,
                vec![EssentialSubset::new(vec![id(&remote2)], 0, 1).unwrap()],
            )
            .unwrap(),
        )
        .unwrap();
        let a = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: node.engine().slot_state().previous,
            body: AmendmentBody::RuleSwitch {
                name: "flag".into(),
                enabled: true,
            },
        };
        let d = a.digest().unwrap();
        // Winning time 4*STEP is above both cutoffs (2*STEP, 3*STEP), so slot 1 stays
        // unlisted/unpruned while `pruned_checks_through` advances to 3*STEP.
        let v = Value {
            amendment_digest: d,
            time: 4 * STEP,
        };
        node.propose(a).unwrap();
        let accept1 = encoded(
            &remote1,
            1,
            MessageBody::Accept {
                amendment_digest: d,
                time: 4 * STEP,
            },
        );
        let vfin1 = encoded(&remote1, 1, MessageBody::ValueFinish { round: 0, value: v });
        let bfin1 = encoded(
            &remote1,
            1,
            MessageBody::BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        );
        node.change(|e| {
            let mut out = e.receive(&accept1)?;
            out.extend(e.receive(&vfin1)?);
            out.extend(e.receive(&bfin1)?);
            Ok(out)
        })
        .unwrap();
        assert_eq!(node.engine().ratified().get(&1), Some(&v));

        // Leave slot 1 unlisted at 2*STEP (winning time 4*STEP > both cutoffs), then store
        // remote2's late proof at frames[N] and own CHECK(3*STEP) at frames[N+1]. On restart,
        // `recover()` defers `remote2`'s proof after the CHECK; in-place `ChecksDropped` must
        // drop `check_3_frame` with zero rebuilds and preserve `late_accept2`.
        node.mark_block_final_and_prune(2 * STEP, []).unwrap();
        assert!(!node.engine().is_pruned(1));
        let late_accept2 = encoded(
            &remote2,
            1,
            MessageBody::Accept {
                amendment_digest: d,
                time: 4 * STEP,
            },
        );
        node.change(|e| e.receive(&late_accept2)).unwrap();
        node.tick(3 * STEP).unwrap();
        let check_3_frame = node.engine().stored_messages().last().unwrap().clone();
        assert!(node.engine().stored_messages().contains(&late_accept2));
        drop(node);

        // Restart, then advance Z to 3*STEP via in-place `ChecksDropped`: disk MUST drop
        // `check_3_frame` without rebuilding and preserve `late_accept2` across another restart.
        let mut node = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert!(node.engine().stored_messages().contains(&late_accept2));
        assert_eq!(
            node.engine()
                .prepare_mark_block_final_and_prune(3 * STEP, [])
                .unwrap()
                .outcome(),
            postfiat_consensus_cobalt::v2::sync::PruneOutcome::ChecksDropped
        );
        let before = node.engine().metrics();
        node.mark_block_final_and_prune(3 * STEP, []).unwrap();
        let after = node.engine().metrics();
        assert_eq!(after.rebuilds, before.rebuilds);
        assert_eq!(after.parsed_frames, before.parsed_frames);
        assert_eq!(after.sig_verifies, before.sig_verifies);
        assert!(!node.engine().is_pruned(1));
        assert!(node.engine().stored_messages().contains(&late_accept2));
        assert!(!node.engine().stored_messages().contains(&check_3_frame));
        let expected = node.engine().stored_state();
        drop(node);

        let reopened = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(reopened.engine().stored_state(), expected);
        assert!(reopened.engine().stored_messages().contains(&late_accept2));
        assert!(!reopened.engine().stored_messages().contains(&check_3_frame));
    }

    #[test]
    fn control_mark_block_final_carries_x_ms_for_rule_switch_quota_activation() {
        use postfiat_consensus_cobalt::v2::slots::PQ_MAX_PROOFS_SETTING;

        let owner = signer(97);
        let dir = tempfile::tempdir().unwrap();
        let w = 4 * STEP;
        let d = 8 * STEP;
        let make_cfg = || {
            let mut cfg = config(&owner);
            cfg.genesis.find_delay_ms = w;
            cfg.genesis.rule_switch_delay_ms = d;
            cfg.genesis.catalog = RuleCatalog::built_in_with_pq_quota(4, 4_080).unwrap();
            cfg.genesis.catalog.switches.insert("upgrade".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let chain = node.engine().view_for_slot(1).chain.clone();

        // Slot 1: RuleSwitch at T = 2*STEP (held until a final block has X >= T + W + D).
        let sw = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "upgrade".into(),
                enabled: true,
            },
        };
        let d1 = sw.digest().unwrap();
        let v1 = Value {
            amendment_digest: d1,
            time: 2 * STEP,
        };
        node.propose(sw.clone()).unwrap();
        node.operator_yes(sw).unwrap();
        node.tick(2 * STEP).unwrap();
        node.deliver_binary_coin(1, 0, 0, true).unwrap();
        assert_eq!(node.engine().ratified().get(&1), Some(&v1));

        // Slot 2: PQ proofs 4 -> 8 at T = 3*STEP (blocked behind Slot 1 RuleSwitch until X >= T1 + W + D).
        let p8 = Amendment {
            chain: chain.clone(),
            slot: 2,
            previous: d1,
            body: AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: 8,
            },
        };
        let d2 = p8.digest().unwrap();
        let v2 = Value {
            amendment_digest: d2,
            time: 3 * STEP,
        };
        node.propose(p8.clone()).unwrap();
        node.operator_yes(p8).unwrap();
        node.tick(3 * STEP).unwrap();
        node.deliver_binary_coin(2, 0, 0, true).unwrap();
        assert_eq!(node.engine().ratified().get(&2), Some(&v2));

        // Queue operator_yes for Slot 3 (PQ proofs 8 -> 16): ineligible while Slot 2 is still open.
        let p16 = Amendment {
            chain,
            slot: 3,
            previous: d2,
            body: AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: 16,
            },
        };
        node.control(Control::OperatorYes(p16.encode().unwrap()))
            .unwrap();
        assert!(!node.engine().eligible(&p16));
        assert!(!node.engine().supports(&p16));

        // Final block with X < z + W must be rejected without mutating state.
        let listed = vec![(1, d1.0.to_vec(), v1.time), (2, d2.0.to_vec(), v2.time)];
        assert!(node
            .control(Control::MarkBlockFinal(
                3 * STEP + w - 1,
                3 * STEP,
                listed.clone()
            ))
            .is_err());
        assert_eq!(node.engine().stored_state().final_block_z, None);
        assert_eq!(node.engine().stored_state().final_x_ms, None);

        // Final block 1: z = 3*STEP, X = 3*STEP + W (< T1 + W + D), lists Slots 1 & 2 -> still held.
        node.control(Control::MarkBlockFinal(3 * STEP + w, 3 * STEP, listed))
            .unwrap();
        assert_eq!(node.engine().stored_state().final_block_z, Some(3 * STEP));
        assert_eq!(node.engine().stored_state().final_x_ms, Some(3 * STEP + w));
        assert!(!node.engine().eligible(&p16));
        assert!(!node.engine().supports(&p16));

        // Final block 2: z = 4*STEP (z + W = 8*STEP < T1 + W + D = 14*STEP!), X = T1 + W + D -> MUST
        // release RuleSwitch and immediately activate queued Slot 3 (P -> 16) support!
        let x_due = 2 * STEP + w + d;
        assert!(4 * STEP + w < x_due);
        node.control(Control::MarkBlockFinal(x_due, 4 * STEP, vec![]))
            .unwrap();
        assert_eq!(node.engine().stored_state().final_block_z, Some(4 * STEP));
        assert_eq!(node.engine().stored_state().final_x_ms, Some(x_due));
        assert!(
            node.engine().supports(&p16),
            "final block at X = T + W + D must activate queued PQ quota support even when z + W < T + W + D"
        );

        // Persist and reopen: final_x_ms and activated Slot 3 support survive restart.
        drop(node);
        let reopened = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(
            reopened.engine().stored_state().final_block_z,
            Some(4 * STEP)
        );
        assert_eq!(reopened.engine().stored_state().final_x_ms, Some(x_due));
        assert!(reopened.engine().supports(&p16));
    }

    #[test]
    fn final_x_only_block_writes_constant_sidecar_bytes_at_0_50_100_slots() {
        use postfiat_storage::cobalt_v2_store::FINAL_X_RECORD_BYTES;
        assert_eq!(FINAL_X_RECORD_BYTES, 88);

        let (owner, remote) = (signer(96), signer(97));
        let dir = tempfile::tempdir().unwrap();
        let make_cfg = || {
            let mut cfg = remote_config(&owner, &remote);
            cfg.view = TrustView::new(
                cfg.view.chain.clone(),
                id(&owner),
                1,
                1,
                vec![EssentialSubset::new(vec![id(&remote)], 0, 1).unwrap()],
            )
            .unwrap();
            cfg.genesis.catalog.switches.insert("flag".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let chain = node.engine().view_for_slot(1).chain.clone();

        let mut prev = node.engine().slot_state().previous;
        let mut next_slot = 1u64;
        let mut current_z = STEP;
        let mut current_x = current_z;
        node.mark_block_final_and_prune_at(current_x, current_z, [])
            .unwrap();

        let mut per_block_bytes = Vec::new();
        let mut snapshot_sizes = Vec::new();
        for target_slots in [0usize, 50, 100] {
            let mut newly_listed = Vec::new();
            while node.engine().stored_state().pruned_slots.len() + newly_listed.len()
                < target_slots
            {
                let k = next_slot;
                next_slot += 1;
                current_z += STEP;
                current_x = current_x.max(current_z);
                let a = Amendment {
                    chain: chain.clone(),
                    slot: k,
                    previous: prev,
                    body: AmendmentBody::RuleSwitch {
                        name: "flag".into(),
                        enabled: k % 2 == 1,
                    },
                };
                let d = a.digest().unwrap();
                let v = Value {
                    amendment_digest: d,
                    time: current_z,
                };
                node.propose(a).unwrap();
                let accept = encoded(
                    &remote,
                    k,
                    MessageBody::Accept {
                        amendment_digest: d,
                        time: current_z,
                    },
                );
                let vfin = encoded(&remote, k, MessageBody::ValueFinish { round: 0, value: v });
                let bfin = encoded(
                    &remote,
                    k,
                    MessageBody::BinaryFinish {
                        cob10_round: 0,
                        round: 0,
                        bit: true,
                    },
                );
                node.change(|e| {
                    let mut out = e.receive(&accept)?;
                    out.extend(e.receive(&vfin)?);
                    out.extend(e.receive(&bfin)?);
                    Ok(out)
                })
                .unwrap();
                assert_eq!(node.engine().ratified().get(&k), Some(&v));
                newly_listed.push((k, v));
                prev = d;
            }
            if !newly_listed.is_empty() {
                node.mark_block_final_and_prune_at(current_x, current_z, newly_listed)
                    .unwrap();
            }
            assert_eq!(
                node.engine().stored_state().pruned_slots.len(),
                target_slots
            );
            let snap_bytes_before = std::fs::read(dir.path().join("cobalt-v2.snapshot")).unwrap();
            let snap_len = snap_bytes_before.len() as u64;
            let snap_hash_before = sha3_256_bytes(&snap_bytes_before);
            snapshot_sizes.push(snap_len);

            // Advance 5 blocks where only final_x_ms changes (z_ms and listed unchanged).
            // Each block must write only the 88-byte sidecar while leaving cobalt-v2.snapshot untouched.
            let mut checkpoint_writes = Vec::new();
            for _ in 0..5 {
                current_x += 250;
                let before_metrics = node.engine().metrics();
                let before_written = node.store_written_bytes();
                node.mark_block_final_and_prune_at(current_x, current_z, [])
                    .unwrap();
                let delta = node.store_written_bytes() - before_written;
                assert_eq!(
                    delta, 88,
                    "at {target_slots} finished slots (snapshot={snap_len} B): final_x-only block must write exact 88 B, got {delta} B"
                );
                assert_eq!(
                    std::fs::metadata(dir.path().join("cobalt-v2.final-x"))
                        .unwrap()
                        .len(),
                    88
                );
                assert_eq!(node.engine().metrics(), before_metrics);
                checkpoint_writes.push(delta);
            }
            assert_eq!(
                sha3_256_bytes(&std::fs::read(dir.path().join("cobalt-v2.snapshot")).unwrap()),
                snap_hash_before,
                "cobalt-v2.snapshot must remain byte-for-byte unchanged across FinalXOnly updates"
            );
            per_block_bytes.push((target_slots, snap_len, checkpoint_writes));

            // Cold restart must restore the exact StoredState including the latest final_x_ms.
            let expected = node.engine().stored_state();
            assert_eq!(expected.final_x_ms, Some(current_x));
            drop(node);
            node = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
            assert_eq!(node.engine().stored_state(), expected);
        }

        // Confirm the underlying snapshot truly grew across 0 -> 50 -> 100 finished slots
        // while every advancing final_x-only block stayed constant at 88 B.
        assert!(
            snapshot_sizes[0] < snapshot_sizes[1] && snapshot_sizes[1] < snapshot_sizes[2],
            "snapshot sizes must grow with finished slots: {:?}",
            per_block_bytes
        );
        for (slots, snap_len, _) in &per_block_bytes {
            assert!(
                *snap_len > 88 * 10,
                "at {slots} slots snapshot ({snap_len} B) must be much larger than 88 B sidecar"
            );
        }

        // Standalone mark_block_final_at (Control::MarkBlockFinal path) also uses the 88 B sidecar.
        current_x += 250;
        let before = node.store_written_bytes();
        node.mark_block_final_at(current_x, current_z, []).unwrap();
        assert_eq!(node.store_written_bytes() - before, 88);
        let expected = node.engine().stored_state();
        drop(node);
        let mut reopened =
            CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(reopened.engine().stored_state(), expected);

        // Failed commit_final_x (pre-existing cobalt-v2.final-x.tmp) must halt the node
        // without mutating live final_x_ms.
        std::fs::write(dir.path().join("cobalt-v2.final-x.tmp"), b"collision").unwrap();
        assert!(reopened
            .mark_block_final_and_prune_at(current_x + 250, current_z, [])
            .is_err());
        assert_eq!(reopened.engine().stored_state().final_x_ms, Some(current_x));
        let _ = std::fs::remove_file(dir.path().join("cobalt-v2.final-x.tmp"));
        assert!(
            reopened
                .mark_block_final_at(current_x + 250, current_z, [])
                .is_err(),
            "halted node must refuse further calls until reload"
        );
    }

    #[test]
    fn final_x_only_escalates_to_full_commit_when_yes_activation_triggers_and_stays_88b_otherwise()
    {
        use postfiat_consensus_cobalt::v2::slots::PQ_MAX_PROOFS_SETTING;
        let owner = signer(98);
        let dir = tempfile::tempdir().unwrap();
        let w = 4 * STEP;
        let d = 8 * STEP;
        let make_cfg = || {
            let mut cfg = config(&owner);
            cfg.genesis.find_delay_ms = w;
            cfg.genesis.rule_switch_delay_ms = d;
            cfg.genesis.catalog = RuleCatalog::built_in_with_pq_quota(4, 4_080).unwrap();
            cfg.genesis.catalog.switches.insert("upgrade".into(), false);
            cfg
        };
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        let chain = node.engine().view_for_slot(1).chain.clone();

        // Slot 1: RuleSwitch at T1 = 2*STEP (held until a final block has X >= T1 + W + D).
        let sw = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "upgrade".into(),
                enabled: true,
            },
        };
        let d1 = sw.digest().unwrap();
        let v1 = Value {
            amendment_digest: d1,
            time: 2 * STEP,
        };
        node.propose(sw.clone()).unwrap();
        node.operator_yes(sw).unwrap();
        node.tick(2 * STEP).unwrap();
        node.deliver_binary_coin(1, 0, 0, true).unwrap();
        assert_eq!(node.engine().ratified().get(&1), Some(&v1));

        // Slot 2: PQ proofs 4 -> 8 at T2 = 3*STEP (held behind Slot 1 RuleSwitch until X >= T1 + W + D).
        let p8 = Amendment {
            chain: chain.clone(),
            slot: 2,
            previous: d1,
            body: AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: 8,
            },
        };
        let d2 = p8.digest().unwrap();
        let v2 = Value {
            amendment_digest: d2,
            time: 3 * STEP,
        };
        node.propose(p8.clone()).unwrap();
        node.operator_yes(p8).unwrap();
        node.tick(3 * STEP).unwrap();
        node.deliver_binary_coin(2, 0, 0, true).unwrap();
        assert_eq!(node.engine().ratified().get(&2), Some(&v2));

        // Queue operator_yes for Slot 3 (PQ proofs 8 -> 16): ineligible until X >= T1 + W + D.
        let p16 = Amendment {
            chain,
            slot: 3,
            previous: d2,
            body: AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: 16,
            },
        };
        node.operator_yes(p16.clone()).unwrap();
        assert!(!node.engine().supports(&p16));

        // List Slots 1 & 2 at z = 3*STEP, x = 3*STEP + w (< T1 + W + D).
        node.mark_block_final_and_prune_at(3 * STEP + w, 3 * STEP, [(1, v1), (2, v2)])
            .unwrap();
        assert!(!node.engine().supports(&p16));

        // Advancing x BEFORE activation (z unchanged) uses the 88-byte sidecar.
        let x_due = 2 * STEP + w + d;
        let before_pre = node.store_written_bytes();
        node.mark_block_final_and_prune_at(x_due - 1, 3 * STEP, [])
            .unwrap();
        assert_eq!(node.store_written_bytes() - before_pre, 88);
        assert_eq!(
            std::fs::metadata(dir.path().join("cobalt-v2.final-x"))
                .unwrap()
                .len(),
            88
        );
        assert!(!node.engine().supports(&p16));

        // Crossing x == T1 + W + D with z UNCHANGED and queued operator_yes MUST
        // escalate to a full snapshot commit (NOT 88 B sidecar) and persist activation!
        let before_act = node.store_written_bytes();
        node.mark_block_final_and_prune_at(x_due, 3 * STEP, [])
            .unwrap();
        assert!(
            node.store_written_bytes() - before_act > 88,
            "crossing in-force boundary with queued operator_yes must perform full snapshot commit"
        );
        assert!(!dir.path().join("cobalt-v2.final-x").exists());
        assert!(node.engine().supports(&p16));

        // Cold restart preserves activated Slot 3 support and exact final_x_ms.
        let expected = node.engine().stored_state();
        drop(node);
        let reopened = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(reopened.engine().stored_state(), expected);
        assert!(reopened.engine().supports(&p16));
    }

    #[test]
    fn v5_store_upgrade_does_one_full_v6_commit_before_first_final_x_sidecar() {
        let owner = signer(99);
        let dir = tempfile::tempdir().unwrap();
        let make_cfg = || config(&owner);

        // Create a live store with final_block_z and final_x_ms committed, then rewrite
        // its snapshot header back to format v5 (\x05) with a valid checksum to simulate
        // upgrading an existing v5 node.
        let mut node = CobaltV2Node::create_new(dir.path(), make_cfg(), &owner, &check).unwrap();
        node.mark_block_final_and_prune_at(30_000, 30_000, [])
            .unwrap();
        drop(node);

        let snap_path = dir.path().join("cobalt-v2.snapshot");
        let mut bytes = std::fs::read(&snap_path).unwrap();
        assert!(bytes.starts_with(b"PFT-Cobalt-v2\x06"));
        bytes[13] = 0x05;
        let data_len = bytes.len() - 32;
        let cs = sha3_256_bytes(&bytes[..data_len]);
        bytes[data_len..].copy_from_slice(&cs);
        std::fs::write(&snap_path, &bytes).unwrap();
        assert!(!dir.path().join("cobalt-v2.final-x").exists());

        // Reopen the v5 snapshot: first FinalXOnly block must do ONE full v6 commit
        // (upgrading cobalt-v2.snapshot to \x06 with no sidecar written yet).
        let mut upgraded =
            CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        let before_first = upgraded.store_written_bytes();
        upgraded
            .mark_block_final_and_prune_at(30_250, 30_000, [])
            .unwrap();
        assert!(
            upgraded.store_written_bytes() - before_first > 88,
            "first final_x-only block on a v5 snapshot must perform one full v6 commit"
        );
        assert!(std::fs::read(&snap_path)
            .unwrap()
            .starts_with(b"PFT-Cobalt-v2\x06"));
        assert!(!dir.path().join("cobalt-v2.final-x").exists());

        // Subsequent FinalXOnly block now uses the 88-byte sidecar.
        let before_second = upgraded.store_written_bytes();
        upgraded
            .mark_block_final_and_prune_at(30_500, 30_000, [])
            .unwrap();
        assert_eq!(upgraded.store_written_bytes() - before_second, 88);
        assert_eq!(
            std::fs::metadata(dir.path().join("cobalt-v2.final-x"))
                .unwrap()
                .len(),
            88
        );

        let expected = upgraded.engine().stored_state();
        drop(upgraded);
        let reopened = CobaltV2Node::open_existing(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(reopened.engine().stored_state(), expected);
    }

    fn send_get_messages_and_collect_portion(
        node: &mut CobaltV2Node<'_>,
        client: &mut CobaltV2Transport<'_>,
        addr: SocketAddr,
        remote: &SignatureKeyPair,
        chain: Chain,
        first_slot: u64,
        first_time: u64,
        senders: Vec<ValidatorId>,
        start: u8,
        mark: Digest,
    ) -> Vec<Vec<u8>> {
        let req = Message {
            chain,
            sender: ValidatorId::from_public_key(&remote.public_key).unwrap(),
            slot: 0,
            body: MessageBody::GetMessages {
                first_slot,
                first_time,
                senders,
                start,
                mark,
            },
        }
        .encode(Some(remote))
        .unwrap();
        client.try_send(addr, &req).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        let mut expected_count: Option<usize> = None;
        let mut items = Vec::new();
        loop {
            node.poll().unwrap();
            for frame in client.poll().unwrap() {
                if frame.requested && frame.answered.is_none() {
                    let c = kind(&frame.frame, node.chain.len());
                    if c == 31 {
                        let msg =
                            Message::decode(&frame.frame, Some(&node.signer.public_key), &check)
                                .unwrap();
                        let MessageBody::Portion { count, .. } = msg.body else {
                            panic!("expected PORTION");
                        };
                        expected_count = Some(count as usize);
                        if count == 0 {
                            return items;
                        }
                    } else {
                        items.push(frame.frame);
                        if expected_count == Some(items.len()) {
                            return items;
                        }
                    }
                }
            }
            assert!(Instant::now() < end, "timed out waiting for PORTION");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn two_member_config(
        owner: &SignatureKeyPair,
        other: &SignatureKeyPair,
        extra: &[&SignatureKeyPair],
    ) -> NodeConfig {
        let mut cfg = config(owner);
        let mut ids = vec![
            ValidatorId::from_public_key(&owner.public_key).unwrap(),
            ValidatorId::from_public_key(&other.public_key).unwrap(),
        ];
        for s in extra {
            ids.push(ValidatorId::from_public_key(&s.public_key).unwrap());
        }
        ids.sort();
        ids.dedup();
        let q = ids.len() as u16;
        let subset = EssentialSubset::new(ids, 0, q).unwrap();
        cfg.view = TrustView::new(cfg.view.chain, cfg.view.owner, 1, 1, vec![subset]).unwrap();
        let mut keys = vec![other.public_key.as_slice().try_into().unwrap()];
        for s in extra {
            keys.push(s.public_key.as_slice().try_into().unwrap());
        }
        cfg.known_keys = keys;
        cfg
    }

    fn pump_nodes(nodes: &mut [&mut CobaltV2Node<'_>], rounds: usize) {
        for _ in 0..rounds {
            for node in nodes.iter_mut() {
                node.poll().unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn check_memory_omits_on_start_0_and_1_includes_on_start_2_and_clears_on_reconnect_and_prune() {
        let owner = signer(101);
        let remote = signer(102);
        let remote_id = ValidatorId::from_public_key(&remote.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = two_member_config(&owner, &remote, &[]);
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        // Propose an amendment in slot 1 so Start = 1 has a slot message to resume after.
        let a1 = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::Setting {
                name: "s".into(),
                value: 1,
            },
        };
        node.propose(a1).unwrap();
        let init_digest = Message::decode(
            &node.engine().stored_messages()[0],
            Some(&owner.public_key),
            &check,
        )
        .unwrap()
        .digest()
        .unwrap();

        // Connect peer, confirm handshake, and answer its initial GET-MESSAGES cleanly.
        let (mut client, req) = peer(&mut node, &remote);
        client
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &remote.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let req_digest = Message::decode(&req.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send_answer(&req, &empty).unwrap();
        for _ in 0..20 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // 1. Outgoing broadcast CHECK is accepted -> recorded in peer.recent_checks.
        node.tick(2 * STEP).unwrap();
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let own_digest = node.engine().stored_check_digest(&own_check).unwrap();

        // 2. Incoming stored CHECK received from peer -> also recorded in peer.recent_checks.
        let peer_check = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs: vec![],
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send(req.addr, &peer_check).unwrap();
        for _ in 0..30 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let peer_digest = node.engine().stored_check_digest(&peer_check).unwrap();
        assert_eq!(node.peers.len(), 1);
        let remembered = &node.peers.values().next().unwrap().recent_checks;
        assert!(remembered.contains_key(&own_digest));
        assert!(remembered.contains_key(&peer_digest));

        // 3. Start = 0 omits both remembered CHECKs (still sends slot 1 INIT).
        let got0 = send_get_messages_and_collect_portion(
            &mut node,
            &mut client,
            req.addr,
            &remote,
            chain.clone(),
            1,
            2 * STEP,
            vec![remote_id],
            0,
            Digest([0; 48]),
        );
        assert!(!got0.iter().any(|f| f == &own_check || f == &peer_check));
        assert!(got0.iter().any(|f| kind(f, node.chain.len()) == 1));

        // 4. Start = 1 resuming past slot 1 INIT omits both remembered CHECKs (empty portion).
        let got1 = send_get_messages_and_collect_portion(
            &mut node,
            &mut client,
            req.addr,
            &remote,
            chain.clone(),
            1,
            2 * STEP,
            vec![remote_id],
            1,
            init_digest,
        );
        assert!(got1.is_empty());

        // 5. Start = 2 includes both remembered CHECKs.
        let got2 = send_get_messages_and_collect_portion(
            &mut node,
            &mut client,
            req.addr,
            &remote,
            chain.clone(),
            1,
            2 * STEP,
            vec![remote_id],
            2,
            Digest([0; 48]),
        );
        assert!(got2.contains(&own_check));
        assert!(got2.contains(&peer_check));

        // 6. A new connection starts empty and immediately receives both stored CHECKs on Start = 0.
        drop(client);
        for _ in 0..20 {
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let (mut client2, req2) = peer(&mut node, &remote);
        client2
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &remote.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let req2_digest = Message::decode(&req2.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty2 = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req2_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client2.try_send_answer(&req2, &empty2).unwrap();
        for _ in 0..20 {
            client2.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(node.peers.values().next().unwrap().recent_checks.is_empty());
        let got_fresh = send_get_messages_and_collect_portion(
            &mut node,
            &mut client2,
            req2.addr,
            &remote,
            chain.clone(),
            1,
            2 * STEP,
            vec![remote_id],
            0,
            Digest([0; 48]),
        );
        assert!(got_fresh.contains(&own_check));
        assert!(got_fresh.contains(&peer_check));
        // Now remembered on client2 because send_answer accepted both CHECKs.
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&own_digest));
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&peer_digest));

        // 7. Pruning CHECKs (Z >= 2*STEP) removes both entries from peer.recent_checks immediately.
        node.mark_block_final_and_prune(2 * STEP, []).unwrap();
        assert!(node.peers.values().next().unwrap().recent_checks.is_empty());
    }

    #[test]
    fn check_memory_resends_after_60s_expiry_for_future_window_drop() {
        let a_key = signer(111);
        let b_key = signer(112);
        let a_dir = tempfile::tempdir().unwrap();
        let b_dir = tempfile::tempdir().unwrap();
        let mut a_cfg = two_member_config(&a_key, &b_key, &[]);
        let mut b_cfg = two_member_config(&b_key, &a_key, &[]);
        // Disable automatic 10s sync timer so we control Start = 0 requests deterministically.
        a_cfg.sync_interval = Duration::from_secs(3600);
        b_cfg.sync_interval = Duration::from_secs(3600);
        a_cfg.genesis.first_time = 20 * STEP;
        b_cfg.genesis.first_time = 2 * STEP;
        let mut a = CobaltV2Node::create_new(a_dir.path(), a_cfg, &a_key, &check).unwrap();
        let mut b = CobaltV2Node::create_new(b_dir.path(), b_cfg, &b_key, &check).unwrap();
        b.advance_time(2 * STEP).unwrap();

        a.connect(
            b.local_addr().unwrap(),
            Some(ValidatorId::from_public_key(&b_key.public_key).unwrap()),
        )
        .unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(a.peers.len(), 1);
        assert_eq!(b.peers.len(), 1);

        // A sends CHECK(20 * STEP = 300s) while B's clock is 30s (> 2 minutes ahead).
        // B drops it without closing the connection; A remembers it for 60s.
        a.tick(20 * STEP).unwrap();
        let a_check = a
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, a.chain.len()) == 4)
            .unwrap()
            .clone();
        let a_digest = a.engine().stored_check_digest(&a_check).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(a.peers.len(), 1);
        assert_eq!(b.peers.len(), 1);
        assert_eq!(b.engine().stored_check_digest(&a_check), None);
        assert!(a
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&a_digest));

        // B's clock advances into window; at 59s (< 60s), A still omits the CHECK on Start = 0.
        b.advance_time(18 * STEP).unwrap();
        a.age_recent_checks(Duration::from_secs(59));
        let b_peer_addr = *b.peers.keys().next().unwrap();
        b.sync(&[b_peer_addr]).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(b.engine().stored_check_digest(&a_check), None);

        // Once 60s expires (+2s), Start = 0 delivers A's CHECK and B admits it.
        a.age_recent_checks(Duration::from_secs(2));
        b.sync(&[b_peer_addr]).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(b.engine().stored_check_digest(&a_check), Some(a_digest));
    }

    #[test]
    fn check_memory_resends_after_60s_expiry_for_missing_signer_key_drop() {
        let a_key = signer(121);
        let b_key = signer(122);
        let c_key = signer(123);
        let c_id = ValidatorId::from_public_key(&c_key.public_key).unwrap();
        let a_dir = tempfile::tempdir().unwrap();
        let b_dir = tempfile::tempdir().unwrap();

        // Both A and B trust {A, B, C}, and both start WITHOUT C's Cobalt key so
        // B's initial GET-KEY(C) gets DONT-HAVE and B stays without C's key cleanly.
        let mut a_cfg = two_member_config(&a_key, &b_key, &[&c_key]);
        a_cfg.known_keys = vec![b_key.public_key.as_slice().try_into().unwrap()];
        let mut b_cfg = two_member_config(&b_key, &a_key, &[&c_key]);
        b_cfg.known_keys = vec![a_key.public_key.as_slice().try_into().unwrap()];
        a_cfg.sync_interval = Duration::from_secs(3600);
        b_cfg.sync_interval = Duration::from_secs(3600);

        let chain = a_cfg.view.chain.clone();
        let mut a = CobaltV2Node::create_new(a_dir.path(), a_cfg, &a_key, &check).unwrap();
        let mut b = CobaltV2Node::create_new(b_dir.path(), b_cfg, &b_key, &check).unwrap();

        a.connect(
            b.local_addr().unwrap(),
            Some(ValidatorId::from_public_key(&b_key.public_key).unwrap()),
        )
        .unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(a.peers.len(), 1);
        assert_eq!(b.peers.len(), 1);
        assert!(!b.engine().known_keys().contains_key(&c_id));

        // Now A learns C's key and stores C's CHECK, then broadcasts it on the open
        // connection while B still lacks C's key.
        let key_frame = Message {
            chain: chain.clone(),
            sender: c_id,
            slot: 0,
            body: MessageBody::Key(Box::new(c_key.public_key.as_slice().try_into().unwrap())),
        }
        .encode(None)
        .unwrap();
        a.engine.receive(&key_frame).unwrap();
        let c_check = Message {
            chain,
            sender: c_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs: vec![],
            },
        }
        .encode(Some(&c_key))
        .unwrap();
        a.engine.receive(&c_check).unwrap();
        let c_digest = a.engine().stored_check_digest(&c_check).unwrap();

        let before_unsolicited = b.traffic.unsolicited;
        a.broadcast(&c_check).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 30);
        // A accepted C's CHECK for sending (recorded in recent_checks); B dropped it
        // because B lacks C's Cobalt key, without closing the connection.
        assert_eq!(a.peers.len(), 1);
        assert_eq!(b.peers.len(), 1);
        assert!(b.traffic.unsolicited > before_unsolicited);
        assert_eq!(b.engine().stored_check_digest(&c_check), None);
        assert!(a
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&c_digest));

        // Now let B re-run GET-KEY discovery on the same open connection to fetch C's key from A.
        for peer in b.peers.values_mut() {
            peer.answered.clear();
        }
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert!(b.engine().known_keys().contains_key(&c_id));

        // At 59s (< 60s), Start = 0 from B still omits C's CHECK.
        a.age_recent_checks(Duration::from_secs(59));
        let b_peer_addr = *b.peers.keys().next().unwrap();
        b.sync(&[b_peer_addr]).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(b.engine().stored_check_digest(&c_check), None);

        // After 60s expiry (+2s), Start = 0 resends C's CHECK and B admits it.
        a.age_recent_checks(Duration::from_secs(2));
        b.sync(&[b_peer_addr]).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(b.engine().stored_check_digest(&c_check), Some(c_digest));
    }

    #[test]
    fn check_memory_resends_after_60s_expiry_for_later_view_join_drop() {
        let a_key = signer(131);
        let b_key = signer(132);
        let c_key = signer(133);
        let a_id = ValidatorId::from_public_key(&a_key.public_key).unwrap();
        let b_id = ValidatorId::from_public_key(&b_key.public_key).unwrap();
        let c_id = ValidatorId::from_public_key(&c_key.public_key).unwrap();
        let a_dir = tempfile::tempdir().unwrap();
        let b_dir = tempfile::tempdir().unwrap();

        let mut a_cfg = two_member_config(&a_key, &b_key, &[&c_key]);
        // B initially has view {A, B} (does NOT trust C yet), though B holds C's key.
        let mut b_cfg = two_member_config(&b_key, &a_key, &[]);
        b_cfg.known_keys = vec![
            a_key.public_key.as_slice().try_into().unwrap(),
            c_key.public_key.as_slice().try_into().unwrap(),
        ];
        a_cfg.sync_interval = Duration::from_secs(3600);
        b_cfg.sync_interval = Duration::from_secs(3600);

        let chain = a_cfg.view.chain.clone();
        let mut a = CobaltV2Node::create_new(a_dir.path(), a_cfg, &a_key, &check).unwrap();
        let mut b = CobaltV2Node::create_new(b_dir.path(), b_cfg, &b_key, &check).unwrap();
        let c_check = Message {
            chain: chain.clone(),
            sender: c_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs: vec![],
            },
        }
        .encode(Some(&c_key))
        .unwrap();
        a.engine.receive(&c_check).unwrap();
        let c_digest = a.engine().stored_check_digest(&c_check).unwrap();

        a.connect(b.local_addr().unwrap(), Some(b_id)).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(a.peers.len(), 1);
        assert_eq!(b.peers.len(), 1);

        // A sends C's stored CHECK on the open connection; B drops it because C is not in B's view.
        a.broadcast(&c_check).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 30);
        assert_eq!(a.peers.len(), 1);
        assert_eq!(b.peers.len(), 1);
        assert_eq!(b.engine().stored_check_digest(&c_check), None);
        assert!(a
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&c_digest));

        // C joins B's view via install_view (for slot 2, while slot 1 is still open).
        let mut members = vec![a_id, b_id, c_id];
        members.sort();
        let q = members.len() as u16;
        let new_view = TrustView::new(
            chain,
            b_id,
            2,
            2,
            vec![EssentialSubset::new(members, 0, q).unwrap()],
        )
        .unwrap();
        b.install_view(new_view).unwrap();
        assert_eq!(b.peers.len(), 1);

        // At 59s (< 60s), Start = 0 from B still omits C's CHECK.
        a.age_recent_checks(Duration::from_secs(59));
        let b_peer_addr = *b.peers.keys().next().unwrap();
        b.sync(&[b_peer_addr]).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(b.engine().stored_check_digest(&c_check), None);

        // After 60s expiry (+2s), Start = 0 resends C's CHECK and B admits it.
        a.age_recent_checks(Duration::from_secs(2));
        b.sync(&[b_peer_addr]).unwrap();
        pump_nodes(&mut [&mut a, &mut b], 40);
        assert_eq!(b.engine().stored_check_digest(&c_check), Some(c_digest));
    }

    #[test]
    fn check_memory_does_not_record_on_would_block() {
        let owner = signer(141);
        let remote = signer(142);
        let remote_id = ValidatorId::from_public_key(&remote.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = two_member_config(&owner, &remote, &[]);
        cfg.transport.queue_depth = 1;
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        let (mut client, req) = peer(&mut node, &remote);
        client
            .set_known_keys([&owner.public_key.as_slice().try_into().unwrap()])
            .unwrap();
        let req_digest = Message::decode(&req.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send_answer(&req, &empty).unwrap();
        for _ in 0..20 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Fill node's 1-frame outbound queue to `remote` without polling transport writes.
        let filler = Message {
            chain: chain.clone(),
            sender: ValidatorId::from_public_key(&owner.public_key).unwrap(),
            slot: 0,
            body: MessageBody::GetKey(remote_id),
        }
        .encode(Some(&owner))
        .unwrap();
        let peer_addr = *node.peers.keys().next().unwrap();
        node.transport.try_send(peer_addr, &filler).unwrap();

        // Generating and broadcasting CHECK now hits WouldBlock -> MUST NOT record digest.
        let before_bp = node.traffic.backpressure;
        node.tick(2 * STEP).unwrap();
        assert!(node.traffic.backpressure > before_bp);
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let own_digest = node.engine().stored_check_digest(&own_check).unwrap();
        assert!(!node
            .peers
            .get(&peer_addr)
            .unwrap()
            .recent_checks
            .contains_key(&own_digest));

        // Drain the filler frame; immediate Start = 0 (0s elapsed) MUST deliver own_check.
        for _ in 0..20 {
            node.poll().unwrap();
            client.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let got = send_get_messages_and_collect_portion(
            &mut node,
            &mut client,
            req.addr,
            &remote,
            chain,
            1,
            2 * STEP,
            vec![remote_id],
            0,
            Digest([0; 48]),
        );
        assert!(got.contains(&own_check));
    }

    #[test]
    fn check_memory_keyed_by_digest_not_sender_and_time() {
        let owner = signer(151);
        let remote = signer(152);
        let third = signer(153);
        let remote_id = ValidatorId::from_public_key(&remote.public_key).unwrap();
        let third_id = ValidatorId::from_public_key(&third.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = two_member_config(&owner, &remote, &[&third]);
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        // Answerer stores CHECK_B (non-empty pairs) for (third, 2*STEP).
        let a1 = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::Setting {
                name: "s".into(),
                value: 1,
            },
        };
        let d1 = a1.digest().unwrap();
        let check_b = Message {
            chain: chain.clone(),
            sender: third_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs: vec![(1, d1)],
            },
        }
        .encode(Some(&third))
        .unwrap();
        node.engine.receive(&check_b).unwrap();
        node.commit(Vec::new(), 0).unwrap();
        let digest_b = node.engine().stored_check_digest(&check_b).unwrap();

        // Connect peer `remote`.
        let (mut client, req) = peer(&mut node, &remote);
        client
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &third.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let req_digest = Message::decode(&req.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send_answer(&req, &empty).unwrap();
        for _ in 0..20 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Peer sends a distinct equivocating CHECK_A (empty pairs, digest D_A != D_B) for the SAME (third, 2*STEP).
        let check_a = Message {
            chain: chain.clone(),
            sender: third_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs: vec![],
            },
        }
        .encode(Some(&third))
        .unwrap();
        let digest_a =
            postfiat_consensus_cobalt::v2::sync::check_frame_digest(&chain.encode(), &check_a)
                .unwrap();
        assert_ne!(digest_a, digest_b);
        client.try_send(req.addr, &check_a).unwrap();
        for _ in 0..30 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // CHECK_A must NOT suppress stored CHECK_B on Start = 0 (nor if D_A is remembered).
        assert!(!node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&digest_b));
        node.peers
            .values_mut()
            .next()
            .unwrap()
            .remember_check(digest_a, Instant::now());
        let got = send_get_messages_and_collect_portion(
            &mut node,
            &mut client,
            req.addr,
            &remote,
            chain.clone(),
            1,
            2 * STEP,
            vec![remote_id, third_id],
            0,
            Digest([0; 48]),
        );
        assert!(got.contains(&check_b));

        // Now test two more subtleties on a fresh connection:
        // (1) Forged-signature copy of stored check_b must NOT be remembered.
        // (2) Authentic duplicate of stored check_b received on the connection IS remembered.
        drop(client);
        for _ in 0..20 {
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let (mut client2, req2) = peer(&mut node, &remote);
        client2
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &third.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let req2_digest = Message::decode(&req2.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty2 = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req2_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client2.try_send_answer(&req2, &empty2).unwrap();
        for _ in 0..20 {
            client2.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        // Create a forged copy of owner's own CHECK (corrupt last signature byte).
        let owner_id = ValidatorId::from_public_key(&owner.public_key).unwrap();
        node.tick(2 * STEP).unwrap();
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| {
                kind(f, node.chain.len()) == 4
                    && f.get(4 + node.chain.len()..4 + node.chain.len() + 32)
                        == Some(owner_id.0.as_slice())
            })
            .unwrap()
            .clone();
        let own_digest = node.engine().stored_check_digest(&own_check).unwrap();
        let mut forged_own = own_check.clone();
        *forged_own.last_mut().unwrap() ^= 0xff;
        assert_eq!(node.engine().stored_check_digest(&forged_own), None);
        // Clear recent_checks from broadcast and send forged_own from client2; must NOT remember
        // and must perform ZERO signature verifications or second parses.
        node.peers
            .values_mut()
            .next()
            .unwrap()
            .recent_checks
            .clear();
        let sigs_before_forged = node.engine().metrics().sig_verifies;
        let parses_before_forged = node.engine().metrics().parsed_frames;
        client2.try_send(req2.addr, &forged_own).unwrap();
        for _ in 0..20 {
            client2.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&own_digest));
        assert_eq!(
            node.engine().metrics().sig_verifies,
            sigs_before_forged,
            "changed copy of own CHECK must perform zero signature verifications"
        );
        assert_eq!(
            node.engine().metrics().parsed_frames,
            parses_before_forged + 1,
            "changed copy of own CHECK must not parse a second time"
        );

        // A valid re-signed copy of third's stored CHECK reuses the first verification
        // (1 parse, 1 verify, zero second parse/verify) and remembers digest_b!
        let resigned_check_b = Message {
            chain: chain.clone(),
            sender: third_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs: vec![(1, d1)],
            },
        }
        .encode(Some(&third))
        .unwrap();
        assert_ne!(resigned_check_b, check_b);
        let sigs_before_resigned = node.engine().metrics().sig_verifies;
        let parses_before_resigned = node.engine().metrics().parsed_frames;
        client2.try_send(req2.addr, &resigned_check_b).unwrap();
        for _ in 0..20 {
            client2.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            node.engine().metrics().sig_verifies,
            sigs_before_resigned + 1
        );
        assert_eq!(
            node.engine().metrics().parsed_frames,
            parses_before_resigned + 1
        );
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&digest_b));

        // Clear recent_checks, then send the exact authentic duplicate check_b on client2:
        // MUST remember digest_b via exact stored match (zero parses/verifies) and omit on Start = 0.
        node.peers
            .values_mut()
            .next()
            .unwrap()
            .recent_checks
            .clear();
        client2.try_send(req2.addr, &check_b).unwrap();
        for _ in 0..20 {
            client2.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&digest_b));
        let got_after_dup = send_get_messages_and_collect_portion(
            &mut node,
            &mut client2,
            req2.addr,
            &remote,
            chain,
            1,
            2 * STEP,
            vec![remote_id, third_id],
            0,
            Digest([0; 48]),
        );
        assert!(!got_after_dup.contains(&check_b));
        assert!(got_after_dup.contains(&own_check));
    }

    #[test]
    fn check_memory_counts_60s_from_first_record_and_caps_per_connection_entries() {
        // Part 1: Fixed upper bound drops oldest entries first.
        let mut rc = RecentChecks::new();
        let now = Instant::now();
        let digest_of = |i: usize| {
            let mut b = [0u8; 48];
            b[..8].copy_from_slice(&(i as u64).to_be_bytes());
            Digest(b)
        };
        for i in 0..(MAX_REMEMBERED_CHECKS_PER_PEER + 5) {
            rc.remember(digest_of(i), now);
        }
        assert_eq!(rc.len(), MAX_REMEMBERED_CHECKS_PER_PEER);
        for i in 0..5 {
            assert!(
                !rc.contains_key(&digest_of(i)),
                "oldest entries must be evicted first when over cap"
            );
        }
        for i in 5..(MAX_REMEMBERED_CHECKS_PER_PEER + 5) {
            assert!(rc.contains_key(&digest_of(i)));
        }

        // Part 2: 60 seconds counts strictly from FIRST record (never renewed by repetition).
        let owner = signer(171);
        let remote = signer(172);
        let remote_id = ValidatorId::from_public_key(&remote.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = two_member_config(&owner, &remote, &[]);
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        let (mut client, req) = peer(&mut node, &remote);
        client
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &remote.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let req_digest = Message::decode(&req.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send_answer(&req, &empty).unwrap();
        for _ in 0..20 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Record own_check at t = 0 s via broadcast.
        node.tick(2 * STEP).unwrap();
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let own_digest = node.engine().stored_check_digest(&own_check).unwrap();
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&own_digest));

        // Age 50 s, then repeat via Start = 2 (accepted for sending again at t = 50 s).
        node.age_recent_checks(Duration::from_secs(50));
        let got_start2 = send_get_messages_and_collect_portion(
            &mut node,
            &mut client,
            req.addr,
            &remote,
            chain.clone(),
            1,
            2 * STEP,
            vec![remote_id],
            2,
            Digest([0; 48]),
        );
        assert!(got_start2.contains(&own_check));

        // Age 11 s more (total 61 s from first record, only 11 s since the Start = 2 repeat):
        // entry MUST have expired and Start = 0 MUST include own_check!
        node.age_recent_checks(Duration::from_secs(11));
        let got_after_61s = send_get_messages_and_collect_portion(
            &mut node,
            &mut client,
            req.addr,
            &remote,
            chain,
            1,
            2 * STEP,
            vec![remote_id],
            0,
            Digest([0; 48]),
        );
        assert!(
            got_after_61s.contains(&own_check),
            "60s expiry must count from the first record, not the Start = 2 repeat"
        );
    }

    #[test]
    fn check_memory_is_isolated_between_two_open_connections() {
        let owner = signer(173);
        let remote1 = signer(174);
        let remote2 = signer(175);
        let r1_id = ValidatorId::from_public_key(&remote1.public_key).unwrap();
        let r2_id = ValidatorId::from_public_key(&remote2.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = two_member_config(&owner, &remote1, &[&remote2]);
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        // Store owner's CHECK before either peer connects.
        node.tick(2 * STEP).unwrap();
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();

        // Connect BOTH remote1 and remote2 simultaneously.
        let (mut c1, req1) = peer(&mut node, &remote1);
        let (mut c2, req2) = peer(&mut node, &remote2);
        for (c, r, r_id, s) in [
            (&mut c1, &req1, r1_id, &remote1),
            (&mut c2, &req2, r2_id, &remote2),
        ] {
            c.set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &remote1.public_key.as_slice().try_into().unwrap(),
                &remote2.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
            let d = Message::decode(&r.frame, Some(&owner.public_key), &check)
                .unwrap()
                .digest()
                .unwrap();
            let empty = Message {
                chain: chain.clone(),
                sender: r_id,
                slot: 0,
                body: MessageBody::Portion {
                    request_digest: d,
                    count: 0,
                    more: 0,
                },
            }
            .encode(Some(s))
            .unwrap();
            c.try_send_answer(r, &empty).unwrap();
        }
        for _ in 0..20 {
            c1.poll().unwrap();
            c2.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(node.peers.len(), 2);

        // Fetch own_check on c1 (now remembered on c1 only).
        let got1_first = send_get_messages_and_collect_portion(
            &mut node,
            &mut c1,
            req1.addr,
            &remote1,
            chain.clone(),
            1,
            2 * STEP,
            vec![r1_id],
            0,
            Digest([0; 48]),
        );
        assert!(got1_first.contains(&own_check));

        // Second Start = 0 on c1 omits own_check, while Start = 0 on c2 MUST still include it!
        let got1_second = send_get_messages_and_collect_portion(
            &mut node,
            &mut c1,
            req1.addr,
            &remote1,
            chain.clone(),
            1,
            2 * STEP,
            vec![r1_id],
            0,
            Digest([0; 48]),
        );
        assert!(!got1_second.contains(&own_check));

        let got2 = send_get_messages_and_collect_portion(
            &mut node,
            &mut c2,
            req2.addr,
            &remote2,
            chain,
            1,
            2 * STEP,
            vec![r2_id],
            0,
            Digest([0; 48]),
        );
        assert!(
            got2.contains(&own_check),
            "second open connection must not share the first connection's CHECK memory"
        );
    }

    #[test]
    fn check_memory_clears_on_cob5_connection_replacement() {
        let owner = signer(176);
        let remote = signer(177);
        let remote_id = ValidatorId::from_public_key(&remote.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = two_member_config(&owner, &remote, &[]);
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        let (mut client1, req1) = peer(&mut node, &remote);
        client1
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &remote.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let d1 = Message::decode(&req1.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty1 = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: d1,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client1.try_send_answer(&req1, &empty1).unwrap();
        for _ in 0..20 {
            client1.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Remember own_check on client1 while keeping client1 OPEN.
        node.tick(2 * STEP).unwrap();
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let own_digest = node.engine().stored_check_digest(&own_check).unwrap();
        let old_addr = *node.peers.keys().next().unwrap();
        assert!(node.peers[&old_addr]
            .recent_checks
            .contains_key(&own_digest));

        // Open a confirmed INBOUND replacement connection client2 for the SAME remote identity
        // while client1 is still alive (COB-5 (1) connection replacement).
        let mut client2 = CobaltV2Transport::bind(
            "127.0.0.1:0".parse().unwrap(),
            TransportConfig::default(),
            node.chain.clone(),
            &remote,
            BTreeSet::<ValidatorId>::new(),
        )
        .unwrap();
        client2
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &remote.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let node_addr = node.local_addr().unwrap();
        let c2_remote = client2.connect(node_addr).unwrap();
        drive_until(|| {
            client2.poll().unwrap();
            node.poll().unwrap();
            client2.peer_id(c2_remote).is_some()
        });
        // Send protected confirmation frame (GetKey) so node's inbound handshake completes
        // and replaces client1 under COB-5 (1).
        let confirm = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::GetKey(remote_id),
        }
        .encode(None)
        .unwrap();
        client2.try_send(c2_remote, &confirm).unwrap();
        let mut req2 = None;
        drive_until(|| {
            node.poll().unwrap();
            for f in client2.poll().unwrap() {
                if kind(&f.frame, node.chain.len()) == 24 {
                    req2 = Some(f);
                }
            }
            req2.is_some() && node.peers.keys().any(|&a| a != old_addr)
        });
        let req2 = req2.unwrap();
        let d2 = Message::decode(&req2.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty2 = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: d2,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client2.try_send_answer(&req2, &empty2).unwrap();
        for _ in 0..20 {
            client2.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(node.peers.len(), 1);
        let new_addr = *node.peers.keys().next().unwrap();
        assert_ne!(new_addr, old_addr);
        assert!(
            node.peers[&new_addr].recent_checks.is_empty(),
            "replaced connection must start with empty CHECK memory"
        );
        let got = send_get_messages_and_collect_portion(
            &mut node,
            &mut client2,
            c2_remote,
            &remote,
            chain,
            1,
            2 * STEP,
            vec![remote_id],
            0,
            Digest([0; 48]),
        );
        assert!(got.contains(&own_check));
        let _ = client1;
    }

    #[test]
    fn check_memory_does_not_record_on_send_answer_would_block() {
        let owner = signer(178);
        let remote = signer(179);
        let remote_id = ValidatorId::from_public_key(&remote.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = two_member_config(&owner, &remote, &[]);
        // queue_depth = 1 forces send_answer to queue PORTION and hit WouldBlock on the CHECK item.
        cfg.transport.queue_depth = 1;
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        // Store own_check BEFORE remote connects so broadcast does not record it.
        node.tick(2 * STEP).unwrap();
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let own_digest = node.engine().stored_check_digest(&own_check).unwrap();

        let (mut client, req) = peer(&mut node, &remote);
        client
            .set_known_keys([
                &owner.public_key.as_slice().try_into().unwrap(),
                &remote.public_key.as_slice().try_into().unwrap(),
            ])
            .unwrap();
        let req_digest = Message::decode(&req.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send_answer(&req, &empty).unwrap();
        for _ in 0..20 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Send Start = 0 GET-MESSAGES from client.
        let gm = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::GetMessages {
                first_slot: 1,
                first_time: 2 * STEP,
                senders: vec![remote_id],
                start: 0,
                mark: Digest([0; 48]),
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send(req.addr, &gm).unwrap();
        // Flush client -> node once, then poll node so PORTION fills queue_depth=1 and
        // own_check hits WouldBlock in send_answer (remaining in peer.answers).
        let mut saw_pending_check = false;
        for _ in 0..30 {
            client.poll().unwrap();
            node.poll().unwrap();
            let p = node.peers.values().next().unwrap();
            if !p.answers.is_empty() {
                assert!(
                    !p.recent_checks.contains_key(&own_digest),
                    "send_answer hitting WouldBlock must NOT record CHECK digest yet"
                );
                saw_pending_check = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            saw_pending_check,
            "expected own_check to remain queued after PORTION filled queue_depth = 1"
        );

        // Now drain both sides until the portion completes; once send_answer accepts own_check,
        // recent_checks MUST record own_digest!
        let mut got_check = false;
        for _ in 0..40 {
            node.poll().unwrap();
            for f in client.poll().unwrap() {
                if f.frame == own_check {
                    got_check = true;
                }
            }
            if got_check && node.peers.values().next().unwrap().answers.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(got_check);
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&own_digest));
    }

    #[test]
    fn check_memory_clears_on_compacted_and_replace_log() {
        let owner = signer(180);
        let remote = signer(181);
        let remote_id = ValidatorId::from_public_key(&remote.public_key).unwrap();
        let dir = tempfile::tempdir().unwrap();
        // Single-member view so owner can ratify slot 1 locally while remote connects as a listener.
        let mut cfg = config(&owner);
        cfg.genesis.catalog.switches.insert("flag".into(), false);
        cfg.known_keys = vec![remote.public_key.as_slice().try_into().unwrap()];
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        let (mut client, req) = peer(&mut node, &remote);
        let req_digest = Message::decode(&req.frame, Some(&owner.public_key), &check)
            .unwrap()
            .digest()
            .unwrap();
        let empty = Message {
            chain: chain.clone(),
            sender: remote_id,
            slot: 0,
            body: MessageBody::Portion {
                request_digest: req_digest,
                count: 0,
                more: 0,
            },
        }
        .encode(Some(&remote))
        .unwrap();
        client.try_send_answer(&req, &empty).unwrap();
        for _ in 0..20 {
            client.poll().unwrap();
            node.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }

        // Part A: PruneOutcome::Compacted via mark_block_final_and_prune on a ratified slot + CHECK.
        let a = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "flag".into(),
                enabled: true,
            },
        };
        let v = Value {
            amendment_digest: a.digest().unwrap(),
            time: 2 * STEP,
        };
        node.propose(a.clone()).unwrap();
        node.operator_yes(a).unwrap();
        node.tick(2 * STEP).unwrap();
        node.deliver_binary_coin(1, 0, 0, true).unwrap();
        let check1 = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let d1 = node.engine().stored_check_digest(&check1).unwrap();
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&d1));
        let rebuilds_before = node.engine().metrics().rebuilds;
        node.mark_block_final_and_prune(2 * STEP, [(1, v)]).unwrap();
        assert_eq!(
            node.engine().metrics().rebuilds,
            rebuilds_before + 1,
            "slot prune must take the PruneOutcome::Compacted path"
        );
        assert!(
            node.peers.values().next().unwrap().recent_checks.is_empty(),
            "PruneOutcome::Compacted must clear pruned CHECKs from recent_checks"
        );

        // Part B: replace_log path directly (used on view-change / full log replacement).
        node.tick(3 * STEP).unwrap();
        let check2 = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let d2 = node.engine().stored_check_digest(&check2).unwrap();
        assert!(node
            .peers
            .values()
            .next()
            .unwrap()
            .recent_checks
            .contains_key(&d2));
        node.engine.mark_block_final(3 * STEP, []).unwrap();
        node.engine.prune_finalized().unwrap();
        node.replace_log(Vec::new()).unwrap();
        assert!(
            node.peers.values().next().unwrap().recent_checks.is_empty(),
            "replace_log must clear pruned CHECKs from recent_checks"
        );
        let _ = client;
    }

    #[test]
    fn cob20_carryover_runtime_member_live_history_and_stranger_direct_duplicate_charge() {
        let owner = signer(161);
        let member = signer(162);
        let stranger = signer(163);
        let member_id = id(&member);
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(&owner);
        cfg.transport.charges.decay_per_sec = 0;
        let mut ids = vec![id(&owner), member_id];
        ids.sort();
        cfg.view = TrustView::new(
            cfg.view.chain,
            cfg.view.owner,
            1,
            1,
            vec![EssentialSubset::new(ids, 0, 2).unwrap()],
        )
        .unwrap();
        cfg.known_keys = vec![member.public_key.as_slice().try_into().unwrap()];
        let chain = cfg.view.chain.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        // Build a large 3.50 MiB CHECK signed by `member` (65,535 pairs -> ~3.50 MiB -> 240 pts/dup).
        let pairs: Vec<(u64, Digest)> = (0..65_535u64)
            .map(|i| {
                let mut d = [0u8; 48];
                d[..8].copy_from_slice(&i.to_be_bytes());
                (1u64, Digest(d))
            })
            .collect();
        let big_check = Message {
            chain: chain.clone(),
            sender: member_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs: pairs.clone(),
            },
        }
        .encode(Some(&member))
        .unwrap();
        let resigned_big_check = Message {
            chain: chain.clone(),
            sender: member_id,
            slot: 0,
            body: MessageBody::Check {
                time: 2 * STEP,
                pairs,
            },
        }
        .encode(Some(&member))
        .unwrap();
        assert_ne!(
            resigned_big_check, big_check,
            "hedged ML-DSA-87 re-signing must produce distinct wire bytes"
        );

        // 1. View member sends big_check once (1 pt), then repeats it twice (+240 +240 = 481 pts),
        //    then disconnects before crossing 512.
        let (mut m1, m1_req) = peer(&mut node, &member);
        m1.try_send(m1_req.addr, &big_check).unwrap();
        drive_until(|| {
            m1.poll().unwrap();
            node.poll().unwrap();
            node.engine()
                .stored_messages()
                .iter()
                .any(|f| f == &big_check)
        });
        for _ in 0..2 {
            let before = node.traffic.duplicates;
            m1.try_send(m1_req.addr, &big_check).unwrap();
            drive_until(|| {
                m1.poll().unwrap();
                node.poll().unwrap();
                node.traffic.duplicates > before
            });
        }
        assert_eq!(node.traffic.charge_drops, 0);
        drop(m1);
        drive_until(|| {
            node.poll().unwrap();
            node.peers.is_empty()
        });

        // 2. Member reconnects and immediately sends a RE-SIGNED copy of the same CHECK:
        //    carried balance (~481 pts) + carried live history (+240 pts) MUST drop it on frame #1!
        let (mut m2, m2_req) = peer(&mut node, &member);
        m2.try_send(m2_req.addr, &resigned_big_check).unwrap();
        drive_until(|| {
            let _ = m2.poll();
            node.poll().unwrap();
            node.traffic.charge_drops == 1
        });
        assert!(node.peers.is_empty());
        drop(m2);

        // 3. Stranger connects on a fresh connection and sends a RE-SIGNED unsolicited duplicate
        //    of the already-stored 3.50 MiB CHECK as its VERY FIRST frame (duplicate == false,
        //    repeated_live == false), followed by exact stored duplicates: charged DuplicateBytes
        //    directly on every frame (240 pts each), dropping on the 3rd frame without any per-IP
        //    digest list!
        let (mut s1, s1_req) = peer(&mut node, &stranger);
        s1.try_send(s1_req.addr, &resigned_big_check).unwrap();
        s1.try_send(s1_req.addr, &big_check).unwrap();
        s1.try_send(s1_req.addr, &big_check).unwrap();
        drive_until(|| {
            let _ = s1.poll();
            node.poll().unwrap();
            node.traffic.charge_drops == 2
        });
        assert!(node.peers.is_empty());
        // CHECK (code 4) reuses `SlotsEngine`'s cached digest (`stored_check_digest` /
        // `take_verified_check_digest`) and is never hashed into `StoredFrameIndex` at all.
        assert_eq!(
            node.stored.len(),
            0,
            "CHECK frames must not be hashed into StoredFrameIndex::frames"
        );
        assert_eq!(
            node.stored.payload_len(),
            0,
            "CHECK frames must not be hashed a second time into StoredFrameIndex::payloads"
        );
    }

    #[test]
    fn stranger_changed_own_check_charges_duplicate_bytes_without_remembering() {
        let owner = signer(171);
        let stranger = signer(172);
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(&owner);
        cfg.transport.charges.drop_threshold = 32;
        cfg.transport.charges.decay_per_sec = 0;
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();
        node.tick(2 * STEP).unwrap();
        let own_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let mut mutated_own = own_check.clone();
        *mutated_own.last_mut().unwrap() ^= 1;
        assert_ne!(mutated_own, own_check);

        let (mut s, s_req) = peer(&mut node, &stranger);
        // Frame #1: 1 (Valid) + 16 (DuplicateBytes) = 17 <= 32, and unverified copy
        // must NOT be recorded in `recent_checks`.
        s.try_send(s_req.addr, &mutated_own).unwrap();
        drive_until(|| {
            let _ = s.poll();
            node.poll().unwrap();
            node.traffic.duplicates == 1
        });
        assert_eq!(node.traffic.charge_drops, 0);
        assert!(
            node.peers.values().next().unwrap().recent_checks.is_empty(),
            "unverified mutated own CHECK must not be remembered in recent_checks"
        );
        // Frame #2: +17 -> 34 > 32 -> drops!
        s.try_send(s_req.addr, &mutated_own).unwrap();
        drive_until(|| {
            let _ = s.poll();
            node.poll().unwrap();
            node.traffic.duplicates == 2 && node.traffic.charge_drops == 1
        });
        assert!(node.peers.is_empty());
    }

    #[test]
    fn stranger_resigned_former_member_check_charges_duplicate_bytes() {
        let owner = signer(173);
        let former = signer(174);
        let stranger = signer(175);
        let owner_id = id(&owner);
        let former_id = id(&former);
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = remote_config(&owner, &former);
        cfg.genesis.catalog.switches.insert("flag".into(), false);
        cfg.transport.charges.drop_threshold = 32;
        cfg.transport.charges.decay_per_sec = 0;
        let chain = cfg.view.chain.clone();
        let genesis = cfg.genesis.clone();
        let mut node = CobaltV2Node::create_new(dir.path(), cfg, &owner, &check).unwrap();

        // Have `former` ratify slot 1 (including its CHECK at 2 * STEP) under view 1 (`[former]`).
        let former_view = TrustView::new(
            chain.clone(),
            former_id,
            1,
            1,
            vec![EssentialSubset::new(vec![former_id], 0, 1).unwrap()],
        )
        .unwrap();
        let mut former_engine =
            SlotsEngine::new(former_view, &former, &[], genesis, &check).unwrap();
        let a = Amendment {
            chain: chain.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::RuleSwitch {
                name: "flag".into(),
                enabled: true,
            },
        };
        former_engine.propose(a.clone()).unwrap();
        former_engine.operator_yes(a).unwrap();
        former_engine.tick(2 * STEP).unwrap();
        former_engine.deliver_binary_coin(1, 0, 0, true).unwrap();
        former_engine.tick(3 * STEP).unwrap();
        assert_eq!(former_engine.lowest_unratified_slot(), 2);

        // Install view 2 at first_slot = 2 trusting ONLY `owner` (removing `former`), then
        // deliver `former`'s slot-1 frames + CHECKs so slot 1 ratifies and `former`'s 3*STEP CHECK is stored.
        let view2 = TrustView::new(
            chain.clone(),
            owner_id,
            2,
            2,
            vec![EssentialSubset::new(vec![owner_id], 0, 1).unwrap()],
        )
        .unwrap();
        node.install_view(view2).unwrap();
        let (mut f_conn, f_req) = peer(&mut node, &former);
        for frame in former_engine.stored_messages() {
            f_conn.try_send(f_req.addr, frame).unwrap();
        }
        drive_until(|| {
            let _ = f_conn.poll();
            node.poll().unwrap();
            node.engine().lowest_unratified_slot() == 2
                && node
                    .engine()
                    .stored_messages()
                    .iter()
                    .filter(|f| kind(f, node.chain.len()) == 4)
                    .count()
                    >= 2
        });
        node.disconnect_id(former_id);
        drop(f_conn);
        assert!(node.peers.is_empty());

        // Finalize and prune slot 1 (at 2 * STEP) so slot 1 is no longer active (`listens` for
        // `former` becomes false under view 2), while `former`'s 3 * STEP CHECK stays stored.
        let v1 = *node.engine().ratified().get(&1).unwrap();
        node.mark_block_final_and_prune(2 * STEP, [(1, v1)])
            .unwrap();

        let former_check = node
            .engine()
            .stored_messages()
            .iter()
            .find(|f| kind(f, node.chain.len()) == 4)
            .unwrap()
            .clone();
        let former_msg = Message::decode(&former_check, Some(&former.public_key), &check).unwrap();
        assert!(matches!(former_msg.body, MessageBody::Check { time, .. } if time == 3 * STEP));
        let resigned_former_check = former_msg.encode(Some(&former)).unwrap();
        assert_ne!(former_check, resigned_former_check);
        assert!(node.engine().stored_check_digest(&former_check).is_some());

        // Now `former` is no longer in view 2 and slot 1 is ratified/inactive, so `receive_parsed`
        // returns early at `!self.listens(msg)` without setting `last_verified_check`. A stranger
        // sending the re-signed former-member CHECK must still be charged DuplicateBytes (not 1 pt)
        // and must not populate `recent_checks`.
        let drops_before = node.traffic.charge_drops;
        let dups_before = node.traffic.duplicates;
        let (mut s, s_req) = peer(&mut node, &stranger);
        s.try_send(s_req.addr, &resigned_former_check).unwrap();
        drive_until(|| {
            let _ = s.poll();
            node.poll().unwrap();
            node.traffic.duplicates == dups_before + 1
        });
        assert_eq!(node.traffic.charge_drops, drops_before);
        assert!(
            node.peers.values().next().unwrap().recent_checks.is_empty(),
            "unverified former-member CHECK must not be remembered in recent_checks"
        );
        s.try_send(s_req.addr, &resigned_former_check).unwrap();
        drive_until(|| {
            let _ = s.poll();
            node.poll().unwrap();
            node.traffic.duplicates == dups_before + 2
                && node.traffic.charge_drops == drops_before + 1
        });
        assert!(node.peers.is_empty());
    }
}
