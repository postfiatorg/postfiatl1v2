#[cfg(test)]
use postfiat_node::{assemble_consensus_v2_commit, certify_and_persist_consensus_v2_votes};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Output, Stdio};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc, Condvar, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use flate2::read::GzDecoder;
use serde::de::DeserializeOwned;
use sha2::{Digest as Sha2Digest, Sha256};
use zeroize::Zeroizing;

#[cfg(test)]
use postfiat_consensus_cobalt::VALIDATOR_REGISTRY_OP_ROTATE_KEY;
use postfiat_crypto_provider::{
    bytes_to_hex, hash_hex, hex_to_bytes, ml_dsa_65_sign_with_context,
    ml_dsa_65_verify_with_context, ML_DSA_65_ALGORITHM, ML_DSA_65_PUBLIC_KEY_BYTES,
    ML_DSA_65_SIGNATURE_BYTES,
};
use postfiat_network::{
    frame_message, verify_message_payload, FramedMessage, NetworkDomain, NetworkTopology,
    DEFAULT_BASE_PORT,
};
#[cfg(any(debug_assertions, test))]
use postfiat_node::faucet_key;
#[cfg(debug_assertions)]
use postfiat_node::faucet_key_from_file;
use postfiat_node::{
    account, account_assets, account_bridge_holds, account_escrows, account_lines, account_nfts,
    account_offers, account_tx, account_tx_index_status, active_validator_ids_for_block,
    admit_fastlane_primary_to_mempool, aggregate_block_certificate,
    aggregate_block_timeout_certificate, aggregate_prevalidated_verified_block_certificate,
    apply_amendment, apply_batch, apply_batch_with_expected_commit_identity,
    apply_batch_with_replay, apply_batch_with_verified_certificate_with_timings,
    apply_bridge_batch, apply_bridge_batch_with_replay, apply_governance_batch,
    apply_governance_batch_with_replay, apply_shielded_batch, apply_shielded_batch_with_replay,
    apply_validator_registry_update, assemble_cobalt_authority_transition,
    assemble_ethereum_checkpoint_certificate, assemble_external_lane_checkpoint_certificate,
    assemble_signed_fastpay_recovery_governance_bootstrap,
    assemble_signed_fastswap_governance_bootstrap, assemble_signed_governance_amendment,
    assemble_signed_validator_registry_update,
    assemble_signed_vault_bridge_route_profile_governance, asset_bridge_holds, asset_fee_quote,
    asset_info, asset_orchard_action_status, asset_orchard_note_status,
    asset_orchard_pricing_claim, asset_orchard_private_egress_binding, asset_orchard_scan,
    atomic_settlement_template, atomic_swap_fee_quote, atomic_swap_fee_quote_typed_error_code,
    batch_archive, block_proposer, block_proposer_for_status, blocks, book_offers, bridge_pause,
    bridge_state, bridge_transfer, bridge_upsert_domain, build_ethereum_receipt_proof,
    build_external_lane_lock_proof, build_history_archive_window, build_pftl_swap_quote,
    certify_batch_round, checkpoint_pending, configure_storage_backend, conformance_shielded_batch,
    consensus_v2_active_at, consensus_v2_proposer_view_spent, consensus_v2_required_reproposal,
    create_asset_orchard_egress, create_asset_orchard_egress_batch, create_asset_orchard_ingress,
    create_asset_orchard_ingress_batch, create_asset_orchard_private_egress_batch,
    create_asset_orchard_private_primary_issue, create_asset_orchard_private_primary_issue_batch,
    create_asset_orchard_private_primary_redeem, create_asset_orchard_private_primary_redeem_batch,
    create_asset_orchard_swap_action, create_asset_orchard_swap_action_verified,
    create_atomic_swap_mempool_batch_for_tx_id, create_block_timeout_vote, create_block_vote,
    create_block_vote_for_verified_proposal, create_block_vote_with_timings,
    create_bridge_domain_batch, create_bridge_pause_batch, create_bridge_transfer_batch,
    create_cobalt_authority_transition, create_cobalt_authority_transition_batch,
    create_consensus_v2_precommit_vote, create_consensus_v2_prepare_vote,
    create_consensus_v2_proposal_for_block, create_deployment_manifest,
    create_deployment_publisher_private_key, create_fastpay_recovery_governance_bootstrap,
    create_fastswap_governance_bootstrap, create_governance_batch,
    create_governance_genesis_bundle, create_governance_replay_package,
    create_history_archive_handoff, create_mempool_batch, create_operator_control_attestation,
    create_operator_manifest, create_operator_onboarding_keys, create_orchard_action_batch,
    create_orchard_deposit_action, create_orchard_deposit_action_batch,
    create_orchard_output_action, create_orchard_spend_action, create_orchard_withdraw_action,
    create_orchard_withdraw_action_batch, create_shielded_atomic_batch,
    create_shielded_migrate_batch, create_shielded_mint_batch, create_shielded_spend_batch,
    create_shielded_swap_action_batch, create_signed_asset_transaction_batch,
    create_storage_activation_batch, create_storage_activation_template,
    create_storage_cancellation_batch, create_storage_cancellation_template, create_transfer_batch,
    create_validator_registry_update, create_vault_bridge_route_profile_governance,
    detect_block_proposal_equivocation, detect_block_vote_equivocation, escrow_fee_quote,
    escrow_info, export_deployment_publisher_public_key, export_history_archive_window,
    export_market_ops_replay_bundle, export_signed_snapshot,
    export_signed_snapshot_from_finalized_checkpoint, export_snapshot,
    export_snapshot_from_finalized_checkpoint, export_snapshot_publisher_public_key,
    export_vault_bridge_reserve_replay_bundle, external_lane_export,
    external_lane_export_proof_input, external_lane_export_status, external_lane_info,
    fastlane_primary_filing_form_refusal, fastpay_fee_quote, fastpay_wal_export_v1, fx_fix_info,
    fx_fix_list, fx_fix_quote, fx_fix_reservation_info, governance_agent_evidence_lineage_audit,
    governance_agent_gate_10_1, governance_agent_gate_10_5, governance_agent_gate_14,
    governance_agent_gate_15, governance_agent_gate_1_5, governance_agent_gate_3_5,
    governance_agent_gate_3_6, governance_agent_gate_7_5, governance_agent_gate_7_6,
    governance_agent_gate_8_5, governance_agent_gate_9_5,
    governance_agent_implementation_execution, governance_agent_model_request,
    governance_agent_round_seed_input_from_optional_parts, history_checkpoint_rebuild_from_archive,
    history_prune, history_prune_plan, history_prune_recover, history_status,
    import_history_archive_window, import_signed_snapshot,
    import_signed_snapshot_from_finalized_checkpoint, import_snapshot,
    import_snapshot_from_finalized_checkpoint, init_chain,
    init_chain_consensus_v2_with_native_supply_and_activations, init_chain_from_genesis_file,
    init_chain_with_native_supply, issuer_assets, issuer_nfts, live_consensus_v2_context,
    market_ops_operation_bundle, market_ops_status, mempool_state, metrics,
    nav_reserve_proof_status, navcoin_bridge_claims, navcoin_bridge_destination_consume,
    navcoin_bridge_export_debit, navcoin_bridge_import_return, navcoin_bridge_launch_config_init,
    navcoin_bridge_launch_config_template, navcoin_bridge_packet, navcoin_bridge_packet_preflight,
    navcoin_bridge_primary_subscribe, navcoin_bridge_receipt_replay,
    navcoin_bridge_record_fork_rehearsal, navcoin_bridge_record_return_burn,
    navcoin_bridge_refund_source, navcoin_bridge_return_burn_request, navcoin_bridge_route_init,
    navcoin_bridge_routes, navcoin_bridge_supply_status, nft_fee_quote, nft_info,
    observe_ethereum_checkpoint, observe_external_lane_checkpoint, offer_fee_quote, offer_info,
    orchard_disclosure_packet, orchard_disclosure_verify, orchard_fee_resource_policy,
    orchard_frontier_cache_warm, orchard_operator_policy, orchard_pool_report, orchard_test_vector,
    orchard_view_key_export, orchard_wallet_keygen, orchard_wallet_scan, owned_apply,
    owned_apply_report, owned_apply_v3, owned_cancel_attest_v3, owned_certificate_domain,
    owned_certificate_v3, owned_objects, owned_recovery_capabilities_v3, owned_recovery_status_v3,
    owned_safe_unlock, owned_sign, owned_sign_v3, owned_unwrap_apply, owned_unwrap_apply_report,
    owned_unwrap_apply_v3, owned_unwrap_sign, owned_unwrap_sign_v3, parse_export_amount_atoms,
    parse_export_max_fee_atoms, pftl_uniswap_checkpoint_witness_v2,
    pftl_uniswap_export_proof_input, pftl_uniswap_receipt_witness, pfusdc_checkpoint_witness,
    pfusdc_egress_witness, pfusdc_ingress_preflight, pfusdc_refund_witness, private_account_lines,
    private_pool_market, private_pool_page, private_pool_receipts, private_pool_snapshot,
    private_readiness, propose_batch, propose_batch_with_required_parent_with_timings,
    ratify_governance, ratify_solana_exit_decision, ratify_storage_activation,
    ratify_storage_cancellation, ratify_validator_set, read_block_vote_for_verified_proposal,
    read_consensus_v2_qc_graph_for_proposal, rebuild_account_tx_index,
    rebuild_transactional_storage, receipts, reconcile_terminal_mempool_entries,
    recover_interrupted_ordered_commit, replay_market_ops_bundle,
    replay_vault_bridge_reserve_bundle, run_once, shield_disclose, shield_mint, shield_scan,
    shield_spend, shield_turnstile, shielded_tree_root, sign_cobalt_authority_transition,
    sign_ethereum_checkpoint_vote, sign_external_lane_checkpoint_vote,
    sign_governance_amendment_authorization, sign_validator_registry_update_authorization,
    sign_verified_block_proposal, simulate_shielded_batch, stage_deployment_validator_units,
    stage_validator_key, status, submit_signed_asset_transaction_json_to_mempool,
    submit_signed_atomic_swap_transaction_json_to_mempool,
    submit_signed_escrow_transaction_json_to_mempool,
    submit_signed_nft_transaction_json_to_mempool, submit_signed_offer_transaction_json_to_mempool,
    submit_signed_payment_v2_json_to_mempool, submit_signed_transfer_json_to_mempool,
    submit_signed_transfer_to_mempool, submit_transfer_to_mempool, transfer, transfer_fee_quote,
    tx_finality, validate_local_keys, validator_keys, validator_registry_root_report,
    vault_bridge_asset_id, vault_bridge_bootstrap_bundle, vault_bridge_conservation_audit,
    vault_bridge_deposit_intent, vault_bridge_deposit_plan, vault_bridge_deposit_relay_bundle,
    vault_bridge_deposit_relay_rpc_bundle, vault_bridge_receipts, vault_bridge_route,
    vault_bridge_status, vault_bridge_withdrawal_plan, vault_bridge_withdrawal_relay_bundle,
    vault_bridge_withdrawal_signature_bundle, verify_block_proposal_equivocation,
    verify_block_timeout_certificate_file, verify_block_vote_equivocation, verify_blocks,
    verify_bridge, verify_consensus_v2_proposal_matches_block,
    verify_deployment_manifest_with_record, verify_finalized_checkpoint,
    verify_governance_amendment_replay_bundle, verify_governance_genesis_bundle,
    verify_governance_genesis_bundle_snapshot, verify_governance_replay_package,
    verify_governance_with_options, verify_history_archive_handoff,
    verify_history_archive_window_bundle, verify_mempool, verify_operator_control_attestation,
    verify_operator_independence, verify_operator_manifest, verify_or_apply_orchard_action,
    verify_shielded, verify_signed_block_proposal, verify_state,
    verify_validator_registry_lifecycle_replay_bundle, verify_validator_registry_update_file,
    wallet_keygen, wallet_restore, wallet_sign_asset_transaction, wallet_sign_escrow_transaction,
    wallet_sign_offer_transaction, wallet_sign_transfer, wallet_test_vector,
    write_consensus_v2_block_certificate_file,
    write_consensus_v2_topology_with_native_supply_and_activations,
    write_external_lane_export_proof_input, write_local_topology,
    write_local_topology_with_native_supply, write_topology_from_genesis_file,
    AccountAssetsOptions, AccountBridgeHoldsOptions, AccountEscrowsOptions, AccountLinesOptions,
    AccountNftsOptions, AccountOffersOptions, AccountTxIndexOptions, AccountTxQueryOptions,
    ApplyAmendmentOptions, ApplyBatchOptions, ApplyBatchTimingReport, AssetBridgeHoldsOptions,
    AssetFeeQuoteOptions, AssetFeeQuoteReport, AssetInfoOptions, AssetOrchardActionStatusOptions,
    AssetOrchardEgressBatchOptions, AssetOrchardEgressCreateOptions,
    AssetOrchardIngressBatchOptions, AssetOrchardIngressCreateOptions,
    AssetOrchardNoteStatusOptions, AssetOrchardPairReadOptions,
    AssetOrchardPrivateEgressBatchOptions, AssetOrchardPrivateEgressCreateOptions,
    AssetOrchardPrivatePrimaryIssueBatchOptions, AssetOrchardPrivatePrimaryIssueCreateOptions,
    AssetOrchardPrivatePrimaryRedeemBatchOptions, AssetOrchardPrivatePrimaryRedeemCreateOptions,
    AssetOrchardScanOptions, AssetOrchardSwapCreateOptions, AssetOrchardSwapCreateReport,
    AtomicSettlementTemplateOptions, AtomicSwapFeeQuoteOptions, AtomicSwapQuoteLegInput,
    AtomicSwapTargetBatchOptions, BatchArchiveQueryOptions, BatchCertificateRoundOptions,
    BatchCertificateRoundReport, BatchProposalOptions, BatchProposalTimingReport,
    BatchTransferOptions, BlockCertificateFile, BlockCertificateFromArchiveOptions,
    BlockCertificateOptions, BlockProposalEquivocationOptions, BlockProposalFile,
    BlockProposerOptions, BlockQueryOptions, BlockTimeoutCertificateFile,
    BlockTimeoutCertificateOptions, BlockTimeoutCertificateVerifyOptions, BlockTimeoutVoteFile,
    BlockTimeoutVoteOptions, BlockVoteCreationTimingReport, BlockVoteEquivocationOptions,
    BlockVoteFile, BlockVoteForVerifiedProposalOptions, BlockVoteOptions,
    BlockVoteWithTimingsReport, BookOffersOptions, BridgeDomainBatchOptions, BridgeDomainOptions,
    BridgePauseBatchOptions, BridgePauseOptions, BridgeTransferBatchOptions, BridgeTransferOptions,
    CertificateRoundPrivateKeyPolicy, CobaltAuthorityTransitionAssembleOptions,
    CobaltAuthorityTransitionBatchOptions, CobaltAuthorityTransitionCreateOptions,
    CobaltAuthorityTransitionSignOptions, DeploymentManifestCreateOptions,
    DeploymentManifestVerifyOptions, DeploymentPublisherKeyCreateOptions,
    DeploymentPublisherKeyExportOptions, DeploymentSignerShape,
    DeploymentValidatorUnitsStageOptions, EscrowFeeQuoteOptions, EscrowFeeQuoteReport,
    EscrowInfoOptions, EthereumCheckpointCertificateAssembleOptions,
    EthereumCheckpointObserveOptions, EthereumCheckpointVoteSignOptions,
    EthereumReceiptProofBuildOptions, ExpectedBatchCommitIdentity,
    ExternalLaneCheckpointAssembleOptions, ExternalLaneCheckpointObserveOptions,
    ExternalLaneCheckpointSignOptions, ExternalLaneExportOptions,
    ExternalLaneExportProofInputOptions, ExternalLaneExportSelector,
    ExternalLaneExportStatusOptions, ExternalLaneInfoOptions, ExternalLaneLockProofOptions,
    FastPayFeeQuoteOptions, FastPayRecoveryGovernanceBootstrapOptions,
    FastSwapGovernanceBootstrapOptions, FxFixInfoOptions, FxFixListOptions, FxFixQuoteOptions,
    FxFixReservationInfoOptions, GenesisFaucetKeyTarget,
    GovernanceAgentEvidenceLineageAuditOptions, GovernanceAgentGate10_1Options,
    GovernanceAgentGate10_5Options, GovernanceAgentGate14Options, GovernanceAgentGate15Options,
    GovernanceAgentGate3_5Options, GovernanceAgentGate3_6Options, GovernanceAgentGate7_5Options,
    GovernanceAgentGate7_6Options, GovernanceAgentGate8_5Options, GovernanceAgentGate9_5Options,
    GovernanceAgentGateOptions, GovernanceAgentImplementationExecutionOptions,
    GovernanceAgentModelRequestOptions, GovernanceAmendmentAssembleOptions,
    GovernanceAmendmentReplayVerifyOptions, GovernanceAuthorizationSignOptions,
    GovernanceBatchOptions, GovernanceGenesisBundleOptions, GovernanceGenesisVerifyOptions,
    GovernanceReplayBuildOptions, GovernanceReplayVerifyOptions, GovernanceVerifyOptions,
    HistoryArchiveHandoffCreateOptions, HistoryArchiveHandoffVerifyOptions,
    HistoryArchiveWindowBuildOptions, HistoryArchiveWindowBundle,
    HistoryArchiveWindowExportOptions, HistoryArchiveWindowImportOptions,
    HistoryArchiveWindowVerifyOptions, HistoryCheckpointRebuildFromArchiveOptions, HistoryOptions,
    InitConsensusV2Options, InitFromGenesisFileOptions, InitOptions, IssuerAssetsOptions,
    IssuerNftsOptions, MarketOpsOperationBundleOptions, MarketOpsReplayBundleExportOptions,
    MarketOpsReplayBundleVerifyOptions, MarketOpsStatusOptions, MempoolBatchOptions,
    NavReserveProofStatusOptions, NavcoinBridgeClaimsOptions,
    NavcoinBridgeDestinationConsumeOptions, NavcoinBridgeExportDebitOptions,
    NavcoinBridgeImportReturnOptions, NavcoinBridgeLaunchConfigInitOptions,
    NavcoinBridgeLaunchConfigTemplateOptions, NavcoinBridgePacketOptions,
    NavcoinBridgePacketPreflightOptions, NavcoinBridgePrimarySubscribeOptions,
    NavcoinBridgeReceiptReplayOptions, NavcoinBridgeRecordForkRehearsalOptions,
    NavcoinBridgeRecordReturnBurnOptions, NavcoinBridgeRefundSourceOptions,
    NavcoinBridgeReturnBurnRequestOptions, NavcoinBridgeRouteInitOptions,
    NavcoinBridgeRoutesOptions, NavcoinBridgeSupplyStatusOptions, NftFeeQuoteOptions,
    NftInfoOptions, NodeOptions, OfferFeeQuoteOptions, OfferFeeQuoteReport, OfferInfoOptions,
    OperatorControlAttestationBody, OperatorControlAttestationCreateOptions,
    OperatorControlAttestationVerifyOptions, OperatorIndependenceEvidence,
    OperatorIndependenceVerifyOptions, OperatorManifestCreateOptions,
    OperatorManifestVerifyOptions, OperatorOnboardingKeygenOptions, OrchardActionBatchOptions,
    OrchardActionOptions, OrchardDepositActionBatchOptions, OrchardDepositActionOptions,
    OrchardDisclosureOptions, OrchardDisclosureVerifyOptions, OrchardFeeResourcePolicyOptions,
    OrchardOperatorPolicyOptions, OrchardOutputActionOptions, OrchardPoolReportOptions,
    OrchardSpendActionOptions, OrchardTestVectorOptions, OrchardViewKeyExportOptions,
    OrchardWalletKeygenOptions, OrchardWalletScanOptions, OrchardWithdrawActionBatchOptions,
    OrchardWithdrawActionOptions, OwnedObjectsOptions, PfUsdcCheckpointWitnessOptions,
    PfUsdcEgressWitnessOptions, PftlSwapDirection, PftlSwapOutputMode, PftlSwapQuoteOptions,
    PftlSwapQuoteRequestV1, PftlUniswapExportProofInputOptions, PftlUniswapReceiptWitnessOptions,
    PfusdcIngressPreflightOptions, PrivateAccountLinesOptions, PrivatePoolMarketOptions,
    PrivatePoolPageOptions, PrivatePoolReceiptsOptions, PrivatePoolSnapshotOptions,
    PrivateReadinessOptions, RatifyGovernanceOptions, RatifyValidatorSetOptions,
    ReceiptQueryOptions, RequiredBlockParent, ShieldMigrateBatchOptions, ShieldMintBatchOptions,
    ShieldMintOptions, ShieldSpendBatchOptions, ShieldSpendOptions, ShieldedAtomicBatchOptions,
    ShieldedBatchConformanceOptions, ShieldedBatchSimulateOptions, ShieldedSwapActionBatchOptions,
    SignedAssetTransactionBatchOptions, SignedAssetTransactionJsonSubmitOptions,
    SignedAtomicSwapTransactionJsonSubmitOptions, SignedEscrowTransactionJsonSubmitOptions,
    SignedFastPayRecoveryGovernanceBootstrapOptions, SignedFastSwapGovernanceBootstrapOptions,
    SignedNftTransactionJsonSubmitOptions, SignedOfferTransactionJsonSubmitOptions,
    SignedPaymentV2JsonSubmitOptions, SignedSnapshotExportOptions, SignedSnapshotImportOptions,
    SignedTransferJsonSubmitOptions, SignedTransferSubmitOptions,
    SignedVaultBridgeRouteProfileGovernanceOptions, SnapshotExportOptions, SnapshotImportOptions,
    SnapshotPublisherKeyExportOptions, StorageActivationBatchOptions,
    StorageActivationRatificationOptions, StorageActivationTemplateOptions,
    StorageBackendConfigureOptions, StorageCancellationBatchOptions,
    StorageCancellationRatificationOptions, StorageCancellationTemplateOptions,
    StorageMigrationOptions, TopologyConsensusV2Options, TopologyFromGenesisFileOptions,
    TopologyOptions, TransferFeeQuoteOptions, TransferFeeQuoteReport, TransferOptions,
    TxFinalityQueryOptions, TxFinalityReport, ValidatorKeyFile, ValidatorKeyRecord,
    ValidatorKeyStageOptions, ValidatorKeysOptions, ValidatorRegistry,
    ValidatorRegistryAuthorizationSignOptions, ValidatorRegistryLifecycleReplayVerifyOptions,
    ValidatorRegistryRootOptions, ValidatorRegistryUpdateApplyOptions,
    ValidatorRegistryUpdateAssembleOptions, ValidatorRegistryUpdateOptions,
    ValidatorRegistryUpdateVerifyOptions, VaultBridgeAssetIdOptions,
    VaultBridgeBootstrapBundleOptions, VaultBridgeBurnToRedeemBundleOptions,
    VaultBridgeConservationOptions, VaultBridgeDepositIntentOptions, VaultBridgeDepositPlanOptions,
    VaultBridgeDepositRelayBundleOptions, VaultBridgeDepositRelayRpcBundleOptions,
    VaultBridgeReceiptsOptions, VaultBridgeReserveReplayBundleExportOptions,
    VaultBridgeReserveReplayBundleVerifyOptions, VaultBridgeRouteOptions,
    VaultBridgeRouteProfileGovernanceOptions, VaultBridgeStatusOptions,
    VaultBridgeWithdrawalPlanOptions, VaultBridgeWithdrawalRelayBundleOptions,
    VaultBridgeWithdrawalSignatureBundleOptions, VerifiedBlockCertificateFile, WalletKeygenOptions,
    WalletRestoreOptions, WalletSignAssetTransactionOptions, WalletSignEscrowTransactionOptions,
    WalletSignOfferTransactionOptions, WalletSignTransferOptions, WalletTestVectorOptions,
    DEFAULT_BRIDGE_WITNESS_SIGNER, DEFAULT_GOVERNANCE_AGENT_COMPARISON_DIR,
    DEFAULT_GOVERNANCE_AGENT_DIR, DEFAULT_GOVERNANCE_AGENT_EVIDENCE_FILE,
    DEFAULT_GOVERNANCE_AGENT_GATE_10_1_REPORT, DEFAULT_GOVERNANCE_AGENT_GATE_10_5_REPORT,
    DEFAULT_GOVERNANCE_AGENT_GATE_14_REPORT, DEFAULT_GOVERNANCE_AGENT_GATE_15_REPORT,
    DEFAULT_GOVERNANCE_AGENT_GATE_1_5_REPORT, DEFAULT_GOVERNANCE_AGENT_GATE_3_5_REPORT,
    DEFAULT_GOVERNANCE_AGENT_GATE_3_6_REPORT, DEFAULT_GOVERNANCE_AGENT_GATE_7_5_REPORT,
    DEFAULT_GOVERNANCE_AGENT_GATE_7_6_REPORT, DEFAULT_GOVERNANCE_AGENT_GATE_8_5_REPLAY_BUNDLE,
    DEFAULT_GOVERNANCE_AGENT_GATE_8_5_REPORT, DEFAULT_GOVERNANCE_AGENT_GATE_9_5_REPORT,
    DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_EVIDENCE_FILE,
    DEFAULT_GOVERNANCE_AGENT_GUARDED_APPLY_RULESET_FILE,
    DEFAULT_GOVERNANCE_AGENT_IMPLEMENTATION_EXECUTION_REPORT,
    DEFAULT_GOVERNANCE_AGENT_IMPLEMENTATION_WORK_ITEM_FILE,
    DEFAULT_GOVERNANCE_AGENT_MODEL_REQUEST_FILE, EXTERNAL_LANE_EXPORT_DEFAULT_MAX_FEE_ATOMS,
    MAX_READ_QUERY_LIMIT, VALIDATOR_KEYS_FILE, VALIDATOR_REGISTRY_FILE,
};
#[cfg(test)]
use postfiat_node::{
    init, init_consensus_v2, init_consensus_v2_with_block_clock, write_consensus_v2_topology,
    write_consensus_v2_topology_with_block_clock,
};
use postfiat_ordering_fast::bft_quorum_threshold;
use postfiat_privacy_orchard::{AssetOrchardSwapProvingKey, AssetOrchardSwapVerifyingKey};
use postfiat_rpc_sdk::{
    error_response, success_response, to_pretty_json, RpcEvent, RpcRequest, RpcResponse,
    MAX_RPC_ID_BYTES, MAX_RPC_REQUEST_BYTES,
};
use postfiat_storage::NodeStore;
#[cfg(test)]
use postfiat_types::ValidatorRegistryEntry;
use postfiat_types::NAV_PROFILE_VERIFIER_MULTI_FETCH;
use postfiat_types::{
    BatchArchiveEntry, BlockHeader, BlockRecord, PftlUniswapMintPacketV2, Receipt, StatusReport,
    BRIDGE_DIRECTION_INBOUND, DEFAULT_BRIDGE_DOMAIN_ID, DEFAULT_SHIELDED_ASSET_ID,
    GOVERNANCE_AUTHORITY_MODE_COBALT_RATIFIED, GOVERNANCE_AUTHORITY_MODE_FOUNDATION,
    GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS,
    GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT, GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE,
    GOVERNANCE_KIND_AUTHORITY_MODE, GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT, GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH,
    GOVERNANCE_KIND_CRYPTO_POLICY, GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ORCHARD_POOL_PAUSE, GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
};

