//! How the validator service and its clients use the encrypted validator link
//! (`postfiat_network::link`, specified in
//! `docs/specs/validator-link-encryption-v1.md`).
//!
//! The mode comes only from the topology's `link_encryption` field. `off` is
//! the plaintext protocol unchanged. `mixed` accepts both and dials the link
//! first. `required` accepts and dials only the link, and is the only mode
//! in which the validator service may bind a public or wildcard address.
//!
//! Who may connect is the consensus validator set (the applied validator
//! registry, entry by entry), refreshed in the background; a stranger never
//! makes this node read a file or ask its signer anything.

use super::*;
use postfiat_network::link::{
    self as pflink, LinkAdmissionLimits, LinkConfig, LinkDomain, LinkErrorKind, LinkMode,
    LinkResponderGuard, LinkSession, LinkSessionLimits, LinkSigner, LinkTransport,
    PreauthPermit,
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64};

/// A handshake never takes longer than this, whatever the request timeout.
const TRANSPORT_LINK_HANDSHAKE_TIMEOUT_MAX_MS: u64 = 5_000;
/// How often the validator set and signer key are read again (by a
/// background thread on the listener; on the dialer's own next dial).
const TRANSPORT_LINK_MEMBERSHIP_REFRESH: Duration = Duration::from_secs(2);
/// Once the first byte of a request has arrived on a link session, the whole
/// line must arrive within this (or the request timeout, if shorter).
pub(super) const TRANSPORT_LINK_REQUEST_DEADLINE_MS: u64 = 60_000;
/// Requests of one validator handled at once (the service-wide cap is
/// `TRANSPORT_VALIDATOR_MAX_IN_FLIGHT`).
pub(super) const TRANSPORT_LINK_MAX_IN_FLIGHT_PER_PEER: usize = 4;
/// At most this many refusal lines are logged per window; the rest are
/// counted and summarised.
const TRANSPORT_LINK_LOG_LINES_PER_WINDOW: u64 = 10;
const TRANSPORT_LINK_LOG_WINDOW: Duration = Duration::from_secs(10);

/// The mode this host runs: the topology's.
pub(super) fn transport_link_mode(topology: &NetworkTopology) -> Result<LinkMode, String> {
    Ok(topology.link_encryption)
}

/// Plaintext listeners stay on private or loopback addresses. With the link
/// required, every byte on the port is authenticated and encrypted, so the
/// service may listen on a public address or on all addresses (on `::` IPv4
/// peers arrive as `::ffff:a.b.c.d`; the link normalises them).
pub(super) fn validate_transport_bind_host_for_link(host: &str, mode: LinkMode) -> Result<(), String> {
    if mode == LinkMode::Required {
        if host.trim().is_empty() || host.trim() != host {
            return Err("transport listener host must be nonempty and trimmed".to_string());
        }
        return Ok(());
    }
    validate_controlled_transport_bind_host(host).map_err(|error| {
        format!(
            "{error}; a public or wildcard bind needs the topology's `link_encryption` to be `required`"
        )
    })
}

/// One validator connection: plaintext, or an established link session.
pub(super) enum TransportConn {
    Plain(TcpStream),
    Link(Box<LinkSession<TcpStream>>),
}

impl TransportConn {
    pub(super) fn tcp(&self) -> &TcpStream {
        match self {
            TransportConn::Plain(stream) => stream,
            TransportConn::Link(session) => session.get_ref(),
        }
    }

    /// The authenticated validator on the other end of a link session.
    pub(super) fn link_peer(&self) -> Option<&str> {
        match self {
            TransportConn::Plain(_) => None,
            TransportConn::Link(session) => Some(session.peer_node_id()),
        }
    }

    /// Ends a link session with a close record, so the peer can tell a
    /// clean end from a cut. Best effort.
    pub(super) fn close(&mut self) {
        if let TransportConn::Link(session) = self {
            let _ = session.close();
        }
    }
}

impl Write for TransportConn {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        match self {
            TransportConn::Plain(stream) => stream.write(data),
            TransportConn::Link(session) => session.write(data),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            TransportConn::Plain(stream) => stream.flush(),
            TransportConn::Link(session) => session.flush(),
        }
    }
}

