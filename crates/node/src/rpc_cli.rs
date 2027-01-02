#[derive(Debug, Clone, serde::Serialize)]
struct RpcServeEventRecord {
    schema: String,
    node_id: String,
    request_index: u64,
    peer_addr: String,
    id: String,
    method: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    handler_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    handler_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fastpay_phases: Option<postfiat_node::FastPayPhases>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fastpay_redb_lease_wait_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fastpay_wal_fdatasync_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fastpay_ledger_cache_hit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fastpay_redb_opened: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fastpay_order_lru_hit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mempool_submit_peer_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mempool_submit_total_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    orchard_batch_create_peer_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    orchard_batch_create_total_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    orchard_batch_create_active_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_class: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
struct RpcServeReport {
    schema: String,
    node_id: String,
    bind_address: String,
    event_log: Option<String>,
    max_requests: u64,
    child_timeout_ms: u64,
    child_isolation: RpcChildIsolationReport,
    request_count: u64,
    ok_count: u64,
    error_count: u64,
    mempool_submit_signed_transfer_count: u64,
    mempool_submit_signed_transfer_finality_count: u64,
    orchard_batch_create_count: u64,
    max_mempool_submit_per_peer: u64,
    max_mempool_submit_total: u64,
    max_orchard_batch_create_per_peer: u64,
    max_orchard_batch_create_total: u64,
    max_orchard_batch_create_concurrent: u64,
    max_child_dispatch_concurrent: u64,
    max_child_dispatch_per_peer: u64,
    invalid_signature_count: u64,
    duplicate_transaction_count: u64,
    request_too_large_count: u64,
    mempool_submit_rate_limited_count: u64,
    mempool_submit_global_rate_limited_count: u64,
    orchard_batch_create_rate_limited_count: u64,
    orchard_batch_create_global_rate_limited_count: u64,
    orchard_batch_create_concurrency_limited_count: u64,
    orchard_batch_create_not_public_safe_count: u64,
    child_dispatch_concurrency_limited_count: u64,
    rpc_child_timeout_count: u64,
    method_not_allowed_count: u64,
    read_only: bool,
    mempool_submit_finality_enabled: bool,
    orchard_batch_create_enabled: bool,
    owned_lane_enabled: bool,
    requests: Vec<RpcServeEventRecord>,
    verified: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
struct RpcChildIsolationReport {
    process_per_request: bool,
    request_file_spooled: bool,
    stdin_null: bool,
    stdout_stderr_piped: bool,
    environment_cleared: bool,
    current_dir_canonical_data_dir: bool,
    timeout_enforced: bool,
}

#[derive(Debug, Clone)]
struct RpcServeOptions {
    data_dir: PathBuf,
    spool_dir: PathBuf,
    ready_file: PathBuf,
    bind_host: String,
    port: u16,
    max_requests: usize,
    timeout_ms: u64,
    child_timeout_ms: u64,
    event_log: Option<PathBuf>,
    allow_mempool_submit: bool,
    allow_mempool_submit_finality: bool,
    allow_orchard_batch_create: bool,
    owned_lane_enabled: bool,
    allow_private_action_admission: bool,
    finality_topology_file: PathBuf,
    finality_key_file: PathBuf,
    finality_proposal_key_file: Option<PathBuf>,
    /// `--finality-signer-socket`: the signer process that signs in place
    /// of the key files, which then name this socket.
    finality_signer_socket: Option<PathBuf>,
    finality_artifact_root: PathBuf,
    finality_timeout_ms: u64,
    finality_send_retries: usize,
    finality_retry_backoff_ms: u64,
    finality_vote_phase_deadline_ms: u64,
    finality_quorum_early_full_propagation: bool,
    max_mempool_submit_per_peer: u64,
    max_mempool_submit_total: u64,
    max_orchard_batch_create_per_peer: u64,
    max_orchard_batch_create_total: u64,
    max_orchard_batch_create_concurrent: u64,
    max_child_dispatch_concurrent: u64,
    max_child_dispatch_per_peer: u64,
    keep_alive: bool,
    rpc_profile: RpcServeProfile,
    max_replica_lag_blocks: u64,
}

struct RpcServeConnectionContext {
    validator_profile: bool,
    root_accounts: bool,
    max_request_bytes: usize,
    data_dir: PathBuf,
    spool_dir: PathBuf,
    node_id: String,
    peer_addr: String,
    allow_mempool_submit: bool,
    allow_mempool_submit_finality: bool,
    allow_orchard_batch_create: bool,
    owned_lane_enabled: bool,
    allow_private_action_admission: bool,
    owned_certificate_domain: postfiat_types::OwnedCertificateDomain,
    child_timeout_ms: u64,
    finality_topology_file: PathBuf,
    finality_key_file: PathBuf,
    finality_proposal_key_file: Option<PathBuf>,
    /// `--finality-signer-socket`: the signer process that signs in place
    /// of the key files, which then name this socket.
    finality_signer_socket: Option<PathBuf>,
    finality_artifact_root: PathBuf,
    finality_timeout_ms: u64,
    finality_send_retries: usize,
    finality_retry_backoff_ms: u64,
    finality_vote_phase_deadline_ms: u64,
    finality_quorum_early_full_propagation: bool,
    max_mempool_submit_per_peer: u64,
    max_mempool_submit_total: u64,
    max_orchard_batch_create_per_peer: u64,
    max_orchard_batch_create_total: u64,
    max_orchard_batch_create_concurrent: u64,
    max_child_dispatch_concurrent: u64,
    max_child_dispatch_per_peer: u64,
    private_submit_state: Arc<Mutex<RpcServeMempoolSubmitState>>,
    mempool_submit_state: Arc<Mutex<RpcServeMempoolSubmitState>>,
    orchard_batch_create_state: Arc<Mutex<RpcServeMempoolSubmitState>>,
    child_dispatch_state: Arc<Mutex<RpcServeMempoolSubmitState>>,
    mempool_mutation_lock: Arc<Mutex<()>>,
    finality_submit_lock: Arc<Mutex<()>>,
    health_cache: Arc<Mutex<RpcServeHealthCache>>,
    read_cache: Arc<Mutex<RpcServeReadCache>>,
    fastswap_service: Arc<Mutex<Option<crate::fastswap_service::FastSwapValidatorServiceV1>>>,
    runtime_metrics: Arc<RpcServeRuntimeMetrics>,
    rpc_profile: RpcServeProfile,
    max_replica_lag_blocks: u64,
}

#[derive(Debug, Default)]
struct RpcServeRuntimeMetrics {
    active_connections: AtomicU64,
    peak_active_connections: AtomicU64,
    accepted_connection_count: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RpcServeRuntimeMetricsSnapshot {
    active_connections: u64,
    active_connection_limit: u64,
    peak_active_connections: u64,
    accepted_connection_count: u64,
}

impl RpcServeRuntimeMetrics {
    fn connection_opened(&self) {
        let active = self
            .active_connections
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        self.accepted_connection_count
            .fetch_add(1, Ordering::Relaxed);
        self.peak_active_connections
            .fetch_max(active, Ordering::AcqRel);
    }

    fn snapshot(&self) -> RpcServeRuntimeMetricsSnapshot {
        RpcServeRuntimeMetricsSnapshot {
            active_connections: self.active_connections.load(Ordering::Acquire),
            active_connection_limit: MAX_RPC_SERVE_ACTIVE_CONNECTIONS as u64,
            peak_active_connections: self.peak_active_connections.load(Ordering::Acquire),
            accepted_connection_count: self.accepted_connection_count.load(Ordering::Relaxed),
        }
    }
}

struct RpcServeActiveConnectionGuard(Arc<RpcServeRuntimeMetrics>);

impl Drop for RpcServeActiveConnectionGuard {
    fn drop(&mut self) {
        self.0.active_connections.fetch_sub(1, Ordering::AcqRel);
    }
}

// Hard ceiling on how long one connection may keep a single request read
// outstanding. The socket-level `SO_RCVTIMEO` from `set_stream_timeout` only
// bounds one recv syscall, so a client trickling bytes (or stalling half-open
// mid-request) could otherwise hold its connection slot forever — the
// validator-0 RPC accept-queue wedge class
// (docs/postmortems/devnet-registry-continuation-wedge-2026-08-31.md).
const RPC_SERVE_CONNECTION_READ_TIMEOUT_MS: u64 = 30_000;
// Limit retained events and child dispatches even when a client reuses one socket.
const RPC_SERVE_MAX_REQUESTS_PER_CONNECTION: u64 = 64;

fn rpc_serve_connection_request_budget_allows(handled: u64) -> bool {
    handled < RPC_SERVE_MAX_REQUESTS_PER_CONNECTION
}

/// Bounds every read on one RPC connection by a per-request deadline in
/// addition to the per-syscall socket timeout, so a stalled or trickling
/// client is dropped without affecting other connections.
struct RpcServeDeadlineStream {
    stream: TcpStream,
    per_read_timeout: Duration,
    read_budget: Duration,
    read_deadline: Instant,
}

impl RpcServeDeadlineStream {
    fn new(stream: TcpStream, per_read_timeout_ms: u64) -> Self {
        let per_read_timeout = Duration::from_millis(per_read_timeout_ms.max(1));
        let read_budget =
            per_read_timeout.min(Duration::from_millis(RPC_SERVE_CONNECTION_READ_TIMEOUT_MS));
        Self {
            stream,
            per_read_timeout,
            read_budget,
            read_deadline: Instant::now() + read_budget,
        }
    }

    /// Start a fresh bounded read budget for the next request frame.
    fn reset_read_deadline(&mut self) {
        self.read_deadline = Instant::now() + self.read_budget;
    }

    fn writer(&self) -> Result<TransportValidatorAnswerWriter<'_>, String> {
        self.stream
            .set_write_timeout(Some(self.per_read_timeout))
            .map_err(|e| e.to_string())?;
        standalone_transport_writer(&self.stream)
    }

    fn tcp_stream_mut(&mut self) -> &mut TcpStream {
        &mut self.stream
    }
}

impl Read for RpcServeDeadlineStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let remaining = self.read_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "rpc serve connection read deadline exceeded",
            ));
        }
        self.stream
            .set_read_timeout(Some(remaining.min(self.per_read_timeout)))?;
        self.stream.read(buf)
    }
}

#[derive(Debug, Clone, serde::Serialize)]
struct RpcMempoolSubmitSignedTransferFinalityReport {
    schema: String,
    tx_id: String,
    finality: TxFinalityReport,
    round_report_file: String,
    artifact_dir: String,
    readiness_wait_ms: f64,
    mempool_submit_ms: f64,
    mempool_batch_ms: f64,
    certified_round_ms: f64,
    total_ms: f64,
    certified_sends_deferred: bool,
    round_ok: bool,
    idempotent_replay: bool,
    step_timings: RpcFinalityStepTimings,
}

/// Wall time of the finality RPC steps around the certified round that the
/// round's own timers do not cover, in the order they run.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
struct RpcFinalityStepTimings {
    /// View preparation and the local-proposer check.
    view_and_proposer_ms: f64,
    /// Full status reads in view preparation and the local-proposer check.
    view_and_proposer_status_reads: u32,
    /// Mempool admission, batch and certified round.
    mempool_round_ms: f64,
    /// Serializing and writing rpc-finality-round.json.
    round_report_write_ms: f64,
}

fn rpc_finality_step_timings(
    (view_and_proposer_ms, view_and_proposer_status_reads): (f64, u32),
    round: &TransportPeerCertifiedMempoolRoundReport,
    round_report_write_ms: f64,
) -> RpcFinalityStepTimings {
    RpcFinalityStepTimings {
        view_and_proposer_ms,
        view_and_proposer_status_reads,
        mempool_round_ms: round.total_ms,
        round_report_write_ms,
    }
}

#[derive(Debug, Default)]
struct RpcServeMempoolSubmitState {
    counts_by_peer: BTreeMap<String, std::collections::VecDeque<Instant>>,
    total_timestamps: std::collections::VecDeque<Instant>,
    active_count: u64,
    peer_active_counts: BTreeMap<String, u64>,
}

#[derive(Debug, Default)]
struct RpcServeHealthCache {
    status: Option<StatusReport>,
    /// The validator-registry update count for `server_info` and the completion
    /// stamp of the refresh that read it. `server_info` uses it only while that
    /// refresh is the cached status's, so the count and the height come from one
    /// read under one lease. `status` never needs it.
    registry_update_count: Option<(Instant, Result<u64, String>)>,
    mempool: Option<(RpcServeHealthStamp, postfiat_types::MempoolState)>,
    status_started_at: Option<Instant>,
    status_checked_at: Option<Instant>,
    mempool_checked_at: Option<Instant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RpcServeHealthStamp(Vec<(u64, u128)>);

#[derive(Debug, Clone, Copy)]
struct RpcServeMempoolSubmitCounters {
    peer_count: u64,
    total_count: u64,
    active_count: u64,
}

#[derive(Debug)]
struct RpcServeActiveCounterGuard {
    state: Arc<Mutex<RpcServeMempoolSubmitState>>,
    peer_addr: Option<String>,
}

static RPC_SERVE_SPOOL_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
const RPC_SERVE_SPOOL_DIR_ATTEMPTS: u32 = 128;
const DEFAULT_RPC_CHILD_DISPATCH_CONCURRENT: u64 = 8;
const DEFAULT_RPC_CHILD_DISPATCH_PER_PEER: u64 = 4;
const RPC_ORCHARD_ACTION_SPOOL_MAX_REQUEST_BYTES: u64 = MAX_RPC_REQUEST_BYTES as u64;
const RPC_ORCHARD_ACTION_SPOOL_MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const RPC_SERVE_RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
const RPC_SERVE_HEALTH_STAMP_MAX_AGE: Duration = Duration::from_secs(1);
/// While the validator process holds the database to commit a block, `status`
/// answers with the report read before that commit began, for at most this
/// long. To a caller it looks like a validator that has not committed the
/// block yet, which every caller already has to tolerate.
const RPC_SERVE_STATUS_COMMIT_WINDOW_MAX_AGE: Duration = Duration::from_secs(30);
/// How long a `status` refresh waits for the database when such a report exists.
const RPC_SERVE_STATUS_REFRESH_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, serde::Serialize)]
struct RpcServeReadinessReport {
    schema: String,
    ready: bool,
    degraded: bool,
    node_id: String,
    bind_address: String,
    data_dir: String,
    data_dir_readable: bool,
    spool_dir: String,
    spool_probe_ok: bool,
    event_log: Option<String>,
    event_log_writable: bool,
    local_state_loaded: bool,
    listener_bound: bool,
    finality_enabled: bool,
    finality_topology_available: bool,
    finality_key_available: bool,
    telemetry_failure_count: u64,
    last_telemetry_error: Option<String>,
}

impl Drop for RpcServeActiveCounterGuard {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.active_count = state.active_count.saturating_sub(1);
            if let Some(peer_addr) = self.peer_addr.as_ref() {
                if let Some(peer_active) = state.peer_active_counts.get_mut(peer_addr) {
                    *peer_active = peer_active.saturating_sub(1);
                    if *peer_active == 0 {
                        state.peer_active_counts.remove(peer_addr);
                    }
                }
            }
        }
    }
}

fn rpc_finality_required_u64_param(
    params: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<u64>, (String, String)> {
    let Some(value) = params.get(key) else {
        return Ok(None);
    };
    if let Some(number) = value.as_u64() {
        return Ok(Some(number));
    }
    Err((
        "rpc_protocol_error".to_string(),
        format!("{key} must be an unsigned integer"),
    ))
}

/// Reads an optional string requirement of the proxy parent-wait contract
/// strictly: a key that is present must carry a JSON string. JSON null means
/// "no requirement", because the wallet proxy sends
/// `proxy_required_state_root: route.required_state_root` where the route
/// value is `status.state_root || null` (wallet-proxy/rpc-routing.js). Any
/// other non-string type is rejected. Previously such a key was silently
/// treated as absent, so a wrong-typed root or parent-hash requirement waived
/// the parent binding and the proposer could build on whichever root it held.
fn rpc_finality_required_str_param(
    params: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<String>, (String, String)> {
    match params.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err((
            "rpc_protocol_error".to_string(),
            format!("{key} must be a string"),
        )),
    }
}

fn wait_for_rpc_finality_required_parent(
    context: &RpcServeConnectionContext,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<f64, (String, String)> {
    wait_for_rpc_finality_required_parent_status(context, params).map(|(wait_ms, _)| wait_ms)
}

/// Waits for the required parent and returns the status read that matched it,
/// or `None` when the request names no parent.
fn wait_for_rpc_finality_required_parent_status(
    context: &RpcServeConnectionContext,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<(f64, Option<StatusReport>), (String, String)> {
    wait_for_parent_status_with(context, params, postfiat_node::read_status)
}

fn wait_for_parent_status_with(
    context: &RpcServeConnectionContext,
    params: &serde_json::Map<String, serde_json::Value>,
    read: fn(NodeOptions) -> std::io::Result<StatusReport>,
) -> Result<(f64, Option<StatusReport>), (String, String)> {
    let Some(required_height) = rpc_finality_required_u64_param(
        params,
        "proxy_required_current_height",
    )? else {
        // A root or parent-hash pin only means something relative to the
        // pinned height; without it the pin cannot be honoured, so it is
        // rejected instead of being ignored. Null pins stay "no requirement".
        for key in ["proxy_required_state_root", "proxy_required_parent_hash"] {
            if rpc_finality_required_str_param(params, key)?.is_some() {
                return Err((
                    "rpc_protocol_error".to_string(),
                    format!("{key} requires proxy_required_current_height"),
                ));
            }
        }
        return Ok((0.0, None));
    };
    let required_state_root =
        rpc_finality_required_str_param(params, "proxy_required_state_root")?;
    let required_parent_hash =
        rpc_finality_required_str_param(params, "proxy_required_parent_hash")?;
    let timeout_ms = rpc_finality_required_u64_param(params, "proxy_readiness_timeout_ms")?
        .unwrap_or(context.finality_timeout_ms)
        .min(context.finality_timeout_ms.max(1));
    let started = Instant::now();
    let mut last_status_error = None;
    loop {
        // Polled every 20 ms: the read summary keeps the poll off the store.
        let local_status = match read(NodeOptions {
            data_dir: context.data_dir.clone(),
        }) {
            Ok(status) => status,
            Err(error) => {
                let message = format!("finality parent readiness status failed: {error}");
                if monotonic_elapsed_ms(started) >= timeout_ms as f64 {
                    return Err(("rpc_finality_parent_wait_failed".to_string(), message));
                }
                last_status_error = Some(message);
                std::thread::sleep(std::time::Duration::from_millis(20));
                continue;
            }
        };
        if let Some(error) = rpc_finality_parent_stale_error(
            &context.node_id,
            required_height,
            required_parent_hash.as_deref(),
            required_state_root.as_deref(),
            local_status.block_height,
            &local_status.block_tip_hash,
            &local_status.state_root,
        ) {
            return Err(error);
        }
        let height_matches = local_status.block_height == required_height;
        let root_matches = required_state_root
            .as_ref()
            .map(|root| local_status.state_root == *root)
            .unwrap_or(true);
        let parent_hash_matches = required_parent_hash
            .as_ref()
            .map(|hash| local_status.block_tip_hash == *hash)
            .unwrap_or(true);
        if height_matches && root_matches && parent_hash_matches {
            return Ok((monotonic_elapsed_ms(started), Some(local_status)));
        }
        if monotonic_elapsed_ms(started) >= timeout_ms as f64 {
            let root_requirement = required_state_root
                .as_deref()
                .unwrap_or("<any>");
            let hash_requirement = required_parent_hash
                .as_deref()
                .unwrap_or("<any>");
            let status_error_suffix = last_status_error
                .as_deref()
                .map(|error| format!("; last status error: {error}"))
                .unwrap_or_default();
            return Err((
                "rpc_finality_parent_not_ready".to_string(),
                format!(
                    "finality proposer `{}` did not reach required parent height {} hash {} root {} before {}ms; observed height {} hash {} root {}{}",
                    context.node_id,
                    required_height,
                    hash_requirement,
                    root_requirement,
                    timeout_ms,
                    local_status.block_height,
                    local_status.block_tip_hash,
                    local_status.state_root,
                    status_error_suffix,
                ),
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[allow(clippy::too_many_arguments)]
fn rpc_finality_parent_stale_error(
    node_id: &str,
    required_height: u64,
    required_parent_hash: Option<&str>,
    required_state_root: Option<&str>,
    observed_height: u64,
    observed_parent_hash: &str,
    observed_state_root: &str,
) -> Option<(String, String)> {
    if observed_height <= required_height {
        return None;
    }
    Some((
        "rpc_finality_parent_stale".to_string(),
        format!(
            "finality proposer `{node_id}` already advanced past required parent height {required_height} hash {} root {}; observed height {observed_height} hash {observed_parent_hash} root {observed_state_root}",
            required_parent_hash.unwrap_or("<any>"),
            required_state_root.unwrap_or("<any>"),
        ),
    ))
}

fn rpc_finality_proposer_mismatch(
    local_node_id: &str,
    expected_proposer: &str,
    block_height: u64,
    view: u64,
) -> Option<(String, String)> {
    if local_node_id == expected_proposer {
        return None;
    }
    Some((
        "rpc_finality_wrong_proposer".to_string(),
        format!(
            "local validator `{local_node_id}` is not deterministic proposer \
             `{expected_proposer}` for height {block_height} view {view}; \
             retry the signed request at `{expected_proposer}`"
        ),
    ))
}

fn require_rpc_finality_local_proposer(
    context: &RpcServeConnectionContext,
    local_status: &StatusReport,
    view: u64,
) -> Result<(), (String, String)> {
    let block_height = local_status.block_height.checked_add(1).ok_or_else(|| {
        (
            "rpc_finality_submit_failed".to_string(),
            "finality proposer height overflow".to_string(),
        )
    })?;
    let proposer = block_proposer_for_status(
        BlockProposerOptions {
            data_dir: context.data_dir.clone(),
            block_height,
            view,
        },
        local_status.clone(),
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality proposer lookup failed: {error}"),
        )
    })?;
    match rpc_finality_proposer_mismatch(
        &local_status.node_id,
        &proposer.proposer,
        block_height,
        view,
    ) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn rpc_serve_method_accepts_proxy_parent_wait(method: &str) -> bool {
    matches!(
        method,
        "transfer_fee_quote"
            | "atomic_swap_fee_quote"
            | "asset_fee_quote"
            | "escrow_fee_quote"
            | "nft_fee_quote"
            | "offer_fee_quote"
    )
}

/// True when the request carries any proxy parent pin. The rpc-serve
/// dispatcher routes a pinned fee-quote request through the parent wait on
/// this predicate (previously only on `proxy_required_current_height`), so a
/// root or parent-hash pin sent without the height is rejected there instead
/// of being ignored.
fn rpc_serve_params_carry_proxy_parent_pins(
    params: &serde_json::Map<String, serde_json::Value>,
) -> bool {
    [
        "proxy_required_current_height",
        "proxy_required_state_root",
        "proxy_required_parent_hash",
    ]
    .iter()
    .any(|key| params.contains_key(*key))
}

const RPC_OWNED_SIGN_DECOMPRESSED_MAX_BYTES: u64 = 128 * 1024;
const RPC_OWNED_SIGN_ENCODED_MAX_BYTES: usize = 256 * 1024;

fn rpc_owned_sign_order_json(request: &RpcRequest, root_accounts: bool) -> Result<String, String> {
    if let Some(order_json) = request.params.get("order_json").and_then(|value| value.as_str()) {
        if !order_json.is_empty() {
            return Ok(order_json.to_string());
        }
    }
    let encoded = request
        .params
        .get("order_json_gzip_base64")
        .and_then(|value| value.as_str())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "requires order_json or order_json_gzip_base64".to_string())?;
    let encoded_limit = RPC_OWNED_SIGN_ENCODED_MAX_BYTES;
    let decoded_limit = if root_accounts {
        262_144
    } else {
        RPC_OWNED_SIGN_DECOMPRESSED_MAX_BYTES
    };
    if encoded.len() > encoded_limit {
        return Err("compressed order exceeds encoded byte cap".to_string());
    }
    let compressed = BASE64_STANDARD
        .decode(encoded)
        .map_err(|error| format!("compressed order base64 decode failed: {error}"))?;
    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut limited = (&mut decoder).take(decoded_limit + 1);
    let mut order_json = String::new();
    limited
        .read_to_string(&mut order_json)
        .map_err(|error| format!("compressed order gzip decode failed: {error}"))?;
    if order_json.len() as u64 > decoded_limit {
        return Err("compressed order exceeds decompressed byte cap".to_string());
    }
    if order_json.is_empty() {
        return Err("compressed order decoded to an empty value".to_string());
    }
    Ok(order_json)
}

fn rpc_owned_json_response(
    id: &str,
    value_json: String,
    serialization_error: &str,
) -> RpcResponse {
    match serde_json::from_str::<serde_json::Value>(&value_json) {
        Ok(value) => success_response(id, &value, vec![]).unwrap_or_else(|_| {
            rpc_serve_error_response(id, "rpc_internal", serialization_error)
        }),
        Err(_) => rpc_serve_error_response(id, "rpc_internal", serialization_error),
    }
}

fn rpc_serve_accept_budget_allows(accepted_count: usize, max_requests: usize) -> bool {
    accepted_count < max_requests
}

include!("rpc_serve_runtime.rs");
include!("private_action_rpc.rs");

fn receive_rpc_serve_event(
    event_receiver: &mpsc::Receiver<(Option<RpcServeEventRecord>, bool)>,
    active_connections: &mut usize,
    requests: &mut Vec<RpcServeEventRecord>,
    event_writer: &mut Option<std::fs::File>,
    ready_file: &Path,
    readiness: &Arc<Mutex<RpcServeReadinessReport>>,
) -> Result<(), String> {
    let (event, connection_closed) = event_receiver
        .recv()
        .map_err(|error| format!("rpc serve worker channel receive failed: {error}"))?;
    if connection_closed {
        *active_connections = active_connections.saturating_sub(1);
    }
    if let Some(event) = event {
        write_rpc_serve_event_or_degrade(event_writer, &event, ready_file, readiness);
        requests.push(event);
    }
    Ok(())
}

fn drain_rpc_serve_events(
    event_receiver: &mpsc::Receiver<(Option<RpcServeEventRecord>, bool)>,
    active_connections: &mut usize,
    requests: &mut Vec<RpcServeEventRecord>,
    event_writer: &mut Option<std::fs::File>,
    ready_file: &Path,
    readiness: &Arc<Mutex<RpcServeReadinessReport>>,
) -> Result<(), String> {
    while let Ok((event, connection_closed)) = event_receiver.try_recv() {
        if connection_closed {
            *active_connections = active_connections.saturating_sub(1);
        }
        if let Some(event) = event {
            write_rpc_serve_event_or_degrade(event_writer, &event, ready_file, readiness);
            requests.push(event);
        }
    }
    Ok(())
}

fn write_rpc_serve_event_or_degrade(
    event_writer: &mut Option<std::fs::File>,
    event: &RpcServeEventRecord,
    ready_file: &Path,
    readiness: &Arc<Mutex<RpcServeReadinessReport>>,
) {
    let Some(writer) = event_writer.as_mut() else {
        return;
    };
    if let Err(error) = write_event_log_line(writer, event) {
        let mut readiness = match readiness.lock() {
            Ok(readiness) => readiness,
            Err(_) => {
                eprintln!("ERROR rpc serve telemetry failed: {error}; readiness lock poisoned");
                *event_writer = None;
                return;
            }
        };
        readiness.degraded = true;
        readiness.event_log_writable = false;
        readiness.telemetry_failure_count = readiness.telemetry_failure_count.saturating_add(1);
        readiness.last_telemetry_error = Some(error.clone());
        *event_writer = None;
        if let Err(ready_error) = write_rpc_serve_readiness(ready_file, &readiness) {
            eprintln!("ERROR rpc serve telemetry failed: {error}; readiness update failed: {ready_error}");
        } else {
            eprintln!("ERROR rpc serve telemetry disabled after write failure: {error}");
        }
    }
}

fn rpc_serve_fastswap_service<'a>(
    context: &'a RpcServeConnectionContext,
) -> std::io::Result<
    std::sync::MutexGuard<'a, Option<crate::fastswap_service::FastSwapValidatorServiceV1>>,
> {
    let mut service = context
        .fastswap_service
        .lock()
        .map_err(|_| std::io::Error::other("FastSwap service lock poisoned"))?;
    if service.is_none() {
        *service = Some(crate::fastswap_service::FastSwapValidatorServiceV1::open(
            &context.data_dir,
            &context.node_id,
        )?);
    }
    service
        .as_mut()
        .ok_or_else(|| std::io::Error::other("FastSwap service initialization failed"))?
        .refresh_canonical(&context.data_dir)?;
    Ok(service)
}

fn parse_fastswap_wire_payload<T: serde::de::DeserializeOwned>(
    value: &str,
    label: &str,
) -> std::io::Result<T> {
    let bytes = if value.starts_with(postfiat_rpc_sdk::FASTSWAP_WIRE_GZIP_BASE64_V2_PREFIX) {
        postfiat_rpc_sdk::decode_fastswap_wire_payload_v2(value).map_err(|error| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{label} wire decode failed: {error}"),
            )
        })?
    } else {
        value.as_bytes().to_vec()
    };
    serde_json::from_slice(&bytes).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{label} parse failed: {error}"),
        )
    })
}

fn request_uses_fastswap_wire_v2(request: &postfiat_rpc_sdk::RpcRequest) -> bool {
    request.params.as_object().is_some_and(|params| {
        params.values().any(|value| {
            value.as_str().is_some_and(|value| {
                value.starts_with(postfiat_rpc_sdk::FASTSWAP_WIRE_GZIP_BASE64_V2_PREFIX)
            })
        })
    })
}

