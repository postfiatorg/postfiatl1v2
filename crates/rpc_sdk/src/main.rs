use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::Write;
use std::process;

use zeroize::Zeroizing;

use postfiat_rpc_sdk::{
    account_escrows_request, account_nfts_request, account_offers_request, account_request,
    account_tx_index_status_request, account_tx_request, apply_batch_request,
    apply_bridge_batch_request, apply_shield_batch_request, archive_window_request,
    atomic_settlement_template_request, atomic_swap_fee_quote_request,
    atomic_swap_transaction_tx_id, batch_archive_request, blocks_request_from_height,
    book_offers_request, bridge_batch_domain_request, bridge_batch_pause_request,
    bridge_batch_resume_request, bridge_batch_transfer_request, bridge_status_request,
    decode_atomic_swap_fee_quote_summary, decode_atomic_swap_finality_summary_at,
    decode_atomic_swap_mempool_submit_entry, decode_transfer_fee_quote_summary,
    decode_tx_finality_summary_at, escrow_fee_quote_request, escrow_info_request,
    fastlane_asset_control_apply_request, fastlane_asset_control_catch_up_request,
    fastlane_asset_control_prepare_request, fastlane_asset_control_preview_request,
    fastlane_exit_request, fastswap_apply_request, fastswap_cancel_apply_request,
    fastswap_capabilities_request, fastswap_catch_up_request, fastswap_checkpoint_status_request,
    fastswap_commit_request, fastswap_commit_round_request, fastswap_effects_request,
    fastswap_new_round_vote_request, fastswap_objects_request, fastswap_policy_by_hash_request,
    fastswap_policy_by_pair_request, fastswap_precommit_request, fastswap_prepare_request,
    fastswap_preview_request, fastswap_propose_round_request, fastswap_status_request,
    fastswap_votes_request, fee_request, issuer_nfts_request, ledger_request, manifests_request,
    market_ops_status_request, mempool_batch_request, mempool_status_request,
    mempool_submit_fastlane_primary_finality_request, mempool_submit_fastlane_primary_request,
    mempool_submit_signed_atomic_swap_transaction_finality_request,
    mempool_submit_signed_atomic_swap_transaction_json_request,
    mempool_submit_signed_escrow_transaction_json_request,
    mempool_submit_signed_offer_transaction_json_request,
    mempool_submit_signed_payment_v2_json_request, mempool_submit_signed_transfer_json_request,
    mempool_submit_signed_transfer_request, mempool_submit_transfer_request, metrics_request,
    nav_reserve_proof_status_request, navcoin_bridge_claims_request,
    navcoin_bridge_packet_preflight_request, navcoin_bridge_packet_request,
    navcoin_bridge_receipt_replay_request, navcoin_bridge_routes_request,
    navcoin_bridge_supply_status_request, nft_info_request, offer_fee_quote_request,
    offer_info_request, owned_certificate_request, owned_objects_request,
    owned_recovery_capabilities_request, owned_recovery_status_request, parse_fastswap_phase,
    read_request_file, read_response_file, receipts_request, server_info_request,
    shield_batch_migrate_request, shield_batch_mint_request,
    shield_batch_orchard_deposit_json_request, shield_batch_orchard_deposit_request,
    shield_batch_orchard_request, shield_batch_orchard_withdraw_request,
    shield_batch_spend_request, shield_batch_swap_json_request,
    shield_batch_swap_json_request_for_height, shield_batch_swap_request, shield_disclose_request,
    shield_scan_request, shield_turnstile_request, status_request, transfer_fee_quote_request,
    tx_request_with_audit, validate_archive_window_response_at, validate_blocks_response_at,
    validate_ledger_response_at, validate_local_keys_request,
    validate_market_ops_status_response_for_request, validate_owned_certificate_response,
    validate_owned_objects_response_for_profile, validate_owned_recovery_status_response,
    validate_request_file_for_profile, validate_response_file, validate_response_kind_with_context,
    validate_shield_batch_swap_response_for_height, validators_request_at,
    vault_bridge_route_request, vault_bridge_status_request, verify_blocks_request,
    verify_bridge_request, verify_mempool_request, verify_shielded_request, verify_state_request,
    wallet_backup_from_master_seed, wallet_dual_sign_fastswap_intent_with_fee_limit,
    wallet_fastpay_transfer_certificate_digest_v3, wallet_fastpay_transfer_lock_id_v1,
    wallet_fastpay_unwrap_certificate_digest_v3, wallet_fastpay_unwrap_lock_id_v1,
    wallet_identity_from_backup, wallet_sign_asset_transaction_from_quote_with_fee_limit,
    wallet_sign_atomic_swap_from_quote_with_fee_limit,
    wallet_sign_escrow_transaction_from_quote_with_fee_limit,
    wallet_sign_fast_asset_control_command, wallet_sign_fastlane_deposit_with_fee_limit,
    wallet_sign_nft_transaction_from_quote_with_fee_limit,
    wallet_sign_offer_transaction_for_request_with_fee_limit,
    wallet_sign_owned_deposit_with_fee_limit, wallet_sign_owned_transfer_order_v3_with_fee_limit,
    wallet_sign_owned_transfer_order_with_fee_limit,
    wallet_sign_owned_unwrap_order_v3_with_fee_limit,
    wallet_sign_owned_unwrap_order_with_fee_limit,
    wallet_sign_payment_v2_from_fields_with_fee_limit,
    wallet_sign_transfer_from_quote_with_fee_limit, wallet_verify_fastpay_apply_ack_v1,
    write_request_file_for_profile, BatchArchiveValidationContext, BridgeBatchDomainParams,
    BridgeBatchTransferParams, FinalityCommitteeAtHeight, MarketOpsStatusParams,
    NavcoinBridgeClaimsParams, NavcoinBridgePacketParams, NavcoinBridgePacketPreflightParams,
    NavcoinBridgeReceiptReplayParams, NavcoinBridgeSupplyStatusParams, OwnedCertificateSelector,
    OwnedObjectsParams, OwnedRecoveryStatusParams, RpcRequest, RpcRequestKind, RpcResponseKind,
    VaultBridgeStatusParams, WalletBackupFile, WalletSignPaymentV2Fields, METHOD_ACCOUNT,
    METHOD_ACCOUNT_ESCROWS, METHOD_ACCOUNT_NFTS, METHOD_ACCOUNT_OFFERS, METHOD_ACCOUNT_TX,
    METHOD_ACCOUNT_TX_INDEX_STATUS, METHOD_APPLY_BATCH, METHOD_APPLY_BRIDGE_BATCH,
    METHOD_APPLY_SHIELD_BATCH, METHOD_ARCHIVE_WINDOW, METHOD_ASSET_FEE_QUOTE,
    METHOD_ATOMIC_SETTLEMENT_TEMPLATE, METHOD_ATOMIC_SWAP_FEE_QUOTE, METHOD_BATCH_ARCHIVE,
    METHOD_BLOCKS, METHOD_BOOK_OFFERS, METHOD_BRIDGE_BATCH_DOMAIN, METHOD_BRIDGE_BATCH_PAUSE,
    METHOD_BRIDGE_BATCH_RESUME, METHOD_BRIDGE_BATCH_TRANSFER, METHOD_BRIDGE_STATUS,
    METHOD_ESCROW_FEE_QUOTE, METHOD_ESCROW_INFO, METHOD_FASTLANE_ASSET_CONTROL_APPLY,
    METHOD_FASTLANE_ASSET_CONTROL_CATCH_UP, METHOD_FASTLANE_ASSET_CONTROL_PREPARE,
    METHOD_FASTLANE_ASSET_CONTROL_PREVIEW, METHOD_FASTLANE_EXIT, METHOD_FASTSWAP_APPLY,
    METHOD_FASTSWAP_CANCEL_APPLY, METHOD_FASTSWAP_CAPABILITIES, METHOD_FASTSWAP_CATCH_UP,
    METHOD_FASTSWAP_CHECKPOINT_STATUS, METHOD_FASTSWAP_COMMIT, METHOD_FASTSWAP_COMMIT_ROUND,
    METHOD_FASTSWAP_EFFECTS, METHOD_FASTSWAP_NEW_ROUND_VOTE, METHOD_FASTSWAP_OBJECTS,
    METHOD_FASTSWAP_POLICY, METHOD_FASTSWAP_PRECOMMIT, METHOD_FASTSWAP_PREPARE,
    METHOD_FASTSWAP_PREVIEW, METHOD_FASTSWAP_PROPOSE_ROUND, METHOD_FASTSWAP_STATUS,
    METHOD_FASTSWAP_VOTES, METHOD_FEE, METHOD_ISSUER_NFTS, METHOD_LEDGER, METHOD_MANIFESTS,
    METHOD_MARKET_OPS_STATUS, METHOD_MEMPOOL_BATCH, METHOD_MEMPOOL_STATUS,
    METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY, METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY_FINALITY,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ASSET_TRANSACTION,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION_FINALITY,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ESCROW_TRANSACTION, METHOD_MEMPOOL_SUBMIT_SIGNED_NFT_TRANSACTION,
    METHOD_MEMPOOL_SUBMIT_SIGNED_OFFER_TRANSACTION, METHOD_MEMPOOL_SUBMIT_SIGNED_PAYMENT_V2,
    METHOD_MEMPOOL_SUBMIT_SIGNED_TRANSFER, METHOD_MEMPOOL_SUBMIT_TRANSFER, METHOD_METRICS,
    METHOD_NAVCOIN_BRIDGE_CLAIMS, METHOD_NAVCOIN_BRIDGE_PACKET,
    METHOD_NAVCOIN_BRIDGE_PACKET_PREFLIGHT, METHOD_NAVCOIN_BRIDGE_RECEIPT_REPLAY,
    METHOD_NAVCOIN_BRIDGE_ROUTES, METHOD_NAVCOIN_BRIDGE_SUPPLY_STATUS,
    METHOD_NAV_RESERVE_PROOF_STATUS, METHOD_NFT_FEE_QUOTE, METHOD_NFT_INFO, METHOD_OFFER_FEE_QUOTE,
    METHOD_OFFER_INFO, METHOD_OWNED_CERTIFICATE, METHOD_OWNED_OBJECTS,
    METHOD_OWNED_RECOVERY_CAPABILITIES, METHOD_OWNED_RECOVERY_STATUS, METHOD_RECEIPTS,
    METHOD_SERVER_INFO, METHOD_SHIELD_BATCH_MIGRATE, METHOD_SHIELD_BATCH_MINT,
    METHOD_SHIELD_BATCH_ORCHARD, METHOD_SHIELD_BATCH_ORCHARD_DEPOSIT,
    METHOD_SHIELD_BATCH_ORCHARD_WITHDRAW, METHOD_SHIELD_BATCH_SPEND, METHOD_SHIELD_BATCH_SWAP,
    METHOD_SHIELD_DISCLOSE, METHOD_SHIELD_SCAN, METHOD_SHIELD_TURNSTILE, METHOD_STATUS,
    METHOD_TRANSFER_FEE_QUOTE, METHOD_TX, METHOD_VALIDATE_LOCAL_KEYS, METHOD_VALIDATORS,
    METHOD_VAULT_BRIDGE_ROUTE, METHOD_VAULT_BRIDGE_STATUS, METHOD_VERIFY_BLOCKS,
    METHOD_VERIFY_BRIDGE, METHOD_VERIFY_MEMPOOL, METHOD_VERIFY_SHIELDED, METHOD_VERIFY_STATE,
    OFFER_QUOTE_REQUEST_REQUIRED,
};
use postfiat_types::PaymentMemo;

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        print_usage();
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let Some(command) = args.first().map(String::as_str) else {
        return Err("missing command".to_string());
    };
    let flags = &args[1..];
    match command {
        "request" => write_request(flags),
        "validate-request" => validate_request(flags),
        "validate-response" => validate_response(flags),
        "wallet-backup" => write_wallet_backup(flags),
        "wallet-identity" => write_wallet_identity(flags),
        "wallet-sign-quote" => write_wallet_signed_quote(flags),
        "wallet-sign-payment-v2" => write_wallet_signed_payment_v2(flags),
        "wallet-sign-asset-transaction" => write_wallet_signed_asset_transaction(flags),
        "wallet-sign-escrow-transaction" => write_wallet_signed_escrow_transaction(flags),
        "wallet-sign-nft-transaction" => write_wallet_signed_nft_transaction(flags),
        "wallet-sign-offer-transaction" => write_wallet_signed_offer_transaction(flags),
        "wallet-sign-atomic-swap" => write_wallet_signed_atomic_swap(flags),
        "wallet-sign-fastswap-intent" => write_wallet_signed_fastswap_intent(flags),
        "wallet-sign-fastlane-deposit" => write_wallet_signed_fastlane_deposit(flags),
        "wallet-sign-owned-deposit" => write_wallet_signed_owned_deposit(flags),
        "wallet-sign-fastlane-asset-control" => write_wallet_signed_fast_asset_control(flags),
        "atomic-swap-tx-id" => write_atomic_swap_tx_id(flags),
        "wallet-sign-owned-transfer" => write_wallet_signed_owned_transfer(flags),
        "wallet-sign-owned-unwrap" => write_wallet_signed_owned_unwrap(flags),
        "wallet-sign-owned-transfer-v3" => write_wallet_signed_owned_transfer_v3(flags),
        "wallet-sign-owned-unwrap-v3" => write_wallet_signed_owned_unwrap_v3(flags),
        "wallet-verify-fastpay-apply-v3" => write_verified_fastpay_apply_v3(flags),
        "help" | "--help" | "-h" => {
            print_usage();
            Ok(())
        }
        other => Err(format!("unknown command `{other}`")),
    }
}

#[cfg(test)]
use postfiat_rpc_sdk::write_request_file;

fn root_accounts_flag(flags: &[String]) -> Result<bool, String> {
    let requested = has_flag(flags, "--root-accounts");
    if requested && !cfg!(feature = "new-devnet-accounts") {
        return Err("--root-accounts requires a build with new-devnet-accounts".into());
    }
    Ok(requested)
}

