use std::{
    collections::{BTreeMap, BTreeSet},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha3::{Digest, Keccak256, Sha3_256, Sha3_384};

pub const PROTOCOL_VERSION: u32 = 1;
pub const GENESIS_NATIVE_SUPPLY_ATOMS: u64 = 1_000_000_000;
/// Target mainnet genesis native supply: 100 billion PFT at 10^6 atoms per PFT.
pub const MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS: u64 = 100_000_000_000_000_000;
pub const ADDRESS_NAMESPACE: &str = "postfiat.address.v1";
pub const ATOMIC_SWAP_TRANSACTION_SIGNING_DOMAIN: &str = "postfiat.atomic_swap_transaction.v1";
pub const ATOMIC_SWAP_TRANSACTION_TX_ID_DOMAIN: &str = "postfiat.atomic_swap_transaction.tx_id.v1";
pub const ATOMIC_SWAP_TRANSACTION_KIND: &str = "atomic_swap";
pub const TRANSFER_TRANSACTION_KIND: &str = "transparent_transfer";
pub const PAYMENT_V2_TRANSACTION_KIND: &str = "payment_v2";
pub const ASSET_CREATE_TRANSACTION_KIND: &str = "asset_create";
pub const TRUST_SET_TRANSACTION_KIND: &str = "trust_set";
pub const ISSUED_PAYMENT_TRANSACTION_KIND: &str = "issued_payment";
/// Issued-asset payment carrying `payment_v2`-style memos. Active from the
/// `require_memo_activation_height` governance gate.
pub const ISSUED_PAYMENT_V2_TRANSACTION_KIND: &str = "issued_payment_v2";
/// Owner-signed account settings change (set/clear account flags). Active
/// from the `require_memo_activation_height` governance gate.
pub const ACCOUNT_SET_TRANSACTION_KIND: &str = "account_set";
pub const ASSET_BURN_TRANSACTION_KIND: &str = "asset_burn";
pub const OWNED_TRANSFER_TRANSACTION_KIND: &str = "owned_transfer";
pub const ASSET_CLAWBACK_TRANSACTION_KIND: &str = "asset_clawback";
pub const NAV_ASSET_REGISTER_TRANSACTION_KIND: &str = "nav_asset_register";
pub const NAV_RESERVE_SUBMIT_TRANSACTION_KIND: &str = "nav_reserve_submit";
pub const NAV_RESERVE_CHALLENGE_TRANSACTION_KIND: &str = "nav_reserve_challenge";
pub const NAV_EPOCH_FINALIZE_TRANSACTION_KIND: &str = "nav_epoch_finalize";
pub const MARKET_OPS_POLICY_REGISTER_TRANSACTION_KIND: &str = "market_ops_policy_register";
pub const MARKET_OPS_FINALIZE_TRANSACTION_KIND: &str = "market_ops_finalize";
pub const FX_FIX_REGISTER_TRANSACTION_KIND_V1: &str = "fx_fix_register_v1";
pub const FX_FIX_PAUSE_TRANSACTION_KIND_V1: &str = "fx_fix_pause_v1";
pub const FX_FIX_RESERVATION_CREATE_TRANSACTION_KIND_V1: &str = "fx_fix_reservation_create_v1";
pub const FX_FIX_RESERVATION_RELEASE_TRANSACTION_KIND_V1: &str = "fx_fix_reservation_release_v1";
pub const NAV_MINT_AT_NAV_TRANSACTION_KIND: &str = "nav_mint_at_nav";
pub const NAV_REDEEM_AT_NAV_TRANSACTION_KIND: &str = "nav_redeem_at_nav";
pub const NAV_HALT_TRANSACTION_KIND: &str = "nav_halt";
pub const NAV_PROFILE_REGISTER_TRANSACTION_KIND: &str = "nav_profile_register";
pub const NAV_REDEEM_SETTLE_TRANSACTION_KIND: &str = "nav_redeem_settle";
pub const NAV_RESERVE_ATTEST_TRANSACTION_KIND: &str = "nav_reserve_attest";
pub const NAV_ATTESTOR_REGISTER_TRANSACTION_KIND: &str = "nav_attestor_register";
pub const VAULT_BRIDGE_RECEIPT_SUBMIT_TRANSACTION_KIND: &str = "vault_bridge_receipt_submit";
pub const VAULT_BRIDGE_DEPOSIT_PROPOSE_TRANSACTION_KIND: &str = "vault_bridge_deposit_propose";
pub const VAULT_BRIDGE_DEPOSIT_CHALLENGE_TRANSACTION_KIND: &str = "vault_bridge_deposit_challenge";
pub const VAULT_BRIDGE_DEPOSIT_ATTEST_TRANSACTION_KIND: &str = "vault_bridge_deposit_attest";
pub const VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND: &str = "vault_bridge_deposit_finalize";
pub const VAULT_BRIDGE_DEPOSIT_CLAIM_TRANSACTION_KIND: &str = "vault_bridge_deposit_claim";
pub const VAULT_BRIDGE_FAST_INGRESS_LIFECYCLE_TRANSACTION_KIND: &str =
    "vault_bridge_fast_ingress_lifecycle";
pub const VAULT_BRIDGE_RECEIPT_COUNT_TRANSACTION_KIND: &str = "vault_bridge_receipt_count";
pub const VAULT_BRIDGE_MINT_FROM_RECEIPTS_TRANSACTION_KIND: &str =
    "vault_bridge_mint_from_receipts";
pub const VAULT_BRIDGE_BURN_TO_REDEEM_TRANSACTION_KIND: &str = "vault_bridge_burn_to_redeem";
pub const VAULT_BRIDGE_REDEEM_SETTLE_TRANSACTION_KIND: &str = "vault_bridge_redeem_settle";
pub const VAULT_BRIDGE_BUCKET_IMPAIR_TRANSACTION_KIND: &str = "vault_bridge_bucket_impair";
pub const VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND: &str =
    "vault_bridge_nav_subscription_allocate";
pub const PFTL_UNISWAP_ROUTE_INIT_TRANSACTION_KIND: &str = "pftl_uniswap_route_init";
pub const PFTL_UNISWAP_PRIMARY_SUBSCRIBE_TRANSACTION_KIND: &str = "pftl_uniswap_primary_subscribe";
pub const PFTL_UNISWAP_ROUTE_INIT_V2_TRANSACTION_KIND: &str = "pftl_uniswap_route_init_v2";
pub const PFTL_UNISWAP_ORDER_RESERVE_TRANSACTION_KIND: &str = "pftl_uniswap_order_reserve";
pub const PFTL_UNISWAP_ORDER_RELEASE_TRANSACTION_KIND: &str = "pftl_uniswap_order_release";
pub const PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND: &str =
    "pftl_uniswap_primary_subscribe_v2";
pub const PFTL_UNISWAP_REDEMPTION_FUND_TRANSACTION_KIND: &str = "pftl_uniswap_redemption_fund";
pub const PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND: &str = "pftl_uniswap_primary_redeem";
pub const PFTL_UNISWAP_ROUTE_EPOCH_ADVANCE_TRANSACTION_KIND: &str =
    "pftl_uniswap_route_epoch_advance";
pub const PFTL_UNISWAP_ROUTE_PAUSE_TRANSACTION_KIND: &str = "pftl_uniswap_route_pause";
pub const EXTERNAL_LANE_RELEASE_TRANSACTION_KIND_V1: &str = "external_lane_release_v1";
pub const EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1: &str = "external_lane_export_v1";
pub const PFTL_UNISWAP_ROUTE_BRIDGE_POLICY_UPDATE_TRANSACTION_KIND: &str =
    "pftl_uniswap_route_bridge_policy_update";
pub const PFTL_UNISWAP_EXPORT_DEBIT_TRANSACTION_KIND: &str = "pftl_uniswap_export_debit";
pub const PFTL_UNISWAP_DESTINATION_CONSUME_TRANSACTION_KIND: &str =
    "pftl_uniswap_destination_consume";
pub const PFTL_UNISWAP_REFUND_SOURCE_TRANSACTION_KIND: &str = "pftl_uniswap_refund_source";
pub const PFTL_UNISWAP_RETURN_IMPORT_TRANSACTION_KIND: &str = "pftl_uniswap_return_import";
pub const ESCROW_CREATE_TRANSACTION_KIND: &str = "escrow_create";
pub const ESCROW_FINISH_TRANSACTION_KIND: &str = "escrow_finish";
pub const ESCROW_CANCEL_TRANSACTION_KIND: &str = "escrow_cancel";
pub const NFT_MINT_TRANSACTION_KIND: &str = "nft_mint";
pub const NFT_TRANSFER_TRANSACTION_KIND: &str = "nft_transfer";
pub const NFT_BURN_TRANSACTION_KIND: &str = "nft_burn";
pub const OFFER_CREATE_TRANSACTION_KIND: &str = "offer_create";
pub const OFFER_CANCEL_TRANSACTION_KIND: &str = "offer_cancel";
pub const OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND: &str = "offer_prune_ineligible";
pub const BRIDGE_HOLD_CLAIM_TRANSACTION_KIND: &str = "bridge_hold_claim";
pub const BRIDGE_HOLD_RETURN_TRANSACTION_KIND: &str = "bridge_hold_return";
pub const ESCROW_ID_DOMAIN: &str = "postfiat.escrow_id.v1";
pub const ESCROW_CONDITION_HASH_DOMAIN: &str = "postfiat.escrow_condition_hash.v1";
pub const ATOMIC_SETTLEMENT_TEMPLATE_ID_DOMAIN: &str = "postfiat.atomic_settlement_template_id.v1";
pub const OFFER_ID_DOMAIN: &str = "postfiat.offer_id.v1";
pub const NAV_RESERVE_PACKET_ID_DOMAIN: &str = "postfiat.nav_reserve_packet_id.v1";
pub const MARKET_OPS_ASSET_ID_DOMAIN: &str = "postfiat.market_ops_asset_id.v1";
pub const MARKET_OPS_RESERVE_PACKET_HASH_DOMAIN: &str =
    "postfiat.market_ops_reserve_packet_hash.v1";
pub const MARKET_OPS_SUPPLY_PACKET_HASH_DOMAIN: &str = "postfiat.market_ops_supply_packet_hash.v1";
pub const MARKET_OPS_EVIDENCE_ROOT_DOMAIN: &str = "postfiat.market_ops_evidence_root.v1";
pub const MARKET_OPS_EVM_EVIDENCE_ROOT_DOMAIN: &str = "postfiat.market_ops_evm_evidence_root.v1";
pub const NAV_REDEMPTION_ID_DOMAIN: &str = "postfiat.nav_redemption_id.v1";
pub const NAV_PROFILE_ID_DOMAIN: &str = "postfiat.nav_proof_profile_id.v1";
pub const NAV_PROFILE_ID_DOMAIN_V2: &str = "postfiat.nav_proof_profile_id.v2";
pub const VAULT_BRIDGE_RECEIPT_ID_DOMAIN: &str = "postfiat.vault_bridge_receipt_id.v1";
pub const VAULT_BRIDGE_BUCKET_ID_DOMAIN: &str = "postfiat.vault_bridge_bucket_id.v1";
pub const VAULT_BRIDGE_ALLOCATION_ID_DOMAIN: &str = "postfiat.vault_bridge_allocation_id.v1";
pub const VAULT_BRIDGE_REDEMPTION_ID_DOMAIN: &str = "postfiat.vault_bridge_redemption_id.v1";
pub const VAULT_BRIDGE_SOURCE_ROOT_DOMAIN: &str = "postfiat.vault_bridge_source_root.v1";
pub const VAULT_BRIDGE_DEPOSIT_EVIDENCE_ROOT_DOMAIN: &str =
    "postfiat.vault_bridge.bridge_deposit_evidence_root.v1";
pub const VAULT_BRIDGE_DEPOSIT_PUBLIC_VALUES_DOMAIN: &str =
    "postfiat.vault_bridge.bridge_deposit_public_values.v1";
pub const VAULT_BRIDGE_DEPOSIT_OBSERVATION_ROOT_DOMAIN: &str =
    "postfiat.vault_bridge.bridge_deposit_observation_root.v1";
pub const VAULT_BRIDGE_WITHDRAWAL_PACKET_HASH_DOMAIN: &str =
    "postfiat.vault_bridge.withdrawal_packet_hash.v1";
pub const VAULT_BRIDGE_WITHDRAWAL_OBSERVATION_ROOT_DOMAIN: &str =
    "postfiat.vault_bridge.withdrawal_execution_observation_root.v1";
pub const ESCROW_ID_HEX_LEN: usize = 96;
pub const ESCROW_CONDITION_HASH_HEX_LEN: usize = 96;
pub const ATOMIC_SETTLEMENT_TEMPLATE_ID_HEX_LEN: usize = 96;
pub const OFFER_ID_HEX_LEN: usize = 96;
pub const NAV_RESERVE_PACKET_ID_HEX_LEN: usize = 96;
pub const NAV_REDEMPTION_ID_HEX_LEN: usize = 96;
pub const NAV_PROFILE_ID_HEX_LEN: usize = 96;
/// Fixed-point scale for NAV and other USD-e8 valuation fields.
pub const NAV_USD_E8_UNIT: u64 = 100_000_000;
pub const VAULT_BRIDGE_RECEIPT_ID_HEX_LEN: usize = 96;
pub const VAULT_BRIDGE_BUCKET_ID_HEX_LEN: usize = 96;
pub const VAULT_BRIDGE_ALLOCATION_ID_HEX_LEN: usize = 96;
pub const VAULT_BRIDGE_REDEMPTION_ID_HEX_LEN: usize = 96;
pub const VAULT_BRIDGE_UNIT: u64 = 1_000_000;
pub const VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX: &str = "vault_bridge:";
pub const VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT: &str = "bridge_deposit";
pub const VAULT_BRIDGE_DEPOSIT_SOURCE_DOMAIN_PREFIX: &str = "erc20_bridge_vault";
pub const VAULT_BRIDGE_DEPOSIT_SOURCE_TX_PREFIX: &str = "erc20_bridge_deposit";
pub const VAULT_BRIDGE_EVM_DESTINATION_REF_PREFIX: &str = "evm-erc20";
pub const VAULT_BRIDGE_HEX_HASH_LEN: usize = 96;
pub const VAULT_BRIDGE_EVM_ADDRESS_TEXT_LEN: usize = 42;
pub const VAULT_BRIDGE_EVM_BYTES32_HEX_LEN: usize = 64;
pub const VAULT_BRIDGE_RECEIPT_STATUS_PENDING: &str = "pending";
pub const VAULT_BRIDGE_RECEIPT_STATUS_FINALIZED: &str = "finalized";
pub const VAULT_BRIDGE_RECEIPT_STATUS_COUNTED: &str = "counted";
pub const VAULT_BRIDGE_RECEIPT_STATUS_PAUSED: &str = "paused";
pub const VAULT_BRIDGE_RECEIPT_STATUS_IMPAIRED: &str = "impaired";
pub const VAULT_BRIDGE_RECEIPT_STATUS_REJECTED: &str = "rejected";
pub const ARC_HEADER_SYNC_V1: &str = "arc_header_sync_v1";
pub const ARC_DEPOSIT_CANCEL_V1: &str = "arc_deposit_cancel_v1";
pub const VAULT_BRIDGE_DEPOSIT_STATUS_CANCELLED: &str = "cancelled";
pub const VAULT_BRIDGE_DEPOSIT_STATUS_PENDING: &str = "pending";
pub const VAULT_BRIDGE_DEPOSIT_STATUS_CHALLENGED: &str = "challenged";
pub const VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED: &str = "finalized";
pub const VAULT_BRIDGE_RECEIPT_STATUS_RETIRED: &str = "retired";
pub const VAULT_BRIDGE_BUCKET_STATUS_ACTIVE: &str = "active";
pub const VAULT_BRIDGE_BUCKET_STATUS_PAUSED: &str = "paused";
pub const VAULT_BRIDGE_BUCKET_STATUS_IMPAIRED: &str = "impaired";
pub const VAULT_BRIDGE_BUCKET_STATUS_RETIRED: &str = "retired";
pub const VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY: &str = "vault_bridge_supply";
pub const VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION: &str = "nav_subscription";
pub const VAULT_BRIDGE_ALLOCATION_PURPOSE_REDEMPTION: &str = "redemption";
pub const VAULT_BRIDGE_ALLOCATION_PURPOSE_OTHER: &str = "other";
pub const VAULT_BRIDGE_REDEMPTION_STATE_PENDING: &str = "pending";
pub const VAULT_BRIDGE_REDEMPTION_STATE_SETTLED: &str = "settled";
/// A Solana exit burn whose marker reads cancelled on Solana, credited back on Post Fiat.
pub const VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED: &str = "refunded";
pub const NATIVE_PFT_ASSET: &str = "PFT";
pub const ESCROW_STATE_OPEN: &str = "open";
pub const ESCROW_STATE_FINISHED: &str = "finished";
pub const ESCROW_STATE_CANCELED: &str = "canceled";
pub const OFFER_STATE_OPEN: &str = "open";
pub const OFFER_STATE_FILLED: &str = "filled";
pub const OFFER_STATE_CANCELED: &str = "canceled";
pub const OFFER_STATE_UNFUNDED: &str = "unfunded";
pub const NAV_RESERVE_STATE_SUBMITTED: &str = "submitted";
pub const NAV_RESERVE_STATE_FINALIZED: &str = "finalized";
pub const NAV_RESERVE_STATE_CHALLENGED: &str = "challenged";
pub const NAV_REDEMPTION_STATE_PENDING: &str = "pending";
pub const NAV_REDEMPTION_STATE_SETTLED: &str = "settled";
pub const NAV_PROFILE_VERIFIER_LEDGER_TRANSPARENT: &str = "ledger-transparent";
pub const NAV_PROFILE_VERIFIER_PLACEHOLDER: &str = "placeholder";
pub const NAV_PROFILE_VERIFIER_MULTI_FETCH: &str = "multi-fetch-quorum";
/// NAV proof profile verifier kind for SP1 Groth16 aggregate reserve proofs.
pub const NAV_PROFILE_VERIFIER_SP1_GROTH16: &str = "sp1-groth16";
/// Provider-neutral, fixed-width reserve proof public values. This is a new
/// verifier kind so the deployed `sp1-groth16` ABI remains immutable.
pub const NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1: &str = "sp1-nav-reserve-v1";
/// Dedicated verifier kind for a proof that follows Ethereum finality through
/// an Arbitrum assertion and proves one exact successful vault-deposit log.
/// This is deliberately distinct from the NAV aggregate-reserve program.
pub const NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1: &str = "sp1-arbitrum-finality-v1";
/// Proof-verified ingress rooted in an Ethereum-finalized, still-pending
/// bonded Arbitrum assertion. This deliberately does not claim settled
/// Arbitrum finality and coexists with the confirmed-assertion verifier.
pub const NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1: &str = "sp1-arbitrum-bonded-v1";
/// Proof kind for an Ethereum-finalized execution-state deposit proof. The
/// profile verifier remains `sp1-groth16`; this route-specific discriminator
/// prevents Arbitrum/Ethereum vkey and public-value reuse.
pub const SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1: &str = "sp1-ethereum-finality-v1";
pub const ETHEREUM_MAINNET_CHAIN_ID: u64 = 1;
pub const ETHEREUM_SEPOLIA_CHAIN_ID: u64 = 11_155_111;
pub const ARBITRUM_ONE_CHAIN_ID: u64 = 42_161;
pub const ETHEREUM_MAINNET_USDC_ADDRESS: &str = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
pub const ETHEREUM_SEPOLIA_USDC_ADDRESS: &str = "0x1c7d4b196cb0c7b01d743fbc6116a902379c7238";
pub const ARBITRUM_ONE_USDC_ADDRESS: &str = "0xaf88d065e77c8cc2239327c5edb3a432268e5831";
pub const ETHEREUM_MAINNET_WETH9_ADDRESS: &str = "0xc02aaa39b223fe8d0a0e5c4f27ead9083c756cc2";
pub const ETHEREUM_MAINNET_WETH9_RUNTIME_CODE_HASH: &str =
    "0xd0a06b12ac47863b5c7be4185c2deaad1c61557033f56c7d4ea74429cbb25e23";
pub const PFETH_ASSET_CODE: &str = "PFETH";
pub const PFETH_ASSET_VERSION: u32 = 1;
pub const PFETH_ASSET_PRECISION: u8 = 9;
pub const WETH_WEI_PER_PFETH_ATOM: u64 = 1_000_000_000;
pub const VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1: &str = "ethereum-mainnet-usdc-v1";
pub const VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_WETH_V1: &str = "ethereum-mainnet-weth-v1";
pub const VAULT_BRIDGE_ROUTE_ETHEREUM_SEPOLIA_USDC_V1: &str = "ethereum-sepolia-usdc-v1";
/// Banked P0 Sepolia verifier identity. This is test-route material only; a
/// mainnet deployment must register a separately built and audited program.
pub const SP1_ETHEREUM_FINALITY_SEPOLIA_P0_PROGRAM_VKEY: &str =
    "0x0077f479ed28535dbb5035f455a875334bae7d5a1eaa7c22c6f070a404eab31f";
pub const SP1_ETHEREUM_FINALITY_SEPOLIA_P0_MANIFEST_HASH: &str =
    "dc409b424e7627b936d81a16d2fc8f4c17e21a108d654be6b992e552d7b0c6d3";
pub const VAULT_BRIDGE_ROUTE_ARBITRUM_ONE_USDC_V1: &str = "arbitrum-one-usdc-v1";
pub const PROOF_BOUNDED_NAV_CAP_CHECKPOINT_DOMAIN_V1: &str =
    "postfiat.nav.proof_bounded_cap_checkpoint.v1";
/// Dedicated verifier kind for an Arc consensus certificate plus an exact
/// successful receipt/log inclusion proof.
pub const NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1: &str = "sp1-arc-finality-v1";
pub const NAV_SP1_PROOF_ENCODING_GROTH16: &str = "groth16";
pub const DEFAULT_MAX_NAV_SP1_PROOF_BYTES: u64 = 4096;
pub const DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES: u64 = 16384;
pub const NAV_SP1_PROGRAM_VKEY_HEX_LEN: usize = 66;
pub const NAV_SP1_POLICY_HASH_HEX_LEN: usize = 64;
pub const AGGREGATE_PUBLIC_VALUES_V2_SCHEMA_VERSION: u32 = 2;
pub const VAULT_BRIDGE_V2_DEPOSIT_EVENT_TOPIC: &str =
    "7564437da24aa33f24442c214d7047d8bf275a86555bc57b83be448783cd6d81";
pub const NAV_PROFILE_SOURCE_CLASS_LEDGER: &str = "ledger";
pub const MAX_NAV_ATTESTATIONS_PER_PACKET: usize = 64;
pub const MAX_NAV_RESERVE_ACCOUNTS: usize = 32;
pub const MAX_VAULT_BRIDGE_MINT_RECEIPTS: usize = 64;
pub const MAX_MARKET_OPS_OBSERVATIONS: usize = 4096;
pub const MAX_MARKET_OPS_COST_SAMPLES: usize = 4096;
pub const MAX_MARKET_OPS_EVM_HEADERS: usize = 1024;
pub const MAX_MARKET_OPS_EVM_RECEIPTS: usize = 4096;
pub const MAX_MARKET_OPS_EVM_LOGS: usize = 8192;
pub const MAX_MARKET_OPS_EVM_LOG_TOPICS: usize = 4;
pub const MAX_MARKET_OPS_EVM_CHECKPOINTS: usize = 4096;
pub const MAX_MARKET_OPS_EVM_POOL_STATES: usize = 4096;
pub const MAX_PFTL_UNISWAP_ROUTES: usize = 64;
pub const MAX_PFTL_UNISWAP_ROUTES_PER_NATIVE_ISSUER: usize = 8;
pub const MAX_PFTL_UNISWAP_ROUTE_ENTRIES: usize = 8192;
pub const MAX_PFTL_UNISWAP_RECEIPTS: usize = 131_072;
pub const MAX_PFTL_UNISWAP_PRICING_AGE_BLOCKS: u64 = 100;
pub const MAX_YOLO_TARGET_REGISTRATIONS: usize = 4096;
pub const MAX_YOLO_TARGET_RECEIPTS: usize = 4096;
pub const MAX_ESCROW_CONDITION_BYTES: usize = 128;
pub const MAX_ESCROW_FULFILLMENT_BYTES: usize = 128;
pub const MAX_DEX_CROSSES_PER_TRANSACTION: usize = 64;
pub const MAX_DEX_INELIGIBLE_SKIPS_PER_TRANSACTION: usize = 64;
/// Maximum price-ordered candidates evaluated for eligibility and integer fills per matcher pass.
pub const MAX_DEX_OFFER_SCAN_PER_TRANSACTION: usize =
    MAX_DEX_CROSSES_PER_TRANSACTION + MAX_DEX_INELIGIBLE_SKIPS_PER_TRANSACTION;
pub const MAX_OFFER_PRUNE_BATCH: usize = 64;
pub const MAX_CLAWBACK_LOCKED_TARGETS: usize = 64;
pub const OFFER_OBJECT_RESERVE: u64 = 10;
pub const OFFER_TX_ROLE_TAKER: &str = "offer_taker";
pub const OFFER_TX_ROLE_MAKER: &str = "offer_maker";
pub const OFFER_TX_ROLE_CANCEL: &str = "offer_cancel";
pub const MAX_TEXT_FIELD_BYTES: usize = 256;
pub const MAX_TRANSFER_PUBLIC_KEY_HEX_LEN: usize = 4096;
pub const MAX_TRANSFER_SIGNATURE_HEX_LEN: usize = 8192;

/// Maximum lowercase-hex public key length accepted on a transfer envelope for
/// `allowed`. For the default set `{ML-DSA-65}`, this returns
/// `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN` (4,096) unchanged; when a set allows a
/// scheme with a longer key (such as ML-DSA-87 at 5,184 hex characters), it
/// expands to `2 * allowed.max_public_key_len()`.
pub fn transfer_public_key_hex_cap(allowed: &postfiat_crypto_provider::AllowedSchemes) -> usize {
    MAX_TRANSFER_PUBLIC_KEY_HEX_LEN.max(allowed.max_public_key_len().saturating_mul(2))
}

/// Maximum lowercase-hex signature length accepted on a transfer envelope for
/// `allowed`. For the default set `{ML-DSA-65}`, this returns
/// `MAX_TRANSFER_SIGNATURE_HEX_LEN` (8,192) unchanged; when a set allows a
/// scheme with a longer signature (such as ML-DSA-87 at 9,254 hex characters),
/// it expands to `2 * allowed.max_signature_len()`.
pub fn transfer_signature_hex_cap(allowed: &postfiat_crypto_provider::AllowedSchemes) -> usize {
    MAX_TRANSFER_SIGNATURE_HEX_LEN.max(allowed.max_signature_len().saturating_mul(2))
}
pub const MAX_PAYMENT_MEMOS: usize = 4;
pub const MAX_PAYMENT_MEMO_TYPE_BYTES: usize = 64;
pub const MAX_PAYMENT_MEMO_FORMAT_BYTES: usize = 64;
pub const MAX_PAYMENT_MEMO_DATA_BYTES: usize = 256;
pub const MAX_PAYMENT_MEMO_TOTAL_BYTES: usize = 512;
pub const MAX_OWNED_INPUTS_PER_TRANSFER: usize = 2048;
pub const MAX_OWNED_OUTPUTS_PER_TRANSFER: usize = 8;
pub const MAX_OWNED_OBJECTS: usize = 100_000;
// Consensus parameters from FeeScheduleV1.v1Params.
pub const FEE_V1_BASE_TX_FEE_ATOMS: u64 = 1;
pub const FEE_V1_PAYLOAD_BYTE_QUANTUM: u64 = 512;
pub const FEE_V1_STATE_BYTE_QUANTUM: u64 = 256;
pub const FEE_V1_ML_DSA_65_VERIFY_FEE_ATOMS: u64 = 0;
pub const FEE_V1_ML_DSA_87_VERIFY_FEE_ATOMS: u64 = 10;
pub const FEE_V1_SLH_DSA_VERIFY_FEE_ATOMS: u64 = 128;
pub const FEE_V1_EVERYDAY_APPROVAL_FEE_ATOMS: u64 = 1;
pub const FEE_V1_FASTPAY_BASE_FEE_ATOMS: u64 = 25;
pub const FEE_V1_FASTPAY_VOTE_VERIFY_FEE_ATOMS: u64 = 16;
pub const FEE_V1_FASTPAY_INPUT_FEE_ATOMS: u64 = 1;
pub const FEE_V1_FASTPAY_NEW_OBJECT_FEE_ATOMS: u64 = 1_000;
pub const FEE_V1_FASTPAY_PRUNABLE_STATE_FEE_ATOMS: u64 = 20;
pub const FEE_V1_FASTPAY_DEPOSIT_MIN_FEE_ATOMS: u64 = 22;
pub const FEE_V1_FASTSWAP_EXEC_SURCHARGE_ATOMS: u64 = 500;
pub const FEE_V1_FASTSWAP_SETTLEMENT_MIN_FEE_ATOMS: u64 = 1_000;
pub const FEE_V1_SP1_GROTH16_VERIFY_FEE_ATOMS: u64 = 35_000;
pub const FEE_V1_ORCHARD_ACTION_PROOF_FEE_ATOMS: u64 = 6_000;
pub const FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_FEE_ATOMS: u64 = 14_000;
pub const FEE_V1_ASSET_ORCHARD_PROOF_FEE_ATOMS: u64 = 42_000;
pub const FEE_V1_PQ_BINIUS_PROOF_FEE_ATOMS: u64 = 4_500;
pub const FEE_V1_NAV_MINT_WORK_FEE_ATOMS: u64 = 40;
pub const FEE_V1_NFT_MINT_WORK_FEE_ATOMS: u64 = 40;
pub const FEE_V1_NFT_OFFER_ACCEPT_WORK_FEE_ATOMS: u64 = 20;
pub const FEE_V1_BLOCK_PROOF_COMPUTE_UNITS_MAX: u64 = 4_000;
pub const FEE_V1_BLOCK_DISCRETIONARY_PROOF_UNITS_MAX: u64 = 3_000;
pub const FEE_V1_SP1_GROTH16_PROOF_UNITS: u64 = 1_000;
pub const FEE_V1_ASSET_ORCHARD_PROOF_UNITS: u64 = 1_050;
pub const FEE_V1_ORCHARD_ACTION_PROOF_UNITS: u64 = 125;
pub const FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_UNITS: u64 = 325;
pub const FEE_V1_PQ_BINIUS_PROOF_UNITS: u64 = 250;
pub const FEE_V1_PQ_MAX_PROOFS_PER_BLOCK: u64 = 4;
pub const FEE_V1_MAX_ORCHARD_ACTIONS_PER_BLOCK: u64 = 16;
pub const FEE_V1_MAX_GOV_AMENDMENTS_PER_BLOCK: u64 = 4;
pub const FEE_V1_MAX_GOV_BATCH_BYTES_PER_BLOCK: u64 = 262_144;

/// Sui-inspired FastPay fee constants (active at `fastpay_fee_v1_activation_height`).
pub const FASTPAY_MIN_BASE_FEE_ATOMS: u64 = 25;
pub const FASTPAY_FEE_BYTE_QUANTUM: usize = 512;
pub const FASTPAY_FEE_PER_BYTE_QUANTUM_ATOMS: u64 = 1;
pub const FASTPAY_FEE_PER_NEW_OBJECT_ATOMS: u64 = 1_000;
pub const FASTPAY_FEE_PER_INPUT_ATOMS: u64 = 1;
/// Owned-object limits (active at `fastpay_fee_v1_activation_height`).
/// Legacy `MAX_OWNED_OBJECTS = 100_000` remains used strictly pre-activation.
pub const MAX_OWNED_OBJECTS_GLOBAL_V2: usize = 10_000_000;
pub const MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP: usize = 4_096;
pub const ISSUED_ASSET_ID_DOMAIN: &str = "postfiat.issued_asset_id.v1";
pub const TRUSTLINE_ID_DOMAIN: &str = "postfiat.trustline_id.v1";
pub const NFT_ID_DOMAIN: &str = "postfiat.nft_id.v1";
pub const NFT_COLLECTION_POLICY_KEY_DOMAIN: &str = "postfiat.nft_collection_policy_key.v1";
pub const ASSET_BRIDGE_HOLD_KEY_DOMAIN: &str = "postfiat.asset_bridge_hold_key.v1";
pub const ISSUED_ASSET_ID_HEX_LEN: usize = 96;
pub const TRUSTLINE_ID_HEX_LEN: usize = 96;
pub const NFT_ID_HEX_LEN: usize = 96;
/// High-bit partition for migrated historical NFT serials (locked in Pillar 4):
/// - `serial & NFT_MIGRATED_SERIAL_BIT != 0`: deterministic hash-derived migrated serial
/// - `serial & NFT_MIGRATED_SERIAL_BIT == 0` (and `serial > 0`): sequential fresh mint
pub const NFT_MIGRATED_SERIAL_BIT: u64 = 1_u64 << 63;
/// Default and maximum page sizes for paginated NFT RPCs.
pub const DEFAULT_NFT_RPC_PAGE_LIMIT: usize = 100;
pub const MAX_NFT_RPC_PAGE_LIMIT: usize = 500;
pub const MAX_ISSUED_ASSET_CODE_BYTES: usize = 32;
pub const MAX_ISSUED_ASSET_DISPLAY_NAME_BYTES: usize = 64;
pub const MAX_ISSUED_ASSET_PRECISION: u8 = 18;
pub const MAX_NFT_COLLECTION_ID_BYTES: usize = 64;
pub const MAX_NFT_METADATA_HASH_BYTES: usize = 64;
pub const MAX_NFT_METADATA_URI_BYTES: usize = 256;
pub const NFT_FLAG_TRANSFERABLE: u32 = 0x0000_0001;
pub const NFT_FLAG_ISSUER_BURNABLE: u32 = 0x0000_0002;
pub const NFT_ALLOWED_FLAGS: u32 = NFT_FLAG_TRANSFERABLE | NFT_FLAG_ISSUER_BURNABLE;
pub const NFT_COLLECTION_FLAG_TRANSFER_LOCKED: u32 = 0x0000_0001;
pub const NFT_COLLECTION_FLAG_BURN_LOCKED: u32 = 0x0000_0002;
pub const NFT_COLLECTION_ALLOWED_FLAGS: u32 =
    NFT_COLLECTION_FLAG_TRANSFER_LOCKED | NFT_COLLECTION_FLAG_BURN_LOCKED;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Genesis {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shielded_funding: Option<ShieldedFundingPolicy>,
    /// Opt in at genesis. An older build refuses this genesis as an unknown field.
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_account_hash: Option<crate::root_accounts::ChainHash>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_window_blocks: Option<std::num::NonZeroU64>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_verification_units: Option<std::num::NonZeroU32>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_governance: Option<root_accounts::GovernanceRoster>,
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validator_profile: Option<crate::validator_profile::ValidatorGenesis>,
    pub chain_id: String,
    pub protocol_version: u32,
    pub validator_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_supply_atoms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicated_state_v2_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered_history_v2_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_verification_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_aware_bridge_claim_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pfusdc_source_series_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atomic_swap_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consensus_v2_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_vote_activation_height: Option<u64>,
    /// Native PFT reserved at genesis for claims held outside PFTL. Absent on
    /// every existing chain, so their genesis bytes and hash are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_lanes: Option<Vec<GenesisExternalLane>>,
    /// Height from which every block header carries `external_lane_export_root`
    /// and `external_lane_export_v1` is applied; governance can set it on a
    /// running chain. Absent, so existing genesis files and hashes are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_lane_export_root_activation_height: Option<u64>,
    /// Height from which a consensus v2 timeout certificate may merge prepare
    /// QCs for one block signed by different validator subsets
    /// (`ConsensusV2TimeoutQcRule::MergeSameBlock`). Absent on every existing
    /// chain, so their genesis bytes and hash are unchanged; a running chain
    /// sets it by governance amendment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consensus_v2_timeout_qc_merge_activation_height: Option<u64>,
    /// Height from which governance actions need the BFT quorum of the
    /// active validators (`GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT`).
    /// `Some(1)` turns the rule on from the first block. Absent, so existing
    /// genesis files and hashes are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub governance_bft_quorum_v1_activation_height: Option<u64>,
    /// Height from which FastPay recovery v2 rules apply (see
    /// `GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT`); a new chain
    /// sets `Some(1)`. Absent, so existing genesis files and hashes are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fastpay_recovery_v2_activation_height: Option<u64>,
    /// Root-key profile only: height from which FastPay recovery filings are
    /// carried compact (primary tags 9 and 10, in place of 6 and 7) and the
    /// FastPay caps are 25 validators and 64 inputs instead of 7 and 16 (see
    /// [`crate::FastPayProfileRules`]). Absent, so existing genesis files,
    /// hashes and rules are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fastpay_compact_recovery_activation_height: Option<u64>,
    /// Require the signed input commitment for FastPay v3 from genesis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fastpay_require_input_commitment: bool,
    /// Earliest scheduled cutover to the v1 fee and proof-unit tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee_schedule_v1_activation_height: Option<u64>,
    /// Reclaim terminal FastPay obligations at and after this block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fastpay_pruning_v1_activation_height: Option<u64>,
    /// From this height, new escrows use hash conditions and all finishes enforce expiry.
    /// When absent, governance can schedule activation on the existing chain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escrow_security_v2_activation_height: Option<u64>,
    /// From this height, `SolanaRouteState::epoch_history` prunes non-anchor
    /// entries older than `MAX_EPOCH_LAG` and rejects stale-epoch deposits and
    /// historical handoffs. Absent on legacy genesis files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solana_epoch_history_bounds_v1_activation_height: Option<u64>,
    /// From this height, NAVCoin valuation-unit scaling uses fixed `10^6` for
    /// `usdc`/`micro_usd` (independent of `settlement_asset.precision`) and
    /// rejects unknown/overflowing valuation units instead of falling back 1:1.
    /// Absent on legacy genesis files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navcoin_valuation_scale_v1_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_quorum_policy_v2_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_cancel_v2_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navcoin_overlay_guardrails_v1_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound_proof_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound_bootstrap: Option<InboundBootstrap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_authentication_height: Option<u64>,
    /// Nonempty selects authenticated SP1 NAV reserve routes. Omitted on legacy chains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nav_reserve_routes: Vec<NavReserveRouteV1>,
    /// Height from which Asset-Orchard ingress v2 requires a valid
    /// `commitment_opening` and disclosed egress runs governed egress-policy
    /// checks (`GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT`).
    /// `Some(1)` turns the rule on from the first block on a new chain. Absent,
    /// so existing genesis files and hashes are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_ingress_binding_v1_activation_height: Option<u64>,
    /// Earliest sound circuit height. Absent on historical genesis files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_orchard_sound_circuits_v1_activation_height: Option<u64>,
    /// Bound Orchard work and retained roots from genesis. Preserve old replay domains.
    #[serde(default, skip_serializing_if = "is_false")]
    pub orchard_resource_limits_v1: bool,
    /// Count completed DEX fills from this height. An absent field preserves legacy replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dex_fill_budget_v1_activation_height: Option<u64>,
    /// `orchard_deposit_binding_v1`: from this height a native Orchard deposit's
    /// funding transfer must sign the digest of its Orchard action, and an
    /// AssetOrchard ingress burn must sign `orchard_delivery` on every genesis
    /// profile. Governance can also set it (earliest wins). Absent on every
    /// existing genesis file, so their hashes and replay are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_deposit_binding_v1_activation_height: Option<u64>,
    /// Height from which a transparent batch may be an empty heartbeat batch
    /// (`TransactionBatch::heartbeat_height`), so an idle chain still makes a
    /// block. Needs consensus v2 at that height. Absent on every existing
    /// chain, so their genesis bytes and hash are unchanged and they never
    /// accept a heartbeat batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heartbeat_block_activation_height: Option<u64>,
    /// Height from which every block header carries a block time and the late
    /// votes for recent blocks (`block_clock_types.rs`). Set in genesis only, so
    /// a new chain turns it on from block 1. Absent on every existing chain, so
    /// their genesis bytes, hashes and blocks are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_clock_activation_height: Option<u64>,
    /// How long after a block its late votes still count (founder decision
    /// D1). Only with the block clock; absent means 30 000 ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_vote_window_ms: Option<u64>,
    /// Genesis-only selection of the carried-over SBK1 devnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_engine_activation_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_engine_row_version: Option<u32>,
}

/// The earliest of the genesis option and the governed height; one-way.
pub fn governance_bft_quorum_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    match (
        genesis.governance_bft_quorum_v1_activation_height,
        governance.governance_bft_quorum_v1_activation_height(),
    ) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

pub fn governance_bft_quorum_v1_active(
    genesis: &Genesis,
    governance: &GovernanceState,
    height: u64,
) -> bool {
    governance_bft_quorum_v1_activation_height(genesis, governance)
        .is_some_and(|activation| height >= activation)
}

/// Governance may advance the genesis cutover, but cannot postpone it.
pub fn fee_schedule_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .fee_schedule_v1_activation_height
        .into_iter()
        .chain(governance.fee_schedule_v1_activation_height())
        .filter(|&height| height > 0)
        .min()
}

