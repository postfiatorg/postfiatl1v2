//! Single-writer Cobalt v2 validator. Drive TCP with `poll`; clock, finality,
//! operator decisions and coins are explicit inputs. Drop and reopen on a
//! persistence error, including an ambiguous error after rename.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use postfiat_consensus_cobalt::v2::{
    binary::CoinDecision,
    slots::{GenesisConfig, Outbound, SlotsEngine, StoredState, ValueCoins, CHECK_INTERVAL_MS},
    value::ValueCoinDecision,
    wire::{
        Amendment, CheckCoinKey, Digest, DontHaveRequest, Error, Message, MessageBody, PublicKey,
        SignedTrustView, TrustView, ValidatorId, Value,
    },
};
use postfiat_crypto_provider::{sha3_256_bytes, SignatureKeyPair, ML_DSA_87_SIGNATURE_BYTES};
use postfiat_network::cobalt_v2::{
    ChargeResult, CobaltV2Transport, PeerCharge, ReceivedFrame, TransportConfig,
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

pub struct NodeConfig {
    pub bind: SocketAddr,
    pub transport: TransportConfig,
    pub sync_interval: Duration,
    pub view: TrustView,
    pub genesis: GenesisConfig,
    pub known_keys: Vec<PublicKey>,
}

impl NodeConfig {
    pub fn new(bind: SocketAddr, view: TrustView, genesis: GenesisConfig) -> Self {
        Self {
            bind,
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
}

pub type CommitHook<'a> = Box<dyn FnMut(&CobaltV2Snapshot, &[Outbound]) + 'a>;

struct Peer {
    id: ValidatorId,
    // Retry a blocked GET-MESSAGES (initial or continuation) before
    // any periodic request can start a fresh exchange.
    resume: Option<Vec<u8>>,
    // Keep the authenticated request with each reply until it is queued.
    answers: VecDeque<(ReceivedFrame, VecDeque<Outbound>)>,
}

pub struct CobaltV2Node<'a> {
    engine: SlotsEngine<'a>,
    store: CobaltV2DiskStore,
    transport: CobaltV2Transport<'a>,
    peers: BTreeMap<SocketAddr, Peer>,
    signer: &'a SignatureKeyPair,
    key_count: usize,
    check: CheckCoinKey<'a>,
    chain: Vec<u8>,
    first_time: u64,
    interval: Duration,
    last_sync: Instant,
    halted: bool,
    // Only frames already authenticated and stored are safe to skip.
    stored: BTreeSet<[u8; 32]>,
    missing_keys: BTreeSet<ValidatorId>,
    missing_texts: BTreeMap<Digest, Vec<u8>>,
    traffic: Traffic,
    /// Called synchronously after directory fsync, before any batch dispatch.
    pub after_commit_before_send: Option<CommitHook<'a>>,
}

impl<'a> CobaltV2Node<'a> {
    pub fn open(
        data_dir: impl Into<PathBuf>,
        config: NodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
    ) -> io::Result<Self> {
        if config.sync_interval.is_zero() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let data_dir = data_dir.into();
        // The store creates its persistent lock file on first open. It
        // survives snapshot loss, including after a clean shutdown.
        let existing = data_dir.join("cobalt-v2.lock").try_exists()?;
        let store = CobaltV2DiskStore::open(data_dir)?;
        let chain = config.view.chain.encode();
        let first_time = config.genesis.first_time;
        let (engine, sends) = if let Some(snapshot) = store.load_existing()? {
            let state = decode_snapshot(snapshot, check).map_err(invalid)?;
            if state
                .views
                .first()
                .is_none_or(|v| v.chain != config.view.chain || v.owner != config.view.owner)
            {
                return Err(invalid(Error::InvalidView));
            }
            SlotsEngine::from_stored_state(
                config.genesis,
                signer,
                &config.known_keys,
                &state,
                check,
            )
            .map_err(invalid)?
        } else if existing {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "missing Cobalt v2 snapshot for existing validator",
            ));
        } else {
            (
                SlotsEngine::new(
                    config.view,
                    signer,
                    &config.known_keys,
                    config.genesis,
                    check,
                )
                .map_err(invalid)?,
                Vec::new(),
            )
        };
        let transport = CobaltV2Transport::bind(
            config.bind,
            config.transport,
            chain.clone(),
            signer,
            engine.view_for_slot(u64::MAX).trusted_list(),
        )?;
        let mut node = Self {
            engine,
            store,
            check,
            chain,
            first_time,
            transport,
            peers: BTreeMap::new(),
            signer,
            key_count: 0,
            interval: config.sync_interval,
            last_sync: Instant::now(),
            halted: false,
            stored: BTreeSet::new(),
            missing_keys: BTreeSet::new(),
            missing_texts: BTreeMap::new(),
            traffic: Traffic::default(),
            after_commit_before_send: None,
        };
        // Recovered broadcasts are now in the log served on connection.
        // Directed fetches also need to survive until peers are attached.
        node.commit(sends, 0, None)?;
        Ok(node)
    }

    pub fn engine(&self) -> &SlotsEngine<'a> {
        &self.engine
    }
    pub fn traffic(&self) -> &Traffic {
        &self.traffic
    }
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.transport.local_addr()
    }
    pub fn peers(&self) -> impl Iterator<Item = (SocketAddr, Option<ValidatorId>)> + '_ {
        self.peers.iter().map(|(&addr, p)| (addr, Some(p.id)))
    }

    fn running(&self) -> io::Result<()> {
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
        let start = self.engine.stored_messages().len();
        let sends = apply(&mut self.engine).map_err(invalid)?;
        self.commit(sends, start, None)
    }

    fn commit(
        &mut self,
        sends: Vec<Outbound>,
        start: usize,
        source: Option<SocketAddr>,
    ) -> io::Result<()> {
        self.halted = true;
        let snapshot = encode_snapshot(self.engine.stored_state()).map_err(invalid)?;
        self.store.commit(&snapshot)?;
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
        self.stored
            .extend(snapshot.frames[start..].iter().map(|b| sha3_256_bytes(b)));
        self.missing_texts
            .retain(|d, _| self.engine.amendment(*d).is_none());
        for send in sends {
            self.dispatch(send, source)?;
        }
        Ok(())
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
        self.change(|e| e.tick(now_ms))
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
    pub fn install_view(&mut self, view: TrustView) -> io::Result<()> {
        self.running()?;
        let members = view.trusted_list();
        let sends = self.engine.install_view(view).map_err(invalid)?;
        self.transport.set_view_members(members);
        self.retain_connected();
        self.replace_log(sends)
    }
    pub fn mark_block_final(
        &mut self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> io::Result<()> {
        self.change(|e| {
            e.mark_block_final(z, listed)?;
            Ok(Vec::new())
        })
    }
    pub fn prune_finalized(&mut self) -> io::Result<()> {
        self.running()?;
        self.engine.prune_finalized().map_err(invalid)?;
        self.replace_log(Vec::new())
    }

    fn replace_log(&mut self, sends: Vec<Outbound>) -> io::Result<()> {
        self.stored.clear();
        // Already promised portions must finish even across pruning or
        // view changes. Their signed frames are owned by the answer queue.
        self.commit(sends, 0, None)
    }

    pub fn connect(&mut self, addr: SocketAddr, id: Option<ValidatorId>) -> io::Result<()> {
        self.running()?;
        if let Some(id) = id {
            self.transport.connect_expected(addr, id)?;
        } else {
            self.transport.connect(addr)?;
        }
        Ok(())
    }

    fn retain_connected(&mut self) {
        let before = self.peers.len();
        self.peers
            .retain(|&addr, peer| self.transport.peer_id(addr) == Some(peer.id.0));
        self.traffic.disconnects += (before - self.peers.len()) as u64;
    }

    fn sync(&mut self, peers: &[SocketAddr]) -> io::Result<()> {
        if peers.is_empty() {
            return Ok(());
        }
        // Every newly authenticated socket needs its own requests, even
        // when another peer already owes us a key for the same view.
        for id in self.engine.missing_view_keys() {
            if self.missing_keys.len() >= 256 {
                break;
            }
            self.missing_keys.insert(id);
        }
        for &id in &self.missing_keys {
            let get = self.engine.get_key_request(id).map_err(invalid)?;
            for &addr in peers {
                enqueue(
                    &mut self.transport,
                    &mut self.traffic,
                    addr,
                    &get,
                    self.chain.len(),
                )?;
            }
        }
        // The engine omits forwarded senders until their keys arrive.
        let frame = self.engine.get_messages_request().map_err(invalid)?;
        for &addr in peers {
            if self.peers[&addr].resume.is_some() || self.transport.has_open_portion(addr) {
                continue;
            }
            if !self.queue(addr, &frame)? {
                // A small queue may already be full of GET-KEY requests.
                self.peers.get_mut(&addr).unwrap().resume = Some(frame.clone());
            }
            for frame in self.missing_texts.values() {
                if !enqueue(
                    &mut self.transport,
                    &mut self.traffic,
                    addr,
                    frame,
                    self.chain.len(),
                )? {
                    break;
                }
            }
        }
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
        for &addr in self.peers.keys() {
            enqueue(
                &mut self.transport,
                &mut self.traffic,
                addr,
                frame,
                self.chain.len(),
            )?;
        }
        Ok(())
    }

    // Agreement broadcasts are also recoverable through GET-MESSAGES. A
    // forwarded vote's signer need not be the TCP neighbor that relayed it.
    fn dispatch(&mut self, send: Outbound, source: Option<SocketAddr>) -> io::Result<()> {
        let Some(id) = send.recipient else {
            return self.broadcast(&send.frame);
        };
        // Directed output from the state machine (outside sync replies)
        // is GET-AMENDMENT. Retain the signed request until the text arrives.
        let owner = self.engine.view_for_slot(1).owner;
        let key = self.engine.known_keys()[&owner].as_slice();
        let MessageBody::GetAmendment(digest) = Message::decode(&send.frame, Some(key), self.check)
            .map_err(invalid)?
            .body
        else {
            return Err(invalid(Error::InconsistentLog));
        };
        if self
            .missing_texts
            .insert(digest, send.frame.clone())
            .is_some()
        {
            return Ok(());
        }
        let direct = self
            .peers
            .iter()
            .find_map(|(&addr, p)| (p.id == id).then_some(addr));
        if let Some(addr) = direct.or(source) {
            self.queue(addr, &send.frame)?;
        } else {
            self.broadcast(&send.frame)?;
        }
        Ok(())
    }

    /// Service all live connections once. Retries use monotonic time,
    /// independent of a fast, stopped or rewound CHECK clock.
    pub fn poll(&mut self) -> io::Result<()> {
        self.running()?;
        let incoming = self.transport.poll_for(&self.engine)?;
        self.retain_connected();
        let mut new = Vec::new();
        for addr in self.transport.peers() {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.peers.entry(addr) {
                entry.insert(Peer {
                    id: ValidatorId(self.transport.peer_id(addr).unwrap()),
                    resume: None,
                    answers: VecDeque::new(),
                });
                new.push(addr);
            }
        }
        // The dialer's first protected frame confirms the listener's session.
        self.sync(&new)?;
        for received in incoming {
            if self.peers.contains_key(&received.addr) {
                if let Some(next) = &received.next_request {
                    let frame = next.encode(Some(self.signer)).map_err(invalid)?;
                    if !self.queue(received.addr, &frame)? {
                        self.peers.get_mut(&received.addr).unwrap().resume = Some(frame);
                    }
                }
                self.receive(received)?;
            }
        }
        self.retain_connected();
        for (&addr, peer) in &mut self.peers {
            if let Some(frame) = &peer.resume {
                if enqueue(
                    &mut self.transport,
                    &mut self.traffic,
                    addr,
                    frame,
                    self.chain.len(),
                )? {
                    peer.resume = None;
                }
            }
            // Admit the header and its entire ordered answer as space allows.
            // On WouldBlock leave the first unsent frame at the front.
            while let Some((request, page)) = peer.answers.front_mut() {
                if !send_answer(
                    &mut self.transport,
                    &mut self.traffic,
                    request,
                    &page.front().unwrap().frame,
                    self.chain.len(),
                )? {
                    break;
                }
                page.pop_front();
                if page.is_empty() {
                    peer.answers.pop_front();
                }
            }
        }
        self.retain_connected();
        if self.last_sync.elapsed() >= self.interval {
            self.last_sync = Instant::now();
            let retry: Vec<_> = self
                .peers
                .keys()
                .copied()
                .filter(|a| !new.contains(a))
                .collect();
            self.sync(&retry)?;
        }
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
        if self.transport.charge(received, event)? == ChargeResult::ShouldDrop {
            self.peers.remove(&received.addr);
            self.traffic.disconnects += 1;
        }
        Ok(())
    }

    // The transport already metered this frame, including the exemption
    // for requested answers. Count ignored mail without a second charge.
    fn ignored(&mut self) -> io::Result<()> {
        self.traffic.unsolicited += 1;
        Ok(())
    }

    fn request_key(&mut self, id: ValidatorId) -> io::Result<()> {
        if self.missing_keys.len() >= 256 || !self.missing_keys.insert(id) {
            return Ok(());
        }
        let frame = self.engine.get_key_request(id).map_err(invalid)?;
        self.broadcast(&frame)
    }

    fn receive(&mut self, received: ReceivedFrame) -> io::Result<()> {
        use MessageBody::*;
        let addr = received.addr;
        let frame = &received.frame;
        // The public wire decoder needs a key first. Peek only to select
        // keys, never to bind a socket to an unauthenticated sender.
        let Some(header) = frame
            .get(4..)
            .and_then(|b| b.strip_prefix(self.chain.as_slice()))
            .filter(|h| h.len() >= 41)
        else {
            return self.charge(&received, PeerCharge::Malformed);
        };
        let sender = ValidatorId(header[..32].try_into().unwrap());
        let code = header[40];
        if matches!(code, 20..=27) && sender.0 != received.peer_id {
            return self.charge(&received, PeerCharge::Malformed);
        }
        if code == 31 {
            // OpenPortion already verified and consumed the signed header.
            *self.traffic.received.entry(code).or_default() += 1;
            return Ok(());
        }
        if matches!(code, 20 | 22 | 24 | 26) {
            let pending = &self.peers[&addr].answers;
            // Keep one portion and a bounded number of single replies.
            if pending.len() >= 64
                || (code == 24
                    && pending
                        .iter()
                        .any(|(r, _)| kind(&r.frame, self.chain.len()) == 24))
            {
                return Ok(());
            }
            // Only requests may use the ephemeral handshake key. Never
            // add it to the validator directory or use it for votes.
            let answers = match self.engine.receive_authenticated_request(
                frame,
                ValidatorId(received.peer_id),
                &received.peer_key,
            ) {
                Ok(out) => out,
                Err(Error::Signature(_)) => {
                    return self.charge(&received, PeerCharge::BadSignature)
                }
                Err(_) => return self.charge(&received, PeerCharge::Malformed),
            };
            *self.traffic.received.entry(code).or_default() += 1;
            if !answers.is_empty() {
                self.peers
                    .get_mut(&addr)
                    .unwrap()
                    .answers
                    .push_back((received, answers.into()));
            }
            return Ok(());
        }
        let signed = code != 27;
        if matches!(code, 1..=13 | 23) && self.stored.contains(&sha3_256_bytes(frame)) {
            return self.charge(&received, PeerCharge::Duplicate);
        }
        let keys = self.engine.known_keys();
        let key = keys.get(&sender).map(|pk| pk.as_slice());
        let owner = if code == 21 {
            // Remove the envelope signature before reading the signed view.
            let Some(view) = header
                .get(41..header.len().saturating_sub(ML_DSA_87_SIGNATURE_BYTES))
                .and_then(|bytes| unsigned_view(bytes).ok())
            else {
                return self.charge(&received, PeerCharge::Malformed);
            };
            view.owner
        } else {
            sender
        };
        let owner_key = keys.get(&owner).map(|pk| pk.as_slice());
        let msg = match Message::decode_with_view_key(frame, key, owner_key, self.check) {
            Ok(m) => m,
            Err(Error::WrongSigner) if key.is_none() => {
                let slot = u64::from_be_bytes(header[32..40].try_into().unwrap());
                let slot = if slot == 0 {
                    self.engine.lowest_unratified_slot()
                } else {
                    slot
                };
                if !self.engine.view_for_slot(slot).trusts(sender)
                    && !self.engine.view_for_slot(u64::MAX).trusts(sender)
                {
                    return self.ignored();
                }
                return self.request_key(sender);
            }
            Err(Error::WrongSigner) if owner_key.is_none() => return self.request_key(owner),
            Err(Error::Signature(_)) if signed => {
                return self.charge(&received, PeerCharge::BadSignature)
            }
            Err(_) => return self.charge(&received, PeerCharge::Malformed),
        };
        *self.traffic.received.entry(code).or_default() += 1;
        let invalid_time = |t: u64| t < self.first_time || !t.is_multiple_of(CHECK_INTERVAL_MS);
        match &msg.body {
            Check { time, .. } | Accept { time, .. } if invalid_time(*time) => {
                return self.charge(&received, PeerCharge::Malformed)
            }
            ValueInit { value, .. } | ValueElect { value, .. } | ValueFinish { value, .. }
                if invalid_time(value.time) =>
            {
                return self.charge(&received, PeerCharge::Malformed)
            }
            ValueCont { values, .. } if values.iter().any(|v| invalid_time(v.time)) => {
                return self.charge(&received, PeerCharge::Malformed)
            }
            Key(pk) => {
                let id = ValidatorId::from_public_key(pk.as_ref()).map_err(invalid)?;
                if keys.contains_key(&id) {
                    return self.charge(&received, PeerCharge::Duplicate);
                }
                if !self.missing_keys.contains(&id) {
                    return self.ignored();
                }
            }
            Amendment(a)
                if !self
                    .missing_texts
                    .contains_key(&a.digest().map_err(invalid)?) =>
            {
                return self.ignored()
            }
            DontHave(request) => {
                let expected = match request {
                    DontHaveRequest::GetKey(id) => self.missing_keys.contains(id),
                    DontHaveRequest::GetAmendment(d) => self.missing_texts.contains_key(d),
                    DontHaveRequest::GetMessages { .. } => true,
                    DontHaveRequest::GetView(_) => false,
                };
                if !expected {
                    return self.ignored();
                }
            }
            View(v)
                if self
                    .engine
                    .signed_views()
                    .get(&v.view().owner)
                    .is_some_and(|old| old.view().number >= v.view().number) =>
            {
                return self.charge(&received, PeerCharge::Duplicate)
            }
            _ => {}
        }
        let start = self.engine.stored_messages().len();
        let out = match self.engine.receive(frame) {
            Ok(out) => out,
            Err(Error::WrongAmendment | Error::ConflictingInput | Error::ConflictingProposal) => {
                return self.ignored()
            }
            Err(Error::Signature(_)) => return self.charge(&received, PeerCharge::BadSignature),
            Err(_) => return self.charge(&received, PeerCharge::Malformed),
        };
        match msg.body {
            DontHave(_) => Ok(()),
            Key(pk) => {
                let id = ValidatorId::from_public_key(pk.as_ref()).map_err(invalid)?;
                if !self.engine.known_keys().contains_key(&id) {
                    return self.ignored();
                }
                self.missing_keys.remove(&id);
                self.commit(out, start, Some(addr))
            }
            View(_) => self.commit(out, start, Some(addr)),
            _ if start == self.engine.stored_messages().len() && out.is_empty() => self.ignored(),
            _ => self.commit(out, start, Some(addr)),
        }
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
    Propose(Vec<u8>),
    OperatorYes(Vec<u8>),
    OperatorWithdrawYes(Vec<u8>),
    Tick(u64),
    BinaryCoin(u64, u32, u32, bool),
    ValueCoin(u64, u32, Vec<u8>),
    InstallView(Vec<u8>),
    /// Final Z and each listed (slot, amendment digest, time).
    MarkBlockFinal(u64, Vec<(u64, Vec<u8>, u64)>),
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
            Propose(bytes) => {
                self.propose(Amendment::decode(&bytes, self.check).map_err(invalid)?)?
            }
            OperatorYes(bytes) => {
                self.operator_yes(Amendment::decode(&bytes, self.check).map_err(invalid)?)?
            }
            OperatorWithdrawYes(bytes) => self.operator_withdraw_yes(control_digest(bytes)?)?,
            Tick(now) => self.tick(now)?,
            BinaryCoin(k, q, r, bit) => self.deliver_binary_coin(k, q, r, bit)?,
            ValueCoin(k, r, coin) => {
                self.deliver_value_coin(k, r, coin.try_into().map_err(|_| invalid(Error::Length))?)?
            }
            InstallView(bytes) => self.install_view(TrustView::decode(&bytes).map_err(invalid)?)?,
            MarkBlockFinal(z, entries) => {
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
                self.mark_block_final(z, listed)?;
            }
            PruneFinalized => self.prune_finalized()?,
            Status(z) => return self.status(z),
        }
        self.status(self.engine.last_check_t().unwrap_or(0))
    }

    pub fn status(&self, through: u64) -> io::Result<Status> {
        self.running()?;
        let e = &self.engine;
        let state = e.slot_state();
        let open = e.lowest_unratified_slot();
        Ok(Status {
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
                    .map(|(id, pk)| (id.0, pk.to_vec()))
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
            traffic: self.traffic.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_consensus_cobalt::v2::slots::{RuleCatalog, CHECK_INTERVAL_MS as STEP};
    use postfiat_consensus_cobalt::v2::wire::{AmendmentBody, Chain, CoinKey, EssentialSubset};
    use postfiat_crypto_provider::{signature, SignatureScheme::MlDsa87};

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
                initial_validators: BTreeMap::from([(
                    id,
                    Box::new(signer(3).public_key.as_slice().try_into().unwrap()),
                )]),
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
        let open = || CobaltV2Node::open(dir.path(), config(&owner), &owner, &check);
        let mut node = open().unwrap();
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
        let mut node = CobaltV2Node::open(dir.path(), cfg, &owner, &check).unwrap();
        // Leave the first peer's GET-KEY unanswered across the next dial.
        for remote in [signer(2), signer(3)] {
            let (mut client, first) = peer(&mut node, &remote);
            let second = next_request(&mut node, &mut client);
            let decode = |request: ReceivedFrame| {
                Message::decode(&request.frame, Some(&owner.public_key), &check)
                    .unwrap()
                    .body
            };
            assert_eq!(decode(first), MessageBody::GetKey(missing));
            assert!(
                matches!(decode(second), MessageBody::GetMessages { senders, .. } if senders.is_empty())
            );
        }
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
        let mut node = CobaltV2Node::open(dir.path(), cfg, &owner, &check).unwrap();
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
        let mut node = CobaltV2Node::open(dir.path(), cfg, &owner, &check).unwrap();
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
        let mut node = CobaltV2Node::open(dir.path(), cfg, &owner, &check).unwrap();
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
        let mut node = CobaltV2Node::open(dir.path(), config(&owner), &owner, &check).unwrap();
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
        let mut node = CobaltV2Node::open(dir.path(), config(&owner), &owner, &check).unwrap();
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
        let mut node = CobaltV2Node::open(dir.path(), make_cfg(), &owner, &check).unwrap();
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

        let node = CobaltV2Node::open(dir.path(), make_cfg(), &owner, &check).unwrap();
        assert_eq!(node.engine().stored_state(), state);
    }

    #[test]
    fn control_persists_withdrawal_and_checks_digests_before_finality() {
        let owner = signer(1);
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let mut cfg = config(&owner);
            cfg.genesis.catalog.switches.insert("fee".into(), false);
            CobaltV2Node::open(dir.path(), cfg, &owner, &check).unwrap()
        };
        let mut node = open();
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
                3 * STEP,
                vec![entry.clone(), (2, vec![0; 49], 3 * STEP)]
            ))
            .is_err());
        assert_eq!(node.engine().stored_state().final_block_z, None);
        node.control(Control::MarkBlockFinal(3 * STEP, vec![entry]))
            .unwrap();
        drop(node);

        let node = open();
        let state = node.engine().stored_state();
        assert!(state.operator_yeses.is_empty());
        assert!(!node.engine().supports(&a));
        assert_eq!(state.final_block_z, Some(3 * STEP));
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

    #[test]
    fn immediate_and_periodic_sync_on_both_ends_without_clock_ticks() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (signer(1), signer(2));
        let mut left = CobaltV2Node::open(dir.path().join("a"), config(&a), &a, &check).unwrap();
        let mut right = CobaltV2Node::open(dir.path().join("b"), config(&b), &b, &check).unwrap();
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
    fn bad_chain_time_and_unsolicited_text_are_rejected_without_changing_disk() {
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
        let mut node = CobaltV2Node::open(dir.path(), cfg, &owner, &check).unwrap();
        let (mut socket, request) = peer(&mut node, &remote);
        let old = node.store.load().unwrap();
        let mut wrong = chain.clone();
        wrong.protocol_version += 1;
        for (domain, body) in [
            (
                wrong,
                MessageBody::Check {
                    time: 2 * STEP,
                    pairs: vec![],
                },
            ),
            (
                chain.clone(),
                MessageBody::Check {
                    time: STEP,
                    pairs: vec![],
                },
            ),
            (
                chain.clone(),
                MessageBody::Amendment(Amendment {
                    chain,
                    slot: 1,
                    previous: Digest([7; 48]),
                    body: AmendmentBody::RuleSwitch {
                        name: "unrequested".into(),
                        enabled: true,
                    },
                }),
            ),
        ] {
            socket
                .try_send(
                    request.addr,
                    &Message {
                        chain: domain,
                        sender,
                        slot: 0,
                        body,
                    }
                    .encode(Some(&remote))
                    .unwrap(),
                )
                .unwrap();
        }
        let end = Instant::now() + Duration::from_secs(3);
        // The transport closes on a reply without a matching GET-AMENDMENT.
        while node.traffic.disconnects == 0 {
            socket.poll().unwrap();
            node.poll().unwrap();
            assert!(Instant::now() < end);
        }
        assert_eq!(node.traffic.malformed, 2);
        assert_eq!(node.store.load().unwrap(), old);
    }
}
