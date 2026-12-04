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
    archives: Mutex<CatchUpArchiveCache>,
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

/// Archived batches that came with the blocks of the current catch-up
/// window, kept for that window's `batch_archive` reads. The preflight reads
/// all of a window's blocks, in several bounded answers, before its first
/// archive read, so archives are kept across answers until they are read or
/// the window ends, not cleared per answer. Only an archive of a requested
/// block's own batch is kept: `CATCH_UP_ARCHIVE_CACHE_MAX_BYTES` of payload
/// in memory, the rest staged as files in the window's folder, up to
/// `CATCH_UP_ARCHIVE_STAGE_MAX_BYTES`. A block whose archive is not kept has
/// it fetched on its own; every archive is checked by the preflight as before.
#[derive(Debug, Default)]
struct CatchUpArchiveCache {
    entries: BTreeMap<(String, String), BatchArchiveEntry>,
    payload_bytes: usize,
    /// The current window's folder; without one nothing is staged.
    stage_dir: Option<PathBuf>,
    staged: BTreeMap<(String, String), (PathBuf, usize)>,
    staged_bytes: usize,
    staged_files: u64,
}

/// Archive payload kept in memory: one transport frame.
const CATCH_UP_ARCHIVE_CACHE_MAX_BYTES: usize = MAX_TRANSPORT_FRAME_BYTES as usize;

/// Archives staged on disk for one window: 16 frames (64 MiB), enough for a
/// 64-block window of 1 MiB archives. Beyond it an archive is fetched again.
const CATCH_UP_ARCHIVE_STAGE_MAX_BYTES: usize = 16 * MAX_TRANSPORT_FRAME_BYTES as usize;

/// The folder under a worker's work root holding every window's staged
/// archives, and the prefix of each window's folder in it. A starting worker
/// deletes the folders with that prefix: they were left by an earlier worker
/// that crashed or was killed before its window ended.
const CATCH_UP_ARCHIVE_STAGE_PARENT: &str = "catch-up-archives";
const CATCH_UP_ARCHIVE_STAGE_PREFIX: &str = "window-";

/// Names tried for a window's folder before it stages nothing.
const CATCH_UP_ARCHIVE_STAGE_NAME_ATTEMPTS: usize = 16;

/// Creates a folder of the window's own at `wanted`, or at `wanted-1`,
/// `wanted-2`, ... when that name is taken (by an earlier process with the
/// same PID, say), so a window never stages into a folder it did not create.
/// `None`, and nothing is staged, when no folder can be created.
fn allocate_catch_up_stage_dir(wanted: &Path) -> Option<PathBuf> {
    std::fs::create_dir_all(wanted.parent()?).ok()?;
    let base = wanted.file_name()?;
    for attempt in 0..CATCH_UP_ARCHIVE_STAGE_NAME_ATTEMPTS {
        let mut name = base.to_os_string();
        if attempt > 0 {
            name.push(format!("-{attempt}"));
        }
        let dir = wanted.with_file_name(name);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Some(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

/// Deletes the window folders in `work_root`'s staging folder. At a worker's
/// start none belongs to a window still being read: they were left by an
/// earlier worker that crashed or was killed. Other entries are left alone.
fn clear_stale_catch_up_stages(work_root: &Path) -> Result<(), String> {
    let parent = work_root.join(CATCH_UP_ARCHIVE_STAGE_PARENT);
    let entries = match std::fs::read_dir(&parent) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("reading `{}` failed: {error}", parent.display())),
    };
    let mut failures = Vec::new();
    for entry in entries.flatten() {
        let window = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(CATCH_UP_ARCHIVE_STAGE_PREFIX))
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        if window {
            if let Err(error) = std::fs::remove_dir_all(entry.path()) {
                failures.push(format!("`{}`: {error}", entry.path().display()));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "clearing staged archives left by an earlier worker failed: {}",
            failures.join("; ")
        ))
    }
}