const DEFAULT_DATA_DIR: &str = ".postfiat/node0";
const DEFAULT_CHAIN_ID: &str = "postfiat-local";
const DEFAULT_NODE_ID: &str = "validator-0";
const DEFAULT_TOPOLOGY_FILE: &str = "devnet/configs/topology.json";
const MAX_TRANSPORT_SEND_RETRIES: usize = 16;
const DEFAULT_RPC_CATCH_UP_MAX_BLOCKS: usize = 64;
const DEFAULT_RPC_MEMPOOL_SUBMIT_PER_PEER: u64 = 16;
const DEFAULT_RPC_MEMPOOL_SUBMIT_TOTAL: u64 = 64;
const DEFAULT_RPC_ORCHARD_BATCH_CREATE_PER_PEER: u64 = 2;
const DEFAULT_RPC_ORCHARD_BATCH_CREATE_TOTAL: u64 = 8;
const DEFAULT_RPC_ORCHARD_BATCH_CREATE_CONCURRENT: u64 = 1;
const DEFAULT_RUN_PEER_CERTIFIED_MAX_ROUNDS: usize = 1_000_000;
const DIRECT_STATE_ENV: &str = "POSTFIAT_ALLOW_DIRECT_STATE";
const TRANSPORT_AUTH_SCHEMA: &str = "postfiat-transport-auth-v1";
use postfiat_node::BLOCK_CERTIFICATE_FILE_SCHEMA;
use postfiat_node::TRANSPORT_AUTH_CONTEXT;
const MAX_RPC_SERVE_ACTIVE_CONNECTIONS: usize = 64;
const TRANSPORT_BLOCK_VOTE_LISTEN_MAX_IN_FLIGHT: usize = 16;
/// Requests one validator transport service answers at once. A slot is taken
/// once the whole request has arrived and held until its answer is written;
/// an open connection that waits for or receives its next request holds none
/// (N13).
const TRANSPORT_VALIDATOR_MAX_IN_FLIGHT: usize = 16;
/// Connections one validator transport service keeps open at once. One more
/// gets a `connection` rejection line and is closed, instead of waiting in
/// the listener's queue. Each open connection takes two descriptors (the
/// stream and the clone kept to stop it) and up to 32 refused sockets linger,
/// so 2 x 256 + 32 = 544 stays within the default soft limit of 1,024 with
/// room for the validator's own outgoing streams.
const TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS: usize = 256;
/// An open connection with no request for this long is closed, and a request
/// that moves no byte for this long is cut and its connection closed. Inside a
/// request, `--timeout-ms` bounds the whole read from its first byte
/// and the whole answer write from its first write call.
const TRANSPORT_VALIDATOR_IDLE_CLOSE_MS: u64 = 60_000;
/// A connection carrying an authenticated validator session waits this long
/// for its next request: two hours, above the ~30 minutes between one
/// dialer's uses at the 300 s heartbeat with six rotating proposers. The
/// limit starts at the first sealed request after the hello; a connection
/// that sent a hello but no request keeps `TRANSPORT_VALIDATOR_IDLE_CLOSE_MS`.
const TRANSPORT_VALIDATOR_SESSION_IDLE_CLOSE_MS: u64 = 2 * 60 * 60 * 1_000;
/// Sessions have no re-keying: the dialer replaces a session this old with a
/// fresh ML-KEM exchange before its next request; below the listener's idle
/// limit, so a live session is retired by its dialer, not cut by its peer.
#[cfg(feature = "new-devnet-accounts")]
const TRANSPORT_VALIDATOR_SESSION_MAX_AGE_MS: u64 = 60 * 60 * 1_000;
/// TCP keepalive on session connections: a peer host that vanished without
/// FIN or RST is found dead after idle + interval * retries (~90 s), not the
/// two-hour session idle limit, so it stops holding a per-address slot.
#[cfg(feature = "new-devnet-accounts")]
const TRANSPORT_VALIDATOR_SESSION_KEEPALIVE_IDLE_MS: u64 = 60 * 1_000;
/// Gap between keepalive probes once the idle time has passed.
#[cfg(feature = "new-devnet-accounts")]
const TRANSPORT_VALIDATOR_SESSION_KEEPALIVE_INTERVAL_MS: u64 = 10 * 1_000;
/// Unanswered probes before the kernel resets the connection.
#[cfg(all(
    feature = "new-devnet-accounts",
    any(target_os = "linux", target_os = "macos")
))]
const TRANSPORT_VALIDATOR_SESSION_KEEPALIVE_RETRIES: u32 = 3;
/// After a pass stops accepting, a request that moves no byte for this long
/// (a new connection's first request, or one still arriving) is cut. A
/// connection that has been answered reads no further request.
const TRANSPORT_VALIDATOR_PASS_END_STALL_MS: u64 = 2_000;
/// Maximum wait for write progress in normal service and during drain.
const TRANSPORT_VALIDATOR_WRITE_PROGRESS_MS: u64 = 1_000;
/// Absolute write budget and common pass-end socket wait budget.
const TRANSPORT_VALIDATOR_PASS_END_HARD_LIMIT_MS: u64 = 10_000;
/// How often a connection waiting for its next request checks whether the
/// service is ending its pass.
const TRANSPORT_VALIDATOR_IDLE_POLL_MS: u64 = 250;
/// How long a refused connection stays half-open so its peer can read the
/// rejection line before the socket closes.
const TRANSPORT_VALIDATOR_REFUSAL_LINGER_MS: u64 = 1_000;
/// Refused sockets kept half-open at once; past this the oldest is closed at
/// once, so a burst of refusals cannot take the descriptors the cap saved.
const TRANSPORT_VALIDATOR_MAX_LINGERING_REFUSALS: usize = 32;
const TRANSPORT_VALIDATOR_MAX_REQUESTS_PER_CONNECTION: u64 = 4_096;
const TRANSPORT_VALIDATOR_RETAINED_SUMMARY_LIMIT: usize = 1_024;
const TRANSPORT_BATCH_SERVE_MAX_REJECTIONS: usize = 4_096;
const RPC_ORCHARD_ACTION_SPOOL_DIR: &str = "rpc-orchard-actions";
const RPC_ORCHARD_BATCH_SPOOL_DIR: &str = "rpc-orchard-batches";