fn fastswap_success_response(
    request: &postfiat_rpc_sdk::RpcRequest,
    value: &serde_json::Value,
) -> postfiat_rpc_sdk::RpcResponse {
    let result = if request_uses_fastswap_wire_v2(request) {
        serde_json::to_string(value)
            .map_err(|error| format!("FastSwap response serialization failed: {error}"))
            .and_then(|json| postfiat_rpc_sdk::encode_fastswap_wire_payload_v2(&json))
            .map(serde_json::Value::String)
    } else {
        Ok(value.clone())
    };
    match result {
        Ok(result) => postfiat_rpc_sdk::success_response(&request.id, &result, vec![])
            .unwrap_or_else(|_| {
                rpc_serve_error_response(
                    &request.id,
                    "rpc_internal",
                    "FastSwap response serialization failed",
                )
            }),
        Err(error) => rpc_serve_error_response(&request.id, "rpc_internal", &error),
    }
}

fn handle_rpc_serve_connection(
    reader: &mut BufReader<RpcServeDeadlineStream>,
    request_index: u64,
    context: &mut RpcServeConnectionContext,
) -> RpcServeEventRecord {
    let handler_started = Instant::now();
    let line = match read_rpc_line_bounded(reader, "rpc serve read", context.max_request_bytes) {
        Ok(line) => line,
        Err(error) => {
            let id = format!("remote-{request_index}");
            let error_code = if error.contains("exceeded") {
                "rpc_request_too_large"
            } else {
                "rpc_read_error"
            };
            let response = rpc_serve_error_response(&id, error_code, &error);
            let written = send_rpc_serve_reply(reader, &response);
            return with_write_outcome(
                rpc_serve_event(
                    &context.node_id,
                    request_index,
                    &context.peer_addr,
                    id,
                    "invalid",
                    None,
                    None,
                    &response,
                ),
                written,
            );
        }
    };
    if let Err(error) = validate_rpc_serve_request_line_bounded(&line, context.max_request_bytes) {
        let id = format!("remote-{request_index}");
        let response = rpc_serve_error_response(&id, "rpc_request_too_large", &error);
        let written = send_rpc_serve_reply(reader, &response);
        return with_write_outcome(
            rpc_serve_event(
                &context.node_id,
                request_index,
                &context.peer_addr,
                id,
                "invalid",
                None,
                None,
                &response,
            ),
            written,
        );
    }

    let request = match serde_json::from_str::<RpcRequest>(&line) {
        Ok(request) => request,
        Err(error) => {
            let id = format!("remote-{request_index}");
            let response = rpc_serve_error_response(
                &id,
                "rpc_parse_error",
                &format!("rpc request parse failed: {error}"),
            );
            let written = send_rpc_serve_reply(reader, &response);
            return with_write_outcome(
                rpc_serve_event(
                    &context.node_id,
                    request_index,
                    &context.peer_addr,
                    id,
                    "invalid",
                    None,
                    None,
                    &response,
                ),
                written,
            );
        }
    };

    if request.id.len() > MAX_RPC_ID_BYTES {
        // Echoing an over-long id could make even this error reply too large
        // to send, so it is answered under a placeholder id.
        let id = format!("remote-{request_index}");
        let response = rpc_serve_error_response(
            &id,
            "rpc_protocol_error",
            &format!(
                "rpc request id of {} bytes exceeds the {MAX_RPC_ID_BYTES}-byte limit",
                request.id.len()
            ),
        );
        let written = send_rpc_serve_reply(reader, &response);
        return with_write_outcome(
            rpc_serve_event(
                &context.node_id,
                request_index,
                &context.peer_addr,
                id,
                "invalid",
                None,
                None,
                &response,
            ),
            written,
        );
    }
    let id = request.id.clone();
    let method = request.method.clone();
    let mut mempool_submit_counts = None;
    let mut orchard_batch_create_counts = None;
    let mut health_cache_hit = false;
    let mut in_process_read_used = false;
    let mut in_process_read_cache_hit = false;
    #[cfg(feature = "keyed-ledger")]
    let publication = postfiat_node::keyed_ledger::check_service_publication(&context.data_dir);
    #[cfg(not(feature = "keyed-ledger"))]
    let publication: std::io::Result<()> = Ok(());
    let selected = context.validator_profile;
    let fastpay_json = postfiat_rpc_sdk::is_fastpay_rpc_method(&method);
    let request_limit = if fastpay_json {
        Some(postfiat_rpc_sdk::FASTPAY_RPC_JSON_FRAME_LIMIT)
    } else if postfiat_rpc_sdk::is_committee_rpc_method(&method)
        || postfiat_rpc_sdk::is_large_profile_submission(&method) {
        None
    } else {
        Some(postfiat_types::root_accounts::MAX_ROOT_RPC_BYTES)
    };
    let mut response = if let Err(error) = publication {
        rpc_serve_error_response(&id, "storage_unavailable", &error.to_string())
    } else if selected && request_limit.is_some_and(|limit| line.len() > limit) {
        rpc_serve_error_response(&id, "rpc_request_too_large", "profile request exceeds the method frame limit")
    } else if let Err(error) = request.validate_for_profiles(context.root_accounts, selected) {
        // The literal parameter name contains a marker forbidden in RPC error messages.
        let message = match error {
            postfiat_rpc_sdk::RpcProtocolError::ParamStringTooLong { key, max_bytes }
                if method == "owned_objects" && key == "owner_public_key_hex" =>
            {
                format!("owned_objects owner key must not exceed {max_bytes} bytes")
            }
            other => other.to_string(),
        };
        rpc_serve_error_response(&id, "rpc_protocol_error", &message)
    } else if rpc_value_contains_key_material(&request.params) {
        rpc_serve_error_response(
            &id,
            "rpc_protocol_error",
            "remote rpc request contains key material fields",
        )
    } else if !rpc_replica_profile_serves(
        context.rpc_profile,
        &method,
        context.allow_private_action_admission,
    ) {
        rpc_serve_error_response(
            &id,
            "method_not_served_by_profile",
            &format!(
                "rpc method `{method}` is not served by the `{}` profile",
                context.rpc_profile.as_str()
            ),
        )
    } else if let Some(refusal) = rpc_replica_lag_refusal_for(&method, &id, context) {
        refusal
    } else if is_private_action_method(&method) {
        if rpc_serve_private_action_allowed(&method, context.allow_private_action_admission) {
            run_rpc_serve_private_action(&request, context)
        } else {
            rpc_serve_error_response(
                &id,
                "rpc_method_not_allowed",
                &format!("rpc method `{method}` is not enabled on the read-only remote server"),
            )
        }
    } else if !rpc_serve_method_allowed_with_owned_lane(
        &method,
        context.allow_mempool_submit,
        context.allow_mempool_submit_finality,
        context.allow_orchard_batch_create,
        context.owned_lane_enabled,
    ) {
        rpc_serve_error_response(
            &id,
            "rpc_method_not_allowed",
            &format!("rpc method `{method}` is not enabled on the read-only remote server"),
        )
    } else if method == "private_readiness" {
        // In-process so the read reports this server's own admission switch.
        run_rpc_serve_private_readiness(&request, context)
    } else if method == "status" {
        match rpc_serve_cached_status(&context.data_dir, &context.health_cache) {
            Ok((report, cache_hit)) => {
                health_cache_hit = cache_hit;
                let message = if cache_hit {
                    format!("cached status at height {} block {}", report.block_height, report.block_tip_hash)
                } else {
                    "status queried".into()
                };
                match serde_json::to_value(&report) {
                    Ok(mut value) => {
                        merge_rpc_replica_status_fields(
                            &mut value,
                            context.rpc_profile,
                            context.max_replica_lag_blocks,
                            &context.data_dir,
                        );
                        success_response(
                            &id,
                            &value,
                            vec![RpcEvent::new("status", report.node_id.clone(), message)],
                        )
                        .unwrap_or_else(|error| {
                            rpc_serve_error_response(
                                &id,
                                "rpc_internal",
                                &format!("status serialization failed: {error}"),
                            )
                        })
                    }
                    Err(error) => rpc_serve_error_response(
                        &id,
                        "rpc_internal",
                        &format!("status serialization failed: {error}"),
                    ),
                }
            }
            Err(error) => rpc_serve_error_response(&id, "rpc_status_failed", &error.to_string()),
        }
    } else if method == "mempool_status" {
        match rpc_serve_cached_mempool(context) {
            Ok((mempool, cache_hit)) => {
                health_cache_hit = cache_hit;
                success_response(
                &id,
                &mempool,
                vec![RpcEvent::new(
                    "mempool_status",
                    mempool.len().to_string(),
                    "mempool queried",
                )],
            )
            .unwrap_or_else(|error| {
                rpc_serve_error_response(
                    &id,
                    "rpc_internal",
                    &format!("mempool serialization failed: {error}"),
                )
            })
            }
            Err(error) => {
                rpc_serve_error_response(&id, "rpc_mempool_status_failed", &error.to_string())
            }
        }
    } else if rpc_serve_method_accepts_proxy_parent_wait(&method)
        && request
            .params
            .as_object()
            .map(rpc_serve_params_carry_proxy_parent_pins)
            .unwrap_or(false)
    {
        match request.params.as_object() {
            Some(params) => match wait_for_parent_status_with(context, params, postfiat_node::read_admission_status) {
                Ok(_) => {
                    if method == "transfer_fee_quote" {
                        run_rpc_serve_transfer_fee_quote(&request, context)
                    } else if method == "atomic_swap_fee_quote" {
                        run_rpc_serve_atomic_swap_fee_quote(&request, context)
                    } else if rpc_dispatch::is_operation_quote(&method) {
                        in_process_read_used = true;
                        run_admission_rpc(&request, context)
                    } else {
                        match run_rpc_request_via_child_limited(context, request_index, &id, &line) {
                            Ok(response) => response,
                            Err(error) => rpc_serve_child_error_response(&id, &error),
                        }
                    }
                }
                Err((code, message)) => rpc_serve_error_response(&id, &code, &message),
            },
            None => rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "proxy parent-wait request params must be an object",
            ),
        }
    } else if is_mempool_submit_signed_method(&method) {
        let counters = record_rpc_serve_mempool_submit_attempt(
            &context.mempool_submit_state,
            &context.peer_addr,
        )
        .unwrap_or(RpcServeMempoolSubmitCounters {
            peer_count: u64::MAX,
            total_count: u64::MAX,
            active_count: u64::MAX,
        });
        mempool_submit_counts = Some(counters);
        if counters.total_count > context.max_mempool_submit_total {
            rpc_serve_error_response(
                &id,
                "rpc_mempool_submit_global_rate_limited",
                &format!(
                    "rpc serve exceeded {method} total limit {}",
                    context.max_mempool_submit_total
                ),
            )
        } else if counters.peer_count > context.max_mempool_submit_per_peer {
            rpc_serve_error_response(
                &id,
                "rpc_mempool_submit_rate_limited",
                &format!(
                    "peer `{}` exceeded {method} limit {}",
                    context.peer_addr, context.max_mempool_submit_per_peer
                ),
            )
        } else {
            run_serialized_rpc_mempool_submit(request_index, &request, context)
        }
    } else if rpc_dispatch::is_operation_quote(&method) {
        in_process_read_used = true;
        run_admission_rpc(&request, context)
    } else if method == "transfer_fee_quote" {
        run_rpc_serve_transfer_fee_quote(&request, context)
    } else if method == "atomic_swap_fee_quote" {
        run_rpc_serve_atomic_swap_fee_quote(&request, context)
    } else if is_orchard_batch_create_method(&method) {
        let counters = record_rpc_serve_mempool_submit_attempt(
            &context.orchard_batch_create_state,
            &context.peer_addr,
        )
        .unwrap_or(RpcServeMempoolSubmitCounters {
            peer_count: u64::MAX,
            total_count: u64::MAX,
            active_count: u64::MAX,
        });
        orchard_batch_create_counts = Some(counters);
        if let Err(error) = validate_rpc_serve_orchard_batch_create_request(&request) {
            rpc_serve_error_response(&id, "rpc_orchard_batch_create_not_public_safe", &error)
        } else if counters.total_count > context.max_orchard_batch_create_total {
            rpc_serve_error_response(
                &id,
                "rpc_orchard_batch_create_global_rate_limited",
                &format!(
                    "rpc serve exceeded Orchard batch-create total limit {}",
                    context.max_orchard_batch_create_total
                ),
            )
        } else if counters.peer_count > context.max_orchard_batch_create_per_peer {
            rpc_serve_error_response(
                &id,
                "rpc_orchard_batch_create_rate_limited",
                &format!(
                    "peer `{}` exceeded Orchard batch-create limit {}",
                    context.peer_addr, context.max_orchard_batch_create_per_peer
                ),
            )
        } else {
            match try_acquire_rpc_serve_active_orchard_worker(
                &context.orchard_batch_create_state,
                context.max_orchard_batch_create_concurrent,
            ) {
                Ok((_guard, active_count)) => {
                    if let Some(counts) = orchard_batch_create_counts.as_mut() {
                        counts.active_count = active_count;
                    }
                    match run_rpc_request_via_child_limited(context, request_index, &id, &line) {
                        Ok(response) => response,
                        Err(error) => rpc_serve_child_error_response(&id, &error),
                    }
                }
                Err(error) => rpc_serve_error_response(
                    &id,
                    "rpc_orchard_batch_create_concurrency_limited",
                    &error,
                ),
            }
        }
    } else if matches!(
        method.as_str(),
        "fastswap_capabilities"
            | "fastswap_preview"
            | "fastswap_prepare"
            | "fastswap_commit"
            | "fastswap_apply"
            | "fastswap_catch_up"
            | "fastswap_status"
            | "fastswap_effects"
            | "fastswap_votes"
            | "fastswap_new_round_vote"
            | "fastswap_propose_round"
            | "fastswap_precommit"
            | "fastswap_commit_round"
            | "fastswap_cancel_apply"
            | "fastlane_exit"
            | "fastswap_checkpoint_status"
            | "fastswap_objects"
            | "fastswap_policy"
            | "fastlane_asset_control_prepare"
            | "fastlane_asset_control_preview"
            | "fastlane_asset_control_apply"
            | "fastlane_asset_control_catch_up"
    ) {
        match rpc_serve_fastswap_service(context) {
            Ok(mut service) => {
                let result: Result<serde_json::Value, std::io::Error> = service
                    .as_mut()
                    .ok_or_else(|| std::io::Error::other("FastSwap service unavailable"))
                    .and_then(|service| match method.as_str() {
                    "fastswap_capabilities" => serde_json::to_value(service.capabilities())
                        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
                    "fastswap_preview" => request
                        .params
                        .get("signed_intent_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_preview requires signed_intent_json"))
                        .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::SignedFastSwapIntentV1>(json, "FastSwap signed intent"))
                        .and_then(|signed| service.preview(&signed))
                        .and_then(|preview| serde_json::to_value(preview).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_prepare" => request
                        .params
                        .get("signed_intent_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_prepare requires signed_intent_json"))
                        .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::SignedFastSwapIntentV1>(json, "FastSwap signed intent"))
                        .and_then(|signed| service.prepare(&signed))
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_commit" => request
                        .params
                        .get("lock_qc_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_commit requires lock_qc_json"))
                        .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::FastSwapCertificateV1>(json, "FastSwap LockQC"))
                        .and_then(|certificate| service.commit(&certificate))
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_apply" => request
                        .params
                        .get("decision_qc_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_apply requires decision_qc_json"))
                        .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::FastSwapCertificateV1>(json, "FastSwap DecisionQC"))
                        .and_then(|certificate| {
                            request.params.get("signed_intent_json")
                                .and_then(serde_json::Value::as_str)
                                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_apply requires signed_intent_json"))
                                .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::SignedFastSwapIntentV1>(json, "FastSwap signed intent"))
                                .and_then(|signed| service.apply(&certificate, &signed))
                        })
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_catch_up" => {
                        let parse_certificate = |name: &str| request.params.get(name)
                            .and_then(serde_json::Value::as_str)
                            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("fastswap_catch_up requires {name}")))
                            .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::FastSwapCertificateV1>(json, "FastSwap certificate"));
                        parse_certificate("lock_qc_json").and_then(|lock_qc| {
                            parse_certificate("decision_qc_json").and_then(|decision_qc| {
                                request.params.get("signed_intent_json")
                                    .and_then(serde_json::Value::as_str)
                                    .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_catch_up requires signed_intent_json"))
                                    .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::SignedFastSwapIntentV1>(json, "FastSwap signed intent"))
                                    .and_then(|signed| service.catch_up_confirm(&lock_qc, &decision_qc, &signed))
                            })
                        })
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                    },
                    "fastswap_status" | "fastswap_effects" => request
                        .params
                        .get("swap_id")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "FastSwap query requires swap_id"))
                        .and_then(crate::fastswap_service::parse_swap_id_hex)
                        .and_then(|swap_id| {
                            if method == "fastswap_status" {
                                serde_json::to_value(service.status(swap_id))
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
                            } else {
                                service.effects(swap_id).and_then(|effects| serde_json::to_value(effects)
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                            }
                        }),
                    "fastswap_votes" => request
                        .params
                        .get("swap_id")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_votes requires swap_id"))
                        .and_then(crate::fastswap_service::parse_swap_id_hex)
                        .and_then(|swap_id| {
                            let phase = request.params.get("phase")
                                .and_then(serde_json::Value::as_str)
                                .and_then(postfiat_rpc_sdk::parse_fastswap_phase)
                                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_votes requires a valid phase"))?;
                            let round = request.params.get("round")
                                .and_then(serde_json::Value::as_u64)
                                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_votes requires round"))?;
                            service.vote_evidence(swap_id, phase, round)
                        })
                        .and_then(|evidence| serde_json::to_value(evidence)
                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_new_round_vote" => request
                        .params
                        .get("swap_id")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_new_round_vote requires swap_id"))
                        .and_then(crate::fastswap_service::parse_swap_id_hex)
                        .and_then(|swap_id| request.params.get("target_round")
                            .and_then(serde_json::Value::as_u64)
                            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_new_round_vote requires target_round"))
                            .and_then(|round| service.new_round_vote(swap_id, round)))
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_propose_round" | "fastswap_precommit" => request
                        .params
                        .get("proposal_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "FastSwap round method requires proposal_json"))
                        .and_then(|json| serde_json::from_str::<postfiat_types::FastSwapProposalV1>(json)
                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastSwap proposal parse failed: {error}"))))
                        .and_then(|proposal| {
                            if method == "fastswap_propose_round" {
                                service.validate_round_proposal(&proposal)?;
                                Ok(serde_json::json!({"valid": true, "round": proposal.round}))
                            } else {
                                service.precommit_round(&proposal).and_then(|vote| serde_json::to_value(vote)
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                            }
                        }),
                    "fastswap_commit_round" => request
                        .params
                        .get("precommit_qc_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_commit_round requires precommit_qc_json"))
                        .and_then(|json| serde_json::from_str::<postfiat_types::FastSwapCertificateV1>(json)
                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastSwap PrecommitQC parse failed: {error}"))))
                        .and_then(|certificate| service.commit_round(&certificate))
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_cancel_apply" => request
                        .params
                        .get("decision_qc_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_cancel_apply requires decision_qc_json"))
                        .and_then(|json| parse_fastswap_wire_payload::<postfiat_types::FastSwapCertificateV1>(json, "FastSwap cancel DecisionQC"))
                        .and_then(|certificate| service.cancel_apply(&certificate))
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastlane_exit" => request
                        .params
                        .get("signed_exit_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_exit requires signed_exit_json"))
                        .and_then(|json| serde_json::from_str::<postfiat_types::SignedFastLaneExitIntentV1>(json)
                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane signed exit parse failed: {error}"))))
                        .and_then(|signed| service.exit(&signed))
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastswap_checkpoint_status" => {
                        let previous = fastswap_optional_str(&request.params, "fastswap_checkpoint_status", "previous_checkpoint_id")
                            .and_then(|previous| previous
                                .map(crate::fastswap_service::parse_checkpoint_id_hex)
                                .transpose());
                        previous.and_then(|previous| {
                            postfiat_storage::NodeStore::new(&context.data_dir)
                                .read_ledger()
                                .and_then(|ledger| service.checkpoint_status(&ledger, previous))
                                .and_then(|status| serde_json::to_value(status)
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                        })
                    },
                    "fastswap_objects" => {
                        let owner = request.params.get("owner_pubkey")
                            .and_then(serde_json::Value::as_str)
                            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastswap_objects requires owner_pubkey"))
                            .and_then(|value| postfiat_crypto_provider::hex_to_bytes(value)
                                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastSwap owner pubkey hex invalid: {error}"))));
                        owner.and_then(|owner| {
                            let asset = fastswap_optional_str(&request.params, "fastswap_objects", "asset_id")?
                                .map(crate::fastswap_service::parse_asset_id_hex)
                                .transpose()?;
                            let cursor_id = fastswap_optional_str(&request.params, "fastswap_objects", "cursor_object_id")?;
                            let cursor_version = fastswap_optional_u64(&request.params, "fastswap_objects", "cursor_version")?;
                            let cursor = match (cursor_id, cursor_version) {
                                (None, None) => None,
                                (Some(id), Some(version)) => Some(crate::fastswap_service::parse_object_key(id, version)?),
                                _ => return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "FastSwap cursor id/version must be supplied together")),
                            };
                            let limit = fastswap_objects_limit(&request.params)?;
                            service.objects(&owner, asset, cursor, limit)
                                .and_then(|response| serde_json::to_value(response)
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                        })
                    },
                    "fastswap_policy" => {
                        let policy_hash = fastswap_optional_str(&request.params, "fastswap_policy", "policy_hash")
                            .and_then(|policy_hash| policy_hash
                                .map(crate::fastswap_service::parse_policy_hash_hex)
                                .transpose());
                        policy_hash.and_then(|policy_hash| {
                            let asset_0 = fastswap_optional_str(&request.params, "fastswap_policy", "asset_0")?
                                .map(crate::fastswap_service::parse_asset_id_hex).transpose()?;
                            let asset_1 = fastswap_optional_str(&request.params, "fastswap_policy", "asset_1")?
                                .map(crate::fastswap_service::parse_asset_id_hex).transpose()?;
                            let pair = match (asset_0, asset_1) {
                                (None, None) => None,
                                (Some(a), Some(b)) => Some((a, b)),
                                _ => return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "FastSwap policy pair requires asset_0 and asset_1")),
                            };
                            service.policy(policy_hash, pair)
                                .and_then(|response| serde_json::to_value(response)
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                        })
                    },
                    "fastlane_asset_control_prepare" => request
                        .params
                        .get("signed_command_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_asset_control_prepare requires signed_command_json"))
                        .and_then(|json| serde_json::from_str::<postfiat_types::SignedFastAssetControlCommandV1>(json)
                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane asset control parse failed: {error}"))))
                        .and_then(|signed| service.asset_control_prepare(&signed))
                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastlane_asset_control_preview" => request
                        .params
                        .get("signed_command_json")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_asset_control_preview requires signed_command_json"))
                        .and_then(|json| serde_json::from_str::<postfiat_types::SignedFastAssetControlCommandV1>(json)
                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane asset control parse failed: {error}"))))
                        .and_then(|signed| service.asset_control_preview(&signed))
                        .and_then(|preview| serde_json::to_value(preview).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))),
                    "fastlane_asset_control_apply" => {
                        let decision_qc = request.params.get("decision_qc_json")
                            .and_then(serde_json::Value::as_str)
                            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_asset_control_apply requires decision_qc_json"))
                            .and_then(|json| serde_json::from_str::<postfiat_types::FastSwapCertificateV1>(json)
                                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane asset control DecisionQC parse failed: {error}"))));
                        decision_qc.and_then(|decision_qc| {
                            request.params.get("signed_command_json")
                                .and_then(serde_json::Value::as_str)
                                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_asset_control_apply requires signed_command_json"))
                                .and_then(|json| serde_json::from_str::<postfiat_types::SignedFastAssetControlCommandV1>(json)
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane asset control parse failed: {error}"))))
                                .and_then(|signed| service.asset_control_apply(&decision_qc, &signed))
                                .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                        })
                    },
                    "fastlane_asset_control_catch_up" => {
                        let lock_qc = request.params.get("lock_qc_json")
                            .and_then(serde_json::Value::as_str)
                            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_asset_control_catch_up requires lock_qc_json"))
                            .and_then(|json| serde_json::from_str::<postfiat_types::FastSwapCertificateV1>(json)
                                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane asset control LockQC parse failed: {error}"))));
                        lock_qc.and_then(|lock_qc| {
                            request.params.get("decision_qc_json")
                                .and_then(serde_json::Value::as_str)
                                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_asset_control_catch_up requires decision_qc_json"))
                                .and_then(|json| serde_json::from_str::<postfiat_types::FastSwapCertificateV1>(json)
                                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane asset control DecisionQC parse failed: {error}"))))
                                .and_then(|decision_qc| {
                                    request.params.get("signed_command_json")
                                        .and_then(serde_json::Value::as_str)
                                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "fastlane_asset_control_catch_up requires signed_command_json"))
                                        .and_then(|json| serde_json::from_str::<postfiat_types::SignedFastAssetControlCommandV1>(json)
                                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("FastLane asset control parse failed: {error}"))))
                                        .and_then(|signed| service.asset_control_catch_up(&lock_qc, &decision_qc, &signed))
                                        .and_then(|vote| serde_json::to_value(vote).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)))
                                })
                        })
                    },
                    _ => Err(std::io::Error::other("unsupported FastSwap method")),
                });
                match result {
                    Ok(value) => fastswap_success_response(&request, &value),
                    Err(error) => rpc_serve_error_response(&id, "fastswap_failed", &error.to_string()),
                }
            }
            Err(error) => rpc_serve_error_response(&id, "fastswap_unavailable", &error.to_string()),
        }
    } else if method == "owned_sign_v3" {
        let validator_id = request
            .params
            .get("validator_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if validator_id.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_sign_v3 requires validator_id",
            )
        } else {
            match rpc_owned_sign_order_json(&request, context.root_accounts) {
                Ok(order_json) => match crate::owned_sign_v3(
                    NodeOptions {
                        data_dir: context.data_dir.clone(),
                    },
                    &order_json,
                    validator_id,
                ) {
                    Ok(vote_json) => rpc_owned_json_response(
                        &id,
                        vote_json,
                        "FastPay v3 vote serialization failed",
                    ),
                    Err(error) => rpc_serve_error_response(
                        &id,
                        "owned_sign_v3_failed",
                        &error.to_string(),
                    ),
                },
                Err(error) => rpc_serve_error_response(
                    &id,
                    "rpc_protocol_error",
                    &format!("owned_sign_v3 {error}"),
                ),
            }
        }
    } else if method == "owned_cancel_attest_v3" {
        let validator_id = request
            .params
            .get("validator_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if validator_id.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_cancel_attest_v3 requires validator_id",
            )
        } else {
            match rpc_owned_sign_order_json(&request, context.root_accounts) {
                Ok(order_json) => match crate::owned_cancel_attest_v3(
                    NodeOptions {
                        data_dir: context.data_dir.clone(),
                    },
                    &order_json,
                    validator_id,
                ) {
                    Ok(attestation_json) => rpc_owned_json_response(
                        &id,
                        attestation_json,
                        "FastPay cancel attestation serialization failed",
                    ),
                    Err(error) => rpc_serve_error_response(
                        &id,
                        "owned_cancel_attest_v3_failed",
                        &error.to_string(),
                    ),
                },
                Err(error) => rpc_serve_error_response(
                    &id,
                    "rpc_protocol_error",
                    &format!("owned_cancel_attest_v3 {error}"),
                ),
            }
        }
    } else if method == "owned_apply_v3" {
        let validator_id = request
            .params
            .get("validator_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let cert_json = request
            .params
            .get("cert_json")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if validator_id.is_empty() || cert_json.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_apply_v3 requires validator_id and cert_json",
            )
        } else {
            match crate::owned_apply_v3(
                NodeOptions {
                    data_dir: context.data_dir.clone(),
                },
                cert_json,
                validator_id,
            ) {
                Ok(ack_json) => rpc_owned_json_response(
                    &id,
                    ack_json,
                    "FastPay v3 apply acknowledgement serialization failed",
                ),
                Err(error) => rpc_serve_error_response(
                    &id,
                    "owned_apply_v3_failed",
                    &error.to_string(),
                ),
            }
        }
    } else if method == "owned_unwrap_sign_v3" {
        let validator_id = request
            .params
            .get("validator_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if validator_id.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_unwrap_sign_v3 requires validator_id",
            )
        } else {
            match rpc_owned_sign_order_json(&request, context.root_accounts) {
                Ok(order_json) => match crate::owned_unwrap_sign_v3(
                    NodeOptions {
                        data_dir: context.data_dir.clone(),
                    },
                    &order_json,
                    validator_id,
                ) {
                    Ok(vote_json) => rpc_owned_json_response(
                        &id,
                        vote_json,
                        "FastPay v3 unwrap vote serialization failed",
                    ),
                    Err(error) => rpc_serve_error_response(
                        &id,
                        "owned_unwrap_sign_v3_failed",
                        &error.to_string(),
                    ),
                },
                Err(error) => rpc_serve_error_response(
                    &id,
                    "rpc_protocol_error",
                    &format!("owned_unwrap_sign_v3 {error}"),
                ),
            }
        }
    } else if method == "owned_unwrap_apply_v3" {
        let validator_id = request
            .params
            .get("validator_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let cert_json = request
            .params
            .get("cert_json")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if validator_id.is_empty() || cert_json.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_unwrap_apply_v3 requires validator_id and cert_json",
            )
        } else {
            match crate::owned_unwrap_apply_v3(
                NodeOptions {
                    data_dir: context.data_dir.clone(),
                },
                cert_json,
                validator_id,
            ) {
                Ok(ack_json) => rpc_owned_json_response(
                    &id,
                    ack_json,
                    "FastPay v3 unwrap acknowledgement serialization failed",
                ),
                Err(error) => rpc_serve_error_response(
                    &id,
                    "owned_unwrap_apply_v3_failed",
                    &error.to_string(),
                ),
            }
        }
    } else if method == "owned_recovery_capabilities" {
        match crate::owned_recovery_capabilities_v3(NodeOptions {
            data_dir: context.data_dir.clone(),
        }) {
            Ok(capabilities_json) => rpc_owned_json_response(
                &id,
                capabilities_json,
                "FastPay recovery capabilities serialization failed",
            ),
            Err(error) => rpc_serve_error_response(
                &id,
                "owned_recovery_capabilities_failed",
                &error.to_string(),
            ),
        }
    } else if method == "fastpay_recovery_committee" {
        let params = request.params.as_object();
        let epoch = params.and_then(|params| params.get("epoch"));
        if let Some(extra) = params.and_then(|params| params.keys().find(|key| key.as_str() != "epoch")) {
            rpc_serve_error_response(
                &id,
                "invalid_params",
                &format!("unknown fastpay_recovery_committee param `{extra}`"),
            )
        } else if epoch.is_some_and(|epoch| !epoch.is_null() && epoch.as_u64().is_none()) {
            rpc_serve_error_response(
                &id,
                "invalid_params",
                "fastpay_recovery_committee epoch must be an unsigned integer",
            )
        } else {
            match postfiat_node::fastpay_recovery_committee(
                &context.data_dir,
                epoch.and_then(serde_json::Value::as_u64),
            ) {
                Ok(report) => success_response(&id, &report, vec![]).unwrap_or_else(|_| {
                    rpc_serve_error_response(
                        &id,
                        "rpc_internal",
                        "FastPay recovery committee serialization failed",
                    )
                }),
                Err(error) => {
                    let message = error.to_string();
                    let code = postfiat_node::fastpay_recovery_committee_error_code(&message)
                        .unwrap_or("fastpay_recovery_committee_failed");
                    rpc_serve_error_response(&id, code, &message)
                }
            }
        }
    } else if method == "owned_certificate" {
        // The selectors are mutually exclusive: answering a request that
        // carries both from the lock_id lookup would silently ignore the
        // digest the client asked for.
        let lock_id = request.params.get("lock_id");
        let certificate_digest = request.params.get("certificate_digest");
        let selector = lock_id
            .or(certificate_digest)
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if lock_id.is_some() && certificate_digest.is_some() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_certificate takes exactly one of lock_id or certificate_digest",
            )
        } else if selector.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_certificate requires lock_id or certificate_digest",
            )
        } else {
            match crate::owned_certificate_v3(
                NodeOptions {
                    data_dir: context.data_dir.clone(),
                },
                selector,
            ) {
                Ok(certificate_json) => rpc_owned_json_response(
                    &id,
                    certificate_json,
                    "FastPay certificate serialization failed",
                ),
                Err(error) => rpc_serve_error_response(
                    &id,
                    "owned_certificate_failed",
                    &error.to_string(),
                ),
            }
        }
    } else if method == "owned_recovery_status" {
        let lock_id = request
            .params
            .get("lock_id")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if lock_id.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_recovery_status requires lock_id",
            )
        } else {
            match crate::owned_recovery_status_v3(
                NodeOptions {
                    data_dir: context.data_dir.clone(),
                },
                lock_id,
            ) {
                Ok(status_json) => rpc_owned_json_response(
                    &id,
                    status_json,
                    "FastPay recovery status serialization failed",
                ),
                Err(error) => rpc_serve_error_response(
                    &id,
                    "owned_recovery_status_failed",
                    &error.to_string(),
                ),
            }
        }
    } else if method == "owned_fence_status" {
        // The caller names only the lock; the node signs as itself, from its
        // certified state (`owned_fence_status_v3`).
        let params = request.params.as_object();
        let lock_id = params
            .and_then(|params| params.get("lock_id"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if let Some(extra) =
            params.and_then(|params| params.keys().find(|key| key.as_str() != "lock_id"))
        {
            rpc_serve_error_response(
                &id,
                "invalid_params",
                &format!("unknown owned_fence_status param `{extra}`"),
            )
        } else if lock_id.is_empty() {
            rpc_serve_error_response(
                &id,
                "rpc_protocol_error",
                "owned_fence_status requires lock_id",
            )
        } else {
            match postfiat_node::owned_fence_status_v3(
                NodeOptions {
                    data_dir: context.data_dir.clone(),
                },
                &context.node_id,
                lock_id,
            ) {
                Ok(status) => success_response(&id, &status, vec![]).unwrap_or_else(|_| {
                    rpc_serve_error_response(
                        &id,
                        "rpc_internal",
                        "FastPay fence status serialization failed",
                    )
                }),
                Err(error) => {
                    let message = error.to_string();
                    let code = postfiat_node::fastpay_fence_status_error_code(&message)
                        .unwrap_or("owned_fence_status_failed");
                    rpc_serve_error_response(&id, code, &message)
                }
            }
        }
    } else if method == "owned_sign" {
        let validator_id = request
            .params
            .get("validator_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        match rpc_owned_sign_order_json(&request, context.root_accounts) {
        Ok(order_json) => {
            match crate::owned_sign(
                NodeOptions { data_dir: context.data_dir.clone() },
                &order_json,
                validator_id,
            ) {
                Ok(vote_json) => {
                    let vote_value: serde_json::Value =
                        serde_json::from_str(&vote_json)
                            .unwrap_or(serde_json::Value::String(vote_json));
                    success_response(&id, &vote_value, vec![])
                        .unwrap_or_else(|_| rpc_serve_error_response(&id, "rpc_internal", "vote serialization failed"))
                }
                Err(error) => rpc_serve_error_response(
                    &id,
                    "owned_sign_failed",
                    &error.to_string(),
                ),
            }
        }
        Err(error) => rpc_serve_error_response(
            &id,
            "rpc_protocol_error",
            &format!("owned_sign {error}"),
        ),
        }
    } else if method == "owned_apply" {
        let cert_json = request
            .params
            .get("cert_json")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if cert_json.is_empty() {
            rpc_serve_error_response(&id, "rpc_protocol_error", "owned_apply requires cert_json")
        } else {
            match crate::owned_apply_report(NodeOptions { data_dir: context.data_dir.clone() }, cert_json) {
                Ok(report) => success_response(&id, &report, vec![])
                    .unwrap_or_else(|_| {
                        rpc_serve_error_response(&id, "rpc_internal", "owned apply serialization failed")
                    }),
                Err(error) => {
                    rpc_serve_error_response(&id, "owned_apply_failed", &error.to_string())
                }
            }
        }
    } else if method == "owned_unwrap_sign" {
        let validator_id = request
            .params
            .get("validator_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        match rpc_owned_sign_order_json(&request, context.root_accounts) {
        Ok(order_json) => {
            match crate::owned_unwrap_sign(
                NodeOptions { data_dir: context.data_dir.clone() },
                &order_json,
                validator_id,
            ) {
                Ok(vote_json) => {
                    let vote_value: serde_json::Value =
                        serde_json::from_str(&vote_json)
                            .unwrap_or(serde_json::Value::String(vote_json));
                    success_response(&id, &vote_value, vec![])
                        .unwrap_or_else(|_| rpc_serve_error_response(&id, "rpc_internal", "unwrap vote serialization failed"))
                }
                Err(error) => rpc_serve_error_response(
                    &id,
                    "owned_unwrap_sign_failed",
                    &error.to_string(),
                ),
            }
        }
        Err(error) => rpc_serve_error_response(
            &id,
            "rpc_protocol_error",
            &format!("owned_unwrap_sign {error}"),
        ),
        }
    } else if method == "owned_unwrap_apply" {
        let cert_json = request
            .params
            .get("cert_json")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if cert_json.is_empty() {
            rpc_serve_error_response(&id, "rpc_protocol_error", "owned_unwrap_apply requires cert_json")
        } else {
            match crate::owned_unwrap_apply_report(NodeOptions { data_dir: context.data_dir.clone() }, cert_json) {
                Ok(report) => success_response(&id, &report, vec![])
                    .unwrap_or_else(|_| {
                        rpc_serve_error_response(&id, "rpc_internal", "owned unwrap apply serialization failed")
                    }),
                Err(error) => {
                    rpc_serve_error_response(&id, "owned_unwrap_apply_failed", &error.to_string())
                }
            }
        }
    } else if method == "server_info" {
        // In-process: the cached status, one governance read and the constant
        // fees. No child process and no read of the stored history.
        match rpc_serve_server_info(&context.data_dir, &context.health_cache) {
            Ok((mut result, cache_hit)) => {
                health_cache_hit = cache_hit;
                merge_rpc_serve_server_info_capabilities(
                    &mut result,
                    context.allow_mempool_submit,
                    context.allow_mempool_submit_finality,
                    context.allow_orchard_batch_create,
                    context.owned_lane_enabled,
                    &context.owned_certificate_domain,
                    context.max_mempool_submit_per_peer,
                    context.max_mempool_submit_total,
                );
                merge_rpc_replica_status_fields(
                    &mut result,
                    context.rpc_profile,
                    context.max_replica_lag_blocks,
                    &context.data_dir,
                );
                let node_id = result
                    .get("node_id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                success_response(
                    &id,
                    &result,
                    vec![RpcEvent::new("server_info", node_id, "server info queried")],
                )
                .unwrap_or_else(|error| {
                    rpc_serve_error_response(
                        &id,
                        "rpc_internal",
                        &format!("server_info serialization failed: {error}"),
                    )
                })
            }
            Err(error) => rpc_serve_error_response(&id, "rpc_status_failed", &error),
        }
    } else if rpc_serve_reads_in_process(context.rpc_profile, &request) {
        let (reply, cache_hit) = run_rpc_serve_in_process_read(&request, context);
        in_process_read_used = true;
        in_process_read_cache_hit = cache_hit;
        reply
    } else {
        match run_rpc_request_via_child_limited(context, request_index, &id, &line) {
            Ok(response) => response,
            Err(error) => rpc_serve_child_error_response(&id, &error),
        }
    };
    if method == "metrics" && response.ok {
        if let Some(result) = response.result.as_mut() {
            merge_rpc_serve_runtime_metrics(result, context.runtime_metrics.snapshot());
        }
    }
    if method == "owned_objects" && response.ok {
        if let Some(result) = response.result.as_mut() {
            gate_owned_objects_inventory_revision(
                result,
                rpc_serve_owned_lane_admits_legacy_applies(
                    context.allow_mempool_submit,
                    context.allow_mempool_submit_finality,
                    context.allow_orchard_batch_create,
                    context.owned_lane_enabled,
                ),
            );
        }
    }
    let (response, written) = match reader.get_ref().writer() {
        Ok(mut writer) => {
            let limit = if context.root_accounts && fastpay_json {
                postfiat_rpc_sdk::FASTPAY_RPC_JSON_FRAME_LIMIT as u64
            } else {
                transport_frame_limit_for_profile(context.validator_profile)
            };
            write_rpc_serve_response(&mut writer, response, limit)
        }
        Err(_) => (response, false),
    };
    if !written {
        let _ = reader
            .get_mut()
            .tcp_stream_mut()
            .shutdown(std::net::Shutdown::Both);
    }
    let mut event = rpc_serve_event(
        &context.node_id,
        request_index,
        &context.peer_addr,
        id,
        method.clone(),
        mempool_submit_counts,
        orchard_batch_create_counts,
        &response,
    );
    event.handler_mode = Some(if matches!(method.as_str(), "status" | "mempool_status") {
        if health_cache_hit {
            "in_process_health_cache".to_string()
        } else {
            "in_process_health_refresh".to_string()
        }
    } else if in_process_read_used {
        if in_process_read_cache_hit {
            "in_process_read_cache".to_string()
        } else {
            "in_process_read".to_string()
        }
    } else {
        "isolated_or_specialized".to_string()
    });
    event.handler_ms = Some(monotonic_elapsed_ms(handler_started));
    if let Some(fp_metrics) = postfiat_node::take_fastpay_rpc_metrics() {
        event.fastpay_phases = Some(fp_metrics.phases);
        event.fastpay_redb_lease_wait_ms = fp_metrics.redb_lease_wait_ms;
        event.fastpay_wal_fdatasync_ms = fp_metrics.wal_fdatasync_ms;
        event.fastpay_ledger_cache_hit = fp_metrics.ledger_cache_hit;
        event.fastpay_redb_opened = fp_metrics.redb_opened;
        event.fastpay_order_lru_hit = fp_metrics.order_lru_hit;
    }
    with_write_outcome(event, written)
}

/// Writes one reply line in a single write. On failure the connection is shut
/// in both directions, so no later reply can follow a partial line.
fn send_rpc_serve_reply(
    reader: &mut BufReader<RpcServeDeadlineStream>,
    response: &RpcResponse,
) -> bool {
    let written = reader
        .get_ref()
        .writer()
        .is_ok_and(|mut writer| write_rpc_serve_line(&mut writer, response));
    let stream = reader.get_mut().tcp_stream_mut();
    if !written {
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
    written
}

fn write_rpc_serve_line<W: Write>(stream: &mut W, response: &RpcResponse) -> bool {
    match serde_json::to_vec(response) {
        Ok(mut line) if (line.len() as u64) < MAX_TRANSPORT_FRAME_BYTES => {
            line.push(b'\n');
            stream.write_all(&line).and_then(|_| stream.flush()).is_ok()
        }
        _ => false,
    }
}

/// A reply that was not written whole is recorded as `rpc_write_error`, which
/// ends the connection.
fn with_write_outcome(mut event: RpcServeEventRecord, written: bool) -> RpcServeEventRecord {
    if !written {
        event.ok = false;
        event.error_code = Some("rpc_write_error".to_string());
    }
    event
}

/// After a failed read, a failed write or a handler panic the connection is
/// closed rather than kept for the next request.
fn rpc_serve_connection_must_close(event: &RpcServeEventRecord) -> bool {
    matches!(
        event.error_code.as_deref(),
        Some("rpc_read_error" | "rpc_write_error" | "rpc_worker_panic")
    )
}

/// Writes the reply. One larger than the frame limit is answered with
/// `rpc_response_too_large` instead, naming the limit and the reply's size,
/// so the caller reads an error rather than waiting for its idle timeout and
/// the connection stays usable. Returns the response and whether its whole
/// line was written.
fn write_rpc_serve_response<W: Write>(stream: &mut W, response: RpcResponse, limit: u64) -> (RpcResponse, bool) {
    let size = match serde_json::to_vec(&response) {
        Ok(mut json) if (json.len() as u64) < limit => {
            json.push(b'\n');
            let written = stream.write_all(&json).and_then(|_| stream.flush()).is_ok();
            return (response, written);
        }
        Ok(json) => json.len(),
        Err(error) => {
            let response = rpc_serve_error_response(
                &response.id,
                "rpc_internal",
                &format!("rpc response serialization failed: {error}"),
            );
            let written = write_rpc_serve_line(stream, &response);
            return (response, written);
        }
    };
    let response = rpc_serve_error_response(
        &response.id,
        "rpc_response_too_large",
        &format!(
            "rpc response of {size} bytes exceeds the {limit}-byte frame limit; request less data"
        ),
    );
    let written = write_rpc_serve_line(stream, &response);
    (response, written)
}

fn merge_rpc_serve_runtime_metrics(
    result: &mut serde_json::Value,
    snapshot: RpcServeRuntimeMetricsSnapshot,
) {
    let Some(result) = result.as_object_mut() else {
        return;
    };
    let utilization_ppm = if snapshot.active_connection_limit == 0 {
        1_000_000
    } else {
        snapshot
            .active_connections
            .saturating_mul(1_000_000)
            .checked_div(snapshot.active_connection_limit)
            .unwrap_or(1_000_000)
            .min(1_000_000)
    };
    result.insert(
        "rpc".to_string(),
        serde_json::json!({
            "active_connections": snapshot.active_connections,
            "active_connection_limit": snapshot.active_connection_limit,
            "active_connection_utilization_ppm": utilization_ppm,
            "peak_active_connections": snapshot.peak_active_connections,
            "accepted_connection_count": snapshot.accepted_connection_count,
        }),
    );
}

fn merge_rpc_serve_server_info_capabilities(
    result: &mut serde_json::Value,
    allow_mempool_submit: bool,
    allow_mempool_submit_finality: bool,
    allow_orchard_batch_create: bool,
    owned_lane_enabled: bool,
    owned_certificate_domain: &postfiat_types::OwnedCertificateDomain,
    max_mempool_submit_per_peer: u64,
    max_mempool_submit_total: u64,
) {
    let Some(obj) = result.as_object_mut() else {
        return;
    };
    let read_only = !allow_mempool_submit
        && !allow_mempool_submit_finality
        && !allow_orchard_batch_create
        && !owned_lane_enabled;
    let rpc = obj
        .entry("rpc".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(rpc) = rpc.as_object_mut() else {
        return;
    };
    rpc.insert(
        "version".to_string(),
        serde_json::json!(postfiat_rpc_sdk::RPC_VERSION),
    );
    rpc.insert("read_only".to_string(), serde_json::json!(read_only));
    rpc.insert(
        "mempool_submit_enabled".to_string(),
        serde_json::json!(allow_mempool_submit || allow_mempool_submit_finality),
    );
    rpc.insert(
        "mempool_submit_finality_enabled".to_string(),
        serde_json::json!(allow_mempool_submit_finality),
    );
    rpc.insert(
        "mempool_submit_asset_transaction_finality_enabled".to_string(),
        serde_json::json!(allow_mempool_submit_finality),
    );
    rpc.insert(
        "mempool_submit_atomic_swap_finality_enabled".to_string(),
        serde_json::json!(allow_mempool_submit_finality),
    );
    rpc.insert(
        "owned_lane_enabled".to_string(),
        serde_json::json!(owned_lane_enabled),
    );
    rpc.insert(
        "owned_certificate_domain".to_string(),
        serde_json::json!(owned_certificate_domain),
    );
    rpc.insert(
        "max_mempool_submit_per_peer".to_string(),
        serde_json::json!(max_mempool_submit_per_peer),
    );
    rpc.insert(
        "max_mempool_submit_total".to_string(),
        serde_json::json!(max_mempool_submit_total),
    );
    rpc.insert(
        "mempool_submit_rate_limit_window_secs".to_string(),
        serde_json::json!(RPC_SERVE_RATE_LIMIT_WINDOW.as_secs()),
    );
    rpc.insert(
        "health_cache_max_age_ms".to_string(),
        serde_json::json!(RPC_SERVE_HEALTH_STAMP_MAX_AGE.as_millis()),
    );
}

/// `server_info` answered inside rpc-serve: the cached status, the
/// validator-registry update count cached with it, and the constant fees. The
/// result has the fields of the `rpc --method server_info` answer
/// (`rpc_dispatch::rpc_server_info`), which rpc-serve used to run in a child
/// process.
fn rpc_serve_server_info(
    data_dir: &Path,
    health_cache: &Mutex<RpcServeHealthCache>,
) -> Result<(serde_json::Value, bool), String> {
    let (status_report, registry_update_count, cache_hit) =
        rpc_serve_cached_status_and_registry_count(data_dir, health_cache)?;
    let result = rpc_dispatch::rpc_server_info_response(
        &status_report,
        registry_update_count
            .as_ref()
            .map(|count| *count)
            .map_err(String::as_str),
    );
    Ok((result, cache_hit))
}

fn rpc_serve_cached_status(
    data_dir: &Path,
    health_cache: &Mutex<RpcServeHealthCache>,
) -> Result<(StatusReport, bool), String> {
    rpc_serve_cached_status_with(data_dir, health_cache, postfiat_node::read_status)
}

fn rpc_serve_cached_status_with(
    data_dir: &Path,
    health_cache: &Mutex<RpcServeHealthCache>,
    read_status: fn(NodeOptions) -> std::io::Result<StatusReport>,
) -> Result<(StatusReport, bool), String> {
    if let Ok(cache) = health_cache.lock() {
        if cache.status_checked_at.is_some_and(|checked_at| {
            checked_at.elapsed() <= RPC_SERVE_HEALTH_STAMP_MAX_AGE
        }) {
            if let Some(report) = cache.status.as_ref() {
                return Ok((report.clone(), true));
            }
        }
    }
    // Transactional commits do not update the legacy JSON files. The age
    // limit must bound the report itself, not just checks of those files.
    // Track when this refresh started so a slow/stalled refresh cannot
    // overwrite a newer refresh that published while it was in flight, and
    // stamp `status_checked_at` after a successful refresh completes so a
    // momentarily slow refresh does not expire its own stamp before insertion.
    let started_at = Instant::now();
    // The report of the last successful refresh, if it is recent enough to be
    // the answer while the sibling process holds the database for a commit.
    let before_commit = health_cache.lock().ok().and_then(|cache| {
        match (cache.status_checked_at, cache.status.as_ref()) {
            (Some(read_at), Some(report))
                if read_at.elapsed() <= RPC_SERVE_STATUS_COMMIT_WINDOW_MAX_AGE =>
            {
                Some((read_at, report.clone()))
            }
            _ => None,
        }
    });
    // The commit's read summary when it names the current tip; the store
    // (under the writer lease) otherwise.
    let read = || {
        read_status(NodeOptions {
            data_dir: data_dir.to_path_buf(),
        })
    };
    let refreshed = if before_commit.is_some() {
        postfiat_storage::transactional::with_writer_lease_deadline(
            RPC_SERVE_STATUS_REFRESH_WAIT,
            read,
        )
    } else {
        read()
    };
    let report = match (refreshed, before_commit) {
        (Ok(report), _) => report,
        // Only the busy database is answered from the earlier report; any other
        // failure is reported. The earlier report keeps its own read time, so it
        // is not made fresh and stops being used after the bound.
        (Err(error), Some((read_at, report))) if rpc_serve_storage_writer_busy(&error)
            && read_at.elapsed() <= RPC_SERVE_STATUS_COMMIT_WINDOW_MAX_AGE => {
            return Ok((report, true));
        }
        (Err(error), _) => return Err(format!("rpc status read failed: {error}")),
    };
    let completed_at = Instant::now();
    if let Ok(mut cache) = health_cache.lock() {
        let superseded = cache
            .status
            .as_ref()
            .is_some_and(|existing| existing.block_height > report.block_height)
            || cache
                .status_started_at
                .is_some_and(|existing_start| existing_start > started_at);
        if !superseded {
            cache.status = Some(report.clone());
            cache.status_started_at = Some(started_at);
            cache.status_checked_at = Some(completed_at);
        }
    }
    Ok((report, false))
}

fn rpc_serve_storage_writer_busy(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::WouldBlock
        && error.to_string().contains("storage_writer_busy")
}

/// The cached status with the validator-registry update count read in the
/// same refresh, for `server_info`. A fresh status whose refresh did not read
/// the count is refreshed again, status and count together under one store
/// lease, so both describe one moment.
fn rpc_serve_cached_status_and_registry_count(
    data_dir: &Path,
    health_cache: &Mutex<RpcServeHealthCache>,
) -> Result<(StatusReport, Result<u64, String>, bool), String> {
    if let Ok(cache) = health_cache.lock() {
        if let (Some(checked_at), Some(report), Some((count_checked_at, count))) = (
            cache.status_checked_at,
            cache.status.as_ref(),
            cache.registry_update_count.as_ref(),
        ) {
            if checked_at.elapsed() <= RPC_SERVE_HEALTH_STAMP_MAX_AGE
                && *count_checked_at == checked_at
            {
                return Ok((report.clone(), count.clone(), true));
            }
        }
    }
    let started_at = Instant::now();
    // The commit's read summary holds both, from one commit, without the store.
    if let Ok(Some((report, count))) = postfiat_node::status_from_rpc_read_summary(data_dir) {
        let completed_at = Instant::now();
        if let Ok(mut cache) = health_cache.lock() {
            let superseded = cache
                .status
                .as_ref()
                .is_some_and(|existing| existing.block_height > report.block_height)
                || cache
                    .status_started_at
                    .is_some_and(|existing_start| existing_start > started_at);
            if !superseded {
                cache.status = Some(report.clone());
                cache.status_started_at = Some(started_at);
                cache.registry_update_count = Some((completed_at, Ok(count)));
                cache.status_checked_at = Some(completed_at);
            }
        }
        return Ok((report, Ok(count), false));
    }
    let store = postfiat_storage::NodeStore::new(data_dir);
    // One lease for the status and the count: `status()` reuses this
    // process's open handle instead of opening the database again.
    let store_lease = store
        .transactional_store_lease()
        .map_err(|error| format!("rpc status read failed: {error}"))?;
    let report = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| format!("rpc status read failed: {error}"))?;
    let registry_update_count = store
        .read_governance()
        .map(|governance| governance.validator_registry_updates.len() as u64)
        .map_err(|error| format!("rpc server_info metrics failed: {error}"));
    drop(store_lease);
    let completed_at = Instant::now();
    if let Ok(mut cache) = health_cache.lock() {
        let superseded = cache
            .status
            .as_ref()
            .is_some_and(|existing| existing.block_height > report.block_height)
            || cache
                .status_started_at
                .is_some_and(|existing_start| existing_start > started_at);
        if !superseded {
            cache.status = Some(report.clone());
            cache.status_started_at = Some(started_at);
            cache.registry_update_count = Some((completed_at, registry_update_count.clone()));
            cache.status_checked_at = Some(completed_at);
        }
    }
    Ok((report, registry_update_count, false))
}

fn rpc_serve_cached_mempool(
    context: &RpcServeConnectionContext,
) -> Result<(postfiat_types::MempoolState, bool), String> {
    if let Ok(cache) = context.health_cache.lock() {
        if cache.mempool_checked_at.is_some_and(|checked_at| {
            checked_at.elapsed() <= RPC_SERVE_HEALTH_STAMP_MAX_AGE
        }) {
            if let Some((_, mempool)) = cache.mempool.as_ref() {
                return Ok((mempool.clone(), true));
            }
        }
    }
    let current_stamp = rpc_serve_health_stamp(&context.data_dir, false)?;
    if let Ok(mut cache) = context.health_cache.lock() {
        cache.mempool_checked_at = Some(Instant::now());
        if let Some((stamp, mempool)) = cache.mempool.as_ref() {
            if *stamp == current_stamp {
                return Ok((mempool.clone(), true));
            }
        }
    }
    let mempool = mempool_state(NodeOptions {
        data_dir: context.data_dir.clone(),
    })
    .map_err(|error| format!("rpc mempool status read failed: {error}"))?;
    if let Ok(mut cache) = context.health_cache.lock() {
        cache.mempool = Some((current_stamp, mempool.clone()));
    }
    Ok((mempool, false))
}

fn rpc_serve_health_stamp(data_dir: &Path, include_status_files: bool) -> Result<RpcServeHealthStamp, String> {
    let mut names = vec![postfiat_storage::MEMPOOL_FILE];
    if include_status_files {
        names.extend([
            postfiat_storage::CHAIN_TIP_FILE,
            postfiat_storage::NODE_STATE_FILE,
            postfiat_storage::GOVERNANCE_FILE,
        ]);
    }
    let mut stamp = Vec::with_capacity(names.len());
    for name in names {
        let path = data_dir.join(name);
        let metadata = std::fs::metadata(&path).map_err(|error| {
            rpc_serve_storage_error(&format!("health stamp `{}` metadata", path.display()), error)
        })?;
        let modified = metadata
            .modified()
            .map_err(|error| {
                rpc_serve_storage_error(&format!("health stamp `{}` modified time", path.display()), error)
            })?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| format!("rpc serve health stamp `{}` predates epoch: {error}", path.display()))?
            .as_nanos();
        stamp.push((metadata.len(), modified));
    }
    Ok(RpcServeHealthStamp(stamp))
}

fn record_rpc_serve_mempool_submit_attempt(
    state: &Arc<Mutex<RpcServeMempoolSubmitState>>,
    peer_addr: &str,
) -> Result<RpcServeMempoolSubmitCounters, String> {
    let mut state = state
        .lock()
        .map_err(|_| "rpc serve mempool submit counter lock poisoned".to_string())?;
    let now = Instant::now();
    prune_rpc_serve_rate_limit_window(&mut state, now);
    state.total_timestamps.push_back(now);
    let peer_count = {
        let peer_timestamps = state.counts_by_peer.entry(peer_addr.to_string()).or_default();
        peer_timestamps.push_back(now);
        peer_timestamps.len() as u64
    };
    Ok(RpcServeMempoolSubmitCounters {
        peer_count,
        total_count: state.total_timestamps.len() as u64,
        active_count: state.active_count,
    })
}

fn prune_rpc_serve_rate_limit_window(state: &mut RpcServeMempoolSubmitState, now: Instant) {
    while state
        .total_timestamps
        .front()
        .is_some_and(|timestamp| {
            now.checked_duration_since(*timestamp)
                .is_some_and(|age| age > RPC_SERVE_RATE_LIMIT_WINDOW)
        })
    {
        state.total_timestamps.pop_front();
    }

    state.counts_by_peer.retain(|_, timestamps| {
        while timestamps.front().is_some_and(|timestamp| {
            now.checked_duration_since(*timestamp)
                .is_some_and(|age| age > RPC_SERVE_RATE_LIMIT_WINDOW)
        }) {
            timestamps.pop_front();
        }
        !timestamps.is_empty()
    });
}

fn try_acquire_rpc_serve_active_orchard_worker(
    state: &Arc<Mutex<RpcServeMempoolSubmitState>>,
    max_concurrent: u64,
) -> Result<(RpcServeActiveCounterGuard, u64), String> {
    let mut state_guard = state
        .lock()
        .map_err(|_| "rpc serve Orchard worker counter lock poisoned".to_string())?;
    if state_guard.active_count >= max_concurrent {
        return Err(format!(
            "rpc serve exceeded Orchard batch-create concurrent verifier limit {max_concurrent}"
        ));
    }
    state_guard.active_count = state_guard.active_count.saturating_add(1);
    let active_count = state_guard.active_count;
    drop(state_guard);
    Ok((
        RpcServeActiveCounterGuard {
            state: Arc::clone(state),
            peer_addr: None,
        },
        active_count,
    ))
}

// N3 hardening: cap the process-per-request child dispatch path both globally
// and per remote peer so a fork-flood cannot exhaust process/CPU. Requests
// beyond the cap fail fast with a typed error instead of queueing a spawn.
fn try_acquire_rpc_serve_child_dispatch(
    context: &RpcServeConnectionContext,
) -> Result<RpcServeActiveCounterGuard, String> {
    let mut state = context
        .child_dispatch_state
        .lock()
        .map_err(|_| "rpc serve child dispatch counter lock poisoned".to_string())?;
    if state.active_count >= context.max_child_dispatch_concurrent {
        return Err(format!(
            "rpc serve exceeded global concurrent child dispatch limit {}",
            context.max_child_dispatch_concurrent
        ));
    }
    let peer_active = state
        .peer_active_counts
        .get(&context.peer_addr)
        .copied()
        .unwrap_or(0);
    if peer_active >= context.max_child_dispatch_per_peer {
        return Err(format!(
            "rpc serve exceeded per-peer concurrent child dispatch limit {} for peer `{}`",
            context.max_child_dispatch_per_peer, context.peer_addr
        ));
    }
    state.active_count = state.active_count.saturating_add(1);
    *state
        .peer_active_counts
        .entry(context.peer_addr.clone())
        .or_insert(0) = peer_active.saturating_add(1);
    Ok(RpcServeActiveCounterGuard {
        state: Arc::clone(&context.child_dispatch_state),
        peer_addr: Some(context.peer_addr.clone()),
    })
}

fn run_rpc_request_via_child_limited(
    context: &RpcServeConnectionContext,
    request_index: u64,
    request_id: &str,
    request_json: &str,
) -> Result<RpcResponse, String> {
    let _dispatch_guard = try_acquire_rpc_serve_child_dispatch(context)?;
    run_rpc_request_via_child(
        &context.data_dir,
        &context.spool_dir,
        request_index,
        request_id,
        request_json,
        context.child_timeout_ms,
    )
}

fn is_orchard_batch_create_method(method: &str) -> bool {
    matches!(
        method,
        "shield_batch_orchard"
            | "shield_batch_orchard_deposit"
            | "shield_batch_orchard_withdraw"
            | "shield_batch_swap"
    )
}

fn is_mempool_submit_signed_method(method: &str) -> bool {
    matches!(
        method,
        RPC_FINALITY_TIMEOUT_VOTE_METHOD
            | "mempool_submit_signed_transfer"
            | "mempool_submit_signed_transfer_finality"
            | "mempool_submit_signed_payment_v2"
            | "mempool_submit_signed_payment_v2_finality"
            | "mempool_submit_signed_asset_transaction_finality"
            | "mempool_submit_signed_asset_transaction"
            | "mempool_submit_signed_atomic_swap_transaction"
            | "mempool_submit_signed_atomic_swap_transaction_finality"
            | "mempool_submit_fastlane_primary"
            | "mempool_submit_fastlane_primary_finality"
            | "mempool_submit_signed_escrow_transaction"
            | "mempool_submit_signed_escrow_transaction_finality"
            | "mempool_submit_signed_nft_transaction"
            | "mempool_submit_signed_nft_transaction_finality"
            | "mempool_submit_signed_offer_transaction"
            | "mempool_submit_signed_offer_transaction_finality"
            | "shield_batch_finality"
    )
}

/// Finality submit methods share the finality gate and rate-limit counter.
fn is_mempool_submit_signed_transfer_finality_method(method: &str) -> bool {
    matches!(
        method,
        RPC_FINALITY_TIMEOUT_VOTE_METHOD
            | "mempool_submit_signed_transfer_finality"
            | "mempool_submit_signed_payment_v2_finality"
            | "mempool_submit_signed_asset_transaction_finality"
            | "mempool_submit_signed_atomic_swap_transaction_finality"
            | "mempool_submit_fastlane_primary_finality"
            | "mempool_submit_signed_escrow_transaction_finality"
            | "mempool_submit_signed_nft_transaction_finality"
            | "mempool_submit_signed_offer_transaction_finality"
            | "shield_batch_finality"
    )
}

fn public_finality_contains_pq(request: &RpcRequest) -> bool {
    request.params["batch_json"].as_str().is_some_and(|raw| {
        postfiat_types::ShieldedActionBatch::contains_pq_json(raw).unwrap_or(false)
    })
}

fn run_rpc_serve_shield_batch_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_shield_batch_finality_inner(request_index, request, context, false) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_shield_batch_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
    from_admission_queue: bool,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "shield_batch_finality params must be an object".to_string(),
        )
    })?;
    let batch_json = params
        .get("batch_json")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "shield_batch_finality requires inline batch_json".to_string(),
            )
        })?;
    let batch: serde_json::Value = serde_json::from_str(batch_json).map_err(|error| {
        (
            "rpc_protocol_error".to_string(),
            format!("shield_batch_finality batch_json is invalid: {error}"),
        )
    })?;
    let batch_id = batch
        .get("batch_id")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "shield_batch_finality batch has no batch_id".to_string(),
            )
        })?;
    if batch_id.len() != 96 || !batch_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err((
            "rpc_protocol_error".to_string(),
            "shield_batch_finality batch_id must be 96 hexadecimal characters".to_string(),
        ));
    }
    let actions = batch
        .get("actions")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "shield_batch_finality batch has no actions array".to_string(),
            )
        })?;
    if !from_admission_queue && actions.iter().any(|a| a["kind"] == "pq_payment_v1") {
        return Err((
            "private_action_admission_required".into(),
            "submit PQ actions through private_action_submit".into(),
        ));
    }
    if actions.is_empty() {
        return Err((
            "rpc_protocol_error".to_string(),
            "shield_batch_finality batch actions must not be empty".to_string(),
        ));
    }

    let _finality_guard = context.finality_submit_lock.try_lock().map_err(|error| match error {
        std::sync::TryLockError::WouldBlock => (
            "rpc_finality_submit_busy".to_string(),
            "another finality submit is already in progress".to_string(),
        ),
        std::sync::TryLockError::Poisoned(_) => (
            "rpc_finality_submit_lock_poisoned".to_string(),
            "finality submit lock poisoned".to_string(),
        ),
    })?;
    let artifact_dir = context
        .finality_artifact_root
        .join(format!("rpc-shield-batch-finality-{batch_id}"));
    std::fs::create_dir_all(&artifact_dir).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("shield finality artifact directory create failed: {error}"),
        )
    })?;
    let batch_file = artifact_dir.join("shield-batch.json");
    let result_file = artifact_dir.join("result.json");
    if batch_file.is_file() {
        let existing = std::fs::read_to_string(&batch_file).map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("shield finality durable batch read failed: {error}"),
            )
        })?;
        if existing.trim() != batch_json.trim() {
            return Err((
                "rpc_protocol_error".to_string(),
                "shield_batch_finality batch_id was reused with different bytes".to_string(),
            ));
        }
    } else {
        postfiat_storage::atomic_write(&batch_file, format!("{}\n", batch_json.trim()).as_bytes())
            .map_err(|error| {
                (
                    "rpc_finality_submit_failed".to_string(),
                    format!("shield finality durable batch write failed: {error}"),
                )
            })?;
    }
    if result_file.is_file() {
        let result_bytes = std::fs::read(&result_file).map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("shield finality cached result read failed: {error}"),
            )
        })?;
        let result: serde_json::Value = serde_json::from_slice(&result_bytes).map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("shield finality cached result decode failed: {error}"),
            )
        })?;
        return success_response(
            &request.id,
            &result,
            vec![RpcEvent::new(
                "shield_batch_finality",
                batch_id.to_string(),
                "cached certified shield batch returned",
            )],
        )
        .map_err(|error| ("rpc_internal".to_string(), error.to_string()));
    }
    let total_start = Instant::now();
    let finality_view = prepare_rpc_finality_round(context, params, &artifact_dir)?;
    let readiness_wait_ms = finality_view.readiness_wait_ms;
    let round = transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
        data_dir: context.data_dir.clone(),
        topology_file: context.finality_topology_file.clone(),
        batch_kind: Some("shielded".to_string()),
        batch_file: batch_file.clone(),
        key_file: context.finality_key_file.clone(),
        proposal_key_file: context.finality_proposal_key_file.clone(),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: context.finality_quorum_early_full_propagation,
        artifact_dir: artifact_dir.join("round"),
        block_height: None,
        view: Some(finality_view.view),
        timeout_certificate_file: finality_view.timeout_certificate_file,
        timeout_ms: context.finality_timeout_ms,
        send_retries: context.finality_send_retries,
        retry_backoff_ms: context.finality_retry_backoff_ms,
        vote_phase_deadline_ms: context.finality_vote_phase_deadline_ms,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        commit_processed_dir: None,
        required_parent: None,
    })
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("shield_batch_finality failed: {error}"),
        )
    })?;
    finish_rpc_serve_shield_batch_finality(
        request,
        batch_id,
        request_index,
        readiness_wait_ms,
        total_start,
        round,
        &result_file,
        context.finality_quorum_early_full_propagation,
    )
}