/// A stream the transport handlers read one bounded JSON line from and write
/// their reply to. Writers must flush: a link session sends on flush.
pub(super) trait TransportLineStream: Write {
    fn transport_read_line(&mut self, context: &str) -> Result<String, String>;
}

impl TransportLineStream for TcpStream {
    fn transport_read_line(&mut self, context: &str) -> Result<String, String> {
        read_transport_line(self, context)
    }
}

impl TransportLineStream for TransportConn {
    fn transport_read_line(&mut self, context: &str) -> Result<String, String> {
        match self {
            TransportConn::Plain(stream) => read_transport_line(stream, context),
            TransportConn::Link(session) => {
                match session.read_line_bounded(MAX_TRANSPORT_FRAME_BYTES) {
                    Ok(Some(bytes)) => String::from_utf8(bytes)
                        .map_err(|error| format!("{context} was not UTF-8: {error}")),
                    Ok(None) => Err(format!("{context} returned empty frame")),
                    Err(error) => Err(format!("{context} failed: {error}")),
                }
            }
        }
    }
}

/// Signs handshake transcripts as this validator, through the signer process
/// when `--finality-signer-socket` registered one for the data directory,
/// otherwise with the data directory's key file (as envelope authentication
/// does).
struct NodeLinkSigner {
    signer: Arc<dyn postfiat_node::ValidatorSigner>,
    node_id: String,
}

impl LinkSigner for NodeLinkSigner {
    fn sign_link(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        self.signer
            .sign(&self.node_id, postfiat_node::TRANSPORT_LINK_CONTEXT, message)
            .map_err(|error| error.to_string())
    }
}

/// Who this node talks to, and how it signs: one consistent snapshot.
struct LinkMembership {
    signer: NodeLinkSigner,
    /// Every other validator of the consensus set with a well-formed
    /// ML-DSA-65 key. A malformed entry leaves out only that validator.
    peer_keys: BTreeMap<String, Vec<u8>>,
    skipped: Vec<String>,
}

fn load_link_membership(data_dir: &Path, local_node_id: &str) -> Result<LinkMembership, String> {
    let entries = postfiat_node::active_validator_registry_entries(data_dir)
        .map_err(|error| format!("validator link: consensus validator set: {error}"))?;
    let mut peer_keys = BTreeMap::new();
    let mut skipped = Vec::new();
    let mut local_key = None;
    for entry in entries {
        let key = (entry.algorithm_id == ML_DSA_65_ALGORITHM)
            .then(|| {
                decode_transport_hex(
                    "validator registry public key",
                    &entry.public_key_hex,
                    Some(ML_DSA_65_PUBLIC_KEY_BYTES),
                )
                .ok()
            })
            .flatten();
        match key {
            Some(_) if entry.node_id == local_node_id => local_key = Some(entry.clone()),
            Some(key) => {
                peer_keys.insert(entry.node_id.clone(), key);
            }
            None => skipped.push(entry.node_id.clone()),
        }
    }
    let local = local_key.ok_or_else(|| {
        format!("validator link: `{local_node_id}` has no ML-DSA-65 key in the validator set")
    })?;
    let signer: Arc<dyn postfiat_node::ValidatorSigner> =
        match postfiat_node::registered_validator_signer_for_data_dir(data_dir) {
            Some(socket) => socket,
            None => {
                let key_path = data_dir.join(VALIDATOR_KEYS_FILE);
                postfiat_node::refuse_key_file_in_socket_mode(&key_path)
                    .map_err(|error| error.to_string())?;
                validate_transport_private_file_permissions(&key_path, "validator key file")?;
                Arc::new(
                    postfiat_node::KeyFileSigner::open(&key_path)
                        .map_err(|error| format!("validator key file: {error}"))?,
                )
            }
        };
    let key = signer
        .validator_key(postfiat_node::TRANSPORT_LINK_CONTEXT, Some(local_node_id))
        .map_err(|error| format!("validator link signer for `{local_node_id}`: {error}"))?;
    if key.algorithm_id != local.algorithm_id || key.public_key_hex != local.public_key_hex {
        return Err(format!(
            "validator link signer key for `{local_node_id}` does not match the validator registry"
        ));
    }
    Ok(LinkMembership {
        signer: NodeLinkSigner {
            signer,
            node_id: local_node_id.to_string(),
        },
        peer_keys,
        skipped,
    })
}