fn write_request(flags: &[String]) -> Result<(), String> {
    let root_accounts = root_accounts_flag(flags)?;
    let id = flag_value(flags, "--id").unwrap_or("local-1");
    let method = flag_value(flags, "--method").ok_or("missing --method")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let request = match method {
        METHOD_STATUS => status_request(id),
        METHOD_SERVER_INFO => server_info_request(id),
        METHOD_METRICS => metrics_request(id),
        METHOD_LEDGER => ledger_request(id, optional_usize_flag(flags, "--limit")?),
        METHOD_VERIFY_STATE => verify_state_request(id),
        METHOD_VERIFY_BLOCKS => verify_blocks_request(id),
        METHOD_VERIFY_BRIDGE => verify_bridge_request(id),
        METHOD_VERIFY_MEMPOOL => verify_mempool_request(id),
        METHOD_VERIFY_SHIELDED => verify_shielded_request(id),
        METHOD_VALIDATE_LOCAL_KEYS => {
            let validators = flag_value(flags, "--validators")
                .unwrap_or("4")
                .parse::<u32>()
                .map_err(|_| "--validators must be a u32".to_string())?;
            validate_local_keys_request(id, validators)
        }
        METHOD_ACCOUNT => {
            let address = flag_value(flags, "--address").ok_or("missing --address")?;
            account_request(id, address)
        }
        METHOD_ACCOUNT_TX_INDEX_STATUS => account_tx_index_status_request(id),
        METHOD_NAV_RESERVE_PROOF_STATUS => nav_reserve_proof_status_request(
            id,
            flag_value(flags, "--asset-id").ok_or("missing --asset-id")?,
        ),
        METHOD_VAULT_BRIDGE_ROUTE => vault_bridge_route_request(
            id,
            flag_value(flags, "--asset-id").ok_or("missing --asset-id")?,
        ),
        METHOD_ACCOUNT_TX => {
            let address = flag_value(flags, "--address").ok_or("missing --address")?;
            account_tx_request(
                id,
                address,
                optional_u64_flag(flags, "--from-height")?,
                optional_u64_flag(flags, "--to-height")?,
                optional_usize_flag(flags, "--limit")?,
            )
        }
        METHOD_FEE => fee_request(id),
        METHOD_TRANSFER_FEE_QUOTE => {
            let from = flag_value(flags, "--from").ok_or("missing --from")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = u64_flag(flags, "--amount")?;
            let mut request = transfer_fee_quote_request(
                id,
                from,
                to,
                amount,
                optional_u64_flag(flags, "--sequence")?,
            );
            for (param, flag) in [
                ("memo_type", "--memo-type"),
                ("memo_format", "--memo-format"),
                ("memo_data", "--memo-data"),
            ] {
                if let Some(value) = flag_value(flags, flag) {
                    request = request
                        .with_param(param, value)
                        .map_err(|error| format!("request serialization failed: {error}"))?;
                }
            }
            request
        }
        METHOD_ATOMIC_SWAP_FEE_QUOTE => atomic_swap_fee_quote_request(
            id,
            flag_value(flags, "--rfq-hash").ok_or("missing --rfq-hash")?,
            flag_value(flags, "--market-envelope-hash").ok_or("missing --market-envelope-hash")?,
            u64_flag(flags, "--nav-epoch")?,
            u64_flag(flags, "--expires-at-height")?,
            flag_value(flags, "--swap-nonce").ok_or("missing --swap-nonce")?,
            flag_value(flags, "--leg-0-owner").ok_or("missing --leg-0-owner")?,
            flag_value(flags, "--leg-0-recipient").ok_or("missing --leg-0-recipient")?,
            flag_value(flags, "--leg-0-issuer").ok_or("missing --leg-0-issuer")?,
            flag_value(flags, "--leg-0-asset-id").ok_or("missing --leg-0-asset-id")?,
            u64_flag(flags, "--leg-0-amount")?,
            flag_value(flags, "--leg-1-owner").ok_or("missing --leg-1-owner")?,
            flag_value(flags, "--leg-1-recipient").ok_or("missing --leg-1-recipient")?,
            flag_value(flags, "--leg-1-issuer").ok_or("missing --leg-1-issuer")?,
            flag_value(flags, "--leg-1-asset-id").ok_or("missing --leg-1-asset-id")?,
            u64_flag(flags, "--leg-1-amount")?,
        ),
        METHOD_NFT_FEE_QUOTE => postfiat_rpc_sdk::nft_fee_quote_request(
            id,
            flag_value(flags, "--source").ok_or("missing --source")?,
            flag_value(flags, "--operation-json").ok_or("missing --operation-json")?,
            optional_u64_flag(flags, "--sequence")?,
        ),
        METHOD_ASSET_FEE_QUOTE => postfiat_rpc_sdk::asset_fee_quote_request(
            id,
            flag_value(flags, "--source").ok_or("missing --source")?,
            flag_value(flags, "--operation-json").ok_or("missing --operation-json")?,
            optional_u64_flag(flags, "--sequence")?,
        ),
        METHOD_ESCROW_FEE_QUOTE => {
            let source = flag_value(flags, "--source").ok_or("missing --source")?;
            let operation_json =
                flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
            escrow_fee_quote_request(
                id,
                source,
                operation_json,
                optional_u64_flag(flags, "--sequence")?,
            )
        }
        METHOD_OFFER_FEE_QUOTE => {
            let source = flag_value(flags, "--source").ok_or("missing --source")?;
            let operation_json =
                flag_value(flags, "--operation-json").ok_or("missing --operation-json")?;
            offer_fee_quote_request(
                id,
                source,
                operation_json,
                optional_u64_flag(flags, "--sequence")?,
            )
        }
        METHOD_ATOMIC_SETTLEMENT_TEMPLATE => atomic_settlement_template_request(
            id,
            flag_value(flags, "--left-owner").ok_or("missing --left-owner")?,
            flag_value(flags, "--left-recipient").ok_or("missing --left-recipient")?,
            flag_value(flags, "--left-asset-id").ok_or("missing --left-asset-id")?,
            u64_flag(flags, "--left-amount")?,
            flag_value(flags, "--right-owner").ok_or("missing --right-owner")?,
            flag_value(flags, "--right-recipient").ok_or("missing --right-recipient")?,
            flag_value(flags, "--right-asset-id").ok_or("missing --right-asset-id")?,
            u64_flag(flags, "--right-amount")?,
            flag_value(flags, "--condition").ok_or("missing --condition")?,
            optional_u64_flag(flags, "--finish-after")?.unwrap_or(0),
            u64_flag(flags, "--cancel-after")?,
            optional_u64_flag(flags, "--left-sequence")?,
            optional_u64_flag(flags, "--right-sequence")?,
        ),
        METHOD_OFFER_INFO => {
            let offer_id = flag_value(flags, "--offer-id").ok_or("missing --offer-id")?;
            offer_info_request(id, offer_id)
        }
        METHOD_ACCOUNT_OFFERS => {
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            account_offers_request(
                id,
                account,
                flag_value(flags, "--state"),
                optional_usize_flag(flags, "--limit")?,
            )
        }
        METHOD_BOOK_OFFERS => {
            let taker_gets_asset_id = flag_value(flags, "--taker-gets-asset-id")
                .ok_or("missing --taker-gets-asset-id")?;
            let taker_pays_asset_id = flag_value(flags, "--taker-pays-asset-id")
                .ok_or("missing --taker-pays-asset-id")?;
            book_offers_request(
                id,
                taker_gets_asset_id,
                taker_pays_asset_id,
                optional_usize_flag(flags, "--limit")?,
            )
        }
        METHOD_ESCROW_INFO => {
            let escrow_id = flag_value(flags, "--escrow-id").ok_or("missing --escrow-id")?;
            escrow_info_request(id, escrow_id)
        }
        METHOD_ACCOUNT_ESCROWS => {
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            account_escrows_request(
                id,
                account,
                flag_value(flags, "--role"),
                flag_value(flags, "--state"),
                optional_usize_flag(flags, "--limit")?,
            )
        }
        METHOD_NFT_INFO => {
            let nft_id = flag_value(flags, "--nft-id").ok_or("missing --nft-id")?;
            nft_info_request(id, nft_id)
        }
        METHOD_ACCOUNT_NFTS => {
            let account = flag_value(flags, "--account").ok_or("missing --account")?;
            account_nfts_request(
                id,
                account,
                Some(has_flag(flags, "--include-burned")),
                optional_usize_flag(flags, "--limit")?,
            )
        }
        METHOD_ISSUER_NFTS => {
            let issuer = flag_value(flags, "--issuer").ok_or("missing --issuer")?;
            issuer_nfts_request(
                id,
                issuer,
                flag_value(flags, "--collection-id"),
                Some(has_flag(flags, "--include-burned")),
                optional_usize_flag(flags, "--limit")?,
            )
        }
        METHOD_RECEIPTS => receipts_request(
            id,
            flag_value(flags, "--tx-id"),
            optional_usize_flag(flags, "--limit")?,
        ),
        METHOD_TX => {
            let tx_id = flag_value(flags, "--tx-id").ok_or("missing --tx-id")?;
            tx_request_with_audit(id, tx_id, has_flag(flags, "--audit-block-log"))
        }
        METHOD_BLOCKS => blocks_request_from_height(
            id,
            optional_u64_flag(flags, "--from-height")?,
            optional_usize_flag(flags, "--limit")?,
        ),
        METHOD_VALIDATORS => validators_request_at(id, optional_u64_flag(flags, "--height")?),
        METHOD_MANIFESTS => manifests_request(id),
        METHOD_BATCH_ARCHIVE => batch_archive_request(
            id,
            flag_value(flags, "--batch-kind"),
            flag_value(flags, "--batch-id"),
            optional_usize_flag(flags, "--limit")?,
        ),
        METHOD_ARCHIVE_WINDOW => archive_window_request(
            id,
            u64_flag(flags, "--from-height")?,
            u64_flag(flags, "--to-height")?,
            flag_value(flags, "--archive-uri"),
        ),
        METHOD_MEMPOOL_SUBMIT_TRANSFER => {
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = u64_flag(flags, "--amount")?;
            mempool_submit_transfer_request(id, to, amount, flag_value(flags, "--key-file"))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_TRANSFER => {
            match (
                flag_value(flags, "--transfer-file"),
                flag_value(flags, "--signed-transfer-json"),
                flag_value(flags, "--signed-transfer-json-file"),
            ) {
                (Some(transfer_file), None, None) => {
                    mempool_submit_signed_transfer_request(id, transfer_file)
                }
                (None, Some(signed_transfer_json), None) => {
                    mempool_submit_signed_transfer_json_request(id, signed_transfer_json)
                }
                (None, None, Some(signed_transfer_json_file)) => {
                    let signed_transfer_json = fs::read_to_string(signed_transfer_json_file)
                        .map_err(|error| {
                            format!(
                                "signed transfer JSON read failed at {signed_transfer_json_file}: {error}"
                            )
                        })?;
                    mempool_submit_signed_transfer_json_request(id, signed_transfer_json)
                }
                _ => {
                    return Err(
                        "use exactly one of --transfer-file, --signed-transfer-json, or --signed-transfer-json-file"
                            .to_string(),
                    );
                }
            }
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_PAYMENT_V2 => {
            match (
                flag_value(flags, "--signed-payment-v2-json"),
                flag_value(flags, "--signed-payment-v2-json-file"),
            ) {
                (Some(signed_payment_v2_json), None) => {
                    mempool_submit_signed_payment_v2_json_request(id, signed_payment_v2_json)
                }
                (None, Some(signed_payment_v2_json_file)) => {
                    let signed_payment_v2_json =
                        fs::read_to_string(signed_payment_v2_json_file).map_err(|error| {
                            format!(
                                "signed payment v2 JSON read failed at {signed_payment_v2_json_file}: {error}"
                            )
                        })?;
                    mempool_submit_signed_payment_v2_json_request(id, signed_payment_v2_json)
                }
                _ => {
                    return Err(
                        "use exactly one of --signed-payment-v2-json or --signed-payment-v2-json-file"
                            .to_string(),
                    );
                }
            }
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_ASSET_TRANSACTION => {
            let signed = required_json_input(
                flags,
                "--signed-asset-transaction-json",
                "--signed-asset-transaction-json-file",
                "signed asset transaction",
            )?;
            postfiat_rpc_sdk::mempool_submit_signed_asset_transaction_json_request(id, signed)
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_NFT_TRANSACTION => {
            let signed = required_json_input(
                flags,
                "--signed-nft-transaction-json",
                "--signed-nft-transaction-json-file",
                "signed NFT transaction",
            )?;
            postfiat_rpc_sdk::mempool_submit_signed_nft_transaction_json_request(id, signed)
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION => {
            let signed_json = required_json_input(
                flags,
                "--signed-atomic-swap-transaction-json",
                "--signed-atomic-swap-transaction-json-file",
                "signed atomic swap transaction",
            )?;
            mempool_submit_signed_atomic_swap_transaction_json_request(id, signed_json)
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION_FINALITY => {
            let signed_json = required_json_input(
                flags,
                "--signed-atomic-swap-transaction-json",
                "--signed-atomic-swap-transaction-json-file",
                "signed atomic swap transaction",
            )?;
            mempool_submit_signed_atomic_swap_transaction_finality_request(
                id,
                signed_json,
                u64_flag(flags, "--proxy-required-current-height")?,
                flag_value(flags, "--proxy-required-state-root")
                    .ok_or("missing --proxy-required-state-root")?,
                flag_value(flags, "--proxy-required-parent-hash")
                    .ok_or("missing --proxy-required-parent-hash")?,
                optional_u64_flag(flags, "--proxy-readiness-timeout-ms")?,
            )
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_ESCROW_TRANSACTION => {
            match (
                flag_value(flags, "--signed-escrow-transaction-json"),
                flag_value(flags, "--signed-escrow-transaction-json-file"),
            ) {
                (Some(signed_escrow_transaction_json), None) => {
                    mempool_submit_signed_escrow_transaction_json_request(
                        id,
                        signed_escrow_transaction_json,
                    )
                }
                (None, Some(signed_escrow_transaction_json_file)) => {
                    let signed_escrow_transaction_json =
                        fs::read_to_string(signed_escrow_transaction_json_file).map_err(|error| {
                            format!(
                                "signed escrow transaction JSON read failed at {signed_escrow_transaction_json_file}: {error}"
                            )
                        })?;
                    mempool_submit_signed_escrow_transaction_json_request(
                        id,
                        signed_escrow_transaction_json,
                    )
                }
                _ => {
                    return Err(
                        "use exactly one of --signed-escrow-transaction-json or --signed-escrow-transaction-json-file"
                            .to_string(),
                    );
                }
            }
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_OFFER_TRANSACTION => {
            match (
                flag_value(flags, "--signed-offer-transaction-json"),
                flag_value(flags, "--signed-offer-transaction-json-file"),
            ) {
                (Some(signed_offer_transaction_json), None) => {
                    mempool_submit_signed_offer_transaction_json_request(
                        id,
                        signed_offer_transaction_json,
                    )
                }
                (None, Some(signed_offer_transaction_json_file)) => {
                    let signed_offer_transaction_json =
                        fs::read_to_string(signed_offer_transaction_json_file).map_err(
                            |error| {
                                format!(
                                    "signed offer transaction JSON read failed at {signed_offer_transaction_json_file}: {error}"
                                )
                            },
                        )?;
                    mempool_submit_signed_offer_transaction_json_request(
                        id,
                        signed_offer_transaction_json,
                    )
                }
                _ => {
                    return Err(
                        "use exactly one of --signed-offer-transaction-json or --signed-offer-transaction-json-file"
                            .to_string(),
                    );
                }
            }
        }
        METHOD_MEMPOOL_STATUS => mempool_status_request(id),
        METHOD_MEMPOOL_BATCH => {
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            mempool_batch_request(
                id,
                batch_file,
                optional_usize_flag(flags, "--max-transactions")?,
            )
        }
        METHOD_APPLY_BATCH => {
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            apply_batch_request(id, batch_file)
        }
        METHOD_SHIELD_BATCH_MINT => {
            let owner = flag_value(flags, "--owner").ok_or("missing --owner")?;
            let amount = u64_flag(flags, "--amount")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            shield_batch_mint_request(
                id,
                owner,
                amount,
                flag_value(flags, "--asset-id"),
                flag_value(flags, "--memo"),
                batch_file,
            )
        }
        METHOD_SHIELD_BATCH_SPEND => {
            let note_id = flag_value(flags, "--note-id").ok_or("missing --note-id")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = u64_flag(flags, "--amount")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            shield_batch_spend_request(
                id,
                note_id,
                to,
                amount,
                flag_value(flags, "--memo"),
                batch_file,
            )
        }
        METHOD_SHIELD_BATCH_MIGRATE => {
            let note_id = flag_value(flags, "--note-id").ok_or("missing --note-id")?;
            let target_pool = flag_value(flags, "--target-pool").ok_or("missing --target-pool")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            shield_batch_migrate_request(
                id,
                note_id,
                target_pool,
                flag_value(flags, "--memo"),
                batch_file,
            )
        }
        METHOD_SHIELD_BATCH_ORCHARD => {
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            shield_batch_orchard_request(id, action_file, batch_file)
        }
        METHOD_SHIELD_BATCH_ORCHARD_DEPOSIT => {
            let batch_file = flag_value(flags, "--batch-file");
            match (
                flag_value(flags, "--deposit-file"),
                flag_value(flags, "--deposit-json"),
                flag_value(flags, "--deposit-json-file"),
            ) {
                (Some(deposit_file), None, None) => {
                    let batch_file = batch_file.ok_or("missing --batch-file")?;
                    shield_batch_orchard_deposit_request(id, deposit_file, batch_file)
                }
                (None, Some(deposit_json), None) => {
                    let mut request = shield_batch_orchard_deposit_json_request(id, deposit_json);
                    if let Some(batch_file) = batch_file {
                        request = request
                            .with_param("batch_file", batch_file)
                            .map_err(|error| format!("request serialization failed: {error}"))?;
                    }
                    request
                }
                (None, None, Some(deposit_json_file)) => {
                    let deposit_json = fs::read_to_string(deposit_json_file).map_err(|error| {
                        format!("deposit JSON read failed at {deposit_json_file}: {error}")
                    })?;
                    let mut request = shield_batch_orchard_deposit_json_request(id, deposit_json);
                    if let Some(batch_file) = batch_file {
                        request = request
                            .with_param("batch_file", batch_file)
                            .map_err(|error| format!("request serialization failed: {error}"))?;
                    }
                    request
                }
                _ => {
                    return Err(
                        "use exactly one of --deposit-file, --deposit-json, or --deposit-json-file"
                            .to_string(),
                    );
                }
            }
        }
        METHOD_SHIELD_BATCH_ORCHARD_WITHDRAW => {
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = u64_flag(flags, "--amount")?;
            let fee = u64_flag(flags, "--fee")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            shield_batch_orchard_withdraw_request(
                id,
                action_file,
                to,
                amount,
                fee,
                flag_value(flags, "--policy-id"),
                flag_value(flags, "--disclosure-hash"),
                batch_file,
            )
        }
        METHOD_SHIELD_BATCH_SWAP => {
            let batch_file = flag_value(flags, "--batch-file");
            match (
                flag_value(flags, "--swap-file"),
                flag_value(flags, "--swap-json"),
                flag_value(flags, "--swap-json-file"),
            ) {
                (Some(swap_file), None, None) => {
                    let batch_file = batch_file.ok_or("missing --batch-file")?;
                    let json = postfiat_rpc_sdk::read_shielded_swap_json_file(swap_file)
                        .map_err(|error| error.to_string())?;
                    let inline = build_cli_shield_batch_swap_json_request(id, &json, flags)?;
                    postfiat_rpc_sdk::validate_request(
                        &inline,
                        Some(id),
                        Some(postfiat_rpc_sdk::RpcRequestKind::ShieldBatchSwap),
                    )
                    .map_err(|error| error.to_string())?;
                    shield_batch_swap_request(id, swap_file, batch_file)
                }
                (None, Some(swap_json), None) => {
                    let mut request =
                        build_cli_shield_batch_swap_json_request(id, swap_json, flags)?;
                    if let Some(batch_file) = batch_file {
                        request = request
                            .with_param("batch_file", batch_file)
                            .map_err(|error| format!("request serialization failed: {error}"))?;
                    }
                    request
                }
                (None, None, Some(swap_json_file)) => {
                    let swap_json = postfiat_rpc_sdk::read_shielded_swap_json_file(swap_json_file)
                        .map_err(|error| error.to_string())?;
                    let mut request =
                        build_cli_shield_batch_swap_json_request(id, &swap_json, flags)?;
                    if let Some(batch_file) = batch_file {
                        request = request
                            .with_param("batch_file", batch_file)
                            .map_err(|error| format!("request serialization failed: {error}"))?;
                    }
                    request
                }
                _ => {
                    return Err(
                        "use exactly one of --swap-file, --swap-json, or --swap-json-file"
                            .to_string(),
                    );
                }
            }
        }
        METHOD_APPLY_SHIELD_BATCH => {
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            apply_shield_batch_request(id, batch_file)
        }
        METHOD_SHIELD_SCAN => {
            let owner = flag_value(flags, "--owner").ok_or("missing --owner")?;
            shield_scan_request(id, owner)
        }
        METHOD_SHIELD_DISCLOSE => {
            let note_id = flag_value(flags, "--note-id").ok_or("missing --note-id")?;
            shield_disclose_request(id, note_id)
        }
        METHOD_SHIELD_TURNSTILE => shield_turnstile_request(id),
        METHOD_BRIDGE_STATUS => bridge_status_request(id),
        METHOD_NAVCOIN_BRIDGE_ROUTES => navcoin_bridge_routes_request(id),
        METHOD_NAVCOIN_BRIDGE_PACKET => {
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let packet_hash = flag_value(flags, "--packet-hash").ok_or("missing --packet-hash")?;
            navcoin_bridge_packet_request(
                id,
                NavcoinBridgePacketParams {
                    route_id: route_id.to_string(),
                    packet_hash: packet_hash.to_string(),
                },
            )
        }
        METHOD_NAVCOIN_BRIDGE_CLAIMS => {
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            navcoin_bridge_claims_request(
                id,
                NavcoinBridgeClaimsParams {
                    route_id: route_id.to_string(),
                    limit: optional_usize_flag(flags, "--limit")?,
                    include_terminal: if has_flag(flags, "--include-terminal") {
                        Some(true)
                    } else {
                        None
                    },
                },
            )
        }
        METHOD_NAVCOIN_BRIDGE_SUPPLY_STATUS => {
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            navcoin_bridge_supply_status_request(
                id,
                NavcoinBridgeSupplyStatusParams {
                    route_id: route_id.to_string(),
                },
            )
        }
        METHOD_NAVCOIN_BRIDGE_RECEIPT_REPLAY => {
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            navcoin_bridge_receipt_replay_request(
                id,
                NavcoinBridgeReceiptReplayParams {
                    route_id: route_id.to_string(),
                },
            )
        }
        METHOD_NAVCOIN_BRIDGE_PACKET_PREFLIGHT => {
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let packet_file = flag_value(flags, "--packet-file").ok_or("missing --packet-file")?;
            navcoin_bridge_packet_preflight_request(
                id,
                NavcoinBridgePacketPreflightParams {
                    route_id: route_id.to_string(),
                    packet_file: packet_file.to_string(),
                },
            )
        }
        METHOD_VAULT_BRIDGE_STATUS => {
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            vault_bridge_status_request(
                id,
                VaultBridgeStatusParams {
                    asset_id: asset_id.to_string(),
                },
            )
        }
        METHOD_MARKET_OPS_STATUS => {
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            market_ops_status_request(
                id,
                MarketOpsStatusParams {
                    asset_id: asset_id.to_string(),
                    epoch: optional_u64_flag(flags, "--epoch")?,
                },
            )
        }
        METHOD_OWNED_OBJECTS => {
            let owner_public_key_hex = flag_value(flags, "--owner-public-key-hex")
                .ok_or("missing --owner-public-key-hex")?;
            owned_objects_request(
                id,
                OwnedObjectsParams {
                    owner_public_key_hex: owner_public_key_hex.to_string(),
                    asset: optional_string(flags, "--asset"),
                    limit: optional_usize_flag(flags, "--limit")?,
                    cursor: optional_string(flags, "--cursor"),
                    omit_owner_keys: has_flag(flags, "--omit-owner-keys"),
                    include_inventory_revision: has_flag(flags, "--include-inventory-revision"),
                },
            )
        }
        METHOD_OWNED_RECOVERY_STATUS => {
            let lock_id = flag_value(flags, "--lock-id").ok_or("missing --lock-id")?;
            owned_recovery_status_request(
                id,
                OwnedRecoveryStatusParams {
                    lock_id: lock_id.to_string(),
                },
            )
        }
        METHOD_OWNED_RECOVERY_CAPABILITIES => owned_recovery_capabilities_request(id),
        METHOD_OWNED_CERTIFICATE => {
            owned_certificate_request(id, owned_certificate_selector_flags(flags)?)
        }
        METHOD_BRIDGE_BATCH_DOMAIN => {
            let domain_id = flag_value(flags, "--domain-id").ok_or("missing --domain-id")?;
            let name = flag_value(flags, "--name").ok_or("missing --name")?;
            let inbound_cap = u64_flag(flags, "--inbound-cap")?;
            let outbound_cap = u64_flag(flags, "--outbound-cap")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            bridge_batch_domain_request(
                id,
                BridgeBatchDomainParams {
                    domain_id: domain_id.to_string(),
                    name: name.to_string(),
                    source_chain: optional_string(flags, "--source-chain"),
                    target_chain: optional_string(flags, "--target-chain"),
                    bridge_id: optional_string(flags, "--bridge-id"),
                    door_account: optional_string(flags, "--door-account"),
                    inbound_cap,
                    outbound_cap,
                    batch_file: batch_file.to_string(),
                },
            )
        }
        METHOD_BRIDGE_BATCH_TRANSFER => {
            let domain_id = flag_value(flags, "--domain-id").ok_or("missing --domain-id")?;
            let direction = flag_value(flags, "--direction").ok_or("missing --direction")?;
            let from = flag_value(flags, "--from").ok_or("missing --from")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let amount = u64_flag(flags, "--amount")?;
            let witness_id = flag_value(flags, "--witness-id").ok_or("missing --witness-id")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            bridge_batch_transfer_request(
                id,
                BridgeBatchTransferParams {
                    domain_id: domain_id.to_string(),
                    direction: direction.to_string(),
                    from: from.to_string(),
                    to: to.to_string(),
                    asset_id: asset_id.to_string(),
                    amount,
                    witness_id: witness_id.to_string(),
                    witness_epoch: optional_u32_flag(flags, "--witness-epoch")?,
                    witness_signer: optional_string(flags, "--witness-signer"),
                    batch_file: batch_file.to_string(),
                },
            )
        }
        METHOD_BRIDGE_BATCH_PAUSE => {
            let domain_id = flag_value(flags, "--domain-id").ok_or("missing --domain-id")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            bridge_batch_pause_request(id, domain_id, batch_file)
        }
        METHOD_BRIDGE_BATCH_RESUME => {
            let domain_id = flag_value(flags, "--domain-id").ok_or("missing --domain-id")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            bridge_batch_resume_request(id, domain_id, batch_file)
        }
        METHOD_APPLY_BRIDGE_BATCH => {
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            apply_bridge_batch_request(id, batch_file)
        }
        METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY => mempool_submit_fastlane_primary_request(
            id,
            required_json_input(
                flags,
                "--fastlane-primary-json",
                "--fastlane-primary-json-file",
                "FastLane primary transaction",
            )?,
        ),
        METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY_FINALITY => {
            mempool_submit_fastlane_primary_finality_request(
                id,
                required_json_input(
                    flags,
                    "--fastlane-primary-json",
                    "--fastlane-primary-json-file",
                    "FastLane primary transaction",
                )?,
            )
        }
        METHOD_FASTSWAP_CAPABILITIES => fastswap_capabilities_request(id),
        METHOD_FASTSWAP_PREVIEW | METHOD_FASTSWAP_PREPARE => {
            let signed = required_json_input(
                flags,
                "--signed-intent-json",
                "--signed-intent-json-file",
                "signed FastSwap intent",
            )?;
            if method == METHOD_FASTSWAP_PREVIEW {
                fastswap_preview_request(id, signed)
            } else {
                fastswap_prepare_request(id, signed)
            }
        }
        METHOD_FASTSWAP_COMMIT => fastswap_commit_request(
            id,
            required_json_input(flags, "--lock-qc-json", "--lock-qc-json-file", "LockQC")?,
        ),
        METHOD_FASTSWAP_APPLY => fastswap_apply_request(
            id,
            required_json_input(
                flags,
                "--decision-qc-json",
                "--decision-qc-json-file",
                "DecisionQC",
            )?,
            required_json_input(
                flags,
                "--signed-intent-json",
                "--signed-intent-json-file",
                "signed FastSwap intent",
            )?,
        ),
        METHOD_FASTSWAP_CATCH_UP => fastswap_catch_up_request(
            id,
            required_json_input(flags, "--lock-qc-json", "--lock-qc-json-file", "LockQC")?,
            required_json_input(
                flags,
                "--decision-qc-json",
                "--decision-qc-json-file",
                "DecisionQC",
            )?,
            required_json_input(
                flags,
                "--signed-intent-json",
                "--signed-intent-json-file",
                "signed FastSwap intent",
            )?,
        ),
        METHOD_FASTSWAP_STATUS | METHOD_FASTSWAP_EFFECTS => {
            let swap_id = flag_value(flags, "--swap-id").ok_or("missing --swap-id")?;
            if method == METHOD_FASTSWAP_STATUS {
                fastswap_status_request(id, swap_id)
            } else {
                fastswap_effects_request(id, swap_id)
            }
        }
        METHOD_FASTSWAP_VOTES => fastswap_votes_request(
            id,
            flag_value(flags, "--swap-id").ok_or("missing --swap-id")?,
            flag_value(flags, "--phase")
                .and_then(parse_fastswap_phase)
                .ok_or("missing or invalid --phase")?,
            u64_flag(flags, "--round")?,
        ),
        METHOD_FASTSWAP_NEW_ROUND_VOTE => fastswap_new_round_vote_request(
            id,
            flag_value(flags, "--swap-id").ok_or("missing --swap-id")?,
            u64_flag(flags, "--target-round")?,
        ),
        METHOD_FASTSWAP_PROPOSE_ROUND | METHOD_FASTSWAP_PRECOMMIT => {
            let proposal = required_json_input(
                flags,
                "--proposal-json",
                "--proposal-json-file",
                "FastSwap proposal",
            )?;
            if method == METHOD_FASTSWAP_PROPOSE_ROUND {
                fastswap_propose_round_request(id, proposal)
            } else {
                fastswap_precommit_request(id, proposal)
            }
        }
        METHOD_FASTSWAP_COMMIT_ROUND => fastswap_commit_round_request(
            id,
            required_json_input(
                flags,
                "--precommit-qc-json",
                "--precommit-qc-json-file",
                "precommit QC",
            )?,
        ),
        METHOD_FASTSWAP_CANCEL_APPLY => fastswap_cancel_apply_request(
            id,
            required_json_input(
                flags,
                "--decision-qc-json",
                "--decision-qc-json-file",
                "cancel DecisionQC",
            )?,
        ),
        METHOD_FASTLANE_EXIT => fastlane_exit_request(
            id,
            required_json_input(
                flags,
                "--signed-exit-json",
                "--signed-exit-json-file",
                "signed FastLane exit",
            )?,
        ),
        METHOD_FASTSWAP_CHECKPOINT_STATUS => fastswap_checkpoint_status_request(
            id,
            optional_string(flags, "--previous-checkpoint-id"),
        ),
        METHOD_FASTSWAP_OBJECTS => {
            let cursor_id = optional_string(flags, "--cursor-object-id");
            let cursor_version = optional_u64_flag(flags, "--cursor-version")?;
            if cursor_id.is_some() != cursor_version.is_some() {
                return Err(
                    "--cursor-object-id and --cursor-version are required together".to_owned(),
                );
            }
            fastswap_objects_request(
                id,
                flag_value(flags, "--owner-pubkey").ok_or("missing --owner-pubkey")?,
                optional_string(flags, "--asset-id"),
                cursor_id.zip(cursor_version),
                u64_flag(flags, "--limit")?,
            )
        }
        METHOD_FASTSWAP_POLICY => {
            match (
                flag_value(flags, "--policy-hash"),
                flag_value(flags, "--asset-0"),
                flag_value(flags, "--asset-1"),
            ) {
                (Some(hash), None, None) => fastswap_policy_by_hash_request(id, hash),
                (None, Some(asset_0), Some(asset_1)) => {
                    fastswap_policy_by_pair_request(id, asset_0, asset_1)
                }
                _ => return Err(
                    "FastSwap policy requires exactly --policy-hash or --asset-0 plus --asset-1"
                        .to_owned(),
                ),
            }
        }
        METHOD_FASTLANE_ASSET_CONTROL_PREVIEW | METHOD_FASTLANE_ASSET_CONTROL_PREPARE => {
            let signed = required_json_input(
                flags,
                "--signed-command-json",
                "--signed-command-json-file",
                "signed asset-control command",
            )?;
            if method == METHOD_FASTLANE_ASSET_CONTROL_PREVIEW {
                fastlane_asset_control_preview_request(id, signed)
            } else {
                fastlane_asset_control_prepare_request(id, signed)
            }
        }
        METHOD_FASTLANE_ASSET_CONTROL_APPLY => fastlane_asset_control_apply_request(
            id,
            required_json_input(
                flags,
                "--decision-qc-json",
                "--decision-qc-json-file",
                "DecisionQC",
            )?,
            required_json_input(
                flags,
                "--signed-command-json",
                "--signed-command-json-file",
                "signed asset-control command",
            )?,
        ),
        METHOD_FASTLANE_ASSET_CONTROL_CATCH_UP => fastlane_asset_control_catch_up_request(
            id,
            required_json_input(flags, "--lock-qc-json", "--lock-qc-json-file", "LockQC")?,
            required_json_input(
                flags,
                "--decision-qc-json",
                "--decision-qc-json-file",
                "DecisionQC",
            )?,
            required_json_input(
                flags,
                "--signed-command-json",
                "--signed-command-json-file",
                "signed asset-control command",
            )?,
        ),
        other => {
            return Err(format!(
                "unsupported request builder method `{other}`; supported: {}",
                builder_methods_list()
            ));
        }
    };
    // Refuse to write a request this binary's own validator would reject, so a
    // malformed id, hash or limit fails here instead of later at
    // `validate-request --expect-kind` or at the node. A method whose kind the
    // binary cannot derive is written unvalidated, as before.
    if let Ok(Some(kind)) = request_kind_for_method(method, flags) {
        postfiat_rpc_sdk::validate_request_for_profile(
            &request,
            Some(id),
            Some(kind),
            root_accounts,
        )
        .map_err(|error| format!("request validation failed for `{method}`: {error}"))?;
    }
    write_request_output(output, &request, root_accounts)
}

fn write_request_output(
    output: &str,
    request: &RpcRequest,
    root_accounts: bool,
) -> Result<(), String> {
    if output == "-" {
        let json = request
            .to_pretty_json()
            .map_err(|error| format!("request serialization failed: {error}"))?;
        println!("{json}");
        return Ok(());
    }
    write_request_file_for_profile(output, request, root_accounts)
        .map_err(|error| format!("request file write failed at {output}: {error}"))
}

fn validate_request(flags: &[String]) -> Result<(), String> {
    let root_accounts = root_accounts_flag(flags)?;
    let input = flag_value(flags, "--input").ok_or("missing --input")?;
    let expected_id = flag_value(flags, "--expect-id");
    // Without --expect-kind the library checks only the protocol envelope, so
    // derive the kind from the file's own method and check its params rules
    // too. --expect-kind keeps asserting the method on top of that.
    let expected_kind = match request_kind(flags)? {
        Some(kind) => Some(kind),
        None => {
            let request = postfiat_rpc_sdk::read_request_file_for_profile(input, root_accounts)
                .map_err(|error| format!("request validation failed at {input}: {error}"))?;
            request_kind_for_method(&request.method, flags)
                .ok()
                .flatten()
        }
    };
    let request =
        validate_request_file_for_profile(input, expected_id, expected_kind, root_accounts)
            .map_err(|error| format!("request validation failed at {input}: {error}"))?;
    if expected_kind.is_some() {
        println!("rpc_request=ok id={} method={}", request.id, request.method);
    } else {
        println!(
            "rpc_request=ok id={} method={} params=unchecked",
            request.id, request.method
        );
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustedFinalityRange {
    genesis_hash: String,
    activation_height: u64,
    committees: Vec<TrustedHeight>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustedHeight {
    height: u64,
    validators: Vec<String>,
    registry_root: String,
}

fn single_committee<'a>(
    range: Option<&'a [FinalityCommitteeAtHeight<'a>]>,
) -> Result<Option<&'a FinalityCommitteeAtHeight<'a>>, String> {
    match range {
        None => Ok(None),
        Some([ctx]) => Ok(Some(ctx)),
        _ => Err("expected one committee for a finality response".into()),
    }
}

fn validate_response(flags: &[String]) -> Result<(), String> {
    let root_accounts = root_accounts_flag(flags)?;
    let input = flag_value(flags, "--input").ok_or("missing --input")?;
    let require_ok = has_flag(flags, "--require-ok");
    // A supplied --request-file binds every response kind to its request: the
    // response id must equal the request id, an explicit --expect-id must agree
    // with it, and the expected kind is taken from (or checked against) the
    // request method. The request-bound branches below add their payload-level
    // binding on top of this.
    let bound_request = match flag_value(flags, "--request-file") {
        Some(request_file) => Some(
            postfiat_rpc_sdk::read_request_file_for_profile(request_file, root_accounts)
                .map_err(|error| format!("request read failed at {request_file}: {error}"))?,
        ),
        None => None,
    };
    let expected_id = match (flag_value(flags, "--expect-id"), bound_request.as_ref()) {
        (Some(expected), Some(request)) if expected != request.id => {
            return Err(format!(
                "--expect-id `{expected}` conflicts with request id `{}` in --request-file",
                request.id
            ));
        }
        (expected, request) => expected.or(request.map(|request| request.id.as_str())),
    };
    let expected_kind = match (response_kind(flags)?, bound_request.as_ref()) {
        (Some(expected_kind), Some(request)) => {
            let request_kind =
                response_kind_for_method(&request.method, flags).map_err(|error| {
                    format!("request method in --request-file is not a response kind: {error}")
                })?;
            if request_kind != Some(expected_kind) {
                return Err(format!(
                    "--expect-kind does not match request method `{}` in --request-file",
                    request.method
                ));
            }
            Some(expected_kind)
        }
        (None, Some(request)) => {
            response_kind_for_method(&request.method, flags).map_err(|error| {
                format!("request method in --request-file is not a response kind: {error}")
            })?
        }
        (expected_kind, None) => expected_kind,
    };
    let domain_context = response_domain_context(flags)?;
    let archive_context = batch_archive_context(expected_kind, domain_context.as_ref())?;
    let response = validate_response_file(input, expected_id, require_ok)
        .map_err(|error| format!("response validation failed at {input}: {error}"))?;
    let trusted: Option<TrustedFinalityRange> = flag_value(flags, "--finality-committees")
        .map(|path| {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            serde_json::from_slice(&bytes)
                .map_err(|e| format!("invalid trusted finality committees: {e}"))
        })
        .transpose()?;
    let committees = trusted.as_ref().map(|range| {
        range
            .committees
            .iter()
            .map(|row| FinalityCommitteeAtHeight {
                genesis_hash: &range.genesis_hash,
                activation_height: Some(range.activation_height),
                height: row.height,
                validators: &row.validators,
                registry_root: &row.registry_root,
            })
            .collect::<Vec<_>>()
    });
    if committees.is_some()
        && !matches!(
            expected_kind,
            Some(
                RpcResponseKind::Blocks
                    | RpcResponseKind::Ledger
                    | RpcResponseKind::ArchiveWindow
                    | RpcResponseKind::Tx
                    | RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
            )
        )
    {
        return Err(
            "--finality-committees requires a block range or finality response kind".into(),
        );
    }
    if let Some(expected_kind) = expected_kind {
        if expected_kind == RpcResponseKind::AtomicSwapFeeQuote {
            let request = bound_request.as_ref().ok_or(
                "atomic swap quote response validation requires --request-file for exact request binding",
            )?;
            let quote = decode_atomic_swap_fee_quote_summary(&response, request)
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
            validate_response_domain(
                domain_context.as_ref(),
                &quote.unsigned_transaction.chain_id,
                &quote.unsigned_transaction.genesis_hash,
                quote.unsigned_transaction.protocol_version,
            )?;
        } else if expected_kind == RpcResponseKind::MempoolSubmitSignedAtomicSwapTransaction {
            let request = bound_request.as_ref().ok_or(
                "atomic swap submit response validation requires --request-file for exact request binding",
            )?;
            let entry = decode_atomic_swap_mempool_submit_entry(&response, request)
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
            validate_response_domain(
                domain_context.as_ref(),
                &entry.transaction.unsigned.chain_id,
                &entry.transaction.unsigned.genesis_hash,
                entry.transaction.unsigned.protocol_version,
            )?;
        } else if expected_kind == RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
        {
            let request = bound_request.as_ref().ok_or(
                "atomic swap finality response validation requires --request-file for exact request binding",
            )?;
            let finality = decode_atomic_swap_finality_summary_at(
                &response,
                request,
                single_committee(committees.as_deref())?,
            )
            .map_err(|error| format!("response validation failed at {input}: {error}"))?;
            validate_response_domain(
                domain_context.as_ref(),
                &finality.chain_id,
                &finality.genesis_hash,
                finality.protocol_version,
            )?;
        } else if let Some(range) = committees.as_deref() {
            match expected_kind {
                RpcResponseKind::Ledger => validate_ledger_response_at(&response, range),
                RpcResponseKind::ArchiveWindow => {
                    validate_archive_window_response_at(&response, range)
                }
                RpcResponseKind::Blocks => validate_blocks_response_at(&response, range),
                RpcResponseKind::Tx => {
                    let [ctx] = range else {
                        return Err("expected one tx finality committee".into());
                    };
                    decode_tx_finality_summary_at(&response, ctx).map(|_| ())
                }
                _ => {
                    return Err(
                        "--finality-committees requires a block range or finality response kind"
                            .into(),
                    )
                }
            }
            .map_err(|e| format!("response validation failed at {input}: {e}"))?;
        } else if expected_kind == RpcResponseKind::MarketOpsStatus {
            let request = bound_request.as_ref().ok_or(
                "market_ops_status response validation requires --request-file for asset and epoch binding",
            )?;
            validate_market_ops_status_response_for_request(&response, request)
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
        } else if expected_kind == RpcResponseKind::OwnedObjects {
            let request = bound_request.as_ref().ok_or(
                "owned_objects response validation requires --request-file for owner, asset, and limit binding",
            )?;
            validate_owned_objects_response_for_profile(&response, request, root_accounts)
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
        } else if expected_kind == RpcResponseKind::OwnedRecoveryStatus {
            let request = bound_request.as_ref().ok_or(
                "owned_recovery_status response validation requires --request-file for lock_id binding",
            )?;
            validate_owned_recovery_status_response(&response, request)
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
        } else if expected_kind == RpcResponseKind::OwnedCertificate {
            let request = bound_request.as_ref().ok_or(
                "owned certificate response validation requires --request-file for selector binding",
            )?;
            validate_owned_certificate_response(&response, request)
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
        } else if expected_kind == RpcResponseKind::ShieldBatchSwap {
            if let Some((block_height, activation_height)) = sound_circuits_height_flags(flags)? {
                validate_shield_batch_swap_response_for_height(
                    &response,
                    block_height,
                    activation_height,
                )
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
            } else {
                validate_response_kind_with_context(
                    &response,
                    expected_kind,
                    archive_context.as_ref(),
                )
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
            }
        } else {
            validate_response_kind_with_context(&response, expected_kind, archive_context.as_ref())
                .map_err(|error| format!("response validation failed at {input}: {error}"))?;
        }
    }
    println!("rpc_response=ok id={} ok={}", response.id, response.ok);
    Ok(())
}

fn sound_circuits_height_flags(flags: &[String]) -> Result<Option<(u64, Option<u64>)>, String> {
    let block_height = optional_u64_flag(flags, "--block-height")?;
    let activation_height = optional_u64_flag(flags, "--sound-circuits-activation-height")?;
    if activation_height == Some(0) {
        return Err("--sound-circuits-activation-height must be positive".to_string());
    }
    match (block_height, activation_height) {
        (Some(height), activation) => Ok(Some((height, activation))),
        (None, Some(_)) => {
            Err("--sound-circuits-activation-height requires --block-height".to_string())
        }
        (None, None) => Ok(None),
    }
}

fn build_cli_shield_batch_swap_json_request(
    id: &str,
    swap_json: &str,
    flags: &[String],
) -> Result<postfiat_rpc_sdk::RpcRequest, String> {
    if let Some((block_height, activation_height)) = sound_circuits_height_flags(flags)? {
        return shield_batch_swap_json_request_for_height(
            id,
            swap_json,
            block_height,
            activation_height,
        )
        .map_err(|error| format!("shield_batch_swap height validation failed: {error}"));
    }
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(swap_json) {
        if parsed.as_object().is_some_and(|obj| {
            obj.contains_key("pool_domain") || obj.contains_key("randomized_verification_keys")
        }) {
            return Err(
                "Asset-Orchard shield_batch_swap requires --block-height (and --sound-circuits-activation-height when scheduled)"
                    .to_string(),
            );
        }
    }
    Ok(shield_batch_swap_json_request(id, swap_json))
}

fn write_wallet_backup(flags: &[String]) -> Result<(), String> {
    let chain_id = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
    let master_seed_hex = required_secret_flag(
        flags,
        "--master-seed-hex",
        "--master-seed-hex-file",
        "wallet master seed",
    )?;
    let account_index = optional_u32_flag(flags, "--account-index")?.unwrap_or(0);
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = wallet_backup_from_master_seed(chain_id, master_seed_hex.as_str(), account_index)
        .map_err(|error| format!("wallet backup creation failed: {error}"))?;
    write_private_json_output(output, &backup)
}

fn write_wallet_identity(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let identity = wallet_identity_from_backup(&backup)
        .map_err(|error| format!("wallet identity restore failed: {error}"))?;
    write_json_output(output, &identity)
}

fn wallet_fee_limit(flags: &[String]) -> Result<postfiat_rpc_sdk::WalletFeeLimit, String> {
    const FLAG: &str = "--max-signed-fee-atoms";
    let mut matches = flags.iter().enumerate().filter(|(_, arg)| *arg == FLAG);
    let Some((index, _)) = matches.next() else {
        return Ok(postfiat_rpc_sdk::WalletFeeLimit::default());
    };
    if matches.next().is_some() {
        return Err(format!("duplicate {FLAG}"));
    }
    let limit = flags
        .get(index + 1)
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| format!("{FLAG} requires a u64 atom limit"))?;
    Ok(postfiat_rpc_sdk::WalletFeeLimit(limit))
}

fn write_wallet_signed_quote(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let quote_request_file =
        flag_value(flags, "--quote-request").ok_or("missing --quote-request")?;
    let quote_response_file =
        flag_value(flags, "--quote-response").ok_or("missing --quote-response")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let quote_request = read_request_file(quote_request_file)
        .map_err(|error| format!("quote request read failed at {quote_request_file}: {error}"))?;
    let quote_response = read_response_file(quote_response_file)
        .map_err(|error| format!("quote response read failed at {quote_response_file}: {error}"))?;
    if quote_response.id != quote_request.id {
        return Err(format!(
            "quote response id `{}` does not match request id `{}`",
            quote_response.id, quote_request.id
        ));
    }
    let quote = decode_transfer_fee_quote_summary(&quote_response)
        .map_err(|error| format!("quote response validation failed: {error}"))?;
    let signed = wallet_sign_transfer_from_quote_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        &quote_request,
        &quote,
    )
    .map_err(|error| format!("wallet quote signing failed: {error}"))?;
    write_json_output(output, &signed)
}

fn write_wallet_signed_payment_v2(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let chain_id = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
    let genesis_hash = flag_value(flags, "--genesis-hash").ok_or("missing --genesis-hash")?;
    let protocol_version = u32_flag(flags, "--protocol-version")?;
    let to = flag_value(flags, "--to").ok_or("missing --to")?;
    let amount = u64_flag(flags, "--amount")?;
    let fee = u64_flag(flags, "--fee")?;
    let sequence = u64_flag(flags, "--sequence")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let memos = payment_v2_memos_from_flags(flags)?;
    let signed = wallet_sign_payment_v2_from_fields_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        WalletSignPaymentV2Fields {
            chain_id: chain_id.to_string(),
            genesis_hash: genesis_hash.to_string(),
            protocol_version,
            to: to.to_string(),
            amount,
            fee,
            sequence,
            memos,
        },
    )
    .map_err(|error| format!("wallet payment v2 signing failed: {error}"))?;
    write_json_output(output, &signed)
}

fn write_wallet_signed_asset_transaction(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let quote_response_file =
        flag_value(flags, "--quote-response").ok_or("missing --quote-response")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let quote_response = read_response_file(quote_response_file).map_err(|error| {
        format!("asset quote response read failed at {quote_response_file}: {error}")
    })?;
    let signed = wallet_sign_asset_transaction_from_quote_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        &quote_response,
    )
    .map_err(|error| format!("wallet asset transaction signing failed: {error}"))?;
    write_json_output(output, &signed)
}

fn write_wallet_signed_escrow_transaction(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let quote_response_file =
        flag_value(flags, "--quote-response").ok_or("missing --quote-response")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let quote_response = read_response_file(quote_response_file).map_err(|error| {
        format!("escrow quote response read failed at {quote_response_file}: {error}")
    })?;
    let signed = wallet_sign_escrow_transaction_from_quote_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        &quote_response,
    )
    .map_err(|error| format!("wallet escrow transaction signing failed: {error}"))?;
    write_json_output(output, &signed)
}

fn write_wallet_signed_nft_transaction(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let quote_response_file =
        flag_value(flags, "--quote-response").ok_or("missing --quote-response")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let quote_response = read_response_file(quote_response_file).map_err(|error| {
        format!("nft quote response read failed at {quote_response_file}: {error}")
    })?;
    let signed = wallet_sign_nft_transaction_from_quote_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        &quote_response,
    )
    .map_err(|error| format!("wallet nft transaction signing failed: {error}"))?;
    write_json_output(output, &signed)
}

fn write_wallet_signed_offer_transaction(flags: &[String]) -> Result<(), String> {
    // The request is what the quote is compared with, so a misspelled flag
    // must not quietly leave the signer without it.
    require_known_flags(
        flags,
        "wallet-sign-offer-transaction",
        &[
            "--max-signed-fee-atoms",
            "--backup-file",
            "--quote-request",
            "--quote-response",
            "--output",
        ],
    )?;
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let quote_request_file = required_flag_value(flags, "--quote-request").map_err(|problem| {
        format!(
            "{problem}. {OFFER_QUOTE_REQUEST_REQUIRED}; pass the offer_fee_quote request file \
             that was sent to the node"
        )
    })?;
    let quote_response_file =
        flag_value(flags, "--quote-response").ok_or("missing --quote-response")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let quote_request = read_request_file(quote_request_file).map_err(|error| {
        format!("offer quote request read failed at {quote_request_file}: {error}")
    })?;
    let quote_response = read_response_file(quote_response_file).map_err(|error| {
        format!("offer quote response read failed at {quote_response_file}: {error}")
    })?;
    let backup = read_wallet_backup_file(backup_file)?;
    // The quote is signed only when it is for the request the caller sent.
    let signed = wallet_sign_offer_transaction_for_request_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        &quote_request,
        &quote_response,
    )
    .map_err(|error| format!("wallet offer transaction signing failed: {error}"))?;
    write_json_output(output, &signed)
}

/// The value of a flag a command must be given. A flag that is given without
/// a value, because nothing follows it or another flag does, has its own
/// error, so that it is not read as a path.
fn required_flag_value<'a>(args: &'a [String], flag: &str) -> Result<&'a str, String> {
    match flag_value(args, flag) {
        Some(value) if value.starts_with("--") => Err(format!(
            "{flag} is given without a value: `{value}` follows it, and that is a flag"
        )),
        Some(value) => Ok(value),
        // The flag is the last argument.
        None if has_flag(args, flag) => Err(format!("{flag} is given without a value")),
        None => Err(format!("missing {flag}")),
    }
}