/// The FastPay recovery v2 activation height: genesis first, else governance.
pub fn fastpay_recovery_v2_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .fastpay_recovery_v2_activation_height
        .or_else(|| governance.fastpay_recovery_v2_activation_height())
}
pub fn fastpay_pruning_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .fastpay_pruning_v1_activation_height
        .or_else(|| governance.fastpay_pruning_v1_activation_height())
}

/// Effective `orchard_deposit_binding_v1` height: the earliest of the genesis
/// field and the governed amendment; one-way. `None` keeps legacy replay.
pub fn orchard_deposit_binding_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    [
        genesis.orchard_deposit_binding_v1_activation_height,
        governance.orchard_deposit_binding_v1_activation_height(),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// Genesis takes precedence over the earliest committed escrow security schedule.
pub fn escrow_security_v2_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .escrow_security_v2_activation_height
        .or_else(|| governance.escrow_security_v2_activation_height())
}

/// Genesis takes precedence over the earliest committed Solana epoch-history bounds schedule.
pub fn solana_epoch_history_bounds_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .solana_epoch_history_bounds_v1_activation_height
        .or_else(|| governance.solana_epoch_history_bounds_v1_activation_height())
}

/// Genesis takes precedence over the earliest committed NAVCoin valuation-scale schedule.
pub fn navcoin_valuation_scale_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .navcoin_valuation_scale_v1_activation_height
        .or_else(|| governance.navcoin_valuation_scale_v1_activation_height())
}

