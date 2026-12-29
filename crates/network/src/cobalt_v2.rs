//! COB-5 and COB-20 byte transport. The node authenticates and classifies
//! frames. Peer addresses identify connections, never Cobalt signers.

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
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
    UnsolicitedRequest,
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
    pub unsolicited_request: u64,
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
            unsolicited_request: 32,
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
            PeerCharge::UnsolicitedRequest => cfg.unsolicited_request,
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
    pub max_peers: usize,
    pub queue_depth: usize,
    pub max_queued_bytes: usize,
    pub timeout: Duration,
    pub charges: PeerChargeConfig,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            max_peers: 32,
            queue_depth: 64,
            max_queued_bytes: COBALT_V2_MAX_FRAME_BYTES + PREFIX,
            timeout: Duration::from_secs(10),
            charges: PeerChargeConfig::default(),
        }
    }
}

struct Peer {
    stream: TcpStream,
    charges: PeerChargeTracker,
    incoming: Vec<u8>,
    target: usize,
    read_started: Option<Instant>,
    outgoing: VecDeque<Vec<u8>>,
    queued_bytes: usize,
    written: usize,
    write_started: Option<Instant>,
}

impl Peer {
    fn write_once(&mut self, now: Instant) -> io::Result<()> {
        if let Some(frame) = self.outgoing.front() {
            let end = frame.len().min(self.written + QUANTUM);
            match self.stream.write(&frame[self.written..end]) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => self.written += n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e),
            }
            if self.written == frame.len() {
                self.queued_bytes -= frame.len();
                self.outgoing.pop_front();
                self.written = 0;
                self.write_started = self.outgoing.front().map(|_| now);
            }
        }
        Ok(())
    }

    // Buffer only bytes actually received. A large advertised length cannot
    // reserve a large buffer on an idle connection.
    fn read_once(
        &mut self,
        now: Instant,
        ms: u64,
        buf: &mut [u8; QUANTUM],
    ) -> io::Result<Option<Vec<u8>>> {
        let count = (self.target - self.incoming.len()).min(QUANTUM);
        let n = match self.stream.read(&mut buf[..count]) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return Ok(None)
            }
            Err(e) => return Err(e),
        };
        self.read_started.get_or_insert(now);
        // Geometric Vec growth at the 64 MiB boundary would otherwise
        // double capacity just to hold the four prefix bytes.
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
                    // The stream cannot be resynchronized without reading an
                    // unbounded body. Close even below the points threshold.
                    return Err(e);
                }
            }
            return Ok(None);
        }
        self.target = PREFIX;
        self.read_started = None;
        Ok(Some(std::mem::take(&mut self.incoming)))
    }
}

/// Cooperative, nonblocking dispatch. Each poll accepts a bounded number of
/// connections and services every peer once in each direction. No background
/// threads or unbounded channel. Send and poll use full length-prefixed wire
/// frames so a stored signature can be forwarded verbatim.
pub struct CobaltV2Transport {
    listener: TcpListener,
    peers: BTreeMap<SocketAddr, Peer>,
    config: TransportConfig,
    start: Instant,
    scratch: Box<[u8; QUANTUM]>,
    charge_drops: u64,
}

impl CobaltV2Transport {
    pub fn bind(addr: SocketAddr, config: TransportConfig) -> io::Result<Self> {
        if config.max_peers == 0
            || config.queue_depth == 0
            || config.max_queued_bytes <= PREFIX
            || config.timeout.is_zero()
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            config,
            peers: BTreeMap::new(),
            start: Instant::now(),
            scratch: Box::new([0; QUANTUM]),
            charge_drops: 0,
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn peers(&self) -> impl Iterator<Item = SocketAddr> + '_ {
        self.peers.keys().copied()
    }

    /// Connect during setup. Live dispatch can also attach a stream connected
    /// by a separate dialer without waiting on the handshake.
    pub fn connect(&mut self, addr: SocketAddr) -> io::Result<SocketAddr> {
        self.attach(TcpStream::connect_timeout(&addr, self.config.timeout)?)
    }

    pub fn attach(&mut self, stream: TcpStream) -> io::Result<SocketAddr> {
        let addr = stream.peer_addr()?;
        if self.peers.len() >= self.config.max_peers || self.peers.contains_key(&addr) {
            return Err(ErrorKind::WouldBlock.into());
        }
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
        self.peers.insert(
            addr,
            Peer {
                stream,
                charges: PeerChargeTracker::new(self.config.charges),
                incoming: Vec::new(),
                target: PREFIX,
                read_started: None,
                outgoing: VecDeque::new(),
                queued_bytes: 0,
                written: 0,
                write_started: None,
            },
        );
        Ok(addr)
    }