fn write_wallet_signed_atomic_swap(flags: &[String]) -> Result<(), String> {
    let owner_0_backup_file =
        flag_value(flags, "--owner-0-backup-file").ok_or("missing --owner-0-backup-file")?;
    let owner_1_backup_file =
        flag_value(flags, "--owner-1-backup-file").ok_or("missing --owner-1-backup-file")?;
    let quote_request_file =
        flag_value(flags, "--quote-request").ok_or("missing --quote-request")?;
    let quote_response_file =
        flag_value(flags, "--quote-response").ok_or("missing --quote-response")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let owner_0_backup = read_wallet_backup_file(owner_0_backup_file)?;
    let owner_1_backup = read_wallet_backup_file(owner_1_backup_file)?;
    let quote_request = read_request_file(quote_request_file).map_err(|error| {
        format!("atomic swap quote request read failed at {quote_request_file}: {error}")
    })?;
    let quote_response = read_response_file(quote_response_file).map_err(|error| {
        format!("atomic swap quote response read failed at {quote_response_file}: {error}")
    })?;
    let quote = decode_atomic_swap_fee_quote_summary(&quote_response, &quote_request)
        .map_err(|error| format!("atomic swap quote binding failed: {error}"))?;
    let signed = wallet_sign_atomic_swap_from_quote_with_fee_limit(
        wallet_fee_limit(flags)?,
        &owner_0_backup,
        &owner_1_backup,
        &quote_request,
        &quote,
    )
    .map_err(|error| format!("wallet atomic swap signing failed: {error}"))?;
    write_private_json_output(output, &signed)
}

fn write_wallet_signed_fastswap_intent(flags: &[String]) -> Result<(), String> {
    let owner_0_backup_file =
        flag_value(flags, "--owner-0-backup-file").ok_or("missing --owner-0-backup-file")?;
    let owner_1_backup_file =
        flag_value(flags, "--owner-1-backup-file").ok_or("missing --owner-1-backup-file")?;
    let intent_file = flag_value(flags, "--intent-file").ok_or("missing --intent-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let owner_0_backup = read_wallet_backup_file(owner_0_backup_file)?;
    let owner_1_backup = read_wallet_backup_file(owner_1_backup_file)?;
    let intent = serde_json::from_slice::<postfiat_types::FastSwapIntentV1>(
        &fs::read(intent_file)
            .map_err(|error| format!("FastSwap intent read failed at {intent_file}: {error}"))?,
    )
    .map_err(|error| format!("FastSwap intent parse failed at {intent_file}: {error}"))?;
    let signed = wallet_dual_sign_fastswap_intent_with_fee_limit(
        wallet_fee_limit(flags)?,
        &owner_0_backup,
        &owner_1_backup,
        intent,
    )
    .map_err(|error| format!("wallet FastSwap signing failed: {error}"))?;
    write_private_json_output(output, &signed)
}

fn write_wallet_signed_fastlane_deposit(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let deposit_file = flag_value(flags, "--deposit-file").ok_or("missing --deposit-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let deposit = serde_json::from_slice::<postfiat_types::FastLaneDepositV1>(
        &fs::read(deposit_file)
            .map_err(|error| format!("FastLane deposit read failed at {deposit_file}: {error}"))?,
    )
    .map_err(|error| format!("FastLane deposit parse failed at {deposit_file}: {error}"))?;
    let signed =
        wallet_sign_fastlane_deposit_with_fee_limit(wallet_fee_limit(flags)?, &backup, deposit)
            .map_err(|error| format!("wallet FastLane deposit signing failed: {error}"))?;
    write_private_json_output(output, &signed)
}

fn write_wallet_signed_owned_deposit(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let deposit_file = flag_value(flags, "--deposit-file").ok_or("missing --deposit-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let deposit = serde_json::from_slice::<postfiat_types::OwnedDepositV1>(
        &fs::read(deposit_file)
            .map_err(|error| format!("owned deposit read failed at {deposit_file}: {error}"))?,
    )
    .map_err(|error| format!("owned deposit parse failed at {deposit_file}: {error}"))?;
    let signed =
        wallet_sign_owned_deposit_with_fee_limit(wallet_fee_limit(flags)?, &backup, deposit)
            .map_err(|error| format!("wallet owned deposit signing failed: {error}"))?;
    write_private_json_output(output, &signed)
}

fn write_wallet_signed_fast_asset_control(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let command_file = flag_value(flags, "--command-file").ok_or("missing --command-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let command = serde_json::from_slice::<postfiat_types::FastAssetControlCommandV1>(
        &fs::read(command_file).map_err(|error| {
            format!("FastLane asset-control command read failed at {command_file}: {error}")
        })?,
    )
    .map_err(|error| {
        format!("FastLane asset-control command parse failed at {command_file}: {error}")
    })?;
    let signed = wallet_sign_fast_asset_control_command(&backup, command)
        .map_err(|error| format!("wallet FastLane asset-control signing failed: {error}"))?;
    write_private_json_output(output, &signed)
}

fn write_atomic_swap_tx_id(flags: &[String]) -> Result<(), String> {
    let signed_json = required_json_input(
        flags,
        "--signed-atomic-swap-transaction-json",
        "--signed-atomic-swap-transaction-json-file",
        "signed atomic swap transaction",
    )?;
    let signed = serde_json::from_str::<postfiat_types::SignedAtomicSwapTransaction>(&signed_json)
        .map_err(|error| format!("signed atomic swap transaction parse failed: {error}"))?;
    signed
        .validate()
        .map_err(|error| format!("signed atomic swap transaction validation failed: {error}"))?;
    let output = flag_value(flags, "--output").unwrap_or("-");
    write_json_output(
        output,
        &serde_json::json!({
            "schema": "postfiat-atomic-swap-tx-id-v1",
            "tx_id": atomic_swap_transaction_tx_id(&signed),
        }),
    )
}

fn write_wallet_signed_owned_transfer(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let order_file = flag_value(flags, "--order-file").ok_or("missing --order-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let order_raw = fs::read_to_string(order_file)
        .map_err(|error| format!("owned-transfer order read failed at {order_file}: {error}"))?;
    let order = serde_json::from_str::<postfiat_types::OwnedTransferOrder>(&order_raw)
        .map_err(|error| format!("owned-transfer order parse failed at {order_file}: {error}"))?;
    let signed =
        wallet_sign_owned_transfer_order_with_fee_limit(wallet_fee_limit(flags)?, &backup, order)
            .map_err(|error| format!("wallet owned-transfer signing failed: {error}"))?;
    write_json_output(output, &signed)
}

fn write_wallet_signed_owned_unwrap(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let order_file = flag_value(flags, "--order-file").ok_or("missing --order-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let order_raw = fs::read_to_string(order_file)
        .map_err(|error| format!("owned-unwrap order read failed at {order_file}: {error}"))?;
    let order = serde_json::from_str::<postfiat_types::OwnedUnwrapOrder>(&order_raw)
        .map_err(|error| format!("owned-unwrap order parse failed at {order_file}: {error}"))?;
    let signed =
        wallet_sign_owned_unwrap_order_with_fee_limit(wallet_fee_limit(flags)?, &backup, order)
            .map_err(|error| format!("wallet owned-unwrap signing failed: {error}"))?;
    write_json_output(output, &signed)
}

fn write_wallet_signed_owned_transfer_v3(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let order_file = flag_value(flags, "--order-file").ok_or("missing --order-file")?;
    let capabilities_file =
        flag_value(flags, "--capabilities-file").ok_or("missing --capabilities-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let mut order = serde_json::from_slice::<postfiat_types::OwnedTransferOrderV3>(
        &fs::read(order_file)
            .map_err(|error| format!("FastPay v3 transfer read failed at {order_file}: {error}"))?,
    )
    .map_err(|error| format!("FastPay v3 transfer parse failed at {order_file}: {error}"))?;
    let capabilities = serde_json::from_slice::<postfiat_types::FastPayRecoveryCapabilitiesV1>(
        &fs::read(capabilities_file).map_err(|error| {
            format!("FastPay capabilities read failed at {capabilities_file}: {error}")
        })?,
    )
    .map_err(|error| {
        format!("FastPay capabilities parse failed at {capabilities_file}: {error}")
    })?;
    order.recovery.lock_id = wallet_fastpay_transfer_lock_id_v1(&order);
    let signed = wallet_sign_owned_transfer_order_v3_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        order,
        &capabilities,
    )
    .map_err(|error| format!("wallet FastPay v3 transfer signing failed: {error}"))?;
    write_private_json_output(output, &signed)
}

fn write_wallet_signed_owned_unwrap_v3(flags: &[String]) -> Result<(), String> {
    let backup_file = flag_value(flags, "--backup-file").ok_or("missing --backup-file")?;
    let order_file = flag_value(flags, "--order-file").ok_or("missing --order-file")?;
    let capabilities_file =
        flag_value(flags, "--capabilities-file").ok_or("missing --capabilities-file")?;
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let backup = read_wallet_backup_file(backup_file)?;
    let mut order = serde_json::from_slice::<postfiat_types::OwnedUnwrapOrderV3>(
        &fs::read(order_file)
            .map_err(|error| format!("FastPay v3 unwrap read failed at {order_file}: {error}"))?,
    )
    .map_err(|error| format!("FastPay v3 unwrap parse failed at {order_file}: {error}"))?;
    let capabilities = serde_json::from_slice::<postfiat_types::FastPayRecoveryCapabilitiesV1>(
        &fs::read(capabilities_file).map_err(|error| {
            format!("FastPay capabilities read failed at {capabilities_file}: {error}")
        })?,
    )
    .map_err(|error| {
        format!("FastPay capabilities parse failed at {capabilities_file}: {error}")
    })?;
    order.recovery.lock_id = wallet_fastpay_unwrap_lock_id_v1(&order);
    let signed = wallet_sign_owned_unwrap_order_v3_with_fee_limit(
        wallet_fee_limit(flags)?,
        &backup,
        order,
        &capabilities,
    )
    .map_err(|error| format!("wallet FastPay v3 unwrap signing failed: {error}"))?;
    write_private_json_output(output, &signed)
}

fn parse_fastpay_recovery_committee_value(
    value: &serde_json::Value,
) -> Option<Result<postfiat_types::FastPayRecoveryCommitteeV1, String>> {
    if let Some(committee_value) = value.get("committee") {
        if let Some(schema_value) = value.get("schema") {
            if schema_value.as_str() != Some(postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1) {
                return Some(Err("FastPay committee report schema mismatch".to_string()));
            }
        }
        return Some(
            serde_json::from_value::<postfiat_types::FastPayRecoveryCommitteeV1>(
                committee_value.clone(),
            )
            .map_err(|error| format!("FastPay committee parse failed: {error}")),
        );
    }
    let is_committee_schema = value
        .get("schema")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|schema| {
            schema == postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1
                || schema == postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V2
        });
    if is_committee_schema
        || (value.get("committee_epoch").is_some()
            && value.get("registry_root").is_some()
            && value.get("validators").is_some())
    {
        return Some(
            serde_json::from_value::<postfiat_types::FastPayRecoveryCommitteeV1>(value.clone())
                .map_err(|error| format!("FastPay committee parse failed: {error}")),
        );
    }
    None
}

fn extract_verified_committee_keys(
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    capabilities: &postfiat_types::FastPayRecoveryCapabilitiesV1,
) -> Result<BTreeMap<String, String>, String> {
    committee
        .validate()
        .map_err(|error| format!("FastPay committee invalid: {error}"))?;
    if committee.certificate_domain() != capabilities.domain
        || committee.committee_epoch != capabilities.committee_epoch
        || committee.quorum != capabilities.quorum
        || committee.validators.len() != capabilities.validator_count
    {
        return Err("FastPay committee does not match the live governed capability".to_string());
    }
    let mut validator_keys = BTreeMap::new();
    for validator in &committee.validators {
        if validator_keys
            .insert(
                validator.validator_id.clone(),
                validator.public_key_hex.clone(),
            )
            .is_some()
        {
            return Err("FastPay committee contains a duplicate ID".to_string());
        }
    }
    Ok(validator_keys)
}

fn load_fastpay_v3_validator_keys(
    committee_file: Option<&str>,
    validators_file: Option<&str>,
    capabilities: &postfiat_types::FastPayRecoveryCapabilitiesV1,
) -> Result<BTreeMap<String, String>, String> {
    if let Some(committee_file) = committee_file {
        let committee_value: serde_json::Value =
            serde_json::from_slice(&fs::read(committee_file).map_err(|error| {
                format!("FastPay committee read failed at {committee_file}: {error}")
            })?)
            .map_err(|error| format!("FastPay committee parse failed: {error}"))?;
        let committee = match parse_fastpay_recovery_committee_value(&committee_value) {
            Some(parsed) => parsed?,
            None => serde_json::from_value::<postfiat_types::FastPayRecoveryCommitteeV1>(
                committee_value,
            )
            .map_err(|error| format!("FastPay committee parse failed: {error}"))?,
        };
        return extract_verified_committee_keys(&committee, capabilities);
    }

    let validators_file = validators_file.ok_or("missing --committee-file or --validators-file")?;
    let validators_value: serde_json::Value =
        serde_json::from_slice(&fs::read(validators_file).map_err(|error| {
            format!("FastPay validators read failed at {validators_file}: {error}")
        })?)
        .map_err(|error| format!("FastPay validators parse failed: {error}"))?;
    if let Some(parsed_committee) = parse_fastpay_recovery_committee_value(&validators_value) {
        let committee = parsed_committee?;
        return extract_verified_committee_keys(&committee, capabilities);
    }
    let validator_rows = validators_value
        .get("validators")
        .and_then(serde_json::Value::as_array)
        .or_else(|| validators_value.as_array())
        .ok_or("FastPay validators response omitted validators")?;
    let mut validator_keys = BTreeMap::new();
    for row in validator_rows {
        let validator_id = row
            .get("node_id")
            .or_else(|| row.get("validator_id"))
            .or_else(|| row.get("id"))
            .and_then(serde_json::Value::as_str)
            .ok_or("FastPay validator row omitted ID")?;
        let public_key_hex = row
            .get("public_key_hex")
            .and_then(serde_json::Value::as_str)
            .ok_or("FastPay validator row omitted public key")?;
        if validator_keys
            .insert(validator_id.to_string(), public_key_hex.to_string())
            .is_some()
        {
            return Err("FastPay validator response contains a duplicate ID".to_string());
        }
    }
    if validator_keys.len() < capabilities.quorum {
        return Err(
            "FastPay validator response has fewer validators than the governed quorum".to_string(),
        );
    }
    Ok(validator_keys)
}

fn write_verified_fastpay_apply_v3(flags: &[String]) -> Result<(), String> {
    let operation = flag_value(flags, "--operation").ok_or("missing --operation")?;
    let certificate_file =
        flag_value(flags, "--certificate-file").ok_or("missing --certificate-file")?;
    let apply_response_file =
        flag_value(flags, "--apply-response-file").ok_or("missing --apply-response-file")?;
    let capabilities_file =
        flag_value(flags, "--capabilities-file").ok_or("missing --capabilities-file")?;
    let committee_file = flag_value(flags, "--committee-file");
    let validators_file = flag_value(flags, "--validators-file");
    if committee_file.is_none() && validators_file.is_none() {
        return Err("missing --committee-file or --validators-file".to_string());
    }
    let output = flag_value(flags, "--output").ok_or("missing --output")?;
    let capabilities = serde_json::from_slice::<postfiat_types::FastPayRecoveryCapabilitiesV1>(
        &fs::read(capabilities_file).map_err(|error| {
            format!("FastPay capabilities read failed at {capabilities_file}: {error}")
        })?,
    )
    .map_err(|error| {
        format!("FastPay capabilities parse failed at {capabilities_file}: {error}")
    })?;
    capabilities
        .validate()
        .map_err(|error| format!("FastPay capabilities invalid: {error}"))?;
    let certificate_raw = fs::read(certificate_file).map_err(|error| {
        format!("FastPay certificate read failed at {certificate_file}: {error}")
    })?;
    let (domain, committee_epoch, lock_id, certificate_digest) = match operation {
        "transfer" => {
            let certificate = serde_json::from_slice::<postfiat_types::OwnedTransferCertificateV3>(
                &certificate_raw,
            )
            .map_err(|error| format!("FastPay transfer certificate parse failed: {error}"))?;
            let digest = wallet_fastpay_transfer_certificate_digest_v3(&certificate)
                .map_err(|error| format!("FastPay transfer certificate invalid: {error}"))?;
            (
                certificate.order.domain,
                certificate.order.recovery.committee_epoch,
                certificate.order.recovery.lock_id,
                digest,
            )
        }
        "unwrap" => {
            let certificate = serde_json::from_slice::<postfiat_types::OwnedUnwrapCertificateV3>(
                &certificate_raw,
            )
            .map_err(|error| format!("FastPay unwrap certificate parse failed: {error}"))?;
            let digest = wallet_fastpay_unwrap_certificate_digest_v3(&certificate)
                .map_err(|error| format!("FastPay unwrap certificate invalid: {error}"))?;
            (
                certificate.order.domain,
                certificate.order.recovery.committee_epoch,
                certificate.order.recovery.lock_id,
                digest,
            )
        }
        _ => return Err("--operation must be transfer or unwrap".to_string()),
    };
    if domain != capabilities.domain || committee_epoch != capabilities.committee_epoch {
        return Err("FastPay certificate does not match the live governed capability".to_string());
    }

    let validator_keys =
        load_fastpay_v3_validator_keys(committee_file, validators_file, &capabilities)?;

    let apply_response: serde_json::Value =
        serde_json::from_slice(&fs::read(apply_response_file).map_err(|error| {
            format!("FastPay apply response read failed at {apply_response_file}: {error}")
        })?)
        .map_err(|error| format!("FastPay apply response parse failed: {error}"))?;
    let validator_pks = validator_keys
        .iter()
        .map(|(validator_id, public_key_hex)| (validator_id.clone(), public_key_hex.clone()))
        .collect::<Vec<_>>();
    // The certificate domain only carries a genesis digest. The caller supplies
    // the trusted genesis to select the object-owner scheme for offline checks.
    let owner_account = if let Some(path) = flag_value(flags, "--genesis-file") {
        let json = fs::read_to_string(path).map_err(|err| err.to_string())?;
        let genesis = postfiat_types::Genesis::from_json(&json).map_err(|err| err.to_string())?;
        genesis.validate()?;
        if postfiat_execution::genesis_hash(&genesis) != capabilities.domain.genesis_hash {
            return Err("FastPay certificate genesis mismatch".into());
        }
        if let Some(hash) = genesis.root_account_hash {
            let path = flag_value(flags, "--owner-account-file")
                .ok_or("root profile requires finalized owner account state")?;
            let account: postfiat_types::Account =
                serde_json::from_reader(fs::File::open(path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            let root = account
                .root_authority
                .as_ref()
                .ok_or("missing appointment")?;
            let bytes = postfiat_crypto_provider::hex_to_bytes(&root.root_public_key_hex)
                .map_err(|e| e.to_string())?;
            if postfiat_types::root_accounts::RootAddress::derive(
                hash,
                bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| "invalid root key")?,
            )
            .to_string()
                != account.address
            {
                return Err("owner root address mismatch".into());
            }
            Some(account)
        } else {
            None
        }
    } else {
        None
    };
    let authority = match owner_account.as_ref() {
        Some(account) => postfiat_execution::OwnedAccountAuthority::Appointed(Some(account)),
        None => postfiat_execution::OwnedAccountAuthority::Legacy,
    };
    let context = postfiat_execution::FastPayRecoveryVerificationContext {
        validator_public_keys: &validator_pks,
        expected_domain: &capabilities.domain,
        committee_epoch: capabilities.committee_epoch,
        policy: &capabilities.policy,
        quorum: capabilities.quorum,
        // A client check without a chain height: the largest bound; the
        // node applies the bound of its height.
        // Capabilities do not carry the governed strict-vote height.
        strict_votes: false,
        profile_rules: postfiat_types::FastPayProfileRules::COMPACT,
    };
    let verified_votes = match operation {
        "transfer" => {
            let certificate = serde_json::from_slice::<postfiat_types::OwnedTransferCertificateV3>(
                &certificate_raw,
            )
            .map_err(|error| format!("FastPay transfer certificate parse failed: {error}"))?;
            postfiat_execution::verify_owned_transfer_certificate_v3_with_owner_profile(
                &certificate,
                context,
                capabilities.current_height,
                authority,
            )
        }
        "unwrap" => {
            let certificate = serde_json::from_slice::<postfiat_types::OwnedUnwrapCertificateV3>(
                &certificate_raw,
            )
            .map_err(|error| format!("FastPay unwrap certificate parse failed: {error}"))?;
            postfiat_execution::verify_owned_unwrap_certificate_v3_with_owner_profile(
                &certificate,
                context,
                capabilities.current_height,
                authority,
            )
        }
        _ => unreachable!("operation checked while parsing the certificate"),
    }
    .map_err(|error| format!("compact FastPay certificate verification failed: {error:?}"))?;
    let verified_effects = match operation {
        "transfer" => {
            let certificate: postfiat_types::OwnedTransferCertificateV3 =
                serde_json::from_slice(&certificate_raw).map_err(|error| error.to_string())?;
            let mut objects = postfiat_execution::owned_transfer_outputs_for_account(
                owner_account.as_ref(),
                &certificate.owner_pubkey_hex,
                &postfiat_execution::transfer_v3_semantic_order(&certificate.order),
                Some(&certificate.order.recovery.lock_id),
            )
            .map_err(|error| format!("FastPay output derivation failed: {error:?}"))?;
            for object in &mut objects {
                object.version = capabilities.mint_version.unwrap_or(1);
            }
            serde_json::json!({ "created_objects": objects })
        }
        "unwrap" => {
            let certificate: postfiat_types::OwnedUnwrapCertificateV3 =
                serde_json::from_slice(&certificate_raw).map_err(|error| error.to_string())?;
            serde_json::json!({
                "consumed_count": certificate.order.inputs.len(),
                "credited": certificate.order.amount,
                "credited_to": certificate.order.to_address,
            })
        }
        _ => unreachable!("operation already verified"),
    };
    if apply_response
        .get("schema")
        .and_then(serde_json::Value::as_str)
        == Some("postfiat-fastpay-certificate-finality-v1")
    {
        if apply_response
            .get("certificate_final")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
        {
            return Err("compact FastPay response is not certificate-final".to_string());
        }
        let expected_method = match operation {
            "transfer" => "owned_apply_v3",
            "unwrap" => "owned_unwrap_apply_v3",
            _ => unreachable!("operation checked while parsing the certificate"),
        };
        if apply_response
            .get("method")
            .and_then(serde_json::Value::as_str)
            != Some(expected_method)
        {
            return Err("compact FastPay response method does not match the operation".to_string());
        }
        let response_quorum = apply_response
            .get("certificate_quorum")
            .and_then(serde_json::Value::as_u64)
            .and_then(|value| usize::try_from(value).ok());
        let response_vote_count = apply_response
            .get("certificate_vote_count")
            .and_then(serde_json::Value::as_u64)
            .and_then(|value| usize::try_from(value).ok());
        let committee_validator_count_mismatch = apply_response
            .get("committee_validator_count")
            .filter(|value| !value.is_null())
            .is_some_and(|value| {
                value.as_u64().and_then(|count| usize::try_from(count).ok())
                    != Some(capabilities.validator_count)
            });
        let committee_epoch_mismatch = apply_response
            .get("committee_epoch")
            .filter(|value| !value.is_null())
            .is_some_and(|value| value.as_u64() != Some(capabilities.committee_epoch));
        if response_quorum != Some(capabilities.quorum)
            || response_vote_count != Some(verified_votes)
            || committee_validator_count_mismatch
            || committee_epoch_mismatch
        {
            return Err(
                "compact FastPay response counts do not match the verified certificate".to_string(),
            );
        }
        let acknowledgement_values = apply_response
            .get("apply_acknowledgements")
            .and_then(serde_json::Value::as_array)
            .ok_or("compact FastPay finality omitted the signed apply acknowledgement quorum")?;
        let mut acknowledgements = Vec::new();
        let mut seen = BTreeSet::new();
        let mut terminal_state_digest = None;
        let mut order_digest = None;
        for value in acknowledgement_values {
            let Ok(acknowledgement) =
                serde_json::from_value::<postfiat_types::FastPayApplyAckV1>(value.clone())
            else {
                continue;
            };
            if !seen.insert(acknowledgement.validator_id.clone()) {
                continue;
            }
            let Some(public_key_hex) = validator_keys.get(&acknowledgement.validator_id) else {
                continue;
            };
            if acknowledgement.domain != domain
                || acknowledgement.committee_epoch != committee_epoch
                || acknowledgement.lock_id != lock_id
                || acknowledgement.certificate_digest != certificate_digest
                || terminal_state_digest
                    .as_ref()
                    .is_some_and(|value| value != &acknowledgement.terminal_state_digest)
                || order_digest
                    .as_ref()
                    .is_some_and(|value| value != &acknowledgement.order_digest)
                || wallet_verify_fastpay_apply_ack_v1(&acknowledgement, public_key_hex).is_err()
            {
                continue;
            }
            terminal_state_digest = Some(acknowledgement.terminal_state_digest.clone());
            order_digest = Some(acknowledgement.order_digest.clone());
            acknowledgements.push(acknowledgement);
        }
        acknowledgements.sort_by(|left, right| left.validator_id.cmp(&right.validator_id));
        if acknowledgements.len() < capabilities.quorum {
            return Err(format!(
                "compact FastPay finality has {}/{} authenticated durable acknowledgements",
                acknowledgements.len(),
                capabilities.quorum
            ));
        }
        return write_json_output(
            output,
            &serde_json::json!({
                "schema": "postfiat-fastpay-apply-verification-v1",
                "operation": operation,
                "lock_id": lock_id,
                "certificate_digest": certificate_digest,
                "quorum": capabilities.quorum,
                "certificate_votes_verified": verified_votes,
                "authenticated_acknowledgements": acknowledgements,
                "verified_effects": verified_effects,
            }),
        );
    }
    let rows = apply_response
        .get("validators")
        .and_then(serde_json::Value::as_array)
        .ok_or("FastPay apply response omitted validator results")?;
    let mut accepted = Vec::new();
    let mut seen = BTreeSet::new();
    let mut terminal_state_digest = None;
    let mut order_digest = None;
    for row in rows {
        if row.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
            continue;
        }
        let Some(validator_id) = row.get("validator_id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if !seen.insert(validator_id.to_string()) {
            continue;
        }
        let Some(public_key_hex) = validator_keys.get(validator_id) else {
            continue;
        };
        let Some(result) = row.get("result") else {
            continue;
        };
        let Ok(acknowledgement) =
            serde_json::from_value::<postfiat_types::FastPayApplyAckV1>(result.clone())
        else {
            continue;
        };
        if acknowledgement.validator_id != validator_id
            || acknowledgement.domain != domain
            || acknowledgement.committee_epoch != committee_epoch
            || acknowledgement.lock_id != lock_id
            || acknowledgement.certificate_digest != certificate_digest
            || terminal_state_digest
                .as_ref()
                .is_some_and(|value| value != &acknowledgement.terminal_state_digest)
            || order_digest
                .as_ref()
                .is_some_and(|value| value != &acknowledgement.order_digest)
            || wallet_verify_fastpay_apply_ack_v1(&acknowledgement, public_key_hex).is_err()
        {
            continue;
        }
        terminal_state_digest = Some(acknowledgement.terminal_state_digest.clone());
        order_digest = Some(acknowledgement.order_digest.clone());
        accepted.push(acknowledgement);
    }
    accepted.sort_by(|left, right| left.validator_id.cmp(&right.validator_id));
    if accepted.len() < capabilities.quorum {
        return Err(format!(
            "FastPay apply has {}/{} authenticated durable acknowledgements",
            accepted.len(),
            capabilities.quorum
        ));
    }
    write_json_output(
        output,
        &serde_json::json!({
            "schema": "postfiat-fastpay-apply-verification-v1",
            "operation": operation,
            "lock_id": lock_id,
            "certificate_digest": certificate_digest,
            "quorum": capabilities.quorum,
            "authenticated_acknowledgements": accepted,
            "certificate_votes_verified": verified_votes,
            "verified_effects": verified_effects,
        }),
    )
}

fn payment_v2_memos_from_flags(flags: &[String]) -> Result<Vec<PaymentMemo>, String> {
    let memo_type = flag_value(flags, "--memo-type").unwrap_or("").to_string();
    let memo_format = flag_value(flags, "--memo-format").unwrap_or("").to_string();
    let memo_data = flag_value(flags, "--memo-data").unwrap_or("").to_string();
    if memo_type.is_empty() && memo_format.is_empty() && memo_data.is_empty() {
        return Ok(Vec::new());
    }
    let memo = PaymentMemo {
        memo_type,
        memo_format,
        memo_data,
    };
    memo.validate()
        .map_err(|error| format!("payment memo invalid: {error}"))?;
    Ok(vec![memo])
}

fn read_wallet_backup_file(path: &str) -> Result<WalletBackupFile, String> {
    validate_secret_file_permissions(path, "wallet backup")?;
    let raw = fs::read_to_string(path)
        .map_err(|error| format!("wallet backup read failed at {path}: {error}"))?;
    let backup = serde_json::from_str::<WalletBackupFile>(&raw)
        .map_err(|error| format!("wallet backup parse failed at {path}: {error}"))?;
    wallet_identity_from_backup(&backup)
        .map_err(|error| format!("wallet backup validation failed at {path}: {error}"))?;
    Ok(backup)
}

fn write_json_output<T: serde::Serialize>(output: &str, value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|error| format!("JSON serialization failed: {error}"))?;
    if output == "-" {
        println!("{json}");
        return Ok(());
    }
    fs::write(output, format!("{json}\n"))
        .map_err(|error| format!("JSON file write failed at {output}: {error}"))
}