pub fn bridge_quorum_policy_v2_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .bridge_quorum_policy_v2_activation_height
        .or_else(|| governance.bridge_quorum_policy_v2_activation_height())
}

pub fn bridge_cancel_v2_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .bridge_cancel_v2_activation_height
        .or_else(|| governance.bridge_cancel_v2_activation_height())
}

pub fn navcoin_overlay_guardrails_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .navcoin_overlay_guardrails_v1_activation_height
        .or_else(|| governance.navcoin_overlay_guardrails_v1_activation_height())
}

/// The earliest of the genesis option and the governed height for
/// `orchard_ingress_binding_v1`; one-way.
pub fn orchard_ingress_binding_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    match (
        genesis.orchard_ingress_binding_v1_activation_height,
        governance.orchard_ingress_binding_v1_activation_height(),
    ) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

/// A governance amendment can advance, but never postpone, the genesis cutover.
pub fn asset_orchard_sound_circuits_v1_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    match (
        genesis.asset_orchard_sound_circuits_v1_activation_height,
        governance.asset_orchard_sound_circuits_v1_activation_height(),
    ) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

impl Genesis {
    pub fn initial_governance(&self) -> GovernanceState {
        let mut state = GovernanceState::new(self.validator_count);
        if let Some(profile) = &self.validator_profile {
            state.active_validators = profile
                .validators
                .iter()
                .map(|r| r.binding.validator_id.clone())
                .collect();
        }
        state
    }

