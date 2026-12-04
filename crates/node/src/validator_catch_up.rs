//! Pull catch-up for a voting validator.
//!
//! A validator that was switched off misses blocks. Proposers no longer wait
//! for it (`certified_delivery_quorum.rs`) and stop pushing it blocks older
//! than the push window, so it fetches them itself: on start, when it is asked
//! to vote on a block whose parent it lacks, and when it is pushed a block
//! above its tip + 1 (both after a short grace period, in case the missing
//! block is still on its way).
//!
//! There is no second replay loop here. The fetch, the per-block certificate
//! check and the apply are `rpc-catch-up --follow` (`rpc_catch_up_with_audit`
//! in `rpc_cli.rs`). Only the source differs: a follower asks a read server's
//! RPC port, a validator asks its peers over the validator link, because a
//! validator's RPC port is bound to localhost. Every block is applied only with
//! its certificate, so a peer that answers wrongly can waste time but cannot
//! make the validator apply a block the validator set did not certify.
//!
//! The serving side must never hold its store while it talks to the network:
//! redb allows one process at a time, and the node's `rpc-serve` (where its
//! proposals run) is a separate process. An answer is built, the store closed,
//! and only then written. Each request is signed, fresh (a timestamp and a
//! nonce, refused when old or seen before) and rate-limited per peer.
//!
//! - [`nudge_validator_catch_up`] takes a height the node has seen (a vote or
//!   proposal it was asked about) and schedules a pull when that is above its
//!   tip + 1.
//! - [`request_validator_catch_up`] asks for a pull now.
//! - Starting the transport service again in the same process supersedes the
//!   previous catch-up worker; passes never run two at a time.
use super::*;

pub(super) const TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA: &str =
    "postfiat-transport-catch-up-read-request-v1";
const TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA: &str =
    "postfiat-transport-catch-up-read-response-v1";
const TRANSPORT_CATCH_UP_READ_TOPIC: &str = "catch_up_read_request";
/// Each read (the tip, a window of blocks, one archived batch) is bounded by this.
const VALIDATOR_CATCH_UP_TIMEOUT_MAX_MS: u64 = 60_000;
/// Passes over the peers per trigger while blocks are still being applied.
const VALIDATOR_CATCH_UP_MAX_PASSES: usize = 1_024;
/// How long a validator waits before pulling a block it lacks: a proposer may
/// start the next block while the last is still on its way to a slow peer.
pub(super) const VALIDATOR_CATCH_UP_GRACE_MS: u64 = 1_500;
/// A request older or newer than this (by the sender's clock) is refused.
const CATCH_UP_REQUEST_MAX_SKEW_MS: u64 = 120_000;
/// Nonces remembered per serving node to refuse a replayed request.
const CATCH_UP_SEEN_NONCES_MAX: usize = 65_536;
/// Requests per second each peer may make, and the burst allowed. A pull
/// needs about one request per 64 blocks from each peer, so this is far above
/// a real need, and one peer cannot take a node's whole serving capacity.
const CATCH_UP_RATE_PER_SECOND: f64 = 1.0;
const CATCH_UP_RATE_BURST: f64 = 8.0;
/// After each answer a node leaves its store alone this long before it serves
/// another read. It is longer than the 500 ms the store's writer lease waits
/// between retries, so the node's other process (rpc-serve, where its blocks
/// are made) always finds the store free within one retry, however many
/// readers ask. A read that arrives meanwhile is told to retry.
const CATCH_UP_STORE_REST_MS: u64 = 600;
/// An answer of blocks stops growing past this many bytes (the frame is 4 MiB).
const CATCH_UP_BLOCKS_MAX_BYTES: usize = 3 * 1024 * 1024;
/// Requests sent over one connection before it is opened again; the service
/// closes a connection after `TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION`.
const CATCH_UP_REQUESTS_PER_CONNECTION: u64 = 4_000;
const CATCH_UP_RATE_LIMITED: &str = "catch_up_rate_limited";
/// Marks a catch-up read that ran out of time; the window is asked for again
/// in smaller parts (`fetch_in_shrinking_windows`).
pub(super) const CATCH_UP_DEADLINE_PASSED: &str = "catch_up_deadline_passed";
const CATCH_UP_HISTORY_PRUNED: &str = "catch_up_history_pruned";
const CATCH_UP_HISTORY_LOG_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TransportCatchUpReadRequest {
    schema: String,
    topology_id: String,
    frame: FramedMessage,
    auth: TransportEnvelopeAuth,
    method: String,
    params_json: String,
    nonce: String,
    sent_unix_ms: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TransportCatchUpReadResponse {
    schema: String,
    topology_id: String,
    from: String,
    request_message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// The cheap answer to "where is your chain": the chain tip record only.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TransportCatchUpTip {
    node_id: String,
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    block_height: u64,
    block_tip_hash: String,
    state_root: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TransportCatchUpBlock {
    block: BlockRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive: Option<BatchArchiveEntry>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TransportCatchUpBlocks {
    blocks: Vec<TransportCatchUpBlock>,
    /// The serving node's tip height.
    tip_height: u64,
    /// Set when the first block asked for is below what the node still holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history_starts_at: Option<u64>,
}

fn transport_catch_up_read_payload(
    topology_id: &str,
    method: &str,
    params_json: &str,
    nonce: &str,
    sent_unix_ms: u64,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(
        TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA,
        topology_id,
        method,
        params_json,
        nonce,
        sent_unix_ms,
    ))
    .map_err(|error| format!("transport catch-up read payload serialization failed: {error}"))
}

fn unix_ms_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Client: one session per peer, one connection reused for many requests.
// ---------------------------------------------------------------------------

/// Where `rpc_catch_up_call` fetches from when the source is a peer validator.
pub(super) type TransportCatchUpSource = Arc<TransportCatchUpSession>;

pub(super) struct TransportCatchUpSession {
    topology: NetworkTopology,
    local_node_id: String,
    target: String,
    /// This node's own status: the identity fields of a peer's answer to
    /// `status` are filled in from its cheap tip record.
    local_template: StatusReport,
    stream: Mutex<Option<(TcpStream, u64)>>,
    archives: Mutex<BTreeMap<(String, String), BatchArchiveEntry>>,
    pub(super) connections_opened: std::sync::atomic::AtomicU64,
    pub(super) requests_sent: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for TransportCatchUpSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TransportCatchUpSession")
            .field("local_node_id", &self.local_node_id)
            .field("target", &self.target)
            .finish()
    }
}

impl TransportCatchUpSession {
    pub(super) fn new(
        topology: NetworkTopology,
        local_node_id: String,
        target: String,
        local_template: StatusReport,
    ) -> TransportCatchUpSource {
        Arc::new(Self {
            topology,
            local_node_id,
            target,
            local_template,
            stream: Mutex::new(None),
            archives: Mutex::new(BTreeMap::new()),
            connections_opened: std::sync::atomic::AtomicU64::new(0),
            requests_sent: std::sync::atomic::AtomicU64::new(0),
        })
    }

    fn signed_request(
        &self,
        data_dir: &Path,
        method: &str,
        params: &serde_json::Value,
    ) -> Result<TransportCatchUpReadRequest, String> {
        static NONCE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let topology = &self.topology;
        let params_json = serde_json::to_string(params)
            .map_err(|error| format!("transport catch-up params serialization failed: {error}"))?;
        let sent_unix_ms = unix_ms_now();
        let nonce = postfiat_crypto_provider::hash_hex(
            "postfiat.transport.catch_up.nonce.v1",
            format!(
                "{}:{}:{}:{}:{}",
                self.local_node_id,
                self.target,
                std::process::id(),
                NONCE_COUNTER.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_nanos())
                    .unwrap_or(0)
            )
            .as_bytes(),
        );
        let payload = transport_catch_up_read_payload(
            &topology.topology_id,
            method,
            &params_json,
            &nonce,
            sent_unix_ms,
        )?;
        let frame = frame_message(
            &network_domain_from_topology(topology),
            self.local_node_id.clone(),
            Some(self.target.clone()),
            TRANSPORT_CATCH_UP_READ_TOPIC,
            &payload,
        )
        .map_err(|error| format!("transport catch-up read frame failed: {error}"))?;
        let auth = sign_transport_envelope_auth(data_dir, topology, &self.local_node_id, &frame)?;
        Ok(TransportCatchUpReadRequest {
            schema: TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA.to_string(),
            topology_id: topology.topology_id.clone(),
            frame,
            auth,
            method: method.to_string(),
            params_json,
            nonce,
            sent_unix_ms,
        })
    }

    fn exchange_on(
        stream: &mut TcpStream,
        request: &TransportCatchUpReadRequest,
        deadline: Instant,
    ) -> Result<String, String> {
        let mut line = serde_json::to_vec(request)
            .map_err(|error| format!("transport serialization failed: {error}"))?;
        if line.len() as u64 > MAX_TRANSPORT_FRAME_BYTES {
            return Err(format!(
                "transport frame exceeded {MAX_TRANSPORT_FRAME_BYTES} bytes"
            ));
        }
        line.push(b'\n');
        write_catch_up_line(stream, &line, deadline)?;
        stream
            .flush()
            .map_err(|error| format!("transport catch-up read flush failed: {error}"))?;
        read_transport_line_by(stream, deadline, "transport catch-up read response")
    }

    /// One read, on the session's connection (opened once, reused). The
    /// whole read, retries included, must finish within `timeout_ms`; a peer
    /// that is too slow is dropped so the pass can ask the next one.
    fn read(
        &self,
        data_dir: &Path,
        method: &str,
        params: serde_json::Value,
        timeout_ms: u64,
    ) -> Result<serde_json::Value, String> {
        let peer = self.topology.peer(&self.target).ok_or_else(|| {
            format!(
                "transport catch-up source `{}` is not in topology",
                self.target
            )
        })?;
        let peer_address = socket_address(&peer.host, peer.p2p_port);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        for attempt in 0..40u64 {
            let mut request = self.signed_request(data_dir, method, &params)?;
            let mut slot = self
                .stream
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let reusable = slot
                .as_ref()
                .is_some_and(|(_, used)| *used < CATCH_UP_REQUESTS_PER_CONNECTION);
            if !reusable {
                *slot = None;
            }
            let mut line = None;
            if reusable {
                let (stream, used) = slot.as_mut().expect("checked above");
                *used += 1;
                match Self::exchange_on(stream, &request, deadline) {
                    Ok(answer) => line = Some(answer),
                    Err(_) => {
                        *slot = None;
                        // Fresh nonce before reconnecting so a request already
                        // received by the server before disconnect is not
                        // refused as replayed.
                        request = self.signed_request(data_dir, method, &params)?;
                    }
                }
            }
            let line = match line {
                Some(line) => line,
                None => {
                    let mut stream = connect_catch_up_stream(&peer_address, deadline)
                        .map_err(|error| catch_up_deadline_error(deadline, error))?;
                    let left_ms = catch_up_time_left(deadline)?.as_millis().max(1) as u64;
                    set_stream_timeout(&stream, left_ms)?;
                    self.connections_opened.fetch_add(1, Ordering::Relaxed);
                    let answer = Self::exchange_on(&mut stream, &request, deadline)
                        .map_err(|error| catch_up_deadline_error(deadline, error))?;
                    *slot = Some((stream, 1));
                    answer
                }
            };
            drop(slot);
            self.requests_sent.fetch_add(1, Ordering::Relaxed);
            let response: TransportCatchUpReadResponse = match serde_json::from_str(&line) {
                Ok(response) => response,
                Err(error) => {
                    // A refusal (bad signature, say) closes the connection.
                    *self
                        .stream
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                    return Err(format!(
                        "transport catch-up read response parse failed: {error}: {}",
                        line.trim().chars().take(400).collect::<String>()
                    ));
                }
            };
            if response.schema != TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA
                || response.topology_id != self.topology.topology_id
                || response.from != self.target
                || response.request_message_id != request.frame.message_id
            {
                *self
                    .stream
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                return Err(
                    "transport catch-up read response does not answer the request".to_string(),
                );
            }
            match (response.result, response.error) {
                (Some(result), None) => return Ok(result),
                (None, Some(error)) if error.starts_with(CATCH_UP_RATE_LIMITED) => {
                    let pause = Duration::from_millis((150 * (attempt + 1)).min(1_000));
                    std::thread::sleep(pause.min(catch_up_time_left(deadline)?));
                }
                (None, Some(error)) => return Err(error),
                _ => {
                    *self
                        .stream
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                    return Err(
                        "transport catch-up read response must carry a result or an error"
                            .to_string(),
                    );
                }
            }
        }
        Err(format!(
            "{CATCH_UP_RATE_LIMITED}: `{}` kept refusing",
            self.target
        ))
    }
}