#[derive(Debug, Clone, serde::Serialize)]
struct AssetOrchardSwapLiveRoundTimingReport {
    total_ms: f64,
    prewarm_prover_cache_ms: Option<f64>,
    swap_create_ms: f64,
    batch_wrap_ms: f64,
    transport_ms: f64,
}

#[derive(Debug, Clone, serde::Serialize)]
struct AssetOrchardSwapLiveRoundReport {
    schema: String,
    data_dir: String,
    topology_file: String,
    action_file: String,
    batch_file: String,
    output_note_files: [String; 2],
    artifact_dir: String,
    prewarm_prover_cache: bool,
    duplicate_local_verification_skipped: bool,
    swap_create: AssetOrchardSwapCreateReport,
    batch_id: String,
    batch_action_count: usize,
    transport: TransportPeerCertifiedBatchRoundReport,
    timings: AssetOrchardSwapLiveRoundTimingReport,
    report_file: Option<String>,
    round_ok: bool,
}

/// The data directory and vote-key file a command configures for its session
/// hello: the commands that take a vote-key file and can open or answer a
/// validator session. Others keep data_dir/validator_keys.json.
fn command_session_vote_key(args: &[String]) -> Option<(PathBuf, PathBuf)> {
    let (command, flags) = args.split_first()?;
    let key_flag = match command.as_str() {
        "transport-block-vote-listen"
        | "transport-validator-serve"
        | "transport-validator-node"
        | "transport-peer-certified-batch-round"
        | "transport-peer-certified-mempool-round"
        | "transport-peer-certified-batch-loop"
        | "transport-peer-certified-private-egress-loop"
        | "pftl-submit-certified-asset-ops"
        | "submit-certified-asset-ops"
        | "asset-orchard-swap-live-round" => "--key-file",
        "run"
            if matches!(
                flag_value(flags, "--mode"),
                Some("peer-certified" | "peer_certified")
            ) =>
        {
            "--key-file"
        }
        "rpc-serve" => "--finality-key-file",
        _ => return None,
    };
    if flag_present(flags, "--finality-signer-socket") {
        return None;
    }
    let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
    flag_value(flags, key_flag).map(|key| (PathBuf::from(data_dir), PathBuf::from(key)))
}