    /// The FastPay profile rules at `height`: the compact recovery filing and
    /// its caps on the root-key profile from
    /// `fastpay_compact_recovery_activation_height`, the old rules otherwise.
    /// The genesis validator set serves from block 1, so it is checked
    /// against the rules at height 1.
    pub fn fastpay_profile_rules_at(&self, height: u64) -> crate::FastPayProfileRules {
        crate::FastPayProfileRules::at(
            self.root_account_hash
                .and(self.fastpay_compact_recovery_activation_height),
            height,
        )
        .with_input_commitment(self.fastpay_require_input_commitment)
    }

    /// Proposal and block files are read with the profile block limit
    /// (64 MiB) only on a profile chain with the compact recovery activation
    /// height; every other chain keeps the 8 MiB local limit.
    pub fn large_block_files(&self) -> bool {
        self.validator_profile.is_some()
            && self
                .root_account_hash
                .and(self.fastpay_compact_recovery_activation_height)
                .is_some()
    }

    pub fn compact_votes_at(&self, height: u64) -> bool {
        self.compact_vote_activation_height
            .is_some_and(|activation| height >= activation)
    }

    pub fn new(chain_id: impl Into<String>) -> Self {
        Self {
            chain_id: chain_id.into(),
            protocol_version: PROTOCOL_VERSION,
            validator_count: 1,
            native_supply_atoms: Some(GENESIS_NATIVE_SUPPLY_ATOMS),
            replicated_state_v2_activation_height: Some(0),
            ordered_history_v2_activation_height: None,
            bridge_verification_activation_height: None,
            orchard_aware_bridge_claim_activation_height: None,
            pfusdc_source_series_activation_height: None,
            atomic_swap_activation_height: None,
            consensus_v2_activation_height: None,
            compact_vote_activation_height: None,
            shielded_funding: None,
            external_lanes: None,
            external_lane_export_root_activation_height: None,
            consensus_v2_timeout_qc_merge_activation_height: None,
            governance_bft_quorum_v1_activation_height: None,
            fastpay_recovery_v2_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            fastpay_require_input_commitment: false,
            fee_schedule_v1_activation_height: None,
            fastpay_pruning_v1_activation_height: None,
            escrow_security_v2_activation_height: None,
            solana_epoch_history_bounds_v1_activation_height: None,
            navcoin_valuation_scale_v1_activation_height: None,
            bridge_quorum_policy_v2_activation_height: None,
            bridge_cancel_v2_activation_height: None,
            navcoin_overlay_guardrails_v1_activation_height: None,
            inbound_proof_height: None,
            inbound_bootstrap: None,
            nav_authentication_height: None,
            nav_reserve_routes: Vec::new(),
            orchard_ingress_binding_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            orchard_resource_limits_v1: false,
            dex_fill_budget_v1_activation_height: None,
            orchard_deposit_binding_v1_activation_height: None,
            heartbeat_block_activation_height: None,
            block_clock_activation_height: None,
            root_account_hash: None,
            account_window_blocks: None,
            account_verification_units: None,
            account_governance: None,
            validator_profile: None,
            late_vote_window_ms: None,
            ledger_engine_activation_height: None,
            ledger_engine_row_version: None,
        }
    }

