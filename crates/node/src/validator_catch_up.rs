//! Pull catch-up for a voting validator.
//!
//! A validator that was switched off misses blocks. Proposers no longer wait
//! for it (`certified_delivery_quorum.rs`) and stop pushing it blocks older
//! than the push window, so it fetches them itself when it is back: on start,
//! and whenever it is asked to vote on, or is sent, a block two or more above
//! its tip + 1.
//!
//! There is no second replay loop here. The fetch, the per-block certificate
//! check and the apply are `rpc-catch-up --follow` (`rpc_catch_up_with_audit`
//! in `rpc_cli.rs`). Only the source differs: a follower asks a read server's
//! RPC port, a validator asks its peers over the validator link, because a
//! validator's RPC port is bound to localhost. Every block is applied only with
//! its certificate, so a peer that answers wrongly can waste time but cannot
//! make the validator apply a block the validator set did not certify.
use super::*;

pub(super) const TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA: &str =
    "postfiat-transport-catch-up-read-request-v1";
const TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA: &str =
    "postfiat-transport-catch-up-read-response-v1";
const TRANSPORT_CATCH_UP_READ_TOPIC: &str = "catch_up_read_request";
/// Each read (status, up to 64 blocks, one archived batch) is bounded by this.
const VALIDATOR_CATCH_UP_TIMEOUT_MAX_MS: u64 = 60_000;
/// Passes over the peers per trigger while blocks are still being applied.
const VALIDATOR_CATCH_UP_MAX_PASSES: usize = 1_024;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TransportCatchUpReadRequest {
    schema: String,
    topology_id: String,
    frame: FramedMessage,
    auth: TransportEnvelopeAuth,
    method: String,
    params_json: String,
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

fn transport_catch_up_read_payload(
    topology_id: &str,
    method: &str,
    params_json: &str,
) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(
        TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA,
        topology_id,
        method,
        params_json,
    ))
    .map_err(|error| format!("transport catch-up read payload serialization failed: {error}"))
}

/// Where `rpc_catch_up_call` fetches from when the source is a peer validator.
#[derive(Debug, Clone)]
pub(super) struct TransportCatchUpSource {
    pub(super) topology: NetworkTopology,
    pub(super) local_node_id: String,
    pub(super) target: String,
}

/// One read from a peer validator over the validator link. The request is
/// signed with the local validator key; the answer is checked by the caller.
pub(super) fn transport_catch_up_read(
    data_dir: &Path,
    source: &TransportCatchUpSource,
    method: &str,
    params: serde_json::Value,
    timeout_ms: u64,
) -> Result<serde_json::Value, String> {
    let topology = &source.topology;
    let peer = topology.peer(&source.target).ok_or_else(|| {
        format!(
            "transport catch-up source `{}` is not in topology",
            source.target
        )
    })?;
    let params_json = serde_json::to_string(&params)
        .map_err(|error| format!("transport catch-up params serialization failed: {error}"))?;
    let payload = transport_catch_up_read_payload(&topology.topology_id, method, &params_json)?;
    let frame = frame_message(
        &network_domain_from_topology(topology),
        source.local_node_id.clone(),
        Some(source.target.clone()),
        TRANSPORT_CATCH_UP_READ_TOPIC,
        &payload,
    )
    .map_err(|error| format!("transport catch-up read frame failed: {error}"))?;
    let auth = sign_transport_envelope_auth(data_dir, topology, &source.local_node_id, &frame)?;
    let request = TransportCatchUpReadRequest {
        schema: TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth,
        method: method.to_string(),
        params_json,
    };
    let peer_address = socket_address(&peer.host, peer.p2p_port);
    let mut stream =
        connect_transport_stream(&peer_address, timeout_ms, "transport catch-up read dial")?;
    set_stream_timeout(&stream, timeout_ms)?;
    write_json_line(&mut stream, &request)?;
    stream
        .flush()
        .map_err(|error| format!("transport catch-up read flush failed: {error}"))?;
    let line = read_transport_line(&stream, "transport catch-up read response")?;
    let response: TransportCatchUpReadResponse = serde_json::from_str(&line)
        .map_err(|error| format!("transport catch-up read response parse failed: {error}"))?;
    if response.schema != TRANSPORT_CATCH_UP_READ_RESPONSE_SCHEMA
        || response.topology_id != topology.topology_id
        || response.from != source.target
        || response.request_message_id != request.frame.message_id
    {
        return Err("transport catch-up read response does not answer the request".to_string());
    }
    match (response.result, response.error) {
        (Some(result), None) => Ok(result),
        (None, Some(error)) => Err(error),
        _ => Err("transport catch-up read response must carry a result or an error".to_string()),
    }
}