/// Accepts a certified shielded batch round as final, writes the result that
/// a retry of the same `batch_id` returns from cache, and answers the client.
#[allow(clippy::too_many_arguments)]
fn finish_rpc_serve_shield_batch_finality(
    request: &RpcRequest,
    batch_id: &str,
    request_index: u64,
    readiness_wait_ms: f64,
    total_start: Instant,
    round: TransportPeerCertifiedBatchRoundReport,
    result_file: &Path,
    quorum_early_full_propagation: bool,
) -> Result<RpcResponse, (String, String)> {
    let deferred_job_count = round.deferred_certified_send_jobs.len();
    // An early-quorum round certifies without the peers whose vote request
    // failed, as the other finality paths accept; they get the block through
    // their deferred send job like every other peer.
    if !round.certification.round_ok
        || !round.local_apply_verified
        || !round.all_vote_requests_verified
        || (!quorum_early_full_propagation && !round.vote_request_failures.is_empty())
        || !round.send_failures.is_empty()
        || deferred_job_count != round.target_peer_count
    {
        return Err((
            "rpc_finality_submit_failed".to_string(),
            format!(
                "shield_batch_finality did not produce verified local finality and one durable send job per peer (jobs {deferred_job_count}, targets {})",
                round.target_peer_count,
            ),
        ));
    }
    let certificate_bytes = std::fs::read(&round.certification.certificate_file).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("shield finality certificate read failed: {error}"),
        )
    })?;
    let certificate: serde_json::Value =
        serde_json::from_slice(&certificate_bytes).map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("shield finality certificate decode failed: {error}"),
            )
        })?;
    let result = serde_json::json!({
        "schema": "postfiat-rpc-shield-batch-finality-v1",
        "batch_id": batch_id,
        "request_index": request_index,
        "readiness_wait_ms": readiness_wait_ms,
        "total_ms": total_start.elapsed().as_secs_f64() * 1000.0,
        "certificate": certificate,
        "round": round,
    });
    let result_bytes = serde_json::to_vec_pretty(&result).map_err(|error| {
        (
            "rpc_internal".to_string(),
            format!("shield finality result serialization failed: {error}"),
        )
    })?;
    postfiat_storage::atomic_write(result_file, [result_bytes.as_slice(), b"\n"].concat())
        .map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("shield finality result write failed: {error}"),
            )
        })?;
    success_response(
        &request.id,
        &result,
        vec![RpcEvent::new(
            "shield_batch_finality",
            batch_id.to_string(),
            "shield batch certified with validator-owned proposer key",
        )],
    )
    .map_err(|error| ("rpc_internal".to_string(), error.to_string()))
}

