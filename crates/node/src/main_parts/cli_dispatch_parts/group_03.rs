const RPC_OWNED_LANE_DEFAULT: bool = true;

fn rpc_owned_lane_enabled(flags: &[String]) -> Result<bool, String> {
    match (
        flag_present(flags, "--allow-owned-lane"),
        flag_present(flags, "--disable-owned-lane"),
    ) {
        (true, true) => Err("--allow-owned-lane conflicts with --disable-owned-lane".into()),
        (true, false) => Ok(true),
        (false, true) => Ok(false),
        (false, false) => Ok(RPC_OWNED_LANE_DEFAULT),
    }
}

fn signing_appointment(
    flags: &[String],
) -> Result<Option<(postfiat_types::root_accounts::RootAddress, u64)>, String> {
    match (
        flag_value(flags, "--account"),
        flag_value(flags, "--key-epoch"),
    ) {
        (None, None) => Ok(None),
        #[cfg(feature = "new-devnet-accounts")]
        (Some(account), Some(epoch)) => Ok(Some((
            account
                .parse()
                .map_err(|_| "invalid root account address")?,
            epoch.parse().map_err(|_| "invalid everyday key epoch")?,
        ))),
        _ => Err(
            "appointed signing requires the root-profile build, --account and --key-epoch".into(),
        ),
    }
}