/// The validator service side: answers `status`, `blocks` and
/// `batch_archive` for a signed request from a validator in the topology.
/// Returns the method served; a request that fails validation is an Err and
/// is refused like any other bad envelope.
pub(super) fn handle_transport_catch_up_read_line(
    stream: &mut TcpStream,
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
    )?;
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &request.frame,
        &payload,
    ) {
        return Err("transport catch-up read request payload binding mismatch".to_string());
    }
    validate_transport_envelope_auth(Some(&request.auth), data_dir, topology, &request.frame)?;

    let outcome = serve_transport_catch_up_read(data_dir, &request.method, &request.params_json);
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
    let encoded_len = serde_json::to_vec(&response)
        .map_err(|error| format!("transport catch-up read response serialization failed: {error}"))?
        .len() as u64;
    if encoded_len > MAX_TRANSPORT_FRAME_BYTES {
        // The caller halves its window on this code, as it does for rpc-serve.
        response.result = None;
        response.error = Some(format!(
            "rpc_response_too_large: catch-up `{}` answer of {encoded_len} bytes exceeds {MAX_TRANSPORT_FRAME_BYTES}",
            request.method
        ));
    }
    write_json_line(stream, &response)?;
    stream
        .flush()
        .map_err(|error| format!("transport catch-up read response flush failed: {error}"))?;
    Ok(request.method)
}

fn serve_transport_catch_up_read(
    data_dir: &Path,
    method: &str,
    params_json: &str,
) -> Result<serde_json::Value, String> {
    let params: serde_json::Value = serde_json::from_str(params_json)
        .map_err(|error| format!("transport catch-up read params parse failed: {error}"))?;
    let u64_param = |name: &str| params.get(name).and_then(serde_json::Value::as_u64);
    let str_param = |name: &str| {
        params
            .get(name)
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    };
    let to_value = |value: Result<serde_json::Value, serde_json::Error>| {
        value.map_err(|error| format!("transport catch-up read serialization failed: {error}"))
    };
    match method {
        "status" => {
            let report = status(NodeOptions {
                data_dir: data_dir.to_path_buf(),
            })
            .map_err(|error| format!("transport catch-up status failed: {error}"))?;
            to_value(serde_json::to_value(report))
        }
        "blocks" => {
            let from_height = u64_param("from_height")
                .ok_or_else(|| "transport catch-up blocks requires from_height".to_string())?;
            let limit = u64_param("limit")
                .map(|limit| usize::try_from(limit).unwrap_or(usize::MAX))
                .unwrap_or(DEFAULT_RPC_CATCH_UP_MAX_BLOCKS)
                .min(DEFAULT_RPC_CATCH_UP_MAX_BLOCKS);
            let window = blocks(BlockQueryOptions {
                data_dir: data_dir.to_path_buf(),
                from_height: Some(from_height),
                limit: Some(limit.max(1)),
            })
            .map_err(|error| format!("transport catch-up blocks failed: {error}"))?;
            to_value(serde_json::to_value(window))
        }
        "batch_archive" => {
            let batch_kind = str_param("batch_kind").ok_or_else(|| {
                "transport catch-up batch_archive requires batch_kind".to_string()
            })?;
            let batch_id = str_param("batch_id")
                .ok_or_else(|| "transport catch-up batch_archive requires batch_id".to_string())?;
            let store = postfiat_storage::NodeStore::new(data_dir);
            let transactional = store
                .transactional_storage_active()
                .map_err(|error| format!("transport catch-up storage mode failed: {error}"))?;
            let entries = if transactional {
                store
                    .transactional_store()
                    .map_err(|error| format!("transport catch-up store open failed: {error}"))?
                    .archived_batch(&batch_kind, &batch_id)
                    .map_err(|error| format!("transport catch-up archive read failed: {error}"))?
                    .into_iter()
                    .collect::<Vec<_>>()
            } else {
                batch_archive(BatchArchiveQueryOptions {
                    data_dir: data_dir.to_path_buf(),
                    batch_kind: Some(batch_kind),
                    batch_id: Some(batch_id),
                    limit: Some(1),
                })
                .map_err(|error| format!("transport catch-up archive read failed: {error}"))?
            };
            to_value(serde_json::to_value(entries))
        }
        other => Err(format!(
            "transport catch-up read method `{other}` is not served"
        )),
    }
}

// ---------------------------------------------------------------------------
// When to catch up: one signal per data directory in this process.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ValidatorCatchUpSignal {
    pending: Mutex<bool>,
    wake: std::sync::Condvar,
    applied_blocks: std::sync::atomic::AtomicU64,
    completed_passes: std::sync::atomic::AtomicU64,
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

