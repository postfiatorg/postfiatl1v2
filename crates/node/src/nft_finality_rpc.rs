// `mempool_submit_signed_nft_transaction_finality` on an `rpc-serve` that certifies its own
// block (no validator block loop on this host). With the loop running, the same method is
// answered by `validator_loop::rpc_submit_via_validator_loop`.
//
// A standalone round has one slot. Its winner may be a predecessor or another
// sender, so only the requested ID's receipt or pending entry answers the RPC.
const NFT_FINALITY_METHOD: &str = "mempool_submit_signed_nft_transaction_finality";
const NFT_FINALITY_SCHEMA: &str = "postfiat-rpc-mempool-submit-signed-nft-transaction-finality-v1";

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum NftReportStatus {
    Written,
    SerializationFailed,
    WriteFailed,
    NotApplicable,
}

#[derive(serde::Serialize)]
struct NftFinalityResult {
    #[serde(flatten)]
    receipt: RpcMempoolSubmitSignedTransferFinalityReport,
    report_status: NftReportStatus,
}

fn nft_is_pending(data_dir: &Path, tx_id: &str) -> bool {
    NodeStore::new(data_dir).read_mempool().is_ok_and(|pool| {
        pool.pending_nft_transactions
            .iter()
            .any(|entry| entry.tx_id == tx_id)
    })
}

// The settlement relay recognizes the loop's timeout code and first backtick-delimited ID.
// An error cannot carry a result in RPC v1. Expose the ID independently in the event.
fn nft_pending_response(request_id: &str, tx_id: &str, message: &str) -> RpcResponse {
    error_response(
        request_id,
        "rpc_finality_timeout",
        message,
        vec![RpcEvent::new(
            "rpc_finality_pending",
            tx_id,
            "poll receipts by tx_id",
        )],
    )
}