fn write_private_json_output<T: serde::Serialize>(output: &str, value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|error| format!("JSON serialization failed: {error}"))?;
    if output == "-" {
        println!("{json}");
        return Ok(());
    }
    write_private_file(output, format!("{json}\n").as_bytes())
}

#[cfg(unix)]
fn write_private_file(path: &str, payload: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| format!("private JSON file open failed at {path}: {error}"))?;
    file.write_all(payload)
        .map_err(|error| format!("private JSON file write failed at {path}: {error}"))?;
    let mut permissions = file
        .metadata()
        .map_err(|error| format!("private JSON file metadata failed at {path}: {error}"))?
        .permissions();
    permissions.set_mode(0o600);
    file.set_permissions(permissions)
        .map_err(|error| format!("private JSON file permissions failed at {path}: {error}"))
}

#[cfg(not(unix))]
fn write_private_file(path: &str, payload: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|error| format!("private JSON file open failed at {path}: {error}"))?;
    file.write_all(payload)
        .map_err(|error| format!("private JSON file write failed at {path}: {error}"))
}

fn request_kind(flags: &[String]) -> Result<Option<RpcRequestKind>, String> {
    let Some(kind) = flag_value(flags, "--expect-kind") else {
        return Ok(None);
    };
    request_kind_for_method(kind, flags)
}