    /// WouldBlock applies only to this peer. No bytes are queued on failure.
    pub fn try_send(&mut self, addr: SocketAddr, frame: &[u8]) -> io::Result<()> {
        let prefix = frame.get(..PREFIX).ok_or(ErrorKind::UnexpectedEof)?;
        if body_len(prefix)? != frame.len() - PREFIX {
            return Err(ErrorKind::InvalidData.into());
        }
        let peer = self.peers.get_mut(&addr).ok_or(ErrorKind::NotConnected)?;
        if peer.outgoing.len() >= self.config.queue_depth
            || frame.len() > self.config.max_queued_bytes - peer.queued_bytes
        {
            return Err(ErrorKind::WouldBlock.into());
        }
        peer.queued_bytes += frame.len();
        peer.outgoing.push_back(frame.to_vec());
        peer.write_started.get_or_insert_with(Instant::now);
        Ok(())
    }

    /// Disconnects caused by crossing the charge threshold, either on
    /// receipt of a complete frame or after classification by the node.
    pub fn charge_drops(&self) -> u64 {
        self.charge_drops
    }

    /// Apply an additional cost after classification by the node. Each frame
    /// has already paid the basic traffic charge before delivery.
    pub fn charge(&mut self, addr: SocketAddr, event: PeerCharge) -> io::Result<ChargeResult> {
        let peer = self.peers.get_mut(&addr).ok_or(ErrorKind::NotConnected)?;
        let result = peer
            .charges
            .charge(event, self.start.elapsed().as_millis() as u64);
        if result == ChargeResult::ShouldDrop {
            self.peers.remove(&addr);
            self.charge_drops += 1;
        }
        Ok(result)
    }