fn run_rpc_serve_mempool_submit_signed_nft_transaction_finality(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> RpcResponse {
    match run_rpc_serve_mempool_submit_signed_nft_transaction_finality_inner(
        request_index,
        request,
        context,
    ) {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    }
}

fn run_rpc_serve_mempool_submit_signed_nft_transaction_finality_inner(
    request_index: u64,
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Result<RpcResponse, (String, String)> {
    let params = request.params.as_object().ok_or_else(|| {
        (
            "rpc_protocol_error".to_string(),
            "mempool_submit_signed_nft_transaction_finality params must be an object".to_string(),
        )
    })?;
    let signed_nft_transaction_json = params
        .get("signed_nft_transaction_json")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            (
                "rpc_protocol_error".to_string(),
                "missing or empty signed_nft_transaction_json".to_string(),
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
    submit_nft_round(
        request,
        context,
        params,
        signed_nft_transaction_json,
        &artifact_dir,
        total_start,
    )
    .or_else(|error| {
        recover_nft_submit(
            &request.id,
            &context.data_dir,
            signed_nft_transaction_json,
            total_start,
            error,
        )
    })
}

// A retry may reach a different proposer, or race a commit. Prefer a terminal
// receipt over a stale local entry. Never infer admission from an occupied
// sender sequence or from the absence of a hot receipt.
fn recover_nft_submit(
    request_id: &str,
    data_dir: &Path,
    signed_json: &str,
    total_start: Instant,
    original_error: (String, String),
) -> Result<RpcResponse, (String, String)> {
    let Ok(signed) = serde_json::from_str::<postfiat_types::SignedNftTransaction>(signed_json)
    else {
        return Err(original_error);
    };
    if signed.validate().is_err() {
        return Err(original_error);
    }
    let tx_id = postfiat_execution::nft_transaction_tx_id(&signed);
    let finality = tx_finality(TxFinalityQueryOptions {
        data_dir: data_dir.to_path_buf(),
        tx_id: tx_id.clone(),
        audit_block_log: false,
    });
    let Some(finality) = finality
        .ok()
        .filter(|report| nft_receipt_matches(report, &tx_id))
    else {
        if nft_is_pending(data_dir, &tx_id) {
            return Ok(nft_pending_response(
                request_id,
                &tx_id,
                &format!("transaction `{tx_id}` was admitted but is not final; it stays pending"),
            ));
        }
        return Err(original_error);
    };
    if !finality.receipt.accepted {
        return Err(nft_rejection(&finality));
    }
    let report = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: NFT_FINALITY_SCHEMA.to_string(),
        tx_id,
        finality,
        round_report_file: String::new(),
        artifact_dir: String::new(),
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
    nft_finality_response(request_id, report, NftReportStatus::NotApplicable)
}

fn nft_receipt_matches(report: &TxFinalityReport, tx_id: &str) -> bool {
    report.confirmed && report.tx_id == tx_id && report.receipt.tx_id == tx_id
}

fn nft_rejection(finality: &TxFinalityReport) -> (String, String) {
    (
        "rpc_finality_submit_failed".to_string(),
        format!(
            "transaction `{}` was final with rejected receipt `{}`: {}",
            finality.tx_id, finality.receipt.code, finality.receipt.message
        ),
    )
}

fn submit_nft_round(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
    params: &serde_json::Map<String, serde_json::Value>,
    signed_nft_transaction_json: &str,
    artifact_dir: &Path,
    total_start: Instant,
) -> Result<RpcResponse, (String, String)> {
    let finality_view = prepare_rpc_finality_round(context, params, artifact_dir)?;
    let readiness_wait_ms = finality_view.readiness_wait_ms;
    let submit_start = Instant::now();
    let entry =
        submit_signed_nft_transaction_json_to_mempool(SignedNftTransactionJsonSubmitOptions {
            data_dir: context.data_dir.clone(),
            signed_nft_transaction_json: signed_nft_transaction_json.to_string(),
        })
        .map_err(|error| ("rpc_finality_submit_failed".to_string(), error.to_string()))?;
    let submit_ms = monotonic_elapsed_ms(submit_start);
    let mut round =
        transport_peer_certified_mempool_round(TransportPeerCertifiedMempoolRoundOptions {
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
            signed_transfer_json: None,
            signed_payment_v2_json: None,
            signed_asset_transaction_json: None,
            signed_atomic_swap_transaction_json: None,
            signed_escrow_transaction_json: None,
        })
        .map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("mempool_submit_signed_nft_transaction_finality failed: {error}"),
            )
        })?;
    let tx_id = entry.tx_id;
    let finality = round
        .round
        .local_hot_finality
        .iter()
        .find(|report| nft_receipt_matches(report, &tx_id))
        .cloned()
        .ok_or_else(|| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("finality submit round did not emit confirmed hot finality for `{tx_id}`"),
            )
        })?;
    if !finality.receipt.accepted {
        return Err(nft_rejection(&finality));
    }
    round.submitted_tx_id = Some(tx_id.clone());
    round.mempool_submit_ms = submit_ms;
    let total_ms = monotonic_elapsed_ms(total_start);
    let round_report_write_start = Instant::now();
    let round_report_file = artifact_dir.join("rpc-finality-round.json");
    // The receipt is authoritative. Keep diagnostics local and never propagate
    // serialization or I/O errors from the optional round report.
    let report_status = match serde_json::to_vec_pretty(&round) {
        Ok(json) => match std::fs::write(&round_report_file, json) {
            Ok(()) => NftReportStatus::Written,
            Err(error) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "NFT round report write failed for {tx_id}: {error}"
                );
                NftReportStatus::WriteFailed
            }
        },
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "NFT round report serialization failed for {tx_id}: {error}"
            );
            NftReportStatus::SerializationFailed
        }
    };
    let round_report_write_ms = monotonic_elapsed_ms(round_report_write_start);
    let result = RpcMempoolSubmitSignedTransferFinalityReport {
        schema: NFT_FINALITY_SCHEMA.to_string(),
        tx_id,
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
    nft_finality_response(&request.id, result, report_status)
}

fn nft_finality_response(
    request_id: &str,
    receipt: RpcMempoolSubmitSignedTransferFinalityReport,
    report_status: NftReportStatus,
) -> Result<RpcResponse, (String, String)> {
    let event = RpcEvent::new(
        NFT_FINALITY_METHOD,
        &receipt.tx_id,
        "externally signed nft transaction finalized",
    );
    success_response(
        request_id,
        &NftFinalityResult {
            receipt,
            report_status,
        },
        vec![event],
    )
    .map_err(|error| {
        (
            "rpc_finality_submit_failed".to_string(),
            format!("finality RPC response serialization failed: {error}"),
        )
    })
}