/// The request kind for a method name; `flags` supplies kind parameters such
/// as `--validators`. Shared by `validate-request --expect-kind` and by the
/// `request` builder's pre-write validation.
fn request_kind_for_method(kind: &str, flags: &[String]) -> Result<Option<RpcRequestKind>, String> {
    match kind {
        METHOD_STATUS => Ok(Some(RpcRequestKind::Status)),
        METHOD_SERVER_INFO => Ok(Some(RpcRequestKind::ServerInfo)),
        METHOD_METRICS => Ok(Some(RpcRequestKind::Metrics)),
        METHOD_LEDGER => Ok(Some(RpcRequestKind::Ledger)),
        METHOD_VERIFY_STATE => Ok(Some(RpcRequestKind::VerifyState)),
        METHOD_VERIFY_BLOCKS => Ok(Some(RpcRequestKind::VerifyBlocks)),
        METHOD_VERIFY_BRIDGE => Ok(Some(RpcRequestKind::VerifyBridge)),
        METHOD_VERIFY_MEMPOOL => Ok(Some(RpcRequestKind::VerifyMempool)),
        METHOD_VERIFY_SHIELDED => Ok(Some(RpcRequestKind::VerifyShielded)),
        METHOD_VALIDATE_LOCAL_KEYS => {
            let validators = flag_value(flags, "--validators")
                .map(|value| {
                    value
                        .parse::<u32>()
                        .map_err(|_| "--validators must be a u32".to_string())
                })
                .transpose()?;
            Ok(Some(RpcRequestKind::ValidateLocalKeys { validators }))
        }
        METHOD_ACCOUNT => Ok(Some(RpcRequestKind::Account)),
        METHOD_ACCOUNT_TX => Ok(Some(RpcRequestKind::AccountTx)),
        METHOD_ACCOUNT_TX_INDEX_STATUS => Ok(Some(RpcRequestKind::AccountTxIndexStatus)),
        METHOD_NAV_RESERVE_PROOF_STATUS => Ok(Some(RpcRequestKind::NavReserveProofStatus)),
        METHOD_VAULT_BRIDGE_ROUTE => Ok(Some(RpcRequestKind::VaultBridgeRoute)),
        METHOD_FEE => Ok(Some(RpcRequestKind::Fee)),
        METHOD_TRANSFER_FEE_QUOTE => Ok(Some(RpcRequestKind::TransferFeeQuote)),
        METHOD_ATOMIC_SWAP_FEE_QUOTE => Ok(Some(RpcRequestKind::AtomicSwapFeeQuote)),
        METHOD_NFT_FEE_QUOTE => Ok(Some(RpcRequestKind::NftFeeQuote)),
        METHOD_MEMPOOL_SUBMIT_SIGNED_ASSET_TRANSACTION => {
            Ok(Some(RpcRequestKind::MempoolSubmitSignedAssetTransaction))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_NFT_TRANSACTION => {
            Ok(Some(RpcRequestKind::MempoolSubmitSignedNftTransaction))
        }
        METHOD_ASSET_FEE_QUOTE => Ok(Some(RpcRequestKind::AssetFeeQuote)),
        METHOD_ESCROW_FEE_QUOTE => Ok(Some(RpcRequestKind::EscrowFeeQuote)),
        METHOD_OFFER_FEE_QUOTE => Ok(Some(RpcRequestKind::OfferFeeQuote)),
        METHOD_ATOMIC_SETTLEMENT_TEMPLATE => Ok(Some(RpcRequestKind::AtomicSettlementTemplate)),
        METHOD_OFFER_INFO => Ok(Some(RpcRequestKind::OfferInfo)),
        METHOD_ACCOUNT_OFFERS => Ok(Some(RpcRequestKind::AccountOffers)),
        METHOD_BOOK_OFFERS => Ok(Some(RpcRequestKind::BookOffers)),
        METHOD_ESCROW_INFO => Ok(Some(RpcRequestKind::EscrowInfo)),
        METHOD_ACCOUNT_ESCROWS => Ok(Some(RpcRequestKind::AccountEscrows)),
        METHOD_NFT_INFO => Ok(Some(RpcRequestKind::NftInfo)),
        METHOD_ACCOUNT_NFTS => Ok(Some(RpcRequestKind::AccountNfts)),
        METHOD_ISSUER_NFTS => Ok(Some(RpcRequestKind::IssuerNfts)),
        METHOD_RECEIPTS => Ok(Some(RpcRequestKind::Receipts)),
        METHOD_TX => Ok(Some(RpcRequestKind::Tx)),
        METHOD_BLOCKS => Ok(Some(RpcRequestKind::Blocks)),
        METHOD_VALIDATORS => Ok(Some(RpcRequestKind::Validators)),
        METHOD_MANIFESTS => Ok(Some(RpcRequestKind::Manifests)),
        METHOD_BATCH_ARCHIVE => Ok(Some(RpcRequestKind::BatchArchive)),
        METHOD_ARCHIVE_WINDOW => Ok(Some(RpcRequestKind::ArchiveWindow)),
        METHOD_MEMPOOL_SUBMIT_TRANSFER => Ok(Some(RpcRequestKind::MempoolSubmitTransfer)),
        METHOD_MEMPOOL_SUBMIT_SIGNED_TRANSFER => {
            Ok(Some(RpcRequestKind::MempoolSubmitSignedTransfer))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_PAYMENT_V2 => {
            Ok(Some(RpcRequestKind::MempoolSubmitSignedPaymentV2))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION => Ok(Some(
            RpcRequestKind::MempoolSubmitSignedAtomicSwapTransaction,
        )),
        METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION_FINALITY => Ok(Some(
            RpcRequestKind::MempoolSubmitSignedAtomicSwapTransactionFinality,
        )),
        METHOD_MEMPOOL_SUBMIT_SIGNED_ESCROW_TRANSACTION => {
            Ok(Some(RpcRequestKind::MempoolSubmitSignedEscrowTransaction))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_OFFER_TRANSACTION => {
            Ok(Some(RpcRequestKind::MempoolSubmitSignedOfferTransaction))
        }
        METHOD_MEMPOOL_STATUS => Ok(Some(RpcRequestKind::MempoolStatus)),
        METHOD_MEMPOOL_BATCH => Ok(Some(RpcRequestKind::MempoolBatch)),
        METHOD_APPLY_BATCH => Ok(Some(RpcRequestKind::ApplyBatch)),
        METHOD_SHIELD_BATCH_MINT => Ok(Some(RpcRequestKind::ShieldBatchMint)),
        METHOD_SHIELD_BATCH_SPEND => Ok(Some(RpcRequestKind::ShieldBatchSpend)),
        METHOD_SHIELD_BATCH_MIGRATE => Ok(Some(RpcRequestKind::ShieldBatchMigrate)),
        METHOD_SHIELD_BATCH_ORCHARD => Ok(Some(RpcRequestKind::ShieldBatchOrchard)),
        METHOD_SHIELD_BATCH_ORCHARD_DEPOSIT => Ok(Some(RpcRequestKind::ShieldBatchOrchardDeposit)),
        METHOD_SHIELD_BATCH_ORCHARD_WITHDRAW => {
            Ok(Some(RpcRequestKind::ShieldBatchOrchardWithdraw))
        }
        METHOD_SHIELD_BATCH_SWAP => Ok(Some(RpcRequestKind::ShieldBatchSwap)),
        METHOD_APPLY_SHIELD_BATCH => Ok(Some(RpcRequestKind::ApplyShieldBatch)),
        METHOD_SHIELD_SCAN => Ok(Some(RpcRequestKind::ShieldScan)),
        METHOD_SHIELD_DISCLOSE => Ok(Some(RpcRequestKind::ShieldDisclose)),
        METHOD_SHIELD_TURNSTILE => Ok(Some(RpcRequestKind::ShieldTurnstile)),
        METHOD_BRIDGE_STATUS => Ok(Some(RpcRequestKind::BridgeStatus)),
        METHOD_NAVCOIN_BRIDGE_ROUTES => Ok(Some(RpcRequestKind::NavcoinBridgeRoutes)),
        METHOD_NAVCOIN_BRIDGE_PACKET => Ok(Some(RpcRequestKind::NavcoinBridgePacket)),
        METHOD_NAVCOIN_BRIDGE_CLAIMS => Ok(Some(RpcRequestKind::NavcoinBridgeClaims)),
        METHOD_NAVCOIN_BRIDGE_SUPPLY_STATUS => Ok(Some(RpcRequestKind::NavcoinBridgeSupplyStatus)),
        METHOD_NAVCOIN_BRIDGE_RECEIPT_REPLAY => {
            Ok(Some(RpcRequestKind::NavcoinBridgeReceiptReplay))
        }
        METHOD_NAVCOIN_BRIDGE_PACKET_PREFLIGHT => {
            Ok(Some(RpcRequestKind::NavcoinBridgePacketPreflight))
        }
        METHOD_VAULT_BRIDGE_STATUS => Ok(Some(RpcRequestKind::VaultBridgeStatus)),
        METHOD_MARKET_OPS_STATUS => Ok(Some(RpcRequestKind::MarketOpsStatus)),
        METHOD_OWNED_OBJECTS => Ok(Some(RpcRequestKind::OwnedObjects)),
        METHOD_OWNED_RECOVERY_STATUS => Ok(Some(RpcRequestKind::OwnedRecoveryStatus)),
        METHOD_OWNED_RECOVERY_CAPABILITIES => Ok(Some(RpcRequestKind::OwnedRecoveryCapabilities)),
        METHOD_OWNED_CERTIFICATE => Ok(Some(RpcRequestKind::OwnedCertificate)),
        METHOD_BRIDGE_BATCH_DOMAIN => Ok(Some(RpcRequestKind::BridgeBatchDomain)),
        METHOD_BRIDGE_BATCH_TRANSFER => Ok(Some(RpcRequestKind::BridgeBatchTransfer)),
        METHOD_BRIDGE_BATCH_PAUSE => Ok(Some(RpcRequestKind::BridgeBatchPause)),
        METHOD_BRIDGE_BATCH_RESUME => Ok(Some(RpcRequestKind::BridgeBatchResume)),
        METHOD_APPLY_BRIDGE_BATCH => Ok(Some(RpcRequestKind::ApplyBridgeBatch)),
        METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY => {
            Ok(Some(RpcRequestKind::MempoolSubmitFastLanePrimary))
        }
        METHOD_FASTSWAP_CAPABILITIES => Ok(Some(RpcRequestKind::FastSwapCapabilities)),
        METHOD_FASTSWAP_PREVIEW => Ok(Some(RpcRequestKind::FastSwapPreview)),
        METHOD_FASTSWAP_PREPARE => Ok(Some(RpcRequestKind::FastSwapPrepare)),
        METHOD_FASTSWAP_COMMIT => Ok(Some(RpcRequestKind::FastSwapCommit)),
        METHOD_FASTSWAP_APPLY => Ok(Some(RpcRequestKind::FastSwapApply)),
        METHOD_FASTSWAP_CATCH_UP => Ok(Some(RpcRequestKind::FastSwapCatchUp)),
        METHOD_FASTSWAP_STATUS => Ok(Some(RpcRequestKind::FastSwapStatus)),
        METHOD_FASTSWAP_EFFECTS => Ok(Some(RpcRequestKind::FastSwapEffects)),
        METHOD_FASTSWAP_VOTES => Ok(Some(RpcRequestKind::FastSwapVotes)),
        METHOD_FASTSWAP_NEW_ROUND_VOTE => Ok(Some(RpcRequestKind::FastSwapNewRoundVote)),
        METHOD_FASTSWAP_PROPOSE_ROUND => Ok(Some(RpcRequestKind::FastSwapProposeRound)),
        METHOD_FASTSWAP_PRECOMMIT => Ok(Some(RpcRequestKind::FastSwapPrecommit)),
        METHOD_FASTSWAP_COMMIT_ROUND => Ok(Some(RpcRequestKind::FastSwapCommitRound)),
        METHOD_FASTSWAP_CANCEL_APPLY => Ok(Some(RpcRequestKind::FastSwapCancelApply)),
        METHOD_FASTLANE_EXIT => Ok(Some(RpcRequestKind::FastLaneExit)),
        METHOD_FASTSWAP_CHECKPOINT_STATUS => Ok(Some(RpcRequestKind::FastSwapCheckpointStatus)),
        METHOD_FASTSWAP_OBJECTS => Ok(Some(RpcRequestKind::FastSwapObjects)),
        METHOD_FASTSWAP_POLICY => Ok(Some(RpcRequestKind::FastSwapPolicy)),
        METHOD_FASTLANE_ASSET_CONTROL_PREVIEW => {
            Ok(Some(RpcRequestKind::FastLaneAssetControlPreview))
        }
        METHOD_FASTLANE_ASSET_CONTROL_PREPARE => {
            Ok(Some(RpcRequestKind::FastLaneAssetControlPrepare))
        }
        METHOD_FASTLANE_ASSET_CONTROL_APPLY => Ok(Some(RpcRequestKind::FastLaneAssetControlApply)),
        METHOD_FASTLANE_ASSET_CONTROL_CATCH_UP => {
            Ok(Some(RpcRequestKind::FastLaneAssetControlCatchUp))
        }
        other => Err(format!(
            "unsupported request kind `{other}`; supported: {}",
            kind_methods_list()
        )),
    }
}

fn response_kind(flags: &[String]) -> Result<Option<RpcResponseKind>, String> {
    let Some(kind) = flag_value(flags, "--expect-kind") else {
        return Ok(None);
    };
    response_kind_for_method(kind, flags)
}

/// Maps a request method name to the response kind that validates its
/// result; shared by `--expect-kind` and by `--request-file` binding.
fn response_kind_for_method(
    kind: &str,
    flags: &[String],
) -> Result<Option<RpcResponseKind>, String> {
    match kind {
        METHOD_STATUS => Ok(Some(RpcResponseKind::Status)),
        METHOD_SERVER_INFO => Ok(Some(RpcResponseKind::ServerInfo)),
        METHOD_METRICS => Ok(Some(RpcResponseKind::Metrics)),
        METHOD_LEDGER => Ok(Some(RpcResponseKind::Ledger)),
        METHOD_VERIFY_STATE => Ok(Some(RpcResponseKind::VerifyState)),
        METHOD_VERIFY_BLOCKS => Ok(Some(RpcResponseKind::VerifyBlocks)),
        METHOD_VERIFY_BRIDGE => Ok(Some(RpcResponseKind::VerifyBridge)),
        METHOD_VERIFY_MEMPOOL => Ok(Some(RpcResponseKind::VerifyMempool)),
        METHOD_VERIFY_SHIELDED => Ok(Some(RpcResponseKind::VerifyShielded)),
        METHOD_VALIDATE_LOCAL_KEYS => {
            let validators = flag_value(flags, "--validators")
                .map(|value| {
                    value
                        .parse::<u32>()
                        .map_err(|_| "--validators must be a u32".to_string())
                })
                .transpose()?;
            Ok(Some(RpcResponseKind::ValidateLocalKeys { validators }))
        }
        METHOD_ACCOUNT => Ok(Some(RpcResponseKind::Account)),
        METHOD_ACCOUNT_TX => Ok(Some(RpcResponseKind::AccountTx)),
        METHOD_ACCOUNT_TX_INDEX_STATUS => Ok(Some(RpcResponseKind::AccountTxIndexStatus)),
        METHOD_NAV_RESERVE_PROOF_STATUS => Ok(Some(RpcResponseKind::NavReserveProofStatus)),
        METHOD_VAULT_BRIDGE_ROUTE => Ok(Some(RpcResponseKind::VaultBridgeRoute)),
        METHOD_FEE => Ok(Some(RpcResponseKind::Fee)),
        METHOD_TRANSFER_FEE_QUOTE => Ok(Some(RpcResponseKind::TransferFeeQuote)),
        METHOD_ATOMIC_SWAP_FEE_QUOTE => Ok(Some(RpcResponseKind::AtomicSwapFeeQuote)),
        METHOD_NFT_FEE_QUOTE => Ok(Some(RpcResponseKind::NftFeeQuote)),
        METHOD_MEMPOOL_SUBMIT_SIGNED_ASSET_TRANSACTION => {
            Ok(Some(RpcResponseKind::MempoolSubmitSignedAssetTransaction))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_NFT_TRANSACTION => {
            Ok(Some(RpcResponseKind::MempoolSubmitSignedNftTransaction))
        }
        METHOD_ASSET_FEE_QUOTE => Ok(Some(RpcResponseKind::AssetFeeQuote)),
        METHOD_ESCROW_FEE_QUOTE => Ok(Some(RpcResponseKind::EscrowFeeQuote)),
        METHOD_OFFER_FEE_QUOTE => Ok(Some(RpcResponseKind::OfferFeeQuote)),
        METHOD_ATOMIC_SETTLEMENT_TEMPLATE => Ok(Some(RpcResponseKind::AtomicSettlementTemplate)),
        METHOD_OFFER_INFO => Ok(Some(RpcResponseKind::OfferInfo)),
        METHOD_ACCOUNT_OFFERS => Ok(Some(RpcResponseKind::AccountOffers)),
        METHOD_BOOK_OFFERS => Ok(Some(RpcResponseKind::BookOffers)),
        METHOD_ESCROW_INFO => Ok(Some(RpcResponseKind::EscrowInfo)),
        METHOD_ACCOUNT_ESCROWS => Ok(Some(RpcResponseKind::AccountEscrows)),
        METHOD_NFT_INFO => Ok(Some(RpcResponseKind::NftInfo)),
        METHOD_ACCOUNT_NFTS => Ok(Some(RpcResponseKind::AccountNfts)),
        METHOD_ISSUER_NFTS => Ok(Some(RpcResponseKind::IssuerNfts)),
        METHOD_RECEIPTS => Ok(Some(RpcResponseKind::Receipts)),
        METHOD_TX => Ok(Some(RpcResponseKind::Tx)),
        METHOD_BLOCKS => Ok(Some(RpcResponseKind::Blocks)),
        METHOD_VALIDATORS => Ok(Some(RpcResponseKind::Validators)),
        METHOD_MANIFESTS => Ok(Some(RpcResponseKind::Manifests)),
        METHOD_BATCH_ARCHIVE => Ok(Some(RpcResponseKind::BatchArchive)),
        METHOD_ARCHIVE_WINDOW => Ok(Some(RpcResponseKind::ArchiveWindow)),
        METHOD_MEMPOOL_SUBMIT_TRANSFER => Ok(Some(RpcResponseKind::MempoolSubmitTransfer)),
        METHOD_MEMPOOL_SUBMIT_SIGNED_TRANSFER => {
            Ok(Some(RpcResponseKind::MempoolSubmitSignedTransfer))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_PAYMENT_V2 => {
            Ok(Some(RpcResponseKind::MempoolSubmitSignedPaymentV2))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION => Ok(Some(
            RpcResponseKind::MempoolSubmitSignedAtomicSwapTransaction,
        )),
        METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION_FINALITY => Ok(Some(
            RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality,
        )),
        METHOD_MEMPOOL_SUBMIT_SIGNED_ESCROW_TRANSACTION => {
            Ok(Some(RpcResponseKind::MempoolSubmitSignedEscrowTransaction))
        }
        METHOD_MEMPOOL_SUBMIT_SIGNED_OFFER_TRANSACTION => {
            Ok(Some(RpcResponseKind::MempoolSubmitSignedOfferTransaction))
        }
        METHOD_MEMPOOL_STATUS => Ok(Some(RpcResponseKind::MempoolStatus)),
        METHOD_MEMPOOL_BATCH => Ok(Some(RpcResponseKind::MempoolBatch)),
        METHOD_APPLY_BATCH => Ok(Some(RpcResponseKind::ApplyBatch)),
        METHOD_SHIELD_BATCH_MINT => Ok(Some(RpcResponseKind::ShieldBatchMint)),
        METHOD_SHIELD_BATCH_SPEND => Ok(Some(RpcResponseKind::ShieldBatchSpend)),
        METHOD_SHIELD_BATCH_MIGRATE => Ok(Some(RpcResponseKind::ShieldBatchMigrate)),
        METHOD_SHIELD_BATCH_ORCHARD => Ok(Some(RpcResponseKind::ShieldBatchOrchard)),
        METHOD_SHIELD_BATCH_ORCHARD_DEPOSIT => Ok(Some(RpcResponseKind::ShieldBatchOrchardDeposit)),
        METHOD_SHIELD_BATCH_ORCHARD_WITHDRAW => {
            Ok(Some(RpcResponseKind::ShieldBatchOrchardWithdraw))
        }
        METHOD_SHIELD_BATCH_SWAP => Ok(Some(RpcResponseKind::ShieldBatchSwap)),
        METHOD_APPLY_SHIELD_BATCH => Ok(Some(RpcResponseKind::ApplyShieldBatch)),
        METHOD_SHIELD_SCAN => Ok(Some(RpcResponseKind::ShieldScan)),
        METHOD_SHIELD_DISCLOSE => Ok(Some(RpcResponseKind::ShieldDisclose)),
        METHOD_SHIELD_TURNSTILE => Ok(Some(RpcResponseKind::ShieldTurnstile)),
        METHOD_BRIDGE_STATUS => Ok(Some(RpcResponseKind::BridgeStatus)),
        METHOD_NAVCOIN_BRIDGE_ROUTES => Ok(Some(RpcResponseKind::NavcoinBridgeRoutes)),
        METHOD_NAVCOIN_BRIDGE_PACKET => Ok(Some(RpcResponseKind::NavcoinBridgePacket)),
        METHOD_NAVCOIN_BRIDGE_CLAIMS => Ok(Some(RpcResponseKind::NavcoinBridgeClaims)),
        METHOD_NAVCOIN_BRIDGE_SUPPLY_STATUS => Ok(Some(RpcResponseKind::NavcoinBridgeSupplyStatus)),
        METHOD_NAVCOIN_BRIDGE_RECEIPT_REPLAY => {
            Ok(Some(RpcResponseKind::NavcoinBridgeReceiptReplay))
        }
        METHOD_NAVCOIN_BRIDGE_PACKET_PREFLIGHT => {
            Ok(Some(RpcResponseKind::NavcoinBridgePacketPreflight))
        }
        METHOD_VAULT_BRIDGE_STATUS => Ok(Some(RpcResponseKind::VaultBridgeStatus)),
        METHOD_MARKET_OPS_STATUS => Ok(Some(RpcResponseKind::MarketOpsStatus)),
        METHOD_OWNED_OBJECTS => Ok(Some(RpcResponseKind::OwnedObjects)),
        METHOD_OWNED_RECOVERY_STATUS => Ok(Some(RpcResponseKind::OwnedRecoveryStatus)),
        METHOD_OWNED_RECOVERY_CAPABILITIES => Ok(Some(RpcResponseKind::OwnedRecoveryCapabilities)),
        METHOD_OWNED_CERTIFICATE => Ok(Some(RpcResponseKind::OwnedCertificate)),
        METHOD_BRIDGE_BATCH_DOMAIN => Ok(Some(RpcResponseKind::BridgeBatchDomain)),
        METHOD_BRIDGE_BATCH_TRANSFER => Ok(Some(RpcResponseKind::BridgeBatchTransfer)),
        METHOD_BRIDGE_BATCH_PAUSE => Ok(Some(RpcResponseKind::BridgeBatchPause)),
        METHOD_BRIDGE_BATCH_RESUME => Ok(Some(RpcResponseKind::BridgeBatchResume)),
        METHOD_APPLY_BRIDGE_BATCH => Ok(Some(RpcResponseKind::ApplyBridgeBatch)),
        METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY => {
            Ok(Some(RpcResponseKind::MempoolSubmitFastLanePrimary))
        }
        METHOD_FASTSWAP_CAPABILITIES => Ok(Some(RpcResponseKind::FastSwapCapabilities)),
        METHOD_FASTSWAP_PREVIEW => Ok(Some(RpcResponseKind::FastSwapPreview)),
        METHOD_FASTSWAP_PREPARE
        | METHOD_FASTSWAP_COMMIT
        | METHOD_FASTSWAP_APPLY
        | METHOD_FASTSWAP_CATCH_UP
        | METHOD_FASTSWAP_PROPOSE_ROUND
        | METHOD_FASTSWAP_PRECOMMIT
        | METHOD_FASTSWAP_COMMIT_ROUND
        | METHOD_FASTSWAP_CANCEL_APPLY
        | METHOD_FASTLANE_ASSET_CONTROL_PREPARE
        | METHOD_FASTLANE_ASSET_CONTROL_APPLY
        | METHOD_FASTLANE_ASSET_CONTROL_CATCH_UP => Ok(Some(RpcResponseKind::FastSwapVote)),
        METHOD_FASTSWAP_STATUS => Ok(Some(RpcResponseKind::FastSwapStatus)),
        METHOD_FASTSWAP_EFFECTS => Ok(Some(RpcResponseKind::FastSwapEffects)),
        METHOD_FASTSWAP_VOTES => Ok(Some(RpcResponseKind::FastSwapVoteEvidence)),
        METHOD_FASTSWAP_NEW_ROUND_VOTE => Ok(Some(RpcResponseKind::FastSwapNewRoundVote)),
        METHOD_FASTLANE_EXIT => Ok(Some(RpcResponseKind::FastLaneExitVote)),
        METHOD_FASTSWAP_CHECKPOINT_STATUS => Ok(Some(RpcResponseKind::FastSwapCheckpointStatus)),
        METHOD_FASTSWAP_OBJECTS => Ok(Some(RpcResponseKind::FastSwapObjects)),
        METHOD_FASTSWAP_POLICY => Ok(Some(RpcResponseKind::FastSwapPolicy)),
        METHOD_FASTLANE_ASSET_CONTROL_PREVIEW => {
            Ok(Some(RpcResponseKind::FastLaneAssetControlPreview))
        }
        other => Err(format!(
            "unsupported response kind `{other}`; supported: {}",
            kind_methods_list()
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResponseDomainContext {
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
}

fn response_domain_context(flags: &[String]) -> Result<Option<ResponseDomainContext>, String> {
    let chain_id = flag_value(flags, "--chain-id");
    let genesis_hash = flag_value(flags, "--genesis-hash");
    let protocol_version = flag_value(flags, "--protocol-version");
    if chain_id.is_none() && genesis_hash.is_none() && protocol_version.is_none() {
        return Ok(None);
    }
    let chain_id = chain_id.ok_or("missing --chain-id")?;
    if chain_id.trim().is_empty() {
        return Err("--chain-id must be nonempty".to_string());
    }
    let genesis_hash = genesis_hash.ok_or("missing --genesis-hash")?;
    if !is_lower_hex_len(genesis_hash, 96) {
        return Err("--genesis-hash must be 96 lowercase hex characters".to_string());
    }
    let protocol_version = protocol_version
        .ok_or("missing --protocol-version")?
        .parse::<u32>()
        .map_err(|_| "--protocol-version must be a u32".to_string())?;
    Ok(Some(ResponseDomainContext {
        chain_id: chain_id.to_string(),
        genesis_hash: genesis_hash.to_string(),
        protocol_version,
    }))
}

fn batch_archive_context(
    expected_kind: Option<RpcResponseKind>,
    domain_context: Option<&ResponseDomainContext>,
) -> Result<Option<BatchArchiveValidationContext>, String> {
    let Some(domain_context) = domain_context else {
        return Ok(None);
    };
    if expected_kind == Some(RpcResponseKind::BatchArchive) {
        return Ok(Some(BatchArchiveValidationContext {
            chain_id: domain_context.chain_id.clone(),
            genesis_hash: domain_context.genesis_hash.clone(),
            protocol_version: domain_context.protocol_version,
        }));
    }
    if matches!(
        expected_kind,
        Some(
            RpcResponseKind::AtomicSwapFeeQuote
                | RpcResponseKind::MempoolSubmitSignedAtomicSwapTransaction
                | RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality
        )
    ) {
        return Ok(None);
    }
    Err(
        "response domain context flags require an atomic swap response or --expect-kind batch_archive"
            .to_string(),
    )
}

fn validate_response_domain(
    expected: Option<&ResponseDomainContext>,
    chain_id: &str,
    genesis_hash: &str,
    protocol_version: u32,
) -> Result<(), String> {
    let Some(expected) = expected else {
        return Ok(());
    };
    if chain_id != expected.chain_id
        || genesis_hash != expected.genesis_hash
        || protocol_version != expected.protocol_version
    {
        return Err(
            "atomic swap response domain does not match --chain-id/--genesis-hash/--protocol-version"
                .to_string(),
        );
    }
    Ok(())
}

fn owned_certificate_selector_flags(flags: &[String]) -> Result<OwnedCertificateSelector, String> {
    match (
        flag_value(flags, "--lock-id"),
        flag_value(flags, "--certificate-digest"),
    ) {
        (Some(lock_id), None) => Ok(OwnedCertificateSelector::LockId(lock_id.to_string())),
        (None, Some(certificate_digest)) => Ok(OwnedCertificateSelector::CertificateDigest(
            certificate_digest.to_string(),
        )),
        (Some(_), Some(_)) => Err(
            "owned_certificate takes exactly one of --lock-id or --certificate-digest".to_string(),
        ),
        (None, None) => Err("missing --lock-id or --certificate-digest".to_string()),
    }
}

/// Refuses any flag of `command` that is not in `known`. Flags come in
/// flag-value pairs, so a value is never taken for a flag. Other commands
/// ignore a flag they do not know; this is for one whose safety depends on a
/// flag being recognised.
fn require_known_flags(flags: &[String], command: &str, known: &[&str]) -> Result<(), String> {
    for pair in flags.chunks(2) {
        if !known.contains(&pair[0].as_str()) {
            return Err(format!("unknown flag `{}` for {command}", pair[0]));
        }
    }
    Ok(())
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|window| window[0] == flag)
        .map(|window| window[1].as_str())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|arg| arg == flag)
}

fn required_json_input(
    args: &[String],
    inline_flag: &str,
    file_flag: &str,
    label: &str,
) -> Result<String, String> {
    match (flag_value(args, inline_flag), flag_value(args, file_flag)) {
        (Some(_), Some(_)) => Err(format!(
            "{label} must use either {inline_flag} or {file_flag}, not both"
        )),
        (Some(value), None) if !value.trim().is_empty() => Ok(value.to_string()),
        (Some(_), None) => Err(format!("{inline_flag} must be nonempty")),
        (None, Some(path)) => {
            let value = fs::read_to_string(path)
                .map_err(|error| format!("failed to read {label} file `{path}`: {error}"))?;
            if value.trim().is_empty() {
                return Err(format!("{label} file `{path}` is empty"));
            }
            Ok(value)
        }
        (None, None) => Err(format!("missing {inline_flag} or {file_flag}")),
    }
}

fn required_secret_flag(
    args: &[String],
    inline_flag: &str,
    file_flag: &str,
    label: &str,
) -> Result<Zeroizing<String>, String> {
    match (flag_value(args, inline_flag), flag_value(args, file_flag)) {
        (Some(_), Some(_)) => Err(format!(
            "{label} must use either {inline_flag} or {file_flag}, not both"
        )),
        (Some(value), None) => Ok(Zeroizing::new(value.to_string())),
        (None, Some(path)) => read_secret_file(path, label),
        (None, None) => Err(format!("missing {inline_flag} or {file_flag}")),
    }
}

fn read_secret_file(path: &str, label: &str) -> Result<Zeroizing<String>, String> {
    validate_secret_file_permissions(path, label)?;
    let raw = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {label} file `{path}`: {error}"))?;
    let value = raw.trim().to_string();
    if value.is_empty() {
        return Err(format!("{label} file `{path}` is empty"));
    }
    Ok(Zeroizing::new(value))
}

#[cfg(unix)]
fn validate_secret_file_permissions(path: &str, label: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = fs::metadata(path)
        .map_err(|error| format!("failed to inspect {label} file `{path}`: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{label} file `{path}` is not a regular file"));
    }
    let mode = metadata.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(format!(
            "{label} file `{path}` must not be group/world readable or writable"
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn validate_secret_file_permissions(path: &str, label: &str) -> Result<(), String> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("failed to inspect {label} file `{path}`: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{label} file `{path}` is not a regular file"));
    }
    Ok(())
}

fn optional_usize_flag(args: &[String], flag: &str) -> Result<Option<usize>, String> {
    flag_value(args, flag)
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| format!("{flag} must be a usize"))
        })
        .transpose()
}

fn optional_u32_flag(args: &[String], flag: &str) -> Result<Option<u32>, String> {
    flag_value(args, flag)
        .map(|value| {
            value
                .parse::<u32>()
                .map_err(|_| format!("{flag} must be a u32"))
        })
        .transpose()
}

fn optional_u64_flag(args: &[String], flag: &str) -> Result<Option<u64>, String> {
    flag_value(args, flag)
        .map(|value| {
            value
                .parse::<u64>()
                .map_err(|_| format!("{flag} must be a u64"))
        })
        .transpose()
}

fn optional_string(args: &[String], flag: &str) -> Option<String> {
    flag_value(args, flag).map(str::to_string)
}

fn is_lower_hex_len(value: &str, expected_len: usize) -> bool {
    value.len() == expected_len
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn u64_flag(args: &[String], flag: &str) -> Result<u64, String> {
    flag_value(args, flag)
        .ok_or_else(|| format!("missing {flag}"))?
        .parse::<u64>()
        .map_err(|_| format!("{flag} must be a u64"))
}

fn u32_flag(args: &[String], flag: &str) -> Result<u32, String> {
    let value = u64_flag(args, flag)?;
    u32::try_from(value).map_err(|_| format!("{flag} must be a u32"))
}

/// Every method the `request` builder accepts, outside the FastSwap family.
/// With `FASTSWAP_REQUEST_METHODS` this is the single source for the help
/// text and the three "unsupported ..." error messages, so they cannot drift
/// apart again. `validate-request --expect-kind` and `validate-response
/// --expect-kind` accept every builder method except `BUILDER_ONLY_METHODS`.
const CORE_REQUEST_METHODS: &[&str] = &[
    METHOD_STATUS,
    METHOD_SERVER_INFO,
    METHOD_METRICS,
    METHOD_LEDGER,
    METHOD_VERIFY_STATE,
    METHOD_VERIFY_BLOCKS,
    METHOD_VERIFY_BRIDGE,
    METHOD_VERIFY_MEMPOOL,
    METHOD_VERIFY_SHIELDED,
    METHOD_VALIDATE_LOCAL_KEYS,
    METHOD_ACCOUNT,
    METHOD_ACCOUNT_TX,
    METHOD_ACCOUNT_TX_INDEX_STATUS,
    METHOD_NAV_RESERVE_PROOF_STATUS,
    METHOD_VAULT_BRIDGE_ROUTE,
    METHOD_FEE,
    METHOD_TRANSFER_FEE_QUOTE,
    METHOD_ATOMIC_SWAP_FEE_QUOTE,
    METHOD_NFT_FEE_QUOTE,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ASSET_TRANSACTION,
    METHOD_MEMPOOL_SUBMIT_SIGNED_NFT_TRANSACTION,
    METHOD_ASSET_FEE_QUOTE,
    METHOD_ESCROW_FEE_QUOTE,
    METHOD_OFFER_FEE_QUOTE,
    METHOD_ATOMIC_SETTLEMENT_TEMPLATE,
    METHOD_OFFER_INFO,
    METHOD_ACCOUNT_OFFERS,
    METHOD_BOOK_OFFERS,
    METHOD_ESCROW_INFO,
    METHOD_ACCOUNT_ESCROWS,
    METHOD_NFT_INFO,
    METHOD_ACCOUNT_NFTS,
    METHOD_ISSUER_NFTS,
    METHOD_RECEIPTS,
    METHOD_TX,
    METHOD_BLOCKS,
    METHOD_VALIDATORS,
    METHOD_MANIFESTS,
    METHOD_BATCH_ARCHIVE,
    METHOD_ARCHIVE_WINDOW,
    METHOD_MEMPOOL_SUBMIT_TRANSFER,
    METHOD_MEMPOOL_SUBMIT_SIGNED_TRANSFER,
    METHOD_MEMPOOL_SUBMIT_SIGNED_PAYMENT_V2,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION_FINALITY,
    METHOD_MEMPOOL_SUBMIT_SIGNED_ESCROW_TRANSACTION,
    METHOD_MEMPOOL_SUBMIT_SIGNED_OFFER_TRANSACTION,
    METHOD_MEMPOOL_STATUS,
    METHOD_MEMPOOL_BATCH,
    METHOD_APPLY_BATCH,
    METHOD_SHIELD_BATCH_MINT,
    METHOD_SHIELD_BATCH_SPEND,
    METHOD_SHIELD_BATCH_MIGRATE,
    METHOD_SHIELD_BATCH_ORCHARD,
    METHOD_SHIELD_BATCH_ORCHARD_DEPOSIT,
    METHOD_SHIELD_BATCH_ORCHARD_WITHDRAW,
    METHOD_SHIELD_BATCH_SWAP,
    METHOD_APPLY_SHIELD_BATCH,
    METHOD_SHIELD_SCAN,
    METHOD_SHIELD_DISCLOSE,
    METHOD_SHIELD_TURNSTILE,
    METHOD_BRIDGE_STATUS,
    METHOD_NAVCOIN_BRIDGE_ROUTES,
    METHOD_NAVCOIN_BRIDGE_PACKET,
    METHOD_NAVCOIN_BRIDGE_CLAIMS,
    METHOD_NAVCOIN_BRIDGE_SUPPLY_STATUS,
    METHOD_NAVCOIN_BRIDGE_RECEIPT_REPLAY,
    METHOD_NAVCOIN_BRIDGE_PACKET_PREFLIGHT,
    METHOD_VAULT_BRIDGE_STATUS,
    METHOD_MARKET_OPS_STATUS,
    METHOD_OWNED_OBJECTS,
    METHOD_OWNED_RECOVERY_STATUS,
    METHOD_OWNED_RECOVERY_CAPABILITIES,
    METHOD_OWNED_CERTIFICATE,
    METHOD_BRIDGE_BATCH_DOMAIN,
    METHOD_BRIDGE_BATCH_TRANSFER,
    METHOD_BRIDGE_BATCH_PAUSE,
    METHOD_BRIDGE_BATCH_RESUME,
    METHOD_APPLY_BRIDGE_BATCH,
];

/// The FastSwap / FastLane methods the `request` builder accepts.
const FASTSWAP_REQUEST_METHODS: &[&str] = &[
    METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY,
    METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY_FINALITY,
    METHOD_FASTSWAP_CAPABILITIES,
    METHOD_FASTSWAP_PREVIEW,
    METHOD_FASTSWAP_PREPARE,
    METHOD_FASTSWAP_COMMIT,
    METHOD_FASTSWAP_APPLY,
    METHOD_FASTSWAP_CATCH_UP,
    METHOD_FASTSWAP_STATUS,
    METHOD_FASTSWAP_EFFECTS,
    METHOD_FASTSWAP_NEW_ROUND_VOTE,
    METHOD_FASTSWAP_PROPOSE_ROUND,
    METHOD_FASTSWAP_PRECOMMIT,
    METHOD_FASTSWAP_COMMIT_ROUND,
    METHOD_FASTSWAP_CANCEL_APPLY,
    METHOD_FASTLANE_EXIT,
    METHOD_FASTSWAP_CHECKPOINT_STATUS,
    METHOD_FASTSWAP_OBJECTS,
    METHOD_FASTSWAP_POLICY,
    METHOD_FASTLANE_ASSET_CONTROL_PREVIEW,
    METHOD_FASTLANE_ASSET_CONTROL_PREPARE,
    METHOD_FASTLANE_ASSET_CONTROL_APPLY,
    METHOD_FASTLANE_ASSET_CONTROL_CATCH_UP,
    METHOD_FASTSWAP_VOTES,
];

/// Methods the `request` builder accepts that have no request or response
/// kind: `request_kind_for_method` and `response_kind_for_method` reject them,
/// so the builder writes them without params validation and the two kind
/// errors must not list them.
const BUILDER_ONLY_METHODS: &[&str] = &[METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY_FINALITY];

/// Every method the `request` builder accepts, core then FastSwap.
fn builder_methods() -> impl Iterator<Item = &'static str> {
    CORE_REQUEST_METHODS
        .iter()
        .chain(FASTSWAP_REQUEST_METHODS)
        .copied()
}

/// Every method `--expect-kind` accepts in `validate-request` and in
/// `validate-response`: the builder methods minus `BUILDER_ONLY_METHODS`.
fn kind_methods() -> impl Iterator<Item = &'static str> {
    builder_methods().filter(|method| !BUILDER_ONLY_METHODS.contains(method))
}

fn builder_methods_list() -> String {
    builder_methods().collect::<Vec<_>>().join(", ")
}

fn kind_methods_list() -> String {
    kind_methods().collect::<Vec<_>>().join(", ")
}

fn print_usage() {
    eprintln!(
        r#"usage:
  postfiat-rpc-sdk request --method METHOD --id ID --output PATH [--root-accounts] [method flags]
  postfiat-rpc-sdk request --method validators --id ID --output PATH [--height N]
  postfiat-rpc-sdk validate-request --input PATH [--root-accounts] [--expect-id ID] [--expect-kind KIND] [--validators N]
  postfiat-rpc-sdk validate-response --input PATH [--root-accounts] [--expect-id ID] [--require-ok] [--expect-kind KIND] [--request-file PATH] [--finality-committees PATH] [--validators N] [--chain-id ID --genesis-hash HEX --protocol-version N] [--block-height N [--sound-circuits-activation-height N]]
  postfiat-rpc-sdk wallet-backup --chain-id ID (--master-seed-hex HEX | --master-seed-hex-file PATH) [--account-index N] --output PATH
  postfiat-rpc-sdk wallet-identity --backup-file PATH --output PATH
  Fee-bearing wallet-sign commands accept [--max-signed-fee-atoms N] (default 100000).
  postfiat-rpc-sdk wallet-sign-quote --backup-file PATH --quote-request PATH --quote-response PATH --output PATH
  postfiat-rpc-sdk wallet-sign-payment-v2 --backup-file PATH --chain-id ID --genesis-hash HASH --protocol-version N --to ADDRESS --amount AMOUNT --fee FEE --sequence N --output PATH [--memo-type TEXT] [--memo-format TEXT] [--memo-data TEXT]
  postfiat-rpc-sdk wallet-sign-asset-transaction --backup-file PATH --quote-response PATH --output PATH
  postfiat-rpc-sdk wallet-sign-escrow-transaction --backup-file PATH --quote-response PATH --output PATH
  postfiat-rpc-sdk wallet-sign-nft-transaction --backup-file PATH --quote-response PATH --output PATH
  postfiat-rpc-sdk wallet-sign-offer-transaction --backup-file PATH --quote-request PATH --quote-response PATH --output PATH
  postfiat-rpc-sdk wallet-sign-atomic-swap --owner-0-backup-file PATH --owner-1-backup-file PATH --quote-request PATH --quote-response PATH --output PATH
  postfiat-rpc-sdk wallet-sign-fastswap-intent --owner-0-backup-file PATH --owner-1-backup-file PATH --intent-file PATH --output PATH
  postfiat-rpc-sdk wallet-sign-fastlane-deposit --backup-file PATH --deposit-file PATH --output PATH
  postfiat-rpc-sdk wallet-sign-owned-deposit --backup-file PATH --deposit-file PATH --output PATH
  postfiat-rpc-sdk wallet-sign-fastlane-asset-control --backup-file PATH --command-file PATH --output PATH
  postfiat-rpc-sdk atomic-swap-tx-id (--signed-atomic-swap-transaction-json JSON | --signed-atomic-swap-transaction-json-file PATH) [--output PATH]
  postfiat-rpc-sdk wallet-sign-owned-transfer --backup-file PATH --order-file PATH --output PATH
  postfiat-rpc-sdk wallet-sign-owned-unwrap --backup-file PATH --order-file PATH --output PATH
  postfiat-rpc-sdk wallet-sign-owned-transfer-v3 --backup-file PATH --order-file PATH --capabilities-file PATH --output PATH
  postfiat-rpc-sdk wallet-sign-owned-unwrap-v3 --backup-file PATH --order-file PATH --capabilities-file PATH --output PATH
  postfiat-rpc-sdk wallet-verify-fastpay-apply-v3 --operation transfer|unwrap --certificate-file PATH --apply-response-file PATH --capabilities-file PATH [--committee-file PATH] [--validators-file PATH] [--genesis-file PATH --owner-account-file FINALIZED_ACCOUNT_JSON] --output PATH

Use --root-accounts when creating or validating requests for a genesis that selects root accounts.
Supported request methods: {core_request_methods}.
FastSwap methods: {fastswap_request_methods}.
Supported request kinds: {kind_methods}.
FastLane primary submit requires exactly one of --fastlane-primary-json or --fastlane-primary-json-file.
Account_tx request supports --address, --from-height, --to-height, and --limit.
Asset_fee_quote, nft_fee_quote and escrow_fee_quote requests support --source, --operation-json, and --sequence.
Offer_fee_quote request supports --source, --operation-json, and --sequence. A request file may also carry the proxy parent pins (proxy_required_current_height, proxy_required_state_root, proxy_required_parent_hash, proxy_readiness_timeout_ms), as the wallet proxy sends them.
wallet-sign-offer-transaction takes the offer_fee_quote request the caller sent (--quote-request) and signs only a quote that is for that request: same id, source, requested sequence and operation field for field, where a request that asks for expiration_height 0 matches a quote that leaves the key out. Without the request it signs nothing.
Atomic_settlement_template request supports --left-owner, --left-recipient, --left-asset-id, --left-amount, --right-owner, --right-recipient, --right-asset-id, --right-amount, --condition, --finish-after, --cancel-after, --left-sequence, and --right-sequence.
Atomic_swap_fee_quote supports --rfq-hash, --market-envelope-hash, --nav-epoch, --expires-at-height, --swap-nonce, and --leg-N-owner/recipient/issuer/asset-id/amount for N=0,1.
Atomic swap submit supports exactly one of --signed-atomic-swap-transaction-json or --signed-atomic-swap-transaction-json-file. Finality submit additionally requires --proxy-required-current-height, --proxy-required-state-root, and --proxy-required-parent-hash, with optional --proxy-readiness-timeout-ms.
Validating atomic swap quote, raw-submit, or finality responses requires --request-file so the response is bound to the exact request and signed body; --chain-id, --genesis-hash, and --protocol-version may be supplied together to assert its chain domain.
The validators request accepts --height N. For blocks, ledger, archive_window, tx and atomic swap finality, validate-response accepts --finality-committees PATH. Supply an independently trusted JSON object with genesis_hash, activation_height, and committees in block order. Each entry has height, validators (ordered names), and registry_root.
Any validate-response call given --request-file is bound to that request: the response id must equal the request id, --expect-id must agree with it if also given, and --expect-kind defaults to (and is checked against) the request method.
Offer_info request supports --offer-id. Account_offers request supports --account, --state, and --limit. Book_offers request supports --taker-gets-asset-id, --taker-pays-asset-id, and --limit.
Escrow_info request supports --escrow-id. Account_escrows request supports --account, --role, --state, and --limit.
Nft_info request supports --nft-id. Account_nfts request supports --account, --include-burned, and --limit. Issuer_nfts request supports --issuer, --collection-id, --include-burned, and --limit.
Blocks request supports --from-height and --limit.
Vault_bridge_status request supports --asset-id (96 lowercase hex characters).
Market_ops_status request supports --asset-id (96 lowercase hex characters) and optional --epoch (nonzero u64; latest finalized envelope when omitted). Validating its response requires --request-file: the report asset_id must equal the requested asset and, when the request names an epoch, envelope_epoch must equal it.
Owned_objects request supports --owner-public-key-hex (hex ML-DSA-65 public key, 3904 characters), optional --asset, optional --limit (1..=2048), optional --cursor (the next_cursor of a previous page), --omit-owner-keys, and --include-inventory-revision (adds node_id and inventory_revision). Validating its response requires --request-file: the report owner, asset filter (absent when the request has none), and limit (the request value, or the node default 2048) must match the request.
Owned_recovery_status request supports --lock-id (96 lowercase hex characters). Validating its response requires --request-file: the report lock_id must equal the requested lock_id.
Owned_recovery_capabilities request takes no flags.
Owned_certificate request supports exactly one of --lock-id or --certificate-digest (96 lowercase hex characters); validating its response requires --request-file so the certificate is bound to the requested selector.
Tx request supports --audit-block-log for full replay verification.
Supported response kinds: {kind_methods}.
Batch archive response validation can bind payload hashes with --chain-id, --genesis-hash, and --protocol-version.
shield_batch_swap reads --swap-file locally for validation and sends the original path to the server.
Asset-Orchard shield_batch_swap requests require --block-height N (and --sound-circuits-activation-height N when scheduled); validate-response --expect-kind shield_batch_swap accepts the same flags to enforce the height-bound circuit generation.
Use --output - to print request, wallet identity, wallet backup, or signed transaction JSON to stdout.
The request subcommand validates the built request (id, method, params) with the same rules as validate-request --expect-kind before writing it; a request that would fail is not written.
validate-request checks the params rules for the file's own method; --expect-kind additionally asserts the method. A method this binary cannot map to a kind is reported with params=unchecked."#,
        core_request_methods = CORE_REQUEST_METHODS.join(", "),
        fastswap_request_methods = FASTSWAP_REQUEST_METHODS.join(", "),
        kind_methods = kind_methods_list(),
    );
}

#[cfg(test)]
mod method_list_tests {
    use super::*;

    #[test]
    fn every_kind_method_is_accepted_by_both_kind_parsers() {
        for method in kind_methods() {
            assert!(
                matches!(request_kind_for_method(method, &[]), Ok(Some(_))),
                "request kind `{method}`"
            );
            assert!(
                matches!(response_kind_for_method(method, &[]), Ok(Some(_))),
                "response kind `{method}`"
            );
        }
    }

    #[test]
    fn builder_only_methods_are_rejected_by_both_kind_parsers() {
        for method in BUILDER_ONLY_METHODS {
            assert!(builder_methods().any(|listed| listed == *method));
            assert!(request_kind_for_method(method, &[]).is_err(), "{method}");
            assert!(response_kind_for_method(method, &[]).is_err(), "{method}");
        }
    }
}

#[cfg(test)]
mod atomic_swap_cli_tests {
    use super::*;

    fn test_atomic_swap() -> postfiat_types::SignedAtomicSwapTransaction {
        let owner_0 = format!("pf{}", "01".repeat(20));
        let owner_1 = format!("pf{}", "02".repeat(20));
        postfiat_types::SignedAtomicSwapTransaction {
            unsigned: postfiat_types::UnsignedAtomicSwapTransaction {
                chain_id: "postfiat-local".to_string(),
                genesis_hash: "aa".repeat(48),
                protocol_version: 1,
                address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
                signature_algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                rfq_hash: "bb".repeat(48),
                market_envelope_hash: "cc".repeat(48),
                nav_epoch: 7,
                expires_at_height: 99,
                swap_nonce: "dd".repeat(48),
                leg_0: postfiat_types::AtomicSwapLeg {
                    everyday_intent: None,
                    root_authority: None,
                    owner: owner_0.clone(),
                    recipient: owner_1.clone(),
                    issuer: format!("pf{}", "03".repeat(20)),
                    asset_id: "10".repeat(48),
                    amount: 20_000,
                    sequence: 3,
                    fee: 22,
                },
                leg_1: postfiat_types::AtomicSwapLeg {
                    everyday_intent: None,
                    root_authority: None,
                    owner: owner_1.clone(),
                    recipient: owner_0.clone(),
                    issuer: format!("pf{}", "04".repeat(20)),
                    asset_id: "20".repeat(48),
                    amount: 164_020,
                    sequence: 5,
                    fee: 22,
                },
            },
            authorization_0: postfiat_types::AtomicSwapAuthorization {
                everyday_approval: None,
                owner: owner_0,
                algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: "aa".to_string(),
                signature_hex: "bb".to_string(),
            },
            authorization_1: postfiat_types::AtomicSwapAuthorization {
                everyday_approval: None,
                owner: owner_1,
                algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: "cc".to_string(),
                signature_hex: "dd".to_string(),
            },
        }
    }

    #[test]
    fn atomic_swap_cli_kinds_and_request_paths_are_wired() {
        for (method, expected_request_kind, expected_response_kind) in [
            (
                METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY,
                RpcRequestKind::MempoolSubmitFastLanePrimary,
                RpcResponseKind::MempoolSubmitFastLanePrimary,
            ),
            (
                METHOD_ATOMIC_SWAP_FEE_QUOTE,
                RpcRequestKind::AtomicSwapFeeQuote,
                RpcResponseKind::AtomicSwapFeeQuote,
            ),
            (
                METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION,
                RpcRequestKind::MempoolSubmitSignedAtomicSwapTransaction,
                RpcResponseKind::MempoolSubmitSignedAtomicSwapTransaction,
            ),
            (
                METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION_FINALITY,
                RpcRequestKind::MempoolSubmitSignedAtomicSwapTransactionFinality,
                RpcResponseKind::MempoolSubmitSignedAtomicSwapTransactionFinality,
            ),
        ] {
            let flags = vec!["--expect-kind".to_string(), method.to_string()];
            assert_eq!(
                request_kind(&flags).expect("request kind"),
                Some(expected_request_kind)
            );
            assert_eq!(
                response_kind(&flags).expect("response kind"),
                Some(expected_response_kind)
            );
        }

        let swap = test_atomic_swap();
        let path = env::temp_dir().join(format!(
            "postfiat-rpc-sdk-atomic-cli-{}.json",
            process::id()
        ));
        let args = [
            "--method".to_string(),
            METHOD_MEMPOOL_SUBMIT_SIGNED_ATOMIC_SWAP_TRANSACTION_FINALITY.to_string(),
            "--id".to_string(),
            "atomic-cli-finality".to_string(),
            "--output".to_string(),
            path.display().to_string(),
            "--signed-atomic-swap-transaction-json".to_string(),
            serde_json::to_string(&swap).expect("signed swap JSON"),
            "--proxy-required-current-height".to_string(),
            "7".to_string(),
            "--proxy-required-state-root".to_string(),
            "11".repeat(48),
            "--proxy-required-parent-hash".to_string(),
            "22".repeat(48),
        ];
        write_request(&args).expect("write atomic finality request from CLI flags");
        let request = read_request_file(&path).expect("read atomic finality CLI request");
        postfiat_rpc_sdk::validate_request(
            &request,
            Some("atomic-cli-finality"),
            Some(RpcRequestKind::MempoolSubmitSignedAtomicSwapTransactionFinality),
        )
        .expect("validate atomic finality CLI request");

        fs::remove_file(path).expect("remove atomic CLI request");

        let primary_path = env::temp_dir().join(format!(
            "postfiat-rpc-sdk-fastlane-primary-cli-{}.json",
            process::id()
        ));
        let primary_json = r#"{"operation":{"anchor_checkpoint":{"certificate":{}}}}"#;
        let primary_args = [
            "--method".to_string(),
            METHOD_MEMPOOL_SUBMIT_FASTLANE_PRIMARY.to_string(),
            "--id".to_string(),
            "fastlane-primary-cli".to_string(),
            "--output".to_string(),
            primary_path.display().to_string(),
            "--fastlane-primary-json".to_string(),
            primary_json.to_string(),
        ];
        write_request(&primary_args).expect("write FastLane primary request from CLI flags");
        let primary_request =
            read_request_file(&primary_path).expect("read FastLane primary CLI request");
        postfiat_rpc_sdk::validate_request(
            &primary_request,
            Some("fastlane-primary-cli"),
            Some(RpcRequestKind::MempoolSubmitFastLanePrimary),
        )
        .expect("validate FastLane primary CLI request");
        assert_eq!(
            primary_request
                .params
                .get("fastlane_primary_json")
                .and_then(serde_json::Value::as_str),
            Some(primary_json)
        );
        fs::remove_file(primary_path).expect("remove FastLane primary CLI request");

        assert!(write_wallet_signed_atomic_swap(&[])
            .expect_err("missing dual-wallet flags")
            .contains("--owner-0-backup-file"));
    }

    #[test]
    fn wallet_sign_atomic_swap_cli_file_path_succeeds() {
        let root = env::temp_dir().join(format!(
            "postfiat-rpc-sdk-wallet-sign-atomic-swap-{}",
            process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create CLI test directory");
        let owner_0_backup_path = root.join("owner-0.wallet.json");
        let owner_1_backup_path = root.join("owner-1.wallet.json");
        let quote_request_path = root.join("quote.request.json");
        let quote_response_path = root.join("quote.response.json");
        let signed_path = root.join("signed-atomic-swap.json");

        let backup_0 = wallet_backup_from_master_seed("postfiat-local", "11".repeat(32), 0)
            .expect("owner 0 backup");
        let backup_1 = wallet_backup_from_master_seed("postfiat-local", "22".repeat(32), 0)
            .expect("owner 1 backup");
        let owner_0 = wallet_identity_from_backup(&backup_0).expect("owner 0 identity");
        let owner_1 = wallet_identity_from_backup(&backup_1).expect("owner 1 identity");
        write_private_json_output(
            owner_0_backup_path.to_str().expect("owner 0 backup path"),
            &backup_0,
        )
        .expect("write owner 0 backup");
        write_private_json_output(
            owner_1_backup_path.to_str().expect("owner 1 backup path"),
            &backup_1,
        )
        .expect("write owner 1 backup");

        let unsigned = postfiat_types::UnsignedAtomicSwapTransaction {
            chain_id: "postfiat-local".to_string(),
            genesis_hash: "aa".repeat(48),
            protocol_version: 1,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            signature_algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
            rfq_hash: "bb".repeat(48),
            market_envelope_hash: "cc".repeat(48),
            nav_epoch: 7,
            expires_at_height: 99,
            swap_nonce: "dd".repeat(48),
            leg_0: postfiat_types::AtomicSwapLeg {
                everyday_intent: None,
                root_authority: None,
                owner: owner_0.address.clone(),
                recipient: owner_1.address.clone(),
                issuer: format!("pf{}", "33".repeat(20)),
                asset_id: "10".repeat(48),
                amount: 20_000,
                sequence: 3,
                fee: 22,
            },
            leg_1: postfiat_types::AtomicSwapLeg {
                everyday_intent: None,
                root_authority: None,
                owner: owner_1.address.clone(),
                recipient: owner_0.address.clone(),
                issuer: format!("pf{}", "44".repeat(20)),
                asset_id: "20".repeat(48),
                amount: 164_020,
                sequence: 5,
                fee: 22,
            },
        };
        let request = atomic_swap_fee_quote_request(
            "atomic-cli-quote",
            unsigned.rfq_hash.clone(),
            unsigned.market_envelope_hash.clone(),
            unsigned.nav_epoch,
            unsigned.expires_at_height,
            unsigned.swap_nonce.clone(),
            unsigned.leg_0.owner.clone(),
            unsigned.leg_0.recipient.clone(),
            unsigned.leg_0.issuer.clone(),
            unsigned.leg_0.asset_id.clone(),
            unsigned.leg_0.amount,
            unsigned.leg_1.owner.clone(),
            unsigned.leg_1.recipient.clone(),
            unsigned.leg_1.issuer.clone(),
            unsigned.leg_1.asset_id.clone(),
            unsigned.leg_1.amount,
        );
        let response = postfiat_rpc_sdk::success_response(
            &request.id,
            &serde_json::json!({
                "schema": postfiat_rpc_sdk::ATOMIC_SWAP_FEE_QUOTE_SCHEMA,
                "transaction_kind": postfiat_types::ATOMIC_SWAP_TRANSACTION_KIND,
                "parent_height": 7,
                "parent_hash": "01".repeat(48),
                "parent_state_root": "02".repeat(48),
                "quote_height": 8,
                "account_reserve": 10,
                "transfer_fee_byte_quantum": 512,
                "transfer_fee_per_quantum": 1,
                "atomic_swap_weight_bytes": 4096,
                "leg_0": {
                    "owner": owner_0.address,
                    "sender_balance": 1_000,
                    "sender_sequence": 2,
                    "sequence": 3,
                    "mempool_pending_for_owner": 0,
                    "base_atomic_swap_fee": 20,
                    "state_expansion_fee": 2,
                    "minimum_fee": 22,
                    "sender_balance_after_fee": 978,
                    "sender_meets_reserve_after_fee": true
                },
                "leg_1": {
                    "owner": owner_1.address,
                    "sender_balance": 1_000,
                    "sender_sequence": 4,
                    "sequence": 5,
                    "mempool_pending_for_owner": 0,
                    "base_atomic_swap_fee": 20,
                    "state_expansion_fee": 2,
                    "minimum_fee": 22,
                    "sender_balance_after_fee": 978,
                    "sender_meets_reserve_after_fee": true
                },
                "unsigned_transaction": unsigned
            }),
            Vec::new(),
        )
        .expect("build quote response");
        write_request_file(&quote_request_path, &request).expect("write quote request");
        postfiat_rpc_sdk::write_response_file(&quote_response_path, &response)
            .expect("write quote response");
        let quote_validation_flags = vec![
            "--input".to_string(),
            quote_response_path.display().to_string(),
            "--expect-id".to_string(),
            request.id.clone(),
            "--require-ok".to_string(),
            "--expect-kind".to_string(),
            METHOD_ATOMIC_SWAP_FEE_QUOTE.to_string(),
            "--request-file".to_string(),
            quote_request_path.display().to_string(),
            "--chain-id".to_string(),
            "postfiat-local".to_string(),
            "--genesis-hash".to_string(),
            "aa".repeat(48),
            "--protocol-version".to_string(),
            "1".to_string(),
        ];
        validate_response(&quote_validation_flags)
            .expect("validate request-bound atomic quote in the invoked chain domain");
        let mut wrong_domain_flags = quote_validation_flags;
        let genesis_index = wrong_domain_flags
            .iter()
            .position(|flag| flag == "--genesis-hash")
            .expect("genesis flag")
            + 1;
        wrong_domain_flags[genesis_index] = "ff".repeat(48);
        assert!(validate_response(&wrong_domain_flags)
            .expect_err("wrong-domain atomic quote reached signing")
            .contains("response domain"));

        write_wallet_signed_atomic_swap(&[
            "--owner-0-backup-file".to_string(),
            owner_0_backup_path.display().to_string(),
            "--owner-1-backup-file".to_string(),
            owner_1_backup_path.display().to_string(),
            "--quote-request".to_string(),
            quote_request_path.display().to_string(),
            "--quote-response".to_string(),
            quote_response_path.display().to_string(),
            "--output".to_string(),
            signed_path.display().to_string(),
        ])
        .expect("shipping wallet-sign-atomic-swap file path");

        let signed: postfiat_types::SignedAtomicSwapTransaction = serde_json::from_str(
            &fs::read_to_string(&signed_path).expect("read signed atomic swap"),
        )
        .expect("parse signed atomic swap");
        assert_eq!(signed.unsigned, unsigned);
        assert_eq!(signed.authorization_0.owner, signed.unsigned.leg_0.owner);
        assert_eq!(signed.authorization_1.owner, signed.unsigned.leg_1.owner);
        signed.validate().expect("validate signed atomic swap");
        let tx_id_path = root.join("atomic-swap-tx-id.json");
        write_atomic_swap_tx_id(&[
            "--signed-atomic-swap-transaction-json-file".to_string(),
            signed_path.display().to_string(),
            "--output".to_string(),
            tx_id_path.display().to_string(),
        ])
        .expect("derive atomic swap tx id");
        let tx_id: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&tx_id_path).expect("read tx-id output"))
                .expect("parse tx-id output");
        assert_eq!(tx_id["tx_id"], atomic_swap_transaction_tx_id(&signed));
        let serialized = serde_json::to_string(&signed).expect("serialize signed atomic swap");
        for forbidden in ["trustline", "trust_set", "line_create"] {
            assert!(!serialized.contains(forbidden), "found `{forbidden}`");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&signed_path)
                    .expect("signed output metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fastpay_v3_cli_signs_lock_bound_order_and_verifies_distinct_ack_quorum() {
        let root =
            env::temp_dir().join(format!("postfiat-rpc-sdk-fastpay-v3-cli-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create FastPay v3 CLI test directory");
        let backup_path = root.join("wallet.json");
        let order_path = root.join("order.json");
        let capabilities_path = root.join("capabilities.json");
        let signed_path = root.join("signed.json");
        let certificate_path = root.join("certificate.json");
        let validators_path = root.join("validators.json");
        let apply_path = root.join("apply.json");
        let verification_path = root.join("verification.json");

        let backup = wallet_backup_from_master_seed("postfiat-fastpay-v3", "71".repeat(32), 0)
            .expect("FastPay v3 wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("FastPay v3 wallet identity");
        write_private_json_output(backup_path.to_str().expect("backup path"), &backup)
            .expect("write FastPay v3 backup");
        let domain = postfiat_types::OwnedCertificateDomain {
            schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: backup.chain_id.clone(),
            genesis_hash: "72".repeat(48),
            protocol_version: 3,
            registry_id: "73".repeat(48),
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
                max_validity_blocks: 10,
                max_recovery_blocks: 10,
            },
        };
        let order = postfiat_types::OwnedTransferOrderV3 {
            domain: domain.clone(),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 7,
                lock_id: "00".repeat(48),
                valid_from_height: 100,
                expires_at_height: 110,
                recovery_closes_at_height: 120,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "74".repeat(32),
                version: 2,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: identity.public_key_hex.clone(),
                value: 9,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 8,
            memos: Vec::new(),
        };
        write_json_output(order_path.to_str().expect("order path"), &order)
            .expect("write FastPay v3 order");
        write_json_output(
            capabilities_path.to_str().expect("capabilities path"),
            &capabilities,
        )
        .expect("write FastPay capabilities");
        write_wallet_signed_owned_transfer_v3(&[
            "--backup-file".to_string(),
            backup_path.display().to_string(),
            "--order-file".to_string(),
            order_path.display().to_string(),
            "--capabilities-file".to_string(),
            capabilities_path.display().to_string(),
            "--output".to_string(),
            signed_path.display().to_string(),
        ])
        .expect("sign FastPay v3 transfer through CLI");
        let signed: postfiat_types::SignedOwnedTransferOrderV3 = serde_json::from_slice(
            &fs::read(&signed_path).expect("read signed FastPay v3 transfer"),
        )
        .expect("parse signed FastPay v3 transfer");
        assert_eq!(
            signed.order.recovery.lock_id,
            postfiat_types::fastpay_transfer_lock_id_v1(&signed.order)
        );
        assert_ne!(signed.order.recovery.lock_id, "00".repeat(48));

        let validator_key_pairs = (0..4_u8)
            .map(|index| {
                (
                    format!("validator-{index}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[index + 1; 32]),
                )
            })
            .collect::<Vec<_>>();
        let transfer_signing_bytes =
            postfiat_execution::owned_transfer_v3_signing_bytes(&signed.order);
        let certificate = postfiat_types::OwnedTransferCertificateV3 {
            order: signed.order.clone(),
            owner_pubkey_hex: signed.owner_pubkey_hex,
            owner_signature_hex: signed.owner_signature_hex,
            votes: validator_key_pairs
                .iter()
                .take(3)
                .map(
                    |(validator_id, key_pair)| postfiat_types::OwnedTransferVote {
                        validator_id: validator_id.clone(),
                        signature_hex: postfiat_crypto_provider::bytes_to_hex(
                            &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                                &key_pair.private_key,
                                &transfer_signing_bytes,
                                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                            )
                            .expect("sign FastPay certificate vote"),
                        ),
                    },
                )
                .collect(),
        };
        let certificate_digest = wallet_fastpay_transfer_certificate_digest_v3(&certificate)
            .expect("FastPay v3 certificate digest");
        write_json_output(
            certificate_path.to_str().expect("certificate path"),
            &certificate,
        )
        .expect("write FastPay certificate");

        let mut validator_rows = Vec::new();
        let mut apply_rows = Vec::new();
        for (index, (validator_id, key_pair)) in validator_key_pairs.iter().enumerate() {
            let public_key_hex = postfiat_crypto_provider::bytes_to_hex(&key_pair.public_key);
            validator_rows.push(serde_json::json!({
                "node_id": validator_id,
                "public_key_hex": public_key_hex,
            }));
            if index >= 3 {
                continue;
            }
            let mut acknowledgement = postfiat_types::FastPayApplyAckV1 {
                schema: postfiat_types::FASTPAY_APPLY_ACK_SCHEMA_V1.to_string(),
                domain: domain.clone(),
                committee_epoch: 7,
                lock_id: certificate.order.recovery.lock_id.clone(),
                order_digest: "75".repeat(48),
                certificate_digest: certificate_digest.clone(),
                terminal_state_digest: "76".repeat(48),
                validator_id: validator_id.clone(),
                signature_hex: String::new(),
            };
            let signing_bytes =
                postfiat_execution::fastpay_apply_ack_signing_bytes_v1(&acknowledgement)
                    .expect("FastPay ack signing bytes");
            acknowledgement.signature_hex = postfiat_crypto_provider::bytes_to_hex(
                &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &key_pair.private_key,
                    &signing_bytes,
                    postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
                )
                .expect("sign FastPay apply ack"),
            );
            apply_rows.push(serde_json::json!({
                "validator_id": validator_id,
                "ok": true,
                "result": acknowledgement,
            }));
        }
        write_json_output(
            validators_path.to_str().expect("validators path"),
            &serde_json::json!({"validators": validator_rows}),
        )
        .expect("write FastPay validators");
        write_json_output(
            apply_path.to_str().expect("apply path"),
            &serde_json::json!({"validators": apply_rows}),
        )
        .expect("write FastPay apply response");
        let verification_flags = vec![
            "--operation".to_string(),
            "transfer".to_string(),
            "--certificate-file".to_string(),
            certificate_path.display().to_string(),
            "--apply-response-file".to_string(),
            apply_path.display().to_string(),
            "--capabilities-file".to_string(),
            capabilities_path.display().to_string(),
            "--validators-file".to_string(),
            validators_path.display().to_string(),
            "--output".to_string(),
            verification_path.display().to_string(),
        ];
        write_verified_fastpay_apply_v3(&verification_flags)
            .expect("verify FastPay v3 distinct ack quorum");
        let verification: serde_json::Value = serde_json::from_slice(
            &fs::read(&verification_path).expect("read FastPay apply verification"),
        )
        .expect("parse FastPay apply verification");
        assert_eq!(verification["quorum"], 3);
        let expected_outputs = postfiat_execution::owned_transfer_output_objects(
            &certificate.owner_pubkey_hex,
            certificate.order.nonce,
            &certificate.order.outputs,
        );
        assert_eq!(
            verification["verified_effects"]["created_objects"],
            serde_json::to_value(&expected_outputs).unwrap()
        );
        assert_eq!(
            verification["authenticated_acknowledgements"]
                .as_array()
                .expect("authenticated acknowledgements")
                .len(),
            3
        );

        let compact_acks = apply_rows
            .iter()
            .take(3)
            .map(|row| row["result"].clone())
            .collect::<Vec<_>>();
        write_json_output(
            apply_path.to_str().expect("compact apply path"),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "apply_acknowledgements": compact_acks,
                "fleet_count": 4,
            }),
        )
        .expect("write compact FastPay finality response");
        write_verified_fastpay_apply_v3(&verification_flags)
            .expect("verify compact FastPay finality with signed ack");
        let compact_verification: serde_json::Value = serde_json::from_slice(
            &fs::read(&verification_path).expect("read compact FastPay verification"),
        )
        .expect("parse compact FastPay verification");
        assert_eq!(compact_verification["certificate_votes_verified"], 3);
        assert_eq!(
            compact_verification["verified_effects"],
            verification["verified_effects"]
        );
        assert_eq!(
            compact_verification["authenticated_acknowledgements"]
                .as_array()
                .expect("compact authenticated acknowledgements")
                .len(),
            3
        );

        for duplicate in [false, true] {
            let mut forged = certificate.clone();
            if duplicate {
                forged.votes[2] = forged.votes[0].clone();
            } else {
                forged.votes[0].signature_hex = "00".into();
            }
            write_json_output(certificate_path.to_str().unwrap(), &forged).unwrap();
            if verification_path.exists() {
                fs::remove_file(&verification_path).unwrap();
            }
            assert!(write_verified_fastpay_apply_v3(&verification_flags).is_err());
            assert!(
                !verification_path.exists(),
                "failed verification must not publish expected outputs"
            );
        }
        write_json_output(certificate_path.to_str().unwrap(), &certificate).unwrap();

        write_json_output(
            apply_path.to_str().expect("missing ack apply path"),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "fleet_count": 4,
            }),
        )
        .expect("write compact response without signed ack");
        assert!(write_verified_fastpay_apply_v3(&verification_flags)
            .expect_err("compact finality without a signed ack must fail closed")
            .contains("signed apply acknowledgement"));

        let mut tampered: serde_json::Value = serde_json::from_slice(
            &serde_json::to_vec(&serde_json::json!({"validators": apply_rows}))
                .expect("serialize FastPay apply response for tamper"),
        )
        .expect("parse FastPay apply response for tamper");
        tampered["validators"][0]["result"]["terminal_state_digest"] =
            serde_json::Value::String("77".repeat(48));
        write_json_output(apply_path.to_str().expect("apply path"), &tampered)
            .expect("write tampered FastPay response");
        assert!(write_verified_fastpay_apply_v3(&verification_flags)
            .expect_err("tampered ack must drop below quorum")
            .contains("2/3 authenticated"));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fastpay_v3_cli_allows_fleet_size_different_from_committee_size() {
        let root = env::temp_dir().join(format!(
            "postfiat-rpc-sdk-fastpay-v3-fleet-size-{}",
            process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create FastPay v3 fleet size test directory");
        let backup_path = root.join("wallet.json");
        let order_path = root.join("order.json");
        let capabilities_path = root.join("capabilities.json");
        let signed_path = root.join("signed.json");
        let certificate_path = root.join("certificate.json");
        let validators_path = root.join("validators.json");
        let apply_path = root.join("apply.json");
        let verification_path = root.join("verification.json");

        let backup = wallet_backup_from_master_seed("postfiat-fastpay-v3", "81".repeat(32), 0)
            .expect("FastPay v3 wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("FastPay v3 wallet identity");
        write_private_json_output(backup_path.to_str().expect("backup path"), &backup)
            .expect("write FastPay v3 backup");
        let domain = postfiat_types::OwnedCertificateDomain {
            schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: backup.chain_id.clone(),
            genesis_hash: "82".repeat(48),
            protocol_version: 3,
            registry_id: "83".repeat(48),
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
                max_validity_blocks: 10,
                max_recovery_blocks: 10,
            },
        };
        let order = postfiat_types::OwnedTransferOrderV3 {
            domain: domain.clone(),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 7,
                lock_id: "00".repeat(48),
                valid_from_height: 100,
                expires_at_height: 110,
                recovery_closes_at_height: 120,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "84".repeat(32),
                version: 2,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: identity.public_key_hex.clone(),
                value: 9,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 9,
            memos: Vec::new(),
        };
        write_json_output(order_path.to_str().unwrap(), &order).unwrap();
        write_json_output(capabilities_path.to_str().unwrap(), &capabilities).unwrap();
        write_wallet_signed_owned_transfer_v3(&[
            "--backup-file".to_string(),
            backup_path.display().to_string(),
            "--order-file".to_string(),
            order_path.display().to_string(),
            "--capabilities-file".to_string(),
            capabilities_path.display().to_string(),
            "--output".to_string(),
            signed_path.display().to_string(),
        ])
        .expect("sign FastPay v3 transfer");
        let signed: postfiat_types::SignedOwnedTransferOrderV3 =
            serde_json::from_slice(&fs::read(&signed_path).unwrap()).unwrap();

        let six_key_pairs = (0..6_u8)
            .map(|index| {
                (
                    format!("validator-{index}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[index + 21; 32]),
                )
            })
            .collect::<Vec<_>>();
        let transfer_signing_bytes =
            postfiat_execution::owned_transfer_v3_signing_bytes(&signed.order);
        let certificate = postfiat_types::OwnedTransferCertificateV3 {
            order: signed.order.clone(),
            owner_pubkey_hex: signed.owner_pubkey_hex,
            owner_signature_hex: signed.owner_signature_hex,
            votes: six_key_pairs
                .iter()
                .take(3)
                .map(
                    |(validator_id, key_pair)| postfiat_types::OwnedTransferVote {
                        validator_id: validator_id.clone(),
                        signature_hex: postfiat_crypto_provider::bytes_to_hex(
                            &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                                &key_pair.private_key,
                                &transfer_signing_bytes,
                                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                            )
                            .unwrap(),
                        ),
                    },
                )
                .collect(),
        };
        let certificate_digest =
            wallet_fastpay_transfer_certificate_digest_v3(&certificate).unwrap();
        write_json_output(certificate_path.to_str().unwrap(), &certificate).unwrap();

        let make_ack = |validator_id: &str, key_pair: &postfiat_crypto_provider::MlDsa65KeyPair| {
            let mut ack = postfiat_types::FastPayApplyAckV1 {
                schema: postfiat_types::FASTPAY_APPLY_ACK_SCHEMA_V1.to_string(),
                domain: domain.clone(),
                committee_epoch: 7,
                lock_id: certificate.order.recovery.lock_id.clone(),
                order_digest: "85".repeat(48),
                certificate_digest: certificate_digest.clone(),
                terminal_state_digest: "86".repeat(48),
                validator_id: validator_id.to_string(),
                signature_hex: String::new(),
            };
            let signing_bytes =
                postfiat_execution::fastpay_apply_ack_signing_bytes_v1(&ack).unwrap();
            ack.signature_hex = postfiat_crypto_provider::bytes_to_hex(
                &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &key_pair.private_key,
                    &signing_bytes,
                    postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
                )
                .unwrap(),
            );
            ack
        };
        let compact_acks = six_key_pairs
            .iter()
            .take(3)
            .map(|(validator_id, key_pair)| make_ack(validator_id, key_pair))
            .collect::<Vec<_>>();
        let six_validator_rows = six_key_pairs
            .iter()
            .map(|(validator_id, key_pair)| {
                serde_json::json!({
                    "node_id": validator_id,
                    "public_key_hex": postfiat_crypto_provider::bytes_to_hex(&key_pair.public_key),
                })
            })
            .collect::<Vec<_>>();
        write_json_output(
            validators_path.to_str().unwrap(),
            &serde_json::json!({ "validators": six_validator_rows }),
        )
        .unwrap();

        let flags = vec![
            "--operation".to_string(),
            "transfer".to_string(),
            "--certificate-file".to_string(),
            certificate_path.display().to_string(),
            "--apply-response-file".to_string(),
            apply_path.display().to_string(),
            "--capabilities-file".to_string(),
            capabilities_path.display().to_string(),
            "--validators-file".to_string(),
            validators_path.display().to_string(),
            "--output".to_string(),
            verification_path.display().to_string(),
        ];

        for fleet_count in [6_u64, 3_u64, 16_u64] {
            write_json_output(
                apply_path.to_str().unwrap(),
                &serde_json::json!({
                    "schema": "postfiat-fastpay-certificate-finality-v1",
                    "method": "owned_apply_v3",
                    "certificate_final": true,
                    "certificate_quorum": 3,
                    "certificate_vote_count": 3,
                    "committee_epoch": 7,
                    "committee_validator_count": 4,
                    "fleet_count": fleet_count,
                    "apply_acknowledgements": compact_acks,
                }),
            )
            .unwrap();
            write_verified_fastpay_apply_v3(&flags)
                .unwrap_or_else(|err| panic!("fleet_count {fleet_count} must pass: {err}"));
        }

        // Mismatched committee_validator_count must fail.
        write_json_output(
            apply_path.to_str().unwrap(),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "committee_epoch": 7,
                "committee_validator_count": 6,
                "fleet_count": 6,
                "apply_acknowledgements": compact_acks,
            }),
        )
        .unwrap();
        assert!(write_verified_fastpay_apply_v3(&flags).is_err());

        // Mismatched committee_epoch must fail.
        write_json_output(
            apply_path.to_str().unwrap(),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "committee_epoch": 8,
                "committee_validator_count": 4,
                "fleet_count": 6,
                "apply_acknowledgements": compact_acks,
            }),
        )
        .unwrap();
        assert!(write_verified_fastpay_apply_v3(&flags).is_err());

        // Fewer than quorum validator keys in legacy --validators-file must fail closed.
        write_json_output(
            apply_path.to_str().unwrap(),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "fleet_count": 6,
                "apply_acknowledgements": compact_acks,
            }),
        )
        .unwrap();
        write_json_output(
            validators_path.to_str().unwrap(),
            &serde_json::json!({ "validators": &six_validator_rows[..2] }),
        )
        .unwrap();
        assert!(write_verified_fastpay_apply_v3(&flags).is_err());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fastpay_v3_cli_committee_file_pins_votes_and_acks_to_committee() {
        let root = env::temp_dir().join(format!(
            "postfiat-rpc-sdk-fastpay-v3-committee-file-{}",
            process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create FastPay v3 committee file test directory");
        let backup_path = root.join("wallet.json");
        let order_path = root.join("order.json");
        let capabilities_path = root.join("capabilities.json");
        let signed_path = root.join("signed.json");
        let certificate_path = root.join("certificate.json");
        let committee_path = root.join("committee.json");
        let validators_path = root.join("validators.json");
        let apply_path = root.join("apply.json");
        let verification_path = root.join("verification.json");

        let backup = wallet_backup_from_master_seed("postfiat-fastpay-v3", "91".repeat(32), 0)
            .expect("FastPay v3 wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("FastPay v3 wallet identity");
        write_private_json_output(backup_path.to_str().unwrap(), &backup).unwrap();

        let six_key_pairs = (0..6_u8)
            .map(|index| {
                (
                    format!("validator-{index}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[index + 41; 32]),
                )
            })
            .collect::<Vec<_>>();
        let committee_pks = six_key_pairs
            .iter()
            .take(4)
            .map(|(validator_id, key_pair)| {
                (
                    validator_id.clone(),
                    postfiat_crypto_provider::bytes_to_hex(&key_pair.public_key),
                )
            })
            .collect::<Vec<_>>();
        let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            backup.chain_id.clone(),
            "92".repeat(48),
            3,
            7,
            90,
            200,
            committee_pks,
        )
        .expect("construct 4-member committee");
        let domain = committee.certificate_domain();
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
                max_validity_blocks: 10,
                max_recovery_blocks: 10,
            },
        };
        let order = postfiat_types::OwnedTransferOrderV3 {
            domain: domain.clone(),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 7,
                lock_id: "00".repeat(48),
                valid_from_height: 100,
                expires_at_height: 110,
                recovery_closes_at_height: 120,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "94".repeat(32),
                version: 2,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: identity.public_key_hex.clone(),
                value: 9,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 10,
            memos: Vec::new(),
        };
        write_json_output(order_path.to_str().unwrap(), &order).unwrap();
        write_json_output(capabilities_path.to_str().unwrap(), &capabilities).unwrap();
        write_wallet_signed_owned_transfer_v3(&[
            "--backup-file".to_string(),
            backup_path.display().to_string(),
            "--order-file".to_string(),
            order_path.display().to_string(),
            "--capabilities-file".to_string(),
            capabilities_path.display().to_string(),
            "--output".to_string(),
            signed_path.display().to_string(),
        ])
        .unwrap();
        let signed: postfiat_types::SignedOwnedTransferOrderV3 =
            serde_json::from_slice(&fs::read(&signed_path).unwrap()).unwrap();
        let transfer_signing_bytes =
            postfiat_execution::owned_transfer_v3_signing_bytes(&signed.order);

        let sign_vote =
            |validator_id: &str, key_pair: &postfiat_crypto_provider::MlDsa65KeyPair| {
                postfiat_types::OwnedTransferVote {
                    validator_id: validator_id.to_string(),
                    signature_hex: postfiat_crypto_provider::bytes_to_hex(
                        &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                            &key_pair.private_key,
                            &transfer_signing_bytes,
                            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                        )
                        .unwrap(),
                    ),
                }
            };
        let valid_certificate = postfiat_types::OwnedTransferCertificateV3 {
            order: signed.order.clone(),
            owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
            owner_signature_hex: signed.owner_signature_hex.clone(),
            votes: six_key_pairs
                .iter()
                .take(3)
                .map(|(validator_id, key_pair)| sign_vote(validator_id, key_pair))
                .collect(),
        };
        let valid_digest =
            wallet_fastpay_transfer_certificate_digest_v3(&valid_certificate).unwrap();
        write_json_output(certificate_path.to_str().unwrap(), &valid_certificate).unwrap();

        let make_ack = |validator_id: &str,
                        key_pair: &postfiat_crypto_provider::MlDsa65KeyPair,
                        digest: &str| {
            let mut ack = postfiat_types::FastPayApplyAckV1 {
                schema: postfiat_types::FASTPAY_APPLY_ACK_SCHEMA_V1.to_string(),
                domain: domain.clone(),
                committee_epoch: 7,
                lock_id: valid_certificate.order.recovery.lock_id.clone(),
                order_digest: "95".repeat(48),
                certificate_digest: digest.to_string(),
                terminal_state_digest: "96".repeat(48),
                validator_id: validator_id.to_string(),
                signature_hex: String::new(),
            };
            let signing_bytes =
                postfiat_execution::fastpay_apply_ack_signing_bytes_v1(&ack).unwrap();
            ack.signature_hex = postfiat_crypto_provider::bytes_to_hex(
                &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &key_pair.private_key,
                    &signing_bytes,
                    postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
                )
                .unwrap(),
            );
            ack
        };

        let committee_report = serde_json::json!({
            "schema": postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1,
            "chain_id": backup.chain_id,
            "genesis_hash": "92".repeat(48),
            "protocol_version": 3,
            "height": 100,
            "active": true,
            "committee": committee,
            "policy": capabilities.policy,
        });
        write_json_output(committee_path.to_str().unwrap(), &committee_report).unwrap();
        let six_validator_rows = six_key_pairs
            .iter()
            .map(|(validator_id, key_pair)| {
                serde_json::json!({
                    "node_id": validator_id,
                    "public_key_hex": postfiat_crypto_provider::bytes_to_hex(&key_pair.public_key),
                })
            })
            .collect::<Vec<_>>();
        write_json_output(
            validators_path.to_str().unwrap(),
            &serde_json::json!({ "validators": six_validator_rows }),
        )
        .unwrap();

        let valid_acks = six_key_pairs
            .iter()
            .take(3)
            .map(|(validator_id, key_pair)| make_ack(validator_id, key_pair, &valid_digest))
            .collect::<Vec<_>>();
        write_json_output(
            apply_path.to_str().unwrap(),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "committee_epoch": 7,
                "committee_validator_count": 4,
                "fleet_count": 6,
                "apply_acknowledgements": valid_acks,
            }),
        )
        .unwrap();

        // 1. Valid 3-of-4 passes with --committee-file even when 6-validator --validators-file and fleet_count: 6 are present.
        let both_flags = vec![
            "--operation".to_string(),
            "transfer".to_string(),
            "--certificate-file".to_string(),
            certificate_path.display().to_string(),
            "--apply-response-file".to_string(),
            apply_path.display().to_string(),
            "--capabilities-file".to_string(),
            capabilities_path.display().to_string(),
            "--committee-file".to_string(),
            committee_path.display().to_string(),
            "--validators-file".to_string(),
            validators_path.display().to_string(),
            "--output".to_string(),
            verification_path.display().to_string(),
        ];
        write_verified_fastpay_apply_v3(&both_flags).expect(
            "valid 3-of-4 must pass with --committee-file and 6-validator --validators-file",
        );

        // 2. Bare committee-shaped --validators-file (auto-detected) also passes without --committee-file.
        let bare_committee_path = root.join("bare-committee.json");
        write_json_output(bare_committee_path.to_str().unwrap(), &committee).unwrap();
        let committee_as_validators_flags = vec![
            "--operation".to_string(),
            "transfer".to_string(),
            "--certificate-file".to_string(),
            certificate_path.display().to_string(),
            "--apply-response-file".to_string(),
            apply_path.display().to_string(),
            "--capabilities-file".to_string(),
            capabilities_path.display().to_string(),
            "--validators-file".to_string(),
            bare_committee_path.display().to_string(),
            "--output".to_string(),
            verification_path.display().to_string(),
        ];
        write_verified_fastpay_apply_v3(&committee_as_validators_flags)
            .expect("bare committee-shaped --validators-file must auto-detect and pass");

        // 3. Non-committee vote (validator-4) must be rejected even though validator-4 is in --validators-file.
        let non_committee_vote_cert = postfiat_types::OwnedTransferCertificateV3 {
            order: signed.order.clone(),
            owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
            owner_signature_hex: signed.owner_signature_hex.clone(),
            votes: vec![
                sign_vote(&six_key_pairs[0].0, &six_key_pairs[0].1),
                sign_vote(&six_key_pairs[1].0, &six_key_pairs[1].1),
                sign_vote(&six_key_pairs[4].0, &six_key_pairs[4].1),
            ],
        };
        write_json_output(certificate_path.to_str().unwrap(), &non_committee_vote_cert).unwrap();
        assert!(
            write_verified_fastpay_apply_v3(&both_flags).is_err(),
            "non-committee vote must be rejected under --committee-file"
        );
        write_json_output(certificate_path.to_str().unwrap(), &valid_certificate).unwrap();

        // 4. Non-committee ack (validator-4) must be rejected even though validator-4 is in --validators-file.
        let non_committee_acks = vec![
            make_ack(&six_key_pairs[0].0, &six_key_pairs[0].1, &valid_digest),
            make_ack(&six_key_pairs[1].0, &six_key_pairs[1].1, &valid_digest),
            make_ack(&six_key_pairs[4].0, &six_key_pairs[4].1, &valid_digest),
        ];
        write_json_output(
            apply_path.to_str().unwrap(),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "committee_epoch": 7,
                "committee_validator_count": 4,
                "fleet_count": 6,
                "apply_acknowledgements": non_committee_acks,
            }),
        )
        .unwrap();
        assert!(write_verified_fastpay_apply_v3(&both_flags)
            .expect_err("non-committee ack must fail quorum")
            .contains("2/3 authenticated"));
        write_json_output(
            apply_path.to_str().unwrap(),
            &serde_json::json!({
                "schema": "postfiat-fastpay-certificate-finality-v1",
                "method": "owned_apply_v3",
                "certificate_final": true,
                "certificate_quorum": 3,
                "certificate_vote_count": 3,
                "committee_epoch": 7,
                "committee_validator_count": 4,
                "fleet_count": 6,
                "apply_acknowledgements": valid_acks,
            }),
        )
        .unwrap();

        // 5. Mismatched committee epoch, registry_root, and quorum must be rejected.
        let wrong_epoch_committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            backup.chain_id.clone(),
            "92".repeat(48),
            3,
            8,
            90,
            200,
            six_key_pairs
                .iter()
                .take(4)
                .map(|(id, kp)| {
                    (
                        id.clone(),
                        postfiat_crypto_provider::bytes_to_hex(&kp.public_key),
                    )
                })
                .collect(),
        )
        .unwrap();
        write_json_output(committee_path.to_str().unwrap(), &wrong_epoch_committee).unwrap();
        assert!(write_verified_fastpay_apply_v3(&both_flags).is_err());

        let wrong_root_committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            backup.chain_id.clone(),
            "92".repeat(48),
            3,
            7,
            90,
            200,
            six_key_pairs
                .iter()
                .skip(2)
                .take(4)
                .map(|(id, kp)| {
                    (
                        id.clone(),
                        postfiat_crypto_provider::bytes_to_hex(&kp.public_key),
                    )
                })
                .collect(),
        )
        .unwrap();
        write_json_output(committee_path.to_str().unwrap(), &wrong_root_committee).unwrap();
        assert!(write_verified_fastpay_apply_v3(&both_flags).is_err());

        let mut wrong_quorum_committee = committee.clone();
        wrong_quorum_committee.quorum = 4;
        write_json_output(committee_path.to_str().unwrap(), &wrong_quorum_committee).unwrap();
        assert!(write_verified_fastpay_apply_v3(&both_flags).is_err());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cli_shield_batch_swap_json_requires_and_enforces_sound_circuits_height() {
        let root = std::env::temp_dir().join(format!(
            "postfiat-rpc-sdk-cli-swap-height-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let v5_swap = serde_json::json!({
            "version": 1,
            "schema": "postfiat-asset-orchard-swap-action-v1",
            "pool_id": "asset-orchard-v1",
            "proof_system_id": "postfiat.privacy.asset-orchard-halo2.v1",
            "circuit_id": postfiat_rpc_sdk::ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
            "pool_domain": "00".repeat(32),
            "anchor": "01".repeat(32),
            "nullifiers": ["02".repeat(32), "03".repeat(32)],
            "randomized_verification_keys": ["04".repeat(32), "05".repeat(32)],
            "output_commitments": ["06".repeat(32), "07".repeat(32)],
            "encrypted_outputs": ["08".repeat(64), "09".repeat(64)],
            "pricing_claim": {
                "nav_epoch": 59,
                "reserve_packet_hash": "0e".repeat(48),
                "ratio_numerator": 9,
                "ratio_denominator": 5,
                "mode": "at_nav_with_band",
                "band_bps": 0,
                "base_asset_tag_lo": "0f".repeat(16),
                "base_asset_tag_hi": "10".repeat(16),
                "quote_asset_tag_lo": "11".repeat(16),
                "quote_asset_tag_hi": "12".repeat(16)
            },
            "swap_binding_hash": "0a".repeat(64),
            "fee": 0,
            "proof": "0b".repeat(128),
            "spend_authorization_signatures": ["0c".repeat(64), "0d".repeat(64)]
        })
        .to_string();
        let v4_swap = v5_swap.replace(
            postfiat_rpc_sdk::ASSET_ORCHARD_SWAP_CIRCUIT_ID_SOUND_V1,
            postfiat_rpc_sdk::ASSET_ORCHARD_SWAP_CIRCUIT_ID_PRE_CUTOVER,
        );
        let out_path = root.join("req.json");
        let out_str = out_path.to_str().unwrap().to_string();

        // Missing --block-height fails closed for Asset-Orchard swaps.
        let missing_flags = vec![
            "--method".to_string(),
            METHOD_SHIELD_BATCH_SWAP.to_string(),
            "--output".to_string(),
            out_str.clone(),
            "--swap-json".to_string(),
            v4_swap.clone(),
        ];
        assert!(write_request(&missing_flags).is_err());

        // Pre-cutover (tip=10, H=12): v4 succeeds, v5 fails.
        let pre_v4_flags = vec![
            "--method".to_string(),
            METHOD_SHIELD_BATCH_SWAP.to_string(),
            "--output".to_string(),
            out_str.clone(),
            "--swap-json".to_string(),
            v4_swap.clone(),
            "--block-height".to_string(),
            "10".to_string(),
            "--sound-circuits-activation-height".to_string(),
            "12".to_string(),
        ];
        write_request(&pre_v4_flags).expect("pre-cutover v4 swap request");

        let pre_v5_flags = vec![
            "--method".to_string(),
            METHOD_SHIELD_BATCH_SWAP.to_string(),
            "--output".to_string(),
            out_str.clone(),
            "--swap-json".to_string(),
            v5_swap.clone(),
            "--block-height".to_string(),
            "10".to_string(),
            "--sound-circuits-activation-height".to_string(),
            "12".to_string(),
        ];
        assert!(write_request(&pre_v5_flags).is_err());

        // At cutover (tip=11, H=12 -> next=12): v5 succeeds, v4 fails.
        let at_v5_flags = vec![
            "--method".to_string(),
            METHOD_SHIELD_BATCH_SWAP.to_string(),
            "--output".to_string(),
            out_str.clone(),
            "--swap-json".to_string(),
            v5_swap,
            "--block-height".to_string(),
            "11".to_string(),
            "--sound-circuits-activation-height".to_string(),
            "12".to_string(),
        ];
        write_request(&at_v5_flags).expect("at-cutover v5 swap request");

        let at_v4_flags = vec![
            "--method".to_string(),
            METHOD_SHIELD_BATCH_SWAP.to_string(),
            "--output".to_string(),
            out_str,
            "--swap-json".to_string(),
            v4_swap,
            "--block-height".to_string(),
            "11".to_string(),
            "--sound-circuits-activation-height".to_string(),
            "12".to_string(),
        ];
        assert!(write_request(&at_v4_flags).is_err());

        let swap_path = root.join("swap.json");
        let mut file_flags = at_v4_flags.clone();
        file_flags[4] = "--swap-file".to_string();
        fs::write(&swap_path, &file_flags[5]).unwrap();
        file_flags[5] = swap_path.display().to_string();
        file_flags.extend(["--batch-file".to_string(), "batch.json".to_string()]);
        assert!(
            write_request(&file_flags).is_err(),
            "stale file at activation"
        );
        fs::write(&swap_path, &at_v5_flags[5]).unwrap();
        write_request(&file_flags).expect("active swap file");
        let written: serde_json::Value =
            serde_json::from_slice(&fs::read(&out_path).unwrap()).unwrap();
        assert_eq!(written["params"]["swap_file"], file_flags[5]);
        assert!(written["params"].get("swap_json").is_none());

        let _ = fs::remove_dir_all(root);
    }
}

