/// Rejects a signed submission with a malformed destination address before
/// any mempool lock or finality round is taken. Unparseable payloads fall
/// through so the normal path reports the parse error.
fn rpc_serve_destination_address_rejection(
    request: &RpcRequest,
) -> Option<(&'static str, String)> {
    fn parse<T: serde::de::DeserializeOwned>(
        params: &serde_json::Map<String, serde_json::Value>,
        key: &str,
    ) -> Option<T> {
        serde_json::from_str(params.get(key)?.as_str()?).ok()
    }
    let params = request.params.as_object()?;
    match request.method.as_str() {
        "mempool_submit_signed_transfer" | "mempool_submit_signed_transfer_finality" => {
            let signed: postfiat_types::SignedTransfer = parse(params, "signed_transfer_json")?;
            postfiat_execution::destination_address_rejection(
                &postfiat_execution::transfer_destination_addresses(&signed),
            )
        }
        "mempool_submit_signed_payment_v2" | "mempool_submit_signed_payment_v2_finality" => {
            let signed: postfiat_types::SignedPaymentV2 = parse(params, "signed_payment_v2_json")?;
            postfiat_execution::destination_address_rejection(
                &postfiat_execution::payment_v2_destination_addresses(&signed),
            )
        }
        "mempool_submit_signed_asset_transaction"
        | "mempool_submit_signed_asset_transaction_finality" => {
            let signed: postfiat_types::SignedAssetTransaction =
                parse(params, "signed_asset_transaction_json")?;
            postfiat_execution::destination_address_rejection(
                &postfiat_execution::asset_transaction_destination_addresses(&signed),
            )
        }
        "mempool_submit_signed_escrow_transaction"
        | "mempool_submit_signed_escrow_transaction_finality" => {
            let signed: postfiat_types::SignedEscrowTransaction =
                parse(params, "signed_escrow_transaction_json")?;
            postfiat_execution::destination_address_rejection(
                &postfiat_execution::escrow_transaction_destination_addresses(&signed),
            )
        }
        "mempool_submit_signed_nft_transaction" => {
            let signed: postfiat_types::SignedNftTransaction =
                parse(params, "signed_nft_transaction_json")?;
            postfiat_execution::destination_address_rejection(
                &postfiat_execution::nft_transaction_destination_addresses(&signed),
            )
        }
        _ => None,
    }
}

fn run_serialized_rpc_mempool_submit(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    if let Some((code, message)) = rpc_serve_destination_address_rejection(request) {
        return rpc_serve_error_response(&request.id, code, &message);
    }
    if request.method == "shield_batch_finality" && public_finality_contains_pq(request) {
        return rpc_serve_error_response(
            &request.id,
            "private_action_admission_required",
            "submit PQ actions through private_action_submit",
        );
    }
    // With a validator block loop running here, finality submits either go
    // through the loop or are explicitly refused. Never fall through to the
    // legacy one-transaction finality path or timeout vote RPC.
    if let Some(response) = validator_loop::rpc_submit_via_validator_loop(request, context) {
        return response;
    }
    if is_mempool_submit_signed_transfer_finality_method(&request.method)
        && validator_loop::validator_loop_is_live(&context.data_dir)
    {
        return rpc_serve_error_response(
            &request.id,
            "rpc_validator_loop_active",
            &format!(
                "method `{}` is disabled while the validator block loop is active",
                request.method
            ),
        );
    }
    let _mutation_guard = match context.mempool_mutation_lock.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => {
            return rpc_serve_error_response(
                &request.id,
                "rpc_mempool_mutation_busy",
                "another mempool mutation is already in progress",
            );
        }
        Err(std::sync::TryLockError::Poisoned(_)) => {
            return rpc_serve_error_response(
                &request.id,
                "rpc_mempool_mutation_lock_poisoned",
                "mempool mutation lock poisoned",
            );
        }
    };
    let method = request.method.as_str();
    if method == RPC_FINALITY_TIMEOUT_VOTE_METHOD {
        run_rpc_serve_consensus_v2_timeout_vote(request_index, request, context)
    } else if method == "shield_batch_finality" {
        run_rpc_serve_shield_batch_finality(request_index, request, context)
    } else if method == "mempool_submit_signed_payment_v2_finality" {
        run_rpc_serve_mempool_submit_signed_payment_v2_finality(request_index, request, context)
    } else if method == "mempool_submit_signed_asset_transaction_finality" {
        run_rpc_serve_mempool_submit_signed_asset_transaction_finality(
            request_index,
            request,
            context,
        )
    } else if method == "mempool_submit_signed_atomic_swap_transaction_finality" {
        run_rpc_serve_mempool_submit_signed_atomic_swap_finality(request_index, request, context)
    } else if method == "mempool_submit_fastlane_primary_finality" {
        run_rpc_serve_mempool_submit_fastlane_primary_finality(request_index, request, context)
    } else if method == "mempool_submit_signed_escrow_transaction_finality" {
        run_rpc_serve_mempool_submit_signed_escrow_transaction_finality(
            request_index,
            request,
            context,
        )
    } else if method == "mempool_submit_signed_offer_transaction_finality" {
        run_rpc_serve_mempool_submit_signed_offer_transaction_finality(request_index, request, context)
    } else if method == "mempool_submit_signed_transfer_finality" {
        run_rpc_serve_mempool_submit_signed_transfer_finality(request_index, request, context)
    } else {
        run_admission_rpc(request, context)
    }
}