    /// Defaults for newly initialized chains. Historical genesis constructors also serve
    /// pinned domains and fixtures, so keep their serialized form stable.
    pub fn for_new_chain(chain_id: impl Into<String>, validator_count: u32) -> Self {
        Self {
            inbound_proof_height: Some(1),
            nav_authentication_height: Some(1),
            orchard_ingress_binding_v1_activation_height: Some(1),
            asset_orchard_sound_circuits_v1_activation_height: Some(1),
            orchard_resource_limits_v1: true,
            dex_fill_budget_v1_activation_height: Some(1),
            orchard_deposit_binding_v1_activation_height: Some(1),
            fee_schedule_v1_activation_height: Some(1),
            fastpay_pruning_v1_activation_height: Some(1),
            escrow_security_v2_activation_height: Some(1),
            solana_epoch_history_bounds_v1_activation_height: Some(1),
            navcoin_valuation_scale_v1_activation_height: Some(1),
            ..Self::new_with_validator_count(chain_id, validator_count)
        }
    }

    pub fn new_with_validator_count(chain_id: impl Into<String>, validator_count: u32) -> Self {
        Self {
            chain_id: chain_id.into(),
            protocol_version: PROTOCOL_VERSION,
            validator_count,
            native_supply_atoms: Some(GENESIS_NATIVE_SUPPLY_ATOMS),
            replicated_state_v2_activation_height: Some(0),
            ordered_history_v2_activation_height: None,
            bridge_verification_activation_height: None,
            orchard_aware_bridge_claim_activation_height: None,
            pfusdc_source_series_activation_height: None,
            atomic_swap_activation_height: None,
            consensus_v2_activation_height: None,
            compact_vote_activation_height: None,
            shielded_funding: None,
            external_lanes: None,
            external_lane_export_root_activation_height: None,
            consensus_v2_timeout_qc_merge_activation_height: None,
            governance_bft_quorum_v1_activation_height: None,
            fastpay_recovery_v2_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            fastpay_require_input_commitment: false,
            fee_schedule_v1_activation_height: None,
            fastpay_pruning_v1_activation_height: None,
            escrow_security_v2_activation_height: None,
            solana_epoch_history_bounds_v1_activation_height: None,
            navcoin_valuation_scale_v1_activation_height: None,
            bridge_quorum_policy_v2_activation_height: None,
            bridge_cancel_v2_activation_height: None,
            navcoin_overlay_guardrails_v1_activation_height: None,
            inbound_proof_height: None,
            inbound_bootstrap: None,
            nav_authentication_height: None,
            nav_reserve_routes: Vec::new(),
            orchard_ingress_binding_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            orchard_resource_limits_v1: false,
            dex_fill_budget_v1_activation_height: None,
            orchard_deposit_binding_v1_activation_height: None,
            heartbeat_block_activation_height: None,
            block_clock_activation_height: None,
            root_account_hash: None,
            account_window_blocks: None,
            account_verification_units: None,
            account_governance: None,
            validator_profile: None,
            late_vote_window_ms: None,
            ledger_engine_activation_height: None,
            ledger_engine_row_version: None,
        }
    }