fn run_rpc_serve_mempool_submit_signed_transfer_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_mempool_submit_signed_transfer_finality_inner(
        request_index,
        request,
        context,
    ) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_mempool_submit_fastlane_primary_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_mempool_submit_fastlane_primary_finality_inner(
        request_index,
        request,
        context,
    ) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_mempool_submit_fastlane_primary_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "mempool_submit_fastlane_primary_finality params must be an object".to_string(),
        )
    })?;
    let transaction_json = params
        .get("fastlane_primary_json")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing or empty fastlane_primary_json".to_string(),
            )
        })?;
    let transaction: postfiat_types::FastLanePrimaryTransactionV1 =
        serde_json::from_str(transaction_json).map_err(|error| {
            (
                "rpc_protocol_error".to_string(),
                format!("FastLane primary JSON parse failed: {error}"),
            )
        })?;
    // The cheap form check, then the bounded structural check (encoding,
    // id, compact expansion), before the finality round is prepared, so a
    // malformed filing costs no timeout-vote or signature work; admission
    // repeats both.
    // A store error is no form refusal; the caller retries.
    match crate::fastlane_primary_filing_form_refusal(&context.data_dir, &transaction) {
        Ok(None) => {}
        Ok(Some(refusal)) => return Err(("rpc_protocol_error".to_string(), refusal)),
        Err(error) => {
            return Err((
                "rpc_finality_submit_failed".to_string(),
                format!("FastLane primary form check failed, retry: {error}"),
            ))
        }
    }
    transaction.tx_id().map_err(|error| {
        (
            "rpc_protocol_error".to_string(),
            format!("FastLane primary encoding failed: {error:?}"),
        )
    })?;
    let _finality_guard = match context.finality_submit_lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => {
            return Err((
                "rpc_finality_submit_busy".to_string(),
                "another finality submit is already in progress".to_string(),
            ));
        }
        Err(std::sync::TryLockError::Poisoned(_)) => {
            return Err((
                "rpc_finality_submit_lock_poisoned".to_string(),
                "finality submit lock poisoned".to_string(),
            ));
        }
    };

    let request_component = transport_artifact_component(&request.id);
    let artifact_dir = context
        .finality_artifact_root
        .join(format!("rpc-finality-{request_index}-{request_component}"));
    let total_start = Instant::now();
    let finality_view = prepare_rpc_finality_round(context, params, &artifact_dir)?;
    let readiness_wait_ms = finality_view.readiness_wait_ms;

    let mempool_submit_start = Instant::now();
    let operation = transaction.operation.clone();
    let entry = admit_fastlane_primary_to_mempool(&context.data_dir, transaction).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("mempool_submit_fastlane_primary_finality admission failed: {error}"),
        )
    })?;
    let mempool_submit_ms = monotonic_elapsed_ms(mempool_submit_start);
    let tx_id = entry.tx_id;

    let round = transport_peer_certified_mempool_round(TransportPeerCertifiedMempoolRoundOptions {
        data_dir: context.data_dir.clone(),
        topology_file: context.finality_topology_file.clone(),
        key_file: context.finality_key_file.clone(),
        proposal_key_file: context.finality_proposal_key_file.clone(),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: context.finality_quorum_early_full_propagation,
        artifact_dir: artifact_dir.clone(),
        block_height: None,
        view: Some(finality_view.view),
        timeout_certificate_file: finality_view.timeout_certificate_file,
        timeout_ms: context.finality_timeout_ms,
        send_retries: context.finality_send_retries,
        retry_backoff_ms: context.finality_retry_backoff_ms,
        vote_phase_deadline_ms: context.finality_vote_phase_deadline_ms,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        required_parent: None,
        max_transactions: 1,
        signed_transfer_file: None,
        signed_transfer_json: None,
        signed_payment_v2_json: None,
        signed_asset_transaction_json: None,
        signed_atomic_swap_transaction_json: None,
        signed_escrow_transaction_json: None,
    })
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("mempool_submit_fastlane_primary_finality failed: {error}"),
        )
    })?;
    let finality = round
        .round
        .local_hot_finality
        .iter()
        .find(|report| {
            report.tx_id == tx_id
                && report.confirmed
                && postfiat_node::fastlane_primary_receipt_is_success(&operation, &report.receipt)
        })
        .cloned()
        .ok_or_else(|| {
            let expected =
                postfiat_execution::fastlane_primary::fastlane_primary_accepted_receipt_codes(
                    &operation,
                )
                .join(" or ");
            (
                "rpc_finality_submit_failed".to_string(),
                format!("FastLane primary finality round did not emit {expected} for `{tx_id}`"),
            )
        })?;
    let total_ms = monotonic_elapsed_ms(total_start);
    let round_report_write_start = Instant::now();
    let round_report_file = artifact_dir.join("rpc-finality-round.json");
    let round_json = serde_json::to_string_pretty(&round).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality round report serialization failed: {error}"),
        )
    })?;
    std::fs::write(&round_report_file, round_json).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!(
                "finality round report write `{}` failed: {error}",
                round_report_file.display()
            ),
        )
    })?;
    let round_report_write_ms = monotonic_elapsed_ms(round_report_write_start);
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: "postfiat-rpc-mempool-submit-fastlane-primary-finality-v1".to_string(),
        tx_id: tx_id.clone(),
        finality,
        round_report_file: round_report_file.display().to_string(),
        artifact_dir: artifact_dir.display().to_string(),
        readiness_wait_ms,
        mempool_submit_ms,
        mempool_batch_ms: round.mempool_batch_ms,
        certified_round_ms: round.round.timings.total_ms,
        total_ms,
        certified_sends_deferred: round.round.certified_sends_deferred,
        round_ok: round.round_ok,
        idempotent_replay: false,
        step_timings: rpc_finality_step_timings(
            (finality_view.prepare_ms, finality_view.status_reads),
            &round,
            round_report_write_ms,
        ),
    };
    success_response(
        &request.id,
        &result,
        vec![RpcEvent::new(
            "mempool_submit_fastlane_primary_finality",
            tx_id,
            "signed FastLane primary transaction finalized",
        )],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality RPC response serialization failed: {error}"),
        )
    })
}

fn run_rpc_serve_transfer_fee_quote(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_transfer_fee_quote_inner(request, context) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

/// Reads an optional string parameter of `transfer_fee_quote` strictly: a key
/// that is present must carry a JSON string. Previously a present key of the
/// wrong type was silently treated as absent, so `"memo_data": 7` quoted a
/// memo-less transfer (a lower fee than the memo'd transfer will need) and
/// `"sequence": "12"` quoted the next pending sequence instead of the one the
/// caller named. Presence is judged by key: an explicit JSON null is a present
/// key of the wrong type; clients that want the default omit the key.
fn transfer_fee_quote_optional_str<'a>(
    params: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<&'a str>, (String, String)> {
    match params.get(key) {
        None => Ok(None),
        Some(value) => value.as_str().map(Some).ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                format!("transfer_fee_quote {key} must be a string"),
            )
        }),
    }
}

/// Reads an optional unsigned-integer parameter of `transfer_fee_quote`
/// strictly; see `transfer_fee_quote_optional_str`.
fn transfer_fee_quote_optional_u64(
    params: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<u64>, (String, String)> {
    match params.get(key) {
        None => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                format!("transfer_fee_quote {key} must be an unsigned integer"),
            )
        }),
    }
}

fn run_rpc_serve_transfer_fee_quote_inner(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "transfer_fee_quote params must be an object".to_string(),
        )
    })?;
    let from = params
        .get("from")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing from".to_string(),
            )
        })?;
    let to = params
        .get("to")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing to".to_string(),
            )
        })?;
    let amount = params
        .get("amount")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing or invalid amount".to_string(),
            )
        })?;
    let sequence = transfer_fee_quote_optional_u64(params, "sequence")?;
    let report = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: context.data_dir.clone(),
        from: from.to_string(),
        to: to.to_string(),
        amount,
        sequence,
        memo_type: transfer_fee_quote_optional_str(params, "memo_type")?
            .map(ToString::to_string),
        memo_format: transfer_fee_quote_optional_str(params, "memo_format")?
            .map(ToString::to_string),
        memo_data: transfer_fee_quote_optional_str(params, "memo_data")?
            .map(ToString::to_string),
    })
    .map_err(|error| {
        let message = format!("rpc transfer_fee_quote failed: {error}");
        let code = postfiat_node::reader_address_error_code(&message)
            .unwrap_or("rpc_transfer_fee_quote_failed");
        (code.to_string(), message)
    })?;
    success_response(
        &request.id,
        &report,
        vec![RpcEvent::new(
            "transfer_fee_quote",
            report.from.clone(),
            "transfer fee quoted",
        )],
    )
    .map_err(|error| {
        (
            "rpc_transfer_fee_quote_failed".to_string(),
            format!("transfer_fee_quote response serialization failed: {error}"),
        )
    })
}

fn run_rpc_serve_mempool_submit_signed_transfer_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "mempool_submit_signed_transfer_finality params must be an object".to_string(),
        )
    })?;
    if params.contains_key("transfer_file") {
        return Err((
            "rpc_protocol_error".to_string(),
            "remote finality submit requires signed_transfer_json, not transfer_file".to_string(),
        ));
    }
    let signed_transfer_json = params
        .get("signed_transfer_json")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing signed_transfer_json".to_string(),
            )
        })?;
    if signed_transfer_json.trim().is_empty() {
        return Err((
            "rpc_protocol_error".to_string(),
            "signed_transfer_json must be nonempty".to_string(),
        ));
    }
    let _finality_guard = match context.finality_submit_lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => {
            return Err((
                "rpc_finality_submit_busy".to_string(),
                "another finality submit is already in progress".to_string(),
            ));
        }
        Err(std::sync::TryLockError::Poisoned(_)) => {
            return Err((
                "rpc_finality_submit_lock_poisoned".to_string(),
                "finality submit lock poisoned".to_string(),
            ));
        }
    };

    let request_component = transport_artifact_component(&request.id);
    let artifact_dir = context
        .finality_artifact_root
        .join(format!("rpc-finality-{request_index}-{request_component}"));
    let total_start = Instant::now();
    match run_rpc_serve_mempool_submit_signed_transfer_finality_round(
        request,
        context,
        params,
        signed_transfer_json,
        &artifact_dir,
        total_start,
    ) {
        Ok(response) => Ok(response),
        Err((code, message)) => committed_signed_transfer_finality_replay(
            &request.id,
            &context.data_dir,
            signed_transfer_json,
            &artifact_dir,
            total_start,
            &message,
        )
        .unwrap_or(Err((code, message))),
    }
}

/// P3 idempotency: a finality submit retry can race its own successful
/// commit and hit its own duplicate check even though the transfer is final
/// (plan item P3 in docs/plans/active/devnet-storage-single-writer-deployment-plan.md).
/// When the exact signed transfer (same tx_id) is already committed with an
/// accepted receipt, answer with that committed finality result instead of
/// the error. A genuinely conflicting duplicate hashes to a different
/// tx_id, is never found committed, and keeps the original error.
fn committed_signed_transfer_finality_replay(
    request_id: &str,
    data_dir: &Path,
    signed_transfer_json: &str,
    artifact_dir: &Path,
    total_start: Instant,
    suppressed_error: &str,
) -> Option<Result<RpcResponse, (String, String)>> {
    let signed: postfiat_types::SignedTransfer =
        serde_json::from_str(signed_transfer_json).ok()?;
    signed.validate().ok()?;
    let tx_id = postfiat_execution::transfer_tx_id(&signed);
    let finality = tx_finality(TxFinalityQueryOptions {
        data_dir: data_dir.to_path_buf(),
        tx_id: tx_id.clone(),
        audit_block_log: false,
    })
    .ok()?;
    if !finality.confirmed || !finality.receipt.accepted {
        return None;
    }
    Some(committed_signed_transfer_finality_replay_response(
        request_id,
        tx_id,
        finality,
        artifact_dir,
        total_start,
        suppressed_error,
    ))
}

fn committed_signed_transfer_finality_replay_response(
    request_id: &str,
    tx_id: String,
    finality: TxFinalityReport,
    artifact_dir: &Path,
    total_start: Instant,
    suppressed_error: &str,
) -> Result<RpcResponse, (String, String)> {
    std::fs::create_dir_all(artifact_dir).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality replay artifact directory create failed: {error}"),
        )
    })?;
    let replay_report_file = artifact_dir.join("rpc-finality-idempotent-replay.json");
    let replay_report = serde_json::json!({
        "schema": "postfiat-rpc-finality-idempotent-replay-v1",
        "tx_id": tx_id,
        "suppressed_error": suppressed_error,
    });
    let replay_json = serde_json::to_string_pretty(&replay_report).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality replay report serialization failed: {error}"),
        )
    })?;
    std::fs::write(&replay_report_file, replay_json).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!(
                "finality replay report write `{}` failed: {error}",
                replay_report_file.display()
            ),
        )
    })?;
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: "postfiat-rpc-mempool-submit-signed-transfer-finality-v1".to_string(),
        tx_id: tx_id.clone(),
        finality,
        round_report_file: replay_report_file.display().to_string(),
        artifact_dir: artifact_dir.display().to_string(),
        readiness_wait_ms: 0.0,
        mempool_submit_ms: 0.0,
        mempool_batch_ms: 0.0,
        certified_round_ms: 0.0,
        total_ms: monotonic_elapsed_ms(total_start),
        certified_sends_deferred: false,
        round_ok: true,
        idempotent_replay: true,
        step_timings: RpcFinalityStepTimings::default(),
    };
    success_response(
        request_id,
        &result,
        vec![RpcEvent::new(
            "mempool_submit_signed_transfer_finality",
            tx_id,
            "externally signed transparent transfer already finalized; idempotent replay",
        )],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality RPC response serialization failed: {error}"),
        )
    })
}

fn run_rpc_serve_mempool_submit_signed_transfer_finality_round(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
    params: &serde_json::Map<String, serde_json::Value>,
    signed_transfer_json: &str,
    artifact_dir: &Path,
    total_start: Instant,
) -> Result<RpcResponse, (String, String)> {
    let finality_view = prepare_rpc_finality_round(context, params, artifact_dir)?;
    let readiness_wait_ms = finality_view.readiness_wait_ms;
    let round = transport_peer_certified_mempool_round(TransportPeerCertifiedMempoolRoundOptions {
        data_dir: context.data_dir.clone(),
        topology_file: context.finality_topology_file.clone(),
        key_file: context.finality_key_file.clone(),
        proposal_key_file: context.finality_proposal_key_file.clone(),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: context.finality_quorum_early_full_propagation,
        artifact_dir: artifact_dir.to_path_buf(),
        block_height: None,
        view: Some(finality_view.view),
        timeout_certificate_file: finality_view.timeout_certificate_file,
        timeout_ms: context.finality_timeout_ms,
        send_retries: context.finality_send_retries,
        retry_backoff_ms: context.finality_retry_backoff_ms,
        vote_phase_deadline_ms: context.finality_vote_phase_deadline_ms,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        required_parent: None,
        max_transactions: 1,
        signed_transfer_file: None,
        signed_transfer_json: Some(signed_transfer_json.to_string()),
        signed_payment_v2_json: None,
        signed_asset_transaction_json: None,
        signed_atomic_swap_transaction_json: None,
        signed_escrow_transaction_json: None,
    })
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("mempool_submit_signed_transfer_finality failed: {error}"),
        )
    })?;
    let tx_id = round.submitted_tx_id.clone().ok_or_else(|| {
        (
            "rpc_finality_submit_failed".to_string(),
            "finality submit round did not report submitted_tx_id".to_string(),
        )
    })?;
    let finality = round
        .round
        .local_hot_finality
        .iter()
        .find(|report| {
            report.tx_id == tx_id && report.confirmed && report.receipt.accepted
        })
        .cloned()
        .ok_or_else(|| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("finality submit round did not emit accepted hot finality for `{tx_id}`"),
            )
        })?;
    let total_ms = monotonic_elapsed_ms(total_start);
    let round_report_write_start = Instant::now();
    let round_report_file = artifact_dir.join("rpc-finality-round.json");
    let round_json = serde_json::to_string_pretty(&round).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality round report serialization failed: {error}"),
        )
    })?;
    std::fs::write(&round_report_file, round_json).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!(
                "finality round report write `{}` failed: {error}",
                round_report_file.display()
            ),
        )
    })?;
    let round_report_write_ms = monotonic_elapsed_ms(round_report_write_start);
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: "postfiat-rpc-mempool-submit-signed-transfer-finality-v1".to_string(),
        tx_id: tx_id.clone(),
        finality,
        round_report_file: round_report_file.display().to_string(),
        artifact_dir: artifact_dir.display().to_string(),
        readiness_wait_ms,
        mempool_submit_ms: round.mempool_submit_ms,
        mempool_batch_ms: round.mempool_batch_ms,
        certified_round_ms: round.round.timings.total_ms,
        total_ms,
        certified_sends_deferred: round.round.certified_sends_deferred,
        round_ok: round.round_ok,
        idempotent_replay: false,
        step_timings: rpc_finality_step_timings(
            (finality_view.prepare_ms, finality_view.status_reads),
            &round,
            round_report_write_ms,
        ),
    };
    success_response(
        &request.id,
        &result,
        vec![RpcEvent::new(
            "mempool_submit_signed_transfer_finality",
            tx_id,
            "externally signed transparent transfer finalized",
        )],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality RPC response serialization failed: {error}"),
        )
    })
}

