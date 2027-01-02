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
pub(super) const TRANSPORT_CATCH_UP_READ_TOPIC: &str = "catch_up_read_request";
/// Each read (the tip, a window of blocks, one archived batch) is bounded by this.
const VALIDATOR_CATCH_UP_TIMEOUT_MAX_MS: u64 = 60_000;
/// Passes over the peers per trigger while blocks are still being applied.
const VALIDATOR_CATCH_UP_MAX_PASSES: usize = 1_024;
/// Passes in which no read succeeded (or that failed on a busy local store)
/// are retried this many times in a row, this far apart, before the worker
/// waits for the next request. Each new request restarts the count.
const VALIDATOR_CATCH_UP_FAILED_RETRIES: u32 = 30;
const VALIDATOR_CATCH_UP_FAILED_RETRY_DELAY: Duration = Duration::from_secs(2);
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
const CATCH_UP_HISTORY_PRUNED: &str = "catch_up_history_pruned";
const CATCH_UP_HISTORY_LOG_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TransportCatchUpReadRequest {
    schema: String,
    topology_id: String,
    frame: FramedMessage,
    auth: TransportEnvelopeAuth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    admission: Option<postfiat_types::validator_profile::ValidatorChange>,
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
    wanted: Option<u64>,
    // Only local checks can cancel a read. A peer-supplied error string
    // must never masquerade as a successful concurrent delivery.
    superseded: std::sync::atomic::AtomicBool,
    local_failure: Mutex<Option<String>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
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
    #[cfg(test)]
    pub(super) fn new(
        topology: NetworkTopology,
        local_node_id: String,
        target: String,
        local_template: StatusReport,
        stop: Arc<std::sync::atomic::AtomicBool>,
    ) -> TransportCatchUpSource {
        Self::for_search(topology, local_node_id, target, local_template, stop, None)
    }

    fn for_search(
        topology: NetworkTopology,
        local_node_id: String,
        target: String,
        local_template: StatusReport,
        stop: Arc<std::sync::atomic::AtomicBool>,
        wanted: Option<u64>,
    ) -> TransportCatchUpSource {
        Arc::new(Self {
            wanted,
            superseded: Default::default(),
            local_failure: Default::default(),
            stop,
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

    pub(super) fn window_end(&self, end: u64) -> u64 {
        self.wanted.map_or(end, |w| w.min(end))
    }

    pub(super) fn finished(&self, tip: u64) -> bool {
        self.wanted.is_some_and(|h| tip >= h)
    }

    pub(super) fn take_superseded(&self) -> bool {
        self.superseded.swap(false, Ordering::AcqRel)
    }

    // Never classify an error string supplied by a peer as local contention.
    pub(super) fn local_error(&self, error: impl ToString) -> String {
        let error = error.to_string();
        *self
            .local_failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(error.clone());
        error
    }

    fn check_read(&self, dir: &Path, block: Option<u64>) -> Result<(), String> {
        let tip = local_tip(dir).map_err(|e| self.local_error(e))?;
        if self.finished(tip) || block.is_some_and(|height| height <= tip) {
            self.superseded.store(true, Ordering::Release);
            return Err("transport catch-up read superseded".into());
        }
        Ok(())
    }

    fn signed_request(
        &self,
        data_dir: &Path,
        method: &str,
        params: &serde_json::Value,
        block: Option<u64>,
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
        #[cfg(test)]
        catch_up_step(data_dir, "before_sign");
        self.check_read(data_dir, block)?;
        let auth = sign_transport_envelope_auth(data_dir, topology, &self.local_node_id, &frame)?;
        #[cfg(test)]
        {
            validator_catch_up_signal(data_dir)
                .signatures
                .fetch_add(1, Ordering::AcqRel);
            catch_up_step(data_dir, method);
        }
        self.check_read(data_dir, block)?;
        Ok(TransportCatchUpReadRequest {
            schema: TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA.to_string(),
            topology_id: topology.topology_id.clone(),
            frame,
            auth,
            admission: {
                #[cfg(feature = "new-devnet-accounts")]
                {
                    let path = data_dir.join("validator_link_admission.json");
                    if path.try_exists().map_err(|e| e.to_string())? {
                        Some(read_transport_json_file(&path, "public link admission")?)
                    } else {
                        None
                    }
                }
                #[cfg(not(feature = "new-devnet-accounts"))]
                {
                    None
                }
            },
            method: method.to_string(),
            params_json,
            nonce,
            sent_unix_ms,
        })
    }

    fn exchange_on(
        &self,
        data_dir: &Path,
        block: Option<u64>,
        stream: &mut TcpStream,
        request: &TransportCatchUpReadRequest,
        timeout_ms: u64,
    ) -> Result<String, String> {
        if self.stop.load(Ordering::Acquire) {
            return Err("transport catch-up stopped".to_string());
        }
        set_stream_timeout(stream, timeout_ms)?;
        let limit = transport_frame_limit(data_dir);
        self.check_read(data_dir, block)?;
        #[cfg(test)]
        validator_catch_up_signal(data_dir)
            .requests
            .fetch_add(1, Ordering::AcqRel);
        write_json_line(&mut standalone_transport_writer(stream)?, request)?;
        stream
            .flush()
            .map_err(|error| format!("transport catch-up read flush failed: {error}"))?;
        read_transport_line_with_limit(
            stream,
            "transport catch-up read response",
            None,
            Some(&self.stop),
            limit,
        )
        .map_err(TransportLineReadError::into_message)
    }

    /// One read, on the session's connection (opened once, reused).
    fn read(
        &self,
        data_dir: &Path,
        method: &str,
        params: serde_json::Value,
        timeout_ms: u64,
        block: Option<u64>,
    ) -> Result<serde_json::Value, String> {
        let peer = self.topology.peer(&self.target).ok_or_else(|| {
            format!(
                "transport catch-up source `{}` is not in topology",
                self.target
            )
        })?;
        let peer_address = socket_address(&peer.host, peer.p2p_port);
        #[cfg(test)]
        validator_catch_up_signal(data_dir)
            .reads
            .fetch_add(1, Ordering::AcqRel);
        let mut last_busy = None;
        for attempt in 0..40u64 {
            if self.stop.load(Ordering::Acquire) {
                return Err("transport catch-up stopped".to_string());
            }
            let mut request = self.signed_request(data_dir, method, &params, block)?;
            let cached = self
                .stream
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            let mut answer = None;
            if let Some((mut stream, used)) = cached {
                if used < CATCH_UP_REQUESTS_PER_CONNECTION
                    && !crate::transport_runtime::pooled_transport_stream_closed(&stream)
                {
                    match self.exchange_on(data_dir, block, &mut stream, &request, timeout_ms) {
                        Ok(line) => answer = Some((line, stream, used + 1)),
                        Err(error)
                            if self.stop.load(Ordering::Acquire)
                                || self.superseded.load(Ordering::Acquire)
                                || self
                                    .local_failure
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .is_some() =>
                        {
                            return Err(error)
                        }
                        Err(_) => {
                            request = self.signed_request(data_dir, method, &params, block)?
                        }
                    }
                }
            }
            let (line, stream, used) = match answer {
                Some(answer) => answer,
                None => {
                    let mut stream = connect_transport_stream(
                        &peer_address,
                        timeout_ms,
                        "transport catch-up read dial",
                    )?;
                    self.connections_opened.fetch_add(1, Ordering::Relaxed);
                    (
                        self.exchange_on(data_dir, block, &mut stream, &request, timeout_ms)?,
                        stream,
                        1,
                    )
                }
            };
            self.requests_sent.fetch_add(1, Ordering::Relaxed);
            match catch_up_read_rejection(&line, &self.target, &self.topology.topology_id) {
                // The service refused the request before reading (its store
                // was busy): the connection is not reused, the read is retried.
                Some(CatchUpRejection::Busy(error)) => {
                    last_busy = Some(error);
                    std::thread::sleep(Duration::from_millis((100 * (attempt + 1)).min(1_000)));
                    continue;
                }
                Some(CatchUpRejection::Failed(error)) => return Err(error),
                None => {}
            }
            let response: TransportCatchUpReadResponse =
                serde_json::from_str(&line).map_err(|error| {
                    format!(
                        "transport catch-up read response parse failed: {error}: {}",
                        transport_text(line.trim(), TRANSPORT_DETAIL_BYTES)
                    )
                })?;
            if response.schema != TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA
                || response.topology_id != self.topology.topology_id
                || response.from != self.target
                || response.request_message_id != request.frame.message_id
            {
                return Err(
                    "transport catch-up read response does not answer the request".to_string(),
                );
            }
            let outcome = match (response.result, response.error) {
                (Some(result), None) => Ok(result),
                (None, Some(error)) => {
                    Err(transport_text(&error, TRANSPORT_DETAIL_BYTES).to_owned())
                }
                _ => {
                    return Err(
                        "transport catch-up read response must carry a result or an error"
                            .to_owned(),
                    )
                }
            };
            self.stream
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_or_insert((stream, used));
            if outcome
                .as_ref()
                .is_err_and(|error| error.starts_with(CATCH_UP_RATE_LIMITED))
            {
                std::thread::sleep(Duration::from_millis((150 * (attempt + 1)).min(1_000)));
            } else if outcome.as_ref().is_err_and(|error| is_store_busy(error)) {
                last_busy = outcome.err();
                std::thread::sleep(Duration::from_millis((100 * (attempt + 1)).min(1_000)));
            } else {
                return outcome;
            }
        }
        Err(last_busy
            .unwrap_or_else(|| format!("{CATCH_UP_RATE_LIMITED}: `{}` kept refusing", self.target)))
    }
}

const TRANSPORT_VALIDATOR_REJECTION_SCHEMA: &str =
    "postfiat-transport-validator-serve-rejection-v1";

/// The server writes a busy store as `storage_writer_busy: ...`, or, when
/// its handler could not take the writer lease (`hold_transactional_store`),
/// as `transactional store lease failed: storage_writer_busy: ...`.
fn is_store_busy(error: &str) -> bool {
    error
        .strip_prefix("transactional store lease failed: ")
        .unwrap_or(error)
        .starts_with("storage_writer_busy")
}

/// The temporary refusals of a connection (at the connection cap, shutting
/// down, no thread for it) all end their error with this.
const CONNECTION_RETRY_LATER: &str = "connect again later";

/// Prefix of a pass that failed on the local `status()`.
const LOCAL_STATUS_FAILED: &str = "validator catch-up local status failed: ";

#[derive(Debug, PartialEq, Eq)]
enum CatchUpRejection {
    /// The source's store was busy, or it refused the connection for now (at
    /// its connection cap, shutting down, no thread); the read may be sent again.
    Busy(String),
    Failed(String),
}

/// A catch-up read that the source's transport service refused before the
/// read ran comes back as its generic rejection envelope, not as a catch-up
/// response. `None` when `line` is not such a rejection.
fn catch_up_read_rejection(
    line: &str,
    target: &str,
    topology_id: &str,
) -> Option<CatchUpRejection> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    if value.get("schema").and_then(serde_json::Value::as_str)
        != Some(TRANSPORT_VALIDATOR_REJECTION_SCHEMA)
    {
        return None;
    }
    let field = |name: &str| value.get(name).and_then(serde_json::Value::as_str);
    let (Some(node_id), Some(topology), Some(error)) =
        (field("node_id"), field("topology_id"), field("error"))
    else {
        return Some(CatchUpRejection::Failed(format!(
            "transport catch-up read rejection from `{target}` is malformed: {}",
            transport_text(line.trim(), TRANSPORT_DETAIL_BYTES)
        )));
    };
    if node_id != target || topology != topology_id {
        return Some(CatchUpRejection::Failed(
            "transport catch-up read rejection does not answer the request".to_string(),
        ));
    }
    let retryable = is_store_busy(error)
        || (field("kind") == Some("connection") && error.contains(CONNECTION_RETRY_LATER));
    let error = format!(
        "transport catch-up read rejected by `{target}`: {}",
        transport_text(error, TRANSPORT_DETAIL_BYTES)
    );
    Some(if retryable {
        CatchUpRejection::Busy(error)
    } else {
        CatchUpRejection::Failed(error)
    })
}

/// The three reads `rpc_catch_up_with_audit` makes, answered from a peer
/// validator: `status` from its cheap tip record, `blocks` with their archived
/// batches in one answer (kept for the `batch_archive` reads that follow).
#[cfg(test)]
pub(super) fn transport_catch_up_call(
    data_dir: &Path,
    source: &TransportCatchUpSession,
    method: &str,
    params: serde_json::Value,
    timeout_ms: u64,
) -> Result<serde_json::Value, String> {
    transport_catch_up_call_at(data_dir, source, method, params, timeout_ms, None)
}

pub(super) fn transport_catch_up_call_at(
    data_dir: &Path,
    source: &TransportCatchUpSession,
    method: &str,
    params: serde_json::Value,
    timeout_ms: u64,
    archive_height: Option<u64>,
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
                None,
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
                timeout_ms,
                // A partly delivered window still contains useful blocks.
                Some(from_height.saturating_add(limit.saturating_sub(1))),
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
                    timeout_ms,
                    archive_height,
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
    super::transport_protocol::validate_transport_auth_for_reader(
        Some(&request.auth),
        data_dir,
        topology,
        &request.frame,
        true,
        request.admission.as_ref(),
    )?;

    let outcome = admit_catch_up_request(data_dir, &request)
        .and_then(|()| begin_catch_up_serving(data_dir))
        .and_then(|_serving_guard| {
            // The store is held only while the answer is built.
            postfiat_node::hold_transactional_store(data_dir).and_then(|lease| {
                #[cfg(feature = "keyed-ledger")]
                postfiat_node::keyed_ledger::check_service_publication(data_dir)
                    .map_err(|e| e.to_string())?;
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
        Err(error) => {
            response.error = Some(transport_text(&error, TRANSPORT_DETAIL_BYTES).to_owned())
        }
    }
    let mut encoded = serde_json::to_string(&response).map_err(|error| {
        format!("transport catch-up read response serialization failed: {error}")
    })?;
    let limit = transport_frame_limit(data_dir);
    if encoded.len() as u64 >= limit {
        // The caller halves its window on this code, as it does for rpc-serve.
        response.result = None;
        response.error = Some(format!(
            "rpc_response_too_large: catch-up `{}` answer of {} bytes exceeds {limit}",
            transport_text(&request.method, TRANSPORT_KIND_BYTES),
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
    let request = session.signed_request(data_dir, method, &params, None)?;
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
    next: Option<CatchUpTrigger>,
    // Hints received while searching get their own grace period on exit.
    deferred: Option<u64>,
    writers: usize,
}

#[derive(Debug, Clone, Copy)]
struct CatchUpTrigger {
    due: Instant,
    // None is the unbounded startup search. Never use a hint as evidence
    // for highest_seen_height or the stranded decision.
    wanted: Option<u64>,
    grace: bool,
    /// A request from outside the worker (a block, a vote, a start) is
    /// pending; it restarts the failed-pass retry count.
    external: bool,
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
    #[cfg(test)]
    signatures: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    hooks: Mutex<BTreeMap<&'static str, CatchUpHook>>,
    #[cfg(test)]
    requests: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    reads: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    errors: std::sync::atomic::AtomicU64,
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

const WRITE_WAIT: Duration = Duration::from_secs(10);
const GRACE: Duration = Duration::from_millis(VALIDATOR_CATCH_UP_GRACE_MS);

fn missing_parent(height: u64, tip: u64) -> bool {
    height > tip.saturating_add(1)
}

pub(super) fn local_tip(dir: &Path) -> std::io::Result<u64> {
    use postfiat_storage::NodeStore;
    // Probe the authoritative store without opening a writer for every
    // signing step. If a writer already owns it, use the ordinary shared
    // handle and its existing contention and recovery behavior.
    NodeStore::try_new_read_only(dir)
        .and_then(|store| store.read_chain_tip())
        .or_else(|_| NodeStore::new(dir).read_chain_tip())
        .map(|tip| tip.height)
}

impl CatchUpPending {
    fn schedule(&mut self, mut trigger: CatchUpTrigger) {
        if let Some(old) = self.next {
            trigger.wanted = old.wanted.zip(trigger.wanted).map(|(a, b)| a.max(b));
            if old.due <= trigger.due {
                trigger.due = old.due;
                trigger.grace = old.grace;
            }
            trigger.external |= old.external;
        }
        self.next = Some(trigger);
    }

    fn hint(&mut self, wanted: u64, searching: bool, now: Instant) {
        if searching {
            self.deferred = self.deferred.max(Some(wanted));
        } else {
            self.schedule(CatchUpTrigger {
                due: now + GRACE,
                wanted: Some(wanted),
                grace: true,
                external: true,
            });
        }
    }

    fn finish(&mut self, tip: Option<u64>, now: Instant) {
        if let Some(h) = self.deferred.take() {
            if tip.is_none_or(|t| t < h) {
                self.hint(h, false, now);
            }
        }
    }

    // A writer finishing wakes the same condition variable as a new hint.
    // The deadline is derived from the first due time, never from a wake.
    fn poll(&mut self, now: Instant, tip: Option<u64>) -> Result<CatchUpTrigger, Duration> {
        let idle = Duration::from_millis(500);
        let Some(next) = self.next else {
            return Err(idle);
        };
        if next.due > now {
            return Err((next.due - now).min(idle));
        }
        if let Some(h) = next.wanted {
            if tip.is_some_and(|t| t >= h) {
                self.next = None;
                return Err(idle);
            }
            let deadline = next.due + WRITE_WAIT;
            if next.grace && self.writers > 0 && now < deadline {
                return Err(deadline - now);
            }
        }
        self.next = None;
        Ok(next)
    }
}

impl ValidatorCatchUpSignal {
    fn pending(&self) -> std::sync::MutexGuard<'_, CatchUpPending> {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn wait_for_search(
        &self,
        dir: &Path,
        stopped: impl Fn() -> bool,
    ) -> Option<(CatchUpTrigger, Option<std::io::Error>)> {
        let mut pending = self.pending();
        while !stopped() {
            let mut now = Instant::now();
            let mut failure = None;
            let tip = if pending
                .next
                .is_some_and(|n| n.wanted.is_some() && n.due <= now)
            {
                let writing = pending.writers > 0;
                drop(pending);
                // While an apply is active the transactional tip sidecar
                // remains readable without taking the writer's lease.
                let tip = if writing {
                    postfiat_node::read_transactional_tip_sidecar(dir)
                        .map(|t| t.0)
                        .or_else(|| {
                            postfiat_storage::transactional::with_writer_lease_deadline(
                                Duration::ZERO,
                                || local_tip(dir).ok(),
                            )
                        })
                } else {
                    match local_tip(dir) {
                        Ok(height) => Some(height),
                        Err(error) => {
                            failure = Some(error);
                            None
                        }
                    }
                };
                pending = self.pending();
                if stopped() {
                    return None;
                }
                now = Instant::now();
                if writing
                    && pending.writers == 0
                    && pending.next.is_some_and(|n| now < n.due + WRITE_WAIT)
                {
                    continue;
                }
                tip
            } else {
                None
            };
            match pending.poll(now, tip) {
                Ok(trigger) => {
                    // Publish the transition while still holding pending.
                    self.in_progress.store(true, Ordering::Release);
                    return Some((trigger, failure));
                }
                Err(wait) => {
                    pending = self
                        .wake
                        .wait_timeout(pending, wait)
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .0;
                }
            }
        }
        None
    }

    fn schedule(&self, trigger: CatchUpTrigger) {
        self.pending().schedule(trigger);
        self.wake.notify_all();
    }
}

/// Tracks overlapping local proposal, recovery and pushed-block applies.
/// Never hold the scheduler mutex during storage or signature work.
pub(super) struct ValidatorBlockWrite(Arc<ValidatorCatchUpSignal>);

pub(super) fn validator_block_write(data_dir: &Path) -> ValidatorBlockWrite {
    let signal = validator_catch_up_signal(data_dir);
    signal.pending().writers += 1;
    ValidatorBlockWrite(signal)
}

impl Drop for ValidatorBlockWrite {
    fn drop(&mut self) {
        self.0.pending().writers -= 1;
        self.0.wake.notify_all();
    }
}

/// Asks the validator service of `data_dir` to pull missing blocks from its
/// peers now. Kept until a service runs it, so a service started later acts
/// on it.
pub(super) fn request_validator_catch_up(data_dir: &Path) {
    validator_catch_up_signal(data_dir).schedule(CatchUpTrigger {
        due: Instant::now(),
        wanted: None,
        grace: false,
        external: true,
    });
}

/// This node was asked about block `seen_height` (a vote or
/// proposal). If that is above its tip + 1 it lacks a parent, and it
/// pulls after `VALIDATOR_CATCH_UP_GRACE_MS` unless the block arrives first.
/// Does not latch `highest_seen_height` from an unverified single-peer claim:
/// `highest_seen_height` is reconciled from peers during catch-up so one
/// Byzantine validator cannot wedge `validator_catch_up_state().current`.
/// Never fails the caller.
pub(super) fn nudge_validator_catch_up(data_dir: &Path, seen_height: u64) {
    schedule_missing_block(
        data_dir,
        seen_height,
        seen_height.saturating_sub(1),
        local_tip(data_dir).ok(),
    );
}

/// A failed certified push must recover the pushed block itself too.
/// Unlike a vote, it may be the last message the validator receives.
pub(super) fn nudge_certified_catch_up(
    data_dir: &Path,
    seen_height: u64,
    arrival_tip: Option<u64>,
) {
    // The arrival tip tells us whether the parent was missing. Only
    // delivery of the refused block itself makes that hint obsolete.
    let current = local_tip(data_dir).ok();
    if current.is_some_and(|tip| tip >= seen_height) {
        return;
    }
    schedule_missing_block(data_dir, seen_height, seen_height, arrival_tip.or(current));
}

fn schedule_missing_block(data_dir: &Path, seen_height: u64, wanted: u64, tip: Option<u64>) {
    if tip.is_some_and(|t| missing_parent(seen_height, t)) {
        let signal = validator_catch_up_signal(data_dir);
        let mut pending = signal.pending();
        pending.hint(
            wanted,
            signal.in_progress.load(Ordering::Acquire),
            Instant::now(),
        );
        signal.wake.notify_all();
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
        .next
        .is_some();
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

#[cfg(test)]
pub(super) fn signature_count(dir: &Path) -> u64 {
    validator_catch_up_signal(dir)
        .signatures
        .load(Ordering::Acquire)
}

#[cfg(test)]
type CatchUpHook = Box<dyn FnOnce() + Send>;

#[cfg(test)]
pub(super) fn on_catch_up_step(dir: &Path, step: &'static str, hook: CatchUpHook) {
    let signal = validator_catch_up_signal(dir);
    assert!(signal.hooks.lock().unwrap().insert(step, hook).is_none());
}

#[cfg(test)]
pub(super) fn catch_up_step(dir: &Path, step: &str) {
    let signal = validator_catch_up_signal(dir);
    let hook = signal.hooks.lock().unwrap().remove(step);
    if let Some(hook) = hook {
        hook();
    }
}

#[cfg(test)]
pub(super) fn sent_count(dir: &Path) -> u64 {
    validator_catch_up_signal(dir)
        .requests
        .load(Ordering::Acquire)
}

// Logical reads exclude retries when a peer enforces its store rest period.
#[cfg(test)]
pub(super) fn search_counts(dir: &Path) -> (u64, u64, u64) {
    let signal = validator_catch_up_signal(dir);
    (
        signal.completed_passes.load(Ordering::Acquire),
        signal.reads.load(Ordering::Acquire),
        signal.errors.load(Ordering::Acquire),
    )
}

#[cfg(test)]
pub(super) fn remember_supported_height(dir: &Path, h: u64) {
    validator_catch_up_signal(dir)
        .highest_seen_height
        .store(h, Ordering::Release);
}

/// Clears `in_progress` and increments `completed_passes` even if a catch-up
/// pass unwinds.
struct CatchUpInProgressGuard<'a> {
    data_dir: &'a Path,
    signal: Arc<ValidatorCatchUpSignal>,
}

impl Drop for CatchUpInProgressGuard<'_> {
    fn drop(&mut self) {
        let mut pending = self.signal.pending();
        if pending.deferred.is_some() {
            drop(pending);
            let tip = local_tip(self.data_dir).ok();
            pending = self.signal.pending();
            pending.finish(tip, Instant::now());
        }
        self.signal.completed_passes.fetch_add(1, Ordering::AcqRel);
        self.signal.in_progress.store(false, Ordering::Release);
        self.signal.wake.notify_all();
    }
}
pub(super) struct ValidatorCatchUpWorker {
    handle: Option<std::thread::JoinHandle<()>>,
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
        let handle = std::thread::Builder::new()
            .name(format!(
                "validator-catch-up-{}",
                transport_artifact_component(&local_node_id)
            ))
            .spawn(move || {
                let stopped = || {
                    thread_stop.load(Ordering::Acquire)
                        || thread_signal.generation.load(Ordering::Acquire) != generation
                };
                let mut failed_retries = 0;
                let retry_failed_pass = |failed_retries: &mut u32, wanted| {
                    if *failed_retries < VALIDATOR_CATCH_UP_FAILED_RETRIES {
                        *failed_retries += 1;
                        thread_signal.schedule(CatchUpTrigger {
                            due: Instant::now() + VALIDATOR_CATCH_UP_FAILED_RETRY_DELAY,
                            wanted,
                            grace: false,
                            external: false,
                        });
                    }
                };
                loop {
                    let Some((trigger, mut failure)) =
                        thread_signal.wait_for_search(&data_dir, stopped)
                    else {
                        return;
                    };
                    #[cfg(test)]
                    catch_up_step(&data_dir, "dispatched");
                    if trigger.external {
                        failed_retries = 0;
                    }
                    let _in_progress_guard = CatchUpInProgressGuard {
                        data_dir: &data_dir,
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
                        // One exhausted lease is already a failed pass. Do not
                        // wait on the same store again before the retry.
                        let check = match (failure.take(), trigger.wanted) {
                            (Some(error), _) => Err(error),
                            (None, Some(w)) => local_tip(&data_dir).map(|tip| tip >= w),
                            (None, None) => Ok(false),
                        };
                        let result = match check {
                            Ok(true) => break,
                            Err(error) => Err(format!("{LOCAL_STATUS_FAILED}{error}")),
                            Ok(false) => validator_pull_catch_up_pass(
                                &data_dir,
                                &topology,
                                &local_node_id,
                                &work_root,
                                timeout_ms,
                                &thread_signal,
                                &thread_stop,
                                trigger.wanted,
                            ),
                        };
                        match result {
                            Ok(pass) => {
                                #[cfg(test)]
                                thread_signal
                                    .errors
                                    .fetch_add(pass.errors.len() as u64, Ordering::AcqRel);
                                if !pass.errors.is_empty() {
                                    eprintln!(
                                        "validator catch-up `{local_node_id}`: {}",
                                        pass.errors.join("; ")
                                    );
                                }
                                if pass.answered_peers > 0 {
                                    failed_retries = 0;
                                }
                                if pass.applied_blocks == 0 {
                                    // On a zero-wait start the peers may not
                                    // listen yet: a pass in which no read
                                    // succeeded is tried again, a bounded
                                    // number of times, instead of waiting for
                                    // the next block.
                                    if pass.answered_peers == 0
                                        && !pass.errors.is_empty()
                                        && !trigger.wanted.is_some_and(|w| {
                                            local_tip(&data_dir).is_ok_and(|t| t >= w)
                                        })
                                    {
                                        retry_failed_pass(&mut failed_retries, trigger.wanted);
                                    }
                                    break;
                                }
                            }
                            Err(error) => {
                                eprintln!("validator catch-up `{local_node_id}` failed: {error}");
                                // A zero-wait start can find the local store
                                // busy (the read server holds it): retry.
                                if error
                                    .strip_prefix(LOCAL_STATUS_FAILED)
                                    .is_some_and(is_store_busy)
                                {
                                    retry_failed_pass(&mut failed_retries, trigger.wanted);
                                }
                                break;
                            }
                        }
                    }
                    #[cfg(test)]
                    catch_up_step(&data_dir, "finishing");
                    drop(_in_progress_guard);
                }
            })
            .map_err(|error| format!("validator catch-up thread spawn failed: {error}"))?;
        Ok(Self {
            stop,
            signal,
            handle: Some(handle),
        })
    }
}

impl Drop for ValidatorCatchUpWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.signal.wake.notify_all();
        if let Some(worker) = self.handle.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct ValidatorCatchUpPass {
    pub(super) applied_blocks: u64,
    pub(super) errors: Vec<String>,
    /// Peers that answered a read (a pruned-history reply counts).
    pub(super) answered_peers: usize,
    pub(super) connections_opened: u64,
    pub(super) requests_sent: u64,
    #[cfg(test)]
    pub(super) history_unavailable_log: Option<String>,
}

/// Pulls from the peers in turn, a window of at most
/// `DEFAULT_RPC_CATCH_UP_MAX_BLOCKS` from each, starting at a rotating peer,
/// so a long pull is spread over all of them. One connection per peer.
#[allow(clippy::too_many_arguments)]
fn validator_pull_catch_up_pass(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_node_id: &str,
    work_root: &Path,
    timeout_ms: u64,
    signal: &ValidatorCatchUpSignal,
    stop: &Arc<std::sync::atomic::AtomicBool>,
    wanted: Option<u64>,
) -> Result<ValidatorCatchUpPass, String> {
    static WORK_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let local_template = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| format!("{LOCAL_STATUS_FAILED}{error}"))?;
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
                TransportCatchUpSession::for_search(
                    topology.clone(),
                    local_node_id.to_string(),
                    peer.clone(),
                    local_template.clone(),
                    Arc::clone(stop),
                    wanted,
                ),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut pass = ValidatorCatchUpPass::default();
    let mut done = BTreeSet::new();
    let mut pruned = Vec::new();
    let mut non_pruned_error_peers = BTreeSet::new();
    let mut peer_heights = BTreeMap::<String, u64>::new();
    let mut answered = BTreeSet::new();
    let mut next = signal.rotation.fetch_add(1, Ordering::Relaxed) as usize;
    while done.len() < peers.len() {
        if stop.load(Ordering::Acquire) {
            return Ok(pass);
        }
        let tip = local_tip(data_dir).map_err(|e| format!("{LOCAL_STATUS_FAILED}{e}"))?;
        if wanted.is_some_and(|h| tip >= h) {
            break;
        }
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
        if let Some(error) = sessions[&peer]
            .local_failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            return Err(format!("{LOCAL_STATUS_FAILED}{error}"));
        }
        match result {
            Err(_) if sessions[&peer].take_superseded() => break,
            Ok(report) => {
                answered.insert(peer.clone());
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
                    answered.insert(peer.clone());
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
                pass.errors.push(format!(
                    "from `{peer}`: {}",
                    transport_text(&error, TRANSPORT_DETAIL_BYTES)
                ));
                done.insert(peer);
            }
        }
    }
    pass.answered_peers = answered.len();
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
    let reached = wanted.is_some_and(|w| local_height >= w);
    let observed = supported_peer_height.max(local_height);
    if !reached {
        if eligible.iter().all(|peer| peer_heights.contains_key(peer)) && !eligible.is_empty() {
            signal
                .highest_seen_height
                .store(observed, Ordering::Release);
        } else {
            signal
                .highest_seen_height
                .fetch_max(observed, Ordering::AcqRel);
        }
    }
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
    let stranded = !reached
        && pass.applied_blocks == 0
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
            admission: None,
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
            &Default::default(),
            None,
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
            &Default::default(),
            None,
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
            &Default::default(),
            None,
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
mod rejection_reply_tests {
    use super::*;

    /// The reply validator-4 sent validator-5 at 999cfb821 (runA, attempt 2),
    /// with the hello state shortened to its fixed fields.
    const BUSY_REPLY: &str = r#"{"schema":"postfiat-transport-validator-serve-rejection-v1","node_id":"validator-4","topology_id":"652f291095d34c531fbbcf74340275717b5c43de30d49326eb334eb64507d5e0e812c0da8c366890836113fbbb855ef1","connection_index":5,"kind":"catch_up_read_request","error":"storage_writer_busy: engine restart recovery is pending","state":{"schema":"postfiat-transport-hello-v1","topology_id":"652f291095d34c531fbbcf74340275717b5c43de30d49326eb334eb64507d5e0e812c0da8c366890836113fbbb855ef1","node_id":"validator-4","chain_id":"postfiat-rig-runA-2","genesis_hash":"eaf9666d087e78c8a8950778c05b4391e248e8fa406dcd034cc06572f062d33b33fc8878198e7c8960722458fc22bc47","protocol_version":1,"state_root":"7acd96b379f9e869bb7cd9d5fab2561f8f445673f39538fedf733bab60fdcbd50772582010352946964082b4aff14a5b","block_height":1}}"#;
    const TOPOLOGY: &str = "652f291095d34c531fbbcf74340275717b5c43de30d49326eb334eb64507d5e0e812c0da8c366890836113fbbb855ef1";

    #[test]
    fn busy_rejection_is_reported_as_retryable_busy() {
        assert_eq!(
            catch_up_read_rejection(BUSY_REPLY, "validator-4", TOPOLOGY),
            Some(CatchUpRejection::Busy(
                "transport catch-up read rejected by `validator-4`: storage_writer_busy: engine restart recovery is pending"
                    .to_string()
            ))
        );
        // Before: the reply was parsed as a catch-up response.
        let parsed = serde_json::from_str::<TransportCatchUpReadResponse>(BUSY_REPLY);
        assert!(parsed
            .unwrap_err()
            .to_string()
            .contains("missing field `from`"));
    }

    #[test]
    fn connection_rejection_is_retryable_busy() {
        let reply = BUSY_REPLY
            .replace(r#""kind":"catch_up_read_request""#, r#""kind":"connection""#)
            .replace(
                "storage_writer_busy: engine restart recovery is pending",
                "transport validator service refused the connection: 8 connections open, the limit is 8; connect again later",
            );
        assert_eq!(
            catch_up_read_rejection(&reply, "validator-4", TOPOLOGY),
            Some(CatchUpRejection::Busy(
                "transport catch-up read rejected by `validator-4`: transport validator service refused the connection: 8 connections open, the limit is 8; connect again later"
                    .to_string()
            ))
        );
        // A permanent refusal of the connection is not retried.
        let permanent = reply.replace(
            "transport validator service refused the connection: 8 connections open, the limit is 8; connect again later",
            "transport validator service connection status failed: chain id mismatch",
        );
        assert!(matches!(
            catch_up_read_rejection(&permanent, "validator-4", TOPOLOGY),
            Some(CatchUpRejection::Failed(_))
        ));
    }

    /// A peer whose catch-up handler could not take its writer lease answers
    /// with a response-level error; the read retries it like a busy rejection.
    #[test]
    fn busy_lease_response_error_is_store_busy() {
        assert!(is_store_busy(
            "transactional store lease failed: storage_writer_busy: transactional database `/data/validator-4/postfiat-state-v1.redb` is held by another process; writer lease deadline exhausted"
        ));
        assert!(is_store_busy(
            "storage_writer_busy: engine restart recovery is pending"
        ));
        assert!(!is_store_busy(
            "transactional store lease failed: storage_integrity_failure: bad mac"
        ));
        assert!(!is_store_busy(
            "catch-up read failed after storage_writer_busy"
        ));
    }

    #[test]
    fn other_rejections_carry_their_error_and_are_not_retried() {
        let reply = BUSY_REPLY.replace(
            "storage_writer_busy: engine restart recovery is pending",
            "transport catch-up read signer is not an active validator",
        );
        assert_eq!(
            catch_up_read_rejection(&reply, "validator-4", TOPOLOGY),
            Some(CatchUpRejection::Failed(
                "transport catch-up read rejected by `validator-4`: transport catch-up read signer is not an active validator"
                    .to_string()
            ))
        );
        assert!(matches!(
            catch_up_read_rejection(BUSY_REPLY, "validator-3", TOPOLOGY),
            Some(CatchUpRejection::Failed(error)) if error.contains("does not answer")
        ));
        // Busy is the error's prefix, not a word anywhere in it.
        let reply = BUSY_REPLY.replace(
            "storage_writer_busy: engine restart recovery is pending",
            "catch-up read failed after storage_writer_busy",
        );
        assert!(matches!(
            catch_up_read_rejection(&reply, "validator-4", TOPOLOGY),
            Some(CatchUpRejection::Failed(_))
        ));
        let response = r#"{"schema":"x","topology_id":"t","from":"validator-4","request_message_id":"m","result":{}}"#;
        assert_eq!(
            catch_up_read_rejection(response, "validator-4", TOPOLOGY),
            None
        );
    }
}
