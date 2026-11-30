//! How the validator service and its clients use the encrypted validator link
//! (`postfiat_network::link`, specified in
//! `docs/specs/validator-link-encryption-v1.md`).
//!
//! The mode comes from the topology's `link_encryption` field, raised (never
//! lowered) by `POSTFIAT_TRANSPORT_LINK_ENCRYPTION` on one host. `off` is the
//! plaintext protocol unchanged. `mixed` accepts both and dials the link
//! first. `required` accepts and dials only the link, and is the only mode
//! in which the validator service may bind a public or wildcard address.

use super::*;
use postfiat_network::link::{
    self as pflink, LinkAdmissionLimits, LinkConfig, LinkDomain, LinkErrorKind, LinkMode,
    LinkResponderGuard, LinkSession, LinkSessionLimits, LinkSigner, PendingPermit,
};
use std::net::IpAddr;

pub(super) const TRANSPORT_LINK_ENCRYPTION_ENV: &str = "POSTFIAT_TRANSPORT_LINK_ENCRYPTION";
/// A handshake never takes longer than this, whatever the request timeout.
const TRANSPORT_LINK_HANDSHAKE_TIMEOUT_MAX_MS: u64 = 5_000;
/// How long the listener keeps the registry keys before reading them again,
/// so a validator added to or removed from the registry is seen without a
/// restart.
const TRANSPORT_LINK_KEY_REFRESH: Duration = Duration::from_secs(5);

/// The mode this host runs: the stricter of the topology and the host's
/// environment override.
pub(super) fn transport_link_mode(topology: &NetworkTopology) -> Result<LinkMode, String> {
    let local = match std::env::var(TRANSPORT_LINK_ENCRYPTION_ENV) {
        Ok(value) if !value.trim().is_empty() => LinkMode::parse(&value)
            .map_err(|error| format!("{TRANSPORT_LINK_ENCRYPTION_ENV}: {error}"))?,
        _ => LinkMode::Off,
    };
    Ok(topology.link_encryption.max(local))
}