fn run_rpc_serve_mempool_submit_signed_payment_v2_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_mempool_submit_signed_payment_v2_finality_inner(
        request_index,
        request,
        context,
    ) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_mempool_submit_signed_payment_v2_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "mempool_submit_signed_payment_v2_finality params must be an object".to_string(),
        )
    })?;
    let signed_payment_v2_json = params
        .get("signed_payment_v2_json")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing signed_payment_v2_json".to_string(),
            )
        })?;
    if signed_payment_v2_json.trim().is_empty() {
        return Err((
            "rpc_protocol_error".to_string(),
            "signed_payment_v2_json must be nonempty".to_string(),
        ));
    }
    let _finality_guard = match context.finality_submit_lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => {
            return Err((
                "rpc_finality_submit_busy".to_string(),
                "another finality submit is already in progress".to_string(),
            ));
        }
        Err(std::sync::TryLockError::Poisoned(_)) => {
            return Err((
                "rpc_finality_submit_lock_poisoned".to_string(),
                "finality submit lock poisoned".to_string(),
            ));
        }
    };

    let request_component = transport_artifact_component(&request.id);
    let artifact_dir = context
        .finality_artifact_root
        .join(format!("rpc-finality-{request_index}-{request_component}"));
    let total_start = Instant::now();
    let finality_view = prepare_rpc_finality_round(context, params, &artifact_dir)?;
    let readiness_wait_ms = finality_view.readiness_wait_ms;
    let round = transport_peer_certified_mempool_round(TransportPeerCertifiedMempoolRoundOptions {
        data_dir: context.data_dir.clone(),
        topology_file: context.finality_topology_file.clone(),
        key_file: context.finality_key_file.clone(),
        proposal_key_file: context.finality_proposal_key_file.clone(),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: context.finality_quorum_early_full_propagation,
        artifact_dir: artifact_dir.clone(),
        block_height: None,
        view: Some(finality_view.view),
        timeout_certificate_file: finality_view.timeout_certificate_file,
        timeout_ms: context.finality_timeout_ms,
        send_retries: context.finality_send_retries,
        retry_backoff_ms: context.finality_retry_backoff_ms,
        vote_phase_deadline_ms: context.finality_vote_phase_deadline_ms,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        required_parent: None,
        max_transactions: 1,
        signed_transfer_file: None,
        signed_transfer_json: None,
        signed_payment_v2_json: Some(signed_payment_v2_json.to_string()),
        signed_asset_transaction_json: None,
        signed_atomic_swap_transaction_json: None,
        signed_escrow_transaction_json: None,
    })
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("mempool_submit_signed_payment_v2_finality failed: {error}"),
        )
    })?;
    let tx_id = round.submitted_tx_id.clone().ok_or_else(|| {
        (
            "rpc_finality_submit_failed".to_string(),
            "finality submit round did not report submitted_tx_id".to_string(),
        )
    })?;
    let finality = round
        .round
        .local_hot_finality
        .iter()
        .find(|report| report.tx_id == tx_id && report.confirmed && report.receipt.accepted)
        .cloned()
        .ok_or_else(|| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("finality submit round did not emit accepted hot finality for `{tx_id}`"),
            )
        })?;
    let total_ms = monotonic_elapsed_ms(total_start);
    let round_report_write_start = Instant::now();
    let round_report_file = artifact_dir.join("rpc-finality-round.json");
    let round_json = serde_json::to_string_pretty(&round).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality round report serialization failed: {error}"),
        )
    })?;
    std::fs::write(&round_report_file, round_json).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!(
                "finality round report write `{}` failed: {error}",
                round_report_file.display()
            ),
        )
    })?;
    let round_report_write_ms = monotonic_elapsed_ms(round_report_write_start);
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: "postfiat-rpc-mempool-submit-signed-payment-v2-finality-v1".to_string(),
        tx_id: tx_id.clone(),
        finality,
        round_report_file: round_report_file.display().to_string(),
        artifact_dir: artifact_dir.display().to_string(),
        readiness_wait_ms,
        mempool_submit_ms: round.mempool_submit_ms,
        mempool_batch_ms: round.mempool_batch_ms,
        certified_round_ms: round.round.timings.total_ms,
        total_ms,
        certified_sends_deferred: round.round.certified_sends_deferred,
        round_ok: round.round_ok,
        idempotent_replay: false,
        step_timings: rpc_finality_step_timings(
            (finality_view.prepare_ms, finality_view.status_reads),
            &round,
            round_report_write_ms,
        ),
    };
    success_response(
        &request.id,
        &result,
        vec![RpcEvent::new(
            "mempool_submit_signed_payment_v2_finality",
            tx_id,
            "externally signed payment v2 finalized",
        )],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality RPC response serialization failed: {error}"),
        )
    })
}

fn run_rpc_serve_mempool_submit_signed_asset_transaction_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_mempool_submit_signed_asset_transaction_finality_inner(
        request_index,
        request,
        context,
    ) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_mempool_submit_signed_asset_transaction_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "mempool_submit_signed_asset_transaction_finality params must be an object".to_string(),
        )
    })?;
    let signed_asset_transaction_json = params
        .get("signed_asset_transaction_json")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing signed_asset_transaction_json".to_string(),
            )
        })?;
    if signed_asset_transaction_json.trim().is_empty() {
        return Err((
            "rpc_protocol_error".to_string(),
            "signed_asset_transaction_json must be nonempty".to_string(),
        ));
    }
    let _finality_guard = match context.finality_submit_lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => {
            return Err((
                "rpc_finality_submit_busy".to_string(),
                "another finality submit is already in progress".to_string(),
            ));
        }
        Err(std::sync::TryLockError::Poisoned(_)) => {
            return Err((
                "rpc_finality_submit_lock_poisoned".to_string(),
                "finality submit lock poisoned".to_string(),
            ));
        }
    };

    let request_component = transport_artifact_component(&request.id);
    let artifact_dir = context
        .finality_artifact_root
        .join(format!("rpc-finality-{request_index}-{request_component}"));
    let total_start = Instant::now();
    let finality_view = prepare_rpc_finality_round(context, params, &artifact_dir)?;
    let readiness_wait_ms = finality_view.readiness_wait_ms;
    let round = transport_peer_certified_mempool_round(TransportPeerCertifiedMempoolRoundOptions {
        data_dir: context.data_dir.clone(),
        topology_file: context.finality_topology_file.clone(),
        key_file: context.finality_key_file.clone(),
        proposal_key_file: context.finality_proposal_key_file.clone(),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: context.finality_quorum_early_full_propagation,
        artifact_dir: artifact_dir.clone(),
        block_height: None,
        view: Some(finality_view.view),
        timeout_certificate_file: finality_view.timeout_certificate_file,
        timeout_ms: context.finality_timeout_ms,
        send_retries: context.finality_send_retries,
        retry_backoff_ms: context.finality_retry_backoff_ms,
        vote_phase_deadline_ms: context.finality_vote_phase_deadline_ms,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        required_parent: None,
        max_transactions: 1,
        signed_transfer_file: None,
        signed_transfer_json: None,
        signed_payment_v2_json: None,
        signed_asset_transaction_json: Some(signed_asset_transaction_json.to_string()),
        signed_atomic_swap_transaction_json: None,
        signed_escrow_transaction_json: None,
    })
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("mempool_submit_signed_asset_transaction_finality failed: {error}"),
        )
    })?;
    let tx_id = round.submitted_tx_id.clone().ok_or_else(|| {
        (
            "rpc_finality_submit_failed".to_string(),
            "finality submit round did not report submitted_tx_id".to_string(),
        )
    })?;
    let finality = round
        .round
        .local_hot_finality
        .iter()
        .find(|report| report.tx_id == tx_id && report.confirmed && report.receipt.accepted)
        .cloned()
        .ok_or_else(|| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("finality submit round did not emit accepted hot finality for `{tx_id}`"),
            )
        })?;
    let total_ms = monotonic_elapsed_ms(total_start);
    let round_report_write_start = Instant::now();
    let round_report_file = artifact_dir.join("rpc-finality-round.json");
    let round_json = serde_json::to_string_pretty(&round).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality round report serialization failed: {error}"),
        )
    })?;
    std::fs::write(&round_report_file, round_json).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!(
                "finality round report write `{}` failed: {error}",
                round_report_file.display()
            ),
        )
    })?;
    let round_report_write_ms = monotonic_elapsed_ms(round_report_write_start);
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: "postfiat-rpc-mempool-submit-signed-asset-transaction-finality-v1".to_string(),
        tx_id: tx_id.clone(),
        finality,
        round_report_file: round_report_file.display().to_string(),
        artifact_dir: artifact_dir.display().to_string(),
        readiness_wait_ms,
        mempool_submit_ms: round.mempool_submit_ms,
        mempool_batch_ms: round.mempool_batch_ms,
        certified_round_ms: round.round.timings.total_ms,
        total_ms,
        certified_sends_deferred: round.round.certified_sends_deferred,
        round_ok: round.round_ok,
        idempotent_replay: false,
        step_timings: rpc_finality_step_timings(
            (finality_view.prepare_ms, finality_view.status_reads),
            &round,
            round_report_write_ms,
        ),
    };
    success_response(
        &request.id,
        &result,
        vec![RpcEvent::new(
            "mempool_submit_signed_asset_transaction_finality",
            tx_id,
            "externally signed asset transaction finalized",
        )],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality RPC response serialization failed: {error}"),
        )
    })
}

fn run_rpc_serve_mempool_submit_signed_escrow_transaction_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_mempool_submit_signed_escrow_transaction_finality_inner(
        request_index,
        request,
        context,
    ) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_mempool_submit_signed_escrow_transaction_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "mempool_submit_signed_escrow_transaction_finality params must be an object"
                .to_string(),
        )
    })?;
    let signed_escrow_transaction_json = params
        .get("signed_escrow_transaction_json")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing signed_escrow_transaction_json".to_string(),
            )
        })?;
    if signed_escrow_transaction_json.trim().is_empty() {
        return Err((
            "rpc_protocol_error".to_string(),
            "signed_escrow_transaction_json must be nonempty".to_string(),
        ));
    }
    let _finality_guard = match context.finality_submit_lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => {
            return Err((
                "rpc_finality_submit_busy".to_string(),
                "another finality submit is already in progress".to_string(),
            ));
        }
        Err(std::sync::TryLockError::Poisoned(_)) => {
            return Err((
                "rpc_finality_submit_lock_poisoned".to_string(),
                "finality submit lock poisoned".to_string(),
            ));
        }
    };

    let request_component = transport_artifact_component(&request.id);
    let artifact_dir = context
        .finality_artifact_root
        .join(format!("rpc-finality-{request_index}-{request_component}"));
    let total_start = Instant::now();
    let finality_view = prepare_rpc_finality_round(context, params, &artifact_dir)?;
    let readiness_wait_ms = finality_view.readiness_wait_ms;
    let round = transport_peer_certified_mempool_round(TransportPeerCertifiedMempoolRoundOptions {
        data_dir: context.data_dir.clone(),
        topology_file: context.finality_topology_file.clone(),
        key_file: context.finality_key_file.clone(),
        proposal_key_file: context.finality_proposal_key_file.clone(),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: context.finality_quorum_early_full_propagation,
        artifact_dir: artifact_dir.clone(),
        block_height: None,
        view: Some(finality_view.view),
        timeout_certificate_file: finality_view.timeout_certificate_file,
        timeout_ms: context.finality_timeout_ms,
        send_retries: context.finality_send_retries,
        retry_backoff_ms: context.finality_retry_backoff_ms,
        vote_phase_deadline_ms: context.finality_vote_phase_deadline_ms,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        required_parent: None,
        max_transactions: 1,
        signed_transfer_file: None,
        signed_transfer_json: None,
        signed_payment_v2_json: None,
        signed_asset_transaction_json: None,
        signed_atomic_swap_transaction_json: None,
        signed_escrow_transaction_json: Some(signed_escrow_transaction_json.to_string()),
    })
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("mempool_submit_signed_escrow_transaction_finality failed: {error}"),
        )
    })?;
    let tx_id = round.submitted_tx_id.clone().ok_or_else(|| {
        (
            "rpc_finality_submit_failed".to_string(),
            "finality submit round did not report submitted_tx_id".to_string(),
        )
    })?;
    let finality = round
        .round
        .local_hot_finality
        .iter()
        .find(|report| report.tx_id == tx_id && report.confirmed && report.receipt.accepted)
        .cloned()
        .ok_or_else(|| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("finality submit round did not emit accepted hot finality for `{tx_id}`"),
            )
        })?;
    let total_ms = monotonic_elapsed_ms(total_start);
    let round_report_write_start = Instant::now();
    let round_report_file = artifact_dir.join("rpc-finality-round.json");
    let round_json = serde_json::to_string_pretty(&round).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality round report serialization failed: {error}"),
        )
    })?;
    std::fs::write(&round_report_file, round_json).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!(
                "finality round report write `{}` failed: {error}",
                round_report_file.display()
            ),
        )
    })?;
    let round_report_write_ms = monotonic_elapsed_ms(round_report_write_start);
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: "postfiat-rpc-mempool-submit-signed-escrow-transaction-finality-v1"
            .to_string(),
        tx_id: tx_id.clone(),
        finality,
        round_report_file: round_report_file.display().to_string(),
        artifact_dir: artifact_dir.display().to_string(),
        readiness_wait_ms,
        mempool_submit_ms: round.mempool_submit_ms,
        mempool_batch_ms: round.mempool_batch_ms,
        certified_round_ms: round.round.timings.total_ms,
        total_ms,
        certified_sends_deferred: round.round.certified_sends_deferred,
        round_ok: round.round_ok,
        idempotent_replay: false,
        step_timings: rpc_finality_step_timings(
            (finality_view.prepare_ms, finality_view.status_reads),
            &round,
            round_report_write_ms,
        ),
    };
    success_response(
        &request.id,
        &result,
        vec![RpcEvent::new(
            "mempool_submit_signed_escrow_transaction_finality",
            tx_id,
            "externally signed escrow transaction finalized",
        )],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality RPC response serialization failed: {error}"),
        )
    })
}

fn validate_rpc_serve_orchard_batch_create_request(request: &RpcRequest) -> Result<(), String> {
    if !is_orchard_batch_create_method(&request.method) {
        return Err(format!(
            "rpc method `{}` is not an Orchard batch-create method",
            request.method
        ));
    }
    let params = request
        .params
        .as_object()
        .ok_or_else(|| "Orchard batch-create params must be an object".to_string())?;
    if params.contains_key("action_file")
        || params.contains_key("deposit_file")
        || params.contains_key("swap_file")
    {
        return Err(
            "remote Orchard batch creation requires inline JSON, not client file paths".to_string(),
        );
    }
    if params.contains_key("batch_file") {
        return Err(
            "remote Orchard batch creation uses server-controlled batch spool paths".to_string(),
        );
    }
    let required_json = match request.method.as_str() {
        "shield_batch_orchard_deposit" => "deposit_json",
        "shield_batch_swap" => "swap_json",
        _ => "action_json",
    };
    if params
        .get(required_json)
        .and_then(serde_json::Value::as_str)
        .is_none_or(|value| value.trim().is_empty())
    {
        return Err(format!(
            "remote Orchard batch creation requires nonempty {required_json}"
        ));
    }
    Ok(())
}

#[cfg(test)]
fn validate_rpc_serve_request_line(line: &str) -> Result<(), String> {
    validate_rpc_serve_request_line_bounded(line, MAX_RPC_REQUEST_BYTES)
}

fn validate_rpc_serve_request_line_bounded(line: &str, max_bytes: usize) -> Result<(), String> {
    let request = line.strip_suffix('\n').unwrap_or(line);
    if request.len() > max_bytes {
        return Err(format!(
            "rpc request exceeded {max_bytes} bytes"
        ));
    }
    // Other RPC methods have a larger historical frame limit. Inspect just the
    // method, skipping params without allocating the action or decoding base64.
    if request.len() > postfiat_types::pq_payment::REQUEST_LIMIT {
        #[derive(serde::Deserialize)]
        struct Method {
            method: String,
        }
        if let Ok(frame) = serde_json::from_str::<Method>(request) {
            if frame.method == "private_action_submit"
                || (frame.method == "shield_batch_finality"
                    && serde_json::from_str::<RpcRequest>(request)
                        .is_ok_and(|r| public_finality_contains_pq(&r)))
            {
                return Err("private action request exceeded 1048576 bytes".into());
            }
        }
    }
    Ok(())
}

/// Resolve `path` against the current working directory without requiring
/// it to exist. `rpc-serve` spawns one worker per request with its working
/// directory moved to the data directory, so relative paths captured at
/// startup must be made absolute before they are handed to a worker.
fn rpc_serve_absolute_path(path: impl AsRef<Path>, label: &str) -> Result<PathBuf, String> {
    let path = path.as_ref();
    std::path::absolute(path).map_err(|error| {
        format!(
            "rpc serve {label} resolution failed for `{}`: {error}",
            path.display()
        )
    })
}

/// Worker fallback id used by `rpc_error_id` when the worker could not read
/// or parse its spooled request file (and so could not recover the id).
const RPC_SERVE_CHILD_FALLBACK_ID: &str = "local-1";

/// True only for the exact response shape `print_rpc_error` emits under the
/// worker's fallback id: `ok: false`, no result, an error, and the single
/// `("error", <error code>, "rpc request failed")` event.
fn rpc_serve_child_response_is_fallback_error(response: &RpcResponse) -> bool {
    if response.id != RPC_SERVE_CHILD_FALLBACK_ID || response.ok || response.result.is_some() {
        return false;
    }
    let Some(error) = response.error.as_ref() else {
        return false;
    };
    matches!(
        response.events.as_slice(),
        [event] if event.event_type == "error"
            && event.subject == error.code
            && event.message == "rpc request failed"
    )
}

/// The parent already knows the request id it spooled for the worker, and a
/// response id that differs from it means the worker answered a different or
/// corrupt request. Only one mismatch is recoverable: a worker that could not
/// read its request file answers with the CLI fallback id (`local-1`) and the
/// exact `print_rpc_error` shape, so the parent restores the real id on that
/// error. Every other mismatch, including any `ok: true` response, fails
/// closed: the worker response is discarded and replaced with a
/// parent-generated error under the caller's request id, so a worker result is
/// never attributed to a request it did not answer.
fn rpc_serve_child_response_with_request_id(
    mut response: RpcResponse,
    request_id: &str,
) -> RpcResponse {
    if response.id == request_id {
        return response;
    }
    if rpc_serve_child_response_is_fallback_error(&response) {
        response.events.push(RpcEvent::new(
            "rpc_serve",
            "rpc_child_id_mismatch",
            "worker fallback id `local-1` replaced with request id",
        ));
        response.id = request_id.to_string();
        return response;
    }
    rpc_serve_error_response(
        request_id,
        "rpc_child_id_mismatch",
        "RPC worker response id did not match the request id; worker response discarded",
    )
}

fn run_rpc_request_via_child(
    data_dir: &Path,
    spool_root: &Path,
    request_index: u64,
    request_id: &str,
    request_json: &str,
    child_timeout_ms: u64,
) -> Result<RpcResponse, String> {
    let spool_dir = create_rpc_serve_spool_dir(spool_root, request_index)?;
    let request_file = spool_dir.join("request.json");
    std::fs::write(&request_file, request_json.as_bytes())
        .map_err(|error| {
            let _ = std::fs::remove_dir_all(&spool_dir);
            format!("rpc serve request spool write failed: {error}")
        })?;
    let exe = match resolve_rpc_child_exe() {
        Ok(exe) => exe,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&spool_dir);
            return Err(error);
        }
    };
    let output_result = run_rpc_child_command(
        exe,
        data_dir,
        &request_file,
        Duration::from_millis(child_timeout_ms),
    );
    let cleanup_result = std::fs::remove_dir_all(&spool_dir);
    if let Err(error) = cleanup_result {
        return Err(format!("rpc serve request spool cleanup failed: {error}"));
    }
    let output = output_result?;
    if output.stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("rpc serve child produced no response: {stderr}"));
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|error| format!("rpc serve child response was not UTF-8: {error}"))?;
    let response: RpcResponse = serde_json::from_str(&stdout)
        .map_err(|error| format!("rpc serve child response parse failed: {error}"))?;
    response
        .validate_protocol()
        .map_err(|error| format!("rpc serve child response protocol failed: {error}"))?;
    Ok(rpc_serve_child_response_with_request_id(response, request_id))
}

fn validate_rpc_serve_bind_host(host: &str) -> Result<(), String> {
    validate_rpc_serve_bind_host_with_override(host, false)
}

fn validate_rpc_serve_bind_host_with_override(
    host: &str,
    legacy_allow_public: bool,
) -> Result<(), String> {
    validate_controlled_transport_bind_host_with_override(host, legacy_allow_public)
        .map_err(|error| format!("rpc serve bind host rejected: {error}"))
}

fn create_rpc_serve_spool_dir(base_dir: &Path, request_index: u64) -> Result<PathBuf, String> {
    let mut last_exists_error = None;
    for attempt in 0..RPC_SERVE_SPOOL_DIR_ATTEMPTS {
        let counter =
            RPC_SERVE_SPOOL_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let spool_dir = base_dir.join(format!(
            "postfiat-rpc-serve-{}-{request_index}-{counter}-{nanos}-{attempt}",
            process::id()
        ));
        match create_private_rpc_serve_spool_dir(&spool_dir) {
            Ok(()) => return Ok(spool_dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_exists_error = Some(error);
            }
            Err(error) => {
                return Err(rpc_serve_storage_error(
                    &format!("request spool dir `{}` create", spool_dir.display()),
                    error,
                ));
            }
        }
    }
    Err(last_exists_error
        .map(|error| format!("rpc serve request spool dir collision exhausted: {error}"))
        .unwrap_or_else(|| "rpc serve request spool dir collision exhausted".to_string()))
}

fn prepare_rpc_serve_spool_root(path: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(format!("rpc serve spool root `{}` must not be a symlink", path.display()));
    }
    if !path.exists() {
        std::fs::create_dir_all(path).map_err(|error| {
            rpc_serve_storage_error(
                &format!("spool root `{}` create", path.display()),
                error,
            )
        })?;
    }
    if !path.is_dir() {
        return Err(format!("rpc serve spool root `{}` is not a directory", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)
            .map_err(|error| format!("rpc serve spool root metadata failed: {error}"))?
            .permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(path, permissions)
            .map_err(|error| rpc_serve_storage_error("spool root permissions", error))?;
    }
    Ok(())
}

fn probe_rpc_serve_spool_root(path: &Path) -> Result<(), String> {
    let probe_dir = create_rpc_serve_spool_dir(path, 0)?;
    let probe_file = probe_dir.join("storage-probe");
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&probe_file)
            .map_err(|error| rpc_serve_storage_error("spool probe write", error))?;
        file.write_all(b"postfiat-rpc-spool-probe\n")
            .and_then(|_| file.sync_all())
            .map_err(|error| rpc_serve_storage_error("spool probe sync", error))
    })();
    let cleanup = std::fs::remove_dir_all(&probe_dir)
        .map_err(|error| rpc_serve_storage_error("spool probe cleanup", error));
    result.and(cleanup)
}

fn rpc_serve_storage_error(operation: &str, error: std::io::Error) -> String {
    let class = match error.raw_os_error() {
        Some(28) => "capacity_or_inode_exhausted",
        Some(30) => "read_only_filesystem",
        Some(5) => "io_failure",
        Some(13) => "permission_denied",
        _ => "storage_error",
    };
    format!("rpc serve storage failure [{class}] during {operation}: {error}")
}

fn write_rpc_serve_readiness(
    ready_file: &Path,
    readiness: &RpcServeReadinessReport,
) -> Result<(), String> {
    write_transport_ready_file(ready_file, readiness, "rpc serve")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(ready_file)
            .map_err(|error| format!("rpc serve ready file metadata failed: {error}"))?
            .permissions();
        permissions.set_mode(0o600);
        std::fs::set_permissions(ready_file, permissions)
            .map_err(|error| format!("rpc serve ready file permissions failed: {error}"))?;
    }
    Ok(())
}

#[cfg(unix)]
fn create_private_rpc_serve_spool_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    std::fs::DirBuilder::new().mode(0o700).create(path)?;
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(path, permissions)?;
    Ok(())
}

#[cfg(not(unix))]
fn create_private_rpc_serve_spool_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir(path)
}

fn run_rpc_child_command(
    exe: PathBuf,
    data_dir: &Path,
    request_file: &Path,
    timeout: Duration,
) -> Result<Output, String> {
    let child_data_dir = std::fs::canonicalize(data_dir).map_err(|error| {
        format!(
            "rpc serve child data dir canonicalization failed for `{}`: {error}",
            data_dir.display()
        )
    })?;
    // The child changes its working directory before reading the request
    // file, so a relative spool path must be resolved against the parent's
    // working directory here, not left for the child to misresolve.
    let child_request_file = rpc_serve_absolute_path(request_file, "request file")?;
    let child = Command::new(exe)
        .env_clear()
        .current_dir(&child_data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .arg("rpc")
        .arg("--request-file")
        .arg(&child_request_file)
        .arg("--data-dir")
        .arg(&child_data_dir)
        .spawn()
        .map_err(|error| format!("rpc serve child execution failed: {error}"))?;
    wait_for_child_output_with_timeout(child, timeout)
}

fn rpc_child_isolation_report() -> RpcChildIsolationReport {
    RpcChildIsolationReport {
        process_per_request: true,
        request_file_spooled: true,
        stdin_null: true,
        stdout_stderr_piped: true,
        environment_cleared: true,
        current_dir_canonical_data_dir: true,
        timeout_enforced: true,
    }
}

fn wait_for_child_output_with_timeout(
    mut child: Child,
    timeout: Duration,
) -> Result<Output, String> {
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "rpc serve child stdout was not piped".to_string())?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| "rpc serve child stderr was not piped".to_string())?;
    let stdout_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).map(|_| bytes)
    });
    let start = Instant::now();
    let poll_interval = Duration::from_millis(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = join_rpc_child_pipe_reader(stdout_reader, "stdout")?;
                let stderr = join_rpc_child_pipe_reader(stderr_reader, "stderr")?;
                return Ok(Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let status = child.wait().map_err(|error| {
                        format!("rpc serve child timeout cleanup failed: {error}")
                    })?;
                    let _stdout = join_rpc_child_pipe_reader(stdout_reader, "stdout")?;
                    let stderr = join_rpc_child_pipe_reader(stderr_reader, "stderr")?;
                    let stderr_text = String::from_utf8_lossy(&stderr);
                    let detail = if stderr_text.trim().is_empty() {
                        String::new()
                    } else {
                        format!(": {}", stderr_text.trim())
                    };
                    let status_detail = if status.success() {
                        String::new()
                    } else {
                        format!(" with status {status}")
                    };
                    return Err(format!(
                        "rpc serve child timed out after {} ms{status_detail}{detail}",
                        timeout.as_millis()
                    ));
                }
                let remaining = timeout.saturating_sub(start.elapsed());
                std::thread::sleep(std::cmp::min(poll_interval, remaining));
            }
            Err(error) => return Err(format!("rpc serve child wait failed: {error}")),
        }
    }
}

fn join_rpc_child_pipe_reader(
    handle: std::thread::JoinHandle<std::io::Result<Vec<u8>>>,
    stream_name: &str,
) -> Result<Vec<u8>, String> {
    handle
        .join()
        .map_err(|_| format!("rpc serve child {stream_name} reader panicked"))?
        .map_err(|error| format!("rpc serve child {stream_name} read failed: {error}"))
}

fn resolve_rpc_child_exe() -> Result<PathBuf, String> {
    let current_exe =
        env::current_exe().map_err(|error| format!("rpc serve exe lookup failed: {error}"))?;
    let arg0 = env::args_os().next().map(PathBuf::from);
    let cwd =
        env::current_dir().map_err(|error| format!("rpc serve cwd lookup failed: {error}"))?;
    Ok(resolve_rpc_child_exe_from(current_exe, arg0, &cwd))
}

fn resolve_rpc_child_exe_from(current_exe: PathBuf, arg0: Option<PathBuf>, cwd: &Path) -> PathBuf {
    if current_exe.is_file() {
        return current_exe;
    }
    let Some(arg0) = arg0 else {
        return current_exe;
    };
    if arg0.is_absolute() {
        return arg0;
    }
    let cwd_candidate = cwd.join(&arg0);
    if cwd_candidate.is_file() || arg0.components().count() > 1 {
        return cwd_candidate;
    }
    arg0
}

#[cfg(test)]
fn rpc_serve_method_allowed(
    method: &str,
    allow_mempool_submit: bool,
    allow_mempool_submit_finality: bool,
    allow_orchard_batch_create: bool,
) -> bool {
    rpc_serve_method_allowed_with_owned_lane(
        method,
        allow_mempool_submit,
        allow_mempool_submit_finality,
        allow_orchard_batch_create,
        true,
    )
}

/// Why an `owned_objects` page carries no `inventory_revision`.
pub(crate) const OWNED_OBJECTS_REVISION_LEGACY_APPLIES: &str = "legacy_owned_applies_enabled";

/// Whether this server's method gate admits a legacy (non-v3) certified
/// owned apply or unwrap. Those change objects without a FastPay fence, so
/// the inventory revision would not move.
fn rpc_serve_owned_lane_admits_legacy_applies(
    allow_mempool_submit: bool,
    allow_mempool_submit_finality: bool,
    allow_orchard_batch_create: bool,
    owned_lane_enabled: bool,
) -> bool {
    ["owned_apply", "owned_unwrap_apply"].into_iter().any(|method| {
        rpc_serve_method_allowed_with_owned_lane(
            method,
            allow_mempool_submit,
            allow_mempool_submit_finality,
            allow_orchard_batch_create,
            owned_lane_enabled,
        )
    })
}

/// Keeps a requested `inventory_revision` only where every admitted object
/// mutation advances it; otherwise replaces it with the reason. A page read
/// without `include_inventory_revision` has neither and stays as it is.
fn gate_owned_objects_inventory_revision(
    result: &mut serde_json::Value,
    legacy_applies_admitted: bool,
) {
    if !legacy_applies_admitted {
        return;
    }
    if let Some(result) = result.as_object_mut() {
        if result.remove("inventory_revision").is_none() {
            return;
        }
        result.insert(
            "inventory_revision_unavailable".to_string(),
            serde_json::json!(OWNED_OBJECTS_REVISION_LEGACY_APPLIES),
        );
    }
}