/// `wallet-sign-offer-transaction` through its command handler, with the files
/// it reads and writes on disk. The command takes the caller's
/// `offer_fee_quote` request (`--quote-request`) and signs the quote only when
/// it is for that request.
#[cfg(test)]
mod offer_signing_cli_tests {
    use super::*;
    use serde_json::Value;

    /// Everything one run of the command reads and writes, in a private
    /// temporary directory that is removed when dropped.
    struct OfferCli {
        root: std::path::PathBuf,
        backup_file: String,
        quote_request_file: String,
        quote_response_file: String,
        signed_file: String,
        /// The wallet's address: the only `source` and `owner` it signs for.
        address: String,
    }

    impl OfferCli {
        /// `label` keeps the directories of two tests apart in one process.
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "postfiat-rpc-sdk-wallet-sign-offer-{label}-{}",
                process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("create CLI test directory");
            let backup = wallet_backup_from_master_seed(
                "postfiat-wallet-sdk",
                "000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F",
                2,
            )
            .expect("wallet backup");
            let identity = wallet_identity_from_backup(&backup).expect("wallet identity");
            let backup_file = root.join("wallet.backup.json");
            write_private_json_output(backup_file.to_str().expect("backup path"), &backup)
                .expect("write wallet backup");
            let file = |name: &str| root.join(name).display().to_string();
            let quote_request_file = file("quote.request.json");
            let quote_response_file = file("quote.response.json");
            let signed_file = file("signed.json");
            Self {
                root,
                backup_file: backup_file.display().to_string(),
                quote_request_file,
                quote_response_file,
                signed_file,
                address: identity.address,
            }
        }

