//! Option D post-quantum root + everyday account WASM bindings.
//!
//! Root identity: SLH-DSA-SHA2-256s (`pf<64-hex>` 32-byte RootAddress).
//! Everyday signer: ML-DSA-87 appointed via `AppointEverydayKey` (epoch 0 -> 1).

use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes};
use postfiat_rpc_sdk::root_accounts::{
    sign_control, sign_everyday_transaction_for_hash, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_rpc_sdk::TransferFeeQuoteSummary;
use postfiat_types::root_accounts::{ChainHash, RootAddress, EVERYDAY};
use postfiat_types::{
    AssetTransactionOperation, OfferTransactionOperation, PaymentMemo, SignedAssetTransaction,
    SignedOfferTransaction, SignedPaymentV2, SignedTransfer, UnsignedAssetTransaction,
    UnsignedOfferTransaction, UnsignedPaymentV2, UnsignedTransfer, ADDRESS_NAMESPACE,
    PAYMENT_V2_TRANSACTION_KIND, TRANSFER_TRANSACTION_KIND,
};
use serde::Deserialize;
use wasm_bindgen::prelude::*;

use crate::{check_wallet_fee, to_json_js_value};

fn parse_fixed_hex<const N: usize>(label: &str, hex_str: &str) -> Result<[u8; N], JsValue> {
    let bytes = hex_to_bytes(hex_str)
        .map_err(|e| JsValue::from_str(&format!("{label} hex decode: {e}")))?;
    bytes
        .try_into()
        .map_err(|_| JsValue::from_str(&format!("{label} must be {N} bytes")))
}

fn build_domain(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
) -> Result<Domain, JsValue> {
    let genesis = parse_fixed_hex::<48>("genesis_hash", genesis_hash_hex)?;
    let domain = Domain {
        chain_id: chain_id.to_string(),
        chain_hash: ChainHash::Sha3_384,
        genesis,
        protocol_version,
    };
    domain
        .validate()
        .map_err(|e| JsValue::from_str(&format!("domain validation: {e}")))?;
    Ok(domain)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RootTransferIntent {
    from: String,
    to: String,
    amount: u64,
}

#[derive(Debug, Deserialize)]
struct RootTransferFields {
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    from: String,
    to: String,
    amount: u64,
    fee: u64,
    sequence: u64,
}

#[derive(Debug, Deserialize)]
struct RootPaymentV2Fields {
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    from: String,
    to: String,
    amount: u64,
    fee: u64,
    sequence: u64,
    #[serde(default)]
    memos: Vec<PaymentMemo>,
}

#[derive(Debug, Deserialize)]
struct RootAssetFields {
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    source: String,
    fee: u64,
    sequence: u64,
    operation: AssetTransactionOperation,
}

#[derive(Debug, Deserialize)]
struct RootOfferFields {
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    source: String,
    fee: u64,
    sequence: u64,
    operation: OfferTransactionOperation,
}

/// Deterministically derive an Option D SLH-DSA-SHA2-256s root account + ML-DSA-87 everyday key
/// from 32-byte root entropy hex and 32-byte everyday seed hex.
#[wasm_bindgen]
pub fn root_wallet_keygen(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    root_entropy_hex: &str,
    everyday_seed_hex: &str,
) -> Result<JsValue, JsValue> {
    let domain = build_domain(chain_id, genesis_hash_hex, protocol_version)?;
    let root_entropy = parse_fixed_hex::<32>("root_entropy", root_entropy_hex)?;
    let everyday_seed = parse_fixed_hex::<32>("everyday_seed", everyday_seed_hex)?;

    let root = RootBackup::from_entropy(&domain, &root_entropy)
        .map_err(|e| JsValue::from_str(&format!("root keygen: {e}")))?;
    let everyday = EverydayBackup::from_seed(&everyday_seed)
        .map_err(|e| JsValue::from_str(&format!("everyday keygen: {e}")))?;

    let root_pk = root
        .public_key(&domain)
        .map_err(|e| JsValue::from_str(&format!("root public key: {e}")))?;
    let everyday_kp = everyday
        .restore()
        .map_err(|e| JsValue::from_str(&format!("everyday public key: {e}")))?;

    let root_backup_json = serde_json::to_string(&root)
        .map_err(|e| JsValue::from_str(&format!("serialize root backup: {e}")))?;
    let everyday_backup_json = serde_json::to_string(&everyday)
        .map_err(|e| JsValue::from_str(&format!("serialize everyday backup: {e}")))?;

    to_json_js_value(&serde_json::json!({
        "address": root.address.to_string(),
        "checksummed_address": root.address.checksummed(),
        "root_public_key_hex": bytes_to_hex(&root_pk),
        "everyday_public_key_hex": bytes_to_hex(&everyday_kp.public_key),
        "root_backup_json": root_backup_json,
        "everyday_backup_json": everyday_backup_json,
        "chain_id": chain_id,
    }))
}

/// Sign an initial `AppointEverydayKey` control transaction (sequence 1, epoch 0 -> 1)
/// using the SLH-DSA-SHA2-256s root key and ML-DSA-87 everyday consent.
#[wasm_bindgen]
pub fn root_wallet_appoint_everyday(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    root_backup_json: &str,
    everyday_backup_json: &str,
    fee: u64,
) -> Result<JsValue, JsValue> {
    check_wallet_fee(fee).map_err(|e| js_sys::Error::new(&e))?;
    let domain = build_domain(chain_id, genesis_hash_hex, protocol_version)?;
    let root: RootBackup = serde_json::from_str(root_backup_json)
        .map_err(|e| JsValue::from_str(&format!("root backup parse: {e}")))?;
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| JsValue::from_str(&format!("everyday backup parse: {e}")))?;

    let consent = everyday
        .consent(&domain, root.address, 0)
        .map_err(|e| JsValue::from_str(&format!("everyday consent: {e}")))?;
    let signed_bytes = sign_control(&root, &domain, Operation::Appoint(consent), 1, 0, fee)
        .map_err(|e| JsValue::from_str(&format!("root appoint sign: {e}")))?;
    let signed: SignedAssetTransaction = serde_json::from_slice(&signed_bytes)
        .map_err(|e| JsValue::from_str(&format!("signed appoint decode: {e}")))?;
    to_json_js_value(&signed)
}

/// Sign an Option D native PFT transfer from a fee quote and reviewed intent using the ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_transfer(
    everyday_backup_json: &str,
    key_epoch: u64,
    quote_json: &str,
    intent_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| JsValue::from_str(&format!("everyday backup parse: {e}")))?;
    let quote: TransferFeeQuoteSummary = serde_json::from_str(quote_json)
        .map_err(|e| JsValue::from_str(&format!("transfer quote parse: {e}")))?;
    let intent: RootTransferIntent = serde_json::from_str(intent_json)
        .map_err(|e| JsValue::from_str(&format!("transfer intent parse: {e}")))?;

    if intent.from != quote.from || intent.to != quote.to || intent.amount != quote.amount {
        return Err(JsValue::from_str(
            "transfer quote does not match the reviewed sender, recipient, and amount",
        ));
    }
    check_wallet_fee(quote.minimum_fee).map_err(|e| js_sys::Error::new(&e))?;

    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: quote.chain_id,
        genesis_hash: quote.genesis_hash,
        protocol_version: quote.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: quote.from,
        to: quote.to,
        amount: quote.amount,
        fee: quote.minimum_fee,
        sequence: quote.sequence,
    };
    let input = serde_json::to_vec(&unsigned)
        .map_err(|e| JsValue::from_str(&format!("unsigned transfer encode: {e}")))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        "transfer",
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| JsValue::from_str(&format!("everyday transfer sign: {e}")))?;
    let signed: SignedTransfer = serde_json::from_slice(&signed_bytes)
        .map_err(|e| JsValue::from_str(&format!("signed transfer decode: {e}")))?;
    to_json_js_value(&signed)
}