/// The time left before `deadline`, or an error once it has passed.
fn catch_up_time_left(deadline: Instant) -> Result<Duration, String> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(format!(
            "{CATCH_UP_DEADLINE_PASSED}: transport catch-up read passed its deadline"
        ));
    }
    Ok(left)
}

/// Most host-name lookups that may be running at once. A lookup that outlives
/// its request deadline keeps its thread until the resolver returns, so at
/// this many the next host-name dial fails at once instead of starting
/// another thread.
const CATCH_UP_RESOLVE_THREADS_MAX: usize = 4;

/// Host-name lookup threads still running, including those whose caller has
/// already given up on them.
static CATCH_UP_RESOLVE_THREADS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Dials `peer_address` before `deadline`. An address given as an IP is not
/// resolved; a host name is resolved on a helper thread, so a stalled resolver
/// costs the time left and no more.
fn connect_catch_up_stream(peer_address: &str, deadline: Instant) -> Result<TcpStream, String> {
    let addresses = match peer_address.parse::<std::net::SocketAddr>() {
        Ok(address) => vec![address],
        Err(_) => resolve_catch_up_host(
            peer_address,
            deadline,
            &CATCH_UP_RESOLVE_THREADS,
            |host| host.to_socket_addrs().map(|addresses| addresses.collect()),
        )?,
    };
    connect_catch_up_addresses(peer_address, &addresses, deadline)
}

/// Resolves `peer_address` with `resolve` on a helper thread counted in
/// `running`, waiting only until `deadline`.
fn resolve_catch_up_host(
    peer_address: &str,
    deadline: Instant,
    running: &'static std::sync::atomic::AtomicUsize,
    resolve: fn(&str) -> std::io::Result<Vec<std::net::SocketAddr>>,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let left = catch_up_time_left(deadline)?;
    running
        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
            (count < CATCH_UP_RESOLVE_THREADS_MAX).then_some(count + 1)
        })
        .map_err(|_| {
            format!(
                "transport catch-up read dial `{peer_address}`: {CATCH_UP_RESOLVE_THREADS_MAX} host-name lookups are still running"
            )
        })?;
    /// Releases the thread's place in `running` however the lookup ends.
    struct Running(&'static std::sync::atomic::AtomicUsize);
    impl Drop for Running {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let place = Running(running);
    let (sender, receiver) = std::sync::mpsc::channel();
    let host = peer_address.to_string();
    std::thread::Builder::new()
        .name("catch-up-resolve".to_string())
        .spawn(move || {
            let _place = place;
            let _ = sender.send(resolve(&host));
        })
        .map_err(|error| format!("transport catch-up resolve thread failed: {error}"))?;
    match receiver.recv_timeout(left) {
        Ok(Ok(addresses)) => Ok(addresses),
        Ok(Err(error)) => Err(format!(
            "transport catch-up read dial `{peer_address}` resolve failed: {error}"
        )),
        Err(_) => Err(format!(
            "{CATCH_UP_DEADLINE_PASSED}: resolving `{peer_address}` took the whole request deadline"
        )),
    }
}

/// Tries `addresses` in turn, each with the time left before `deadline`
/// (at most `TRANSPORT_CONNECT_TIMEOUT_MAX_MS`), so several stalled addresses
/// share one budget instead of each taking it whole.
fn connect_catch_up_addresses(
    peer_address: &str,
    addresses: &[std::net::SocketAddr],
    deadline: Instant,
) -> Result<TcpStream, String> {
    let mut errors = Vec::with_capacity(addresses.len());
    for address in addresses {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            errors.push(format!("{CATCH_UP_DEADLINE_PASSED} before {address}"));
            break;
        }
        let timeout = left.min(Duration::from_millis(TRANSPORT_CONNECT_TIMEOUT_MAX_MS));
        match TcpStream::connect_timeout(address, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => errors.push(format!("{address}: {error}")),
        }
    }
    if errors.is_empty() {
        return Err(format!(
            "transport catch-up read dial `{peer_address}` resolved no socket addresses"
        ));
    }
    Err(format!(
        "transport catch-up read dial `{peer_address}` failed: {}",
        errors.join("; ")
    ))
}

/// Writes `line` before `deadline`: every write waits only for the time left,
/// so a peer that drains a little now and then cannot stretch the write.
fn write_catch_up_line(stream: &mut TcpStream, line: &[u8], deadline: Instant) -> Result<(), String> {
    let mut written = 0;
    while written < line.len() {
        stream
            .set_write_timeout(Some(catch_up_time_left(deadline)?))
            .map_err(|error| format!("transport catch-up set write timeout failed: {error}"))?;
        match stream.write(&line[written..]) {
            Ok(0) => return Err("transport catch-up write failed: peer closed".to_string()),
            Ok(count) => written += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(format!("transport catch-up write failed: {error}")),
        }
    }
    Ok(())
}

/// Marks `error` when the request ran out of time, so the caller can ask for
/// a smaller window.
fn catch_up_deadline_error(deadline: Instant, error: String) -> String {
    if Instant::now() >= deadline && !error.starts_with(CATCH_UP_DEADLINE_PASSED) {
        format!("{CATCH_UP_DEADLINE_PASSED}: {error}")
    } else {
        error
    }
}

/// The slowest link a catch-up answer must still arrive over: 128 KiB/s,
/// about 1 Mbit/s. That is a slow but honest path (a congested uplink or a
/// VPN), with margin below the 320 KiB/s link that failed at the plain 5 s
/// request timeout. A peer slower than this is treated as a stalled one.
const CATCH_UP_MIN_THROUGHPUT_BYTES_PER_SECOND: u64 = 128 * 1024;