        /// Writes the `offer_fee_quote` request the caller sent. `operation`
        /// is what the caller asked for.
        fn write_quote_request(&self, id: &str, operation: &Value, sequence: Option<u64>) {
            let request = offer_fee_quote_request(
                id,
                &self.address,
                serde_json::to_string(operation).expect("operation JSON"),
                sequence,
            );
            write_request_file(&self.quote_request_file, &request).expect("write quote request");
        }

        /// The same, with the proxy parent pins a wallet proxy adds so that
        /// the node answers at `height`, on the parent block named by
        /// `state_root` and `parent_hash` when they are given. The node
        /// accepts these on a fee quote (`crates/node/src/rpc_cli.rs`).
        fn write_pinned_quote_request(
            &self,
            id: &str,
            operation: &Value,
            height: u64,
            state_root: Option<&str>,
            parent_hash: Option<&str>,
        ) {
            let mut request = offer_fee_quote_request(
                id,
                &self.address,
                serde_json::to_string(operation).expect("operation JSON"),
                None,
            );
            let pins = [
                (
                    "proxy_required_current_height",
                    Some(serde_json::json!(height)),
                ),
                (
                    "proxy_required_state_root",
                    state_root.map(|state_root| serde_json::json!(state_root)),
                ),
                (
                    "proxy_required_parent_hash",
                    parent_hash.map(|parent_hash| serde_json::json!(parent_hash)),
                ),
            ];
            for (key, value) in pins {
                if let Some(value) = value {
                    request = request.with_param(key, value).expect("add a pin");
                }
            }
            write_request_file(&self.quote_request_file, &request)
                .expect("write pinned quote request");
        }