/// Sign an Option D transfer from explicit fields using the ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_transfer_fields(
    everyday_backup_json: &str,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| JsValue::from_str(&format!("everyday backup parse: {e}")))?;
    let fields: RootTransferFields = serde_json::from_str(fields_json)
        .map_err(|e| JsValue::from_str(&format!("transfer fields parse: {e}")))?;
    check_wallet_fee(fields.fee).map_err(|e| js_sys::Error::new(&e))?;

    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: fields.from,
        to: fields.to,
        amount: fields.amount,
        fee: fields.fee,
        sequence: fields.sequence,
    };
    let input = serde_json::to_vec(&unsigned)
        .map_err(|e| JsValue::from_str(&format!("unsigned transfer encode: {e}")))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        "transfer",
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| JsValue::from_str(&format!("everyday transfer sign: {e}")))?;
    let signed: SignedTransfer = serde_json::from_slice(&signed_bytes)
        .map_err(|e| JsValue::from_str(&format!("signed transfer decode: {e}")))?;
    to_json_js_value(&signed)
}

/// Sign an Option D PaymentV2 (with memos) from explicit fields using the ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_payment_v2(
    everyday_backup_json: &str,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| JsValue::from_str(&format!("everyday backup parse: {e}")))?;
    let fields: RootPaymentV2Fields = serde_json::from_str(fields_json)
        .map_err(|e| JsValue::from_str(&format!("payment fields parse: {e}")))?;
    check_wallet_fee(fields.fee).map_err(|e| js_sys::Error::new(&e))?;

    let unsigned = UnsignedPaymentV2 {
        everyday_intent: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: PAYMENT_V2_TRANSACTION_KIND.into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: fields.from,
        to: fields.to,
        amount: fields.amount,
        fee: fields.fee,
        sequence: fields.sequence,
        memos: fields.memos,
    };
    let input = serde_json::to_vec(&unsigned)
        .map_err(|e| JsValue::from_str(&format!("unsigned payment encode: {e}")))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        "payment",
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| JsValue::from_str(&format!("everyday payment sign: {e}")))?;
    let signed: SignedPaymentV2 = serde_json::from_slice(&signed_bytes)
        .map_err(|e| JsValue::from_str(&format!("signed payment decode: {e}")))?;
    to_json_js_value(&signed)
}