/// The whole budget of a request that carries blocks or archives: the request
/// timeout (dial, server work, first byte) plus the largest blocks answer
/// (`CATCH_UP_BLOCKS_MAX_BYTES`) at the minimum throughput, 5 s + 24 s by
/// default, never more than `VALIDATOR_CATCH_UP_TIMEOUT_MAX_MS`.
fn catch_up_transfer_budget_ms(timeout_ms: u64) -> u64 {
    let transfer_ms =
        CATCH_UP_BLOCKS_MAX_BYTES as u64 * 1_000 / CATCH_UP_MIN_THROUGHPUT_BYTES_PER_SECOND;
    timeout_ms
        .saturating_add(transfer_ms)
        .min(VALIDATOR_CATCH_UP_TIMEOUT_MAX_MS)
}

/// The three reads `rpc_catch_up_with_audit` makes, answered from a peer
/// validator: `status` from its cheap tip record, `blocks` with their archived
/// batches in one answer (kept for the `batch_archive` reads that follow).
pub(super) fn transport_catch_up_call(
    data_dir: &Path,
    source: &TransportCatchUpSession,
    method: &str,
    params: serde_json::Value,
    timeout_ms: u64,
) -> Result<serde_json::Value, String> {
    let to_value = |value: Result<serde_json::Value, serde_json::Error>| {
        value.map_err(|error| format!("transport catch-up answer serialization failed: {error}"))
    };
    match method {
        "status" => {
            let tip: TransportCatchUpTip = serde_json::from_value(source.read(
                data_dir,
                "tip",
                serde_json::json!({}),
                timeout_ms,
            )?)
            .map_err(|error| format!("transport catch-up tip parse failed: {error}"))?;
            let mut status = source.local_template.clone();
            status.node_id = tip.node_id;
            status.chain_id = tip.chain_id;
            status.genesis_hash = tip.genesis_hash;
            status.protocol_version = tip.protocol_version;
            status.block_height = tip.block_height;
            status.block_tip_hash = tip.block_tip_hash;
            status.state_root = tip.state_root;
            to_value(serde_json::to_value(status))
        }
        "blocks" => {
            let from_height = params
                .get("from_height")
                .and_then(serde_json::Value::as_u64)
                .ok_or_else(|| "transport catch-up blocks requires from_height".to_string())?;
            let limit = params
                .get("limit")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(DEFAULT_RPC_CATCH_UP_MAX_BLOCKS as u64);
            let answer: TransportCatchUpBlocks = serde_json::from_value(source.read(
                data_dir,
                "certified_blocks",
                serde_json::json!({ "from_height": from_height, "limit": limit }),
                catch_up_transfer_budget_ms(timeout_ms),
            )?)
            .map_err(|error| format!("transport catch-up blocks parse failed: {error}"))?;
            if let Some(starts_at) = answer.history_starts_at {
                return Err(format!(
                    "{CATCH_UP_HISTORY_PRUNED}: `{}` holds blocks from {starts_at} only, not {from_height} (tip_height={})",
                    source.target, answer.tip_height
                ));
            }
            let mut archives = source
                .archives
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut blocks = Vec::with_capacity(answer.blocks.len());
            for entry in answer.blocks {
                if let Some(archive) = entry.archive {
                    archives.insert(
                        (archive.batch_kind.clone(), archive.batch_id.clone()),
                        archive,
                    );
                }
                blocks.push(entry.block);
            }
            to_value(serde_json::to_value(blocks))
        }
        "batch_archive" => {
            let key = (
                params
                    .get("batch_kind")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                params
                    .get("batch_id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            );
            let cached = source
                .archives
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&key);
            match cached {
                Some(entry) => to_value(serde_json::to_value(vec![entry])),
                None => source.read(
                    data_dir,
                    "batch_archive",
                    params,
                    catch_up_transfer_budget_ms(timeout_ms),
                ),
            }
        }
        other => Err(format!(
            "transport catch-up read method `{other}` is not served"
        )),
    }
}

// ---------------------------------------------------------------------------
// Server: build the answer, close the store, then write.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct CatchUpServerState {
    seen_nonces: std::collections::HashSet<String>,
    nonce_order: std::collections::VecDeque<(String, u64)>,
    buckets: BTreeMap<String, (f64, Instant)>,
    /// An answer is being built.
    serving: bool,
    /// No answer is built before this.
    rest_until: Option<Instant>,
}

/// Releases the node's single catch-up serving slot on drop, including on unwind.
struct CatchUpServingGuard {
    data_dir: PathBuf,
}

impl Drop for CatchUpServingGuard {
    fn drop(&mut self) {
        end_catch_up_serving(&self.data_dir);
    }
}

/// Takes the node's one catch-up serving slot, or says to come back later.
fn begin_catch_up_serving(data_dir: &Path) -> Result<CatchUpServingGuard, String> {
    let state = catch_up_server_state(data_dir);
    let mut state = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.serving || state.rest_until.is_some_and(|until| Instant::now() < until) {
        return Err(format!(
            "{CATCH_UP_RATE_LIMITED}: busy, retry after the store has rested"
        ));
    }
    state.serving = true;
    Ok(CatchUpServingGuard {
        data_dir: data_dir.to_path_buf(),
    })
}

fn end_catch_up_serving(data_dir: &Path) {
    let state = catch_up_server_state(data_dir);
    let mut state = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.serving = false;
    state.rest_until = Some(Instant::now() + Duration::from_millis(CATCH_UP_STORE_REST_MS));
}

fn catch_up_server_state(data_dir: &Path) -> Arc<Mutex<CatchUpServerState>> {
    static STATES: std::sync::OnceLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<CatchUpServerState>>>>> =
        std::sync::OnceLock::new();
    let mut states = STATES
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(states.entry(data_dir.to_path_buf()).or_default())
}

/// Freshness, replay, serving-slot availability and the per-peer rate. Err is
/// the refusal sent back. Busy refusals during the store rest window do not
/// consume the peer's rate-limit tokens.
fn admit_catch_up_request(
    data_dir: &Path,
    request: &TransportCatchUpReadRequest,
) -> Result<(), String> {
    let now_ms = unix_ms_now();
    if now_ms.abs_diff(request.sent_unix_ms) > CATCH_UP_REQUEST_MAX_SKEW_MS {
        return Err(format!(
            "catch_up_request_stale: sent at {} ms, now {now_ms} ms",
            request.sent_unix_ms
        ));
    }
    if request.nonce.len() != 96 || !request.nonce.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("catch_up_request_bad_nonce".to_string());
    }
    let state = catch_up_server_state(data_dir);
    let mut state = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Forget nonces past the freshness window; a replay of one is stale anyway.
    while state
        .nonce_order
        .front()
        .is_some_and(|(_, sent)| now_ms.saturating_sub(*sent) > 2 * CATCH_UP_REQUEST_MAX_SKEW_MS)
        || state.nonce_order.len() >= CATCH_UP_SEEN_NONCES_MAX
    {
        if let Some((nonce, _)) = state.nonce_order.pop_front() {
            state.seen_nonces.remove(&nonce);
        }
    }
    if !state.seen_nonces.insert(request.nonce.clone()) {
        return Err("catch_up_request_replayed".to_string());
    }
    state
        .nonce_order
        .push_back((request.nonce.clone(), request.sent_unix_ms));
    let now = Instant::now();
    if state.serving || state.rest_until.is_some_and(|until| now < until) {
        return Err(format!(
            "{CATCH_UP_RATE_LIMITED}: busy, retry after the store has rested"
        ));
    }
    let (tokens, last) = state
        .buckets
        .entry(request.frame.from.clone())
        .or_insert((CATCH_UP_RATE_BURST, now));
    *tokens = (*tokens + now.duration_since(*last).as_secs_f64() * CATCH_UP_RATE_PER_SECOND)
        .min(CATCH_UP_RATE_BURST);
    *last = now;
    if *tokens < 1.0 {
        return Err(format!(
            "{CATCH_UP_RATE_LIMITED}: more than {CATCH_UP_RATE_PER_SECOND} requests per second from `{}`",
            request.frame.from
        ));
    }
    *tokens -= 1.0;
    Ok(())
}