        /// Writes an `offer_fee_quote` response whose `operation` is `quoted`
        /// and whose envelope is for this wallet at sequence 11.
        fn write_quote_response(&self, id: &str, quoted: &Value) {
            let response = postfiat_rpc_sdk::success_response(
                id,
                &serde_json::json!({
                    "schema": postfiat_rpc_sdk::OFFER_FEE_QUOTE_SCHEMA,
                    "transaction_kind": quoted["operation"],
                    "chain_id": "postfiat-wallet-sdk",
                    "genesis_hash": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "protocol_version": 1,
                    "source": self.address,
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
                    "operation": quoted
                }),
                Vec::new(),
            )
            .expect("offer fee quote response");
            postfiat_rpc_sdk::write_response_file(&self.quote_response_file, &response)
                .expect("write quote response");
        }

        /// The command's flags. `quote_request` says whether `--quote-request`
        /// and its file are among them; without them the command is refused.
        fn flags(&self, quote_request: bool) -> Vec<String> {
            let mut flags = vec![
                "--backup-file".to_string(),
                self.backup_file.clone(),
                "--quote-response".to_string(),
                self.quote_response_file.clone(),
                "--output".to_string(),
                self.signed_file.clone(),
            ];
            if quote_request {
                flags.extend([
                    "--quote-request".to_string(),
                    self.quote_request_file.clone(),
                ]);
            }
            flags
        }

        /// Runs the command. `quote_request` says whether `--quote-request`
        /// is given.
        fn sign(&self, quote_request: bool) -> Result<(), String> {
            write_wallet_signed_offer_transaction(&self.flags(quote_request))
        }

        fn signed_file_exists(&self) -> bool {
            self.root.join("signed.json").exists()
        }

        /// Removes the output of an earlier run, so that a refused run can be
        /// shown to write nothing.
        fn forget_signed_output(&self) {
            let _ = fs::remove_file(self.root.join("signed.json"));
        }

        fn signed(&self) -> postfiat_types::SignedOfferTransaction {
            serde_json::from_str(&fs::read_to_string(&self.signed_file).expect("signed file"))
                .expect("signed offer JSON")
        }
    }

    #[test]
    fn cli_fee_override_is_explicit_and_bounded() {
        let shifted = ["stray", "--max-signed-fee-atoms", "7"].map(String::from);
        assert_eq!(wallet_fee_limit(&shifted).unwrap().0, 7);
        let fixture = OfferCli::new("fee-limit");
        let mut flags = vec![
            "--backup-file".into(),
            fixture.backup_file.clone(),
            "--output".into(),
            fixture.signed_file.clone(),
            "--chain-id".into(),
            "postfiat-wallet-sdk".into(),
            "--genesis-hash".into(),
            "ab".repeat(48),
            "--protocol-version".into(),
            "1".into(),
            "--to".into(),
            fixture.address.clone(),
            "--amount".into(),
            "1".into(),
            "--fee".into(),
            "100001".into(),
            "--sequence".into(),
            "1".into(),
            "--memo-data".into(),
            "61".into(),
        ];
        assert!(write_wallet_signed_payment_v2(&flags)
            .err()
            .is_some_and(|e| e.contains("Fee exceeds wallet limit")));
        assert!(!fixture.signed_file_exists());
        flags.extend(["--max-signed-fee-atoms".into(), "100001".into()]);
        write_wallet_signed_payment_v2(&flags).unwrap();
        let signed: Value =
            serde_json::from_slice(&fs::read(&fixture.signed_file).unwrap()).unwrap();
        assert_eq!(signed["unsigned"]["fee"], 100001);
    }

    impl Drop for OfferCli {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// The `offer_create` a caller asks for: it sells 25 PFT for 10 of an
    /// issued asset and expires at `expiration_height`.
    fn requested_offer_create(owner: &str, expiration_height: u64) -> Value {
        serde_json::json!({
            "operation": "offer_create",
            "owner": owner,
            "taker_gets_asset_id": "PFT",
            "taker_gets_amount": 25,
            "taker_pays_asset_id": "01".repeat(48),
            "taker_pays_amount": 10,
            "expiration_height": expiration_height
        })
    }

    /// The `operation` a node echoes in its quote: `OfferCreateOperation` as
    /// serde writes it, so an expiry of 0 leaves the key out.
    fn quoted_offer_create(owner: &str, expiration_height: u64) -> Value {
        node_quote_for(owner, 25, 10, expiration_height)
    }

    /// The same for an `offer_create` that sells `taker_gets_amount` PFT for
    /// `taker_pays_amount` of the issued asset and expires at
    /// `expiration_height`.
    fn node_quote_for(
        owner: &str,
        taker_gets_amount: u64,
        taker_pays_amount: u64,
        expiration_height: u64,
    ) -> Value {
        serde_json::to_value(postfiat_types::OfferTransactionOperation::OfferCreate(
            postfiat_types::OfferCreateOperation {
                owner: owner.to_string(),
                taker_gets_asset_id: "PFT".to_string(),
                taker_gets_amount,
                taker_pays_asset_id: "01".repeat(48),
                taker_pays_amount,
                expiration_height,
            },
        ))
        .expect("offer_create operation serializes")
    }

    /// The quote of the second review of this signer: the caller asked to sell
    /// 25 PFT for 10 of an issued asset through height 500, and the node quotes
    /// 25 for 1 through height 501. The offer has an expiry, so this is not a
    /// dropped expiry: the node chose the price and the expiry.
    fn reviewers_quote(owner: &str) -> Value {
        node_quote_for(owner, 25, 1, 501)
    }

    #[test]
    fn offer_signer_refuses_a_quote_that_dropped_the_requested_expiry() {
        let cli = OfferCli::new("dropped-expiry");
        // The caller asks for an offer that expires at height 500 ...
        cli.write_quote_request(
            "offer-quote",
            &requested_offer_create(&cli.address, 500),
            Some(11),
        );
        // ... and the node answers with the same offer as one with no expiry:
        // the `expiration_height` key is not there.
        let quoted = quoted_offer_create(&cli.address, 0);
        assert_eq!(quoted.get("expiration_height"), None);
        cli.write_quote_response("offer-quote", &quoted);

        let error = cli
            .sign(true)
            .expect_err("a dropped expiry must be refused");
        assert!(
            error.contains("operation.expiration_height") && error.contains("500"),
            "{error}"
        );
        assert!(
            !cli.signed_file_exists(),
            "nothing is written when signing is refused"
        );
    }

    #[test]
    fn offer_signer_refuses_an_offer_with_no_expiry_when_no_request_is_given() {
        let cli = OfferCli::new("no-request");
        cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 0));

        let error = cli
            .sign(false)
            .expect_err("without the request an absent expiry is not signed");
        assert!(
            error.contains("--quote-request"),
            "the error says how to ask for a no-expiry offer: {error}"
        );
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_signs_a_requested_no_expiry_offer_from_a_node_quote() {
        let cli = OfferCli::new("requested-no-expiry");
        cli.write_quote_request(
            "offer-quote",
            &requested_offer_create(&cli.address, 0),
            None,
        );
        cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 0));

        cli.sign(true)
            .expect("a requested no-expiry offer is signed");
        let signed = cli.signed();
        signed.validate().expect("signed offer validates");
        let postfiat_types::OfferTransactionOperation::OfferCreate(create) =
            &signed.unsigned.operation
        else {
            panic!("expected an offer_create transaction");
        };
        assert_eq!(create.expiration_height, 0);
        assert_eq!(create.taker_gets_amount, 25);
        assert_eq!(create.taker_pays_amount, 10);
        assert!(signed
            .unsigned
            .signing_bytes()
            .ends_with(b"expiration_height=0\n"));
    }

    #[test]
    fn offer_signer_signs_a_requested_offer_when_the_quote_matches() {
        let cli = OfferCli::new("matching");
        cli.write_quote_request(
            "offer-quote",
            &requested_offer_create(&cli.address, 500),
            Some(11),
        );
        cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 500));

        cli.sign(true).expect("a matching quote is signed");
        let signed = cli.signed();
        let postfiat_types::OfferTransactionOperation::OfferCreate(create) =
            &signed.unsigned.operation
        else {
            panic!("expected an offer_create transaction");
        };
        assert_eq!(create.expiration_height, 500);
    }

    /// `operation` with `field` set to `value`.
    fn with_field(mut operation: Value, field: &str, value: Value) -> Value {
        operation[field] = value;
        operation
    }

    /// `operation` without `field`.
    fn without_field(mut operation: Value, field: &str) -> Value {
        operation
            .as_object_mut()
            .expect("operation object")
            .remove(field);
        operation
    }

    /// A caller that asked for the test offer with expiry 500 at sequence 11,
    /// and a node quote for exactly that.
    fn matching_offer_at_expiry_500(label: &str) -> OfferCli {
        let cli = OfferCli::new(label);
        cli.write_quote_request(
            "offer-quote",
            &requested_offer_create(&cli.address, 500),
            Some(11),
        );
        cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 500));
        cli
    }

    #[test]
    fn offer_signer_refuses_every_changed_field_of_the_quoted_operation() {
        let cli = matching_offer_at_expiry_500("changed-fields");
        let matching = quoted_offer_create(&cli.address, 500);
        let changed: [(&str, Value); 6] = [
            (
                "owner",
                serde_json::json!("pf0000000000000000000000000000000000000001"),
            ),
            ("taker_gets_asset_id", serde_json::json!("XPT")),
            ("taker_gets_amount", serde_json::json!(2500)),
            ("taker_pays_asset_id", serde_json::json!("02".repeat(48))),
            ("taker_pays_amount", serde_json::json!(1)),
            ("expiration_height", serde_json::json!(501)),
        ];
        for (field, value) in changed {
            cli.write_quote_response("offer-quote", &with_field(matching.clone(), field, value));
            let error = cli
                .sign(true)
                .expect_err(format!("{field} changed").as_str());
            assert!(
                error.contains(&format!("operation.{field}")),
                "{field}: {error}"
            );
            assert!(!cli.signed_file_exists(), "{field}");
        }

        // The blocker: the key is gone, so the signature would commit to 0.
        cli.write_quote_response("offer-quote", &without_field(matching, "expiration_height"));
        let error = cli
            .sign(true)
            .expect_err("a quote without the requested expiry is refused");
        assert!(
            error.contains("operation.expiration_height") && error.contains("500"),
            "{error}"
        );
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_refuses_an_extra_or_mistyped_field_in_the_quote() {
        let cli = matching_offer_at_expiry_500("extra-mistyped");
        let matching = quoted_offer_create(&cli.address, 500);
        // A key the requested operation does not have.
        cli.write_quote_response(
            "offer-quote",
            &with_field(matching.clone(), "extra", serde_json::json!(1)),
        );
        let error = cli.sign(true).expect_err("extra key");
        assert!(error.contains("operation.extra"), "{error}");
        assert!(!cli.signed_file_exists());

        // A value of another JSON type than the requested one. The quote
        // validator refuses these before the comparison, by field name.
        let mistyped = [
            ("taker_gets_amount", serde_json::json!(25.0)),
            ("taker_gets_amount", serde_json::json!("25")),
            ("expiration_height", serde_json::json!(500.0)),
            ("expiration_height", serde_json::json!("500")),
        ];
        for (field, value) in mistyped {
            cli.write_quote_response("offer-quote", &with_field(matching.clone(), field, value));
            let error = cli
                .sign(true)
                .expect_err(format!("{field} mistyped").as_str());
            assert!(error.contains(field), "{field}: {error}");
            assert!(!cli.signed_file_exists(), "{field}");
        }

        // Another kind of operation: a valid `offer_cancel` where the caller
        // asked for an `offer_create`.
        cli.write_quote_response(
            "offer-quote",
            &serde_json::json!({
                "operation": "offer_cancel",
                "offer_id": "ab".repeat(48),
                "owner": cli.address
            }),
        );
        let error = cli.sign(true).expect_err("operation changed");
        assert!(
            error.contains("operation.operation") && error.contains("offer_cancel"),
            "{error}"
        );
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_refuses_a_request_that_is_not_the_one_quoted() {
        // The response is for another request.
        {
            let cli = matching_offer_at_expiry_500("other-response-id");
            cli.write_quote_response("offer-quote-other", &quoted_offer_create(&cli.address, 500));
            let error = cli.sign(true).expect_err("response id");
            assert!(error.contains("id"), "{error}");
            assert!(!cli.signed_file_exists());
        }
        // The request names another source.
        {
            let cli = OfferCli::new("other-source");
            let other = "pf0000000000000000000000000000000000000001";
            let request = offer_fee_quote_request(
                "offer-quote",
                other,
                serde_json::to_string(&requested_offer_create(other, 500)).expect("operation JSON"),
                Some(11),
            );
            write_request_file(&cli.quote_request_file, &request).expect("write quote request");
            cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 500));
            let error = cli.sign(true).expect_err("source");
            assert!(error.contains("source") && error.contains(other), "{error}");
            assert!(!cli.signed_file_exists());
        }
        // The request asked for sequence 12 and the quote is for 11.
        {
            let cli = OfferCli::new("other-sequence");
            cli.write_quote_request(
                "offer-quote",
                &requested_offer_create(&cli.address, 500),
                Some(12),
            );
            cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 500));
            let error = cli.sign(true).expect_err("sequence");
            assert!(error.contains("sequence"), "{error}");
            assert!(!cli.signed_file_exists());
        }
        // The request is for another method.
        {
            let cli = matching_offer_at_expiry_500("other-method");
            let request = transfer_fee_quote_request(
                "offer-quote",
                &cli.address,
                "pf0000000000000000000000000000000000000001",
                25,
                Some(11),
            );
            write_request_file(&cli.quote_request_file, &request).expect("write quote request");
            let error = cli.sign(true).expect_err("method");
            assert!(error.contains("offer_fee_quote"), "{error}");
            assert!(!cli.signed_file_exists());
        }
        // The request's operation is not JSON.
        {
            let cli = matching_offer_at_expiry_500("bad-operation-json");
            let request =
                offer_fee_quote_request("offer-quote", &cli.address, "{not json", Some(11));
            write_request_file(&cli.quote_request_file, &request).expect("write quote request");
            let error = cli.sign(true).expect_err("operation_json");
            assert!(error.contains("operation_json"), "{error}");
            assert!(!cli.signed_file_exists());
        }
        // The request carries a key the operation does not have, so a typo in
        // it is not signed as if it had never been made.
        {
            let cli = OfferCli::new("misspelled-field");
            let misspelled = with_field(
                without_field(
                    requested_offer_create(&cli.address, 500),
                    "expiration_height",
                ),
                "expiration_heigth",
                serde_json::json!(500),
            );
            cli.write_quote_request("offer-quote", &misspelled, Some(11));
            cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 0));
            let error = cli.sign(true).expect_err("misspelled field");
            assert!(error.contains("operation.expiration_heigth"), "{error}");
            assert!(!cli.signed_file_exists());
        }
    }

    #[test]
    fn offer_signer_signs_a_request_that_omits_the_expiry_when_the_quote_does_too() {
        let cli = OfferCli::new("omitted-expiry");
        // An `offer_create` without `expiration_height` is one with no expiry
        // on the chain, which is what the node quotes.
        cli.write_quote_request(
            "offer-quote",
            &without_field(requested_offer_create(&cli.address, 0), "expiration_height"),
            None,
        );
        cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 0));

        cli.sign(true)
            .expect("a request without an expiry is signed");
        let postfiat_types::OfferTransactionOperation::OfferCreate(create) =
            &cli.signed().unsigned.operation
        else {
            panic!("expected an offer_create transaction");
        };
        assert_eq!(create.expiration_height, 0);
    }

    #[test]
    fn offer_signer_refuses_a_create_quote_when_no_request_is_given() {
        // The second review's example. The caller asked to sell 25 PFT for 10
        // of an issued asset through height 500; a dishonest node quotes 25
        // for 1 through height 501. With no request to compare with, the node
        // chose the price and the expiry of what would be signed.
        let cli = OfferCli::new("no-request-finite-create");
        let quoted = reviewers_quote(&cli.address);
        assert_eq!(quoted["expiration_height"], 501);
        assert_eq!(quoted["taker_pays_amount"], 1);
        cli.write_quote_response("offer-quote", &quoted);

        let error = cli
            .sign(false)
            .expect_err("without the request no offer_create is signed");
        assert!(
            error.contains("--quote-request")
                && error.contains("the offer_fee_quote request the caller sent"),
            "the error says which request is needed: {error}"
        );
        assert!(
            !cli.signed_file_exists(),
            "nothing is written when signing is refused"
        );
    }

    #[test]
    fn offer_signer_refuses_a_cancel_quote_when_no_request_is_given() {
        // The caller wants to cancel one offer. With no request, nothing ties
        // the quote to it: the node can name another offer, and its ownership
        // and state are all the ledger would check.
        let cli = OfferCli::new("no-request-cancel");
        cli.write_quote_response(
            "offer-quote",
            &serde_json::json!({
                "operation": "offer_cancel",
                "offer_id": "cd".repeat(48),
                "owner": cli.address
            }),
        );

        let error = cli
            .sign(false)
            .expect_err("without the request no cancellation is signed");
        assert!(
            error.contains("--quote-request")
                && error.contains("the offer_fee_quote request the caller sent"),
            "the error says which request is needed: {error}"
        );
        assert!(
            !cli.signed_file_exists(),
            "nothing is written when signing is refused"
        );
    }

    #[test]
    fn offer_signer_refuses_an_explicit_zero_expiry_when_no_request_is_given() {
        let cli = OfferCli::new("no-request-explicit-zero");
        cli.write_quote_response(
            "offer-quote",
            &with_field(
                quoted_offer_create(&cli.address, 0),
                "expiration_height",
                serde_json::json!(0),
            ),
        );

        let error = cli
            .sign(false)
            .expect_err("without the request an explicit 0 is not signed either");
        assert!(error.contains("--quote-request"), "{error}");
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_refuses_the_reviewers_quote_when_the_request_is_given() {
        // The same quote with the caller's request: refused. The first field
        // that differs is the one reported, in the order the Python wallet
        // reports fields.
        let cli = OfferCli::new("reviewers-quote-with-request");
        cli.write_quote_request(
            "offer-quote",
            &requested_offer_create(&cli.address, 500),
            None,
        );
        cli.write_quote_response("offer-quote", &reviewers_quote(&cli.address));
        let error = cli
            .sign(true)
            .expect_err("a quote with another expiry and price is refused");
        assert!(
            error.contains("operation.expiration_height")
                && error.contains("the request asks for 500 and the quote has 501"),
            "{error}"
        );
        assert!(!cli.signed_file_exists());

        // The price alone.
        let mut another_price = quoted_offer_create(&cli.address, 500);
        another_price["taker_pays_amount"] = serde_json::json!(1);
        cli.write_quote_response("offer-quote", &another_price);
        let error = cli
            .sign(true)
            .expect_err("a quote with another price is refused");
        assert!(
            error.contains("operation.taker_pays_amount")
                && error.contains("the request asks for 10 and the quote has 1"),
            "{error}"
        );
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_refuses_a_request_flag_given_without_a_value() {
        // The flag is there, but no file follows it.
        let cli = OfferCli::new("request-without-a-value");
        cli.write_quote_response("offer-quote", &reviewers_quote(&cli.address));
        let mut flags = cli.flags(false);
        flags.push("--quote-request".to_string());
        let error = write_wallet_signed_offer_transaction(&flags)
            .expect_err("a flag without a value is not a request");
        assert!(
            error.contains("--quote-request") && error.contains("without a value"),
            "the error names the flag and what is wrong with it: {error}"
        );
        assert!(!cli.signed_file_exists());

        // A value that is not a request file.
        let mut flags = cli.flags(true);
        let position = flags
            .iter()
            .position(|flag| flag == "--quote-request")
            .expect("flag");
        flags[position + 1] = format!("{}/does-not-exist.request.json", cli.root.display());
        let error = write_wallet_signed_offer_transaction(&flags)
            .expect_err("a path that is not a request file is refused");
        assert!(
            error.contains("offer quote request read failed") && error.contains("does-not-exist"),
            "{error}"
        );
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_refuses_a_request_flag_followed_by_another_flag() {
        // Another flag stands where the request file should be, so every flag
        // is known and the command cannot blame an unknown one.
        let cli = OfferCli::new("request-then-flag");
        cli.write_quote_response("offer-quote", &reviewers_quote(&cli.address));
        let mut flags = cli.flags(false);
        flags.extend(["--quote-request".to_string(), "--backup-file".to_string()]);

        let error = write_wallet_signed_offer_transaction(&flags)
            .expect_err("a flag in place of the request file is not a request");
        assert!(
            error.contains("--quote-request is given without a value"),
            "{error}"
        );
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_signs_a_quote_for_a_request_with_proxy_parent_pins() {
        // A wallet proxy pins the request to a parent block. The node accepts
        // that, so the caller must be able to give the signer the request as
        // it was sent.
        let state_root = "22".repeat(48);
        let parent_hash = "11".repeat(48);
        let pins = [
            ("height", None, None),
            ("root", Some(state_root.as_str()), None),
            ("hash", None, Some(parent_hash.as_str())),
            (
                "both",
                Some(state_root.as_str()),
                Some(parent_hash.as_str()),
            ),
        ];
        for (label, state_root, parent_hash) in pins {
            let cli = OfferCli::new(label);
            cli.write_pinned_quote_request(
                "offer-quote",
                &requested_offer_create(&cli.address, 500),
                20,
                state_root,
                parent_hash,
            );
            cli.write_quote_response("offer-quote", &reviewers_quote(&cli.address));
            // The pins do not loosen the comparison.
            let error = cli.sign(true).expect_err(label);
            assert!(
                error.contains("operation.expiration_height"),
                "{label}: {error}"
            );
            assert!(!cli.signed_file_exists(), "{label}");

            cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 500));
            cli.sign(true)
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            cli.forget_signed_output();
        }
        // The node's own rule: a root or a parent hash needs the height.
        let cli = OfferCli::new("root-without-height");
        let request = offer_fee_quote_request(
            "offer-quote",
            &cli.address,
            serde_json::to_string(&requested_offer_create(&cli.address, 500))
                .expect("operation JSON"),
            None,
        )
        .with_param("proxy_required_state_root", "22".repeat(48))
        .expect("add a pin");
        write_request_file(&cli.quote_request_file, &request).expect("write quote request");
        cli.write_quote_response("offer-quote", &quoted_offer_create(&cli.address, 500));
        let error = cli.sign(true).expect_err("a root pin without the height");
        assert!(
            error.contains("proxy_required_state_root")
                && error.contains("requires proxy_required_current_height"),
            "{error}"
        );
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_refuses_a_flag_it_does_not_know() {
        let cli = matching_offer_at_expiry_500("misspelled-flag");
        // A misspelled `--quote-request` is refused as a flag the command does
        // not know. It must not read as some other flag, nor as a missing
        // request that the error puts down to the caller's path.
        let mut flags = cli.flags(false);
        flags.extend(["--quote-reqest".to_string(), cli.quote_request_file.clone()]);
        let error = write_wallet_signed_offer_transaction(&flags)
            .expect_err("a flag the command does not know is refused");
        assert!(error.contains("unknown flag `--quote-reqest`"), "{error}");
        assert!(!cli.signed_file_exists());
    }

    #[test]
    fn offer_signer_binds_an_offer_cancel_to_its_request() {
        let cli = OfferCli::new("offer-cancel");
        let offer_id = "ab".repeat(48);
        let requested = serde_json::json!({
            "operation": "offer_cancel",
            "offer_id": offer_id,
            "owner": cli.address
        });
        cli.write_quote_request("offer-quote", &requested, None);
        cli.write_quote_response("offer-quote", &requested);
        cli.sign(true).expect("a matching offer_cancel is signed");
        let signed = cli.signed();
        cli.forget_signed_output();
        assert_eq!(
            signed.unsigned.operation,
            postfiat_types::OfferTransactionOperation::OfferCancel(
                postfiat_types::OfferCancelOperation {
                    offer_id: offer_id.clone(),
                    owner: cli.address.clone(),
                }
            )
        );

        for (field, value) in [
            ("offer_id", serde_json::json!("cd".repeat(48))),
            (
                "owner",
                serde_json::json!("pf0000000000000000000000000000000000000001"),
            ),
            ("offer_ids", serde_json::json!([offer_id])),
        ] {
            cli.write_quote_response("offer-quote", &with_field(requested.clone(), field, value));
            let error = cli
                .sign(true)
                .expect_err(format!("{field} changed").as_str());
            assert!(
                error.contains(&format!("operation.{field}")),
                "{field}: {error}"
            );
            assert!(!cli.signed_file_exists(), "{field}");
        }
    }

    /// The third review of this signer. `operation(address)` is what the caller
    /// asked for, with a field that no offer operation of this SDK has. The
    /// quote carries it too: a node on a later protocol echoes the request.
    /// They agree, so the comparison lets the quote through, and the typed
    /// operation left the field out of what was signed.
    fn assert_signer_refuses_a_dropped_field(
        label: &str,
        operation: impl Fn(&str) -> Value,
        extra: Value,
    ) {
        let cli = OfferCli::new(label);
        let requested = with_field(operation(&cli.address), "extra", extra);
        cli.write_quote_request("offer-quote", &requested, Some(11));
        cli.write_quote_response("offer-quote", &requested);

        let error = cli
            .sign(true)
            .expect_err("a field the signed operation would drop is refused");
        assert!(
            error.contains("operation.extra")
                && error.contains("the operation the wallet would sign has no extra"),
            "{error}"
        );
        assert!(
            !cli.signed_file_exists(),
            "nothing is written when signing is refused"
        );
    }

    #[test]
    fn offer_signer_refuses_a_create_with_a_field_the_signed_operation_would_drop() {
        assert_signer_refuses_a_dropped_field(
            "dropped-field-create",
            |owner| requested_offer_create(owner, 500),
            serde_json::json!({ "a": [1, 2] }),
        );
    }

    #[test]
    fn offer_signer_refuses_a_cancel_with_a_field_the_signed_operation_would_drop() {
        assert_signer_refuses_a_dropped_field(
            "dropped-field-cancel",
            |owner| {
                serde_json::json!({
                    "operation": "offer_cancel",
                    "offer_id": "ab".repeat(48),
                    "owner": owner
                })
            },
            serde_json::json!("only_if_still_open"),
        );
    }
}