    pub fn poll(&mut self) -> io::Result<Vec<(SocketAddr, Vec<u8>)>> {
        for _ in 0..self.config.max_peers.min(16) {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    let _ = self.attach(stream);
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
        let now = Instant::now();
        let ms = now.duration_since(self.start).as_millis() as u64;
        let mut received = Vec::new();
        self.peers.retain(|&addr, peer| {
            if [peer.read_started, peer.write_started]
                .into_iter()
                .flatten()
                .any(|t| now.duration_since(t) >= self.config.timeout)
                || peer.write_once(now).is_err()
            {
                return false;
            }
            match peer.read_once(now, ms, &mut self.scratch) {
                Ok(Some(frame)) => {
                    if peer.charges.charge(PeerCharge::Valid, ms) == ChargeResult::ShouldDrop {
                        self.charge_drops += 1;
                        return false;
                    }
                    received.push((addr, frame));
                }
                Ok(None) => {}
                Err(_) => return false,
            }
            true
        });
        Ok(received)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        write_frame(&mut out, bytes).unwrap();
        out
    }

    fn server(config: TransportConfig) -> CobaltV2Transport {
        CobaltV2Transport::bind("127.0.0.1:0".parse().unwrap(), config).unwrap()
    }

    fn until(mut test: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !test() {
            assert!(Instant::now() < end, "transport did not progress");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn framing_is_exact_and_rejects_bad_lengths_before_payload() {
        let mut bytes = Cursor::new([frame(b"x"), frame(b"two")].concat());
        assert_eq!(read_frame(&mut bytes).unwrap(), b"x");
        assert_eq!(read_frame(&mut bytes).unwrap(), b"two");
        assert!(write_frame(&mut Vec::new(), &[]).is_err());
        assert_eq!(check_len(64 * 1024 * 1024).unwrap(), 64 * 1024 * 1024);
        for n in [0, (COBALT_V2_MAX_FRAME_BYTES + 1) as u32, u32::MAX] {
            let mut input = Cursor::new([n.to_be_bytes(), [1; 4]].concat());
            assert_eq!(
                read_frame(&mut input).unwrap_err().kind(),
                ErrorKind::InvalidData
            );
            assert_eq!(input.position(), 4);
        }
        for n in 0..7 {
            assert_eq!(
                read_frame(&mut &frame(b"abc")[..n]).unwrap_err().kind(),
                ErrorKind::UnexpectedEof
            );
        }
    }

    #[test]
    fn decay_is_independent_per_connection_with_subsecond_precision() {
        use ChargeResult::*;
        use PeerCharge::*;
        let cfg = PeerChargeConfig::default();
        let mut honest = PeerChargeTracker::new(cfg);
        for i in 0..10000 {
            assert_eq!(honest.charge(Valid, i * 10), Keep);
        }
        let mut liar = PeerChargeTracker::new(cfg);
        for _ in 0..32 {
            assert_eq!(liar.charge(Duplicate, 1000), Keep);
        }
        assert_eq!(liar.charge(Valid, 0), ShouldDrop);
        assert_eq!(honest.charge(Valid, 100000), Keep);
        let mut burst = PeerChargeTracker::new(cfg);
        assert_eq!(burst.charge(BadSignature, 0), Keep);
        assert_eq!(burst.charge(Malformed, 0), Keep);
        assert_eq!(burst.charge(UnsolicitedRequest, 0), Keep);
        assert_eq!(burst.charge(BadSignature, 4000), Keep);
        assert_eq!(burst.charge(Oversized, 4000), ShouldDrop);
    }

    #[test]
    fn partial_and_flooding_connections_do_not_starve_an_honest_peer() {
        let mut node = server(TransportConfig {
            charges: PeerChargeConfig {
                drop_threshold: 3,
                decay_per_sec: 0,
                ..Default::default()
            },
            ..Default::default()
        });
        let addr = node.local_addr().unwrap();
        let mut slow = TcpStream::connect(addr).unwrap();
        slow.write_all(&[0, 0]).unwrap();
        let mut liar = TcpStream::connect(addr).unwrap();
        liar.write_all(&frame(b"spam").repeat(10)).unwrap();
        let mut honest = TcpStream::connect(addr).unwrap();
        write_frame(&mut honest, b"ok").unwrap();
        let mut spam = 0;
        let mut good = 0;
        until(|| {
            for (peer, f) in node.poll().unwrap() {
                if peer == liar.local_addr().unwrap() {
                    spam += 1;
                } else {
                    assert_eq!(peer, honest.local_addr().unwrap());
                    assert_eq!(f, frame(b"ok"));
                    good += 1;
                }
            }
            good == 1 && spam == 3 && node.peers().count() == 2
        });
        assert!(!node.peers().any(|a| a == liar.local_addr().unwrap()));
        assert_eq!(node.charge_drops(), 1);
        write_frame(&mut honest, b"still here").unwrap();
        until(|| node.poll().unwrap() == [(honest.local_addr().unwrap(), frame(b"still here"))]);
        assert_eq!(
            node.charge(slow.local_addr().unwrap(), PeerCharge::BadSignature)
                .unwrap(),
            ChargeResult::ShouldDrop
        );
        assert_eq!(node.charge_drops(), 2);
        assert_eq!(
            node.peers().collect::<Vec<_>>(),
            [honest.local_addr().unwrap()]
        );
    }

    #[test]
    fn bounded_writes_full_duplex_and_oversized_disconnect() {
        let mut a = server(TransportConfig {
            queue_depth: 1,
            ..Default::default()
        });
        let mut b = server(TransportConfig::default());
        let peer = a.connect(b.local_addr().unwrap()).unwrap();
        let data = frame(&vec![0xa5; QUANTUM * 2 + 1]);
        a.try_send(peer, &data).unwrap();
        assert_eq!(
            a.try_send(peer, &data).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        assert!(a.try_send(peer, &data[1..]).is_err());
        let mut other = None;
        until(|| {
            a.poll().unwrap();
            for (source, f) in b.poll().unwrap() {
                assert_eq!(f, data);
                other = Some(source);
            }
            other.is_some()
        });
        b.try_send(other.unwrap(), &frame(b"answer")).unwrap();
        until(|| {
            b.poll().unwrap();
            a.poll().unwrap() == [(peer, frame(b"answer"))]
        });
        let mut bad = TcpStream::connect(a.local_addr().unwrap()).unwrap();
        bad.write_all(&u32::MAX.to_be_bytes()).unwrap();
        bad.set_nonblocking(true).unwrap();
        until(|| {
            a.poll().unwrap();
            match bad.read(&mut [0; 1]) {
                Ok(0) => true,
                Err(e) if e.kind() == ErrorKind::WouldBlock => false,
                other => panic!("expected close, got {other:?}"),
            }
        });
        assert_eq!(a.peers().collect::<Vec<_>>(), [peer]);
        assert_eq!(a.charge_drops(), 0); // prefix errors close unconditionally
    }

    #[test]
    fn stalled_queue_and_partial_read_timeout_are_local_to_one_peer() {
        let max = QUANTUM * 3 + PREFIX;
        let mut node = server(TransportConfig {
            max_peers: 2,
            max_queued_bytes: max,
            ..Default::default()
        });
        let addr = node.local_addr().unwrap();
        let mut slow = TcpStream::connect(addr).unwrap();
        let slow_addr = slow.local_addr().unwrap();
        slow.write_all(&[0]).unwrap();
        let mut fast = TcpStream::connect(addr).unwrap();
        fast.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let fast_addr = fast.local_addr().unwrap();
        until(|| {
            node.poll().unwrap();
            node.peers.len() == 2 && node.peers[&slow_addr].read_started.is_some()
        });
        node.try_send(slow_addr, &frame(&vec![1; max - PREFIX]))
            .unwrap();
        assert_eq!(
            node.try_send(slow_addr, &frame(b"full"))
                .unwrap_err()
                .kind(),
            ErrorKind::WouldBlock
        );
        node.try_send(fast_addr, &frame(b"independent")).unwrap();
        node.poll().unwrap();
        assert_eq!(read_frame(&mut fast).unwrap(), b"independent");
        assert_eq!(node.peers[&slow_addr].queued_bytes, max);
        // Advance the partial read to its deadline without a wall-clock sleep.
        node.peers.get_mut(&slow_addr).unwrap().read_started =
            Some(Instant::now() - node.config.timeout);
        node.poll().unwrap();
        assert_eq!(node.peers().collect::<Vec<_>>(), [fast_addr]);
    }
}