fn transport_link_domain(topology: &NetworkTopology) -> LinkDomain {
    LinkDomain {
        chain_id: topology.chain_id.clone(),
        genesis_hash: topology.genesis_hash.clone(),
        protocol_version: topology.protocol_version,
    }
}

fn link_config<'a>(
    domain: &'a LinkDomain,
    local_node_id: &'a str,
    membership: &'a LinkMembership,
    handshake_timeout: Duration,
) -> LinkConfig<'a> {
    LinkConfig {
        domain,
        local_node_id,
        signer: &membership.signer,
        peer_keys: &membership.peer_keys,
        limits: LinkSessionLimits::default(),
        handshake_timeout,
        random: &pflink::SYSTEM_RANDOM,
    }
}

fn link_timeout(timeout_ms: u64) -> Duration {
    Duration::from_millis(timeout_ms.clamp(1, TRANSPORT_LINK_HANDSHAKE_TIMEOUT_MAX_MS))
}

fn canonical_dir(data_dir: &Path) -> PathBuf {
    std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf())
}

/// The dialer's membership snapshot, per data directory, read again at most
/// every `TRANSPORT_LINK_MEMBERSHIP_REFRESH` (dials are this node's own
/// doing, never a stranger's). A failed refresh keeps the last good one.
fn dialer_membership(data_dir: &Path, local_node_id: &str) -> Result<Arc<LinkMembership>, String> {
    type Cache = Mutex<HashMap<(PathBuf, String), (Instant, Arc<LinkMembership>)>>;
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    let key = (canonical_dir(data_dir), local_node_id.to_string());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((at, membership)) = cache
        .lock()
        .map_err(|_| "validator link membership cache poisoned".to_string())?
        .get(&key)
    {
        if at.elapsed() < TRANSPORT_LINK_MEMBERSHIP_REFRESH {
            return Ok(Arc::clone(membership));
        }
    }
    match load_link_membership(data_dir, local_node_id) {
        Ok(membership) => {
            let membership = Arc::new(membership);
            cache
                .lock()
                .map_err(|_| "validator link membership cache poisoned".to_string())?
                .insert(key, (Instant::now(), Arc::clone(&membership)));
            Ok(membership)
        }
        Err(error) => match cache
            .lock()
            .map_err(|_| "validator link membership cache poisoned".to_string())?
            .get(&key)
        {
            Some((_, last_good)) => {
                link_log(&format!("{error}; keeping the last good validator set"));
                Ok(Arc::clone(last_good))
            }
            None => Err(error),
        },
    }
}

/// Peers this data directory has completed a link session with, in either
/// direction. In mixed mode a peer once seen on the link is never dialed or
/// accepted in plaintext again (until the process restarts).
fn link_peers_seen() -> &'static Mutex<BTreeSet<(PathBuf, String)>> {
    static SEEN: std::sync::OnceLock<Mutex<BTreeSet<(PathBuf, String)>>> =
        std::sync::OnceLock::new();
    SEEN.get_or_init(|| Mutex::new(BTreeSet::new()))
}

fn mark_link_peer(data_dir: &Path, peer: &str) {
    if let Ok(mut seen) = link_peers_seen().lock() {
        seen.insert((canonical_dir(data_dir), peer.to_string()));
    }
}

fn has_spoken_link(data_dir: &Path, peer: &str) -> bool {
    link_peers_seen()
        .lock()
        .map(|seen| seen.contains(&(canonical_dir(data_dir), peer.to_string())))
        .unwrap_or(true)
}

/// Rate-limited log of link refusals and membership problems.
fn link_log(line: &str) {
    static WINDOW: Mutex<Option<(Instant, u64, u64)>> = Mutex::new(None);
    let Ok(mut window) = WINDOW.lock() else {
        return;
    };
    let now = Instant::now();
    let (started, logged, suppressed) = window.get_or_insert((now, 0, 0));
    if now.duration_since(*started) >= TRANSPORT_LINK_LOG_WINDOW {
        if *suppressed > 0 {
            eprintln!("validator link: {suppressed} more refusals not logged in the last window");
        }
        *started = now;
        *logged = 0;
        *suppressed = 0;
    }
    if *logged < TRANSPORT_LINK_LOG_LINES_PER_WINDOW {
        *logged += 1;
        eprintln!("{line}");
    } else {
        *suppressed += 1;
    }
}