/// The validator service side. Returns the answer line to write once the
/// caller has closed its store. Err is a request that fails validation (not
/// signed by a validator of the topology, say); it is refused like any other
/// bad envelope.
pub(super) fn transport_catch_up_read_answer(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
) -> Result<String, String> {
    let request: TransportCatchUpReadRequest = serde_json::from_str(line)
        .map_err(|error| format!("transport catch-up read request parse failed: {error}"))?;
    if request.schema != TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA
        || request.topology_id != topology.topology_id
        || request.frame.topic != TRANSPORT_CATCH_UP_READ_TOPIC
        || request.frame.to.as_deref() != Some(local_status.node_id.as_str())
        || request.frame.from == local_status.node_id
        || topology.peer(&request.frame.from).is_none()
    {
        return Err("transport catch-up read request has invalid canonical fields".to_string());
    }
    let payload = transport_catch_up_read_payload(
        &request.topology_id,
        &request.method,
        &request.params_json,
        &request.nonce,
        request.sent_unix_ms,
    )?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &request.frame,
        &payload,
    ) {
        return Err("transport catch-up read request payload binding mismatch".to_string());
    }
    validate_transport_envelope_auth(Some(&request.auth), data_dir, topology, &request.frame)?;

    let outcome = admit_catch_up_request(data_dir, &request)
        .and_then(|()| begin_catch_up_serving(data_dir))
        .and_then(|_serving_guard| {
            // The store is held only while the answer is built.
            postfiat_node::hold_transactional_store(data_dir).and_then(|lease| {
                let answer = serve_transport_catch_up_read(
                    data_dir,
                    &local_status.node_id,
                    &request.method,
                    &request.params_json,
                );
                drop(lease);
                answer
            })
        });
    let mut response = TransportCatchUpReadResponse {
        schema: TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        from: local_status.node_id.clone(),
        request_message_id: request.frame.message_id.clone(),
        result: None,
        error: None,
    };
    match outcome {
        Ok(result) => response.result = Some(result),
        Err(error) => response.error = Some(error),
    }
    let mut encoded = serde_json::to_string(&response).map_err(|error| {
        format!("transport catch-up read response serialization failed: {error}")
    })?;
    if encoded.len() as u64 > MAX_TRANSPORT_FRAME_BYTES {
        // The caller halves its window on this code, as it does for rpc-serve.
        response.result = None;
        response.error = Some(format!(
            "rpc_response_too_large: catch-up `{}` answer of {} bytes exceeds {MAX_TRANSPORT_FRAME_BYTES}",
            request.method,
            encoded.len()
        ));
        encoded = serde_json::to_string(&response).map_err(|error| {
            format!("transport catch-up read response serialization failed: {error}")
        })?;
    }
    Ok(encoded)
}

fn serve_transport_catch_up_read(
    data_dir: &Path,
    local_node_id: &str,
    method: &str,
    params_json: &str,
) -> Result<serde_json::Value, String> {
    let params: serde_json::Value = serde_json::from_str(params_json)
        .map_err(|error| format!("transport catch-up read params parse failed: {error}"))?;
    let to_value = |value: Result<serde_json::Value, serde_json::Error>| {
        value.map_err(|error| format!("transport catch-up read serialization failed: {error}"))
    };
    let store = postfiat_storage::NodeStore::new(data_dir);
    match method {
        "tip" => {
            let tip = store
                .read_chain_tip()
                .map_err(|error| format!("transport catch-up tip failed: {error}"))?;
            to_value(serde_json::to_value(TransportCatchUpTip {
                node_id: local_node_id.to_string(),
                chain_id: tip.chain_id,
                genesis_hash: tip.genesis_hash,
                protocol_version: tip.protocol_version,
                block_height: tip.height,
                block_tip_hash: tip.block_hash,
                state_root: tip.state_root,
            }))
        }
        "certified_blocks" => {
            let from_height = params
                .get("from_height")
                .and_then(serde_json::Value::as_u64)
                .filter(|height| *height > 0)
                .ok_or_else(|| "transport catch-up blocks requires from_height".to_string())?;
            let limit = params
                .get("limit")
                .and_then(serde_json::Value::as_u64)
                .map(|limit| usize::try_from(limit).unwrap_or(usize::MAX))
                .unwrap_or(DEFAULT_RPC_CATCH_UP_MAX_BLOCKS)
                .clamp(1, DEFAULT_RPC_CATCH_UP_MAX_BLOCKS);
            let tip_height = store
                .read_chain_tip()
                .map_err(|error| format!("transport catch-up tip failed: {error}"))?
                .height;
            let window = store
                .read_blocks_window(Some(from_height), limit)
                .map_err(|error| format!("transport catch-up blocks failed: {error}"))?;
            let history_starts_at = (from_height <= tip_height
                && window
                    .first()
                    .is_none_or(|block| block.header.height > from_height))
            .then(|| {
                window
                    .first()
                    .map(|block| block.header.height)
                    .unwrap_or(tip_height + 1)
            });
            if history_starts_at.is_some() {
                return to_value(serde_json::to_value(TransportCatchUpBlocks {
                    blocks: Vec::new(),
                    tip_height,
                    history_starts_at,
                }));
            }
            let transactional = store
                .transactional_storage_active()
                .map_err(|error| format!("transport catch-up storage mode failed: {error}"))?;
            // The JSON store keeps the archive in one file: read it once.
            let legacy_archive =
                if transactional || window.is_empty() {
                    None
                } else {
                    Some(store.read_batch_archive().map_err(|error| {
                        format!("transport catch-up archive read failed: {error}")
                    })?)
                };
            let mut blocks = Vec::with_capacity(window.len());
            let mut bytes = 0usize;
            for block in window {
                let archive = match legacy_archive.as_ref() {
                    Some(archive) => archive
                        .find(&block.header.batch_kind, &block.header.batch_id)
                        .cloned(),
                    None => store
                        .transactional_store()
                        .map_err(|error| format!("transport catch-up store open failed: {error}"))?
                        .archived_batch(&block.header.batch_kind, &block.header.batch_id)
                        .map_err(|error| {
                            format!("transport catch-up archive read failed: {error}")
                        })?,
                };
                let entry = TransportCatchUpBlock { block, archive };
                bytes = bytes.saturating_add(
                    serde_json::to_vec(&entry)
                        .map_err(|error| {
                            format!("transport catch-up block encode failed: {error}")
                        })?
                        .len(),
                );
                if !blocks.is_empty() && bytes > CATCH_UP_BLOCKS_MAX_BYTES {
                    break;
                }
                blocks.push(entry);
            }
            to_value(serde_json::to_value(TransportCatchUpBlocks {
                blocks,
                tip_height,
                history_starts_at,
            }))
        }
        "batch_archive" => {
            let batch_kind = params
                .get("batch_kind")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| {
                    "transport catch-up batch_archive requires batch_kind".to_string()
                })?;
            let batch_id = params
                .get("batch_id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "transport catch-up batch_archive requires batch_id".to_string())?;
            let transactional = store
                .transactional_storage_active()
                .map_err(|error| format!("transport catch-up storage mode failed: {error}"))?;
            let entries = if transactional {
                store
                    .transactional_store()
                    .map_err(|error| format!("transport catch-up store open failed: {error}"))?
                    .archived_batch(batch_kind, batch_id)
                    .map_err(|error| format!("transport catch-up archive read failed: {error}"))?
                    .into_iter()
                    .collect::<Vec<_>>()
            } else {
                store
                    .read_batch_archive()
                    .map_err(|error| format!("transport catch-up archive read failed: {error}"))?
                    .find(batch_kind, batch_id)
                    .cloned()
                    .into_iter()
                    .collect()
            };
            to_value(serde_json::to_value(entries))
        }
        other => Err(format!(
            "transport catch-up read method `{other}` is not served"
        )),
    }
}

/// A signed request line, for a test client that sends requests and does
/// not read the answers (a slow or stalled reader).
#[cfg(all(test, target_os = "linux"))]
pub(super) fn signed_catch_up_request_line_for_test(
    session: &TransportCatchUpSession,
    data_dir: &Path,
    method: &str,
    params: serde_json::Value,
) -> Result<String, String> {
    let request = session.signed_request(data_dir, method, &params)?;
    serde_json::to_string(&request).map_err(|error| error.to_string())
}

#[cfg(test)]
pub(super) fn serve_transport_catch_up_read_for_review(
    data_dir: &Path,
    method: &str,
    params_json: &str,
) -> Result<serde_json::Value, String> {
    serve_transport_catch_up_read(data_dir, "test", method, params_json)
}

// ---------------------------------------------------------------------------
// When to catch up: one signal per data directory in this process.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct CatchUpPending {
    requested: bool,
    not_before: Option<Instant>,
}

#[derive(Default)]
struct ValidatorCatchUpSignal {
    pending: Mutex<CatchUpPending>,
    wake: std::sync::Condvar,
    /// Raised by each new worker; an older worker sees it and stops.
    generation: std::sync::atomic::AtomicU64,
    /// One pass at a time, whichever worker runs it.
    pass_lock: Mutex<()>,
    in_progress: std::sync::atomic::AtomicBool,
    highest_seen_height: std::sync::atomic::AtomicU64,
    applied_blocks: std::sync::atomic::AtomicU64,
    completed_passes: std::sync::atomic::AtomicU64,
    rotation: std::sync::atomic::AtomicU64,
    history_unavailable_from: Mutex<Option<u64>>,
    last_history_log: Mutex<Option<Instant>>,
}

fn validator_catch_up_signal(data_dir: &Path) -> Arc<ValidatorCatchUpSignal> {
    static SIGNALS: std::sync::OnceLock<Mutex<BTreeMap<PathBuf, Arc<ValidatorCatchUpSignal>>>> =
        std::sync::OnceLock::new();
    let mut signals = SIGNALS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(signals.entry(data_dir.to_path_buf()).or_default())
}

fn schedule_validator_catch_up(data_dir: &Path, delay: Duration) {
    let signal = validator_catch_up_signal(data_dir);
    let due = Instant::now() + delay;
    let mut pending = signal
        .pending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    pending.not_before = Some(match pending.not_before {
        Some(existing) if pending.requested => existing.min(due),
        _ => due,
    });
    pending.requested = true;
    drop(pending);
    signal.wake.notify_all();
}

/// Asks the validator service of `data_dir` to pull missing blocks from its
/// peers now. Kept until a service runs it, so a service started later acts
/// on it.
pub(super) fn request_validator_catch_up(data_dir: &Path) {
    schedule_validator_catch_up(data_dir, Duration::ZERO);
}

