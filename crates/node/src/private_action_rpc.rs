// Validator-owned private action admission over RPC (W-1, S3).
//
// `private_action_submit` and `private_action_receipt` exist only when
// rpc-serve runs with `--allow-private-action-admission` (off by default).
// The same switch starts the round service: it dispatches reserved batches
// with this validator's own finality key through the `shield_batch_finality`
// certified round (quorum-early full propagation as configured, local apply
// before certified send), and never builds or re-signs a batch.

const PRIVATE_ACTION_SERVICE_INTERVAL_MS: u64 = 500;
const PRIVATE_ACTION_VALIDATOR_LOOP_ACTIVE_CODE: &str = "rpc_validator_loop_active";
const PRIVATE_ACTION_VALIDATOR_LOOP_ACTIVE_MESSAGE: &str =
    "method `private_action_submit` is disabled while the validator block loop is active";

fn is_private_action_method(method: &str) -> bool {
    matches!(method, "private_action_submit" | "private_action_receipt")
}

fn rpc_serve_private_action_allowed(method: &str, allow_private_action_admission: bool) -> bool {
    allow_private_action_admission && is_private_action_method(method)
}

/// `code: message` errors from the admission module keep their code.
fn private_action_error_parts(error: &std::io::Error) -> (String, String) {
    let text = error.to_string();
    match text.split_once(": ") {
        Some((code, message))
            if !code.is_empty()
                && code.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                }) =>
        {
            (code.to_string(), message.to_string())
        }
        _ if text.starts_with("pq_")
            && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') =>
        {
            (text.clone(), text)
        }
        _ => ("private_action_failed".to_string(), text),
    }
}

fn private_action_param<'a>(
    params: &'a serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Result<&'a str, (String, String)> {
    params
        .get(name)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            (
                "private_action_request_invalid".to_string(),
                format!("missing string param `{name}`"),
            )
        })
}

fn private_action_submit_request_from_params(
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<postfiat_node::PrivateActionSubmitRequest, (String, String)> {
    const FIELDS: [&str; 8] = [
        "chain_id",
        "genesis_hash",
        "protocol_version",
        "pool_id",
        "session_scope",
        "intent_id",
        "action_json",
        "action_hash",
    ];
    if let Some(extra) = params.keys().find(|key| !FIELDS.contains(&key.as_str())) {
        return Err((
            "private_action_request_invalid".to_string(),
            format!("unknown param `{extra}`"),
        ));
    }
    let protocol_version = params
        .get("protocol_version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| {
            (
                "private_action_request_invalid".to_string(),
                "protocol_version must be a u32".to_string(),
            )
        })?;
    Ok(postfiat_node::PrivateActionSubmitRequest {
        domain: postfiat_node::PrivateActionSubmitDomain {
            chain_id: private_action_param(params, "chain_id")?.to_string(),
            genesis_hash: private_action_param(params, "genesis_hash")?.to_string(),
            protocol_version,
            pool_id: private_action_param(params, "pool_id")?.to_string(),
            session_scope: private_action_param(params, "session_scope")?.to_string(),
        },
        intent_id: private_action_param(params, "intent_id")?.to_string(),
        action_json: private_action_param(params, "action_json")?.to_string(),
        action_hash: private_action_param(params, "action_hash")?.to_string(),
    })
}

