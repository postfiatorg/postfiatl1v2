//! COB-5 and COB-20. Authenticate the connection, then exchange original
//! signed frames. A forwarder's identity does not authenticate a vote.

mod handshake;
mod requests;
#[cfg(test)]
mod tests;

use handshake::{Handshake, Identity};
use postfiat_crypto_provider::{SignatureKeyPair, ML_DSA_87_PUBLIC_KEY_BYTES};
use requests::Requests;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const COBALT_V2_MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const PREFIX: usize = 4;
const QUANTUM: usize = 64 * 1024;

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

/// Write a body, adding its Appendix A prefix. For blocking TCP use
/// set_write_timeout before calling this helper.
pub fn write_frame(writer: &mut (impl Write + ?Sized), body: &[u8]) -> io::Result<()> {
    let n = check_len(body.len())? as u32;
    writer.write_all(&n.to_be_bytes())?;
    writer.write_all(body)
}

/// Read one body, excluding its prefix. For blocking TCP use set_read_timeout.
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
#[derive(Debug, Clone, Copy)]
pub struct PeerChargeConfig {
    pub drop_threshold: u64,
    pub decay_per_sec: u64,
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

#[derive(Debug)]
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

    pub fn charge(&mut self, event: PeerCharge, now_ms: u64) -> ChargeResult {
        let cfg = self.config;
        let elapsed = now_ms.saturating_sub(self.last_ms);
        self.last_ms = now_ms.max(self.last_ms);
        self.score = self
            .score
            .saturating_sub(u128::from(elapsed) * u128::from(cfg.decay_per_sec));
        let points = match event {
            PeerCharge::Valid => cfg.valid,
            PeerCharge::Duplicate => cfg.duplicate,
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
        if self.score > u128::from(cfg.drop_threshold) * 1000 {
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
    pub charges: PeerChargeConfig,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            max_strangers: 32,
            max_handshakes: 64,
            handshake_timeout: Duration::from_secs(10),
            queue_depth: 64,
            max_queued_bytes: COBALT_V2_MAX_FRAME_BYTES + PREFIX,
            timeout: Duration::from_secs(10),
            charges: PeerChargeConfig::default(),
        }
    }
}

/// Appendix A bytes. The network crate has no dependency on agreement.
pub type ValidatorId = [u8; 32];
pub type PublicKey = [u8; ML_DSA_87_PUBLIC_KEY_BYTES];

#[derive(Debug)]
pub struct ReceivedFrame {
    pub addr: SocketAddr,
    pub peer_id: ValidatorId,
    pub peer_key: Arc<PublicKey>,
    pub frame: Vec<u8>,
    pub requested: bool,
    connection: Arc<()>,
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

struct Peer {
    stream: TcpStream,
    id: ValidatorId,
    key: Arc<PublicKey>,
    connection: Arc<()>,
    charges: PeerChargeTracker,
    requests: Requests,
    incoming: Vec<u8>,
    target: usize,
    last_read: Instant,
    outgoing: VecDeque<Vec<u8>>,
    queued_bytes: usize,
    written: usize,
    last_write: Option<Instant>,
}

impl Peer {
    fn write_once(&mut self, now: Instant, local: &Identity<'_>) -> io::Result<()> {
        if let Some(frame) = self.outgoing.front() {
            let end = frame.len().min(self.written + QUANTUM);
            let n = write_some(&mut self.stream, &frame[self.written..end])?;
            if n > 0 {
                self.written += n;
                self.last_write = Some(now);
                // An ongoing write keeps an idle connection alive, but
                // cannot hide a stalled partial frame in the other direction.
                if self.incoming.is_empty() {
                    self.last_read = now;
                }
            }
            if self.written == frame.len() {
                self.requests.sent(frame, local, self.id);
                self.queued_bytes -= frame.len();
                self.outgoing.pop_front();
                self.written = 0;
                self.last_write = self.outgoing.front().map(|_| now);
            }
        }
        Ok(())
    }