/// This node was asked about block `seen_height` (a vote, a proposal or a
/// pushed block). If that is above its tip + 1 it lacks a parent, and it
/// pulls after `VALIDATOR_CATCH_UP_GRACE_MS` unless the block arrives first.
/// Does not latch `highest_seen_height` from an unverified single-peer claim:
/// `highest_seen_height` is reconciled from peers during catch-up so one
/// Byzantine validator cannot wedge `validator_catch_up_state().current`.
/// Never fails the caller.
pub(super) fn nudge_validator_catch_up(data_dir: &Path, seen_height: u64) {
    let behind = postfiat_storage::NodeStore::new(data_dir)
        .read_chain_tip()
        .is_ok_and(|tip| seen_height > tip.height.saturating_add(1));
    if behind {
        schedule_validator_catch_up(data_dir, Duration::from_millis(VALIDATOR_CATCH_UP_GRACE_MS));
    }
}

/// What the validator block loop asks before it proposes or signs a timeout.
/// Not called in this crate yet: the loop is pull request #374.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(super) struct ValidatorCatchUpState {
    /// A pull is running or waiting to run.
    pub(super) in_progress: bool,
    pub(super) local_height: u64,
    /// The highest peer-supported height observed during catch-up (or the local tip).
    pub(super) highest_seen_height: u64,
    /// No pull pending, history is available, and the local tip is within one
    /// block of the highest peer-supported height.
    pub(super) current: bool,
    /// Set when no peer still holds the next block this node needs.
    pub(super) history_unavailable_from: Option<u64>,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn validator_catch_up_state(data_dir: &Path) -> ValidatorCatchUpState {
    let signal = validator_catch_up_signal(data_dir);
    let pending = signal
        .pending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .requested;
    let in_progress = pending || signal.in_progress.load(Ordering::Acquire);
    let local_height = postfiat_storage::NodeStore::new(data_dir)
        .read_chain_tip()
        .map(|tip| tip.height)
        .unwrap_or(0);
    let highest_seen_height = signal.highest_seen_height.load(Ordering::Acquire);
    let history_unavailable_from = {
        let mut unavailable = signal
            .history_unavailable_from
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if unavailable.is_some_and(|missing| local_height >= missing) {
            *unavailable = None;
        }
        *unavailable
    };
    ValidatorCatchUpState {
        in_progress,
        local_height,
        highest_seen_height,
        current: !in_progress
            && history_unavailable_from.is_none()
            && local_height.saturating_add(1) >= highest_seen_height,
        history_unavailable_from,
    }
}

#[cfg(test)]
pub(super) fn validator_catch_up_applied_blocks_for_test(data_dir: &Path) -> u64 {
    validator_catch_up_signal(data_dir)
        .applied_blocks
        .load(Ordering::Acquire)
}

/// Clears `in_progress` and increments `completed_passes` even if a catch-up
/// pass unwinds.
struct CatchUpInProgressGuard {
    signal: Arc<ValidatorCatchUpSignal>,
}

impl Drop for CatchUpInProgressGuard {
    fn drop(&mut self) {
        self.signal.completed_passes.fetch_add(1, Ordering::AcqRel);
        self.signal.in_progress.store(false, Ordering::Release);
    }
}
pub(super) struct ValidatorCatchUpWorker {
    stop: Arc<std::sync::atomic::AtomicBool>,
    signal: Arc<ValidatorCatchUpSignal>,
}

impl ValidatorCatchUpWorker {
    pub(super) fn start(
        data_dir: PathBuf,
        topology: NetworkTopology,
        local_node_id: String,
        work_root: PathBuf,
        timeout_ms: u64,
        catch_up_on_start: bool,
    ) -> Result<Self, String> {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let signal = validator_catch_up_signal(&data_dir);
        let generation = signal.generation.fetch_add(1, Ordering::AcqRel) + 1;
        signal.wake.notify_all();
        if catch_up_on_start {
            request_validator_catch_up(&data_dir);
        }
        let thread_stop = Arc::clone(&stop);
        let thread_signal = Arc::clone(&signal);
        let timeout_ms = timeout_ms.clamp(1, VALIDATOR_CATCH_UP_TIMEOUT_MAX_MS);
        std::thread::Builder::new()
            .name(format!(
                "validator-catch-up-{}",
                transport_artifact_component(&local_node_id)
            ))
            .spawn(move || {
                let stopped = || {
                    thread_stop.load(Ordering::Acquire)
                        || thread_signal.generation.load(Ordering::Acquire) != generation
                };
                loop {
                    {
                        let mut pending = thread_signal
                            .pending
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        loop {
                            if stopped() {
                                return;
                            }
                            let now = Instant::now();
                            let due = pending.requested
                                && pending.not_before.is_none_or(|due| due <= now);
                            if due {
                                break;
                            }
                            let wait = pending
                                .not_before
                                .filter(|_| pending.requested)
                                .map(|due| due.saturating_duration_since(now))
                                .unwrap_or(Duration::from_millis(500))
                                .clamp(Duration::from_millis(1), Duration::from_millis(500));
                            pending = thread_signal
                                .wake
                                .wait_timeout(pending, wait)
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .0;
                        }
                        pending.requested = false;
                        pending.not_before = None;
                        // Set in_progress while still holding `pending` so
                        // `validator_catch_up_state` never sees a gap between
                        // `pending.requested == false` and `in_progress == true`.
                        thread_signal.in_progress.store(true, Ordering::Release);
                    }
                    let _in_progress_guard = CatchUpInProgressGuard {
                        signal: Arc::clone(&thread_signal),
                    };
                    let _pass = thread_signal
                        .pass_lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    for _ in 0..VALIDATOR_CATCH_UP_MAX_PASSES {
                        if stopped() {
                            break;
                        }
                        match validator_pull_catch_up_pass(
                            &data_dir,
                            &topology,
                            &local_node_id,
                            &work_root,
                            timeout_ms,
                            &thread_signal,
                        ) {
                            Ok(pass) => {
                                if !pass.errors.is_empty() {
                                    eprintln!(
                                        "validator catch-up `{local_node_id}`: {}",
                                        pass.errors.join("; ")
                                    );
                                }
                                if pass.applied_blocks == 0 {
                                    break;
                                }
                            }
                            Err(error) => {
                                eprintln!("validator catch-up `{local_node_id}` failed: {error}");
                                break;
                            }
                        }
                    }
                    drop(_in_progress_guard);
                }
            })
            .map_err(|error| format!("validator catch-up thread spawn failed: {error}"))?;
        Ok(Self { stop, signal })
    }
}

impl Drop for ValidatorCatchUpWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.signal.wake.notify_all();
    }
}

#[derive(Debug, Default)]
pub(super) struct ValidatorCatchUpPass {
    pub(super) applied_blocks: u64,
    pub(super) errors: Vec<String>,
    pub(super) connections_opened: u64,
    pub(super) requests_sent: u64,
    #[cfg(test)]
    pub(super) history_unavailable_log: Option<String>,
}