/// Sign an Option D asset transaction (e.g. TrustSet, AssetTransfer, bridge exit) using the ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_asset_fields(
    everyday_backup_json: &str,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| JsValue::from_str(&format!("everyday backup parse: {e}")))?;
    let fields: RootAssetFields = serde_json::from_str(fields_json)
        .map_err(|e| JsValue::from_str(&format!("asset fields parse: {e}")))?;
    check_wallet_fee(fields.fee).map_err(|e| js_sys::Error::new(&e))?;

    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: fields.operation.transaction_kind().into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        source: fields.source,
        fee: fields.fee,
        sequence: fields.sequence,
        operation: fields.operation,
    };
    let input = serde_json::to_vec(&unsigned)
        .map_err(|e| JsValue::from_str(&format!("unsigned asset encode: {e}")))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        "asset",
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| JsValue::from_str(&format!("everyday asset sign: {e}")))?;
    let signed: SignedAssetTransaction = serde_json::from_slice(&signed_bytes)
        .map_err(|e| JsValue::from_str(&format!("signed asset decode: {e}")))?;
    to_json_js_value(&signed)
}

/// Sign an Option D offer transaction using the ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_offer_fields(
    everyday_backup_json: &str,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| JsValue::from_str(&format!("everyday backup parse: {e}")))?;
    let fields: RootOfferFields = serde_json::from_str(fields_json)
        .map_err(|e| JsValue::from_str(&format!("offer fields parse: {e}")))?;
    check_wallet_fee(fields.fee).map_err(|e| js_sys::Error::new(&e))?;

    let unsigned = UnsignedOfferTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: fields.operation.transaction_kind().into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        source: fields.source,
        fee: fields.fee,
        sequence: fields.sequence,
        operation: fields.operation,
    };
    let input = serde_json::to_vec(&unsigned)
        .map_err(|e| JsValue::from_str(&format!("unsigned offer encode: {e}")))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        "offer",
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| JsValue::from_str(&format!("everyday offer sign: {e}")))?;
    let signed: SignedOfferTransaction = serde_json::from_slice(&signed_bytes)
        .map_err(|e| JsValue::from_str(&format!("signed offer decode: {e}")))?;
    to_json_js_value(&signed)
}

/// Generic escape hatch: sign any Option D everyday transaction family from unsigned JSON.
#[wasm_bindgen]
pub fn root_wallet_sign_everyday_tx(
    everyday_backup_json: &str,
    key_epoch: u64,
    family: &str,
    unsigned_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| JsValue::from_str(&format!("everyday backup parse: {e}")))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        family,
        unsigned_json.as_bytes(),
        ChainHash::Sha3_384,
    )
    .map_err(|e| JsValue::from_str(&format!("everyday {family} sign: {e}")))?;
    let value: serde_json::Value = serde_json::from_slice(&signed_bytes)
        .map_err(|e| JsValue::from_str(&format!("signed {family} decode: {e}")))?;
    to_json_js_value(&value)
}

/// Validate a 32-byte Option D `pf<64-hex>` address (lowercase or checksummed).
#[wasm_bindgen]
pub fn root_address_is_valid(address: &str) -> bool {
    address.parse::<RootAddress>().is_ok()
}