/// Shares the local dispatcher's parameter parsing, result and event format.
fn run_admission_rpc(request: &RpcRequest, context: &RpcServeConnectionContext) -> RpcResponse {
    let is_quote = rpc_dispatch::is_operation_quote(&request.method);
    let _dispatch_guard = if is_quote {
        match try_acquire_rpc_serve_child_dispatch(context) {
            Ok(guard) => Some(guard),
            Err(error) => return rpc_serve_child_error_response(&request.id, &error),
        }
    } else {
        None
    };
    let run = || {
        let params = request
            .params
            .as_object()
            .ok_or("rpc request params must be an object")?;
        let mut flags = Vec::new();
        // The store location is fixed by rpc-serve.
        let fields: &[&str] = match request.method.as_str() {
            "mempool_submit_signed_transfer" => &["signed_transfer_json"],
            "mempool_submit_signed_payment_v2" => &["signed_payment_v2_json"],
            "mempool_submit_signed_asset_transaction" => &["signed_asset_transaction_json"],
            "mempool_submit_signed_atomic_swap_transaction" => {
                &["signed_atomic_swap_transaction_json"]
            }
            "mempool_submit_fastlane_primary" => &["fastlane_primary_json"],
            "mempool_submit_signed_escrow_transaction" => &["signed_escrow_transaction_json"],
            "mempool_submit_signed_nft_transaction" => &["signed_nft_transaction_json"],
            "mempool_submit_signed_offer_transaction" => &["signed_offer_transaction_json"],
            _ if is_quote => &["source", "operation_json", "sequence"],
            _ => return Err("unsupported admission method".to_owned()),
        };
        let file_input = match request.method.as_str() {
            "mempool_submit_signed_transfer" => Some(("transfer_file", "signed_transfer_json")),
            "mempool_submit_fastlane_primary" => {
                Some(("fastlane_primary_file", "fastlane_primary_json"))
            }
            _ => None,
        };
        if let Some((file_key, inline_key)) = file_input {
            if let Some(path) = params.get(file_key).and_then(serde_json::Value::as_str) {
                if params.get(inline_key).is_some_and(|v| !v.is_null()) {
                    return Err(format!("use only one of {file_key} or {inline_key}"));
                }
                let mut options = std::fs::OpenOptions::new();
                options.read(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
                }
                let file = options
                    .open(path)
                    .map_err(|e| format!("read {file_key}: {e}"))?;
                let meta = file
                    .metadata()
                    .map_err(|e| format!("read {file_key}: {e}"))?;
                // Local JSON inputs can include whitespace and the full FastLane certificate.
                let limit = 8 * 1024 * 1024;
                if !meta.is_file() || meta.len() > limit {
                    return Err(format!(
                        "{file_key} must be a bounded regular transaction file"
                    ));
                }
                let mut payload = String::new();
                std::io::Read::take(file, limit + 1)
                    .read_to_string(&mut payload)
                    .map_err(|e| format!("read {file_key}: {e}"))?;
                if payload.len() as u64 > limit {
                    return Err(format!("{file_key} exceeds the signed transaction limit"));
                }
                // Decode locally and expose only a generic diagnostic for an unrelated file.
                fn compact<T: serde::de::DeserializeOwned + serde::Serialize>(text: &str) -> Result<String, String> {
                    let signed: T = serde_json::from_str(text).map_err(|_| "file does not contain the requested transaction".to_owned())?;
                    serde_json::to_string(&signed).map_err(|e| e.to_string())
                }
                let payload = if file_key == "transfer_file" {
                    compact::<postfiat_types::SignedTransfer>(&payload)?
                } else {
                    compact::<postfiat_types::FastLanePrimaryTransactionV1>(&payload)?
                };
                flags.extend([format!("--{}", inline_key.replace('_', "-")), payload]);
            }
        }
        for &field in fields {
            if let Some(value) = params.get(field) {
                rpc_dispatch::append_rpc_param_flags(&mut flags, field, value)?;
            }
        }
        rpc_dispatch::admission_rpc_response(
            &request.id,
            &request.method,
            context.data_dir.clone(),
            &flags,
        )
    };
    postfiat_storage::transactional::with_writer_lease_deadline(
        Duration::from_millis(context.child_timeout_ms),
        run,
    )
    .unwrap_or_else(|error| {
        let (code, message) = rpc_dispatch::rpc_dispatch_error_response_parts(&error);
        error_response(
            &request.id,
            code,
            message,
            vec![RpcEvent::new("error", code, "rpc request failed")],
        )
    })
}

fn atomic_swap_rpc_required_string(
    params: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<String, (String, String)> {
    params
        .get(key)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                format!("missing or empty {key}"),
            )
        })
}

fn atomic_swap_rpc_required_u64(
    params: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<u64, (String, String)> {
    params
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                format!("missing or invalid {key}"),
            )
        })
}