/// Pulls from the peers in turn, a window of at most
/// `DEFAULT_RPC_CATCH_UP_MAX_BLOCKS` from each, starting at a rotating peer,
/// so a long pull is spread over all of them. One connection per peer.
fn validator_pull_catch_up_pass(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_node_id: &str,
    work_root: &Path,
    timeout_ms: u64,
    signal: &ValidatorCatchUpSignal,
) -> Result<ValidatorCatchUpPass, String> {
    static WORK_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let local_template = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| format!("validator catch-up local status failed: {error}"))?;
    let mut seen_peers = BTreeSet::new();
    let peers = topology
        .peers
        .iter()
        .filter(|peer| peer.node_id != local_node_id)
        .filter(|peer| seen_peers.insert(peer.node_id.as_str()))
        .map(|peer| peer.node_id.clone())
        .collect::<Vec<_>>();
    if !topology
        .peers
        .iter()
        .any(|peer| peer.node_id == local_node_id)
    {
        return Err(format!(
            "validator catch-up: `{local_node_id}` is not in topology"
        ));
    }
    let sessions = peers
        .iter()
        .map(|peer| {
            (
                peer.clone(),
                TransportCatchUpSession::new(
                    topology.clone(),
                    local_node_id.to_string(),
                    peer.clone(),
                    local_template.clone(),
                ),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut pass = ValidatorCatchUpPass::default();
    let mut done = BTreeSet::new();
    let mut pruned = Vec::new();
    let mut non_pruned_error_peers = BTreeSet::new();
    let mut peer_heights = BTreeMap::<String, u64>::new();
    let mut next = signal.rotation.fetch_add(1, Ordering::Relaxed) as usize;
    while done.len() < peers.len() {
        let candidates = peers
            .iter()
            .filter(|peer| !done.contains(*peer))
            .collect::<Vec<_>>();
        let peer = candidates[next % candidates.len()].clone();
        next = next.wrapping_add(1);
        let work_dir = work_root.join(format!(
            "{}-{}-{}",
            transport_artifact_component(&peer),
            std::process::id(),
            WORK_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let topology_peer = topology
            .peer(&peer)
            .ok_or_else(|| format!("peer `{peer}` left the topology"))?;
        let result = rpc_catch_up_follow(RpcCatchUpOptions {
            data_dir: data_dir.to_path_buf(),
            source_host: topology_peer.host.clone(),
            source_rpc_port: topology_peer.p2p_port,
            work_dir: work_dir.clone(),
            max_blocks: DEFAULT_RPC_CATCH_UP_MAX_BLOCKS,
            timeout_ms,
            transport_source: Some(Arc::clone(&sessions[&peer])),
        });
        let _ = std::fs::remove_dir_all(&work_dir);
        match result {
            Ok(report) => {
                let applied = report
                    .get("applied_count")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                pass.applied_blocks = pass.applied_blocks.saturating_add(applied);
                signal.applied_blocks.fetch_add(applied, Ordering::AcqRel);
                if let Some(height) = report
                    .get("source_height")
                    .and_then(serde_json::Value::as_u64)
                {
                    peer_heights.insert(peer.clone(), height);
                }
                if report.get("more_available") != Some(&serde_json::Value::Bool(true)) {
                    done.insert(peer);
                }
            }
            Err(error) => {
                if error.contains(CATCH_UP_HISTORY_PRUNED) {
                    pruned.push(peer.clone());
                    if let Some(tip) = error
                        .rsplit_once("tip_height=")
                        .and_then(|(_, rest)| rest.trim_end_matches(')').parse::<u64>().ok())
                    {
                        peer_heights.insert(peer.clone(), tip);
                    }
                } else {
                    non_pruned_error_peers.insert(peer.clone());
                }
                pass.errors.push(format!("from `{peer}`: {error}"));
                done.insert(peer);
            }
        }
    }
    for session in sessions.values() {
        pass.connections_opened += session.connections_opened.load(Ordering::Relaxed);
        pass.requests_sent += session.requests_sent.load(Ordering::Relaxed);
    }
    let local_height = postfiat_storage::NodeStore::new(data_dir)
        .read_chain_tip()
        .map(|tip| tip.height)
        .unwrap_or(0);
    if pass.applied_blocks > 0 {
        crate::validator_loop::note_tip_height_observed(data_dir, local_height);
    }
    // f and the peers that count come from the trusted active validator set
    // that certifies this node's next block, never from the address book: a
    // partial topology must not lower f, and a peer that is not an active
    // validator corroborates nothing. Missing peers leave too little evidence;
    // they never lower f. Without the active set nothing counts.
    let (byzantine_fault_tolerance, eligible) =
        match catch_up_active_peers(data_dir, local_height, local_node_id) {
            Ok(found) => found,
            Err(error) => {
                pass.errors.push(error);
                (usize::MAX, BTreeSet::new())
            }
        };
    // Reconcile `highest_seen_height` from peer responses using the (f + 1)-th
    // highest height reported by distinct active validators, so up to f
    // Byzantine validators cannot wedge `validator_catch_up_state().current =
    // false` with a bogus height.
    let mut reported_heights = peer_heights
        .iter()
        .filter(|(peer, _)| eligible.contains(peer.as_str()))
        .map(|(_, height)| *height)
        .collect::<Vec<_>>();
    reported_heights.sort_unstable_by(|a, b| b.cmp(a));
    let supported_peer_height = reported_heights
        .get(byzantine_fault_tolerance)
        .copied()
        .unwrap_or(local_height);
    signal
        .highest_seen_height
        .store(supported_peer_height.max(local_height), Ordering::Release);
    // Stranded by the same rule: f + 1 distinct active validators (so at
    // least one honest one) say they are ahead of this node and no longer
    // hold its next block, the supported height is above the local tip,
    // nothing was applied, and at most f active validators failed with a
    // transient/unreachable/mixed-version error (so non-active topology
    // entries and up to f offline or Byzantine active validators cannot
    // suppress genuine stranding, while a broad outage of > f active peers
    // still suppresses it). A peer at this node's tip says nothing about
    // missing history.
    let pruned_ahead_peers = pruned
        .iter()
        .filter(|peer| eligible.contains(peer.as_str()))
        .filter(|peer| {
            peer_heights
                .get(*peer)
                .is_some_and(|height| *height > local_height)
        })
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let active_other_errors = non_pruned_error_peers
        .iter()
        .filter(|peer| eligible.contains(peer.as_str()))
        .count();
    let stranded = pass.applied_blocks == 0
        && pruned_ahead_peers.len() > byzantine_fault_tolerance
        && supported_peer_height > local_height
        && active_other_errors <= byzantine_fault_tolerance;
    let mut unavailable = signal
        .history_unavailable_from
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if stranded {
        let missing = local_height + 1;
        *unavailable = Some(missing);
        let mut last_log = signal
            .last_history_log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last_log.is_none_or(|at| at.elapsed() >= CATCH_UP_HISTORY_LOG_INTERVAL) {
            *last_log = Some(Instant::now());
            let message =
                format_history_unavailable_log(local_node_id, missing, &pruned_ahead_peers);
            eprintln!("{message}");
            #[cfg(test)]
            {
                pass.history_unavailable_log = Some(message);
            }
        }
    } else if pass.applied_blocks > 0
        || pass.errors.is_empty()
        || unavailable.is_some_and(|missing| local_height >= missing)
    {
        *unavailable = None;
    }
    Ok(pass)
}

fn format_history_unavailable_log(
    local_node_id: &str,
    missing: u64,
    pruned_ahead_peers: &[String],
) -> String {
    format!(
        "ERROR validator catch-up `{local_node_id}`: no peer still holds block {missing} (history pruned on {}). This validator cannot catch up by pulling. Restore it from the signed snapshot: docs/runbooks/signed-validator-snapshot-recovery.md",
        pruned_ahead_peers.join(", ")
    )
}

/// The fault bound f of the active validator set that certifies the block
/// after `local_height`, and that set's ids other than this node's.
fn catch_up_active_peers(
    data_dir: &Path,
    local_height: u64,
    local_node_id: &str,
) -> Result<(usize, BTreeSet<String>), String> {
    let next = local_height.saturating_add(1);
    let active = postfiat_node::active_validator_ids_for_block(data_dir, next)
        .map_err(|error| format!("validator catch-up: active validator set at {next}: {error}"))?;
    let fault_tolerance = postfiat_ordering_fast::bft_fault_tolerance(active.len())
        .map_err(|error| format!("validator catch-up: active validator set at {next}: {error}"))?;
    Ok((
        fault_tolerance,
        active
            .into_iter()
            .filter(|id| id != local_node_id)
            .collect(),
    ))
}

#[cfg(test)]
mod admission_tests {
    use super::*;

    fn request(from: &str, nonce: &str, sent_unix_ms: u64) -> TransportCatchUpReadRequest {
        TransportCatchUpReadRequest {
            schema: TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA.to_string(),
            topology_id: "test".to_string(),
            frame: FramedMessage {
                message_id: "m".to_string(),
                from: from.to_string(),
                to: Some("validator-0".to_string()),
                topic: TRANSPORT_CATCH_UP_READ_TOPIC.to_string(),
                payload_hash: "h".to_string(),
                payload_len: 0,
            },
            auth: TransportEnvelopeAuth {
                schema: String::new(),
                signer: from.to_string(),
                algorithm_id: String::new(),
                public_key_hex: String::new(),
                signature_hex: String::new(),
            },
            method: "tip".to_string(),
            params_json: "{}".to_string(),
            nonce: nonce.to_string(),
            sent_unix_ms,
        }
    }

    fn nonce(index: u64) -> String {
        format!("{index:0>96x}")
    }

    /// A signed request is still refused when stale, replayed, or past the
    /// per-peer rate; another peer keeps its own allowance.
    #[test]
    fn catch_up_requests_are_refused_when_stale_replayed_or_too_frequent() {
        let data_dir = std::env::temp_dir().join(format!(
            "postfiat-catch-up-admission-{}-{}",
            std::process::id(),
            unix_ms_now()
        ));
        let now = unix_ms_now();
        let stale = admit_catch_up_request(
            &data_dir,
            &request(
                "validator-1",
                &nonce(1),
                now - 10 * CATCH_UP_REQUEST_MAX_SKEW_MS,
            ),
        )
        .unwrap_err();
        assert!(stale.starts_with("catch_up_request_stale"), "{stale}");
        let fresh = request("validator-1", &nonce(2), now);
        admit_catch_up_request(&data_dir, &fresh).expect("a fresh request");
        let replayed = admit_catch_up_request(&data_dir, &fresh).unwrap_err();
        assert_eq!(replayed, "catch_up_request_replayed");
        let mut admitted = 1;
        let mut refusal = None;
        for index in 3..400 {
            match admit_catch_up_request(&data_dir, &request("validator-1", &nonce(index), now)) {
                Ok(()) => admitted += 1,
                Err(error) => {
                    refusal = Some(error);
                    break;
                }
            }
        }
        let refusal = refusal.expect("the rate limit must refuse a burst");
        assert!(refusal.starts_with(CATCH_UP_RATE_LIMITED), "{refusal}");
        assert!(
            admitted <= CATCH_UP_RATE_BURST as usize + 5,
            "{admitted} admitted"
        );
        admit_catch_up_request(&data_dir, &request("validator-2", &nonce(1_000), now))
            .expect("another peer has its own allowance");
    }

    /// An unverified single-peer nudge with u64::MAX must never poison
    /// `highest_seen_height`, and `CatchUpServingGuard` must release `serving`
    /// even if the serving closure unwinds.
    #[test]
    fn single_peer_nudge_never_poisons_height_and_serving_guard_unwinds() {
        let data_dir = std::env::temp_dir().join(format!(
            "postfiat-catch-up-hardening-{}-{}",
            std::process::id(),
            unix_ms_now()
        ));
        nudge_validator_catch_up(&data_dir, u64::MAX);
        let state = validator_catch_up_state(&data_dir);
        assert_eq!(state.highest_seen_height, 0);
        assert!(state.current, "{state:?}");

        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = begin_catch_up_serving(&data_dir).expect("acquire serving slot");
            panic!("simulated serving panic");
        }));
        assert!(unwind.is_err());
        let server_state = catch_up_server_state(&data_dir);
        let locked = server_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            !locked.serving,
            "serving slot must be released when guard drops on unwind"
        );
    }
}