fn rpc_serve_method_allowed_with_owned_lane(
    method: &str,
    allow_mempool_submit: bool,
    allow_mempool_submit_finality: bool,
    allow_orchard_batch_create: bool,
    owned_lane_enabled: bool,
) -> bool {
    matches!(
        method,
        "status"
            | "server_info"
            | "metrics"
            | "ledger"
            | "account"
            | "account_tx"
            | "account_tx_index_status"
            | "block_vote_records"
            | "block_attendance"
            | "fee"
            | "transfer_fee_quote"
            | "atomic_swap_fee_quote"
            | "asset_fee_quote"
            | "escrow_fee_quote"
            | "nft_fee_quote"
            | "offer_fee_quote"
            | "atomic_settlement_template"
            | "offer_info"
            | "account_offers"
            | "book_offers"
            | "asset_info"
            | "yolo_target_receipt"
            | "nav_reserve_proof_status"
            | "external_lane_info"
            | "fx_fix_list"
            | "fx_fix_info"
            | "fx_fix_reservation_info"
            | "asset_orchard_action_status"
            | "asset_orchard_pricing_claim"
            | "asset_orchard_private_egress_binding"
            | "private_pool_snapshot"
            | "private_pool_page"
            | "private_account_lines"
            | "private_pool_receipts"
            | "private_pool_market"
            | "private_readiness"
            | "fx_fix_quote"
            | "account_lines"
            | "account_assets"
            | "owned_objects"
            | "issuer_assets"
            | "market_ops_status"
            | "vault_bridge_status"
            | "pfusdc_ingress_preflight"
            | "vault_bridge_route"
            | "navcoin_bridge_routes"
            | "navcoin_bridge_packet"
            | "navcoin_bridge_claims"
            | "pftl_uniswap_receipt"
            | "navcoin_bridge_supply_status"
            | "navcoin_bridge_receipt_replay"
            | "escrow_info"
            | "account_escrows"
            | "nft_info"
            | "account_nfts"
            | "issuer_nfts"
            | "fastpay_fee_quote"
            | "account_bridge_holds"
            | "asset_bridge_holds"
            | "receipts"
            | "tx"
            | "blocks"
            | "pfusdc_egress_witness"
            | "validators"
            | "manifests"
            | "batch_archive"
            | "archive_window"
            | "verify_blocks"
            | "verify_state"
            | "verify_bridge"
            | "verify_mempool"
            | "verify_shielded"
            | "orchard_pool_report"
            | "mempool_status"
            | "shield_scan"
            | "shield_disclose"
            | "shield_turnstile"
            | "bridge_status"
            | "fastswap_capabilities"
            | "fastswap_preview"
            | "fastswap_prepare"
            | "fastswap_commit"
            | "fastswap_apply"
            | "fastswap_catch_up"
            | "fastswap_status"
            | "fastswap_effects"
            | "fastswap_votes"
            | "fastswap_new_round_vote"
            | "fastswap_propose_round"
            | "fastswap_precommit"
            | "fastswap_commit_round"
            | "fastswap_cancel_apply"
            | "fastlane_exit"
            | "fastswap_checkpoint_status"
            | "fastswap_objects"
            | "fastswap_policy"
            | "fastlane_asset_control_prepare"
            | "fastlane_asset_control_preview"
            | "fastlane_asset_control_apply"
            | "fastlane_asset_control_catch_up"
            | "owned_recovery_capabilities"
            | "owned_certificate"
            | "owned_recovery_status"
            | "owned_fence_status"
            | "fastpay_recovery_committee"
    ) || (allow_mempool_submit
        && is_mempool_submit_signed_method(method)
        && !is_mempool_submit_signed_transfer_finality_method(method))
        || (allow_mempool_submit_finality
            && is_mempool_submit_signed_transfer_finality_method(method))
        || (allow_orchard_batch_create && is_orchard_batch_create_method(method))
        || (owned_lane_enabled && is_owned_lane_write_method(method))
}

fn is_owned_lane_write_method(method: &str) -> bool {
    matches!(
        method,
        "owned_sign"
            | "owned_apply"
            | "owned_unwrap_sign"
            | "owned_unwrap_apply"
            | "owned_sign_v3"
            | "owned_apply_v3"
            | "owned_unwrap_sign_v3"
            | "owned_unwrap_apply_v3"
            | "owned_cancel_attest_v3"
    )
}

#[cfg(test)]
mod proxy_parent_pin_gate_tests {
    use super::*;
    use serde_json::json;

    fn params_of(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().expect("params object").clone()
    }

    /// Any of the three pin keys routes the request through the parent wait,
    /// a present-but-null pin included (the wait treats it as no
    /// requirement); the timeout alone, or no pins, does not.
    #[test]
    fn any_pin_key_routes_through_the_parent_wait() {
        for key in [
            "proxy_required_current_height",
            "proxy_required_state_root",
            "proxy_required_parent_hash",
        ] {
            assert!(
                rpc_serve_params_carry_proxy_parent_pins(&params_of(json!({ key: "x" }))),
                "{key} must route through the parent wait"
            );
        }
        assert!(rpc_serve_params_carry_proxy_parent_pins(&params_of(json!({
            "proxy_required_state_root": null,
        }))));
        assert!(!rpc_serve_params_carry_proxy_parent_pins(&params_of(json!({}))));
        assert!(!rpc_serve_params_carry_proxy_parent_pins(&params_of(json!({
            "proxy_readiness_timeout_ms": 5,
        }))));
    }
}

#[cfg(test)]
mod proxy_parent_pin_arm_tests {
    use super::*;
    use serde_json::json;

    fn params_of(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().expect("params object").clone()
    }

    /// A root or parent-hash pin sent without `proxy_required_current_height`
    /// must be rejected before the readiness loop reads local status instead
    /// of being ignored; null pins and a pin-free request still mean "no
    /// requirement" and return without waiting. The pinned control reaches
    /// the loop and fails there on the missing ledger. On the previous code
    /// the root-only and hash-only requests returned `Ok(0.0)` like the
    /// pin-free request: the pins were silently dropped.
    #[test]
    fn pins_without_height_are_rejected_before_the_readiness_loop() {
        let mut context = super::child_dispatch_limit_tests::child_dispatch_test_context(1, 1);
        let data_dir = std::env::temp_dir().join(format!(
            "postfiat-proxy-parent-pin-arm-test-{}-{}",
            process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        context.data_dir = data_dir.clone();
        context.finality_timeout_ms = 1;

        let root_only = params_of(json!({ "proxy_required_state_root": "22".repeat(48) }));
        let (code, message) = wait_for_rpc_finality_required_parent(&context, &root_only)
            .expect_err("root pin without height is an error");
        assert_eq!(code, "rpc_protocol_error");
        assert_eq!(
            message,
            "proxy_required_state_root requires proxy_required_current_height"
        );
        assert!(!data_dir.exists(), "rejected request must not touch the data directory");

        let hash_only = params_of(json!({
            "proxy_required_parent_hash": "11".repeat(48),
            "proxy_readiness_timeout_ms": 5,
        }));
        let (code, message) = wait_for_rpc_finality_required_parent(&context, &hash_only)
            .expect_err("parent-hash pin without height is an error");
        assert_eq!(code, "rpc_protocol_error");
        assert_eq!(
            message,
            "proxy_required_parent_hash requires proxy_required_current_height"
        );
        assert!(!data_dir.exists(), "rejected request must not touch the data directory");

        let null_pins = params_of(json!({
            "proxy_required_state_root": null,
            "proxy_required_parent_hash": null,
        }));
        assert_eq!(
            wait_for_rpc_finality_required_parent(&context, &null_pins)
                .expect("null pins are no requirement"),
            0.0
        );
        let unpinned = params_of(json!({ "proxy_readiness_timeout_ms": 5 }));
        assert_eq!(
            wait_for_rpc_finality_required_parent(&context, &unpinned)
                .expect("pin-free request does not wait"),
            0.0
        );
        assert!(!data_dir.exists(), "unpinned requests must not touch the data directory");

        let pinned = params_of(json!({
            "proxy_required_current_height": 5,
            "proxy_required_state_root": "22".repeat(48),
        }));
        let (code, _) = wait_for_rpc_finality_required_parent(&context, &pinned)
            .expect_err("pinned control reaches the readiness loop and fails on the missing ledger");
        assert_eq!(code, "rpc_finality_parent_wait_failed");
        let _ = std::fs::remove_dir_all(&data_dir);
    }
}

#[cfg(test)]
mod proxy_parent_wait_param_tests {
    use super::*;
    use serde_json::json;

    fn params_of(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().expect("params object").clone()
    }

    /// An absent key and an explicit JSON null both mean "no requirement":
    /// the wallet proxy sends `route.required_state_root`, which is
    /// `status.state_root || null`, on the timeout-vote path.
    #[test]
    fn absent_and_null_mean_no_requirement() {
        let absent = params_of(json!({}));
        let null = params_of(json!({
            "proxy_required_state_root": null,
            "proxy_required_parent_hash": null,
        }));
        assert_eq!(
            rpc_finality_required_str_param(&absent, "proxy_required_state_root")
                .expect("absent root"),
            None
        );
        assert_eq!(
            rpc_finality_required_str_param(&null, "proxy_required_state_root")
                .expect("null root"),
            None
        );
        assert_eq!(
            rpc_finality_required_str_param(&null, "proxy_required_parent_hash")
                .expect("null hash"),
            None
        );
    }

    #[test]
    fn strings_are_kept() {
        let params = params_of(json!({
            "proxy_required_state_root": "22".repeat(48),
            "proxy_required_parent_hash": "11".repeat(48),
        }));
        assert_eq!(
            rpc_finality_required_str_param(&params, "proxy_required_state_root")
                .expect("string root"),
            Some("22".repeat(48))
        );
        assert_eq!(
            rpc_finality_required_str_param(&params, "proxy_required_parent_hash")
                .expect("string hash"),
            Some("11".repeat(48))
        );
    }

    #[test]
    fn wrong_typed_values_are_rejected() {
        for (key, value) in [
            ("proxy_required_state_root", json!(7)),
            ("proxy_required_state_root", json!(["aa"])),
            ("proxy_required_parent_hash", json!({ "hash": "bb" })),
            ("proxy_required_parent_hash", json!(true)),
        ] {
            let params = params_of(json!({ key: value }));
            let (code, message) = rpc_finality_required_str_param(&params, key)
                .expect_err("wrong-typed requirement is an error");
            assert_eq!(code, "rpc_protocol_error");
            assert_eq!(message, format!("{key} must be a string"));
        }
    }
}

#[cfg(test)]
mod proxy_parent_wait_arm_tests {
    use super::*;
    use serde_json::json;

    fn params_of(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().expect("params object").clone()
    }

    /// Arm-level check through `wait_for_rpc_finality_required_parent` with a
    /// data directory that holds no ledger. A wrong-typed root or parent-hash
    /// requirement must be rejected as a protocol error before the readiness
    /// loop reads local status; the null/well-typed control reaches the loop
    /// and fails there on the missing ledger. On the previous code the
    /// wrong-typed requests behaved exactly like the control (the requirement
    /// was silently dropped).
    #[test]
    fn wrong_typed_requirement_is_rejected_before_the_readiness_loop() {
        let mut context = super::child_dispatch_limit_tests::child_dispatch_test_context(1, 1);
        let data_dir = std::env::temp_dir().join(format!(
            "postfiat-proxy-parent-wait-arm-test-{}-{}",
            process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        context.data_dir = data_dir.clone();
        context.finality_timeout_ms = 1;

        let wrong_root = params_of(json!({
            "proxy_required_current_height": 5,
            "proxy_required_state_root": 7,
        }));
        let (code, message) = wait_for_rpc_finality_required_parent(&context, &wrong_root)
            .expect_err("wrong-typed root requirement is an error");
        assert_eq!(code, "rpc_protocol_error");
        assert_eq!(message, "proxy_required_state_root must be a string");
        assert!(!data_dir.exists(), "rejected request must not touch the data directory");

        let wrong_hash = params_of(json!({
            "proxy_required_current_height": 5,
            "proxy_required_state_root": "aa",
            "proxy_required_parent_hash": ["bb"],
        }));
        let (code, message) = wait_for_rpc_finality_required_parent(&context, &wrong_hash)
            .expect_err("wrong-typed parent-hash requirement is an error");
        assert_eq!(code, "rpc_protocol_error");
        assert_eq!(message, "proxy_required_parent_hash must be a string");
        assert!(!data_dir.exists(), "rejected request must not touch the data directory");

        let control = params_of(json!({
            "proxy_required_current_height": 5,
            "proxy_required_state_root": null,
            "proxy_required_parent_hash": "bb",
        }));
        let (code, _) = wait_for_rpc_finality_required_parent(&context, &control)
            .expect_err("control reaches the readiness loop and fails on the missing ledger");
        assert_eq!(code, "rpc_finality_parent_wait_failed");
        let _ = std::fs::remove_dir_all(&data_dir);
    }
}

#[cfg(test)]
mod remote_method_policy_tests {
    use super::{rpc_serve_method_allowed, rpc_serve_method_allowed_with_owned_lane};

    #[test]
    fn unsigned_owned_lane_mutations_are_never_remote_methods() {
        for method in ["wrap_owned", "unwrap_owned"] {
            assert!(!rpc_serve_method_allowed(method, false, false, false));
            assert!(!rpc_serve_method_allowed(method, true, true, true));
        }
        assert!(rpc_serve_method_allowed(
            "mempool_submit_fastlane_primary",
            true,
            false,
            false
        ));
    }

    #[test]
    fn owned_lane_is_enabled_by_default_and_has_an_emergency_disable_boundary() {
        for method in [
            "owned_sign",
            "owned_apply",
            "owned_unwrap_sign",
            "owned_unwrap_apply",
            "owned_sign_v3",
            "owned_apply_v3",
            "owned_unwrap_sign_v3",
            "owned_unwrap_apply_v3",
            "owned_cancel_attest_v3",
        ] {
            assert!(rpc_serve_method_allowed(method, false, false, false));
            assert!(!rpc_serve_method_allowed_with_owned_lane(
                method, false, false, false, false
            ));
        }
        for method in [
            "owned_recovery_capabilities",
            "owned_certificate",
            "owned_recovery_status",
            "owned_fence_status",
            "fastpay_recovery_committee",
        ] {
            assert!(rpc_serve_method_allowed_with_owned_lane(
                method, false, false, false, false
            ));
        }
    }

    #[test]
    fn fx_fix_discovery_and_quote_are_public_read_methods() {
        for method in [
            "external_lane_info",
            "fx_fix_list",
            "fx_fix_info",
            "fx_fix_reservation_info",
            "fx_fix_quote",
            "asset_orchard_action_status",
            "asset_orchard_pricing_claim",
            "asset_orchard_private_egress_binding",
            "private_pool_snapshot",
            "private_pool_page",
            "private_account_lines",
            "private_pool_receipts",
            "private_pool_market",
            "private_readiness",
        ] {
            assert!(rpc_serve_method_allowed(method, false, false, false));
        }
    }

    #[test]
    fn pfusdc_terminal_claim_preflight_is_a_public_read_method() {
        assert!(rpc_serve_method_allowed(
            "pfusdc_ingress_preflight",
            false,
            false,
            false
        ));
    }
}

#[derive(Debug, Clone)]
struct RpcCatchUpOptions {
    data_dir: PathBuf,
    source_host: String,
    source_rpc_port: u16,
    work_dir: PathBuf,
    max_blocks: usize,
    timeout_ms: u64,
    /// A peer validator reached over the validator link instead of an RPC
    /// port (validator pull catch-up, `validator_catch_up.rs`). The reads and
    /// every check on them are the same.
    transport_source: Option<TransportCatchUpSource>,
}

#[derive(Debug, Clone)]
enum RpcCatchUpAuditMode {
    Full,
    /// A follower that runs every few seconds. Each block is applied only
    /// with its certificate, and the local tip and state root must equal the
    /// block's after every apply. The full re-verification of the whole state
    /// is not repeated on every run; `rpc-catch-up` without `--follow` runs it.
    Follow,
    CertifiedDelta {
        expected_height: u64,
        expected_block_hash: String,
        expected_state_root: String,
    },
}

#[derive(Debug, Clone)]
struct ArchiveWindowBackfillOptions {
    data_dir: PathBuf,
    source_host: String,
    source_rpc_port: u16,
    work_dir: PathBuf,
    from_height: u64,
    to_height: u64,
    archive_uri: Option<String>,
    timeout_ms: u64,
    overwrite: bool,
}

/// A fetched block whose parent link, archive coordinates and payload hash
/// are checked. Its certificate is checked just before it is applied, against
/// the registry in force at its height.
struct RpcCatchUpPreparedBlock {
    block: BlockRecord,
    block_file: PathBuf,
    batch_file: PathBuf,
    certificate_file: PathBuf,
}

fn archive_window_backfill(
    options: ArchiveWindowBackfillOptions,
) -> Result<serde_json::Value, String> {
    std::fs::create_dir_all(&options.work_dir)
        .map_err(|error| format!("archive window backfill work dir create failed: {error}"))?;
    let local_before = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("archive window backfill local status failed: {error}"))?;
    let rpc_options = RpcCatchUpOptions {
        data_dir: options.data_dir.clone(),
        source_host: options.source_host.clone(),
        source_rpc_port: options.source_rpc_port,
        work_dir: options.work_dir.clone(),
        max_blocks: DEFAULT_RPC_CATCH_UP_MAX_BLOCKS,
        timeout_ms: options.timeout_ms,
        transport_source: None,
    };
    let source_status: StatusReport = rpc_catch_up_call(
        &rpc_options,
        "status",
        serde_json::json!({}),
        "archive-window-backfill-source-status",
        None,
    )?;
    let profile = has_validator_profile(&options.data_dir);
    validate_rpc_catch_up_domain(&local_before, &source_status, profile)?;

    let mut params = serde_json::json!({
        "from_height": options.from_height,
        "to_height": options.to_height,
    });
    if let Some(archive_uri) = options.archive_uri.as_ref() {
        params["archive_uri"] = serde_json::Value::String(archive_uri.clone());
    }
    let bundle: HistoryArchiveWindowBundle = rpc_catch_up_call(
        &rpc_options,
        "archive_window",
        params,
        "archive-window-backfill-window",
        None,
    )?;
    if bundle.schema != "postfiat-history-archive-window-v1" {
        return Err(format!(
            "archive window backfill source returned unsupported bundle schema `{}`",
            bundle.schema
        ));
    }
    if bundle.proof.from_height != options.from_height
        || bundle.proof.to_height != options.to_height
    {
        return Err(format!(
            "archive window backfill source returned range {}-{} instead of {}-{}",
            bundle.proof.from_height,
            bundle.proof.to_height,
            options.from_height,
            options.to_height
        ));
    }

    let bundle_file = options.work_dir.join(format!(
        "archive-window-{}-{}.json",
        options.from_height, options.to_height
    ));
    if bundle_file.exists() && !options.overwrite {
        return Err(format!(
            "archive window backfill bundle file `{}` already exists; use --overwrite",
            bundle_file.display()
        ));
    }
    let bundle_json = serde_json::to_string_pretty(&bundle)
        .map_err(|error| format!("archive window backfill bundle serialization failed: {error}"))?;
    std::fs::write(&bundle_file, bundle_json.as_bytes())
        .map_err(|error| format!("archive window backfill bundle write failed: {error}"))?;

    let import_report = import_history_archive_window(HistoryArchiveWindowImportOptions {
        data_dir: options.data_dir.clone(),
        bundle_file: bundle_file.clone(),
        overwrite: options.overwrite,
    })
    .map_err(|error| format!("archive window backfill import failed: {error}"))?;
    let local_after = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("archive window backfill post-import status failed: {error}"))?;
    let history_after = history_status(HistoryOptions::with_defaults(options.data_dir))
        .map_err(|error| format!("archive window backfill history status failed: {error}"))?;
    let backfill_status = if import_report.imported {
        "backfilled"
    } else {
        "already_available"
    };
    let archive_file = import_report.archive_file.clone();
    let archived_window_count = import_report.archived_window_count;
    let imported = import_report.imported;
    let bundle_hash = bundle.bundle_hash.clone();

    Ok(serde_json::json!({
        "schema": "postfiat-archive-window-backfill-v1",
        "status": backfill_status,
        "source_node": source_status.node_id,
        "local_node": local_before.node_id,
        "chain_id": local_before.chain_id,
        "genesis_hash": local_before.genesis_hash,
        "protocol_version": local_before.protocol_version,
        "from_height": options.from_height,
        "to_height": options.to_height,
        "local_height_before": local_before.block_height,
        "source_height": source_status.block_height,
        "source_block_tip": source_status.block_tip_hash,
        "source_state_root": source_status.state_root,
        "bundle_file": bundle_file.display().to_string(),
        "bundle_hash": bundle_hash,
        "imported": imported,
        "archive_file": archive_file,
        "archived_window_count": archived_window_count,
        "import": import_report,
        "local_height_after": local_after.block_height,
        "local_block_tip_after": local_after.block_tip_hash,
        "local_state_root_after": local_after.state_root,
        "local_history_after": history_after
    }))
}

fn rpc_catch_up_follow(options: RpcCatchUpOptions) -> Result<serde_json::Value, String> {
    rpc_catch_up_with_audit(options, RpcCatchUpAuditMode::Follow)
}

fn rpc_catch_up(options: RpcCatchUpOptions) -> Result<serde_json::Value, String> {
    rpc_catch_up_with_audit(options, RpcCatchUpAuditMode::Full)
}

fn rpc_catch_up_certified_delta(
    options: RpcCatchUpOptions,
    expected_height: u64,
    expected_block_hash: String,
    expected_state_root: String,
) -> Result<serde_json::Value, String> {
    rpc_catch_up_with_audit(
        options,
        RpcCatchUpAuditMode::CertifiedDelta {
            expected_height,
            expected_block_hash,
            expected_state_root,
        },
    )
}

fn rpc_catch_up_with_audit(
    options: RpcCatchUpOptions,
    audit_mode: RpcCatchUpAuditMode,
) -> Result<serde_json::Value, String> {
    if options.max_blocks == 0 || options.max_blocks > DEFAULT_RPC_CATCH_UP_MAX_BLOCKS {
        return Err(format!(
            "rpc catch-up --max-blocks must be between 1 and {DEFAULT_RPC_CATCH_UP_MAX_BLOCKS}"
        ));
    }
    rpc_catch_up_validate_work_dir(&options.work_dir)?;
    let snapshot = || {
        status(NodeOptions {
            data_dir: options.data_dir.clone(),
        })
        .map_err(|error| {
            if let Some(source) = options.transport_source.as_deref() {
                source.local_error(&error);
            }
            format!("rpc catch-up local status failed: {error}")
        })
    };
    let mut local_before = snapshot()?;
    let source_status: StatusReport = rpc_catch_up_call(
        &options,
        "status",
        serde_json::json!({}),
        "rpc-catch-up-source-status",
        None,
    )?;
    let profile = has_validator_profile(&options.data_dir);
    let transport = options.transport_source.as_deref();
    // A normal delivery can overtake the signed status call. Rebase only
    // the validator pull. A command-line audit keeps its original snapshot.
    loop {
        if let Some(source) = transport {
            let tip = validator_catch_up::local_tip(&options.data_dir)
                .map_err(|e| source.local_error(e))?;
            if source.finished(tip) {
                return Ok(serde_json::json!({"applied_count":0,"more_available":false}));
            }
            if tip != local_before.block_height {
                local_before = snapshot()?;
            }
        }
        match rpc_catch_up_from_status(
            &options,
            &audit_mode,
            &local_before,
            &source_status,
            profile,
        ) {
            // A window or archive became obsolete before send. Keep the peer
            // tip and request only the remaining suffix, if any.
            Err(_) if transport.is_some_and(|s| s.take_superseded()) => continue,
            result => return result,
        }
    }
}

fn rpc_catch_up_from_status(
    options: &RpcCatchUpOptions,
    audit_mode: &RpcCatchUpAuditMode,
    local_before: &StatusReport,
    source_status: &StatusReport,
    profile: bool,
) -> Result<serde_json::Value, String> {
    let transport = options.transport_source.as_deref();
    validate_rpc_catch_up_domain(local_before, source_status, profile)?;

    let local_height = local_before.block_height;
    let source_height = source_status.block_height;
    if source_height <= local_height {
        if matches!(audit_mode, RpcCatchUpAuditMode::CertifiedDelta { .. }) {
            return Err(format!(
                "rpc catch-up certified delta requires a new block: local height {local_height}, source height {source_height}"
            ));
        }
        // Nothing to apply is not the same as being on the source's chain:
        // the source's tip must be a block this node has.
        let data_dir = options.data_dir.clone();
        let no_work_status =
            rpc_catch_up_source_not_ahead(local_before, source_status, |height| {
                let window = blocks(BlockQueryOptions {
                    data_dir: data_dir.clone(),
                    from_height: Some(height),
                    limit: Some(1),
                })
                .map_err(|error| {
                    format!("rpc catch-up local block {height} read failed: {error}")
                })?;
                Ok(window
                    .into_iter()
                    .find(|block| block.header.height == height)
                    .map(|block| block.header.block_hash))
            })?;
        let follow = matches!(audit_mode, RpcCatchUpAuditMode::Follow);
        let verification = if follow {
            serde_json::json!({
                "schema": "postfiat-rpc-catch-up-deferred-audit-v1",
                "status": "deferred",
                "terminal_full_audit_required": true,
                "certified_continuity_verified": true,
                "source_tip_matches_local_chain": true,
            })
        } else {
            rpc_catch_up_verify_completed_state(&options.data_dir)?
        };
        return Ok(serde_json::json!({
            "schema": "postfiat-rpc-catch-up-v1",
            "status": no_work_status,
            "source_node": source_status.node_id,
            "local_node": local_before.node_id,
            "local_height_before": local_height,
            "source_height": source_height,
            "applied_count": 0,
            "applied": [],
            "local_height_after": local_height,
            "local_block_tip_after": local_before.block_tip_hash,
            "local_state_root_after": local_before.state_root,
            "audit_mode": if follow { "follow" } else { "full" },
            "full_verification_count": usize::from(!follow),
            "verification": verification,
        }));
    }

    let max_catch_up_height = local_height
        .checked_add(options.max_blocks as u64)
        .ok_or_else(|| "rpc catch-up max height overflow".to_string())?;
    let catch_up_to = match audit_mode {
        RpcCatchUpAuditMode::Full | RpcCatchUpAuditMode::Follow => {
            let end = source_height.min(max_catch_up_height);
            transport.map_or(end, |s| s.window_end(end))
        }
        RpcCatchUpAuditMode::CertifiedDelta {
            expected_height, ..
        } => {
            if *expected_height <= local_height {
                return Err(format!(
                    "rpc catch-up certified delta expected height {expected_height} must be above local height {local_height}"
                ));
            }
            if *expected_height > source_height {
                return Err(format!(
                    "rpc catch-up certified delta expected height {expected_height} exceeds source height {source_height}"
                ));
            }
            if *expected_height > max_catch_up_height {
                return Err(format!(
                    "rpc catch-up certified delta expected height {expected_height} exceeds bounded catch-up height {max_catch_up_height}"
                ));
            }
            *expected_height
        }
    };
    let prepared =
        rpc_catch_up_preflight_blocks(options, local_before, source_status, catch_up_to)?;
    let preflight_file = options.work_dir.join("rpc-catch-up-preflight.json");
    let preflight_report = serde_json::json!({
        "schema": "postfiat-rpc-catch-up-preflight-v1",
        "status": "ready",
        "source_node": source_status.node_id,
        "local_node": local_before.node_id,
        "local_height_before": local_height,
        "source_height": source_height,
        "catch_up_to": catch_up_to,
        "prepared_count": prepared.len(),
        "work_dir": options.work_dir.display().to_string(),
        "prepared": prepared.iter().map(|prepared| {
            serde_json::json!({
                "height": prepared.block.header.height,
                "batch_kind": prepared.block.header.batch_kind,
                "batch_id": prepared.block.header.batch_id,
                "block_hash": prepared.block.header.block_hash,
                "state_root": prepared.block.header.state_root,
                "certificate_id": prepared.block.header.certificate_id,
                "certificate_vote_count": prepared.block.header.certificate.votes.len(),
                "certificate_quorum": prepared.block.header.certificate.quorum,
                "block_file": prepared.block_file.display().to_string(),
                "batch_file": prepared.batch_file.display().to_string(),
                "certificate_file": prepared.certificate_file.display().to_string(),
            })
        }).collect::<Vec<_>>(),
    });
    write_json_file(&preflight_file, &preflight_report)
        .map_err(|error| format!("rpc catch-up preflight report write failed: {error}"))?;

    let mut expected_parent = local_before.block_tip_hash.clone();
    let mut applied = Vec::with_capacity(prepared.len());
    for prepared_block in prepared {
        #[cfg(test)]
        catch_up_step(&options.data_dir, "before_apply");
        // Reuse the transactional handle for this block's local work only.
        // Both tip reads still see fresh metadata. No lease spans a peer read.
        let _block_lease = transport
            .map(|source| {
                postfiat_storage::NodeStore::new(&options.data_dir)
                    .transactional_store_lease()
                    .map_err(|e| source.local_error(e))
            })
            .transpose()?;
        let block = prepared_block.block;
        let delivered = || -> Result<bool, String> {
            let Some(source) = transport else {
                return Ok(false);
            };
            let tip = postfiat_storage::NodeStore::new(&options.data_dir)
                .read_chain_tip()
                .map_err(|e| source.local_error(e))?;
            Ok(source.finished(tip.height) || tip.height >= block.header.height)
        };
        if delivered()? {
            expected_parent = block.header.block_hash;
            continue;
        }
        if block.header.parent_hash != expected_parent {
            return Err(format!(
                "rpc catch-up block {} parent hash mismatch",
                block.header.height
            ));
        }
        // Checked now, not in the preflight: the blocks applied so far may
        // have changed the validator registry (a key rotation, a removal, an
        // admission), and this block's certificate must match the registry
        // in force at its height.
        let certificate = postfiat_node::reconstruct_block_certificate_from_archive(
            BlockCertificateFromArchiveOptions {
                data_dir: options.data_dir.clone(),
                block_file: prepared_block.block_file.clone(),
                batch_file: prepared_block.batch_file.clone(),
                certificate_file: prepared_block.certificate_file.clone(),
            },
        )
        .map_err(|error| {
            format!(
                "rpc catch-up certificate reconstruction failed for block {}: {error}",
                block.header.height
            )
        });
        if delivered()? {
            expected_parent = block.header.block_hash;
            continue;
        }
        let certificate = certificate?;
        let receipts = apply_transport_batch(
            &options.data_dir,
            &block.header.batch_kind,
            prepared_block.batch_file,
            Some(prepared_block.certificate_file),
            Some(prepared_block.block_file),
        );
        let receipts = match receipts {
            Err(_) if delivered()? => {
                expected_parent = block.header.block_hash;
                continue;
            }
            other => other?,
        };
        #[cfg(test)]
        catch_up_step(&options.data_dir, "applied");
        let status_after = status(NodeOptions {
            data_dir: options.data_dir.clone(),
        })
        .map_err(|error| format!("rpc catch-up post-apply status failed: {error}"))?;
        // A push can commit the successor after our apply. Verify our
        // block against its own durable record in that case.
        let (hash, root) = if let Some(source) = transport.filter(|_| status_after.block_height > block.header.height) {
            let record = postfiat_storage::NodeStore::new(&options.data_dir)
                .read_blocks_window(Some(block.header.height), 1)
                .map_err(|e| source.local_error(e))?
                .into_iter()
                .find(|r| r.header.height == block.header.height)
                .ok_or_else(|| format!("rpc catch-up missing applied block {}", block.header.height))?;
            (record.header.block_hash, record.header.state_root)
        } else if status_after.block_height == block.header.height {
            (status_after.block_tip_hash, status_after.state_root)
        } else {
            return Err(format!(
                "rpc catch-up local height {} does not match applied block {}",
                status_after.block_height, block.header.height
            ));
        };
        if hash != block.header.block_hash {
            return Err(format!(
                "rpc catch-up local tip does not match block {} hash",
                block.header.height
            ));
        }
        if root != block.header.state_root {
            return Err(format!(
                "rpc catch-up local state root does not match block {}",
                block.header.height
            ));
        }
        let accepted_receipts = receipts.iter().filter(|receipt| receipt.accepted).count();
        let rejected_receipts = receipts.len().saturating_sub(accepted_receipts);
        applied.push(serde_json::json!({
            "height": block.header.height,
            "batch_kind": block.header.batch_kind,
            "batch_id": block.header.batch_id,
            "block_hash": block.header.block_hash,
            "state_root": block.header.state_root,
            "certificate_id": certificate.certificate_id,
            "certificate_vote_count": certificate.certificate.votes.len(),
            "certificate_quorum": certificate.certificate.quorum,
            "receipt_count": receipts.len(),
            "accepted_receipts": accepted_receipts,
            "rejected_receipts": rejected_receipts,
        }));
        expected_parent = hash;
    }

    let local_after = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("rpc catch-up final status failed: {error}"))?;
    if profile && local_after.block_height == source_height {
        validate_rpc_catch_up_domain(&local_after, source_status, profile)?;
    }
    let (audit_mode_label, full_verification_count, verification) = match audit_mode {
        RpcCatchUpAuditMode::Full => (
            "full",
            1usize,
            rpc_catch_up_verify_completed_state(&options.data_dir)?,
        ),
        RpcCatchUpAuditMode::Follow => (
            "follow",
            0usize,
            serde_json::json!({
                "schema": "postfiat-rpc-catch-up-deferred-audit-v1",
                "status": "deferred",
                "terminal_full_audit_required": true,
                "certified_continuity_verified": true,
            }),
        ),
        RpcCatchUpAuditMode::CertifiedDelta {
            expected_height,
            expected_block_hash,
            expected_state_root,
        } => {
            if local_after.block_height != *expected_height {
                return Err(format!(
                    "rpc catch-up certified delta local height {} does not match expected height {expected_height}",
                    local_after.block_height
                ));
            }
            if local_after.block_tip_hash != *expected_block_hash {
                return Err(
                    "rpc catch-up certified delta local tip does not match expected block hash"
                        .to_string(),
                );
            }
            if local_after.state_root != *expected_state_root {
                return Err(
                    "rpc catch-up certified delta local state root does not match expected state root"
                        .to_string(),
                );
            }
            (
                "certified_delta",
                0usize,
                serde_json::json!({
                    "schema": "postfiat-rpc-catch-up-deferred-audit-v1",
                    "status": "deferred",
                    "terminal_full_audit_required": true,
                    "certified_continuity_verified": true,
                    "expected_height": expected_height,
                    "expected_block_hash": expected_block_hash,
                    "expected_state_root": expected_state_root,
                }),
            )
        }
    };
    Ok(serde_json::json!({
        "schema": "postfiat-rpc-catch-up-v1",
        "status": "caught_up",
        "source_node": source_status.node_id,
        "local_node": local_before.node_id,
        "local_height_before": local_height,
        "source_height": source_height,
        "catch_up_to": catch_up_to,
        "applied_count": applied.len(),
        "applied": applied,
        "local_height_after": local_after.block_height,
        "local_block_tip_after": local_after.block_tip_hash,
        "local_state_root_after": local_after.state_root,
        "source_block_tip": source_status.block_tip_hash,
        "source_state_root": source_status.state_root,
        "preflight_file": preflight_file.display().to_string(),
        "more_available": source_height > catch_up_to,
        "audit_mode": audit_mode_label,
        "full_verification_count": full_verification_count,
        "verification": verification,
    }))
}

/// With a source at or below the local height there is nothing to apply. That
/// is only "up to date" when the source's tip is a block of the local chain:
/// at equal height the same block and state root, below it the local block at
/// the source's height. Anything else is another chain, and an error.
fn rpc_catch_up_source_not_ahead(
    local: &StatusReport,
    source: &StatusReport,
    local_block_hash_at: impl Fn(u64) -> Result<Option<String>, String>,
) -> Result<&'static str, String> {
    if source.block_height == local.block_height {
        if source.block_tip_hash != local.block_tip_hash || source.state_root != local.state_root {
            return Err(format!(
                "rpc catch-up: the source is on another chain tip at height {}: local block {} state root {}, source block {} state root {}",
                local.block_height,
                local.block_tip_hash,
                local.state_root,
                source.block_tip_hash,
                source.state_root
            ));
        }
        return Ok("up_to_date");
    }
    if source.block_height == 0 {
        return Ok("source_behind");
    }
    match local_block_hash_at(source.block_height)? {
        Some(hash) if hash == source.block_tip_hash => Ok("source_behind"),
        Some(hash) => Err(format!(
            "rpc catch-up: the source is behind and on another chain: at height {} the local block is {hash}, the source's tip is {}",
            source.block_height, source.block_tip_hash
        )),
        None => Err(format!(
            "rpc catch-up: the source is behind at height {} and the local node no longer holds that block, so the two chains cannot be compared",
            source.block_height
        )),
    }
}