    pub fn try_new(chain_id: impl Into<String>) -> Result<Self, String> {
        let genesis = Self::new(chain_id);
        genesis.validate()?;
        Ok(genesis)
    }

    pub fn try_new_with_validator_count(
        chain_id: impl Into<String>,
        validator_count: u32,
    ) -> Result<Self, String> {
        let genesis = Self::new_with_validator_count(chain_id, validator_count);
        genesis.validate()?;
        Ok(genesis)
    }

    pub fn with_native_supply_atoms(mut self, native_supply_atoms: u64) -> Self {
        self.native_supply_atoms = Some(native_supply_atoms);
        self
    }

    pub fn account_signature_scheme(
        &self,
        root_control: bool,
    ) -> postfiat_crypto_provider::signature::SignatureScheme {
        if self.root_account_hash.is_none() {
            postfiat_crypto_provider::signature::SignatureScheme::MlDsa65
        } else if root_control {
            root_accounts::ROOT
        } else {
            root_accounts::EVERYDAY
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        #[cfg(not(feature = "new-devnet-accounts"))]
        if self.root_account_hash.is_some()
            || self.validator_profile.is_some()
            || self.account_governance.is_some()
            || self.account_window_blocks.is_some()
            || self.account_verification_units.is_some()
        {
            return Err("root accounts require the new-devnet-accounts feature".into());
        }
        #[cfg(feature = "new-devnet-accounts")]
        match (&self.root_account_hash, &self.validator_profile) {
            (Some(_), Some(profile)) => profile.validate(self)?,
            (None, None) => {}
            _ => return Err("root-key genesis requires a validator profile".into()),
        }
        if self.root_account_hash.is_some() && self.account_governance.is_none() {
            return Err("root accounts require an independent governance roster at genesis".into());
        }
        if let Some(roster) = &self.account_governance {
            if self.root_account_hash.is_none()
                || self.replicated_state_v2_activation_height != Some(0)
            {
                return Err(
                    "account governance requires root accounts and state commitment v2 at genesis"
                        .into(),
                );
            }
            if !root_accounts::governance_work_fits(
                usize::from(roster.threshold),
                self.account_verification_units,
            ) {
                return Err("governance quorum exceeds genesis verification budget".into());
            }
            roster.validate()?;
        }
        if let Some(limit) = self.account_verification_units {
            if self.root_account_hash.is_none()
                || u64::from(limit.get()) < 8 * root_accounts::ROOT_VERIFY_FEE
            {
                return Err("account verification budget must fit both a ticket-funded and a paid account edit".into());
            }
        }
        if self.account_window_blocks.is_some() && self.root_account_hash.is_none() {
            return Err("account window requires the root account profile".into());
        }
        validate_chain_id(&self.chain_id)?;
        if self.protocol_version == 0 {
            return Err("genesis protocol_version must be nonzero".to_string());
        }
        if self.validator_count == 0 {
            return Err("genesis validator_count must be nonzero".to_string());
        }
        if self.bridge_quorum_policy_v2_activation_height == Some(0) {
            return Err("invalid_bridge_quorum_policy_v2_activation_height".to_string());
        }
        if self.bridge_cancel_v2_activation_height == Some(0) {
            return Err("invalid_bridge_cancel_v2_activation_height".to_string());
        }
        if self.inbound_proof_height == Some(0)
            || self.nav_authentication_height == Some(0)
            || self.inbound_bootstrap.as_ref().is_some_and(|b| {
                self.inbound_proof_height.is_none()
                    || b.program_key == [0; 32]
                    || b.slot == 0
                    || b.root == [0; 32]
                    || b.committee == [0; 32]
                    || b.base
                        .as_ref()
                        .is_some_and(|a| a.address == [0; 20] || a.code_hash == [0; 32])
            })
        {
            return Err("invalid inbound bootstrap or activation height".into());
        }
        self.validate_nav_reserve_routes()?;
        if self.navcoin_overlay_guardrails_v1_activation_height == Some(0) {
            return Err("invalid_navcoin_overlay_guardrails_v1_activation_height".to_string());
        }
        if self.native_supply_atoms == Some(0) {
            return Err("genesis native_supply_atoms must be nonzero".to_string());
        }
        if self.consensus_v2_activation_height == Some(0) {
            return Err("genesis consensus_v2_activation_height must be positive".to_string());
        }
        if self.consensus_v2_timeout_qc_merge_activation_height == Some(0) {
            return Err(
                "genesis consensus_v2_timeout_qc_merge_activation_height must be positive"
                    .to_string(),
            );
        }
        match (
            self.ledger_engine_activation_height,
            self.ledger_engine_row_version,
        ) {
            (None, None) => {}
            (Some(1), Some(1)) => {
                // Profile validators sign the replicated state from genesis. Legacy
                // engine chains activate it with the first ordered block.
                let replicated_height = if self.validator_profile.is_some() {
                    0
                } else {
                    1
                };
                if self.ordered_history_v2_activation_height != Some(1)
                    || self.replicated_state_v2_activation_height != Some(replicated_height)
                    || self.chain_id.len() > 64
                {
                    return Err("ledger engine requires ordered history and replicated state v2 from block one and a chain ID of at most 64 bytes".into());
                }
            }
            _ => return Err("unsupported ledger engine activation height or row version".into()),
        }
        if self.ordered_history_v2_activation_height == Some(0) {
            return Err(
                "genesis ordered_history_v2_activation_height must be positive".to_string(),
            );
        }
        if self.governance_bft_quorum_v1_activation_height == Some(0) {
            return Err(
                "genesis governance_bft_quorum_v1_activation_height must be positive".to_string(),
            );
        }
        if self.dex_fill_budget_v1_activation_height == Some(0) {
            return Err(
                "genesis dex_fill_budget_v1_activation_height must be positive".to_string(),
            );
        }
        if self.orchard_deposit_binding_v1_activation_height == Some(0) {
            return Err(
                "genesis orchard_deposit_binding_v1_activation_height must be positive".to_string(),
            );
        }
        if self.fastpay_recovery_v2_activation_height == Some(0) {
            return Err(
                "genesis fastpay_recovery_v2_activation_height must be positive".to_string(),
            );
        }
        if let Some(height) = self.fastpay_compact_recovery_activation_height {
            if height == 0 || self.root_account_hash.is_none() {
                return Err("genesis fastpay_compact_recovery_activation_height must be positive and needs the root-key profile".to_string());
            }
        }
        if self.fee_schedule_v1_activation_height == Some(0) {
            return Err("genesis fee_schedule_v1_activation_height must be positive".to_string());
        }
        if self.fastpay_pruning_v1_activation_height == Some(0) {
            return Err(
                "genesis fastpay_pruning_v1_activation_height must be positive".to_string(),
            );
        }
        if self.asset_orchard_sound_circuits_v1_activation_height == Some(0) {
            return Err(
                "genesis asset_orchard_sound_circuits_v1_activation_height must be positive"
                    .to_string(),
            );
        }
        if self.orchard_ingress_binding_v1_activation_height == Some(0) {
            return Err(
                "genesis orchard_ingress_binding_v1_activation_height must be positive".to_string(),
            );
        }
        if let Some(height) = self.compact_vote_activation_height {
            if height == 0
                || self
                    .consensus_v2_activation_height
                    .is_none_or(|v2| v2 > height)
            {
                return Err(
                    "compact votes require a positive height with consensus v2 active".into(),
                );
            }
        }
        if let Some(activation) = self.block_clock_activation_height {
            if activation == 0 {
                return Err("genesis block_clock_activation_height must be positive".to_string());
            }
            // Late votes name the consensus v2 block id, the same at every view.
            if self
                .consensus_v2_activation_height
                .is_none_or(|consensus| consensus > activation)
            {
                return Err(
                    "genesis block_clock_activation_height needs consensus v2 active at or before it"
                        .to_string(),
                );
            }
        }
        if let Some(window) = self.late_vote_window_ms {
            if self.block_clock_activation_height.is_none()
                || window == 0
                || window > MAX_LATE_VOTE_WINDOW_MS
            {
                return Err(format!(
                    "genesis late_vote_window_ms needs the block clock and must be 1..={MAX_LATE_VOTE_WINDOW_MS}"
                ));
            }
        }
        if let Some(lanes) = &self.external_lanes {
            validate_genesis_external_lanes(lanes, self.expected_native_supply_atoms())?;
        }
        Ok(())
    }

    pub fn expected_native_supply_atoms(&self) -> u64 {
        self.native_supply_atoms
            .unwrap_or(GENESIS_NATIVE_SUPPLY_ATOMS)
    }

    pub fn external_lanes(&self) -> &[GenesisExternalLane] {
        self.external_lanes.as_deref().unwrap_or_default()
    }

    /// Native atoms reserved by all external lanes. Validation keeps it below
    /// the native supply.
    pub fn external_lane_reserved_atoms(&self) -> Result<u64, String> {
        self.external_lanes()
            .iter()
            .try_fold(0_u64, |total, lane| total.checked_add(lane.reserved_atoms))
            .ok_or_else(|| "genesis external lane reserved total overflows".to_string())
    }

    /// The genesis faucet balance: the native supply minus the lanes.
    pub fn genesis_faucet_balance_atoms(&self) -> Result<u64, String> {
        self.expected_native_supply_atoms()
            .checked_sub(self.external_lane_reserved_atoms()?)
            .filter(|balance| *balance > 0)
            .ok_or_else(|| "genesis external lanes leave no faucet balance".to_string())
    }

    /// The lane records `LedgerState` holds at height zero.
    pub fn genesis_external_lane_states(&self) -> Vec<ExternalLaneState> {
        self.external_lanes()
            .iter()
            .map(ExternalLaneState::genesis)
            .collect()
    }

    pub fn to_json(&self) -> Result<String, ParseError> {
        serde_json::to_string_pretty(self)
            .map(|json| format!("{json}\n"))
            .map_err(|error| ParseError::new(format!("genesis serialization failed: {error}")))
    }

    pub fn from_json(input: &str) -> Result<Self, ParseError> {
        let genesis: Self = serde_json::from_str(input)
            .map_err(|error| ParseError::new(format!("invalid genesis JSON: {error}")))?;
        genesis.validate().map_err(ParseError::new)?;
        Ok(genesis)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeState {
    pub node_id: String,
    pub status: String,
    pub last_run_unix: u64,
}

impl NodeState {
    pub fn initialized(node_id: impl Into<String>) -> Self {
        Self {
            node_id: node_id.into(),
            status: "initialized".to_string(),
            last_run_unix: 0,
        }
    }

    pub fn mark_running(&mut self) {
        self.status = "running".to_string();
        self.last_run_unix = unix_now();
    }

    pub fn to_json(&self) -> Result<String, ParseError> {
        serde_json::to_string_pretty(self)
            .map(|json| format!("{json}\n"))
            .map_err(|error| ParseError::new(format!("node state serialization failed: {error}")))
    }

    pub fn from_json(input: &str) -> Result<Self, ParseError> {
        serde_json::from_str(input)
            .map_err(|error| ParseError::new(format!("invalid node state JSON: {error}")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentServiceArtifact {
    pub service_id: String,
    pub service_unit_sha256: String,
    pub environment_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentRuntimeArtifactHashes {
    pub binary_sha256: String,
    pub topology_sha256: String,
    pub swap_circuit_metadata_sha256: String,
    pub private_egress_circuit_metadata_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveNavProfileStatus {
    pub asset_id: String,
    pub profile_id: String,
    pub verifier_kind: String,
    pub source_class: String,
    pub max_snapshot_age_blocks: u64,
    pub challenge_window_blocks: u64,
    pub max_epoch_gap_blocks: u64,
    pub settle_deadline_blocks: u64,
    pub min_attestations: u64,
    pub tolerance_bp: u64,
    pub bridge_observer_min_confirmations: u64,
    pub valuation_policy_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub public_values_schema: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_manifest_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub valuation_unit_id: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub max_observation_span_blocks: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_controlled_sources: bool,
    pub finalized_epoch: u64,
    pub nav_per_unit: u64,
    pub finalized_reserve_packet_hash: String,
    pub halted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageStatusReportV1 {
    pub schema: String,
    pub storage_format: String,
    pub storage_schema: String,
    pub backend: String,
    pub backend_version: String,
    pub generation: String,
    pub commitment_version: String,
    pub scheduled_activation_height: Option<u64>,
    pub transactional_active: bool,
    pub finalized_height: u64,
    pub finalized_block_hash: String,
    pub finalized_state_root: String,
    pub ordered_batch_count: u64,
    pub ordered_history_accumulator: String,
    pub last_full_verification_height: Option<u64>,
    pub last_rebuild_height: Option<u64>,
    pub migration_packet_root: Option<String>,
    pub read_transactions: u64,
    pub write_transactions: u64,
    pub committed_write_transactions: u64,
    pub records_read: u64,
    pub records_written: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
    pub pages_read: Option<u64>,
    pub pages_written: Option<u64>,
    #[serde(default)]
    pub full_history_scans: u64,
    #[serde(default)]
    pub full_history_records_read: u64,
    #[serde(default)]
    pub full_history_bytes_read: u64,
    pub fsync_count: u64,
    pub durable_commit_micros: u64,
    pub integrity_status: String,
    pub reason_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusReport {
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    #[serde(default)]
    pub rpc_schema: String,
    pub build_git_revision: String,
    pub build_profile: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_nav_profiles: Vec<ActiveNavProfileStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deployment_manifest_sha256: Option<String>,
    /// Current manifest bytes are an identity observation, not prestart signature evidence.
    #[serde(default)]
    pub deployment_manifest_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deployment_validator_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deployment_service_artifacts: Vec<DeploymentServiceArtifact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deployment_runtime_artifacts: Option<DeploymentRuntimeArtifactHashes>,
    pub validator_count: u32,
    pub node_id: String,
    pub status: String,
    pub last_run_unix: u64,
    pub state_root: String,
    pub block_height: u64,
    pub block_tip_hash: String,
    /// The tip block's time, from the block clock activation height on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_tip_time_ms: Option<u64>,
    /// Set when this machine's clock is behind the tip's time by 5 s or more
    /// (decision D4): at 10 s it refuses every block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_warning: Option<String>,
    /// The chain's late-vote window, from the block clock activation height
    /// on; observers read it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_vote_window_ms: Option<u64>,
    /// Once active, readers use this genesis height for historical artifacts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_vote_activation_height: Option<u64>,
    /// Genesis `fastpay_compact_recovery_activation_height` on the root-key
    /// profile: wallets file compact recovery filings from this height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fastpay_compact_recovery_activation_height: Option<u64>,
    pub mempool_pending: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<StorageStatusReportV1>,
    /// FastPay committee against the validator set; absent before FastPay
    /// is bootstrapped. A local read, not part of any signed or hashed bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fastpay_committee: Option<FastPayCommitteeHealthV1>,
    /// Delivery hash algorithm on root-account chains (`SHA3-384` or `SHA-384`),
    /// where `orchard_delivery` is required on every AssetOrchard ingress burn
    /// regardless of `orchard_deposit_binding_v1_activation_height`. Omitted on
    /// non-root chains. A local read, not part of any signed or hashed bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_delivery_hash: Option<crate::root_accounts::ChainHash>,
    /// Effective `orchard_deposit_binding_v1_activation_height` (earliest of
    /// genesis and governance). Absent while unset; builders sign
    /// `orchard_delivery` on AssetOrchard ingress burns once the next block
    /// reaches this height (`block_height + 1 >= activation_height`).
    /// A local read, not part of any signed or hashed bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_deposit_binding_v1_activation_height: Option<u64>,
    /// Whether `orchard_deposit_binding_v1` is active at finalized `block_height`
    /// (`false` before `activation_height`, `true` at/after `activation_height`;
    /// mirrors `orchard_ingress_binding_v1_active` and `asset_orchard_sound_circuits_v1_active`).
    /// Omitted while unset. A local read, not part of any signed or hashed bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_deposit_binding_v1_active: Option<bool>,
    /// Effective `orchard_ingress_binding_v1_activation_height` (earliest of
    /// genesis and governance). Absent while unset; builders attach
    /// `commitment_opening` only once this height is reported set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_ingress_binding_v1_activation_height: Option<u64>,
    /// Whether `orchard_ingress_binding_v1` is active at `block_height`
    /// (`false` during the pre-activation window between ratification and the
    /// activation height, `true` at/after activation). Omitted while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_ingress_binding_v1_active: Option<bool>,
    /// Effective `asset_orchard_sound_circuits_v1_activation_height`. Absent while unset.
    /// A local read, not part of any signed or hashed bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_orchard_sound_circuits_v1_activation_height: Option<u64>,
    /// Whether `asset_orchard_sound_circuits_v1` is active at finalized `block_height`
    /// (`false` before the activation height including at `activation_height - 1`, `true`
    /// at/after `activation_height`; mirrors `orchard_ingress_binding_v1_active`). Clients
    /// selecting the proving circuit for the next block check `block_height + 1 >= activation_height`
    /// (also reported as `private_readiness.sound_circuits.active_at_next_height`).
    /// Omitted while unset. A local read, not part of any signed or hashed bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_orchard_sound_circuits_v1_active: Option<bool>,
}

impl StatusReport {
    pub fn to_json(&self) -> Result<String, ParseError> {
        serde_json::to_string_pretty(self)
            .map(|json| format!("{json}\n"))
            .map_err(|error| {
                ParseError::new(format!("status report serialization failed: {error}"))
            })
    }
}

pub const SNAPSHOT_VERSION: u32 = 7;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotFile {
    pub name: String,
    pub bytes: u64,
    pub hash_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    pub snapshot_version: u32,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub node_id: String,
    pub state_root: String,
    pub block_height: u64,
    pub block_tip_hash: String,
    pub exported_unix: u64,
    pub files: Vec<SnapshotFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockCertificateVote {
    pub vote_id: String,
    pub validator: String,
    pub accept: bool,
    pub algorithm_id: String,
    #[serde(default)]
    pub registry_root: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub public_key_hex: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BlockCertificate {
    pub validators: Vec<String>,
    pub quorum: usize,
    #[serde(default)]
    pub registry_root: String,
    #[serde(flatten)]
    pub votes: CertificateVotes<BlockCertificateVote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockHeader {
    pub height: u64,
    #[serde(default)]
    pub view: u64,
    pub parent_hash: String,
    #[serde(default)]
    pub proposer: String,
    pub batch_kind: String,
    pub batch_id: String,
    pub state_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_exit_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pftl_uniswap_receipt_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_lane_export_root: Option<String>,
    /// Milliseconds since the Unix epoch, set by the proposer. Present from
    /// `Genesis::block_clock_activation_height` on, absent before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_time_ms: Option<u64>,
    /// Signed votes for recent blocks that arrived after those blocks'
    /// certificates closed. Attendance evidence only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub late_votes: Vec<LateBlockVote>,
    pub receipt_count: u64,
    pub certificate_id: String,
    pub certificate: BlockCertificate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consensus_v2_commit: Option<ConsensusV2Commit>,
    pub block_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockRecord {
    pub header: BlockHeader,
    pub receipt_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fastpay_pre_state_effects: Vec<FastPayVersionFenceV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockLog {
    pub blocks: Vec<BlockRecord>,
}

impl BlockLog {
    pub fn empty() -> Self {
        Self { blocks: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    pub fn tip_hash(&self) -> String {
        self.blocks
            .last()
            .map(|block| block.header.block_hash.clone())
            .unwrap_or_else(|| "genesis".to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainTipState {
    pub schema: String,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub height: u64,
    pub block_hash: String,
    pub state_root: String,
    pub ordered_batch_count: u64,
    pub receipt_count: u64,
    pub history_base_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchArchiveEntry {
    pub batch_kind: String,
    pub batch_id: String,
    pub payload_hash: String,
    pub payload_json: String,
}

// Historical clients receive the same logical batch as before, with its
// compact reference for PQ bodies. Stored detached entries have no inline body.
impl Serialize for BatchArchiveEntry {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeStruct};
        let reference = if !self.has_binary_references()
            && Self::may_contain_pq(&self.batch_kind, &self.payload_json)
        {
            let (compact, bodies) = self.compact_pq().map_err(S::Error::custom)?;
            (!bodies.is_empty()).then_some(compact.payload_json)
        } else {
            None
        };
        let mut fields =
            s.serialize_struct("BatchArchiveEntry", 4 + usize::from(reference.is_some()))?;
        fields.serialize_field("batch_kind", &self.batch_kind)?;
        fields.serialize_field("batch_id", &self.batch_id)?;
        fields.serialize_field("payload_hash", &self.payload_hash)?;
        fields.serialize_field("payload_json", &self.payload_json)?;
        if let Some(reference) = reference {
            fields.serialize_field("pq_reference_v1", &reference)?;
        }
        fields.end()
    }
}

impl<'de> Deserialize<'de> for BatchArchiveEntry {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        #[derive(Deserialize)]
        struct Entry {
            batch_kind: String,
            batch_id: String,
            payload_hash: String,
            payload_json: String,
            pq_reference_v1: Option<String>,
        }
        let decoded = Entry::deserialize(d)?;
        let entry = Self {
            batch_kind: decoded.batch_kind,
            batch_id: decoded.batch_id,
            payload_hash: decoded.payload_hash,
            payload_json: decoded.payload_json,
        };
        if let Some(reference) = decoded.pq_reference_v1 {
            let (compact, bodies) = entry.compact_pq().map_err(D::Error::custom)?;
            if bodies.is_empty() || compact.payload_json != reference {
                return Err(D::Error::custom("PQ historical reference mismatch"));
            }
        }
        Ok(entry)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchArchive {
    pub batches: Vec<BatchArchiveEntry>,
}

impl BatchArchive {
    pub fn empty() -> Self {
        Self {
            batches: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.batches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    pub fn find(&self, batch_kind: &str, batch_id: &str) -> Option<&BatchArchiveEntry> {
        self.batches
            .iter()
            .find(|entry| entry.batch_kind == batch_kind && entry.batch_id == batch_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    message: String,
}

/// The logical entry expands to the canonical API batch for existing callers.
/// On disk each PQ action is addressed by its versioned, domain-separated body digest.
impl BatchArchiveEntry {
    const PQ_REFERENCE_PREFIX: &'static str = "pf-pq-refs-v1\n";

    /// Legacy batches can skip a second parse. Escaped JSON field names or
    /// variant tags must still reach the typed parser and canonical-byte check.
    pub fn may_contain_pq(kind: &str, json: &str) -> bool {
        kind == "shielded" && (json.contains("pq_payment_v1") || json.contains(r"\u"))
    }

    pub fn has_binary_references(&self) -> bool {
        self.payload_json.starts_with(Self::PQ_REFERENCE_PREFIX)
    }

    pub fn compact_pq(&self) -> Result<(Self, Vec<(String, pq_payment::PqPayment)>), String> {
        self.compact_pq_with_framing(0)
    }

    /// Charge the serialized detached reference, including the full batch
    /// metadata and its action separator, identically in storage and consensus.
    pub fn pq_archived_payment_bytes(
        batch_id: &str,
        payload_hash: &str,
        atomic: bool,
        multiple: bool,
        reference: &serde_json::Value,
        body_bytes: usize,
    ) -> Result<usize, String> {
        let one = Self {
            payload_json: format!(
                "{}{}",
                Self::PQ_REFERENCE_PREFIX,
                serde_json::json!([atomic, [reference]])
            ),
            batch_kind: "shielded".into(),
            batch_id: batch_id.to_owned(),
            payload_hash: payload_hash.to_owned(),
        };
        let framing =
            serde_json::to_vec(&one).map_err(|e| e.to_string())?.len() + usize::from(multiple);
        Ok(pq_payment::checked_archive_size(body_bytes, framing)?)
    }

    pub fn compact_pq_with_framing(
        &self,
        storage_framing: usize,
    ) -> Result<(Self, Vec<(String, pq_payment::PqPayment)>), String> {
        if self.has_binary_references() {
            return Err("unresolved PQ archive".into());
        }
        if !Self::may_contain_pq(&self.batch_kind, &self.payload_json) {
            return Ok((self.clone(), vec![]));
        }
        let batch: ShieldedActionBatch =
            serde_json::from_str(&self.payload_json).map_err(|e| e.to_string())?;
        if !batch
            .actions
            .iter()
            .any(|a| matches!(a, ShieldedAction::PqPaymentV1(_)))
        {
            return Ok((self.clone(), vec![]));
        }
        if batch.batch_id != self.batch_id
            || serde_json::to_string(&batch).unwrap() != self.payload_json
        {
            return Err("noncanonical PQ archive batch".into());
        }
        let mut actions = Vec::new();
        let mut bodies = Vec::new();
        let multiple = batch.actions.len() > 1;
        for action in batch.actions {
            if let ShieldedAction::PqPaymentV1(p) = action {
                let digest = p.digest();
                let reference = serde_json::json!({"pq_body_v1":digest});
                // Charge the full single-payment reference and batch metadata to each
                // payment. Mixed batches also allocate one action separator per payment.
                let framed = Self::pq_archived_payment_bytes(
                    &self.batch_id,
                    &self.payload_hash,
                    batch.atomic,
                    multiple,
                    &reference,
                    p.bytes().len(),
                )?;
                pq_payment::checked_archive_size(framed, storage_framing)?;
                actions.push(reference);
                bodies.push((digest, p));
            } else {
                actions.push(serde_json::to_value(action).map_err(|e| e.to_string())?);
            }
        }
        let mut entry = self.clone();
        entry.payload_json = format!(
            "{}{}",
            Self::PQ_REFERENCE_PREFIX,
            serde_json::json!([batch.atomic, actions])
        );
        Ok((entry, bodies))
    }

    pub fn expand_pq(
        &mut self,
        mut load: impl FnMut(&str) -> Result<pq_payment::PqPayment, String>,
    ) -> Result<(), String> {
        let Some(raw) = self.payload_json.strip_prefix(Self::PQ_REFERENCE_PREFIX) else {
            return Ok(());
        };
        if self.batch_kind != "shielded" {
            return Err("invalid PQ archive kind".into());
        }
        let (atomic, refs): (bool, Vec<serde_json::Value>) =
            serde_json::from_str(raw).map_err(|e| e.to_string())?;
        let mut actions = Vec::new();
        for item in refs {
            if let Some(id) = item.get("pq_body_v1").and_then(|v| v.as_str()) {
                if item.as_object().unwrap().len() != 1
                    || validate_lower_hex_len("pq_body_v1", id, 96).is_err()
                {
                    return Err("invalid PQ body reference".into());
                }
                let body = load(id)?;
                if body.digest() != id {
                    return Err("PQ archive digest mismatch".into());
                }
                actions.push(ShieldedAction::PqPaymentV1(body));
            } else {
                let action = serde_json::from_value(item).map_err(|e| e.to_string())?;
                if matches!(action, ShieldedAction::PqPaymentV1(_)) {
                    return Err("inline PQ archive body".into());
                }
                actions.push(action);
            }
        }
        self.payload_json = serde_json::to_string(&ShieldedActionBatch {
            batch_id: self.batch_id.clone(),
            atomic,
            actions,
        })
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn account_envelope_schemes(_algorithm: &str) -> postfiat_crypto_provider::AllowedSchemes {
    account_operation_schemes(_algorithm, false)
}

fn account_operation_schemes(
    algorithm: &str,
    root_control: bool,
) -> postfiat_crypto_provider::AllowedSchemes {
    let scheme = if root_control {
        root_accounts::ROOT
    } else {
        root_accounts::everyday_scheme(algorithm).unwrap_or(root_accounts::EVERYDAY)
    };
    if cfg!(feature = "new-devnet-accounts")
        && scheme.is_built()
        && algorithm == scheme.algorithm_id()
    {
        return postfiat_crypto_provider::AllowedSchemes::new(scheme, &[])
            .expect("scheme is built");
    }
    postfiat_crypto_provider::AllowedSchemes::default()
}