impl CatchUpArchiveCache {
    /// Forgets every kept archive and deletes the window's folder.
    fn clear(&mut self) {
        self.entries.clear();
        self.payload_bytes = 0;
        self.staged.clear();
        self.staged_bytes = 0;
        if let Some(dir) = self.stage_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A new window, staging into a folder of its own at `stage_dir` (see
    /// `allocate_catch_up_stage_dir`).
    fn begin_window(&mut self, stage_dir: PathBuf) {
        self.clear();
        self.stage_dir = allocate_catch_up_stage_dir(&stage_dir);
    }

    fn remove(&mut self, key: &(String, String)) {
        if let Some(previous) = self.entries.remove(key) {
            self.payload_bytes -= previous.payload_json.len();
        }
        if let Some((path, size)) = self.staged.remove(key) {
            self.staged_bytes -= size;
            let _ = std::fs::remove_file(path);
        }
    }

    /// Keeps `archive` when it is the batch a block names and fits a budget.
    fn admit(&mut self, batch_kind: &str, batch_id: &str, archive: BatchArchiveEntry) -> bool {
        if archive.batch_kind != batch_kind || archive.batch_id != batch_id {
            return false;
        }
        let key = (archive.batch_kind.clone(), archive.batch_id.clone());
        self.remove(&key);
        let size = archive.payload_json.len();
        if self.payload_bytes.saturating_add(size) <= CATCH_UP_ARCHIVE_CACHE_MAX_BYTES {
            self.payload_bytes += size;
            self.entries.insert(key, archive);
            return true;
        }
        self.stage(key, &archive)
    }

    fn stage(&mut self, key: (String, String), archive: &BatchArchiveEntry) -> bool {
        let Some(dir) = self.stage_dir.as_ref() else {
            return false;
        };
        let Ok(bytes) = serde_json::to_vec(archive) else {
            return false;
        };
        if self.staged_bytes.saturating_add(bytes.len()) > CATCH_UP_ARCHIVE_STAGE_MAX_BYTES {
            return false;
        }
        let path = dir.join(format!("archive-{}.json", self.staged_files));
        if std::fs::write(&path, &bytes).is_err() {
            let _ = std::fs::remove_file(&path);
            return false;
        }
        self.staged_files += 1;
        self.staged_bytes += bytes.len();
        self.staged.insert(key, (path, bytes.len()));
        true
    }

    fn take(&mut self, key: &(String, String)) -> Option<BatchArchiveEntry> {
        if let Some(entry) = self.entries.remove(key) {
            self.payload_bytes -= entry.payload_json.len();
            return Some(entry);
        }
        let (path, size) = self.staged.remove(key)?;
        self.staged_bytes -= size;
        let entry = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let _ = std::fs::remove_file(&path);
        entry
    }
}

impl TransportCatchUpSession {
    /// Drops the archives kept for the last window.
    pub(super) fn clear_archives(&self) {
        self.archives
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Starts a catch-up window whose archives may be staged in `stage_dir`;
    /// `clear_archives` ends it and deletes the folder.
    pub(super) fn begin_archive_window(&self, stage_dir: PathBuf) {
        self.archives
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .begin_window(stage_dir);
    }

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
            archives: Mutex::new(CatchUpArchiveCache::default()),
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
    ) -> Result<String, String> {
        write_json_line(stream, request)?;
        stream
            .flush()
            .map_err(|error| format!("transport catch-up read flush failed: {error}"))?;
        read_transport_line(stream, "transport catch-up read response")
    }

    /// One read, on the session's connection (opened once, reused).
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
                match Self::exchange_on(stream, &request) {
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
                    let mut stream = connect_transport_stream(
                        &peer_address,
                        timeout_ms,
                        "transport catch-up read dial",
                    )?;
                    set_stream_timeout(&stream, timeout_ms)?;
                    self.connections_opened.fetch_add(1, Ordering::Relaxed);
                    let answer = Self::exchange_on(&mut stream, &request)?;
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
                    std::thread::sleep(Duration::from_millis((150 * (attempt + 1)).min(1_000)));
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
                timeout_ms,
            )?)
            .map_err(|error| format!("transport catch-up blocks parse failed: {error}"))?;
            if let Some(starts_at) = answer.history_starts_at {
                return Err(format!(
                    "{CATCH_UP_HISTORY_PRUNED}: `{}` holds blocks from {starts_at} only, not {from_height} (tip_height={})",
                    source.target, answer.tip_height
                ));
            }
            // One answer of the window: its archives stay until they are read
            // or the window ends, since the preflight reads all of the
            // window's blocks before its first archive.
            let mut archives = source
                .archives
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let requested = from_height..from_height.saturating_add(limit);
            let mut blocks = Vec::with_capacity(answer.blocks.len());
            for entry in answer.blocks {
                if let Some(archive) = entry.archive {
                    if requested.contains(&entry.block.header.height) {
                        archives.admit(
                            &entry.block.header.batch_kind,
                            &entry.block.header.batch_id,
                            archive,
                        );
                    }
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
                .take(&key);
            match cached {
                Some(entry) => to_value(serde_json::to_value(vec![entry])),
                None => source.read(data_dir, "batch_archive", params, timeout_ms),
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
        if let Err(error) = clear_stale_catch_up_stages(&work_root) {
            eprintln!("validator catch-up `{local_node_id}`: {error}");
        }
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
        let work_name = format!(
            "{}-{}-{}",
            transport_artifact_component(&peer),
            std::process::id(),
            WORK_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let work_dir = work_root.join(&work_name);
        sessions[&peer].begin_archive_window(
            work_root
                .join(CATCH_UP_ARCHIVE_STAGE_PARENT)
                .join(format!("{CATCH_UP_ARCHIVE_STAGE_PREFIX}{work_name}")),
        );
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
        // The window is over, applied or not.
        sessions[&peer].clear_archives();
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
mod archive_cache_tests {
    use super::*;

    fn archive(batch_id: &str, bytes: usize) -> BatchArchiveEntry {
        BatchArchiveEntry {
            batch_kind: "transparent".to_string(),
            batch_id: batch_id.to_string(),
            payload_hash: String::new(),
            payload_json: "x".repeat(bytes),
        }
    }

    #[test]
    fn keeps_only_the_named_batch_within_the_byte_budget() {
        let mut cache = CatchUpArchiveCache::default();
        assert!(!cache.admit("transparent", "a", archive("b", 10)));
        assert!(!cache.admit("governance", "a", archive("a", 10)));
        assert!(cache.admit("transparent", "a", archive("a", 10)));
        let half = CATCH_UP_ARCHIVE_CACHE_MAX_BYTES / 2;
        assert!(cache.admit("transparent", "b", archive("b", half)));
        assert!(!cache.admit("transparent", "c", archive("c", half)));
        assert_eq!(cache.payload_bytes, 10 + half);
        // The same batch again replaces its entry instead of counting twice.
        assert!(cache.admit("transparent", "a", archive("a", 20)));
        assert_eq!(cache.payload_bytes, 20 + half);
        let key = ("transparent".to_string(), "b".to_string());
        assert_eq!(
            cache.take(&key).map(|entry| entry.payload_json.len()),
            Some(half)
        );
        assert_eq!(cache.payload_bytes, 20);
        cache.clear();
        assert!(cache.entries.is_empty());
        assert_eq!(cache.payload_bytes, 0);
    }

    #[test]
    fn stages_beyond_the_memory_budget_within_the_window_and_clears_the_folder() {
        let dir = std::env::temp_dir().join(format!(
            "postfiat-archive-stage-{}",
            std::process::id()
        ));
        let mut cache = CatchUpArchiveCache::default();
        cache.begin_window(dir.clone());
        let full = CATCH_UP_ARCHIVE_CACHE_MAX_BYTES;
        assert!(cache.admit("transparent", "a", archive("a", full)));
        // Over the memory budget: staged in the window's folder.
        assert!(cache.admit("transparent", "b", archive("b", 10)));
        assert_eq!((cache.entries.len(), cache.staged.len()), (1, 1));
        let key = ("transparent".to_string(), "b".to_string());
        assert_eq!(
            cache.take(&key).map(|entry| entry.payload_json.len()),
            Some(10)
        );
        assert_eq!(cache.staged_bytes, 0);
        // The staging budget holds.
        let mut staged = 0;
        while cache.admit("transparent", &format!("s{staged}"), archive(&format!("s{staged}"), full)) {
            staged += 1;
        }
        assert_eq!(staged, CATCH_UP_ARCHIVE_STAGE_MAX_BYTES / full - 1);
        assert!(cache.staged_bytes <= CATCH_UP_ARCHIVE_STAGE_MAX_BYTES);
        assert!(dir.exists());
        cache.clear();
        assert!(!dir.exists(), "the window's folder outlived it");
        assert_eq!((cache.staged.len(), cache.staged_bytes), (0, 0));
        // Without a window nothing is staged.
        assert!(!cache.admit("transparent", "c", archive("c", full + 1)));
    }
}

#[cfg(test)]
mod archive_window_tests {
    use super::*;

    const BLOCKS: u64 = 64;
    const ARCHIVE_BYTES: usize = 128 * 1024;
    const PER_ANSWER: u64 = 12;

    fn block(height: u64) -> serde_json::Value {
        serde_json::json!({
            "header": {
                "height": height,
                "parent_hash": format!("parent-{height}"),
                "batch_kind": "transparent",
                "batch_id": format!("batch-{height}"),
                "state_root": "root",
                "receipt_count": 0,
                "certificate_id": "certificate",
                "certificate": { "validators": [], "quorum": 0, "votes": [] },
                "block_hash": format!("block-{height}"),
            },
            "receipt_ids": [],
        })
    }

    fn archive(batch_id: &str) -> serde_json::Value {
        serde_json::json!({
            "batch_kind": "transparent",
            "batch_id": batch_id,
            "payload_hash": "hash",
            "payload_json": "x".repeat(ARCHIVE_BYTES),
        })
    }

    /// The second read's probe on the real session: a 64-block window with
    /// 8 MiB of archives, served at most 12 blocks per answer. The preflight
    /// (`fetch_in_shrinking_windows`, then one archive read per block in
    /// height order) must find every archive that came with the blocks
    /// instead of reading it again from the peer.
    #[test]
    fn a_window_reads_each_archive_once_across_its_answers() {
        static RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "postfiat-archive-window-{}-{}",
            std::process::id(),
            RUN.fetch_add(1, Ordering::Relaxed)
        ));
        let dir = root.join("validator-0");
        init_consensus_v2(InitConsensusV2Options {
            data_dir: dir.clone(),
            chain_id: "postfiat-archive-window-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 6,
            activation_height: 1,
            storage_activation_height: None,
        })
        .expect("init");
        let local = status(NodeOptions {
            data_dir: dir.clone(),
        })
        .expect("status");
        let mut topology = postfiat_network::local_topology(
            NetworkDomain {
                chain_id: local.chain_id.clone(),
                genesis_hash: local.genesis_hash.clone(),
                protocol_version: local.protocol_version,
            },
            6,
            20_000,
        )
        .expect("topology");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        topology
            .peers
            .iter_mut()
            .find(|peer| peer.node_id == "validator-1")
            .expect("validator-1")
            .p2p_port = listener.local_addr().expect("address").port();
        // validator-1 serves honest-shaped answers and counts the reads.
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut reads = BTreeMap::<String, u64>::new();
            while let Ok(line) = read_transport_line(&stream, "catch-up request") {
                let request: serde_json::Value = serde_json::from_str(&line).expect("request");
                let method = request["method"].as_str().expect("method").to_string();
                let params: serde_json::Value =
                    serde_json::from_str(request["params_json"].as_str().expect("params"))
                        .expect("params JSON");
                *reads.entry(method.clone()).or_default() += 1;
                let result = if method == "certified_blocks" {
                    let from = params["from_height"].as_u64().expect("from");
                    let limit = params["limit"].as_u64().expect("limit");
                    let last = (from + limit.min(PER_ANSWER) - 1).min(BLOCKS);
                    let blocks = (from..=last)
                        .map(|height| {
                            serde_json::json!({
                                "block": block(height),
                                "archive": archive(&format!("batch-{height}")),
                            })
                        })
                        .collect::<Vec<_>>();
                    serde_json::json!({ "blocks": blocks, "tip_height": BLOCKS })
                } else {
                    serde_json::json!([archive(params["batch_id"].as_str().expect("id"))])
                };
                let response = serde_json::json!({
                    "schema": TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA,
                    "topology_id": request["topology_id"],
                    "from": "validator-1",
                    "request_message_id": request["frame"]["message_id"],
                    "result": result,
                });
                if writeln!(stream, "{response}").is_err() {
                    break;
                }
            }
            reads
        });
        let session = TransportCatchUpSession::new(
            topology,
            "validator-0".to_string(),
            "validator-1".to_string(),
            local,
        );
        let stage_dir = root.join("window-archives");
        session.begin_archive_window(stage_dir.clone());
        let blocks = fetch_in_shrinking_windows(
            1,
            BLOCKS,
            |block: &BlockRecord| block.header.height,
            |from_height, limit| {
                let value = transport_catch_up_call(
                    &dir,
                    &session,
                    "blocks",
                    serde_json::json!({ "from_height": from_height, "limit": limit }),
                    5_000,
                )?;
                serde_json::from_value::<Vec<BlockRecord>>(value).map_err(|error| error.to_string())
            },
        )
        .expect("blocks");
        assert_eq!(blocks.len() as u64, BLOCKS);
        for block in blocks.values() {
            let value = transport_catch_up_call(
                &dir,
                &session,
                "batch_archive",
                serde_json::json!({
                    "batch_kind": block.header.batch_kind,
                    "batch_id": block.header.batch_id,
                    "limit": 1,
                }),
                5_000,
            )
            .expect("archive");
            let archives: Vec<BatchArchiveEntry> = serde_json::from_value(value).expect("entries");
            assert_eq!(archives.len(), 1);
            assert_eq!(archives[0].batch_id, block.header.batch_id);
            assert_eq!(archives[0].payload_json.len(), ARCHIVE_BYTES);
        }
        session.clear_archives();
        let stage_left = stage_dir.exists();
        drop(session);
        let reads = peer.join().expect("peer");
        std::fs::remove_dir_all(&root).expect("cleanup");
        assert_eq!(
            (
                reads.get("certified_blocks").copied().unwrap_or(0),
                reads.get("batch_archive").copied().unwrap_or(0)
            ),
            (6, 0),
            "reads of a 64-block, 8 MiB window: {reads:?}"
        );
        assert!(!stage_left, "the window's staged archives outlived it");
    }
}

#[cfg(test)]
mod archive_restart_tests {
    use super::*;

    const KILLED_ROOT: &str = "POSTFIAT_KILLED_STAGE_ROOT";

    /// Run by the test below in a child process: stages an archive, then
    /// exits abruptly, without unwinding or dropping anything.
    #[test]
    #[ignore = "child process of a_folder_left_by_a_killed_process_is_removed_at_the_next_start"]
    fn killed_process_child() {
        let Ok(root) = std::env::var(KILLED_ROOT) else {
            return;
        };
        let mut cache = CatchUpArchiveCache::default();
        cache.begin_window(
            PathBuf::from(root)
                .join(CATCH_UP_ARCHIVE_STAGE_PARENT)
                .join(format!("{CATCH_UP_ARCHIVE_STAGE_PREFIX}killed")),
        );
        let archive = |id: &str, size: usize| BatchArchiveEntry {
            batch_kind: "transparent".to_string(),
            batch_id: id.to_string(),
            payload_hash: "hash".to_string(),
            payload_json: "x".repeat(size),
        };
        assert!(cache.admit("transparent", "a", archive("a", CATCH_UP_ARCHIVE_CACHE_MAX_BYTES)));
        assert!(cache.admit("transparent", "b", archive("b", 1024)));
        std::process::abort();
    }

    #[test]
    fn a_folder_left_by_a_killed_process_is_removed_at_the_next_start() {
        let root = std::env::temp_dir().join(format!(
            "postfiat-killed-stage-{}-{}",
            std::process::id(),
            unix_ms_now()
        ));
        let child = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "validator_catch_up::archive_restart_tests::killed_process_child",
                "--ignored",
                "--test-threads=1",
            ])
            .env(KILLED_ROOT, &root)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run the child");
        assert!(!child.success(), "the child was not killed: {child:?}");
        let stages = root.join(CATCH_UP_ARCHIVE_STAGE_PARENT);
        let left = stages.join(format!("{CATCH_UP_ARCHIVE_STAGE_PREFIX}killed"));
        assert!(left.join("archive-0.json").exists(), "the child staged nothing");
        // Not a window's folder: a start leaves it alone.
        let other = stages.join("operator-notes");
        std::fs::create_dir_all(&other).expect("other folder");

        let data_dir = root.join("data");
        let worker = ValidatorCatchUpWorker::start(
            data_dir.clone(),
            NetworkTopology {
                topology_id: "test".to_string(),
                chain_id: "test".to_string(),
                genesis_hash: "genesis".to_string(),
                protocol_version: 1,
                peers: Vec::new(),
            },
            "validator-0".to_string(),
            root.clone(),
            1_000,
            false,
        )
        .expect("start");
        drop(worker);
        let removed = !left.exists();
        let kept = other.exists();
        let _ = std::fs::remove_dir_all(&root);
        assert!(removed, "the killed process's staged archives survived a start");
        assert!(kept, "a start removed a folder that is not a window's");
    }
}