fn rpc_catch_up_verify_completed_state(
    data_dir: &Path,
) -> Result<serde_json::Value, String> {
    let verification = verify_state(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| format!("rpc catch-up final state verification failed: {error}"))?;
    if !verification.verified {
        return Err("rpc catch-up final state verification did not pass".to_string());
    }
    serde_json::to_value(verification)
        .map_err(|error| format!("rpc catch-up final verification serialization failed: {error}"))
}

fn rpc_catch_up_validate_work_dir(work_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(work_dir)
        .map_err(|error| format!("rpc catch-up work dir create failed: {error}"))?;
    let probe = work_dir.join(".rpc-catch-up-preflight-write-check");
    std::fs::write(&probe, b"postfiat-rpc-catch-up-preflight\n")
        .map_err(|error| format!("rpc catch-up work dir write check failed: {error}"))?;
    std::fs::remove_file(&probe)
        .map_err(|error| format!("rpc catch-up work dir write check cleanup failed: {error}"))
}

/// Fetches the items at heights `first..=last`. The source bounds the size of
/// one reply, and blocks differ in size by orders of magnitude: on devnet-2
/// eight blocks can exceed the bound. Ask for everything that is missing, and
/// for half as many each time the source answers `rpc_response_too_large`,
/// down to one. A height the source does not return is simply absent from the
/// result; the caller names it.
fn fetch_in_shrinking_windows<T>(
    first: u64,
    last: u64,
    height_of: impl Fn(&T) -> u64,
    mut fetch: impl FnMut(u64, usize) -> Result<Vec<T>, String>,
) -> Result<std::collections::BTreeMap<u64, T>, String> {
    let mut by_height = std::collections::BTreeMap::new();
    let mut next = first;
    let mut window = usize::MAX;
    while next <= last {
        let limit = window.min(usize::try_from(last - next + 1).unwrap_or(usize::MAX));
        let items = match fetch(next, limit) {
            Ok(items) => items,
            Err(error) if limit > 1 && error.contains("rpc_response_too_large") => {
                window = limit / 2;
                continue;
            }
            Err(error) => return Err(error),
        };
        let before = next;
        for item in items {
            let height = height_of(&item);
            if height >= next && height <= last {
                next = height + 1;
                by_height.insert(height, item);
            }
        }
        if next == before {
            break;
        }
        // One large block should not slow down the small ones after it.
        window = limit.saturating_mul(2);
    }
    Ok(by_height)
}

fn rpc_catch_up_preflight_blocks(
    options: &RpcCatchUpOptions,
    local_before: &StatusReport,
    source_status: &StatusReport,
    catch_up_to: u64,
) -> Result<Vec<RpcCatchUpPreparedBlock>, String> {
    let local_height = local_before.block_height;
    let missing_count = (catch_up_to - local_height) as usize;
    let mut blocks_by_height = fetch_in_shrinking_windows(
        local_height + 1,
        catch_up_to,
        |block: &BlockRecord| block.header.height,
        |from_height, limit| {
            rpc_catch_up_call(
                options,
                "blocks",
                serde_json::json!({
                    "from_height": from_height,
                    "limit": limit,
                }),
                "rpc-catch-up-blocks",
                None,
            )
        },
    )?;

    let mut expected_parent = local_before.block_tip_hash.clone();
    let mut prepared = Vec::with_capacity(missing_count);
    for height in (local_height + 1)..=catch_up_to {
        let block = blocks_by_height.remove(&height).ok_or_else(|| {
            format!("rpc catch-up source did not return block height {height}")
        })?;
        if block.header.parent_hash != expected_parent {
            return Err(format!(
                "rpc catch-up preflight block {} parent hash mismatch",
                block.header.height
            ));
        }
        let archives: Vec<BatchArchiveEntry> = rpc_catch_up_call(
            options,
            "batch_archive",
            serde_json::json!({
                "batch_kind": block.header.batch_kind,
                "batch_id": block.header.batch_id,
                "limit": 1,
            }),
            &format!("rpc-catch-up-archive-{height}"),
            Some(height),
        )?;
        if archives.len() != 1 {
            return Err(format!(
                "rpc catch-up preflight expected one archive entry for block {height}, got {}",
                archives.len()
            ));
        }
        let archive = archives.into_iter().next().expect("archive length checked");
        if archive.batch_kind != block.header.batch_kind
            || archive.batch_id != block.header.batch_id
        {
            return Err(format!(
                "rpc catch-up preflight archive entry does not match block {} batch coordinates",
                block.header.height
            ));
        }
        let expected_payload_hash = rpc_catch_up_archive_payload_hash(
            source_status,
            &archive.batch_kind,
            &archive.batch_id,
            &archive.payload_json,
        )?;
        if archive.payload_hash != expected_payload_hash {
            return Err(format!(
                "rpc catch-up preflight archive payload hash mismatch for block {}",
                block.header.height
            ));
        }

        let height_dir = options.work_dir.join(format!("height-{height}"));
        std::fs::create_dir_all(&height_dir)
            .map_err(|error| format!("rpc catch-up height dir create failed: {error}"))?;
        let block_file = height_dir.join("block.json");
        let batch_file = height_dir.join("batch.json");
        let certificate_file = height_dir.join("block-certificate.json");
        let block_json = serde_json::to_string_pretty(&block)
            .map_err(|error| format!("rpc catch-up block serialization failed: {error}"))?;
        std::fs::write(&block_file, block_json.as_bytes())
            .map_err(|error| format!("rpc catch-up block write failed: {error}"))?;
        std::fs::write(&batch_file, archive.payload_json.as_bytes())
            .map_err(|error| format!("rpc catch-up batch write failed: {error}"))?;
        expected_parent = block.header.block_hash.clone();
        prepared.push(RpcCatchUpPreparedBlock {
            block,
            block_file,
            batch_file,
            certificate_file,
        });
    }
    Ok(prepared)
}

fn rpc_catch_up_archive_payload_hash(
    status: &StatusReport,
    batch_kind: &str,
    batch_id: &str,
    payload_json: &str,
) -> Result<String, String> {
    let encoded = serde_json::to_vec(&(
        status.chain_id.as_str(),
        status.genesis_hash.as_str(),
        status.protocol_version,
        batch_kind,
        batch_id,
        payload_json,
    ))
    .map_err(|error| format!("rpc catch-up archive payload hash encode failed: {error}"))?;
    Ok(hash_hex("postfiat.batch_archive_payload.v1", &encoded))
}

fn rpc_catch_up_call<T: DeserializeOwned>(
    options: &RpcCatchUpOptions,
    method: &str,
    params: serde_json::Value,
    id: &str,
    archive_height: Option<u64>,
) -> Result<T, String> {
    if let Some(source) = options.transport_source.as_ref() {
        let result =
            transport_catch_up_call_at(&options.data_dir, source, method, params, options.timeout_ms, archive_height)
                .map_err(|error| format!("rpc catch-up {method} failed: {error}"))?;
        return serde_json::from_value(result)
            .map_err(|error| format!("rpc catch-up {method} failed: {error}"));
    }
    let request = RpcRequest::new(id, method, params);
    let address = socket_address(&options.source_host, options.source_rpc_port);
    let stream = connect_transport_stream(&address, options.timeout_ms, "rpc catch-up connect")?;
    set_stream_timeout(&stream, options.timeout_ms)?;
    write_json_line(&mut standalone_transport_writer(&stream)?, &request)?;
    let line = read_transport_line_with_limit(
        &stream, "rpc catch-up response read", None, None, transport_frame_limit(&options.data_dir),
    ).map_err(TransportLineReadError::into_message)?;
    let response: RpcResponse = serde_json::from_str(&line)
        .map_err(|error| format!("rpc catch-up response parse failed: {error}"))?;
    response
        .validate_protocol()
        .map_err(|error| format!("rpc catch-up response protocol failed: {error}"))?;
    if response.id != id {
        return Err(format!(
            "rpc catch-up response id `{}` did not match `{id}`",
            transport_text(&response.id, TRANSPORT_KIND_BYTES)
        ));
    }
    response
        .result_as::<T>()
        .map_err(|error| format!("rpc catch-up {method} failed: {error}"))
}

fn validate_rpc_catch_up_domain(
    local: &StatusReport,
    source: &StatusReport,
    profile: bool,
) -> Result<(), String> {
    if local.chain_id != source.chain_id
        || local.genesis_hash != source.genesis_hash
        || local.protocol_version != source.protocol_version
    {
        return Err("rpc catch-up source chain domain does not match local validator".to_string());
    }
    // On a profile chain, only certified blocks can advance the local roster.
    // Counts describe the tip and are comparable only at the same height.
    if local.validator_count != source.validator_count
        && (local.block_height == source.block_height || !profile)
    {
        return Err(
            "rpc catch-up source validator count does not match local validator".to_string(),
        );
    }
    Ok(())
}

fn rpc_value_contains_key_material(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => map.iter().any(|(key, value)| {
            matches!(
                key.as_str(),
                "private_key_hex"
                    | "public_key_hex"
                    | "master_seed_hex"
                    | "spending_key_hex"
                    | "full_viewing_key_hex"
                    | "rseed"
            ) || rpc_value_contains_key_material(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(rpc_value_contains_key_material),
        _ => false,
    }
}

/// Finality failures the wallet proxy must tell apart get their own code: it
/// moves to the next view on a spent view and stops on a view that must
/// re-propose the timeout certificate's block. Both messages also contain
/// words (`certificate`, `transport`) its older text rule matches.
fn rpc_finality_failure_code<'a>(code: &'a str, message: &str) -> &'a str {
    if code != "rpc_finality_submit_failed" {
        code
    } else if message.contains(postfiat_node::CONSENSUS_V2_VIEW_MUST_REPROPOSE) {
        "rpc_finality_view_must_repropose"
    } else if message.contains(postfiat_node::CONSENSUS_V2_VIEW_SPENT) {
        "rpc_finality_view_spent"
    } else {
        code
    }
}

fn rpc_serve_error_response(id: &str, code: &str, message: &str) -> RpcResponse {
    let code = rpc_finality_failure_code(code, message);
    let public_message = rpc_serve_public_error_message(code, message);
    if public_message != message {
        // The caller gets the redacted text; operators need the cause in the service log.
        eprintln!(
            "ERROR rpc request {id} failed with {code}: {}",
            transport_text(message, TRANSPORT_DETAIL_BYTES)
        );
    }
    error_response(
        id,
        code,
        transport_text(public_message, TRANSPORT_DETAIL_BYTES),
        vec![RpcEvent::new(
            "rpc_serve",
            code,
            "remote rpc request rejected",
        )],
    )
}

fn rpc_serve_public_error_message<'a>(code: &str, message: &'a str) -> &'a str {
    match code {
        "rpc_internal" => "internal RPC processing failed",
        "rpc_server_error" => "RPC worker failed",
        "rpc_child_timeout" => "RPC worker timed out",
        "rpc_read_error" => "RPC request read failed",
        "rpc_status_failed" => "status query failed",
        "rpc_mempool_status_failed" => "mempool status query failed",
        "fastswap_unavailable" => "FastSwap service unavailable",
        _ if rpc_error_message_contains_internal_path(message) => "request failed",
        _ => message,
    }
}

fn rpc_error_message_contains_internal_path(message: &str) -> bool {
    message.starts_with('/')
        || message.contains(" `/")
        || message.contains(" '/")
        || message.contains(" \"/")
        || message.contains(" /home/")
        || message.contains(" /var/")
        || message.contains(" /tmp/")
        || message.as_bytes().windows(3).any(|window| {
            window[0].is_ascii_alphabetic() && window[1] == b':' && window[2] == b'\\'
        })
}

fn rpc_serve_child_error_response(id: &str, error: &str) -> RpcResponse {
    let code = if error.contains("rpc serve child timed out") {
        "rpc_child_timeout"
    } else {
        "rpc_server_error"
    };
    rpc_serve_error_response(id, code, error)
}

#[allow(clippy::too_many_arguments)]
fn rpc_serve_event(
    node_id: &str,
    request_index: u64,
    peer_addr: &str,
    id: String,
    method: impl Into<String>,
    mempool_submit_counts: Option<RpcServeMempoolSubmitCounters>,
    orchard_batch_create_counts: Option<RpcServeMempoolSubmitCounters>,
    response: &RpcResponse,
) -> RpcServeEventRecord {
    let method = method.into();
    let error_class = rpc_serve_error_class(&method, response);
    RpcServeEventRecord {
        schema: "postfiat-rpc-serve-event-v1".to_string(),
        node_id: node_id.to_string(),
        request_index,
        peer_addr: peer_addr.to_string(),
        id,
        method: transport_text(&method, TRANSPORT_KIND_BYTES).to_owned(),
        ok: response.ok,
        handler_mode: None,
        handler_ms: None,
        fastpay_phases: None,
        fastpay_redb_lease_wait_ms: None,
        fastpay_wal_fdatasync_ms: None,
        fastpay_ledger_cache_hit: None,
        fastpay_redb_opened: None,
        fastpay_order_lru_hit: None,
        mempool_submit_peer_count: mempool_submit_counts.map(|counts| counts.peer_count),
        mempool_submit_total_count: mempool_submit_counts.map(|counts| counts.total_count),
        orchard_batch_create_peer_count: orchard_batch_create_counts
            .map(|counts| counts.peer_count),
        orchard_batch_create_total_count: orchard_batch_create_counts
            .map(|counts| counts.total_count),
        orchard_batch_create_active_count: orchard_batch_create_counts
            .map(|counts| counts.active_count),
        error_code: response.error.as_ref().map(|error| error.code.clone()),
        error_class,
    }
}

fn rpc_serve_error_class_count(requests: &[RpcServeEventRecord], error_class: &str) -> u64 {
    requests
        .iter()
        .filter(|request| request.error_class.as_deref() == Some(error_class))
        .count() as u64
}

fn rpc_serve_error_class(method: &str, response: &RpcResponse) -> Option<String> {
    if response.ok {
        return None;
    }
    let error = response.error.as_ref()?;
    if error.code == "rpc_method_not_allowed" {
        return Some("method_not_allowed".to_string());
    }
    if error.code == "rpc_mempool_submit_rate_limited" {
        return Some("mempool_submit_rate_limited".to_string());
    }
    if error.code == "rpc_mempool_submit_global_rate_limited" {
        return Some("mempool_submit_global_rate_limited".to_string());
    }
    if error.code == "rpc_orchard_batch_create_rate_limited" {
        return Some("orchard_batch_create_rate_limited".to_string());
    }
    if error.code == "rpc_orchard_batch_create_global_rate_limited" {
        return Some("orchard_batch_create_global_rate_limited".to_string());
    }
    if error.code == "rpc_orchard_batch_create_concurrency_limited" {
        return Some("orchard_batch_create_concurrency_limited".to_string());
    }
    if error.code == "rpc_finality_submit_busy" {
        return Some("finality_submit_busy".to_string());
    }
    if error.code == "rpc_finality_submit_lock_poisoned" {
        return Some("finality_submit_lock_poisoned".to_string());
    }
    if error.code == "rpc_mempool_mutation_busy" {
        return Some("mempool_mutation_busy".to_string());
    }
    if error.code == "rpc_mempool_mutation_lock_poisoned" {
        return Some("mempool_mutation_lock_poisoned".to_string());
    }
    if error.code == "rpc_finality_parent_stale" {
        return Some("finality_parent_stale".to_string());
    }
    if error.code == "rpc_finality_parent_not_ready" {
        return Some("finality_parent_not_ready".to_string());
    }
    if error.code == "rpc_finality_parent_wait_failed" {
        return Some("finality_parent_wait_failed".to_string());
    }
    if error.code == "rpc_finality_wrong_proposer" {
        return Some("finality_wrong_proposer".to_string());
    }
    if error.code == "rpc_finality_submit_failed" {
        return Some("finality_submit_failed".to_string());
    }
    if error.code == "rpc_finality_view_spent" {
        return Some("finality_view_spent".to_string());
    }
    if error.code == "rpc_finality_view_must_repropose" {
        return Some("finality_view_must_repropose".to_string());
    }
    if error.code == "rpc_orchard_batch_create_not_public_safe" {
        return Some("orchard_batch_create_not_public_safe".to_string());
    }
    if error.code == "rpc_child_timeout" {
        return Some("rpc_child_timeout".to_string());
    }
    if error.code == "rpc_request_too_large" {
        return Some("request_too_large".to_string());
    }
    if error.code == "rpc_parse_error" {
        return Some("parse_error".to_string());
    }
    if error.code == "rpc_protocol_error" {
        return Some("protocol_error".to_string());
    }
    if is_mempool_submit_signed_method(method) {
        if error.message.contains("bad_signature") {
            return Some("invalid_signature".to_string());
        }
        if error.message.contains("already pending") {
            return Some("duplicate_transaction".to_string());
        }
        return if method == "mempool_submit_signed_payment_v2" {
            Some("invalid_signed_payment_v2".to_string())
        } else if matches!(
            method,
            "mempool_submit_signed_asset_transaction"
                | "mempool_submit_signed_asset_transaction_finality"
        ) {
            Some("invalid_signed_asset_transaction".to_string())
        } else if matches!(
            method,
            "mempool_submit_signed_atomic_swap_transaction"
                | "mempool_submit_signed_atomic_swap_transaction_finality"
        ) {
            Some("invalid_signed_atomic_swap_transaction".to_string())
        } else if matches!(
            method,
            "mempool_submit_signed_escrow_transaction"
                | "mempool_submit_signed_escrow_transaction_finality"
        ) {
            Some("invalid_signed_escrow_transaction".to_string())
        } else if matches!(
            method,
            "mempool_submit_signed_nft_transaction"
                | "mempool_submit_signed_nft_transaction_finality"
        ) {
            Some("invalid_signed_nft_transaction".to_string())
        } else {
            Some("invalid_signed_transfer".to_string())
        };
    }
    Some(error.code.clone())
}

/// Reads an optional string parameter of a FastSwap RPC method strictly: a
/// key that is present must carry a JSON string. Previously a present key of
/// the wrong type was silently treated as absent, so `"asset_id": 5` queried
/// every asset, `"cursor_object_id": 7` dropped the cursor, and
/// `"policy_hash": 7` returned the default policy.
fn fastswap_optional_str<'a>(
    params: &'a serde_json::Value,
    method: &str,
    key: &str,
) -> std::io::Result<Option<&'a str>> {
    match params.get(key) {
        None => Ok(None),
        Some(value) => value.as_str().map(Some).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{method} {key} must be a string"),
            )
        }),
    }
}

/// Reads an optional unsigned-integer parameter of a FastSwap RPC method
/// strictly; see `fastswap_optional_str`.
fn fastswap_optional_u64(
    params: &serde_json::Value,
    method: &str,
    key: &str,
) -> std::io::Result<Option<u64>> {
    match params.get(key) {
        None => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{method} {key} must be an unsigned integer"),
            )
        }),
    }
}

/// The `fastswap_objects` page size: absent means the default of 50; a
/// present value must be an unsigned integer. Range (1..=100) is enforced by
/// `FastSwapService::objects`. Previously `"limit": "10"` or `"limit": -1`
/// silently became 50.
fn fastswap_objects_limit(params: &serde_json::Value) -> std::io::Result<usize> {
    let limit = fastswap_optional_u64(params, "fastswap_objects", "limit")?.unwrap_or(50);
    limit.try_into().map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "FastSwap object limit overflow",
        )
    })
}

#[cfg(test)]
mod fastswap_optional_param_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn absent_optional_params_stay_absent_and_limit_defaults() {
        let params = json!({ "owner_pubkey": "aa" });
        assert_eq!(
            fastswap_optional_str(&params, "fastswap_objects", "asset_id").expect("absent asset"),
            None
        );
        assert_eq!(
            fastswap_optional_u64(&params, "fastswap_objects", "cursor_version").expect("absent cursor"),
            None
        );
        assert_eq!(fastswap_objects_limit(&params).expect("default limit"), 50);
    }

    #[test]
    fn well_typed_params_are_read() {
        let params = json!({
            "asset_id": "ab",
            "cursor_object_id": "cd",
            "cursor_version": 3,
            "limit": 7
        });
        assert_eq!(
            fastswap_optional_str(&params, "fastswap_objects", "asset_id").expect("asset"),
            Some("ab")
        );
        assert_eq!(
            fastswap_optional_str(&params, "fastswap_objects", "cursor_object_id").expect("cursor id"),
            Some("cd")
        );
        assert_eq!(
            fastswap_optional_u64(&params, "fastswap_objects", "cursor_version").expect("cursor version"),
            Some(3)
        );
        assert_eq!(fastswap_objects_limit(&params).expect("limit"), 7);
    }

    #[test]
    fn wrong_typed_limit_is_rejected_not_defaulted() {
        for bad in [json!("10"), json!(-1), json!(1.5), json!(true), json!(null), json!([10])] {
            let params = json!({ "limit": bad });
            let error = fastswap_objects_limit(&params).expect_err("wrong-typed limit");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
            assert_eq!(
                error.to_string(),
                "fastswap_objects limit must be an unsigned integer"
            );
        }
    }

    #[test]
    fn wrong_typed_selectors_are_rejected_not_dropped() {
        let params = json!({ "asset_id": 5, "cursor_object_id": 7, "cursor_version": "3" });
        let error = fastswap_optional_str(&params, "fastswap_objects", "asset_id").expect_err("asset");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "fastswap_objects asset_id must be a string");
        let error =
            fastswap_optional_str(&params, "fastswap_objects", "cursor_object_id").expect_err("cursor id");
        assert_eq!(
            error.to_string(),
            "fastswap_objects cursor_object_id must be a string"
        );
        let error =
            fastswap_optional_u64(&params, "fastswap_objects", "cursor_version").expect_err("cursor version");
        assert_eq!(
            error.to_string(),
            "fastswap_objects cursor_version must be an unsigned integer"
        );
    }

    #[test]
    fn policy_and_checkpoint_optional_params_are_read_strictly() {
        let params = json!({ "policy_hash": 7, "asset_0": "ab", "asset_1": null });
        let error = fastswap_optional_str(&params, "fastswap_policy", "policy_hash")
            .expect_err("policy hash");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "fastswap_policy policy_hash must be a string");
        assert_eq!(
            fastswap_optional_str(&params, "fastswap_policy", "asset_0").expect("asset_0"),
            Some("ab")
        );
        let error =
            fastswap_optional_str(&params, "fastswap_policy", "asset_1").expect_err("asset_1");
        assert_eq!(error.to_string(), "fastswap_policy asset_1 must be a string");

        let params = json!({ "previous_checkpoint_id": ["ab"] });
        let error = fastswap_optional_str(
            &params,
            "fastswap_checkpoint_status",
            "previous_checkpoint_id",
        )
        .expect_err("previous checkpoint id");
        assert_eq!(
            error.to_string(),
            "fastswap_checkpoint_status previous_checkpoint_id must be a string"
        );
        assert_eq!(
            fastswap_optional_str(&json!({}), "fastswap_checkpoint_status", "previous_checkpoint_id")
                .expect("absent previous checkpoint id"),
            None
        );
    }

    /// Presence is judged by key: an explicit JSON null is a present key of
    /// the wrong type and is rejected, while an absent key keeps the default.
    /// Clients that want the default omit the key (the SDK never emits null
    /// for an optional parameter), so a null is a malformed request, not a
    /// second spelling of "absent".
    #[test]
    fn explicit_null_is_rejected_while_absent_key_is_default() {
        let absent = json!({});
        let null = json!({ "previous_checkpoint_id": null, "limit": null, "cursor_version": null });
        assert_eq!(
            fastswap_optional_str(&absent, "fastswap_checkpoint_status", "previous_checkpoint_id")
                .expect("absent key"),
            None
        );
        let error = fastswap_optional_str(&null, "fastswap_checkpoint_status", "previous_checkpoint_id")
            .expect_err("explicit null");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "fastswap_checkpoint_status previous_checkpoint_id must be a string"
        );
        assert_eq!(
            fastswap_optional_u64(&absent, "fastswap_objects", "cursor_version").expect("absent key"),
            None
        );
        assert_eq!(
            fastswap_optional_u64(&null, "fastswap_objects", "cursor_version")
                .expect_err("explicit null")
                .to_string(),
            "fastswap_objects cursor_version must be an unsigned integer"
        );
        assert_eq!(fastswap_objects_limit(&absent).expect("absent limit"), 50);
        assert_eq!(
            fastswap_objects_limit(&null).expect_err("explicit null limit").to_string(),
            "fastswap_objects limit must be an unsigned integer"
        );
    }
}