/// Asks the validator service of `data_dir` to pull missing blocks from its
/// peers. Kept until a service runs it, so a service started later acts on it.
pub(super) fn request_validator_catch_up(data_dir: &Path) {
    let signal = validator_catch_up_signal(data_dir);
    *signal
        .pending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    signal.wake.notify_all();
}

/// Called when this validator was asked about block `seen_height`. A proposer
/// may start block h + 1 while block h is still on its way to a slow peer, so
/// one missing block is normal and the push will bring it. Two or more missing
/// means this validator was away: it catches up. Never fails the caller.
pub(super) fn nudge_validator_catch_up_if_behind(data_dir: &Path, seen_height: u64) {
    let behind = postfiat_storage::NodeStore::new(data_dir)
        .read_chain_tip()
        .is_ok_and(|tip| seen_height > tip.height.saturating_add(2));
    if behind {
        request_validator_catch_up(data_dir);
    }
}

#[cfg(test)]
pub(super) fn validator_catch_up_applied_blocks_for_test(data_dir: &Path) -> u64 {
    validator_catch_up_signal(data_dir)
        .applied_blocks
        .load(Ordering::Acquire)
}

/// Runs catch-up passes for a validator service until dropped.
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
    ) -> Result<Self, String> {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let signal = validator_catch_up_signal(&data_dir);
        let thread_stop = Arc::clone(&stop);
        let thread_signal = Arc::clone(&signal);
        let timeout_ms = timeout_ms.clamp(1, VALIDATOR_CATCH_UP_TIMEOUT_MAX_MS);
        std::thread::Builder::new()
            .name(format!(
                "validator-catch-up-{}",
                transport_artifact_component(&local_node_id)
            ))
            .spawn(move || loop {
                {
                    let mut pending = thread_signal
                        .pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    while !*pending && !thread_stop.load(Ordering::Acquire) {
                        pending = thread_signal
                            .wake
                            .wait_timeout(pending, Duration::from_millis(500))
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .0;
                    }
                    if thread_stop.load(Ordering::Acquire) {
                        return;
                    }
                    *pending = false;
                }
                for _ in 0..VALIDATOR_CATCH_UP_MAX_PASSES {
                    if thread_stop.load(Ordering::Acquire) {
                        return;
                    }
                    match validator_pull_catch_up_pass(
                        &data_dir,
                        &topology,
                        &local_node_id,
                        &work_root,
                        timeout_ms,
                    ) {
                        Ok(pass) => {
                            thread_signal
                                .applied_blocks
                                .fetch_add(pass.applied_blocks, Ordering::AcqRel);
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
                thread_signal
                    .completed_passes
                    .fetch_add(1, Ordering::AcqRel);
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
}

/// Asks every peer in turn, starting after this validator in topology
/// order, and applies whatever certified blocks it is missing. Each call to
/// `rpc_catch_up_follow` applies at most `DEFAULT_RPC_CATCH_UP_MAX_BLOCKS`.
pub(super) fn validator_pull_catch_up_pass(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_node_id: &str,
    work_root: &Path,
    timeout_ms: u64,
) -> Result<ValidatorCatchUpPass, String> {
    static WORK_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let local_index = topology
        .peers
        .iter()
        .position(|peer| peer.node_id == local_node_id)
        .ok_or_else(|| format!("validator catch-up: `{local_node_id}` is not in topology"))?;
    let peer_count = topology.peers.len();
    let mut pass = ValidatorCatchUpPass::default();
    for offset in 1..peer_count {
        let peer = &topology.peers[(local_index + offset) % peer_count];
        loop {
            let work_dir = work_root.join(format!(
                "{}-{}-{}",
                transport_artifact_component(&peer.node_id),
                std::process::id(),
                WORK_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let result = rpc_catch_up_follow(RpcCatchUpOptions {
                data_dir: data_dir.to_path_buf(),
                source_host: peer.host.clone(),
                source_rpc_port: peer.p2p_port,
                work_dir: work_dir.clone(),
                max_blocks: DEFAULT_RPC_CATCH_UP_MAX_BLOCKS,
                timeout_ms,
                transport_source: Some(TransportCatchUpSource {
                    topology: topology.clone(),
                    local_node_id: local_node_id.to_string(),
                    target: peer.node_id.clone(),
                }),
            });
            let _ = std::fs::remove_dir_all(&work_dir);
            match result {
                Ok(report) => {
                    pass.applied_blocks = pass.applied_blocks.saturating_add(
                        report
                            .get("applied_count")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0),
                    );
                    if report.get("more_available") != Some(&serde_json::Value::Bool(true)) {
                        break;
                    }
                }
                Err(error) => {
                    pass.errors
                        .push(format!("from `{}`: {error}", peer.node_id));
                    break;
                }
            }
        }
    }
    Ok(pass)
}
