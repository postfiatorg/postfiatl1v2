    fn verify_state_response_with_mempool_counts(pending_count: u64, sender_count: u64) -> RpcResponse {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        success_response(
            "state-atomic-senders",
            &json!({
                "schema": STATE_VERIFICATION_SCHEMA,
                "verified": true,
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "block_log": {
                    "verified": true,
                    "block_count": 1,
                    "tip_hash": hex96,
                    "state_root": hex96
                },
                "governance": {
                    "verified": true,
                    "active_validator_count": 1,
                    "crypto_policy_version": 1,
                    "bridge_witness_epoch": 1,
                    "amendment_count": 0,
                    "latest_amendment_id": ""
                },
                "bridge": {
                    "verified": true,
                    "domain_count": 0,
                    "transfer_count": 0,
                    "attestation_count": 0,
                    "replay_cache_count": 0,
                    "inbound_used": 0,
                    "outbound_used": 0,
                    "latest_transfer_id": ""
                },
                "shielded": {
                    "verified": true,
                    "note_count": 0,
                    "nullifier_count": 0,
                    "turnstile_event_count": 0,
                    "tree_root": hex96,
                    "bootstrap_deposit_total": 0,
                    "migration_total": 0,
                    "orchard_deposit_total": 0,
                    "spent_note_count": 0,
                    "live_note_count": 0,
                    "latest_turnstile_event_id": ""
                },
                "mempool": {
                    "verified": true,
                    "pending_count": pending_count,
                    "sender_count": sender_count,
                    "total_amount": 0,
                    "total_fee": 0,
                    "latest_tx_id": if pending_count == 0 { "" } else { hex96 }
                }
            }),
            vec![],
        )
        .expect("verify-state response")
    }

    #[test]
    fn verify_state_accepts_two_atomic_swap_senders_for_one_pending_transaction() {
        let response = verify_state_response_with_mempool_counts(1, 2);
        validate_health_response(&response, RpcResponseKind::VerifyState)
            .expect("atomic-shaped mempool counts should validate");
    }

    #[test]
    fn verify_state_rejects_more_than_two_senders_per_pending_transaction() {
        let response = verify_state_response_with_mempool_counts(1, 3);
        assert!(matches!(
            validate_health_response(&response, RpcResponseKind::VerifyState),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "mempool.sender_count"
        ));
    }

    #[test]
    fn verify_state_sender_limit_is_overflow_safe() {
        let response = verify_state_response_with_mempool_counts(u64::MAX, u64::MAX);
        validate_health_response(&response, RpcResponseKind::VerifyState)
            .expect("unrepresentable doubled bound should saturate at the response type maximum");
    }

    fn valid_atomic_swap_quote_request() -> RpcRequest {
        let swap = valid_signed_atomic_swap();
        atomic_swap_fee_quote_request(
            "atomic-quote",
            swap.unsigned.rfq_hash,
            swap.unsigned.market_envelope_hash,
            swap.unsigned.nav_epoch,
            swap.unsigned.expires_at_height,
            swap.unsigned.swap_nonce,
            swap.unsigned.leg_0.owner,
            swap.unsigned.leg_0.recipient,
            swap.unsigned.leg_0.issuer,
            swap.unsigned.leg_0.asset_id,
            swap.unsigned.leg_0.amount,
            swap.unsigned.leg_1.owner,
            swap.unsigned.leg_1.recipient,
            swap.unsigned.leg_1.issuer,
            swap.unsigned.leg_1.asset_id,
            swap.unsigned.leg_1.amount,
        )
    }

    fn valid_atomic_swap_quote_response() -> RpcResponse {
        let swap = valid_signed_atomic_swap();
        success_response(
            "atomic-quote",
            &json!({
                "schema": ATOMIC_SWAP_FEE_QUOTE_SCHEMA,
                "transaction_kind": ATOMIC_SWAP_TRANSACTION_KIND,
                "parent_height": 7,
                "parent_hash": "01".repeat(48),
                "parent_state_root": "02".repeat(48),
                "quote_height": 8,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "atomic_swap_weight_bytes": 4096,
                "leg_0": {
                    "owner": swap.unsigned.leg_0.owner,
                    "sender_balance": 1000,
                    "sender_sequence": 2,
                    "sequence": 3,
                    "mempool_pending_for_owner": 0,
                    "base_atomic_swap_fee": 22,
                    "state_expansion_fee": 0,
                    "minimum_fee": 22,
                    "sender_balance_after_fee": 978,
                    "sender_meets_reserve_after_fee": true
                },
                "leg_1": {
                    "owner": swap.unsigned.leg_1.owner,
                    "sender_balance": 1000,
                    "sender_sequence": 4,
                    "sequence": 5,
                    "mempool_pending_for_owner": 0,
                    "base_atomic_swap_fee": 22,
                    "state_expansion_fee": 0,
                    "minimum_fee": 22,
                    "sender_balance_after_fee": 978,
                    "sender_meets_reserve_after_fee": true
                },
                "unsigned_transaction": swap.unsigned
            }),
            vec![],
        )
        .expect("atomic quote response")
    }

    fn valid_atomic_swap_finality_response() -> RpcResponse {
        let hex96 = "01".repeat(48);
        let swap = valid_signed_atomic_swap();
        let tx_id = atomic_swap_transaction_tx_id(&swap);
        let receipt = json!({
            "tx_id": tx_id,
            "accepted": true,
            "code": "accepted",
            "message": "atomic swap applied",
            "fee_charged": 44,
            "fee_burned": 44,
            "minimum_fee": 44,
            "account_reserve": 10,
            "atomic_swap_legs": [
                {
                    "owner": swap.unsigned.leg_0.owner,
                    "recipient": swap.unsigned.leg_0.recipient,
                    "asset_id": swap.unsigned.leg_0.asset_id,
                    "amount": swap.unsigned.leg_0.amount,
                    "fee_charged": swap.unsigned.leg_0.fee,
                    "pre_sequence": 2,
                    "post_sequence": 3
                },
                {
                    "owner": swap.unsigned.leg_1.owner,
                    "recipient": swap.unsigned.leg_1.recipient,
                    "asset_id": swap.unsigned.leg_1.asset_id,
                    "amount": swap.unsigned.leg_1.amount,
                    "fee_charged": swap.unsigned.leg_1.fee,
                    "pre_sequence": 4,
                    "post_sequence": 5
                }
            ]
        });
        let finality = json!({
            "schema": "postfiat-tx-finality-v1",
            "proof_id": hex96,
            "chain_id": "postfiat-local",
            "genesis_hash": swap.unsigned.genesis_hash,
            "protocol_version": 1,
            "tx_id": tx_id,
            "confirmed": true,
            "verification_mode": "full-block-replay",
            "receipt": receipt,
            "receipt_index": 0,
            "receipt_count": 1,
            "block": {
                "header": {
                    "height": 8,
                    "parent_hash": "01".repeat(48),
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "block_hash": hex96,
                    "state_root": hex96,
                    "receipt_count": 1,
                    "certificate_id": hex96,
                    "certificate": valid_block_certificate(&hex96)
                },
                "receipt_ids": [tx_id]
            },
            "block_log_verified": true,
            "block_count": 8,
            "tip_hash": hex96,
            "tip_state_root": hex96
        });
        success_response(
            "atomic-finality",
            &json!({
                "schema": ATOMIC_SWAP_FINALITY_SCHEMA,
                "tx_id": tx_id,
                "finality": finality,
                "round_report_file": "/tmp/atomic-round.json",
                "artifact_dir": "/tmp/atomic-round",
                "readiness_wait_ms": 1.0,
                "mempool_submit_ms": 2.0,
                "mempool_batch_ms": 3.0,
                "certified_round_ms": 4.0,
                "total_ms": 10.0,
                "certified_sends_deferred": true,
                "round_ok": false
            }),
            vec![],
        )
        .expect("atomic finality response")
    }

    fn atomic_swap_submit_response(
        id: &str,
        swap: &postfiat_types::SignedAtomicSwapTransaction,
    ) -> RpcResponse {
        success_response(
            id,
            &json!({
                "tx_id": atomic_swap_transaction_tx_id(swap),
                "transaction": swap,
            }),
            vec![],
        )
        .expect("atomic submit response")
    }

    #[test]
    fn atomic_swap_quote_and_finality_wrappers_validate_and_decode() {
        let quote_request = valid_atomic_swap_quote_request();
        let quote = valid_atomic_swap_quote_response();
        let summary =
            decode_atomic_swap_fee_quote_summary(&quote, &quote_request).expect("atomic quote summary");
        assert_eq!(summary.leg_0.minimum_fee, 22);
        assert_eq!(summary.leg_1.sequence, 5);
        let pinned = mempool_submit_signed_atomic_swap_transaction_finality_from_quote_request(
            "atomic-pinned",
            serde_json::to_string(&valid_signed_atomic_swap()).expect("signed swap json"),
            &summary,
            Some(5_000),
        );
        assert_eq!(
            pinned.params["proxy_required_current_height"],
            json!(summary.parent_height)
        );
        assert_eq!(
            pinned.params["proxy_required_parent_hash"],
            json!(summary.parent_hash)
        );
        assert_eq!(
            pinned.params["proxy_required_state_root"],
            json!(summary.parent_state_root)
        );

        let mut finality_request = pinned;
        finality_request.id = "atomic-finality".to_string();
        let finality = valid_atomic_swap_finality_response();
        let summary = decode_atomic_swap_finality_summary(&finality, &finality_request)
            .expect("atomic finality summary");
        assert!(summary.accepted);
        assert_eq!(summary.receipt_code, "accepted");
    }

    #[test]
    fn atomic_swap_response_validation_rejects_inconsistent_quote_and_finality_tx_id() {
        let mut quote = valid_atomic_swap_quote_response();
        quote.result.as_mut().expect("quote result")["leg_0"]["minimum_fee"] = json!(23);
        assert!(matches!(
            validate_response_kind(&quote, RpcResponseKind::AtomicSwapFeeQuote),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "leg_0.minimum_fee"
        ));

        let mut pending_quote = valid_atomic_swap_quote_response();
        pending_quote.result.as_mut().expect("quote result")["leg_1"]["mempool_pending_for_owner"] =
            json!(1);
        assert!(matches!(
            validate_response_kind(&pending_quote, RpcResponseKind::AtomicSwapFeeQuote),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "leg_1.mempool_pending_for_owner"
        ));

        let mut skipped_parent_quote = valid_atomic_swap_quote_response();
        skipped_parent_quote.result.as_mut().expect("quote result")["quote_height"] = json!(9);
        assert!(matches!(
            validate_response_kind(&skipped_parent_quote, RpcResponseKind::AtomicSwapFeeQuote),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "quote_height"
        ));

        let mut finality = valid_atomic_swap_finality_response();
        let other_tx_id = "02".repeat(48);
        let finality_result = finality.result.as_mut().expect("finality result");
        finality_result["finality"]["tx_id"] = json!(other_tx_id);
        finality_result["finality"]["receipt"]["tx_id"] = json!(other_tx_id);
        finality_result["finality"]["block"]["receipt_ids"][0] = json!(other_tx_id);
        assert!(matches!(
            validate_response_kind(
                &finality,
                RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "finality.tx_id"
        ));
    }

    #[test]
    fn atomic_swap_quote_decode_rejects_response_substitution_before_signing() {
        let request = valid_atomic_swap_quote_request();
        let mut substituted = valid_atomic_swap_quote_response();
        substituted.result.as_mut().expect("quote result")["unsigned_transaction"]["leg_0"]["amount"] =
            json!(20_001);
        substituted.result.as_mut().expect("quote result")["leg_0"]["minimum_fee"] = json!(22);
        assert!(matches!(
            decode_atomic_swap_fee_quote_summary(&substituted, &request),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "unsigned_transaction.leg_0_amount"
        ));

        let mut wrong_id = valid_atomic_swap_quote_response();
        wrong_id.id = "another-request".to_string();
        assert!(matches!(
            decode_atomic_swap_fee_quote_summary(&wrong_id, &request),
            Err(RpcResponseValidationError::UnexpectedId { .. })
        ));
    }

    #[test]
    fn atomic_swap_finality_decode_rejects_a_different_valid_transaction() {
        let swap = valid_signed_atomic_swap();
        let request = mempool_submit_signed_atomic_swap_transaction_finality_request(
            "atomic-finality",
            serde_json::to_string(&swap).expect("signed swap JSON"),
            7,
            &"02".repeat(48),
            &"01".repeat(48),
            None,
        );
        let mut substituted = valid_atomic_swap_finality_response();
        substituted.result.as_mut().expect("finality result")["finality"]["receipt"]
            ["atomic_swap_legs"][0]["amount"] = json!(swap.unsigned.leg_0.amount + 1);
        assert!(matches!(
            decode_atomic_swap_finality_summary(&substituted, &request),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "finality.receipt.atomic_swap_legs.leg_0"
        ));

        let mut wrong_height = valid_atomic_swap_finality_response();
        wrong_height.result.as_mut().expect("finality result")["finality"]["block"]["header"]
            ["height"] = json!(9);
        wrong_height.result.as_mut().expect("finality result")["finality"]["block_count"] = json!(9);
        assert!(matches!(
            decode_atomic_swap_finality_summary(&wrong_height, &request),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "finality.block.header.height"
        ));

        let mut wrong_parent = valid_atomic_swap_finality_response();
        wrong_parent.result.as_mut().expect("finality result")["finality"]["block"]["header"]
            ["parent_hash"] = json!("03".repeat(48));
        assert!(matches!(
            decode_atomic_swap_finality_summary(&wrong_parent, &request),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "finality.block.header.parent_hash"
        ));

        let mut wrong_id = valid_atomic_swap_finality_response();
        wrong_id.id = "another-request".to_string();
        assert!(matches!(
            decode_atomic_swap_finality_summary(&wrong_id, &request),
            Err(RpcResponseValidationError::UnexpectedId { .. })
        ));
    }

    #[test]
    fn atomic_swap_raw_submit_decode_rejects_a_different_valid_transaction() {
        let submitted = valid_signed_atomic_swap();
        let request = mempool_submit_signed_atomic_swap_transaction_json_request(
            "atomic-submit",
            serde_json::to_string(&submitted).expect("submitted swap JSON"),
        );
        let accepted = atomic_swap_submit_response("atomic-submit", &submitted);
        let decoded = decode_atomic_swap_mempool_submit_entry(&accepted, &request)
            .expect("request-bound atomic submit response");
        assert_eq!(decoded.transaction, submitted);

        let mut other = valid_signed_atomic_swap();
        other.unsigned.swap_nonce = "ab".repeat(48);
        let substituted = atomic_swap_submit_response("atomic-submit", &other);
        validate_response_kind(
            &substituted,
            RpcResponseKind::MempoolSubmitSignedAtomicSwapTransaction,
        )
        .expect("substituted response remains structurally valid");
        assert!(matches!(
            decode_atomic_swap_mempool_submit_entry(&substituted, &request),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "transaction"
        ));

        let wrong_id = atomic_swap_submit_response("another-request", &submitted);
        assert!(matches!(
            decode_atomic_swap_mempool_submit_entry(&wrong_id, &request),
            Err(RpcResponseValidationError::UnexpectedId { .. })
        ));
    }

    #[test]
    fn atomic_swap_finality_requires_two_leg_receipts_and_mempool_ids_are_hash_bound() {
        for malformed in ["missing", "null", "one"] {
            let mut response = valid_atomic_swap_finality_response();
            let receipt = response
                .result
                .as_mut()
                .expect("finality result")
                .get_mut("finality")
                .and_then(|value| value.get_mut("receipt"))
                .and_then(Value::as_object_mut)
                .expect("finality receipt object");
            match malformed {
                "missing" => {
                    receipt.remove("atomic_swap_legs");
                }
                "null" => {
                    receipt.insert("atomic_swap_legs".to_string(), Value::Null);
                }
                "one" => {
                    let one_leg = receipt["atomic_swap_legs"][0].clone();
                    receipt.insert("atomic_swap_legs".to_string(), json!([one_leg]));
                }
                _ => unreachable!(),
            }
            assert!(
                validate_response_kind(
                    &response,
                    RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
                )
                .is_err(),
                "{malformed} atomic leg receipts must be rejected"
            );
        }

        let swap = valid_signed_atomic_swap();
        let forged_entry = success_response(
            "forged-atomic-entry",
            &json!({
                "tx_id": "ff".repeat(48),
                "transaction": swap
            }),
            vec![],
        )
        .expect("forged atomic entry response");
        assert!(matches!(
            validate_response_kind(
                &forged_entry,
                RpcResponseKind::MempoolSubmitSignedAtomicSwapTransaction
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "tx_id"
        ));
    }

    #[test]
    fn atomic_swap_finality_rejects_failed_undeferred_round_and_nonaccepted_receipt() {
        let mut failed_round = valid_atomic_swap_finality_response();
        let failed_round_result = failed_round.result.as_mut().expect("finality result");
        failed_round_result["certified_sends_deferred"] = json!(false);
        failed_round_result["round_ok"] = json!(false);
        assert!(matches!(
            validate_response_kind(
                &failed_round,
                RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "round_ok"
        ));

        let mut rejected = valid_atomic_swap_finality_response();
        let rejected_receipt =
            &mut rejected.result.as_mut().expect("finality result")["finality"]["receipt"];
        rejected_receipt["accepted"] = json!(false);
        rejected_receipt["code"] = json!("rejected");
        assert!(matches!(
            validate_response_kind(
                &rejected,
                RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "accepted"
        ));
    }

    #[test]
    fn atomic_swap_finality_binds_outer_fee_accounting_to_leg_receipts() {
        for (field, value) in [
            ("fee_charged", 43),
            ("fee_burned", 43),
            ("minimum_fee", 45),
            ("account_reserve", 0),
        ] {
            let mut response = valid_atomic_swap_finality_response();
            response.result.as_mut().expect("finality result")["finality"]["receipt"][field] =
                json!(value);
            assert!(matches!(
                validate_response_kind(
                    &response,
                    RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
                ),
                Err(RpcResponseValidationError::InvalidResult { field: invalid, .. })
                    if invalid == field
            ));
        }
    }

    #[test]
    fn generic_atomic_swap_submit_mempool_archive_and_account_history_validate() {
        let hex96 = "01".repeat(48);
        let swap = valid_signed_atomic_swap();
        let atomic_tx_id = hash_hex(
            postfiat_types::ATOMIC_SWAP_TRANSACTION_TX_ID_DOMAIN,
            &swap.tx_id_preimage_bytes(),
        );
        let entry = json!({"tx_id": atomic_tx_id, "transaction": swap});
        let submit = success_response("atomic-submit", &entry, vec![]).expect("submit response");
        validate_response_kind(
            &submit,
            RpcResponseKind::MempoolSubmitSignedAtomicSwapTransaction,
        )
        .expect("atomic submit response");

        let mempool = success_response(
            "atomic-mempool",
            &json!({"pending": [], "pending_atomic_swaps": [entry]}),
            vec![],
        )
        .expect("mempool response");
        validate_response_kind(&mempool, RpcResponseKind::MempoolStatus)
            .expect("atomic mempool response");

        let batch = json!({
            "batch_id": hex96,
            "transactions": [],
            "atomic_swap_transactions": [valid_signed_atomic_swap()]
        });
        let batch_response = success_response("atomic-batch", &batch, vec![]).expect("batch response");
        validate_response_kind(&batch_response, RpcResponseKind::MempoolBatch)
            .expect("atomic batch response");

        let archive = success_response(
            "atomic-archive",
            &json!([{
                "batch_kind": "transparent",
                "batch_id": hex96,
                "payload_hash": hex96,
                "payload_json": serde_json::to_string(&batch).expect("batch json")
            }]),
            vec![],
        )
        .expect("archive response");
        validate_response_kind(&archive, RpcResponseKind::BatchArchive)
            .expect("atomic archive response");

        let owner = valid_signed_atomic_swap().unsigned.leg_0.owner;
        let account_tx = success_response(
            "atomic-account-tx",
            &json!({
                "schema": "postfiat-account-tx-v1",
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "address": owner,
                "from_height": null,
                "to_height": null,
                "scan_limit": 10,
                "scanned_block_count": 1,
                "archive_lookup_count": 1,
                "truncated": false,
                "row_count": 1,
                "rows": [{
                    "tx_id": hex96,
                    "block_height": 1,
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "transaction_index": 0,
                    "transaction_kind": ATOMIC_SWAP_TRANSACTION_KIND,
                    "from": owner,
                    "to": valid_signed_atomic_swap().unsigned.leg_0.recipient,
                    "amount": 20_000,
                    "fee": 22,
                    "sequence": 3,
                    "memo_hash": null,
                    "asset_id": "10".repeat(48),
                    "issuer": format!("pf{}", "03".repeat(20)),
                    "tx_role": "leg_0",
                    "accepted": true,
                    "receipt_code": "accepted"
                }]
            }),
            vec![],
        )
        .expect("account tx response");
        validate_response_kind(&account_tx, RpcResponseKind::AccountTx)
            .expect("atomic account tx response");
    }

    #[test]
    fn asset_fee_quote_accepts_the_external_lane_operations() {
        // Both lane kinds are asset transaction kinds the node recognises;
        // the export is refused by the node until it is built, but a response
        // that carries one must still validate as a known kind.
        for kind in [
            postfiat_types::EXTERNAL_LANE_RELEASE_TRANSACTION_KIND_V1,
            postfiat_types::EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1,
        ] {
            assert!(is_supported_asset_transaction_kind(kind), "{kind}");
        }
        let response = success_response(
            "lane-export-quote",
            &json!({
                "schema": ASSET_FEE_QUOTE_SCHEMA,
                "transaction_kind": postfiat_types::EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1,
                "chain_id": "postfiat-local",
                "genesis_hash": "ef".repeat(48),
                "protocol_version": 1,
                "source": "pf1111111111111111111111111111111111111111",
                "sequence": 8,
                "sequence_source": "ledger_mempool",
                "sender_balance": 100,
                "sender_sequence": 7,
                "mempool_pending_for_sender": 0,
                "base_asset_fee": 22,
                "state_expansion_fee": 0,
                "minimum_fee": 22,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "asset_weight_bytes": 11000,
                "sender_balance_after_fee": 78,
                "sender_meets_reserve_after_fee": true,
                "operation": {
                    "operation": postfiat_types::EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1,
                    "sender": "pf1111111111111111111111111111111111111111",
                    "lane_id": "base-erc20",
                    "amount_atoms": 1_000,
                    "base_recipient": format!("0x{}", "2c".repeat(20))
                }
            }),
            vec![],
        )
        .expect("external lane export asset fee quote response");
        let summary = decode_asset_fee_quote_summary(&response)
            .expect("decode external lane export asset fee quote");
        assert_eq!(
            summary.transaction_kind,
            postfiat_types::EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1
        );
    }

    #[test]
    fn public_reserve_product_asset_fee_quotes_accept_current_protocol_operations() {
        let current_kinds = [
            MARKET_OPS_POLICY_REGISTER_TRANSACTION_KIND,
            MARKET_OPS_FINALIZE_TRANSACTION_KIND,
            FX_FIX_REGISTER_TRANSACTION_KIND_V1,
            FX_FIX_PAUSE_TRANSACTION_KIND_V1,
            FX_FIX_RESERVATION_CREATE_TRANSACTION_KIND_V1,
            FX_FIX_RESERVATION_RELEASE_TRANSACTION_KIND_V1,
            VAULT_BRIDGE_DEPOSIT_PROPOSE_TRANSACTION_KIND,
            VAULT_BRIDGE_DEPOSIT_CHALLENGE_TRANSACTION_KIND,
            VAULT_BRIDGE_DEPOSIT_ATTEST_TRANSACTION_KIND,
            VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND,
            VAULT_BRIDGE_DEPOSIT_CLAIM_TRANSACTION_KIND,
            VAULT_BRIDGE_FAST_INGRESS_LIFECYCLE_TRANSACTION_KIND,
            VAULT_BRIDGE_RECEIPT_SUBMIT_TRANSACTION_KIND,
            VAULT_BRIDGE_RECEIPT_COUNT_TRANSACTION_KIND,
            VAULT_BRIDGE_MINT_FROM_RECEIPTS_TRANSACTION_KIND,
            VAULT_BRIDGE_BURN_TO_REDEEM_TRANSACTION_KIND,
            VAULT_BRIDGE_REDEEM_SETTLE_TRANSACTION_KIND,
            VAULT_BRIDGE_BUCKET_IMPAIR_TRANSACTION_KIND,
            VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND,
            PFTL_UNISWAP_ROUTE_INIT_V2_TRANSACTION_KIND,
            PFTL_UNISWAP_ORDER_RESERVE_TRANSACTION_KIND,
            PFTL_UNISWAP_ORDER_RELEASE_TRANSACTION_KIND,
            PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND,
            PFTL_UNISWAP_REDEMPTION_FUND_TRANSACTION_KIND,
            PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
            PFTL_UNISWAP_ROUTE_EPOCH_ADVANCE_TRANSACTION_KIND,
            PFTL_UNISWAP_ROUTE_PAUSE_TRANSACTION_KIND,
            PFTL_UNISWAP_ROUTE_BRIDGE_POLICY_UPDATE_TRANSACTION_KIND,
        ];
        for kind in current_kinds {
            assert!(
                is_supported_asset_transaction_kind(kind),
                "asset fee quote inventory omitted {kind}"
            );
        }

        let hex96 = "ab".repeat(48);
        for (id, transaction_kind, operation) in [
            (
                "vault-finalize-quote",
                VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND,
                json!({
                    "operation": VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND,
                    "finalizer": "pf1-finalizer",
                    "asset_id": hex96,
                    "evidence_root": "cd".repeat(48)
                }),
            ),
            (
                "route-pause-quote",
                PFTL_UNISWAP_ROUTE_PAUSE_TRANSACTION_KIND,
                json!({
                    "operation": PFTL_UNISWAP_ROUTE_PAUSE_TRANSACTION_KIND,
                    "operator": "pf1-operator",
                    "route_id": "a666-mainnet-v2",
                    "paused": true
                }),
            ),
        ] {
            let response = success_response(
                id,
                &json!({
                    "schema": ASSET_FEE_QUOTE_SCHEMA,
                    "transaction_kind": transaction_kind,
                    "chain_id": "postfiat-local",
                    "genesis_hash": "ef".repeat(48),
                    "protocol_version": 1,
                    "source": "pf1-operator",
                    "sequence": 8,
                    "sequence_source": "ledger_mempool",
                    "sender_balance": 100,
                    "sender_sequence": 7,
                    "mempool_pending_for_sender": 0,
                    "base_asset_fee": 22,
                    "state_expansion_fee": 0,
                    "minimum_fee": 22,
                    "account_reserve": 10,
                    "transfer_fee_byte_quantum": 512,
                    "transfer_fee_per_quantum": 1,
                    "asset_weight_bytes": 11000,
                    "sender_balance_after_fee": 78,
                    "sender_meets_reserve_after_fee": true,
                    "operation": operation
                }),
                vec![],
            )
            .expect("public reserve product asset fee quote response");
            let summary = decode_asset_fee_quote_summary(&response)
                .expect("decode public reserve product asset fee quote");
            assert_eq!(summary.transaction_kind, transaction_kind);
        }
    }

    #[test]
    fn wallet_flow_summary_helpers_decode_validated_responses() {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let other_hex96 = "111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111";

        let fee_quote = success_response(
            "fee-quote-1",
            &json!({
                "schema": TRANSFER_FEE_QUOTE_SCHEMA,
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "from": "pf1-sender",
                "to": "pf1-recipient",
                "amount": 25,
                "sequence": 7,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 6,
                "mempool_pending_for_sender": 0,
                "recipient_exists": false,
                "will_create_recipient_account": true,
                "base_transfer_fee": 22,
                "state_expansion_fee": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_account_creation_fee": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "transfer_weight_bytes": 11000,
                "sender_balance_after_amount_and_fee": 43,
                "sender_meets_reserve_after_transfer": true,
                "recipient_balance_after_amount": null,
                "recipient_meets_reserve_after_transfer": true
            }),
            vec![],
        )
        .expect("transfer fee quote response");
        let quote_summary =
            decode_transfer_fee_quote_summary(&fee_quote).expect("fee quote summary");
        assert_eq!(quote_summary.chain_id, "postfiat-local");
        assert_eq!(quote_summary.amount, 25);
        assert_eq!(quote_summary.sequence, 7);
        assert_eq!(quote_summary.sequence_source, "explicit");
        assert_eq!(quote_summary.minimum_fee, 32);
        assert_eq!(quote_summary.sender_balance_after_amount_and_fee, Some(43));
        assert_eq!(quote_summary.recipient_balance_after_amount, None);

        let asset_fee_quote = success_response(
            "asset-fee-quote-1",
            &json!({
                "schema": ASSET_FEE_QUOTE_SCHEMA,
                "transaction_kind": ASSET_CREATE_TRANSACTION_KIND,
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "source": "pf1-sender",
                "sequence": 8,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 7,
                "mempool_pending_for_sender": 1,
                "base_asset_fee": 22,
                "state_expansion_fee": 20,
                "minimum_fee": 42,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "asset_weight_bytes": 11000,
                "sender_balance_after_fee": 58,
                "sender_meets_reserve_after_fee": true,
                "operation": {
                    "operation": ASSET_CREATE_TRANSACTION_KIND,
                    "issuer": "pf1-sender",
                    "code": "USD",
                    "version": 1,
                    "precision": 2
                }
            }),
            vec![],
        )
        .expect("asset fee quote response");
        let asset_quote_summary =
            decode_asset_fee_quote_summary(&asset_fee_quote).expect("asset fee quote summary");
        assert_eq!(
            asset_quote_summary.transaction_kind,
            ASSET_CREATE_TRANSACTION_KIND
        );
        assert_eq!(asset_quote_summary.sequence, 8);
        assert_eq!(asset_quote_summary.minimum_fee, 42);
        assert_eq!(asset_quote_summary.sender_balance_after_fee, Some(58));

        let escrow_fee_quote = success_response(
            "escrow-fee-quote-1",
            &json!({
                "schema": ESCROW_FEE_QUOTE_SCHEMA,
                "transaction_kind": ESCROW_CREATE_TRANSACTION_KIND,
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "source": "pf1-sender",
                "sequence": 9,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 8,
                "mempool_pending_for_sender": 1,
                "base_escrow_fee": 22,
                "state_expansion_fee": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "escrow_weight_bytes": 11000,
                "sender_balance_after_fee": 68,
                "sender_meets_reserve_after_fee": true,
                "operation": {
                    "operation": ESCROW_CREATE_TRANSACTION_KIND,
                    "owner": "pf1-sender",
                    "recipient": "pf1-recipient",
                    "asset_id": "PFT",
                    "amount": 20,
                    "condition": "secret",
                    "cancel_after": 5
                }
            }),
            vec![],
        )
        .expect("escrow fee quote response");
        let escrow_quote_summary =
            decode_escrow_fee_quote_summary(&escrow_fee_quote).expect("escrow fee quote summary");
        assert_eq!(
            escrow_quote_summary.transaction_kind,
            ESCROW_CREATE_TRANSACTION_KIND
        );
        assert_eq!(escrow_quote_summary.sequence, 9);
        assert_eq!(escrow_quote_summary.minimum_fee, 32);

        let signed_transfer = valid_signed_transfer(other_hex96);
        let mempool_submit = success_response(
            "mempool-submit-1",
            &json!({
                "tx_id": hex96,
                "transfer": signed_transfer
            }),
            vec![],
        )
        .expect("mempool submit response");
        let submit_summary = decode_mempool_submit_transfer_summary(&mempool_submit)
            .expect("mempool submit summary");
        assert_eq!(submit_summary.tx_id, hex96);
        assert_eq!(submit_summary.from, "pffaucet");
        assert_eq!(submit_summary.to, "pfrecipient");
        assert_eq!(submit_summary.amount, 42);
        assert_eq!(submit_summary.fee, 1);
        assert_eq!(submit_summary.sequence, 0);
        assert_eq!(submit_summary.algorithm_id, ML_DSA_65_ALGORITHM);

        let signed_submit_summary = decode_mempool_submit_signed_transfer_summary(&mempool_submit)
            .expect("signed mempool submit summary");
        assert_eq!(signed_submit_summary, submit_summary);

        let submit_summary_json =
            serde_json::to_value(&submit_summary).expect("submit summary json");
        assert!(submit_summary_json.get("public_key_hex").is_none());
        assert!(submit_summary_json.get("signature_hex").is_none());

        let tx_poll = tx_finality_request_from_submit("tx-poll-1", &submit_summary);
        assert_eq!(tx_poll.method, METHOD_TX);
        assert_eq!(tx_poll.params, json!({"tx_id": hex96}));

        let tx = success_response(
            "tx-1",
            &json!({
                "schema": "postfiat-tx-finality-v1",
                "proof_id": hex96,
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "tx_id": hex96,
                "confirmed": true,
                "receipt": {
                    "tx_id": hex96,
                    "accepted": true,
                    "code": "accepted",
                    "message": "transfer applied"
                },
                "receipt_index": 0,
                "receipt_count": 1,
                "block": {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [hex96]
                },
                "block_log_verified": true,
                "block_count": 1,
                "tip_hash": hex96,
                "tip_state_root": hex96
            }),
            vec![],
        )
        .expect("tx response");
        let finality_summary = decode_tx_finality_summary(&tx).expect("tx finality summary");
        assert_eq!(finality_summary.tx_id, hex96);
        assert!(finality_summary.accepted);
        assert_eq!(finality_summary.receipt_code, "accepted");
        assert_eq!(finality_summary.block_height, 1);
        assert_eq!(finality_summary.block_hash, hex96);
        assert_eq!(finality_summary.certificate_id, hex96);
        assert_eq!(finality_summary.registry_root, hex96);
        assert_eq!(finality_summary.quorum, 1);
        assert_eq!(finality_summary.validator_count, 1);
        assert_eq!(finality_summary.vote_count, 1);

        let names = vec![String::from("validator-0")];
        let mut ctx = FinalityCommitteeAtHeight { height: 1, genesis_hash: hex96, activation_height: Some(1), validators: &names, registry_root: hex96 };
        assert!(decode_tx_finality_summary_at(&tx, &ctx).is_err());
        let mut compact = tx.clone();
        let cert = compact.result.as_mut().unwrap()["block"]["header"]["certificate"].as_object_mut().unwrap();
        cert.remove("votes");
        let sig = "aa".repeat(3309);
        let set = postfiat_types::compact_vote::CompactVoteSet::from_signatures(
            postfiat_types::compact_vote::CompactVoteSetKind::BlockCertificate, hex96, &names,
            [("validator-0", ML_DSA_65_ALGORITHM, sig.as_str())].into_iter()).unwrap();
        cert.insert("vote_set".into(), json!(set.to_base64().unwrap()));
        assert_eq!(decode_tx_finality_summary_at(&compact, &ctx).unwrap().vote_count, 1);
        assert!(decode_tx_finality_summary(&compact).is_err());
        ctx.registry_root = other_hex96;
        assert!(decode_tx_finality_summary_at(&compact, &ctx).is_err());

        let mut bad_tx = tx;
        bad_tx.result.as_mut().expect("result")["receipt"]["tx_id"] = json!(other_hex96);
        assert!(matches!(
            decode_tx_finality_summary(&bad_tx),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "receipt.tx_id"
        ));
    }

    #[test]
    fn wallet_sign_owned_transfer_order_signs_fastpay_order() {
        let backup = wallet_backup_from_master_seed(
            "postfiat-wallet-sdk",
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
            0,
        )
        .expect("wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("identity");
        let order = OwnedTransferOrder {
            domain: postfiat_types::OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
                chain_id: "postfiat-wallet-sdk".to_string(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                registry_id: "cd".repeat(48),
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "ab".repeat(32),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: identity.public_key_hex.clone(),
                value: 99,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 42,
            memos: Vec::new(),
        };

        let signed = wallet_sign_owned_transfer_order(&backup, order.clone())
            .expect("owned-transfer signature");
        let public_key =
            crypto_hex_to_bytes(&signed.owner_pubkey_hex).expect("owner public key bytes");
        let signature =
            crypto_hex_to_bytes(&signed.owner_signature_hex).expect("owner signature bytes");

        assert_eq!(signed.owner_pubkey_hex, identity.public_key_hex);
        assert_eq!(signed.order, order);
        assert!(ml_dsa_65_verify_with_context(
            &public_key,
            &owned_transfer_signing_bytes(&signed.order),
            &signature,
            OWNED_TRANSFER_CONTEXT,
        ));
    }

    #[test]
    fn wallet_refuses_to_sign_fastpay_order_for_foreign_chain() {
        let backup = wallet_backup_from_master_seed(
            "postfiat-wallet-sdk",
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
            0,
        )
        .expect("wallet backup");
        let order = OwnedTransferOrder {
            domain: postfiat_types::OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
                chain_id: "postfiat-foreign-chain".to_string(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                registry_id: "cd".repeat(48),
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "ab".repeat(32),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "ef".repeat(32),
                value: 99,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 42,
            memos: Vec::new(),
        };

        let error = wallet_sign_owned_transfer_order(&backup, order)
            .expect_err("foreign-chain FastPay order must fail closed");
        assert!(error.to_string().contains("does not match wallet chain"));
    }

    #[test]
    fn wallet_sign_owned_unwrap_order_signs_fastpay_unwrap_order() {
        let backup = wallet_backup_from_master_seed(
            "postfiat-wallet-sdk",
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
            0,
        )
        .expect("wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("identity");
        let order = postfiat_types::OwnedUnwrapOrder {
            domain: postfiat_types::OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
                chain_id: "postfiat-wallet-sdk".to_string(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                registry_id: "cd".repeat(48),
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "cd".repeat(32),
                version: 2,
            }],
            to_address: identity.address.clone(),
            amount: 25,
            asset: "PFT".to_string(),
            fee: 1,
            nonce: 43,
            memos: Vec::new(),
        };

        let signed =
            wallet_sign_owned_unwrap_order(&backup, order.clone()).expect("owned-unwrap signature");
        let public_key =
            crypto_hex_to_bytes(&signed.owner_pubkey_hex).expect("owner public key bytes");
        let signature =
            crypto_hex_to_bytes(&signed.owner_signature_hex).expect("owner signature bytes");

        assert_eq!(signed.owner_pubkey_hex, identity.public_key_hex);
        assert_eq!(signed.order, order);
        assert!(ml_dsa_65_verify_with_context(
            &public_key,
            &owned_unwrap_signing_bytes(&signed.order),
            &signature,
            OWNED_UNWRAP_CONTEXT,
        ));
    }

    #[test]
    fn wallet_signs_fastpay_v3_only_against_exact_live_recovery_capability() {
        let backup = wallet_backup_from_master_seed(
            "postfiat-wallet-sdk",
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
            0,
        )
        .expect("wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("identity");
        let domain = postfiat_types::OwnedCertificateDomain {
            schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: backup.chain_id.clone(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            registry_id: "cd".repeat(48),
        };
        let capabilities = postfiat_types::FastPayRecoveryCapabilitiesV1 {
            mint_version: None,
            schema: postfiat_types::FASTPAY_RECOVERY_CAPABILITIES_SCHEMA_V1.to_string(),
            domain: domain.clone(),
            committee_epoch: 7,
            current_height: 100,
            validator_count: 4,
            quorum: 3,
            policy: postfiat_types::FastPayRecoveryPolicyV1 {
                retired_schemes: Default::default(),
                schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
                activation_height: 90,
                max_validity_blocks: 20,
                max_recovery_blocks: 20,
            },
        };
        let recovery = postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch: 7,
            lock_id: "00".repeat(48),
            valid_from_height: 100,
            expires_at_height: 110,
            recovery_closes_at_height: 120,
        };
        let mut transfer = postfiat_types::OwnedTransferOrderV3 {
            domain: domain.clone(),
            recovery: recovery.clone(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "ef".repeat(32),
                version: 2,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: identity.public_key_hex.clone(),
                value: 49,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 7,
            memos: Vec::new(),
        };
        transfer.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&transfer);
        let signed_transfer =
            wallet_sign_owned_transfer_order_v3(&backup, transfer.clone(), &capabilities)
                .expect("sign FastPay v3 transfer");
        assert_eq!(signed_transfer.order, transfer);
        assert_eq!(signed_transfer.owner_pubkey_hex, identity.public_key_hex);
        assert!(ml_dsa_65_verify_with_context(
            &crypto_hex_to_bytes(&signed_transfer.owner_pubkey_hex).expect("owner key"),
            &postfiat_execution::owned_transfer_v3_signing_bytes(&signed_transfer.order),
            &crypto_hex_to_bytes(&signed_transfer.owner_signature_hex).expect("owner signature"),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        ));

        let mut unwrap = postfiat_types::OwnedUnwrapOrderV3 {
            domain,
            recovery,
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "12".repeat(32),
                version: 3,
            }],
            to_address: identity.address,
            amount: 49,
            asset: "PFT".to_string(),
            fee: 1,
            nonce: 8,
            memos: Vec::new(),
        };
        unwrap.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&unwrap);
        let signed_unwrap =
            wallet_sign_owned_unwrap_order_v3(&backup, unwrap.clone(), &capabilities)
                .expect("sign FastPay v3 unwrap");
        assert_eq!(signed_unwrap.order, unwrap);
        assert!(ml_dsa_65_verify_with_context(
            &crypto_hex_to_bytes(&signed_unwrap.owner_pubkey_hex).expect("unwrap owner key"),
            &postfiat_execution::owned_unwrap_v3_signing_bytes(&signed_unwrap.order),
            &crypto_hex_to_bytes(&signed_unwrap.owner_signature_hex)
                .expect("unwrap owner signature"),
            postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
        ));

        let mut wrong_capability = capabilities;
        wrong_capability.committee_epoch = 8;
        let error = wallet_sign_owned_transfer_order_v3(
            &backup,
            signed_transfer.order,
            &wrong_capability,
        )
        .expect_err("wallet must not sign against a different live committee");
        assert!(error.to_string().contains("live recovery capability"));
    }

    #[test]
    fn wallet_verifies_fastpay_apply_ack_signature_and_rejects_tampering() {
        let validator = ml_dsa_65_keygen_from_seed(&[9_u8; 32]);
        let validator_public_key_hex = crypto_bytes_to_hex(&validator.public_key);
        let mut acknowledgement = postfiat_types::FastPayApplyAckV1 {
            schema: postfiat_types::FASTPAY_APPLY_ACK_SCHEMA_V1.to_string(),
            domain: postfiat_types::OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
                chain_id: "postfiat-wallet-sdk".to_string(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                registry_id: "cd".repeat(48),
            },
            committee_epoch: 7,
            lock_id: "11".repeat(48),
            order_digest: "22".repeat(48),
            certificate_digest: "33".repeat(48),
            terminal_state_digest: "44".repeat(48),
            validator_id: "validator-0".to_string(),
            signature_hex: String::new(),
        };
        let signing_bytes = postfiat_execution::fastpay_apply_ack_signing_bytes_v1(
            &acknowledgement,
        )
        .expect("acknowledgement signing bytes");
        acknowledgement.signature_hex = crypto_bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &validator.private_key,
                &signing_bytes,
                postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
            )
            .expect("sign acknowledgement"),
        );

        wallet_verify_fastpay_apply_ack_v1(&acknowledgement, &validator_public_key_hex)
            .expect("valid acknowledgement");

        acknowledgement.terminal_state_digest = "55".repeat(48);
        let error = wallet_verify_fastpay_apply_ack_v1(
            &acknowledgement,
            &validator_public_key_hex,
        )
        .expect_err("tampered acknowledgement must fail");
        assert!(error.to_string().contains("signature is invalid"));
    }

    #[test]
    fn account_and_receipt_summary_helpers_decode_validated_responses() {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        let account = success_response(
            "account-1",
            &json!({
                "address": "pf1-test",
                "balance": 25,
                "sequence": 7,
                "public_key_hex": hex96
            }),
            vec![],
        )
        .expect("account response");
        let account_summary = decode_account_summary(&account).expect("account summary");
        assert_eq!(
            account_summary,
            AccountSummary {
                address: "pf1-test".to_string(),
                balance: 25,
                sequence: 7,
                public_key_hex: Some(hex96.to_string()),
            }
        );

        let unbound_account = success_response(
            "account-2",
            &json!({
                "address": "pf1-unbound",
                "balance": 10,
                "sequence": 0,
                "public_key_hex": null
            }),
            vec![],
        )
        .expect("unbound account response");
        let unbound_summary =
            decode_account_summary(&unbound_account).expect("unbound account summary");
        assert_eq!(unbound_summary.public_key_hex, None);

        let receipts = success_response(
            "receipts-1",
            &json!([
                {
                    "tx_id": hex96,
                    "accepted": true,
                    "code": "accepted",
                    "message": "transfer applied"
                },
                {
                    "tx_id": "local-sim",
                    "accepted": false,
                    "code": "duplicate_witness",
                    "message": "witness already processed"
                }
            ]),
            vec![],
        )
        .expect("receipts response");
        let receipt_summaries = decode_receipt_summaries(&receipts).expect("receipt summaries");
        assert_eq!(receipt_summaries.len(), 2);
        assert!(receipt_summaries[0].accepted);
        assert_eq!(receipt_summaries[0].tx_id, hex96);
        assert_eq!(receipt_summaries[1].code, "duplicate_witness");

        let bad_account = success_response(
            "account-3",
            &json!({
                "address": "pf1-bad",
                "balance": 25,
                "sequence": 7,
                "public_key_hex": "AA"
            }),
            vec![],
        )
        .expect("bad account response");
        assert!(matches!(
            decode_account_summary(&bad_account),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "public_key_hex"
        ));
    }

    #[test]
    fn wallet_sdk_creates_identity_and_signs_quoted_transfer_without_key_file() {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let master_seed_hex = "000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F";
        let backup = wallet_backup_from_master_seed("postfiat-wallet-sdk", master_seed_hex, 2)
            .expect("wallet backup");
        assert!(backup.master_seed_hex.is_empty());
        assert!(!serde_json::to_string(&backup).unwrap().contains(&master_seed_hex.to_lowercase()));

        let identity = wallet_identity_from_backup(&backup).expect("wallet identity");
        assert_eq!(identity.algorithm_id, ML_DSA_65_ALGORITHM);
        assert_eq!(identity.chain_id, "postfiat-wallet-sdk");
        assert_eq!(identity.account_index, 2);
        assert!(identity.private_key_material_redacted);
        assert!(identity.address.starts_with("pf"));
        assert_eq!(
            identity.address_checksummed,
            postfiat_crypto_provider::checksum_address(&identity.address).expect("checksum")
        );
        assert_eq!(identity.address_checksummed.to_ascii_lowercase(), identity.address);

        let restored_identity = wallet_identity_from_backup(&backup).expect("restored identity");
        assert_eq!(restored_identity, identity);

        let quote_request = transfer_fee_quote_request(
            "fee-quote-1",
            identity.address.clone(),
            "pf0000000000000000000000000000000000000001",
            25,
            Some(7),
        );
        let fee_quote = success_response(
            "fee-quote-1",
            &json!({
                "schema": TRANSFER_FEE_QUOTE_SCHEMA,
                "chain_id": "postfiat-wallet-sdk",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "from": identity.address,
                "to": "pf0000000000000000000000000000000000000001",
                "amount": 25,
                "sequence": 7,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 6,
                "mempool_pending_for_sender": 0,
                "recipient_exists": false,
                "will_create_recipient_account": true,
                "base_transfer_fee": 22,
                "state_expansion_fee": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_account_creation_fee": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "transfer_weight_bytes": 11000,
                "sender_balance_after_amount_and_fee": 43,
                "sender_meets_reserve_after_transfer": true,
                "recipient_balance_after_amount": 25,
                "recipient_meets_reserve_after_transfer": true
            }),
            vec![],
        )
        .expect("transfer fee quote response");
        let quote_summary =
            decode_transfer_fee_quote_summary(&fee_quote).expect("fee quote summary");
        let signed = wallet_sign_transfer_from_quote(&backup, &quote_request, &quote_summary)
            .expect("signed request-bound quoted transfer");
        assert_eq!(signed.unsigned.chain_id, quote_summary.chain_id);
        assert_eq!(signed.unsigned.genesis_hash, quote_summary.genesis_hash);
        assert_eq!(
            signed.unsigned.protocol_version,
            quote_summary.protocol_version
        );
        assert_eq!(signed.unsigned.from, quote_summary.from);
        assert_eq!(signed.unsigned.to, quote_summary.to);
        assert_eq!(signed.unsigned.amount, quote_summary.amount);
        assert_eq!(signed.unsigned.fee, quote_summary.minimum_fee);
        assert_eq!(signed.unsigned.sequence, quote_summary.sequence);
        assert_eq!(signed.algorithm_id, ML_DSA_65_ALGORITHM);
        assert_eq!(signed.public_key_hex, restored_identity.public_key_hex);
        signed.validate().expect("signed transfer validates");
        for (to, code) in [
            ("pf1-recipient", "invalid_recipient_address"),
            (identity.address_checksummed.as_str(), "noncanonical_recipient_address"),
        ] {
            let error = wallet_sign_transfer_from_fields(
                &backup,
                WalletSignTransferFields {
                    chain_id: quote_summary.chain_id.clone(),
                    genesis_hash: quote_summary.genesis_hash.clone(),
                    protocol_version: quote_summary.protocol_version,
                    to: to.to_string(),
                    amount: 25,
                    fee: 32,
                    sequence: 7,
                },
            )
            .expect_err("wallet signed a non-canonical recipient");
            assert!(
                error
                    .to_string()
                    .contains(&format!("wallet refuses to sign: {code}: transfer.to")),
                "{error}"
            );
        }

        let public_key = crypto_hex_to_bytes(&signed.public_key_hex).expect("public key bytes");
        let signature = crypto_hex_to_bytes(&signed.signature_hex).expect("signature bytes");
        assert!(ml_dsa_65_verify(
            &public_key,
            &signed.unsigned.signing_bytes(),
            &signature
        ));

        let asset_fee_quote = success_response(
            "asset-fee-quote-1",
            &json!({
                "schema": ASSET_FEE_QUOTE_SCHEMA,
                "transaction_kind": ASSET_CREATE_TRANSACTION_KIND,
                "chain_id": "postfiat-wallet-sdk",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "source": restored_identity.address.as_str(),
                "sequence": 8,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 7,
                "mempool_pending_for_sender": 0,
                "base_asset_fee": 22,
                "state_expansion_fee": 20,
                "minimum_fee": 42,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "asset_weight_bytes": 11000,
                "sender_balance_after_fee": 58,
                "sender_meets_reserve_after_fee": true,
                "operation": {
                    "operation": ASSET_CREATE_TRANSACTION_KIND,
                    "issuer": restored_identity.address.as_str(),
                    "code": "USD",
                    "version": 1,
                    "precision": 2
                }
            }),
            vec![],
        )
        .expect("asset fee quote response");
        let signed_asset = wallet_sign_asset_transaction_from_quote(&backup, &asset_fee_quote)
            .expect("signed quoted asset transaction");
        assert_eq!(signed_asset.unsigned.signature_algorithm_id, backup.algorithm_id);
        assert_wallet_context_binding(&signed_asset.public_key_hex, &signed_asset.signature_hex,
            &signed_asset.unsigned.signing_bytes());
        assert_eq!(signed_asset.unsigned.chain_id, "postfiat-wallet-sdk");
        assert_eq!(signed_asset.unsigned.genesis_hash, hex96);
        assert_eq!(signed_asset.unsigned.protocol_version, 1);
        assert_eq!(signed_asset.unsigned.source, restored_identity.address);
        assert_eq!(
            signed_asset.unsigned.transaction_kind,
            ASSET_CREATE_TRANSACTION_KIND
        );
        assert_eq!(signed_asset.unsigned.fee, 42);
        assert_eq!(signed_asset.unsigned.sequence, 8);
        assert_eq!(signed_asset.algorithm_id, ML_DSA_65_ALGORITHM);
        assert_eq!(
            signed_asset.public_key_hex,
            restored_identity.public_key_hex
        );
        signed_asset.validate().expect("signed asset validates");

        let asset_public_key =
            crypto_hex_to_bytes(&signed_asset.public_key_hex).expect("asset public key bytes");
        let asset_signature =
            crypto_hex_to_bytes(&signed_asset.signature_hex).expect("asset signature bytes");
        assert!(ml_dsa_65_verify(
            &asset_public_key,
            &signed_asset.unsigned.signing_bytes(),
            &asset_signature
        ));

        let escrow_fee_quote = success_response(
            "escrow-fee-quote-1",
            &json!({
                "schema": ESCROW_FEE_QUOTE_SCHEMA,
                "transaction_kind": ESCROW_CREATE_TRANSACTION_KIND,
                "chain_id": "postfiat-wallet-sdk",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "source": restored_identity.address.as_str(),
                "sequence": 9,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 8,
                "mempool_pending_for_sender": 0,
                "base_escrow_fee": 22,
                "state_expansion_fee": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "escrow_weight_bytes": 11000,
                "sender_balance_after_fee": 68,
                "sender_meets_reserve_after_fee": true,
                "operation": {
                    "operation": ESCROW_CREATE_TRANSACTION_KIND,
                    "owner": restored_identity.address.as_str(),
                    "recipient": "pf0000000000000000000000000000000000000001",
                    "asset_id": "PFT",
                    "amount": 20,
                    "condition": "secret",
                    "cancel_after": 5
                }
            }),
            vec![],
        )
        .expect("escrow fee quote response");
        let signed_escrow = wallet_sign_escrow_transaction_from_quote(&backup, &escrow_fee_quote)
            .expect("signed quoted escrow transaction");
        assert_eq!(signed_escrow.unsigned.signature_algorithm_id, backup.algorithm_id);
        assert_wallet_context_binding(&signed_escrow.public_key_hex, &signed_escrow.signature_hex,
            &signed_escrow.unsigned.signing_bytes());
        assert_eq!(signed_escrow.unsigned.chain_id, "postfiat-wallet-sdk");
        assert_eq!(signed_escrow.unsigned.genesis_hash, hex96);
        assert_eq!(signed_escrow.unsigned.protocol_version, 1);
        assert_eq!(signed_escrow.unsigned.source, restored_identity.address);
        assert_eq!(
            signed_escrow.unsigned.transaction_kind,
            ESCROW_CREATE_TRANSACTION_KIND
        );
        assert_eq!(signed_escrow.unsigned.fee, 32);
        assert_eq!(signed_escrow.unsigned.sequence, 9);
        match &signed_escrow.unsigned.operation {
            EscrowTransactionOperation::EscrowCreate(operation) => {
                assert_eq!(operation.finish_after, 0);
                assert_eq!(operation.cancel_after, 5);
            }
            other => panic!("expected escrow_create operation, found {other:?}"),
        }
        assert_eq!(signed_escrow.algorithm_id, ML_DSA_65_ALGORITHM);
        assert_eq!(
            signed_escrow.public_key_hex,
            restored_identity.public_key_hex
        );
        signed_escrow.validate().expect("signed escrow validates");

        let escrow_public_key =
            crypto_hex_to_bytes(&signed_escrow.public_key_hex).expect("escrow public key bytes");
        let escrow_signature =
            crypto_hex_to_bytes(&signed_escrow.signature_hex).expect("escrow signature bytes");
        assert!(ml_dsa_65_verify(
            &escrow_public_key,
            &signed_escrow.unsigned.signing_bytes(),
            &escrow_signature
        ));

        let nft_fee_quote = success_response(
            "nft-fee-quote-1",
            &json!({
                "schema": NFT_FEE_QUOTE_SCHEMA,
                "transaction_kind": NFT_MINT_TRANSACTION_KIND,
                "chain_id": "postfiat-wallet-sdk",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "source": restored_identity.address.as_str(),
                "sequence": 10,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 9,
                "mempool_pending_for_sender": 0,
                "base_nft_fee": 22,
                "state_expansion_fee": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "nft_weight_bytes": 11000,
                "sender_balance_after_fee": 68,
                "sender_meets_reserve_after_fee": true,
                "issuer_transfer_fee": 0,
                "sender_balance_after_fee_and_issuer_transfer_fee": 68,
                "sender_meets_reserve_after_fee_and_issuer_transfer_fee": true,
                "operation": {
                    "operation": NFT_MINT_TRANSACTION_KIND,
                    "issuer": restored_identity.address.as_str(),
                    "collection_id": "wallet-sdk-collection",
                    "serial": 1,
                    "owner": "pf0000000000000000000000000000000000000002",
                    "metadata_hash": "ab".repeat(32),
                    "metadata_uri": "ipfs://postfiat-nft",
                    "flags": NFT_FLAG_TRANSFERABLE,
                    "collection_flags": NFT_COLLECTION_FLAG_TRANSFER_LOCKED,
                    "issuer_transfer_fee": 7
                }
            }),
            vec![],
        )
        .expect("nft fee quote response");
        let signed_nft = wallet_sign_nft_transaction_from_quote(&backup, &nft_fee_quote)
            .expect("signed quoted nft transaction");
        assert_eq!(signed_nft.unsigned.signature_algorithm_id, backup.algorithm_id);
        assert_wallet_context_binding(&signed_nft.public_key_hex, &signed_nft.signature_hex,
            &signed_nft.unsigned.signing_bytes());
        assert_eq!(signed_nft.unsigned.chain_id, "postfiat-wallet-sdk");
        assert_eq!(signed_nft.unsigned.genesis_hash, hex96);
        assert_eq!(signed_nft.unsigned.protocol_version, 1);
        assert_eq!(signed_nft.unsigned.source, restored_identity.address);
        assert_eq!(
            signed_nft.unsigned.transaction_kind,
            NFT_MINT_TRANSACTION_KIND
        );
        assert_eq!(signed_nft.unsigned.fee, 32);
        assert_eq!(signed_nft.unsigned.sequence, 10);
        assert_eq!(signed_nft.algorithm_id, ML_DSA_65_ALGORITHM);
        assert_eq!(signed_nft.public_key_hex, restored_identity.public_key_hex);
        signed_nft.validate().expect("signed nft validates");

        let nft_public_key =
            crypto_hex_to_bytes(&signed_nft.public_key_hex).expect("nft public key bytes");
        let nft_signature =
            crypto_hex_to_bytes(&signed_nft.signature_hex).expect("nft signature bytes");
        assert!(ml_dsa_65_verify(
            &nft_public_key,
            &signed_nft.unsigned.signing_bytes(),
            &nft_signature
        ));

        let offer_fee_quote = success_response(
            "offer-fee-quote-1",
            &json!({
                "schema": OFFER_FEE_QUOTE_SCHEMA,
                "transaction_kind": OFFER_CREATE_TRANSACTION_KIND,
                "chain_id": "postfiat-wallet-sdk",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "source": restored_identity.address.as_str(),
                "sequence": 11,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 10,
                "mempool_pending_for_sender": 0,
                "base_offer_fee": 22,
                "match_fee": 0,
                "state_expansion_fee": 10,
                "estimated_cross_count": 0,
                "max_dex_crosses_per_transaction": 64,
                "will_create_residual_offer": true,
                "offer_object_reserve": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "offer_weight_bytes": 11000,
                "sender_balance_after_fee": 68,
                "sender_balance_after_fee_and_reserve": 58,
                "sender_meets_reserve_after_fee": true,
                "sender_meets_reserve_after_fee_and_reserve": true,
                "operation": {
                    "operation": OFFER_CREATE_TRANSACTION_KIND,
                    "owner": restored_identity.address.as_str(),
                    "taker_gets_asset_id": "PFT",
                    "taker_gets_amount": 25,
                    "taker_pays_asset_id": hex96,
                    "taker_pays_amount": 10,
                    "expiration_height": 50
                }
            }),
            vec![],
        )
        .expect("offer fee quote response");
        // The request the caller sent for that quote. The wallet signs an
        // offer quote only for the request that produced it.
        let offer_quote_request = offer_fee_quote_request(
            "offer-fee-quote-1",
            &restored_identity.address,
            serde_json::to_string(&offer_fee_quote.result.as_ref().expect("result")["operation"])
                .expect("offer operation JSON"),
            Some(11),
        );
        let signed_offer = wallet_sign_offer_transaction_for_request(
            &backup,
            &offer_quote_request,
            &offer_fee_quote,
        )
        .expect("signed quoted offer transaction");
        assert_eq!(signed_offer.unsigned.signature_algorithm_id, backup.algorithm_id);
        assert_wallet_context_binding(&signed_offer.public_key_hex, &signed_offer.signature_hex,
            &signed_offer.unsigned.signing_bytes());
        assert_eq!(signed_offer.unsigned.chain_id, "postfiat-wallet-sdk");
        assert_eq!(signed_offer.unsigned.genesis_hash, hex96);
        assert_eq!(signed_offer.unsigned.protocol_version, 1);
        assert_eq!(signed_offer.unsigned.source, restored_identity.address);
        assert_eq!(
            signed_offer.unsigned.transaction_kind,
            OFFER_CREATE_TRANSACTION_KIND
        );
        assert_eq!(signed_offer.unsigned.fee, 32);
        assert_eq!(signed_offer.unsigned.sequence, 11);
        assert_eq!(signed_offer.algorithm_id, ML_DSA_65_ALGORITHM);
        assert_eq!(
            signed_offer.public_key_hex,
            restored_identity.public_key_hex
        );
        signed_offer.validate().expect("signed offer validates");

        let offer_public_key =
            crypto_hex_to_bytes(&signed_offer.public_key_hex).expect("offer public key bytes");
        let offer_signature =
            crypto_hex_to_bytes(&signed_offer.signature_hex).expect("offer signature bytes");
        assert!(ml_dsa_65_verify(
            &offer_public_key,
            &signed_offer.unsigned.signing_bytes(),
            &offer_signature
        ));

        let mut mismatched_nft_quote = nft_fee_quote.clone();
        mismatched_nft_quote.result.as_mut().expect("result")["source"] = json!("pf1-other-sender");
        let nft_mismatch = wallet_sign_nft_transaction_from_quote(&backup, &mismatched_nft_quote)
            .expect_err("nft quote source mismatch");
        assert!(nft_mismatch
            .message()
            .contains("does not match wallet address"));

        // The quote names another source than the request.
        let mut mismatched_offer_quote = offer_fee_quote.clone();
        mismatched_offer_quote.result.as_mut().expect("result")["source"] =
            json!("pf1-other-sender");
        let offer_mismatch = wallet_sign_offer_transaction_for_request(
            &backup,
            &offer_quote_request,
            &mismatched_offer_quote,
        )
        .expect_err("offer quote source mismatch");
        assert!(offer_mismatch
            .message()
            .contains("does not match request"));
        // Request and quote agree, on a source that is not this wallet.
        let other_source_request = offer_fee_quote_request(
            "offer-fee-quote-1",
            "pf1-other-sender",
            serde_json::to_string(&offer_fee_quote.result.as_ref().expect("result")["operation"])
                .expect("offer operation JSON"),
            Some(11),
        );
        let offer_mismatch = wallet_sign_offer_transaction_for_request(
            &backup,
            &other_source_request,
            &mismatched_offer_quote,
        )
        .expect_err("offer quote for another wallet");
        assert!(offer_mismatch
            .message()
            .contains("does not match wallet address"));

        let mut mismatched_asset_quote = asset_fee_quote.clone();
        mismatched_asset_quote.result.as_mut().expect("result")["source"] =
            json!("pf1-other-sender");
        let asset_mismatch =
            wallet_sign_asset_transaction_from_quote(&backup, &mismatched_asset_quote)
                .expect_err("asset quote source mismatch");
        assert!(asset_mismatch
            .message()
            .contains("does not match wallet address"));

        let mut mismatched_quote = quote_summary.clone();
        mismatched_quote.from = "pf1-other-sender".to_string();
        let mismatch =
            wallet_sign_transfer_from_quote(&backup, &quote_request, &mismatched_quote)
                .expect_err("quote sender mismatch");
        assert!(mismatch.message().contains("does not match request"));

        let mut substituted_quote = quote_summary.clone();
        substituted_quote.to = "pf1-attacker".to_string();
        substituted_quote.amount = 10_000;
        let substitution =
            wallet_sign_transfer_from_quote(&backup, &quote_request, &substituted_quote)
                .expect_err("RPC-selected transfer intent reached signing");
        assert!(substitution.message().contains("transfer quote to"));

        let wrong_chain = wallet_sign_transfer_from_fields(
            &backup,
            WalletSignTransferFields {
                chain_id: "postfiat-other-chain".to_string(),
                genesis_hash: hex96.to_string(),
                protocol_version: 1,
                to: "pf0000000000000000000000000000000000000001".to_string(),
                amount: 25,
                fee: 32,
                sequence: 7,
            },
        )
        .expect_err("wrong chain rejected");
        assert!(wrong_chain
            .message()
            .contains("does not match wallet backup"));

        assert!(
            wallet_backup_from_master_seed("postfiat-wallet-sdk", "abcd", 0)
                .expect_err("short seed rejected")
                .message()
                .contains("32 bytes")
        );
    }

    /// A test wallet on chain `postfiat-wallet-sdk`.
    fn offer_test_wallet() -> (WalletBackupFile, WalletIdentity) {
        let backup = wallet_backup_from_master_seed(
            "postfiat-wallet-sdk",
            "000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F",
            2,
        )
        .expect("wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("wallet identity");
        (backup, identity)
    }

    /// The `operation` object of a node `offer_fee_quote` for the test offer
    /// with expiry `expiration_height`. The node echoes the parsed
    /// `OfferCreateOperation` (`crates/node/src/lifecycle_queries.rs`,
    /// `offer_fee_quote`) as serde writes it.
    fn node_offer_create_operation(owner: &str, expiration_height: u64) -> serde_json::Value {
        serde_json::to_value(OfferTransactionOperation::OfferCreate(
            postfiat_types::OfferCreateOperation {
                owner: owner.to_string(),
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount: 25,
                taker_pays_asset_id: "01".repeat(48),
                taker_pays_amount: 10,
                expiration_height,
            },
        ))
        .expect("offer_create operation serializes")
    }

    /// The same for an offer with no expiry. `OfferCreateOperation` does not
    /// serialize a zero `expiration_height`, so the key is absent.
    fn node_offer_create_operation_without_expiry(owner: &str) -> serde_json::Value {
        let operation = node_offer_create_operation(owner, 0);
        assert_eq!(
            operation.get("expiration_height"),
            None,
            "the node's wire form of expiration_height 0 is an absent key"
        );
        operation
    }

    /// The same for an offer with a positive expiry, which the node writes out.
    fn node_offer_create_operation_with_expiry(
        owner: &str,
        expiration_height: u64,
    ) -> serde_json::Value {
        assert!(expiration_height > 0);
        let operation = node_offer_create_operation(owner, expiration_height);
        assert_eq!(operation["expiration_height"], json!(expiration_height));
        operation
    }

    /// The `offer_create` a caller asks for: it sells 25 PFT for 10 of an
    /// issued asset and expires at `expiration_height`.
    fn requested_offer_create(owner: &str, expiration_height: u64) -> serde_json::Value {
        json!({
            "operation": OFFER_CREATE_TRANSACTION_KIND,
            "owner": owner,
            "taker_gets_asset_id": "PFT",
            "taker_gets_amount": 25,
            "taker_pays_asset_id": "01".repeat(48),
            "taker_pays_amount": 10,
            "expiration_height": expiration_height
        })
    }

    /// The `offer_fee_quote` request in which `wallet` asks for `operation`.
    fn offer_quote_request(
        wallet: &WalletIdentity,
        operation: &serde_json::Value,
        sequence: Option<u64>,
    ) -> RpcRequest {
        offer_fee_quote_request(
            "offer-fee-quote-no-expiry",
            &wallet.address,
            serde_json::to_string(operation).expect("requested operation JSON"),
            sequence,
        )
    }

    /// The `offer_fee_quote` response for `operation`, an `offer_create` quoted
    /// for `wallet` that sells 25 PFT for 10 of an issued asset.
    fn offer_fee_quote_response(wallet: &WalletIdentity, operation: serde_json::Value) -> RpcResponse {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        // The node's `transaction_kind` is the kind of the operation it echoes.
        let transaction_kind = operation["operation"].clone();
        success_response(
            "offer-fee-quote-no-expiry",
            &json!({
                "schema": OFFER_FEE_QUOTE_SCHEMA,
                "transaction_kind": transaction_kind,
                "chain_id": "postfiat-wallet-sdk",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "source": wallet.address.as_str(),
                "sequence": 11,
                "sequence_source": "explicit",
                "sender_balance": 100,
                "sender_sequence": 10,
                "mempool_pending_for_sender": 0,
                "base_offer_fee": 22,
                "match_fee": 0,
                "state_expansion_fee": 10,
                "estimated_cross_count": 0,
                "max_dex_crosses_per_transaction": 64,
                "will_create_residual_offer": true,
                "offer_object_reserve": 10,
                "minimum_fee": 32,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "offer_weight_bytes": 11000,
                "sender_balance_after_fee": 68,
                "sender_balance_after_fee_and_reserve": 58,
                "sender_meets_reserve_after_fee": true,
                "sender_meets_reserve_after_fee_and_reserve": true,
                "operation": operation
            }),
            vec![],
        )
        .expect("offer fee quote response")
    }

    /// Signs, for the request that asked for it, the node's quote for an
    /// `offer_create` with no expiry.
    fn sign_requested_no_expiry_offer() -> SignedOfferTransaction {
        let (backup, identity) = offer_test_wallet();
        let request = offer_quote_request(
            &identity,
            &requested_offer_create(&identity.address, 0),
            Some(11),
        );
        let quote = offer_fee_quote_response(
            &identity,
            node_offer_create_operation_without_expiry(&identity.address),
        );
        wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
            .expect("the wallet signs the quote for a requested offer_create with no expiry")
    }

    fn assert_signed_offer_create_has_no_expiry(signed: &SignedOfferTransaction) {
        assert_eq!(
            signed.unsigned.transaction_kind,
            OFFER_CREATE_TRANSACTION_KIND
        );
        assert_eq!(signed.unsigned.fee, 32);
        assert_eq!(signed.unsigned.sequence, 11);
        assert_eq!(signed.algorithm_id, ML_DSA_65_ALGORITHM);
        let OfferTransactionOperation::OfferCreate(create) = &signed.unsigned.operation else {
            panic!("expected an offer_create transaction");
        };
        assert_eq!(create.expiration_height, 0);
        signed.validate().expect("signed offer validates");
        let signing_bytes = signed.unsigned.signing_bytes();
        assert!(
            signing_bytes.ends_with(b"expiration_height=0\n"),
            "a zero expiration_height keeps its signing form"
        );
        let public_key = crypto_hex_to_bytes(&signed.public_key_hex).expect("public key bytes");
        let signature = crypto_hex_to_bytes(&signed.signature_hex).expect("signature bytes");
        assert!(ml_dsa_65_verify(&public_key, &signing_bytes, &signature));
    }

    #[test]
    fn wallet_signs_a_requested_no_expiry_offer_from_a_node_quote() {
        let signed = sign_requested_no_expiry_offer();
        assert_signed_offer_create_has_no_expiry(&signed);
    }

    #[test]
    fn wallet_signs_a_requested_no_expiry_offer_when_the_quote_says_zero() {
        let (backup, identity) = offer_test_wallet();
        let request = offer_quote_request(
            &identity,
            &requested_offer_create(&identity.address, 0),
            Some(11),
        );
        let mut operation = node_offer_create_operation_without_expiry(&identity.address);
        operation["expiration_height"] = json!(0);
        let quote = offer_fee_quote_response(&identity, operation);
        let signed = wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
            .expect("the wallet signs a quote whose expiration_height is 0");
        assert_signed_offer_create_has_no_expiry(&signed);
    }

    #[test]
    fn wallet_signs_no_offer_quote_without_a_request() {
        // The second review of this signer: without the request, a node chose
        // the terms of any offer that had an expiry, and the target of any
        // cancellation. So the quote-only call signs nothing, whatever the
        // quote is.
        let (backup, identity) = offer_test_wallet();
        let absent = node_offer_create_operation_without_expiry(&identity.address);
        let mut explicit_zero = absent.clone();
        explicit_zero["expiration_height"] = json!(0);
        // The second review's example: asked to sell 25 for 10 through height
        // 500, the node quotes 25 for 1 through height 501.
        let mut reviewers_quote =
            node_offer_create_operation_with_expiry(&identity.address, 501);
        reviewers_quote["taker_pays_amount"] = json!(1);
        let cancel = json!({
            "operation": OFFER_CANCEL_TRANSACTION_KIND,
            "offer_id": "cd".repeat(48),
            "owner": identity.address
        });
        let quotes = [
            ("create, no expiry", absent),
            ("create, explicit 0", explicit_zero),
            ("create, expiry 500", requested_offer_create(&identity.address, 500)),
            ("create, the second review's quote", reviewers_quote),
            ("cancel", cancel),
        ];
        for (shape, operation) in quotes {
            let quote = offer_fee_quote_response(&identity, operation);
            // The quote is one the SDK accepts, and that a node can write.
            validate_response_kind(&quote, RpcResponseKind::OfferFeeQuote)
                .unwrap_or_else(|error| panic!("{shape} is a valid quote: {error}"));
            let error = wallet_sign_offer_transaction_from_quote(&backup, &quote)
                .expect_err("without the request nothing is signed");
            assert_eq!(
                error.message(),
                "offer quote signing needs the request that produced it: the wallet signs an \
                 offer only for the offer_fee_quote request the caller sent (pass it to \
                 wallet_sign_offer_transaction_for_request)",
                "{shape}"
            );
        }
    }

    /// An `offer_cancel` of `offer_id` by `owner`.
    fn offer_cancel(owner: &str, offer_id: &str) -> serde_json::Value {
        json!({
            "operation": OFFER_CANCEL_TRANSACTION_KIND,
            "offer_id": offer_id,
            "owner": owner
        })
    }

    #[test]
    fn wallet_signs_a_cancellation_only_for_the_requested_offer() {
        let (backup, identity) = offer_test_wallet();
        let requested = offer_cancel(&identity.address, &"ab".repeat(48));
        let request = offer_quote_request(&identity, &requested, Some(11));

        // The quote is for the requested cancellation.
        let quote = offer_fee_quote_response(&identity, requested.clone());
        let signed = wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
            .expect("the wallet signs the requested offer_cancel");
        assert_eq!(
            signed.unsigned.operation,
            OfferTransactionOperation::OfferCancel(postfiat_types::OfferCancelOperation {
                offer_id: "ab".repeat(48),
                owner: identity.address.clone(),
            })
        );
        assert_eq!(signed.unsigned.fee, 32);
        assert_eq!(signed.unsigned.sequence, 11);
        signed.validate().expect("signed cancellation validates");

        // The node names another offer.
        for (case, other) in [
            ("another offer", offer_cancel(&identity.address, &"cd".repeat(48))),
            // A create where the caller asked for a cancellation.
            (
                "an offer_create",
                node_offer_create_operation_with_expiry(&identity.address, 500),
            ),
        ] {
            let error = wallet_sign_offer_transaction_for_request(
                &backup,
                &request,
                &offer_fee_quote_response(&identity, other),
            )
            .expect_err(case);
            assert!(error.message().starts_with("offer quote operation."), "{case}: {}", error.message());
        }
    }

    /// Proxy parent pins: the required height, the required state root,
    /// the required parent hash, and the readiness timeout in ms.
    type ProxyPins<'a> = (Option<u64>, Option<&'a str>, Option<&'a str>, Option<u64>);

    /// `request` with the proxy parent pins a wallet proxy adds: the node
    /// then answers once it is at `height`, on the parent block named by
    /// `state_root` and `parent_hash` when they are given.
    fn with_proxy_parent_pins(
        mut request: RpcRequest,
        height: Option<u64>,
        state_root: Option<&str>,
        parent_hash: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> RpcRequest {
        let params = request.params.as_object_mut().expect("request params");
        if let Some(height) = height {
            params.insert("proxy_required_current_height".to_string(), json!(height));
        }
        if let Some(state_root) = state_root {
            params.insert("proxy_required_state_root".to_string(), json!(state_root));
        }
        if let Some(parent_hash) = parent_hash {
            params.insert("proxy_required_parent_hash".to_string(), json!(parent_hash));
        }
        if let Some(timeout_ms) = timeout_ms {
            params.insert("proxy_readiness_timeout_ms".to_string(), json!(timeout_ms));
        }
        request
    }

    #[test]
    fn wallet_signs_an_offer_quote_for_a_request_with_proxy_parent_pins() {
        // The node's `rpc serve` accepts parent pins on a fee quote
        // (`crates/node/src/rpc_cli.rs`), so a caller that sent a pinned
        // request must be able to give the signer that request as it is.
        let (backup, identity) = offer_test_wallet();
        let requested = requested_offer_create(&identity.address, 500);
        let plain = offer_quote_request(&identity, &requested, Some(11));
        let matching = offer_fee_quote_response(
            &identity,
            node_offer_create_operation_with_expiry(&identity.address, 500),
        );
        let state_root = "22".repeat(48);
        let parent_hash = "11".repeat(48);
        // (height, state root, parent hash, readiness timeout in ms)
        let pins: [ProxyPins; 6] = [
            (Some(20), None, None, None),
            (Some(20), Some(&state_root), None, None),
            (Some(20), None, Some(&parent_hash), None),
            (Some(20), Some(&state_root), Some(&parent_hash), Some(5_000)),
            (Some(0), None, None, None),
            (None, None, None, None),
        ];
        for pins in pins {
            let request = with_proxy_parent_pins(plain.clone(), pins.0, pins.1, pins.2, pins.3);
            // The same pin-less fields are compared.
            let signed = wallet_sign_offer_transaction_for_request(&backup, &request, &matching)
                .unwrap_or_else(|error| panic!("{pins:?}: {error}"));
            signed.validate().expect("signed offer validates");
        }
        // Pins in the request that the node reads as "no requirement".
        let null_pins = json!({
            "proxy_required_state_root": null,
            "proxy_required_parent_hash": null,
        });
        let mut request = plain.clone();
        request.params
            .as_object_mut()
            .expect("request params")
            .extend(null_pins.as_object().expect("object").clone());
        wallet_sign_offer_transaction_for_request(&backup, &request, &matching)
            .expect("null pins are no requirement");

        // The pins do not loosen the comparison.
        let mut reviewers_quote =
            node_offer_create_operation_with_expiry(&identity.address, 501);
        reviewers_quote["taker_pays_amount"] = json!(1);
        let request = with_proxy_parent_pins(plain, Some(20), None, None, None);
        let error = wallet_sign_offer_transaction_for_request(
            &backup,
            &request,
            &offer_fee_quote_response(&identity, reviewers_quote),
        )
        .expect_err("a pinned request is still compared with the quote");
        assert!(
            error.message().contains("operation.expiration_height"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn wallet_refuses_to_sign_a_quote_that_dropped_the_requested_expiry() {
        let (backup, identity) = offer_test_wallet();
        let request = offer_quote_request(
            &identity,
            &requested_offer_create(&identity.address, 500),
            Some(11),
        );
        // The node answers with the same offer as one with no expiry.
        let quote = offer_fee_quote_response(
            &identity,
            node_offer_create_operation_without_expiry(&identity.address),
        );
        let error = wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
            .expect_err("a dropped expiry is not signed");
        assert_eq!(
            error.message(),
            "offer quote operation.expiration_height is not the requested one: the quote has no \
             expiration_height (which the chain reads as 0) and the request asks for 500"
        );
        assert_eq!(
            validate_offer_quote_for_request(&request, &quote)
                .expect_err("the same refusal without a wallet")
                .message(),
            error.message()
        );

        // A matching expiry is signed, and the signature commits to it.
        let quote = offer_fee_quote_response(
            &identity,
            node_offer_create_operation_with_expiry(&identity.address, 500),
        );
        let signed = wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
            .expect("the quote is for the requested offer");
        let OfferTransactionOperation::OfferCreate(create) = &signed.unsigned.operation else {
            panic!("expected an offer_create transaction");
        };
        assert_eq!(create.expiration_height, 500);
        assert!(
            signed
                .unsigned
                .signing_bytes()
                .ends_with(b"expiration_height=500\n")
        );
    }

    #[test]
    fn wallet_refuses_to_sign_a_quote_whose_operation_or_envelope_is_not_the_request() {
        let (backup, identity) = offer_test_wallet();
        let requested = requested_offer_create(&identity.address, 500);
        let request = offer_quote_request(&identity, &requested, Some(11));
        let matching = node_offer_create_operation_with_expiry(&identity.address, 500);

        // Every field of the operation, each changed in the quote.
        let changed: Vec<(&str, serde_json::Value)> = vec![
            ("owner", json!("pf0000000000000000000000000000000000000001")),
            ("taker_gets_asset_id", json!("XPT")),
            ("taker_gets_amount", json!(2500)),
            ("taker_pays_asset_id", json!("02".repeat(48))),
            ("taker_pays_amount", json!(1)),
            ("expiration_height", json!(501)),
            ("extra", json!(1)),
        ];
        for (field, value) in &changed {
            let mut quoted = matching.clone();
            quoted[*field] = value.clone();
            let error = wallet_sign_offer_transaction_for_request(
                &backup,
                &request,
                &offer_fee_quote_response(&identity, quoted),
            )
            .expect_err(format!("{field} changed in the quote").as_str());
            assert!(
                error.message().contains(&format!("operation.{field}")),
                "{field}: {}",
                error.message()
            );
        }
        // A field the request has and the operation does not.
        let misspelled = json!({
            "operation": OFFER_CREATE_TRANSACTION_KIND,
            "owner": identity.address,
            "taker_gets_asset_id": "PFT",
            "taker_gets_amount": 25,
            "taker_pays_asset_id": "01".repeat(48),
            "taker_pays_amount": 10,
            "expiration_heigth": 500
        });
        let error = wallet_sign_offer_transaction_for_request(
            &backup,
            &offer_quote_request(&identity, &misspelled, Some(11)),
            &offer_fee_quote_response(
                &identity,
                node_offer_create_operation_without_expiry(&identity.address),
            ),
        )
        .expect_err("a misspelled field is not signed as if it had never been asked for");
        assert!(
            error.message().contains("operation.expiration_heigth"),
            "{}",
            error.message()
        );

        // Another kind of operation, valid on its own.
        let cancel = json!({
            "operation": OFFER_CANCEL_TRANSACTION_KIND,
            "offer_id": "ab".repeat(48),
            "owner": identity.address
        });
        let error = wallet_sign_offer_transaction_for_request(
            &backup,
            &request,
            &offer_fee_quote_response(&identity, cancel),
        )
        .expect_err("another operation is not signed");
        assert!(
            error
                .message()
                .contains("the request asks for \"offer_create\" and the quote has \"offer_cancel\""),
            "{}",
            error.message()
        );

        // The envelope: another response, source or sequence.
        let quote = offer_fee_quote_response(&identity, matching);
        let other_request = offer_fee_quote_request(
            "offer-fee-quote-for-someone-else",
            &identity.address,
            serde_json::to_string(&requested).expect("requested operation JSON"),
            Some(11),
        );
        let error = wallet_sign_offer_transaction_for_request(&backup, &other_request, &quote)
            .expect_err("a response for another request is not signed");
        assert!(error.message().contains("id"), "{}", error.message());

        let other_source = offer_fee_quote_request(
            "offer-fee-quote-no-expiry",
            "pf0000000000000000000000000000000000000001",
            serde_json::to_string(&requested).expect("requested operation JSON"),
            Some(11),
        );
        let error = wallet_sign_offer_transaction_for_request(&backup, &other_source, &quote)
            .expect_err("a quote for another source is not signed");
        assert!(error.message().contains("source"), "{}", error.message());

        let other_sequence = offer_quote_request(&identity, &requested, Some(12));
        let error = wallet_sign_offer_transaction_for_request(&backup, &other_sequence, &quote)
            .expect_err("a quote for another sequence is not signed");
        assert!(error.message().contains("sequence"), "{}", error.message());
    }

    /// The third review of this signer. `operation(address)` is what the caller
    /// asked for, with a field that no offer operation of this SDK has. The
    /// quote carries it too: a node on a later protocol echoes the request. The
    /// two agree, so the comparison lets the quote through, and the typed
    /// operation the wallet signs left the field out without a word.
    fn assert_wallet_signs_no_operation_with_a_dropped_field(
        operation: impl Fn(&str) -> serde_json::Value,
        extra: serde_json::Value,
        what_is_asked_for: &str,
    ) {
        let (backup, identity) = offer_test_wallet();
        let requested = with_field(operation(&identity.address), "extra", extra);
        let request = offer_quote_request(&identity, &requested, Some(11));
        let quote = offer_fee_quote_response(&identity, requested.clone());
        validate_response_kind(&quote, RpcResponseKind::OfferFeeQuote)
            .expect("the quote passes the SDK's quote validator");
        assert_eq!(
            offer_operation_difference(
                &requested,
                &quote.result.as_ref().expect("result")["operation"]
            ),
            None,
            "the quote is the requested operation, field for field"
        );
        // The typed operation the wallet signs does not hold the field.
        let typed: OfferTransactionOperation =
            serde_json::from_value(requested.clone()).expect("the typed operation parses");
        assert_eq!(
            serde_json::to_value(&typed)
                .expect("the typed operation serializes")
                .get("extra"),
            None,
            "the typed operation dropped `extra`"
        );

        let error = wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
            .expect_err("a field the signed operation would drop is refused");
        assert_eq!(
            error.message(),
            format!(
                "offer quote operation.extra is not the requested one: the operation the wallet \
                 would sign has no extra and the request asks for {what_is_asked_for}"
            )
        );
    }

    #[test]
    fn wallet_signs_no_offer_create_with_a_field_the_signed_operation_would_drop() {
        assert_wallet_signs_no_operation_with_a_dropped_field(
            |owner| requested_offer_create(owner, 500),
            json!({ "a": [1, 2] }),
            "{\"a\":[1,2]}",
        );
    }

    #[test]
    fn wallet_signs_no_cancellation_with_a_field_the_signed_operation_would_drop() {
        assert_wallet_signs_no_operation_with_a_dropped_field(
            |owner| offer_cancel(owner, &"ab".repeat(48)),
            json!("only_if_still_open"),
            "\"only_if_still_open\"",
        );
    }

    #[test]
    fn wallet_still_signs_the_requested_expiry_through_the_field_preservation_check() {
        // The check compares the request with the typed operation as serde
        // writes it, which leaves a zero `expiration_height` out. That is the
        // one equivalence it keeps: a request that asks for 0, or that leaves
        // the key out, is signed for a quote that leaves it out.
        let (backup, identity) = offer_test_wallet();
        let absent = node_offer_create_operation_without_expiry(&identity.address);
        let quote = offer_fee_quote_response(&identity, absent);
        for (shape, requested) in [
            ("asks for 0", requested_offer_create(&identity.address, 0)),
            (
                "leaves the key out",
                without_field(requested_offer_create(&identity.address, 0), "expiration_height"),
            ),
        ] {
            let request = offer_quote_request(&identity, &requested, Some(11));
            let signed = wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
                .unwrap_or_else(|error| panic!("a request that {shape}: {error}"));
            let OfferTransactionOperation::OfferCreate(create) = &signed.unsigned.operation else {
                panic!("expected an offer_create transaction");
            };
            assert_eq!(create.expiration_height, 0, "{shape}");
        }
    }

    /// `operation` with `field` set to `value`.
    fn with_field(mut operation: serde_json::Value, field: &str, value: serde_json::Value) -> serde_json::Value {
        operation[field] = value;
        operation
    }

    /// `operation` without `field`.
    fn without_field(mut operation: serde_json::Value, field: &str) -> serde_json::Value {
        operation
            .as_object_mut()
            .expect("operation object")
            .remove(field);
        operation
    }

    /// The offer-operation vectors, which the Python wallet runs too
    /// (`python/tests/test_signing_quote_checks.py`). Their `difference` is
    /// what the Python wallet's `_operation_difference` returns for the pair.
    /// `POSTFIAT_OFFER_OPERATION_DIFFERENCE_VECTORS` points the test at
    /// another file of the same shape.
    fn offer_operation_difference_vectors() -> serde_json::Value {
        const VECTORS: &str =
            include_str!("../../../docs/fixtures/wallets/offer-operation-difference-vectors-v1.json");
        let text = match std::env::var("POSTFIAT_OFFER_OPERATION_DIFFERENCE_VECTORS") {
            Ok(path) => std::fs::read_to_string(path).expect("read the vectors file"),
            Err(_) => VECTORS.to_string(),
        };
        serde_json::from_str(&text).expect("vectors JSON")
    }

    #[test]
    fn offer_operation_difference_is_what_the_python_wallet_reports() {
        let vectors = offer_operation_difference_vectors();
        assert_eq!(
            vectors["schema"],
            "postfiat.offer_operation_difference_vectors.v1"
        );
        let cases = vectors["cases"].as_array().expect("cases");
        assert!(cases.len() >= 60, "{} cases", cases.len());
        for case in cases {
            assert_eq!(
                offer_operation_difference(&case["requested"], &case["quoted"])
                    .map(|difference| difference.path().to_string()),
                case["difference"].as_str().map(str::to_string),
                "{}: requested {} quoted {}",
                case["name"],
                case["requested"],
                case["quoted"]
            );
        }
    }

    #[test]
    fn offer_operation_difference_of_what_the_signer_cannot_pass_it() {
        // A request's `operation_json` has to be a JSON object, and a quote's
        // tag has to be a string (the quote validator requires both). The rule
        // still holds for the rest: it is not the requested operation.
        let create = requested_offer_create("pf-owner", 500);
        for requested in [json!("x"), json!(null), json!(["offer_create"])] {
            assert_eq!(
                offer_operation_difference(&requested, &create)
                    .map(|difference| difference.path().to_string()),
                Some("operation.operation".to_string())
            );
        }
        // Two tags that Python's `==` takes for one. The Python wallet reports
        // another field here; both refuse.
        for (requested_tag, quoted_tag) in [
            (json!(1), json!(true)),
            (json!(0), json!(0.0)),
            (json!(1), json!(1.0)),
        ] {
            assert_eq!(
                offer_operation_difference(
                    &with_field(create.clone(), "operation", requested_tag),
                    &with_field(create.clone(), "operation", quoted_tag),
                )
                .map(|difference| difference.path().to_string()),
                Some("operation.operation".to_string())
            );
        }
    }

    #[test]
    fn offer_operation_difference_says_what_the_two_sides_ask_for() {
        let create = requested_offer_create("pf-owner", 500);
        let message = |requested: &serde_json::Value, quoted: &serde_json::Value| {
            offer_operation_difference(requested, quoted)
                .map(|difference| difference.to_string())
        };
        assert_eq!(
            message(&create, &without_field(create.clone(), "expiration_height")),
            Some(
                "offer quote operation.expiration_height is not the requested one: the quote has \
                 no expiration_height (which the chain reads as 0) and the request asks for 500"
                    .to_string()
            )
        );
        // A request that leaves the key out asked for no expiry, so a quote
        // that says 0 is the same offer.
        let no_expiry = without_field(requested_offer_create("pf-owner", 0), "expiration_height");
        assert_eq!(message(&no_expiry, &requested_offer_create("pf-owner", 0)), None);
        assert_eq!(
            message(&no_expiry, &create),
            Some(
                "offer quote operation.expiration_height is not the requested one: the request \
                 has no expiration_height and the quote has 500"
                    .to_string()
            )
        );
        assert_eq!(
            message(&create, &with_field(create.clone(), "expiration_height", json!(501))),
            Some(
                "offer quote operation.expiration_height is not the requested one: the request \
                 asks for 500 and the quote has 501"
                    .to_string()
            )
        );
        assert_eq!(
            message(&create, &with_field(create.clone(), "owner", json!("pf-other"))),
            Some(
                "offer quote operation.owner is not the requested one: the request asks for \
                 \"pf-owner\" and the quote has \"pf-other\""
                    .to_string()
            )
        );
        assert_eq!(
            message(&create, &with_field(create.clone(), "extra", json!(1))),
            Some(
                "offer quote operation.extra is not the requested one: the request has no extra \
                 and the quote has 1"
                    .to_string()
            )
        );
    }

    #[test]
    fn offer_operation_absent_fields_are_the_ones_the_rust_types_default() {
        use crate::wallet_sdk::AbsentField;

        // One complete operation per kind the type has. The literals list
        // every field, so a new one fails to compile here until it is tried.
        let complete = [
            (
                OFFER_CREATE_TRANSACTION_KIND,
                json!(postfiat_types::OfferCreateOperation {
                    owner: "pf-owner".to_string(),
                    taker_gets_asset_id: "PFT".to_string(),
                    taker_gets_amount: 25,
                    taker_pays_asset_id: "01".repeat(48),
                    taker_pays_amount: 10,
                    expiration_height: 1,
                }),
            ),
            (
                OFFER_CANCEL_TRANSACTION_KIND,
                json!(postfiat_types::OfferCancelOperation {
                    offer_id: "ab".repeat(48),
                    owner: "pf-owner".to_string(),
                }),
            ),
            (
                postfiat_types::OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND,
                json!(postfiat_types::OfferPruneIneligibleOperation {
                    pruner: "pf-owner".to_string(),
                    offer_ids: vec!["ab".repeat(48)],
                }),
            ),
        ];
        for (variant, complete) in complete {
            let complete = complete.as_object().expect("operation object");
            for (field, value) in complete {
                // The comparison does not model a nested struct.
                assert!(!value.is_object(), "{variant}.{field}");
                let mut without_field = complete.clone();
                without_field.remove(field);
                without_field.insert("operation".to_string(), json!(variant));
                let type_fills_it_in =
                    serde_json::from_value::<OfferTransactionOperation>(json!(without_field))
                        .is_ok();
                let comparison_fills_it_in =
                    AbsentField::of(Some(variant), field) == AbsentField::IntegerZero;
                assert_eq!(
                    type_fills_it_in, comparison_fills_it_in,
                    "{variant}.{field}: AbsentField::of is out of date"
                );
            }
        }
    }

    #[test]
    fn offer_quote_with_a_malformed_expiration_height_is_refused() {
        let (backup, identity) = offer_test_wallet();
        // A request the quote would be for, if the quote were well formed.
        let request = offer_quote_request(
            &identity,
            &requested_offer_create(&identity.address, 500),
            Some(11),
        );
        for malformed in [json!("50"), json!(-1), json!(1.5), json!(null), json!(true)] {
            let mut operation = node_offer_create_operation_without_expiry(&identity.address);
            operation["expiration_height"] = malformed.clone();
            let quote = offer_fee_quote_response(&identity, operation);
            let error = wallet_sign_offer_transaction_for_request(&backup, &request, &quote)
                .expect_err("a present expiration_height must be an unsigned integer");
            assert_eq!(
                error.message(),
                "offer fee quote invalid: rpc response result field `expiration_height` invalid: expected unsigned integer value",
                "expiration_height {malformed}"
            );
        }
    }

    #[test]
    fn sdk_reads_back_a_pending_offer_transaction_without_expiration_height() {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        // Sign from explicit fields, so this does not depend on the quote path.
        let (backup, identity) = offer_test_wallet();
        let signed = wallet_sign_offer_transaction_from_fields(
            &backup,
            WalletSignOfferTransactionFields {
                chain_id: backup.chain_id.clone(),
                genesis_hash: hex96.to_string(),
                protocol_version: 1,
                source: identity.address.clone(),
                fee: 32,
                sequence: 11,
                operation: OfferTransactionOperation::OfferCreate(
                    postfiat_types::OfferCreateOperation {
                        owner: identity.address.clone(),
                        taker_gets_asset_id: "PFT".to_string(),
                        taker_gets_amount: 25,
                        taker_pays_asset_id: "01".repeat(48),
                        taker_pays_amount: 10,
                        expiration_height: 0,
                    },
                ),
            },
        )
        .expect("the wallet signs an offer_create with no expiry from fields");
        // A `SignedOfferTransaction` is serialized without the key, the same
        // way the quote's operation is, so the SDK must read one back without it.
        let transaction = serde_json::to_value(&signed).expect("signed offer serializes");
        assert_eq!(transaction["unsigned"].get("expiration_height"), None);

        let submit = success_response(
            "offer-submit-no-expiry",
            &json!({ "tx_id": hex96, "transaction": transaction }),
            vec![],
        )
        .expect("offer submit response");
        validate_response_kind(
            &submit,
            RpcResponseKind::MempoolSubmitSignedOfferTransaction,
        )
        .expect("a submitted offer_create with no expiry validates");

        let entry = json!({ "tx_id": hex96, "transaction": transaction });
        let mempool = success_response(
            "mempool-status-no-expiry",
            &json!({ "pending": [], "pending_offer_transactions": [entry] }),
            vec![],
        )
        .expect("mempool status response");
        validate_response_kind(&mempool, RpcResponseKind::MempoolStatus)
            .expect("a pending offer_create with no expiry validates");

        let batch = success_response(
            "mempool-batch-no-expiry",
            &json!({
                "batch_id": hex96,
                "transactions": [],
                "offer_transactions": [transaction]
            }),
            vec![],
        )
        .expect("mempool batch response");
        validate_response_kind(&batch, RpcResponseKind::MempoolBatch)
            .expect("a batched offer_create with no expiry validates");
    }

    #[test]
    fn block_response_validation_rejects_exhausted_height_without_panicking() {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let exhausted_height_response = success_response(
            "blocks-exhausted-height",
            &json!([
                {
                    "header": {
                        "height": u64::MAX,
                        "parent_hash": hex96,
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 0,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": []
                },
                {
                    "header": {
                        "height": u64::MAX,
                        "parent_hash": hex96,
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 0,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": []
                }
            ]),
            vec![],
        )
        .expect("blocks response");

        assert!(matches!(
            validate_response_kind(&exhausted_height_response, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "header.height"
        ));
    }

    #[test]
    fn account_response_accepts_only_supported_nonzero_flags() {
        let account = |flags: Option<u64>| {
            let mut result = json!({"address": "pf1-test", "balance": 10, "sequence": 1});
            if let Some(flags) = flags {
                result["flags"] = json!(flags);
            }
            success_response("account-1", &result, vec![]).expect("account response")
        };
        validate_response_kind(&account(None), RpcResponseKind::Account)
            .expect("account without flags");
        validate_response_kind(&account(Some(1)), RpcResponseKind::Account)
            .expect("require-memo flag");
        for flags in [0, 2, 1 << 31] {
            assert!(matches!(
                validate_response_kind(&account(Some(flags)), RpcResponseKind::Account),
                Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "flags"
            ));
        }
    }

    #[test]
    fn read_response_validation_rejects_bad_shapes_and_private_key_leaks() {
        let hex96 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let other_hex96 = "111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111";
        assert_eq!(other_hex96.len(), 96);
        let archive_context = BatchArchiveValidationContext {
            chain_id: "postfiat-local".to_string(),
            genesis_hash: hex96.to_string(),
            protocol_version: 1,
        };

        let dirty_account_address = success_response(
            "account-1",
            &json!({
                "address": " pf1-test",
                "balance": 10,
                "sequence": 1
            }),
            vec![],
        )
        .expect("account response");
        assert!(matches!(
            validate_response_kind(&dirty_account_address, RpcResponseKind::Account),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "address"
        ));

        let bad_receipt = success_response(
            "receipts-1",
            &json!([
                {
                    "tx_id": hex96,
                    "accepted": "true",
                    "code": "accepted",
                    "message": "transfer applied"
                }
            ]),
            vec![],
        )
        .expect("receipts response");
        assert!(matches!(
            validate_response_kind(&bad_receipt, RpcResponseKind::Receipts),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "accepted"
        ));

        let bad_receipt_code = success_response(
            "receipts-1",
            &json!([
                {
                    "tx_id": hex96,
                    "accepted": true,
                    "code": "duplicate_transaction",
                    "message": "transfer applied"
                }
            ]),
            vec![],
        )
        .expect("receipts response");
        assert!(matches!(
            validate_response_kind(&bad_receipt_code, RpcResponseKind::Receipts),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "code"
        ));

        let dirty_receipt_message = success_response(
            "receipts-1",
            &json!([
                {
                    "tx_id": hex96,
                    "accepted": true,
                    "code": "accepted",
                    "message": "transfer applied "
                }
            ]),
            vec![],
        )
        .expect("receipts response");
        assert!(matches!(
            validate_response_kind(&dirty_receipt_message, RpcResponseKind::Receipts),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "message"
        ));

        let mismatched_tx_receipt = success_response(
            "tx-1",
            &json!({
                "schema": "postfiat-tx-finality-v1",
                "proof_id": hex96,
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "tx_id": hex96,
                "confirmed": true,
                "receipt": {
                    "tx_id": other_hex96,
                    "accepted": true,
                    "code": "accepted",
                    "message": "transfer applied"
                },
                "receipt_index": 0,
                "receipt_count": 1,
                "block": {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [hex96]
                },
                "block_log_verified": true,
                "block_count": 1,
                "tip_hash": hex96,
                "tip_state_root": hex96
            }),
            vec![],
        )
        .expect("tx response");
        assert!(matches!(
            validate_response_kind(&mismatched_tx_receipt, RpcResponseKind::Tx),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "receipt.tx_id"
        ));

        let bad_tx_receipt_index = success_response(
            "tx-1",
            &json!({
                "schema": "postfiat-tx-finality-v1",
                "proof_id": hex96,
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "tx_id": hex96,
                "confirmed": true,
                "receipt": {
                    "tx_id": hex96,
                    "accepted": true,
                    "code": "accepted",
                    "message": "transfer applied"
                },
                "receipt_index": 1,
                "receipt_count": 1,
                "block": {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [hex96]
                },
                "block_log_verified": true,
                "block_count": 1,
                "tip_hash": hex96,
                "tip_state_root": hex96
            }),
            vec![],
        )
        .expect("tx response");
        assert!(matches!(
            validate_response_kind(&bad_tx_receipt_index, RpcResponseKind::Tx),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "receipt_index"
        ));

        let bad_block = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": "not-a-hash",
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&bad_block, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "header.block_hash"
        ));

        let bad_block_receipt_count = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 2,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&bad_block_receipt_count, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "header.receipt_count"
        ));

        let dirty_block_receipt_id = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [format!("{hex96}\n")]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&dirty_block_receipt_id, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "receipt_ids"
        ));

        let mut missing_registry_root_certificate = valid_block_certificate(hex96);
        missing_registry_root_certificate
            .as_object_mut()
            .expect("certificate object")
            .remove("registry_root");
        let missing_registry_root_block = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": missing_registry_root_certificate
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&missing_registry_root_block, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "registry_root"
        ));

        let mut mismatched_vote_root_certificate = valid_block_certificate(hex96);
        mismatched_vote_root_certificate["votes"][0]["registry_root"] = json!(other_hex96);
        let mismatched_vote_root_block = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": mismatched_vote_root_certificate
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&mismatched_vote_root_block, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "registry_root"
        ));

        let mut noncompact_certificate = valid_block_certificate(hex96);
        noncompact_certificate["votes"][0]["public_key_hex"] = json!(hex96);
        let noncompact_certificate_block = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": noncompact_certificate
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&noncompact_certificate_block, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "public_key_hex"
        ));

        let bad_block_certificate_signature = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": {
                            "validators": ["validator-0"],
                            "quorum": 1,
                            "registry_root": hex96,
                            "votes": [
                                {
                                    "vote_id": hex96,
                                    "validator": "validator-0",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": "not-hex"
                                }
                            ]
                        }
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&bad_block_certificate_signature, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "signature_hex"
        ));

        let bad_block_certificate_duplicate_validator = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": {
                            "validators": ["validator-0", "validator-0"],
                            "quorum": 2,
                            "registry_root": hex96,
                            "votes": [
                                {
                                    "vote_id": hex96,
                                    "validator": "validator-0",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": hex96
                                },
                                {
                                    "vote_id": other_hex96,
                                    "validator": "validator-0",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": other_hex96
                                }
                            ]
                        }
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(
                &bad_block_certificate_duplicate_validator,
                RpcResponseKind::Blocks
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "validators"
        ));

        let dirty_block_certificate_validator = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": {
                            "validators": ["validator-0 "],
                            "quorum": 1,
                            "registry_root": hex96,
                            "votes": [
                                {
                                    "vote_id": hex96,
                                    "validator": "validator-0 ",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": hex96
                                }
                            ]
                        }
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(
                &dirty_block_certificate_validator,
                RpcResponseKind::Blocks
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "validators"
        ));

        let bad_block_certificate_duplicate_vote_id = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": {
                            "validators": ["validator-0", "validator-1"],
                            "quorum": 2,
                            "registry_root": hex96,
                            "votes": [
                                {
                                    "vote_id": hex96,
                                    "validator": "validator-0",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": hex96
                                },
                                {
                                    "vote_id": hex96,
                                    "validator": "validator-1",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": other_hex96
                                }
                            ]
                        }
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(
                &bad_block_certificate_duplicate_vote_id,
                RpcResponseKind::Blocks
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "vote_id"
        ));

        let bad_block_certificate_duplicate_vote_validator = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": {
                            "validators": ["validator-0", "validator-1"],
                            "quorum": 2,
                            "registry_root": hex96,
                            "votes": [
                                {
                                    "vote_id": hex96,
                                    "validator": "validator-0",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": hex96
                                },
                                {
                                    "vote_id": other_hex96,
                                    "validator": "validator-0",
                                    "accept": true,
                                    "algorithm_id": ML_DSA_65_ALGORITHM,
                                    "registry_root": hex96,
                                    "signature_hex": other_hex96
                                }
                            ]
                        }
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(
                &bad_block_certificate_duplicate_vote_validator,
                RpcResponseKind::Blocks
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "validator"
        ));

        let bad_block_parent_hash = success_response(
            "blocks-1",
            &json!([
                {
                    "header": {
                        "height": 1,
                        "parent_hash": "genesis",
                        "batch_kind": "transparent",
                        "batch_id": hex96,
                        "block_hash": hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [hex96]
                },
                {
                    "header": {
                        "height": 2,
                        "parent_hash": other_hex96,
                        "batch_kind": "transparent",
                        "batch_id": other_hex96,
                        "block_hash": other_hex96,
                        "state_root": hex96,
                        "receipt_count": 1,
                        "certificate_id": other_hex96,
                        "certificate": valid_block_certificate(hex96)
                    },
                    "receipt_ids": [hex96]
                }
            ]),
            vec![],
        )
        .expect("blocks response");
        assert!(matches!(
            validate_response_kind(&bad_block_parent_hash, RpcResponseKind::Blocks),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "header.parent_hash"
        ));

        let bad_archive = success_response(
            "archive-1",
            &json!([
                {
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "payload_hash": hex96,
                    "payload_json": "not-json"
                }
            ]),
            vec![],
        )
        .expect("archive response");
        assert!(matches!(
            validate_response_kind(&bad_archive, RpcResponseKind::BatchArchive),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "payload_json"
        ));

        let oversized_archive_payload = success_response(
            "archive-1",
            &json!([
                {
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "payload_hash": hex96,
                    "payload_json": "x".repeat(MAX_RPC_BATCH_ARCHIVE_PAYLOAD_BYTES + 1)
                }
            ]),
            vec![],
        )
        .expect("archive response");
        assert!(matches!(
            validate_response_kind(&oversized_archive_payload, RpcResponseKind::BatchArchive),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "payload_json"
        ));

        let mismatched_archive_batch_id = success_response(
            "archive-1",
            &json!([
                {
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "payload_hash": hex96,
                    "payload_json": valid_transparent_archive_payload(other_hex96)
                }
            ]),
            vec![],
        )
        .expect("archive response");
        assert!(matches!(
            validate_response_kind(&mismatched_archive_batch_id, RpcResponseKind::BatchArchive),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "payload_json.batch_id"
        ));

        let bad_archive_payload_hash = success_response(
            "archive-1",
            &json!([
                {
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "payload_hash": other_hex96,
                    "payload_json": valid_transparent_archive_payload(hex96)
                }
            ]),
            vec![],
        )
        .expect("archive response");
        assert!(matches!(
            validate_response_kind_with_context(
                &bad_archive_payload_hash,
                RpcResponseKind::BatchArchive,
                Some(&archive_context)
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "payload_hash"
        ));

        let malformed_archive_payload = success_response(
            "archive-1",
            &json!([
                {
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "payload_hash": hex96,
                    "payload_json": format!("{{\"batch_id\":\"{hex96}\",\"transactions\":[{{}}]}}")
                }
            ]),
            vec![],
        )
        .expect("archive response");
        assert!(matches!(
            validate_response_kind(&malformed_archive_payload, RpcResponseKind::BatchArchive),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "unsigned"
        ));

        let leaked_archive_private_key = success_response(
            "archive-1",
            &json!([
                {
                    "batch_kind": "transparent",
                    "batch_id": hex96,
                    "payload_hash": hex96,
                    "payload_json": format!("{{\"batch_id\":\"{hex96}\",\"transactions\":[{{\"private_key_hex\":\"leaked\"}}]}}")
                }
            ]),
            vec![],
        )
        .expect("archive response");
        assert!(matches!(
            validate_response_kind(&leaked_archive_private_key, RpcResponseKind::BatchArchive),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "payload_json"
        ));

        let leaked_private_key = success_response(
            "account-1",
            &json!({
                "address": "pf1-test",
                "balance": 10,
                "sequence": 2,
                "private_key_hex": "leaked"
            }),
            vec![],
        )
        .expect("account response");
        assert!(matches!(
            validate_response_kind(&leaked_private_key, RpcResponseKind::Account),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "result"
        ));

        let leaked_orchard_note_seed = success_response(
            "account-1",
            &json!({
                "address": "pf1-test",
                "balance": 10,
                "sequence": 2,
                "rseed": "leaked"
            }),
            vec![],
        )
        .expect("account response");
        assert!(matches!(
            validate_response_kind(&leaked_orchard_note_seed, RpcResponseKind::Account),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "result"
        ));

        let bad_mempool_submit = success_response(
            "mempool-submit-1",
            &json!({
                "tx_id": "not-a-hash",
                "transfer": {
                    "unsigned": {
                        "chain_id": "postfiat-local",
                        "genesis_hash": hex96,
                        "protocol_version": 1,
                        "address_namespace": TRANSPARENT_ADDRESS_NAMESPACE,
                        "transaction_kind": TRANSPARENT_TRANSFER_KIND,
                        "signature_algorithm_id": ML_DSA_65_ALGORITHM,
                        "from": "pffaucet",
                        "to": "pfrecipient",
                        "amount": 42,
                        "fee": 1,
                        "sequence": 0
                    },
                    "algorithm_id": ML_DSA_65_ALGORITHM,
                    "public_key_hex": hex96,
                    "signature_hex": hex96
                }
            }),
            vec![],
        )
        .expect("mempool submit response");
        assert!(matches!(
            validate_response_kind(&bad_mempool_submit, RpcResponseKind::MempoolSubmitTransfer),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "tx_id"
        ));

        let bad_mempool_signature_hex = success_response(
            "mempool-submit-1",
            &json!({
                "tx_id": hex96,
                "transfer": {
                    "unsigned": {
                        "chain_id": "postfiat-local",
                        "genesis_hash": hex96,
                        "protocol_version": 1,
                        "address_namespace": TRANSPARENT_ADDRESS_NAMESPACE,
                        "transaction_kind": TRANSPARENT_TRANSFER_KIND,
                        "signature_algorithm_id": ML_DSA_65_ALGORITHM,
                        "from": "pffaucet",
                        "to": "pfrecipient",
                        "amount": 42,
                        "fee": 1,
                        "sequence": 0
                    },
                    "algorithm_id": ML_DSA_65_ALGORITHM,
                    "public_key_hex": hex96,
                    "signature_hex": "not-hex"
                }
            }),
            vec![],
        )
        .expect("mempool submit response");
        assert!(matches!(
            validate_response_kind(
                &bad_mempool_signature_hex,
                RpcResponseKind::MempoolSubmitTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "signature_hex"
        ));

        let mut bad_mempool_chain_id_transfer = valid_signed_transfer(hex96);
        bad_mempool_chain_id_transfer["unsigned"]["chain_id"] = json!(" postfiat-local");
        let bad_mempool_chain_id = success_response(
            "mempool-submit-1",
            &json!({
                "tx_id": hex96,
                "transfer": bad_mempool_chain_id_transfer
            }),
            vec![],
        )
        .expect("mempool submit response");
        assert!(matches!(
            validate_response_kind(
                &bad_mempool_chain_id,
                RpcResponseKind::MempoolSubmitTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "chain_id"
        ));

        let mut bad_mempool_protocol_transfer = valid_signed_transfer(hex96);
        bad_mempool_protocol_transfer["unsigned"]["protocol_version"] = json!(0);
        let bad_mempool_protocol = success_response(
            "mempool-submit-1",
            &json!({
                "tx_id": hex96,
                "transfer": bad_mempool_protocol_transfer
            }),
            vec![],
        )
        .expect("mempool submit response");
        assert!(matches!(
            validate_response_kind(
                &bad_mempool_protocol,
                RpcResponseKind::MempoolSubmitTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "protocol_version"
        ));

        let bad_mempool_batch = success_response(
            "mempool-batch-1",
            &json!({
                "batch_id": hex96,
                "transactions": []
            }),
            vec![],
        )
        .expect("mempool batch response");
        assert!(matches!(
            validate_response_kind(&bad_mempool_batch, RpcResponseKind::MempoolBatch),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "transactions"
        ));

        let shield_wrong_kind = success_response(
            "shield-mint-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "shield_spend",
                        "note_id": hex96,
                        "to": "pfrecipient",
                        "amount": 10,
                        "memo": "wrong action"
                    }
                ]
            }),
            vec![],
        )
        .expect("shield mint response");
        assert!(matches!(
            validate_response_kind(&shield_wrong_kind, RpcResponseKind::ShieldBatchMint),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "kind"
        ));

        let zero_shield_mint_amount = success_response(
            "shield-mint-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "shield_mint",
                        "owner": "pfshieldowner",
                        "asset_id": "POSTFIAT",
                        "amount": 0,
                        "memo": "zero amount"
                    }
                ]
            }),
            vec![],
        )
        .expect("shield mint response");
        assert!(matches!(
            validate_response_kind(&zero_shield_mint_amount, RpcResponseKind::ShieldBatchMint),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "amount"
        ));

        let asset_orchard_swap_batch = success_response(
            "shield-swap-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "shielded_swap_v1",
                        "swap_json": valid_asset_orchard_swap_json()
                    }
                ]
            }),
            vec![],
        )
        .expect("shielded swap response");
        validate_response_kind(&asset_orchard_swap_batch, RpcResponseKind::ShieldBatchSwap)
            .expect("asset-orchard swap batch response");

        let bad_shield_note_id = success_response(
            "shield-scan-1",
            &json!([
                {
                    "note_id": "not-a-hash",
                    "commitment": hex96,
                    "position": 1,
                    "owner": "pfshieldowner",
                    "asset_id": "POSTFIAT",
                    "value": 42,
                    "rho": hex96,
                    "memo": "shielded note",
                    "created_by": hex96
                }
            ]),
            vec![],
        )
        .expect("shield scan response");
        assert!(matches!(
            validate_response_kind(&bad_shield_note_id, RpcResponseKind::ShieldScan),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "note_id"
        ));

        let leaked_shield_public_key = success_response(
            "shield-scan-1",
            &json!([
                {
                    "note_id": hex96,
                    "commitment": hex96,
                    "position": 1,
                    "owner": "pfshieldowner",
                    "asset_id": "POSTFIAT",
                    "value": 42,
                    "rho": hex96,
                    "memo": "shielded note",
                    "created_by": hex96,
                    "public_key_hex": "leaked"
                }
            ]),
            vec![],
        )
        .expect("shield scan response");
        assert!(matches!(
            validate_response_kind(&leaked_shield_public_key, RpcResponseKind::ShieldScan),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "result"
        ));

        let bridge_wrong_pause = success_response(
            "bridge-pause-1",
            &json!({
                "batch_id": hex96,
                "actions": [{"kind": "bridge_pause", "domain_id": "local-sim", "paused": false}]
            }),
            vec![],
        )
        .expect("bridge pause response");
        assert!(matches!(
            validate_response_kind(&bridge_wrong_pause, RpcResponseKind::BridgeBatchPause),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "paused"
        ));

        let zero_bridge_domain_cap = success_response(
            "bridge-domain-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_domain",
                        "domain_id": "local-sim",
                        "name": "Local Simulation",
                        "source_chain": "external",
                        "target_chain": "postfiat-local",
                        "bridge_id": "local-sim",
                        "door_account": "door:local-sim",
                        "inbound_cap": 0,
                        "outbound_cap": 60
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge domain response");
        assert!(matches!(
            validate_response_kind(&zero_bridge_domain_cap, RpcResponseKind::BridgeBatchDomain),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "inbound_cap"
        ));

        let bridge_dirty_domain_name = success_response(
            "bridge-domain-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_domain",
                        "domain_id": "local-sim",
                        "name": " Local Simulation",
                        "source_chain": "external",
                        "target_chain": "postfiat-local",
                        "bridge_id": "local-sim",
                        "door_account": "door:local-sim",
                        "inbound_cap": 100,
                        "outbound_cap": 60
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge domain response");
        assert!(matches!(
            validate_response_kind(&bridge_dirty_domain_name, RpcResponseKind::BridgeBatchDomain),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "name"
        ));

        let bridge_bad_direction = success_response(
            "bridge-transfer-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_transfer",
                        "domain_id": "local-sim",
                        "direction": "sideways",
                        "from": "pfholder",
                        "to": "external:bob",
                        "asset_id": "POSTFIAT",
                        "amount": 25,
                        "witness_id": "witness-2",
                        "witness_epoch": 1,
                        "witness_attestation": {
                            "attestation_id": hex96,
                            "chain_id": "postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 1,
                            "signer": "validator-0",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": hex96,
                            "signature_hex": hex96
                        }
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge transfer response");
        assert!(matches!(
            validate_response_kind(&bridge_bad_direction, RpcResponseKind::BridgeBatchTransfer),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "direction"
        ));

        let bridge_dirty_witness_id = success_response(
            "bridge-transfer-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_transfer",
                        "domain_id": "local-sim",
                        "direction": "outbound",
                        "from": "pfholder",
                        "to": "external:bob",
                        "asset_id": "POSTFIAT",
                        "amount": 25,
                        "witness_id": "witness-2 ",
                        "witness_epoch": 1,
                        "witness_attestation": {
                            "attestation_id": hex96,
                            "chain_id": "postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 1,
                            "signer": "validator-0",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": hex96,
                            "signature_hex": hex96
                        }
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge transfer response");
        assert!(matches!(
            validate_response_kind(&bridge_dirty_witness_id, RpcResponseKind::BridgeBatchTransfer),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "witness_id"
        ));

        let bridge_bad_attestation_id = success_response(
            "bridge-transfer-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_transfer",
                        "domain_id": "local-sim",
                        "direction": "outbound",
                        "from": "pfholder",
                        "to": "external:bob",
                        "asset_id": "POSTFIAT",
                        "amount": 25,
                        "witness_id": "witness-2",
                        "witness_epoch": 1,
                        "witness_attestation": {
                            "attestation_id": "not-a-hash",
                            "chain_id": "postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 1,
                            "signer": "validator-0",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": hex96,
                            "signature_hex": hex96
                        }
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge transfer response");
        assert!(matches!(
            validate_response_kind(
                &bridge_bad_attestation_id,
                RpcResponseKind::BridgeBatchTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "attestation_id"
        ));

        let bridge_bad_attestation_chain_id = success_response(
            "bridge-transfer-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_transfer",
                        "domain_id": "local-sim",
                        "direction": "outbound",
                        "from": "pfholder",
                        "to": "external:bob",
                        "asset_id": "POSTFIAT",
                        "amount": 25,
                        "witness_id": "witness-2",
                        "witness_epoch": 1,
                        "witness_attestation": {
                            "attestation_id": hex96,
                            "chain_id": " postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 1,
                            "signer": "validator-0",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": hex96,
                            "signature_hex": hex96
                        }
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge transfer response");
        assert!(matches!(
            validate_response_kind(
                &bridge_bad_attestation_chain_id,
                RpcResponseKind::BridgeBatchTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "chain_id"
        ));

        let bridge_bad_attestation_protocol_version = success_response(
            "bridge-transfer-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_transfer",
                        "domain_id": "local-sim",
                        "direction": "outbound",
                        "from": "pfholder",
                        "to": "external:bob",
                        "asset_id": "POSTFIAT",
                        "amount": 25,
                        "witness_id": "witness-2",
                        "witness_epoch": 1,
                        "witness_attestation": {
                            "attestation_id": hex96,
                            "chain_id": "postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 4294967296_u64,
                            "signer": "validator-0",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": hex96,
                            "signature_hex": hex96
                        }
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge transfer response");
        assert!(matches!(
            validate_response_kind(
                &bridge_bad_attestation_protocol_version,
                RpcResponseKind::BridgeBatchTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "protocol_version"
        ));

        let bridge_bad_attestation_signer = success_response(
            "bridge-transfer-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_transfer",
                        "domain_id": "local-sim",
                        "direction": "outbound",
                        "from": "pfholder",
                        "to": "external:bob",
                        "asset_id": "POSTFIAT",
                        "amount": 25,
                        "witness_id": "witness-2",
                        "witness_epoch": 1,
                        "witness_attestation": {
                            "attestation_id": hex96,
                            "chain_id": "postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 1,
                            "signer": "validator-0\n",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": hex96,
                            "signature_hex": hex96
                        }
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge transfer response");
        assert!(matches!(
            validate_response_kind(
                &bridge_bad_attestation_signer,
                RpcResponseKind::BridgeBatchTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "signer"
        ));

        let bridge_bad_public_key_hex = success_response(
            "bridge-transfer-1",
            &json!({
                "batch_id": hex96,
                "actions": [
                    {
                        "kind": "bridge_transfer",
                        "domain_id": "local-sim",
                        "direction": "outbound",
                        "from": "pfholder",
                        "to": "external:bob",
                        "asset_id": "POSTFIAT",
                        "amount": 25,
                        "witness_id": "witness-2",
                        "witness_epoch": 1,
                        "witness_attestation": {
                            "attestation_id": hex96,
                            "chain_id": "postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 1,
                            "signer": "validator-0",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": "not-hex",
                            "signature_hex": hex96
                        }
                    }
                ]
            }),
            vec![],
        )
        .expect("bridge transfer response");
        assert!(matches!(
            validate_response_kind(
                &bridge_bad_public_key_hex,
                RpcResponseKind::BridgeBatchTransfer
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "public_key_hex"
        ));

        let bridge_bad_transfer_id = success_response(
            "bridge-status-1",
            &json!({
                "domains": [],
                "transfers": [
                    {
                        "transfer_id": "not-a-hash",
                        "domain_id": "local-sim",
                        "source_chain": "xrpl-devnet",
                        "target_chain": "postfiat-local",
                        "bridge_id": "local-sim",
                        "door_account": "door:local-sim",
                        "direction": "inbound",
                        "from": "external:alice",
                        "to": "pfrecipient",
                        "asset_id": "POSTFIAT",
                        "amount": 40,
                        "witness_id": "witness-1",
                        "witness_epoch": 1,
                        "sequence": 1,
                        "witness_attestation": {
                            "attestation_id": hex96,
                            "chain_id": "postfiat-local",
                            "genesis_hash": hex96,
                            "protocol_version": 1,
                            "signer": "validator-0",
                            "algorithm_id": "ML-DSA-65",
                            "public_key_hex": hex96,
                            "signature_hex": hex96
                        }
                    }
                ],
                "replay_cache": []
            }),
            vec![],
        )
        .expect("bridge status response");
        assert!(matches!(
            validate_response_kind(&bridge_bad_transfer_id, RpcResponseKind::BridgeStatus),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "transfer_id"
        ));

        let bridge_dirty_replay_cache = success_response(
            "bridge-status-1",
            &json!({
                "domains": [],
                "transfers": [],
                "replay_cache": ["local-sim:1:witness-1\n"]
            }),
            vec![],
        )
        .expect("bridge status response");
        assert!(matches!(
            validate_response_kind(&bridge_dirty_replay_cache, RpcResponseKind::BridgeStatus),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "replay_cache"
        ));

        let leaked_bridge_private_key = success_response(
            "bridge-status-1",
            &json!({
                "domains": [],
                "transfers": [{"private_key_hex": "leaked"}],
                "replay_cache": []
            }),
            vec![],
        )
        .expect("bridge status response");
        assert!(matches!(
            validate_response_kind(&leaked_bridge_private_key, RpcResponseKind::BridgeStatus),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "result"
        ));

        let hex64 = "abcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcd";
        let navcoin_packet_mismatch = success_response(
            "navcoin-bridge-packet-1",
            &json!({
                "schema": "postfiat-pftl-uniswap-packet-status-v1",
                "route_id": "pftl-a666-ethereum-wA666-usdc-v1",
                "route_config_digest": hex96,
                "packet_hash": hex96,
                "packet": {
                    "packet_hash": "111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111",
                    "nonce": hex64,
                    "source_wallet": "pf124071fd53a12ca4556b7aa1f5ec98b585e73468",
                    "ethereum_recipient": "0x6666666666666666666666666666666666666666",
                    "amount_atoms": 100,
                    "source_height": 20,
                    "destination_deadline_seconds": 1924992000,
                    "refund_not_before_height": 30,
                    "status": "SourceDebited",
                    "claim_class": "outstanding_bridge_claim"
                },
                "ledger_hash": hex96
            }),
            vec![],
        )
        .expect("NAVCoin bridge packet response");
        assert!(matches!(
            validate_response_kind(
                &navcoin_packet_mismatch,
                RpcResponseKind::NavcoinBridgePacket
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "packet.packet_hash"
        ));

        let navcoin_preflight_not_ready = success_response(
            "navcoin-bridge-packet-preflight-1",
            &json!({
                "schema": "postfiat-navcoin-bridge-packet-preflight-v1",
                "route_id": "pftl-a666-ethereum-wA666-usdc-v1",
                "route_config_digest": hex96,
                "launch_config_digest": hex96,
                "packet_digest": hex96,
                "ledger_hash": hex96,
                "packet_file": "devnet/local/pftl-uniswap/packet.json",
                "status": "needs_attention"
            }),
            vec![],
        )
        .expect("NAVCoin bridge packet preflight response");
        assert!(matches!(
            validate_response_kind(
                &navcoin_preflight_not_ready,
                RpcResponseKind::NavcoinBridgePacketPreflight
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "status"
        ));

        let navcoin_claim_class_mismatch = success_response(
            "navcoin-bridge-claims-1",
            &json!({
                "schema": "postfiat-pftl-uniswap-claims-status-v1",
                "route_id": "pftl-a666-ethereum-wA666-usdc-v1",
                "route_config_digest": hex96,
                "ledger_hash": hex96,
                "limit": 1,
                "truncated": false,
                "outstanding_bridge_claims_atoms": 100,
                "pending_return_import_claims_atoms": 0,
                "export_claim_count": 1,
                "return_claim_count": 0,
                "exports": [
                    {
                        "packet_hash": hex96,
                        "nonce": hex64,
                        "source_wallet": "pf124071fd53a12ca4556b7aa1f5ec98b585e73468",
                        "ethereum_recipient": "0x6666666666666666666666666666666666666666",
                        "amount_atoms": 100,
                        "source_height": 20,
                        "destination_deadline_seconds": 1924992000,
                        "refund_not_before_height": 30,
                        "status": "SourceDebited",
                        "claim_class": "source_refunded"
                    }
                ],
                "returns": []
            }),
            vec![],
        )
        .expect("NAVCoin bridge claims response");
        assert!(matches!(
            validate_response_kind(
                &navcoin_claim_class_mismatch,
                RpcResponseKind::NavcoinBridgeClaims
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "claim_class"
        ));

        let navcoin_supply_bad_sum = success_response(
            "navcoin-bridge-supply-1",
            &json!({
                "schema": "postfiat-pftl-uniswap-supply-status-v1",
                "route_id": "pftl-a666-ethereum-wA666-usdc-v1",
                "route_config_digest": hex96,
                "route_trust_class": "CONTROLLED",
                "native_nav_asset_id": hex96,
                "settlement_asset_id": hex96,
                "handoff_controller": "0x2222222222222222222222222222222222222222",
                "wrapped_navcoin_token": "0x1111111111111111111111111111111111111111",
                "ethereum_chain_id": 1,
                "live_value_enabled": true,
                "paused": false,
                "authorized_valid_supply_atoms": 300,
                "pftl_spendable_supply_atoms": 150,
                "native_spendable_balances": [
                    {
                        "wallet": "pfsourcewallet",
                        "amount_atoms": 150
                    }
                ],
                "native_spendable_balance_count": 1,
                "native_spendable_balance_limit": 512,
                "native_spendable_balances_truncated": false,
                "native_spendable_balance_sum_atoms": 150,
                "ethereum_spendable_supply_atoms": 20,
                "other_registered_venue_supply_atoms": 0,
                "outstanding_bridge_claims_atoms": 100,
                "source_debited_export_packet_count": 1,
                "source_debited_export_packet_atoms": 100,
                "available_return_import_atoms": 20,
                "pending_return_import_claims_atoms": 30,
                "live_supply_sum_atoms": 299,
                "route_supply_cap_atoms": 1000,
                "supply_cap_remaining_atoms": 700,
                "packet_notional_cap_atoms": 500,
                "settlement_reserve_atoms": 300000,
                "invariant_holds": true,
                "ledger_hash": hex96
            }),
            vec![],
        )
        .expect("NAVCoin bridge supply response");
        assert!(matches!(
            validate_response_kind(
                &navcoin_supply_bad_sum,
                RpcResponseKind::NavcoinBridgeSupplyStatus
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "live_supply_sum_atoms"
        ));

        let navcoin_replay_count_mismatch = success_response(
            "navcoin-bridge-replay-1",
            &json!({
                "schema": "postfiat-navcoin-bridge-receipt-replay-v1",
                "route_id": "pftl-a666-ethereum-wA666-usdc-v1",
                "route_config_digest": hex96,
                "initial_ledger_hash": hex96,
                "final_ledger_hash": hex96,
                "receipt_root": hex96,
                "receipt_count": 2,
                "ledger_file": "pftl_uniswap_bridge_ledgers.json",
                "receipt_file": "pftl_uniswap_bridge_receipts.json",
                "status": "verified",
                "replay": {
                    "schema": "postfiat-pftl-uniswap-receipt-replay-report-v1",
                    "route_id": "pftl-a666-ethereum-wA666-usdc-v1",
                    "initial_ledger_hash": hex96,
                    "final_ledger_hash": hex96,
                    "receipt_root": hex96,
                    "receipt_count": 1
                }
            }),
            vec![],
        )
        .expect("NAVCoin bridge receipt replay response");
        assert!(matches!(
            validate_response_kind(
                &navcoin_replay_count_mismatch,
                RpcResponseKind::NavcoinBridgeReceiptReplay
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "replay.receipt_count"
        ));
    }

    #[test]
    fn health_response_validation_rejects_bad_schema_and_key_leaks() {
        let bad_status = success_response(
            "status-1",
            &json!({
                "chain_id": "postfiat-local",
                "genesis_hash": "not-a-genesis-hash",
                "protocol_version": 1,
                "validator_count": 4,
                "node_id": "validator-0",
                "status": "running",
                "last_run_unix": 1,
                "state_root": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "block_height": 0,
                "block_tip_hash": "genesis",
                "mempool_pending": 0
            }),
            vec![],
        )
        .expect("status response");
        assert!(matches!(
            validate_health_response(&bad_status, RpcResponseKind::Status),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "genesis_hash"
        ));

        let dirty_status_node = success_response(
            "status-1",
            &json!({
                "chain_id": "postfiat-local",
                "genesis_hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "protocol_version": 1,
                "validator_count": 4,
                "node_id": "validator-0\n",
                "status": "running",
                "last_run_unix": 1,
                "state_root": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "block_height": 0,
                "block_tip_hash": "genesis",
                "mempool_pending": 0
            }),
            vec![],
        )
        .expect("status response");
        assert!(matches!(
            validate_health_response(&dirty_status_node, RpcResponseKind::Status),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "node_id"
        ));

        let metrics = success_response(
            "metrics-1",
            &json!({
                "schema": "wrong-schema",
                "chain_id": "postfiat-local",
                "genesis_hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "protocol_version": 1,
                "node_id": "validator-0",
                "consensus": {
                    "active_validator_count": 4,
                    "crypto_policy_version": 1,
                    "bridge_witness_epoch": 1,
                    "amendment_count": 0
                },
                "ordering": {
                    "block_height": 7,
                    "block_tip_hash": "111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111",
                    "ordered_batch_count": 7,
                    "archived_batch_count": 7
                },
                "execution": {
                    "account_count": 1,
                    "receipt_count": 7,
                    "burned_fee_total": 3,
                    "account_reserve": 10,
                    "minimum_transfer_fee": 1,
                    "transfer_account_creation_fee": 10,
                    "transfer_fee_byte_quantum": 512,
                    "transfer_fee_per_quantum": 1,
                    "state_root": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                },
                "mempool": {"pending": 0},
                "storage": {"replicated_state_file_count": 12},
                "shielded": {"note_count": 0, "nullifier_count": 0, "turnstile_event_count": 0},
                "bridge": {"domain_count": 0, "transfer_count": 0, "replay_cache_count": 0}
            }),
            vec![],
        )
        .expect("metrics response");
        assert!(matches!(
            validate_health_response(&metrics, RpcResponseKind::Metrics),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "schema"
        ));

        let dirty_metrics_node = success_response(
            "metrics-1",
            &json!({
                "schema": METRICS_SCHEMA,
                "chain_id": "postfiat-local",
                "genesis_hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "protocol_version": 1,
                "node_id": " validator-0"
            }),
            vec![],
        )
        .expect("metrics response");
        assert!(matches!(
            validate_health_response(&dirty_metrics_node, RpcResponseKind::Metrics),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "node_id"
        ));

        let bad_metrics = success_response(
            "metrics-1",
            &json!({
                "schema": METRICS_SCHEMA,
                "chain_id": "postfiat-local",
                "genesis_hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "protocol_version": 1,
                "node_id": "validator-0",
                "consensus": {
                    "active_validator_count": 4,
                    "crypto_policy_version": 1,
                    "bridge_witness_epoch": 1,
                    "amendment_count": 0
                },
                "ordering": {
                    "block_height": 7,
                    "block_tip_hash": "genesis",
                    "ordered_batch_count": 7,
                    "archived_batch_count": 7
                },
                "execution": {
                    "account_count": 1,
                    "receipt_count": 7,
                    "burned_fee_total": 3,
                    "account_reserve": 10,
                    "minimum_transfer_fee": 1,
                    "transfer_account_creation_fee": 10,
                    "transfer_fee_byte_quantum": 512,
                    "transfer_fee_per_quantum": 1,
                    "state_root": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                },
                "mempool": {"pending": 0},
                "storage": {"replicated_state_file_count": 12},
                "shielded": {"note_count": 0, "nullifier_count": 0, "turnstile_event_count": 0},
                "bridge": {"domain_count": 0, "transfer_count": 0, "replay_cache_count": 0}
            }),
            vec![],
        )
        .expect("metrics response");
        assert!(matches!(
            validate_health_response(&bad_metrics, RpcResponseKind::Metrics),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "ordering.block_tip_hash"
        ));

        let bad_state = success_response(
            "state-1",
            &json!({
                "schema": STATE_VERIFICATION_SCHEMA,
                "verified": true,
                "chain_id": "postfiat-local",
                "genesis_hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "protocol_version": 1,
                "block_log": {
                    "verified": true,
                    "block_count": 7,
                    "tip_hash": "genesis",
                    "state_root": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            }),
            vec![],
        )
        .expect("state response");
        assert!(matches!(
            validate_health_response(&bad_state, RpcResponseKind::VerifyState),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "block_log.tip_hash"
        ));

        let dirty_state_chain = success_response(
            "state-1",
            &json!({
                "schema": STATE_VERIFICATION_SCHEMA,
                "verified": true,
                "chain_id": "postfiat-local ",
                "genesis_hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "protocol_version": 1
            }),
            vec![],
        )
        .expect("state response");
        assert!(matches!(
            validate_health_response(&dirty_state_chain, RpcResponseKind::VerifyState),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "chain_id"
        ));

        let bad_keys = success_response(
            "keys-1",
            &json!({
                "schema": LOCAL_KEY_VALIDATION_SCHEMA,
                "node_id": "validator-0",
                "faucet_address": "pffaucet",
                "required_validator_count": 4,
                "validator_key_count": 4,
                "faucet_key_valid": true,
                "faucet_key_permissions_valid": false,
                "validator_keys_valid": true,
                "validator_key_permissions_valid": true
            }),
            vec![],
        )
        .expect("keys response");
        assert!(matches!(
            validate_health_response(
                &bad_keys,
                RpcResponseKind::ValidateLocalKeys {
                    validators: Some(4)
                }
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "faucet_key_permissions_valid"
        ));

        let dirty_keys = success_response(
            "keys-1",
            &json!({
                "schema": LOCAL_KEY_VALIDATION_SCHEMA,
                "node_id": "validator-0",
                "faucet_address": " pffaucet",
                "required_validator_count": 4,
                "validator_key_count": 4,
                "faucet_key_valid": true,
                "faucet_key_permissions_valid": true,
                "validator_keys_valid": true,
                "validator_key_permissions_valid": true
            }),
            vec![],
        )
        .expect("keys response");
        assert!(matches!(
            validate_health_response(
                &dirty_keys,
                RpcResponseKind::ValidateLocalKeys {
                    validators: Some(4)
                }
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "faucet_address"
        ));

        let keys = success_response(
            "keys-1",
            &json!({
                "schema": LOCAL_KEY_VALIDATION_SCHEMA,
                "node_id": "validator-0",
                "faucet_address": "pffaucet",
                "required_validator_count": 4,
                "validator_key_count": 4,
                "faucet_key_valid": true,
                "faucet_key_permissions_valid": true,
                "validator_keys_valid": true,
                "validator_key_permissions_valid": true,
                "validators": [{"public_key_hex": "leaked"}]
            }),
            vec![],
        )
        .expect("keys response");
        assert!(matches!(
            validate_health_response(
                &keys,
                RpcResponseKind::ValidateLocalKeys {
                    validators: Some(4)
                }
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. }) if field == "result"
        ));
    }

    #[test]
    fn validate_local_keys_accepts_absent_faucet_key_and_enforces_consistency() {
        let absent_ok = success_response(
            "keys-absent-ok",
            &json!({
                "schema": LOCAL_KEY_VALIDATION_SCHEMA,
                "node_id": "validator-0",
                "faucet_key_present": false,
                "faucet_key_valid": false,
                "faucet_key_permissions_valid": false,
                "faucet_address": "pffaucet",
                "required_validator_count": 4,
                "validator_key_count": 4,
                "validator_keys_valid": true,
                "validator_key_permissions_valid": true
            }),
            vec![],
        )
        .expect("absent faucet key response");
        validate_health_response(
            &absent_ok,
            RpcResponseKind::ValidateLocalKeys {
                validators: Some(4),
            },
        )
        .expect("absent faucet key report should validate");

        let inconsistent_absent = success_response(
            "keys-absent-bad",
            &json!({
                "schema": LOCAL_KEY_VALIDATION_SCHEMA,
                "node_id": "validator-0",
                "faucet_key_present": false,
                "faucet_key_valid": true,
                "faucet_key_permissions_valid": false,
                "faucet_address": "pffaucet",
                "required_validator_count": 4,
                "validator_key_count": 4,
                "validator_keys_valid": true,
                "validator_key_permissions_valid": true
            }),
            vec![],
        )
        .expect("inconsistent absent faucet key response");
        assert!(matches!(
            validate_health_response(
                &inconsistent_absent,
                RpcResponseKind::ValidateLocalKeys {
                    validators: Some(4)
                }
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "faucet_key_valid"
        ));

        let non_bool_present = success_response(
            "keys-non-bool-present",
            &json!({
                "schema": LOCAL_KEY_VALIDATION_SCHEMA,
                "node_id": "validator-0",
                "faucet_key_present": "no",
                "faucet_key_valid": false,
                "faucet_key_permissions_valid": false,
                "faucet_address": "pffaucet",
                "required_validator_count": 4,
                "validator_key_count": 4,
                "validator_keys_valid": true,
                "validator_key_permissions_valid": true
            }),
            vec![],
        )
        .expect("non-boolean faucet_key_present response");
        assert!(matches!(
            validate_health_response(
                &non_bool_present,
                RpcResponseKind::ValidateLocalKeys {
                    validators: Some(4)
                }
            ),
            Err(RpcResponseValidationError::InvalidResult { field, .. })
                if field == "faucet_key_present"
        ));
    }

    #[test]
    fn response_protocol_validation_rejects_bad_envelopes() {
        let mut bad_version =
            success_response("status-1", &json!({"ok": true}), vec![]).expect("response");
        bad_version.version = "postfiat-local-rpc-v0".to_string();
        assert_eq!(
            bad_version.validate_protocol().expect_err("bad version"),
            RpcProtocolError::UnsupportedVersion {
                found: "postfiat-local-rpc-v0".to_string(),
            }
        );

        let mut empty_id = success_response(" ", &json!({"ok": true}), vec![]).expect("response");
        assert_eq!(
            empty_id.validate_protocol().expect_err("empty id"),
            RpcProtocolError::EmptyId,
        );

        empty_id.id = "missing-result".to_string();
        empty_id.result = None;
        assert_eq!(
            empty_id
                .validate_protocol()
                .expect_err("missing success result"),
            RpcProtocolError::ResponseMissingResult,
        );

        let mut success_with_error =
            success_response("bad-success", &json!({"ok": true}), vec![]).expect("response");
        success_with_error.error = Some(RpcError {
            code: "rpc_error".to_string(),
            message: "unexpected".to_string(),
        });
        assert_eq!(
            success_with_error
                .validate_protocol()
                .expect_err("success with error"),
            RpcProtocolError::ResponseUnexpectedError,
        );

        let mut error_with_result = error_response("bad-error", "rpc_error", "failed", vec![]);
        error_with_result.result = Some(json!({"ok": false}));
        assert_eq!(
            error_with_result
                .validate_protocol()
                .expect_err("error with result"),
            RpcProtocolError::ResponseUnexpectedResult,
        );

        let mut missing_error = error_response("missing-error", "rpc_error", "failed", vec![]);
        missing_error.error = None;
        assert_eq!(
            missing_error
                .validate_protocol()
                .expect_err("missing error"),
            RpcProtocolError::ResponseMissingError,
        );

        let key_marker_error = error_response(
            "key-marker-error",
            "rpc_error",
            "private_key_hex leaked",
            vec![],
        );
        assert_eq!(
            key_marker_error
                .validate_protocol()
                .expect_err("key marker error"),
            RpcProtocolError::ResponseErrorKeyMaterial { field: "message" },
        );
        assert!(matches!(
            validate_response(&key_marker_error, Some("key-marker-error"), false),
            Err(RpcResponseValidationError::Protocol(
                RpcProtocolError::ResponseErrorKeyMaterial { field: "message" }
            ))
        ));

        let mut empty_event_field = success_response(
            "empty-event",
            &json!({"ok": true}),
            vec![RpcEvent::new("status", "node-0", "status queried")],
        )
        .expect("response");
        empty_event_field.events[0].message = " ".to_string();
        assert_eq!(
            empty_event_field
                .validate_protocol()
                .expect_err("empty event message"),
            RpcProtocolError::ResponseEmptyEventField {
                index: 0,
                field: "message",
            },
        );
        assert!(matches!(
            validate_response(&empty_event_field, Some("empty-event"), true),
            Err(RpcResponseValidationError::Protocol(
                RpcProtocolError::ResponseEmptyEventField {
                    index: 0,
                    field: "message"
                }
            ))
        ));

        let key_marker_event = success_response(
            "key-marker-event",
            &json!({"ok": true}),
            vec![RpcEvent::new("status", "private_key_hex", "status queried")],
        )
        .expect("response");
        assert_eq!(
            key_marker_event
                .validate_protocol()
                .expect_err("key marker event"),
            RpcProtocolError::ResponseEventKeyMaterial {
                index: 0,
                field: "subject",
            },
        );
    }

    const HEX96: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn block_log_report() -> serde_json::Value {
        json!({"verified": true, "block_count": 7, "tip_hash": HEX96, "state_root": HEX96})
    }

    fn bridge_report() -> serde_json::Value {
        json!({
            "verified": true,
            "domain_count": 1,
            "transfer_count": 1,
            "attestation_count": 1,
            "replay_cache_count": 1,
            "inbound_used": 10,
            "outbound_used": 5,
            "latest_transfer_id": HEX96
        })
    }

    fn mempool_report() -> serde_json::Value {
        json!({
            "verified": true,
            "pending_count": 1,
            "sender_count": 2,
            "total_amount": 5,
            "total_fee": 1,
            "latest_tx_id": HEX96
        })
    }

    fn shielded_report() -> serde_json::Value {
        json!({
            "verified": true,
            "note_count": 2,
            "nullifier_count": 1,
            "turnstile_event_count": 1,
            "tree_root": HEX96,
            "bootstrap_deposit_total": 100,
            "migration_total": 50,
            "orchard_deposit_total": 0,
            "spent_note_count": 1,
            "live_note_count": 1,
            "latest_turnstile_event_id": HEX96
        })
    }

    #[test]
    fn standalone_verification_reports_validate_like_their_verify_state_sections() {
        for (kind, report) in [
            (RpcResponseKind::VerifyBlocks, block_log_report()),
            (RpcResponseKind::VerifyBridge, bridge_report()),
            (RpcResponseKind::VerifyMempool, mempool_report()),
            (RpcResponseKind::VerifyShielded, shielded_report()),
        ] {
            let response = success_response("verify-1", &report, vec![]).expect("report response");
            validate_health_response(&response, kind).expect("standalone report validates");
        }
    }

    #[test]
    fn standalone_verification_reports_reject_the_same_invariants_as_verify_state() {
        let mut blocks = block_log_report();
        blocks["tip_hash"] = json!("not-hex");
        let mut bridge = bridge_report();
        bridge["attestation_count"] = json!(2);
        let mut mempool = mempool_report();
        mempool["sender_count"] = json!(3);
        let mut shielded = shielded_report();
        shielded["live_note_count"] = json!(5);
        let mut unverified = block_log_report();
        unverified["verified"] = json!(false);

        for (kind, report, field) in [
            (RpcResponseKind::VerifyBlocks, blocks, "tip_hash"),
            (RpcResponseKind::VerifyBridge, bridge, "attestation_count"),
            (RpcResponseKind::VerifyMempool, mempool, "sender_count"),
            (RpcResponseKind::VerifyShielded, shielded, "live_note_count"),
            (RpcResponseKind::VerifyBlocks, unverified, "verified"),
        ] {
            let response = success_response("verify-1", &report, vec![]).expect("report response");
            let error = validate_health_response(&response, kind)
                .expect_err("invariant violation is rejected");
            assert!(
                error.to_string().contains(field),
                "{kind:?}: expected the error to name `{field}`, got {error}"
            );
        }
    }

    #[test]
    fn standalone_verification_reports_do_not_require_the_state_schema_or_siblings() {
        // A standalone report carries no `schema`, `chain_id` or sibling sections;
        // the state validator must still require them.
        let response = success_response("verify-1", &block_log_report(), vec![]).expect("report response");
        validate_health_response(&response, RpcResponseKind::VerifyBlocks).expect("standalone");
        validate_health_response(&response, RpcResponseKind::VerifyState)
            .expect_err("a bare block_log report is not a state verification report");
    }


    const INDEX_HEX96: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn usable_index_status() -> serde_json::Value {
        json!({
            "schema": ACCOUNT_TX_INDEX_STATUS_SCHEMA,
            "chain_id": "postfiat-local",
            "genesis_hash": INDEX_HEX96,
            "protocol_version": 1,
            "index_path": "account_tx_index.json",
            "disk_index_path": "account_tx_index.db",
            "index_present": true,
            "index_usable": true,
            "reason": null,
            "disk_index_present": true,
            "disk_index_usable": true,
            "disk_index_reason": null,
            "indexed_from_height": 1,
            "indexed_to_height": 7,
            "indexed_block_count": 7,
            "indexed_row_count": 12,
            "account_count": 3,
            "disk_account_shard_count": 2,
            "tip_hash": INDEX_HEX96,
            "current_tip_hash": INDEX_HEX96
        })
    }

    fn absent_index_status() -> serde_json::Value {
        json!({
            "schema": ACCOUNT_TX_INDEX_STATUS_SCHEMA,
            "chain_id": "postfiat-local",
            "genesis_hash": INDEX_HEX96,
            "protocol_version": 1,
            "index_path": "account_tx_index.json",
            "disk_index_path": "",
            "index_present": false,
            "index_usable": false,
            "reason": "account_tx index file is absent",
            "disk_index_present": false,
            "disk_index_usable": false,
            "disk_index_reason": "account_tx disk index file is absent",
            "indexed_from_height": null,
            "indexed_to_height": null,
            "indexed_block_count": 0,
            "indexed_row_count": 0,
            "account_count": 0,
            "disk_account_shard_count": 0,
            "tip_hash": "",
            "current_tip_hash": "genesis"
        })
    }

    #[test]
    fn account_tx_index_status_accepts_usable_and_absent_index_reports() {
        for report in [usable_index_status(), absent_index_status()] {
            let response =
                success_response("index-status-1", &report, vec![]).expect("report response");
            validate_health_response(&response, RpcResponseKind::AccountTxIndexStatus)
                .expect("index status validates");
        }
    }

    #[test]
    fn account_tx_index_status_rejects_leaked_paths_and_inconsistent_reports() {
        let mut leaked = usable_index_status();
        leaked["index_path"] = json!("/var/lib/postfiat/account_tx_index.json");
        let mut leaked_disk = usable_index_status();
        leaked_disk["disk_index_path"] = json!("C:\\postfiat\\account_tx_index.db");
        let mut usable_with_reason = usable_index_status();
        usable_with_reason["reason"] = json!("stale");
        let mut unusable_without_reason = absent_index_status();
        unusable_without_reason["reason"] = json!(null);
        let mut inverted_heights = usable_index_status();
        inverted_heights["indexed_from_height"] = json!(9);
        let mut partial_heights = usable_index_status();
        partial_heights["indexed_to_height"] = json!(null);
        let mut absent_with_tip = absent_index_status();
        absent_with_tip["tip_hash"] = json!(INDEX_HEX96);
        let mut absent_with_counts = absent_index_status();
        absent_with_counts["indexed_row_count"] = json!(4);
        let mut bad_current_tip = usable_index_status();
        bad_current_tip["current_tip_hash"] = json!("");

        for (report, field) in [
            (leaked, "index_path"),
            (leaked_disk, "disk_index_path"),
            (usable_with_reason, "reason"),
            (unusable_without_reason, "reason"),
            (inverted_heights, "indexed_to_height"),
            (partial_heights, "indexed_to_height"),
            (absent_with_tip, "tip_hash"),
            (absent_with_counts, "indexed_block_count"),
            (bad_current_tip, "current_tip_hash"),
        ] {
            let response =
                success_response("index-status-1", &report, vec![]).expect("report response");
            let error = validate_health_response(&response, RpcResponseKind::AccountTxIndexStatus)
                .expect_err("inconsistent report is rejected");
            assert!(
                error.to_string().contains(field),
                "expected the error to name `{field}`, got {error}"
            );
        }
    }


    const NAV_HEX96: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn nav_packet(packet_id: &str, epoch: u64, submitted_at_height: u64) -> serde_json::Value {
        json!({
            "packet_id": packet_id,
            "epoch": epoch,
            "state": "finalized",
            "reserve_packet_hash": NAV_HEX96,
            "nav_per_unit": 1_000_000,
            "circulating_supply": 50,
            "verified_net_assets": 50_000_000,
            "submitted_at_height": submitted_at_height,
            "observation_not_before": 10,
            "observation_not_after": 20,
            "proof_verified_net_assets": 50_000_000,
            "consensus_overlay_value": 0,
            "gross_assets": 50_000_000,
            "total_liabilities": 0,
            "cryptographically_verified_value": 50_000_000,
            "attested_value": 0,
            "controlled_value": 0,
            "source_count": 1,
            "quantity_trust_counts": {"cryptographic": 1, "attested": 0, "controlled": 0},
            "valuation_trust_counts": {"cryptographic": 1, "attested": 0, "controlled": 0},
            "quantity_trust_root": NAV_HEX96,
            "valuation_trust_root": "",
            "source_disclosure_root": ""
        })
    }

    fn nav_found_report() -> serde_json::Value {
        json!({
            "schema": NAV_RESERVE_PROOF_STATUS_SCHEMA,
            "chain_id": "postfiat-local",
            "genesis_hash": NAV_HEX96,
            "protocol_version": 1,
            "current_height": 120,
            "asset_id": NAV_HEX96,
            "found": true,
            "active_profile": {
                "profile_id": "nav-ledger-v1",
                "registered_by": "pfregistrar",
                "verifier_kind": "ledger",
                "source_class": "ledger",
                "max_snapshot_age_blocks": 64,
                "challenge_window_blocks": 8,
                "max_epoch_gap_blocks": 256,
                "settle_deadline_blocks": 0,
                "min_challenge_bond": 1_000_000
            },
            "packets": [nav_packet("packet-b", 7, 110), nav_packet("packet-a", 6, 90)]
        })
    }

    fn nav_not_found_report() -> serde_json::Value {
        let mut report = nav_found_report();
        report["found"] = json!(false);
        report["active_profile"] = json!(null);
        report["packets"] = json!([]);
        report
    }

    #[test]
    fn nav_reserve_proof_status_accepts_found_and_not_found_reports() {
        let mut found_without_profile = nav_found_report();
        found_without_profile["active_profile"] = json!(null);
        for report in [nav_found_report(), nav_not_found_report(), found_without_profile] {
            let response = success_response("nav-status-1", &report, vec![]).expect("report response");
            validate_health_response(&response, RpcResponseKind::NavReserveProofStatus)
                .expect("nav reserve proof status validates");
        }
    }

    #[test]
    fn nav_reserve_proof_status_rejects_unbounded_unordered_or_inconsistent_reports() {
        let mut too_many = nav_found_report();
        too_many["packets"] = json!((0..17)
            .map(|index| nav_packet(&format!("packet-{index:02}"), 100 - index as u64, 100))
            .collect::<Vec<_>>());
        let mut unordered = nav_found_report();
        unordered["packets"] = json!([nav_packet("packet-a", 6, 90), nav_packet("packet-b", 7, 110)]);
        let mut duplicate_key = nav_found_report();
        duplicate_key["packets"] = json!([nav_packet("packet-a", 7, 110), nav_packet("packet-a", 7, 110)]);
        let mut future_packet = nav_found_report();
        future_packet["packets"][0]["submitted_at_height"] = json!(121);
        let mut inverted_window = nav_found_report();
        inverted_window["packets"][0]["observation_not_before"] = json!(21);
        let mut not_found_with_profile = nav_not_found_report();
        not_found_with_profile["active_profile"] = nav_found_report()["active_profile"].clone();
        let mut not_found_with_packets = nav_not_found_report();
        not_found_with_packets["packets"] = json!([nav_packet("packet-a", 1, 1)]);
        let mut overflowing_counts = nav_found_report();
        overflowing_counts["packets"][0]["quantity_trust_counts"] =
            json!({"cryptographic": u32::MAX, "attested": 1, "controlled": 0});
        let mut bad_root = nav_found_report();
        bad_root["packets"][0]["source_disclosure_root"] = json!("not-hex");
        let mut bad_asset_id = nav_found_report();
        bad_asset_id["asset_id"] = json!("ABC");

        for (report, field) in [
            (too_many, "packets"),
            (unordered, "packets"),
            (duplicate_key, "packets"),
            (future_packet, "submitted_at_height"),
            (inverted_window, "observation_not_after"),
            (not_found_with_profile, "active_profile"),
            (not_found_with_packets, "packets"),
            (overflowing_counts, "quantity_trust_counts"),
            (bad_root, "source_disclosure_root"),
            (bad_asset_id, "asset_id"),
        ] {
            let response = success_response("nav-status-1", &report, vec![]).expect("report response");
            let error = validate_health_response(&response, RpcResponseKind::NavReserveProofStatus)
                .expect_err("inconsistent report is rejected");
            assert!(
                error.to_string().contains(field),
                "expected the error to name `{field}`, got {error}"
            );
        }
    }


    const ROUTE_HEX96: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const ROUTE_PROFILE_HASH: &str =
        "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    fn vault_route_report() -> serde_json::Value {
        let route_epoch = 3_u32;
        let mut report = json!({
            "schema": VAULT_BRIDGE_ROUTE_REPORT_SCHEMA,
            "chain_id": "postfiat-local",
            "genesis_hash": ROUTE_HEX96,
            "current_height": 500,
            "profile": {
                "schema": postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1,
                "route_id": "arb.usdc-vault.v1",
                "asset_id": ROUTE_HEX96,
                "source_chain_id": 42161,
                "vault_address": "0x1111111111111111111111111111111111111111",
                "vault_runtime_code_hash": "0x2222222222222222222222222222222222222222222222222222222222222222",
                "token_address": "0x3333333333333333333333333333333333333333",
                "token_runtime_code_hash": "0x4444444444444444444444444444444444444444444444444444444444444444",
                "route_epoch": route_epoch,
                "verifier_kind": postfiat_types::NAV_PROFILE_VERIFIER_MULTI_FETCH,
                "evidence_tier": postfiat_types::VAULT_BRIDGE_EVIDENCE_TIER_INDEPENDENTLY_OBSERVED,
                "verifier_policy_hash": "",
                "verifier_program_vkey": "",
                "verifier_proof_encoding": "",
                "max_proof_bytes": 0,
                "max_public_values_bytes": 0,
                "max_snapshot_age_blocks": 64,
                "challenge_window_blocks": 8,
                "max_epoch_gap_blocks": 256,
                "settle_deadline_blocks": 128,
                "min_challenge_bond": 1_000_000,
                "min_attestations": 2,
                "minimum_confirmations": 12,
                "activation_height": 100,
                "expires_at_height": 1_000
            },
            "governance_amendment_id": ROUTE_HEX96,
            "governance_activation_height": 100,
            "governance_route_epoch": route_epoch,
            "nav_profile_id": "nav-multi-fetch-v1",
            "nav_profile_source_class": "hyperliquid-testnet",
            "nav_profile_verifier_kind": postfiat_types::NAV_PROFILE_VERIFIER_MULTI_FETCH,
            "nav_profile_policy_hash": "",
            "route_trust_class": postfiat_types::VAULT_BRIDGE_ROUTE_TRUST_CLASS_CONTROLLED,
            "live_value_enabled": false,
            "active": true
        });
        let profile: postfiat_types::VaultBridgeRouteProfileV1 =
            serde_json::from_value(report["profile"].clone()).unwrap();
        let hash = profile.profile_hash().unwrap();
        report["route_binding"] = json!(postfiat_types::vault_bridge_route_binding(&hash, route_epoch).unwrap());
        report["profile_hash"] = json!(hash);
        report
    }

    #[test]
    fn solana_route_requires_unsigned_supply_and_outstanding() {
        let mut report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../ops/sol-live/fixtures/fork-open-route.json"
        )).unwrap();
        fn validate(report: &serde_json::Value) -> Result<(), RpcResponseValidationError> {
            let response = success_response("route", report, vec![]).unwrap();
            validate_health_response(&response, RpcResponseKind::VaultBridgeRoute)
        }
        report["source_backing"]["series_supply_atoms"] = json!(0);
        validate(&report).expect("unequal numeric totals remain reportable");
        for key in ["series_supply_atoms", "outstanding_vault_bridge_atoms"] {
            let mut invalid = report.clone();
            invalid["source_backing"].as_object_mut().unwrap().remove(key);
            assert!(validate(&invalid).unwrap_err().to_string().contains(key));
            for value in [json!("1"), json!(-1), json!(1.5), json!(true), json!(null)] {
                invalid["source_backing"][key] = value;
                assert!(validate(&invalid).unwrap_err().to_string().contains(key));
            }
        }
    }

    #[test]
    fn vault_bridge_route_rejects_substituted_descriptor_hash_and_binding() {
        let mut report = vault_route_report();
        let profile = postfiat_types::solana_exit::descriptor();
        report["current_height"] = json!(profile.activation_height);
        report["governance_activation_height"] = json!(profile.activation_height);
        report["governance_route_epoch"] = json!(profile.route_epoch);
        report["route_binding"] = json!(postfiat_types::vault_bridge_route_binding(ROUTE_PROFILE_HASH, profile.route_epoch).unwrap());
        report["profile_hash"] = json!(ROUTE_PROFILE_HASH);
        report["route_trust_class"] = json!(postfiat_types::VAULT_BRIDGE_ROUTE_TRUST_CLASS_TRUSTLESS_FINALITY);
        report["profile"] = json!(profile);
        let response = success_response("route", &report, vec![]).unwrap();
        let error = validate_health_response(&response, RpcResponseKind::VaultBridgeRoute).expect_err("profile hash mismatch");
        assert!(error.to_string().contains("profile_hash"));
    }

    #[test]
    fn vault_bridge_route_accepts_an_active_governed_route() {
        let response = success_response("route-1", &vault_route_report(), vec![]).expect("report response");
        validate_health_response(&response, RpcResponseKind::VaultBridgeRoute)
            .expect("vault bridge route validates");
    }

    #[test]
    fn vault_bridge_route_rejects_inactive_or_inconsistent_routes() {
        let mut expired = vault_route_report();
        expired["current_height"] = json!(1_000);
        let mut not_yet_active = vault_route_report();
        not_yet_active["current_height"] = json!(99);
        let mut zero_epoch = vault_route_report();
        zero_epoch["profile"]["route_epoch"] = json!(0);
        let mut wrong_trust_class = vault_route_report();
        wrong_trust_class["route_trust_class"] =
            json!(postfiat_types::VAULT_BRIDGE_ROUTE_TRUST_CLASS_TRUSTLESS_FINALITY);
        let mut inactive = vault_route_report();
        inactive["active"] = json!(false);
        let mut bad_profile_hash = vault_route_report();
        bad_profile_hash["profile_hash"] = json!("0xnothex");
        let mut wrong_binding = vault_route_report();
        wrong_binding["route_binding"] = json!(ROUTE_HEX96);
        let mut epoch_mismatch = vault_route_report();
        epoch_mismatch["governance_route_epoch"] = json!(4);
        let mut activation_mismatch = vault_route_report();
        activation_mismatch["governance_activation_height"] = json!(101);
        let mut zero_vault = vault_route_report();
        zero_vault["profile"]["vault_address"] = json!("0x0000000000000000000000000000000000000000");
        let mut tier_mismatch = vault_route_report();
        tier_mismatch["profile"]["evidence_tier"] =
            json!(postfiat_types::VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN);

        for (report, field) in [
            (expired, "profile.expires_at_height"),
            (not_yet_active, "profile.activation_height"),
            (zero_epoch, "route_epoch"),
            (wrong_trust_class, "route_trust_class"),
            (inactive, "active"),
            (bad_profile_hash, "profile_hash"),
            (wrong_binding, "route_binding"),
            (epoch_mismatch, "governance_route_epoch"),
            (activation_mismatch, "governance_activation_height"),
            (zero_vault, "profile.vault_address"),
            (tier_mismatch, "profile.evidence_tier"),
        ] {
            let response = success_response("route-1", &report, vec![]).expect("report response");
            let error = validate_health_response(&response, RpcResponseKind::VaultBridgeRoute)
                .expect_err("inconsistent route is rejected");
            assert!(
                error.to_string().contains(field),
                "expected the error to name `{field}`, got {error}"
            );
        }
    }


    fn exchange_account_tx_rows(address: &str, hex96: &str) -> Vec<Value> {
        vec![
            json!({
                "tx_id": hex96,
                "block_height": 1,
                "batch_kind": "transparent",
                "batch_id": hex96,
                "transaction_index": 0,
                "transaction_kind": PAYMENT_V2_TRANSACTION_KIND,
                "from": "pf-customer",
                "to": address,
                "amount": 10,
                "fee": 1,
                "sequence": 1,
                "memo_hash": hex96,
                "memo_count": 2,
                "memo_bytes": 16,
                "memos": [
                    {
                        "memo_type": "6465706f736974",
                        "memo_format": "",
                        "memo_data": "34323432",
                        "memo_type_text": "deposit",
                        "memo_data_text": "4242"
                    },
                    {"memo_type": "", "memo_format": "", "memo_data": "ff00"}
                ],
                "accepted": true,
                "receipt_code": "accepted"
            }),
            json!({
                "tx_id": "cd".repeat(48),
                "block_height": 2,
                "batch_kind": "shielded",
                "batch_id": hex96,
                "transaction_index": 0,
                "transaction_kind": "asset_orchard_private_egress_v1",
                "from": "asset-orchard-v1",
                "to": address,
                "amount": 900,
                "fee": 0,
                "sequence": 0,
                "asset_id": "10".repeat(48),
                "tx_role": "shielded_withdrawal",
                "accepted": true,
                "receipt_code": "accepted"
            }),
        ]
    }

    fn exchange_account_tx_response(address: &str, hex96: &str, rows: Vec<Value>) -> RpcResponse {
        success_response(
            "exchange-account-tx",
            &json!({
                "schema": "postfiat-account-tx-v1",
                "chain_id": "postfiat-local",
                "genesis_hash": hex96,
                "protocol_version": 1,
                "address": address,
                "from_height": null,
                "to_height": null,
                "scan_limit": 10,
                "scanned_block_count": 2,
                "archive_lookup_count": 2,
                "truncated": false,
                "row_count": rows.len(),
                "rows": rows
            }),
            vec![],
        )
        .expect("account tx response")
    }

    #[test]
    fn account_tx_rows_validate_fastpay_transfers_and_unwraps() {
        let id = "ab".repeat(48);
        let address = "pf-exchange";
        let validate = |row| {
            validate_response_kind(
                &exchange_account_tx_response(address, &id, vec![row]),
                RpcResponseKind::AccountTx,
            )
        };
        let mut transfer = exchange_account_tx_rows(address, &id).remove(0);
        transfer["batch_kind"] = json!("fastpay");
        transfer["transaction_kind"] = json!("owned_transfer_v3");
        transfer["tx_role"] = json!("fastpay_transfer");
        transfer["fill_index"] = json!(0);
        transfer["order_hash"] = json!(id);
        transfer["certificate_digest"] = json!("bc".repeat(48));
        transfer["fastpay_lock_id"] = json!(id);
        validate(transfer.clone()).expect("native transfer");
        for field in ["order_hash", "fastpay_lock_id", "certificate_digest"] {
            let mut malformed = transfer.clone();
            malformed[field] = json!("bad");
            assert!(validate(malformed).is_err(), "invalid {field}");
        }
        transfer["asset_id"] = json!("cd".repeat(48));
        transfer["from"] = json!(address);
        transfer["tx_role"] = json!("fastpay_self_transfer");
        validate(transfer.clone()).expect("issued self transfer");

        let mut unwrap = transfer.clone();
        unwrap["transaction_kind"] = json!("owned_unwrap_v3");
        unwrap["tx_role"] = json!("fastpay_unwrap");
        assert!(
            validate(unwrap.clone()).is_err(),
            "unwrap with output index"
        );
        unwrap.as_object_mut().unwrap().remove("fill_index");
        validate(unwrap.clone()).expect("issued unwrap");
        unwrap["tx_role"] = json!("fastpay_transfer");
        assert!(validate(unwrap).is_err());
        transfer["batch_kind"] = json!("transparent");
        assert!(validate(transfer).is_err());
        let mut wrong_kind = exchange_account_tx_rows(address, &id).remove(0);
        wrong_kind["batch_kind"] = json!("fastpay");
        assert!(validate(wrong_kind).is_err());
    }

    #[test]
    fn account_tx_rows_accept_memo_contents_and_shielded_withdrawal_credits() {
        let hex96 = "ab".repeat(48);
        let address = "pf-exchange";
        let rows = exchange_account_tx_rows(address, &hex96);
        validate_response_kind(
            &exchange_account_tx_response(address, &hex96, rows.clone()),
            RpcResponseKind::AccountTx,
        )
        .expect("memo and shielded withdrawal rows validate");

        let mut memo_on_transfer = rows[0].clone();
        memo_on_transfer["transaction_kind"] = json!(TRANSPARENT_TRANSFER_KIND);
        let mut memo_count_mismatch = rows[0].clone();
        memo_count_mismatch["memo_count"] = json!(3);
        let mut uppercase_memo = rows[0].clone();
        uppercase_memo["memos"][0]["memo_data"] = json!("ABCD");
        let mut shielded_without_role = rows[1].clone();
        shielded_without_role
            .as_object_mut()
            .expect("row object")
            .remove("tx_role");
        let mut shielded_transfer = rows[1].clone();
        shielded_transfer["transaction_kind"] = json!(TRANSPARENT_TRANSFER_KIND);
        let mut transparent_withdrawal = rows[1].clone();
        transparent_withdrawal["batch_kind"] = json!("transparent");
        let mut governance_row = rows[1].clone();
        governance_row["batch_kind"] = json!("governance");
        let mut native_withdrawal_with_asset = rows[1].clone();
        native_withdrawal_with_asset["transaction_kind"] = json!("orchard_withdraw_v1");
        native_withdrawal_with_asset["from"] = json!("orchard-v1");
        for (row, field) in [
            (memo_on_transfer, "memos"),
            (memo_count_mismatch, "memos"),
            (uppercase_memo, "memo_data"),
            (shielded_without_role, "tx_role"),
            (shielded_transfer, "transaction_kind"),
            (transparent_withdrawal, "transaction_kind"),
            (governance_row, "batch_kind"),
            (native_withdrawal_with_asset, "asset_id"),
        ] {
            let error = validate_response_kind(
                &exchange_account_tx_response(address, &hex96, vec![row]),
                RpcResponseKind::AccountTx,
            )
            .expect_err("invalid exchange row is rejected");
            assert!(
                error.to_string().contains(field),
                "expected the error to name `{field}`, got {error}"
            );
        }
    }

    #[test]
    fn issued_payment_v2_history_accepts_signed_memo_contents() {
        let hex96 = "ab".repeat(48);
        let address = "pf-exchange";
        let mut row = exchange_account_tx_rows(address, &hex96).remove(0);
        row["transaction_kind"] = json!(postfiat_types::ISSUED_PAYMENT_V2_TRANSACTION_KIND);
        row["asset_id"] = json!("10".repeat(48));
        validate_response_kind(
            &exchange_account_tx_response(address, &hex96, vec![row]),
            RpcResponseKind::AccountTx,
        ).expect("issued-asset deposit memos validate");
    }

    #[test]
    fn tx_transaction_rows_must_belong_to_the_finality_transaction() {
        let hex96 = "ab".repeat(48);
        let tx_id = hex96.clone();
        let finality = |transaction_rows: Vec<Value>| {
            success_response(
                "exchange-tx",
                &json!({
                    "schema": "postfiat-tx-finality-v1",
                    "proof_id": hex96,
                    "chain_id": "postfiat-local",
                    "genesis_hash": hex96,
                    "protocol_version": 1,
                    "tx_id": tx_id,
                    "confirmed": true,
                    "verification_mode": "selected-block-hot-path",
                    "receipt": {
                        "tx_id": tx_id,
                        "accepted": true,
                        "code": "accepted",
                        "message": "payment applied"
                    },
                    "receipt_index": 0,
                    "receipt_count": 1,
                    "block": {
                        "header": {
                            "height": 1,
                            "parent_hash": "genesis",
                            "batch_kind": "transparent",
                            "batch_id": hex96,
                            "block_hash": hex96,
                            "state_root": hex96,
                            "receipt_count": 1,
                            "certificate_id": hex96,
                            "certificate": valid_block_certificate(&hex96)
                        },
                        "receipt_ids": [tx_id]
                    },
                    "block_log_verified": false,
                    "block_count": 1,
                    "tip_hash": hex96,
                    "tip_state_root": hex96,
                    "transaction_rows": transaction_rows
                }),
                vec![],
            )
            .expect("tx response")
        };
        let payment_row = exchange_account_tx_rows("pf-exchange", &hex96)[0].clone();
        validate_response_kind(&finality(vec![payment_row.clone()]), RpcResponseKind::Tx)
            .expect("tx with its own memo row validates");
        validate_response_kind(&finality(Vec::new()), RpcResponseKind::Tx)
            .expect("tx without rows validates");

        let mut other_tx = payment_row.clone();
        other_tx["tx_id"] = json!("cd".repeat(48));
        let mut other_block = payment_row;
        other_block["block_height"] = json!(2);
        for row in [other_tx, other_block] {
            let error = validate_response_kind(&finality(vec![row]), RpcResponseKind::Tx)
                .expect_err("foreign transaction row is rejected");
            assert!(error.to_string().contains("transaction_rows"), "{error}");
        }
    }

    #[test]
    fn native_wallet_default_fee_limit() {
        let backup = wallet_backup_from_master_seed("fixture", "51".repeat(32), 0).unwrap();
        let fields = WalletSignTransferFields {
            chain_id: "fixture".into(), genesis_hash: "ab".repeat(48), protocol_version: 1,
            to: format!("pf{}", "12".repeat(20)), amount: 1, fee: 100_001, sequence: 1,
        };
        assert!(wallet_sign_transfer_from_fields(&backup, fields).err()
            .is_some_and(|e| e.to_string().contains("Fee exceeds wallet limit")));
    }

    #[test]
    fn r2_r5_r22_wallet_restores_v1_backup_and_round_trips_both_transfer_scheme_fields() {
        let backup = wallet_backup_from_master_seed("postfiat-local", "51".repeat(32), 2).unwrap();
        let encoded = serde_json::to_vec(&backup).unwrap();
        let mut restored: WalletBackupFile = serde_json::from_slice(&encoded).unwrap();
        let legacy = derive_wallet_key_pair(&restored).unwrap();
        let fields = WalletSignTransferFields {
            chain_id: restored.chain_id.clone(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            to: format!("pf{}", "12".repeat(20)),
            amount: 1,
            fee: 100,
            sequence: 1,
        };
        let signed = wallet_sign_transfer_from_fields(&restored, fields.clone()).unwrap();
        let envelope: SignedTransfer =
            serde_json::from_slice(&serde_json::to_vec(&signed).unwrap()).unwrap();
        assert_eq!(envelope, signed);
        assert_eq!(envelope.algorithm_id, restored.algorithm_id);
        assert_eq!(
            envelope.algorithm_id,
            envelope.unsigned.signature_algorithm_id
        );
        assert_eq!(
            envelope.public_key_hex,
            crypto_bytes_to_hex(&legacy.public_key)
        );
        assert_eq!(
            envelope.unsigned.from,
            address_from_public_key(&legacy.public_key)
        );
        let signature = crypto_hex_to_bytes(&envelope.signature_hex).unwrap();
        assert!(ml_dsa_65_verify(
            &legacy.public_key,
            &envelope.unsigned.signing_bytes(),
            &signature
        ));
        assert_wallet_context_binding(&envelope.public_key_hex, &envelope.signature_hex, &envelope.unsigned.signing_bytes());
        restored.algorithm_id = "SLH-DSA-SHA2-256s".into();
        assert!(wallet_sign_transfer_from_fields(&restored, fields).is_err());
    }

    fn assert_wallet_context_binding(pk: &str, sig: &str, message: &[u8]) {
        use postfiat_crypto_provider::{
            signature, SignatureError, SignatureScheme, BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
            TX_SIGNATURE_CONTEXT,
        };
        let scheme = SignatureScheme::MlDsa65;
        let key = crypto_hex_to_bytes(pk).unwrap();
        let signature = crypto_hex_to_bytes(sig).unwrap();
        signature::verify(scheme, &key, TX_SIGNATURE_CONTEXT, message, &signature).unwrap();
        assert_eq!(
            signature::verify(
                scheme,
                &key,
                BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                message,
                &signature
            ),
            Err(SignatureError::VerificationFailed { scheme })
        );
    }

    #[test]
    fn v1_backup_pins_identity_and_signing_to_ml_dsa_65() {
        let mut backup = wallet_backup_from_master_seed("postfiat-local", "51".repeat(32), 2).unwrap();
        assert_eq!(backup.algorithm_id, ML_DSA_65_ALGORITHM);
        let identity = wallet_identity_from_backup(&backup).unwrap();
        let key = derive_wallet_key_pair(&backup).unwrap();
        assert_eq!(
            identity.public_key_hex,
            crypto_bytes_to_hex(&key.public_key)
        );
        assert_eq!(identity.address, address_from_public_key(&key.public_key));
        let fields = WalletSignPaymentV2Fields {
            chain_id: backup.chain_id.clone(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            to: format!("pf{}", "12".repeat(20)),
            amount: 1,
            fee: 100,
            sequence: 1,
            memos: vec![],
        };
        let payment = wallet_sign_payment_v2_from_fields(&backup, fields.clone()).unwrap();
        assert_eq!(payment.public_key_hex, identity.public_key_hex);
        assert_eq!(payment.algorithm_id, identity.algorithm_id);
        assert_eq!(payment.unsigned.signature_algorithm_id, ML_DSA_65_ALGORITHM);
        assert_wallet_context_binding(
            &payment.public_key_hex,
            &payment.signature_hex,
            &payment.unsigned.signing_bytes(),
        );
        // The current constructor exports a checksummed child. Recreate
        // the original master-seed backup and verify the same identity.
        let mut child = backup.clone();
        backup.schema = "postfiat-wallet-backup-v1".into();
        backup.master_seed_hex = "51".repeat(32);
        backup.child_seed.clear();
        backup.checksum.clear();
        assert_eq!(
            wallet_identity_from_backup(&backup).unwrap().address,
            identity.address
        );
        let legacy = wallet_sign_payment_v2_from_fields(&backup, fields.clone()).unwrap();
        assert_eq!(legacy.public_key_hex, identity.public_key_hex);
        assert_wallet_context_binding(
            &legacy.public_key_hex,
            &legacy.signature_hex,
            &legacy.unsigned.signing_bytes(),
        );
        for foreign in ["ML-DSA-87", "SLH-DSA-SHA2-256s", "unknown"] {
            child.algorithm_id = foreign.into();
            assert_eq!(
                wallet_identity_from_backup(&child).unwrap_err().to_string(),
                "invalid wallet child or backup checksum"
            );
            assert_eq!(
                wallet_sign_payment_v2_from_fields(&child, fields.clone())
                    .unwrap_err()
                    .to_string(),
                "invalid wallet child or backup checksum"
            );
            backup.algorithm_id = foreign.into();
            let expected = format!("wallet backup uses unsupported algorithm `{foreign}`");
            assert_eq!(
                derive_wallet_key_pair(&child).unwrap_err().to_string(),
                expected
            );
            assert_eq!(
                derive_wallet_key_pair(&backup).unwrap_err().to_string(),
                expected
            );
            assert_eq!(
                wallet_identity_from_backup(&backup)
                    .unwrap_err()
                    .to_string(),
                expected
            );
            assert_eq!(
                wallet_sign_payment_v2_from_fields(&backup, fields.clone())
                    .unwrap_err()
                    .to_string(),
                expected
            );
        }
    }

    #[test]
    fn v1_backup_debug_redacts_secret_fields() {
        let backup = wallet_backup_from_master_seed("postfiat-local", "51".repeat(32), 2).unwrap();
        let key = derive_wallet_key_pair(&backup).unwrap();
        fn wipes_on_drop(_: &impl zeroize::ZeroizeOnDrop) {}
        wipes_on_drop(&backup);
        wipes_on_drop(&key);
        assert!(!format!("{backup:?}").contains(&backup.child_seed));
        assert!(!format!("{key:?}").contains(&format!("{:?}", &key.private_key[..])));
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn validators_v2_binds_the_public_record_to_its_voting_slot() {
        use postfiat_types::validator_profile::{ACTIVE, EMERGENCY};
        for scheme in [ACTIVE, EMERGENCY] {
            let active = "ab".repeat(ACTIVE.public_key_len());
            let emergency = "cd".repeat(EMERGENCY.public_key_len());
            let public = if scheme == ACTIVE { &active } else { &emergency };
            let mut result = json!({
                "schema": "postfiat-validators-v2", "epoch": 1, "vote_scheme": scheme.algorithm_id(),
                "chain_id": "local", "genesis_hash": "a".repeat(96), "protocol_version": 1,
                "validator_count": 1, "registry_root": "b".repeat(96), "committee_root": "c".repeat(96),
                "source_file": "validator_registry.json",
                "validators": [{"node_id": "validator-0", "algorithm_id": scheme.algorithm_id(), "public_key_hex": public}],
                "bindings": [{"validator_id": "validator-0", "vote_key": active, "emergency_key": emergency,
                    "link_key": "ef".repeat(EMERGENCY.public_key_len())}]
            });
            validate_validators_result(&result).unwrap();
            result["schema"] = "postfiat-validators-v1".into();
            assert!(validate_validators_result(&result).is_err());
        }
    }