#[cfg(test)]
mod child_dispatch_limit_tests {
    use super::*;

    pub(super) fn child_dispatch_test_context(
        max_child_dispatch_concurrent: u64,
        max_child_dispatch_per_peer: u64,
    ) -> RpcServeConnectionContext {
        RpcServeConnectionContext {
            validator_profile: false,
            root_accounts: false,
            max_request_bytes: MAX_RPC_REQUEST_BYTES,
            data_dir: PathBuf::from("child-dispatch-test"),
            spool_dir: PathBuf::from("child-dispatch-test"),
            node_id: "test-node".to_string(),
            peer_addr: "127.0.0.1".to_string(),
            allow_mempool_submit: false,
            allow_mempool_submit_finality: false,
            allow_orchard_batch_create: false,
            owned_lane_enabled: true,
            allow_private_action_admission: false,
            owned_certificate_domain: postfiat_types::OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
                chain_id: "child-dispatch-test".to_string(),
                genesis_hash: "00".repeat(48),
                protocol_version: 1,
                registry_id: "child-dispatch-test".to_string(),
            },
            child_timeout_ms: 1_000,
            finality_topology_file: PathBuf::from("child-dispatch-test"),
            finality_key_file: PathBuf::from("child-dispatch-test"),
            finality_proposal_key_file: None,
            finality_signer_socket: None,
            finality_artifact_root: PathBuf::from("child-dispatch-test"),
            finality_timeout_ms: 1_000,
            finality_send_retries: 0,
            finality_retry_backoff_ms: 0,
            finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
            finality_quorum_early_full_propagation: false,
            max_mempool_submit_per_peer: 8,
            max_mempool_submit_total: 32,
            max_orchard_batch_create_per_peer: 2,
            max_orchard_batch_create_total: 8,
            max_orchard_batch_create_concurrent: 1,
            max_child_dispatch_concurrent,
            max_child_dispatch_per_peer,
            private_submit_state: Arc::default(),
            mempool_submit_state: Arc::new(Mutex::new(RpcServeMempoolSubmitState::default())),
            orchard_batch_create_state: Arc::new(Mutex::new(
                RpcServeMempoolSubmitState::default(),
            )),
            child_dispatch_state: Arc::new(Mutex::new(RpcServeMempoolSubmitState::default())),
            mempool_mutation_lock: Arc::new(Mutex::new(())),
            finality_submit_lock: Arc::new(Mutex::new(())),
            health_cache: Arc::new(Mutex::new(RpcServeHealthCache {
                status: None,
                registry_update_count: None,
                mempool: None,
                status_started_at: None,
                status_checked_at: None,
                mempool_checked_at: None,
            })),
            fastswap_service: Arc::new(Mutex::new(None)),
            read_cache: Arc::new(Mutex::new(RpcServeReadCache::default())),
            runtime_metrics: Arc::new(RpcServeRuntimeMetrics::default()),
            rpc_profile: RpcServeProfile::Standard,
            max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
        }
    }

    /// A compact filing on a chain without the compact recovery activation
    /// is refused by the form check before `tx_id` decodes it.
    #[test]
    fn finality_submit_refuses_an_inactive_compact_filing_before_decoding() {
        let root = std::env::temp_dir()
            .join(format!("postfiat-finality-form-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        postfiat_node::init(postfiat_node::InitOptions {
            data_dir: root.clone(),
            chain_id: "finality-form".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
        })
        .expect("init");
        let mut context = child_dispatch_test_context(8, 2);
        context.data_dir = root.clone();
        let transaction = postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal {
                compact: vec![0xff; 3],
            },
        };
        assert!(transaction.tx_id().is_err(), "the filing is malformed");
        let request = RpcRequest {
            version: "2.0".to_string(),
            id: "1".to_string(),
            method: "mempool_submit_fastlane_primary_finality".to_string(),
            params: serde_json::json!({
                "fastlane_primary_json": serde_json::to_string(&transaction).unwrap(),
            }),
        };
        let Err((code, message)) =
            run_rpc_serve_mempool_submit_fastlane_primary_finality_inner(0, &request, &context)
        else {
            panic!("an inactive compact filing must be refused");
        };
        assert_eq!(code, "rpc_protocol_error");
        assert!(message.contains("not active"), "{message}");
        let _ = std::fs::remove_dir_all(root);
    }

    // N3 regression: the N+1-th concurrent child dispatch request from one
    // peer fails fast with a clear error instead of queueing a process spawn.
    #[test]
    fn per_peer_child_dispatch_cap_fails_fast() {
        let context = child_dispatch_test_context(8, 2);
        let first = try_acquire_rpc_serve_child_dispatch(&context)
            .expect("first dispatch slot");
        let _second = try_acquire_rpc_serve_child_dispatch(&context)
            .expect("second dispatch slot");
        let error = try_acquire_rpc_serve_child_dispatch(&context)
            .expect_err("third concurrent dispatch must fail fast");
        assert!(
            error.contains("per-peer concurrent child dispatch limit 2"),
            "{error}"
        );
        // Releasing a slot lets the peer dispatch again (normal operation
        // under the cap).
        drop(first);
        try_acquire_rpc_serve_child_dispatch(&context)
            .expect("dispatch slot must be reusable after release");
    }

    // N3 regression: the global cap binds even when many distinct peers each
    // stay under their per-peer cap.
    #[test]
    fn global_child_dispatch_cap_fails_fast_across_peers() {
        let context = child_dispatch_test_context(2, 1);
        let _first = try_acquire_rpc_serve_child_dispatch(&context)
            .expect("first peer dispatch slot");
        let mut second_peer = context;
        second_peer.peer_addr = "127.0.0.2".to_string();
        let _second = try_acquire_rpc_serve_child_dispatch(&second_peer)
            .expect("second peer dispatch slot");
        let mut third_peer = second_peer;
        third_peer.peer_addr = "127.0.0.3".to_string();
        let error = try_acquire_rpc_serve_child_dispatch(&third_peer)
            .expect_err("global cap must fail fast across peers");
        assert!(
            error.contains("global concurrent child dispatch limit 2"),
            "{error}"
        );
    }
}

#[cfg(test)]
mod catch_up_source_not_ahead_tests {
    use super::*;

    fn at(height: u64, tip: &str, state_root: &str) -> StatusReport {
        StatusReport {
            chain_id: "catch-up-test".to_string(),
            genesis_hash: "00".repeat(48),
            protocol_version: 1,
            rpc_schema: "postfiat-local-rpc-v1".to_string(),
            build_git_revision: "test".to_string(),
            build_profile: "test".to_string(),
            active_nav_profiles: Vec::new(),
            deployment_manifest_sha256: None,
            deployment_manifest_verified: false,
            deployment_validator_id: None,
            deployment_service_artifacts: Vec::new(),
            deployment_runtime_artifacts: None,
            validator_count: 6,
            node_id: "test-node".to_string(),
            status: "ok".to_string(),
            last_run_unix: 1,
            state_root: state_root.to_string(),
            block_height: height,
            block_tip_hash: tip.to_string(),
            block_tip_time_ms: None,
            compact_vote_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            clock_warning: None,
            late_vote_window_ms: None,
            mempool_pending: 0,
            storage: None,
            fastpay_committee: None,
            orchard_delivery_hash: None,
            orchard_deposit_binding_v1_activation_height: None,
            orchard_deposit_binding_v1_active: None,
            orchard_ingress_binding_v1_activation_height: None,
            orchard_ingress_binding_v1_active: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_active: None,
        }
    }

    #[test]
    fn catch_up_domain_binds_genesis_and_compares_profile_counts_at_the_same_height() {
        let local = at(0, "genesis", "start");
        let mut source = at(4, "four", "end");
        source.validator_count = 7;
        assert!(validate_rpc_catch_up_domain(&local, &source, false).is_err());
        assert!(validate_rpc_catch_up_domain(&local, &source, true).is_ok());
        for other in [
            StatusReport {
                chain_id: "another-chain".into(),
                ..source.clone()
            },
            StatusReport {
                genesis_hash: "ff".repeat(48),
                ..source.clone()
            },
            StatusReport {
                protocol_version: source.protocol_version + 1,
                ..source.clone()
            },
            StatusReport {
                block_height: local.block_height,
                ..source
            },
        ] {
            assert!(validate_rpc_catch_up_domain(&local, &other, true).is_err());
        }
    }

    #[test]
    fn a_source_at_or_below_the_local_height_must_be_on_the_local_chain() {
        let local = at(100, "block-100", "root-100");
        let unused = |_: u64| -> Result<Option<String>, String> { panic!("no block is read at equal height") };
        // The same height, the same block and state: up to date.
        assert_eq!(
            rpc_catch_up_source_not_ahead(&local, &at(100, "block-100", "root-100"), unused),
            Ok("up_to_date")
        );
        // The same height and another block, or the same block and another state: another chain.
        for source in [at(100, "other-100", "root-100"), at(100, "block-100", "other-root")] {
            let error = rpc_catch_up_source_not_ahead(&local, &source, unused).unwrap_err();
            assert!(error.contains("another chain tip at height 100"), "{error}");
        }
        // A source that is behind is on this chain only if its tip is the local block at that height.
        let held = |height: u64| Ok((height == 97).then(|| "block-97".to_string()));
        assert_eq!(
            rpc_catch_up_source_not_ahead(&local, &at(97, "block-97", "root-97"), held),
            Ok("source_behind")
        );
        let error = rpc_catch_up_source_not_ahead(&local, &at(97, "fork-97", "root-97"), held).unwrap_err();
        assert!(error.contains("behind and on another chain"), "{error}");
        // A block the local node no longer holds cannot be compared, and that is not "up to date".
        let error = rpc_catch_up_source_not_ahead(&local, &at(50, "block-50", "root-50"), held).unwrap_err();
        assert!(error.contains("cannot be compared"), "{error}");
    }
}

#[cfg(test)]
mod oversized_reply_tests {
    use super::*;

    fn status_with_revision(build_git_revision: String) -> StatusReport {
        StatusReport {
            chain_id: "oversized-reply-test".to_string(),
            genesis_hash: "00".repeat(48),
            protocol_version: 1,
            rpc_schema: "postfiat-local-rpc-v1".to_string(),
            build_git_revision,
            build_profile: "test".to_string(),
            active_nav_profiles: Vec::new(),
            deployment_manifest_sha256: None,
            deployment_manifest_verified: false,
            deployment_validator_id: None,
            deployment_service_artifacts: Vec::new(),
            deployment_runtime_artifacts: None,
            validator_count: 1,
            node_id: "test-node".to_string(),
            status: "ok".to_string(),
            last_run_unix: 1,
            state_root: "state-root".to_string(),
            block_height: 1,
            block_tip_hash: "tip".to_string(),
            block_tip_time_ms: None,
            compact_vote_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            clock_warning: None,
            late_vote_window_ms: None,
            mempool_pending: 0,
            storage: None,
            fastpay_committee: None,
            orchard_delivery_hash: None,
            orchard_deposit_binding_v1_activation_height: None,
            orchard_deposit_binding_v1_active: None,
            orchard_ingress_binding_v1_activation_height: None,
            orchard_ingress_binding_v1_active: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_active: None,
        }
    }

    fn cache_status(context: &RpcServeConnectionContext, report: StatusReport) {
        let mut cache = context.health_cache.lock().expect("health cache");
        cache.status = Some(report);
        cache.status_checked_at = Some(Instant::now());
    }

    /// A reply over the frame limit is answered with an error the caller can
    /// read, and the same connection then carries the next request's reply.
    #[test]
    fn a_reply_over_the_frame_limit_is_answered_with_an_error_and_the_connection_stays_usable() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let mut client = TcpStream::connect(listener.local_addr().expect("addr")).expect("connect");
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("client read timeout");
        let (server, _) = listener.accept().expect("accept");
        for id in ["too-large", "fits"] {
            write_json_line(&mut client, &RpcRequest::empty(id, "status")).expect("send request");
        }
        let mut context = child_dispatch_limit_tests::child_dispatch_test_context(8, 8);
        let mut reader = BufReader::new(RpcServeDeadlineStream::new(server, 10_000));

        cache_status(
            &context,
            status_with_revision("a".repeat(MAX_TRANSPORT_FRAME_BYTES as usize)),
        );
        let first_event = handle_rpc_serve_connection(&mut reader, 1, &mut context);
        cache_status(&context, status_with_revision("test-revision".to_string()));
        let second_event = handle_rpc_serve_connection(&mut reader, 2, &mut context);

        let mut client_reader = BufReader::new(client);
        let mut read_reply = || {
            let line = read_transport_line_from(&mut client_reader);
            serde_json::from_str::<RpcResponse>(&line).expect("reply json")
        };
        let first = read_reply();
        assert_eq!(
            first.id, "too-large",
            "the oversized reply was not answered"
        );
        assert!(!first.ok);
        let error = first.error.expect("error");
        assert_eq!(error.code, "rpc_response_too_large");
        let limit = MAX_TRANSPORT_FRAME_BYTES.to_string();
        assert!(error.message.contains(&limit), "{}", error.message);
        // The message also names the reply's size, which is over the limit.
        assert!(
            error
                .message
                .split(|character: char| !character.is_ascii_digit())
                .filter_map(|number| number.parse::<u64>().ok())
                .any(|number| number > MAX_TRANSPORT_FRAME_BYTES),
            "{}",
            error.message
        );
        assert_eq!(
            first_event.error_code.as_deref(),
            Some("rpc_response_too_large")
        );

        let second = read_reply();
        assert_eq!(second.id, "fits");
        assert!(second.ok, "{:?}", second.error);
        assert!(second_event.ok);
    }

    fn connected_pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let client = TcpStream::connect(listener.local_addr().expect("addr")).expect("connect");
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("client read timeout");
        let (server, _) = listener.accept().expect("accept");
        (client, server)
    }

    /// An id longer than the bound is refused when the request is parsed,
    /// under a placeholder id, so the error reply always fits the frame; an
    /// id at the bound is answered under its own id.
    #[test]
    fn a_request_id_over_the_bound_is_answered_under_a_placeholder_id() {
        let (client, server) = connected_pair();
        let long = "i".repeat(5_000_000);
        let at_bound = at_bound_for_writer();
        // Requests may be up to MAX_RPC_REQUEST_BYTES, larger than a reply frame,
        // so the line is written directly.
        let sender = client.try_clone().expect("clone client");
        let writer = std::thread::spawn(move || {
            let mut sender = sender;
            for id in [long, at_bound_for_writer()] {
                let mut line = serde_json::to_vec(&RpcRequest::empty(id, "status")).expect("json");
                line.push(b'\n');
                sender.write_all(&line).expect("send request");
            }
        });
        let mut context = child_dispatch_limit_tests::child_dispatch_test_context(8, 8);
        cache_status(&context, status_with_revision("test-revision".to_string()));
        let mut reader = BufReader::new(RpcServeDeadlineStream::new(server, 10_000));
        let first_event = handle_rpc_serve_connection(&mut reader, 1, &mut context);
        let second_event = handle_rpc_serve_connection(&mut reader, 2, &mut context);
        writer.join().expect("writer");

        let mut client_reader = BufReader::new(client);
        let first: RpcResponse =
            serde_json::from_str(&read_transport_line_from(&mut client_reader)).expect("reply json");
        assert_eq!(first.id, "remote-1");
        let error = first.error.expect("error");
        assert_eq!(error.code, "rpc_protocol_error");
        assert!(error.message.contains("256"), "{}", error.message);
        assert_eq!(first_event.error_code.as_deref(), Some("rpc_protocol_error"));
        let second: RpcResponse =
            serde_json::from_str(&read_transport_line_from(&mut client_reader)).expect("reply json");
        assert_eq!(second.id, at_bound);
        assert!(second.ok, "{:?}", second.error);
        assert!(second_event.ok);
    }

    #[test]
    fn large_private_submission_reaches_admission_and_keeps_its_one_mib_limit() {
        for profile in [
            false,
            #[cfg(feature = "new-devnet-accounts")]
            true,
        ] {
            let mut context = child_dispatch_limit_tests::child_dispatch_test_context(8, 8);
            context.allow_private_action_admission = true;
            context.validator_profile = profile;
            if profile {
                context.max_request_bytes = postfiat_rpc_sdk::MAX_PROFILE_COMMITTEE_FRAME_BYTES;
            }
            for (size, expected_error) in [
                (150_000, "private_action_request_invalid"),
                (
                    postfiat_types::pq_payment::REQUEST_LIMIT,
                    "rpc_request_too_large",
                ),
            ] {
                let (mut client, server) = connected_pair();
                let writer = std::thread::spawn(move || {
                    let request = RpcRequest::new(
                        "submit",
                        "private_action_submit",
                        serde_json::json!({ "action_json": "x".repeat(size) }),
                    );
                    writeln!(client, "{}", serde_json::to_string(&request).unwrap()).unwrap();
                    let mut line = String::new();
                    BufReader::new(client).read_line(&mut line).unwrap();
                    serde_json::from_str::<RpcResponse>(&line).unwrap()
                });
                let mut reader = BufReader::new(RpcServeDeadlineStream::new(server, 10_000));
                handle_rpc_serve_connection(&mut reader, 1, &mut context);
                let error = writer.join().unwrap().error.unwrap();
                assert_eq!(error.code, expected_error);
                if size == 150_000 {
                    assert_eq!(error.message, "protocol_version must be a u32");
                }
            }
        }
    }

    /// A writer that takes a few bytes and then fails, as a socket does when
    /// the peer goes away half way through a reply.
    struct FailsHalfWay(usize);

    impl Write for FailsHalfWay {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "peer gone"));
            }
            let taken = buf.len().min(self.0);
            self.0 -= taken;
            Ok(taken)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn profile_blocks_reply_survives_transport_framing() {
        let mut response = rpc_serve_error_response("blocks", "test", "");
        response.ok = true;
        response.error = None;
        response.result = Some(serde_json::json!({"blocks": ["a".repeat(2_826_861), "b".repeat(2_826_861)]}));
        let mut frame = Vec::new();
        let (returned, written) = write_rpc_serve_response(&mut frame, response, transport_frame_limit_for_profile(true));
        assert!(returned.ok && written);
        let line = super::read_transport_line_from(&frame[..], "profile blocks",
            postfiat_types::validator_profile::MAX_PROFILE_FRAME_BYTES as u64).map_err(TransportLineReadError::into_message).unwrap();
        assert_eq!(serde_json::from_str::<RpcResponse>(&line).unwrap().result, returned.result);
    }

    #[test]
    fn a_write_that_fails_half_way_is_reported_and_closes_the_connection() {
        let response = rpc_serve_error_response("half", "rpc_internal", "x");
        let (_, written) = write_rpc_serve_response(&mut FailsHalfWay(10), response.clone(), transport_frame_limit_for_profile(false));
        assert!(!written);
        let (_, written) = write_rpc_serve_response(&mut Vec::new(), response.clone(), transport_frame_limit_for_profile(false));
        assert!(written);
        let event = |code: &str| {
            let response = rpc_serve_error_response("e", code, "x");
            rpc_serve_event("n", 1, "p", "e".to_string(), "status", None, None, &response)
        };
        for code in ["rpc_read_error", "rpc_worker_panic"] {
            assert!(rpc_serve_connection_must_close(&event(code)), "{code}");
        }
        assert!(rpc_serve_connection_must_close(&with_write_outcome(event("rpc_internal"), false)));
        assert!(!rpc_serve_connection_must_close(&with_write_outcome(event("rpc_internal"), true)));
        assert!(!rpc_serve_connection_must_close(&event("rpc_response_too_large")));
    }

    fn at_bound_for_writer() -> String {
        "b".repeat(256)
    }

    /// A reply that cannot be written ends the connection: the event says so
    /// and the server stops reading from it, so no later reply follows a
    /// partial line.
    #[test]
    fn a_reply_write_that_fails_closes_the_connection() {
        let (mut client, server) = connected_pair();
        for id in ["first", "second"] {
            write_json_line(&mut client, &RpcRequest::empty(id, "status")).expect("send request");
        }
        server
            .shutdown(std::net::Shutdown::Write)
            .expect("shut the write side");
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("server read timeout");
        let mut context = child_dispatch_limit_tests::child_dispatch_test_context(8, 8);
        cache_status(&context, status_with_revision("test-revision".to_string()));
        let mut reader = BufReader::new(RpcServeDeadlineStream::new(server, 10_000));
        let event = handle_rpc_serve_connection(&mut reader, 1, &mut context);
        assert_eq!(event.error_code.as_deref(), Some("rpc_write_error"));
        // The read side is shut too: a read ends at once instead of waiting for
        // the client, which still holds the connection open.
        let mut byte = [0_u8; 1];
        let read = reader.get_mut().tcp_stream_mut().read(&mut byte);
        assert!(matches!(read, Ok(0)), "{read:?}");
    }

    fn read_transport_line_from(reader: &mut BufReader<TcpStream>) -> String {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read reply");
        assert!(!line.is_empty(), "connection closed without a reply");
        line
    }
}

#[cfg(test)]
mod transfer_fee_quote_param_tests {
    use super::*;
    use serde_json::json;

    fn params_of(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().expect("params object").clone()
    }

    #[test]
    fn optional_params_are_read_strictly() {
        let params = params_of(json!({
            "sequence": "12",
            "memo_type": 7,
            "memo_format": ["text/plain"],
            "memo_data": "hello",
        }));
        let (code, message) =
            transfer_fee_quote_optional_u64(&params, "sequence").expect_err("string sequence");
        assert_eq!(code, "rpc_protocol_error");
        assert_eq!(message, "transfer_fee_quote sequence must be an unsigned integer");
        let (code, message) =
            transfer_fee_quote_optional_str(&params, "memo_type").expect_err("numeric memo type");
        assert_eq!(code, "rpc_protocol_error");
        assert_eq!(message, "transfer_fee_quote memo_type must be a string");
        assert_eq!(
            transfer_fee_quote_optional_str(&params, "memo_format")
                .expect_err("array memo format")
                .1,
            "transfer_fee_quote memo_format must be a string"
        );
        assert_eq!(
            transfer_fee_quote_optional_str(&params, "memo_data").expect("string memo data"),
            Some("hello")
        );
    }

    #[test]
    fn negative_and_fractional_sequences_are_rejected() {
        let params = params_of(json!({ "sequence": -1 }));
        assert_eq!(
            transfer_fee_quote_optional_u64(&params, "sequence")
                .expect_err("negative sequence")
                .1,
            "transfer_fee_quote sequence must be an unsigned integer"
        );
        let params = params_of(json!({ "sequence": 1.5 }));
        assert_eq!(
            transfer_fee_quote_optional_u64(&params, "sequence")
                .expect_err("fractional sequence")
                .1,
            "transfer_fee_quote sequence must be an unsigned integer"
        );
        let params = params_of(json!({ "sequence": 12 }));
        assert_eq!(
            transfer_fee_quote_optional_u64(&params, "sequence").expect("integer sequence"),
            Some(12)
        );
    }

    /// Presence is judged by key: an explicit JSON null is a present key of
    /// the wrong type and is rejected, while an absent key keeps the default
    /// (auto sequence, no memo). The Rust SDK and the Python client both omit
    /// the key instead of sending null.
    #[test]
    fn explicit_null_is_rejected_while_absent_key_is_default() {
        let absent = params_of(json!({}));
        let null = params_of(json!({ "sequence": null, "memo_data": null }));
        assert_eq!(
            transfer_fee_quote_optional_u64(&absent, "sequence").expect("absent sequence"),
            None
        );
        assert_eq!(
            transfer_fee_quote_optional_str(&absent, "memo_data").expect("absent memo"),
            None
        );
        assert_eq!(
            transfer_fee_quote_optional_u64(&null, "sequence")
                .expect_err("null sequence")
                .1,
            "transfer_fee_quote sequence must be an unsigned integer"
        );
        assert_eq!(
            transfer_fee_quote_optional_str(&null, "memo_data")
                .expect_err("null memo")
                .1,
            "transfer_fee_quote memo_data must be a string"
        );
    }
}

#[cfg(test)]
mod transfer_fee_quote_arm_tests {
    use super::*;
    use serde_json::json;

    /// Arm-level check through `run_rpc_serve_transfer_fee_quote` with a data
    /// directory that holds no ledger. A wrong-typed `memo_data` must be
    /// rejected as a protocol error before the quote touches the data
    /// directory; the well-typed control request reaches the quote and fails
    /// there instead. On the previous code the wrong-typed request behaved
    /// exactly like the control (the memo was silently dropped).
    #[test]
    fn wrong_typed_memo_is_rejected_before_the_quote_runs() {
        let mut context = super::child_dispatch_limit_tests::child_dispatch_test_context(1, 1);
        let data_dir = std::env::temp_dir().join(format!(
            "postfiat-transfer-fee-quote-arm-test-{}-{}",
            process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default()
        ));
        context.data_dir = data_dir.clone();
        let wrong_typed = RpcRequest::new(
            "fee-quote-1",
            "transfer_fee_quote",
            json!({ "from": "rFrom", "to": "rTo", "amount": 1, "memo_data": 7 }),
        );
        let response = run_rpc_serve_transfer_fee_quote(&wrong_typed, &context);
        assert_eq!(response.id, "fee-quote-1");
        assert!(!response.ok);
        let error = response.error.expect("wrong-typed memo is an error");
        assert_eq!(error.code, "rpc_protocol_error");
        assert_eq!(error.message, "transfer_fee_quote memo_data must be a string");
        assert!(!data_dir.exists(), "rejected request must not touch the data directory");

        let control = RpcRequest::new(
            "fee-quote-2",
            "transfer_fee_quote",
            json!({ "from": "rFrom", "to": "rTo", "amount": 1, "memo_data": "hello" }),
        );
        let response = run_rpc_serve_transfer_fee_quote(&control, &context);
        assert!(!response.ok);
        let error = response.error.expect("control reaches the quote and fails on the missing ledger");
        assert_eq!(error.code, "rpc_transfer_fee_quote_failed");
        let _ = std::fs::remove_dir_all(&data_dir);
    }
}

include!("b23_facility_offer_rpc.rs");
include!("nft_finality_rpc.rs");

#[cfg(test)]
mod rpc_catch_up_window_tests {
    use super::fetch_in_shrinking_windows;

    /// A source that refuses any reply holding more than `cap` units of size.
    fn source(sizes: &[u64], cap: u64) -> impl FnMut(u64, usize) -> Result<Vec<u64>, String> + '_ {
        move |from, limit| {
            let heights: Vec<u64> = (from..from + limit as u64)
                .filter(|height| (*height as usize) <= sizes.len())
                .collect();
            let total: u64 = heights.iter().map(|height| sizes[*height as usize - 1]).sum();
            if total > cap {
                return Err(format!(
                    "rpc catch-up blocks failed: rpc_response_too_large: rpc response of {total} bytes exceeds the {cap}-byte frame limit; request less data"
                ));
            }
            Ok(heights)
        }
    }

    #[test]
    fn a_reply_that_is_too_large_is_asked_for_again_in_smaller_parts() {
        // Found by seeding a node from devnet-2: 64 blocks were 26 MB and 8
        // blocks 4.5 MB against a 4 MiB reply limit, and catch-up gave up.
        let sizes = [1, 1, 9, 1, 1, 1, 8, 1, 1, 1, 1, 1];
        let mut calls = 0;
        let mut inner = source(&sizes, 10);
        let fetched = fetch_in_shrinking_windows(1, 12, |height: &u64| *height, |from, limit| {
            calls += 1;
            inner(from, limit)
        })
        .unwrap();
        assert_eq!(fetched.keys().copied().collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>());
        assert!(calls < 20, "bounded number of calls ({calls})");

        // One block larger than the limit cannot be fetched at all: the error
        // comes back as it is, not an endless retry.
        let error = fetch_in_shrinking_windows(1, 3, |height: &u64| *height, source(&[1, 11, 1], 10))
            .unwrap_err();
        assert!(error.contains("rpc_response_too_large"), "{error}");

        // Any other error is not retried.
        let mut calls = 0;
        let error = fetch_in_shrinking_windows(1, 8, |height: &u64| *height, |_, _| {
            calls += 1;
            Err::<Vec<u64>, _>("rpc catch-up connect failed".to_string())
        })
        .unwrap_err();
        assert_eq!((calls, error.as_str()), (1, "rpc catch-up connect failed"));

        // A source that stops short leaves the rest absent; the caller names it.
        let fetched =
            fetch_in_shrinking_windows(1, 9, |height: &u64| *height, source(&[1, 1, 1], 10)).unwrap();
        assert_eq!(fetched.len(), 3);
    }
}