    fn read_once(
        &mut self,
        now: Instant,
        ms: u64,
        buf: &mut [u8; QUANTUM],
    ) -> io::Result<Option<Vec<u8>>> {
        let count = (self.target - self.incoming.len()).min(QUANTUM);
        let n = read_some(&mut self.stream, &mut buf[..count])?;
        if n == 0 {
            return Ok(None);
        }
        self.last_read = now;
        // Do not allocate for an advertised length until bytes arrive.
        if self.incoming.capacity() >= COBALT_V2_MAX_FRAME_BYTES / 2
            && self.incoming.len() + n > self.incoming.capacity()
        {
            self.incoming
                .reserve_exact(self.target - self.incoming.len());
        }
        self.incoming.extend_from_slice(&buf[..n]);
        if self.incoming.len() < self.target {
            return Ok(None);
        }
        if self.target == PREFIX {
            match body_len(&self.incoming) {
                Ok(len) => self.target += len,
                Err(e) => {
                    let cost = if self.incoming == [0; PREFIX] {
                        PeerCharge::Malformed
                    } else {
                        PeerCharge::Oversized
                    };
                    self.charges.charge(cost, ms);
                    return Err(e);
                }
            }
            return Ok(None);
        }
        self.target = PREFIX;
        Ok(Some(std::mem::take(&mut self.incoming)))
    }
}

struct Dial {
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
    dials: BTreeMap<SocketAddr, Dial>,
    pending: BTreeMap<SocketAddr, Handshake>,
    peers: BTreeMap<SocketAddr, Peer>,
    config: TransportConfig,
    start: Instant,
    scratch: Box<[u8; QUANTUM]>,
    charge_drops: u64,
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
            || config.max_queued_bytes <= PREFIX
            || config.timeout.is_zero()
            || config.handshake_timeout.is_zero()
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        let local = Identity::new(chain.into(), signer)?;
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            local,
            view_members: view_members.into_iter().map(Into::into).collect(),
            config,
            dials: BTreeMap::new(),
            pending: BTreeMap::new(),
            peers: BTreeMap::new(),
            start: Instant::now(),
            scratch: Box::new([0; QUANTUM]),
            charge_drops: 0,
        })
    }

    pub fn set_view_members(&mut self, members: BTreeSet<impl Into<ValidatorId>>) {
        self.view_members = members.into_iter().map(Into::into).collect();
        let mut remaining = self.config.max_strangers;
        self.peers.retain(|_, p| {
            if self.view_members.contains(&p.id) {
                return true;
            }
            if remaining == 0 {
                return false;
            }
            remaining -= 1;
            true
        });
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

    /// std has no nonblocking TCP dial. Keep bounded timeout workers off
    /// the poll thread and only join finished dials. Cancellation never waits.
    pub fn connect(&mut self, addr: SocketAddr) -> io::Result<SocketAddr> {
        if self.dials.len() + self.pending.values().filter(|p| p.client).count()
            >= self.config.max_handshakes
            || self.dials.contains_key(&addr)
            || self.pending.contains_key(&addr)
            || self.peers.contains_key(&addr)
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
        self.peers.remove(&addr);
    }

    fn accept(&mut self, now: Instant) -> io::Result<()> {
        for _ in 0..16 {
            match self.listener.accept() {
                Ok((stream, addr)) => {
                    if self.pending.contains_key(&addr) || self.peers.contains_key(&addr) {
                        continue;
                    }
                    let Ok(h) = Handshake::new(stream, now, false, &self.local) else {
                        continue;
                    };
                    // Prefer an arriving peer over the oldest silent socket.
                    // Outbound connections never compete with this pool.
                    let inbound = self.pending.iter().filter(|(_, h)| !h.client);
                    if inbound.clone().count() >= self.config.max_handshakes {
                        if let Some((&idle, _)) =
                            inbound.min_by_key(|(_, h)| (!h.silent(), h.start))
                        {
                            self.pending.remove(&idle);
                        }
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

    fn authenticate(&mut self, now: Instant) {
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
                if let Ok(h) = Handshake::new(stream, dial.start, true, &self.local) {
                    self.pending.insert(addr, h);
                }
            }
        }
        let mut ready = Vec::new();
        self.pending.retain(|&addr, h| {
            if now.duration_since(h.start) >= self.config.handshake_timeout {
                return false;
            }
            match h.advance(&self.local) {
                Ok(Some((id, key))) => ready.push((addr, id, key)),
                Ok(None) => {}
                Err(_) => return false,
            }
            true
        });
        for (addr, id, key) in ready {
            let h = self.pending.remove(&addr).unwrap();
            if self.peers.values().any(|p| p.id == id)
                || (!self.view_members.contains(&id)
                    && self
                        .peers
                        .values()
                        .filter(|p| !self.view_members.contains(&p.id))
                        .count()
                        >= self.config.max_strangers)
            {
                continue;
            }
            self.peers.insert(
                addr,
                Peer {
                    stream: h.stream,
                    id,
                    key,
                    connection: Arc::new(()),
                    charges: PeerChargeTracker::new(self.config.charges),
                    requests: Requests::default(),
                    incoming: Vec::new(),
                    target: PREFIX,
                    last_read: now,
                    outgoing: VecDeque::new(),
                    queued_bytes: 0,
                    written: 0,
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
        self.enqueue(request.addr, frame, Some(&request.connection))
    }

    fn enqueue(
        &mut self,
        addr: SocketAddr,
        frame: &[u8],
        answer: Option<&Arc<()>>,
    ) -> io::Result<()> {
        let prefix = frame.get(..PREFIX).ok_or(ErrorKind::UnexpectedEof)?;
        if body_len(prefix)? != frame.len() - PREFIX {
            return Err(ErrorKind::InvalidData.into());
        }
        let peer = self.peers.get_mut(&addr).ok_or(ErrorKind::NotConnected)?;
        if answer.is_some_and(|n| !Arc::ptr_eq(n, &peer.connection)) {
            return Err(ErrorKind::NotConnected.into());
        }
        if peer.outgoing.len() >= self.config.queue_depth
            || frame.len() > self.config.max_queued_bytes - peer.queued_bytes
        {
            return Err(ErrorKind::WouldBlock.into());
        }
        if answer.is_some()
            && peer.charges.charge(
                PeerCharge::AnswerBytes(frame.len()),
                self.start.elapsed().as_millis() as u64,
            ) == ChargeResult::ShouldDrop
        {
            self.peers.remove(&addr);
            self.charge_drops += 1;
            return Err(ErrorKind::ConnectionAborted.into());
        }
        peer.queued_bytes += frame.len();
        peer.outgoing.push_back(frame.to_vec());
        peer.last_write.get_or_insert_with(Instant::now);
        Ok(())
    }

    pub fn charge_drops(&self) -> u64 {
        self.charge_drops
    }

    /// Apply the node's classification. Requested duplicates are free.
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
        let event = match event {
            PeerCharge::Valid => PeerCharge::Requested, // already metered at delivery
            PeerCharge::Duplicate if received.requested => PeerCharge::Requested,
            other => other,
        };
        let result = peer
            .charges
            .charge(event, self.start.elapsed().as_millis() as u64);
        if result == ChargeResult::ShouldDrop {
            self.peers.remove(&received.addr);
            self.charge_drops += 1;
        }
        Ok(result)
    }

    pub fn poll(&mut self) -> io::Result<Vec<ReceivedFrame>> {
        self.poll_at(Instant::now())
    }

    fn poll_at(&mut self, now: Instant) -> io::Result<Vec<ReceivedFrame>> {
        self.accept(now)?;
        self.authenticate(now);
        let ms = now.duration_since(self.start).as_millis() as u64;
        let mut received = Vec::new();
        self.peers.retain(|&addr, p| {
            if now.duration_since(p.last_read) >= self.config.timeout
                || p.last_write
                    .is_some_and(|t| now.duration_since(t) >= self.config.timeout)
                || p.write_once(now, &self.local).is_err()
            {
                return false;
            }
            match p.read_once(now, ms, &mut self.scratch) {
                Ok(Some(frame)) => {
                    let requested = p.requests.consume(&frame, &self.local, p.id);
                    let charge = if requested {
                        PeerCharge::Requested
                    } else {
                        PeerCharge::Valid
                    };
                    if p.charges.charge(charge, ms) == ChargeResult::ShouldDrop {
                        self.charge_drops += 1;
                        return false;
                    }
                    received.push(ReceivedFrame {
                        addr,
                        peer_id: p.id,
                        peer_key: p.key.clone(),
                        frame,
                        requested,
                        connection: p.connection.clone(),
                    });
                }
                Ok(None) => {}
                Err(_) => return false,
            }
            true
        });
        Ok(received)
    }
}