/// Who is dialing whom.
pub(super) struct TransportDial<'a> {
    pub(super) data_dir: &'a Path,
    pub(super) topology: &'a NetworkTopology,
    pub(super) local_node_id: &'a str,
    pub(super) peer_node_id: &'a str,
}

/// Connects to a peer's validator service in this host's link mode. In
/// `mixed` mode a peer that answers the handshake with a plaintext line (a
/// release without the link, or a host with it `off`) is dialed again in
/// plaintext, unless that peer has spoken the link before; any other
/// handshake failure is an error.
pub(super) fn connect_transport_conn(
    dial: &TransportDial<'_>,
    peer_address: &str,
    timeout_ms: u64,
    context: &str,
) -> Result<TransportConn, String> {
    let mode = transport_link_mode(dial.topology)?;
    let stream = connect_transport_stream(peer_address, timeout_ms, context)?;
    if mode.is_off() {
        return Ok(TransportConn::Plain(stream));
    }
    let _ = stream.set_nodelay(true);
    let membership = dialer_membership(dial.data_dir, dial.local_node_id)?;
    let domain = transport_link_domain(dial.topology);
    let config = link_config(&domain, dial.local_node_id, &membership, link_timeout(timeout_ms));
    match pflink::initiate(stream, &config, dial.peer_node_id) {
        Ok(session) => {
            mark_link_peer(dial.data_dir, dial.peer_node_id);
            Ok(TransportConn::Link(Box::new(session)))
        }
        Err(error)
            if error.kind == LinkErrorKind::PeerSpokePlaintext
                && mode == LinkMode::Mixed
                && !has_spoken_link(dial.data_dir, dial.peer_node_id) =>
        {
            Ok(TransportConn::Plain(connect_transport_stream(
                peer_address,
                timeout_ms,
                context,
            )?))
        }
        Err(error) => Err(format!("{context} `{peer_address}` {error}")),
    }
}

/// Counters of one validator service's link listener.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub(super) struct TransportLinkServeStats {
    pub(super) mode: String,
    pub(super) link_sessions: u64,
    pub(super) plaintext_sessions: u64,
    pub(super) evicted_preauth: u64,
    pub(super) refused_at_handshake: u64,
    pub(super) signature_checks: u64,
    pub(super) signatures_made: u64,
    pub(super) evicted_sessions: u64,
    pub(super) membership_refreshes: u64,
    pub(super) peers_skipped: Vec<String>,
}

/// Per-request admission for link sessions: a service-wide cap and a cap per
/// authenticated validator, taken when a request has arrived and released
/// when it is answered, so an idle or trickling session holds nothing.
pub(super) struct LinkRequestGate {
    global: Arc<(Mutex<usize>, Condvar)>,
    per_peer: (Mutex<HashMap<String, usize>>, Condvar),
}

pub(super) struct LinkRequestPermit<'a> {
    gate: &'a LinkRequestGate,
    peer: String,
}

impl Drop for LinkRequestPermit<'_> {
    fn drop(&mut self) {
        let (slots, available) = &*self.gate.global;
        if let Ok(mut slots) = slots.lock() {
            *slots += 1;
            available.notify_one();
        }
        let (counts, released) = &self.gate.per_peer;
        if let Ok(mut counts) = counts.lock() {
            if let Some(count) = counts.get_mut(&self.peer) {
                *count = count.saturating_sub(1);
            }
            released.notify_all();
        }
    }
}

impl LinkRequestGate {
    pub(super) fn new(global: Arc<(Mutex<usize>, Condvar)>) -> Self {
        Self {
            global,
            per_peer: (Mutex::new(HashMap::new()), Condvar::new()),
        }
    }

