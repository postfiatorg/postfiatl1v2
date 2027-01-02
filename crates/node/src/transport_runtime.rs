use super::*;
use std::sync::OnceLock;

pub(crate) mod fastpay_pull;
mod signals;
use signals::{
    install_transport_validator_signal_handlers, TRANSPORT_VALIDATOR_SHUTDOWN_REQUESTED,
};

fn accept_transport_validator_connection(
    listener: &TcpListener,
    refused_streams: &mut std::collections::VecDeque<(Instant, TcpStream)>,
) -> std::io::Result<Option<(TcpStream, SocketAddr)>> {
    let linger = Duration::from_millis(TRANSPORT_VALIDATOR_REFUSAL_LINGER_MS);
    while refused_streams
        .front()
        .is_some_and(|(refused_at, _)| refused_at.elapsed() >= linger)
        || refused_streams.len() >= TRANSPORT_VALIDATOR_MAX_LINGERING_REFUSALS
    {
        refused_streams.pop_front();
    }
    match listener.accept() {
        Ok(connection) => Ok(Some(connection)),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::Interrupted
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::ConnectionAborted
            ) || matches!(
                error.raw_os_error(),
                Some(libc::EMFILE | libc::ENFILE | libc::ENOBUFS | libc::ENOMEM)
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

type RequestPermits = Arc<(Mutex<usize>, Condvar)>;

struct ActiveTransportConnection {
    address: std::net::IpAddr,
    known: bool,
    stream: TcpStream,
    request_slots: RequestPermits,
    frame_slots: RequestPermits,
}

type ActiveTransportStreams = Arc<Mutex<BTreeMap<u64, ActiveTransportConnection>>>;

fn join_transport_worker(
    handle: thread::JoinHandle<Result<(), String>>,
    shutdown: bool,
) -> Result<(), String> {
    match handle.join() {
        Err(_) => Err("transport validator service worker thread panicked".to_string()),
        Ok(Err(error)) if !shutdown => {
            eprintln!(
                "transport connection closed: {}",
                transport_text(&error, TRANSPORT_DETAIL_BYTES)
            );
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(super) struct TransportValidatorInFlightPermit {
    slots: Arc<(Mutex<usize>, Condvar)>,
}

impl Drop for TransportValidatorInFlightPermit {
    fn drop(&mut self) {
        let (slots, available) = &*self.slots;
        if let Ok(mut slots) = slots.lock() {
            *slots = slots.saturating_add(1);
            available.notify_one();
        }
    }
}

pub(super) fn acquire_transport_validator_in_flight_permit(
    slots: &Arc<(Mutex<usize>, Condvar)>,
    shutdown_signal: &std::sync::atomic::AtomicBool,
) -> Result<Option<TransportValidatorInFlightPermit>, String> {
    acquire_transport_permit_before(slots, shutdown_signal, None)
}

fn acquire_transport_permit_before(
    slots: &RequestPermits,
    shutdown_signal: &std::sync::atomic::AtomicBool,
    deadline: Option<(Instant, &OnceLock<Instant>)>,
) -> Result<Option<TransportValidatorInFlightPermit>, String> {
    let (available_slots, available) = &**slots;
    let mut available_slots = available_slots
        .lock()
        .map_err(|_| "transport validator in-flight lock poisoned".to_string())?;
    loop {
        if shutdown_signal.load(Ordering::Acquire)
            || deadline.is_some_and(|(at, pass)| Instant::now() >= frame_permit_deadline(at, pass))
        {
            return Ok(None);
        }
        if *available_slots > 0 {
            break;
        }
        let waited = available
            .wait_timeout(available_slots, Duration::from_millis(10))
            .map_err(|_| "transport validator in-flight lock poisoned".to_string())?;
        available_slots = waited.0;
    }
    *available_slots -= 1;
    Ok(Some(TransportValidatorInFlightPermit {
        slots: Arc::clone(slots),
    }))
}

pub(super) struct TransportBatchInboxFiles {
    pub(super) batch_file: PathBuf,
    pub(super) certificate_file: Option<PathBuf>,
}

pub(super) fn transport_listen(
    data_dir: PathBuf,
    topology_file: PathBuf,
    bind_host: Option<String>,
    max_peers: usize,
    timeout_ms: u64,
) -> Result<TransportListenReport, String> {
    if max_peers == 0 {
        return Err("--max-peers must be positive".to_string());
    }
    let topology = read_topology_file(&topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .map_err(|error| format!("transport status failed: {error}"))?;
    let local_peer = topology
        .peer(&local_status.node_id)
        .ok_or_else(|| format!("local node `{}` is not in topology", local_status.node_id))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let bind_host = bind_host.unwrap_or_else(|| local_peer.host.clone());
    validate_controlled_transport_bind_host(&bind_host)?;
    let bind_address = socket_address(&bind_host, local_peer.p2p_port);
    let listener = TcpListener::bind(&bind_address)
        .map_err(|error| format!("transport listen bind `{bind_address}` failed: {error}"))?;

    let mut accepted = Vec::with_capacity(max_peers);
    for _ in 0..max_peers {
        let (stream, _) = listener
            .accept()
            .map_err(|error| format!("transport accept failed: {error}"))?;
        set_stream_timeout(&stream, timeout_ms)?;
        let line =
            read_standalone_transport_frame(&stream, "transport read", MAX_TRANSPORT_FRAME_BYTES)?;
        let mut hello = parse_transport_hello(&line)?;
        validate_transport_hello(&hello, &topology, &local_status)?;
        #[cfg(feature = "keyed-ledger")]
        if let Err(error) = postfiat_node::keyed_ledger::check_service_publication(&data_dir) {
            let _ = write_json_line(
                &mut standalone_transport_writer(&stream)?,
                &serde_json::json!({"error": error.to_string()}),
            );
            continue;
        }
        let response = transport_hello(&topology, &local_status);
        write_json_line(&mut standalone_transport_writer(&stream)?, &response)?;
        bound_transport_hello_summary(&mut hello);
        accepted.push(hello);
    }

    Ok(TransportListenReport {
        schema: "postfiat-transport-listen-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        bind_address,
        accepted,
        verified: true,
    })
}

pub(super) fn transport_dial(
    data_dir: PathBuf,
    topology_file: PathBuf,
    to: String,
    timeout_ms: u64,
) -> Result<TransportDialReport, String> {
    let topology = read_topology_file(&topology_file)?;
    let local_status = status(NodeOptions { data_dir })
        .map_err(|error| format!("transport status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let peer = topology
        .peer(&to)
        .ok_or_else(|| format!("target node `{to}` is not in topology"))?;
    let peer_address = socket_address(&peer.host, peer.p2p_port);
    let mut stream = connect_transport_stream(&peer_address, timeout_ms, "transport dial")?;
    set_stream_timeout(&stream, timeout_ms)?;
    let sent = transport_hello(&topology, &local_status);
    write_transport_hello(&mut stream, &sent)?;

    let line = read_transport_line(&stream, "transport response read")?;
    let mut received = parse_transport_hello(&line)?;
    validate_transport_hello(&received, &topology, &local_status)?;
    if received.node_id != to {
        return Err(format!(
            "transport response came from `{}`, expected `{to}`",
            received.node_id
        ));
    }

    bound_transport_hello_summary(&mut received);
    Ok(TransportDialReport {
        schema: "postfiat-transport-dial-v1".to_string(),
        from: local_status.node_id,
        to,
        topology_id: topology.topology_id,
        peer_address,
        sent,
        received,
        verified: true,
    })
}

pub(super) fn transport_batch_listen(
    data_dir: PathBuf,
    topology_file: PathBuf,
    bind_host: Option<String>,
    max_peers: usize,
    timeout_ms: u64,
) -> Result<TransportBatchListenReport, String> {
    if max_peers == 0 {
        return Err("--max-peers must be positive".to_string());
    }
    let topology = read_topology_file(&topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .map_err(|error| format!("transport batch status failed: {error}"))?;
    let local_peer = topology
        .peer(&local_status.node_id)
        .ok_or_else(|| format!("local node `{}` is not in topology", local_status.node_id))?;
    validate_status_matches_topology(&local_status, &topology)?;
    prewarm_shielded_verifier_cache_for_status("transport batch listen", &local_status)?;
    let bind_host = bind_host.unwrap_or_else(|| local_peer.host.clone());
    validate_controlled_transport_bind_host(&bind_host)?;
    let bind_address = socket_address(&bind_host, local_peer.p2p_port);
    let listener = TcpListener::bind(&bind_address)
        .map_err(|error| format!("transport batch listen bind `{bind_address}` failed: {error}"))?;

    let mut accepted = Vec::with_capacity(max_peers);
    for _ in 0..max_peers {
        let (mut stream, _) = listener
            .accept()
            .map_err(|error| format!("transport batch accept failed: {error}"))?;
        set_stream_timeout(&stream, timeout_ms)?;
        let ack = handle_transport_batch_service_connection(
            &mut stream,
            &data_dir,
            &topology,
            &local_status,
        )?;
        accepted.push(ack);
    }

    Ok(TransportBatchListenReport {
        schema: "postfiat-transport-batch-listen-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        bind_address,
        accepted,
        verified: true,
    })
}

pub(super) fn transport_batch_serve_rejection_budget(max_batches: usize) -> usize {
    max_batches
        .saturating_mul(4)
        .clamp(16, TRANSPORT_BATCH_SERVE_MAX_REJECTIONS)
}

pub(super) fn transport_batch_serve(
    data_dir: PathBuf,
    topology_file: PathBuf,
    bind_host: Option<String>,
    max_batches: usize,
    timeout_ms: u64,
    event_log: Option<PathBuf>,
) -> Result<TransportBatchServeReport, String> {
    if max_batches == 0 {
        return Err("--max-batches must be positive".to_string());
    }
    let topology = read_topology_file(&topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .map_err(|error| format!("transport batch service status failed: {error}"))?;
    let local_peer = topology
        .peer(&local_status.node_id)
        .ok_or_else(|| format!("local node `{}` is not in topology", local_status.node_id))?;
    validate_status_matches_topology(&local_status, &topology)?;
    prewarm_shielded_verifier_cache_for_status("transport batch service", &local_status)?;
    let bind_host = bind_host.unwrap_or_else(|| local_peer.host.clone());
    validate_controlled_transport_bind_host(&bind_host)?;
    let bind_address = socket_address(&bind_host, local_peer.p2p_port);
    let listener = TcpListener::bind(&bind_address).map_err(|error| {
        format!("transport batch service bind `{bind_address}` failed: {error}")
    })?;
    let mut event_writer = event_log
        .as_ref()
        .map(|path| open_transport_event_log(path))
        .transpose()?;

    let mut accepted = Vec::new();
    let mut accepted_count = 0;
    let mut rejected_count = 0;
    let (mut count, mut bytes, mut truncated) = (0, 0, false);
    let rejection_budget = transport_batch_serve_rejection_budget(max_batches);
    let mut rejected = Vec::new();
    let mut batch_index = 0_u64;
    while accepted_count < max_batches {
        batch_index = batch_index.saturating_add(1);
        let (mut stream, _) = listener
            .accept()
            .map_err(|error| format!("transport batch service accept failed: {error}"))?;
        set_stream_timeout(&stream, timeout_ms)?;
        let ack = match handle_transport_batch_service_connection(
            &mut stream,
            &data_dir,
            &topology,
            &local_status,
        ) {
            Ok(ack) => ack,
            Err(error) => {
                let rejection_state = transport_hello(&topology, &local_status);
                let rejection = TransportBatchServeRejection {
                    schema: "postfiat-transport-batch-serve-rejection-v1".to_string(),
                    node_id: local_status.node_id.clone(),
                    topology_id: topology.topology_id.clone(),
                    batch_index,
                    error: transport_text(&error, TRANSPORT_DETAIL_BYTES).to_owned(),
                    state: rejection_state,
                };
                if let Some(writer) = event_writer.as_mut() {
                    let event = TransportBatchServeEvent {
                        schema: "postfiat-transport-batch-serve-event-v1".to_string(),
                        node_id: local_status.node_id.clone(),
                        topology_id: topology.topology_id.clone(),
                        batch_index,
                        outcome: "rejected".to_string(),
                        ack: None,
                        rejection: Some(rejection.clone()),
                    };
                    write_event_log_line(writer, &event)?;
                }
                rejected_count += 1;
                retain_transport_validator_summary(
                    &mut count,
                    &mut bytes,
                    &mut truncated,
                    &mut rejected,
                    rejection,
                );
                if rejected_count >= rejection_budget {
                    return Err(format!(
                        "transport batch service exhausted bounded rejection budget {rejection_budget} before accepting {max_batches} batches"
                    ));
                }
                continue;
            }
        };
        if let Some(writer) = event_writer.as_mut() {
            let event = TransportBatchServeEvent {
                schema: "postfiat-transport-batch-serve-event-v1".to_string(),
                node_id: local_status.node_id.clone(),
                topology_id: topology.topology_id.clone(),
                batch_index,
                outcome: "accepted".to_string(),
                ack: Some(ack.clone()),
                rejection: None,
            };
            write_event_log_line(writer, &event)?;
        }
        accepted_count += 1;
        retain_transport_validator_summary(
            &mut count,
            &mut bytes,
            &mut truncated,
            &mut accepted,
            ack,
        );
    }

    Ok(TransportBatchServeReport {
        schema: "postfiat-transport-batch-serve-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        bind_address,
        event_log: event_log.map(|path| path.display().to_string()),
        accepted_count: accepted_count as u64,
        rejected_count: rejected_count as u64,
        accepted,
        rejected,
        verified: true,
    })
}

fn with_standalone_transport_request<T>(
    stream: &TcpStream,
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    context: &str,
    process: impl FnOnce(&str, Option<&str>, &mut dyn std::io::Write) -> Result<T, String>,
) -> Result<T, String> {
    let limit = transport_frame_limit(dir);
    let line = read_standalone_transport_frame(stream, context, limit)?;
    let mut writer = standalone_transport_writer(stream)?;
    #[cfg(feature = "new-devnet-accounts")]
    if transport_session::is_hello(&transport_envelope_schema(&line)?) {
        let mode = transport_session::HelloMode::from_env()?;
        let (reply, mut session) = transport_session::accept(dir, topology, local, &line, mode)?;
        write_json_line(&mut writer, &reply)?;
        let encrypted = read_transport_line_with_limit(
            stream,
            context,
            None,
            None,
            transport_session::wire_limit(limit),
        )
        .map_err(TransportLineReadError::into_message)?;
        session.check_peer(dir, topology)?;
        let plain = session.open(&encrypted, limit)?;
        let peer = session.peer.clone();
        let mut writer = transport_session::Answer {
            writer,
            channel: Some(&mut session),
            pending: Vec::new(),
            limit,
            failed: None,
        };
        return process(&plain, Some(&peer), &mut writer);
    }
    #[cfg(not(feature = "new-devnet-accounts"))]
    let _ = (topology, local);
    process(&line, None, &mut writer)
}

pub(super) fn handle_transport_batch_service_connection(
    stream: &mut TcpStream,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
) -> Result<TransportBatchAck, String> {
    with_standalone_transport_request(
        stream,
        data_dir,
        topology,
        &local_status.node_id,
        "transport batch service read",
        |line, peer, mut writer| {
            let ack = prepare_transport_batch_ack(data_dir, topology, local_status, line, peer)?;
            write_json_line(&mut writer, &ack)?;
            Ok(ack)
        },
    )
}

fn write_applied_transport_ack(
    writer: &mut impl std::io::Write,
    ack: &TransportBatchAck,
    after_apply: impl FnOnce(u64),
) -> Result<(), String> {
    if ack.applied && !ack.already_applied {
        after_apply(ack.state.block_height);
    }
    write_json_line(writer, ack)
}

fn prepare_transport_batch_ack(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
    session_peer: Option<&str>,
) -> Result<TransportBatchAck, String> {
    let envelope = parse_transport_batch_envelope(line)?;
    validate_transport_batch_envelope(&envelope, topology, local_status)?;
    validate_transport_request_sender(
        session_peer,
        envelope.auth.as_ref(),
        data_dir,
        topology,
        &envelope.frame,
        &local_status.node_id,
    )?;
    #[cfg(feature = "keyed-ledger")]
    postfiat_node::keyed_ledger::check_service_publication(data_dir).map_err(|e| e.to_string())?;
    #[derive(serde::Deserialize)]
    struct CertificateHeight {
        block_height: u64,
    }
    let certificate: CertificateHeight = serde_json::from_str(
        envelope
            .certificate_json
            .as_deref()
            .ok_or("certified delivery requires a certificate")?,
    )
    .map_err(|e| e.to_string())?;
    let _ = postfiat_node::crash_vote_barrier(
        "certified_delivery",
        certificate.block_height,
        0,
        Some(&local_status.node_id),
    );
    let store = postfiat_storage::NodeStore::new(data_dir);
    let arrival_tip = store.read_chain_tip().ok().map(|tip| tip.height);
    if arrival_tip.is_some_and(|tip| tip >= certificate.block_height) {
        let current = status(NodeOptions {
            data_dir: data_dir.to_owned(),
        })
        .map_err(|e| e.to_string())?;
        let ack = transport_already_applied_ack(
            data_dir,
            topology,
            &local_status.node_id,
            &envelope,
            &current,
        )
        .map_err(transport_pre_apply_error)?;
        return Ok(ack);
    }
    let inbox = write_transport_batch_payload(data_dir, &envelope)?;
    let apply_result = apply_transport_batch_with_timings(
        data_dir,
        &envelope.batch_kind,
        inbox.batch_file,
        inbox.certificate_file,
        None,
    );
    // A concurrent pull may already have filled the parent gap. Remember
    // the refused block itself, using the tip from *before* the attempt.
    if apply_result.is_err() {
        #[cfg(test)]
        catch_up_step(data_dir, "refused");
        nudge_certified_catch_up(data_dir, certificate.block_height, arrival_tip);
    }
    let state_after = status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .map_err(|error| format!("transport batch service post-apply status failed: {error}"))?;
    let ack = match apply_result {
        Ok(result) => {
            crate::validator_loop::note_tip_height_observed(data_dir, state_after.block_height);
            let storage_work = result
                .local_apply_breakdown
                .as_ref()
                .map(|timings| timings.storage_work.clone());
            let mut ack = transport_batch_ack(
                topology,
                &local_status.node_id,
                &envelope,
                &state_after,
                &result.receipts,
                storage_work,
            );
            if state_after.block_height != certificate.block_height {
                ack.certified_state = transport_already_applied_ack(
                    data_dir,
                    topology,
                    &local_status.node_id,
                    &envelope,
                    &state_after,
                )?
                .certified_state;
            }
            ack
        }
        // Release 6.4's duplicate checks; a conflicting duplicate keeps main's error code.
        Err(error) => {
            transport_batch_apply_error_ack(
                data_dir,
                topology,
                &local_status.node_id,
                &envelope,
                &state_after,
                &error,
            )?
        }
    };
    Ok(ack)
}

pub(super) fn apply_transport_batch(
    data_dir: &Path,
    batch_kind: &str,
    batch_file: PathBuf,
    certificate_file: Option<PathBuf>,
    replay_block_file: Option<PathBuf>,
) -> Result<Vec<Receipt>, String> {
    apply_transport_batch_with_timings(
        data_dir,
        batch_kind,
        batch_file,
        certificate_file,
        replay_block_file,
    )
    .map(|result| result.receipts)
}

pub(super) fn apply_transport_batch_with_timings(
    data_dir: &Path,
    batch_kind: &str,
    batch_file: PathBuf,
    certificate_file: Option<PathBuf>,
    replay_block_file: Option<PathBuf>,
) -> Result<TransportBatchApplyResult, String> {
    let _writing = validator_block_write(data_dir);
    #[cfg(test)]
    catch_up_step(data_dir, "writing");
    let options = ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file,
        certificate_file,
    };
    if batch_kind == "bridge" {
        postfiat_node::policy::check_bridge_at_tip(data_dir).map_err(|e| e.to_string())?;
    }
    let result = match batch_kind {
        "transparent" => apply_batch_with_replay(options, replay_block_file).map(|report| {
            TransportBatchApplyResult {
                receipts: report.receipts,
                local_apply_breakdown: Some(report.timings),
            }
        }),
        "governance" => {
            apply_governance_batch_with_replay(options, replay_block_file).map(|receipts| {
                TransportBatchApplyResult {
                    receipts,
                    local_apply_breakdown: None,
                }
            })
        }
        "shielded" => {
            apply_shielded_batch_with_replay(options, replay_block_file).map(|receipts| {
                TransportBatchApplyResult {
                    receipts,
                    local_apply_breakdown: None,
                }
            })
        }
        "bridge" => apply_bridge_batch_with_replay(options, replay_block_file).map(|receipts| {
            TransportBatchApplyResult {
                receipts,
                local_apply_breakdown: None,
            }
        }),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("transport batch kind `{batch_kind}` is not supported for apply"),
        )),
    };
    result.map_err(|error| error.to_string())
}

fn apply_transport_batch_with_verified_certificate_with_timings(
    data_dir: &Path,
    batch_kind: &str,
    batch_file: PathBuf,
    certificate_file: PathBuf,
    verified_certificate: VerifiedBlockCertificateFile,
) -> Result<TransportBatchApplyResult, String> {
    if batch_kind != "transparent" {
        return apply_transport_batch_with_timings(
            data_dir,
            batch_kind,
            batch_file,
            Some(certificate_file),
            None,
        );
    }
    let _writing = validator_block_write(data_dir);
    let options = ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file,
        certificate_file: Some(certificate_file),
    };
    apply_batch_with_verified_certificate_with_timings(options, verified_certificate)
        .map(|report| TransportBatchApplyResult {
            receipts: report.receipts,
            local_apply_breakdown: Some(report.timings),
        })
        .map_err(|error| error.to_string())
}

fn validate_transport_request_sender(
    peer: Option<&str>,
    auth: Option<&TransportEnvelopeAuth>,
    dir: &Path,
    topology: &NetworkTopology,
    frame: &FramedMessage,
    local: &str,
) -> Result<(), String> {
    if let Some(peer) = peer {
        if auth.is_some() || frame.from != peer || frame.to.as_deref() != Some(local) {
            return Err("request differs from authenticated validator session".into());
        }
        Ok(())
    } else {
        validate_transport_envelope_auth(auth, dir, topology, frame)
    }
}

fn transport_batch_send(
    data_dir: PathBuf,
    topology_file: PathBuf,
    to: String,
    batch_kind: Option<String>,
    batch_file: PathBuf,
    certificate_file: Option<PathBuf>,
    timeout_ms: u64,
) -> Result<TransportBatchSendReport, String> {
    let topology = read_topology_file(&topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .map_err(|error| format!("transport batch status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let peer = topology
        .peer(&to)
        .ok_or_else(|| format!("target node `{to}` is not in topology"))?;
    let batch_kind = batch_kind.unwrap_or_else(default_transport_batch_kind);
    validate_transport_batch_kind(&batch_kind)?;
    if certificate_file.is_none() {
        return Err(
            "transport batch send requires --certificate-file; uncertified service apply is disabled"
                .to_string(),
        );
    }
    let limit = transport_frame_limit(&data_dir);
    let payload_json = read_transport_payload_file(&batch_file, limit)?;
    serde_json::from_str::<serde_json::Value>(&payload_json)
        .map_err(|error| format!("transport batch payload is not valid JSON: {error}"))?;
    let certificate_json = certificate_file
        .as_ref()
        .map(|path| read_transport_payload_file(path, limit))
        .transpose()?;
    if let Some(certificate_json) = certificate_json.as_ref() {
        postfiat_node::check_transport_certificate(&data_dir, certificate_json)
            .map_err(|error| format!("transport batch certificate: {error}"))?;
    }
    let framed_payload =
        transport_batch_frame_payload(&payload_json, certificate_json.as_deref(), &batch_kind)?;
    let domain = network_domain_from_topology(&topology);
    let frame = frame_message(
        &domain,
        local_status.node_id.clone(),
        Some(to.clone()),
        TRANSPORT_BATCH_TOPIC,
        &framed_payload,
    )
    .map_err(|error| format!("transport batch frame failed: {error}"))?;
    let profile = limit != MAX_TRANSPORT_FRAME_BYTES;
    let use_session = if profile {
        // The committed block can remove one of its own signers. Its final
        // delivery uses the signed certified envelope since that recipient
        // can no longer establish a session as a member of the next roster.
        #[derive(serde::Deserialize)]
        struct CertificateHeight {
            block_height: u64,
        }
        let cert: CertificateHeight = serde_json::from_str(
            certificate_json
                .as_deref()
                .ok_or("missing block certificate")?,
        )
        .map_err(|e| e.to_string())?;
        let store = postfiat_storage::NodeStore::try_new(&data_dir).map_err(|e| e.to_string())?;
        let genesis = store.read_genesis().map_err(|e| e.to_string())?;
        let journal = store.read_governance().map_err(|e| e.to_string())?;
        let next = store
            .read_chain_tip()
            .map_err(|e| e.to_string())?
            .height
            .checked_add(1)
            .ok_or("height exhausted")?;
        let member_at = |h| {
            postfiat_node::cobalt_authority::effective_epoch(&genesis, &journal, h)
                .map(|epoch| epoch.members.iter().any(|m| m.validator_id == to))
        };
        if member_at(next)? {
            true
        } else if cert.block_height < next && member_at(cert.block_height)? {
            false
        } else {
            return Err("certified delivery recipient is outside the governing roster".into());
        }
    } else {
        false
    };
    let auth = if use_session {
        None
    } else {
        Some(sign_transport_envelope_auth(
            &data_dir,
            &topology,
            &local_status.node_id,
            &frame,
        )?)
    };
    let envelope = TransportBatchEnvelope {
        schema: TRANSPORT_BATCH_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        batch_kind: batch_kind.clone(),
        frame,
        auth,
        payload_json,
        certificate_json,
    };
    let peer_address = socket_address(&peer.host, peer.p2p_port);
    let exchange = || -> Result<String, String> {
        let stream = connect_transport_stream(&peer_address, timeout_ms, "transport batch dial")?;
        set_stream_timeout(&stream, timeout_ms)?;
        write_transport_frame_io(
            &mut standalone_transport_writer(&stream)?,
            &serde_json::to_string(&envelope).map_err(|e| e.to_string())?,
            limit,
        )
        .map_err(|e| e.to_string())?;
        // The peer acknowledges only after durable apply. Limit connect and write separately
        // so a slow verifier or a contended store does not trigger overlapping redeliveries.
        stream
            .set_read_timeout(Some(Duration::from_secs(90)))
            .map_err(|error| format!("transport batch apply timeout: {error}"))?;
        read_transport_line(&stream, "transport batch ack read")
    };
    #[cfg(feature = "new-devnet-accounts")]
    let exchange = || {
        if use_session {
            profile_transport_exchange(
                &data_dir,
                &topology,
                &local_status.node_id,
                &to,
                &peer_address,
                &serde_json::to_string(&envelope).map_err(|e| e.to_string())?,
                timeout_ms,
                None,
                limit,
                90_000,
            )
            .map(|r| r.0)
        } else {
            exchange()
        }
    };
    let line = exchange()?;
    let mut ack =
        certified_delivery_response(&line, &data_dir, &topology, &local_status, &to, &envelope)?;
    validate_transport_batch_ack(&ack, &topology, &local_status, &to, &envelope)?;
    bound_transport_hello_summary(&mut ack.state);
    if let Some(state) = &mut ack.certified_state {
        bound_transport_hello_summary(state);
    }
    if let Some(storage) = &mut ack.storage {
        for field in [
            &mut storage.schema,
            &mut storage.storage_format,
            &mut storage.storage_schema,
            &mut storage.backend,
            &mut storage.backend_version,
            &mut storage.generation,
            &mut storage.commitment_version,
            &mut storage.finalized_block_hash,
            &mut storage.finalized_state_root,
            &mut storage.ordered_history_accumulator,
            &mut storage.integrity_status,
        ]
        .into_iter()
        .chain(&mut storage.migration_packet_root)
        .chain(&mut storage.reason_code)
        {
            *field = transport_text(field, TRANSPORT_DETAIL_BYTES).to_owned();
        }
    }
    let sent = TransportBatchSummary {
        from: local_status.node_id.clone(),
        to: to.clone(),
        batch_kind: batch_kind.clone(),
        message_id: envelope.frame.message_id.clone(),
        payload_hash: envelope.frame.payload_hash.clone(),
        payload_len: envelope.frame.payload_len,
        certificate_attached: envelope.certificate_json.is_some(),
    };

    Ok(TransportBatchSendReport {
        schema: "postfiat-transport-batch-send-v1".to_string(),
        from: local_status.node_id,
        to,
        topology_id: topology.topology_id,
        peer_address,
        attempts: 1,
        max_attempts: 1,
        retry_backoff_ms: 0,
        retry_errors: Vec::new(),
        sent,
        ack,
        verified: true,
    })
}

/// Debug builds only: `POSTFIAT_TEST_LOCAL_APPLY_BUSY_AT_HEIGHT=<h>` fails
/// the local apply of a certified block at height `h` the way a held writer
/// lease does, so process tests can reach the failure deterministically.
fn local_apply_test_fault(height: u64) -> Result<(), String> {
    #[cfg(debug_assertions)]
    if std::env::var("POSTFIAT_TEST_LOCAL_APPLY_BUSY_AT_HEIGHT")
        .is_ok_and(|target| target.parse() == Ok(height))
    {
        return Err(format!(
            "storage_writer_busy: injected local apply fault at height {height}"
        ));
    }
    let _ = height;
    Ok(())
}

fn peer_retry_ms(base: u64, attempt: usize) -> u64 {
    base.saturating_mul(1u64 << attempt.saturating_sub(1).min(16))
        .min(30_000.max(base))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn transport_batch_send_with_retries(
    data_dir: PathBuf,
    topology_file: PathBuf,
    to: String,
    batch_kind: Option<String>,
    batch_file: PathBuf,
    certificate_file: Option<PathBuf>,
    timeout_ms: u64,
    send_retries: usize,
    retry_backoff_ms: u64,
) -> Result<TransportBatchSendReport, String> {
    if send_retries > MAX_TRANSPORT_SEND_RETRIES {
        return Err(format!(
            "--send-retries must be <= {MAX_TRANSPORT_SEND_RETRIES}"
        ));
    }
    let max_attempts = send_retries
        .checked_add(1)
        .ok_or_else(|| "transport batch send attempt count overflow".to_string())?;
    let mut retry_errors = Vec::with_capacity(send_retries);
    for attempt in 1..=max_attempts {
        match transport_batch_send(
            data_dir.clone(),
            topology_file.clone(),
            to.clone(),
            batch_kind.clone(),
            batch_file.clone(),
            certificate_file.clone(),
            timeout_ms,
        ) {
            Ok(mut report) => {
                report.attempts = attempt as u64;
                report.max_attempts = max_attempts as u64;
                report.retry_backoff_ms = retry_backoff_ms;
                report.retry_errors = retry_errors;
                return Ok(report);
            }
            Err(error) => {
                retry_errors.push(format!(
                    "attempt {attempt}: {}",
                    transport_text(&error, TRANSPORT_DETAIL_BYTES)
                ));
                if attempt == max_attempts {
                    return Err(format!(
                        "transport batch send to `{to}` failed after {max_attempts} attempts: {}",
                        retry_errors.join("; ")
                    ));
                }
                if retry_backoff_ms > 0 {
                    std::thread::sleep(Duration::from_millis(peer_retry_ms(
                        retry_backoff_ms,
                        attempt,
                    )));
                }
            }
        }
    }
    Err("transport batch send retry loop exited unexpectedly".to_string())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn transport_block_vote_listen(
    data_dir: PathBuf,
    topology_file: PathBuf,
    key_file: PathBuf,
    vote_dir: PathBuf,
    bind_host: Option<String>,
    max_requests: usize,
    timeout_ms: u64,
    require_signed_proposal: bool,
) -> Result<TransportBlockVoteListenReport, String> {
    if max_requests == 0 {
        return Err("--max-requests must be positive".to_string());
    }
    std::fs::create_dir_all(&vote_dir)
        .map_err(|error| format!("transport block vote directory create failed: {error}"))?;
    let topology = read_topology_file(&topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .map_err(|error| format!("transport block vote status failed: {error}"))?;
    let local_peer = topology
        .peer(&local_status.node_id)
        .ok_or_else(|| format!("local node `{}` is not in topology", local_status.node_id))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let bind_host = bind_host.unwrap_or_else(|| local_peer.host.clone());
    validate_controlled_transport_bind_host(&bind_host)?;
    let bind_address = socket_address(&bind_host, local_peer.p2p_port);
    let ready_file = transport_ready_file_from_env(
        TRANSPORT_BLOCK_VOTE_READY_FILE_ENV,
        "transport block vote listen",
    )?;
    if let Some(ready_file) = ready_file.as_ref() {
        clear_transport_ready_file(ready_file, "transport block vote listen")?;
    }
    let (listener, shielded_verifier_prewarm) = transport_startup_after_prewarm(
        || prewarm_shielded_verifier_cache_for_status("transport block vote listen", &local_status),
        || {
            TcpListener::bind(&bind_address).map_err(|error| {
                format!("transport block vote listen bind `{bind_address}` failed: {error}")
            })
        },
        |shielded_verifier_prewarm| {
            if let Some(ready_file) = ready_file.as_ref() {
                let ready_report = TransportBlockVoteListenReadyReport {
                    schema: "postfiat-transport-block-vote-listen-ready-v1",
                    node_id: &local_status.node_id,
                    topology_id: &topology.topology_id,
                    bind_address: &bind_address,
                    vote_dir: vote_dir.display().to_string(),
                    max_requests,
                    timeout_ms,
                    require_signed_proposal,
                    shielded_verifier_prewarm,
                };
                write_transport_ready_file(
                    &ready_file,
                    &ready_report,
                    "transport block vote listen",
                )?;
            }
            Ok(())
        },
    )?;
    let accepted = accept_transport_connections_bounded(
        &listener,
        max_requests,
        TRANSPORT_BLOCK_VOTE_LISTEN_MAX_IN_FLIGHT,
        timeout_ms,
        "transport block vote listen",
        {
            let data_dir = data_dir.clone();
            let key_file = key_file.clone();
            let vote_dir = vote_dir.clone();
            let topology = topology.clone();
            let local_status = local_status.clone();
            move |mut stream: TcpStream| {
                handle_transport_block_vote_connection(
                    &mut stream,
                    &data_dir,
                    &key_file,
                    &vote_dir,
                    &topology,
                    &local_status,
                    require_signed_proposal,
                )
            }
        },
    )?;

    Ok(TransportBlockVoteListenReport {
        schema: "postfiat-transport-block-vote-listen-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        bind_address,
        require_signed_proposal,
        shielded_verifier_prewarm,
        accepted,
        verified: true,
    })
}

/// Run the standalone vote listener with a bounded set of workers and
/// return its responses in connection order.
fn accept_transport_connections_bounded<T: Send + 'static>(
    listener: &TcpListener,
    max_requests: usize,
    max_in_flight: usize,
    timeout_ms: u64,
    context: &str,
    handle_connection: impl Fn(TcpStream) -> Result<T, String> + Send + Sync + 'static,
) -> Result<Vec<T>, String> {
    let handle_connection = Arc::new(handle_connection);
    let mut handles = Vec::new();
    let mut accepted = BTreeMap::new();
    let mut first_error = None;
    let mut collect = |(index, worker): (usize, thread::JoinHandle<Result<T, String>>)| match worker
        .join()
        .unwrap_or_else(|_| Err(format!("{context} worker thread panicked")))
    {
        Ok(value) => {
            accepted.insert(index, value);
        }
        Err(error) => {
            first_error.get_or_insert(error);
        }
    };
    let mut setup_error = None;
    for index in 0..max_requests {
        while handles.len() >= max_in_flight.max(1) {
            if let Some(done) = handles.iter().position(
                |(_, worker): &(usize, thread::JoinHandle<Result<T, String>>)| worker.is_finished(),
            ) {
                collect(handles.swap_remove(done));
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
        let (stream, _) = match listener.accept() {
            Ok(connection) => connection,
            Err(error) => {
                setup_error = Some(format!("{context} accept failed: {error}"));
                break;
            }
        };
        if let Err(error) = set_stream_timeout(&stream, timeout_ms) {
            setup_error = Some(error);
            break;
        }
        let handler = Arc::clone(&handle_connection);
        match thread::Builder::new().spawn(move || handler(stream)) {
            Ok(worker) => handles.push((index, worker)),
            Err(error) => {
                setup_error = Some(format!("{context} worker setup failed: {error}"));
                break;
            }
        }
    }
    for worker in handles {
        collect(worker);
    }
    match first_error.or(setup_error) {
        Some(error) => Err(error),
        None => Ok(accepted.into_values().collect()),
    }
}

/// File mode: the session hello is given only the data directory; while the
/// guard lives it signs with `key_file`, the vote key the command was given.
/// With a socket signer for the data directory or at `key_file` nothing is
/// registered: the socket signs.
pub(super) fn register_session_vote_key(
    data_dir: &Path,
    key_file: &Path,
) -> Result<Option<postfiat_node::ValidatorKeyFileRegistration>, String> {
    if postfiat_node::registered_validator_signer_for_data_dir(data_dir).is_some()
        || postfiat_node::registered_socket_signer(key_file).is_some()
    {
        return Ok(None);
    }
    postfiat_node::register_validator_key_file_for_data_dir(data_dir, key_file)
        .map(Some)
        .map_err(|error| format!("session vote key registration failed: {error}"))
}

pub(super) struct TransportValidatorServeProcessGuards {
    _signer_registration: Option<postfiat_node::SocketSignerRegistration>,
    #[cfg(target_os = "linux")]
    _receipt_reader: Option<postfiat_node::validator_receipt_reader::Service>,
}

/// Resets the shutdown flag, installs signal handlers, registers the separate
/// finality signer socket (when used), and starts the Linux receipt reader
/// once for the lifetime of a validator process.
pub(super) fn prepare_transport_validator_serve_process(
    data_dir: &Path,
    signer_socket: Option<&Path>,
) -> Result<TransportValidatorServeProcessGuards, String> {
    TRANSPORT_VALIDATOR_SHUTDOWN_REQUESTED.store(false, Ordering::Release);
    install_transport_validator_signal_handlers()?;
    // `--finality-signer-socket`: before anything is served the signer must
    // answer and hold the validator's registered key. The registration maps
    // the socket path (`key_file` here) and the data directory to the
    // signer, so block votes, proposals, consensus-v2 votes and envelope
    // authentication all sign through it, and lives until the service stops.
    let signer_registration = match signer_socket {
        Some(socket) => {
            // Read-only, as rpc-serve: nothing is written before the signer
            // has answered.
            let local_status = status(NodeOptions {
                data_dir: data_dir.to_path_buf(),
            })
            .map_err(|error| format!("transport validator service status failed: {error}"))?;
            Some(
                postfiat_node::register_validator_signer_socket(
                    socket,
                    data_dir,
                    &local_status.node_id,
                    postfiat_node::validator_signer_client_deadline(),
                    postfiat_node::validator_signer_register_patience(),
                )
                .map_err(|error| format!("transport validator signer refused: {error}"))?,
            )
        }
        None => None,
    };
    #[cfg(target_os = "linux")]
    let receipt_reader = match postfiat_node::validator_receipt_reader::Service::start(data_dir) {
        Ok(service) => Some(service),
        Err(error) => {
            eprintln!("validator receipt reader unavailable: {error}");
            None
        }
    };
    Ok(TransportValidatorServeProcessGuards {
        _signer_registration: signer_registration,
        #[cfg(target_os = "linux")]
        _receipt_reader: receipt_reader,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn transport_validator_serve(
    data_dir: PathBuf,
    topology_file: PathBuf,
    key_file: PathBuf,
    vote_dir: PathBuf,
    bind_host: Option<String>,
    max_connections: usize,
    timeout_ms: u64,
    event_log: Option<PathBuf>,
    require_signed_proposal: bool,
    signer_socket: Option<PathBuf>,
) -> Result<TransportValidatorServeReport, String> {
    announce_validator_session_hello(event_log.as_deref())?;
    announce_attendance_relay_setting(event_log.as_deref())?;
    let _guards = prepare_transport_validator_serve_process(&data_dir, signer_socket.as_deref())?;
    transport_validator_serve_inner(
        data_dir,
        topology_file,
        key_file,
        vote_dir,
        bind_host,
        max_connections,
        timeout_ms,
        event_log,
        require_signed_proposal,
        None,
        // A validator coming back pulls the blocks it missed before it votes.
        true,
        &mut None,
        &TRANSPORT_VALIDATOR_SHUTDOWN_REQUESTED,
    )
}

/// Checks `POSTFIAT_VALIDATOR_SESSION_HELLO` at start, so a bad value stops
/// the node, and writes the value in force to stderr and the event log. Each
/// handshake reads the setting again.
pub(super) fn announce_validator_session_hello(event_log: Option<&Path>) -> Result<(), String> {
    #[cfg(feature = "new-devnet-accounts")]
    {
        let mode = transport_session::HelloMode::from_env()?;
        let sends = mode.sends().hello();
        eprintln!(
            "INFO validator session hello setting={} sends={sends}",
            mode.name()
        );
        if let Some(path) = event_log {
            write_event_log_line(
                &mut open_transport_event_log(path)?,
                &serde_json::json!({
                    "schema": "postfiat-validator-session-hello-setting-v1",
                    "setting": mode.name(),
                    "sends": sends,
                    "accepts_v1": mode.accepts(transport_session::Version::V1),
                    "unix_ms": std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis()),
                }),
            )?;
        }
    }
    #[cfg(not(feature = "new-devnet-accounts"))]
    let _ = event_log;
    Ok(())
}

/// Reads `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY` once, where the process starts
/// and before any thread or socket, and writes the value in force to stderr
/// and the event log.
pub(super) fn announce_attendance_relay_setting(event_log: Option<&Path>) -> Result<(), String> {
    let relay = announce_attendance_relay(std::env::var(ATTENDANCE_RELAY_ENV))?;
    if let Some(path) = event_log {
        write_event_log_line(
            &mut open_transport_event_log(path)?,
            &serde_json::json!({
                "schema": "postfiat-validator-attendance-relay-setting-v1",
                "setting": relay.name(),
                "unix_ms": std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis()),
            }),
        )?;
    }
    Ok(())
}

/// The process-wide stop flag SIGTERM and SIGINT set for
/// `transport-validator-serve`; the validator block loop stops on it too.
pub(super) fn transport_validator_shutdown_flag() -> &'static std::sync::atomic::AtomicBool {
    &TRANSPORT_VALIDATOR_SHUTDOWN_REQUESTED
}

#[allow(clippy::too_many_arguments)]
pub(super) fn transport_validator_serve_inner(
    data_dir: PathBuf,
    topology_file: PathBuf,
    key_file: PathBuf,
    vote_dir: PathBuf,
    bind_host: Option<String>,
    max_connections: usize,
    timeout_ms: u64,
    event_log: Option<PathBuf>,
    require_signed_proposal: bool,
    prewarmed_for_test: Option<TransportShieldedVerifierPrewarmReport>,
    catch_up_on_start: bool,
    pass_listener: &mut Option<TcpListener>,
    shutdown_signal: &std::sync::atomic::AtomicBool,
) -> Result<TransportValidatorServeReport, String> {
    if max_connections == 0 {
        return Err("--max-connections must be positive".to_string());
    }
    std::fs::create_dir_all(&vote_dir)
        .map_err(|error| format!("transport validator vote directory create failed: {error}"))?;
    let topology = read_topology_file(&topology_file)?;
    let local_status = run_once(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .map_err(|error| format!("transport validator service status failed: {error}"))?;
    let local_peer = topology
        .peer(&local_status.node_id)
        .ok_or_else(|| format!("local node `{}` is not in topology", local_status.node_id))?;
    validate_status_matches_topology(&local_status, &topology)?;
    check_attendance_relay_fits_chain(
        attendance_relay_mode(),
        &data_dir,
        &topology,
        &local_status.node_id,
    )?;
    let bind_host = bind_host.unwrap_or_else(|| local_peer.host.clone());
    validate_controlled_transport_bind_host(&bind_host)?;
    let bind_address = socket_address(&bind_host, local_peer.p2p_port);
    let event_log_path = event_log.clone();
    let event_writer = event_log
        .as_ref()
        .map(|path| open_transport_event_log(path))
        .transpose()?;
    let ready_file = transport_ready_file_from_env(
        TRANSPORT_VALIDATOR_READY_FILE_ENV,
        "transport validator service",
    )?;
    if let Some(ready_file) = ready_file.as_ref() {
        clear_transport_ready_file(ready_file, "transport validator service")?;
    }
    let event_writer = Arc::new(Mutex::new(event_writer));
    #[cfg(feature = "new-devnet-accounts")]
    validator_session_event_sinks()
        .lock()
        .map_err(|_| "validator session event sinks poisoned")?
        .insert(data_dir.clone(), Arc::clone(&event_writer));
    // Pull catch-up runs beside the service and stops with it.
    let _catch_up_worker = ValidatorCatchUpWorker::start(
        data_dir.clone(),
        topology.clone(),
        local_status.node_id.clone(),
        vote_dir.join("catch-up"),
        timeout_ms,
        catch_up_on_start,
    )?;
    let shared_state = Arc::new(Mutex::new(TransportValidatorServeSharedState {
        identity_status: Some(local_status.clone()),
        ..Default::default()
    }));
    let active_streams: ActiveTransportStreams = Default::default();
    let mut validators_by_address = BTreeMap::new();
    for peer in &topology.peers {
        // Resolve the configured endpoint once per pass. A host which has no
        // current DNS answer can still use the other-address budget.
        let addresses: BTreeSet<_> = (peer.host.as_str(), peer.p2p_port)
            .to_socket_addrs()
            .into_iter()
            .flatten()
            .map(|addr| addr.ip().to_canonical())
            .collect();
        for address in addresses {
            *validators_by_address.entry(address).or_insert(0usize) += 1;
        }
    }
    let permits = |count| Arc::new((Mutex::new(count), Condvar::new()));
    let group_pools = [0, 1].map(|members| {
        let slots = transport_address_limits(members, topology.peers.len()).group_slots;
        (
            permits(slots),
            permits(slots.min(max_connections)),
            [permits(2), permits(2)],
        )
    });

    // Set once this pass accepts no more: connections waiting for their next
    // request close, requests already read are answered.
    let pass_ending = Arc::new(OnceLock::new());
    // Set on a real shutdown: a request waiting for a slot then stops waiting
    // and is refused as `connection` (recorded and logged; usually not
    // delivered, as its stream is shut down in the same step).
    let shutting_down = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut refused_streams = std::collections::VecDeque::<(Instant, TcpStream)>::new();
    let mut handles: Vec<thread::JoinHandle<Result<(), String>>> = Vec::new();
    let (listener, shielded_verifier_prewarm) = transport_startup_after_prewarm(
        || match prewarmed_for_test {
            Some(report) => Ok(report),
            None => prewarm_shielded_verifier_cache_for_status(
                "transport validator service",
                &local_status,
            ),
        },
        || {
            let listener = match pass_listener {
                Some(listener) => listener,
                None => {
                    pass_listener.insert(TcpListener::bind(&bind_address).map_err(|error| {
                        format!("transport validator service bind `{bind_address}` failed: {error}")
                    })?)
                }
            };
            listener.set_nonblocking(true).map_err(|error| {
                format!("transport validator nonblocking accept failed: {error}")
            })?;
            Ok(listener)
        },
        |shielded_verifier_prewarm| {
            if let Some(ready_file) = ready_file.as_ref() {
                let ready_report = TransportValidatorServeReadyReport {
                    schema: "postfiat-transport-validator-serve-ready-v1",
                    node_id: &local_status.node_id,
                    topology_id: &topology.topology_id,
                    bind_address: &bind_address,
                    vote_dir: vote_dir.display().to_string(),
                    max_connections,
                    max_in_flight: TRANSPORT_VALIDATOR_MAX_IN_FLIGHT.min(max_connections),
                    max_open_connections: TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS,
                    idle_close_ms: TRANSPORT_VALIDATOR_IDLE_CLOSE_MS.min(timeout_ms),
                    max_requests_per_connection: TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION,
                    retained_summary_limit: TRANSPORT_VALIDATOR_RETAINED_SUMMARY_LIMIT,
                    timeout_ms,
                    require_signed_proposal,
                    remote_proposal_routing: true,
                    shielded_verifier_prewarm,
                };
                write_transport_ready_file(
                    &ready_file,
                    &ready_report,
                    "transport validator service",
                )?;
            }
            Ok(())
        },
    )?;
    let mut was_shutdown = false;
    // `--max-connections` counts the connections this pass takes; refused
    // ones (over the open cap, no thread) are counted apart, as rejections,
    // and do not end the pass. Each accepted socket has its own index.
    let mut connection_index = 0u64;
    let mut first_error = None;
    let mut connection_count = 0;
    let mut first_refusal = None;
    while connection_count < max_connections as u64 {
        let mut index = 0;
        while index < handles.len() {
            if handles[index].is_finished() {
                if let Err(error) = join_transport_worker(
                    handles.swap_remove(index),
                    shutdown_signal.load(Ordering::Acquire),
                ) {
                    first_error.get_or_insert(error);
                }
            } else {
                index += 1;
            }
        }
        was_shutdown = shutdown_signal.load(Ordering::Acquire);
        if was_shutdown || first_error.is_some() {
            break;
        }
        let (stream, peer) =
            match accept_transport_validator_connection(listener, &mut refused_streams) {
                Ok(Some(connection)) => connection,
                Ok(None) => {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(error) => {
                    first_error = Some(format!(
                        "transport validator service accept failed: {error}"
                    ));
                    break;
                }
            };
        connection_index += 1;
        let address = peer.ip().to_canonical();
        let members = validators_by_address.get(&address).copied().unwrap_or(0);
        let known = members != 0;
        let limits = transport_address_limits(members, topology.peers.len());
        let (frame_slots, in_flight_slots, priority_slots) = &group_pools[usize::from(known)];
        let (open_now, address_count, address_slots) = {
            let active = active_streams.lock().unwrap_or_else(|e| e.into_inner());
            let mut same_address = active.values().filter(|item| item.address == address);
            let first = same_address.next();
            let count = usize::from(first.is_some()) + same_address.count();
            (
                active.values().filter(|item| item.known == known).count(),
                count,
                first.map(|item| {
                    (
                        Arc::clone(&item.request_slots),
                        Arc::clone(&item.frame_slots),
                    )
                }),
            )
        };
        if open_now >= limits.group_connections || address_count >= limits.address_connections {
            let (count, limit) = if address_count >= limits.address_connections {
                (address_count, limits.address_connections)
            } else {
                (open_now, limits.group_connections)
            };
            let detail = format!("transport validator service refused the connection: {count} connections open, the limit is {limit}; connect again later");
            if let Some(refused) = refuse_transport_validator_connection(
                stream,
                &topology,
                &shared_state,
                &mut first_refusal,
                connection_index,
                detail,
            ) {
                refused_streams.push_back((Instant::now(), refused));
            }
            continue;
        }
        if stream.set_nonblocking(false).is_err()
            || set_stream_timeout(&stream, timeout_ms).is_err()
        {
            continue;
        }
        let Ok(shutdown_stream) = clone_transport_shutdown_stream(&stream) else {
            continue;
        };
        let (address_slots, address_frame_slots) = address_slots
            .unwrap_or_else(|| (permits(limits.address_slots), permits(limits.address_slots)));
        active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                connection_index,
                ActiveTransportConnection {
                    address,
                    known,
                    stream: shutdown_stream,
                    request_slots: Arc::clone(&address_slots),
                    frame_slots: Arc::clone(&address_frame_slots),
                },
            );
        let data_dir_for_thread = data_dir.clone();
        let key_file_for_thread = key_file.clone();
        let vote_dir_for_thread = vote_dir.clone();
        let topology_for_thread = topology.clone();
        let event_writer_for_thread = Arc::clone(&event_writer);
        let shared_state_for_thread = Arc::clone(&shared_state);
        let active_streams_for_thread = Arc::clone(&active_streams);
        let request_slots = TransportValidatorRequestSlots {
            slots: Arc::clone(in_flight_slots),
            priority_slots: priority_slots.clone(),
            frame_slots: Arc::clone(frame_slots),
            address_slots,
            address_frame_slots,
            pass_ending: Arc::clone(&pass_ending),
            shutting_down: Arc::clone(&shutting_down),
            idle_close_ms: TRANSPORT_VALIDATOR_IDLE_CLOSE_MS,
            request_timeout_ms: timeout_ms,
        };
        let spawned = transport_validator_connection_thread().spawn(move || {
            let _connection = TransportValidatorOpenConnection {
                streams: active_streams_for_thread,
                index: connection_index,
            };
            handle_transport_validator_connection(
                stream,
                data_dir_for_thread,
                key_file_for_thread,
                vote_dir_for_thread,
                topology_for_thread,
                event_writer_for_thread,
                shared_state_for_thread,
                connection_index,
                require_signed_proposal,
                &request_slots,
            )
        });
        match spawned {
            Ok(handle) => {
                handles.push(handle);
                connection_count += 1;
            }
            // The system refused a thread (the unit's `TasksMax`, memory):
            // the peer gets a `connection` rejection and the service runs on.
            Err(error) => {
                let unserved = active_streams
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&connection_index);
                if let Some(unserved) = unserved {
                    if let Some(refused) = refuse_transport_validator_connection(
                        unserved.stream,
                        &topology,
                        &shared_state,
                        &mut first_refusal,
                        connection_index,
                        format!(
                            "transport validator service could not start a thread for the \
                             connection: {error}; connect again later"
                        ),
                    ) {
                        refused_streams.push_back((Instant::now(), refused));
                    }
                }
            }
        }
    }
    // A pass end bounds socket I/O. Admitted work can still acquire a slot,
    // apply a batch, and send its answer. Only a service shutdown cancels it.
    pass_ending.get_or_init(Instant::now);
    refused_streams.clear();
    while handles.iter().any(|handle| !handle.is_finished()) {
        if first_error.is_some() || shutdown_signal.load(Ordering::Acquire) {
            was_shutdown = true;
            shutting_down.store(true, Ordering::Release);
            for stream in active_streams
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
            {
                let _ = stream.stream.shutdown(std::net::Shutdown::Both);
            }
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    for handle in handles {
        if let Err(error) = join_transport_worker(handle, was_shutdown) {
            first_error.get_or_insert(error);
        }
    }
    if let Some(rejection) = first_refusal {
        write_transport_validator_event(
            &mut *event_writer
                .lock()
                .map_err(|_| "transport event log lock poisoned".to_string())?,
            &local_status,
            &topology,
            rejection.connection_index,
            "connection",
            None,
            None,
            None,
            None,
            Some(rejection),
        )?;
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    let mut shared_state = shared_state
        .lock()
        .map_err(|_| "transport validator service summary lock poisoned".to_string())?;
    let accepted_batch_count = shared_state.accepted_batch_count;
    let accepted_block_vote_count = shared_state.accepted_block_vote_count;
    let accepted_block_proposal_count = shared_state.accepted_block_proposal_count;
    let accepted_health_count = shared_state.accepted_health_count;
    let rejected_count = shared_state.rejected_count;
    let retained_summary_count = shared_state.retained_summary_count;
    let summaries_truncated = shared_state.summaries_truncated;
    let batch_acks = std::mem::take(&mut shared_state.batch_acks);
    let block_vote_responses = std::mem::take(&mut shared_state.block_vote_responses);
    let block_proposal_responses = std::mem::take(&mut shared_state.block_proposal_responses);
    let health_responses = std::mem::take(&mut shared_state.health_responses);
    let rejected = std::mem::take(&mut shared_state.rejected);

    Ok(TransportValidatorServeReport {
        schema: "postfiat-transport-validator-serve-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        bind_address,
        event_log: event_log_path.map(|path| path.display().to_string()),
        require_signed_proposal,
        shielded_verifier_prewarm,
        connection_count,
        max_in_flight: TRANSPORT_VALIDATOR_MAX_IN_FLIGHT.min(max_connections),
        max_requests_per_connection: TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION,
        retained_summary_limit: TRANSPORT_VALIDATOR_RETAINED_SUMMARY_LIMIT,
        retained_summary_count,
        summaries_truncated,
        accepted_batch_count,
        accepted_block_vote_count,
        accepted_block_proposal_count,
        accepted_health_count,
        rejected_count,
        batch_acks,
        block_vote_responses,
        block_proposal_responses,
        health_responses,
        rejected,
        verified: true,
    })
}

#[cfg(test)]
thread_local! {
    /// Stack size a test asks for the connection threads of a service run on
    /// this thread; an impossible size makes every spawn fail.
    static CONNECTION_THREAD_STACK_BYTES_FOR_TEST: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// Bytes written to `stream` that its peer has not acknowledged yet (Linux
/// `SIOCOUTQ`): a change shows an answer write still moving. `None` where the
/// system does not tell; a blocked write then counts as stalled.
fn transport_stream_unsent_bytes(stream: &TcpStream) -> Option<i64> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let mut unsent: libc::c_int = 0;
        // SAFETY: TIOCOUTQ (SIOCOUTQ on a socket) writes one int to `unsent`.
        let result = unsafe { libc::ioctl(stream.as_raw_fd(), libc::TIOCOUTQ, &mut unsent) };
        (result == 0).then_some(i64::from(unsent))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = stream;
        None
    }
}

#[cfg(test)]
thread_local! {
    /// Outgoing request threads a test lets start on this thread; every
    /// later one fails as if the system refused it.
    pub(super) static CLIENT_THREADS_LEFT_FOR_TEST: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// Builder of an outgoing vote or clock-field request thread.
fn transport_client_thread() -> thread::Builder {
    let builder = thread::Builder::new();
    #[cfg(test)]
    let left = CLIENT_THREADS_LEFT_FOR_TEST.with(|left| {
        let now = left.get();
        left.set(now.map(|now| now.saturating_sub(1)));
        now
    });
    #[cfg(test)]
    let builder = match left {
        Some(0) => builder.stack_size(usize::MAX / 2),
        _ => builder,
    };
    builder
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_SHUTDOWN_CLONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn clone_transport_shutdown_stream(stream: &TcpStream) -> std::io::Result<TcpStream> {
    #[cfg(test)]
    if FAIL_NEXT_SHUTDOWN_CLONE.with(|fail| fail.replace(false)) {
        return Err(std::io::Error::other("test socket setup"));
    }
    stream.try_clone()
}

fn transport_validator_connection_thread() -> thread::Builder {
    let builder = thread::Builder::new();
    #[cfg(test)]
    let builder = match CONNECTION_THREAD_STACK_BYTES_FOR_TEST.with(std::cell::Cell::get) {
        Some(bytes) => builder.stack_size(bytes),
        None => builder,
    };
    builder
}

/// Counts one open connection of the validator service until its handler ends.
struct TransportValidatorOpenConnection {
    streams: ActiveTransportStreams,
    index: u64,
}

impl Drop for TransportValidatorOpenConnection {
    fn drop(&mut self) {
        self.streams
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.index);
    }
}

/// What a connection handler needs to hold a request slot only while it
/// answers a request (N13).
struct TransportValidatorRequestSlots {
    priority_slots: [RequestPermits; 2],
    frame_slots: RequestPermits,
    address_slots: RequestPermits,
    address_frame_slots: RequestPermits,
    slots: Arc<(Mutex<usize>, Condvar)>,
    pass_ending: Arc<OnceLock<Instant>>,
    shutting_down: Arc<std::sync::atomic::AtomicBool>,
    idle_close_ms: u64,
    request_timeout_ms: u64,
}

/// Waits for the first byte of the next request on an open connection, at
/// most `idle_close_ms`, then sets `--timeout-ms` per read or write call
/// (`read_transport_validator_request` bounds the whole read). Once the pass
/// ends, a connection that has been answered closes at its next poll; a new
/// connection still gets to send its first request unless it has sent nothing
/// for `TRANSPORT_VALIDATOR_PASS_END_STALL_MS`. An idle or ending connection
/// returns the error the read would have returned, so the caller closes it.
/// A validator session connection waits
/// `TRANSPORT_VALIDATOR_SESSION_IDLE_CLOSE_MS` instead, so it outlives rounds,
/// from its first sealed request after the hello on; a connection that sent a
/// hello but no request keeps the plain limit.
fn wait_for_transport_validator_request(
    stream: &TcpStream,
    request_slots: &TransportValidatorRequestSlots,
    first_request: bool,
    session_open: bool,
) -> Result<(), String> {
    let stall = Duration::from_millis(TRANSPORT_VALIDATOR_PASS_END_STALL_MS);
    let idle_close = Duration::from_millis(if session_open {
        TRANSPORT_VALIDATOR_SESSION_IDLE_CLOSE_MS
    } else {
        request_slots
            .idle_close_ms
            .min(request_slots.request_timeout_ms)
            .max(1)
    });
    let poll = Duration::from_millis(TRANSPORT_VALIDATOR_IDLE_POLL_MS).min(idle_close);
    stream
        .set_read_timeout(Some(poll))
        .map_err(|error| format!("transport set read timeout failed: {error}"))?;
    let started = Instant::now();
    let mut first_byte = [0u8; 1];
    loop {
        if started.elapsed() >= idle_close {
            return Err("transport validator service read timed out".to_owned());
        }
        match stream.peek(&mut first_byte) {
            Ok(0) => {
                return Err("transport validator service read returned empty frame".to_string())
            }
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if started.elapsed() >= idle_close
                    || (request_slots.pass_ending.get().is_some()
                        && (!first_request || started.elapsed() >= stall))
                {
                    return Err(format!("transport validator service read failed: {error}"));
                }
            }
            Err(error) => {
                return Err(format!("transport validator service read failed: {error}"));
            }
        }
    }
    set_stream_timeout(stream, request_slots.request_timeout_ms)
}

/// The frame read budget starts at the first byte, including time waiting
/// for a frame buffer. Answer admission uses a separate set of permits.
fn read_transport_validator_request(
    stream: &TcpStream,
    max_bytes: u64,
    request_slots: &TransportValidatorRequestSlots,
    deadline: Instant,
) -> Result<String, String> {
    let reader = TransportValidatorRequestReader {
        stop: None,
        stream,
        deadline,
        pass_ending: &request_slots.pass_ending,
        last_byte: Instant::now(),
        idle_close: Duration::from_millis(
            request_slots
                .idle_close_ms
                .min(request_slots.request_timeout_ms)
                .max(1),
        ),
    };
    let line = read_transport_line_from(reader, "transport validator service read", max_bytes)
        .map_err(TransportLineReadError::into_message);
    // A request read in full is processed or rejected, not replaced by a
    // failed timeout reset (a reset socket gives EINVAL on macOS): the stream
    // keeps the write timeout set before the read, and the answer write then
    // fails on its own.
    let _ = set_stream_timeout(stream, request_slots.request_timeout_ms);
    line
}

pub(super) struct TransportValidatorRequestReader<'a> {
    stop: Option<&'a std::sync::atomic::AtomicBool>,
    stream: &'a TcpStream,
    deadline: Instant,
    pass_ending: &'a OnceLock<Instant>,
    last_byte: Instant,
    /// A request that moves no byte for this long is cut, also outside a pass
    /// end, so a connection that sends a byte and stops frees its place.
    idle_close: Duration,
}

impl std::io::Read for TransportValidatorRequestReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let poll = Duration::from_millis(TRANSPORT_VALIDATOR_IDLE_POLL_MS);
        let stall = Duration::from_millis(TRANSPORT_VALIDATOR_PASS_END_STALL_MS);
        loop {
            if self.stop.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionAborted,
                    "transport worker stopped",
                ));
            }
            if self.pass_ending.get().is_some() && self.last_byte.elapsed() >= stall {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the request stalled after the pass end (timed out)",
                ));
            }
            if self.last_byte.elapsed() >= self.idle_close {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the request moved no byte for the idle window (timed out)",
                ));
            }
            let deadline = frame_permit_deadline(self.deadline, self.pass_ending);
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the request was not complete at its deadline (timed out)",
                ));
            }
            self.stream.set_read_timeout(Some(remaining.min(poll)))?;
            let mut stream = self.stream;
            match stream.read(buffer) {
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::Interrupted
                    ) => {}
                Ok(count) if count > 0 => {
                    self.last_byte = Instant::now();
                    if self.last_byte >= frame_permit_deadline(deadline, self.pass_ending) {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "transport frame timed out",
                        ));
                    }
                    return Ok(count);
                }
                other => return other,
            }
        }
    }
}

struct WriteAfterStoreRelease<W, L> {
    socket: W,
    lease: Option<L>,
}

impl<W: std::io::Write, L> std::io::Write for WriteAfterStoreRelease<W, L> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        drop(self.lease.take());
        self.socket.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        drop(self.lease.take());
        self.socket.flush()
    }
}

/// The write budget starts at the first answer byte. Time spent waiting for
/// a slot, validating or applying a batch cannot consume the peer's I/O budget.
pub(super) struct TransportValidatorAnswerWriter<'a> {
    stream: &'a TcpStream,
    pass_ending: &'a OnceLock<Instant>,
    timeout: Duration,
    started: Option<Instant>,
    /// Set when a write or flush fails: the peer then misses all or part of
    /// the answer, and a session must not read the next request.
    failed: Option<&'a std::cell::Cell<bool>>,
}

static STANDALONE_PASS: OnceLock<Instant> = OnceLock::new();

pub(super) fn standalone_transport_writer(
    stream: &TcpStream,
) -> Result<TransportValidatorAnswerWriter<'_>, String> {
    Ok(TransportValidatorAnswerWriter {
        stream,
        pass_ending: &STANDALONE_PASS,
        started: None,
        failed: None,
        timeout: stream
            .write_timeout()
            .map_err(|e| e.to_string())?
            .unwrap_or(Duration::from_millis(
                TRANSPORT_VALIDATOR_PASS_END_HARD_LIMIT_MS,
            )),
    })
}

pub(super) fn standalone_transport_reader<'a>(
    stream: &'a TcpStream,
    timeout: Option<Duration>,
    phase_deadline: Option<Instant>,
    stop: Option<&'a std::sync::atomic::AtomicBool>,
) -> TransportValidatorRequestReader<'a> {
    // Certified delivery allows time for durable apply before the ACK.
    let hard = Duration::from_secs(90);
    let budget = timeout.unwrap_or(hard).min(hard);
    let now = Instant::now();
    let deadline = now + budget;
    TransportValidatorRequestReader {
        stop,
        stream,
        deadline: phase_deadline.map_or(deadline, |phase| phase.min(deadline)),
        pass_ending: &STANDALONE_PASS,
        last_byte: now,
        idle_close: budget,
    }
}

fn read_standalone_transport_frame(
    stream: &TcpStream,
    context: &str,
    limit: u64,
) -> Result<String, String> {
    let end = Instant::now() + Duration::from_millis(TRANSPORT_VALIDATOR_IDLE_CLOSE_MS);
    read_transport_line_with_limit(stream, context, Some(end), None, limit)
        .map_err(TransportLineReadError::into_message)
}

fn transport_write_deadline(
    started: Instant,
    progress: Instant,
    timeout: Duration,
    pass_end: Option<Instant>,
) -> Instant {
    let hard = Duration::from_millis(TRANSPORT_VALIDATOR_PASS_END_HARD_LIMIT_MS);
    let no_progress = Duration::from_millis(TRANSPORT_VALIDATOR_WRITE_PROGRESS_MS);
    let deadline = (started + timeout.min(hard)).min(progress + no_progress);
    pass_end.map_or(deadline, |end| deadline.min(end + hard))
}

#[derive(Clone, Copy)]
struct TransportAddressLimits {
    group_connections: usize,
    group_slots: usize,
    address_connections: usize,
    address_slots: usize,
}

fn transport_address_limits(members: usize, validators: usize) -> TransportAddressLimits {
    const OTHER_CONNECTIONS: usize = 16;
    const OTHER_SLOTS: usize = 2;
    if members == 0 {
        return TransportAddressLimits {
            group_connections: OTHER_CONNECTIONS,
            group_slots: OTHER_SLOTS,
            address_connections: 4,
            address_slots: 1,
        };
    }
    let connections = TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS - OTHER_CONNECTIONS;
    let slots = TRANSPORT_VALIDATOR_MAX_IN_FLIGHT - OTHER_SLOTS;
    let share = |total: usize, per_member: usize| {
        (total.saturating_mul(members) / validators.max(1))
            .clamp(1, total)
            .min(per_member.saturating_mul(members))
    };
    TransportAddressLimits {
        group_connections: connections,
        group_slots: slots,
        address_connections: share(connections, 32),
        address_slots: share(slots, if members == validators { 4 } else { 2 }),
    }
}

fn frame_permit_deadline(deadline: Instant, pass_ending: &OnceLock<Instant>) -> Instant {
    pass_ending.get().map_or(deadline, |end| {
        deadline.min(*end + Duration::from_millis(TRANSPORT_VALIDATOR_PASS_END_HARD_LIMIT_MS))
    })
}

const TRANSPORT_INBOUND_FRAME_READ_CAP_MS: u64 = 10_000;

fn transport_frame_read_budget(timeout_ms: u64) -> Duration {
    Duration::from_millis(timeout_ms.clamp(1, TRANSPORT_INBOUND_FRAME_READ_CAP_MS))
}

impl std::io::Write for TransportValidatorAnswerWriter<'_> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let written = self.write_answer(buffer);
        self.note_failure(written.is_err());
        written
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let flushed = self.flush_answer();
        self.note_failure(flushed.is_err());
        flushed
    }
}

impl TransportValidatorAnswerWriter<'_> {
    fn note_failure(&self, failed: bool) {
        if let (true, Some(flag)) = (failed, self.failed) {
            flag.set(true);
        }
    }

    fn write_answer(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let started = *self.started.get_or_insert_with(Instant::now);
        let poll = Duration::from_millis(TRANSPORT_VALIDATOR_IDLE_POLL_MS);
        let mut progress = Instant::now();
        let mut unsent = transport_stream_unsent_bytes(self.stream);
        loop {
            let deadline = transport_write_deadline(
                started,
                progress,
                self.timeout,
                self.pass_ending.get().copied(),
            );
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                // After the common drain deadline, deliver ready answers with
                // immediate writes only. This includes work completed after drain.
                if self.pass_ending.get().is_some_and(|end| {
                    end.elapsed()
                        >= Duration::from_millis(TRANSPORT_VALIDATOR_PASS_END_HARD_LIMIT_MS)
                }) {
                    self.stream.set_nonblocking(true)?;
                    if let Ok(count) = (&*self.stream).write(buffer) {
                        return Ok(count);
                    }
                }
                let _ = self.stream.shutdown(std::net::Shutdown::Write);
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "transport answer write timed out",
                ));
            }
            self.stream.set_write_timeout(Some(remaining.min(poll)))?;
            let mut stream = self.stream;
            match stream.write(buffer) {
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    // On Linux a write can remain blocked while the peer is
                    // acknowledging data already queued in the socket.
                    let queued = transport_stream_unsent_bytes(self.stream);
                    if queued.zip(unsent).is_some_and(|(now, before)| now < before) {
                        progress = Instant::now();
                    }
                    unsent = queued;
                }
                Err(error) => {
                    let _ = self.stream.shutdown(std::net::Shutdown::Write);
                    return Err(error);
                }
                Ok(count) => return Ok(count),
            }
        }
    }

    fn flush_answer(&mut self) -> std::io::Result<()> {
        let mut stream = self.stream;
        stream.flush()
    }
}

/// Use one immediate write for an admission refusal. Keep the first example
/// for the pass event log, and count each refusal in the summary.
fn refuse_transport_validator_connection(
    mut stream: TcpStream,
    topology: &NetworkTopology,
    shared_state: &Arc<Mutex<TransportValidatorServeSharedState>>,
    first_refusal: &mut Option<TransportValidatorServeRejection>,
    connection_index: u64,
    error: String,
) -> Option<TcpStream> {
    let identity = shared_state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .identity_status
        .clone()?;
    let rejection =
        cached_transport_rejection(topology, &identity, connection_index, "connection", error);
    let written = stream.set_nonblocking(true).is_ok()
        && write_transport_validator_rejection_response(&mut stream, &rejection).is_ok();
    let _ = stream.shutdown(if written {
        std::net::Shutdown::Write
    } else {
        std::net::Shutdown::Both
    });
    first_refusal.get_or_insert_with(|| rejection.clone());
    shared_state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .record_rejection(rejection);
    written.then_some(stream)
}

fn cached_transport_rejection(
    topology: &NetworkTopology,
    status: &StatusReport,
    connection_index: u64,
    kind: &str,
    error: String,
) -> TransportValidatorServeRejection {
    TransportValidatorServeRejection {
        schema: "postfiat-transport-validator-serve-rejection-v1".to_string(),
        node_id: status.node_id.clone(),
        topology_id: topology.topology_id.clone(),
        connection_index,
        kind: transport_text(kind, TRANSPORT_KIND_BYTES).to_owned(),
        error: transport_text(&error, TRANSPORT_DETAIL_BYTES).to_owned(),
        state: transport_hello(topology, status),
    }
}

/// Record a refusal using the cached identity. When a reply is requested,
/// the write uses immediate mode.
fn record_cached_transport_refusal(
    stream: Option<&mut TcpStream>,
    #[cfg(feature = "new-devnet-accounts")] session: Option<&mut transport_session::Session>,
    topology: &NetworkTopology,
    shared_state: &Arc<Mutex<TransportValidatorServeSharedState>>,
    event_writer: &Arc<Mutex<Option<std::fs::File>>>,
    connection_index: u64,
    kind: &str,
    error: String,
) -> Result<bool, String> {
    let identity_status = shared_state
        .lock()
        .map_err(|_| "transport validator service state lock poisoned".to_string())?
        .identity_status
        .clone();
    let Some(identity_status) = identity_status else {
        return Ok(false);
    };
    let rejection =
        cached_transport_rejection(topology, &identity_status, connection_index, kind, error);
    let written = stream.is_some_and(|stream| {
        if stream.set_nonblocking(true).is_err() {
            return false;
        }
        #[cfg(feature = "new-devnet-accounts")]
        let mut stream = transport_session::Answer {
            writer: stream,
            channel: session,
            pending: Vec::new(),
            limit: transport_frame_limit_for_profile(true),
            failed: None,
        };
        #[cfg(feature = "new-devnet-accounts")]
        let stream = &mut stream;
        write_transport_validator_rejection_response(stream, &rejection).is_ok()
    });
    {
        let mut writer = event_writer
            .lock()
            .map_err(|_| "transport validator service event log lock poisoned".to_string())?;
        write_transport_validator_event(
            &mut writer,
            &identity_status,
            topology,
            connection_index,
            kind,
            None,
            None,
            None,
            None,
            Some(rejection.clone()),
        )?;
    }
    shared_state
        .lock()
        .map_err(|_| "transport validator service state lock poisoned".to_string())?
        .record_rejection(rejection);
    Ok(written)
}

fn transport_connection_idle_or_closed(error: &str) -> bool {
    error.contains("returned empty frame")
        || error.contains("Resource temporarily unavailable")
        || error.contains("timed out")
        || error.contains("WouldBlock")
        || error.contains("Connection reset")
        || error.contains("Broken pipe")
}

/// Test hook: the listener for this data directory answers each opened
/// session request with a sealed echo and keeps the connection open.
#[cfg(all(test, feature = "new-devnet-accounts"))]
static SESSION_ECHO: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[cfg(test)]
static REQUEST_ERRORS: Mutex<BTreeMap<PathBuf, &'static str>> = Mutex::new(BTreeMap::new());

/// Test hook: runs once for this data directory after commit recovery,
/// before the session peer is checked again.
#[cfg(test)]
#[allow(clippy::type_complexity)]
static AFTER_RECOVERY: Mutex<BTreeMap<PathBuf, Box<dyn FnOnce() + Send>>> =
    Mutex::new(BTreeMap::new());

/// Test hook: a lower per-connection request limit for this data directory.
#[cfg(test)]
static REQUEST_LIMITS: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

/// Test hook: the next handler's answer starts with a partial line and then
/// a part beyond the session's answer limit, before the handler writes its own.
#[cfg(test)]
static OVERSIZED_ANSWERS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Test hook: the next request's answer cannot be written (the write half is
/// shut down first), as when the peer's connection breaks.
#[cfg(test)]
static FAILED_REPLIES: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Test hook: as `FAILED_REPLIES`, set from outside this module.
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(super) fn fail_next_reply_for_test(data_dir: &Path) {
    FAILED_REPLIES
        .lock()
        .unwrap()
        .insert(data_dir.to_path_buf());
}

fn transport_validator_request_limit(_data_dir: &Path) -> u64 {
    #[cfg(test)]
    if let Some(limit) = REQUEST_LIMITS.lock().unwrap().get(_data_dir) {
        return *limit;
    }
    TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION
}

/// A request refused before its handler. Only a busy store is transient:
/// every other cause (a changed peer link, a failed recovery, a status error)
/// may mean the session no longer holds, so only `busy` keeps it.
struct PreHandlerRefusal {
    error: String,
    busy: bool,
}

impl From<String> for PreHandlerRefusal {
    fn from(error: String) -> Self {
        Self { error, busy: false }
    }
}

impl From<&str> for PreHandlerRefusal {
    fn from(error: &str) -> Self {
        error.to_owned().into()
    }
}

/// The store's writer-busy error, as the RPC service's busy fallback reads it.
fn transport_store_busy(error: &str) -> bool {
    error.contains("storage_writer_busy")
}

fn transport_request_store_and_status(
    data_dir: &Path,
    topology: &NetworkTopology,
    kind: &str,
    _line: &str,
    #[cfg(feature = "new-devnet-accounts")] session: Option<&transport_session::Session>,
    shared_state: &Mutex<TransportValidatorServeSharedState>,
) -> Result<
    (
        Option<Arc<postfiat_storage::transactional::TransactionalStore>>,
        StatusReport,
    ),
    PreHandlerRefusal,
> {
    #[cfg(test)]
    if let Some(error) = REQUEST_ERRORS.lock().unwrap().remove(data_dir) {
        return Err(PreHandlerRefusal {
            busy: transport_store_busy(error),
            error: error.into(),
        });
    }
    let skip_upfront_store_lease = kind == TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA
        || crate::validator_loop::is_validator_loop_schema(kind);
    // The hello authenticates its own transcript and carries no service request.
    #[cfg(feature = "new-devnet-accounts")]
    let skip_upfront_store_lease = skip_upfront_store_lease || transport_session::is_hello(kind);
    if !skip_upfront_store_lease
        && !matches!(
            kind,
            TRANSPORT_BATCH_SCHEMA
                | TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA
                | TRANSPORT_BLOCK_PROPOSAL_REQUEST_SCHEMA
                | TRANSPORT_HEALTH_REQUEST_SCHEMA
                | fastpay_pull::SCHEMA
                | TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_SCHEMA
                | TRANSPORT_LATE_VOTE_RELAY_SCHEMA
        )
    {
        return Err(format!("transport validator service schema `{kind}` is not supported").into());
    }
    #[cfg(feature = "keyed-ledger")]
    let check_publication = !skip_upfront_store_lease
        && postfiat_node::keyed_ledger::uses_engine_publication(data_dir)
            .map_err(|e| e.to_string())?;
    #[cfg(feature = "keyed-ledger")]
    if check_publication {
        #[derive(serde::Deserialize)]
        struct SignedFrame {
            auth: TransportEnvelopeAuth,
            frame: FramedMessage,
        }
        #[cfg(feature = "new-devnet-accounts")]
        let signed_envelope = session.is_none();
        #[cfg(not(feature = "new-devnet-accounts"))]
        let signed_envelope = true;
        if signed_envelope {
            let signed: SignedFrame = serde_json::from_str(_line).map_err(|e| e.to_string())?;
            validate_transport_envelope_auth(
                Some(&signed.auth),
                data_dir,
                topology,
                &signed.frame,
            )?;
        }
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(channel) = session {
        // The identity read can open the store before the explicit lease below.
        channel
            .check_peer(data_dir, topology)
            .map_err(|error| PreHandlerRefusal {
                busy: error.starts_with("storage_writer_busy:"),
                error,
            })?;
    }
    let store_lease = if skip_upfront_store_lease || kind == TRANSPORT_BLOCK_PROPOSAL_REQUEST_SCHEMA
    {
        None
    } else {
        // Only another writer holding the store passes on its own; any
        // other lease failure is not known to, so it closes the session.
        postfiat_node::hold_transactional_store(data_dir).map_err(|error| PreHandlerRefusal {
            busy: transport_store_busy(&error),
            error,
        })?
    };
    #[cfg(feature = "keyed-ledger")]
    if check_publication {
        postfiat_storage::NodeStore::published_transactional_meta(data_dir)
            .map_err(|e| e.to_string())?;
    }
    // A full status read decodes the whole ledger. Batch and block-vote validation only
    // uses identity fields from it (node id, chain id, genesis hash, protocol
    // version), which are fixed for a data directory, so vote requests reuse
    // the first status this service read. Batch ACKs read fresh post-apply state. Other request kinds get
    // a fresh status, read after the request arrives.
    let uses_identity_only = skip_upfront_store_lease
        || matches!(
            kind,
            TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA
                | TRANSPORT_BATCH_SCHEMA
                | TRANSPORT_LATE_VOTE_RELAY_SCHEMA
                | fastpay_pull::SCHEMA
                | TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_SCHEMA
        );
    let cached_identity_status = if uses_identity_only {
        shared_state
            .lock()
            .map_err(|_| "transport validator service state lock poisoned".to_string())?
            .identity_status
            .clone()
    } else {
        None
    };
    let local_status = match cached_identity_status {
        // Reads and validator-loop inbox envelopes use the identity fields
        // only, and never touch the store here.
        Some(identity_status) if skip_upfront_store_lease => identity_status,
        Some(identity_status) => {
            // status() recovers an interrupted ordered commit before reading;
            // keep that guarantee ahead of vote creation.
            recover_interrupted_ordered_commit(data_dir).map_err(|error| {
                format!("transport validator service commit recovery failed: {error}")
            })?;
            identity_status
        }
        None => {
            let local_status = status(NodeOptions {
                data_dir: data_dir.to_path_buf(),
            })
            .map_err(|error| {
                format!("transport validator service connection status failed: {error}")
            })?;
            validate_status_matches_topology(&local_status, topology)?;
            shared_state
                .lock()
                .map_err(|_| "transport validator service state lock poisoned".to_string())?
                .identity_status = Some(local_status.clone());
            local_status
        }
    };
    // Recovery above can apply a commit that removes the peer or changes its
    // link; the one-shot path resolves the sender's link after that point,
    // so a session is checked again here to admit the same senders.
    #[cfg(test)]
    if let Some(hook) = AFTER_RECOVERY.lock().unwrap().remove(data_dir) {
        hook();
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(channel) = session {
        channel.check_peer(data_dir, topology)?;
    }
    Ok((store_lease, local_status))
}

#[allow(clippy::too_many_arguments)]
fn handle_transport_validator_connection(
    mut stream: TcpStream,
    data_dir: PathBuf,
    key_file: PathBuf,
    vote_dir: PathBuf,
    topology: NetworkTopology,
    event_writer: Arc<Mutex<Option<std::fs::File>>>,
    shared_state: Arc<Mutex<TransportValidatorServeSharedState>>,
    connection_index: u64,
    require_signed_proposal: bool,
    request_slots: &TransportValidatorRequestSlots,
) -> Result<(), String> {
    let frame_limit = transport_frame_limit(&data_dir);
    #[cfg(feature = "new-devnet-accounts")]
    let mut session: Option<transport_session::Session> = None;
    // Set once a request of an allowed kind opens with the session key. A
    // connection that sent a hello but no request keeps the plain limit.
    #[cfg(feature = "new-devnet-accounts")]
    let mut session_confirmed = false;
    let mut handled_request_count = 0u64;
    let request_limit = transport_validator_request_limit(&data_dir);
    loop {
        if handled_request_count >= request_limit {
            break;
        }
        // One store open per request (STO-07): released before blocking on the
        // connection, taken again once a request has arrived so that the status
        // read and the request share it.
        // After a pass end a connection finishes the request it was reading,
        // or its first request, and then closes: it does not start reading
        // another one, so a peer that keeps sending cannot hold the pass end.
        if handled_request_count > 0 && request_slots.pass_ending.get().is_some() {
            break;
        }
        #[cfg(feature = "new-devnet-accounts")]
        let session_open = session_confirmed;
        #[cfg(not(feature = "new-devnet-accounts"))]
        let session_open = false;
        let ready = wait_for_transport_validator_request(
            &stream,
            request_slots,
            handled_request_count == 0,
            session_open,
        );
        if ready.is_err() {
            break;
        }
        let read_start = Instant::now();
        let deadline = read_start + transport_frame_read_budget(request_slots.request_timeout_ms);
        let Some(address_frame_permit) = acquire_transport_permit_before(
            &request_slots.address_frame_slots,
            &request_slots.shutting_down,
            Some((deadline, &request_slots.pass_ending)),
        )?
        else {
            break;
        };
        let Some(frame_permit) = acquire_transport_permit_before(
            &request_slots.frame_slots,
            &request_slots.shutting_down,
            Some((deadline, &request_slots.pass_ending)),
        )?
        else {
            break;
        };
        let wire_limit = frame_limit;
        #[cfg(feature = "new-devnet-accounts")]
        let wire_limit = if session.is_some() {
            transport_session::wire_limit(frame_limit)
        } else {
            wire_limit
        };
        let line_result =
            read_transport_validator_request(&stream, wire_limit, request_slots, deadline);
        let transport_read_ms = monotonic_elapsed_ms(read_start);
        let line = match line_result {
            Ok(line) => line,
            Err(error) => {
                if !transport_connection_idle_or_closed(&error) {
                    record_cached_transport_refusal(
                        None,
                        #[cfg(feature = "new-devnet-accounts")]
                        session.as_mut(),
                        &topology,
                        &shared_state,
                        &event_writer,
                        connection_index,
                        "unknown",
                        error,
                    )?;
                }
                break;
            }
        };
        // A request that has arrived waits for a slot also after the pass has
        // ended; only a shutdown stops the wait. The request is then refused
        // as `connection`: recorded and logged, but usually not delivered,
        // because the same step of the shutdown shuts its stream down. Waiting requests have no order: a
        // freed slot goes to whichever waiter wakes first, not to the oldest.
        // Classify only after the bounded frame read. A claimed priority
        // topic still has to pass the normal signature and peer checks.
        let priority = transport_envelope_schema(&line)
            .ok()
            .and_then(|s| crate::validator_loop::priority_lane(&s));
        let _address_permit = if priority.is_some() {
            None
        } else {
            acquire_transport_validator_in_flight_permit(
                &request_slots.address_slots,
                &request_slots.shutting_down,
            )?
        };
        let Some(_request_slot) = acquire_transport_validator_in_flight_permit(
            priority.map_or(&request_slots.slots, |lane| {
                &request_slots.priority_slots[lane]
            }),
            &request_slots.shutting_down,
        )?
        else {
            record_cached_transport_refusal(
                Some(&mut stream),
                #[cfg(feature = "new-devnet-accounts")]
                session.as_mut(),
                &topology,
                &shared_state,
                &event_writer,
                connection_index,
                "connection",
                "transport validator service is shutting down and did not take the request; \
                 connect again later"
                    .to_string(),
            )?;
            break;
        };
        drop((frame_permit, address_frame_permit));
        // A catch-up read takes the store only inside its own handler, after
        // it is admitted and for as long as it builds its answer: the node's
        // rpc-serve, a separate process, must get the store between reads.
        // Validator-loop inbox messages (tx_share, timeout_vote) only enqueue
        // into memory and never touch the transactional store either.
        #[cfg(feature = "new-devnet-accounts")]
        let line = if let Some(channel) = session.as_mut() {
            let opened = channel.open(&line, frame_limit)?;
            let opened_kind = transport_envelope_schema(&opened)?;
            // A payment copy is the one validator-loop message a session
            // carries, and only where this validator's loop runs with
            // `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session` (or sends copies on
            // sessions itself) and the session was set up with a v2 hello.
            // Anywhere else it is refused as before this setting existed
            // (docs/specs/tx-share-over-session-v1.md).
            let session_tx_share = crate::validator_loop::session_carries(&opened_kind)
                && channel.is_v2()
                && crate::validator_loop::session_copies_accepted(&data_dir);
            if !session_tx_share
                && !matches!(
                    opened_kind.as_str(),
                    TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA
                        | TRANSPORT_BATCH_SCHEMA
                        | TRANSPORT_LATE_VOTE_RELAY_SCHEMA
                )
            {
                return Err("unexpected validator vote session request".into());
            }
            session_confirmed = true;
            #[cfg(test)]
            if SESSION_ECHO.lock().unwrap().contains(&data_dir) {
                let answer = channel.seal(format!("echo {opened}").as_bytes(), frame_limit)?;
                write_transport_frame(&mut &stream, &answer)?;
                handled_request_count = handled_request_count.saturating_add(1);
                continue;
            }
            opened
        } else {
            line
        };
        // Every opened request counts, also one refused before its handler
        // after which the session continues.
        handled_request_count = handled_request_count.saturating_add(1);
        // Read after the open: the request that confirmed the session is
        // itself a session request.
        #[cfg(feature = "new-devnet-accounts")]
        let in_session = session_confirmed;
        #[cfg(not(feature = "new-devnet-accounts"))]
        let in_session = false;
        let kind = transport_envelope_schema(&line).unwrap_or_else(|_| "unknown".to_owned());
        let (store_lease, local_status) = match transport_request_store_and_status(
            &data_dir,
            &topology,
            &kind,
            &line,
            #[cfg(feature = "new-devnet-accounts")]
            session.as_ref(),
            &shared_state,
        ) {
            Ok(state) => state,
            Err(refusal) => {
                let written = record_cached_transport_refusal(
                    Some(&mut stream),
                    #[cfg(feature = "new-devnet-accounts")]
                    session.as_mut(),
                    &topology,
                    &shared_state,
                    &event_writer,
                    connection_index,
                    "connection",
                    refusal.error,
                )?;
                // A busy store passes; the session survives it once its sealed
                // refusal went out in full.
                if refusal.busy && in_session && written && stream.set_nonblocking(false).is_ok() {
                    continue;
                }
                break;
            }
        };
        #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
        if kind == TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA && data_dir.join("probe").exists() {
            vote_probe::request(&data_dir,&line,&stream);
        }
        #[cfg(test)]
        if FAILED_REPLIES.lock().unwrap().remove(&data_dir) {
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
        let reply_failed = std::cell::Cell::new(false);
        let socket = TransportValidatorAnswerWriter {
            stream: &stream,
            pass_ending: &request_slots.pass_ending,
            timeout: Duration::from_millis(request_slots.request_timeout_ms.max(1)),
            started: None,
            failed: Some(&reply_failed),
        };
        #[cfg(feature = "new-devnet-accounts")]
        if transport_session::is_hello(&kind) {
            let (reply, channel) = transport_session::accept(
                &data_dir,
                &topology,
                &local_status.node_id,
                &line,
                transport_session::HelloMode::from_env()?,
            )?;
            drop(store_lease);
            write_json_line(&mut { socket }, &reply)?;
            // The peer holds the session from the reply on: a log that cannot
            // be written must not close it, as on the dialing side.
            let written = match event_writer.lock() {
                Ok(mut events) => write_transport_validator_event(
                    &mut events,
                    &local_status,
                    &topology,
                    connection_index,
                    &kind,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .and_then(|()| {
                    events.as_mut().map_or(Ok(()), |file| {
                        write_validator_session_event(
                            file,
                            &local_status.node_id,
                            &channel.peer,
                            false,
                        )
                    })
                }),
                Err(_) => Err("transport validator service event log lock poisoned".into()),
            };
            if let Err(error) = written {
                eprintln!(
                    "WARN validator session event from {} not written: {error}",
                    channel.peer
                );
            }
            set_validator_session_keepalive(&stream)?;
            session = Some(channel);
            continue;
        }
        #[cfg(feature = "new-devnet-accounts")]
        let peer = session.as_ref().map(|s| s.peer.clone());
        #[cfg(not(feature = "new-devnet-accounts"))]
        let peer: Option<String> = None;
        #[cfg(feature = "new-devnet-accounts")]
        let socket = transport_session::Answer {
            writer: socket,
            channel: session.as_mut(),
            pending: Vec::new(),
            limit: frame_limit,
            failed: Some(&reply_failed),
        };
        let mut writer = WriteAfterStoreRelease {
            socket,
            lease: store_lease,
        };
        #[cfg(test)]
        if OVERSIZED_ANSWERS.lock().unwrap().remove(&data_dir) {
            let _ = std::io::Write::write(&mut writer, b"stale ");
            let _ = std::io::Write::write(&mut writer, &vec![b'x'; frame_limit as usize + 1]);
        }
        match kind.as_str() {
            TRANSPORT_BATCH_SCHEMA => {
                let result = prepare_transport_batch_ack(
                    &data_dir,
                    &topology,
                    &local_status,
                    &line,
                    peer.as_deref(),
                );
                match result {
                    Ok(ack) => {
                        drop(writer.lease.take());
                        let delivered = write_applied_transport_ack(&mut writer, &ack, |height| {
                            broadcast_own_attendance_after_apply(
                                &data_dir,
                                &key_file,
                                &topology,
                                &local_status,
                                height,
                            );
                        })
                        .is_ok();
                        {
                            let mut writer = event_writer.lock().map_err(|_| {
                                "transport validator service event log lock poisoned".to_string()
                            })?;
                            write_transport_validator_event(
                                &mut writer,
                                &local_status,
                                &topology,
                                connection_index,
                                "batch",
                                Some(ack.clone()),
                                None,
                                None,
                                None,
                                None,
                            )?;
                        }
                        shared_state
                            .lock()
                            .map_err(|_| {
                                "transport validator service state lock poisoned".to_string()
                            })?
                            .record_batch_ack(ack);
                        if !delivered {
                            break;
                        }
                    }
                    Err(error) => {
                        let written = record_transport_validator_rejection(
                            &mut writer,
                            &data_dir,
                            &topology,
                            &local_status,
                            connection_index,
                            "batch",
                            error,
                            &event_writer,
                            &shared_state,
                        )?;
                        // A session request refused for its content keeps the
                        // session once its whole refusal went out.
                        if in_session && written && !reply_failed.get() {
                            continue;
                        }
                        break;
                    }
                }
            }
            TRANSPORT_BLOCK_VOTE_REQUEST_SCHEMA => match handle_transport_block_vote_line(
                &mut writer,
                &data_dir,
                &key_file,
                &vote_dir,
                &topology,
                &local_status,
                &line,
                require_signed_proposal,
                transport_read_ms,
                peer.as_deref(),
                Duration::from_millis(request_slots.request_timeout_ms),
            ) {
                Ok(response) => {
                    {
                        let mut writer = event_writer.lock().map_err(|_| {
                            "transport validator service event log lock poisoned".to_string()
                        })?;
                        write_transport_validator_event(
                            &mut writer,
                            &local_status,
                            &topology,
                            connection_index,
                            "block_vote_request",
                            None,
                            Some(response.clone()),
                            None,
                            None,
                            None,
                        )?;
                    }
                    shared_state
                        .lock()
                        .map_err(|_| "transport validator service state lock poisoned".to_string())?
                        .record_block_vote_response(response);
                }
                Err(error) => {
                    let written = record_transport_validator_rejection(
                        &mut writer,
                        &data_dir,
                        &topology,
                        &local_status,
                        connection_index,
                        "block_vote_request",
                        error,
                        &event_writer,
                        &shared_state,
                    )?;
                    // A session request refused for its content keeps the
                    // session once its whole refusal went out.
                    if in_session && written && !reply_failed.get() {
                        continue;
                    }
                    break;
                }
            },
            TRANSPORT_BLOCK_PROPOSAL_REQUEST_SCHEMA => {
                match handle_transport_block_proposal_line(
                    &mut writer,
                    &data_dir,
                    &key_file,
                    &vote_dir,
                    &topology,
                    &local_status,
                    &line,
                ) {
                    Ok(response) => {
                        {
                            let mut writer = event_writer.lock().map_err(|_| {
                                "transport validator service event log lock poisoned".to_string()
                            })?;
                            write_transport_validator_event(
                                &mut writer,
                                &local_status,
                                &topology,
                                connection_index,
                                "block_proposal_request",
                                None,
                                None,
                                Some(response.clone()),
                                None,
                                None,
                            )?;
                        }
                        shared_state
                            .lock()
                            .map_err(|_| {
                                "transport validator service state lock poisoned".to_string()
                            })?
                            .record_block_proposal_response(response);
                    }
                    Err(error) => {
                        record_transport_validator_rejection(
                            &mut writer,
                            &data_dir,
                            &topology,
                            &local_status,
                            connection_index,
                            "block_proposal_request",
                            error,
                            &event_writer,
                            &shared_state,
                        )?;
                        break;
                    }
                }
            }
            TRANSPORT_HEALTH_REQUEST_SCHEMA => match handle_transport_health_line(
                &mut writer,
                &data_dir,
                &topology,
                &local_status,
                &line,
            ) {
                Ok(response) => {
                    {
                        let mut writer = event_writer.lock().map_err(|_| {
                            "transport validator service event log lock poisoned".to_string()
                        })?;
                        write_transport_validator_event(
                            &mut writer,
                            &local_status,
                            &topology,
                            connection_index,
                            "health_request",
                            None,
                            None,
                            None,
                            Some(response.clone()),
                            None,
                        )?;
                    }
                    shared_state
                        .lock()
                        .map_err(|_| "transport validator service state lock poisoned".to_string())?
                        .record_health_response(response);
                }
                Err(error) => {
                    record_transport_validator_rejection(
                        &mut writer,
                        &data_dir,
                        &topology,
                        &local_status,
                        connection_index,
                        "health_request",
                        error,
                        &event_writer,
                        &shared_state,
                    )?;
                    break;
                }
            },
            TRANSPORT_CATCH_UP_READ_REQUEST_SCHEMA => {
                let answer =
                    transport_catch_up_read_answer(&data_dir, &topology, &local_status, &line);
                match answer {
                    Ok(response_line) => {
                        let written =
                            write_transport_frame_io(&mut writer, &response_line, frame_limit)
                                .map_err(|e| e.to_string());
                        // A failed write is the peer closing, resetting or
                        // stalling: the connection ends, the service runs on.
                        if written.is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        record_transport_validator_rejection(
                            &mut writer,
                            &data_dir,
                            &topology,
                            &local_status,
                            connection_index,
                            "catch_up_read_request",
                            error,
                            &event_writer,
                            &shared_state,
                        )?;
                        break;
                    }
                }
            }
            fastpay_pull::SCHEMA => {
                if let Err(error) = fastpay_pull::serve(
                    &mut writer,
                    &data_dir,
                    &topology,
                    &local_status,
                    &line,
                ) {
                    record_transport_validator_rejection(
                        &mut writer,
                        &data_dir,
                        &topology,
                        &local_status,
                        connection_index,
                        "fastpay_pull",
                        error,
                        &event_writer,
                        &shared_state,
                    )?;
                    break;
                }
            }
            TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_SCHEMA => {
                if let Err(error) = handle_transport_block_clock_fields_line(
                    &mut writer,
                    &data_dir,
                    &topology,
                    &local_status,
                    &line,
                ) {
                    record_transport_validator_rejection(
                        &mut writer,
                        &data_dir,
                        &topology,
                        &local_status,
                        connection_index,
                        "block_clock_fields_request",
                        error,
                        &event_writer,
                        &shared_state,
                    )?;
                    break;
                }
            }
            TRANSPORT_LATE_VOTE_RELAY_SCHEMA => {
                if let Err(error) = handle_transport_late_vote_relay_line(
                    &mut writer,
                    &data_dir,
                    &topology,
                    &local_status,
                    &line,
                    peer.as_deref(),
                ) {
                    let written = record_transport_validator_rejection(
                        &mut writer,
                        &data_dir,
                        &topology,
                        &local_status,
                        connection_index,
                        "late_vote_relay",
                        error,
                        &event_writer,
                        &shared_state,
                    )?;
                    if in_session && written && !reply_failed.get() {
                        continue;
                    }
                    break;
                }
            }
            // Transaction sharing and timeout votes of the validator block
            // loop (validator_loop.rs).
            other if crate::validator_loop::is_validator_loop_schema(other) => {
                if let Err(error) = crate::validator_loop::handle_validator_loop_line(
                    &mut writer,
                    &data_dir,
                    &topology,
                    &local_status,
                    &line,
                    peer.as_deref(),
                ) {
                    let written = record_transport_validator_rejection(
                        &mut writer,
                        &data_dir,
                        &topology,
                        &local_status,
                        connection_index,
                        other,
                        error,
                        &event_writer,
                        &shared_state,
                    )?;
                    // A payment copy refused on a session keeps the session
                    // once its whole refusal went out, as a refused relay.
                    if in_session && written && !reply_failed.get() {
                        continue;
                    }
                    break;
                }
            }
            other => {
                record_transport_validator_rejection(
                    &mut writer,
                    &data_dir,
                    &topology,
                    &local_status,
                    connection_index,
                    other,
                    format!("transport validator service schema `{other}` is not supported"),
                    &event_writer,
                    &shared_state,
                )?;
                break;
            }
        }
        // An answer that did not go out in full leaves the peer out of step.
        if in_session && reply_failed.get() {
            break;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn record_transport_validator_rejection(
    response_stream: &mut WriteAfterStoreRelease<impl std::io::Write, VoteStore>,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    connection_index: u64,
    kind: &str,
    error: String,
    event_writer: &Arc<Mutex<Option<std::fs::File>>>,
    shared_state: &Arc<Mutex<TransportValidatorServeSharedState>>,
) -> Result<bool, String> {
    // A failed vote already released the database for the next reader.
    // Do not open it again just to refresh the state in a refusal.
    let cached = kind == "block_vote_request" && response_stream.lease.is_none();
    let kind = if cached && transport_store_busy(&error) { "connection" } else { kind };
    let rejection = if cached {
        cached_transport_rejection(topology, local_status, connection_index, kind, error)
    } else {
        transport_validator_rejection(data_dir, topology, local_status, connection_index, kind, error)?
    };
    // A peer that reset or closed its connection does not get the line; that
    // is a closed connection, not a service error. The rejection is still
    // recorded and logged; the caller learns whether the reply went out.
    let written = write_transport_validator_rejection_response(response_stream, &rejection).is_ok();
    {
        let mut writer = event_writer
            .lock()
            .map_err(|_| "transport validator service event log lock poisoned".to_string())?;
        write_transport_validator_event(
            &mut writer,
            local_status,
            topology,
            connection_index,
            kind,
            None,
            None,
            None,
            None,
            Some(rejection.clone()),
        )?;
    }
    shared_state
        .lock()
        .map_err(|_| "transport validator service state lock poisoned".to_string())?
        .record_rejection(rejection);
    Ok(written)
}

fn write_transport_validator_rejection_response(
    stream: &mut impl std::io::Write,
    rejection: &TransportValidatorServeRejection,
) -> Result<(), String> {
    write_json_line(stream, rejection)?;
    stream
        .flush()
        .map_err(|error| format!("transport rejection write failed: {error}"))
}

/// Keeps a validator's own relayed attendance votes in this validator's
/// pool. Each vote must be the sender's own and is verified in full before it
/// is kept (`block_clock::admit_late_votes_to_pool`).
fn handle_transport_late_vote_relay_line(
    stream: &mut impl std::io::Write,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
    session_peer: Option<&str>,
) -> Result<TransportLateVoteRelayAck, String> {
    let envelope: TransportLateVoteRelayEnvelope = serde_json::from_str(line)
        .map_err(|error| format!("transport late vote relay parse failed: {error}"))?;
    validate_transport_late_vote_relay(&envelope, data_dir, topology, local_status, session_peer)?;
    let admitted = postfiat_node::block_clock::admit_late_votes_to_pool(
        data_dir,
        Some(&envelope.frame.from),
        &envelope.late_votes,
    )
    .map_err(|error| format!("transport late vote relay admit failed: {error}"))?;
    let ack = TransportLateVoteRelayAck {
        schema: TRANSPORT_LATE_VOTE_RELAY_ACK_SCHEMA.to_string(),
        node_id: local_status.node_id.clone(),
        request_message_id: envelope.frame.message_id,
        received: envelope.late_votes.len(),
        admitted,
    };
    write_json_line(stream, &ack)?;
    Ok(ack)
}

/// Answers a later view's proposer with the block clock fields this node
/// kept for a block (`block_clock::remembered_block_clock_fields`). The
/// asker checks they hash to the root its timeout certificate names.
fn handle_transport_block_clock_fields_line(
    stream: &mut impl std::io::Write,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
) -> Result<(), String> {
    let request: TransportBlockClockFieldsRequestEnvelope = serde_json::from_str(line)
        .map_err(|error| format!("transport block clock fields request parse failed: {error}"))?;
    validate_transport_block_clock_fields_request(&request, data_dir, topology, local_status)?;
    let fields = postfiat_node::block_clock::remembered_block_clock_fields(
        data_dir,
        request.block_height,
        &request.root,
    )
    .map_err(|error| format!("block clock fields read failed: {error}"))?;
    write_json_line(
        stream,
        &TransportBlockClockFieldsResponse {
            schema: TRANSPORT_BLOCK_CLOCK_FIELDS_RESPONSE_SCHEMA.to_string(),
            node_id: local_status.node_id.clone(),
            fields,
        },
    )
}

/// Sends one signed envelope to one validator over a fresh connection and
/// returns its one-line answer.
fn transport_one_shot_exchange(
    topology: &NetworkTopology,
    target: &str,
    envelope_json: &str,
    timeout_ms: u64,
) -> Result<String, String> {
    let peer = topology
        .peer(target)
        .ok_or_else(|| format!("target `{target}` is not in topology"))?;
    let peer_address = socket_address(&peer.host, peer.p2p_port);
    let mut stream = connect_transport_stream(&peer_address, timeout_ms, "one-shot dial")?;
    let (line, _, _) = transport_vote_exchange_on_stream(
        &mut stream,
        envelope_json,
        timeout_ms,
        None,
        MAX_TRANSPORT_FRAME_BYTES,
    )
    .map_err(TransportVoteExchangeError::into_message)?;
    Ok(line)
}

/// How a validator sends its attendance votes: `one-shot` (default) signs an
/// envelope with the link key and opens a connection per peer; `session`
/// sends over the peer's validator session, without that signature and
/// without falling back to `one-shot`. Use `session` only after every
/// validator runs a binary that accepts relays on a session: an older one
/// closes the session and the vote is not delivered. The setting is read once
/// at start; a change needs a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AttendanceRelayMode {
    OneShot,
    Session,
}

pub(super) const ATTENDANCE_RELAY_ENV: &str = "POSTFIAT_VALIDATOR_ATTENDANCE_RELAY";

static ATTENDANCE_RELAY_MODE: OnceLock<AttendanceRelayMode> = OnceLock::new();

impl AttendanceRelayMode {
    pub(super) fn parse(value: Option<&str>) -> Result<Self, String> {
        match value {
            None | Some("one-shot") => Ok(Self::OneShot),
            Some("session") if cfg!(feature = "new-devnet-accounts") => Ok(Self::Session),
            Some("session") => Err(format!(
                "{ATTENDANCE_RELAY_ENV}=session needs a build with validator sessions"
            )),
            Some(other) => Err(format!(
                "{ATTENDANCE_RELAY_ENV} must be `one-shot` or `session`, not `{}`",
                other.escape_debug()
            )),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::OneShot => "one-shot",
            Self::Session => "session",
        }
    }
}

/// Reads `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY` once at start: a bad value
/// stops the node; the value in force goes to the node log.
pub(super) fn announce_attendance_relay(
    value: Result<String, std::env::VarError>,
) -> Result<AttendanceRelayMode, String> {
    let mode = match value {
        Ok(value) => AttendanceRelayMode::parse(Some(&value))?,
        Err(std::env::VarError::NotPresent) => AttendanceRelayMode::parse(None)?,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(format!("{ATTENDANCE_RELAY_ENV} is not UTF-8"))
        }
    };
    let mode = *ATTENDANCE_RELAY_MODE.get_or_init(|| mode);
    eprintln!("INFO validator attendance relay setting={}", mode.name());
    Ok(mode)
}

/// `session` needs registered profile links on this chain: without them no
/// session can open and every relay would fail, so the node does not start.
fn check_attendance_relay_fits_chain(
    mode: AttendanceRelayMode,
    data_dir: &Path,
    topology: &NetworkTopology,
    local: &str,
) -> Result<(), String> {
    if mode != AttendanceRelayMode::Session {
        return Ok(());
    }
    #[cfg(feature = "new-devnet-accounts")]
    check_attendance_relay_hello(mode, transport_session::HelloMode::from_env()?)?;
    #[cfg(feature = "new-devnet-accounts")]
    let usable = current_session_link(data_dir, topology, local).map(drop);
    #[cfg(not(feature = "new-devnet-accounts"))]
    let usable: Result<(), String> = {
        let _ = (data_dir, topology, local);
        Err("validator sessions need the new-devnet-accounts build".into())
    };
    usable.map_err(|error| {
        format!("{ATTENDANCE_RELAY_ENV}=session cannot be used on this chain: {error}")
    })
}

/// A v1 hello and its reply are each signed with the SLH-DSA link key, which
/// takes seconds per signature, so a relay session would not open inside
/// `LATE_VOTE_RELAY_SESSION_DEADLINE_MS`.
#[cfg(feature = "new-devnet-accounts")]
fn check_attendance_relay_hello(
    mode: AttendanceRelayMode,
    hello: transport_session::HelloMode,
) -> Result<(), String> {
    if mode == AttendanceRelayMode::Session && hello == transport_session::HelloMode::V1 {
        return Err(format!(
            "{ATTENDANCE_RELAY_ENV}=session needs {}=v2 or v2-only, not v1",
            transport_session::HELLO_ENV
        ));
    }
    Ok(())
}

fn attendance_relay_mode() -> AttendanceRelayMode {
    ATTENDANCE_RELAY_MODE
        .get()
        .copied()
        .unwrap_or(AttendanceRelayMode::OneShot)
}

/// Sends this validator's own attendance votes to one validator.
fn transport_late_vote_relay_request(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    target: &str,
    late_votes: &[postfiat_types::LateBlockVote],
    mode: AttendanceRelayMode,
) -> Result<TransportLateVoteRelayAck, String> {
    let line = transport_late_vote_relay_exchange(
        data_dir,
        topology,
        local_status,
        target,
        late_votes,
        mode,
    )?;
    if let Some(reason) = transport_refusal_reason(&line) {
        return Err(format!("late vote relay refused by `{target}`: {reason}"));
    }
    let ack: TransportLateVoteRelayAck = serde_json::from_str(&line)
        .map_err(|error| format!("late vote relay ack from `{target}` parse failed: {error}"))?;
    if ack.schema != TRANSPORT_LATE_VOTE_RELAY_ACK_SCHEMA || ack.node_id != target {
        return Err(format!("late vote relay ack from `{target}` is malformed"));
    }
    Ok(ack)
}

/// The reason of a typed refusal line (`postfiat-transport-validator-serve-rejection-v1`).
fn transport_refusal_reason(line: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    if value.get("schema")?.as_str()? != "postfiat-transport-validator-serve-rejection-v1" {
        return None;
    }
    // The peer's text goes to this node's log: bounded as the receiver
    // bounds it, and escaped so it stays one line.
    let reason = value.get("error")?.as_str()?;
    Some(
        transport_text(reason, TRANSPORT_DETAIL_BYTES)
            .escape_debug()
            .to_string(),
    )
}

/// The relay's request and its one-line answer (an ack or a refusal).
fn transport_late_vote_relay_exchange(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    target: &str,
    late_votes: &[postfiat_types::LateBlockVote],
    mode: AttendanceRelayMode,
) -> Result<String, String> {
    let payload = transport_late_vote_relay_payload(&topology.topology_id, late_votes)?;
    let frame = frame_message(
        &network_domain_from_topology(topology),
        local_status.node_id.clone(),
        Some(target.to_string()),
        TRANSPORT_LATE_VOTE_RELAY_TOPIC,
        &payload,
    )
    .map_err(|error| format!("late vote relay frame failed: {error}"))?;
    let auth = match mode {
        AttendanceRelayMode::OneShot => Some(sign_transport_envelope_auth(
            data_dir,
            topology,
            &local_status.node_id,
            &frame,
        )?),
        AttendanceRelayMode::Session => None,
    };
    let envelope = TransportLateVoteRelayEnvelope {
        schema: TRANSPORT_LATE_VOTE_RELAY_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth,
        late_votes: late_votes.to_vec(),
    };
    let envelope_json = serde_json::to_string(&envelope)
        .map_err(|error| format!("late vote relay serialization failed: {error}"))?;
    match mode {
        AttendanceRelayMode::OneShot => transport_one_shot_exchange(
            topology,
            target,
            &envelope_json,
            LATE_VOTE_RELAY_TIMEOUT_MS,
        ),
        AttendanceRelayMode::Session => {
            late_vote_relay_on_session(data_dir, topology, local_status, target, &envelope_json)
        }
    }
}

/// The whole session relay, dial and set-up included, ends by this deadline.
/// It is longer than the one-shot relay's 2 s because opening the session
/// waits for the receiver's SLH-DSA reply signature, which a one-shot relay
/// does not need.
#[cfg(feature = "new-devnet-accounts")]
const LATE_VOTE_RELAY_SESSION_DEADLINE_MS: u64 = 5_000;

/// Relays to a target still running: a stalled peer then holds one thread
/// and one dial, not one per block.
#[cfg(feature = "new-devnet-accounts")]
static SESSION_RELAYS_IN_FLIGHT: Mutex<BTreeSet<(PathBuf, String)>> = Mutex::new(BTreeSet::new());

#[cfg(feature = "new-devnet-accounts")]
struct SessionRelayInFlight((PathBuf, String));

#[cfg(feature = "new-devnet-accounts")]
impl Drop for SessionRelayInFlight {
    fn drop(&mut self) {
        let mut relays = SESSION_RELAYS_IN_FLIGHT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        relays.remove(&self.0);
    }
}

#[cfg(feature = "new-devnet-accounts")]
fn late_vote_relay_on_session(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    target: &str,
    envelope_json: &str,
) -> Result<String, String> {
    let peer = topology
        .peer(target)
        .ok_or_else(|| format!("target `{target}` is not in topology"))?;
    let address = socket_address(&peer.host, peer.p2p_port);
    let id = (data_dir.to_path_buf(), target.to_owned());
    let inserted = SESSION_RELAYS_IN_FLIGHT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(id.clone());
    if !inserted {
        return Err(format!("a relay to `{target}` is still in flight; skipped"));
    }
    let _in_flight = SessionRelayInFlight(id);
    let timeout = LATE_VOTE_RELAY_SESSION_DEADLINE_MS;
    profile_session_exchange(
        SessionPurpose::Relay,
        data_dir,
        topology,
        (&local_status.node_id, target, &address),
        envelope_json,
        (timeout, timeout),
        Some(Instant::now() + Duration::from_millis(timeout)),
        transport_frame_limit(data_dir),
        Duration::from_millis(TRANSPORT_VALIDATOR_SESSION_MAX_AGE_MS),
    )
    .map(|reply| reply.0)
}

#[cfg(not(feature = "new-devnet-accounts"))]
fn late_vote_relay_on_session(
    _: &Path,
    _: &NetworkTopology,
    _: &StatusReport,
    _: &str,
    _: &str,
) -> Result<String, String> {
    Err("validator sessions need the new-devnet-accounts build".to_string())
}

/// The budget of one exchange of a payment copy on a session, dial and
/// set-up included, as the attendance relay's. It bounds the socket steps:
/// each dial, write and read gets what is left of it. It is not a promise
/// that the exchange has returned by then: taking the session pool's lock
/// and the computation of the handshake are not interrupted, so an exchange
/// can return after its budget.
#[cfg(feature = "new-devnet-accounts")]
const TX_SHARE_SESSION_DEADLINE_MS: u64 = 5_000;

/// The send setting and the accept setting for payment copies on sessions
/// (`setting` names the one that is on) need registered profile links on
/// this chain and a v2 hello. Without the first no session can open. A v1
/// hello signs with the SLH-DSA link key, so a sender would make one slow
/// signature per session it opens. The validator loop calls this at start
/// and does not start when it fails.
pub(super) fn check_tx_share_session_fits_chain(
    setting: &str,
    data_dir: &Path,
    topology: &NetworkTopology,
    local: &str,
) -> Result<(), String> {
    #[cfg(feature = "new-devnet-accounts")]
    {
        let hello = transport_session::HelloMode::from_env()?;
        if hello == transport_session::HelloMode::V1 {
            return Err(format!(
                "{setting} needs {}=v2 or v2-only, not v1",
                transport_session::HELLO_ENV
            ));
        }
        current_session_link(data_dir, topology, local)
            .map(drop)
            .map_err(|error| format!("{setting} cannot be used on this chain: {error}"))
    }
    #[cfg(not(feature = "new-devnet-accounts"))]
    {
        let _ = (data_dir, topology, local);
        Err(format!("{setting} needs a build with validator sessions"))
    }
}

/// Sends one payment copy to `target` on the copies' own validator session,
/// opening one when none is usable, and returns the peer's one-line answer
/// (an ack or a refusal) with the connect, write and read times. No link-key
/// signature is made here.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn tx_share_on_session(
    data_dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    target: &str,
    envelope_json: &str,
    job_deadline: Instant,
) -> Result<(String, f64, f64, f64), SessionExchangeError> {
    let peer = topology.peer(target).ok_or_else(|| {
        SessionExchangeError::Failed(format!("target `{target}` is not in topology"))
    })?;
    let address = socket_address(&peer.host, peer.p2p_port);
    // The budget of one try: up to the copy's own deadline, and never more
    // than the budget of a single exchange. The clock is read once: the
    // absolute deadline goes down unchanged, so no step adds time back. The
    // socket steps observe it; the pool lock and the handshake computation
    // do not, so the try can return after it.
    let now = Instant::now();
    let exchange_deadline =
        job_deadline.min(now + Duration::from_millis(TX_SHARE_SESSION_DEADLINE_MS));
    let timeout = exchange_deadline
        .saturating_duration_since(now)
        .as_millis()
        .min(u128::from(TX_SHARE_SESSION_DEADLINE_MS)) as u64;
    if timeout == 0 {
        return Err(SessionExchangeError::Failed(
            "the copy's deadline passed before the session exchange".to_string(),
        ));
    }
    profile_session_exchange_classified(
        SessionPurpose::Share,
        data_dir,
        topology,
        (local, target, &address),
        envelope_json,
        (timeout, timeout),
        Some(exchange_deadline),
        transport_frame_limit(data_dir),
        Duration::from_millis(TRANSPORT_VALIDATOR_SESSION_MAX_AGE_MS),
    )
}

/// Sessions this data directory holds open for payment copies, by peer.
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(super) fn tx_share_sessions_for_test(data_dir: &Path) -> Vec<(String, u64)> {
    validator_session_pool()
        .lock()
        .unwrap()
        .iter()
        .filter(|(id, _)| id.0 == data_dir && id.5 == SessionPurpose::Share)
        .map(|(id, link)| (id.3.clone(), link.requests))
        .collect()
}

static PENDING_ATTENDANCE_BROADCASTS: Mutex<Vec<std::thread::JoinHandle<()>>> =
    Mutex::new(Vec::new());

/// Joins attendance broadcasts still running (tests and the CLI before exit).
pub(super) fn wait_for_pending_attendance_broadcasts() {
    let handles = match PENDING_ATTENDANCE_BROADCASTS.lock() {
        Ok(mut pending) => std::mem::take(&mut *pending),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for handle in handles {
        let _ = handle.join();
    }
}

/// After this validator applied a block: if it voted for the block and its
/// vote is in none of the block's certificates, it signs an attendance vote
/// and sends it to every other validator itself (finding 4: no leader can
/// withhold it). Reading, signing and sending all run on their own thread;
/// the delivery handler that calls this never waits for any of it.
pub(super) fn broadcast_own_attendance_after_apply(
    data_dir: &Path,
    key_file: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    height: u64,
) {
    let data_dir = data_dir.to_path_buf();
    let key_file = key_file.to_path_buf();
    let topology = topology.clone();
    let local_status = local_status.clone();
    let mode = attendance_relay_mode();
    // Where the system refuses a thread, the vote is not sent this time.
    let spawned = std::thread::Builder::new().spawn(move || {
        let vote = match postfiat_node::block_clock::own_attendance_after_apply(
            &data_dir,
            &key_file,
            &local_status.node_id,
            height,
        ) {
            Ok(Some(vote)) => vote,
            Ok(None) => return,
            Err(error) => {
                eprintln!("WARN attendance vote for block {height} not made: {error}");
                return;
            }
        };
        let targets = topology
            .peers
            .iter()
            .map(|peer| peer.node_id.clone())
            .filter(|node_id| node_id != &local_status.node_id)
            .collect::<Vec<_>>();
        let votes = [vote];
        std::thread::scope(|scope| {
            for target in &targets {
                let (data_dir, topology, local_status, votes) =
                    (&data_dir, &topology, &local_status, &votes);
                scope.spawn(move || {
                    if let Err(error) = transport_late_vote_relay_request(
                        data_dir,
                        topology,
                        local_status,
                        target,
                        votes,
                        mode,
                    ) {
                        eprintln!(
                            "WARN attendance vote for block {} not sent to `{target}`: {error}",
                            votes[0].block_height
                        );
                    }
                });
            }
        });
    });
    let handle = match spawned {
        Ok(handle) => handle,
        Err(error) => {
            eprintln!("WARN attendance vote for block {height} not sent: no thread: {error}");
            return;
        }
    };
    let mut pending = match PENDING_ATTENDANCE_BROADCASTS.lock() {
        Ok(pending) => pending,
        Err(poisoned) => poisoned.into_inner(),
    };
    pending.retain(|handle| !handle.is_finished());
    pending.push(handle);
}

/// A proposer at a later view must re-propose the block its timeout
/// certificate fixes with that block's own time and late votes. When this
/// node never kept them, it asks every peer at once and keeps the first
/// answer that hashes to the root the certificate names (finding 8).
pub(super) fn fetch_block_clock_fields_if_missing(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    block_height: u64,
    timeout_certificate_file: Option<&Path>,
    deadline_ms: u64,
) -> Result<(), String> {
    let Some(root) = postfiat_node::block_clock::required_block_clock_root(
        timeout_certificate_file,
        block_height,
    )
    .map_err(|error| format!("timeout certificate read failed: {error}"))?
    else {
        return Ok(());
    };
    if postfiat_node::block_clock::remembered_block_clock_fields(data_dir, block_height, &root)
        .map_err(|error| error.to_string())?
        .is_some()
    {
        return Ok(());
    }
    fetch_block_clock_fields_by_root(
        data_dir,
        topology,
        local_status,
        block_height,
        &root,
        deadline_ms,
    )
}

/// Asks every peer in parallel for the fields with `root`, waits at most
/// `deadline_ms` in all (dead or slow peers cost nothing extra), and keeps
/// the first answer whose fields hash to `root`.
pub(super) fn fetch_block_clock_fields_by_root(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    block_height: u64,
    root: &str,
    deadline_ms: u64,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(deadline_ms);
    let payload = transport_block_clock_fields_payload(&topology.topology_id, block_height, root)?;
    let (sender, receiver) = mpsc::channel();
    let mut asked = 0usize;
    for peer in &topology.peers {
        if peer.node_id == local_status.node_id {
            continue;
        }
        asked += 1;
        let (sender, data_dir, topology, local_status, payload, target, root) = (
            sender.clone(),
            data_dir.to_path_buf(),
            topology.clone(),
            local_status.clone(),
            payload.clone(),
            peer.node_id.clone(),
            root.to_string(),
        );
        // No thread: this peer is not asked; one answer fewer is awaited.
        let peer_id = peer.node_id.clone();
        if let Err(error) = transport_client_thread().spawn(move || {
            let answer = (|| {
                let frame = frame_message(
                    &network_domain_from_topology(&topology),
                    local_status.node_id.clone(),
                    Some(target.clone()),
                    TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_TOPIC,
                    &payload,
                )
                .map_err(|error| error.to_string())?;
                let auth = sign_transport_envelope_auth(
                    &data_dir,
                    &topology,
                    &local_status.node_id,
                    &frame,
                )?;
                let request = TransportBlockClockFieldsRequestEnvelope {
                    schema: TRANSPORT_BLOCK_CLOCK_FIELDS_REQUEST_SCHEMA.to_string(),
                    topology_id: topology.topology_id.clone(),
                    frame,
                    auth,
                    block_height,
                    root,
                };
                let json = serde_json::to_string(&request).map_err(|error| error.to_string())?;
                let remaining = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .max(1);
                let line = transport_one_shot_exchange(
                    &topology,
                    &target,
                    &json,
                    u64::try_from(remaining).unwrap_or(u64::MAX),
                )?;
                serde_json::from_str::<TransportBlockClockFieldsResponse>(&line)
                    .map_err(|error| error.to_string())
            })();
            let _ = sender.send(answer);
        }) {
            eprintln!("WARN block clock fields not asked of `{peer_id}`: no thread: {error}");
            asked -= 1;
        }
    }
    drop(sender);
    for _ in 0..asked {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(answer) = receiver.recv_timeout(remaining) else {
            break;
        };
        let Ok(TransportBlockClockFieldsResponse {
            fields: Some(fields),
            ..
        }) = answer
        else {
            continue;
        };
        if fields.block_height == block_height && fields.root() == root {
            postfiat_node::block_clock::keep_block_clock_fields(data_dir, &fields)
                .map_err(|error| format!("block clock fields keep failed: {error}"))?;
            return Ok(());
        }
    }
    Err(format!(
        "no peer gave the block clock fields of block {block_height} with root {root} within {deadline_ms} ms"
    ))
}

fn handle_transport_health_line(
    stream: &mut impl std::io::Write,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
) -> Result<TransportHealthResponseEnvelope, String> {
    let request: TransportHealthRequestEnvelope = serde_json::from_str(line)
        .map_err(|error| format!("transport health request parse failed: {error}"))?;
    validate_transport_health_request(&request, data_dir, topology, local_status)?;
    let state = transport_hello(topology, local_status);
    let capabilities = vec![TRANSPORT_REMOTE_PROPOSAL_CAPABILITY.to_string()];
    let response_payload = transport_health_response_payload(
        &topology.topology_id,
        &request.frame.message_id,
        &request.nonce,
        &capabilities,
        &state,
    )?;
    let frame = frame_message(
        &network_domain_from_topology(topology),
        local_status.node_id.clone(),
        Some(request.frame.from.clone()),
        TRANSPORT_HEALTH_RESPONSE_TOPIC,
        &response_payload,
    )
    .map_err(|error| format!("transport health response frame failed: {error}"))?;
    let auth = sign_transport_envelope_auth(data_dir, topology, &local_status.node_id, &frame)?;
    let response = TransportHealthResponseEnvelope {
        schema: TRANSPORT_HEALTH_RESPONSE_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth,
        request_message_id: request.frame.message_id,
        nonce: request.nonce,
        capabilities,
        state,
    };
    write_json_line(stream, &response)?;
    Ok(response)
}

fn handle_transport_block_vote_connection(
    stream: &mut TcpStream,
    data_dir: &Path,
    key_file: &Path,
    vote_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    require_signed_proposal: bool,
) -> Result<TransportBlockVoteResponse, String> {
    let timeout = stream.read_timeout().map_err(|e| e.to_string())?.unwrap_or(Duration::MAX);
    let read_start = Instant::now();
    with_standalone_transport_request(
        stream,
        data_dir,
        topology,
        &local_status.node_id,
        "transport block vote request read",
        |line, peer, writer| {
            handle_transport_block_vote_line(
                &mut WriteAfterStoreRelease { socket: writer, lease: None },
                data_dir,
                key_file,
                vote_dir,
                topology,
                local_status,
                line,
                require_signed_proposal,
                monotonic_elapsed_ms(read_start),
                peer,
                timeout,
            )
        },
    )
}

/// Exact byte length of `s` when serialized as a JSON string by `serde_json`,
/// including surrounding quotes and escape sequences, without allocating.
pub(super) fn json_escaped_string_len(s: &str) -> usize {
    let mut len = 2usize;
    for byte in s.bytes() {
        len = len.saturating_add(match byte {
            b'"' | b'\\' | 0x08 | 0x0c | b'\n' | b'\r' | b'\t' => 2,
            0x00..=0x1f => 6,
            _ => 1,
        });
    }
    len
}

/// Verifies in memory that a proposal or prepare-vote request is a genuine
/// consensus-v2 `high_qc` re-proposal before allowing an oversized batch to be
/// written to disk.
fn is_verified_high_qc_reproposal(
    data_dir: &Path,
    block_height: u64,
    view: u64,
    block_proposal: &BlockProposalFile,
    timeout_certificate_json: Option<&str>,
    consensus_v2: Option<&TransportConsensusV2VoteRequest>,
) -> bool {
    if view == 0 || block_proposal.block_height != block_height || block_proposal.view != view {
        return false;
    }
    let Some(tc_json) = timeout_certificate_json else {
        return false;
    };
    let Ok(tc_file) = serde_json::from_str::<BlockTimeoutCertificateFile>(tc_json) else {
        return false;
    };
    if tc_file.block_height != block_height || tc_file.view.checked_add(1) != Some(view) {
        return false;
    }
    let Some(v2_tc) = tc_file.consensus_v2_certificate.as_ref() else {
        return false;
    };
    if v2_tc.high_qc.is_none() {
        return false;
    }
    if postfiat_node::verify_block_timeout_certificate(data_dir, &tc_file).is_err() {
        return false;
    }
    if !matches!(
        consensus_v2_required_reproposal(data_dir, block_proposal, Some(v2_tc)),
        Ok(None)
    ) {
        return false;
    }
    if let Some(request) = consensus_v2 {
        if verify_consensus_v2_proposal_matches_block(data_dir, block_proposal, &request.proposal)
            .is_err()
        {
            return false;
        }
        if request.proposal.valid_qc != v2_tc.high_qc {
            return false;
        }
        if request.timeout_certificate.as_ref() != Some(v2_tc) {
            return false;
        }
    }
    true
}

/// Verifies in memory that a consensus-v2 precommit vote request carries a
/// valid quorum-signed `prepare_qc` bound to this proposal and round before
/// allowing an oversized batch to be written to disk.
fn is_verified_precommit_request(
    data_dir: &Path,
    block_height: u64,
    view: u64,
    block_proposal: &BlockProposalFile,
    request: &TransportConsensusV2VoteRequest,
) -> bool {
    if request.phase != postfiat_types::ConsensusV2Phase::Precommit {
        return false;
    }
    let Some(prepare_qc) = request.prepare_qc.as_ref() else {
        return false;
    };
    if prepare_qc.phase != postfiat_types::ConsensusV2Phase::Prepare
        || prepare_qc.round.height != block_height
        || prepare_qc.round.view != view
    {
        return false;
    }
    if verify_consensus_v2_proposal_matches_block(data_dir, block_proposal, &request.proposal)
        .is_err()
    {
        return false;
    }
    if prepare_qc.block.as_ref() != Some(&request.proposal.block) {
        return false;
    }
    let Ok((domain, validators)) =
        postfiat_node::consensus_v2_context_for_height(data_dir, block_height)
    else {
        return false;
    };
    postfiat_ordering_fast::verify_consensus_v2_qc(&domain, &validators, prepare_qc).is_ok()
}

/// How long a `proposal-requests/` staging directory may sit before it is
/// treated as a leftover of a killed process. A live request holds its
/// directory for one proposal reconstruction, far below this.
pub(super) const STALE_TRANSPORT_PROPOSAL_REQUEST_DIR_AGE: Duration = Duration::from_secs(600);

/// Owns one `<vote-dir>/proposal-requests/<id>/` staging directory and removes
/// it when dropped, on success, error, and unwind alike.
#[derive(Debug)]
pub(super) struct TransportProposalRequestDir {
    path: PathBuf,
    /// The entry this guard holds in the active set; see
    /// `active_transport_proposal_request_dirs`.
    active_key: PathBuf,
}

/// Staging directories owned by a live `TransportProposalRequestDir` in this
/// process. The stale sweep never removes a path in this set, however old its
/// mtime: age alone does not prove that the owning handler is gone.
fn active_transport_proposal_request_dirs() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    static ACTIVE: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    // Every critical section is a single set operation, so a poisoned lock
    // carries no broken invariant.
    ACTIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The spelling of `<vote-dir>/proposal-requests/` used for active-set keys,
/// so a reservation and a sweep that name the same directory differently
/// (relative path, symlinked parent) still agree.
fn transport_proposal_request_root_key(request_root: &Path) -> PathBuf {
    std::fs::canonicalize(request_root).unwrap_or_else(|_| request_root.to_path_buf())
}

impl TransportProposalRequestDir {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TransportProposalRequestDir {
    fn drop(&mut self) {
        // Remove the directory before giving up ownership, so the sweep never
        // sees an owned directory that is missing from the active set.
        let _ = std::fs::remove_dir_all(&self.path);
        active_transport_proposal_request_dirs().remove(&self.active_key);
    }
}

/// Removes staging directories under `<vote-dir>/proposal-requests/` that are
/// at least `min_age` old and not owned by a live request in this process.
/// Only a process that died mid-request leaves an unowned one behind; symlinks
/// and plain files are never followed or removed.
pub(super) fn prune_stale_transport_proposal_request_dirs(vote_dir: &Path, min_age: Duration) {
    let request_root = vote_dir.join("proposal-requests");
    let Ok(entries) = std::fs::read_dir(&request_root) else {
        return;
    };
    let root_key = transport_proposal_request_root_key(&request_root);
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
            continue;
        }
        // A stalled handler still holds its guard: its staged files must not
        // be deleted underneath it, whatever the directory's age.
        if active_transport_proposal_request_dirs().contains(&root_key.join(entry.file_name())) {
            continue;
        }
        let is_stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age >= min_age);
        if is_stale {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Creates a staging directory for one remote block proposal request, bounded
/// by `MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS` requests in flight at once.
///
/// The directory name is unique per call, so a replayed message id never
/// shares (or deletes) the staging files of a request still being handled.
pub(super) fn reserve_transport_proposal_request_dir(
    vote_dir: &Path,
    message_id: &str,
) -> Result<TransportProposalRequestDir, String> {
    static PROPOSAL_REQUEST_DIR_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static PROPOSAL_REQUEST_DIR_SEQUENCE: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
    // The guarded section only touches the filesystem, so a poisoned lock
    // carries no broken invariant and must not disable proposal handling.
    let _lock = PROPOSAL_REQUEST_DIR_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let request_root = vote_dir.join("proposal-requests");
    std::fs::create_dir_all(&request_root)
        .map_err(|error| format!("transport block proposal request root failed: {error}"))?;
    // Count only real directories, exactly what the sweep can reclaim: a stray
    // file or symlink is never pruned, so it must not consume a slot either.
    let count_request_dirs = || {
        std::fs::read_dir(&request_root)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.file_type().map(|t| t.is_dir()).unwrap_or(false))
                    .take(MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS + 1)
                    .count()
            })
            .map_err(|error| format!("transport block proposal request root read failed: {error}"))
    };
    if count_request_dirs()? >= MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS {
        prune_stale_transport_proposal_request_dirs(
            vote_dir,
            STALE_TRANSPORT_PROPOSAL_REQUEST_DIR_AGE,
        );
        if count_request_dirs()? >= MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS {
            return Err(format!(
                "transport block proposal request directory reached cap {MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS}"
            ));
        }
    }
    let sequence = PROPOSAL_REQUEST_DIR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let dir_name = format!("{message_id}.{}.{sequence}", std::process::id());
    let path = request_root.join(&dir_name);
    let active_key = transport_proposal_request_root_key(&request_root).join(&dir_name);
    // Register ownership before the directory exists, so there is no window
    // in which a sweep can see it unowned.
    active_transport_proposal_request_dirs().insert(active_key.clone());
    if let Err(error) = std::fs::create_dir(&path) {
        // Nothing was created, so there is nothing to own or remove: in
        // particular a pre-existing directory of that name is not ours.
        active_transport_proposal_request_dirs().remove(&active_key);
        return Err(format!(
            "transport block proposal request directory failed: {error}"
        ));
    }
    Ok(TransportProposalRequestDir { path, active_key })
}

/// Proposal requests are pinned to a parent. Preserve the retry signal at
/// the string transport boundary so the caller can refresh that parent.
fn proposal_failure(context: &str, error: std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::WouldBlock {
        format!("{context}: WouldBlock: {error} (refresh the parent and retry)")
    } else {
        format!("{context}: {error}")
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_transport_block_proposal_line(
    stream: &mut impl std::io::Write,
    data_dir: &Path,
    key_file: &Path,
    vote_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
) -> Result<TransportBlockProposalResponseEnvelope, String> {
    let envelope = parse_transport_block_proposal_request(line)?;
    validate_transport_block_proposal_request(&envelope, data_dir, topology, local_status)?;
    check_request_vote_sets(
        data_dir,
        envelope.block_height,
        envelope.view,
        envelope.timeout_certificate_json.as_deref(),
        None,
    )?;

    let embedded_batch_bytes = json_escaped_string_len(&envelope.batch_json);
    if embedded_batch_bytes > crate::validator_loop::MAX_VALIDATOR_LOOP_BLOCK_BYTES
        && !is_verified_high_qc_reproposal(
            data_dir,
            envelope.block_height,
            envelope.view,
            &envelope.expected_proposal,
            envelope.timeout_certificate_json.as_deref(),
            None,
        )
    {
        return Err(format!(
            "transport block proposal refused: fresh batch embedded JSON size {embedded_batch_bytes} exceeds maximum {} bytes",
            crate::validator_loop::MAX_VALIDATOR_LOOP_BLOCK_BYTES
        ));
    }

    // Staging files live only for this call: the guard removes the directory
    // on every exit path, so finished or refused requests never count toward
    // `MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS`.
    let request_dir_guard =
        reserve_transport_proposal_request_dir(vote_dir, &envelope.frame.message_id)?;
    let request_dir = request_dir_guard.path();
    let batch_file = request_dir.join("batch.json");
    let proposal_file = request_dir.join("proposal.json");
    std::fs::write(&batch_file, envelope.batch_json.as_bytes())
        .map_err(|error| format!("transport block proposal batch write failed: {error}"))?;
    let timeout_certificate_file = match envelope.timeout_certificate_json.as_ref() {
        Some(json) => {
            let path = request_dir.join("timeout-certificate.json");
            std::fs::write(&path, json.as_bytes()).map_err(|error| {
                format!("transport block proposal timeout certificate write failed: {error}")
            })?;
            Some(path)
        }
        None => None,
    };
    let required_parent = RequiredBlockParent::from(&envelope.required_parent);
    if let Err(error) = fetch_block_clock_fields_if_missing(
        data_dir,
        topology,
        local_status,
        required_parent.height.saturating_add(1),
        timeout_certificate_file.as_deref(),
        BLOCK_CLOCK_FIELDS_FETCH_DEADLINE_MS,
    ) {
        eprintln!("WARN {}", transport_text(&error, TRANSPORT_DETAIL_BYTES));
    }
    let unsigned = postfiat_node::propose_batch_with_required_parent_and_effects_with_timings(
        BatchProposalOptions {
            data_dir: data_dir.to_path_buf(),
            verify_block_log: false,
            batch_kind: Some(envelope.batch_kind.clone()),
            batch_file,
            proposal_file,
            view: Some(envelope.view),
            timeout_certificate_file: timeout_certificate_file.clone(),
            key_file: None,
            validator_id: None,
        },
        &required_parent,
        &envelope.expected_proposal.fastpay_pre_state_effects,
    )
    .map_err(|error| proposal_failure("transport block proposal reconstruction failed", error))?
    .proposal;
    if unsigned != envelope.expected_proposal {
        return Err(
            "transport block proposal reconstruction differs from requester expectation"
                .to_string(),
        );
    }

    if let Some(spent) = consensus_v2_proposer_view_spent(data_dir, &unsigned)
        .map_err(|error| format!("transport block proposal view check failed: {error}"))?
    {
        return Err(spent);
    }
    let genesis = NodeStore::new(data_dir)
        .read_genesis()
        .map_err(|error| format!("transport block proposal genesis failed: {error}"))?;
    let consensus_v2_active = consensus_v2_active_at(&genesis, unsigned.block_height);
    let timeout_certificate = if consensus_v2_active && unsigned.view > 0 {
        let path = timeout_certificate_file.as_ref().ok_or_else(|| {
            "transport consensus v2 nonzero view omitted timeout certificate".to_string()
        })?;
        Some(
            verify_block_timeout_certificate_file(BlockTimeoutCertificateVerifyOptions {
                data_dir: data_dir.to_path_buf(),
                verify_block_log: false,
                certificate_file: path.clone(),
            })
            .map_err(|error| format!("transport consensus v2 timeout certificate failed: {error}"))?
            .consensus_v2_certificate
            .ok_or_else(|| {
                "transport timeout certificate omitted consensus v2 certificate".to_string()
            })?,
        )
    } else {
        None
    };
    // A requester that skipped this check (an older node) must not make this
    // proposer spend its view on a block the timeout certificate excludes.
    if let Some(reproposal) =
        consensus_v2_required_reproposal(data_dir, &unsigned, timeout_certificate.as_ref())
            .map_err(|error| format!("transport block proposal view check failed: {error}"))?
    {
        return Err(reproposal);
    }
    // Reserve the normal durable one-proposal-per-height vote lock before
    // emitting either proposer signature. Replays of the same proposal are
    // allowed; a conflicting request fails closed.
    if genesis.validator_profile.is_some() {
        postfiat_node::reserve_profile_proposal_vote(
            data_dir,
            &local_status.node_id,
            &unsigned,
            envelope.block_height,
        )
        .map_err(|e| e.to_string())?;
    } else {
        let lock_vote_file = request_dir.join("proposer-lock.block_vote.json");
        create_block_vote_for_verified_proposal(BlockVoteForVerifiedProposalOptions {
            data_dir: data_dir.to_path_buf(),
            verify_block_log: false,
            key_file: key_file.to_path_buf(),
            validator_id: Some(local_status.node_id.clone()),
            proposal: unsigned.clone(),
            block_height: Some(envelope.block_height),
            vote_file: lock_vote_file,
        })
        .map_err(|error| format!("transport block proposal lock failed: {error}"))?;
    }

    let proposal =
        sign_verified_block_proposal(data_dir, unsigned, key_file, &local_status.node_id)
            .map_err(|error| format!("transport block proposal signing failed: {error}"))?;
    let consensus_v2_proposal = if consensus_v2_active {
        Some(
            create_consensus_v2_proposal_for_block(
                data_dir,
                &proposal,
                timeout_certificate.as_ref(),
                key_file,
            )
            .map_err(|error| format!("transport consensus v2 proposal signing failed: {error}"))?,
        )
    } else {
        None
    };

    // Nothing below reads the staging files; release the slot before the
    // requester can observe the response.
    drop(request_dir_guard);

    let response_state = transport_hello(topology, local_status);
    let response_payload = transport_block_proposal_response_payload(
        &envelope.frame.message_id,
        &proposal,
        consensus_v2_proposal.as_ref(),
        &response_state,
    )?;
    let response_frame = frame_message(
        &network_domain_from_topology(topology),
        local_status.node_id.clone(),
        Some(envelope.frame.from.clone()),
        TRANSPORT_BLOCK_PROPOSAL_RESPONSE_TOPIC,
        &response_payload,
    )
    .map_err(|error| format!("transport block proposal response frame failed: {error}"))?;
    let response = TransportBlockProposalResponseEnvelope {
        schema: TRANSPORT_BLOCK_PROPOSAL_RESPONSE_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        auth: sign_transport_envelope_auth(
            data_dir,
            topology,
            &local_status.node_id,
            &response_frame,
        )?,
        frame: response_frame,
        request_message_id: envelope.frame.message_id,
        proposal,
        consensus_v2_proposal,
        state: response_state,
    };
    write_json_line(stream, &response)?;
    stream
        .flush()
        .map_err(|error| format!("transport block proposal response flush failed: {error}"))?;
    Ok(response)
}

// Hold only the mark across validation, never the mutex or a file lock.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Voting(PathBuf, postfiat_types::ConsensusV2Round, postfiat_types::ConsensusV2Phase);

static VOTING: (Mutex<BTreeSet<Arc<Voting>>>, Condvar) = (Mutex::new(BTreeSet::new()), Condvar::new());

struct InFlight(Arc<Voting>);

type VoteStore = Arc<postfiat_storage::transactional::TransactionalStore>;

impl Voting {
    fn enter(self, timeout: Duration, lease: &mut Option<VoteStore>) -> Result<InFlight, String> {
        let started = Instant::now();
        let mut set = VOTING.0.lock().unwrap();
        let mut reopen = false;
        if set.contains(&self) {
            reopen = lease.take().is_some();
            let (next, waited) = VOTING.1.wait_timeout_while(set, timeout,
                |set| set.contains(&self)).unwrap();
            if waited.timed_out() { return Err("vote request timed out".into()); }
            set = next;
        }
        let key = Arc::new(self);
        set.insert(key.clone());
        drop(set);
        let pending = InFlight(key);
        if reopen {
            // A sibling publication reader retries at most every 50 ms. Give it
            // one poll between writers, outside the mutex, only after contention.
            std::thread::sleep(Duration::from_millis(60).min(timeout.saturating_sub(started.elapsed())));
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() { return Err("vote request timed out".into()); }
            // The storage retry loop checks its deadline before sleeping up to 500 ms.
            *lease = postfiat_storage::transactional::with_writer_lease_deadline(
                remaining.saturating_sub(Duration::from_millis(500)),
                || postfiat_node::hold_transactional_store(&pending.0.0),
            )?;
        }
        Ok(pending)
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        VOTING.0.lock().unwrap().remove(&self.0);
        VOTING.1.notify_all();
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_transport_block_vote_line(
    stream: &mut WriteAfterStoreRelease<impl std::io::Write, VoteStore>,
    data_dir: &Path,
    key_file: &Path,
    vote_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
    require_signed_proposal: bool,
    transport_read_ms: f64,
    session_peer: Option<&str>,
    timeout: Duration,
) -> Result<TransportBlockVoteResponse, String> {
    let arrived = std::time::SystemTime::now();
    let total_start = Instant::now();
    let mut timings = TransportBlockVoteHandlingTimingReport {
        schema: "postfiat-transport-block-vote-handling-timings-v1".to_string(),
        total_ms: 0.0,
        transport_read_ms,
        request_parse_ms: 0.0,
        request_validate_ms: 0.0,
        auth_validate_ms: 0.0,
        signed_proposal_policy_ms: 0.0,
        request_dir_ms: 0.0,
        batch_file_write_ms: 0.0,
        proposal_file_write_ms: 0.0,
        vote_creation_ms: 0.0,
        response_build_ms: 0.0,
        response_json_serde_ms: 0.0,
        transport_write_ms: 0.0,
        process_spawn_ms: 0.0,
        block_vote_breakdown: BlockVoteCreationTimingReport::default(),
    };

    let stage_start = Instant::now();
    let mut envelope = parse_transport_block_vote_request(line)?;
    timings.request_parse_ms = monotonic_elapsed_ms(stage_start);

    let stage_start = Instant::now();
    validate_transport_block_vote_request(&envelope, topology, local_status)?;
    timings.request_validate_ms = monotonic_elapsed_ms(stage_start);

    let stage_start = Instant::now();
    validate_transport_request_sender(
        session_peer,
        envelope.auth.as_ref(),
        data_dir,
        topology,
        &envelope.frame,
        &local_status.node_id,
    )?;
    #[cfg(feature = "keyed-ledger")]
    postfiat_node::keyed_ledger::check_service_publication(data_dir).map_err(|e| e.to_string())?;
    timings.auth_validate_ms = monotonic_elapsed_ms(stage_start);

    let stage_start = Instant::now();
    // Reconstruct the file used by the local vote checks only after verifying
    // the signature over the received wire representation.
    if let Some(request) = &envelope.consensus_v2 {
        if let Some(timeout) = &request.timeout_certificate {
            if envelope.timeout_certificate_json.is_none() {
                let genesis = postfiat_storage::NodeStore::new(data_dir)
                    .read_genesis()
                    .map_err(|e| e.to_string())?;
                if genesis.validator_profile.is_some() {
                    if !timeout.permits_ancestry(&request.prior_qcs) {
                        return Err("invalid profile timeout QC ancestry".into());
                    }
                    let file = BlockTimeoutCertificateFile::from_profile_timeout(
                        timeout.clone(),
                        request.prior_qcs.clone(),
                    );
                    envelope.timeout_certificate_json =
                        Some(serde_json::to_string(&file).map_err(|e| e.to_string())?);
                }
            }
        }
    }
    validate_signed_proposal_policy(&envelope.proposal_json, require_signed_proposal)?;
    timings.signed_proposal_policy_ms = monotonic_elapsed_ms(stage_start);

    // Local prepare-vote policy: refuse oversized fresh batches before parsing
    // or writing request files, and while the validator block loop is running,
    // refuse to prepare-vote on a fresh empty heartbeat block before the
    // voter's minimum heartbeat interval has elapsed. Never applied to
    // verified precommits, verified high_qc re-proposals, replay, or catch-up.
    let embedded_batch_bytes = json_escaped_string_len(&envelope.batch_json);
    if embedded_batch_bytes > crate::validator_loop::MAX_VALIDATOR_LOOP_BLOCK_BYTES {
        let exempt = serde_json::from_str::<BlockProposalFile>(&envelope.proposal_json)
            .ok()
            .is_some_and(|block_proposal| {
                let verified_precommit = envelope.consensus_v2.as_ref().is_some_and(|request| {
                    is_verified_precommit_request(
                        data_dir,
                        envelope.block_height,
                        envelope.view,
                        &block_proposal,
                        request,
                    )
                });
                verified_precommit
                    || is_verified_high_qc_reproposal(
                        data_dir,
                        envelope.block_height,
                        envelope.view,
                        &block_proposal,
                        envelope.timeout_certificate_json.as_deref(),
                        envelope.consensus_v2.as_ref(),
                    )
            });
        if !exempt {
            return Err(format!(
                "transport block vote refused: fresh batch embedded JSON size {embedded_batch_bytes} exceeds maximum {} bytes",
                crate::validator_loop::MAX_VALIDATOR_LOOP_BLOCK_BYTES
            ));
        }
    }

    let is_precommit = envelope
        .consensus_v2
        .as_ref()
        .is_some_and(|request| request.phase == postfiat_types::ConsensusV2Phase::Precommit);
    let stage_start = Instant::now();
    check_request_vote_sets(
        data_dir,
        envelope.block_height,
        envelope.view,
        envelope.timeout_certificate_json.as_deref(),
        envelope.consensus_v2.as_ref(),
    )?;
    let request_dir = vote_dir.join("requests");
    std::fs::create_dir_all(&request_dir).map_err(|error| {
        format!("transport block vote request directory create failed: {error}")
    })?;
    timings.request_dir_ms = monotonic_elapsed_ms(stage_start);

    let batch_file = request_dir.join(format!("{}.batch.json", envelope.frame.message_id));
    let proposal_file = request_dir.join(format!("{}.proposal.json", envelope.frame.message_id));
    let timeout_certificate_file = envelope.timeout_certificate_json.as_ref().map(|_| {
        request_dir.join(format!(
            "{}.timeout-certificate.json",
            envelope.frame.message_id
        ))
    });
    let vote_file = vote_dir.join(format!(
        "{}.{}.{}.block_vote.json",
        envelope.block_height, envelope.view, local_status.node_id
    ));

    let genesis = postfiat_storage::NodeStore::try_new_read_only(data_dir)
        .and_then(|s| s.read_genesis()).map_err(|e| e.to_string())?;
    let profile = genesis.validator_profile.is_some();
    let keep = profile && envelope.consensus_v2.as_ref()
        .is_some_and(|r| r.proposal.proposer == envelope.frame.from);
    let mut pending = None;
    // On errors too, release the writer before waking the next question.
    let mut lease = stream.lease.take();
    if let Some(request) = envelope.consensus_v2.as_ref().filter(|_| profile) {
        if keep {
            postfiat_node::trace_vote_time("arrived", &local_status.node_id, request.proposal.round, request.phase, arrived);
        }
        let key = Voting(data_dir.canonicalize().map_err(|e| e.to_string())?, request.proposal.round, request.phase);
        #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
        let timeout = std::fs::read_to_string(data_dir.join("short-wait")).ok()
            .map(|ms| Duration::from_millis(ms.parse().unwrap())).unwrap_or(timeout);
        pending = Some(key.enter(timeout.saturating_sub(total_start.elapsed()), &mut lease)?);
    }

    if let (Some(path), Some(json)) = (
        timeout_certificate_file.as_ref(),
        envelope.timeout_certificate_json.as_ref(),
    ) {
        serde_json::from_str::<serde_json::Value>(json).map_err(|error| {
            format!("transport block vote timeout certificate is not valid JSON: {error}")
        })?;
        std::fs::write(path, json.as_bytes()).map_err(|error| {
            format!("transport block vote timeout certificate write failed: {error}")
        })?;
    }

    let consensus_block_proposal = envelope
        .consensus_v2
        .as_ref()
        .map(|request| {
            let block_proposal: BlockProposalFile = serde_json::from_str(&envelope.proposal_json)
                .map_err(|error| {
                format!("transport consensus v2 block proposal parse failed: {error}")
            })?;
            verify_consensus_v2_proposal_matches_block(
                data_dir,
                &block_proposal,
                &request.proposal,
            )
            .map_err(|error| format!("transport consensus v2 proposal binding failed: {error}"))?;
            Ok::<_, String>(block_proposal)
        })
        .transpose()?;
    #[cfg(test)]
    if envelope
        .consensus_v2
        .as_ref()
        .is_some_and(|r| r.phase == postfiat_types::ConsensusV2Phase::Prepare)
    {
        crate::validator_loop::tests::race::deliver(
            data_dir,
            &local_status.node_id,
            envelope.block_height,
            envelope.view,
        );
    }
    // A failed prepare cannot go on to normal V2 vote creation. Verify the
    // signed request here too, including on pre-compact chains.
    let note_omission = |error: &std::io::Error| {
        if !error
            .get_ref()
            .is_some_and(|e| e.is::<postfiat_node::OmittedFastPayEffect>())
        {
            return;
        }
        let Some(request) = envelope.consensus_v2.as_ref() else {
            return;
        };
        if request.phase == postfiat_types::ConsensusV2Phase::Prepare
            && request.proposal.proposer == envelope.frame.from
            && request.proposal.round.view == envelope.view
            && request.proposal.valid_qc.is_none()
            && request.prepare_qc.is_none()
            && request
                .timeout_certificate
                .as_ref()
                .is_none_or(|tc| tc.high_qc.is_none())
            && check_signed_request(
                data_dir,
                envelope.block_height,
                envelope.view,
                request,
                None,
            )
            .is_ok()
        {
            crate::validator_loop::note_omitted_payment(
                data_dir,
                envelope.block_height,
                envelope.view,
            );
        }
    };
    let write_request_files =
        |timings: &mut TransportBlockVoteHandlingTimingReport| -> Result<(), String> {
            let stage_start = Instant::now();
            std::fs::write(&batch_file, envelope.batch_json.as_bytes())
                .map_err(|error| format!("transport block vote batch write failed: {error}"))?;
            timings.batch_file_write_ms = monotonic_elapsed_ms(stage_start);

            let stage_start = Instant::now();
            std::fs::write(&proposal_file, envelope.proposal_json.as_bytes())
                .map_err(|error| format!("transport block vote proposal write failed: {error}"))?;
            timings.proposal_file_write_ms = monotonic_elapsed_ms(stage_start);
            Ok(())
        };
    let stage_start = Instant::now();
    let replay = if let Some(request) = envelope.consensus_v2.as_ref().filter(|_| profile) {
        let proposal = &request.proposal;
        let (domain, committee) = postfiat_node::consensus_v2_context_for_height(data_dir, envelope.block_height).map_err(|e| e.to_string())?;
        if let Some(bytes) = postfiat_node::kept_vote_bytes(data_dir, &domain, proposal.round, request.phase, keep)
            .map_err(|e| e.to_string())? {
            // Compact requests already passed check_signed_request in check_request_vote_sets.
            if !genesis.compact_votes_at(envelope.block_height) {
                check_signed_request(data_dir, envelope.block_height, envelope.view, request, None)?;
            }
            if !keep {
                postfiat_node::trace_vote_time("arrived", &local_status.node_id, proposal.round, request.phase, arrived);
            }
            let block = consensus_block_proposal.as_ref().ok_or("missing block proposal")?;
            postfiat_node::verify_signed_block_proposal(data_dir, block).map_err(|e| e.to_string())?;
            let vote: postfiat_types::ConsensusV2Vote = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if is_precommit != request.prepare_qc.is_some() || proposal.round.view != envelope.view
                || block.batch_kind != envelope.batch_kind || vote.validator != local_status.node_id
                || vote.round != proposal.round || vote.phase != request.phase
                || vote.block.as_ref() != Some(&proposal.block)
                || serde_json::to_vec(&vote).map_err(|e| e.to_string())? != bytes {
                return Err("stored vote does not match request".into());
            }
            postfiat_ordering_fast::verify_consensus_v2_vote(&domain, &committee, &vote).map_err(|e| e.to_string())?;
            Some(vote)
        } else { None }
    } else { None };
    if replay.is_none() && !is_precommit {
        let is_high_qc_reproposal = envelope.consensus_v2.as_ref().is_some_and(|request| {
            request.proposal.valid_qc.is_some()
                || request
                    .timeout_certificate
                    .as_ref()
                    .is_some_and(|tc| tc.high_qc.is_some())
        }) || envelope
            .timeout_certificate_json
            .as_deref()
            .and_then(|json| serde_json::from_str::<BlockTimeoutCertificateFile>(json).ok())
            .and_then(|tc| tc.consensus_v2_certificate)
            .is_some_and(|tc| tc.high_qc.is_some());
        if !is_high_qc_reproposal {
            let is_empty_heartbeat_batch = envelope.batch_kind == "transparent"
                && serde_json::from_str::<postfiat_types::TransactionBatch>(&envelope.batch_json)
                    .is_ok_and(|batch| batch.heartbeat_height.is_some() && batch.is_empty());
            if is_empty_heartbeat_batch {
                crate::validator_loop::check_heartbeat_prepare_vote_allowed(
                    data_dir,
                    envelope.block_height,
                )?;
            }
        }
    }

    let legacy_vote = if replay.is_some() { None } else if profile {
        let request = envelope
            .consensus_v2
            .as_ref()
            .ok_or_else(|| "profile requires a V2 vote request".to_string())?;
        let fast_target = if request.phase == postfiat_types::ConsensusV2Phase::Precommit {
            if let (Some(block_proposal), Some(prepare_qc)) = (
                consensus_block_proposal.as_ref(),
                request.prepare_qc.as_ref(),
            ) {
                postfiat_node::try_verify_profile_precommit_target_from_prepare_lock(
                    data_dir,
                    &local_status.node_id,
                    &envelope.batch_kind,
                    block_proposal,
                    &request.proposal,
                    prepare_qc,
                    timeout_certificate_file.as_deref(),
                    envelope.block_height,
                    envelope.view,
                )
                .map_err(|error| {
                    nudge_validator_catch_up(data_dir, envelope.block_height);
                    proposal_failure("profile proposal verification failed", error)
                })?
            } else {
                None
            }
        } else {
            None
        };
        let target = match fast_target {
            Some(target) => target,
            None => {
                write_request_files(&mut timings)?;
                #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
                vote_probe::note(data_dir, envelope.block_height, "execute");
                #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
                vote_probe::before_execute(data_dir,envelope.block_height)?;
                postfiat_node::validate_profile_vote_target(
                    data_dir,
                    &local_status.node_id,
                    &batch_file,
                    &proposal_file,
                    timeout_certificate_file.as_deref(),
                    envelope.block_height,
                )
                .map_err(|error| {
                    note_omission(&error);
                    nudge_validator_catch_up(data_dir, envelope.block_height);
                    proposal_failure("profile proposal verification failed", error)
                })?
            }
        };
        timings.block_vote_breakdown.target_breakdown = target;
        None
    } else {
        let report = if envelope
            .consensus_v2
            .as_ref()
            .is_some_and(|request| request.phase == postfiat_types::ConsensusV2Phase::Precommit)
        {
            let vote = read_block_vote_for_verified_proposal(
                data_dir,
                consensus_block_proposal
                    .as_ref()
                    .ok_or_else(|| "consensus v2 precommit omitted block proposal".to_string())?,
                &vote_file,
            )
            .map_err(|error| {
                format!("transport consensus v2 precommit prepare-vote recovery failed: {error}")
            })?;
            BlockVoteWithTimingsReport {
                vote,
                timings: BlockVoteCreationTimingReport {
                    schema: "postfiat.block_vote_creation_timing.v1".to_string(),
                    total_ms: monotonic_elapsed_ms(stage_start),
                    ..BlockVoteCreationTimingReport::default()
                },
            }
        } else {
            write_request_files(&mut timings)?;
            create_block_vote_with_timings(BlockVoteOptions {
                data_dir: data_dir.to_path_buf(),
                verify_block_log: false,
                key_file: key_file.to_path_buf(),
                validator_id: Some(local_status.node_id.clone()),
                batch_file: Some(batch_file),
                proposal_file: Some(proposal_file),
                timeout_certificate_file,
                block_height: Some(envelope.block_height),
                vote_file: vote_file.clone(),
            })
            .map_err(|error| {
                note_omission(&error);
                // Asked to vote on a block whose parent it lacks: pull it.
                nudge_validator_catch_up(data_dir, envelope.block_height);
                proposal_failure("transport block vote signing failed", error)
            })?
        };
        timings.block_vote_breakdown = report.timings;
        Some(report.vote)
    };

    timings.vote_creation_ms = monotonic_elapsed_ms(stage_start);

    let consensus_v2_vote = match envelope.consensus_v2.as_ref() {
        None => None,
        Some(request) => {
            let vote = match (replay.as_ref(), request.phase) {
                (Some(saved), _) => saved.clone(),
                (None, postfiat_types::ConsensusV2Phase::Prepare) => {
                    if request.prepare_qc.is_some() {
                        return Err(
                            "transport consensus v2 prepare request carried prepare QC".to_string()
                        );
                    }
                    postfiat_node::create_consensus_v2_prepare_vote_for_collection(
                        data_dir,
                        &request.proposal,
                        request.timeout_certificate.as_ref(),
                        key_file,
                        &local_status.node_id, keep,
                    )
                    .map_err(|error| {
                        format!("transport consensus v2 prepare signing failed: {error}")
                    })?
                }
                (None, postfiat_types::ConsensusV2Phase::Precommit) => {
                    let prepare_qc = request.prepare_qc.as_ref().ok_or_else(|| {
                        "transport consensus v2 precommit request omitted prepare QC".to_string()
                    })?;
                    let (domain, validators) = postfiat_node::consensus_v2_context_for_height(
                        data_dir,
                        request.proposal.round.height,
                    )
                    .map_err(|error| format!("transport consensus v2 context: {error}"))?;
                    let graph = read_consensus_v2_qc_graph_for_proposal(
                        data_dir,
                        &domain,
                        &validators,
                        request.proposal.round.view,
                        request.proposal.valid_qc.as_ref(),
                        request.timeout_certificate.as_ref(),
                    )
                    .map_err(|error| format!("transport consensus v2 QC graph: {error}"))?;
                    postfiat_ordering_fast::verify_consensus_v2_proposal(
                        &domain,
                        &validators,
                        &request.proposal,
                        request.timeout_certificate.as_ref(),
                        &graph,
                        postfiat_node::live_consensus_v2_timeout_qc_merge_activation_height(
                            data_dir,
                        )
                        .map_err(|error| format!("transport consensus v2 activation: {error}"))?,
                    )
                    .map_err(|error| {
                        format!("transport consensus v2 precommit proposal failed: {error}")
                    })?;
                    postfiat_node::create_consensus_v2_precommit_vote_for_collection(
                        data_dir,
                        prepare_qc,
                        key_file,
                        &local_status.node_id, keep,
                    )
                    .map_err(|error| {
                        format!("transport consensus v2 precommit signing failed: {error}")
                    })?
                }
            };
            #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
            if replay.is_none() {vote_probe::note(data_dir, envelope.block_height, &format!("signed-{:?}", vote.phase));}
            if !is_precommit {
                    // Never release the signature until the payload is retrievable.
                    crate::validator_loop::batch_pull::retain_vote(
                        replay.is_some(),
                        data_dir,
                        &request.proposal.block.payload_hash,
                        &envelope.proposal_json,
                        &envelope.batch_json,
                    )?;
            }
            Some(vote)
        }
    };
    drop(lease);
    drop(pending);

    let stage_start = Instant::now();
    let response = TransportBlockVoteResponse {
        schema: TRANSPORT_BLOCK_VOTE_RESPONSE_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        from: local_status.node_id.clone(),
        to: envelope.frame.from.clone(),
        message_id: envelope.frame.message_id.clone(),
        payload_hash: envelope.frame.payload_hash.clone(),
        block_height: envelope.block_height,
        view: envelope.view,
        vote_file: if profile {
            String::new()
        } else {
            vote_file.display().to_string()
        },
        vote: legacy_vote,
        consensus_v2_vote,
        state: transport_hello(topology, local_status),
        timings: None,
        verified: true,
    };
    timings.response_build_ms = monotonic_elapsed_ms(stage_start);

    let mut response = response;
    timings.total_ms = transport_read_ms + monotonic_elapsed_ms(total_start);
    response.timings = Some(timings.clone());

    let stage_start = Instant::now();
    #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
    vote_probe::before_reply(data_dir, &mut response);
    let response_json = serde_json::to_string(&response)
        .map_err(|error| format!("transport block vote response serialization failed: {error}"))?;
    // Populate server-side `Ok(response)` telemetry (matching `transport_write_ms`
    // below) without serializing the wire response a second time.
    if let Some(response_timings) = response.timings.as_mut() {
        response_timings.response_json_serde_ms = monotonic_elapsed_ms(stage_start);
        response_timings.total_ms = transport_read_ms + monotonic_elapsed_ms(total_start);
    }

    let stage_start = Instant::now();
    if let Some(ref v2_vote) = response.consensus_v2_vote {
        let barrier_id = match v2_vote.phase {
            postfiat_types::ConsensusV2Phase::Prepare => "prepare_reply",
            postfiat_types::ConsensusV2Phase::Precommit => "precommit_reply",
        };
        if postfiat_node::crash_vote_barrier(
            barrier_id,
            v2_vote.round.height,
            v2_vote.round.view,
            Some(&v2_vote.validator),
        ) == postfiat_node::CrashBarrierOutcome::Drop
        {
            return Err(format!(
                "transport block vote response dropped by {barrier_id} crash barrier"
            ));
        }
    }
    write_transport_frame(stream, &response_json)?;
    stream
        .flush()
        .map_err(|error| format!("transport block vote response write failed: {error}"))?;
    if let Some(response_timings) = response.timings.as_mut() {
        response_timings.transport_write_ms = monotonic_elapsed_ms(stage_start);
        response_timings.total_ms = transport_read_ms + monotonic_elapsed_ms(total_start);
    }
    if let Some(vote) = response.consensus_v2_vote.as_ref().filter(|_| keep || replay.is_some()) {
        postfiat_node::trace_vote_time("sent", &vote.validator, vote.round, vote.phase, std::time::SystemTime::now());
    }
    Ok(response)
}

pub(super) fn check_request_vote_sets(
    data_dir: &Path,
    block_height: u64,
    view: u64,
    timeout_certificate_json: Option<&str>,
    consensus_v2: Option<&TransportConsensusV2VoteRequest>,
) -> Result<(), String> {
    check_vote_sets_in_round(
        data_dir,
        block_height,
        view,
        timeout_certificate_json,
        consensus_v2,
        None,
    )
}

fn check_vote_sets_in_round(
    data_dir: &Path,
    block_height: u64,
    view: u64,
    timeout_certificate_json: Option<&str>,
    consensus_v2: Option<&TransportConsensusV2VoteRequest>,
    round: Option<&postfiat_node::ConsensusV2VoteRound>,
) -> Result<(), String> {
    if consensus_v2.is_some_and(|v2| v2.proposal.round.height != block_height) {
        return Err("consensus proposal height mismatch".into());
    }
    if timeout_certificate_json.is_none() && consensus_v2.is_none() {
        return Ok(());
    }
    let genesis = postfiat_storage::NodeStore::new(data_dir)
        .read_genesis()
        .map_err(|e| e.to_string())?;
    let active = genesis.compact_votes_at(block_height);
    if !active {
        if consensus_v2.is_some_and(|request| {
            matches!(
                request.proposal.signature,
                postfiat_types::ProposalSignature::Compact { .. }
            ) || request
                .prepare_qc
                .as_ref()
                .is_some_and(|qc| qc.votes.legacy().is_none())
                || request.timeout_certificate.as_ref().is_some_and(|tc| {
                    matches!(tc.votes, postfiat_types::TimeoutVotes::Compact { .. })
                })
        }) {
            return Err("unexpected compact vote request before activation".into());
        }
        if let Some(json) = timeout_certificate_json {
            let tc: BlockTimeoutCertificateFile =
                serde_json::from_str(json).map_err(|e| e.to_string())?;
            if tc
                .consensus_v2_certificate
                .is_some_and(|c| matches!(c.votes, postfiat_types::TimeoutVotes::Compact { .. }))
                || tc
                    .consensus_v2_high_qcs
                    .iter()
                    .any(|q| q.votes.legacy().is_none())
            {
                return Err("unexpected compact timeout evidence before activation".into());
            }
        }
        return Ok(());
    }

    if let Some(json) = timeout_certificate_json {
        let timeout: BlockTimeoutCertificateFile =
            serde_json::from_str(json).map_err(|e| e.to_string())?;
        if timeout.block_height != block_height {
            return Err("timeout certificate height mismatch".into());
        }
        postfiat_node::verify_block_timeout_certificate(data_dir, &timeout)
            .map_err(|e| e.to_string())?;
    }
    if let Some(request) = consensus_v2 {
        check_signed_request(data_dir, block_height, view, request, round)?;
    }
    Ok(())
}

fn check_signed_request(
    data_dir: &Path,
    block_height: u64,
    view: u64,
    request: &TransportConsensusV2VoteRequest,
    round: Option<&postfiat_node::ConsensusV2VoteRound>,
) -> Result<(), String> {
    if request.proposal.round.height != block_height {
        return Err("consensus proposal height mismatch".into());
    }
    let loaded;
    let (domain, committee) = match round {
        Some(round) => round.context(),
        None => {
            loaded = postfiat_node::consensus_v2_context_for_height(data_dir, block_height)
                .map_err(|e| e.to_string())?;
            &loaded
        }
    };
    let graph = read_consensus_v2_qc_graph_for_proposal(
        data_dir,
        domain,
        committee,
        view,
        request.proposal.valid_qc.as_ref(),
        request.timeout_certificate.as_ref(),
    )
    .map_err(|e| e.to_string())?;
    #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
    vote_probe::note(data_dir,block_height,"checked");
    postfiat_ordering_fast::verify_consensus_v2_proposal(
        domain,
        committee,
        &request.proposal,
        request.timeout_certificate.as_ref(),
        &graph,
        postfiat_node::live_consensus_v2_timeout_qc_merge_activation_height(data_dir)
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if let Some(qc) = request.prepare_qc.as_ref() {
        if qc.round != request.proposal.round
            || qc.phase != postfiat_types::ConsensusV2Phase::Prepare
        {
            return Err("wrong forwarded prepare QC round or phase".into());
        }
        if qc.block.as_ref() != Some(&request.proposal.block) {
            return Err("wrong forwarded prepare QC block".into());
        }
        postfiat_ordering_fast::verify_consensus_v2_qc(domain, committee, qc)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

// Workers outlive the collector, including a prepare still awaiting a reply
// during precommit. Close both phases on every exit, including failures.
struct Collecting(Arc<VoteRequest>);

impl Drop for Collecting {
    fn drop(&mut self) {
        self.0.round.closed.store(true, std::sync::atomic::Ordering::Release);
        self.0.trace("stopped");
    }
}

struct VoteRound {
    closed: std::sync::atomic::AtomicBool,
    committee: Option<postfiat_node::ConsensusV2VoteRound>,
    data_dir: PathBuf,
    topology: NetworkTopology,
    local_status: StatusReport,
}

struct VoteRequest {
    round: Arc<VoteRound>,
    block_height: u64,
    view: u64,
    batch_kind: String,
    consensus_v2: Option<TransportConsensusV2VoteRequest>,
    limit: u64,
    payload: String,
    commitment: postfiat_network::PreparedPayload,
}

impl VoteRequest {
    fn closed(&self) -> bool {
        self.round.closed.load(std::sync::atomic::Ordering::Acquire)
    }

    fn trace(&self, event: &str) {
        if self.proposer_collects() {
            eprintln!("vote_time event={event} unix_ms={} height={} view={} validator={}",
                crate::validator_loop::unix_ms(), self.block_height, self.view, self.round.local_status.node_id);
        }
    }

    fn proposer_collects(&self) -> bool {
        self.limit != MAX_TRANSPORT_FRAME_BYTES && self.consensus_v2.as_ref()
            .is_some_and(|v| v.proposal.proposer == self.round.local_status.node_id)
    }

    fn build(
        round: Arc<VoteRound>,
        kind: Option<String>,
        batch_file: &Path,
        proposal_file: &Path,
        timeout_certificate_file: Option<&Path>,
        height: Option<u64>,
        mut consensus_v2: Option<TransportConsensusV2VoteRequest>,
        timings: &mut TransportBlockVoteRequestTimingReport,
    ) -> Result<Self, String> {
        let stage_start = Instant::now();
        let limit = transport_frame_limit(&round.data_dir);
        let batch_json = read_transport_payload_file(batch_file, limit)?;
        serde_json::from_str::<serde_json::Value>(&batch_json)
            .map_err(|error| format!("transport block vote batch is not valid JSON: {error}"))?;
        let proposal_json = read_transport_payload_file(proposal_file, limit)?;
        let proposal = serde_json::from_str::<serde_json::Value>(&proposal_json)
            .map_err(|error| format!("transport block vote proposal is not valid JSON: {error}"))?;
        let timeout_certificate_json = match timeout_certificate_file {
            Some(path) => {
                let json = read_transport_payload_file(path, limit)?;
                serde_json::from_str::<serde_json::Value>(&json).map_err(|error| {
                    format!("transport block vote timeout certificate is not valid JSON: {error}")
                })?;
                Some(json)
            }
            None => None,
        };
        timings.payload_read_ms = monotonic_elapsed_ms(stage_start);

        let (proposal_height, view) = proposal_height_view(&proposal)?;
        let block_height = height.ok_or_else(|| {
            "transport block vote request requires --height for proposal-backed votes".to_string()
        })?;
        if proposal_height != block_height {
            return Err(format!(
            "transport block vote request proposal height {proposal_height} does not match --height {block_height}"
        ));
        }
        let batch_kind = kind.unwrap_or_else(|| "transparent".to_string());
        if !is_supported_transport_batch_kind(&batch_kind) {
            return Err(format!(
                "transport block vote request batch kind `{batch_kind}` is not supported"
            ));
        }
        // Malformed-QC tests must reach the receiving validator.
        #[cfg(test)]
        let validate_outbound = !round.data_dir.join("test-invalid-vote-request").exists();
        #[cfg(not(test))]
        let validate_outbound = true;
        if validate_outbound {
        check_vote_sets_in_round(
            &round.data_dir,
            block_height,
            view,
            timeout_certificate_json.as_deref(),
            consensus_v2.as_ref(),
            round.committee.as_ref(),
        )?;
        }
        let mut timeout_certificate_json = timeout_certificate_json;
        if let (Some(json), Some(request)) = (&timeout_certificate_json, &mut consensus_v2) {
            let file: BlockTimeoutCertificateFile =
                serde_json::from_str(json).map_err(|e| e.to_string())?;
            if file.certificate.votes.is_empty() {
                if file.consensus_v2_certificate.is_none()
                    || file.consensus_v2_certificate != request.timeout_certificate
                {
                    return Err("profile timeout file differs from vote request".into());
                }
                request.prior_qcs = file.consensus_v2_high_qcs;
                timeout_certificate_json = None;
            }
        }
        let stage_start = Instant::now();
        let framed_payload = transport_block_vote_request_payload(
            block_height,
            view,
            &batch_kind,
            &batch_json,
            &proposal_json,
            timeout_certificate_json.as_deref(),
            consensus_v2.as_ref(),
        )?;
        timings.request_json_serde_ms += monotonic_elapsed_ms(stage_start);

        let commitment = postfiat_network::PreparedPayload::new(
            &network_domain_from_topology(&round.topology),
            &framed_payload,
        )
        .map_err(|error| format!("transport block vote frame failed: {error}"))?;
        let payload = String::from_utf8(framed_payload).map_err(|e| e.to_string())?;
        Ok(Self {
            round,
            block_height,
            view,
            batch_kind,
            consensus_v2,
            limit,
            payload,
            commitment,
        })
    }

    fn envelope(&self, frame: &FramedMessage) -> Result<String, String> {
        let round = &self.round;
        let auth = if self.limit == MAX_TRANSPORT_FRAME_BYTES {
            Some(sign_transport_envelope_auth(
                &round.data_dir,
                &round.topology,
                &round.local_status.node_id,
                frame,
            )?)
        } else {
            None
        };
        routed_vote_envelope(&self.payload, &round.topology.topology_id, frame, auth)
    }
}

pub(super) fn routed_vote_envelope(
    payload: &str,
    topology_id: &str,
    frame: &FramedMessage,
    auth: Option<TransportEnvelopeAuth>,
) -> Result<String, String> {
    #[derive(serde::Serialize)]
    struct Route<'a> {
        topology_id: &'a str,
        frame: &'a FramedMessage,
        #[serde(skip_serializing_if = "Option::is_none")]
        auth: Option<TransportEnvelopeAuth>,
    }
    let route = serde_json::to_string(&Route {
        topology_id,
        frame,
        auth,
    })
    .map_err(|e| e.to_string())?;
    // Both serde structs start with the same constant schema. Insert the
    // route immediately after it, in TransportBlockVoteRequestEnvelope order.
    let (schema, fields) = payload
        .split_once(',')
        .ok_or("invalid vote payload object")?;
    Ok(format!("{schema},{},{fields}", &route[1..route.len() - 1]))
}

fn empty_vote_timings() -> TransportBlockVoteRequestTimingReport {
    TransportBlockVoteRequestTimingReport {
        schema: "postfiat-transport-block-vote-request-timings-v1".to_string(),
        total_ms: 0.0,
        attempt_loop_ms: 0.0,
        retry_sleep_ms: 0.0,
        topology_read_ms: 0.0,
        status_ms: 0.0,
        peer_lookup_ms: 0.0,
        payload_read_ms: 0.0,
        request_json_serde_ms: 0.0,
        request_frame_ms: 0.0,
        transport_connect_ms: 0.0,
        transport_write_ms: 0.0,
        transport_read_ms: 0.0,
        response_json_serde_ms: 0.0,
        response_validate_ms: 0.0,
        vote_json_serde_ms: 0.0,
        vote_file_write_ms: 0.0,
        remote_handling: None,
    }
}

pub(super) fn transport_block_vote_request(
    options: TransportBlockVoteRequestOptions,
) -> Result<TransportBlockVoteRequestReport, String> {
    let total_start = Instant::now();
    let mut timings = empty_vote_timings();
    let stage_start = Instant::now();
    let topology = read_topology_file(&options.topology_file)?;
    timings.topology_read_ms = monotonic_elapsed_ms(stage_start);

    let stage_start = Instant::now();
    let local_status = match options.local_status {
        Some(local_status) => local_status,
        None => status(NodeOptions {
            data_dir: options.data_dir.clone(),
        })
        .map_err(|error| format!("transport block vote request status failed: {error}"))?,
    };
    validate_status_matches_topology(&local_status, &topology)?;
    timings.status_ms = monotonic_elapsed_ms(stage_start);

    let round = Arc::new(VoteRound {
        closed: Default::default(),
        committee: options
            .consensus_v2
            .as_ref()
            .map(|v2| {
                let height = options.block_height.ok_or(
                    "transport block vote request requires --height for proposal-backed votes",
                )?;
                postfiat_node::ConsensusV2VoteRound::for_proposal(
                    &options.data_dir,
                    height,
                    &v2.proposal,
                )
                .map_err(|e| e.to_string())
            })
            .transpose()?,
        data_dir: options.data_dir,
        topology,
        local_status,
    });
    let request = VoteRequest::build(
        round,
        options.batch_kind,
        &options.batch_file,
        &options.proposal_file,
        options.timeout_certificate_file.as_deref(),
        options.block_height,
        options.consensus_v2,
        &mut timings,
    )?;
    send_vote_request(
        &request,
        options.to,
        &options.vote_file,
        options.timeout_ms,
        options.deadline,
        false,
        total_start,
        timings,
    )
}

#[allow(clippy::too_many_arguments)]
fn send_vote_request(
    request: &VoteRequest,
    to: String,
    vote_file: &Path,
    timeout_ms: u64,
    deadline: Option<Instant>,
    _fresh: bool,
    total_start: Instant,
    mut timings: TransportBlockVoteRequestTimingReport,
) -> Result<TransportBlockVoteRequestReport, String> {
    if request.closed() { return Err(PEER_VOTE_PHASE_FINISHED.into()); }
    let round = &request.round;
    let topology = &round.topology;
    let local_status = &round.local_status;
    let block_height = request.block_height;
    let view = request.view;
    let batch_kind = &request.batch_kind;
    let limit = request.limit;
    let profile = limit != MAX_TRANSPORT_FRAME_BYTES;
    let stage_start = Instant::now();
    let peer = topology
        .peer(&to)
        .ok_or_else(|| format!("target node `{}` is not in topology", to))?;
    timings.peer_lookup_ms = monotonic_elapsed_ms(stage_start);

    let peer_address = socket_address(&peer.host, peer.p2p_port);
    let stage_start = Instant::now();
    let frame = request.commitment.frame(
        local_status.node_id.clone(),
        Some(to.clone()),
        TRANSPORT_BLOCK_VOTE_TOPIC,
    );
    timings.request_frame_ms = monotonic_elapsed_ms(stage_start);
    let stage_start = Instant::now();
    let envelope_json = request.envelope(&frame)?;
    timings.request_json_serde_ms += monotonic_elapsed_ms(stage_start);
    let exchange = || {
        transport_block_vote_request_exchange(
            &peer_address,
            &envelope_json,
            timeout_ms,
            deadline,
            limit,
        )
    };
    #[cfg(feature = "new-devnet-accounts")]
    let exchange = || {
        if profile {
            profile_transport_exchange_aged(
                &round.data_dir,
                topology,
                &local_status.node_id,
                &to,
                &peer_address,
                &envelope_json,
                (timeout_ms, timeout_ms),
                deadline,
                limit,
                if _fresh { Duration::ZERO } else { Duration::from_millis(TRANSPORT_VALIDATOR_SESSION_MAX_AGE_MS) },
            )
        } else {
            exchange()
        }
    };
    let (line, transport_connect_ms, transport_write_ms, transport_read_ms) = exchange()?;
    timings.transport_connect_ms = transport_connect_ms;
    timings.transport_write_ms = transport_write_ms;
    timings.transport_read_ms = transport_read_ms;

    let stage_start = Instant::now();
    if request.closed() && request.consensus_v2.as_ref()
        .is_some_and(|v| v.phase == postfiat_types::ConsensusV2Phase::Precommit)
    {
        return Err(PEER_VOTE_PHASE_FINISHED.into());
    }
    let mut response = parse_transport_block_vote_response(&line)?;
    timings.response_json_serde_ms = monotonic_elapsed_ms(stage_start);

    let stage_start = Instant::now();
    // Record a signed conflict even if the ordinary target check below
    // rejects the second block or the other connection already won.
    if !request.closed() && request.proposer_collects() {
        #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
        vote_probe::note(&request.round.data_dir, request.block_height, "observe-conflicts");
        if let (Some(vote), Some(expected), Some(committee)) =
            (&response.consensus_v2_vote, &request.consensus_v2, &round.committee)
        {
            if vote.validator == to && vote.round == expected.proposal.round && vote.phase == expected.phase {
                committee.record_reply(vote, true).map_err(|e| e.to_string())?;
            }
        }
    }
    validate_transport_block_vote_response(
        profile,
        &response,
        topology,
        local_status,
        &to,
        &frame,
        block_height,
        view,
        request.consensus_v2.as_ref(),
    )?;
    if let Some(vote) = response.consensus_v2_vote.as_ref() {
        round
            .committee
            .as_ref()
            .ok_or("missing vote committee")?
            .verify_reply(vote)
            .map_err(|error| format!("transport consensus v2 response vote invalid: {error}"))?;
    }
    timings.response_validate_ms = monotonic_elapsed_ms(stage_start);

    if let Some(vote) = &response.vote {
        if let Some(parent) = vote_file
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!("transport block vote output directory create failed: {error}")
            })?;
        }
        let stage_start = Instant::now();
        let vote_json = serde_json::to_string_pretty(vote)
            .map_err(|error| format!("transport block vote serialization failed: {error}"))?;
        timings.vote_json_serde_ms = monotonic_elapsed_ms(stage_start);

        let stage_start = Instant::now();
        std::fs::write(&vote_file, vote_json.as_bytes())
            .map_err(|error| format!("transport block vote output write failed: {error}"))?;
        timings.vote_file_write_ms = monotonic_elapsed_ms(stage_start);
    }
    bound_transport_hello_summary(&mut response.state);
    response.vote_file = transport_text(&response.vote_file, TRANSPORT_DETAIL_BYTES).to_owned();
    if let Some(remote) = &response.timings {
        let mut budget = SummaryByteBudget(16 * 1024);
        if serde_json::to_writer(&mut budget, remote).is_err() {
            response.timings = None;
        }
    }
    timings.remote_handling = response.timings.clone();
    timings.total_ms = monotonic_elapsed_ms(total_start);
    timings.attempt_loop_ms = timings.total_ms;

    let request = TransportBatchSummary {
        from: local_status.node_id.clone(),
        to: to.clone(),
        batch_kind: batch_kind.clone(),
        message_id: frame.message_id.clone(),
        payload_hash: frame.payload_hash.clone(),
        payload_len: frame.payload_len,
        certificate_attached: false,
    };

    Ok(TransportBlockVoteRequestReport {
        schema: "postfiat-transport-block-vote-request-report-v1".to_string(),
        from: local_status.node_id.clone(),
        to,
        topology_id: topology.topology_id.clone(),
        peer_address,
        attempts: 1,
        max_attempts: 1,
        retry_backoff_ms: 0,
        retry_errors: Vec::new(),
        request,
        response,
        vote_file: if profile {
            String::new()
        } else {
            vote_file.display().to_string()
        },
        timings,
        verified: true,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn transport_block_proposal_request(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    target: &str,
    batch_kind: &str,
    batch_json: &str,
    expected_proposal: &BlockProposalFile,
    required_parent: &RequiredBlockParent,
    timeout_certificate_json: Option<&str>,
    timeout_ms: u64,
) -> Result<TransportBlockProposalResponseEnvelope, String> {
    let peer = topology
        .peer(target)
        .ok_or_else(|| format!("proposal target `{target}` is not in topology"))?;
    check_request_vote_sets(
        data_dir,
        expected_proposal.block_height,
        expected_proposal.view,
        timeout_certificate_json,
        None,
    )?;
    let transport_parent = TransportRequiredBlockParent::from(required_parent);
    let payload = transport_block_proposal_request_payload(
        expected_proposal.block_height,
        expected_proposal.view,
        batch_kind,
        batch_json,
        expected_proposal,
        &transport_parent,
        timeout_certificate_json,
    )?;
    let frame = frame_message(
        &network_domain_from_topology(topology),
        local_status.node_id.clone(),
        Some(target.to_string()),
        TRANSPORT_BLOCK_PROPOSAL_REQUEST_TOPIC,
        &payload,
    )
    .map_err(|error| format!("transport block proposal request frame failed: {error}"))?;
    let request = TransportBlockProposalRequestEnvelope {
        schema: TRANSPORT_BLOCK_PROPOSAL_REQUEST_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        auth: sign_transport_envelope_auth(data_dir, topology, &local_status.node_id, &frame)?,
        frame,
        block_height: expected_proposal.block_height,
        view: expected_proposal.view,
        batch_kind: batch_kind.to_string(),
        batch_json: batch_json.to_string(),
        expected_proposal: expected_proposal.clone(),
        required_parent: transport_parent,
        timeout_certificate_json: timeout_certificate_json.map(str::to_string),
    };
    let request_json = serde_json::to_string(&request).map_err(|error| {
        format!("transport block proposal request serialization failed: {error}")
    })?;
    let peer_address = socket_address(&peer.host, peer.p2p_port);
    let (line, _, _, _) = transport_block_vote_request_exchange(
        &peer_address,
        &request_json,
        timeout_ms,
        None,
        transport_frame_limit(data_dir),
    )?;
    let response = parse_transport_block_proposal_response(&line)?;
    validate_transport_block_proposal_response(
        &response,
        &request,
        data_dir,
        topology,
        local_status,
        target,
    )?;
    verify_signed_block_proposal(data_dir, &response.proposal)
        .map_err(|error| format!("transport proposal response signature invalid: {error}"))?;

    let genesis = NodeStore::new(data_dir)
        .read_genesis()
        .map_err(|error| format!("transport proposal response genesis failed: {error}"))?;
    let consensus_v2_active = consensus_v2_active_at(&genesis, response.proposal.block_height);
    match (consensus_v2_active, response.consensus_v2_proposal.as_ref()) {
        (false, None) => {}
        (false, Some(_)) => {
            return Err(
                "transport proposal response carried consensus v2 before activation".to_string(),
            )
        }
        (true, None) => {
            return Err(
                "transport proposal response omitted active consensus v2 proposal".to_string(),
            )
        }
        (true, Some(proposal)) => {
            verify_consensus_v2_proposal_matches_block(data_dir, &response.proposal, proposal)
                .map_err(|error| {
                    format!("transport proposal response v2 block binding failed: {error}")
                })?;
            let timeout_certificate = if response.proposal.view > 0 {
                let json = timeout_certificate_json.ok_or_else(|| {
                    "transport proposal response nonzero view omitted timeout certificate"
                        .to_string()
                })?;
                let certificate: BlockTimeoutCertificateFile =
                    serde_json::from_str(json).map_err(|error| {
                        format!("transport proposal timeout certificate parse failed: {error}")
                    })?;
                Some(certificate.consensus_v2_certificate.ok_or_else(|| {
                    "transport proposal timeout certificate omitted consensus v2 certificate"
                        .to_string()
                })?)
            } else {
                None
            };
            let (domain, validators) =
                postfiat_node::consensus_v2_context_for_height(data_dir, proposal.round.height)
                    .map_err(|error| format!("transport proposal response v2 context: {error}"))?;
            let graph = read_consensus_v2_qc_graph_for_proposal(
                data_dir,
                &domain,
                &validators,
                proposal.round.view,
                proposal.valid_qc.as_ref(),
                timeout_certificate.as_ref(),
            )
            .map_err(|error| format!("transport proposal response v2 QC graph: {error}"))?;
            postfiat_ordering_fast::verify_consensus_v2_proposal(
                &domain,
                &validators,
                proposal,
                timeout_certificate.as_ref(),
                &graph,
                postfiat_node::live_consensus_v2_timeout_qc_merge_activation_height(data_dir)
                    .map_err(|error| {
                        format!("transport proposal response v2 activation: {error}")
                    })?,
            )
            .map_err(|error| format!("transport proposal response v2 invalid: {error}"))?;
        }
    }
    Ok(response)
}

fn persistent_vote_streams_enabled() -> bool {
    match std::env::var(TRANSPORT_PERSISTENT_VOTE_STREAMS_ENV) {
        Ok(value) => {
            let value = value.trim().to_ascii_lowercase();
            !(value == "0" || value == "false" || value == "off" || value == "no")
        }
        Err(_) => true,
    }
}

/// Whether a pooled stream can no longer carry a request: the peer closed it
/// (a validator closes a connection idle for `TRANSPORT_VALIDATOR_IDLE_CLOSE_MS`)
/// or left unread bytes on it. Such a stream is dropped and a fresh one dialed
/// before any request is written, so the round sees no error.
pub(super) fn pooled_transport_stream_closed(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let mut byte = [0u8; 1];
    let closed = !matches!(
        stream.peek(&mut byte),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
    );
    stream.set_nonblocking(false).is_err() || closed
}

fn transport_vote_stream_pool() -> &'static Mutex<BTreeMap<String, TcpStream>> {
    static POOL: std::sync::OnceLock<Mutex<BTreeMap<String, TcpStream>>> =
        std::sync::OnceLock::new();
    POOL.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn transport_authenticated_health_request(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    target: &str,
    timeout_ms: u64,
) -> Result<TransportHealthResponseEnvelope, String> {
    static HEALTH_NONCE_COUNTER: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
    let peer = topology
        .peer(target)
        .ok_or_else(|| format!("transport health target `{target}` is not in topology"))?;
    let peer_address = socket_address(&peer.host, peer.p2p_port);
    let counter = HEALTH_NONCE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "transport health clock is before Unix epoch".to_string())?
        .as_nanos();
    let nonce = hash_hex(
        "postfiat.transport.health.nonce.v1",
        format!(
            "{}:{target}:{}:{counter}:{nanos}",
            local_status.node_id,
            std::process::id()
        )
        .as_bytes(),
    );
    let payload = transport_health_request_payload(&topology.topology_id, &nonce)?;
    let frame = frame_message(
        &network_domain_from_topology(topology),
        local_status.node_id.clone(),
        Some(target.to_string()),
        TRANSPORT_HEALTH_REQUEST_TOPIC,
        &payload,
    )
    .map_err(|error| format!("transport health request frame failed: {error}"))?;
    let auth = sign_transport_envelope_auth(data_dir, topology, &local_status.node_id, &frame)?;
    let request = TransportHealthRequestEnvelope {
        schema: TRANSPORT_HEALTH_REQUEST_SCHEMA.to_string(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth,
        nonce,
    };
    let request_json = serde_json::to_string(&request)
        .map_err(|error| format!("transport health request serialization failed: {error}"))?;
    let cached_stream = transport_vote_stream_pool()
        .lock()
        .map_err(|_| "transport health stream pool lock poisoned".to_string())?
        .remove(&peer_address)
        .filter(|stream| !pooled_transport_stream_closed(stream));
    let mut stream = match cached_stream {
        Some(mut stream) => {
            let cached_result = (|| {
                let (line, _, _) = transport_vote_exchange_on_stream(
                    &mut stream,
                    &request_json,
                    timeout_ms,
                    None,
                    MAX_TRANSPORT_FRAME_BYTES,
                )
                .map_err(TransportVoteExchangeError::into_message)?;
                let response: TransportHealthResponseEnvelope = serde_json::from_str(&line)
                    .map_err(|error| format!("transport health response parse failed: {error}"))?;
                validate_transport_health_response(
                    &response,
                    &request,
                    data_dir,
                    topology,
                    local_status,
                    target,
                )?;
                Ok::<_, String>(response)
            })();
            if let Ok(response) = cached_result {
                transport_vote_stream_pool()
                    .lock()
                    .map_err(|_| "transport health stream pool lock poisoned".to_string())?
                    .insert(peer_address, stream);
                return Ok(response);
            }
            connect_transport_stream(&peer_address, timeout_ms, "transport health dial")?
        }
        None => connect_transport_stream(&peer_address, timeout_ms, "transport health dial")?,
    };
    set_stream_timeout(&stream, timeout_ms)?;
    let (line, _, _) = transport_vote_exchange_on_stream(
        &mut stream,
        &request_json,
        timeout_ms,
        None,
        MAX_TRANSPORT_FRAME_BYTES,
    )
    .map_err(TransportVoteExchangeError::into_message)?;
    let response: TransportHealthResponseEnvelope = serde_json::from_str(&line)
        .map_err(|error| format!("transport health response parse failed: {error}"))?;
    validate_transport_health_response(
        &response,
        &request,
        data_dir,
        topology,
        local_status,
        target,
    )?;
    transport_vote_stream_pool()
        .lock()
        .map_err(|_| "transport health stream pool lock poisoned".to_string())?
        .insert(peer_address, stream);
    Ok(response)
}

/// Read-only evidence before an operator archives a delivery. Every remote tip is
/// bound to a fresh nonce by the validator's authenticated health response.
pub(super) fn certified_delivery_witness(
    data_dir: &Path,
    topology_file: &PathBuf,
    job_file: &Path,
) -> Result<Vec<TransportHello>, String> {
    let job = read_durable_certified_send_job(job_file)?;
    validate_durable_certified_send_payloads(job_file, &job)?;
    let topology = read_topology_file(topology_file)?;
    // Identity and tip only: the read summary, not the store.
    let local = postfiat_node::read_status(NodeOptions {
        data_dir: data_dir.to_owned(),
    })
    .map_err(|e| e.to_string())?;
    validate_durable_certified_send_current_deployment(&job, &topology, &local)?;
    let mut witnesses = Vec::new();
    for peer in &topology.peers {
        let state = if peer.node_id == local.node_id {
            transport_hello(&topology, &local)
        } else {
            transport_authenticated_health_request(
                data_dir,
                &topology,
                &local,
                &peer.node_id,
                job.timeout_ms,
            )?
            .state
        };
        if state.block_height != job.block_height
            || state.block_tip_hash != job.block_hash
            || state.state_root != job.expected_state_root
        {
            return Err(format!(
                "peer {} does not witness the job's finalized height/hash/root",
                peer.node_id
            ));
        }
        witnesses.push(state);
    }
    Ok(witnesses)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn transport_authenticated_peer_health(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    timeout_ms: u64,
) -> Result<(usize, usize), String> {
    // Health checks the peers of the next block: the committed tip plus one.
    let targets = active_transport_targets(
        data_dir,
        topology,
        local_status,
        local_status.block_height.saturating_add(1),
        "transport health",
    )?;
    let required = targets.len();
    let outcomes = std::thread::scope(|scope| {
        targets
            .iter()
            .map(|target| {
                scope.spawn(move || {
                    transport_authenticated_health_request(
                        data_dir,
                        topology,
                        local_status,
                        target,
                        timeout_ms,
                    )
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .map_err(|_| "transport health worker panicked".to_string())?
            })
            .collect::<Vec<_>>()
    });
    let authenticated = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
    if authenticated != required {
        let failures = outcomes
            .into_iter()
            .filter_map(Result::err)
            .collect::<Vec<_>>();
        return Err(format!(
            "authenticated transport health reached {authenticated}/{required} remote validators: {}",
            failures.join("; ")
        ));
    }
    Ok((authenticated, required))
}

/// Like `transport_authenticated_peer_health`, but ready once enough peers
/// answer for a quorum with this node (decision 1, 30 November 2026): one
/// validator down must not stop a node from proposing.
pub(super) fn transport_authenticated_peer_health_quorum(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    timeout_ms: u64,
) -> Result<(usize, usize), String> {
    let targets = active_transport_targets(
        data_dir,
        topology,
        local_status,
        local_status.block_height.saturating_add(1),
        "transport health",
    )?;
    let required = targets.len();
    let outcomes = std::thread::scope(|scope| {
        targets
            .iter()
            .map(|target| {
                scope.spawn(move || {
                    transport_authenticated_health_request(
                        data_dir,
                        topology,
                        local_status,
                        target,
                        timeout_ms,
                    )
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .map_err(|_| "transport health worker panicked".to_string())?
            })
            .collect::<Vec<_>>()
    });
    let authenticated = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
    let quorum = bft_quorum_threshold(required + 1)
        .map_err(|error| format!("transport health quorum failed: {error}"))?;
    if authenticated + 1 < quorum {
        let failures = outcomes
            .into_iter()
            .filter_map(Result::err)
            .collect::<Vec<_>>();
        return Err(format!(
            "authenticated transport health reached {authenticated}/{required} remote validators, below a quorum of {quorum} with this node: {}",
            failures.join("; ")
        ));
    }
    Ok((authenticated, required))
}

/// The pool is process-wide and test fleets run in parallel in one test
/// binary, so a test closes only the streams to its own topology's peers.
#[cfg(test)]
pub(super) fn clear_transport_vote_stream_pool_for_test(
    topology_file: &Path,
) -> Result<(), String> {
    let topology = read_topology_file(&topology_file.to_path_buf())?;
    let peers = topology
        .peers
        .iter()
        .map(|peer| socket_address(&peer.host, peer.p2p_port))
        .collect::<BTreeSet<_>>();
    transport_vote_stream_pool()
        .lock()
        .map_err(|_| "transport vote stream pool lock poisoned".to_string())?
        .retain(|address, _| !peers.contains(address));
    Ok(())
}

enum TransportVoteExchangeError {
    /// The pooled stream was stale or closed by the peer before returning a
    /// response, so falling back to a fresh connection is safe.
    StaleStream(String),
    /// The exchange failed due to a read/write timeout, elapsed deadline, or
    /// other non-stale error; do not silently resend on a second connection.
    Failed(String),
}

impl TransportVoteExchangeError {
    fn into_message(self) -> String {
        match self {
            Self::StaleStream(message) | Self::Failed(message) => message,
        }
    }
}

/// Socket timeout for the next operation of a vote request: `timeout_ms`,
/// cut to what is left of `deadline`. Errors once the deadline has passed.
fn vote_request_step_timeout_ms(timeout_ms: u64, deadline: Option<Instant>) -> Result<u64, String> {
    let Some(deadline) = deadline else {
        return Ok(timeout_ms);
    };
    let remaining_ms = deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(u128::from(u64::MAX)) as u64;
    if remaining_ms == 0 {
        return Err("transport block vote request deadline elapsed".to_string());
    }
    Ok(timeout_ms.min(remaining_ms))
}

fn transport_vote_exchange_on_stream(
    stream: &mut TcpStream,
    envelope_json: &str,
    timeout_ms: u64,
    deadline: Option<Instant>,
    limit: u64,
) -> Result<(String, f64, f64), TransportVoteExchangeError> {
    transport_exchange_with_read_timeout(
        stream,
        envelope_json,
        timeout_ms,
        timeout_ms,
        deadline,
        limit,
    )
}
fn transport_exchange_with_read_timeout(
    stream: &mut TcpStream,
    envelope_json: &str,
    timeout_ms: u64,
    response_timeout_ms: u64,
    deadline: Option<Instant>,
    limit: u64,
) -> Result<(String, f64, f64), TransportVoteExchangeError> {
    let write_timeout_ms = vote_request_step_timeout_ms(timeout_ms, deadline)
        .map_err(TransportVoteExchangeError::Failed)?;
    set_stream_timeout(stream, write_timeout_ms).map_err(|error| {
        if write_timeout_ms == 0 {
            TransportVoteExchangeError::Failed(error)
        } else {
            TransportVoteExchangeError::StaleStream(error)
        }
    })?;
    let write_start = Instant::now();
    let mut writer =
        standalone_transport_writer(stream).map_err(TransportVoteExchangeError::Failed)?;
    write_transport_frame_io(&mut writer, envelope_json, limit).map_err(|error| {
        let message = format!("transport block vote request write failed: {error}");
        if matches!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::NotConnected
                | std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::WriteZero
        ) {
            TransportVoteExchangeError::StaleStream(message)
        } else {
            TransportVoteExchangeError::Failed(message)
        }
    })?;
    let transport_write_ms = monotonic_elapsed_ms(write_start);
    let read_timeout_ms = vote_request_step_timeout_ms(response_timeout_ms, deadline)
        .map_err(TransportVoteExchangeError::Failed)?;
    set_stream_timeout(stream, read_timeout_ms).map_err(TransportVoteExchangeError::Failed)?;
    let read_start = Instant::now();
    let line = read_transport_line_with_limit(
        stream,
        "transport block vote response read",
        deadline,
        None,
        limit,
    )
    .map_err(|error| match error {
        TransportLineReadError::PeerClosed(message) => {
            TransportVoteExchangeError::StaleStream(message)
        }
        TransportLineReadError::Other(message) => TransportVoteExchangeError::Failed(message),
    })?;
    let transport_read_ms = monotonic_elapsed_ms(read_start);
    Ok((line, transport_write_ms, transport_read_ms))
}

/// Where `transport-validator-serve` writes its events, by data directory, so
/// the dialing side of the same node logs its session set-ups there too.
#[cfg(feature = "new-devnet-accounts")]
type SessionEventSinks = BTreeMap<PathBuf, Arc<Mutex<Option<std::fs::File>>>>;
#[cfg(feature = "new-devnet-accounts")]
fn validator_session_event_sinks() -> &'static Mutex<SessionEventSinks> {
    static SINKS: OnceLock<Mutex<SessionEventSinks>> = OnceLock::new();
    SINKS.get_or_init(Mutex::default)
}

/// One line per validator session set-up, on both sides, to count set-ups.
/// The line marks the handshake (hello and reply), not the first request.
#[cfg(feature = "new-devnet-accounts")]
fn write_validator_session_event(
    file: &mut std::fs::File,
    node_id: &str,
    peer: &str,
    initiator: bool,
) -> Result<(), String> {
    let unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    write_event_log_line(
        file,
        &serde_json::json!({
            "schema": "postfiat-validator-session-established-v1",
            "node_id": node_id,
            "peer": peer,
            "role": if initiator { "initiator" } else { "responder" },
            "unix_ms": unix_ms,
        }),
    )
}

/// Turns on TCP keepalive for a connection that now carries a validator
/// session, so a peer host that vanished is detected long before the session
/// idle limit (see `TRANSPORT_VALIDATOR_SESSION_KEEPALIVE_IDLE_MS`).
#[cfg(feature = "new-devnet-accounts")]
fn set_validator_session_keepalive(stream: &TcpStream) -> Result<(), String> {
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(Duration::from_millis(
            TRANSPORT_VALIDATOR_SESSION_KEEPALIVE_IDLE_MS,
        ))
        .with_interval(Duration::from_millis(
            TRANSPORT_VALIDATOR_SESSION_KEEPALIVE_INTERVAL_MS,
        ));
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let keepalive = keepalive.with_retries(TRANSPORT_VALIDATOR_SESSION_KEEPALIVE_RETRIES);
    socket2::SockRef::from(stream)
        .set_tcp_keepalive(&keepalive)
        .map_err(|error| format!("validator session keepalive failed: {error}"))
}

#[cfg(feature = "new-devnet-accounts")]
type ValidatorSessionPool = std::collections::HashMap<
    (PathBuf, String, String, String, String, SessionPurpose),
    ProfileSessionLink,
>;

/// What a pooled session carries. The attendance relay has its own session
/// per peer, so it never takes the round's session out of the pool while a
/// vote request needs it, and a peer that closes on a relay closes only the
/// relay's session.
#[cfg(feature = "new-devnet-accounts")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SessionPurpose {
    Round,
    Relay,
    /// Payment copies (`POSTFIAT_VALIDATOR_TX_SHARE=session`): a copy asks
    /// only for the session kept under this purpose, so it does not take
    /// the round's session out of the pool.
    Share,
}

#[cfg(feature = "new-devnet-accounts")]
struct ProfileSessionLink {
    stream: TcpStream,
    channel: transport_session::Session,
    opened: Instant,
    /// Requests sent on the session; the listener counts the hello as one.
    requests: u64,
}

#[cfg(feature = "new-devnet-accounts")]
fn validator_session_pool() -> &'static Mutex<ValidatorSessionPool> {
    static POOL: OnceLock<Mutex<ValidatorSessionPool>> = OnceLock::new();
    POOL.get_or_init(Mutex::default)
}

#[cfg(feature = "new-devnet-accounts")]
#[allow(clippy::too_many_arguments)]
fn profile_transport_exchange(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    peer: &str,
    address: &str,
    request: &str,
    timeout: u64,
    deadline: Option<Instant>,
    limit: u64,
    read_timeout: u64,
) -> Result<(String, f64, f64, f64), String> {
    profile_transport_exchange_aged(
        dir,
        topology,
        local,
        peer,
        address,
        request,
        (timeout, read_timeout),
        deadline,
        limit,
        Duration::from_millis(TRANSPORT_VALIDATOR_SESSION_MAX_AGE_MS),
    )
}

/// Sends one request on the pooled session to `peer`, opening one when none
/// is usable. A kept session that the peer closed or reset before answering
/// (an idle close, a restart) is replaced and the request sent once more on
/// the fresh session; any other failure is returned without a resend.
#[cfg(feature = "new-devnet-accounts")]
#[allow(clippy::too_many_arguments)]
fn profile_transport_exchange_aged(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    peer: &str,
    address: &str,
    request: &str,
    timeouts: (u64, u64),
    deadline: Option<Instant>,
    limit: u64,
    max_age: Duration,
) -> Result<(String, f64, f64, f64), String> {
    profile_session_exchange(
        SessionPurpose::Round,
        dir,
        topology,
        (local, peer, address),
        request,
        timeouts,
        deadline,
        limit,
        max_age,
    )
}

/// Sessions kept open for payment copies, across all peers of this process.
/// One over the limit is closed after its exchange and opened again for the
/// next copy; it never takes a place from a round or relay session.
#[cfg(feature = "new-devnet-accounts")]
pub(super) const SHARE_SESSION_POOL_LIMIT: usize = 64;

/// Whether a session is kept after its exchange. `copies` of the `kept`
/// sessions are for payment copies. Rounds and relays have 128 places, as
/// before; copies have `SHARE_SESSION_POOL_LIMIT` of their own.
#[cfg(feature = "new-devnet-accounts")]
pub(super) fn session_pool_has_room(for_copies: bool, copies: usize, kept: usize) -> bool {
    if for_copies {
        copies < SHARE_SESSION_POOL_LIMIT
    } else {
        kept.saturating_sub(copies) < 128
    }
}

/// Why a session exchange failed, for a caller that acts on the cause.
#[cfg(feature = "new-devnet-accounts")]
pub(super) enum SessionExchangeError {
    /// No connection to the peer could be opened.
    Unreachable(String),
    /// The peer accepted the connection and then closed it without an
    /// answer, at set-up or after the request, or answered the hello with a
    /// refusal that is not a session reply.
    NotTaken(String),
    /// Anything else: a timeout, a local error, an answer that does not open.
    Failed(String),
}

#[cfg(feature = "new-devnet-accounts")]
impl SessionExchangeError {
    pub(super) fn into_message(self) -> String {
        match self {
            Self::Unreachable(message) | Self::NotTaken(message) | Self::Failed(message) => message,
        }
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[allow(clippy::too_many_arguments)]
fn profile_session_exchange(
    purpose: SessionPurpose,
    dir: &Path,
    topology: &NetworkTopology,
    peers: (&str, &str, &str),
    request: &str,
    timeouts: (u64, u64),
    deadline: Option<Instant>,
    limit: u64,
    max_age: Duration,
) -> Result<(String, f64, f64, f64), String> {
    profile_session_exchange_classified(
        purpose, dir, topology, peers, request, timeouts, deadline, limit, max_age,
    )
    .map_err(SessionExchangeError::into_message)
}

#[cfg(feature = "new-devnet-accounts")]
#[allow(clippy::too_many_arguments)]
fn profile_session_exchange_classified(
    purpose: SessionPurpose,
    dir: &Path,
    topology: &NetworkTopology,
    (local, peer, address): (&str, &str, &str),
    request: &str,
    (timeout, read_timeout): (u64, u64),
    deadline: Option<Instant>,
    limit: u64,
    max_age: Duration,
) -> Result<(String, f64, f64, f64), SessionExchangeError> {
    use SessionExchangeError::{Failed, NotTaken, Unreachable};
    let pool = validator_session_pool();
    let id = (
        dir.to_path_buf(),
        topology.topology_id.clone(),
        local.to_owned(),
        peer.to_owned(),
        address.to_owned(),
        purpose,
    );
    // Taken out under the lock and checked after it is released: the close
    // check is a socket call and must not hold up other dialers.
    let removed = pool
        .lock()
        .map_err(|_| Failed("validator session pool is poisoned".into()))?
        .remove(&id);
    let cached = removed.filter(|link| {
        link.opened.elapsed() < max_age
            && link.requests < TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION
            && !pooled_transport_stream_closed(&link.stream)
    });
    let start = Instant::now();
    let establish = || -> Result<ProfileSessionLink, SessionExchangeError> {
        let mut stream = connect_transport_stream(
            address,
            vote_request_step_timeout_ms(timeout, deadline).map_err(Failed)?,
            "validator session dial",
        )
        .map_err(Unreachable)?;
        let mode = transport_session::HelloMode::from_env().map_err(Failed)?;
        // Whether the peer closed on the hello, or answered it with a
        // refusal line in place of a session reply.
        let not_taken = std::cell::Cell::new(false);
        let channel = transport_session::initiate(dir, topology, local, peer, mode, |hello| {
            match transport_vote_exchange_on_stream(
                &mut stream,
                hello,
                timeout,
                deadline,
                96 * 1024,
            ) {
                Ok(answer) => {
                    not_taken.set(transport_refusal_reason(&answer.0).is_some());
                    Ok(answer.0)
                }
                Err(error) => {
                    not_taken.set(matches!(error, TransportVoteExchangeError::StaleStream(_)));
                    Err(error.into_message())
                }
            }
        })
        .map_err(|error| {
            if not_taken.get() {
                NotTaken(error)
            } else {
                Failed(error)
            }
        })?;
        set_validator_session_keepalive(&stream).map_err(Failed)?;
        // The event only counts set-ups: a log that cannot be written must not
        // fail a request whose handshake succeeded.
        let sink = validator_session_event_sinks()
            .lock()
            .ok()
            .and_then(|sinks| sinks.get(dir).cloned());
        if let Some(sink) = sink {
            let written = match sink.lock() {
                Ok(mut file) => file.as_mut().map_or(Ok(()), |file| {
                    write_validator_session_event(file, local, peer, true)
                }),
                Err(_) => Err("transport validator service event log lock poisoned".into()),
            };
            if let Err(error) = written {
                eprintln!("WARN validator session event to {peer} not written: {error}");
            }
        }
        Ok(ProfileSessionLink {
            stream,
            channel,
            opened: Instant::now(),
            requests: 1,
        })
    };
    let send = |link: &mut ProfileSessionLink| {
        let failed = TransportVoteExchangeError::Failed;
        // A changed link or vote key fails before anything is sent, so it
        // takes the same single resend on a fresh session as a closed stream.
        link.channel
            .check_peer(dir, topology)
            .map_err(TransportVoteExchangeError::StaleStream)?;
        let sealed = link
            .channel
            .seal(request.as_bytes(), limit)
            .map_err(failed)?;
        link.requests += 1;
        let (reply, write_ms, read_ms) = transport_exchange_with_read_timeout(
            &mut link.stream,
            &sealed,
            timeout,
            read_timeout,
            deadline,
            transport_session::wire_limit(limit),
        )?;
        let result = link.channel.open(&reply, limit).map_err(failed)?;
        Ok::<_, TransportVoteExchangeError>((result, write_ms, read_ms))
    };
    let (link, sent) = match cached {
        // The resend relies on every request sent here being safe to receive
        // twice: a vote request meets the vote lock and gets the same vote
        // back, a batch already applied gets an ack, a payment copy already
        // waiting is counted as known by admission. Check a new session
        // request kind for that before it inherits this resend.
        Some(mut link) => match send(&mut link) {
            Err(TransportVoteExchangeError::StaleStream(_)) => {
                let mut fresh = establish()?;
                let sent = send(&mut fresh);
                (fresh, sent)
            }
            sent => (link, sent),
        },
        None => {
            let mut fresh = establish()?;
            let sent = send(&mut fresh);
            (fresh, sent)
        }
    };
    let (result, write_ms, read_ms) = sent.map_err(|error| match error {
        TransportVoteExchangeError::StaleStream(message) => NotTaken(message),
        TransportVoteExchangeError::Failed(message) => Failed(message),
    })?;
    // Dial, set-up and sealing: what the round spends before write and read.
    let connect_ms = (monotonic_elapsed_ms(start) - write_ms - read_ms).max(0.0);
    let mut guard = pool
        .lock()
        .map_err(|_| Failed("validator session pool is poisoned".into()))?;
    // Sessions for payment copies are kept apart from the 128 the pool keeps
    // for rounds and relays: they neither use that room nor are limited by it.
    let copies = guard
        .keys()
        .filter(|kept| kept.5 == SessionPurpose::Share)
        .count();
    if session_pool_has_room(purpose == SessionPurpose::Share, copies, guard.len()) {
        guard.insert(id, link);
    }
    Ok((result, connect_ms, write_ms, read_ms))
}

fn transport_block_vote_request_exchange(
    peer_address: &str,
    envelope_json: &str,
    timeout_ms: u64,
    deadline: Option<Instant>,
    limit: u64,
) -> Result<(String, f64, f64, f64), String> {
    let pool_enabled = persistent_vote_streams_enabled();
    if pool_enabled {
        let cached_stream = {
            transport_vote_stream_pool()
                .lock()
                .map_err(|_| "transport vote stream pool lock poisoned".to_string())?
                .remove(peer_address)
        }
        .filter(|stream| !pooled_transport_stream_closed(stream));
        if let Some(mut stream) = cached_stream {
            match transport_vote_exchange_on_stream(
                &mut stream,
                envelope_json,
                timeout_ms,
                deadline,
                limit,
            ) {
                Ok((line, transport_write_ms, transport_read_ms)) => {
                    transport_vote_stream_pool()
                        .lock()
                        .map_err(|_| "transport vote stream pool lock poisoned".to_string())?
                        .insert(peer_address.to_string(), stream);
                    return Ok((line, 0.0, transport_write_ms, transport_read_ms));
                }
                Err(TransportVoteExchangeError::StaleStream(_)) => {
                    // Stale pooled streams are expected during rolling deploys and
                    // idle timeout closes. Drop the stream and use the one-shot path.
                }
                Err(TransportVoteExchangeError::Failed(error)) => {
                    // Post-write read timeouts, elapsed deadlines, and protocol errors
                    // must not silently redial and resend a non-idempotent vote request.
                    // The stream was already removed from the pool and is dropped here.
                    return Err(error);
                }
            }
        }
    }

    let connect_start = Instant::now();
    let mut stream = connect_transport_stream(
        peer_address,
        vote_request_step_timeout_ms(timeout_ms, deadline)?,
        "transport block vote dial",
    )?;
    let transport_connect_ms = monotonic_elapsed_ms(connect_start);
    let (line, transport_write_ms, transport_read_ms) =
        transport_vote_exchange_on_stream(&mut stream, envelope_json, timeout_ms, deadline, limit)
            .map_err(TransportVoteExchangeError::into_message)?;
    if pool_enabled {
        transport_vote_stream_pool()
            .lock()
            .map_err(|_| "transport vote stream pool lock poisoned".to_string())?
            .insert(peer_address.to_string(), stream);
    }
    Ok((
        line,
        transport_connect_ms,
        transport_write_ms,
        transport_read_ms,
    ))
}

#[allow(clippy::too_many_arguments)]
fn transport_block_vote_request_with_retries(
    request: &Arc<VoteRequest>,
    to: String,
    vote_file: &Path,
    timeout_ms: u64,
    send_retries: usize,
    retry_backoff_ms: u64,
    phase: Option<&PeerVotePhase>,
) -> Result<TransportBlockVoteRequestReport, String> {
    let Some(mut active) = phase.filter(|_| request.proposer_collects()).cloned() else {
        return vote_attempts(request, to, vote_file, timeout_ms, send_retries, retry_backoff_ms, phase);
    };
    #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
    vote_probe::note(&request.round.data_dir, request.block_height, "second-lane");
    // Keep the ordinary retry budget on one lane. The extra connection may
    // finish first, but a refusal there cannot cancel the original request.
    let (tx, rx) = mpsc::channel();
    let (original, target, path) = (request.clone(), to.clone(), vote_file.to_owned());
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    active.answered = Some(done.clone());
    let first = tx.clone();
    let deadline = active.deadline;
    transport_client_thread().spawn(move || {
        let _ = first.send(vote_attempts(&original, target, &path, timeout_ms, send_retries, retry_backoff_ms, Some(&active)));
    }).map_err(|e| e.to_string())?;
    if let Ok(reply) = rx.recv_timeout(Duration::from_secs(5).min(deadline.saturating_duration_since(Instant::now()))) {
        return reply;
    }
    if !request.closed() && !phase.unwrap().finished() && Instant::now() < deadline {
        let (extra, path) = (request.clone(), vote_file.to_owned());
        let _ = transport_client_thread().spawn(move || {
            let _ = tx.send(send_vote_request(&extra, to, &path, timeout_ms, Some(deadline), true, Instant::now(), empty_vote_timings()));
        });
    } else {
        drop(tx);
    }
    let mut last = Err("vote phase deadline elapsed".into());
    while let Ok(reply) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        last = reply;
        if last.is_ok() {
            done.store(true, std::sync::atomic::Ordering::Release);
            break;
        }
    }
    last
}

#[allow(clippy::too_many_arguments)]
fn vote_attempts(
    request: &VoteRequest,
    to: String,
    vote_file: &Path,
    timeout_ms: u64,
    send_retries: usize,
    retry_backoff_ms: u64,
    phase: Option<&PeerVotePhase>,
) -> Result<TransportBlockVoteRequestReport, String> {
    if let Some(ref v2) = request.consensus_v2 {
        let barrier_id = match v2.phase {
            postfiat_types::ConsensusV2Phase::Prepare => "prepare_request",
            postfiat_types::ConsensusV2Phase::Precommit => "precommit_request",
        };
        if postfiat_node::crash_vote_barrier(
            barrier_id,
            v2.proposal.round.height,
            v2.proposal.round.view,
            Some(&to),
        ) == postfiat_node::CrashBarrierOutcome::Drop
        {
            return Err(format!(
                "transport block vote request to `{to}` dropped by {barrier_id} crash barrier"
            ));
        }
    }
    if send_retries > MAX_TRANSPORT_SEND_RETRIES {
        return Err(format!(
            "--send-retries must be <= {MAX_TRANSPORT_SEND_RETRIES}"
        ));
    }
    let max_attempts = send_retries
        .checked_add(1)
        .ok_or_else(|| "transport block vote request attempt count overflow".to_string())?;
    let mut retry_errors = Vec::with_capacity(send_retries);
    let retry_loop_start = Instant::now();
    let mut retry_sleep_ms_total = 0.0;
    // Attempts that used the retry budget; an early-quorum phase retries a
    // refusal until its deadline without using it.
    let mut budgeted_attempts = 0usize;
    let mut reconnect_failures = 0usize;
    let mut attempt = 0usize;
    loop {
        attempt += 1;
        if let Some(phase) = phase {
            if request.closed() || phase.finished() {
                return Err(format!(
                    "{PEER_VOTE_PHASE_FINISHED}; vote request to `{to}` stopped after {} attempts",
                    attempt - 1
                ));
            }
            if phase.remaining().is_zero() {
                retry_errors.push(format!("attempt {attempt}: vote phase deadline elapsed"));
                return Err(format!(
                    "transport block vote request to `{to}` reached the vote phase deadline after {} attempts: {}",
                    attempt - 1,
                    retry_errors.join("; ")
                ));
            }
        }
        #[cfg(all(test, debug_assertions, target_os="linux", feature="new-devnet-accounts"))]
        if request.round.data_dir.join("twins").exists() && to == format!("validator-{}", (request.block_height+1)%6) {
            return vote_probe::concurrent(request,&to,vote_file,timeout_ms);
        }
        match send_vote_request(
            request,
            to.clone(),
            vote_file,
            timeout_ms,
            phase.map(|phase| phase.deadline),
            false,
            Instant::now(),
            empty_vote_timings(),
        ) {
            Ok(mut report) => {
                report.attempts = attempt as u64;
                report.max_attempts = max_attempts as u64;
                report.retry_backoff_ms = retry_backoff_ms;
                report.retry_errors = retry_errors;
                report.timings.retry_sleep_ms = retry_sleep_ms_total;
                report.timings.attempt_loop_ms = monotonic_elapsed_ms(retry_loop_start);
                return Ok(report);
            }
            Err(error) => {
                // A refusal is often "not yet": the peer has not applied the
                // parent block (certified delivery is deferred) or its prepare
                // vote is still being made. An early-quorum phase asks again
                // until its deadline, outside the retry budget, unless the
                // refusal is permanent; an all-votes round, which has no
                // phase deadline, takes a refusal as final.
                if request.closed() { return Err(error); }
                let retry = vote_attempt_retry(&error, phase.is_some());
                let final_refusal = retry.final_refusal;
                if retry.budgeted {
                    budgeted_attempts += 1;
                }
                let entry = format!(
                    "attempt {attempt}: {}",
                    transport_text(&error, TRANSPORT_DETAIL_BYTES)
                );
                if retry_errors.len() < max_attempts {
                    retry_errors.push(entry);
                } else if let Some(last) = retry_errors.last_mut() {
                    *last = entry;
                }
                if final_refusal || budgeted_attempts == max_attempts {
                    return Err(format!(
                        "transport block vote request to `{to}` failed after {attempt} attempts{}: {}",
                        if final_refusal { " (refused, not retried)" } else { "" },
                        retry_errors.join("; ")
                    ));
                }
                // A transient vote reply proves the peer is reachable. Poll at
                // the phase cadence even after earlier connection failures.
                // Dead peers and full connection pools still back off exponentially.
                let base = retry_backoff_ms.max(retry.min_backoff_ms);
                let delay_ms = if error.starts_with(TRANSPORT_BLOCK_VOTE_REFUSAL_PREFIX) {
                    reconnect_failures = 0;
                    base
                } else {
                    reconnect_failures += 1;
                    peer_retry_ms(base, reconnect_failures)
                };
                let backoff = Duration::from_millis(delay_ms)
                    .min(phase.map_or(Duration::MAX, PeerVotePhase::remaining));
                if !backoff.is_zero() {
                    let sleep_start = Instant::now();
                    std::thread::sleep(backoff);
                    retry_sleep_ms_total += monotonic_elapsed_ms(sleep_start);
                }
            }
        }
    }
}

/// What the retry loop of one vote request does after a failed attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VoteAttemptRetry {
    /// The answer is final for this request: no further attempt.
    final_refusal: bool,
    /// The attempt uses the retry budget (`--send-retries`).
    budgeted: bool,
    /// Lowest pause before the next attempt.
    min_backoff_ms: u64,
}

fn vote_attempt_retry(error: &str, in_phase: bool) -> VoteAttemptRetry {
    // The peer's service did not take the connection: never an answer to
    // the vote. An early-quorum phase asks again until its deadline; an
    // all-votes round counts it as a failed attempt, as a connect error.
    if error.starts_with(TRANSPORT_CONNECTION_REFUSAL_PREFIX) {
        return VoteAttemptRetry {
            final_refusal: false,
            budgeted: !in_phase,
            min_backoff_ms: MIN_CONNECTION_REFUSAL_RETRY_BACKOFF_MS,
        };
    }
    let refusal = error.starts_with(TRANSPORT_BLOCK_VOTE_REFUSAL_PREFIX);
    let final_refusal = refusal
        && (!in_phase
            || PERMANENT_VOTE_REFUSALS
                .iter()
                .any(|permanent| error.contains(permanent)));
    let retry_until_deadline = refusal && !final_refusal;
    VoteAttemptRetry {
        final_refusal,
        budgeted: !retry_until_deadline,
        min_backoff_ms: if retry_until_deadline {
            MIN_REFUSAL_RETRY_BACKOFF_MS
        } else {
            0
        },
    }
}

/// Refusals that cannot clear for this proposal; every other refusal (most
/// often a peer that has not applied the parent block yet) is retried until
/// the phase deadline.
const PERMANENT_VOTE_REFUSALS: &[&str] = &["conflicting block proposal vote already recorded"];

/// Lowest pause between refusals retried until the phase deadline, so a
/// zero `--retry-backoff-ms` does not turn them into a busy loop.
const MIN_REFUSAL_RETRY_BACKOFF_MS: u64 = 50;

/// Lowest pause after a `connection` rejection, so a peer at its
/// open-connection cap is not dialed again at once and each new attempt does
/// not sign its request again within milliseconds.
const MIN_CONNECTION_REFUSAL_RETRY_BACKOFF_MS: u64 = 1_000;

/// Default overall deadline of one vote phase (prepare or precommit) in an
/// early-quorum round (`rpc-serve --finality-vote-phase-deadline-ms`), which is also the total time any one vote request in
/// that phase may take: connect, write, read, the pooled-stream fallback and
/// every retry. Rounds since release 5 finish in about 6 s end to end, and the
/// slowest prepare measured (validator-2, 18 November) took about 14.3 s end
/// to end; 20 s keeps that inside the deadline with margin. A phase without
/// quorum at the deadline ends the round as a missing quorum always has: no
/// certificate, a round error, and the caller releases the mempool lock. The
/// lock is then held at most the deadline per phase instead of (retries + 1) x
/// the transport timeout (17 x 30 s with the deployed units). All-votes
/// rounds keep their configured `--timeout-ms` and no phase deadline.
pub(super) const PEER_VOTE_PHASE_DEADLINE_MS: u64 = 20_000;

/// Error prefix of a request stopped because its phase no longer needs it.
const PEER_VOTE_PHASE_FINISHED: &str = "vote phase finished";

/// Shared bound of the vote requests of one early-quorum phase.
#[derive(Clone)]
pub(super) struct PeerVotePhase {
    answered: Option<Arc<std::sync::atomic::AtomicBool>>,
    deadline: Instant,
    finished: Arc<std::sync::atomic::AtomicBool>,
}

impl PeerVotePhase {
    fn start(deadline_ms: u64) -> Self {
        Self {
            answered: None,
            deadline: Instant::now() + Duration::from_millis(deadline_ms),
            finished: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Stops retries of requests still outstanding; an attempt in flight ends
    /// at its socket timeout, which the phase deadline bounds.
    fn finish(&self) {
        self.finished
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn finished(&self) -> bool {
        self.answered.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire)) || self.finished.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// The checks `certify_consensus_v2_votes` applies to one vote, so the early
/// stop counts only votes the QC will accept.
fn consensus_v2_vote_counts_toward_quorum(
    committee: &postfiat_node::ConsensusV2VoteRound,
    proposal: &postfiat_types::ConsensusV2Proposal,
    phase: postfiat_types::ConsensusV2Phase,
    target: &str,
    vote: &postfiat_types::ConsensusV2Vote,
    counted: &BTreeSet<String>,
) -> Result<(), String> {
    committee
        .verify_reply(vote)
        .map_err(|error| format!("vote from `{target}` is invalid: {error}"))?;
    if vote.validator != target
        || vote.round != proposal.round
        || vote.phase != phase
        || vote.block.as_ref() != Some(&proposal.block)
    {
        return Err(format!(
            "vote from `{target}` does not match the round target"
        ));
    }
    if counted.contains(&vote.validator) {
        return Err(format!("duplicate vote from `{}`", vote.validator));
    }
    Ok(())
}

/// Prepare requests still outstanding when an early-quorum prepare phase
/// reached quorum, with the receiver their replies arrive on.
struct LatePrepareOutcomes {
    outcomes: mpsc::Receiver<TransportPeerVoteRequestOutcome>,
    targets: Vec<String>,
    /// Every late reply is passed on here, for the round's vote record.
    relay: mpsc::Sender<TransportPeerVoteRequestOutcome>,
}

/// Whether an early-quorum prepare reply is a vote the legacy certificate and
/// the prepare QC will accept: the target's own vote and, when consensus v2 is
/// active, a valid v2 prepare vote for this proposal.
fn prepare_reply_counts_toward_quorum(
    target: &str,
    request: &TransportBlockVoteRequestReport,
    consensus_v2: Option<(
        &postfiat_types::ConsensusV2Proposal,
        &postfiat_node::ConsensusV2VoteRound,
    )>,
    counted: &BTreeSet<String>,
) -> Result<(), String> {
    if request.response.voter() != Some(target) {
        return Err(format!(
            "remote vote validator `{}` did not match expected `{target}`",
            request.response.voter().unwrap_or("missing")
        ));
    }
    let Some((proposal, committee)) = consensus_v2 else {
        return Ok(());
    };
    let vote =
        request.response.consensus_v2_vote.as_ref().ok_or_else(|| {
            format!("remote validator `{target}` omitted consensus v2 prepare vote")
        })?;
    consensus_v2_vote_counts_toward_quorum(
        committee,
        proposal,
        postfiat_types::ConsensusV2Phase::Prepare,
        target,
        vote,
        counted,
    )
}

/// Error prefix of a vote reply that arrived but that the certificates would
/// not accept (for example a bad consensus v2 signature).
pub(super) const REJECTED_VOTE_REPLY_PREFIX: &str = "vote reply rejected";

/// Turns a late prepare reply the prepare QC would not accept into a failed
/// outcome, as the prepare phase does for a reply that arrives in time.
fn reject_late_prepare_reply(
    outcome: &mut TransportPeerVoteRequestOutcome,
    proposal: &postfiat_types::ConsensusV2Proposal,
    context: &postfiat_node::ConsensusV2VoteRound,
) {
    let Ok(request) = &outcome.result else {
        return;
    };
    if let Err(error) = prepare_reply_counts_toward_quorum(
        &outcome.target,
        request,
        Some((proposal, context)),
        &BTreeSet::new(),
    ) {
        outcome.result = Err(format!("{REJECTED_VOTE_REPLY_PREFIX}: {error}"));
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_consensus_v2_precommit_votes(
    options: &TransportPeerCertifiedBatchRoundOptions,
    vote_round: Arc<VoteRound>,
    proposal: &BlockProposalFile,
    consensus_v2_proposal: &postfiat_types::ConsensusV2Proposal,
    timeout_certificate: Option<&postfiat_types::ConsensusV2TimeoutCertificate>,
    prepare_qc: &postfiat_types::ConsensusV2QuorumCertificate,
    proposal_file: &Path,
    vote_dir: &Path,
    prepared_targets: &[String],
    late_prepares: Option<LatePrepareOutcomes>,
    local_status: &StatusReport,
    mut receipt_path_marks: Option<&mut receipt_path_timers::RoundMarks>,
) -> Result<Vec<postfiat_types::ConsensusV2Vote>, String> {
    type PrecommitReply = (String, Result<TransportBlockVoteRequestReport, String>);
    type PrecommitRequest = Box<dyn FnOnce() -> PrecommitReply + Send>;
    fn spawn_precommit_request(
        target: &str,
        request: PrecommitRequest,
        sender: mpsc::Sender<PrecommitReply>,
    ) {
        // No thread: the peer is not asked, and a failed reply takes it out of
        // the answers still possible.
        let failed = sender.clone();
        if let Err(error) = transport_client_thread().spawn(move || {
            let _ = sender.send(request());
        }) {
            eprintln!("WARN precommit vote request to `{target}` not sent: no thread: {error}");
            let _ = failed.send((
                target.to_string(),
                Err(format!("no thread for the precommit vote request: {error}")),
            ));
        }
    }
    let consensus_v2 = Some(TransportConsensusV2VoteRequest {
        prior_qcs: Vec::new(),
        phase: postfiat_types::ConsensusV2Phase::Precommit,
        proposal: consensus_v2_proposal.clone(),
        timeout_certificate: timeout_certificate.cloned(),
        prepare_qc: Some(prepare_qc.clone()),
    });
    let committee = vote_round
        .committee
        .as_ref()
        .ok_or("missing precommit committee")?;
    let precommit = Arc::new(VoteRequest::build(
        vote_round.clone(),
        Some(proposal.batch_kind.clone()),
        &options.batch_file,
        proposal_file,
        options.timeout_certificate_file.as_deref(),
        Some(proposal.block_height),
        consensus_v2,
        &mut empty_vote_timings(),
    )?);
    let local_data_dir = options.data_dir.clone();
    let keep = precommit.proposer_collects();
    let local_prepare_qc = prepare_qc.clone();
    let local_key_file = options.key_file.clone();
    let local_validator_id = local_status.node_id.clone();
    let local_vote_handle = std::thread::spawn(move || {
        let _ = postfiat_node::crash_vote_barrier(
            "local_precommit",
            local_prepare_qc.round.height,
            local_prepare_qc.round.view,
            Some(&local_validator_id),
        );
        if keep {
            postfiat_node::trace_vote_time("arrived",&local_validator_id,local_prepare_qc.round,postfiat_types::ConsensusV2Phase::Precommit,std::time::SystemTime::now());
        }
        postfiat_node::create_consensus_v2_precommit_vote_for_collection(
            &local_data_dir,
            &local_prepare_qc,
            &local_key_file,
            &local_validator_id, keep,
        )
        .inspect(|v| if keep {postfiat_node::trace_vote_time("sent",&v.validator,v.round,v.phase,std::time::SystemTime::now());})
        .map_err(|error| format!("local consensus v2 precommit failed: {error}"))
    });
    let join_local_vote =
        |handle: std::thread::JoinHandle<Result<postfiat_types::ConsensusV2Vote, String>>| {
            handle
                .join()
                .map_err(|_| "local consensus v2 precommit thread panicked".to_string())?
        };
    let quorum_early = options.allow_peer_failures || options.quorum_early_full_propagation;
    let phase = quorum_early.then(|| PeerVotePhase::start(options.vote_phase_deadline_ms));
    let precommit_request = |target: &str| {
        let request = precommit.clone();
        let vote_file = vote_dir.join(format!("{target}.precommit.block_vote.json"));
        let timeout_ms = options.timeout_ms;
        let send_retries = options.send_retries;
        let retry_backoff_ms = options.retry_backoff_ms;
        let target = target.to_string();
        let phase = phase.clone();
        move || {
            let result = transport_block_vote_request_with_retries(
                &request,
                target.clone(),
                &vote_file,
                timeout_ms,
                send_retries,
                retry_backoff_ms,
                phase.as_ref(),
            );
            (target, result)
        }
    };
    if let Some(phase) = phase.as_ref() {
        // Ask the validators whose prepare vote was accepted, and each late
        // prepare responder as its vote arrives: a validator without its own
        // prepare vote can only refuse. Stop at the quorum the precommit QC
        // requires (certify_consensus_v2_votes), counting only votes that pass
        // its checks, or at the phase deadline. Outstanding requests then stop
        // retrying; a late validator receives the block via certified delivery.
        let validators = &committee.context().1;
        let mut remote_votes = Vec::with_capacity(prepared_targets.len());
        let mut counted = BTreeSet::from([local_status.node_id.clone()]);
        let (sender, receiver) = mpsc::channel();
        for target in prepared_targets {
            spawn_precommit_request(target, Box::new(precommit_request(target)), sender.clone());
        }
        let mut late_target_count = late_prepares.as_ref().map_or(0, |late| late.targets.len());
        if let Some(LatePrepareOutcomes {
            outcomes,
            targets,
            relay,
        }) = late_prepares
        {
            let mut late_requests = targets
                .iter()
                .map(|target| {
                    let request: PrecommitRequest = Box::new(precommit_request(target));
                    (target.clone(), request)
                })
                .collect::<BTreeMap<_, _>>();
            let sender = sender.clone();
            let phase = phase.clone();
            let prepare_context = vote_round.clone();
            let proposal = consensus_v2_proposal.clone();
            // No thread: late prepare responders are not asked this round and
            // no longer count as possible answers.
            if let Err(error) = transport_client_thread().spawn(move || {
                while !late_requests.is_empty() && !phase.finished() {
                    let wait = phase.remaining().min(Duration::from_millis(100));
                    if wait.is_zero() {
                        break;
                    }
                    match outcomes.recv_timeout(wait) {
                        Ok(mut outcome) => {
                            reject_late_prepare_reply(
                                &mut outcome,
                                &proposal,
                                prepare_context
                                    .committee
                                    .as_ref()
                                    .expect("checked committee"),
                            );
                            if let Some(request) = late_requests.remove(&outcome.target) {
                                match &outcome.result {
                                    Ok(_) => spawn_precommit_request(
                                        &outcome.target,
                                        request,
                                        sender.clone(),
                                    ),
                                    // No prepare vote, so no precommit: one
                                    // answer fewer the precommit quorum can use.
                                    Err(error) => {
                                        let _ = sender.send((
                                            outcome.target.clone(),
                                            Err(format!("no prepare vote: {error}")),
                                        ));
                                    }
                                }
                            }
                            let _ = relay.send(outcome);
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                // Precommit no longer needs them; keep relaying the replies
                // to the vote record until every prepare request has ended.
                drop(sender);
                while let Ok(mut outcome) = outcomes.recv() {
                    reject_late_prepare_reply(
                        &mut outcome,
                        &proposal,
                        prepare_context
                            .committee
                            .as_ref()
                            .expect("checked committee"),
                    );
                    let _ = relay.send(outcome);
                }
            }) {
                eprintln!("WARN late prepare responders not asked for precommit votes: no thread: {error}");
                late_target_count = 0;
            }
        }
        drop(sender);
        let mut failures = Vec::new();
        let mut take = |target: String,
                        result: Result<TransportBlockVoteRequestReport, String>,
                        counted: &mut BTreeSet<String>,
                        votes: &mut Vec<postfiat_types::ConsensusV2Vote>| {
            if let (Some(marks), Ok(report)) = (receipt_path_marks.as_deref_mut(), &result) {
                marks.precommit_voter(&target, &report.timings);
            }
            let vote = result.and_then(|report| {
                report
                    .response
                    .consensus_v2_vote
                    .ok_or_else(|| "reply omitted the consensus v2 precommit vote".to_string())
            });
            let counts = vote.and_then(|vote| {
                consensus_v2_vote_counts_toward_quorum(
                    committee,
                    consensus_v2_proposal,
                    postfiat_types::ConsensusV2Phase::Precommit,
                    &target,
                    &vote,
                    counted,
                )
                .map(|()| vote)
            });
            match counts {
                Ok(vote) => {
                    counted.insert(vote.validator.clone());
                    votes.push(vote);
                }
                Err(error) => failures.push(format!("`{target}`: {error}")),
            }
        };
        let mut workers_exited = false;
        // Every prepared or late target answers at most once (a precommit
        // reply, or a late prepare failure); stop once the answers still
        // possible cannot complete the quorum.
        let mut possible = prepared_targets.len() + late_target_count;
        let mut out_of_reach = false;
        while counted.len() < validators.quorum {
            if counted.len() + possible < validators.quorum {
                out_of_reach = true;
                break;
            }
            match receiver.recv_timeout(phase.remaining()) {
                Ok((target, result)) => {
                    possible = possible.saturating_sub(1);
                    take(target, result, &mut counted, &mut remote_votes);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    workers_exited = true;
                    break;
                }
            }
        }
        while let Ok((target, result)) = receiver.try_recv() {
            take(target, result, &mut counted, &mut remote_votes);
        }
        phase.finish();
        // One line per round, only when a peer failed or the phase ended
        // without quorum; peers still unanswered at quorum are not failures.
        if !failures.is_empty() || counted.len() < validators.quorum {
            eprintln!(
                "WARN consensus v2 precommit at height {}: {} votes, quorum {}{}{}",
                proposal.block_height,
                counted.len(),
                validators.quorum,
                if failures.is_empty() {
                    String::new()
                } else {
                    format!("; failed: {}", failures.join("; "))
                },
                if counted.len() >= validators.quorum || workers_exited {
                    ""
                } else if out_of_reach {
                    "; quorum out of reach"
                } else {
                    "; vote phase deadline reached"
                },
            );
        }
        let local_vote = join_local_vote(local_vote_handle)?;
        if workers_exited && counted.len() < validators.quorum {
            return Err("consensus v2 precommit workers exited before quorum".to_string());
        }
        let mut votes = Vec::with_capacity(remote_votes.len() + 1);
        votes.push(local_vote);
        votes.extend(remote_votes);
        return Ok(votes);
    }
    let outcomes = std::thread::scope(|scope| {
        let handles = prepared_targets
            .iter()
            .map(|target| scope.spawn(precommit_request(target)))
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .map_err(|_| "consensus v2 precommit worker panicked".to_string())
            })
            .collect::<Result<Vec<_>, String>>()
    });
    let local_vote = join_local_vote(local_vote_handle)?;
    let outcomes = outcomes?;
    let mut votes = Vec::with_capacity(outcomes.len() + 1);
    votes.push(local_vote);
    for (target, result) in outcomes {
        if let (Some(marks), Ok(report)) = (receipt_path_marks.as_deref_mut(), &result) {
            marks.precommit_voter(&target, &report.timings);
        }
        let vote = result?
            .response
            .consensus_v2_vote
            .ok_or_else(|| format!("validator `{target}` omitted consensus v2 precommit vote"))?;
        votes.push(vote);
    }
    Ok(votes)
}

/// A certified heartbeat intentionally has no receipts. Match its deterministic
/// batch ID and the exact durable header before reporting a successful apply.
fn committed_engine_heartbeat(
    data_dir: &Path,
    certification: &BatchCertificateRoundReport,
    state: &TransportHello,
) -> Result<bool, String> {
    if certification.batch_kind != "transparent" || state.block_height != certification.block_height
    {
        return Ok(false);
    }
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis().map_err(|error| error.to_string())?;
    if genesis.ledger_engine_activation_height != Some(1) {
        return Ok(false);
    }
    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        root_accounts: genesis.root_account_hash.is_some(),
        account_verification_units: genesis.account_verification_units,
        chain_id: certification.chain_id.clone(),
        genesis_hash: certification.genesis_hash.clone(),
        protocol_version: certification.protocol_version,
        fastpay_compact_filings: genesis.root_account_hash.is_some()
            && genesis.fastpay_compact_recovery_activation_height.is_some(),
    };
    let heartbeat =
        postfiat_mempool_dag::build_heartbeat_batch(&domain, certification.block_height)
            .map_err(|error| error.to_string())?;
    if heartbeat.batch.batch_id != certification.batch_id {
        return Ok(false);
    }
    let block = store
        .transactional_store()
        .map_err(|error| error.to_string())?
        .block(certification.block_height)
        .map_err(|error| error.to_string())?;
    Ok(block.is_some_and(|block| {
        block.header.batch_id == certification.batch_id
            && block.header.certificate_id == certification.certificate_id
            && block.header.block_hash == state.block_tip_hash
            && block.header.state_root == state.state_root
            && block.header.receipt_count == 0
            && block.receipt_ids.is_empty()
    }))
}

pub(super) fn transport_certified_batch_round(
    options: TransportCertifiedBatchRoundOptions,
) -> Result<TransportCertifiedBatchRoundReport, String> {
    if options.send_retries > MAX_TRANSPORT_SEND_RETRIES {
        return Err(format!(
            "--send-retries must be <= {MAX_TRANSPORT_SEND_RETRIES}"
        ));
    }
    std::fs::create_dir_all(&options.artifact_dir).map_err(|error| {
        format!(
            "certified batch round artifact directory create `{}` failed: {error}",
            options.artifact_dir.display()
        )
    })?;
    let proposal_file = options.artifact_dir.join("block-proposal.json");
    let vote_dir = options.artifact_dir.join("votes");
    let certificate_file = options.artifact_dir.join("block-certificate.json");
    let certification = certify_batch_round(BatchCertificateRoundOptions {
        data_dir: options.data_dir.clone(),
        batch_kind: options.batch_kind.clone(),
        batch_file: options.batch_file.clone(),
        validator_key_dir: options.validator_key_dir.clone(),
        vote_dir,
        proposal_file,
        certificate_file: certificate_file.clone(),
        block_height: options.block_height,
        view: options.view,
        timeout_certificate_file: options.timeout_certificate_file.clone(),
        skip_block_log_verify: options.skip_block_log_verify,
    })
    .map_err(|error| format!("transport certified batch round certification failed: {error}"))?;

    let topology = read_topology_file(&options.topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("transport certified batch round status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let targets = active_transport_targets(
        &options.data_dir,
        &topology,
        &local_status,
        certification.block_height,
        "transport certified batch round",
    )?;

    let mut sends = Vec::with_capacity(targets.len());
    for target in targets {
        let send = transport_batch_send_with_retries(
            options.data_dir.clone(),
            options.topology_file.clone(),
            target,
            Some(certification.batch_kind.clone()),
            options.batch_file.clone(),
            Some(certificate_file.clone()),
            options.timeout_ms,
            options.send_retries,
            options.retry_backoff_ms,
        )?;
        sends.push(send);
    }

    let local_receipts = apply_transport_batch(
        &options.data_dir,
        &certification.batch_kind,
        options.batch_file.clone(),
        Some(certificate_file),
        None,
    )
    .map_err(|error| format!("transport certified batch round local apply failed: {error}"))?;
    let local_state_status = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| {
        format!("transport certified batch round post-apply status failed: {error}")
    })?;
    validate_status_matches_topology(&local_state_status, &topology)?;
    let local_state = transport_hello(&topology, &local_state_status);
    let local_receipt_count = local_receipts.len() as u64;
    let local_accepted_count = local_receipts
        .iter()
        .filter(|receipt| receipt.accepted)
        .count() as u64;
    let local_rejected_count = local_receipt_count.saturating_sub(local_accepted_count);
    let local_apply_verified = (local_receipt_count > 0
        || committed_engine_heartbeat(&options.data_dir, &certification, &local_state)?)
        && local_rejected_count == 0
        && local_state.block_height == certification.block_height
        && local_state.block_tip_hash != "genesis";
    let all_sends_verified = sends.iter().all(|send| {
        send.verified
            && send.sent.certificate_attached
            && send.ack.certificate_attached
            && send.sent.message_id == send.ack.message_id
            && send.sent.payload_hash == send.ack.payload_hash
            && send.ack.applied
            && send.ack.rejected_count == 0
            && send.ack.state.block_height == certification.block_height
            && send.ack.state.block_tip_hash != "genesis"
    });
    let retry_send_count = sends.iter().filter(|send| send.attempts > 1).count() as u64;
    let retry_error_count = sends
        .iter()
        .map(|send| send.retry_errors.len() as u64)
        .sum();
    let round_ok = certification.round_ok && all_sends_verified && local_apply_verified;

    Ok(TransportCertifiedBatchRoundReport {
        schema: "postfiat-transport-certified-batch-round-v1".to_string(),
        from: local_status.node_id,
        topology_id: topology.topology_id,
        peer_count: sends.len(),
        batch_file: options.batch_file.display().to_string(),
        artifact_dir: options.artifact_dir.display().to_string(),
        certification,
        sends,
        send_retries: options.send_retries,
        retry_backoff_ms: options.retry_backoff_ms,
        retry_send_count,
        retry_error_count,
        local_receipt_count,
        local_accepted_count,
        local_rejected_count,
        local_apply_verified,
        local_state,
        all_sends_verified,
        round_ok,
    })
}

static PENDING_BLOCK_VOTE_RECORDS: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());

/// Joins the vote-record writers that still wait for late answers. The CLI
/// calls this before it exits; a long-running service lets them finish.
pub(super) fn wait_for_pending_block_vote_records() {
    let handles = match PENDING_BLOCK_VOTE_RECORDS.lock() {
        Ok(mut pending) => std::mem::take(&mut *pending),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for handle in handles {
        let _ = handle.join();
    }
}

#[derive(Debug, Clone)]
pub(super) struct BlockVoteObservation {
    pub(super) outcome: postfiat_node::block_vote_records::BlockVoteOutcome,
    pub(super) vote_id: Option<String>,
    pub(super) refusal_class: Option<String>,
    pub(super) duration_ms: f64,
}

/// Transport errors for a vote reply that arrived but carried a vote the
/// certificates would not accept (`transport_block_vote_request`,
/// and the response checks in `transport_protocol.rs`).
const INVALID_VOTE_REPLY_ERRORS: &[&str] = &[
    "transport consensus v2 response vote invalid",
    "transport consensus v2 response vote target mismatch",
    "transport consensus v2 response omitted vote",
    "transport block vote response vote validator mismatch",
];

/// An answered request is an accepted vote or a refusal (a reply the
/// certificates would not accept is an `invalid_vote_response` refusal); a
/// request that got no validator answer (connect, read or parse failure) is
/// `no_answer`.
fn observe_block_vote_request(
    target: &str,
    result: &Result<TransportBlockVoteRequestReport, String>,
    duration_ms: f64,
) -> BlockVoteObservation {
    use postfiat_node::block_vote_records::{vote_refusal_class, BlockVoteOutcome};
    let (outcome, vote_id, refusal_class) = match result {
        Ok(report) if report.response.voter() != Some(target) => (
            BlockVoteOutcome::Refused,
            None,
            Some("invalid_vote_response".to_string()),
        ),
        Ok(report)
            if report
                .response
                .vote
                .as_ref()
                .is_some_and(|v| !v.vote.accept) =>
        {
            (
                BlockVoteOutcome::Refused,
                None,
                Some("vote_not_accepted".to_string()),
            )
        }
        Ok(report) => (
            BlockVoteOutcome::Accepted,
            report.response.observation_id(),
            None,
        ),
        Err(error)
            if error.contains("transport block vote rejected by")
                || error.contains(TRANSPORT_CONNECTION_REFUSAL_PREFIX) =>
        {
            (
                BlockVoteOutcome::Refused,
                None,
                Some(vote_refusal_class(error)),
            )
        }
        // The validator answered, with a vote the certificates would not
        // accept: checked by the transport (signature, target) or by the
        // early-quorum count (REJECTED_VOTE_REPLY_PREFIX).
        Err(error)
            if error.starts_with(REJECTED_VOTE_REPLY_PREFIX)
                || INVALID_VOTE_REPLY_ERRORS
                    .iter()
                    .any(|invalid| error.contains(invalid)) =>
        {
            (
                BlockVoteOutcome::Refused,
                None,
                Some("invalid_vote_response".to_string()),
            )
        }
        Err(_) => (BlockVoteOutcome::NoAnswer, None, None),
    };
    BlockVoteObservation {
        outcome,
        vote_id,
        refusal_class,
        duration_ms,
    }
}

pub(super) struct RoundBlockVoteRecordInput {
    pub(super) data_dir: PathBuf,
    pub(super) chain_id: String,
    pub(super) block_height: u64,
    pub(super) view: u64,
    pub(super) block_hash: String,
    pub(super) certificate_id: String,
    pub(super) proposer: String,
    pub(super) proposer_vote_id: String,
    pub(super) quorum: usize,
    pub(super) required_remote_vote_count: usize,
    pub(super) requested_peers: Vec<String>,
    pub(super) round_deadline_ms: u64,
    pub(super) deadline: Instant,
    pub(super) observations: BTreeMap<String, BlockVoteObservation>,
    pub(super) late_vote_receiver: Option<mpsc::Receiver<TransportPeerVoteRequestOutcome>>,
}

/// Writes the height's vote record from a background writer (waiting up to the
/// round deadline only when requested peers remain unanswered), so the round
/// itself never stalls on disk fsync or slow/offline peers after finality.
fn record_round_block_votes(mut input: RoundBlockVoteRecordInput) -> String {
    let waits_for_late_votes = input.late_vote_receiver.is_some()
        && input
            .requested_peers
            .iter()
            .any(|peer| !input.observations.contains_key(peer));
    if !waits_for_late_votes {
        input.late_vote_receiver = None;
    }
    let block_height = input.block_height;
    let shared_input = std::sync::Arc::new(Mutex::new(Some(input)));
    let thread_input = shared_input.clone();
    match std::thread::Builder::new()
        .name(format!("block-vote-record-h{block_height}"))
        .spawn(move || {
            let input = match thread_input.lock() {
                Ok(mut slot) => slot.take(),
                Err(poisoned) => poisoned.into_inner().take(),
            };
            if let Some(input) = input {
                let _ = finish_round_block_vote_record(input);
            }
        }) {
        Ok(handle) => {
            let mut pending = match PENDING_BLOCK_VOTE_RECORDS.lock() {
                Ok(pending) => pending,
                Err(poisoned) => poisoned.into_inner(),
            };
            pending.retain(|writer| !writer.is_finished());
            pending.push(handle);
            if waits_for_late_votes {
                "pending_late_votes".to_string()
            } else {
                "pending_write".to_string()
            }
        }
        Err(error) => {
            eprintln!("WARN block vote record thread spawn failed: {error}");
            let input = match shared_input.lock() {
                Ok(mut slot) => slot.take(),
                Err(poisoned) => poisoned.into_inner().take(),
            };
            match input {
                Some(input) => finish_round_block_vote_record(input),
                None => format!("failed:thread_spawn:{error}"),
            }
        }
    }
}

pub(super) fn finish_round_block_vote_record(mut input: RoundBlockVoteRecordInput) -> String {
    use postfiat_node::block_vote_records::{
        write_block_vote_record, BlockVoteOutcome, BlockVoteRecord, BlockVoteRecordEntry,
        BLOCK_VOTE_RECORD_SCHEMA,
    };
    // The quorum formed when the last vote it needed arrived.
    let mut accepted_ms = input
        .observations
        .values()
        .filter(|observation| observation.outcome == BlockVoteOutcome::Accepted)
        .map(|observation| observation.duration_ms)
        .collect::<Vec<_>>();
    accepted_ms.sort_by(f64::total_cmp);
    let quorum_ms = match input.required_remote_vote_count {
        0 => 0.0,
        count => accepted_ms.get(count - 1).copied().unwrap_or(f64::INFINITY),
    };
    let mut late = BTreeSet::new();
    if let Some(receiver) = input.late_vote_receiver.take() {
        let missing = |observations: &BTreeMap<String, BlockVoteObservation>| {
            input
                .requested_peers
                .iter()
                .any(|peer| !observations.contains_key(peer))
        };
        let mut take =
            |outcome: TransportPeerVoteRequestOutcome,
             observations: &mut BTreeMap<String, BlockVoteObservation>| {
                let observation = observe_block_vote_request(
                    &outcome.target,
                    &outcome.result,
                    outcome.duration_ms,
                );
                late.insert(outcome.target.clone());
                observations.insert(outcome.target, observation);
            };
        loop {
            // VR-01: answers already received are taken first, also when the
            // writer runs at or after the deadline, so a vote that arrived
            // after the quorum is never classified as no answer.
            while let Ok(outcome) = receiver.try_recv() {
                take(outcome, &mut input.observations);
            }
            if !missing(&input.observations) {
                break;
            }
            let remaining = input.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match receiver.recv_timeout(remaining) {
                Ok(outcome) => take(outcome, &mut input.observations),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    let mut entries = vec![BlockVoteRecordEntry {
        validator: input.proposer.clone(),
        outcome: BlockVoteOutcome::Accepted,
        vote_id: Some(input.proposer_vote_id.clone()),
        refusal_class: None,
        answered_after_quorum: false,
    }];
    for peer in &input.requested_peers {
        let after_deadline = |observation: &BlockVoteObservation| {
            observation.duration_ms > input.round_deadline_ms as f64
        };
        let entry = match input.observations.get(peer) {
            // A refusal is an answer whenever it arrived: it keeps its class
            // also after the deadline (only a missing answer is no_answer).
            Some(observation)
                if observation.outcome == BlockVoteOutcome::Refused
                    || (observation.outcome != BlockVoteOutcome::NoAnswer
                        && !after_deadline(observation)) =>
            {
                BlockVoteRecordEntry {
                    validator: peer.clone(),
                    outcome: observation.outcome,
                    vote_id: observation.vote_id.clone(),
                    refusal_class: observation.refusal_class.clone(),
                    answered_after_quorum: late.contains(peer)
                        || observation.duration_ms > quorum_ms,
                }
            }
            // An accepted vote the writer still sees but that came after the
            // deadline keeps its vote id.
            Some(observation)
                if observation.outcome == BlockVoteOutcome::Accepted
                    && after_deadline(observation) =>
            {
                BlockVoteRecordEntry {
                    validator: peer.clone(),
                    outcome: BlockVoteOutcome::LateAfterDeadline,
                    vote_id: observation.vote_id.clone(),
                    refusal_class: None,
                    answered_after_quorum: true,
                }
            }
            _ => BlockVoteRecordEntry {
                validator: peer.clone(),
                outcome: BlockVoteOutcome::NoAnswer,
                vote_id: None,
                refusal_class: None,
                answered_after_quorum: false,
            },
        };
        entries.push(entry);
    }
    entries.sort_by(|left, right| left.validator.cmp(&right.validator));
    let record = BlockVoteRecord {
        schema: BLOCK_VOTE_RECORD_SCHEMA.to_string(),
        chain_id: input.chain_id,
        block_height: input.block_height,
        view: input.view,
        block_hash: input.block_hash,
        certificate_id: input.certificate_id,
        proposer: input.proposer,
        quorum: input.quorum,
        round_deadline_ms: input.round_deadline_ms,
        entries,
    };
    match write_block_vote_record(&input.data_dir, &record) {
        Ok(write) => write.label(),
        Err(error) => {
            eprintln!(
                "block vote record left unwritten at height {}: {error}",
                record.block_height
            );
            format!("failed:{error}")
        }
    }
}

pub(super) fn transport_peer_certified_batch_round(
    options: TransportPeerCertifiedBatchRoundOptions,
) -> Result<TransportPeerCertifiedBatchRoundReport, String> {
    let round_start = Instant::now();
    let mut receipt_path_marks = receipt_path_timers::RoundMarks::start();
    if options.defer_certified_sends && !options.local_apply_before_certified_send {
        return Err(
            "--defer-certified-sends requires --local-apply-before-certified-send".to_string(),
        );
    }
    if options.commit_processed_dir.is_some() && !options.local_apply_before_certified_send {
        return Err(
            "early processed-commit publication requires --local-apply-before-certified-send"
                .to_string(),
        );
    }
    if options.send_retries > MAX_TRANSPORT_SEND_RETRIES {
        return Err(format!(
            "--send-retries must be <= {MAX_TRANSPORT_SEND_RETRIES}"
        ));
    }
    // Decision 1 (30 November 2026): propose once a quorum, counting this
    // node, holds every block this node still owes; the rest is delivered in
    // the background. See certified_delivery_quorum.rs for why this is safe.
    let resumed_delivery = certified_delivery_quorum_gate(
        &options.data_dir,
        &options.topology_file,
        options.vote_phase_deadline_ms,
    )?;
    let setup_start = Instant::now();
    std::fs::create_dir_all(&options.artifact_dir).map_err(|error| {
        format!(
            "peer certified batch round artifact directory create `{}` failed: {error}",
            options.artifact_dir.display()
        )
    })?;
    let proposal_file = options.artifact_dir.join("block-proposal.json");
    let vote_dir = options.artifact_dir.join("votes");
    let certificate_file = options.artifact_dir.join("block-certificate.json");
    std::fs::create_dir_all(&vote_dir).map_err(|error| {
        format!(
            "peer certified batch round vote directory create `{}` failed: {error}",
            vote_dir.display()
        )
    })?;

    let topology = read_topology_file(&options.topology_file)?;
    // Identity, tip and the sound-circuits activation height (verifier
    // warm-up): the read summary, not the store.
    let local_status = postfiat_node::read_status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("peer certified batch round status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let setup_ms = monotonic_elapsed_ms(setup_start);
    let shielded_verifier_prewarm =
        prewarm_shielded_verifier_cache_for_status("peer certified batch round", &local_status)?;

    let proposal_start = Instant::now();
    let required_parent = options
        .required_parent
        .clone()
        .unwrap_or(RequiredBlockParent {
            height: local_status.block_height,
            block_hash: local_status.block_tip_hash.clone(),
            state_root: local_status.state_root.clone(),
        });
    if let Err(error) = fetch_block_clock_fields_if_missing(
        &options.data_dir,
        &topology,
        &local_status,
        required_parent.height.saturating_add(1),
        options.timeout_certificate_file.as_deref(),
        BLOCK_CLOCK_FIELDS_FETCH_DEADLINE_MS,
    ) {
        eprintln!("WARN {}", transport_text(&error, TRANSPORT_DETAIL_BYTES));
    }
    let proposal_store = postfiat_node::hold_transactional_store(&options.data_dir)?;
    let unsigned_proposal_options = BatchProposalOptions {
        data_dir: options.data_dir.clone(),
        verify_block_log: false,
        batch_kind: options.batch_kind.clone(),
        batch_file: options.batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: options.view,
        timeout_certificate_file: options.timeout_certificate_file.clone(),
        key_file: None,
        validator_id: None,
    };
    let proposal_with_timings = propose_batch_with_required_parent_with_timings(
        unsigned_proposal_options,
        &required_parent,
    )
    .map_err(|error| proposal_failure("peer certified batch round proposal failed", error))?;
    let proposal_breakdown = proposal_with_timings.timings;
    let expected_unsigned_proposal = proposal_with_timings.proposal;
    postfiat_node::check_operator_batch_submission(
        &expected_unsigned_proposal,
        &options.batch_file,
    )
    .map_err(|error| format!("peer certified batch submission failed: {error}"))?;
    let mut prevalidated_unsigned_proposal = expected_unsigned_proposal.clone();
    if let Some(block_height) = options.block_height {
        if expected_unsigned_proposal.block_height != block_height {
            return Err(format!(
                "proposed block height {} does not match --height {block_height}",
                expected_unsigned_proposal.block_height
            ));
        }
    }
    if options.require_local_proposer && expected_unsigned_proposal.proposer != local_status.node_id
    {
        return Err(format!(
            "local validator `{}` is not deterministic proposer `{}` for height {} view {}",
            local_status.node_id,
            expected_unsigned_proposal.proposer,
            expected_unsigned_proposal.block_height,
            expected_unsigned_proposal.view
        ));
    }
    let genesis = NodeStore::new(&options.data_dir)
        .read_genesis()
        .map_err(|error| format!("peer certified batch round genesis failed: {error}"))?;
    let consensus_v2_active =
        consensus_v2_active_at(&genesis, expected_unsigned_proposal.block_height);
    let timeout_certificate_json = options
        .timeout_certificate_file
        .as_ref()
        .map(|path| read_transport_payload_file(path, transport_frame_limit(&options.data_dir)))
        .transpose()?;
    let consensus_v2_timeout_certificate = if consensus_v2_active
        && expected_unsigned_proposal.view > 0
    {
        let path = options.timeout_certificate_file.as_ref().ok_or_else(|| {
            "consensus v2 nonzero view omitted timeout certificate file".to_string()
        })?;
        let certificate =
            verify_block_timeout_certificate_file(BlockTimeoutCertificateVerifyOptions {
                data_dir: options.data_dir.clone(),
                verify_block_log: false,
                certificate_file: path.clone(),
            })
            .map_err(|error| format!("consensus v2 timeout certificate read failed: {error}"))?;
        Some(certificate.consensus_v2_certificate.ok_or_else(|| {
            "consensus v2 timeout certificate file omitted v2 certificate".to_string()
        })?)
    } else {
        None
    };

    // A spent view comes first, as in the forwarded handler, so the proxy
    // moves to a view the proposer can still sign instead of stopping here.
    let local_proposer = expected_unsigned_proposal.proposer == local_status.node_id;
    if local_proposer {
        if let Some(spent) =
            consensus_v2_proposer_view_spent(&options.data_dir, &expected_unsigned_proposal)
                .map_err(|error| format!("peer certified batch round view check failed: {error}"))?
        {
            return Err(spent);
        }
    }
    // Before the local proposer signs or a remote one is asked to. It stays for a
    // remote proposer until every node runs the forwarded handler's checks: an
    // older proposer would sign a proposal its voters refuse and spend its view.
    if let Some(reproposal) = consensus_v2_required_reproposal(
        &options.data_dir,
        &expected_unsigned_proposal,
        consensus_v2_timeout_certificate.as_ref(),
    )
    .map_err(|error| format!("peer certified batch round view check failed: {error}"))?
    {
        return Err(reproposal);
    }
    let (local_store, proposal, consensus_v2_proposal) = if local_proposer {
        let proposal = match options.proposal_key_file.as_ref() {
            Some(key_file) => sign_verified_block_proposal(
                &options.data_dir,
                expected_unsigned_proposal,
                key_file,
                &local_status.node_id,
            )
            .map_err(|error| {
                format!("peer certified batch round proposal signing failed: {error}")
            })?,
            None => expected_unsigned_proposal,
        };
        let proposal_json = serde_json::to_string_pretty(&proposal).map_err(|error| {
            format!("peer certified batch round proposal serialization failed: {error}")
        })?;
        std::fs::write(&proposal_file, proposal_json.as_bytes()).map_err(|error| {
            format!("peer certified batch round proposal write failed: {error}")
        })?;
        let consensus_v2_proposal = if consensus_v2_active {
            let proposal_key_file = options.proposal_key_file.as_ref().ok_or_else(|| {
                "consensus v2 activation requires --proposal-key-file".to_string()
            })?;
            Some(
                create_consensus_v2_proposal_for_block(
                    &options.data_dir,
                    &proposal,
                    consensus_v2_timeout_certificate.as_ref(),
                    proposal_key_file,
                )
                .map_err(|error| format!("consensus v2 proposal failed: {error}"))?,
            )
        } else {
            None
        };
        (proposal_store, proposal, consensus_v2_proposal)
    } else {
        drop(proposal_store);
        let batch_json = read_transport_payload_file(
            &options.batch_file,
            transport_frame_limit(&options.data_dir),
        )?;
        let target = expected_unsigned_proposal.proposer.clone();
        let max_attempts = options.send_retries.saturating_add(1);
        let mut last_error = None;
        let mut response = None;
        for attempt in 1..=max_attempts {
            match transport_block_proposal_request(
                &options.data_dir,
                &topology,
                &local_status,
                &target,
                &expected_unsigned_proposal.batch_kind,
                &batch_json,
                &expected_unsigned_proposal,
                &required_parent,
                timeout_certificate_json.as_deref(),
                options.timeout_ms,
            ) {
                Ok(value) => {
                    response = Some(value);
                    break;
                }
                Err(error) => {
                    last_error = Some(error);
                    if attempt < max_attempts {
                        std::thread::sleep(Duration::from_millis(options.retry_backoff_ms));
                    }
                }
            }
        }
        let response = response.ok_or_else(|| {
            format!(
                "remote proposer `{target}` request failed after {max_attempts} attempt(s): {}",
                last_error.unwrap_or_else(|| "unknown failure".to_string())
            )
        })?;
        let local_store = postfiat_node::hold_transactional_store(&options.data_dir)?;
        let proposal_json = serde_json::to_string_pretty(&response.proposal)
            .map_err(|error| format!("remote proposal serialization failed: {error}"))?;
        std::fs::write(&proposal_file, proposal_json.as_bytes())
            .map_err(|error| format!("remote proposal write failed: {error}"))?;
        (
            local_store,
            response.proposal,
            response.consensus_v2_proposal,
        )
    };
    if options.require_signed_proposal && proposal.signature.is_none() {
        return Err(
            "peer certified batch round requires signed proposal; pass --proposal-key-file"
                .to_string(),
        );
    }
    if proposal.block_time_ms != prevalidated_unsigned_proposal.block_time_ms
        || proposal.late_votes != prevalidated_unsigned_proposal.late_votes
    {
        // A remote proposer chose its own block time and late votes: check
        // them as every voter will, then hold the proposal to them.
        postfiat_node::block_clock::check_proposal_block_clock(&options.data_dir, &proposal)
            .map_err(|error| format!("remote proposal block clock refused: {error}"))?;
        prevalidated_unsigned_proposal.block_time_ms = proposal.block_time_ms;
        prevalidated_unsigned_proposal.late_votes = proposal.late_votes.clone();
    }
    let proposal_built_unix_ms = receipt_path_marks
        .as_mut()
        .map(receipt_path_timers::RoundMarks::proposal_built);
    if options.require_local_proposer {
        crate::validator_loop::trace_hop(
            &options.data_dir,
            &local_status.node_id,
            "proposal_built",
            serde_json::json!({
                "height": proposal.block_height, "view": proposal.view,
                "batch_id": proposal.batch_id, "proposal_built_ms": proposal_built_unix_ms.unwrap_or_else(crate::validator_loop::unix_ms)
            }),
        );
    }
    let proposal_ms = monotonic_elapsed_ms(proposal_start);

    let target_selection_start = Instant::now();
    let committee = consensus_v2_proposal
        .as_ref()
        .map(|p| {
            postfiat_node::ConsensusV2VoteRound::for_proposal(
                &options.data_dir,
                proposal.block_height,
                p,
            )
        })
        .transpose()
        .map_err(|e| format!("consensus v2 vote context failed: {e}"))?;
    let targets = if let Some(round) = &committee {
        targets_for_validators(
            &topology,
            &local_status,
            round.context().1.validator_ids(),
            "peer certified batch round",
        )?
    } else {
        active_transport_targets(
            &options.data_dir,
            &topology,
            &local_status,
            proposal.block_height,
            "peer certified batch round",
        )?
    };
    // Profile fan-out shares short live handles for each roster lookup. Let the
    // sibling RPC and validator processes acquire the store between those reads.
    let _legacy_round_lease = local_store.filter(|_| genesis.validator_profile.is_none());
    let target_peer_count = targets.len();
    let vote_request_quorum = bft_quorum_threshold(target_peer_count + 1)
        .map_err(|error| format!("peer certified batch round quorum failed: {error}"))?;
    let required_remote_vote_count = vote_request_quorum.saturating_sub(1);
    let target_selection_ms = monotonic_elapsed_ms(target_selection_start);
    // The coordinator is also a prepare voter. Make its copy available
    // under the same commitment as the copies retained by remote voters.
    if let Some(v2) = &consensus_v2_proposal {
        let batch = read_transport_payload_file(
            &options.batch_file,
            transport_frame_limit(&options.data_dir),
        )?;
        crate::validator_loop::batch_pull::retain(
            &options.data_dir,
            &v2.block.payload_hash,
            &serde_json::to_string(&proposal).map_err(|e| e.to_string())?,
            &batch,
        )?;
    }
    let vote_round = Arc::new(VoteRound {
        closed: Default::default(),
        committee,
        data_dir: options.data_dir.clone(),
        topology: topology.clone(),
        local_status: local_status.clone(),
    });
    let prepare_request = Arc::new(VoteRequest::build(
        vote_round.clone(),
        Some(proposal.batch_kind.clone()),
        &options.batch_file,
        &proposal_file,
        options.timeout_certificate_file.as_deref(),
        Some(proposal.block_height),
        consensus_v2_proposal
            .clone()
            .map(|proposal| TransportConsensusV2VoteRequest {
                prior_qcs: Vec::new(),
                phase: postfiat_types::ConsensusV2Phase::Prepare,
                proposal,
                timeout_certificate: consensus_v2_timeout_certificate.clone(),
                prepare_qc: None,
            }),
        &mut empty_vote_timings(),
    )?);
    let local_vote_file = vote_dir.join(format!("{}.block_vote.json", local_status.node_id));
    let local_vote_data_dir = options.data_dir.clone();
    let local_vote_key_file = options.key_file.clone();
    let local_vote_validator_id = local_status.node_id.clone();
    let local_vote_proposal = proposal.clone();
    let local_consensus_v2_proposal = consensus_v2_proposal.clone();
    let local_consensus_v2_timeout_certificate = consensus_v2_timeout_certificate.clone();
    let local_vote_block_height = proposal.block_height;
    let keep = prepare_request.proposer_collects();
    let collecting = keep.then(|| Collecting(prepare_request.clone()));
    let local_vote_output_file = local_vote_file.clone();
    let profile = genesis.validator_profile.is_some();
    let local_vote_handle = std::thread::spawn(move || {
        let local_vote_start = Instant::now();
        let local_vote = if profile {
            postfiat_node::reserve_profile_proposal_vote(
                &local_vote_data_dir,
                &local_vote_validator_id,
                &local_vote_proposal,
                local_vote_block_height,
            )
            .map_err(|e| e.to_string())?;
            None
        } else {
            Some(
                create_block_vote_for_verified_proposal(BlockVoteForVerifiedProposalOptions {
                    data_dir: local_vote_data_dir.clone(),
                    verify_block_log: false,
                    key_file: local_vote_key_file.clone(),
                    validator_id: Some(local_vote_validator_id.clone()),
                    proposal: local_vote_proposal,
                    block_height: Some(local_vote_block_height),
                    vote_file: local_vote_output_file,
                })
                .map_err(|error| {
                    format!("peer certified batch round local vote failed: {error}")
                })?,
            )
        };
        if let Some(p) = local_consensus_v2_proposal.as_ref().filter(|_|keep) {
            postfiat_node::trace_vote_time("arrived",&local_vote_validator_id,p.round,postfiat_types::ConsensusV2Phase::Prepare,std::time::SystemTime::now());
        }
        let consensus_v2_vote = match local_consensus_v2_proposal.as_ref() {
            Some(proposal) => Some(
                postfiat_node::create_consensus_v2_prepare_vote_for_collection(
                    &local_vote_data_dir,
                    proposal,
                    local_consensus_v2_timeout_certificate.as_ref(),
                    &local_vote_key_file,
                    &local_vote_validator_id, keep,
                )
                .map_err(|error| {
                    format!("peer certified batch round local v2 prepare failed: {error}")
                })?,
            ),
            None => None,
        };
        if let Some(v) = consensus_v2_vote.as_ref().filter(|_|keep) {
            postfiat_node::trace_vote_time("sent",&v.validator,v.round,v.phase,std::time::SystemTime::now());
        }
        Ok::<_, String>((
            local_vote,
            consensus_v2_vote,
            monotonic_elapsed_ms(local_vote_start),
        ))
    });

    let mut vote_requests = Vec::with_capacity(targets.len());
    let mut remote_vote_files = Vec::with_capacity(targets.len());
    let mut vote_request_failures = Vec::new();
    let mut vote_request_timings = Vec::with_capacity(targets.len());
    let mut unresolved_vote_targets = Vec::new();
    let mut prepared_targets = Vec::with_capacity(targets.len());
    let mut vote_request_quorum_early = false;
    let vote_requests_start = Instant::now();
    let quorum_early_vote_collection =
        options.allow_peer_failures || options.quorum_early_full_propagation;
    // Vote requests still open at the quorum keep running; the vote record
    // collects their answers up to the round deadline (SCT-08 item 4).
    let mut late_vote_receiver = None;
    // Prepare replies still outstanding when the prepare phase stops at
    // quorum; their validators are asked for precommit once they arrive, and
    // the replies are relayed on to the vote record.
    let mut late_prepare_outcomes = None;
    let vote_request_outcomes = if quorum_early_vote_collection {
        let prepare_phase = PeerVotePhase::start(options.vote_phase_deadline_ms);
        let prepare_vote_context = vote_round.committee.as_ref();
        let mut counted_prepare_votes = BTreeSet::from([local_status.node_id.clone()]);
        // Count only replies the certificates will accept; any other reply
        // becomes a failed outcome, a missing vote like a failed request.
        let mut admit = |outcome: &mut TransportPeerVoteRequestOutcome| {
            let Ok(request) = &outcome.result else {
                return false;
            };
            match prepare_reply_counts_toward_quorum(
                &outcome.target,
                request,
                consensus_v2_proposal.as_ref().zip(prepare_vote_context),
                &counted_prepare_votes,
            ) {
                Ok(()) => {
                    counted_prepare_votes.insert(outcome.target.clone());
                    true
                }
                Err(error) => {
                    outcome.result = Err(format!("{REJECTED_VOTE_REPLY_PREFIX}: {error}"));
                    false
                }
            }
        };
        let (sender, receiver) = mpsc::channel();
        let mut pending = targets.iter().cloned().collect::<BTreeSet<_>>();
        // The current sync transport has no cancellable request primitive. In
        // allowed-failure mode, unresolved workers are bounded by per-peer
        // socket timeouts and are recorded as unresolved instead of blocking
        // the quorum certificate path.
        for target in &targets {
            let target = target.clone();
            let vote_file = vote_dir.join(format!("{target}.block_vote.json"));
            let request = prepare_request.clone();
            let timeout_ms = options.timeout_ms;
            let send_retries = options.send_retries;
            let retry_backoff_ms = options.retry_backoff_ms;
            let sender = sender.clone();
            let phase = prepare_phase.clone();
            // No thread: the peer is not asked, and a failed outcome takes it
            // out of the pending answers.
            let failed = (sender.clone(), target.clone(), vote_file.clone());
            if let Err(error) = transport_client_thread().spawn(move || {
                let vote_request_start = Instant::now();
                let result = transport_block_vote_request_with_retries(
                    &request,
                    target.clone(),
                    &vote_file,
                    timeout_ms,
                    send_retries,
                    retry_backoff_ms,
                    Some(&phase),
                );
                let _ = sender.send(TransportPeerVoteRequestOutcome {
                    target,
                    vote_file,
                    duration_ms: monotonic_elapsed_ms(vote_request_start),
                    result,
                });
            }) {
                let (failed, target, vote_file) = failed;
                eprintln!("WARN prepare vote request to `{target}` not sent: no thread: {error}");
                let _ = failed.send(TransportPeerVoteRequestOutcome {
                    target,
                    vote_file,
                    duration_ms: 0.0,
                    result: Err(format!("no thread for the vote request: {error}")),
                });
            }
        }
        drop(sender);

        let mut outcomes = Vec::with_capacity(targets.len());
        let mut successful_remote_votes = 0usize;
        while !pending.is_empty() {
            // At the phase deadline the unanswered peers stay unresolved and
            // the prepare certificate below fails for lack of quorum.
            let mut outcome = match receiver.recv_timeout(prepare_phase.remaining()) {
                Ok(outcome) => outcome,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("peer block vote request workers exited before quorum".to_string())
                }
            };
            pending.remove(&outcome.target);
            if admit(&mut outcome) {
                successful_remote_votes = successful_remote_votes.saturating_add(1);
            }
            outcomes.push(outcome);
            if successful_remote_votes >= required_remote_vote_count {
                while let Ok(mut outcome) = receiver.try_recv() {
                    pending.remove(&outcome.target);
                    admit(&mut outcome);
                    outcomes.push(outcome);
                }
                vote_request_quorum_early = !pending.is_empty();
                break;
            }
            if successful_remote_votes + pending.len() < required_remote_vote_count {
                // The quorum can no longer form: end the phase now instead of
                // at its deadline, and stop the requests still retrying.
                prepare_phase.finish();
                break;
            }
        }
        unresolved_vote_targets = pending.into_iter().collect();
        if consensus_v2_proposal.is_some() {
            let (relay, relayed) = mpsc::channel();
            late_vote_receiver = Some(relayed);
            late_prepare_outcomes = Some(LatePrepareOutcomes {
                outcomes: receiver,
                targets: unresolved_vote_targets.clone(),
                relay,
            });
        } else {
            late_vote_receiver = Some(receiver);
        }
        outcomes
    } else {
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(targets.len());
            for target in &targets {
                let target = target.clone();
                let vote_file = vote_dir.join(format!("{target}.block_vote.json"));
                let request = prepare_request.clone();
                let timeout_ms = options.timeout_ms;
                let send_retries = options.send_retries;
                let retry_backoff_ms = options.retry_backoff_ms;

                handles.push(scope.spawn(move || {
                    let vote_request_start = Instant::now();
                    let result = transport_block_vote_request_with_retries(
                        &request,
                        target.clone(),
                        &vote_file,
                        timeout_ms,
                        send_retries,
                        retry_backoff_ms,
                        None,
                    );
                    TransportPeerVoteRequestOutcome {
                        target,
                        vote_file,
                        duration_ms: monotonic_elapsed_ms(vote_request_start),
                        result,
                    }
                }));
            }
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .map_err(|_| "peer block vote request thread panicked".to_string())
                })
                .collect::<Result<Vec<_>, String>>()
        })?
    };
    let (local_vote, local_consensus_v2_prepare_vote, local_vote_ms) =
        local_vote_handle
            .join()
            .map_err(|_| "peer certified batch round local vote thread panicked".to_string())??;
    if local_vote
        .as_ref()
        .is_some_and(|v| v.vote.validator != local_status.node_id)
    {
        return Err("local vote validator differs from source".into());
    }
    let proposer_vote_id = local_vote
        .as_ref()
        .map(|v| v.vote.vote_id.clone())
        .or_else(|| {
            local_consensus_v2_prepare_vote
                .as_ref()
                .map(profile_vote_observation_id)
        })
        .ok_or("missing proposer vote")?;
    let mut consensus_v2_prepare_votes = local_consensus_v2_prepare_vote
        .into_iter()
        .collect::<Vec<_>>();
    let mut vote_observations = BTreeMap::new();
    for outcome in vote_request_outcomes {
        vote_observations.insert(
            outcome.target.clone(),
            observe_block_vote_request(&outcome.target, &outcome.result, outcome.duration_ms),
        );
        let request = match outcome.result {
            Ok(request) => request,
            Err(error) => {
                vote_request_timings.push(TransportPeerTargetTimingReport {
                    target: outcome.target.clone(),
                    duration_ms: outcome.duration_ms,
                    result: "failed".to_string(),
                    vote_request_breakdown: None,
                    storage: None,
                    transactional_work: None,
                    storage_work: None,
                });
                if quorum_early_vote_collection {
                    vote_request_failures.push(TransportPeerFailureReport {
                        to: outcome.target,
                        error,
                    });
                    continue;
                }
                return Err(error);
            }
        };
        if request.response.voter() != Some(outcome.target.as_str()) {
            let error = format!(
                "remote vote validator `{}` did not match expected `{}`",
                request.response.voter().unwrap_or("missing"),
                outcome.target
            );
            vote_request_timings.push(TransportPeerTargetTimingReport {
                target: outcome.target.clone(),
                duration_ms: outcome.duration_ms,
                result: "invalid".to_string(),
                vote_request_breakdown: Some(request.timings.clone()),
                storage: None,
                transactional_work: None,
                storage_work: None,
            });
            if quorum_early_vote_collection {
                vote_request_failures.push(TransportPeerFailureReport {
                    to: outcome.target,
                    error,
                });
                continue;
            }
            return Err(error);
        }
        if consensus_v2_active {
            let vote = request.response.consensus_v2_vote.clone().ok_or_else(|| {
                format!(
                    "remote validator `{}` omitted consensus v2 prepare vote",
                    outcome.target
                )
            })?;
            consensus_v2_prepare_votes.push(vote);
        }
        vote_request_timings.push(TransportPeerTargetTimingReport {
            target: outcome.target.clone(),
            duration_ms: outcome.duration_ms,
            result: "ok".to_string(),
            vote_request_breakdown: Some(request.timings.clone()),
            storage: None,
            transactional_work: None,
            storage_work: None,
        });
        if !profile {
            remote_vote_files.push(outcome.vote_file);
        }
        prepared_targets.push(outcome.target);
        vote_requests.push(request);
    }
    let vote_requests_ms = monotonic_elapsed_ms(vote_requests_start);
    let mut vote_files = Vec::with_capacity(vote_requests.len() + 1);
    if !profile {
        vote_files.push(local_vote_file.clone());
    }
    vote_files.extend(remote_vote_files);

    let certificate_start = Instant::now();
    let legacy_certificate_start = Instant::now();
    let mut verified_certificate = if genesis.validator_profile.is_some() {
        None
    } else {
        Some(
            aggregate_prevalidated_verified_block_certificate(
                BlockCertificateOptions {
                    data_dir: options.data_dir.clone(),
                    verify_block_log: false,
                    batch_file: Some(options.batch_file.clone()),
                    proposal_file: Some(proposal_file.clone()),
                    timeout_certificate_file: options.timeout_certificate_file.clone(),
                    block_height: Some(proposal.block_height),
                    vote_files: vote_files.clone(),
                    certificate_file: certificate_file.clone(),
                },
                &proposal,
                &prevalidated_unsigned_proposal,
            )
            .map_err(|error| format!("peer certified batch round certificate failed: {error}"))?,
        )
    };
    let legacy_certificate_ms = monotonic_elapsed_ms(legacy_certificate_start);
    let mut consensus_v2_prepare_qc_ms = 0.0;
    let mut consensus_v2_precommit_votes_ms = 0.0;
    let mut consensus_v2_precommit_qc_ms = 0.0;
    let mut consensus_v2_commit_assembly_ms = 0.0;
    let mut consensus_v2_commit_attach_write_ms = 0.0;
    if let Some(consensus_v2_proposal) = consensus_v2_proposal.as_ref() {
        let stage_start = Instant::now();
        let committee = vote_round
            .committee
            .as_ref()
            .ok_or("missing vote committee")?;
        let prepare_qc = committee
            .certify(
                consensus_v2_proposal.round,
                postfiat_types::ConsensusV2Phase::Prepare,
                Some(consensus_v2_proposal.block.clone()),
                consensus_v2_prepare_votes,
            )
            .map_err(|error| format!("consensus v2 prepare QC failed: {error}"))?;
        consensus_v2_prepare_qc_ms = monotonic_elapsed_ms(stage_start);
        let stage_start = Instant::now();
        let precommit_votes = collect_consensus_v2_precommit_votes(
            &options,
            vote_round.clone(),
            &proposal,
            consensus_v2_proposal,
            consensus_v2_timeout_certificate.as_ref(),
            &prepare_qc,
            &proposal_file,
            &vote_dir,
            &prepared_targets,
            late_prepare_outcomes,
            &local_status,
            receipt_path_marks.as_mut(),
        )?;
        drop(collecting);
        consensus_v2_precommit_votes_ms = monotonic_elapsed_ms(stage_start);
        let stage_start = Instant::now();
        let precommit_qc = committee
            .certify(
                consensus_v2_proposal.round,
                postfiat_types::ConsensusV2Phase::Precommit,
                Some(consensus_v2_proposal.block.clone()),
                precommit_votes,
            )
            .map_err(|error| format!("consensus v2 precommit QC failed: {error}"))?;
        consensus_v2_precommit_qc_ms = monotonic_elapsed_ms(stage_start);
        let stage_start = Instant::now();
        let commit = committee
            .assemble(
                &proposal,
                consensus_v2_proposal.clone(),
                consensus_v2_timeout_certificate.clone(),
                prepare_qc,
                precommit_qc,
            )
            .map_err(|error| format!("consensus v2 commit assembly failed: {error}"))?;
        consensus_v2_commit_assembly_ms = monotonic_elapsed_ms(stage_start);
        let stage_start = Instant::now();
        let finalized = match verified_certificate {
            Some(certificate) => {
                certificate.attach_consensus_v2_commit(&options.data_dir, &proposal, commit)
            }
            None => VerifiedBlockCertificateFile::from_profile_commit(
                &options.data_dir,
                &proposal,
                commit,
            ),
        }
        .map_err(|error| format!("consensus v2 certificate attachment failed: {error}"))?;
        write_consensus_v2_block_certificate_file(
            &certificate_file,
            finalized.as_block_certificate_file(),
        )
        .map_err(|error| format!("consensus v2 certificate write failed: {error}"))?;
        verified_certificate = Some(finalized);
        consensus_v2_commit_attach_write_ms = monotonic_elapsed_ms(stage_start);
    }
    let verified_certificate =
        verified_certificate.ok_or("profile round requires finality commit")?;
    let certificate = verified_certificate.as_block_certificate_file().clone();
    if certificate.certificate.votes.len() < certificate.certificate.quorum {
        return Err("peer certified batch round certificate below quorum".to_string());
    }
    if !options.allow_peer_failures
        && !options.quorum_early_full_propagation
        && certificate.certificate.votes.len() != certificate.certificate.validators.len()
    {
        return Err("peer certified batch round certificate vote count mismatch".to_string());
    }
    let proposal_hash = certificate.proposal_hash.clone().ok_or_else(|| {
        "peer certified batch round certificate did not carry proposal hash".to_string()
    })?;
    let certified_unix_ms = receipt_path_marks
        .as_mut()
        .map(|marks| marks.certified(round_start));
    if options.require_local_proposer {
        crate::validator_loop::trace_hop(
            &options.data_dir,
            &local_status.node_id,
            "certified",
            serde_json::json!({
                "height": proposal.block_height, "view": proposal.view,
                "batch_id": proposal.batch_id, "certified_ms": certified_unix_ms.unwrap_or_else(crate::validator_loop::unix_ms)
            }),
        );
    }
    let certification = BatchCertificateRoundReport {
        schema: "postfiat.batch_certificate_round.v1".to_string(),
        chain_id: certificate.chain_id.clone(),
        genesis_hash: certificate.genesis_hash.clone(),
        protocol_version: certificate.protocol_version,
        batch_kind: proposal.batch_kind.clone(),
        batch_id: proposal.batch_id.clone(),
        block_height: proposal.block_height,
        view: proposal.view,
        proposal_hash,
        certificate_id: certificate.certificate_id.clone(),
        validators: certificate.certificate.validators.clone(),
        vote_count: certificate.certificate.votes.len(),
        proposal_file: proposal_file.display().to_string(),
        certificate_file: certificate_file.display().to_string(),
        vote_dir: vote_dir.display().to_string(),
        vote_files: vote_files
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
        private_key_policy: CertificateRoundPrivateKeyPolicy {
            split_key_files: true,
            private_key_material_redacted: true,
        },
        round_ok: true,
    };
    let certificate_ms = monotonic_elapsed_ms(certificate_start);

    let unresolved_vote_target_set = unresolved_vote_targets
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    let certified_send_targets = certified_send_targets_for_round(
        &local_status,
        &targets,
        &unresolved_vote_target_set,
        options.quorum_early_full_propagation,
        options.local_apply_before_certified_send,
    );
    let skipped_certified_send_targets = if options.quorum_early_full_propagation {
        Vec::new()
    } else {
        unresolved_vote_targets.clone()
    };
    let mut durable_job_files = BTreeMap::new();
    let mut enqueue_failures = BTreeMap::<String, String>::new();
    let expected_block_hash = if options.local_apply_before_certified_send {
        let block_hash =
            durable_certified_send_expected_block_hash(&topology, &proposal, &certificate)?;
        if certificate
            .block_hash
            .as_ref()
            .is_some_and(|certificate_hash| certificate_hash != &block_hash)
        {
            return Err(
                "certified block hash conflicts with deterministic proposal evidence".to_string(),
            );
        }
        // The block is certified: enqueue durable outbox jobs for all peers
        // in parallel (sharing one batch/certificate read+hash and one final
        // outbox directory fsync) BEFORE local_apply begins. A per-peer
        // bookkeeping failure (the outbox bound, say) must not stop local
        // apply: that peer misses one push and pulls the block instead.
        let durable_delivery_jobs_start = receipt_path_marks
            .as_ref()
            .map(|_| receipt_path_timers::now());
        for (target, result) in enqueue_durable_certified_send_jobs_batch(
            &options.data_dir,
            &topology,
            &local_status.node_id,
            &certified_send_targets,
            &certification.batch_kind,
            certification.block_height,
            &certification.certificate_id,
            &block_hash,
            &proposal.state_root,
            &options.batch_file,
            &certificate_file,
            options.timeout_ms,
            options.send_retries,
            options.retry_backoff_ms,
        ) {
            match result {
                Ok(job_file) => {
                    durable_job_files.insert(target, job_file);
                }
                Err(error) => {
                    eprintln!(
                        "WARN certified block {} not queued for `{target}`: {error}",
                        certification.block_height
                    );
                    enqueue_failures.insert(target, error);
                }
            }
        }
        if let (Some(marks), Some(start)) =
            (receipt_path_marks.as_mut(), durable_delivery_jobs_start)
        {
            marks.durable_delivery_jobs_written(
                start,
                durable_job_files.len(),
                enqueue_failures.len(),
            );
        }
        Some(block_hash)
    } else {
        None
    };
    let mut local_receipts = None;
    let mut local_state = None;
    let mut local_apply_ms = 0.0;
    let mut post_apply_status_ms = 0.0;
    let mut local_commit_publish_ms = 0.0;
    let mut client_visible_finality_ms = 0.0;
    let mut local_apply_breakdown = None;
    if options.local_apply_before_certified_send {
        let local_apply_start = Instant::now();
        let apply_result = local_apply_test_fault(certification.block_height)
            .and_then(|()| {
                apply_transport_batch_with_verified_certificate_with_timings(
                    &options.data_dir,
                    &certification.batch_kind,
                    options.batch_file.clone(),
                    certificate_file.clone(),
                    verified_certificate.clone(),
                )
            })
            .map_err(|error| {
                // The block is certified: the peers voted for it and none has
                // it yet. Deliver it before failing, so that they apply it and
                // this node takes it back by catch-up. Otherwise the only
                // other copy is the durable outbox job, which only the CLI
                // resumes, and the height stays stranded until then.
                let delivered = certified_send_targets
                    .iter()
                    .filter(|target| {
                        transport_batch_send_with_retries(
                            options.data_dir.clone(),
                            options.topology_file.clone(),
                            (*target).clone(),
                            Some(certification.batch_kind.clone()),
                            options.batch_file.clone(),
                            Some(certificate_file.clone()),
                            options.timeout_ms,
                            options.send_retries,
                            options.retry_backoff_ms,
                        )
                        .is_ok()
                    })
                    .count();
                format!(
                    "peer certified batch round local apply failed: {error}; certified block {} delivered to {delivered} of {} peers",
                    certification.block_height,
                    certified_send_targets.len()
                )
            })?;
        local_apply_ms = monotonic_elapsed_ms(local_apply_start);
        local_apply_breakdown = apply_result.local_apply_breakdown;

        let post_apply_status_start = Instant::now();
        // Identity and tip only: the read summary this apply just wrote.
        let local_state_status = postfiat_node::read_status(NodeOptions {
            data_dir: options.data_dir.clone(),
        })
        .map_err(|error| format!("peer certified batch round post-apply status failed: {error}"))?;
        validate_status_matches_topology(&local_state_status, &topology)?;
        if expected_block_hash.as_deref() != Some(local_state_status.block_tip_hash.as_str())
            || proposal.state_root != local_state_status.state_root
        {
            return Err(
                "peer certified batch round local apply conflicts with durable expected hash/root"
                    .to_string(),
            );
        }
        local_state = Some(transport_hello(&topology, &local_state_status));
        post_apply_status_ms = monotonic_elapsed_ms(post_apply_status_start);

        let local_commit_publish_start = Instant::now();
        publish_processed_batch_commit(
            &options.batch_file,
            &certificate_file,
            options.commit_processed_dir.as_deref(),
        )?;
        local_commit_publish_ms = monotonic_elapsed_ms(local_commit_publish_start);
        client_visible_finality_ms = monotonic_elapsed_ms(round_start);
        local_receipts = Some(apply_result.receipts);
    }
    let mut sends = Vec::with_capacity(targets.len());
    let mut send_failures = Vec::new();
    let mut certified_send_timings = Vec::with_capacity(targets.len());
    let mut deferred_certified_send_jobs = Vec::new();
    let certified_sends_start = Instant::now();
    if options.defer_certified_sends {
        for target in &certified_send_targets {
            let send_start = Instant::now();
            if let Some(error) = enqueue_failures.get(target) {
                send_failures.push(TransportPeerFailureReport {
                    to: target.clone(),
                    error: format!("certified send not queued: {error}"),
                });
                // Even when the durable outbox is full, attempt a best-effort
                // non-durable background send from a stable copy of the batch
                // and certificate so peers still receive the certified block.
                let fallback_dir = options
                    .data_dir
                    .join("certified-send-fallback")
                    .join(format!(
                        "h{}-{}-{}",
                        certification.block_height,
                        transport_artifact_component(target),
                        std::process::id()
                    ));
                if std::fs::create_dir_all(&fallback_dir).is_ok() {
                    let fallback_batch = fallback_dir.join("batch.json");
                    let fallback_cert = fallback_dir.join("certificate.json");
                    if std::fs::copy(&options.batch_file, &fallback_batch).is_ok()
                        && std::fs::copy(&certificate_file, &fallback_cert).is_ok()
                    {
                        let data_dir = options.data_dir.clone();
                        let topology_file = options.topology_file.clone();
                        let target_id = target.clone();
                        let batch_kind = Some(certification.batch_kind.clone());
                        let timeout_ms = options.timeout_ms;
                        let send_retries = options.send_retries;
                        let retry_backoff_ms = options.retry_backoff_ms;
                        let _ = std::thread::Builder::new()
                            .name(format!(
                                "certified-send-fallback-{}",
                                transport_artifact_component(target)
                            ))
                            .spawn(move || {
                                let _ = transport_batch_send_with_retries(
                                    data_dir,
                                    topology_file,
                                    target_id,
                                    batch_kind,
                                    fallback_batch,
                                    Some(fallback_cert),
                                    timeout_ms,
                                    send_retries,
                                    retry_backoff_ms,
                                );
                                let _ = std::fs::remove_dir_all(&fallback_dir);
                            });
                    } else {
                        let _ = std::fs::remove_dir_all(&fallback_dir);
                    }
                }
                continue;
            }
            let job_file = durable_job_files.get(target).ok_or_else(|| {
                format!("durable certified send job missing for target `{target}`")
            })?;
            match spawn_deferred_certified_batch_send(
                job_file,
                &options.data_dir,
                &options.topology_file,
            ) {
                Ok(job) => {
                    certified_send_timings.push(TransportPeerTargetTimingReport {
                        target: target.clone(),
                        duration_ms: monotonic_elapsed_ms(send_start),
                        result: "deferred".to_string(),
                        vote_request_breakdown: None,
                        storage: None,
                        transactional_work: None,
                        storage_work: None,
                    });
                    deferred_certified_send_jobs.push(job);
                }
                Err(error) => {
                    certified_send_timings.push(TransportPeerTargetTimingReport {
                        target: target.clone(),
                        duration_ms: monotonic_elapsed_ms(send_start),
                        result: "failed".to_string(),
                        vote_request_breakdown: None,
                        storage: None,
                        transactional_work: None,
                        storage_work: None,
                    });
                    send_failures.push(TransportPeerFailureReport {
                        to: target.clone(),
                        error,
                    });
                }
            }
        }
    } else {
        let send_outcomes = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(certified_send_targets.len());
            for target in certified_send_targets.clone() {
                let data_dir = options.data_dir.clone();
                let topology_file = options.topology_file.clone();
                let batch_kind = Some(certification.batch_kind.clone());
                let batch_file = options.batch_file.clone();
                let certificate_file = certificate_file.clone();
                let timeout_ms = options.timeout_ms;
                let send_retries = options.send_retries;
                let retry_backoff_ms = options.retry_backoff_ms;
                let durable_job_file = durable_job_files.get(&target).cloned();
                handles.push(scope.spawn(move || {
                    let send_start = Instant::now();
                    let result = match durable_job_file {
                        Some(job_file) => send_durable_certified_send_job_exclusive(
                            &job_file,
                            &data_dir,
                            &topology_file,
                        ),
                        None => transport_batch_send_with_retries(
                            data_dir,
                            topology_file,
                            target.clone(),
                            batch_kind,
                            batch_file,
                            Some(certificate_file),
                            timeout_ms,
                            send_retries,
                            retry_backoff_ms,
                        ),
                    };
                    TransportPeerBatchSendOutcome {
                        target,
                        duration_ms: monotonic_elapsed_ms(send_start),
                        result,
                    }
                }));
            }
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .map_err(|_| "certified batch send thread panicked".to_string())
                })
                .collect::<Result<Vec<_>, String>>()
        })?;
        for outcome in send_outcomes {
            match outcome.result {
                Ok(send) => {
                    certified_send_timings.push(TransportPeerTargetTimingReport {
                        target: outcome.target,
                        duration_ms: outcome.duration_ms,
                        result: "ok".to_string(),
                        vote_request_breakdown: None,
                        storage: send.ack.storage.clone(),
                        transactional_work: send.ack.transactional_work,
                        storage_work: send.ack.storage_work.clone(),
                    });
                    sends.push(send);
                }
                Err(error) => {
                    certified_send_timings.push(TransportPeerTargetTimingReport {
                        target: outcome.target.clone(),
                        duration_ms: outcome.duration_ms,
                        result: "failed".to_string(),
                        vote_request_breakdown: None,
                        storage: None,
                        transactional_work: None,
                        storage_work: None,
                    });
                    if options.allow_peer_failures || options.local_apply_before_certified_send {
                        send_failures.push(TransportPeerFailureReport {
                            to: outcome.target,
                            error,
                        });
                        continue;
                    }
                    return Err(error);
                }
            }
        }
    }
    let certified_sends_ms = monotonic_elapsed_ms(certified_sends_start);

    // The proposer is never a certified-send target: it applies here, through
    // the store lease this round holds.
    if !options.local_apply_before_certified_send {
        let local_apply_start = Instant::now();
        let apply_result = apply_transport_batch_with_verified_certificate_with_timings(
            &options.data_dir,
            &certification.batch_kind,
            options.batch_file.clone(),
            certificate_file.clone(),
            verified_certificate,
        )
        .map_err(|error| format!("peer certified batch round local apply failed: {error}"))?;
        local_apply_ms = monotonic_elapsed_ms(local_apply_start);
        local_apply_breakdown = apply_result.local_apply_breakdown;

        let post_apply_status_start = Instant::now();
        // Identity and tip only: the read summary this apply just wrote.
        let local_state_status = postfiat_node::read_status(NodeOptions {
            data_dir: options.data_dir.clone(),
        })
        .map_err(|error| format!("peer certified batch round post-apply status failed: {error}"))?;
        validate_status_matches_topology(&local_state_status, &topology)?;
        local_state = Some(transport_hello(&topology, &local_state_status));
        post_apply_status_ms = monotonic_elapsed_ms(post_apply_status_start);
        client_visible_finality_ms = monotonic_elapsed_ms(round_start);
        local_receipts = Some(apply_result.receipts);
    }
    let local_receipts = local_receipts
        .ok_or_else(|| "peer certified batch round did not apply locally".to_string())?;
    let local_state =
        local_state.ok_or_else(|| "peer certified batch round missing local state".to_string())?;

    // Deferred certified-send maintenance: migration, reconciliation,
    // compaction, and pruning run after client-visible finality so retention
    // bookkeeping never delays proposal or finality. The elapsed time and
    // work counters merge into this round's outbox telemetry below, keeping
    // the coverage and certified-send work gates byte-identical in shape.
    let outbox_maintenance_start = Instant::now();
    let outbox_maintenance = compact_completed_with_index(&options.data_dir).map_err(|error| {
        format!("peer certified batch round outbox maintenance failed: {error}")
    })?;
    let outbox_maintenance_ms = monotonic_elapsed_ms(outbox_maintenance_start);

    // SCT-08 item 4: after the block and its receipts are durable, keep each
    // requested validator's vote outcome from a background writer (preserving
    // the full `options.timeout_ms` late-vote window without stalling `round_ms`).
    let block_vote_record = if local_state.block_height == certification.block_height
        && local_state.block_tip_hash != "genesis"
    {
        record_round_block_votes(RoundBlockVoteRecordInput {
            data_dir: options.data_dir.clone(),
            chain_id: certification.chain_id.clone(),
            block_height: certification.block_height,
            view: certification.view,
            block_hash: local_state.block_tip_hash.clone(),
            certificate_id: certification.certificate_id.clone(),
            proposer: local_status.node_id.clone(),
            proposer_vote_id,
            quorum: certificate.certificate.quorum,
            required_remote_vote_count,
            requested_peers: targets.clone(),
            round_deadline_ms: options.timeout_ms,
            deadline: vote_requests_start + Duration::from_millis(options.timeout_ms),
            observations: vote_observations,
            late_vote_receiver,
        })
    } else {
        "not_recorded:local_apply_missing".to_string()
    };

    let local_hot_finality = transport_hot_finality_reports(
        &topology,
        &proposal,
        &certificate,
        &local_receipts,
        &local_state,
    )?;

    let verification_start = Instant::now();
    let local_receipt_count = local_receipts.len() as u64;
    let local_accepted_count = local_receipts
        .iter()
        .filter(|receipt| receipt.accepted)
        .count() as u64;
    let local_rejected_count = local_receipt_count.saturating_sub(local_accepted_count);
    let local_apply_verified = (local_receipt_count > 0
        || committed_engine_heartbeat(&options.data_dir, &certification, &local_state)?)
        && local_rejected_count == 0
        && local_state.block_height == certification.block_height
        && local_state.block_tip_hash != "genesis";
    let all_vote_requests_verified = vote_requests
        .iter()
        .all(|request| request.verified && request.response.verified);
    let vote_request_failures_allowed = vote_request_failures.is_empty()
        || options.allow_peer_failures
        || options.quorum_early_full_propagation;
    let successful_sends_verified = sends.iter().all(|send| {
        send.verified
            && send.sent.certificate_attached
            && send.ack.certificate_attached
            && send.sent.message_id == send.ack.message_id
            && send.sent.payload_hash == send.ack.payload_hash
            && send.ack.applied
            && send.ack.rejected_count == 0
            && send.ack.state.block_height == certification.block_height
            && send.ack.state.block_tip_hash != "genesis"
    });
    let all_sends_verified = !options.defer_certified_sends
        && send_failures.is_empty()
        && sends.len() == certified_send_targets.len()
        && successful_sends_verified;
    let certified_send_outcomes_acceptable = certified_send_outcomes_are_acceptable(
        sends.len(),
        send_failures.len(),
        certified_send_targets.len(),
        successful_sends_verified,
        options.allow_peer_failures,
        options.local_apply_before_certified_send,
        options.defer_certified_sends,
    );
    let certified_apply_count = if options.defer_certified_sends {
        1
    } else {
        sends.len().saturating_add(1)
    };
    let retry_vote_request_count = vote_requests
        .iter()
        .filter(|request| request.attempts > 1)
        .count() as u64;
    let retry_vote_request_error_count = vote_requests
        .iter()
        .map(|request| request.retry_errors.len() as u64)
        .sum();
    let retry_send_count = sends.iter().filter(|send| send.attempts > 1).count() as u64;
    let retry_error_count = sends
        .iter()
        .map(|send| send.retry_errors.len() as u64)
        .sum();
    let remote_vote_count = vote_requests.len() as u64;
    let failed_vote_request_count = vote_request_failures.len() as u64;
    let failed_send_count = send_failures.len() as u64;
    let round_ok = certification.round_ok
        && all_vote_requests_verified
        && vote_request_failures_allowed
        && certified_send_outcomes_acceptable
        && local_apply_verified
        && certification.vote_count >= certificate.certificate.quorum
        && (options.allow_peer_failures
            || options.quorum_early_full_propagation
            || certification.vote_count == certification.validators.len())
        && (!options.allow_peer_failures
            || certified_apply_count >= certificate.certificate.quorum)
        && (!(options.quorum_early_full_propagation || options.local_apply_before_certified_send)
            || certified_apply_count == certified_send_targets.len().saturating_add(1))
        && remote_vote_count + 1 == certification.vote_count as u64;
    let verification_ms = monotonic_elapsed_ms(verification_start);
    let mut timings = TransportPeerCertifiedBatchRoundTimingsReport {
        total_ms: monotonic_elapsed_ms(round_start),
        outbox_resume_node_id: local_status.node_id.clone(),
        outbox_resume_ms: resumed_delivery.outbox_resume_ms + outbox_maintenance_ms,
        outbox_tombstones_validated: resumed_delivery.work.tombstones_validated
            + outbox_maintenance.work.tombstones_validated,
        outbox_files_read: resumed_delivery.work.files_read + outbox_maintenance.work.files_read,
        outbox_bytes_hashed: resumed_delivery.work.bytes_hashed
            + outbox_maintenance.work.bytes_hashed,
        outbox_index_files_read: resumed_delivery.work.index_files_read
            + outbox_maintenance.work.index_files_read,
        outbox_index_bytes_read: resumed_delivery.work.index_bytes_read
            + outbox_maintenance.work.index_bytes_read,
        outbox_completed_entries_enumerated: resumed_delivery.work.completed_entries_enumerated
            + outbox_maintenance.work.completed_entries_enumerated,
        outbox_jobs_compacted: resumed_delivery.work.jobs_compacted
            + outbox_maintenance.work.jobs_compacted,
        outbox_jobs_pruned: resumed_delivery.work.jobs_pruned + outbox_maintenance.work.jobs_pruned,
        outbox_index_migration_performed: resumed_delivery.work.index_migration_performed
            || outbox_maintenance.work.index_migration_performed,
        outbox_compaction_ms: resumed_delivery.work.compaction_ms
            + outbox_maintenance.work.compaction_ms,
        outbox_validation_ms: resumed_delivery.work.validation_ms
            + outbox_maintenance.work.validation_ms,
        outbox_prune_ms: resumed_delivery.work.prune_ms + outbox_maintenance.work.prune_ms,
        shielded_verifier_prewarm,
        setup_ms,
        proposal_ms,
        target_selection_ms,
        local_vote_ms,
        vote_requests_ms,
        certificate_ms,
        legacy_certificate_ms,
        consensus_v2_prepare_qc_ms,
        consensus_v2_precommit_votes_ms,
        consensus_v2_precommit_qc_ms,
        consensus_v2_commit_assembly_ms,
        consensus_v2_commit_attach_write_ms,
        certified_sends_ms,
        local_apply_ms,
        post_apply_status_ms,
        local_commit_publish_ms,
        client_visible_finality_ms,
        verification_ms,
        proposal_breakdown: Some(proposal_breakdown),
        local_apply_breakdown,
        vote_request_targets: vote_request_timings,
        certified_send_targets: certified_send_timings,
        receipt_path: None,
    };
    let receipt_path = receipt_path_marks.map(|marks| marks.finish(&timings));
    timings.receipt_path = receipt_path;

    Ok(TransportPeerCertifiedBatchRoundReport {
        schema: "postfiat-transport-peer-certified-batch-round-v1".to_string(),
        from: local_status.node_id,
        topology_id: topology.topology_id,
        peer_count: sends.len(),
        target_peer_count,
        batch_file: options.batch_file.display().to_string(),
        artifact_dir: options.artifact_dir.display().to_string(),
        proposal_signed: proposal.signature.is_some(),
        proposal_signature_signer: proposal
            .signature
            .as_ref()
            .map(|signature| signature.signer.clone()),
        proposal_proposer: proposal.proposer.clone(),
        require_local_proposer: options.require_local_proposer,
        require_signed_proposal: options.require_signed_proposal,
        allow_peer_failures: options.allow_peer_failures,
        quorum_early_full_propagation: options.quorum_early_full_propagation,
        local_apply_before_certified_send: options.local_apply_before_certified_send,
        certified_sends_deferred: options.defer_certified_sends,
        deferred_certified_send_jobs,
        block_vote_record,
        certification,
        local_vote_file: if profile {
            String::new()
        } else {
            local_vote_file.display().to_string()
        },
        vote_requests,
        vote_request_failures,
        unresolved_vote_targets,
        sends,
        send_failures,
        skipped_certified_send_targets,
        send_retries: options.send_retries,
        retry_backoff_ms: options.retry_backoff_ms,
        vote_request_quorum,
        required_remote_vote_count,
        vote_request_quorum_early,
        retry_vote_request_count,
        retry_vote_request_error_count,
        retry_send_count,
        retry_error_count,
        remote_vote_count,
        failed_vote_request_count,
        failed_send_count,
        local_receipt_count,
        local_accepted_count,
        local_rejected_count,
        local_hot_finality,
        local_apply_verified,
        local_state,
        timings,
        all_vote_requests_verified,
        all_sends_verified,
        round_ok,
    })
}

pub(super) fn transport_peer_certified_mempool_round(
    options: TransportPeerCertifiedMempoolRoundOptions,
) -> Result<TransportPeerCertifiedMempoolRoundReport, String> {
    let mempool_round_start = Instant::now();
    if options.max_transactions == 0 {
        return Err("--max-transactions must be greater than zero".to_string());
    }
    if options.signed_transfer_file.is_some() && options.signed_transfer_json.is_some() {
        return Err("use only one of --signed-transfer-file or signed_transfer_json".to_string());
    }
    let supplied_inputs = [
        options.signed_transfer_file.is_some(),
        options.signed_transfer_json.is_some(),
        options.signed_payment_v2_json.is_some(),
        options.signed_asset_transaction_json.is_some(),
        options.signed_atomic_swap_transaction_json.is_some(),
        options.signed_escrow_transaction_json.is_some(),
    ]
    .into_iter()
    .filter(|supplied| *supplied)
    .count();
    if supplied_inputs > 1 {
        return Err(
            "use only one of --signed-transfer-file, signed_transfer_json, signed_payment_v2_json, signed_asset_transaction_json, signed_atomic_swap_transaction_json, or signed_escrow_transaction_json"
                .to_string(),
        );
    }
    if let Some(required_parent) = options.required_parent.as_ref() {
        let observed = status(NodeOptions {
            data_dir: options.data_dir.clone(),
        })
        .map_err(|error| format!("peer certified mempool parent status failed: {error}"))?;
        if observed.block_height != required_parent.height
            || observed.block_tip_hash != required_parent.block_hash
            || observed.state_root != required_parent.state_root
        {
            return Err(format!(
                "peer certified mempool required parent mismatch before admission: expected height {} hash {} root {}, observed height {} hash {} root {}",
                required_parent.height,
                required_parent.block_hash,
                required_parent.state_root,
                observed.block_height,
                observed.block_tip_hash,
                observed.state_root,
            ));
        }
    }
    std::fs::create_dir_all(&options.artifact_dir).map_err(|error| {
        format!(
            "peer certified mempool round artifact directory create `{}` failed: {error}",
            options.artifact_dir.display()
        )
    })?;
    let mut submitted_tx_id = None;
    let mut mempool_submit_ms = 0.0;
    if let Some(signed_transfer_file) = &options.signed_transfer_file {
        let mempool_submit_start = Instant::now();
        let entry = submit_signed_transfer_to_mempool(SignedTransferSubmitOptions {
            data_dir: options.data_dir.clone(),
            transfer_file: signed_transfer_file.clone(),
        })
        .map_err(|error| {
            format!(
                "peer certified mempool round signed transfer submit `{}` failed: {error}",
                signed_transfer_file.display()
            )
        })?;
        mempool_submit_ms = monotonic_elapsed_ms(mempool_submit_start);
        submitted_tx_id = Some(entry.tx_id);
    }
    if let Some(signed_asset_transaction_json) = &options.signed_asset_transaction_json {
        let mempool_submit_start = Instant::now();
        let entry = submit_signed_asset_transaction_json_to_mempool(
            SignedAssetTransactionJsonSubmitOptions {
                data_dir: options.data_dir.clone(),
                signed_asset_transaction_json: signed_asset_transaction_json.clone(),
            },
        )
        .map_err(|error| {
            format!(
                "peer certified mempool round signed asset transaction JSON submit failed: {error}"
            )
        })?;
        mempool_submit_ms = monotonic_elapsed_ms(mempool_submit_start);
        submitted_tx_id = Some(entry.tx_id);
    }
    if let Some(signed_atomic_swap_transaction_json) = &options.signed_atomic_swap_transaction_json
    {
        let mempool_submit_start = Instant::now();
        let entry = submit_signed_atomic_swap_transaction_json_to_mempool(
            SignedAtomicSwapTransactionJsonSubmitOptions {
                data_dir: options.data_dir.clone(),
                signed_atomic_swap_transaction_json: signed_atomic_swap_transaction_json.clone(),
            },
        )
        .map_err(|error| {
            format!(
                "peer certified mempool round signed atomic swap transaction JSON submit failed: {error}"
            )
        })?;
        mempool_submit_ms = monotonic_elapsed_ms(mempool_submit_start);
        submitted_tx_id = Some(entry.tx_id);
    }
    if let Some(signed_escrow_transaction_json) = &options.signed_escrow_transaction_json {
        let mempool_submit_start = Instant::now();
        let entry = submit_signed_escrow_transaction_json_to_mempool(
            SignedEscrowTransactionJsonSubmitOptions {
                data_dir: options.data_dir.clone(),
                signed_escrow_transaction_json: signed_escrow_transaction_json.clone(),
            },
        )
        .map_err(|error| {
            format!(
                "peer certified mempool round signed escrow transaction JSON submit failed: {error}"
            )
        })?;
        mempool_submit_ms = monotonic_elapsed_ms(mempool_submit_start);
        submitted_tx_id = Some(entry.tx_id);
    }
    if let Some(signed_transfer_json) = &options.signed_transfer_json {
        let mempool_submit_start = Instant::now();
        let entry = submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: options.data_dir.clone(),
            signed_transfer_json: signed_transfer_json.clone(),
        })
        .map_err(|error| {
            format!("peer certified mempool round signed transfer JSON submit failed: {error}")
        })?;
        mempool_submit_ms = monotonic_elapsed_ms(mempool_submit_start);
        submitted_tx_id = Some(entry.tx_id);
    }
    if let Some(signed_payment_v2_json) = &options.signed_payment_v2_json {
        let mempool_submit_start = Instant::now();
        let entry = submit_signed_payment_v2_json_to_mempool(SignedPaymentV2JsonSubmitOptions {
            data_dir: options.data_dir.clone(),
            signed_payment_v2_json: signed_payment_v2_json.clone(),
        })
        .map_err(|error| {
            format!("peer certified mempool round signed payment_v2 JSON submit failed: {error}")
        })?;
        mempool_submit_ms = monotonic_elapsed_ms(mempool_submit_start);
        submitted_tx_id = Some(entry.tx_id);
    }
    let batch_file = options.artifact_dir.join("mempool-batch.json");
    let mempool_batch_start = Instant::now();
    if options.signed_atomic_swap_transaction_json.is_some() {
        let tx_id = submitted_tx_id.clone().ok_or_else(|| {
            "peer certified mempool round atomic submit did not produce a tx_id".to_string()
        })?;
        create_atomic_swap_mempool_batch_for_tx_id(AtomicSwapTargetBatchOptions {
            data_dir: options.data_dir.clone(),
            batch_file: batch_file.clone(),
            tx_id,
        })
        .map_err(|error| {
            format!("peer certified mempool round target atomic batch create failed: {error}")
        })?;
    } else {
        create_mempool_batch(MempoolBatchOptions {
            data_dir: options.data_dir.clone(),
            batch_file: batch_file.clone(),
            max_transactions: options.max_transactions,
        })
        .map_err(|error| format!("peer certified mempool round batch create failed: {error}"))?;
    }
    let mempool_batch_ms = monotonic_elapsed_ms(mempool_batch_start);

    let round_artifact_dir = options.artifact_dir.join("peer-certified-round");
    let round = transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
        data_dir: options.data_dir.clone(),
        topology_file: options.topology_file.clone(),
        batch_kind: Some("transparent".to_string()),
        batch_file: batch_file.clone(),
        key_file: options.key_file,
        proposal_key_file: options.proposal_key_file,
        require_local_proposer: options.require_local_proposer,
        require_signed_proposal: options.require_signed_proposal,
        allow_peer_failures: options.allow_peer_failures,
        quorum_early_full_propagation: options.quorum_early_full_propagation,
        artifact_dir: round_artifact_dir,
        block_height: options.block_height,
        view: options.view,
        timeout_certificate_file: options.timeout_certificate_file,
        timeout_ms: options.timeout_ms,
        send_retries: options.send_retries,
        retry_backoff_ms: options.retry_backoff_ms,
        vote_phase_deadline_ms: options.vote_phase_deadline_ms,
        local_apply_before_certified_send: options.local_apply_before_certified_send,
        defer_certified_sends: options.defer_certified_sends,
        commit_processed_dir: None,
        required_parent: options.required_parent.clone(),
    })?;
    // The round read and checked the post-apply status already; its node id
    // is the one a second full status read would return.
    Ok(TransportPeerCertifiedMempoolRoundReport {
        schema: "postfiat-transport-peer-certified-mempool-round-v1".to_string(),
        node_id: round.local_state.node_id.clone(),
        topology_id: round.topology_id.clone(),
        batch_file: batch_file.display().to_string(),
        artifact_dir: options.artifact_dir.display().to_string(),
        max_transactions: options.max_transactions,
        signed_transfer_file: options
            .signed_transfer_file
            .as_ref()
            .map(|path| path.display().to_string()),
        signed_transfer_json_supplied: options.signed_transfer_json.is_some(),
        signed_payment_v2_json_supplied: options.signed_payment_v2_json.is_some(),
        signed_asset_transaction_json_supplied: options.signed_asset_transaction_json.is_some(),
        signed_atomic_swap_transaction_json_supplied: options
            .signed_atomic_swap_transaction_json
            .is_some(),
        signed_escrow_transaction_json_supplied: options.signed_escrow_transaction_json.is_some(),
        submitted_tx_id,
        mempool_submit_ms,
        mempool_batch_ms,
        total_ms: monotonic_elapsed_ms(mempool_round_start),
        round_ok: round.round_ok,
        round,
    })
}

struct TransportLoopReadyFileGuard {
    path: PathBuf,
}

impl Drop for TransportLoopReadyFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn write_peer_certified_batch_loop_ready(
    ready_file: &Path,
    options: &TransportPeerCertifiedBatchLoopOptions,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    shielded_verifier_prewarm: &TransportShieldedVerifierPrewarmReport,
    authenticated_peer_count: usize,
    required_remote_peer_count: usize,
    processed_round_count: usize,
) -> Result<(), String> {
    let heartbeat_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "peer certified batch loop clock is before Unix epoch".to_string())?
        .as_millis()
        .try_into()
        .map_err(|_| "peer certified batch loop clock exceeds u64".to_string())?;
    let report = TransportPeerCertifiedBatchLoopReadyReport {
        schema: "postfiat-transport-peer-certified-batch-loop-ready-v2",
        node_id: local_status.node_id.clone(),
        topology_id: topology.topology_id.clone(),
        batch_kind: options
            .batch_kind
            .clone()
            .unwrap_or_else(default_transport_batch_kind),
        batch_dir: options.batch_dir.display().to_string(),
        processed_dir: options
            .processed_dir
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        artifact_root: options.artifact_root.display().to_string(),
        start_height: options.start_height,
        max_rounds: options.max_rounds,
        processed_round_count,
        poll_ms: options.poll_ms,
        idle_timeout_ms: options.idle_timeout_ms,
        require_local_proposer: options.require_local_proposer,
        require_signed_proposal: options.require_signed_proposal,
        allow_peer_failures: options.allow_peer_failures,
        quorum_early_full_propagation: options.quorum_early_full_propagation,
        local_apply_before_certified_send: options.local_apply_before_certified_send,
        defer_certified_sends: options.defer_certified_sends,
        persistent_vote_streams: persistent_vote_streams_enabled(),
        remote_proposal_routing: true,
        heartbeat_unix_ms,
        local_state: transport_hello(topology, local_status),
        authenticated_peer_count,
        required_remote_peer_count,
        authenticated_quorum: required_remote_peer_count > 0
            && authenticated_peer_count == required_remote_peer_count,
        shielded_verifier_prewarm: shielded_verifier_prewarm.clone(),
    };
    write_transport_ready_file(ready_file, &report, "peer certified batch loop")
}

pub(super) fn transport_peer_certified_batch_loop(
    options: TransportPeerCertifiedBatchLoopOptions,
) -> Result<TransportPeerCertifiedBatchLoopReport, String> {
    if options.max_rounds == 0 {
        return Err("--max-rounds must be positive".to_string());
    }
    if options.start_height == 0 {
        return Err("--start-height must be positive".to_string());
    }
    if options.poll_ms == 0 {
        return Err("--poll-ms must be positive".to_string());
    }
    std::fs::create_dir_all(&options.batch_dir).map_err(|error| {
        format!(
            "peer certified batch loop batch directory create `{}` failed: {error}",
            options.batch_dir.display()
        )
    })?;
    std::fs::create_dir_all(&options.artifact_root).map_err(|error| {
        format!(
            "peer certified batch loop artifact root create `{}` failed: {error}",
            options.artifact_root.display()
        )
    })?;

    let topology = read_topology_file(&options.topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("peer certified batch loop status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let shielded_verifier_prewarm =
        prewarm_shielded_verifier_cache_for_status("peer certified batch loop", &local_status)?;
    let ready_file = std::env::var_os(CERTIFIED_BATCH_LOOP_READY_FILE_ENV).map(PathBuf::from);
    if let Some(ready_file) = ready_file.as_ref() {
        if let Some(parent) = ready_file.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "peer certified batch loop ready file parent `{}` create failed: {error}",
                    parent.display()
                )
            })?;
        }
        clear_transport_ready_file(ready_file, "peer certified batch loop")?;
    }
    let _ready_file_guard = ready_file
        .as_ref()
        .map(|path| TransportLoopReadyFileGuard { path: path.clone() });

    let mut processed = BTreeSet::new();
    let mut processed_batch_files = Vec::with_capacity(options.max_rounds);
    let mut archived_batch_files = Vec::with_capacity(options.max_rounds);
    let mut rounds = Vec::with_capacity(options.max_rounds);
    let poll_duration = Duration::from_millis(options.poll_ms);
    let idle_timeout =
        (options.idle_timeout_ms > 0).then(|| Duration::from_millis(options.idle_timeout_ms));
    let mut last_progress = Instant::now();
    let health_interval = Duration::from_secs(2);
    let mut last_health_attempt = Instant::now()
        .checked_sub(health_interval)
        .unwrap_or_else(Instant::now);
    let mut authenticated_health = None;
    while rounds.len() < options.max_rounds {
        if last_health_attempt.elapsed() >= health_interval {
            last_health_attempt = Instant::now();
            let current_status = status(NodeOptions {
                data_dir: options.data_dir.clone(),
            })
            .map_err(|error| format!("peer certified batch loop health status failed: {error}"))?;
            validate_status_matches_topology(&current_status, &topology)?;
            authenticated_health = match transport_authenticated_peer_health_quorum(
                &options.data_dir,
                &topology,
                &current_status,
                options.timeout_ms,
            ) {
                Ok((authenticated, required)) => {
                    if let Some(ready_file) = ready_file.as_ref() {
                        write_peer_certified_batch_loop_ready(
                            ready_file,
                            &options,
                            &topology,
                            &current_status,
                            &shielded_verifier_prewarm,
                            authenticated,
                            required,
                            rounds.len(),
                        )?;
                    }
                    Some((authenticated, required))
                }
                Err(error) => {
                    if let Some(ready_file) = ready_file.as_ref() {
                        clear_transport_ready_file(ready_file, "peer certified batch loop")?;
                    }
                    eprintln!("WARN peer certified batch loop health degraded: {error}");
                    None
                }
            };
        }
        if authenticated_health.is_none() {
            std::thread::sleep(poll_duration);
            continue;
        }
        if !recover_published_committed_batch_sources(
            &options.data_dir,
            &options.topology_file,
            &options.batch_dir,
            options.processed_dir.as_deref(),
        )? {
            if let Some(ready_file) = ready_file.as_ref() {
                clear_transport_ready_file(ready_file, "peer certified batch loop")?;
            }
            std::thread::sleep(poll_duration);
            continue;
        }
        let next_batch = list_certified_loop_batch_files(&options.batch_dir)?
            .into_iter()
            .find(|path| !processed.contains(&path.display().to_string()));
        let Some(batch_file) = next_batch else {
            if let Some(idle_timeout) = idle_timeout {
                let elapsed = last_progress.elapsed();
                if elapsed >= idle_timeout {
                    break;
                }
                std::thread::sleep(std::cmp::min(poll_duration, idle_timeout - elapsed));
            } else {
                std::thread::sleep(poll_duration);
            }
            continue;
        };
        let offset = u64::try_from(rounds.len())
            .map_err(|_| "peer certified batch loop round count overflow".to_string())?;
        let block_height = options
            .start_height
            .checked_add(offset)
            .ok_or_else(|| "peer certified batch loop block height overflow".to_string())?;
        let artifact_dir = options.artifact_root.join(format!("round-{block_height}"));
        let certificate_file = artifact_dir.join("block-certificate.json");
        let round_started_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "peer certified batch loop clock is before Unix epoch".to_string())?
            .as_millis();
        let round =
            transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
                data_dir: options.data_dir.clone(),
                topology_file: options.topology_file.clone(),
                batch_kind: options.batch_kind.clone(),
                batch_file: batch_file.clone(),
                key_file: options.key_file.clone(),
                proposal_key_file: options.proposal_key_file.clone(),
                require_local_proposer: options.require_local_proposer,
                require_signed_proposal: options.require_signed_proposal,
                allow_peer_failures: options.allow_peer_failures,
                quorum_early_full_propagation: options.quorum_early_full_propagation,
                artifact_dir: artifact_dir.clone(),
                block_height: Some(block_height),
                view: None,
                timeout_certificate_file: None,
                timeout_ms: options.timeout_ms,
                send_retries: options.send_retries,
                retry_backoff_ms: options.retry_backoff_ms,
                vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                local_apply_before_certified_send: options.local_apply_before_certified_send,
                defer_certified_sends: options.defer_certified_sends,
                commit_processed_dir: options.processed_dir.clone(),
                required_parent: None,
            })?;
        let batch_file_display = batch_file.display().to_string();
        let archive_start = Instant::now();
        let archived_batch_file = if round.round_ok {
            archive_processed_batch_file(
                &batch_file,
                &certificate_file,
                options.processed_dir.as_deref(),
            )?
        } else {
            None
        };
        let archive_processed_ms = monotonic_elapsed_ms(archive_start);
        let round_completed_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "peer certified batch loop clock is before Unix epoch".to_string())?
            .as_millis();
        write_transport_ready_file(
            &artifact_dir.join("round-timings.json"),
            &serde_json::json!({
                "schema": "postfiat.transport.peer_certified_batch_round_timings.v1",
                "block_height": block_height,
                "round_started_unix_ms": round_started_unix_ms,
                "round_completed_unix_ms": round_completed_unix_ms,
                "archive_processed_ms": archive_processed_ms,
                "round_ok": round.round_ok,
                "timings": &round.timings,
            }),
            "peer certified batch round timings",
        )?;
        processed.insert(batch_file_display.clone());
        processed_batch_files.push(batch_file_display);
        if let Some(archived_batch_file) = archived_batch_file {
            archived_batch_files.push(archived_batch_file);
        }
        rounds.push(round);
        last_progress = Instant::now();
        last_health_attempt = Instant::now()
            .checked_sub(health_interval)
            .unwrap_or_else(Instant::now);
    }
    let loop_ok = rounds.len() == options.max_rounds && rounds.iter().all(|round| round.round_ok);
    let shutdown_reason = if rounds.len() == options.max_rounds {
        "max_rounds"
    } else if idle_timeout.is_some() {
        "idle_timeout"
    } else {
        "stopped"
    }
    .to_string();

    Ok(TransportPeerCertifiedBatchLoopReport {
        schema: "postfiat-transport-peer-certified-batch-loop-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        batch_dir: options.batch_dir.display().to_string(),
        artifact_root: options.artifact_root.display().to_string(),
        processed_dir: options
            .processed_dir
            .as_ref()
            .map(|path| path.display().to_string()),
        max_rounds: options.max_rounds,
        start_height: options.start_height,
        poll_ms: options.poll_ms,
        idle_timeout_ms: options.idle_timeout_ms,
        require_local_proposer: options.require_local_proposer,
        require_signed_proposal: options.require_signed_proposal,
        allow_peer_failures: options.allow_peer_failures,
        quorum_early_full_propagation: options.quorum_early_full_propagation,
        local_apply_before_certified_send: options.local_apply_before_certified_send,
        defer_certified_sends: options.defer_certified_sends,
        send_retries: options.send_retries,
        retry_backoff_ms: options.retry_backoff_ms,
        shielded_verifier_prewarm,
        processed_round_count: rounds.len(),
        shutdown_reason,
        processed_batch_files,
        archived_batch_files,
        rounds,
        loop_ok,
    })
}

pub(super) fn transport_certified_batch_loop(
    options: TransportCertifiedBatchLoopOptions,
) -> Result<TransportCertifiedBatchLoopReport, String> {
    if options.max_rounds == 0 {
        return Err("--max-rounds must be positive".to_string());
    }
    if options.start_height == 0 {
        return Err("--start-height must be positive".to_string());
    }
    if options.poll_ms == 0 {
        return Err("--poll-ms must be positive".to_string());
    }
    std::fs::create_dir_all(&options.batch_dir).map_err(|error| {
        format!(
            "certified batch loop batch directory create `{}` failed: {error}",
            options.batch_dir.display()
        )
    })?;
    std::fs::create_dir_all(&options.artifact_root).map_err(|error| {
        format!(
            "certified batch loop artifact root create `{}` failed: {error}",
            options.artifact_root.display()
        )
    })?;

    let topology = read_topology_file(&options.topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("transport certified batch loop status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;

    let mut processed = BTreeSet::new();
    let mut processed_batch_files = Vec::with_capacity(options.max_rounds);
    let mut archived_batch_files = Vec::with_capacity(options.max_rounds);
    let mut rounds = Vec::with_capacity(options.max_rounds);
    let poll_duration = Duration::from_millis(options.poll_ms);
    let idle_timeout =
        (options.idle_timeout_ms > 0).then(|| Duration::from_millis(options.idle_timeout_ms));
    let mut last_progress = Instant::now();
    while rounds.len() < options.max_rounds {
        let next_batch = list_certified_loop_batch_files(&options.batch_dir)?
            .into_iter()
            .find(|path| !processed.contains(&path.display().to_string()));
        let Some(batch_file) = next_batch else {
            if let Some(idle_timeout) = idle_timeout {
                let elapsed = last_progress.elapsed();
                if elapsed >= idle_timeout {
                    break;
                }
                std::thread::sleep(std::cmp::min(poll_duration, idle_timeout - elapsed));
            } else {
                std::thread::sleep(poll_duration);
            }
            continue;
        };
        let offset = u64::try_from(rounds.len())
            .map_err(|_| "certified batch loop round count overflow".to_string())?;
        let block_height = options
            .start_height
            .checked_add(offset)
            .ok_or_else(|| "certified batch loop block height overflow".to_string())?;
        let artifact_dir = options.artifact_root.join(format!("round-{block_height}"));
        let round = transport_certified_batch_round(TransportCertifiedBatchRoundOptions {
            data_dir: options.data_dir.clone(),
            topology_file: options.topology_file.clone(),
            batch_kind: options.batch_kind.clone(),
            batch_file: batch_file.clone(),
            validator_key_dir: options.validator_key_dir.clone(),
            artifact_dir,
            block_height: Some(block_height),
            view: None,
            timeout_certificate_file: None,
            timeout_ms: options.timeout_ms,
            send_retries: options.send_retries,
            retry_backoff_ms: options.retry_backoff_ms,
            skip_block_log_verify: false,
        })?;
        let batch_file_display = batch_file.display().to_string();
        let archived_batch_file = if round.round_ok {
            archive_processed_batch_file(
                &batch_file,
                Path::new(&round.certification.certificate_file),
                options.processed_dir.as_deref(),
            )?
        } else {
            None
        };
        processed.insert(batch_file_display.clone());
        processed_batch_files.push(batch_file_display);
        if let Some(archived_batch_file) = archived_batch_file {
            archived_batch_files.push(archived_batch_file);
        }
        rounds.push(round);
        last_progress = Instant::now();
    }
    let loop_ok = rounds.len() == options.max_rounds && rounds.iter().all(|round| round.round_ok);
    let shutdown_reason = if rounds.len() == options.max_rounds {
        "max_rounds"
    } else if idle_timeout.is_some() {
        "idle_timeout"
    } else {
        "stopped"
    }
    .to_string();

    Ok(TransportCertifiedBatchLoopReport {
        schema: "postfiat-transport-certified-batch-loop-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        batch_dir: options.batch_dir.display().to_string(),
        artifact_root: options.artifact_root.display().to_string(),
        processed_dir: options
            .processed_dir
            .as_ref()
            .map(|path| path.display().to_string()),
        max_rounds: options.max_rounds,
        start_height: options.start_height,
        poll_ms: options.poll_ms,
        idle_timeout_ms: options.idle_timeout_ms,
        send_retries: options.send_retries,
        retry_backoff_ms: options.retry_backoff_ms,
        processed_round_count: rounds.len(),
        shutdown_reason,
        processed_batch_files,
        archived_batch_files,
        rounds,
        loop_ok,
    })
}

pub(super) fn transport_peer_certified_private_egress_loop(
    options: TransportPeerCertifiedPrivateEgressLoopOptions,
) -> Result<TransportPeerCertifiedPrivateEgressLoopReport, String> {
    if options.max_rounds == 0 {
        return Err("--max-rounds must be positive".to_string());
    }
    if options.start_height == 0 {
        return Err("--start-height must be positive".to_string());
    }
    if options.poll_ms == 0 {
        return Err("--poll-ms must be positive".to_string());
    }
    std::fs::create_dir_all(&options.egress_dir).map_err(|error| {
        format!(
            "peer certified private egress loop egress directory create `{}` failed: {error}",
            options.egress_dir.display()
        )
    })?;
    std::fs::create_dir_all(&options.batch_dir).map_err(|error| {
        format!(
            "peer certified private egress loop batch directory create `{}` failed: {error}",
            options.batch_dir.display()
        )
    })?;
    std::fs::create_dir_all(&options.artifact_root).map_err(|error| {
        format!(
            "peer certified private egress loop artifact root create `{}` failed: {error}",
            options.artifact_root.display()
        )
    })?;

    let topology = read_topology_file(&options.topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: options.data_dir.clone(),
    })
    .map_err(|error| format!("peer certified private egress loop status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let shielded_verifier_prewarm = prewarm_shielded_verifier_cache_for_status(
        "peer certified private egress loop",
        &local_status,
    )?;
    if let Some(ready_file) = options.ready_file.as_ref() {
        write_private_egress_loop_ready_file(
            ready_file,
            &local_status.node_id,
            &topology.topology_id,
            &options,
            &shielded_verifier_prewarm,
        )?;
    }

    let mut processed = BTreeSet::new();
    let mut processed_egress_files = Vec::with_capacity(options.max_rounds);
    let mut archived_egress_files = Vec::with_capacity(options.max_rounds);
    let mut processed_batch_files = Vec::with_capacity(options.max_rounds);
    let mut archived_batch_files = Vec::with_capacity(options.max_rounds);
    let mut rounds = Vec::with_capacity(options.max_rounds);
    let poll_duration = Duration::from_millis(options.poll_ms);
    let idle_timeout =
        (options.idle_timeout_ms > 0).then(|| Duration::from_millis(options.idle_timeout_ms));
    let mut last_progress = Instant::now();
    while rounds.len() < options.max_rounds {
        let next_egress = list_private_egress_loop_files(&options.egress_dir)?
            .into_iter()
            .find(|path| !processed.contains(&path.display().to_string()));
        let Some(egress_file) = next_egress else {
            if let Some(idle_timeout) = idle_timeout {
                let elapsed = last_progress.elapsed();
                if elapsed >= idle_timeout {
                    break;
                }
                std::thread::sleep(std::cmp::min(poll_duration, idle_timeout - elapsed));
            } else {
                std::thread::sleep(poll_duration);
            }
            continue;
        };
        let offset = u64::try_from(rounds.len())
            .map_err(|_| "peer certified private egress loop round count overflow".to_string())?;
        let block_height = options.start_height.checked_add(offset).ok_or_else(|| {
            "peer certified private egress loop block height overflow".to_string()
        })?;
        let egress_file_display = egress_file.display().to_string();
        let batch_file =
            private_egress_loop_batch_file(&options.batch_dir, block_height, &egress_file)?;
        if batch_file.exists() {
            return Err(format!(
                "peer certified private egress loop batch file already exists: {}",
                batch_file.display()
            ));
        }
        let batch_wrap_start = Instant::now();
        create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
            data_dir: options.data_dir.clone(),
            egress_file: egress_file.clone(),
            batch_file: batch_file.clone(),
        })
        .map_err(|error| {
            format!(
                "peer certified private egress loop batch wrap `{}` failed: {error}",
                egress_file.display()
            )
        })?;
        let batch_wrap_ms = monotonic_elapsed_ms(batch_wrap_start);
        let batch_file_display = batch_file.display().to_string();
        let artifact_dir = options.artifact_root.join(format!("round-{block_height}"));
        let artifact_dir_display = artifact_dir.display().to_string();
        let round =
            transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
                data_dir: options.data_dir.clone(),
                topology_file: options.topology_file.clone(),
                batch_kind: Some("shielded".to_string()),
                batch_file: batch_file.clone(),
                key_file: options.key_file.clone(),
                proposal_key_file: options.proposal_key_file.clone(),
                require_local_proposer: options.require_local_proposer,
                require_signed_proposal: options.require_signed_proposal,
                allow_peer_failures: options.allow_peer_failures,
                quorum_early_full_propagation: options.quorum_early_full_propagation,
                artifact_dir,
                block_height: Some(block_height),
                view: None,
                timeout_certificate_file: None,
                timeout_ms: options.timeout_ms,
                send_retries: options.send_retries,
                retry_backoff_ms: options.retry_backoff_ms,
                vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                local_apply_before_certified_send: options.local_apply_before_certified_send,
                defer_certified_sends: options.defer_certified_sends,
                commit_processed_dir: None,
                required_parent: None,
            })?;
        let archived_egress_file = if round.round_ok {
            archive_processed_input_file(&egress_file, options.processed_egress_dir.as_deref())?
        } else {
            None
        };
        let archived_batch_file = if round.round_ok {
            archive_processed_batch_file(
                &batch_file,
                Path::new(&round.certification.certificate_file),
                options.processed_batch_dir.as_deref(),
            )?
        } else {
            None
        };
        processed.insert(egress_file_display.clone());
        processed_egress_files.push(egress_file_display.clone());
        processed_batch_files.push(batch_file_display.clone());
        if let Some(path) = archived_egress_file.clone() {
            archived_egress_files.push(path);
        }
        if let Some(path) = archived_batch_file.clone() {
            archived_batch_files.push(path);
        }
        rounds.push(TransportPeerCertifiedPrivateEgressLoopRoundReport {
            block_height,
            egress_file: egress_file_display,
            batch_file: batch_file_display,
            artifact_dir: artifact_dir_display,
            batch_wrap_ms,
            archived_egress_file,
            archived_batch_file,
            round,
        });
        last_progress = Instant::now();
    }
    let loop_ok =
        rounds.len() == options.max_rounds && rounds.iter().all(|round| round.round.round_ok);
    let shutdown_reason = if rounds.len() == options.max_rounds {
        "max_rounds"
    } else if idle_timeout.is_some() {
        "idle_timeout"
    } else {
        "stopped"
    }
    .to_string();

    Ok(TransportPeerCertifiedPrivateEgressLoopReport {
        schema: "postfiat-transport-peer-certified-private-egress-loop-v1".to_string(),
        node_id: local_status.node_id,
        topology_id: topology.topology_id,
        egress_dir: options.egress_dir.display().to_string(),
        batch_dir: options.batch_dir.display().to_string(),
        artifact_root: options.artifact_root.display().to_string(),
        ready_file: options
            .ready_file
            .as_ref()
            .map(|path| path.display().to_string()),
        processed_egress_dir: options
            .processed_egress_dir
            .as_ref()
            .map(|path| path.display().to_string()),
        processed_batch_dir: options
            .processed_batch_dir
            .as_ref()
            .map(|path| path.display().to_string()),
        max_rounds: options.max_rounds,
        start_height: options.start_height,
        poll_ms: options.poll_ms,
        idle_timeout_ms: options.idle_timeout_ms,
        require_local_proposer: options.require_local_proposer,
        require_signed_proposal: options.require_signed_proposal,
        allow_peer_failures: options.allow_peer_failures,
        quorum_early_full_propagation: options.quorum_early_full_propagation,
        local_apply_before_certified_send: options.local_apply_before_certified_send,
        defer_certified_sends: options.defer_certified_sends,
        send_retries: options.send_retries,
        retry_backoff_ms: options.retry_backoff_ms,
        shielded_verifier_prewarm,
        processed_round_count: rounds.len(),
        shutdown_reason,
        processed_egress_files,
        archived_egress_files,
        processed_batch_files,
        archived_batch_files,
        rounds,
        loop_ok,
    })
}

fn write_private_egress_loop_ready_file(
    ready_file: &Path,
    node_id: &str,
    topology_id: &str,
    options: &TransportPeerCertifiedPrivateEgressLoopOptions,
    shielded_verifier_prewarm: &TransportShieldedVerifierPrewarmReport,
) -> Result<(), String> {
    if let Some(parent) = ready_file.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            format!(
                "peer certified private egress loop ready file parent create `{}` failed: {error}",
                parent.display()
            )
        })?;
    }
    let report = serde_json::json!({
        "schema": "postfiat-transport-peer-certified-private-egress-loop-ready-v1",
        "node_id": node_id,
        "topology_id": topology_id,
        "egress_dir": options.egress_dir.display().to_string(),
        "batch_dir": options.batch_dir.display().to_string(),
        "artifact_root": options.artifact_root.display().to_string(),
        "max_rounds": options.max_rounds,
        "start_height": options.start_height,
        "poll_ms": options.poll_ms,
        "idle_timeout_ms": options.idle_timeout_ms,
        "shielded_verifier_prewarm": shielded_verifier_prewarm,
        "ready": true,
    });
    let json = serde_json::to_string_pretty(&report).map_err(|error| {
        format!("peer certified private egress loop ready file serialization failed: {error}")
    })?;
    std::fs::write(ready_file, format!("{json}\n")).map_err(|error| {
        format!(
            "peer certified private egress loop ready file `{}` write failed: {error}",
            ready_file.display()
        )
    })
}

pub(super) fn archive_processed_batch_file(
    batch_file: &Path,
    certificate_file: &Path,
    processed_dir: Option<&Path>,
) -> Result<Option<String>, String> {
    let published = publish_processed_batch_commit(batch_file, certificate_file, processed_dir)?;
    if published.is_some() {
        std::fs::remove_file(batch_file).map_err(|error| {
            format!(
                "certified batch loop processed source remove `{}` failed: {error}",
                batch_file.display()
            )
        })?;
    }
    Ok(published)
}

pub(super) fn recover_published_committed_batch_sources(
    data_dir: &Path,
    topology_file: &Path,
    batch_dir: &Path,
    processed_dir: Option<&Path>,
) -> Result<bool, String> {
    let Some(processed_dir) = processed_dir else {
        return Ok(true);
    };
    let published_sources = list_certified_loop_batch_files(batch_dir)?
        .into_iter()
        .filter(|batch_file| {
            batch_file
                .file_name()
                .is_some_and(|name| processed_dir.join(name).is_file())
        })
        .collect::<Vec<_>>();
    if published_sources.is_empty() {
        return Ok(true);
    }
    // The same rule as a new proposal: a quorum must hold every block this
    // node owes. Waiting for every peer stopped the loop for as long as one
    // peer was down.
    if let Err(refusal) =
        certified_delivery_quorum_check(data_dir, topology_file, PEER_VOTE_PHASE_DEADLINE_MS)?
    {
        eprintln!("WARN peer certified batch loop recovery waits: {refusal}");
        return Ok(false);
    }
    for batch_file in published_sources {
        let file_name = batch_file.file_name().ok_or_else(|| {
            format!(
                "published committed batch source `{}` has no file name",
                batch_file.display()
            )
        })?;
        let processed_batch = processed_dir.join(file_name);
        let source_bytes = std::fs::read(&batch_file).map_err(|error| {
            format!(
                "published committed batch source read `{}` failed: {error}",
                batch_file.display()
            )
        })?;
        let processed_bytes = std::fs::read(&processed_batch).map_err(|error| {
            format!(
                "published committed batch marker read `{}` failed: {error}",
                processed_batch.display()
            )
        })?;
        if source_bytes != processed_bytes {
            return Err(format!(
                "published committed batch source conflicts with processed marker: {}",
                batch_file.display()
            ));
        }
        let batch_stem = file_name
            .to_str()
            .and_then(|name| name.strip_suffix(".batch.json"))
            .ok_or_else(|| {
                format!(
                    "published committed batch source `{}` does not end in .batch.json",
                    batch_file.display()
                )
            })?;
        let processed_certificate = processed_dir.join(format!("{batch_stem}.certificate.json"));
        if !processed_certificate.is_file() {
            return Err(format!(
                "published committed batch marker omitted matching certificate: {}",
                processed_certificate.display()
            ));
        }
        std::fs::remove_file(&batch_file).map_err(|error| {
            format!(
                "published committed batch source remove `{}` failed: {error}",
                batch_file.display()
            )
        })?;
    }
    Ok(true)
}

pub(super) fn publish_processed_batch_commit(
    batch_file: &Path,
    certificate_file: &Path,
    processed_dir: Option<&Path>,
) -> Result<Option<String>, String> {
    let Some(processed_dir) = processed_dir else {
        return Ok(None);
    };
    std::fs::create_dir_all(processed_dir).map_err(|error| {
        format!(
            "certified batch loop processed directory create `{}` failed: {error}",
            processed_dir.display()
        )
    })?;
    let file_name = batch_file
        .file_name()
        .ok_or_else(|| {
            format!(
                "certified batch loop batch file `{}` has no file name",
                batch_file.display()
            )
        })?
        .to_os_string();
    let archived_path = processed_dir.join(file_name);
    let batch_stem = batch_file
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".batch.json"))
        .ok_or_else(|| {
            format!(
                "certified batch loop batch file `{}` does not end in .batch.json",
                batch_file.display()
            )
        })?;
    let batch_bytes = std::fs::read(batch_file).map_err(|error| {
        format!(
            "certified batch loop batch read `{}` failed: {error}",
            batch_file.display()
        )
    })?;
    let archived_certificate = processed_dir.join(format!("{batch_stem}.certificate.json"));
    let certificate_bytes = std::fs::read(certificate_file).map_err(|error| {
        format!(
            "certified batch loop certificate read `{}` failed: {error}",
            certificate_file.display()
        )
    })?;
    if archived_certificate.exists() {
        let existing = std::fs::read(&archived_certificate).map_err(|error| {
            format!(
                "certified batch loop archived certificate read `{}` failed: {error}",
                archived_certificate.display()
            )
        })?;
        if existing != certificate_bytes {
            return Err(format!(
                "certified batch loop processed certificate already exists with different bytes: {}",
                archived_certificate.display()
            ));
        }
    } else {
        postfiat_storage::atomic_write(&archived_certificate, &certificate_bytes).map_err(
            |error| {
                format!(
                    "certified batch loop certificate publish `{}` failed: {error}",
                    archived_certificate.display()
                )
            },
        )?;
    }
    if archived_path.exists() {
        let existing = std::fs::read(&archived_path).map_err(|error| {
            format!(
                "certified batch loop processed batch read `{}` failed: {error}",
                archived_path.display()
            )
        })?;
        if existing != batch_bytes {
            return Err(format!(
                "certified batch loop processed batch already exists with different bytes: {}",
                archived_path.display()
            ));
        }
    } else {
        // The batch is the commit-observation marker, so publish it only after
        // the matching certificate is durably present.
        postfiat_storage::atomic_write(&archived_path, &batch_bytes).map_err(|error| {
            format!(
                "certified batch loop batch publish `{}` failed: {error}",
                archived_path.display()
            )
        })?;
    }
    Ok(Some(archived_path.display().to_string()))
}

fn archive_processed_input_file(
    input_file: &Path,
    processed_dir: Option<&Path>,
) -> Result<Option<String>, String> {
    let Some(processed_dir) = processed_dir else {
        return Ok(None);
    };
    std::fs::create_dir_all(processed_dir).map_err(|error| {
        format!(
            "processed input directory create `{}` failed: {error}",
            processed_dir.display()
        )
    })?;
    let file_name = input_file.file_name().ok_or_else(|| {
        format!(
            "processed input file `{}` has no file name",
            input_file.display()
        )
    })?;
    let archived_path = processed_dir.join(file_name);
    if archived_path.exists() {
        return Err(format!(
            "processed input file already exists: {}",
            archived_path.display()
        ));
    }
    std::fs::rename(input_file, &archived_path).map_err(|error| {
        format!(
            "processed input archive `{}` to `{}` failed: {error}",
            input_file.display(),
            archived_path.display()
        )
    })?;
    Ok(Some(archived_path.display().to_string()))
}

fn private_egress_loop_batch_file(
    batch_dir: &Path,
    block_height: u64,
    egress_file: &Path,
) -> Result<PathBuf, String> {
    let component = egress_file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(transport_artifact_component)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "private-egress".to_string());
    Ok(batch_dir.join(format!(
        "round-{block_height}.{component}.private-egress.batch.json"
    )))
}

fn list_private_egress_loop_files(egress_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut egress_files = Vec::new();
    for entry in std::fs::read_dir(egress_dir).map_err(|error| {
        format!(
            "private egress loop directory read `{}` failed: {error}",
            egress_dir.display()
        )
    })? {
        let entry =
            entry.map_err(|error| format!("private egress loop entry read failed: {error}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if file_name.ends_with(".json") && !file_name.ends_with(".batch.json") {
            egress_files.push(path);
        }
    }
    egress_files.sort_by_key(|path| path.display().to_string());
    Ok(egress_files)
}

fn list_certified_loop_batch_files(batch_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut batch_files = Vec::new();
    for entry in std::fs::read_dir(batch_dir).map_err(|error| {
        format!(
            "certified batch loop directory read `{}` failed: {error}",
            batch_dir.display()
        )
    })? {
        let entry =
            entry.map_err(|error| format!("certified batch loop entry read failed: {error}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if file_name.ends_with(".batch.json") {
            batch_files.push(path);
        }
    }
    batch_files.sort_by_key(|path| path.display().to_string());
    Ok(batch_files)
}

include!("transport_runtime_tests.rs");