#[cfg(test)]
mod stranded_population_tests {
    use super::*;

    #[derive(Clone, Copy)]
    enum MockPeerBehavior {
        /// Claims `tip = 100` and pruned history (`tip_height = 100, history_starts_at = 101`).
        PrunedAhead,
        /// Claims `tip = 100` on status, then returns a pruned response whose `tip_height`
        /// is not ahead of local height (`tip_height = 0, history_starts_at = 1`).
        PrunedNotAhead,
        /// Returns a non-pruned transient error.
        TransientError,
    }

    fn spawn_mock_peer(
        topology: &mut NetworkTopology,
        local: &StatusReport,
        peer_id: &str,
        behavior: MockPeerBehavior,
    ) -> std::thread::JoinHandle<()> {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        let mut updated = false;
        for entry in &mut topology.peers {
            if entry.node_id == peer_id {
                entry.p2p_port = port;
                updated = true;
            }
        }
        assert!(updated, "peer `{peer_id}` in topology");
        let mut tip = serde_json::to_value(local).expect("tip");
        tip["node_id"] = serde_json::json!(peer_id);
        tip["block_height"] = serde_json::json!(100);
        let node_id = peer_id.to_string();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let requests = match behavior {
                MockPeerBehavior::TransientError => 1,
                MockPeerBehavior::PrunedAhead | MockPeerBehavior::PrunedNotAhead => 2,
            };
            for _ in 0..requests {
                let Ok(line) = read_transport_line(&stream, "catch-up request") else {
                    return;
                };
                let request: serde_json::Value = serde_json::from_str(&line).expect("request");
                let response = match behavior {
                    MockPeerBehavior::TransientError => serde_json::json!({
                        "schema": TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA,
                        "topology_id": request["topology_id"],
                        "from": node_id,
                        "request_message_id": request["frame"]["message_id"],
                        "error": "peer_unavailable",
                    }),
                    MockPeerBehavior::PrunedAhead | MockPeerBehavior::PrunedNotAhead => {
                        let result = if request["method"] == "tip" {
                            tip.clone()
                        } else if matches!(behavior, MockPeerBehavior::PrunedAhead) {
                            serde_json::json!({
                                "blocks": [],
                                "tip_height": 100,
                                "history_starts_at": 101,
                            })
                        } else {
                            serde_json::json!({
                                "blocks": [],
                                "tip_height": 0,
                                "history_starts_at": 1,
                            })
                        };
                        serde_json::json!({
                            "schema": TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA,
                            "topology_id": request["topology_id"],
                            "from": node_id,
                            "request_message_id": request["frame"]["message_id"],
                            "result": result,
                        })
                    }
                };
                let _ = writeln!(stream, "{response}");
            }
        })
    }

    fn init_mock_node(chain_validators: u32) -> (PathBuf, PathBuf, StatusReport) {
        static RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "postfiat-stranded-population-{}-{}",
            std::process::id(),
            RUN.fetch_add(1, Ordering::Relaxed)
        ));
        let dir = root.join("validator-0");
        init_consensus_v2(InitConsensusV2Options {
            data_dir: dir.clone(),
            chain_id: "postfiat-stranded-population-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: chain_validators,
            activation_height: 1,
            storage_activation_height: None,
        })
        .expect("init");
        let local = status(NodeOptions {
            data_dir: dir.clone(),
        })
        .expect("status");
        (root, dir, local)
    }

    fn run_mock_pass(
        chain_validators: u32,
        topology_size: u32,
        peer_specs: &[(&str, MockPeerBehavior)],
        duplicate_peers: &[&str],
    ) -> (ValidatorCatchUpPass, Option<u64>) {
        let (root, dir, local) = init_mock_node(chain_validators);
        let mut topology = postfiat_network::local_topology(
            NetworkDomain {
                chain_id: local.chain_id.clone(),
                genesis_hash: local.genesis_hash.clone(),
                protocol_version: local.protocol_version,
            },
            topology_size,
            20_000,
        )
        .expect("topology");
        let peer_ids = peer_specs
            .iter()
            .map(|(peer_id, _)| *peer_id)
            .collect::<Vec<_>>();
        topology.peers.retain(|peer| {
            peer.node_id == "validator-0" || peer_ids.contains(&peer.node_id.as_str())
        });
        for dup in duplicate_peers {
            let entry = topology
                .peers
                .iter()
                .find(|peer| peer.node_id == *dup)
                .expect("duplicate peer in topology")
                .clone();
            topology.peers.push(entry);
        }
        let mut peers = Vec::new();
        for (peer_id, behavior) in peer_specs {
            peers.push(spawn_mock_peer(&mut topology, &local, peer_id, *behavior));
        }
        validate_status_matches_topology(&local, &topology).expect("topology accepted");
        let signal = ValidatorCatchUpSignal::default();
        let pass = validator_pull_catch_up_pass(
            &dir,
            &topology,
            "validator-0",
            &root.join("work"),
            5_000,
            &signal,
        );
        for peer in peers {
            peer.join().expect("peer");
        }
        std::fs::remove_dir_all(&root).expect("cleanup");
        let pass = pass.expect("pass");
        let unavailable = *signal
            .history_unavailable_from
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (pass, unavailable)
    }

    /// One catch-up pass of validator-0 on a chain of `chain_validators`
    /// active validators, with a topology of validator-0 and `liars` taken
    /// from a `topology_size` address book. Each liar claims tip 100 and
    /// history from 101 only. Returns `history_unavailable_from`.
    fn pass_against_liars(
        chain_validators: u32,
        topology_size: u32,
        liars: &[&str],
    ) -> Option<u64> {
        let specs = liars
            .iter()
            .map(|liar| (*liar, MockPeerBehavior::PrunedAhead))
            .collect::<Vec<_>>();
        run_mock_pass(chain_validators, topology_size, &specs, &[]).1
    }

    /// The second read's probe: six active validators, an address book with
    /// only validator-0 and validator-5. f is 1, not 0, so one liar is not
    /// enough.
    #[test]
    fn a_partial_topology_does_not_lower_the_fault_bound() {
        assert_eq!(pass_against_liars(6, 6, &["validator-5"]), None);
    }

    /// Four active validators (f = 1); three address-book entries that are
    /// not active validators claim pruned history. They count for nothing.
    #[test]
    fn peers_outside_the_active_set_corroborate_nothing() {
        assert_eq!(
            pass_against_liars(4, 7, &["validator-4", "validator-5", "validator-6"]),
            None
        );
    }

    /// f + 1 = 2 active validators agreeing is enough.
    #[test]
    fn f_plus_one_active_validators_still_mark_a_node_stranded() {
        assert_eq!(
            pass_against_liars(6, 6, &["validator-4", "validator-5"]),
            Some(1)
        );
    }

    /// A non-active topology peer erroring must not suppress stranding when
    /// f + 1 active validators confirm pruned history ahead of local_height.
    #[test]
    fn non_active_peer_error_does_not_suppress_stranding() {
        let (pass, unavailable) = run_mock_pass(
            6,
            7,
            &[
                ("validator-4", MockPeerBehavior::PrunedAhead),
                ("validator-5", MockPeerBehavior::PrunedAhead),
                ("validator-6", MockPeerBehavior::TransientError),
            ],
            &[],
        );
        assert!(
            pass.errors
                .iter()
                .any(|error| error.contains("validator-6") && error.contains("peer_unavailable")),
            "expected non-active peer error to be recorded: {:?}",
            pass.errors
        );
        assert_eq!(unavailable, Some(1));
    }

    /// Up to f offline/erroring active validators do not suppress stranding
    /// when f + 1 active validators are pruned ahead, while > f erroring
    /// active validators still suppress stranding during a broad outage.
    #[test]
    fn active_peer_error_threshold_allows_f_and_suppresses_above_f() {
        let (_, with_f_errors) = run_mock_pass(
            6,
            6,
            &[
                ("validator-3", MockPeerBehavior::TransientError),
                ("validator-4", MockPeerBehavior::PrunedAhead),
                ("validator-5", MockPeerBehavior::PrunedAhead),
            ],
            &[],
        );
        assert_eq!(with_f_errors, Some(1));

        let (_, with_more_than_f_errors) = run_mock_pass(
            6,
            6,
            &[
                ("validator-2", MockPeerBehavior::TransientError),
                ("validator-3", MockPeerBehavior::TransientError),
                ("validator-4", MockPeerBehavior::PrunedAhead),
                ("validator-5", MockPeerBehavior::PrunedAhead),
            ],
            &[],
        );
        assert_eq!(with_more_than_f_errors, None);
    }

    /// Duplicate `node_id` entries in `topology.peers` must not panic in the
    /// rotation loop (`next % candidates.len()`) or double-count a peer.
    #[test]
    fn duplicate_topology_peers_do_not_panic_or_double_count() {
        let (single_pass, single_unavailable) = run_mock_pass(
            6,
            6,
            &[("validator-5", MockPeerBehavior::PrunedAhead)],
            &["validator-5"],
        );
        assert_eq!(single_pass.connections_opened, 1);
        assert_eq!(single_unavailable, None);

        let (two_pass, two_unavailable) = run_mock_pass(
            6,
            6,
            &[
                ("validator-4", MockPeerBehavior::PrunedAhead),
                ("validator-5", MockPeerBehavior::PrunedAhead),
            ],
            &["validator-4"],
        );
        assert_eq!(two_pass.connections_opened, 2);
        assert_eq!(two_unavailable, Some(1));
    }

    /// Stale `history_unavailable_from = Some(missing)` clears once
    /// `local_height >= missing` (e.g. via push delivery), even when a
    /// subsequent catch-up pass sees a peer error and applies 0 blocks, and
    /// directly when querying `validator_catch_up_state`.
    #[test]
    fn stale_history_unavailable_clears_when_local_height_reaches_missing() {
        let (root, dir, local) = init_mock_node(6);
        let mut topology_pass1 = postfiat_network::local_topology(
            NetworkDomain {
                chain_id: local.chain_id.clone(),
                genesis_hash: local.genesis_hash.clone(),
                protocol_version: local.protocol_version,
            },
            6,
            20_000,
        )
        .expect("topology");
        topology_pass1.peers.retain(|peer| {
            matches!(
                peer.node_id.as_str(),
                "validator-0" | "validator-4" | "validator-5"
            )
        });
        let peers_pass1 = vec![
            spawn_mock_peer(
                &mut topology_pass1,
                &local,
                "validator-4",
                MockPeerBehavior::PrunedAhead,
            ),
            spawn_mock_peer(
                &mut topology_pass1,
                &local,
                "validator-5",
                MockPeerBehavior::PrunedAhead,
            ),
        ];
        let signal = ValidatorCatchUpSignal::default();
        validator_pull_catch_up_pass(
            &dir,
            &topology_pass1,
            "validator-0",
            &root.join("work-1"),
            5_000,
            &signal,
        )
        .expect("pass 1");
        for peer in peers_pass1 {
            peer.join().expect("peer");
        }
        assert_eq!(
            *signal
                .history_unavailable_from
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            Some(1)
        );

        // Simulate block 1 arriving via push delivery.
        let store = postfiat_storage::NodeStore::new(&dir);
        let mut tip = store.read_chain_tip().expect("read tip");
        tip.height = 1;
        store.write_chain_tip(&tip).expect("write tip");

        let mut topology_pass2 = postfiat_network::local_topology(
            NetworkDomain {
                chain_id: local.chain_id.clone(),
                genesis_hash: local.genesis_hash.clone(),
                protocol_version: local.protocol_version,
            },
            6,
            20_000,
        )
        .expect("topology");
        topology_pass2
            .peers
            .retain(|peer| matches!(peer.node_id.as_str(), "validator-0" | "validator-3"));
        let peer_pass2 = spawn_mock_peer(
            &mut topology_pass2,
            &local,
            "validator-3",
            MockPeerBehavior::TransientError,
        );
        let pass2 = validator_pull_catch_up_pass(
            &dir,
            &topology_pass2,
            "validator-0",
            &root.join("work-2"),
            5_000,
            &signal,
        )
        .expect("pass 2");
        peer_pass2.join().expect("peer");
        assert_eq!(pass2.applied_blocks, 0);
        assert!(!pass2.errors.is_empty());
        assert_eq!(
            *signal
                .history_unavailable_from
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            None
        );

        // Also verify validator_catch_up_state clears stale state directly.
        *validator_catch_up_signal(&dir)
            .history_unavailable_from
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(1);
        let state = validator_catch_up_state(&dir);
        assert_eq!(state.local_height, 1);
        assert_eq!(state.history_unavailable_from, None);
        assert!(state.current, "{state:?}");

        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    /// The stranded warning log must report only filtered active-and-ahead
    /// pruned peer IDs, excluding non-active topology peers and active peers
    /// whose reported tip is not ahead of `local_height`.
    #[test]
    fn stranded_log_reports_only_active_ahead_pruned_peers() {
        let (pass, unavailable) = run_mock_pass(
            6,
            7,
            &[
                ("validator-2", MockPeerBehavior::PrunedNotAhead),
                ("validator-4", MockPeerBehavior::PrunedAhead),
                ("validator-5", MockPeerBehavior::PrunedAhead),
                ("validator-6", MockPeerBehavior::PrunedAhead),
            ],
            &[],
        );
        assert_eq!(unavailable, Some(1));
        let log = pass
            .history_unavailable_log
            .expect("stranded pass must emit log message");
        assert!(
            log.contains("history pruned on validator-4, validator-5)"),
            "unexpected stranded log: {log}"
        );
        assert!(
            !log.contains("validator-2") && !log.contains("validator-6"),
            "stranded log leaked unfiltered peers: {log}"
        );
    }
}