/// Registers the command's vote-key file for its data directory, once per
/// process; the caller holds the guard until the process exits.
fn register_command_session_vote_key(
    args: &[String],
) -> Result<Option<postfiat_node::ValidatorKeyFileRegistration>, String> {
    match command_session_vote_key(args) {
        Some((data_dir, key_file)) => register_session_vote_key(&data_dir, &key_file),
        None => Ok(None),
    }
}

fn main() {
    if let Err(error) = postfiat_node::crash_initialize() {
        eprintln!("invalid crash injection configuration: {error}");
        process::exit(2);
    }
    #[cfg(feature = "keyed-ledger")]
    postfiat_node::keyed_ledger::install_ledger_reader();
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|command| command == "upgrade") {
        let code = run_upgrade_command(&args[1..]);
        let _ = postfiat_storage::transactional::release_inactive_shared_transactional_stores();
        process::exit(code);
    }
    let is_rpc = args.first().is_some_and(|command| command == "rpc");
    let is_rpc_probe = args.first().is_some_and(|command| command == "rpc-probe");
    // Held until the process exits: delivery workers and late vote requests
    // outlive the command and may still open sessions.
    let session_vote_key = register_command_session_vote_key(&args);
    let result = match &session_vote_key {
        Ok(_) => run_cli(args.clone()),
        Err(error) => Err(error.clone()),
    };
    // A round's vote record may still wait for late answers (SCT-08 item 4).
    transport_runtime::wait_for_pending_block_vote_records();
    transport_runtime::wait_for_pending_attendance_broadcasts();
    let close_result =
        postfiat_storage::transactional::release_inactive_shared_transactional_stores()
            .map_err(|error| format!("transactional storage clean shutdown failed: {error}"));
    if let Err(error) = result {
        if is_rpc {
            let id = rpc_error_id(&args[1..]);
            let (code, message) = rpc_dispatch::rpc_dispatch_error_response_parts(&error);
            if let Err(print_error) = print_rpc_error(&id, code, message) {
                eprintln!("error: {error}");
                eprintln!("rpc error serialization failed: {print_error}");
            }
        } else if is_rpc_probe {
            eprintln!("{}", error.replace(['\r', '\n'], " "));
        } else {
            eprintln!("error: {error}");
            print_usage();
        }
        if let Err(close_error) = close_result {
            eprintln!("error: {close_error}");
        }
        process::exit(if error == "pq_policy_invalid" { 2 } else { 1 });
    }
    if let Err(error) = close_result {
        eprintln!("error: {error}");
        process::exit(1);
    }
}