fn private_action_rpc_result(
    peer: Option<&str>,
    data_dir: &Path,
    method: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<(serde_json::Value, String), (String, String)> {
    let to_value = |value: serde_json::Result<serde_json::Value>| {
        value.map_err(|error| ("rpc_internal".to_string(), error.to_string()))
    };
    if method == "private_action_submit" {
        let request = private_action_submit_request_from_params(params)?;
        let report = postfiat_node::private_action_submit_from_peer(data_dir, &request, peer)
            .map_err(|error| private_action_error_parts(&error))?;
        let label = report.record.batch_id.clone();
        Ok((to_value(serde_json::to_value(report))?, label))
    } else {
        if let Some(extra) = params.keys().find(|key| key.as_str() != "intent_id") {
            return Err((
                "private_action_request_invalid".to_string(),
                format!("unknown param `{extra}`"),
            ));
        }
        let intent_id = private_action_param(params, "intent_id")?;
        let report = postfiat_node::private_action_receipt(data_dir, intent_id)
            .map_err(|error| private_action_error_parts(&error))?;
        let label = report.state.clone();
        Ok((to_value(serde_json::to_value(report))?, label))
    }
}

fn reserve_private_attempt(context: &RpcServeConnectionContext) -> bool {
    let Ok(mut attempts) = context.private_submit_state.lock() else {
        return false;
    };
    let now = Instant::now();
    prune_rpc_serve_rate_limit_window(&mut attempts, now);
    let peer_count = attempts
        .counts_by_peer
        .get(&context.peer_addr)
        .map_or(0, |q| q.len());
    if peer_count as u64 >= context.max_mempool_submit_per_peer
        || attempts.total_timestamps.len() as u64 >= context.max_mempool_submit_total
    {
        return false;
    }
    attempts.total_timestamps.push_back(now);
    attempts
        .counts_by_peer
        .entry(context.peer_addr.clone())
        .or_default()
        .push_back(now);
    true
}

fn run_rpc_serve_private_action(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    let _worker = if request.method == "private_action_submit" {
        if validator_loop::validator_loop_is_live(&context.data_dir) {
            return rpc_serve_error_response(
                &request.id,
                PRIVATE_ACTION_VALIDATOR_LOOP_ACTIVE_CODE,
                PRIVATE_ACTION_VALIDATOR_LOOP_ACTIVE_MESSAGE,
            );
        }
        if !reserve_private_attempt(context) {
            return rpc_serve_error_response(
                &request.id,
                "private_action_rate_limited",
                "retry after the admission window",
            );
        }
        match try_acquire_rpc_serve_child_dispatch(context) {
            Ok(worker) => Some(worker),
            Err(_) => {
                return rpc_serve_error_response(
                    &request.id,
                    "private_action_busy",
                    "verification capacity in use",
                )
            }
        }
    } else {
        None
    };
    let result = request
        .params
        .as_object()
        .ok_or_else(|| {
            (
                "private_action_request_invalid".to_string(),
                "params must be an object".to_string(),
            )
        })
        .and_then(|params| {
            private_action_rpc_result(
                Some(&context.peer_addr),
                &context.data_dir,
                &request.method,
                params,
            )
        });
    match result {
        Ok((value, label)) => success_response(
            &request.id,
            &value,
            vec![RpcEvent::new(
                request.method.clone(),
                label,
                "private action",
            )],
        )
        .unwrap_or_else(|error| {
            rpc_serve_error_response(&request.id, "rpc_internal", &error.to_string())
        }),
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

/// The server signs as its validator only when it admits for finality
/// (`--allow-mempool-submit-finality` or `--allow-private-action-admission`),
/// with `--finality-key-file` and, when it differs,
/// `--finality-proposal-key-file`, or with `--finality-signer-socket`, asked
/// to describe itself on every read; otherwise it has no signer.
fn rpc_serve_readiness_service(
    context: &RpcServeConnectionContext,
) -> postfiat_node::PrivateReadinessService {
    if !(context.allow_mempool_submit_finality || context.allow_private_action_admission) {
        return postfiat_node::PrivateReadinessService {
            key_files: Vec::new(),
            signer: postfiat_node::PrivateValidatorSigner::NoSigningRole,
            signer_socket: None,
        };
    }
    if let Some(socket) = &context.finality_signer_socket {
        let described = postfiat_node::describe_validator_signer(
            socket,
            postfiat_node::validator_signer_client_deadline(),
        )
        .ok();
        let peer_uid = described.as_ref().map(|(_, peer_uid)| *peer_uid);
        // The startup comparison again: vote, proposal, and (on profile chains)
        // link roles hold the active epoch's registered keys. An unreadable
        // registry leaves the comparison unknown, not false.
        let key_check = described.as_ref().map(|(description, _)| {
            postfiat_node::validator_signer_profile_keys_match_registry(
                description,
                &context.data_dir,
                &context.node_id,
            )
        });
        let key_matches = key_check
            .as_ref()
            .and_then(|check| check.as_ref().ok().copied());
        let registry_readable = key_check.as_ref().map(Result::is_ok);
        return postfiat_node::PrivateReadinessService {
            key_files: Vec::new(),
            signer: postfiat_node::PrivateValidatorSigner::Socket,
            signer_socket: Some(postfiat_node::PrivateReadinessSignerSocket {
                double_sign_protection: described
                    .as_ref()
                    .map(|(description, _)| description.durable_double_sign_protection),
                highest_signed_height: described
                    .as_ref()
                    .and_then(|(description, _)| description.highest_signed_height),
                path: socket.clone(),
                peer_uid,
                key_matches,
                registry_readable,
            }),
        };
    }
    let mut key_files = vec![context.finality_key_file.clone()];
    if let Some(proposal) = &context.finality_proposal_key_file {
        if proposal != &context.finality_key_file {
            key_files.push(proposal.clone());
        }
    }
    postfiat_node::PrivateReadinessService {
        key_files,
        signer: postfiat_node::PrivateValidatorSigner::PlaintextKeyFile,
        signer_socket: None,
    }
}

/// `private_readiness` served by rpc-serve: the admission switch is this
/// server's own `--allow-private-action-admission` setting (reported `off`
/// while the validator block loop is active, since `private_action_submit` is
/// disabled) and the custody is its own store and signer, never request
/// parameters (the only parameter is the optional `pool_id`).
fn run_rpc_serve_private_readiness(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    let params = request.params.as_object();
    if let Some(extra) =
        params.and_then(|params| params.keys().find(|key| key.as_str() != "pool_id"))
    {
        return rpc_serve_error_response(
            &request.id,
            "rpc_protocol_error",
            &format!("unknown private_readiness param `{extra}`"),
        );
    }
    let pool_id = match params.and_then(|params| params.get("pool_id")) {
        None => None,
        Some(serde_json::Value::String(pool_id)) => Some(pool_id.clone()),
        Some(_) => {
            return rpc_serve_error_response(
                &request.id,
                "rpc_protocol_error",
                "private_readiness pool_id must be a string",
            )
        }
    };
    let admission_active = context.allow_private_action_admission
        && !validator_loop::validator_loop_is_live(&context.data_dir);
    match postfiat_node::private_readiness(postfiat_node::PrivateReadinessOptions {
        data_dir: context.data_dir.clone(),
        pool_id,
        admission_switch: Some(admission_active),
        service: Some(rpc_serve_readiness_service(context)),
    }) {
        Ok(report) => {
            let subject = if report.ready { "ready" } else { "not_ready" };
            success_response(
                &request.id,
                &report,
                vec![RpcEvent::new("private_readiness", subject, "queried")],
            )
            .unwrap_or_else(|error| {
                rpc_serve_error_response(&request.id, "rpc_internal", &error.to_string())
            })
        }
        Err(error) => rpc_serve_error_response(
            &request.id,
            "rpc_error",
            &format!("rpc private_readiness failed: {error}"),
        ),
    }
}

/// Local `postfiat-node rpc --method private_action_*`: flat flags, or
/// `--action-file` for the action text.
fn run_rpc_private_action(
    id: &str,
    method: &str,
    flags: &[String],
    data_dir: &Path,
) -> Result<(), String> {
    if method == "private_action_submit" && validator_loop::validator_loop_is_live(data_dir) {
        return Err(format!(
            "rpc {method} failed: {PRIVATE_ACTION_VALIDATOR_LOOP_ACTIVE_CODE}: {PRIVATE_ACTION_VALIDATOR_LOOP_ACTIVE_MESSAGE}"
        ));
    }
    let mut params = serde_json::Map::new();
    let names: &[&str] = if method == "private_action_submit" {
        &[
            "chain_id",
            "genesis_hash",
            "pool_id",
            "session_scope",
            "intent_id",
            "action_hash",
        ]
    } else {
        &["intent_id"]
    };
    for name in names {
        let flag = format!("--{}", name.replace('_', "-"));
        let value = flag_value(flags, &flag).ok_or_else(|| format!("missing {flag}"))?;
        params.insert(
            (*name).to_string(),
            serde_json::Value::String(value.to_string()),
        );
    }
    if method == "private_action_submit" {
        let protocol_version = parse_u64_flag(flags, "--protocol-version")?;
        params.insert(
            "protocol_version".to_string(),
            serde_json::Value::from(protocol_version),
        );
        let action_json = match (
            flag_value(flags, "--action-json"),
            flag_value(flags, "--action-file"),
        ) {
            (Some(json), None) => json.to_string(),
            (None, Some(path)) => {
                use std::io::Read;
                let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
                let mut text = String::new();
                file.take(postfiat_types::pq_payment::REQUEST_LIMIT as u64 + 1)
                    .read_to_string(&mut text)
                    .map_err(|e| e.to_string())?;
                text
            }
            _ => return Err("use exactly one of --action-json or --action-file".to_string()),
        };
        params.insert(
            "action_json".to_string(),
            serde_json::Value::String(action_json),
        );
        if serde_json::to_vec(&params)
            .map_err(|e| e.to_string())?
            .len()
            > postfiat_types::pq_payment::REQUEST_LIMIT
        {
            return Err("private action request exceeded 1048576 bytes".into());
        }
    }
    match private_action_rpc_result(None, data_dir, method, &params) {
        Ok((value, label)) => print_rpc_success(
            id,
            &value,
            vec![RpcEvent::new(method, label, "private action")],
        ),
        Err((code, message)) => Err(format!("rpc {method} failed: {code}: {message}")),
    }
}

/// One round-service pass for the RPC server's validator.
fn private_action_round_service_pass(
    context: &RpcServeConnectionContext,
) -> std::io::Result<Vec<postfiat_node::PrivateActionServiceStep>> {
    if validator_loop::validator_loop_is_live(&context.data_dir) {
        return Ok(Vec::new());
    }
    postfiat_node::private_action_service_step(
        &context.data_dir,
        // Pre-filter at view 0 so a non-proposer never writes `dispatched`;
        // the round re-checks the proposer for the prepared view.
        |_next_height| {
            let is_proposer = status(NodeOptions {
                data_dir: context.data_dir.clone(),
            })
            .is_ok_and(|local_status| {
                require_rpc_finality_local_proposer(context, &local_status, 0).is_ok()
            });
            Ok(is_proposer)
        },
        |record, _batch| {
            let request = RpcRequest::new(
                format!("private-action-{}", record.intent_id),
                "shield_batch_finality",
                serde_json::json!({ "batch_json": record.batch_json }),
            );
            match run_rpc_serve_shield_batch_finality_inner(0, &request, context, true) {
                Ok(_) => postfiat_node::PrivateActionDispatch::Finished,
                Err((code, _))
                    if code == "rpc_finality_wrong_proposer"
                        || code == "rpc_finality_submit_busy" =>
                {
                    postfiat_node::PrivateActionDispatch::NotProposer
                }
                Err((code, message)) if code == "rpc_protocol_error" => {
                    postfiat_node::PrivateActionDispatch::Refused { code, message }
                }
                Err((_, message)) => postfiat_node::PrivateActionDispatch::Failed { message },
            }
        },
    )
}

fn spawn_private_action_round_service(
    context: RpcServeConnectionContext,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        while !stop.load(std::sync::atomic::Ordering::Acquire) {
            if let Err(error) = private_action_round_service_pass(&context) {
                eprintln!("private action round service pass failed: {error}");
            }
            let mut waited = 0;
            while waited < PRIVATE_ACTION_SERVICE_INTERVAL_MS
                && !stop.load(std::sync::atomic::Ordering::Acquire)
            {
                thread::sleep(Duration::from_millis(50));
                waited += 50;
            }
        }
    })
}

struct PrivateActionServiceStopGuard(Arc<std::sync::atomic::AtomicBool>);

impl Drop for PrivateActionServiceStopGuard {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(test)]
mod private_action_rpc_tests {
    use super::*;

    #[test]
    fn private_action_methods_exist_only_behind_the_admission_switch() {
        for method in ["private_action_submit", "private_action_receipt"] {
            assert!(!rpc_serve_private_action_allowed(method, false));
            assert!(rpc_serve_private_action_allowed(method, true));
            // The read-only and other optional groups never include them.
            assert!(!rpc_serve_method_allowed_with_owned_lane(
                method, true, true, true, true
            ));
        }
        assert!(!rpc_serve_private_action_allowed("status", true));
    }

    fn private_action_serve_options(
        root: &Path,
        allow: bool,
        port: u16,
        max_requests: usize,
    ) -> RpcServeOptions {
        RpcServeOptions {
            data_dir: root.to_path_buf(),
            spool_dir: root.join("runtime/rpc-spool"),
            ready_file: root.join(format!("readiness/rpc-{allow}.json")),
            bind_host: "127.0.0.1".to_string(),
            port,
            max_requests,
            timeout_ms: 5_000,
            child_timeout_ms: 5_000,
            event_log: None,
            allow_mempool_submit: false,
            allow_mempool_submit_finality: false,
            allow_orchard_batch_create: false,
            owned_lane_enabled: true,
            allow_private_action_admission: allow,
            finality_topology_file: root.join("topology.json"),
            finality_key_file: root.join(VALIDATOR_KEYS_FILE),
            finality_proposal_key_file: None,
            finality_signer_socket: None,
            finality_artifact_root: root.join("finality-artifacts"),
            finality_timeout_ms: 2_000,
            finality_send_retries: 0,
            finality_retry_backoff_ms: 0,
            finality_vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
            finality_quorum_early_full_propagation: true,
            max_mempool_submit_per_peer: 8,
            max_mempool_submit_total: 32,
            max_orchard_batch_create_per_peer: 2,
            max_orchard_batch_create_total: 8,
            max_orchard_batch_create_concurrent: 1,
            max_child_dispatch_concurrent: 8,
            max_child_dispatch_per_peer: 4,
            keep_alive: false,
            rpc_profile: RpcServeProfile::Standard,
            max_replica_lag_blocks: DEFAULT_MAX_REPLICA_LAG_BLOCKS,
        }
    }

    fn private_action_serve(root: &Path, allow: bool, requests: &[RpcRequest]) -> Vec<RpcResponse> {
        // Keep the port bound into the server: a released port can be taken
        // by a parallel test's fleet, and the client would then talk to it.
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("reserve port");
        let port = listener.local_addr().expect("port").port();
        let options = private_action_serve_options(root, allow, port, requests.len());
        let server = thread::spawn(move || rpc_serve_inner(options, Some(listener)));
        let responses = requests
            .iter()
            .map(|request| {
                let mut stream = (0..200)
                    .find_map(|_| match TcpStream::connect(("127.0.0.1", port)) {
                        Ok(stream) => Some(stream),
                        Err(_) => {
                            thread::sleep(Duration::from_millis(10));
                            None
                        }
                    })
                    .expect("connect RPC");
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .expect("read timeout");
                let mut line = serde_json::to_vec(request).expect("request json");
                line.push(b'\n');
                stream.write_all(&line).expect("write request");
                let mut response = String::new();
                BufReader::new(stream)
                    .read_line(&mut response)
                    .expect("read response");
                serde_json::from_str(&response).expect("response json")
            })
            .collect();
        server.join().expect("server thread").expect("rpc serve");
        responses
    }

    #[test]
    fn rpc_serve_exposes_private_actions_only_with_the_switch() {
        let root = std::env::temp_dir().join(format!(
            "postfiat-private-action-rpc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: "private-action-rpc-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");
        let receipt = RpcRequest::new(
            "receipt",
            "private_action_receipt",
            serde_json::json!({ "intent_id": "ab".repeat(48) }),
        );
        let submit = RpcRequest::new(
            "submit",
            "private_action_submit",
            serde_json::json!({ "intent_id": "ab".repeat(48) }),
        );
        let off = private_action_serve(&root, false, &[receipt.clone(), submit.clone()]);
        for response in &off {
            assert!(!response.ok);
            assert_eq!(
                response.error.as_ref().unwrap().code,
                "rpc_method_not_allowed"
            );
        }
        assert!(!root.join("private_action_admission").exists());

        // The switch needs the round's topology and key files.
        let missing = rpc_serve(private_action_serve_options(&root, true, 0, 1))
            .expect_err("missing finality topology must refuse the switch");
        assert!(missing.contains("needs the finality topology"), "{missing}");
        std::fs::write(root.join("topology.json"), "{}").expect("topology placeholder");
        assert!(root.join(VALIDATOR_KEYS_FILE).is_file());
        let on = private_action_serve(&root, true, &[receipt, submit]);
        assert!(on[0].ok, "{:?}", on[0].error);
        assert_eq!(on[0].result.as_ref().unwrap()["state"], "pending_unknown");
        assert!(!on[1].ok);
        assert_eq!(
            on[1].error.as_ref().unwrap().code,
            "private_action_request_invalid"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rpc_serve_readiness_reports_its_own_admission_switch() {
        let root = std::env::temp_dir().join(format!(
            "postfiat-private-readiness-switch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: "private-readiness-switch-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");
        std::fs::write(root.join("topology.json"), "{}").expect("topology placeholder");
        // The first readiness read in the process builds the pinned verifying
        // keys, which takes several CPU-seconds and longer while parallel tests
        // share the CPU. Build them here, outside the client's read timeout.
        postfiat_node::private_readiness(postfiat_node::PrivateReadinessOptions {
            data_dir: root.clone(),
            pool_id: None,
            admission_switch: None,
            service: None,
        })
        .expect("build the readiness verifying keys");
        let readiness = RpcRequest::new("readiness", "private_readiness", serde_json::json!({}));
        // A request cannot claim the switch: unknown parameters are refused.
        let claim = RpcRequest::new(
            "claim",
            "private_readiness",
            serde_json::json!({ "admission_switch": "on" }),
        );
        let off = private_action_serve(&root, false, &[readiness.clone(), claim.clone()]);
        assert!(off[0].ok, "{:?}", off[0].error);
        assert_eq!(
            off[0].result.as_ref().unwrap()["admission_switch"]["state"],
            "off"
        );
        assert_eq!(off[1].error.as_ref().unwrap().code, "rpc_protocol_error");
        let on = private_action_serve(&root, true, &[readiness]);
        assert!(on[0].ok, "{:?}", on[0].error);
        let report = on[0].result.as_ref().unwrap();
        assert_eq!(report["admission_switch"]["state"], "on");
        // The switch never gates readiness: `ready` is identical either way.
        assert_eq!(report["ready"], off[0].result.as_ref().unwrap()["ready"]);
        // The served report carries the server's own custody: its plain
        // `init` store, which is not an active transactional store, and its
        // plaintext `--finality-key-file` signer, which never satisfies it.
        let reasons = |report: &serde_json::Value| {
            report["reasons"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|reason| reason.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        };
        assert_eq!(report["custody"]["published_by"], "rpc_serve");
        assert_eq!(report["custody"]["store_backend"], "transactional");
        assert_eq!(report["custody"]["transactional_active"], false);
        assert_eq!(report["custody"]["validator_signer"], "plaintext_key_file");
        assert_eq!(
            report["custody"]["key_files"],
            serde_json::json!(["owner_only"])
        );
        assert_eq!(report["ready"], false);
        assert_eq!(
            reasons(report)[..2],
            ["store_not_transactional", "validator_signer_unsafe_file"]
        );
        // With no finality admission flag the server signs with nothing: the
        // signer is `none` and its key file is not read.
        let off = off[0].result.as_ref().unwrap();
        assert_eq!(off["custody"]["validator_signer"], "none");
        assert_eq!(off["custody"]["key_files"], serde_json::json!([]));
        assert_eq!(
            reasons(off)[..2],
            ["store_not_transactional", "validator_signer_none"]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn private_action_params_are_flat_and_closed() {
        let mut params = serde_json::Map::new();
        for (key, value) in [
            ("chain_id", "c"),
            ("genesis_hash", "g"),
            ("pool_id", "asset-orchard-v1"),
            ("session_scope", "native:abc"),
            ("intent_id", "i"),
            ("action_json", "{}"),
            ("action_hash", "h"),
        ] {
            params.insert(
                key.to_string(),
                serde_json::Value::String(value.to_string()),
            );
        }
        params.insert("protocol_version".to_string(), serde_json::Value::from(1));
        let request = private_action_submit_request_from_params(&params).expect("flat params");
        assert_eq!(request.domain.session_scope, "native:abc");
        params.insert(
            "note".to_string(),
            serde_json::Value::String("x".to_string()),
        );
        let error = private_action_submit_request_from_params(&params).expect_err("extra param");
        assert_eq!(error.0, "private_action_request_invalid");
        let parts = private_action_error_parts(&std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "private_action_duplicate: already reserved",
        ));
        assert_eq!(
            parts,
            (
                "private_action_duplicate".to_string(),
                "already reserved".to_string()
            )
        );
    }

    fn current_unix_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis() as u64
    }

    fn write_validator_loop_heartbeat(root: &Path, unix_ms: u64) {
        let dir = root.join(validator_loop::VALIDATOR_LOOP_DIR);
        std::fs::create_dir_all(&dir).expect("create validator-loop dir");
        let payload = serde_json::json!({
            "schema": "postfiat-validator-loop-heartbeat-v1",
            "node_id": "validator-0",
            "pid": std::process::id(),
            "unix_ms": unix_ms,
            "height": 1,
            "view": 0,
        });
        std::fs::write(
            dir.join("heartbeat.json"),
            serde_json::to_vec(&payload).expect("heartbeat json"),
        )
        .expect("write heartbeat");
    }

    #[test]
    fn private_action_submit_refused_while_validator_loop_is_live_but_receipt_allowed() {
        let root = std::env::temp_dir().join(format!(
            "postfiat-private-action-loop-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: "private-action-loop-guard-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");
        std::fs::write(root.join("topology.json"), "{}").expect("topology placeholder");
        write_validator_loop_heartbeat(&root, current_unix_ms());

        let intent_id = "ab".repeat(48);
        let submit = RpcRequest::new(
            "submit-live",
            "private_action_submit",
            serde_json::json!({
                "chain_id": "private-action-loop-guard-test",
                "genesis_hash": "00".repeat(32),
                "protocol_version": 1,
                "pool_id": "asset-orchard-v1",
                "session_scope": "native:test",
                "intent_id": intent_id,
                "action_json": "{}",
                "action_hash": "cd".repeat(32),
            }),
        );
        let receipt = RpcRequest::new(
            "receipt-live",
            "private_action_receipt",
            serde_json::json!({ "intent_id": "ab".repeat(48) }),
        );

        let submit_responses = private_action_serve(&root, true, &[submit]);
        assert!(!submit_responses[0].ok);
        let err = submit_responses[0].error.as_ref().expect("submit error");
        assert_eq!(err.code, "rpc_validator_loop_active");
        assert!(
            err.message.contains("validator block loop is active"),
            "{}",
            err.message
        );
        assert!(
            !root.join("private_action_admission/records.jsonl").exists(),
            "refused submit must not create admission records"
        );
        assert!(
            !root.join("private_action_admission").exists(),
            "refused submit must not create admission directory"
        );

        let receipt_responses = private_action_serve(&root, true, &[receipt]);
        assert!(receipt_responses[0].ok, "{:?}", receipt_responses[0].error);
        assert_eq!(
            receipt_responses[0].result.as_ref().unwrap()["state"],
            "pending_unknown"
        );
        assert!(!root.join("private_action_admission/records.jsonl").exists());

        // Local CLI `postfiat-node rpc --method private_action_submit` also refuses
        // while the validator loop is live, while `private_action_receipt` stays allowed.
        let cli_submit_err = run_rpc_private_action(
            "cli-submit-live",
            "private_action_submit",
            &[
                "--chain-id".to_string(),
                "private-action-loop-guard-test".to_string(),
                "--genesis-hash".to_string(),
                "00".repeat(32),
                "--protocol-version".to_string(),
                "1".to_string(),
                "--pool-id".to_string(),
                "asset-orchard-v1".to_string(),
                "--session-scope".to_string(),
                "native:test".to_string(),
                "--intent-id".to_string(),
                "ab".repeat(48),
                "--action-json".to_string(),
                "{}".to_string(),
                "--action-hash".to_string(),
                "cd".repeat(32),
            ],
            &root,
        )
        .expect_err("local CLI submit must refuse while validator loop is live");
        assert!(
            cli_submit_err.contains("rpc_validator_loop_active"),
            "{cli_submit_err}"
        );
        assert!(
            cli_submit_err.contains("validator block loop is active"),
            "{cli_submit_err}"
        );
        assert!(!root.join("private_action_admission/records.jsonl").exists());

        run_rpc_private_action(
            "cli-receipt-live",
            "private_action_receipt",
            &["--intent-id".to_string(), "ab".repeat(48)],
            &root,
        )
        .expect("local CLI receipt must remain allowed while validator loop is live");

        // Once the heartbeat is stale, local CLI submit is no longer blocked by the loop guard.
        write_validator_loop_heartbeat(&root, current_unix_ms().saturating_sub(120_000));
        let stale_err =
            run_rpc_private_action("cli-submit-stale", "private_action_submit", &[], &root)
                .expect_err("missing flags error expected after heartbeat goes stale");
        assert!(
            !stale_err.contains("rpc_validator_loop_active"),
            "stale heartbeat must not trigger loop guard: {stale_err}"
        );

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rpc_serve_readiness_reports_admission_switch_off_while_validator_loop_is_live() {
        let root = std::env::temp_dir().join(format!(
            "postfiat-private-readiness-loop-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: "private-readiness-loop-guard-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");
        std::fs::write(root.join("topology.json"), "{}").expect("topology placeholder");
        postfiat_node::private_readiness(postfiat_node::PrivateReadinessOptions {
            data_dir: root.clone(),
            pool_id: None,
            admission_switch: None,
            service: None,
        })
        .expect("build the readiness verifying keys");

        let readiness = RpcRequest::new("readiness", "private_readiness", serde_json::json!({}));

        write_validator_loop_heartbeat(&root, current_unix_ms());
        let live = private_action_serve(&root, true, std::slice::from_ref(&readiness));
        assert!(live[0].ok, "{:?}", live[0].error);
        assert_eq!(
            live[0].result.as_ref().unwrap()["admission_switch"]["state"],
            "off"
        );

        write_validator_loop_heartbeat(&root, current_unix_ms().saturating_sub(120_000));
        let stale = private_action_serve(&root, true, std::slice::from_ref(&readiness));
        assert!(stale[0].ok, "{:?}", stale[0].error);
        assert_eq!(
            stale[0].result.as_ref().unwrap()["admission_switch"]["state"],
            "on"
        );

        std::fs::remove_file(
            root.join(validator_loop::VALIDATOR_LOOP_DIR)
                .join("heartbeat.json"),
        )
        .expect("remove heartbeat");
        let absent = private_action_serve(&root, true, &[readiness]);
        assert!(absent[0].ok, "{:?}", absent[0].error);
        assert_eq!(
            absent[0].result.as_ref().unwrap()["admission_switch"]["state"],
            "on"
        );

        let _ = std::fs::remove_dir_all(root);
    }
}