    /// `None` once the service is stopping.
    pub(super) fn enter(
        &self,
        peer: &str,
        stopping: &AtomicBool,
    ) -> Result<Option<LinkRequestPermit<'_>>, String> {
        {
            let (counts, released) = &self.per_peer;
            let mut counts = counts
                .lock()
                .map_err(|_| "validator link request gate poisoned".to_string())?;
            while counts.get(peer).copied().unwrap_or(0) >= TRANSPORT_LINK_MAX_IN_FLIGHT_PER_PEER {
                if stopping.load(Ordering::Acquire) {
                    return Ok(None);
                }
                counts = released
                    .wait_timeout(counts, Duration::from_millis(10))
                    .map_err(|_| "validator link request gate poisoned".to_string())?
                    .0;
            }
            *counts.entry(peer.to_string()).or_insert(0) += 1;
        }
        let permit = LinkRequestPermit {
            gate: self,
            peer: peer.to_string(),
        };
        let (slots, available) = &*self.global;
        let mut slots = slots
            .lock()
            .map_err(|_| "validator link request gate poisoned".to_string())?;
        while *slots == 0 {
            if stopping.load(Ordering::Acquire) {
                // Undo the per-peer count without touching the global one.
                drop(slots);
                let (counts, released) = &self.per_peer;
                if let Ok(mut counts) = counts.lock() {
                    if let Some(count) = counts.get_mut(peer) {
                        *count = count.saturating_sub(1);
                    }
                    released.notify_all();
                }
                std::mem::forget(permit);
                return Ok(None);
            }
            slots = available
                .wait_timeout(slots, Duration::from_millis(10))
                .map_err(|_| "validator link request gate poisoned".to_string())?
                .0;
        }
        *slots -= 1;
        Ok(Some(permit))
    }
}

/// The listening side: admission limits, the cookie key, the validator set.
pub(super) struct TransportLinkServer {
    pub(super) mode: LinkMode,
    guard: Arc<LinkResponderGuard>,
    data_dir: PathBuf,
    local_node_id: String,
    domain: LinkDomain,
    membership: Arc<Mutex<Arc<LinkMembership>>>,
    refreshes: Arc<AtomicU64>,
    stop_refresh: Arc<AtomicBool>,
    plaintext_sessions: AtomicU64,
}

impl Drop for TransportLinkServer {
    fn drop(&mut self) {
        self.stop_refresh.store(true, Ordering::Release);
    }
}