#[cfg(test)]
mod request_deadline_tests {
    use super::*;
    use std::os::fd::AsRawFd;

    /// A listener whose accept queue is full: a further dial gets no answer.
    fn stalled_listener() -> (std::net::TcpListener, TcpStream, std::net::SocketAddr) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        // SAFETY: `listener` owns a valid listening socket; listen(0) only
        // shrinks its accept queue.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
        let address = listener.local_addr().expect("address");
        let queued = TcpStream::connect(address).expect("fill the accept queue");
        (listener, queued, address)
    }

    #[test]
    fn stalled_addresses_share_one_dial_deadline() {
        let stalled = (0..3).map(|_| stalled_listener()).collect::<Vec<_>>();
        let addresses = stalled.iter().map(|(_, _, address)| *address).collect::<Vec<_>>();
        let started = Instant::now();
        let dial = connect_catch_up_addresses(
            "stalled",
            &addresses,
            started + Duration::from_millis(200),
        );
        let elapsed = started.elapsed();
        assert!(dial.is_err(), "a stalled listener accepted: {dial:?}");
        assert!(
            elapsed < Duration::from_millis(450),
            "three stalled addresses took {elapsed:?} of a 200 ms deadline: {dial:?}"
        );
    }

    #[test]
    fn a_slowly_draining_peer_cannot_stretch_a_write_past_its_deadline() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let mut client = TcpStream::connect(listener.local_addr().expect("address")).expect("dial");
        // The peer frees its receive buffer every 150 ms for 2 s, so every
        // single write makes progress within a 200 ms socket timeout.
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut chunk = vec![0u8; 1024 * 1024];
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(150));
                if matches!(stream.read(&mut chunk), Ok(0) | Err(_)) {
                    break;
                }
            }
        });
        let line = vec![b' '; 32 * 1024 * 1024];
        let started = Instant::now();
        let write = write_catch_up_line(&mut client, &line, started + Duration::from_millis(200));
        let elapsed = started.elapsed();
        drop(client);
        peer.join().expect("peer");
        assert!(write.is_err(), "32 MiB went through a slow peer in {elapsed:?}");
        assert!(
            elapsed < Duration::from_millis(700),
            "a 200 ms write deadline took {elapsed:?}: {write:?}"
        );
    }

    /// Holds every lookup until the test lets it go.
    static RESOLVER_RELEASED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    fn stalled_resolver(_host: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
        while !RESOLVER_RELEASED.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(std::io::Error::other("resolver released"))
    }

    #[test]
    fn a_stalled_resolver_cannot_pile_up_lookup_threads() {
        static RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        for attempt in 0..CATCH_UP_RESOLVE_THREADS_MAX * 3 {
            let started = Instant::now();
            let dial = resolve_catch_up_host(
                "stalled.invalid:1",
                started + Duration::from_millis(20),
                &RUNNING,
                stalled_resolver,
            );
            assert!(dial.is_err(), "a stalled lookup answered: {dial:?}");
            assert!(started.elapsed() < Duration::from_millis(500), "attempt {attempt} waited");
            let running = RUNNING.load(Ordering::SeqCst);
            assert!(
                running <= CATCH_UP_RESOLVE_THREADS_MAX,
                "attempt {attempt} left {running} lookup threads running"
            );
        }
        assert_eq!(RUNNING.load(Ordering::SeqCst), CATCH_UP_RESOLVE_THREADS_MAX);
        // At the bound a dial fails at once, not at its deadline.
        let started = Instant::now();
        let refused = resolve_catch_up_host(
            "stalled.invalid:1",
            started + Duration::from_secs(5),
            &RUNNING,
            stalled_resolver,
        );
        assert!(started.elapsed() < Duration::from_millis(500), "{refused:?}");
        assert!(
            refused.as_ref().is_err_and(|error| error.contains("lookups are still running")),
            "{refused:?}"
        );
        // Once the resolver returns, every place is given back.
        RESOLVER_RELEASED.store(true, Ordering::SeqCst);
        let released = Instant::now();
        while RUNNING.load(Ordering::SeqCst) > 0 && released.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(RUNNING.load(Ordering::SeqCst), 0);
    }
}