#[cfg(feature = "engine-growth-fixture")]
include!("../../../../benchmarks/ledger-engine/growth-session.rs");

fn run_cli(args: Vec<String>) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err("missing command".to_string());
    };
    let flags = &args[1..];
    if matches!(command, "pq-operator-policy" | "pq-fee-resource-policy")
        || flags.iter().any(|s| {
            matches!(
                s.as_str(),
                "--pq-consensus-max-verifiers"
                    | "--pq-admission-max-verifiers"
                    | "--pq-admission-verifier-timeout-ms"
                    | "--pq-consensus-watchdog-warn-ms"
            )
        })
    {
        let path = Path::new(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
        if command == "pq-fee-resource-policy" {
            let report = postfiat_node::build_pq_fee_resource_policy_report(path)
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        let report =
            postfiat_node::configure_pq_policy(path, flags, command != "pq-operator-policy")?;
        if command == "pq-operator-policy" {
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
    }

    #[cfg(feature = "keyed-ledger")]
    if command == "engine-audit-native-supply" {
        let dir = flag_value(flags, "--data-dir").ok_or("missing --data-dir")?;
        let store = NodeStore::try_new(dir).map_err(|e| e.to_string())?;
        if store
            .read_genesis()
            .map_err(|e| e.to_string())?
            .ledger_engine_activation_height
            != Some(1)
        {
            return Err("requires the ledger engine profile".into());
        }
        let ledger = store.read_block_ledger().map_err(|e| e.to_string())?;
        let shielded = store.read_shielded().map_err(|e| e.to_string())?;
        let result = postfiat_node::audit_engine_native_supply(&ledger, &shielded)
            .map_err(|e| e.to_string())?;
        println!(
            "{}",
            serde_json::to_string(&result).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    #[cfg(feature = "engine-growth-fixture")]
    if command == "engine-benchmark-session" {
        return run_growth_session(flags);
    }
    #[cfg(feature = "keyed-ledger")]
    if matches!(
        command,
        "transport-validator-node"
            | "transport-validator-serve"
            | "transport-block-vote-listen"
            | "transport-batch-serve"
            | "transport-batch-listen"
            | "transport-listen"
            | "rpc-serve"
    ) {
        let dir = Path::new(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
        if dir.join("genesis.json").is_file() {
            postfiat_node::keyed_ledger::recover_before_service(dir)
                .map_err(|e| format!("storage recovery failed: {e}"))?;
        }
    }

    #[cfg(feature = "engine-growth-fixture")]
    if command == "engine-benchmark-replica" || command == "transport-peer-certified-batch-round" {
        let dir = Path::new(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
        if command == "engine-benchmark-replica" {
            let store = NodeStore::new(dir);
            let genesis = store.read_genesis().map_err(|e| e.to_string())?;
            if !matches!(
                genesis.chain_id.as_str(),
                "ledger-engine-growth-1"
                    | "ledger-engine-growth-1000000"
                    | "ledger-engine-growth-5000000"
            ) || genesis.ledger_engine_activation_height != Some(1)
                || store.read_chain_tip().map_err(|e| e.to_string())?.height != 0
            {
                return Err("requires a disposable height-zero growth fixture".into());
            }
            let mut state = store.read_node_state().map_err(|e| e.to_string())?;
            state.node_id = flag_value(flags, "--node-id")
                .ok_or("missing --node-id")?
                .to_owned();
            store.write_node_state(&state).map_err(|e| e.to_string())?;
            println!("true");
            return Ok(());
        }
        if flag_present(flags, "--measure-warm-engine") {
            let ledger = NodeStore::new(dir)
                .read_block_ledger()
                .map_err(|e| e.to_string())?;
            eprintln!(
                "Warmed {} authenticated accounts before starting the round timer",
                ledger.accounts.len()
            );
        }
    }
    match command {
        "transport-validator-node" => validator_loop::run_transport_validator_node_cli(flags),
        "init"
        | "init-consensus-v2"
        | "topology"
        | "topology-consensus-v2"
        | "transport-listen"
        | "transport-dial"
        | "transport-batch-listen"
        | "transport-batch-serve"
        | "transport-batch-send"
        | "transport-block-vote-listen"
        | "transport-validator-serve"
        | "transport-block-vote-request"
        | "transport-certified-batch-round"
        | "transport-peer-certified-batch-round"
        | "transport-peer-certified-mempool-round"
        | "pftl-submit-certified-asset-ops"
        | "submit-certified-asset-ops"
        | "pftl-certified-asset-ops-from-bundle" => run_cli_group_01(command, flags),
        "tx-latency-corpus-create"
        | "tx-latency-benchmark"
        | "real-transaction-latency-benchmark" => run_cli_group_02(command, flags),
        "transport-certified-batch-loop"
        | "transport-peer-certified-batch-loop"
        | "transport-peer-certified-private-egress-loop"
        | "transport-certified-send-outbox-resume"
        | "transport-certified-send-outbox-witness"
        | "transport-certified-send-outbox-verify"
        | "rpc-serve"
        | "rpc-probe"
        | "validator-keys"
        | "validator-signer-serve"
        | "validator-signer-lower-marks"
        | "validator-key-stage"
        | "validate-local-keys"
        | "run"
        | "status"
        | "history-status"
        | "history-prune-plan"
        | "history-can-prune"
        | "history-prune"
        | "history-prune-recover"
        | "history-checkpoint-rebuild-from-archive"
        | "history-archive-handoff-create"
        | "history-archive-handoff-verify"
        | "archive-export-window"
        | "archive-window-verify"
        | "archive-window-import"
        | "archive-window-backfill"
        | "block-proposer"
        | "private-action-resolve"
        | "metrics"
        | "owned-apply"
        | "owned-sign"
        | "checkpoint-pending"
        | "owned-safe-unlock"
        | "fastpay-wal-export-v1"
        | "wallet-keygen"
        | "wallet-restore"
        | "wallet-sign-transfer"
        | "wallet_sign_transfer"
        | "wallet-sign-asset-transaction"
        | "wallet_sign_asset_transaction"
        | "wallet-sign-escrow-transaction"
        | "wallet_sign_escrow_transaction"
        | "wallet-sign-offer-transaction"
        | "wallet_sign_offer_transaction"
        | "wallet-test-vector"
        | "orchard-test-vector"
        | "transfer"
        | "batch-transfer"
        | "mempool-submit-transfer"
        | "mempool-submit-signed-transfer"
        | "mempool-submit-signed-payment-v2"
        | "mempool-submit-signed-asset-transaction"
        | "mempool-submit-signed-escrow-transaction"
        | "mempool-submit-signed-nft-transaction"
        | "mempool-submit-signed-offer-transaction"
        | "mempool-batch"
        | "signed-asset-batch"
        | "mempool-status"
        | "propose-batch"
        | "apply-batch"
        | "ratify-validator-set"
        | "ratify-crypto-policy"
        | "ratify-bridge-witness-epoch"
        | "ratify-authority-mode"
        | "ratify-orchard-pool-pause"
        | "ratify-atomic-swap-pause"
        | "ratify-bridge-verification-activation-height"
        | "ratify-vault-bridge-route-authority-activation-height"
        | "ratify-atomic-swap-activation-height"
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
        | "ratify-vault-bridge-proof-lock-v1-activation-height"
        | "ratify-vault-bridge-deposit-liveness-v1-activation-height"
        | "ratify-arbitrum-bridge-retirement-v1-activation-height"
        | "ratify-pfusdc-arc-recovery-v1-activation-height"
        | "ratify-orchard-ingress-binding-v1-activation-height"
        | "ratify-asset-orchard-sound-circuits-v1-activation-height"
        | "ratify-governance-bft-quorum-v1-activation-height"
        | "ratify-fastpay-committee-rules-v1-activation-height"
        | "ratify-fastpay-recovery-v2-activation-height"
        | "ratify-fastpay-pruning-v1-activation-height"
        | "ratify-fastpay-redemption-v1-activation-height"
        | "ratify-fastpay-strict-votes-v1-activation-height"
        | "ratify-escrow-security-v2-activation-height"
        | "ratify-solana-epoch-history-bounds-v1-activation-height"
        | "ratify-navcoin-valuation-scale-v1-activation-height"
        | "ratify-orchard-aware-bridge-claim-activation-height"
        | "ratify-pfusdc-source-series-activation-height"
        | "ratify-solana-exit-open"
        | "ratify-solana-exit-retire"
        | "ratify-solana-exit-close"
        | "ratify-solana-exit-paid"
        | "ratify-solana-exit-min-withdrawal"
        | "ratify-solana-exit-refund"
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
        | "ratify-asset-orchard-egress-policy"
        | "ratify-external-lane-release-cap"
        | "ratify-external-lane-committee-epoch"
        | "external-lane-committee-binding"
        | "governance-authorization-sign"
        | "governance-amendment-assemble"
        | "ethereum-checkpoint-observe"
        | "ethereum-receipt-proof-build"
        | "ethereum-checkpoint-vote-sign"
        | "ethereum-checkpoint-certificate-assemble"
        | "external-lane-checkpoint-observe"
        | "external-lane-checkpoint-sign"
        | "external-lane-checkpoint-assemble"
        | "external-lane-lock-proof"
        | "external-lane-export"
        | "external-lane-export-status"
        | "fastswap-control-prepare"
        | "fastswap-control-vote-sign"
        | "fastlane-submission-fee-sign"
        | "fastswap-control-assemble"
        | "validator-registry-root"
        | "validator-registry-update"
        | "validator-registry-authorization-sign"
        | "validator-registry-update-assemble"
        | "validator-registry-update-verify"
        | "validator-registry-update-apply"
        | "validator-registry-lifecycle-replay-verify"
        | "governance-replay-verify" => run_cli_group_03(command, flags),
        #[cfg(debug_assertions)]
        "faucet" => run_cli_group_03(command, flags),
        "governance-amendment-replay-verify"
        | "governance-replay-build"
        | "operator-onboarding-keygen"
        | "validator-receipt-make"
        | "validator-receipt-check"
        | "operator-manifest-create"
        | "operator-manifest-verify"
        | "operator-attestation-create"
        | "operator-attestation-verify"
        | "operator-independence-verify"
        | "governance-genesis-bundle"
        | "governance-genesis-verify"
        | "governance-agent-gate1-5"
        | "governance-agent-model-request"
        | "governance-agent-gate3-5"
        | "governance-agent-gate3-6"
        | "governance-agent-gate7-5"
        | "governance-agent-gate7-6"
        | "governance-agent-gate8-5"
        | "governance-agent-gate9-5"
        | "governance-agent-gate10-1"
        | "governance-agent-gate10-5"
        | "governance-agent-gate14"
        | "governance-agent-gate15"
        | "governance-agent-evidence-lineage-audit"
        | "governance-agent-implementation-execution"
        | "apply-amendment"
        | "cobalt-authority-transition-create"
        | "cobalt-authority-transition-sign"
        | "cobalt-authority-transition-assemble"
        | "cobalt-authority-transition-batch"
        | "governance-batch"
        | "fastswap-governance-bootstrap"
        | "fastswap-governance-bootstrap-assemble"
        | "fastpay-recovery-governance-bootstrap"
        | "fastpay-recovery-governance-bootstrap-assemble"
        | "fastpay-committee-prepare"
        | "fastpay-committee-check"
        | "fastpay-admission-export"
        | "fastswap-store-migrate"
        | "fastswap-signer-export"
        | "consensus-signer-export"
        | "fastswap-committee-migrate"
        | "vault-bridge-route-profile-governance"
        | "vault-bridge-route-profile-governance-assemble"
        | "apply-governance-batch"
        | "account"
        | "account-tx"
        | "account_tx"
        | "account-tx-index-build"
        | "account-tx-index-status"
        | "transfer-fee-quote"
        | "transfer_fee_quote"
        | "asset-fee-quote"
        | "asset_fee_quote"
        | "escrow-fee-quote"
        | "escrow_fee_quote"
        | "nft-fee-quote"
        | "nft_fee_quote"
        | "offer-fee-quote"
        | "offer_fee_quote"
        | "offer-info"
        | "offer_info"
        | "account-offers"
        | "account_offers"
        | "book-offers"
        | "book_offers"
        | "atomic-settlement-template"
        | "atomic_settlement_template"
        | "asset-info"
        | "asset_info"
        | "fx-fix-list"
        | "fx_fix_list"
        | "external-lane-info"
        | "external_lane_info"
        | "external-lane-export-proof-input"
        | "fx-fix-info"
        | "fx_fix_info"
        | "fx-fix-reservation-info"
        | "fx_fix_reservation_info"
        | "asset-orchard-action-status"
        | "asset_orchard_action_status"
        | "fx-fix-quote"
        | "fx_fix_quote"
        | "account-lines"
        | "account_lines"
        | "account-assets"
        | "account_assets"
        | "owned-objects"
        | "owned_objects"
        | "issuer-assets"
        | "issuer_assets"
        | "escrow-info"
        | "escrow_info"
        | "account-escrows"
        | "account_escrows"
        | "nft-info"
        | "nft_info"
        | "account-nfts"
        | "account_nfts"
        | "issuer-nfts"
        | "issuer_nfts"
        | "receipts"
        | "blocks"
        | "block-attendance"
        | "pfusdc-egress-witness"
        | "pfusdc-refund-witness"
        | "pfusdc-checkpoint-witness"
        | "pftl-uniswap-receipt-witness"
        | "pftl-uniswap-export-proof-input"
        | "pftl-uniswap-mint-packet-digest"
        | "block-vote"
        | "block-vote-equivocation"
        | "block-vote-equivocation-verify"
        | "block-proposal-equivocation"
        | "block-proposal-equivocation-verify"
        | "block-certificate"
        | "block-certificate-from-archive"
        | "rpc-catch-up"
        | "rpc-replica-audit"
        | "rpc-catch-up-certified-delta"
        | "block-timeout-vote"
        | "block-timeout-certificate"
        | "block-timeout-verify"
        | "certify-batch"
        | "batch-archive"
        | "export-envelope-bundle"
        | "replay-envelope" => run_cli_group_04(command, flags),
        "pftl-swap-quote"
        | "market-ops-status"
        | "market-ops-operation-bundle"
        | "vault-bridge-status"
        | "pfusdc-ingress-preflight"
        | "vault-bridge-conservation-audit"
        | "navcoin-bridge-routes"
        | "navcoin-bridge-packet"
        | "navcoin-bridge-claims"
        | "navcoin-bridge-supply-status"
        | "navcoin-bridge-receipt-replay"
        | "navcoin-bridge-route-init"
        | "navcoin-bridge-launch-config-template"
        | "navcoin-bridge-launch-config-init"
        | "navcoin-bridge-record-fork-rehearsal"
        | "navcoin-bridge-packet-preflight"
        | "navcoin-bridge-primary-subscribe"
        | "navcoin-bridge-export-debit"
        | "navcoin-bridge-destination-consume"
        | "navcoin-bridge-refund-source"
        | "navcoin-bridge-return-burn-request"
        | "navcoin-bridge-record-return-burn"
        | "navcoin-bridge-import-return"
        | "vault-bridge-receipts"
        | "vault-bridge-asset-id"
        | "vault-bridge-bootstrap-bundle"
        | "vault-bridge-deposit-intent"
        | "vault-bridge-deposit-plan"
        | "vault-bridge-deposit-relay-bundle"
        | "vault-bridge-deposit-relay-rpc-bundle"
        | "vault-bridge-burn-to-redeem-bundle"
        | "vault-bridge-withdrawal-plan"
        | "vault-bridge-withdrawal-signature-bundle"
        | "vault-bridge-withdrawal-relay-bundle"
        | "vault-bridge-export-reserve-packet"
        | "vault-bridge-replay-reserve-packet"
        | "verify-payment-finality"
        | "verify-blocks"
        | "verify-state"
        | "verify-governance"
        | "verify-bridge"
        | "verify-mempool"
        | "verify-shielded"
        | "orchard-action"
        | "orchard-operator-policy"
        | "orchard-fee-resource-policy"
        | "orchard-frontier-cache-warm"
        | "orchard-pool-report"
        | "orchard-output-create"
        | "orchard-deposit-create"
        | "asset-orchard-ingress-create"
        | "asset-orchard-egress-create"
        | "asset-orchard-private-egress-create"
        | "asset-orchard-private-primary-issue-create"
        | "asset-orchard-private-primary-redeem-create"
        | "asset-orchard-note-status"
        | "asset-orchard-scan"
        | "asset-orchard-swap-create"
        | "asset-orchard-swap-live-round"
        | "orchard-spend-create"
        | "orchard-withdraw-create"
        | "orchard-keygen"
        | "orchard-view-key-export"
        | "orchard-scan"
        | "orchard-disclose"
        | "orchard-disclosure-verify"
        | "shield-mint"
        | "shield-spend"
        | "shield-batch-mint"
        | "shield-batch-spend"
        | "shield-batch-migrate"
        | "shield-batch-orchard"
        | "shield-batch-orchard-deposit"
        | "shield-batch-asset-orchard-ingress"
        | "shield-batch-asset-orchard-egress"
        | "shield-batch-asset-orchard-private-egress"
        | "shield-batch-asset-orchard-private-primary-issue"
        | "shield-batch-asset-orchard-private-primary-redeem"
        | "shield-batch-orchard-withdraw"
        | "shield-batch-swap"
        | "shield-batch-atomic"
        | "shield-batch-simulate"
        | "shield-batch-conformance"
        | "apply-shield-batch"
        | "shield-scan"
        | "shield-disclose"
        | "shield-turnstile"
        | "shield-root"
        | "bridge-domain"
        | "bridge-transfer"
        | "bridge-pause"
        | "bridge-resume"
        | "bridge-status"
        | "bridge-batch-domain"
        | "bridge-batch-transfer"
        | "bridge-batch-pause"
        | "bridge-batch-resume"
        | "apply-bridge-batch"
        | "engine-checkpoint-export"
        | "engine-checkpoint-import"
        | "snapshot-export"
        | "snapshot-export-finalized-checkpoint"
        | "snapshot-import"
        | "snapshot-import-finalized-checkpoint"
        | "snapshot-publisher-key-export"
        | "snapshot-export-signed"
        | "snapshot-export-signed-finalized-checkpoint"
        | "snapshot-import-signed"
        | "snapshot-import-signed-finalized-checkpoint"
        | "verify-finalized-checkpoint"
        | "storage-activation-template"
        | "storage-activation-ratify"
        | "storage-activation-batch"
        | "storage-cancellation-template"
        | "storage-cancellation-ratify"
        | "storage-cancellation-batch"
        | "storage-backend-configure"
        | "ordered-history-index-rebuild"
        | "storage-rebuild-transactional"
        | "storage-integrity-migrate-legacy"
        | "deployment-publisher-key-export"
        | "deployment-manifest-create"
        | "deployment-manifest-verify"
        | "rpc"
        | "help"
        | "--help"
        | "-h" => run_cli_group_05(command, flags),
        "deployment-publisher-key-create"
        | "deployment-validator-units-stage"
        | "top"
        | "rpc-http-edge"
        | "tasknode-bind"
        | "release-manifest-verify"
        | "release-key-create"
        | "release-build-info"
        | "release-manifest-create"
        | "release-manifest-sign"
        | "release-keyset-rotation-sign"
        | "observer-key-create"
        | "observer-uptime-sign"
        | "observer-uptime-bundle"
        | "observer-uptime-verify" => run_cli_group_05(command, flags),
        other => Err(format!("unknown command `{other}`")),
    }
}

include!("cli_dispatch_parts/group_01.rs");
include!("cli_dispatch_parts/group_02.rs");
include!("cli_dispatch_parts/group_03.rs");
include!("cli_dispatch_parts/group_04.rs");
include!("cli_dispatch_parts/group_05.rs");

/// Flags of `upgrade` that take a value (see `docs/specs/validator-rpc-profiles-v1.md` 3.1).
const UPGRADE_VALUE_FLAGS: &[&str] = &[
    "--manifest-file",
    "--channel-url",
    "--binary-file",
    "--keyset-file",
    "--data-dir",
    "--installed-manifest-file",
    "--catch-up-source",
    "--exclude-path",
    "--rotate-keyset",
    "--signer-guard-dir",
    "--binary-path",
    "--backup-dir",
    "--service-units",
    "--rpc-host",
    "--rpc-port",
    "--health-timeout-ms",
    "--arch",
];

/// Flags of `upgrade` that take no value.
const UPGRADE_SWITCH_FLAGS: &[&str] = &["--check", "--yes", "--json"];

const UPGRADE_USAGE: &str = "usage:
  postfiat-node upgrade [OPTIONS]

Applies a 2-of-3 signed release, or with --check only reports on it.
Without --check it stops the node's services, swaps the binary and restarts them.

options:
  --check                         read-only preflight; changes no files or services
  --manifest-file PATH            local release manifest (instead of --channel-url)
  --channel-url URL               release channel (default: the fixed release channel)
  --binary-file PATH              local candidate binary instead of downloading it
  --keyset-file PATH              pinned release keyset (default /etc/postfiat/release-keyset.json)
  --data-dir PATH                 node data directory (default /var/lib/postfiat/validator-0)
  --installed-manifest-file PATH  installed release manifest (default /etc/postfiat/release-manifest.json; `none` leaves it alone)
  --catch-up-source HOST:PORT     RPC of another node to catch up from after a rollback
  --exclude-path NAME             data-dir entry left out of backup and rollback (repeatable)
  --rotate-keyset FILE            apply a release keyset rotation and exit
  --signer-guard-dir PATH         double-sign guard directory, never copied (default /var/lib/postfiat/signer-guard)
  --binary-path PATH              installed binary to swap (default /usr/local/bin/postfiat-node)
  --backup-dir PATH               backups, journal and lock (default /var/lib/postfiat/backups)
  --service-units UNITS           comma-separated systemd units to stop and start (`none` for no units)
  --rpc-host HOST                 RPC host for the health probe (default 127.0.0.1)
  --rpc-port PORT                 RPC port for the health probe (default 27650)
  --health-timeout-ms MS          health wait before an automatic rollback (default 60000)
  --arch ARCH                     linux-x86_64 or linux-aarch64 (default: this host's)
  --yes                           confirm without a terminal (required when stdin is not a TTY, unless --check)
  --json                          print the postfiat-node-upgrade-report-v1 JSON report
  -h, --help                      print this help and exit

spec: docs/specs/validator-rpc-profiles-v1.md section 3
";

const TOP_USAGE: &str = "usage:
  postfiat-node top [OPTIONS]

Read-only terminal dashboard of a node over its RPC.

options:
  --rpc-host HOST                 RPC host (default 127.0.0.1; loopback unless --allow-remote-rpc)
  --rpc-port PORT                 RPC port (default 27650)
  --allow-remote-rpc              allow a non-loopback --rpc-host
  --data-dir PATH                 data directory for disk figures (never opened as a store)
  --uptime-feed-url URL           signed postfiat-validator-uptime-v1 feed
  --uptime-feed-file PATH         the same feed from a local file
  --observer-keyset-file PATH     observer keyset for the feed (default /etc/postfiat/observer-keyset.json)
  --release-manifest-url URL      signed release manifest for upgrade alerts
  --release-manifest-file PATH    the same manifest from a local file
  --release-keyset-file PATH      release keyset (default /etc/postfiat/release-keyset.json)
  --refresh-ms MS                 poll interval, 500..=60000 (default 2000)
  --timeout-ms MS                 RPC timeout (default 5000)
  --now-unix SECONDS              fixed clock for the snapshot
  --once                          render one snapshot and exit
  --json                          print postfiat-node-top-snapshot-v1 JSON
  --no-color                      no ANSI colors
  -h, --help                      print this help and exit

spec: docs/specs/validator-rpc-profiles-v1.md section 4
";

/// Flags of `top` that take a value.
const TOP_VALUE_FLAGS: &[&str] = &[
    "--rpc-host",
    "--rpc-port",
    "--data-dir",
    "--uptime-feed-url",
    "--uptime-feed-file",
    "--observer-keyset-file",
    "--release-manifest-url",
    "--release-manifest-file",
    "--release-keyset-file",
    "--refresh-ms",
    "--timeout-ms",
    "--now-unix",
];

fn is_help_flag(arg: &str) -> bool {
    matches!(arg, "--help" | "-h" | "help")
}

/// A help flag in argument position. The argument after a value flag is its
/// value, so `--data-dir help` names a path and is not a help request.
fn help_requested(flags: &[String], value_flags: &[&str]) -> bool {
    let mut index = 0;
    while index < flags.len() {
        let arg = flags[index].as_str();
        if is_help_flag(arg) {
            return true;
        }
        index += if value_flags.contains(&arg) { 2 } else { 1 };
    }
    false
}

/// The first argument `upgrade` does not know, or a value flag with no value.
fn upgrade_argument_error(flags: &[String]) -> Option<String> {
    let mut index = 0;
    while index < flags.len() {
        let arg = flags[index].as_str();
        if UPGRADE_VALUE_FLAGS.contains(&arg) {
            if index + 1 >= flags.len() {
                return Some(format!("{arg} needs a value"));
            }
            index += 2;
        } else if UPGRADE_SWITCH_FLAGS.contains(&arg) {
            index += 1;
        } else {
            return Some(format!(
                "unknown argument `{arg}` for `upgrade`; run `postfiat-node upgrade --help`"
            ));
        }
    }
    None
}

fn run_upgrade_command(flags: &[String]) -> i32 {
    // Help first: before any lock, keyset, network or file is touched.
    if help_requested(flags, UPGRADE_VALUE_FLAGS) {
        print!("{UPGRADE_USAGE}");
        return 0;
    }
    use postfiat_node::release_upgrade::{
        execute_upgrade, format_upgrade_human_report, LiveUpgradeSystemHooks, UpgradeOptions,
        DEFAULT_INSTALLED_MANIFEST_FILE, DEFAULT_RELEASE_KEYSET_FILE, DEFAULT_SIGNER_GUARD_DIR,
        DEFAULT_UPGRADE_BACKUP_DIR, DEFAULT_UPGRADE_BINARY_PATH, DEFAULT_UPGRADE_DATA_DIR,
        DEFAULT_UPGRADE_SERVICE_UNITS, UPGRADE_EXIT_INVALID_ARGS,
    };
    let json = flag_present(flags, "--json");
    let parse_err = |msg: String| -> i32 {
        if json {
            let err_json = serde_json::json!({
                "schema": postfiat_node::release_upgrade::UPGRADE_REPORT_SCHEMA,
                "status": "refused",
                "exit_code": UPGRADE_EXIT_INVALID_ARGS,
                "error_code": "invalid_args",
                "message": msg,
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&err_json).unwrap_or_default()
            );
        } else {
            eprintln!("error: {msg}");
        }
        UPGRADE_EXIT_INVALID_ARGS
    };

    let rpc_port = match flag_value(flags, "--rpc-port") {
        Some(raw) => match raw.parse::<u16>() {
            Ok(p) => p,
            Err(_) => return parse_err("--rpc-port must be a u16".to_string()),
        },
        None => 27650,
    };
    let health_timeout_ms = match flag_value(flags, "--health-timeout-ms") {
        Some(raw) => match raw.parse::<u64>() {
            Ok(v) if v > 0 => v,
            _ => return parse_err("--health-timeout-ms must be a positive u64".to_string()),
        },
        None => 60_000,
    };
    // The clock, the chain check and the release order cannot be overridden
    // from the command line.
    for removed in ["--now-unix", "--skip-rpc-preflight"] {
        if flag_present(flags, removed) {
            return parse_err(format!("{removed} is not an option of `upgrade`"));
        }
    }
    if let Some(message) = upgrade_argument_error(flags) {
        return parse_err(message);
    }
    let exclude_paths: Vec<String> = flags
        .windows(2)
        .filter(|pair| pair[0] == "--exclude-path")
        .map(|pair| pair[1].clone())
        .collect();
    if let Some(rotation_file) = flag_value(flags, "--rotate-keyset") {
        let keyset_file = PathBuf::from(
            flag_value(flags, "--keyset-file").unwrap_or(DEFAULT_RELEASE_KEYSET_FILE),
        );
        return match postfiat_node::release_upgrade::apply_release_keyset_rotation(
            Path::new(rotation_file),
            &keyset_file,
        ) {
            Ok(keyset_id) => {
                println!(
                    "release keyset rotated to `{keyset_id}` in {}",
                    keyset_file.display()
                );
                0
            }
            Err(error) => {
                eprintln!("error: release keyset rotation refused: {error}");
                postfiat_node::release_upgrade::UPGRADE_EXIT_SECURITY_REFUSAL
            }
        };
    }
    let service_units = match flag_value(flags, "--service-units") {
        Some("none" | "") => Vec::new(),
        Some(raw) => raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        None => DEFAULT_UPGRADE_SERVICE_UNITS
            .split(',')
            .map(str::to_string)
            .collect(),
    };

    // `--catch-up-source HOST:PORT`: where a rolled-back node fetches the
    // blocks that were made while the upgrade was tried.
    let catch_up_source = match flag_value(flags, "--catch-up-source") {
        None | Some("" | "none") => None,
        Some(value) => match value
            .rsplit_once(':')
            .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)))
        {
            Some((host, port)) if !host.is_empty() && port != 0 => Some((host.to_string(), port)),
            _ => {
                eprintln!("error: --catch-up-source must be HOST:PORT");
                return 2;
            }
        },
    };

    let options = UpgradeOptions {
        check_only: flag_present(flags, "--check"),
        manifest_file: flag_value(flags, "--manifest-file").map(PathBuf::from),
        channel_url: flag_value(flags, "--channel-url").map(str::to_string),
        binary_file: flag_value(flags, "--binary-file").map(PathBuf::from),
        keyset_file: PathBuf::from(
            flag_value(flags, "--keyset-file").unwrap_or(DEFAULT_RELEASE_KEYSET_FILE),
        ),
        data_dir: PathBuf::from(
            flag_value(flags, "--data-dir").unwrap_or(DEFAULT_UPGRADE_DATA_DIR),
        ),
        signer_guard_dir: PathBuf::from(
            flag_value(flags, "--signer-guard-dir").unwrap_or(DEFAULT_SIGNER_GUARD_DIR),
        ),
        binary_path: PathBuf::from(
            flag_value(flags, "--binary-path").unwrap_or(DEFAULT_UPGRADE_BINARY_PATH),
        ),
        backup_dir: PathBuf::from(
            flag_value(flags, "--backup-dir").unwrap_or(DEFAULT_UPGRADE_BACKUP_DIR),
        ),
        service_units,
        installed_manifest_file: match flag_value(flags, "--installed-manifest-file") {
            Some("none" | "") => None,
            Some(path) => Some(PathBuf::from(path)),
            None => Some(PathBuf::from(DEFAULT_INSTALLED_MANIFEST_FILE)),
        },
        catch_up_source,
        rpc_host: flag_value(flags, "--rpc-host")
            .unwrap_or("127.0.0.1")
            .to_string(),
        rpc_port,
        health_timeout_ms,
        now_unix: None,
        architecture: flag_value(flags, "--arch").map(str::to_string),
        yes: flag_present(flags, "--yes"),
        json,
        exclude_paths,
    };

    let hooks = LiveUpgradeSystemHooks;
    let report = execute_upgrade(&options, &hooks);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!("{}", format_upgrade_human_report(&report));
    }
    report.exit_code
}

fn wait_for_asset_orchard_swap_start_signal(path: &Path, timeout_ms: u64) -> Result<(), String> {
    let start = Instant::now();
    let timeout = (timeout_ms > 0).then(|| Duration::from_millis(timeout_ms));
    loop {
        if path.is_file() {
            return Ok(());
        }
        if let Some(timeout) = timeout {
            if start.elapsed() >= timeout {
                return Err(format!(
                    "asset-orchard-swap-live-round timed out waiting for start signal `{}`",
                    path.display()
                ));
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
}