impl TransportLinkServer {
    pub(super) fn new(
        data_dir: &Path,
        topology: &NetworkTopology,
        local_node_id: &str,
        mode: LinkMode,
    ) -> Result<Self, String> {
        let membership = Arc::new(Mutex::new(Arc::new(load_link_membership(
            data_dir,
            local_node_id,
        )?)));
        let guard = LinkResponderGuard::new(LinkAdmissionLimits::default());
        let refreshes = Arc::new(AtomicU64::new(0));
        let stop_refresh = Arc::new(AtomicBool::new(false));
        {
            // The validator set and the signer key are read here, every
            // `TRANSPORT_LINK_MEMBERSHIP_REFRESH`, never on a connection.
            let (membership, guard, refreshes, stop) = (
                Arc::clone(&membership),
                Arc::clone(&guard),
                Arc::clone(&refreshes),
                Arc::clone(&stop_refresh),
            );
            let (data_dir, local_node_id) = (data_dir.to_path_buf(), local_node_id.to_string());
            thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    let mut slept = Duration::ZERO;
                    while slept < TRANSPORT_LINK_MEMBERSHIP_REFRESH && !stop.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(50));
                        slept += Duration::from_millis(50);
                    }
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    match load_link_membership(&data_dir, &local_node_id) {
                        Ok(fresh) => {
                            let closed = guard.retain_peers(&fresh.peer_keys);
                            if closed > 0 {
                                link_log(&format!(
                                    "validator link: closed {closed} sessions of validators that left the set or changed key"
                                ));
                            }
                            if let Ok(mut current) = membership.lock() {
                                *current = Arc::new(fresh);
                            }
                            refreshes.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(error) => link_log(&format!(
                            "{error}; keeping the last good validator set"
                        )),
                    }
                }
            });
        }
        Ok(Self {
            mode,
            guard,
            data_dir: data_dir.to_path_buf(),
            local_node_id: local_node_id.to_string(),
            domain: transport_link_domain(topology),
            membership,
            refreshes,
            stop_refresh,
            plaintext_sessions: AtomicU64::new(0),
        })
    }

    fn membership(&self) -> Result<Arc<LinkMembership>, String> {
        self.membership
            .lock()
            .map(|current| Arc::clone(&current))
            .map_err(|_| "validator link membership poisoned".to_string())
    }

    /// Right after `accept`; no I/O, a short lock. `None`: drop the
    /// connection.
    pub(super) fn admit(&self, stream: &TcpStream, source: IpAddr) -> Option<PreauthPermit> {
        self.guard.admit(source, stream.shutdown_handle())
    }

    /// Runs the listener side of the handshake, or in `mixed` mode lets a
    /// plaintext peer through. Called on the connection's own thread. The
    /// pre-authentication deadline (including the mixed-mode peek) counts
    /// from admission.
    pub(super) fn accept(
        &self,
        stream: TcpStream,
        source: IpAddr,
        permit: PreauthPermit,
        timeout_ms: u64,
    ) -> Result<TransportConn, String> {
        let result = self.accept_inner(stream, source, permit, timeout_ms);
        if let Err(error) = &result {
            link_log(&format!(
                "validator link: refused {}: {error}",
                pflink::display_source(source)
            ));
        }
        result
    }

    fn accept_inner(
        &self,
        stream: TcpStream,
        source: IpAddr,
        permit: PreauthPermit,
        timeout_ms: u64,
    ) -> Result<TransportConn, String> {
        if self.mode == LinkMode::Mixed {
            let deadline = permit.admitted_at() + self.guard.limits().preauth_timeout;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("pre-authentication deadline passed".to_string());
            }
            stream
                .set_read_timeout(Some(left))
                .map_err(|error| format!("peek timeout: {error}"))?;
            let mut first = [0u8; 1];
            let peeked = stream
                .peek(&mut first)
                .map_err(|error| format!("first byte: {error}"))?;
            if peeked == 0 {
                return Err("peer closed before sending".to_string());
            }
            if first[0] != pflink::LINK_MAGIC[0] {
                drop(permit);
                self.plaintext_sessions.fetch_add(1, Ordering::Relaxed);
                return Ok(TransportConn::Plain(stream));
            }
        }
        let membership = self.membership()?;
        let config = link_config(&self.domain, &self.local_node_id, &membership, link_timeout(timeout_ms));
        let session = pflink::respond(stream, &config, &self.guard, source, permit)
            .map_err(|error| error.to_string())?;
        mark_link_peer(&self.data_dir, session.peer_node_id());
        Ok(TransportConn::Link(Box::new(session)))
    }

    /// In mixed mode, plaintext from a validator that has spoken the link to
    /// this node is refused.
    pub(super) fn refuses_plaintext_from(&self, peer: &str) -> bool {
        self.mode == LinkMode::Required || has_spoken_link(&self.data_dir, peer)
    }

    pub(super) fn stats(&self) -> TransportLinkServeStats {
        let stats = &self.guard.stats;
        let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        TransportLinkServeStats {
            mode: self.mode.as_str().to_string(),
            link_sessions: load(&stats.sessions),
            plaintext_sessions: load(&self.plaintext_sessions),
            evicted_preauth: load(&stats.evicted_preauth),
            refused_at_handshake: load(&stats.refused_at_handshake),
            signature_checks: load(&stats.signature_checks),
            signatures_made: load(&stats.signatures_made),
            evicted_sessions: load(&stats.evicted_sessions),
            membership_refreshes: load(&self.refreshes),
            peers_skipped: self
                .membership()
                .map(|membership| membership.skipped.clone())
                .unwrap_or_default(),
        }
    }
}

/// The sender of a request envelope (`frame.from`), without parsing the
/// rest.
pub(super) fn transport_envelope_sender(line: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Frame {
        from: String,
    }
    #[derive(serde::Deserialize)]
    struct Envelope {
        frame: Frame,
    }
    serde_json::from_str::<Envelope>(line)
        .ok()
        .map(|envelope| envelope.frame.from)
}