fn atomic_swap_rpc_quote_leg(
    params: &serde_json::Map<String, serde_json::Value>,
    prefix: &str,
) -> Result<AtomicSwapQuoteLegInput, (String, String)> {
    Ok(AtomicSwapQuoteLegInput {
        owner: atomic_swap_rpc_required_string(params, &format!("{prefix}_owner"))?,
        recipient: atomic_swap_rpc_required_string(params, &format!("{prefix}_recipient"))?,
        issuer: atomic_swap_rpc_required_string(params, &format!("{prefix}_issuer"))?,
        asset_id: atomic_swap_rpc_required_string(params, &format!("{prefix}_asset_id"))?,
        amount: atomic_swap_rpc_required_u64(params, &format!("{prefix}_amount"))?,
    })
}

fn run_rpc_serve_atomic_swap_fee_quote(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_atomic_swap_fee_quote_inner(request, context) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_atomic_swap_fee_quote_inner(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "atomic_swap_fee_quote params must be an object".to_string(),
        )
    })?;
    let report = atomic_swap_fee_quote(AtomicSwapFeeQuoteOptions {
        data_dir: context.data_dir.clone(),
        rfq_hash: atomic_swap_rpc_required_string(params, "rfq_hash")?,
        market_envelope_hash: atomic_swap_rpc_required_string(params, "market_envelope_hash")?,
        nav_epoch: atomic_swap_rpc_required_u64(params, "nav_epoch")?,
        expires_at_height: atomic_swap_rpc_required_u64(params, "expires_at_height")?,
        swap_nonce: atomic_swap_rpc_required_string(params, "swap_nonce")?,
        leg_0: atomic_swap_rpc_quote_leg(params, "leg_0")?,
        leg_1: atomic_swap_rpc_quote_leg(params, "leg_1")?,
    })
    .map_err(atomic_swap_fee_quote_rpc_error)?;
    success_response(
        &request.id,
        &report,
        vec![RpcEvent::new(
            "atomic_swap_fee_quote",
            report.unsigned_transaction.rfq_hash.clone(),
            "atomic swap fee quoted for both owners",
        )],
    )
    .map_err(|error| {
        (
            "rpc_atomic_swap_fee_quote_failed".to_string(),
            format!("atomic_swap_fee_quote response serialization failed: {error}"),
        )
    })
}

fn atomic_swap_fee_quote_rpc_error(error: std::io::Error) -> (String, String) {
    let code = atomic_swap_fee_quote_typed_error_code(&error)
        .unwrap_or("rpc_atomic_swap_fee_quote_failed")
        .to_string();
    (code, format!("rpc atomic_swap_fee_quote failed: {error}"))
}

fn run_rpc_serve_mempool_submit_signed_atomic_swap_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_mempool_submit_signed_atomic_swap_finality_inner(
        request_index,
        request,
        context,
    ) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_mempool_submit_signed_atomic_swap_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "mempool_submit_signed_atomic_swap_transaction_finality params must be an object"
                .to_string(),
        )
    })?;
    let signed_json =
        atomic_swap_rpc_required_string(params, "signed_atomic_swap_transaction_json")?;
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
    let required_parent = RequiredBlockParent {
        height: atomic_swap_rpc_required_u64(params, "proxy_required_current_height")?,
        block_hash: atomic_swap_rpc_required_string(params, "proxy_required_parent_hash")?,
        state_root: atomic_swap_rpc_required_string(params, "proxy_required_state_root")?,
    };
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
        max_transactions: 1,
        signed_transfer_file: None,
        signed_transfer_json: None,
        signed_payment_v2_json: None,
        signed_asset_transaction_json: None,
        signed_atomic_swap_transaction_json: Some(signed_json),
        signed_escrow_transaction_json: None,
        required_parent: Some(required_parent),
    })
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("mempool_submit_signed_atomic_swap_transaction_finality failed: {error}"),
        )
    })?;
    let tx_id = round.submitted_tx_id.clone().ok_or_else(|| {
        (
            "rpc_finality_submit_failed".to_string(),
            "atomic finality submit round did not report submitted_tx_id".to_string(),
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
                format!("atomic finality submit round did not emit accepted hot finality for `{tx_id}`"),
            )
        })?;

    let total_ms = monotonic_elapsed_ms(total_start);
    let round_report_write_start = Instant::now();
    let round_report_file = artifact_dir.join("rpc-finality-round.json");
    let round_json = serde_json::to_string_pretty(&round).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("atomic finality round report serialization failed: {error}"),
        )
    })?;
    std::fs::write(&round_report_file, round_json).map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!(
                "atomic finality round report write `{}` failed: {error}",
                round_report_file.display()
            ),
        )
    })?;
    let round_report_write_ms = monotonic_elapsed_ms(round_report_write_start);
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: "postfiat-rpc-mempool-submit-signed-atomic-swap-finality-v1".to_string(),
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
            "mempool_submit_signed_atomic_swap_transaction_finality",
            tx_id,
            "externally dual-signed atomic swap finalized",
        )],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("atomic finality RPC response serialization failed: {error}"),
        )
    })
}