/// Plaintext listeners stay on private or loopback addresses. With the link
/// required, every byte on the port is authenticated and encrypted, so the
/// service may listen on a public address or on all addresses.
pub(super) fn validate_transport_bind_host_for_link(
    host: &str,
    mode: LinkMode,
) -> Result<(), String> {
    if mode == LinkMode::Required {
        if host.trim().is_empty() || host.trim() != host {
            return Err("transport listener host must be nonempty and trimmed".to_string());
        }
        return Ok(());
    }
    validate_controlled_transport_bind_host(host).map_err(|error| {
        format!(
            "{error}; a public or wildcard bind needs link encryption `required` (topology `link_encryption` or {TRANSPORT_LINK_ENCRYPTION_ENV})"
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
            .sign(
                &self.node_id,
                postfiat_node::TRANSPORT_LINK_CONTEXT,
                message,
            )
            .map_err(|error| error.to_string())
    }
}

fn transport_link_signer(
    data_dir: &Path,
    node_id: &str,
    registry: &ValidatorRegistry,
) -> Result<NodeLinkSigner, String> {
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
        .validator_key(postfiat_node::TRANSPORT_LINK_CONTEXT, Some(node_id))
        .map_err(|error| format!("validator link signer for `{node_id}`: {error}"))?;
    let registered = transport_validator_registry_record(registry, node_id)?;
    if key.algorithm_id != registered.algorithm_id
        || key.public_key_hex != registered.public_key_hex
    {
        return Err(format!(
            "validator link signer key for `{node_id}` does not match the validator registry"
        ));
    }
    Ok(NodeLinkSigner {
        signer,
        node_id: node_id.to_string(),
    })
}

/// The peers this node accepts and dials: every other topology peer that has
/// an ML-DSA-65 key in the validator registry. Nobody else gets past the
/// first message of a handshake.
fn transport_link_peer_keys(
    registry: &ValidatorRegistry,
    topology: &NetworkTopology,
    local_node_id: &str,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut keys = BTreeMap::new();
    for peer in &topology.peers {
        if peer.node_id == local_node_id {
            continue;
        }
        let Some(record) = registry
            .validators
            .iter()
            .find(|record| record.node_id == peer.node_id)
        else {
            continue;
        };
        if record.algorithm_id != ML_DSA_65_ALGORITHM {
            continue;
        }
        let key = decode_transport_hex(
            "validator registry public key",
            &record.public_key_hex,
            Some(ML_DSA_65_PUBLIC_KEY_BYTES),
        )?;
        keys.insert(peer.node_id.clone(), key);
    }
    Ok(keys)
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
    signer: &'a NodeLinkSigner,
    peer_keys: &'a BTreeMap<String, Vec<u8>>,
    handshake_timeout: Duration,
) -> LinkConfig<'a> {
    LinkConfig {
        domain,
        local_node_id,
        signer,
        peer_keys,
        limits: LinkSessionLimits::default(),
        handshake_timeout,
        max_clock_skew: pflink::DEFAULT_MAX_CLOCK_SKEW,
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
/// plaintext; any other handshake failure is an error.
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
    let registry = read_transport_validator_registry(dial.data_dir)?;
    let signer = transport_link_signer(dial.data_dir, dial.local_node_id, &registry)?;
    let peer_keys = transport_link_peer_keys(&registry, dial.topology, dial.local_node_id)?;
    let domain = transport_link_domain(dial.topology);
    let config = link_config(
        &domain,
        dial.local_node_id,
        &signer,
        &peer_keys,
        Duration::from_millis(timeout_ms.clamp(1, TRANSPORT_LINK_HANDSHAKE_TIMEOUT_MAX_MS)),
    );
    match pflink::initiate(stream, &config, dial.peer_node_id) {
        Ok(session) => Ok(TransportConn::Link(Box::new(session))),
        Err(error)
            if error.kind == LinkErrorKind::PeerSpokePlaintext && mode == LinkMode::Mixed =>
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

struct LinkServerKeys {
    signer: NodeLinkSigner,
    peer_keys: BTreeMap<String, Vec<u8>>,
}

/// Counters of one validator service's link listener.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub(super) struct TransportLinkServeStats {
    pub(super) mode: String,
    pub(super) link_sessions: u64,
    pub(super) plaintext_sessions: u64,
    pub(super) refused_at_admission: u64,
    pub(super) refused_at_handshake: u64,
    pub(super) signature_checks: u64,
}

/// The listening side: admission limits, the replay cache, the keys.
pub(super) struct TransportLinkServer {
    pub(super) mode: LinkMode,
    guard: Arc<LinkResponderGuard>,
    data_dir: PathBuf,
    topology: NetworkTopology,
    local_node_id: String,
    domain: LinkDomain,
    listed_sources: BTreeSet<IpAddr>,
    keys: Mutex<(Instant, Arc<LinkServerKeys>)>,
    plaintext_sessions: std::sync::atomic::AtomicU64,
}

impl TransportLinkServer {
    pub(super) fn new(
        data_dir: &Path,
        topology: &NetworkTopology,
        local_node_id: &str,
        mode: LinkMode,
    ) -> Result<Self, String> {
        // Addresses the topology lists for other validators get their own
        // pool of unauthenticated slots, so strangers cannot use them up.
        let listed_sources = topology
            .peers
            .iter()
            .filter(|peer| peer.node_id != local_node_id)
            .filter_map(|peer| {
                socket_address(&peer.host, peer.p2p_port)
                    .to_socket_addrs()
                    .ok()
            })
            .flatten()
            .map(|address| address.ip())
            .collect();
        let keys = Self::load_keys(data_dir, topology, local_node_id)?;
        Ok(Self {
            mode,
            guard: LinkResponderGuard::new(LinkAdmissionLimits::default()),
            data_dir: data_dir.to_path_buf(),
            topology: topology.clone(),
            local_node_id: local_node_id.to_string(),
            domain: transport_link_domain(topology),
            listed_sources,
            keys: Mutex::new((Instant::now(), Arc::new(keys))),
            plaintext_sessions: std::sync::atomic::AtomicU64::new(0),
        })
    }

    fn load_keys(
        data_dir: &Path,
        topology: &NetworkTopology,
        local_node_id: &str,
    ) -> Result<LinkServerKeys, String> {
        let registry = read_transport_validator_registry(data_dir)?;
        Ok(LinkServerKeys {
            signer: transport_link_signer(data_dir, local_node_id, &registry)?,
            peer_keys: transport_link_peer_keys(&registry, topology, local_node_id)?,
        })
    }

    fn keys(&self) -> Result<Arc<LinkServerKeys>, String> {
        let mut cached = self
            .keys
            .lock()
            .map_err(|_| "validator link key cache poisoned".to_string())?;
        if cached.0.elapsed() >= TRANSPORT_LINK_KEY_REFRESH {
            let keys = Self::load_keys(&self.data_dir, &self.topology, &self.local_node_id)?;
            *cached = (Instant::now(), Arc::new(keys));
        }
        Ok(Arc::clone(&cached.1))
    }

    /// Right after `accept`; never blocks. `None`: drop the connection.
    pub(super) fn admit(&self, source: IpAddr) -> Option<PendingPermit> {
        let listed = self.listed_sources.contains(&source);
        self.guard.admit(source, listed)
    }

    /// Runs the listener side of the handshake, or in `mixed` mode lets a
    /// plaintext peer through. Called on the connection's own thread while
    /// it holds its admission permit.
    pub(super) fn accept(
        &self,
        stream: TcpStream,
        source: IpAddr,
        timeout_ms: u64,
    ) -> Result<TransportConn, String> {
        let handshake_timeout =
            Duration::from_millis(timeout_ms.clamp(1, TRANSPORT_LINK_HANDSHAKE_TIMEOUT_MAX_MS));
        if self.mode == LinkMode::Mixed {
            stream
                .set_read_timeout(Some(handshake_timeout))
                .map_err(|error| format!("validator link peek timeout: {error}"))?;
            let mut first = [0u8; 1];
            let peeked = stream
                .peek(&mut first)
                .map_err(|error| format!("validator link first byte: {error}"))?;
            if peeked == 0 {
                return Err("validator link: peer closed before sending".to_string());
            }
            if first[0] != pflink::LINK_MAGIC[0] {
                self.plaintext_sessions
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(TransportConn::Plain(stream));
            }
        }
        let keys = self.keys()?;
        let config = link_config(
            &self.domain,
            &self.local_node_id,
            &keys.signer,
            &keys.peer_keys,
            handshake_timeout,
        );
        pflink::respond(stream, &config, &self.guard, source)
            .map(|session| TransportConn::Link(Box::new(session)))
            .map_err(|error| error.to_string())
    }

    pub(super) fn stats(&self) -> TransportLinkServeStats {
        let stats = &self.guard.stats;
        let load = |counter: &std::sync::atomic::AtomicU64| {
            counter.load(std::sync::atomic::Ordering::Relaxed)
        };
        TransportLinkServeStats {
            mode: self.mode.as_str().to_string(),
            link_sessions: load(&stats.sessions),
            plaintext_sessions: load(&self.plaintext_sessions),
            refused_at_admission: load(&stats.refused_at_admission),
            refused_at_handshake: load(&stats.refused_at_handshake),
            signature_checks: load(&stats.signature_checks),
        }
    }
}