fn run_cli_group_03(command: &str, flags: &[String]) -> Result<(), String> {
    match command {
        "transport-certified-send-outbox-resume" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let topology_file =
                PathBuf::from(flag_value(flags, "--topology").ok_or("missing --topology")?);
            let max_jobs = flag_value(flags, "--max-jobs")
                .unwrap_or("1024")
                .parse::<usize>()
                .map_err(|_| "--max-jobs must be a usize".to_string())?;
            let report = resume_durable_certified_send_outbox(&data_dir, &topology_file, max_jobs)?;
            let all_completed = report.all_completed;
            let pending = report.pending;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("certified send outbox report serialization failed: {error}")
            })?;
            println!("{json}");
            if !all_completed {
                return Err(format!(
                    "certified send outbox resume left {pending} pending job(s)"
                ));
            }
            Ok(())
        }
        "transport-certified-send-outbox-witness" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let topology =
                PathBuf::from(flag_value(flags, "--topology").ok_or("missing --topology")?);
            let job = Path::new(flag_value(flags, "--job-file").ok_or("missing --job-file")?);
            let witnesses = certified_delivery_witness(&data_dir, &topology, job)?;
            println!(
                "{}",
                serde_json::to_string(&witnesses).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "transport-certified-send-outbox-verify" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let report = verify_and_rebuild_completed_index(&data_dir)?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("certified send outbox verify report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "transport-certified-batch-loop" => {
            require_transactional_or_unsafe_devnet_json_storage(flags, "certified batch loop")?;
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let topology_file = flag_value(flags, "--topology").ok_or("missing --topology")?;
            let batch_kind = flag_value(flags, "--batch-kind").map(str::to_string);
            let batch_dir = flag_value(flags, "--batch-dir").ok_or("missing --batch-dir")?;
            let validator_key_dir =
                flag_value(flags, "--validator-key-dir").ok_or("missing --validator-key-dir")?;
            let artifact_root =
                flag_value(flags, "--artifact-root").ok_or("missing --artifact-root")?;
            let processed_dir = flag_value(flags, "--processed-dir").map(PathBuf::from);
            let max_rounds = flag_value(flags, "--max-rounds")
                .unwrap_or("1")
                .parse::<usize>()
                .map_err(|_| "--max-rounds must be a usize".to_string())?;
            let start_height_value = flag_value(flags, "--start-height").unwrap_or("1");
            let start_height = if start_height_value == "auto" {
                status(NodeOptions {
                    data_dir: data_dir.clone(),
                })
                .map_err(|error| format!("automatic start-height status failed: {error}"))?
                .block_height
                .checked_add(1)
                .ok_or_else(|| "automatic start-height overflow".to_string())?
            } else {
                start_height_value
                    .parse::<u64>()
                    .map_err(|_| "--start-height must be a u64 or `auto`".to_string())?
            };
            let poll_ms = flag_value(flags, "--poll-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .map_err(|_| "--poll-ms must be a u64".to_string())?;
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("5000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let idle_timeout_ms = flag_value(flags, "--idle-timeout-ms")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--idle-timeout-ms must be a u64".to_string())?;
            let send_retries = flag_value(flags, "--send-retries")
                .unwrap_or("0")
                .parse::<usize>()
                .map_err(|_| "--send-retries must be a usize".to_string())?;
            let retry_backoff_ms = flag_value(flags, "--retry-backoff-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .map_err(|_| "--retry-backoff-ms must be a u64".to_string())?;
            let report = transport_certified_batch_loop(TransportCertifiedBatchLoopOptions {
                data_dir,
                topology_file: PathBuf::from(topology_file),
                batch_kind,
                batch_dir: PathBuf::from(batch_dir),
                validator_key_dir: PathBuf::from(validator_key_dir),
                artifact_root: PathBuf::from(artifact_root),
                processed_dir,
                max_rounds,
                start_height,
                poll_ms,
                timeout_ms,
                idle_timeout_ms,
                send_retries,
                retry_backoff_ms,
            })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("transport certified batch loop serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "transport-peer-certified-batch-loop" => {
            require_transactional_or_unsafe_devnet_json_storage(
                flags,
                "peer-certified batch loop",
            )?;
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let topology_file = flag_value(flags, "--topology").ok_or("missing --topology")?;
            let batch_kind = flag_value(flags, "--batch-kind").map(str::to_string);
            let batch_dir = flag_value(flags, "--batch-dir").ok_or("missing --batch-dir")?;
            let key_file =
                PathBuf::from(flag_value(flags, "--key-file").ok_or("missing --key-file")?);
            let proposal_key_file = flag_value(flags, "--proposal-key-file")
                .map(PathBuf::from)
                .or_else(|| Some(key_file.clone()));
            let require_local_proposer = flag_present(flags, "--require-local-proposer");
            let require_signed_proposal = !flag_present(flags, "--allow-unsigned-proposal");
            let allow_peer_failures = flag_present(flags, "--allow-peer-failures");
            let quorum_early_full_propagation =
                flag_present(flags, "--quorum-early-full-propagation");
            let local_apply_before_certified_send =
                flag_present(flags, "--local-apply-before-certified-send");
            let defer_certified_sends = flag_present(flags, "--defer-certified-sends");
            let artifact_root =
                flag_value(flags, "--artifact-root").ok_or("missing --artifact-root")?;
            let processed_dir = flag_value(flags, "--processed-dir").map(PathBuf::from);
            let max_rounds = flag_value(flags, "--max-rounds")
                .unwrap_or("1")
                .parse::<usize>()
                .map_err(|_| "--max-rounds must be a usize".to_string())?;
            let start_height = peer_certified_loop_start_height(flags, &data_dir)?;
            let poll_ms = flag_value(flags, "--poll-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .map_err(|_| "--poll-ms must be a u64".to_string())?;
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("5000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let idle_timeout_ms = flag_value(flags, "--idle-timeout-ms")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--idle-timeout-ms must be a u64".to_string())?;
            let send_retries = flag_value(flags, "--send-retries")
                .unwrap_or("0")
                .parse::<usize>()
                .map_err(|_| "--send-retries must be a usize".to_string())?;
            let retry_backoff_ms = flag_value(flags, "--retry-backoff-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .map_err(|_| "--retry-backoff-ms must be a u64".to_string())?;
            let report =
                transport_peer_certified_batch_loop(TransportPeerCertifiedBatchLoopOptions {
                    data_dir,
                    topology_file: PathBuf::from(topology_file),
                    batch_kind,
                    batch_dir: PathBuf::from(batch_dir),
                    key_file,
                    proposal_key_file,
                    require_local_proposer,
                    require_signed_proposal,
                    allow_peer_failures,
                    quorum_early_full_propagation,
                    artifact_root: PathBuf::from(artifact_root),
                    processed_dir,
                    max_rounds,
                    start_height,
                    poll_ms,
                    timeout_ms,
                    idle_timeout_ms,
                    send_retries,
                    retry_backoff_ms,
                    local_apply_before_certified_send,
                    defer_certified_sends,
                })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("transport peer certified batch loop serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "transport-peer-certified-private-egress-loop" => {
            require_transactional_or_unsafe_devnet_json_storage(
                flags,
                "peer-certified private egress loop",
            )?;
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let topology_file = flag_value(flags, "--topology").ok_or("missing --topology")?;
            let egress_dir = flag_value(flags, "--egress-dir").ok_or("missing --egress-dir")?;
            let batch_dir = flag_value(flags, "--batch-dir").ok_or("missing --batch-dir")?;
            let key_file =
                PathBuf::from(flag_value(flags, "--key-file").ok_or("missing --key-file")?);
            let proposal_key_file = flag_value(flags, "--proposal-key-file")
                .map(PathBuf::from)
                .or_else(|| Some(key_file.clone()));
            let require_local_proposer = flag_present(flags, "--require-local-proposer");
            let require_signed_proposal = !flag_present(flags, "--allow-unsigned-proposal");
            let allow_peer_failures = flag_present(flags, "--allow-peer-failures");
            let quorum_early_full_propagation =
                flag_present(flags, "--quorum-early-full-propagation");
            let local_apply_before_certified_send =
                flag_present(flags, "--local-apply-before-certified-send");
            let defer_certified_sends = flag_present(flags, "--defer-certified-sends");
            let artifact_root =
                flag_value(flags, "--artifact-root").ok_or("missing --artifact-root")?;
            let ready_file = flag_value(flags, "--ready-file").map(PathBuf::from);
            let processed_egress_dir =
                flag_value(flags, "--processed-egress-dir").map(PathBuf::from);
            let processed_batch_dir = flag_value(flags, "--processed-batch-dir").map(PathBuf::from);
            let max_rounds = flag_value(flags, "--max-rounds")
                .unwrap_or("1")
                .parse::<usize>()
                .map_err(|_| "--max-rounds must be a usize".to_string())?;
            let start_height = peer_certified_loop_start_height(flags, &data_dir)?;
            let poll_ms = flag_value(flags, "--poll-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .map_err(|_| "--poll-ms must be a u64".to_string())?;
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("5000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let idle_timeout_ms = flag_value(flags, "--idle-timeout-ms")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--idle-timeout-ms must be a u64".to_string())?;
            let send_retries = flag_value(flags, "--send-retries")
                .unwrap_or("0")
                .parse::<usize>()
                .map_err(|_| "--send-retries must be a usize".to_string())?;
            let retry_backoff_ms = flag_value(flags, "--retry-backoff-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .map_err(|_| "--retry-backoff-ms must be a u64".to_string())?;
            let report = transport_peer_certified_private_egress_loop(
                TransportPeerCertifiedPrivateEgressLoopOptions {
                    data_dir,
                    topology_file: PathBuf::from(topology_file),
                    egress_dir: PathBuf::from(egress_dir),
                    batch_dir: PathBuf::from(batch_dir),
                    key_file,
                    proposal_key_file,
                    require_local_proposer,
                    require_signed_proposal,
                    allow_peer_failures,
                    quorum_early_full_propagation,
                    artifact_root: PathBuf::from(artifact_root),
                    ready_file,
                    processed_egress_dir,
                    processed_batch_dir,
                    max_rounds,
                    start_height,
                    poll_ms,
                    timeout_ms,
                    idle_timeout_ms,
                    send_retries,
                    retry_backoff_ms,
                    local_apply_before_certified_send,
                    defer_certified_sends,
                },
            )?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!(
                    "transport peer certified private egress loop serialization failed: {error}"
                )
            })?;
            println!("{json}");
            Ok(())
        }
        "rpc-probe" => {
            let host = flag_value(flags, "--host").unwrap_or("127.0.0.1");
            let port = parse_u16_flag(flags, "--port")?;
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("5000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let probe = rpc_probe(host, port, timeout_ms)?;
            println!(
                "height={} tip={} round_trip_ms={}",
                probe.height, probe.tip_prefix, probe.round_trip_ms
            );
            Ok(())
        }
        "rpc-serve" => {
            require_transactional_or_unsafe_devnet_json_storage(flags, "rpc service")?;
            // RPC workers run with their working directory moved to the data
            // directory, so every path derived here must be absolute or the
            // child resolves it against the wrong base (issue #27).
            let data_dir = rpc_serve_absolute_path(
                flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR),
                "--data-dir",
            )?;
            let spool_dir = match flag_value(flags, "--spool-dir") {
                Some(spool_dir) => rpc_serve_absolute_path(spool_dir, "--spool-dir")?,
                None => data_dir.join("runtime/rpc-spool"),
            };
            let ready_file = flag_value(flags, "--ready-file")
                .map(PathBuf::from)
                .unwrap_or_else(|| data_dir.join("readiness/rpc.ready.json"));
            let bind_host = flag_value(flags, "--bind-host")
                .unwrap_or("127.0.0.1")
                .to_string();
            let port = parse_u16_flag(flags, "--port")?;
            let max_requests = flag_value(flags, "--max-requests")
                .unwrap_or("100")
                .parse::<usize>()
                .map_err(|_| "--max-requests must be a usize".to_string())?;
            if max_requests == 0 {
                return Err("--max-requests must be positive".to_string());
            }
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("30000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let child_timeout_ms = flag_value(flags, "--child-timeout-ms")
                .map(str::to_string)
                .unwrap_or_else(|| timeout_ms.to_string())
                .parse::<u64>()
                .map_err(|_| "--child-timeout-ms must be a u64".to_string())?;
            let event_log = flag_value(flags, "--event-log").map(PathBuf::from);
            let allow_mempool_submit = flag_present(flags, "--allow-mempool-submit");
            let allow_mempool_submit_finality =
                flag_present(flags, "--allow-mempool-submit-finality");
            let allow_orchard_batch_create = flag_present(flags, "--allow-orchard-batch-create");
            // Off by default: private action admission and its round service.
            let allow_private_action_admission =
                flag_present(flags, "--allow-private-action-admission");
            let rpc_profile = match flag_value(flags, "--rpc-profile") {
                Some(raw) => RpcServeProfile::parse(raw)?,
                None => RpcServeProfile::Standard,
            };
            let max_replica_lag_blocks = match flag_value(flags, "--max-replica-lag-blocks") {
                Some(raw) => raw
                    .parse::<u64>()
                    .map_err(|_| "--max-replica-lag-blocks must be a u64".to_string())?,
                None => DEFAULT_MAX_REPLICA_LAG_BLOCKS,
            };
            validate_rpc_replica_profile_flags(
                rpc_profile,
                flags,
                &bind_host,
                allow_mempool_submit,
                allow_mempool_submit_finality,
                allow_orchard_batch_create,
                allow_private_action_admission,
                Path::new(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR)),
            )?;
            // FastPay is a normal signed payment capability. Operators may
            // disable it explicitly during an incident, but ordinary startup
            // must not silently remove the lane. Non-voting replica profiles
            // disable owned-lane writes by default so read_only remains true.
            let owned_lane_enabled = if rpc_profile.is_replica() {
                false
            } else {
                rpc_owned_lane_enabled(flags)?
            };
            let finality_topology_file = flag_value(flags, "--finality-topology")
                .map(PathBuf::from)
                .unwrap_or_else(|| data_dir.join("remote-topology.json"));
            // The signer socket replaces both key files; the signing sites
            // then resolve the socket by the path they are given.
            let finality_signer_socket =
                flag_value(flags, "--finality-signer-socket").map(PathBuf::from);
            if finality_signer_socket.is_some()
                && (flag_present(flags, "--finality-key-file")
                    || flag_present(flags, "--finality-proposal-key-file"))
            {
                return Err("validator_signer_flags_conflict: --finality-signer-socket replaces --finality-key-file and --finality-proposal-key-file".to_string());
            }
            if finality_signer_socket.is_some() {
                postfiat_node::enter_validator_signer_socket_mode();
            }
            let finality_key_file = flag_value(flags, "--finality-key-file")
                .map(PathBuf::from)
                .or_else(|| finality_signer_socket.clone())
                .unwrap_or_else(|| data_dir.join(VALIDATOR_KEYS_FILE));
            let finality_proposal_key_file = flag_value(flags, "--finality-proposal-key-file")
                .map(PathBuf::from)
                .or_else(|| Some(finality_key_file.clone()));
            let finality_artifact_root = flag_value(flags, "--finality-artifact-root")
                .map(PathBuf::from)
                .unwrap_or_else(|| data_dir.join("rpc-finality-artifacts"));
            let finality_timeout_ms = flag_value(flags, "--finality-timeout-ms")
                .map(str::to_string)
                .unwrap_or_else(|| timeout_ms.to_string())
                .parse::<u64>()
                .map_err(|_| "--finality-timeout-ms must be a u64".to_string())?;
            let finality_send_retries = flag_value(flags, "--finality-send-retries")
                .unwrap_or("1")
                .parse::<usize>()
                .map_err(|_| "--finality-send-retries must be a usize".to_string())?;
            if finality_send_retries > 16 {
                return Err("--finality-send-retries must be <= 16".to_string());
            }
            let finality_retry_backoff_ms = flag_value(flags, "--finality-retry-backoff-ms")
                .unwrap_or("25")
                .parse::<u64>()
                .map_err(|_| "--finality-retry-backoff-ms must be a u64".to_string())?;
            // A phase deadline above the transport timeout would only lengthen
            // how long a failing round holds the mempool lock.
            let finality_vote_phase_deadline_ms =
                match flag_value(flags, "--finality-vote-phase-deadline-ms") {
                    Some(value) => value
                        .parse::<u64>()
                        .ok()
                        .filter(|deadline_ms| {
                            (1..=finality_timeout_ms).contains(deadline_ms)
                        })
                        .ok_or_else(|| {
                            format!(
                                "--finality-vote-phase-deadline-ms must be a positive u64 no greater than --finality-timeout-ms ({finality_timeout_ms})"
                            )
                        })?,
                    None => PEER_VOTE_PHASE_DEADLINE_MS.min(finality_timeout_ms),
                };
            let finality_quorum_early_full_propagation =
                flag_present(flags, "--finality-quorum-early-full-propagation");
            let max_mempool_submit_per_peer = flag_value(flags, "--max-mempool-submit-per-peer")
                .map(str::to_string)
                .unwrap_or_else(|| DEFAULT_RPC_MEMPOOL_SUBMIT_PER_PEER.to_string())
                .parse::<u64>()
                .map_err(|_| "--max-mempool-submit-per-peer must be a u64".to_string())?;
            if max_mempool_submit_per_peer == 0 {
                return Err("--max-mempool-submit-per-peer must be positive".to_string());
            }
            let max_mempool_submit_total = flag_value(flags, "--max-mempool-submit-total")
                .map(str::to_string)
                .unwrap_or_else(|| DEFAULT_RPC_MEMPOOL_SUBMIT_TOTAL.to_string())
                .parse::<u64>()
                .map_err(|_| "--max-mempool-submit-total must be a u64".to_string())?;
            if max_mempool_submit_total == 0 {
                return Err("--max-mempool-submit-total must be positive".to_string());
            }
            let max_orchard_batch_create_per_peer =
                flag_value(flags, "--max-orchard-batch-create-per-peer")
                    .map(str::to_string)
                    .unwrap_or_else(|| DEFAULT_RPC_ORCHARD_BATCH_CREATE_PER_PEER.to_string())
                    .parse::<u64>()
                    .map_err(|_| "--max-orchard-batch-create-per-peer must be a u64".to_string())?;
            if max_orchard_batch_create_per_peer == 0 {
                return Err("--max-orchard-batch-create-per-peer must be positive".to_string());
            }
            let max_orchard_batch_create_total =
                flag_value(flags, "--max-orchard-batch-create-total")
                    .map(str::to_string)
                    .unwrap_or_else(|| DEFAULT_RPC_ORCHARD_BATCH_CREATE_TOTAL.to_string())
                    .parse::<u64>()
                    .map_err(|_| "--max-orchard-batch-create-total must be a u64".to_string())?;
            if max_orchard_batch_create_total == 0 {
                return Err("--max-orchard-batch-create-total must be positive".to_string());
            }
            let max_orchard_batch_create_concurrent =
                flag_value(flags, "--max-orchard-batch-create-concurrent")
                    .map(str::to_string)
                    .unwrap_or_else(|| DEFAULT_RPC_ORCHARD_BATCH_CREATE_CONCURRENT.to_string())
                    .parse::<u64>()
                    .map_err(|_| {
                        "--max-orchard-batch-create-concurrent must be a u64".to_string()
                    })?;
            if max_orchard_batch_create_concurrent == 0 {
                return Err("--max-orchard-batch-create-concurrent must be positive".to_string());
            }
            let max_child_dispatch_concurrent =
                flag_value(flags, "--max-child-dispatch-concurrent")
                    .map(str::to_string)
                    .unwrap_or_else(|| DEFAULT_RPC_CHILD_DISPATCH_CONCURRENT.to_string())
                    .parse::<u64>()
                    .map_err(|_| "--max-child-dispatch-concurrent must be a u64".to_string())?;
            if max_child_dispatch_concurrent == 0 {
                return Err("--max-child-dispatch-concurrent must be positive".to_string());
            }
            let max_child_dispatch_per_peer = flag_value(flags, "--max-child-dispatch-per-peer")
                .map(str::to_string)
                .unwrap_or_else(|| DEFAULT_RPC_CHILD_DISPATCH_PER_PEER.to_string())
                .parse::<u64>()
                .map_err(|_| "--max-child-dispatch-per-peer must be a u64".to_string())?;
            if max_child_dispatch_per_peer == 0 {
                return Err("--max-child-dispatch-per-peer must be positive".to_string());
            }
            let keep_alive = flag_present(flags, "--keep-alive");
            let disable_fastpay_rpc_v2 = flag_present(flags, "--disable-fastpay-rpc-v2")
                || std::env::var("POSTFIAT_DISABLE_FASTPAY_RPC_V2")
                    .map(|v| matches!(v.trim(), "1" | "true" | "TRUE"))
                    .unwrap_or(false);
            let fastpay_v2_tls_port_raw = flag_value(flags, "--fastpay-v2-tls-port")
                .map(str::to_string)
                .or_else(|| std::env::var("POSTFIAT_FASTPAY_V2_TLS_PORT").ok())
                .filter(|v| !v.trim().is_empty());
            let fastpay_v2_cfg = if owned_lane_enabled && !disable_fastpay_rpc_v2 {
                if let Some(port_str) = fastpay_v2_tls_port_raw {
                    let tls_port = port_str
                        .trim()
                        .parse::<u16>()
                        .map_err(|_| "--fastpay-v2-tls-port must be a valid u16".to_string())?;
                    let v2_bind_host = flag_value(flags, "--fastpay-v2-bind-host")
                        .map(str::to_string)
                        .or_else(|| std::env::var("POSTFIAT_FASTPAY_V2_BIND_HOST").ok())
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or_else(|| bind_host.clone());
                    let tls_cert_path = flag_value(flags, "--fastpay-v2-tls-cert")
                        .map(PathBuf::from)
                        .or_else(|| std::env::var("POSTFIAT_FASTPAY_V2_TLS_CERT").ok().map(PathBuf::from))
                        .ok_or_else(|| "fastpay-v2 TLS requires --fastpay-v2-tls-cert or POSTFIAT_FASTPAY_V2_TLS_CERT".to_string())?;
                    let tls_key_path = flag_value(flags, "--fastpay-v2-tls-key")
                        .map(PathBuf::from)
                        .or_else(|| std::env::var("POSTFIAT_FASTPAY_V2_TLS_KEY").ok().map(PathBuf::from))
                        .ok_or_else(|| "fastpay-v2 TLS requires --fastpay-v2-tls-key or POSTFIAT_FASTPAY_V2_TLS_KEY".to_string())?;
                    let tls_client_ca_path = flag_value(flags, "--fastpay-v2-tls-client-ca")
                        .map(PathBuf::from)
                        .or_else(|| {
                            std::env::var("POSTFIAT_FASTPAY_V2_TLS_CLIENT_CA")
                                .ok()
                                .filter(|v| !v.trim().is_empty())
                                .map(PathBuf::from)
                        });
                    let node_id = status(NodeOptions {
                        data_dir: data_dir.clone(),
                    })
                    .map(|s| s.node_id)
                    .unwrap_or_else(|_| "validator".to_string());
                    Some(postfiat_node::fastpay_rpc_v2::FastPayRpcV2ServerConfig {
                        data_dir: data_dir.clone(),
                        bind_host: v2_bind_host,
                        tls_port,
                        tls_cert_path,
                        tls_key_path,
                        tls_client_ca_path,
                        event_log: event_log.clone(),
                        node_id,
                        timeout_ms,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            rpc_serve_with_report_and_fastpay_v2(
                RpcServeOptions {
                    data_dir,
                    spool_dir,
                    ready_file,
                    bind_host,
                    port,
                    max_requests,
                    timeout_ms,
                    child_timeout_ms,
                    event_log,
                    allow_mempool_submit,
                    allow_mempool_submit_finality,
                    allow_orchard_batch_create,
                    owned_lane_enabled,
                    allow_private_action_admission,
                    finality_topology_file,
                    finality_key_file,
                    finality_proposal_key_file,
                    finality_signer_socket,
                    finality_artifact_root,
                    finality_timeout_ms,
                    finality_send_retries,
                    finality_retry_backoff_ms,
                    finality_vote_phase_deadline_ms,
                    finality_quorum_early_full_propagation,
                    max_mempool_submit_per_peer,
                    max_mempool_submit_total,
                    max_orchard_batch_create_per_peer,
                    max_orchard_batch_create_total,
                    max_orchard_batch_create_concurrent,
                    max_child_dispatch_concurrent,
                    max_child_dispatch_per_peer,
                    keep_alive,
                    rpc_profile,
                    max_replica_lag_blocks,
                },
                fastpay_v2_cfg,
                &mut std::io::stdout().lock(),
            )
        }
        "validator-signer-serve" => {
            let key_file = flag_value(flags, "--key-file")
                .map(PathBuf::from)
                .ok_or_else(|| "validator-signer-serve requires --key-file".to_string())?;
            let socket = flag_value(flags, "--socket")
                .map(PathBuf::from)
                .ok_or_else(|| "validator-signer-serve requires --socket".to_string())?;
            let allowed_peer_uids = flags
                .windows(2)
                .filter(|window| window[0] == "--allow-peer-uid")
                .map(|window| {
                    window[1]
                        .parse::<u32>()
                        .map_err(|_| "--allow-peer-uid must be a u32".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let deadline_ms = flag_value(flags, "--deadline-ms")
                .map(str::parse::<u64>)
                .transpose()
                .map_err(|_| "--deadline-ms must be a u64".to_string())?
                .unwrap_or(postfiat_node::VALIDATOR_SIGNER_DEFAULT_DEADLINE_MS);
            postfiat_node::validator_signer_serve_with_roles(
                postfiat_node::ValidatorSignerServeOptions {
                    state_dir: flag_value(flags, "--state-dir")
                        .map(PathBuf::from)
                        .ok_or_else(|| "validator-signer-serve requires --state-dir".to_string())?,
                    initialize_state: flag_present(flags, "--initialize-state"),
                    chain_id: flag_value(flags, "--chain-id").map(str::to_string),
                    genesis_hash: flag_value(flags, "--genesis-hash").map(str::to_string),
                    min_height: flag_value(flags, "--min-height")
                        .map(str::parse::<u64>)
                        .transpose()
                        .map_err(|_| "--min-height must be a u64".to_string())?,
                    import_owned_locks: flag_value(flags, "--import-owned-locks")
                        .map(PathBuf::from),
                    import_fastswap_state: flag_value(flags, "--import-fastswap-state")
                        .map(PathBuf::from),
                    import_consensus_marks: flag_value(flags, "--import-consensus-marks")
                        .map(PathBuf::from),
                    key_file,
                    proposal_key_file: flag_value(flags, "--proposal-key-file").map(PathBuf::from),
                    socket: socket.clone(),
                    allowed_peer_uids,
                    socket_group: flag_value(flags, "--socket-group").map(str::to_string),
                    deadline_ms,
                    max_connections: None,
                },
                flag_value(flags, "--link-key-file").map(std::path::Path::new),
                flag_value(flags, "--committee-key-file").map(std::path::Path::new),
                |description| {
                    let ready = serde_json::json!({
                        "schema": "postfiat.validator_signer.ready.v1",
                        "socket": socket.display().to_string(),
                        "describe": description,
                    });
                    println!("{ready}");
                    if let Err(error) = postfiat_node::notify_systemd_ready() {
                        eprintln!("validator-signer-serve: systemd notify failed: {error}");
                    }
                },
            )
            .map_err(|error| format!("validator-signer-serve failed: {error}"))
        }
        "validator-signer-lower-marks" => {
            // Offline, with the signer stopped (it holds the guard lock), as
            // the signer user: the node user cannot open the guard directory.
            let state_dir = flag_value(flags, "--state-dir").ok_or("missing --state-dir")?;
            let committed_height = flag_value(flags, "--committed-height")
                .ok_or("missing --committed-height")?
                .parse::<u64>()
                .map_err(|_| "--committed-height must be a u64".to_string())?;
            let to_height = flag_value(flags, "--to-height")
                .ok_or("missing --to-height")?
                .parse::<u64>()
                .map_err(|_| "--to-height must be a u64".to_string())?;
            let reason = flag_value(flags, "--reason").ok_or("missing --reason")?;
            let key_file = flag_value(flags, "--key-file");
            let proposal_key_file = flag_value(flags, "--proposal-key-file");
            if proposal_key_file.is_some() && key_file.is_none() {
                return Err(
                    "validator-signer-lower-marks requires --key-file with --proposal-key-file"
                        .to_string(),
                );
            }
            let consensus_export = flag_value(flags, "--consensus-export")
                .map(|path| -> Result<postfiat_node::ConsensusSignerExportV1, String> {
                    if key_file.is_none() {
                        return Err(
                            "validator-signer-lower-marks requires --key-file with --consensus-export"
                                .to_string(),
                        );
                    }
                    let raw = std::fs::read(path)
                        .map_err(|error| format!("read --consensus-export {path}: {error}"))?;
                    serde_json::from_slice(&raw)
                        .map_err(|error| format!("parse --consensus-export {path}: {error}"))
                })
                .transpose()?;
            let key_binding = match (&consensus_export, key_file) {
                (Some(_), Some(key_file)) => Some(
                    postfiat_node::load_validator_signer_role_binding(
                        Path::new(key_file),
                        proposal_key_file.map(Path::new),
                        flag_value(flags, "--committee-key-file").map(Path::new),
                    )
                    .map_err(|error| format!("validator-signer-lower-marks failed: {error}"))?,
                ),
                _ => None,
            };
            let bound_export = match (&consensus_export, &key_binding) {
                (Some(export), Some((key_fingerprints, vote_keys))) => {
                    Some(postfiat_node::LowerMarksConsensusExport {
                        export,
                        key_fingerprints,
                        vote_keys,
                    })
                }
                _ => None,
            };
            let lowered = postfiat_node::lower_validator_signer_marks(
                Path::new(state_dir),
                committed_height,
                to_height,
                reason,
                bound_export,
            )
            .map_err(|error| format!("validator-signer-lower-marks failed: {error}"))?;
            let mut output = serde_json::json!({
                "schema": "postfiat-validator-signer-lowered-v1",
                "committed_height": committed_height,
                "to_height": to_height,
                "lowered": lowered,
                "journal": Path::new(state_dir).join("lowered.journal").display().to_string(),
            });
            if let Some(export) = consensus_export.as_ref() {
                if let Some(floor) = export.lower_marks_floor() {
                    output["consensus_export_floor"] = serde_json::json!(floor);
                }
                output["consensus_export_validator_id"] = serde_json::json!(export.validator_id);
            }
            println!("{output}");
            Ok(())
        }
        "validator-keys" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators = flag_value(flags, "--validators")
                .unwrap_or("4")
                .parse::<u32>()
                .map_err(|_| "--validators must be a u32".to_string())?;
            let keys = validator_keys(ValidatorKeysOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                local_only: false,
            })
            .map_err(|error| format!("validator key generation failed: {error}"))?;
            let json = serde_json::to_string_pretty(&keys)
                .map_err(|error| format!("validator key serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "validator-key-stage" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let source_key_file =
                flag_value(flags, "--source-key-file").ok_or("missing --source-key-file")?;
            let validator_id = flag_value(flags, "--validator-id")
                .ok_or("missing --validator-id")?
                .to_string();
            let source_validator_id =
                flag_value(flags, "--source-validator-id").map(str::to_string);
            let report = stage_validator_key(ValidatorKeyStageOptions {
                data_dir: PathBuf::from(data_dir),
                source_key_file: PathBuf::from(source_key_file),
                validator_id,
                source_validator_id,
                replace: flag_present(flags, "--replace"),
            })
            .map_err(|error| format!("validator key staging failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("validator key staging serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "validate-local-keys" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators = flag_value(flags, "--validators")
                .unwrap_or("4")
                .parse::<u32>()
                .map_err(|_| "--validators must be a u32".to_string())?;
            let local_only = flag_present(flags, "--local-only");
            let report = validate_local_keys(ValidatorKeysOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                local_only,
            })
            .map_err(|error| format!("local key validation failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("local key validation serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "run" => {
            require_transactional_or_unsafe_devnet_json_storage(flags, "node run service")?;
            let mode = flag_value(flags, "--mode").unwrap_or("once");
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            match mode {
                "once" => {
                    let report = run_once(NodeOptions { data_dir })
                        .map_err(|error| format!("run failed: {error}"))?;
                    let json = report
                        .to_json()
                        .map_err(|error| format!("run report serialization failed: {error}"))?;
                    print!("{json}");
                }
                "peer-certified" | "peer_certified" => {
                    let options = run_peer_certified_loop_options(flags, data_dir)?;
                    let report = transport_peer_certified_batch_loop(options)
                        .map_err(|error| format!("peer-certified run failed: {error}"))?;
                    let json = serde_json::to_string_pretty(&report).map_err(|error| {
                        format!("peer-certified run serialization failed: {error}")
                    })?;
                    println!("{json}");
                }
                _ => return Err("--mode must be once or peer-certified".to_string()),
            }
            Ok(())
        }
        "status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let expect_height = flag_value(flags, "--expect-height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--expect-height must be a u64".to_string())
                })
                .transpose()?;
            let report = status(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("status failed: {error}"))?;
            let json = report
                .to_json()
                .map_err(|error| format!("status report serialization failed: {error}"))?;
            print!("{json}");
            if let Some(expected) = expect_height {
                if report.block_height != expected {
                    return Err(format!(
                        "status expected block_height {expected}, got {}",
                        report.block_height
                    ));
                }
            }
            Ok(())
        }
        "history-status" => {
            let options = parse_history_options(flags)?;
            let report = history_status(options)
                .map_err(|error| format!("history-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("history status serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "history-prune-plan" | "history-can-prune" => {
            let options = parse_history_options(flags)?;
            let report = history_prune_plan(options)
                .map_err(|error| format!("history-prune-plan failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("history prune-plan serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "history-prune" => {
            let options = parse_history_options(flags)?;
            let report =
                history_prune(options).map_err(|error| format!("history-prune failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("history prune serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "history-prune-recover" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = history_prune_recover(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("history-prune-recover failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("history prune recovery serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "history-checkpoint-rebuild-from-archive" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
            let report = history_checkpoint_rebuild_from_archive(
                HistoryCheckpointRebuildFromArchiveOptions {
                    data_dir: PathBuf::from(data_dir),
                    backup_file: PathBuf::from(backup_file),
                },
            )
            .map_err(|error| format!("history-checkpoint-rebuild-from-archive failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("history checkpoint rebuild serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "history-archive-handoff-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let from_height = parse_u64_flag(flags, "--from-height")?;
            let to_height = parse_u64_flag(flags, "--to-height")?;
            let archive_uri = flag_value(flags, "--archive-uri").map(str::to_string);
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let proof = create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
                data_dir: PathBuf::from(data_dir),
                from_height,
                to_height,
                archive_uri,
                output_file: PathBuf::from(output_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("history-archive-handoff-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&proof).map_err(|error| {
                format!("history archive handoff serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "history-archive-handoff-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let proof_file = flag_value(flags, "--proof-file").ok_or("missing --proof-file")?;
            let report = verify_history_archive_handoff(HistoryArchiveHandoffVerifyOptions {
                data_dir: PathBuf::from(data_dir),
                proof_file: PathBuf::from(proof_file),
            })
            .map_err(|error| format!("history-archive-handoff-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("history archive handoff verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "archive-export-window" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let from_height = parse_u64_flag(flags, "--from-height")?;
            let to_height = parse_u64_flag(flags, "--to-height")?;
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let bundle = export_history_archive_window(HistoryArchiveWindowExportOptions {
                data_dir: PathBuf::from(data_dir),
                from_height,
                to_height,
                archive_uri: flag_value(flags, "--archive-uri").map(str::to_string),
                output_file: PathBuf::from(output_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("archive-export-window failed: {error}"))?;
            let json = serde_json::to_string_pretty(&bundle)
                .map_err(|error| format!("archive export window serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "archive-window-verify" => {
            let bundle_file = flag_value(flags, "--bundle-file").ok_or("missing --bundle-file")?;
            let report = verify_history_archive_window_bundle(HistoryArchiveWindowVerifyOptions {
                bundle_file: PathBuf::from(bundle_file),
            })
            .map_err(|error| format!("archive-window-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("archive window verify serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "archive-window-import" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let bundle_file = flag_value(flags, "--bundle-file").ok_or("missing --bundle-file")?;
            let report = import_history_archive_window(HistoryArchiveWindowImportOptions {
                data_dir: PathBuf::from(data_dir),
                bundle_file: PathBuf::from(bundle_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("archive-window-import failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("archive window import serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "archive-window-backfill" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let source_host = flag_value(flags, "--source-host")
                .ok_or("missing --source-host")?
                .to_string();
            let source_rpc_port = parse_u16_flag(flags, "--source-rpc-port")?;
            let from_height = parse_u64_flag(flags, "--from-height")?;
            let to_height = parse_u64_flag(flags, "--to-height")?;
            let work_dir = flag_value(flags, "--work-dir")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("reports/archive-window-backfill"));
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("5000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let report = archive_window_backfill(ArchiveWindowBackfillOptions {
                data_dir,
                source_host,
                source_rpc_port,
                work_dir,
                from_height,
                to_height,
                archive_uri: flag_value(flags, "--archive-uri").map(str::to_string),
                timeout_ms,
                overwrite: flag_present(flags, "--overwrite"),
            })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("archive window backfill serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "private-action-resolve" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let intent_id = flag_value(flags, "--intent-id").ok_or("missing --intent-id")?;
            let abandon = flag_present(flags, "--abandon");
            let reason = flag_value(flags, "--reason");
            if abandon && reason.is_none() {
                return Err("--abandon needs --reason TEXT".to_string());
            }
            if !abandon && reason.is_some() {
                return Err("--reason is only used with --abandon".to_string());
            }
            let now_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|error| format!("system clock: {error}"))?
                .as_secs();
            let report = postfiat_node::private_action_resolve(
                Path::new(data_dir),
                intent_id,
                if abandon { reason } else { None },
                now_unix,
            )
            .map_err(|error| format!("private-action-resolve failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("private-action-resolve serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "block-proposer" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let block_height = flag_value(flags, "--height")
                .ok_or("missing --height")?
                .parse::<u64>()
                .map_err(|_| "--height must be a u64".to_string())?;
            let view = flag_value(flags, "--view")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--view must be a u64".to_string())?;
            let report = block_proposer(BlockProposerOptions {
                data_dir: PathBuf::from(data_dir),
                block_height,
                view,
            })
            .map_err(|error| format!("block-proposer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("block proposer serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "metrics" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = metrics(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("metrics failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("metrics serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        #[cfg(debug_assertions)]
        "faucet" => {
            let key_file = if flag_present(flags, "--key-file") {
                let path = flag_value(flags, "--key-file")
                    .ok_or_else(|| "--key-file requires a path".to_string())?;
                faucet_key_from_file(Path::new(path))
            } else {
                let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
                faucet_key(NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                })
            }
            .map_err(|error| format!("faucet failed: {error}"))?;
            let json = serde_json::to_string_pretty(&key_file)
                .map_err(|error| format!("faucet serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "owned-apply" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let cert_file = flag_value(flags, "--cert-file")
                .ok_or_else(|| "--cert-file <path> is required".to_string())?;
            let cert_json = std::fs::read_to_string(&cert_file)
                .map_err(|error| format!("owned-apply: read cert file failed: {error}"))?;
            let summary = owned_apply(
                NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                },
                &cert_json,
            )
            .map_err(|error| format!("owned-apply failed: {error}"))?;
            println!("{summary}");
            Ok(())
        }
        "owned-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let order_file = flag_value(flags, "--order-file")
                .ok_or_else(|| "--order-file <path> is required".to_string())?;
            let validator_id = flag_value(flags, "--validator-id")
                .ok_or_else(|| "--validator-id <id> is required".to_string())?;
            let order_json = std::fs::read_to_string(&order_file)
                .map_err(|error| format!("owned-sign: read order file failed: {error}"))?;
            let vote = owned_sign(
                NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                },
                &order_json,
                &validator_id,
            )
            .map_err(|error| format!("owned-sign failed: {error}"))?;
            println!("{vote}");
            Ok(())
        }
        "owned-unwrap-apply" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let cert_file = flag_value(flags, "--cert-file")
                .ok_or_else(|| "--cert-file <path> is required".to_string())?;
            let cert_json = std::fs::read_to_string(&cert_file)
                .map_err(|error| format!("owned-unwrap-apply: read cert file failed: {error}"))?;
            let summary = owned_unwrap_apply(
                NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                },
                &cert_json,
            )
            .map_err(|error| format!("owned-unwrap-apply failed: {error}"))?;
            println!("{summary}");
            Ok(())
        }
        "owned-unwrap-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let order_file = flag_value(flags, "--order-file")
                .ok_or_else(|| "--order-file <path> is required".to_string())?;
            let validator_id = flag_value(flags, "--validator-id")
                .ok_or_else(|| "--validator-id <id> is required".to_string())?;
            let order_json = std::fs::read_to_string(&order_file)
                .map_err(|error| format!("owned-unwrap-sign: read order file failed: {error}"))?;
            let vote = owned_unwrap_sign(
                NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                },
                &order_json,
                &validator_id,
            )
            .map_err(|error| format!("owned-unwrap-sign failed: {error}"))?;
            println!("{vote}");
            Ok(())
        }
        "checkpoint-pending" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let summary = checkpoint_pending(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("checkpoint-pending failed: {error}"))?;
            println!("{summary}");
            Ok(())
        }
        "owned-safe-unlock" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let summary = owned_safe_unlock(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("owned-safe-unlock failed: {error}"))?;
            println!("{summary}");
            Ok(())
        }
        "fastpay-wal-export-v1" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let summary = fastpay_wal_export_v1(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("fastpay-wal-export-v1 failed: {error}"))?;
            println!("{summary}");
            Ok(())
        }
        "wallet-keygen" => {
            let chain_id = flag_value(flags, "--chain-id").unwrap_or(DEFAULT_CHAIN_ID);
            let master_seed_hex = required_secret_flag(
                flags,
                "--master-seed-hex",
                "--master-seed-hex-file",
                "wallet master seed",
            )?;
            let account_index = flag_value(flags, "--account-index")
                .unwrap_or("0")
                .parse::<u32>()
                .map_err(|_| "--account-index must be a u32".to_string())?;
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
            let report = wallet_keygen(WalletKeygenOptions {
                chain_id: chain_id.to_string(),
                master_seed_hex: master_seed_hex.to_string(),
                account_index,
                key_file: PathBuf::from(key_file),
                backup_file: PathBuf::from(backup_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("wallet-keygen failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("wallet-keygen serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "wallet-restore" => {
            let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let report = wallet_restore(WalletRestoreOptions {
                backup_file: PathBuf::from(backup_file),
                key_file: PathBuf::from(key_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("wallet-restore failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("wallet-restore serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "wallet-sign-transfer" | "wallet_sign_transfer" => {
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let sign_options = if let Some(quote_file) = flag_value(flags, "--quote-file") {
                for flag in [
                    "--chain-id",
                    "--genesis-hash",
                    "--protocol-version",
                    "--to",
                    "--amount",
                    "--fee",
                    "--sequence",
                ] {
                    if flag_value(flags, flag).is_some() {
                        return Err(format!("{flag} cannot be used with --quote-file"));
                    }
                }
                let quote = read_wallet_sign_transfer_quote_file(Path::new(quote_file))?;
                if let Some((owner, _)) = signing_appointment(flags)? {
                    if owner.to_string() != quote.from {
                        return Err(
                            "transfer quote sender does not match the signing account".into()
                        );
                    }
                }
                WalletSignTransferOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: quote.chain_id,
                    genesis_hash: quote.genesis_hash,
                    protocol_version: quote.protocol_version,
                    to: quote.to,
                    amount: quote.amount,
                    fee: quote.minimum_fee,
                    sequence: quote.sequence,
                }
            } else {
                let chain_id = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
                let genesis_hash =
                    flag_value(flags, "--genesis-hash").ok_or("missing --genesis-hash")?;
                let protocol_version = flag_value(flags, "--protocol-version")
                    .ok_or("missing --protocol-version")?
                    .parse::<u32>()
                    .map_err(|_| "--protocol-version must be a u32".to_string())?;
                let to = flag_value(flags, "--to").ok_or("missing --to")?;
                let amount = flag_value(flags, "--amount")
                    .ok_or("missing --amount")?
                    .parse::<u64>()
                    .map_err(|_| "--amount must be a u64".to_string())?;
                let fee = flag_value(flags, "--fee")
                    .ok_or("missing --fee")?
                    .parse::<u64>()
                    .map_err(|_| "--fee must be a u64".to_string())?;
                let sequence = flag_value(flags, "--sequence")
                    .ok_or("missing --sequence")?
                    .parse::<u64>()
                    .map_err(|_| "--sequence must be a u64".to_string())?;
                WalletSignTransferOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: chain_id.to_string(),
                    genesis_hash: genesis_hash.to_string(),
                    protocol_version,
                    to: to.to_string(),
                    amount,
                    fee,
                    sequence,
                }
            };
            let signed = match signing_appointment(flags)? {
                #[cfg(feature = "new-devnet-accounts")]
                Some((owner, epoch)) => {
                    postfiat_node::wallet_sign_transfer_appointed(sign_options, owner, epoch)
                }
                _ => wallet_sign_transfer(sign_options),
            }
            .map_err(|error| format!("wallet-sign-transfer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&signed)
                .map_err(|error| format!("wallet-sign-transfer serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "wallet-sign-asset-transaction" | "wallet_sign_asset_transaction" => {
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let sign_options = if let Some(quote_file) = flag_value(flags, "--quote-file") {
                for flag in [
                    "--chain-id",
                    "--genesis-hash",
                    "--protocol-version",
                    "--fee",
                    "--sequence",
                    "--operation-json",
                ] {
                    if flag_value(flags, flag).is_some() {
                        return Err(format!("{flag} cannot be used with --quote-file"));
                    }
                }
                let quote = read_wallet_sign_asset_transaction_quote_file(Path::new(quote_file))?;
                WalletSignAssetTransactionOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: quote.chain_id,
                    genesis_hash: quote.genesis_hash,
                    protocol_version: quote.protocol_version,
                    fee: quote.minimum_fee,
                    sequence: quote.sequence,
                    expected_source: Some(quote.source),
                    operation: quote.operation,
                }
            } else {
                let chain_id = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
                let genesis_hash =
                    flag_value(flags, "--genesis-hash").ok_or("missing --genesis-hash")?;
                let protocol_version = flag_value(flags, "--protocol-version")
                    .ok_or("missing --protocol-version")?
                    .parse::<u32>()
                    .map_err(|_| "--protocol-version must be a u32".to_string())?;
                let fee = flag_value(flags, "--fee")
                    .ok_or("missing --fee")?
                    .parse::<u64>()
                    .map_err(|_| "--fee must be a u64".to_string())?;
                let sequence = flag_value(flags, "--sequence")
                    .ok_or("missing --sequence")?
                    .parse::<u64>()
                    .map_err(|_| "--sequence must be a u64".to_string())?;
                let operation_json =
                    flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
                let operation = serde_json::from_str::<postfiat_types::AssetTransactionOperation>(
                    operation_json,
                )
                .map_err(|error| {
                    format!("--operation-json is not a valid asset operation: {error}")
                })?;
                WalletSignAssetTransactionOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: chain_id.to_string(),
                    genesis_hash: genesis_hash.to_string(),
                    protocol_version,
                    fee,
                    sequence,
                    expected_source: None,
                    operation,
                }
            };
            let signed = match signing_appointment(flags)? {
                #[cfg(feature = "new-devnet-accounts")]
                Some((owner, epoch)) => postfiat_node::wallet_sign_asset_transaction_appointed(
                    sign_options,
                    owner,
                    epoch,
                ),
                _ => wallet_sign_asset_transaction(sign_options),
            }
            .map_err(|error| format!("wallet-sign-asset-transaction failed: {error}"))?;
            let json = serde_json::to_string_pretty(&signed).map_err(|error| {
                format!("wallet-sign-asset-transaction serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "wallet-sign-escrow-transaction" | "wallet_sign_escrow_transaction" => {
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let sign_options = if let Some(quote_file) = flag_value(flags, "--quote-file") {
                for flag in [
                    "--chain-id",
                    "--genesis-hash",
                    "--protocol-version",
                    "--fee",
                    "--sequence",
                    "--operation-json",
                ] {
                    if flag_value(flags, flag).is_some() {
                        return Err(format!("{flag} cannot be used with --quote-file"));
                    }
                }
                let quote = read_wallet_sign_escrow_transaction_quote_file(Path::new(quote_file))?;
                WalletSignEscrowTransactionOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: quote.chain_id,
                    genesis_hash: quote.genesis_hash,
                    protocol_version: quote.protocol_version,
                    fee: quote.minimum_fee,
                    sequence: quote.sequence,
                    expected_source: Some(quote.source),
                    operation: quote.operation,
                }
            } else {
                let chain_id = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
                let genesis_hash =
                    flag_value(flags, "--genesis-hash").ok_or("missing --genesis-hash")?;
                let protocol_version = flag_value(flags, "--protocol-version")
                    .ok_or("missing --protocol-version")?
                    .parse::<u32>()
                    .map_err(|_| "--protocol-version must be a u32".to_string())?;
                let fee = flag_value(flags, "--fee")
                    .ok_or("missing --fee")?
                    .parse::<u64>()
                    .map_err(|_| "--fee must be a u64".to_string())?;
                let sequence = flag_value(flags, "--sequence")
                    .ok_or("missing --sequence")?
                    .parse::<u64>()
                    .map_err(|_| "--sequence must be a u64".to_string())?;
                let operation_json =
                    flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
                let operation = serde_json::from_str::<postfiat_types::EscrowTransactionOperation>(
                    operation_json,
                )
                .map_err(|error| {
                    format!("--operation-json is not a valid escrow operation: {error}")
                })?;
                WalletSignEscrowTransactionOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: chain_id.to_string(),
                    genesis_hash: genesis_hash.to_string(),
                    protocol_version,
                    fee,
                    sequence,
                    expected_source: None,
                    operation,
                }
            };
            let signed = match signing_appointment(flags)? {
                #[cfg(feature = "new-devnet-accounts")]
                Some((owner, epoch)) => postfiat_node::wallet_sign_escrow_transaction_appointed(
                    sign_options,
                    owner,
                    epoch,
                ),
                _ => wallet_sign_escrow_transaction(sign_options),
            }
            .map_err(|error| format!("wallet-sign-escrow-transaction failed: {error}"))?;
            let json = serde_json::to_string_pretty(&signed).map_err(|error| {
                format!("wallet-sign-escrow-transaction serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "wallet-sign-offer-transaction" | "wallet_sign_offer_transaction" => {
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let sign_options = if let Some(quote_file) = flag_value(flags, "--quote-file") {
                for flag in [
                    "--chain-id",
                    "--genesis-hash",
                    "--protocol-version",
                    "--fee",
                    "--sequence",
                    "--operation-json",
                ] {
                    if flag_value(flags, flag).is_some() {
                        return Err(format!("{flag} cannot be used with --quote-file"));
                    }
                }
                let quote = read_wallet_sign_offer_transaction_quote_file(Path::new(quote_file))?;
                WalletSignOfferTransactionOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: quote.chain_id,
                    genesis_hash: quote.genesis_hash,
                    protocol_version: quote.protocol_version,
                    fee: quote.minimum_fee,
                    sequence: quote.sequence,
                    expected_source: Some(quote.source),
                    operation: quote.operation,
                }
            } else {
                let chain_id = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
                let genesis_hash =
                    flag_value(flags, "--genesis-hash").ok_or("missing --genesis-hash")?;
                let protocol_version = flag_value(flags, "--protocol-version")
                    .ok_or("missing --protocol-version")?
                    .parse::<u32>()
                    .map_err(|_| "--protocol-version must be a u32".to_string())?;
                let fee = flag_value(flags, "--fee")
                    .ok_or("missing --fee")?
                    .parse::<u64>()
                    .map_err(|_| "--fee must be a u64".to_string())?;
                let sequence = flag_value(flags, "--sequence")
                    .ok_or("missing --sequence")?
                    .parse::<u64>()
                    .map_err(|_| "--sequence must be a u64".to_string())?;
                let operation_json =
                    flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
                let operation = serde_json::from_str::<postfiat_types::OfferTransactionOperation>(
                    operation_json,
                )
                .map_err(|error| {
                    format!("--operation-json is not a valid offer operation: {error}")
                })?;
                WalletSignOfferTransactionOptions {
                    key_file: PathBuf::from(key_file),
                    chain_id: chain_id.to_string(),
                    genesis_hash: genesis_hash.to_string(),
                    protocol_version,
                    fee,
                    sequence,
                    expected_source: None,
                    operation,
                }
            };
            let signed = match signing_appointment(flags)? {
                #[cfg(feature = "new-devnet-accounts")]
                Some((owner, epoch)) => postfiat_node::wallet_sign_offer_transaction_appointed(
                    sign_options,
                    owner,
                    epoch,
                ),
                _ => wallet_sign_offer_transaction(sign_options),
            }
            .map_err(|error| format!("wallet-sign-offer-transaction failed: {error}"))?;
            let json = serde_json::to_string_pretty(&signed).map_err(|error| {
                format!("wallet-sign-offer-transaction serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "wallet-test-vector" => {
            let chain_id = flag_value(flags, "--chain-id").unwrap_or(DEFAULT_CHAIN_ID);
            let validator_count = flag_value(flags, "--validators")
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| "--validators must be a u32".to_string())?;
            let master_seed_hex = required_secret_flag(
                flags,
                "--master-seed-hex",
                "--master-seed-hex-file",
                "wallet test-vector master seed",
            )?;
            let account_index = flag_value(flags, "--account-index")
                .unwrap_or("0")
                .parse::<u32>()
                .map_err(|_| "--account-index must be a u32".to_string())?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let sequence = flag_value(flags, "--sequence")
                .unwrap_or("1")
                .parse::<u64>()
                .map_err(|_| "--sequence must be a u64".to_string())?;
            let signature_seed_hex = if flag_value(flags, "--signature-seed-hex").is_some()
                || flag_value(flags, "--signature-seed-hex-file").is_some()
            {
                required_secret_flag(
                    flags,
                    "--signature-seed-hex",
                    "--signature-seed-hex-file",
                    "wallet test-vector signature seed",
                )?
            } else {
                Zeroizing::new(
                    "1f1e1d1c1b1a191817161514131211100f0e0d0c0b0a09080706050403020100".to_string(),
                )
            };
            let report = wallet_test_vector(WalletTestVectorOptions {
                chain_id: chain_id.to_string(),
                validator_count,
                master_seed_hex: master_seed_hex.to_string(),
                account_index,
                to: to.to_string(),
                amount,
                sequence,
                signature_seed_hex: signature_seed_hex.to_string(),
            })
            .map_err(|error| format!("wallet-test-vector failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("wallet-test-vector serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "orchard-test-vector" => {
            let chain_id = flag_value(flags, "--chain-id").unwrap_or(DEFAULT_CHAIN_ID);
            let validator_count = flag_value(flags, "--validators")
                .unwrap_or("5")
                .parse::<u32>()
                .map_err(|_| "--validators must be a u32".to_string())?;
            let spending_key_seed_hex = flag_value(flags, "--spending-key-seed-hex")
                .unwrap_or("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
            let value = flag_value(flags, "--value")
                .unwrap_or("7")
                .parse::<u64>()
                .map_err(|_| "--value must be a u64".to_string())?;
            let fee = flag_value(flags, "--fee")
                .unwrap_or("2")
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let build_seed_hex = flag_value(flags, "--build-seed-hex")
                .unwrap_or("101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f");
            let proof_seed_hex = flag_value(flags, "--proof-seed-hex")
                .unwrap_or("303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f");
            let signature_seed_hex = flag_value(flags, "--signature-seed-hex")
                .unwrap_or("4f4e4d4c4b4a494847464544434241403f3e3d3c3b3a39383736353433323130");
            let default_external_binding_hash = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f";
            let external_binding_hash = if flag_present(flags, "--no-external-binding") {
                None
            } else {
                Some(
                    flag_value(flags, "--external-binding-hash")
                        .unwrap_or(default_external_binding_hash)
                        .to_string(),
                )
            };
            let report = orchard_test_vector(OrchardTestVectorOptions {
                chain_id: chain_id.to_string(),
                validator_count,
                spending_key_seed_hex: spending_key_seed_hex.to_string(),
                value,
                fee,
                build_seed_hex: build_seed_hex.to_string(),
                proof_seed_hex: proof_seed_hex.to_string(),
                signature_seed_hex: signature_seed_hex.to_string(),
                external_binding_hash,
            })
            .map_err(|error| format!("orchard-test-vector failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("orchard-test-vector serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "transfer" => {
            require_direct_state_enabled("transfer")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let key_file = parse_transfer_key_file(flags, "transfer", Path::new(data_dir))?;
            let receipt = transfer(TransferOptions {
                data_dir: PathBuf::from(data_dir),
                key_file,
                to: to.to_string(),
                amount,
            })
            .map_err(|error| format!("transfer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&receipt)
                .map_err(|error| format!("receipt serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "batch-transfer" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let key_file = parse_transfer_key_file(flags, "batch-transfer", Path::new(data_dir))?;
            let batch = create_transfer_batch(BatchTransferOptions {
                data_dir: PathBuf::from(data_dir),
                key_file,
                to: to.to_string(),
                amount,
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("batch-transfer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-submit-transfer" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let key_file =
                parse_transfer_key_file(flags, "mempool-submit-transfer", Path::new(data_dir))?;
            let entry = submit_transfer_to_mempool(TransferOptions {
                data_dir: PathBuf::from(data_dir),
                key_file,
                to: to.to_string(),
                amount,
            })
            .map_err(|error| format!("mempool-submit-transfer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&entry)
                .map_err(|error| format!("mempool entry serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-submit-signed-transfer" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let transfer_file =
                flag_value(flags, "--transfer-file").ok_or("missing --transfer-file")?;
            let entry = submit_signed_transfer_to_mempool(SignedTransferSubmitOptions {
                data_dir: PathBuf::from(data_dir),
                transfer_file: PathBuf::from(transfer_file),
            })
            .map_err(|error| format!("mempool-submit-signed-transfer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&entry)
                .map_err(|error| format!("mempool entry serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-submit-signed-payment-v2" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let signed_payment_v2_json = flag_value(flags, "--signed-payment-v2-json")
                .ok_or("missing --signed-payment-v2-json")?;
            let entry =
                submit_signed_payment_v2_json_to_mempool(SignedPaymentV2JsonSubmitOptions {
                    data_dir: PathBuf::from(data_dir),
                    signed_payment_v2_json: signed_payment_v2_json.to_string(),
                })
                .map_err(|error| format!("mempool-submit-signed-payment-v2 failed: {error}"))?;
            let json = serde_json::to_string_pretty(&entry)
                .map_err(|error| format!("mempool entry serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-submit-signed-asset-transaction" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let signed_asset_transaction_json =
                flag_value(flags, "--signed-asset-transaction-json")
                    .ok_or("missing --signed-asset-transaction-json")?;
            let entry = submit_signed_asset_transaction_json_to_mempool(
                SignedAssetTransactionJsonSubmitOptions {
                    data_dir: PathBuf::from(data_dir),
                    signed_asset_transaction_json: signed_asset_transaction_json.to_string(),
                },
            )
            .map_err(|error| format!("mempool-submit-signed-asset-transaction failed: {error}"))?;
            let json = serde_json::to_string_pretty(&entry)
                .map_err(|error| format!("mempool entry serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-submit-signed-escrow-transaction" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let signed_escrow_transaction_json =
                flag_value(flags, "--signed-escrow-transaction-json")
                    .ok_or("missing --signed-escrow-transaction-json")?;
            let entry = submit_signed_escrow_transaction_json_to_mempool(
                SignedEscrowTransactionJsonSubmitOptions {
                    data_dir: PathBuf::from(data_dir),
                    signed_escrow_transaction_json: signed_escrow_transaction_json.to_string(),
                },
            )
            .map_err(|error| format!("mempool-submit-signed-escrow-transaction failed: {error}"))?;
            let json = serde_json::to_string_pretty(&entry)
                .map_err(|error| format!("mempool entry serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-submit-signed-nft-transaction" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let signed_nft_transaction_json = flag_value(flags, "--signed-nft-transaction-json")
                .ok_or("missing --signed-nft-transaction-json")?;
            let entry = submit_signed_nft_transaction_json_to_mempool(
                SignedNftTransactionJsonSubmitOptions {
                    data_dir: PathBuf::from(data_dir),
                    signed_nft_transaction_json: signed_nft_transaction_json.to_string(),
                },
            )
            .map_err(|error| format!("mempool-submit-signed-nft-transaction failed: {error}"))?;
            let json = serde_json::to_string_pretty(&entry)
                .map_err(|error| format!("mempool entry serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-submit-signed-offer-transaction" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let signed_offer_transaction_json =
                flag_value(flags, "--signed-offer-transaction-json")
                    .ok_or("missing --signed-offer-transaction-json")?;
            let entry = submit_signed_offer_transaction_json_to_mempool(
                SignedOfferTransactionJsonSubmitOptions {
                    data_dir: PathBuf::from(data_dir),
                    signed_offer_transaction_json: signed_offer_transaction_json.to_string(),
                },
            )
            .map_err(|error| format!("mempool-submit-signed-offer-transaction failed: {error}"))?;
            let json = serde_json::to_string_pretty(&entry)
                .map_err(|error| format!("mempool entry serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let max_transactions = flag_value(flags, "--max-transactions")
                .unwrap_or("100")
                .parse::<usize>()
                .map_err(|_| "--max-transactions must be a usize".to_string())?;
            let batch = create_mempool_batch(MempoolBatchOptions {
                data_dir: PathBuf::from(data_dir),
                batch_file: PathBuf::from(batch_file),
                max_transactions,
            })
            .map_err(|error| format!("mempool-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "signed-asset-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let signed_files = flag_value(flags, "--signed-asset-transaction-files")
                .ok_or("missing --signed-asset-transaction-files")?
                .split(',')
                .filter(|entry| !entry.trim().is_empty())
                .map(|entry| PathBuf::from(entry.trim()))
                .collect::<Vec<_>>();
            let batch = create_signed_asset_transaction_batch(SignedAssetTransactionBatchOptions {
                data_dir: PathBuf::from(data_dir),
                batch_file: PathBuf::from(batch_file),
                signed_asset_transaction_files: signed_files,
            })
            .map_err(|error| format!("signed-asset-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("signed asset batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "mempool-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let mempool = mempool_state(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("mempool-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&mempool)
                .map_err(|error| format!("mempool serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "propose-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_kind = flag_value(flags, "--batch-kind").map(str::to_string);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let proposal_file =
                flag_value(flags, "--proposal-file").ok_or("missing --proposal-file")?;
            let view = flag_value(flags, "--view")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--view must be a u64".to_string())
                })
                .transpose()?;
            let timeout_certificate_file =
                flag_value(flags, "--timeout-certificate-file").map(PathBuf::from);
            let key_file = flag_value(flags, "--key-file").map(PathBuf::from);
            let validator_id = flag_value(flags, "--validator").map(str::to_string);
            let proposal = propose_batch(BatchProposalOptions {
                data_dir: PathBuf::from(data_dir),
                verify_block_log: !flag_present(flags, "--skip-block-log-verify"),
                batch_kind,
                batch_file: PathBuf::from(batch_file),
                proposal_file: PathBuf::from(proposal_file),
                view,
                timeout_certificate_file,
                key_file,
                validator_id,
            })
            .map_err(|error| format!("propose-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&proposal)
                .map_err(|error| format!("block proposal serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "apply-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let certificate_file = flag_value(flags, "--certificate-file").map(PathBuf::from);
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: PathBuf::from(data_dir),
                batch_file: PathBuf::from(batch_file),
                certificate_file,
            })
            .map_err(|error| format!("apply-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&receipts)
                .map_err(|error| format!("receipt serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-validator-set" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let validator_count = flag_value(flags, "--validator-count")
                .ok_or("missing --validator-count")?
                .parse::<u32>()
                .map_err(|_| "--validator-count must be a u32".to_string())?;
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_validator_set(RatifyValidatorSetOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                validator_count,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("ratify-validator-set failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-solana-exit-open"
        | "ratify-solana-exit-retire"
        | "ratify-solana-exit-close"
        | "ratify-solana-exit-paid"
        | "ratify-solana-exit-min-withdrawal"
        | "ratify-solana-exit-refund" => {
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let height = flag_value(flags, "--height")
                .ok_or("missing proposal --height")?
                .parse::<u64>()
                .map_err(|_| "invalid proposal height")?;
            let kind = if command == "ratify-solana-exit-open" {
                postfiat_types::solana_exit::OPEN.to_owned()
            } else if command == "ratify-solana-exit-retire" {
                postfiat_types::solana_exit::RETIRE.to_owned()
            } else if command == "ratify-solana-exit-close" {
                postfiat_types::solana_exit::CLOSE.to_owned()
            } else if command == "ratify-solana-exit-min-withdrawal" {
                let atoms = flag_value(flags, "--atoms").ok_or("missing --atoms")?;
                let kind = format!("{}{atoms}", postfiat_types::solana_exit::MIN_WITHDRAWAL);
                postfiat_types::solana_exit::minimum_withdrawal(&kind)?;
                kind
            } else if command == "ratify-solana-exit-refund" {
                let packet = flag_value(flags, "--packet-hash").ok_or("missing --packet-hash")?;
                let slot = flag_value(flags, "--solana-slot").ok_or("missing --solana-slot")?;
                let signature =
                    flag_value(flags, "--signature-hex").ok_or("missing --signature-hex")?;
                let kind = format!(
                    "{}{packet}:{slot}:{signature}",
                    postfiat_types::solana_exit::REFUND
                );
                postfiat_types::solana_exit::refund_fields(&kind)?;
                kind
            } else {
                let packet = flag_value(flags, "--packet-hash").ok_or("missing --packet-hash")?;
                let slot = flag_value(flags, "--solana-slot").ok_or("missing --solana-slot")?;
                let index = flag_value(flags, "--payout-index").ok_or("missing --payout-index")?;
                let signature =
                    flag_value(flags, "--signature-hex").ok_or("missing --signature-hex")?;
                let kind = format!(
                    "{}{packet}:{slot}:{index}:{signature}",
                    postfiat_types::solana_exit::PAID
                );
                postfiat_types::solana_exit::payout_fields(&kind)?;
                kind
            };
            // The validators that will sign; by default every declared validator.
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let amendment = ratify_solana_exit_decision(RatifyGovernanceOptions {
                data_dir: PathBuf::from(
                    flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR),
                ),
                support,
                validators,
                kind,
                value: 1,
                activation_height: height,
                veto_until_height: 0,
                paused: false,
                amendment_file: PathBuf::from(
                    flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?,
                ),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&amendment).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "ratify-crypto-policy" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let value = flag_value(flags, "--version")
                .ok_or("missing --version")?
                .parse::<u32>()
                .map_err(|_| "--version must be a u32".to_string())?;
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: GOVERNANCE_KIND_CRYPTO_POLICY.to_string(),
                value,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("ratify-crypto-policy failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-bridge-witness-epoch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let value = flag_value(flags, "--witness-epoch")
                .ok_or("missing --witness-epoch")?
                .parse::<u32>()
                .map_err(|_| "--witness-epoch must be a u32".to_string())?;
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH.to_string(),
                value,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("ratify-bridge-witness-epoch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-authority-mode" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let mode = flag_value(flags, "--mode")
                .or_else(|| flag_value(flags, "--authority-mode"))
                .ok_or("missing --mode")?;
            let value = match mode {
                "0" | "foundation" | "foundation-retained" => GOVERNANCE_AUTHORITY_MODE_FOUNDATION,
                "1" | "cobalt" | "cobalt-ratified" | "cobalt-ratified-governance" => {
                    GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED
                }
                _ => {
                    return Err(
                        "--mode must be foundation|foundation-retained|0|cobalt|cobalt-ratified|1"
                            .to_string(),
                    );
                }
            };
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: GOVERNANCE_KIND_AUTHORITY_MODE.to_string(),
                value,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("ratify-authority-mode failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-orchard-pool-pause" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let value = match flag_value(flags, "--state").ok_or("missing --state")? {
                "paused" => 1,
                "resumed" => 0,
                _ => return Err("--state must be paused|resumed".to_string()),
            };
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: GOVERNANCE_KIND_ORCHARD_POOL_PAUSE.to_string(),
                value,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("ratify-orchard-pool-pause failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-atomic-swap-pause" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let value = match flag_value(flags, "--state").ok_or("missing --state")? {
                "paused" => 1,
                "resumed" => 0,
                _ => return Err("--state must be paused|resumed".to_string()),
            };
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE.to_string(),
                value,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("ratify-atomic-swap-pause failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-bridge-verification-activation-height" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let value = flag_value(flags, "--height")
                .or_else(|| flag_value(flags, "--bridge-verification-activation-height"))
                .ok_or("missing --height")?
                .parse::<u32>()
                .map_err(|_| "--height must be a u32".to_string())?;
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT.to_string(),
                value,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| {
                format!("ratify-bridge-verification-activation-height failed: {error}")
            })?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-atomic-swap-activation-height"
        | "ratify-rejected-tx-fee-activation-height"
        | "ratify-require-memo-activation-height"
        | "ratify-rejected-tx-fee-v2-activation-height"
        | "ratify-require-memo-v2-activation-height"
        | "ratify-recipient-format-v2-activation-height"
        | "ratify-fastpay-fee-v1-activation-height"
        | "ratify-nft-scaling-v1-activation-height"
        | "ratify-asset-gate-v1-activation-height"
        | "ratify-dex-fill-budget-v1-activation-height"
        | "ratify-dex-limit-price-v1-activation-height"
        | "ratify-dex-tick-lot-v1"
        | "ratify-orchard-deposit-binding-v1-activation-height"
        | "ratify-navcoin-vault-safety-v1-activation-height"
        | "ratify-vault-bridge-deposit-liveness-v1-activation-height"
        | "ratify-pfusdc-arc-recovery-v1-activation-height"
        | "ratify-orchard-ingress-binding-v1-activation-height"
        | "ratify-asset-orchard-sound-circuits-v1-activation-height"
        | "ratify-governance-bft-quorum-v1-activation-height"
        | "ratify-fastpay-committee-rules-v1-activation-height"
        | "ratify-fastpay-recovery-v2-activation-height"
        | "ratify-fastpay-pruning-v1-activation-height"
        | "ratify-fastpay-redemption-v1-activation-height"
        | "ratify-escrow-security-v2-activation-height"
        | "ratify-solana-epoch-history-bounds-v1-activation-height"
        | "ratify-navcoin-valuation-scale-v1-activation-height"
        | "ratify-orchard-aware-bridge-claim-activation-height"
        | "ratify-pfusdc-source-series-activation-height"
        | "ratify-solana-bridge-activation-height"
        | "ratify-replicated-state-v2-activation-height"
        | "ratify-bridge-exit-root-activation-height"
        | "ratify-external-lane-export-root-activation-height"
        | "ratify-consensus-v2-timeout-qc-merge-activation-height"
        | "ratify-shielded-atomic-batch-activation-height"
        | "ratify-recipient-format-activation-height"
        | "ratify-asset-orchard-pricing-enforcement-activation-height"
        | "ratify-asset-orchard-pricing-max-nav-age-blocks"
        | "ratify-asset-orchard-egress-policy-activation-height"
        | "ratify-vault-bridge-route-authority-activation-height" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let grid_kind;
            let (kind, command_specific_height_flag) = match command {
                "ratify-dex-tick-lot-v1" => {
                    grid_kind = format!("{}{}:{}:{}:{}",
                        postfiat_types::DEX_GRID_PREFIX,
                        flag_value(flags, "--base").ok_or("missing --base")?,
                        flag_value(flags, "--quote").ok_or("missing --quote")?,
                        flag_value(flags, "--lot").ok_or("missing --lot")?,
                        flag_value(flags, "--tick").ok_or("missing --tick")?,
                    );
                    postfiat_types::DexGrid::parse(&grid_kind)?;
                    (grid_kind.as_str(), "--height")
                }
                "ratify-atomic-swap-activation-height" => (
                    GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
                    "--atomic-swap-activation-height",
                ),
                "ratify-rejected-tx-fee-activation-height" => (
                    GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
                    "--rejected-tx-fee-activation-height",
                ),
                "ratify-require-memo-activation-height" => (
                    GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
                    "--require-memo-activation-height",
                ),
                "ratify-rejected-tx-fee-v2-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
                    "--rejected-tx-fee-v2-activation-height",
                ),
                "ratify-require-memo-v2-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
                    "--require-memo-v2-activation-height",
                ),
                "ratify-recipient-format-v2-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
                    "--recipient-format-v2-activation-height",
                ),
                "ratify-fastpay-fee-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
                    "--fastpay-fee-v1-activation-height",
                ),
                "ratify-nft-scaling-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
                    "--nft-scaling-v1-activation-height",
                ),
                "ratify-asset-gate-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
                    "--asset-gate-v1-activation-height",
                ),
                "ratify-dex-fill-budget-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT,
                    "--dex-fill-budget-v1-activation-height",
                ),
                "ratify-dex-limit-price-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT,
                    "--dex-limit-price-v1-activation-height",
                ),
                "ratify-orchard-deposit-binding-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT,
                    "--orchard-deposit-binding-v1-activation-height",
                ),
                "ratify-navcoin-vault-safety-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
                    "--navcoin-vault-safety-v1-activation-height",
                ),
                "ratify-vault-bridge-deposit-liveness-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT,
                    "--vault-bridge-deposit-liveness-v1-activation-height",
                ),
                "ratify-pfusdc-arc-recovery-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT,
                    "--pfusdc-arc-recovery-v1-activation-height",
                ),
                "ratify-orchard-ingress-binding-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
                    "--orchard-ingress-binding-v1-activation-height",
                ),
                "ratify-asset-orchard-sound-circuits-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT,
                    "--asset-orchard-sound-circuits-v1-activation-height",
                ),
                "ratify-governance-bft-quorum-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
                    "--governance-bft-quorum-v1-activation-height",
                ),
                "ratify-fastpay-committee-rules-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT,
                    "--fastpay-committee-rules-v1-activation-height",
                ),
                "ratify-fastpay-recovery-v2-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT,
                    "--fastpay-recovery-v2-activation-height",
                ),
                "ratify-fastpay-pruning-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT,
                    "--fastpay-pruning-v1-activation-height",
                ),
                "ratify-fastpay-redemption-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT,
                    "--fastpay-redemption-v1-activation-height",
                ),
                "ratify-escrow-security-v2-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT,
                    "--escrow-security-v2-activation-height",
                ),
                "ratify-solana-epoch-history-bounds-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
                    "--solana-epoch-history-bounds-v1-activation-height",
                ),
                "ratify-navcoin-valuation-scale-v1-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT,
                    "--navcoin-valuation-scale-v1-activation-height",
                ),
                "ratify-orchard-aware-bridge-claim-activation-height" => (
                    GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
                    "--orchard-aware-bridge-claim-activation-height",
                ),
                "ratify-solana-bridge-activation-height" => (
                    postfiat_types::SOLANA_ACTIVATION_HEIGHT,
                    "--solana-bridge-activation-height",
                ),
                "ratify-pfusdc-source-series-activation-height" => (
                    GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
                    "--pfusdc-source-series-activation-height",
                ),
                "ratify-replicated-state-v2-activation-height" => (
                    GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
                    "--replicated-state-v2-activation-height",
                ),
                "ratify-bridge-exit-root-activation-height" => (
                    GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
                    "--bridge-exit-root-activation-height",
                ),
                "ratify-external-lane-export-root-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT,
                    "--external-lane-export-root-activation-height",
                ),
                "ratify-consensus-v2-timeout-qc-merge-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT,
                    "--consensus-v2-timeout-qc-merge-activation-height",
                ),
                "ratify-shielded-atomic-batch-activation-height" => (
                    GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
                    "--shielded-atomic-batch-activation-height",
                ),
                "ratify-recipient-format-activation-height" => (
                    GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
                    "--recipient-format-activation-height",
                ),
                "ratify-asset-orchard-pricing-enforcement-activation-height" => (
                    GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
                    "--asset-orchard-pricing-enforcement-activation-height",
                ),
                "ratify-asset-orchard-pricing-max-nav-age-blocks" => (
                    GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS,
                    "--max-nav-age-blocks",
                ),
                "ratify-asset-orchard-egress-policy-activation-height" => (
                    postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
                    "--asset-orchard-egress-policy-activation-height",
                ),
                _ => (
                    GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
                    "--vault-bridge-route-authority-activation-height",
                ),
            };
            let value = flag_value(flags, "--height")
                .or_else(|| flag_value(flags, command_specific_height_flag))
                .ok_or("missing --height")?
                .parse::<u32>()
                .map_err(|_| "--height must be a u32".to_string())?;
            let activation_height = flag_value(flags, "--activation-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let veto_until_height = flag_value(flags, "--veto-until-height")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--veto-until-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: kind.to_string(),
                value,
                activation_height,
                veto_until_height,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-external-lane-release-cap" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let lane_id = flag_value(flags, "--lane-id").ok_or("missing --lane-id")?;
            let value = flag_value(flags, "--cap-bps")
                .ok_or("missing --cap-bps")?
                .parse::<u32>()
                .map_err(|_| "--cap-bps must be a u32".to_string())?;
            // The proposal slot the amendment is signed for: it gives each
            // request its own id, so a repeated halt is a new amendment.
            let activation_height = flag_value(flags, "--activation-height")
                .ok_or("missing --activation-height (the proposal slot)")?
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: postfiat_types::external_lane_release_cap_amendment_kind(lane_id),
                value,
                activation_height,
                veto_until_height: 0,
                paused: false,
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "external-lane-committee-binding" => {
            // Read-only: the committee move kind and binding of a lane,
            // epoch and root, as `ratify-external-lane-committee-epoch`
            // computes them.
            let lane_id = flag_value(flags, "--lane-id").ok_or("missing --lane-id")?;
            let epoch = flag_value(flags, "--committee-epoch")
                .ok_or("missing --committee-epoch")?
                .parse::<u32>()
                .map_err(|_| "--committee-epoch must be a u32".to_string())?;
            let root_hex =
                flag_value(flags, "--committee-root").ok_or("missing --committee-root")?;
            let root: [u8; 48] = hex_to_bytes(root_hex.trim_start_matches("0x"))
                .map_err(|error| format!("--committee-root hex invalid: {error}"))?
                .try_into()
                .map_err(|_| "--committee-root must be exactly 48 bytes".to_string())?;
            let json = serde_json::to_string_pretty(&serde_json::json!({
                "kind": postfiat_types::external_lane_committee_amendment_kind(
                    lane_id,
                    u64::from(epoch),
                    &root,
                ),
                "binding": postfiat_types::external_lane_committee_binding(
                    lane_id,
                    u64::from(epoch),
                    &root,
                ),
                "value": epoch,
            }))
            .map_err(|error| format!("binding serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-external-lane-committee-epoch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let lane_id = flag_value(flags, "--lane-id").ok_or("missing --lane-id")?;
            let epoch = flag_value(flags, "--committee-epoch")
                .ok_or("missing --committee-epoch")?
                .parse::<u32>()
                .map_err(|_| "--committee-epoch must be a u32".to_string())?;
            let root_hex =
                flag_value(flags, "--committee-root").ok_or("missing --committee-root")?;
            let root: [u8; 48] = hex_to_bytes(root_hex.trim_start_matches("0x"))
                .map_err(|error| format!("--committee-root hex invalid: {error}"))?
                .try_into()
                .map_err(|_| "--committee-root must be exactly 48 bytes".to_string())?;
            // The proposal slot the move is signed for: it gives each
            // request its own id, so a repeated move is a new amendment.
            let activation_height = flag_value(flags, "--activation-height")
                .ok_or("missing --activation-height (the proposal slot)")?
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: postfiat_types::external_lane_committee_amendment_kind(
                    lane_id,
                    u64::from(epoch),
                    &root,
                ),
                value: epoch,
                activation_height,
                veto_until_height: 0,
                paused: false,
                amendment_file: PathBuf::from(amendment_file),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ratify-asset-orchard-egress-policy" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let effective_height = flag_value(flags, "--effective-height")
                .ok_or("missing --effective-height")?
                .parse::<u32>()
                .map_err(|_| "--effective-height must be a u32".to_string())?;
            let record = postfiat_types::AssetOrchardEgressPolicyRecordV1::new(
                flag_value(flags, "--asset-id").ok_or("missing --asset-id")?,
                flag_value(flags, "--policy-id").ok_or("missing --policy-id")?,
                flag_value(flags, "--disclosure-schema-hash")
                    .ok_or("missing --disclosure-schema-hash")?,
                u64::from(effective_height),
            )
            .map_err(|error| format!("{command} failed: {error}"))?;
            let parse_height = |flag: &str| {
                flag_value(flags, flag)
                    .unwrap_or("0")
                    .parse::<u64>()
                    .map_err(|_| format!("{flag} must be a u64"))
            };
            let amendment = ratify_governance(RatifyGovernanceOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                kind: record.governance_kind(),
                value: effective_height,
                activation_height: parse_height("--activation-height")?,
                veto_until_height: parse_height("--veto-until-height")?,
                paused: flag_present(flags, "--paused"),
                amendment_file: PathBuf::from(
                    flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?,
                ),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment)
                .map_err(|error| format!("amendment serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "governance-authorization-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let validator = flag_value(flags, "--validator").ok_or("missing --validator")?;
            let validator_key_file =
                flag_value(flags, "--validator-key-file").ok_or("missing --validator-key-file")?;
            let proposal_slot = flag_value(flags, "--proposal-slot")
                .ok_or("missing --proposal-slot")?
                .parse::<u64>()
                .map_err(|_| "--proposal-slot must be a u64".to_string())?;
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let authorization_file =
                flag_value(flags, "--authorization-file").ok_or("missing --authorization-file")?;
            let authorization =
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: PathBuf::from(data_dir),
                    amendment_file: PathBuf::from(amendment_file),
                    validator: validator.to_string(),
                    validator_key_file: PathBuf::from(validator_key_file),
                    proposal_slot,
                    expires_at_height,
                    authorization_file: PathBuf::from(authorization_file),
                })
                .map_err(|error| format!("governance-authorization-sign failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&authorization)
                    .map_err(|error| format!("authorization serialization failed: {error}"))?
            );
            Ok(())
        }
        "ethereum-checkpoint-observe" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let ethereum_rpc =
                flag_value(flags, "--ethereum-rpc").ok_or("missing --ethereum-rpc")?;
            let block_number = flag_value(flags, "--block-number")
                .map(|value| value.parse::<u64>().map_err(|_| "invalid --block-number"))
                .transpose()?;
            let checkpoint_file =
                flag_value(flags, "--checkpoint-file").ok_or("missing --checkpoint-file")?;
            let checkpoint = observe_ethereum_checkpoint(EthereumCheckpointObserveOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                ethereum_rpc: ethereum_rpc.to_string(),
                block_number,
                checkpoint_file: PathBuf::from(checkpoint_file),
            })
            .map_err(|error| format!("ethereum-checkpoint-observe failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&checkpoint).map_err(|error| {
                    format!("Ethereum checkpoint serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "ethereum-receipt-proof-build" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let ethereum_rpc =
                flag_value(flags, "--ethereum-rpc").ok_or("missing --ethereum-rpc")?;
            let transaction_hash =
                flag_value(flags, "--transaction-hash").ok_or("missing --transaction-hash")?;
            let proof_file = flag_value(flags, "--proof-file").ok_or("missing --proof-file")?;
            let artifact = build_ethereum_receipt_proof(EthereumReceiptProofBuildOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                ethereum_rpc: ethereum_rpc.to_string(),
                transaction_hash: transaction_hash.to_string(),
                proof_file: PathBuf::from(proof_file),
            })
            .map_err(|error| format!("ethereum-receipt-proof-build failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&artifact).map_err(|error| {
                    format!("Ethereum receipt-proof serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "ethereum-checkpoint-vote-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let checkpoint_file =
                flag_value(flags, "--checkpoint-file").ok_or("missing --checkpoint-file")?;
            let ethereum_rpc =
                flag_value(flags, "--ethereum-rpc").ok_or("missing --ethereum-rpc")?;
            let validator = flag_value(flags, "--validator").ok_or("missing --validator")?;
            let validator_key_file =
                flag_value(flags, "--validator-key-file").ok_or("missing --validator-key-file")?;
            let vote_file = flag_value(flags, "--vote-file").ok_or("missing --vote-file")?;
            let vote = sign_ethereum_checkpoint_vote(EthereumCheckpointVoteSignOptions {
                data_dir: PathBuf::from(data_dir),
                checkpoint_file: PathBuf::from(checkpoint_file),
                ethereum_rpc: ethereum_rpc.to_string(),
                validator: validator.to_string(),
                validator_key_file: PathBuf::from(validator_key_file),
                vote_file: PathBuf::from(vote_file),
            })
            .map_err(|error| format!("ethereum-checkpoint-vote-sign failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&vote)
                    .map_err(|error| format!("checkpoint vote serialization failed: {error}"))?
            );
            Ok(())
        }
        "ethereum-checkpoint-certificate-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let checkpoint_file =
                flag_value(flags, "--checkpoint-file").ok_or("missing --checkpoint-file")?;
            let vote_files =
                split_csv(flag_value(flags, "--vote-files").ok_or("missing --vote-files")?)
                    .into_iter()
                    .map(PathBuf::from)
                    .collect::<Vec<_>>();
            let certificate_file =
                flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?;
            let certificate = assemble_ethereum_checkpoint_certificate(
                EthereumCheckpointCertificateAssembleOptions {
                    data_dir: PathBuf::from(data_dir),
                    checkpoint_file: PathBuf::from(checkpoint_file),
                    vote_files,
                    certificate_file: PathBuf::from(certificate_file),
                },
            )
            .map_err(|error| format!("ethereum-checkpoint-certificate-assemble failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&certificate).map_err(|error| {
                    format!("checkpoint certificate serialization failed: {error}")
                })?
            );
            Ok(())
        }
        "external-lane-checkpoint-observe" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let block_number = flag_value(flags, "--block-number")
                .map(|value| value.parse::<u64>().map_err(|_| "invalid --block-number"))
                .transpose()?;
            let checkpoint =
                observe_external_lane_checkpoint(ExternalLaneCheckpointObserveOptions {
                    data_dir: PathBuf::from(data_dir),
                    lane_id: flag_value(flags, "--lane-id")
                        .ok_or("missing --lane-id")?
                        .to_string(),
                    base_rpc: flag_value(flags, "--base-rpc")
                        .ok_or("missing --base-rpc")?
                        .to_string(),
                    block_number,
                    checkpoint_file: PathBuf::from(
                        flag_value(flags, "--checkpoint-file")
                            .ok_or("missing --checkpoint-file")?,
                    ),
                })
                .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&checkpoint)
                    .map_err(|error| format!("checkpoint serialization failed: {error}"))?
            );
            Ok(())
        }
        "external-lane-checkpoint-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let vote = sign_external_lane_checkpoint_vote(ExternalLaneCheckpointSignOptions {
                data_dir: PathBuf::from(data_dir),
                checkpoint_file: PathBuf::from(
                    flag_value(flags, "--checkpoint-file").ok_or("missing --checkpoint-file")?,
                ),
                base_rpc: flag_value(flags, "--base-rpc")
                    .ok_or("missing --base-rpc")?
                    .to_string(),
                validator: flag_value(flags, "--validator")
                    .ok_or("missing --validator")?
                    .to_string(),
                validator_key_file: PathBuf::from(
                    flag_value(flags, "--validator-key-file")
                        .ok_or("missing --validator-key-file")?,
                ),
                vote_file: PathBuf::from(
                    flag_value(flags, "--vote-file").ok_or("missing --vote-file")?,
                ),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&vote)
                    .map_err(|error| format!("vote serialization failed: {error}"))?
            );
            Ok(())
        }
        "external-lane-checkpoint-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let vote_files =
                split_csv(flag_value(flags, "--vote-files").ok_or("missing --vote-files")?)
                    .into_iter()
                    .map(PathBuf::from)
                    .collect::<Vec<_>>();
            let certificate = assemble_external_lane_checkpoint_certificate(
                ExternalLaneCheckpointAssembleOptions {
                    data_dir: PathBuf::from(data_dir),
                    checkpoint_file: PathBuf::from(
                        flag_value(flags, "--checkpoint-file")
                            .ok_or("missing --checkpoint-file")?,
                    ),
                    vote_files,
                    certificate_file: PathBuf::from(
                        flag_value(flags, "--certificate-file")
                            .ok_or("missing --certificate-file")?,
                    ),
                },
            )
            .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&certificate)
                    .map_err(|error| format!("certificate serialization failed: {error}"))?
            );
            Ok(())
        }
        "external-lane-lock-proof" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let log_index = flag_value(flags, "--log-index")
                .map(|value| value.parse::<u32>().map_err(|_| "invalid --log-index"))
                .transpose()?;
            let operation = build_external_lane_lock_proof(ExternalLaneLockProofOptions {
                finality_file: flag_value(flags, "--finality-file").map(PathBuf::from),
                data_dir: PathBuf::from(data_dir),
                lane_id: flag_value(flags, "--lane-id")
                    .ok_or("missing --lane-id")?
                    .to_string(),
                base_rpc: flag_value(flags, "--base-rpc")
                    .ok_or("missing --base-rpc")?
                    .to_string(),
                transaction_hash: flag_value(flags, "--transaction-hash")
                    .ok_or("missing --transaction-hash")?
                    .to_string(),
                certificate_file: PathBuf::from(
                    flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?,
                ),
                submitter: flag_value(flags, "--submitter")
                    .ok_or("missing --submitter")?
                    .to_string(),
                log_index,
                operation_file: PathBuf::from(
                    flag_value(flags, "--operation-file").ok_or("missing --operation-file")?,
                ),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&operation)
                    .map_err(|error| format!("operation serialization failed: {error}"))?
            );
            Ok(())
        }
        "external-lane-export" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = external_lane_export(ExternalLaneExportOptions {
                data_dir: PathBuf::from(data_dir),
                key_file: match (
                    flag_value(flags, "--key-file"),
                    flag_present(flags, "--dry-run"),
                ) {
                    (Some(key_file), _) => PathBuf::from(key_file),
                    (None, true) => PathBuf::new(),
                    (None, false) => return Err("missing --key-file".to_string()),
                },
                sender: flag_value(flags, "--sender").map(str::to_string),
                lane_id: flag_value(flags, "--lane-id")
                    .ok_or("missing --lane-id")?
                    .to_string(),
                amount_atoms: parse_export_amount_atoms(
                    flag_value(flags, "--amount-atoms").ok_or("missing --amount-atoms")?,
                )?,
                base_recipient: flag_value(flags, "--base-recipient")
                    .ok_or("missing --base-recipient")?
                    .to_string(),
                dry_run: flag_present(flags, "--dry-run"),
                max_fee_atoms: match flag_value(flags, "--max-fee-atoms") {
                    Some(value) => parse_export_max_fee_atoms(value)?,
                    None => EXTERNAL_LANE_EXPORT_DEFAULT_MAX_FEE_ATOMS,
                },
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report)
                    .map_err(|error| format!("export serialization failed: {error}"))?
            );
            Ok(())
        }
        "external-lane-export-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let selector = match (
                flag_value(flags, "--tx-id"),
                flag_value(flags, "--export-nonce"),
            ) {
                (Some(tx_id), None) => ExternalLaneExportSelector::TxId(tx_id.to_string()),
                (None, Some(nonce)) => ExternalLaneExportSelector::Nonce(
                    nonce
                        .parse::<u64>()
                        .map_err(|_| "--export-nonce must be a u64".to_string())?,
                ),
                _ => return Err("pass exactly one of --tx-id or --export-nonce".to_string()),
            };
            let report = external_lane_export_status(ExternalLaneExportStatusOptions {
                data_dir: PathBuf::from(data_dir),
                lane_id: flag_value(flags, "--lane-id")
                    .ok_or("missing --lane-id")?
                    .to_string(),
                selector,
                audit: flag_present(flags, "--audit"),
                sender: flag_value(flags, "--sender").map(str::to_string),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report)
                    .map_err(|error| format!("export status serialization failed: {error}"))?
            );
            Ok(())
        }
        "fastswap-control-prepare" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let control_file =
                flag_value(flags, "--control-file").ok_or("missing --control-file")?;
            let epoch_flag = |flag: &str| {
                flag_value(flags, flag)
                    .ok_or(format!("missing {flag}"))?
                    .parse::<u64>()
                    .map_err(|_| format!("{flag} must be a u64"))
            };
            let kind = match flag_value(flags, "--kind").ok_or("missing --kind")? {
                "activate-committee" => {
                    postfiat_node::FastSwapControlPrepareKind::ActivateCommittee {
                        committee_epoch: epoch_flag("--epoch")?,
                        committee_root_hex: flag_value(flags, "--committee-root")
                            .ok_or("missing --committee-root")?
                            .to_string(),
                    }
                }
                "stop-prepare" => postfiat_node::FastSwapControlPrepareKind::StopPrepare {
                    policy_epoch: epoch_flag("--policy-epoch")?,
                },
                _ => return Err("--kind must be activate-committee or stop-prepare".to_string()),
            };
            let summary = postfiat_node::fastswap_control_prepare(
                postfiat_node::FastSwapControlPrepareOptions {
                    data_dir: PathBuf::from(data_dir),
                    kind,
                    control_file: PathBuf::from(control_file),
                },
            )
            .map_err(|error| format!("fastswap-control-prepare refused: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&summary)
                    .map_err(|error| format!("control summary serialization failed: {error}"))?
            );
            Ok(())
        }
        "fastswap-control-vote-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let control_file =
                flag_value(flags, "--control-file").ok_or("missing --control-file")?;
            let validator = flag_value(flags, "--validator").ok_or("missing --validator")?;
            let vote_file = flag_value(flags, "--vote-file").ok_or("missing --vote-file")?;
            let vote = postfiat_node::fastswap_control_vote_sign(
                postfiat_node::FastSwapControlVoteSignOptions {
                    data_dir: PathBuf::from(data_dir),
                    control_file: PathBuf::from(control_file),
                    validator: validator.to_string(),
                    validator_key_file: flag_value(flags, "--validator-key-file")
                        .map(PathBuf::from),
                    signer_socket: flag_value(flags, "--signer-socket").map(PathBuf::from),
                    vote_file: PathBuf::from(vote_file),
                },
            )
            .map_err(|error| format!("fastswap-control-vote-sign failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "validator_id": vote.validator_id,
                    "committee_epoch": vote.committee.committee_epoch,
                    "action_digest": bytes_to_hex(&vote.action_digest.0),
                    "vote_file": vote_file,
                })
            );
            Ok(())
        }
        "fastlane-submission-fee-sign" => {
            let input = flag_value(flags, "--fastlane-primary-file")
                .ok_or("missing --fastlane-primary-file")?;
            let key =
                flag_value(flags, "--sponsor-key-file").ok_or("missing --sponsor-key-file")?;
            let output = flag_value(flags, "--output-file").ok_or("missing --output-file")?;
            let fee = postfiat_node::fastlane_submission_fee_sign(
                Path::new(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR)),
                Path::new(input),
                Path::new(key),
                Path::new(output),
            )
            .map_err(|error| format!("fastlane-submission-fee-sign failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "fee_payer": fee.fee_payer,
                    "sequence": fee.sequence,
                    "fee_pft": fee.fee_pft,
                    "output_file": output,
                })
            );
            Ok(())
        }
        "fastswap-control-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let control_file =
                flag_value(flags, "--control-file").ok_or("missing --control-file")?;
            let vote_files =
                split_csv(flag_value(flags, "--vote-files").ok_or("missing --vote-files")?)
                    .into_iter()
                    .map(PathBuf::from)
                    .collect::<Vec<_>>();
            let certificate_file =
                flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?;
            let certificate = postfiat_node::fastswap_control_assemble(
                postfiat_node::FastSwapControlAssembleOptions {
                    data_dir: PathBuf::from(data_dir),
                    control_file: PathBuf::from(control_file),
                    vote_files,
                    certificate_file: PathBuf::from(certificate_file),
                },
            )
            .map_err(|error| format!("fastswap-control-assemble failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "signers": certificate
                        .votes
                        .iter()
                        .map(|vote| vote.validator_id.clone())
                        .collect::<Vec<_>>(),
                    "certificate_file": certificate_file,
                })
            );
            Ok(())
        }
        "governance-amendment-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let amendment_file =
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?;
            let authorization_files = split_csv(
                flag_value(flags, "--authorization-files")
                    .ok_or("missing --authorization-files")?,
            )
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();
            let proposal_slot = flag_value(flags, "--proposal-slot")
                .ok_or("missing --proposal-slot")?
                .parse::<u64>()
                .map_err(|_| "--proposal-slot must be a u64".to_string())?;
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let amendment =
                assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
                    data_dir: PathBuf::from(data_dir),
                    amendment_file: PathBuf::from(amendment_file),
                    authorization_files,
                    proposal_slot,
                    output_file: PathBuf::from(output_file),
                })
                .map_err(|error| format!("governance-amendment-assemble failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&amendment)
                    .map_err(|error| format!("amendment serialization failed: {error}"))?
            );
            Ok(())
        }
        "validator-registry-root" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let registry_file = flag_value(flags, "--registry-file").map(PathBuf::from);
            let report = validator_registry_root_report(ValidatorRegistryRootOptions {
                data_dir: PathBuf::from(data_dir),
                registry_file,
                validators,
            })
            .map_err(|error| format!("validator-registry-root failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("registry root serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "validator-registry-update" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let activation_height = flag_value(flags, "--activation-height")
                .ok_or("missing --activation-height")?
                .parse::<u64>()
                .map_err(|_| "--activation-height must be a u64".to_string())?;
            let previous_registry_root = flag_value(flags, "--previous-registry-root")
                .ok_or("missing --previous-registry-root")?
                .to_string();
            let new_registry_root = flag_value(flags, "--new-registry-root")
                .ok_or("missing --new-registry-root")?
                .to_string();
            let previous_validators = split_csv(
                flag_value(flags, "--previous-validators")
                    .unwrap_or_else(|| flag_value(flags, "--validators").unwrap_or("")),
            );
            let previous_validators = if previous_validators.is_empty() {
                validators.clone()
            } else {
                previous_validators
            };
            let new_validators = split_csv(
                flag_value(flags, "--new-validators")
                    .unwrap_or_else(|| flag_value(flags, "--validators").unwrap_or("")),
            );
            let new_validators = if new_validators.is_empty() {
                validators.clone()
            } else {
                new_validators
            };
            let operation = flag_value(flags, "--operation")
                .ok_or("missing --operation")?
                .to_string();
            let subject_node_id = flag_value(flags, "--subject-node-id")
                .ok_or("missing --subject-node-id")?
                .to_string();
            let previous_record_file =
                flag_value(flags, "--previous-record-file").map(PathBuf::from);
            let new_record_file = flag_value(flags, "--new-record-file").map(PathBuf::from);
            let update_file = flag_value(flags, "--update-file").ok_or("missing --update-file")?;
            let update = create_validator_registry_update(ValidatorRegistryUpdateOptions {
                data_dir: PathBuf::from(data_dir),
                validators,
                support,
                activation_height,
                previous_registry_root,
                new_registry_root,
                previous_validators,
                new_validators,
                operation,
                subject_node_id,
                previous_record_file,
                new_record_file,
                update_file: PathBuf::from(update_file),
            })
            .map_err(|error| format!("validator-registry-update failed: {error}"))?;
            let json = serde_json::to_string_pretty(&update)
                .map_err(|error| format!("registry update serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "validator-registry-authorization-sign" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let update_file = flag_value(flags, "--update-file").ok_or("missing --update-file")?;
            let validator = flag_value(flags, "--validator").ok_or("missing --validator")?;
            let validator_key_file =
                flag_value(flags, "--validator-key-file").ok_or("missing --validator-key-file")?;
            let proposal_slot = flag_value(flags, "--proposal-slot")
                .ok_or("missing --proposal-slot")?
                .parse::<u64>()
                .map_err(|_| "--proposal-slot must be a u64".to_string())?;
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let authorization_file =
                flag_value(flags, "--authorization-file").ok_or("missing --authorization-file")?;
            let authorization = sign_validator_registry_update_authorization(
                ValidatorRegistryAuthorizationSignOptions {
                    data_dir: PathBuf::from(data_dir),
                    update_file: PathBuf::from(update_file),
                    validator: validator.to_string(),
                    validator_key_file: PathBuf::from(validator_key_file),
                    proposal_slot,
                    expires_at_height,
                    authorization_file: PathBuf::from(authorization_file),
                },
            )
            .map_err(|error| format!("validator-registry-authorization-sign failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&authorization)
                    .map_err(|error| format!("authorization serialization failed: {error}"))?
            );
            Ok(())
        }
        "validator-registry-update-assemble" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let update_file = flag_value(flags, "--update-file").ok_or("missing --update-file")?;
            let authorization_files = split_csv(
                flag_value(flags, "--authorization-files")
                    .ok_or("missing --authorization-files")?,
            )
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>();
            let proposal_slot = flag_value(flags, "--proposal-slot")
                .ok_or("missing --proposal-slot")?
                .parse::<u64>()
                .map_err(|_| "--proposal-slot must be a u64".to_string())?;
            let output_file = flag_value(flags, "--output").ok_or("missing --output")?;
            let update =
                assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
                    data_dir: PathBuf::from(data_dir),
                    update_file: PathBuf::from(update_file),
                    authorization_files,
                    proposal_slot,
                    output_file: PathBuf::from(output_file),
                })
                .map_err(|error| format!("validator-registry-update-assemble failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&update)
                    .map_err(|error| format!("registry update serialization failed: {error}"))?
            );
            Ok(())
        }
        "validator-registry-update-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let update_file = flag_value(flags, "--update-file").ok_or("missing --update-file")?;
            let previous_registry_file =
                flag_value(flags, "--previous-registry-file").map(PathBuf::from);
            let new_registry_file = flag_value(flags, "--new-registry-file").map(PathBuf::from);
            let report =
                verify_validator_registry_update_file(ValidatorRegistryUpdateVerifyOptions {
                    data_dir: PathBuf::from(data_dir),
                    update_file: PathBuf::from(update_file),
                    previous_registry_file,
                    new_registry_file,
                })
                .map_err(|error| format!("validator-registry-update-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("registry update verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "validator-registry-update-apply" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let update_file = flag_value(flags, "--update-file").ok_or("missing --update-file")?;
            let current_height = flag_value(flags, "--current-height")
                .ok_or("missing --current-height")?
                .parse::<u64>()
                .map_err(|_| "--current-height must be a u64".to_string())?;
            let previous_registry_file =
                flag_value(flags, "--previous-registry-file").map(PathBuf::from);
            let output_registry_file = Some(PathBuf::from(
                flag_value(flags, "--output-registry-file")
                    .ok_or("missing offline --output-registry-file")?,
            ));
            let report = apply_validator_registry_update(ValidatorRegistryUpdateApplyOptions {
                data_dir: PathBuf::from(data_dir),
                update_file: PathBuf::from(update_file),
                current_height,
                previous_registry_file,
                output_registry_file,
            })
            .map_err(|error| format!("validator-registry-update-apply failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("registry update apply serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "validator-registry-lifecycle-replay-verify" => {
            let bundle_file = flag_value(flags, "--bundle-file").ok_or("missing --bundle-file")?;
            let report = verify_validator_registry_lifecycle_replay_bundle(
                ValidatorRegistryLifecycleReplayVerifyOptions {
                    bundle_file: PathBuf::from(bundle_file),
                },
            )
            .map_err(|error| {
                format!("validator-registry-lifecycle-replay-verify failed: {error}")
            })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("validator registry lifecycle replay serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "governance-replay-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let package_file =
                flag_value(flags, "--package-file").ok_or("missing --package-file")?;
            let report = verify_governance_replay_package(GovernanceReplayVerifyOptions {
                data_dir: PathBuf::from(data_dir),
                package_file: PathBuf::from(package_file),
            })
            .map_err(|error| format!("governance-replay-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance replay verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        _ => unreachable!("run_cli_group_03 dispatch mismatch"),
    }
}
