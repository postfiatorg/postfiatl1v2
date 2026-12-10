//! PostFiat L1 WASM wallet core — keygen, signing, address derivation for browser use.
//!
//! All cryptographic operations happen client-side. No keys leave the browser.

use wasm_bindgen::prelude::*;

mod b23_signing;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod b23_signing_tests;
pub mod identity_signing;
pub mod nft_signing;
pub mod pillar78_builders;
#[cfg(feature = "new-devnet-accounts")]
pub mod root_account_signing;
pub mod unified_kdf;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod w3_signing_tests;

use postfiat_crypto_provider::{bytes_to_hex, ml_dsa_65_sign_with_context, ML_DSA_65_ALGORITHM};
use postfiat_rpc_sdk::{
    derive_wallet_key_pair, validate_owned_certificate_domain_for_wallet,
    wallet_backup_from_master_seed, wallet_fastpay_transfer_certificate_digest_v3,
    wallet_fastpay_transfer_lock_id_v1, wallet_fastpay_unwrap_certificate_digest_v3,
    wallet_fastpay_unwrap_lock_id_v1, wallet_identity_from_backup,
    wallet_sign_owned_deposit as sdk_wallet_sign_owned_deposit,
    wallet_sign_owned_transfer_order_v3, wallet_sign_owned_unwrap_order_v3,
    wallet_sign_payment_v2_from_fields, wallet_sign_transfer_from_fields,
    wallet_verify_fastpay_apply_ack_v1, RpcRequest, RpcResponse, TransferFeeQuoteSummary,
    WalletBackupFile, WalletSignPaymentV2Fields, WalletSignTransferFields,
};
use postfiat_types::{
    FastPayApplyAckV1, FastPayRecoveryCapabilitiesV1, OwnedCertificateDomain, OwnedDepositV1,
    OwnedTransferCertificateV3, OwnedTransferOrder, OwnedTransferOrderV3, OwnedUnwrapCertificateV3,
    OwnedUnwrapOrder, OwnedUnwrapOrderV3, PftlUniswapMintPacketV2,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const PFTL_SWAP_INTENT_SCHEMA_V1: &str = "postfiat.pftl_swap.intent.v1";
const PFTL_SWAP_SIGNED_INTENT_SCHEMA_V1: &str = "postfiat.pftl_swap.signed_intent.v1";
const PFTL_SWAP_INTENT_SIGNATURE_CONTEXT_V1: &[u8] = b"postfiat.pftl_swap.intent.v1";

fn check_wallet_fee(fee: u64) -> Result<(), String> {
    postfiat_rpc_sdk::WalletFeeLimit::default()
        .check(fee)
        .map_err(|error| error.to_string())
}

fn check_quoted_wallet_fee(response: &RpcResponse) -> Result<(), String> {
    let fee = response
        .result
        .as_ref()
        .and_then(|result| result.get("minimum_fee"))
        .and_then(serde_json::Value::as_u64)
        .ok_or("Missing or invalid minimum_fee")?;
    check_wallet_fee(fee)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserTransferIntent {
    from: String,
    to: String,
    amount: u64,
}

impl BrowserTransferIntent {
    fn matches_quote(&self, wallet_address: &str, quote: &TransferFeeQuoteSummary) -> bool {
        self.from == wallet_address
            && quote.from == self.from
            && quote.to == self.to
            && quote.amount == self.amount
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct BrowserPftlSwapIntentV1 {
    schema: String,
    chain_id: String,
    genesis_hash: String,
    protocol_version: u32,
    principal: String,
    controlled_wallet_id: String,
    route_id: String,
    direction: String,
    output_mode: String,
    input_reference: String,
    input_amount_atoms: u64,
    minimum_output_amount_atoms: u64,
    maximum_fee_atoms: u64,
    quote_id: String,
    pricing_nav_epoch: u64,
    policy_hash: String,
    expiry_height: u64,
    idempotency_key: String,
}

fn browser_pftl_swap_bounded_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn browser_pftl_swap_bounded_reference(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}

fn browser_pftl_swap_idempotency_key(value: &str) -> bool {
    browser_pftl_swap_bounded_id(value)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn browser_pftl_swap_lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl BrowserPftlSwapIntentV1 {
    fn validate(&self, backup: &WalletBackupFile, wallet_address: &str) -> Result<(), String> {
        check_wallet_fee(self.maximum_fee_atoms)?;
        let valid = self.schema == PFTL_SWAP_INTENT_SCHEMA_V1
            && self.chain_id == backup.chain_id
            && browser_pftl_swap_bounded_id(&self.chain_id)
            && browser_pftl_swap_lower_hex(&self.genesis_hash, 96)
            && self.protocol_version > 0
            && self.principal == wallet_address
            && self.controlled_wallet_id == wallet_address
            && browser_pftl_swap_bounded_id(&self.route_id)
            && matches!(self.direction.as_str(), "issue" | "redeem")
            && matches!(self.output_mode.as_str(), "private" | "transparent")
            && browser_pftl_swap_bounded_reference(&self.input_reference)
            && self.input_amount_atoms > 0
            && self.minimum_output_amount_atoms > 0
            && self.maximum_fee_atoms > 0
            && browser_pftl_swap_lower_hex(&self.quote_id, 96)
            && browser_pftl_swap_lower_hex(&self.policy_hash, 96)
            && self.expiry_height > 0
            && browser_pftl_swap_idempotency_key(&self.idempotency_key);
        if !valid {
            return Err(
                "PFTL private-primary intent failed the browser custody-boundary checks"
                    .to_string(),
            );
        }
        Ok(())
    }
}

const MAX_SAFE_JS_INTEGER_U64: u64 = 9_007_199_254_740_991;
const MAX_SAFE_JS_INTEGER_I64: i64 = 9_007_199_254_740_991;

fn serde_value_to_js_lossless(value: &serde_json::Value) -> Result<JsValue, JsValue> {
    match value {
        serde_json::Value::Null => Ok(JsValue::NULL),
        serde_json::Value::Bool(flag) => Ok(JsValue::from_bool(*flag)),
        serde_json::Value::Number(number) => {
            if let Some(unsigned) = number.as_u64() {
                if unsigned <= MAX_SAFE_JS_INTEGER_U64 {
                    Ok(JsValue::from_f64(unsigned as f64))
                } else {
                    Ok(JsValue::from(unsigned))
                }
            } else if let Some(signed) = number.as_i64() {
                if (-MAX_SAFE_JS_INTEGER_I64..=MAX_SAFE_JS_INTEGER_I64).contains(&signed) {
                    Ok(JsValue::from_f64(signed as f64))
                } else {
                    Ok(JsValue::from(signed))
                }
            } else if let Some(float) = number.as_f64() {
                Ok(JsValue::from_f64(float))
            } else {
                Err(JsValue::from_str("js convert: unsupported JSON number"))
            }
        }
        serde_json::Value::String(text) => Ok(JsValue::from_str(text)),
        serde_json::Value::Array(items) => {
            let array = js_sys::Array::new_with_length(items.len() as u32);
            for (index, item) in items.iter().enumerate() {
                array.set(index as u32, serde_value_to_js_lossless(item)?);
            }
            Ok(array.into())
        }
        serde_json::Value::Object(entries) => {
            let object = js_sys::Object::new();
            for (key, entry) in entries {
                let js_val = serde_value_to_js_lossless(entry)?;
                let descriptor = js_sys::Object::new();
                for (attr_key, attr_val) in [
                    ("value", js_val),
                    ("writable", JsValue::TRUE),
                    ("enumerable", JsValue::TRUE),
                    ("configurable", JsValue::TRUE),
                ] {
                    let set_ok =
                        js_sys::Reflect::set(&descriptor, &JsValue::from_str(attr_key), &attr_val)
                            .map_err(|e| {
                                let detail = e
                                    .as_string()
                                    .unwrap_or_else(|| "descriptor set failed".to_string());
                                JsValue::from_str(&format!("js convert: {detail}"))
                            })?;
                    if !set_ok {
                        return Err(JsValue::from_str("js convert: descriptor set failed"));
                    }
                }
                let defined =
                    js_sys::Reflect::define_property(&object, &JsValue::from_str(key), &descriptor)
                        .map_err(|e| {
                            let detail = e
                                .as_string()
                                .unwrap_or_else(|| "property define failed".to_string());
                            JsValue::from_str(&format!("js convert: {detail}"))
                        })?;
                if !defined {
                    return Err(JsValue::from_str("js convert: property define failed"));
                }
            }
            Ok(object.into())
        }
    }
}

fn to_json_js_value<T: Serialize>(value: &T) -> Result<JsValue, JsValue> {
    let json_value =
        serde_json::to_value(value).map_err(|e| JsValue::from_str(&format!("serialize: {e}")))?;
    serde_value_to_js_lossless(&json_value)
}

/// Fill and validate a proof-bound PFTL -> Ethereum mint packet locally.
///
/// The policy commitment and EVM digest are consensus-critical. Computing both
/// in the same Rust implementation used by validators avoids a browser-side
/// ABI reimplementation while keeping the reviewed destination/amount fields
/// inside the wallet custody boundary.
#[wasm_bindgen]
pub fn wallet_prepare_pftl_uniswap_mint_packet(
    policy_hash: &str,
    packet_json: &str,
) -> Result<JsValue, JsValue> {
    let mut packet: PftlUniswapMintPacketV2 = serde_json::from_str(packet_json)
        .map_err(|e| JsValue::from_str(&format!("mint packet parse: {e}")))?;
    packet.policy_hash_commitment =
        postfiat_types::pftl_uniswap_keccak_commitment48("pftl_uniswap_policy_hash", policy_hash)
            .map_err(|e| JsValue::from_str(&format!("policy commitment: {e}")))?;
    packet
        .validate()
        .map_err(|e| JsValue::from_str(&format!("mint packet validation: {e}")))?;
    let packet_digest = packet
        .evm_digest()
        .map_err(|e| JsValue::from_str(&format!("mint packet digest: {e}")))?;
    to_json_js_value(&serde_json::json!({
        "schema": "postfiat-wallet-pftl-uniswap-mint-packet-v1",
        "packet": packet,
        "packet_digest": packet_digest,
    }))
}

/// Generate a wallet backup and identity from a master seed.
///
/// Returns a JS object: { address, public_key_hex, backup_json }
#[wasm_bindgen]
pub fn wallet_keygen(
    chain_id: &str,
    master_seed_hex: String,
    account_index: u32,
) -> Result<JsValue, JsValue> {
    let master_seed_hex = Zeroizing::new(master_seed_hex);
    let backup = wallet_backup_from_master_seed(chain_id, &master_seed_hex, account_index)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    let identity =
        wallet_identity_from_backup(&backup).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let backup_json = Zeroizing::new(
        serde_json::to_string(&backup).map_err(|e| JsValue::from_str(&e.to_string()))?,
    );

    let result = js_sys::Object::new();
    js_sys::Reflect::set(&result, &"address".into(), &identity.address.clone().into())
        .map_err(|_| JsValue::from_str("reflect set failed"))?;
    js_sys::Reflect::set(
        &result,
        &"public_key_hex".into(),
        &identity.public_key_hex.clone().into(),
    )
    .map_err(|_| JsValue::from_str("reflect set failed"))?;
    js_sys::Reflect::set(
        &result,
        &"backup_json".into(),
        &JsValue::from_str(&backup_json),
    )
    .map_err(|_| JsValue::from_str("reflect set failed"))?;
    Ok(result.into())
}

/// Derive only the address from a master seed (no full keygen output).
#[wasm_bindgen]
pub fn wallet_address_from_seed(
    chain_id: &str,
    master_seed_hex: String,
    account_index: u32,
) -> Result<String, JsValue> {
    let master_seed_hex = Zeroizing::new(master_seed_hex);
    let backup = wallet_backup_from_master_seed(chain_id, &master_seed_hex, account_index)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    let identity =
        wallet_identity_from_backup(&backup).map_err(|e| JsValue::from_str(&e.to_string()))?;
    Ok(identity.address)
}

/// Sign one bounded resident private-primary issue or redeem intent locally.
///
/// The browser submits only the public intent, ML-DSA public key, and
/// domain-separated signature. The wallet backup and derived private key stay
/// inside WASM memory.
#[wasm_bindgen]
pub fn wallet_sign_pftl_swap_intent(
    backup_json: String,
    intent_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let intent: BrowserPftlSwapIntentV1 = serde_json::from_str(intent_json)
        .map_err(|error| JsValue::from_str(&format!("PFTL swap intent parse: {error}")))?;
    let identity = wallet_identity_from_backup(&backup)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    intent
        .validate(&backup, &identity.address)
        .map_err(|error| JsValue::from_str(&error))?;
    let key_pair =
        derive_wallet_key_pair(&backup).map_err(|error| JsValue::from_str(&error.to_string()))?;
    let signing_bytes = serde_json::to_vec(&intent)
        .map_err(|error| JsValue::from_str(&format!("PFTL swap intent serialize: {error}")))?;
    let signature = ml_dsa_65_sign_with_context(
        &key_pair.private_key,
        &signing_bytes,
        PFTL_SWAP_INTENT_SIGNATURE_CONTEXT_V1,
    )
    .map_err(|error| JsValue::from_str(&error.to_string()))?;
    to_json_js_value(&serde_json::json!({
        "schema": PFTL_SWAP_SIGNED_INTENT_SCHEMA_V1,
        "intent": intent,
        "algorithm_id": ML_DSA_65_ALGORITHM,
        "public_key_hex": identity.public_key_hex,
        "signature_hex": bytes_to_hex(&signature),
    }))
}

/// Sign transfer fields from an RPC quote only when they match the exact
/// locally reviewed sender, recipient, and amount.
///
/// backup_json: WalletBackupFile as JSON string
/// quote_json: TransferFeeQuoteSummary as JSON string
/// intent_json: closed object with the reviewed `from`, `to`, and `amount`
/// Returns: SignedTransfer as JS object
#[wasm_bindgen]
pub fn wallet_sign_transfer(
    backup_json: String,
    quote_json: Option<String>,
    intent_json: Option<String>,
) -> Result<JsValue, JsValue> {
    let backup_json = Zeroizing::new(backup_json);
    let (Some(quote_json), Some(intent_json)) = (quote_json, intent_json) else {
        return Err(JsValue::from_str(
            "transfer quote and intent must be valid JSON",
        ));
    };
    let backup: WalletBackupFile = serde_json::from_str(&backup_json)
        .map_err(|e| JsValue::from_str(&format!("backup parse: {e}")))?;
    let quote: TransferFeeQuoteSummary = serde_json::from_str(&quote_json).map_err(|e| {
        JsValue::from_str(&format!(
            "transfer quote and intent must be valid JSON: {e}"
        ))
    })?;
    let intent: BrowserTransferIntent = serde_json::from_str(&intent_json).map_err(|e| {
        JsValue::from_str(&format!(
            "transfer quote and intent must be valid JSON: {e}"
        ))
    })?;

    let identity =
        wallet_identity_from_backup(&backup).map_err(|e| JsValue::from_str(&e.to_string()))?;
    if !intent.matches_quote(&identity.address, &quote) {
        return Err(JsValue::from_str(
            "transfer quote does not match the reviewed sender, recipient, and amount",
        ));
    }
    check_wallet_fee(quote.minimum_fee).map_err(|e| js_sys::Error::new(&e))?;
    let signed = wallet_sign_transfer_from_fields(
        &backup,
        WalletSignTransferFields {
            chain_id: quote.chain_id,
            genesis_hash: quote.genesis_hash,
            protocol_version: quote.protocol_version,
            to: quote.to,
            amount: quote.amount,
            fee: quote.minimum_fee,
            sequence: quote.sequence,
        },
    )
    .map_err(|e| JsValue::from_str(&e.to_string()))?;

    to_json_js_value(&signed)
}

/// Sign a transfer from explicit fields (no quote needed).
///
/// backup_json: WalletBackupFile as JSON string
/// fields_json: WalletSignTransferFields as JSON string
/// Returns: SignedTransfer as JS object
#[wasm_bindgen]
pub fn wallet_sign_transfer_fields(
    backup_json: String,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let fields: WalletSignTransferFields = serde_json::from_str(fields_json)
        .map_err(|e| JsValue::from_str(&format!("fields parse: {e}")))?;

    check_wallet_fee(fields.fee).map_err(|e| js_sys::Error::new(&e))?;
    let signed = wallet_sign_transfer_from_fields(&backup, fields)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    to_json_js_value(&signed)
}

/// Sign a payment v2 (transfer with memos).
///
/// backup_json: WalletBackupFile as JSON string
/// fields_json: WalletSignPaymentV2Fields as JSON string
/// Returns: SignedPaymentV2 as JS object
#[wasm_bindgen]
pub fn wallet_sign_payment_v2(backup_json: String, fields_json: &str) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let fields: WalletSignPaymentV2Fields = serde_json::from_str(fields_json)
        .map_err(|e| JsValue::from_str(&format!("fields parse: {e}")))?;

    check_wallet_fee(fields.fee).map_err(|e| js_sys::Error::new(&e))?;
    let signed = wallet_sign_payment_v2_from_fields(&backup, fields)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    to_json_js_value(&signed)
}

/// Sign an account-to-FastPay deposit locally and return the consensus primary
/// transaction. The wallet backup never crosses the browser boundary.
#[wasm_bindgen]
pub fn wallet_sign_owned_deposit(
    backup_json: String,
    deposit_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let deposit: OwnedDepositV1 = serde_json::from_str(deposit_json)
        .map_err(|e| JsValue::from_str(&format!("owned deposit parse: {e}")))?;
    let transaction = sdk_wallet_sign_owned_deposit(&backup, deposit)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    to_json_js_value(&transaction)
}

/// Sign an asset transaction using a fee quote from the RPC server, only when
/// the quote matches the `asset_fee_quote` request the caller sent.
///
/// backup_json: WalletBackupFile as JSON string
/// quote_json: raw RPC response JSON string containing AssetFeeQuoteSummary
/// request_json: the asset_fee_quote RPC request the caller sent, as a JSON string
/// Returns: SignedAssetTransaction as JS object
#[wasm_bindgen]
pub fn wallet_sign_asset_transaction(
    backup_json: String,
    quote_json: &str,
    request_json: &str,
) -> Result<JsValue, JsValue> {
    let backup_json = Zeroizing::new(backup_json);
    let signed = b23_signing::sign_asset_quote_for_browser(&backup_json, quote_json, request_json)
        .map_err(|error| js_sys::Error::new(&error))?;
    to_json_js_value(&signed)
}

/// Sign an asset transaction from explicit fields (no quote needed).
///
/// backup_json: WalletBackupFile as JSON string
/// fields_json: WalletSignAssetTransactionFields as JSON string
/// Returns: SignedAssetTransaction as JS object
#[wasm_bindgen]
pub fn wallet_sign_asset_transaction_fields(
    backup_json: String,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let signed = b23_signing::sign_asset_fields_for_browser(&backup, fields_json)
        .map_err(|error| js_sys::Error::new(&error))?;
    to_json_js_value(&signed)
}

/// Sign an escrow transaction using a fee quote from the RPC server, only when
/// the quote matches the `escrow_fee_quote` request the caller sent.
///
/// backup_json: WalletBackupFile as JSON string
/// quote_json: raw RPC response JSON string containing EscrowFeeQuoteSummary
/// request_json: the escrow_fee_quote RPC request the caller sent, as a JSON string
/// Returns: SignedEscrowTransaction as JS object
#[wasm_bindgen]
pub fn wallet_sign_escrow_transaction(
    backup_json: String,
    quote_json: &str,
    request_json: &str,
) -> Result<JsValue, JsValue> {
    let backup_json = Zeroizing::new(backup_json);
    let signed = b23_signing::sign_escrow_quote_for_browser(&backup_json, quote_json, request_json)
        .map_err(|error| js_sys::Error::new(&error))?;
    to_json_js_value(&signed)
}

/// Sign an escrow transaction from explicit fields (no quote needed).
///
/// backup_json: WalletBackupFile as JSON string
/// fields_json: WalletSignEscrowTransactionFields as JSON string
/// Returns: SignedEscrowTransaction as JS object
#[wasm_bindgen]
pub fn wallet_sign_escrow_transaction_fields(
    backup_json: String,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let signed = b23_signing::sign_escrow_fields_for_browser(&backup, fields_json)
        .map_err(|error| js_sys::Error::new(&error))?;
    to_json_js_value(&signed)
}

/// Sign an offer transaction using a fee quote from the RPC server, only when
/// the quote is for the request the caller sent.
///
/// backup_json: WalletBackupFile as JSON string
/// quote_json: raw RPC response JSON string containing OfferFeeQuoteSummary
/// request_json: the offer_fee_quote request the caller sent, as a JSON string.
///   It is a required argument, so the TypeScript declaration has it as a
///   required string. Without it nothing is signed: on its own a quote lets the
///   node choose the terms of an offer, and the offer a cancellation cancels.
/// Returns: SignedOfferTransaction as JS object
#[wasm_bindgen]
pub fn wallet_sign_offer_transaction(
    backup_json: String,
    quote_json: &str,
    request_json: &str,
) -> Result<JsValue, JsValue> {
    let backup_json = Zeroizing::new(backup_json);
    let envelope =
        b23_signing::sign_offer_quote_for_browser(&backup_json, quote_json, request_json)
            .map_err(|error| js_sys::Error::new(&error))?;
    to_json_js_value(&envelope)
}

/// Sign an offer transaction from explicit fields (no quote needed).
///
/// backup_json: WalletBackupFile as JSON string
/// fields_json: WalletSignOfferTransactionFields as JSON string
/// Returns: SignedOfferTransaction as JS object
#[wasm_bindgen]
pub fn wallet_sign_offer_transaction_fields(
    backup_json: String,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let envelope = b23_signing::sign_offer_fields_for_browser(&backup, fields_json)
        .map_err(|e| js_sys::Error::new(&e))?;
    to_json_js_value(&envelope)
}

/// Sign a FastPay owned-transfer order with the wallet owner's key.
///
/// backup_json: WalletBackupFile as JSON string
/// order_json: OwnedTransferOrder as JSON string
/// Returns: JS object { owner_pubkey_hex, owner_signature_hex, order }
#[wasm_bindgen]
pub fn wallet_sign_owned_transfer(
    backup_json: String,
    order_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let order: OwnedTransferOrder = serde_json::from_str(order_json)
        .map_err(|e| JsValue::from_str(&format!("order parse: {e}")))?;
    check_wallet_fee(order.fee).map_err(|error| js_sys::Error::new(&error))?;
    validate_owned_certificate_domain_for_wallet(&backup, &order.domain)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let key_pair =
        derive_wallet_key_pair(&backup).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let owner_pubkey_hex = bytes_to_hex(&key_pair.public_key);

    // Compute canonical signing bytes (same logic as execution::owned_transfer_signing_bytes)
    let signing_bytes = owned_transfer_signing_bytes(&order);

    // Sign with ML-DSA-65 using the owned-transfer context
    const OWNED_TRANSFER_CONTEXT: &[u8] = b"postfiat-l1-v2/owned-transfer/v2";
    let signature = ml_dsa_65_sign_with_context(
        &key_pair.private_key,
        &signing_bytes,
        OWNED_TRANSFER_CONTEXT,
    )
    .map_err(|e| JsValue::from_str(&format!("sign failed: {e}")))?;

    let owner_signature_hex = bytes_to_hex(&signature);

    let result = js_sys::Object::new();
    js_sys::Reflect::set(
        &result,
        &"owner_pubkey_hex".into(),
        &owner_pubkey_hex.clone().into(),
    )
    .map_err(|_| JsValue::from_str("reflect set failed"))?;
    js_sys::Reflect::set(
        &result,
        &"owner_signature_hex".into(),
        &owner_signature_hex.clone().into(),
    )
    .map_err(|_| JsValue::from_str("reflect set failed"))?;
    js_sys::Reflect::set(&result, &"order".into(), &order_json.into())
        .map_err(|_| JsValue::from_str("reflect set failed"))?;
    Ok(result.into())
}

/// Sign a FastPay owned-unwrap order with the wallet owner's key.
///
/// backup_json: WalletBackupFile as JSON string
/// order_json: OwnedUnwrapOrder as JSON string
/// Returns: JS object { owner_pubkey_hex, owner_signature_hex, order }
#[wasm_bindgen]
pub fn wallet_sign_owned_unwrap(backup_json: String, order_json: &str) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let order: OwnedUnwrapOrder = serde_json::from_str(order_json)
        .map_err(|e| JsValue::from_str(&format!("order parse: {e}")))?;
    check_wallet_fee(order.fee).map_err(|error| js_sys::Error::new(&error))?;
    validate_owned_certificate_domain_for_wallet(&backup, &order.domain)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    let key_pair =
        derive_wallet_key_pair(&backup).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let owner_pubkey_hex = bytes_to_hex(&key_pair.public_key);
    let signing_bytes = owned_unwrap_signing_bytes(&order);

    const OWNED_UNWRAP_CONTEXT: &[u8] = b"postfiat-l1-v2/owned-unwrap/v2";
    let signature =
        ml_dsa_65_sign_with_context(&key_pair.private_key, &signing_bytes, OWNED_UNWRAP_CONTEXT)
            .map_err(|e| JsValue::from_str(&format!("sign failed: {e}")))?;

    let owner_signature_hex = bytes_to_hex(&signature);
    let result = js_sys::Object::new();
    js_sys::Reflect::set(
        &result,
        &"owner_pubkey_hex".into(),
        &owner_pubkey_hex.clone().into(),
    )
    .map_err(|_| JsValue::from_str("reflect set failed"))?;
    js_sys::Reflect::set(
        &result,
        &"owner_signature_hex".into(),
        &owner_signature_hex.clone().into(),
    )
    .map_err(|_| JsValue::from_str("reflect set failed"))?;
    js_sys::Reflect::set(&result, &"order".into(), &order_json.into())
        .map_err(|_| JsValue::from_str("reflect set failed"))?;
    Ok(result.into())
}

/// Identify the locally signed envelope using the node's canonical transaction ID.
#[wasm_bindgen]
pub fn wallet_transaction_id(kind: &str, signed_json: &str) -> Result<String, JsValue> {
    let id = match kind {
        "transfer" => {
            serde_json::from_str(signed_json).map(|tx| postfiat_execution::transfer_tx_id(&tx))
        }
        "payment_v2" => {
            serde_json::from_str(signed_json).map(|tx| postfiat_execution::payment_v2_tx_id(&tx))
        }
        "asset" => serde_json::from_str(signed_json)
            .map(|tx| postfiat_execution::asset_transaction_tx_id(&tx)),
        "escrow" => serde_json::from_str(signed_json)
            .map(|tx| postfiat_execution::escrow_transaction_tx_id(&tx)),
        "offer" => serde_json::from_str(signed_json)
            .map(|tx| postfiat_execution::offer_transaction_tx_id(&tx)),
        "fastlane_primary" => {
            let tx: postfiat_types::FastLanePrimaryTransactionV1 =
                serde_json::from_str(signed_json)
                    .map_err(|_| js_sys::Error::new("Invalid FastLane transaction"))?;
            return tx
                .tx_id()
                .map(|id| bytes_to_hex(&id.0))
                .map_err(|_| js_sys::Error::new("Invalid FastLane transaction ID").into());
        }
        _ => return Err(js_sys::Error::new("Unknown signed transaction kind").into()),
    };
    id.map_err(|_| js_sys::Error::new("Invalid signed transaction").into())
}

/// Sign a recovery-safe FastPay v3 transfer against the exact live capability
/// returned by `owned_recovery_capabilities`.
#[wasm_bindgen]
pub fn wallet_sign_owned_transfer_v3(
    backup_json: String,
    order_json: &str,
    capabilities_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let order: OwnedTransferOrderV3 = serde_json::from_str(order_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay v3 order parse: {error}")))?;
    let capabilities: FastPayRecoveryCapabilitiesV1 = serde_json::from_str(capabilities_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay capabilities parse: {error}")))?;
    let signed = wallet_sign_owned_transfer_order_v3(&backup, order, &capabilities)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    to_json_js_value(&signed)
}

/// Sign a recovery-safe FastPay v3 unwrap against the exact live capability.
#[wasm_bindgen]
pub fn wallet_sign_owned_unwrap_v3(
    backup_json: String,
    order_json: &str,
    capabilities_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let order: OwnedUnwrapOrderV3 = serde_json::from_str(order_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay v3 unwrap parse: {error}")))?;
    let capabilities: FastPayRecoveryCapabilitiesV1 = serde_json::from_str(capabilities_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay capabilities parse: {error}")))?;
    let signed = wallet_sign_owned_unwrap_order_v3(&backup, order, &capabilities)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    to_json_js_value(&signed)
}

#[wasm_bindgen]
pub fn wallet_fastpay_transfer_lock_id(order_json: &str) -> Result<String, JsValue> {
    let order: OwnedTransferOrderV3 = serde_json::from_str(order_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay v3 order parse: {error}")))?;
    Ok(wallet_fastpay_transfer_lock_id_v1(&order))
}

#[wasm_bindgen]
pub fn wallet_fastpay_unwrap_lock_id(order_json: &str) -> Result<String, JsValue> {
    let order: OwnedUnwrapOrderV3 = serde_json::from_str(order_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay v3 unwrap parse: {error}")))?;
    Ok(wallet_fastpay_unwrap_lock_id_v1(&order))
}

#[wasm_bindgen]
pub fn wallet_fastpay_transfer_certificate_digest(
    certificate_json: &str,
) -> Result<String, JsValue> {
    let certificate: OwnedTransferCertificateV3 = serde_json::from_str(certificate_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay v3 certificate parse: {error}")))?;
    wallet_fastpay_transfer_certificate_digest_v3(&certificate)
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

#[wasm_bindgen]
pub fn wallet_fastpay_unwrap_certificate_digest(certificate_json: &str) -> Result<String, JsValue> {
    let certificate: OwnedUnwrapCertificateV3 = serde_json::from_str(certificate_json)
        .map_err(|error| JsValue::from_str(&format!("FastPay v3 certificate parse: {error}")))?;
    wallet_fastpay_unwrap_certificate_digest_v3(&certificate)
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

#[wasm_bindgen]
pub fn wallet_verify_fastpay_apply_ack(
    acknowledgement_json: &str,
    validator_public_key_hex: &str,
) -> Result<bool, JsValue> {
    let acknowledgement: FastPayApplyAckV1 =
        serde_json::from_str(acknowledgement_json).map_err(|error| {
            JsValue::from_str(&format!("FastPay apply acknowledgement parse: {error}"))
        })?;
    wallet_verify_fastpay_apply_ack_v1(&acknowledgement, validator_public_key_hex)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    Ok(true)
}

/// Verify collected witnesses and serialize the quorum filing in the form
/// the chain takes at its next block: compact (tags 9 and 10, compact limits)
/// once `fastpay_compact_recovery_activation_height` is reached at
/// `block_height + 1`, else tags 6 and 7. `chain_json` is node status:
/// `{"block_height": H, "fastpay_compact_recovery_activation_height": A}`.
/// A compact filing is built directly, so the tag 6/7 limits never apply to
/// it.
#[cfg(feature = "new-devnet-accounts")]
#[wasm_bindgen]
pub fn wallet_build_fastpay_recovery_filing(
    committee_json: &str,
    transaction_json: &str,
    chain_json: &str,
) -> Result<String, JsValue> {
    build_fastpay_recovery_filing_for_chain(committee_json, transaction_json, chain_json)
        .map_err(|error| JsValue::from_str(&error))
}

#[cfg(feature = "new-devnet-accounts")]
fn build_fastpay_recovery_filing_for_chain(
    committee_json: &str,
    transaction_json: &str,
    chain_json: &str,
) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct Chain {
        block_height: u64,
        #[serde(default)]
        fastpay_compact_recovery_activation_height: Option<u64>,
    }
    let parse = |error: serde_json::Error| error.to_string();
    let committee = serde_json::from_str(committee_json).map_err(parse)?;
    let transaction: postfiat_types::FastLanePrimaryTransactionV1 =
        serde_json::from_str(transaction_json).map_err(parse)?;
    let chain: Chain = serde_json::from_str(chain_json).map_err(parse)?;
    let next_height = chain
        .block_height
        .checked_add(1)
        .ok_or("block height overflow")?;
    let compact = postfiat_types::FastPayProfileRules::at(
        chain.fastpay_compact_recovery_activation_height,
        next_height,
    )
    .compact_filings();
    let filing = postfiat_rpc_sdk::build_fastpay_recovery_filing_in_form(
        &committee,
        transaction.operation,
        compact,
    )?;
    serde_json::to_string(&filing).map_err(parse)
}

/// The compact form of a FastPay recovery filing (a compact filing is
/// returned unchanged). Wallets submit this form only for root-profile orders
/// on a chain whose `fastpay_compact_recovery_activation_height` is reached.
/// It takes a filing that already keeps a quorum of votes (or attestations),
/// such as a confirmation of a revealed order; a filing above the byte limit is
/// refused, never trimmed here.
#[wasm_bindgen]
pub fn wallet_compact_fastpay_recovery_filing(transaction_json: &str) -> Result<String, JsValue> {
    let transaction: postfiat_types::FastLanePrimaryTransactionV1 =
        serde_json::from_str(transaction_json)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
    if !matches!(
        transaction.operation,
        postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. }
            | postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. }
            | postfiat_types::FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
            | postfiat_types::FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. }
    ) {
        return Err(JsValue::from_str("expected a FastPay recovery filing"));
    }
    let compact = transaction.compacted().map_err(|error| {
        JsValue::from_str(&format!("FastPay filing encoding failed: {error:?}"))
    })?;
    serde_json::to_string(&compact).map_err(|error| JsValue::from_str(&error.to_string()))
}

/// Canonical, domain-separated signing bytes for an owned-transfer order.
/// Mirrors `postfiat_execution::owned_transfer_signing_bytes` exactly so that
/// signatures are interoperable between WASM and the on-chain verifier.
fn owned_transfer_signing_bytes(order: &OwnedTransferOrder) -> Vec<u8> {
    let mut out = b"postfiat.owned-transfer.v2\0".to_vec();
    append_owned_certificate_domain(&mut out, &order.domain);
    out.extend(&(order.inputs.len() as u64).to_le_bytes());
    for r in &order.inputs {
        out.extend(&(r.id.len() as u64).to_le_bytes());
        out.extend(r.id.as_bytes());
        out.extend(&r.version.to_le_bytes());
    }
    out.extend(&(order.outputs.len() as u64).to_le_bytes());
    for o in &order.outputs {
        out.extend(&(o.owner_pubkey_hex.len() as u64).to_le_bytes());
        out.extend(o.owner_pubkey_hex.as_bytes());
        out.extend(&o.value.to_le_bytes());
        out.extend(&(o.asset.len() as u64).to_le_bytes());
        out.extend(o.asset.as_bytes());
    }
    out.extend(&order.fee.to_le_bytes());
    out.extend(&order.nonce.to_le_bytes());
    out.extend(&(order.memos.len() as u64).to_le_bytes());
    for m in &order.memos {
        out.extend(m.memo_type.as_bytes());
        out.push(0);
        out.extend(m.memo_format.as_bytes());
        out.push(0);
        out.extend(m.memo_data.as_bytes());
        out.push(0);
    }
    out
}

/// Canonical signing bytes for an owned-unwrap order.
fn owned_unwrap_signing_bytes(order: &OwnedUnwrapOrder) -> Vec<u8> {
    let mut out = b"postfiat.owned-unwrap.v2\0".to_vec();
    append_owned_certificate_domain(&mut out, &order.domain);
    out.extend(&(order.inputs.len() as u64).to_le_bytes());
    for r in &order.inputs {
        out.extend(&(r.id.len() as u64).to_le_bytes());
        out.extend(r.id.as_bytes());
        out.extend(&r.version.to_le_bytes());
    }
    out.extend(&(order.to_address.len() as u64).to_le_bytes());
    out.extend(order.to_address.as_bytes());
    out.extend(&order.amount.to_le_bytes());
    out.extend(&(order.asset.len() as u64).to_le_bytes());
    out.extend(order.asset.as_bytes());
    out.extend(&order.fee.to_le_bytes());
    out.extend(&order.nonce.to_le_bytes());
    out.extend(&(order.memos.len() as u64).to_le_bytes());
    for m in &order.memos {
        out.extend(m.memo_type.as_bytes());
        out.push(0);
        out.extend(m.memo_format.as_bytes());
        out.push(0);
        out.extend(m.memo_data.as_bytes());
        out.push(0);
    }
    out
}

fn append_owned_certificate_domain(out: &mut Vec<u8>, domain: &OwnedCertificateDomain) {
    for value in [
        domain.schema.as_str(),
        domain.chain_id.as_str(),
        domain.genesis_hash.as_str(),
        domain.registry_id.as_str(),
    ] {
        out.extend(&(value.len() as u64).to_le_bytes());
        out.extend(value.as_bytes());
    }
    out.extend(&domain.protocol_version.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::ml_dsa_65_verify_with_context;
    use postfiat_types::{OwnedObjectRef, OwnedOutputSpec};

    #[test]
    fn browser_private_primary_intent_uses_node_canonical_field_order() {
        let backup = wallet_backup_from_master_seed("postfiat-wallet-wasm", "11".repeat(32), 0)
            .expect("wallet backup");
        let identity = wallet_identity_from_backup(&backup).expect("wallet identity");
        let intent = BrowserPftlSwapIntentV1 {
            schema: PFTL_SWAP_INTENT_SCHEMA_V1.to_string(),
            chain_id: backup.chain_id.clone(),
            genesis_hash: "22".repeat(48),
            protocol_version: 1,
            principal: identity.address.clone(),
            controlled_wallet_id: identity.address.clone(),
            route_id: "pftl-a666-ethereum-wA666-usdc-v1".to_string(),
            direction: "issue".to_string(),
            output_mode: "private".to_string(),
            input_reference: "transparent-pfusdc".to_string(),
            input_amount_atoms: 1_005_000,
            minimum_output_amount_atoms: 1_000_000,
            maximum_fee_atoms: 100,
            quote_id: "33".repeat(48),
            pricing_nav_epoch: 8,
            policy_hash: "44".repeat(48),
            expiry_height: 790,
            idempotency_key: "browser-private-issue-01".to_string(),
        };
        intent
            .validate(&backup, &identity.address)
            .expect("bounded intent");
        let serialized = serde_json::to_string(&intent).expect("serialize intent");
        assert!(
            serialized.starts_with("{\"schema\":\"postfiat.pftl_swap.intent.v1\",\"chain_id\":")
        );
        assert!(serialized
            .ends_with("\"expiry_height\":790,\"idempotency_key\":\"browser-private-issue-01\"}"));
        let ordered_fields = [
            "schema",
            "chain_id",
            "genesis_hash",
            "protocol_version",
            "principal",
            "controlled_wallet_id",
            "route_id",
            "direction",
            "output_mode",
            "input_reference",
            "input_amount_atoms",
            "minimum_output_amount_atoms",
            "maximum_fee_atoms",
            "quote_id",
            "pricing_nav_epoch",
            "policy_hash",
            "expiry_height",
            "idempotency_key",
        ];
        let mut cursor = 0;
        for field in ordered_fields {
            let marker = format!("\"{field}\":");
            let offset = serialized[cursor..]
                .find(&marker)
                .unwrap_or_else(|| panic!("canonical intent field {field} missing"));
            cursor += offset + marker.len();
        }
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&serialized)
                .expect("intent JSON")
                .as_object()
                .expect("intent object")
                .len(),
            ordered_fields.len()
        );
        let key_pair = derive_wallet_key_pair(&backup).expect("derive browser wallet key");
        let signature = ml_dsa_65_sign_with_context(
            &key_pair.private_key,
            serialized.as_bytes(),
            PFTL_SWAP_INTENT_SIGNATURE_CONTEXT_V1,
        )
        .expect("sign canonical browser intent");
        assert!(ml_dsa_65_verify_with_context(
            &key_pair.public_key,
            serialized.as_bytes(),
            &signature,
            PFTL_SWAP_INTENT_SIGNATURE_CONTEXT_V1,
        ));
        assert!(!ml_dsa_65_verify_with_context(
            &key_pair.public_key,
            b"{}",
            &signature,
            PFTL_SWAP_INTENT_SIGNATURE_CONTEXT_V1,
        ));

        let mut invalid = intent;
        invalid.idempotency_key = "browser.private.issue.01".to_string();
        assert!(invalid.validate(&backup, &identity.address).is_err());
        invalid.idempotency_key = "browser-private-issue-01".to_string();
        invalid.input_reference = "private/reference".to_string();
        assert!(invalid.validate(&backup, &identity.address).is_err());
    }

    #[test]
    fn owned_transfer_signing_bytes_use_fixed_width_lengths() {
        let order = OwnedTransferOrder {
            domain: OwnedCertificateDomain {
                schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
                chain_id: "postfiat-wallet-wasm".to_string(),
                genesis_hash: "ab".repeat(48),
                protocol_version: 1,
                registry_id: "cd".repeat(48),
            },
            inputs: vec![OwnedObjectRef {
                id: "ab".to_string(),
                version: 7,
            }],
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: "cdef".to_string(),
                value: 11,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 42,
            memos: Vec::new(),
        };

        let bytes = owned_transfer_signing_bytes(&order);
        let mut offset = b"postfiat.owned-transfer.v2\0".len();
        for value in [
            order.domain.schema.as_str(),
            order.domain.chain_id.as_str(),
            order.domain.genesis_hash.as_str(),
            order.domain.registry_id.as_str(),
        ] {
            assert_eq!(
                &bytes[offset..offset + 8],
                &(value.len() as u64).to_le_bytes()
            );
            offset += 8;
            assert_eq!(&bytes[offset..offset + value.len()], value.as_bytes());
            offset += value.len();
        }
        assert_eq!(
            &bytes[offset..offset + 4],
            &order.domain.protocol_version.to_le_bytes()
        );
        offset += 4;
        assert_eq!(&bytes[offset..offset + 8], &1u64.to_le_bytes());
        offset += 8;
        assert_eq!(&bytes[offset..offset + 8], &2u64.to_le_bytes());
        offset += 8 + "ab".len() + 8;
        assert_eq!(&bytes[offset..offset + 8], &1u64.to_le_bytes());
        offset += 8;
        assert_eq!(&bytes[offset..offset + 8], &4u64.to_le_bytes());
        offset += 8 + "cdef".len() + 8;
        assert_eq!(&bytes[offset..offset + 8], &3u64.to_le_bytes());
    }
}
///
/// method: RPC method name
/// params_json: params as JSON object string
/// Returns: complete RPC request JSON string ready to send
#[wasm_bindgen]
pub fn make_rpc_request(method: &str, params_json: &str) -> Result<String, JsValue> {
    let params: serde_json::Value = serde_json::from_str(params_json)
        .map_err(|e| JsValue::from_str(&format!("params parse: {e}")))?;

    let id = format!("wasm-{}", counter());
    let request = RpcRequest::new(&id, method, params);
    serde_json::to_string(&request).map_err(|e| JsValue::from_str(&format!("serialize: {e}")))
}

/// Parse and validate an RPC response.
///
/// response_json: raw response JSON string from the server
/// Returns: JS object { ok, result, error }
#[wasm_bindgen]
pub fn parse_rpc_response(response_json: &str) -> Result<JsValue, JsValue> {
    let response: postfiat_rpc_sdk::RpcResponse = serde_json::from_str(response_json)
        .map_err(|e| JsValue::from_str(&format!("response parse: {e}")))?;

    let result = js_sys::Object::new();
    js_sys::Reflect::set(&result, &"ok".into(), &response.ok.into())
        .map_err(|_| JsValue::from_str("reflect set failed"))?;
    if let Some(err) = &response.error {
        let err_obj = js_sys::Object::new();
        js_sys::Reflect::set(&err_obj, &"code".into(), &err.code.clone().into())
            .map_err(|_| JsValue::from_str("reflect set failed"))?;
        js_sys::Reflect::set(&err_obj, &"message".into(), &err.message.clone().into())
            .map_err(|_| JsValue::from_str("reflect set failed"))?;
        js_sys::Reflect::set(&result, &"error".into(), &err_obj.into())
            .map_err(|_| JsValue::from_str("reflect set failed"))?;
    } else {
        js_sys::Reflect::set(&result, &"error".into(), &JsValue::NULL)
            .map_err(|_| JsValue::from_str("reflect set failed"))?;
    }
    if let Some(res) = &response.result {
        let parsed = serde_value_to_js_lossless(res)?;
        js_sys::Reflect::set(&result, &"result".into(), &parsed)
            .map_err(|_| JsValue::from_str("reflect set failed"))?;
    } else {
        js_sys::Reflect::set(&result, &"result".into(), &JsValue::NULL)
            .map_err(|_| JsValue::from_str("reflect set failed"))?;
    }
    Ok(result.into())
}

/// Generate a random 32-byte master seed (64 hex chars).
///
/// Uses getrandom with the `js` feature for browser-compatible randomness.
#[wasm_bindgen]
pub fn random_master_seed() -> Result<js_sys::JsString, JsValue> {
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(seed.as_mut()).map_err(|e| JsValue::from_str(&format!("random: {e}")))?;
    let hex = Zeroizing::new(bytes_to_hex(seed.as_ref()));
    Ok(js_sys::JsString::from(hex.as_str()))
}

// Simple incrementing counter for request IDs
fn counter() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn pq_network_inner(chain: &str, genesis_hex: &str) -> Result<Vec<u8>, &'static str> {
    let genesis = postfiat_crypto_provider::hex_to_bytes(genesis_hex)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or("invalid genesis")?;
    postfiat_types::pq_address::network_frame(chain, &genesis)
}

fn pq_network(chain: &str, genesis_hex: &str) -> Result<Vec<u8>, JsError> {
    pq_network_inner(chain, genesis_hex).map_err(JsError::new)
}

fn pq_encode_address_inner(
    chain: &str,
    genesis_hex: &str,
    owner: &[u8],
    kem: &[u8],
) -> Result<String, &'static str> {
    postfiat_types::pq_address::encode(
        &pq_network_inner(chain, genesis_hex)?,
        owner.try_into().map_err(|_| "invalid owner commitment")?,
        kem.try_into().map_err(|_| "invalid encapsulation key")?,
    )
}

fn pq_check_address_inner(
    chain: &str,
    genesis_hex: &str,
    address: &str,
) -> Result<(), &'static str> {
    postfiat_types::pq_address::decode(&pq_network_inner(chain, genesis_hex)?, address)?;
    Ok(())
}

/// Encode only the recipient's public owner commitment and ML-KEM encapsulation key.
#[wasm_bindgen]
pub fn pq_encode_address(
    chain: &str,
    genesis_hex: &str,
    owner: &[u8],
    kem: &[u8],
) -> Result<String, JsError> {
    pq_encode_address_inner(chain, genesis_hex, owner, kem).map_err(JsError::new)
}

/// Check the public checksum and network before asking the native prover to pay.
#[wasm_bindgen]
pub fn pq_check_address(chain: &str, genesis_hex: &str, address: &str) -> Result<(), JsError> {
    pq_check_address_inner(chain, genesis_hex, address).map_err(JsError::new)
}

/// Decode the same canonical payment as a validator. Amount strings preserve all u64 bits.
#[wasm_bindgen]
pub fn pq_review_payment(action_json: &str) -> Result<String, JsError> {
    use postfiat_types::{private_action_hash, ShieldedAction};
    if action_json.len() > postfiat_types::pq_payment::REQUEST_LIMIT {
        return Err(JsError::new("payment too large"));
    }
    let action: ShieldedAction =
        serde_json::from_str(action_json).map_err(|_| JsError::new("invalid payment"))?;
    let ShieldedAction::PqPaymentV1(ref payment) = action else {
        return Err(JsError::new("wrong pool"));
    };
    let (terms, _, inner) = payment.parts().map_err(JsError::new)?;
    let atoms = |start| u64::from_le_bytes(inner[start..start + 8].try_into().unwrap());
    let exit = atoms(64);
    Ok(serde_json::json!({
        "mode":terms.mode, "asset":bytes_to_hex(&terms.asset),
        "mint":atoms(56).to_string(), "exit":exit.to_string(),
        "recipient":(exit > 0).then(|| format!("pf{}", bytes_to_hex(&inner[84..104]))),
        "fee":(terms.public_fee + atoms(104)).to_string(),
        "payer":terms.account.as_ref().map(|a| format!("pf{}",bytes_to_hex(&a.id))),
        "sequence":terms.account.as_ref().map(|a| a.sequence.to_string()),
        "action_hash":private_action_hash(&action).map_err(|_| JsError::new("invalid payment"))?,
    })
    .to_string())
}

// ===========================================================================
// Wave 3 client-side WASM exports:
// - Unified v2 BIP-39 KDF (Pillar 5/6 parity)
// - Pillar 4 NFT envelopes & on-chain NFT signing
// - Pillar 6 `identity_set` dual-key (ML-DSA-65 + BIP-340 Schnorr) signing
// - Pillar 7/8 transaction builders & delegated 0-PFT credential acceptance
// ===========================================================================

fn parse_browser_backup(backup_json: String) -> Result<WalletBackupFile, JsValue> {
    let backup_json = Zeroizing::new(backup_json);
    serde_json::from_str(&backup_json).map_err(|e| JsValue::from_str(&format!("backup parse: {e}")))
}

// --- Unified v2 BIP-39 KDF ---

/// Derive a public-only unified KDF preview from BIP-39 inputs normalized internally to NFKD.
/// Zero secret material crosses the WASM boundary.
#[wasm_bindgen]
pub fn wallet_bip39_derive_public_preview(
    mnemonic_nfkd: String,
    passphrase_nfkd: String,
    chain_id: &str,
    genesis_hash_hex: &str,
    account_index: u32,
    address_index: u32,
) -> Result<JsValue, JsValue> {
    let mnemonic_nfkd = Zeroizing::new(mnemonic_nfkd);
    let passphrase_nfkd = Zeroizing::new(passphrase_nfkd);
    let seed64 = unified_kdf::bip39_seed64_from_nfkd(&mnemonic_nfkd, &passphrase_nfkd)
        .map_err(|e| JsValue::from_str(&e))?;
    let preview = unified_kdf::derive_unified_public_preview(
        seed64.as_slice(),
        chain_id,
        genesis_hash_hex,
        account_index,
        address_index,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&preview)
}

/// Derive a local browser wallet initialization payload (ML-DSA backup + v2 Nostr identity)
/// from BIP-39 inputs normalized internally to NFKD.
#[wasm_bindgen]
pub fn wallet_bip39_derive_wallet_init(
    mnemonic_nfkd: String,
    passphrase_nfkd: String,
    chain_id: &str,
    genesis_hash_hex: &str,
    account_index: u32,
    address_index: u32,
) -> Result<JsValue, JsValue> {
    let mnemonic_nfkd = Zeroizing::new(mnemonic_nfkd);
    let passphrase_nfkd = Zeroizing::new(passphrase_nfkd);
    let seed64 = unified_kdf::bip39_seed64_from_nfkd(&mnemonic_nfkd, &passphrase_nfkd)
        .map_err(|e| JsValue::from_str(&e))?;
    let init = unified_kdf::derive_unified_wallet_init(
        seed64.as_slice(),
        chain_id,
        genesis_hash_hex,
        account_index,
        address_index,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&init)
}

/// Derive the public Pillar 6 v2 Nostr identity (`nostr_pubkey_hex` + `npub`) from a 64-byte BIP-39 seed.
#[wasm_bindgen]
pub fn wallet_derive_nostr_v2_public_identity(
    bip39_seed64_hex: String,
    account_index: u32,
    key_index: u32,
) -> Result<JsValue, JsValue> {
    let bip39_seed64_hex = Zeroizing::new(bip39_seed64_hex);
    let seed64 = unified_kdf::decode_bip39_seed64_hex(&bip39_seed64_hex)
        .map_err(|e| JsValue::from_str(&e))?;
    let kp = unified_kdf::derive_nostr_v2_keypair(seed64.as_slice(), account_index, key_index)
        .map_err(|e| JsValue::from_str(&e))?;
    let public_identity = unified_kdf::NostrPublicIdentity {
        derivation_version: kp.derivation_version,
        account_index: kp.account_index,
        key_index: kp.key_index,
        nostr_pubkey_hex: kp.pubkey_xonly_hex.clone(),
        npub: kp.npub.clone(),
    };
    to_json_js_value(&public_identity)
}

/// Encode a 32-byte lowercase hex x-only Nostr public key as NIP-19 bech32 `npub1...`.
#[wasm_bindgen]
pub fn wallet_encode_npub(xonly_pubkey_hex: &str) -> Result<String, JsValue> {
    unified_kdf::encode_npub(xonly_pubkey_hex).map_err(|e| JsValue::from_str(&e))
}

/// Decode a NIP-19 bech32 `npub1...` into a 64-char lowercase hex x-only public key.
#[wasm_bindgen]
pub fn wallet_decode_npub(npub: &str) -> Result<String, JsValue> {
    unified_kdf::decode_npub(npub).map_err(|e| JsValue::from_str(&e))
}

/// Derive the canonical Contract C1 §4.3 32-byte X-Wing message-key seed (64 lowercase hex)
/// from 32-byte master entropy hex using `HKDF-SHA256(salt = chain_id, info = "postfiat-l1-v2/message-key/v1")`.
#[wasm_bindgen]
pub fn wallet_derive_c1_message_key_seed(
    master_entropy_hex: String,
    chain_id: &str,
) -> Result<String, JsValue> {
    let master_entropy_hex = Zeroizing::new(master_entropy_hex);
    let entropy = Zeroizing::new(
        postfiat_crypto_provider::hex_to_bytes(&master_entropy_hex)
            .map_err(|e| JsValue::from_str(&format!("master_entropy hex decode: {e}")))?,
    );
    let seed = unified_kdf::derive_c1_message_key_seed(entropy.as_slice(), chain_id)
        .map_err(|e| JsValue::from_str(&e))?;
    Ok(bytes_to_hex(seed.as_slice()))
}

// --- Pillar 4 NFT signing ---

/// Compute the deterministic on-chain SHA3-384 `nft_id` for `(chain_id, issuer, collection_id, serial)`.
#[wasm_bindgen]
pub fn wallet_compute_nft_id(
    chain_id: &str,
    issuer: &str,
    collection_id: &str,
    serial: u64,
) -> Result<String, JsValue> {
    nft_signing::compute_onchain_nft_id(chain_id, issuer, collection_id, serial)
        .map_err(|e| JsValue::from_str(&e))
}

/// Compute the deterministic bit-63-partitioned migrated NFT serial (returned as a decimal string
/// so JS callers never lose precision beyond `Number.MAX_SAFE_INTEGER`).
#[wasm_bindgen]
pub fn wallet_compute_nft_migrated_serial(
    source_chain: &str,
    nftoken_id: &str,
) -> Result<String, JsValue> {
    let serial = nft_signing::compute_nft_migrated_serial(source_chain, nftoken_id)
        .map_err(|e| JsValue::from_str(&e))?;
    Ok(serial.to_string())
}

/// Sign a Pillar 4 `pf.nft.metadata.v1` envelope locally with ML-DSA-65.
#[wasm_bindgen]
pub fn wallet_sign_nft_metadata_envelope(
    backup_json: String,
    metadata_json: &str,
    created_at_unix_ms: u64,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let metadata: nft_signing::NftMetadataInput = serde_json::from_str(metadata_json)
        .map_err(|e| JsValue::from_str(&format!("nft metadata parse: {e}")))?;
    let signed = nft_signing::sign_nft_metadata_envelope(&backup, &metadata, created_at_unix_ms)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

/// Sign a Pillar 4 `pf.nft.claim.v1` migration claim envelope locally with ML-DSA-65.
#[wasm_bindgen]
pub fn wallet_sign_nft_claim_envelope(
    backup_json: String,
    claim_json: &str,
    created_at_unix_ms: u64,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let claim: nft_signing::NftMigrationClaimInput = serde_json::from_str(claim_json)
        .map_err(|e| JsValue::from_str(&format!("nft claim parse: {e}")))?;
    let signed = nft_signing::sign_nft_claim_envelope(&backup, &claim, created_at_unix_ms)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

/// Verify a raw signed PUBLIC Pillar 2/4 NFT envelope without re-serializing protobuf bytes.
#[wasm_bindgen]
pub fn wallet_verify_nft_envelope(
    envelope_hex: &str,
    expected_schema_name: &str,
    expected_sender_account: &str,
    expected_metadata_hash_sha3_384: Option<String>,
) -> Result<JsValue, JsValue> {
    let envelope_bytes = postfiat_crypto_provider::hex_to_bytes(envelope_hex)
        .map_err(|e| JsValue::from_str(&format!("envelope hex decode: {e}")))?;
    let summary = nft_signing::verify_signed_public_nft_envelope(
        &envelope_bytes,
        expected_schema_name,
        expected_sender_account,
        expected_metadata_hash_sha3_384.as_deref(),
    )
    .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&summary)
}

/// Sign an on-chain NFT transaction (`nft_mint`, `nft_transfer`, `nft_burn`) from an RPC fee quote.
#[wasm_bindgen]
pub fn wallet_sign_nft_transaction(
    backup_json: String,
    quote_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let quote_response: RpcResponse = serde_json::from_str(quote_json)
        .map_err(|e| JsValue::from_str(&format!("nft quote parse: {e}")))?;
    let signed = nft_signing::sign_nft_transaction_quote(&backup, &quote_response)
        .map_err(|e| js_sys::Error::new(&e))?;
    to_json_js_value(&signed)
}

/// Sign an on-chain NFT transaction (`nft_mint`, `nft_transfer`, `nft_burn`) from explicit fields.
#[wasm_bindgen]
pub fn wallet_sign_nft_transaction_fields(
    backup_json: String,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let fields: postfiat_rpc_sdk::WalletSignNftTransactionFields =
        serde_json::from_str(fields_json)
            .map_err(|e| JsValue::from_str(&format!("nft fields parse: {e}")))?;
    let signed = nft_signing::sign_nft_transaction_fields(&backup, fields)
        .map_err(|e| js_sys::Error::new(&e))?;
    to_json_js_value(&signed)
}

/// Build a Train A `nft_burn` payload (supporting optional `issuer` for `ISSUER_BURNABLE`).
#[wasm_bindgen]
pub fn wallet_build_train_a_nft_burn_payload(
    nft_id_hex: &str,
    owner: &str,
    issuer: Option<String>,
) -> Result<JsValue, JsValue> {
    let payload = nft_signing::build_train_a_nft_burn_payload(nft_id_hex, owner, issuer.as_deref())
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

// --- Pillar 6 Identity signing ---

/// Enforce the Pillar 6 §1 client-side v1 signing guard (`"collaboration"` or `"nostr_v1_derivation"`).
#[wasm_bindgen]
pub fn wallet_validate_v1_signing_guard(purpose: &str, message: &str) -> Result<bool, JsValue> {
    identity_signing::validate_v1_signing_guard(purpose, message)
        .map_err(|e| JsValue::from_str(&e))?;
    Ok(true)
}

/// Compute the salted SHA3-384 handle reservation commitment.
#[wasm_bindgen]
pub fn wallet_compute_handle_reservation_commitment(
    handle: &str,
    nostr_pubkey_hex: &str,
    salt_hex: &str,
) -> Result<String, JsValue> {
    identity_signing::compute_handle_reservation_commitment(handle, nostr_pubkey_hex, salt_hex)
        .map_err(|e| JsValue::from_str(&e))
}

/// Compute the deterministic `link_id` for an identity link.
#[wasm_bindgen]
pub fn wallet_compute_identity_link_id(
    account: &str,
    kind: &str,
    target: &str,
    identity_sequence: u64,
) -> Result<String, JsValue> {
    identity_signing::validate_canonical_pf_account("account", account)
        .map_err(|e| JsValue::from_str(&e))?;
    let link_kind: identity_signing::IdentityLinkKind =
        serde_json::from_value(serde_json::Value::String(kind.to_string()))
            .map_err(|e| JsValue::from_str(&format!("invalid link kind: {e}")))?;
    Ok(identity_signing::compute_identity_link_id(
        account,
        link_kind,
        target,
        identity_sequence,
    ))
}

/// Sign a Pillar 6 `identity_set` `mint` dual-key bundle (ML-DSA-65 + BIP-340 Schnorr)
/// using unified v2 BIP-39 Nostr derivation.
#[wasm_bindgen]
pub fn wallet_sign_identity_set_mint_v2(
    backup_json: String,
    bip39_seed64_hex: String,
    params_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let bip39_seed64_hex = Zeroizing::new(bip39_seed64_hex);
    let params: identity_signing::IdentityMintParams = serde_json::from_str(params_json)
        .map_err(|e| JsValue::from_str(&format!("identity mint params parse: {e}")))?;
    let bundle = identity_signing::sign_identity_set_mint_v2(&backup, &bip39_seed64_hex, params)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&bundle)
}

/// Sign a Pillar 6 `identity_set` `mint` dual-key bundle preserving a legacy v1 Nostr key.
#[wasm_bindgen]
pub fn wallet_sign_identity_set_mint_v1(
    backup_json: String,
    nostr_v1_secret_hex: String,
    params_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let nostr_v1_secret_hex = Zeroizing::new(nostr_v1_secret_hex);
    let params: identity_signing::IdentityMintParams = serde_json::from_str(params_json)
        .map_err(|e| JsValue::from_str(&format!("identity mint params parse: {e}")))?;
    let bundle = identity_signing::sign_identity_set_mint_v1(&backup, &nostr_v1_secret_hex, params)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&bundle)
}

/// Sign a Pillar 6 `identity_set` `rotate` dual-key bundle to a new unified v2 Nostr key.
#[wasm_bindgen]
pub fn wallet_sign_identity_set_rotate_v2(
    backup_json: String,
    bip39_seed64_hex: String,
    params_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(backup_json)?;
    let bip39_seed64_hex = Zeroizing::new(bip39_seed64_hex);
    let params: identity_signing::IdentityRotateParams = serde_json::from_str(params_json)
        .map_err(|e| JsValue::from_str(&format!("identity rotate params parse: {e}")))?;
    let bundle = identity_signing::sign_identity_set_rotate_v2(&backup, &bip39_seed64_hex, params)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&bundle)
}

/// Verify both the ML-DSA-65 binding signature and BIP-340 Nostr Schnorr proof on a bundle.
#[wasm_bindgen]
pub fn wallet_verify_identity_set_bundle(bundle_json: &str) -> Result<bool, JsValue> {
    let bundle: identity_signing::SignedIdentitySetBundle = serde_json::from_str(bundle_json)
        .map_err(|e| JsValue::from_str(&format!("identity bundle parse: {e}")))?;
    identity_signing::verify_signed_identity_set_bundle(&bundle).map_err(|e| JsValue::from_str(&e))
}

/// Verify a standalone BIP-340 Nostr binding proof for an `identity_set` `mint` or `rotate`.
#[wasm_bindgen]
pub fn wallet_verify_nostr_binding_proof(
    nostr_pubkey_hex: &str,
    nostr_proof_sig_hex: &str,
    op: &str,
    chain_id: &str,
    account: &str,
    tx_sequence: u64,
) -> Result<bool, JsValue> {
    identity_signing::verify_nostr_binding_proof(
        nostr_pubkey_hex,
        nostr_proof_sig_hex,
        op,
        chain_id,
        account,
        tx_sequence,
    )
    .map_err(|e| JsValue::from_str(&e))
}

/// Sign destination-account ML-DSA-65 co-signature for `identity_set` `rotate_account`.
#[wasm_bindgen]
pub fn wallet_sign_identity_rotate_account_cosig(
    new_account_backup_json: String,
    old_account: &str,
    identity_sequence: u64,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(new_account_backup_json)?;
    let proof = identity_signing::sign_identity_rotate_account_cosig(
        &backup,
        old_account,
        identity_sequence,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&proof)
}

/// Sign human-controller ML-DSA-65 co-signature for an `agent_controller` identity link.
#[wasm_bindgen]
pub fn wallet_sign_identity_controller_link_proof(
    controller_backup_json: String,
    agent_account: &str,
    tx_sequence: u64,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(controller_backup_json)?;
    let proof =
        identity_signing::sign_identity_controller_link_proof(&backup, agent_account, tx_sequence)
            .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&proof)
}

/// Sign linked-key ML-DSA-65 self-unlink proof committing strictly to `link_id`.
#[wasm_bindgen]
pub fn wallet_sign_identity_self_unlink_proof(
    linked_backup_json: String,
    link_id: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(linked_backup_json)?;
    let proof = identity_signing::sign_identity_self_unlink_proof(&backup, link_id)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&proof)
}

/// Validate a serialized `IdentitySetOperationPayload` locally before submission.
#[wasm_bindgen]
pub fn wallet_validate_identity_set_operation(operation_json: &str) -> Result<bool, JsValue> {
    let op: identity_signing::IdentitySetOperationPayload = serde_json::from_str(operation_json)
        .map_err(|e| JsValue::from_str(&format!("identity operation parse: {e}")))?;
    identity_signing::validate_identity_set_operation(&op).map_err(|e| JsValue::from_str(&e))?;
    Ok(true)
}

// --- Pillar 7 & Pillar 8 transaction builders & delegated credential signing ---

/// Build and validate a Pillar 7 `nav_fee_schedule_attach` operation payload.
#[wasm_bindgen]
pub fn wallet_build_nav_fee_schedule_attach(
    issuer: &str,
    asset_id: &str,
    schedule_json: &str,
) -> Result<JsValue, JsValue> {
    let schedule: pillar78_builders::NavFeeScheduleInputV1 = serde_json::from_str(schedule_json)
        .map_err(|e| JsValue::from_str(&format!("nav fee schedule parse: {e}")))?;
    let payload =
        pillar78_builders::build_nav_fee_schedule_attach_payload(issuer, asset_id, schedule)
            .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Build and validate a Pillar 7 `nav_fee_schedule_set` operation payload.
#[wasm_bindgen]
pub fn wallet_build_nav_fee_schedule_set(
    issuer: &str,
    asset_id: &str,
    schedule_json: &str,
) -> Result<JsValue, JsValue> {
    let schedule: pillar78_builders::NavFeeScheduleInputV1 = serde_json::from_str(schedule_json)
        .map_err(|e| JsValue::from_str(&format!("nav fee schedule parse: {e}")))?;
    let payload = pillar78_builders::build_nav_fee_schedule_set_payload(issuer, asset_id, schedule)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Build and validate a Pillar 7 `nav_fee_schedule_cancel` operation payload.
#[wasm_bindgen]
pub fn wallet_build_nav_fee_schedule_cancel(
    issuer: &str,
    asset_id: &str,
) -> Result<JsValue, JsValue> {
    let payload = pillar78_builders::build_nav_fee_schedule_cancel_payload(issuer, asset_id)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Build and validate a Pillar 7 `nav_fee_claim` operation payload.
#[wasm_bindgen]
pub fn wallet_build_nav_fee_claim(
    recipient: &str,
    asset_id: &str,
    amount: u64,
) -> Result<JsValue, JsValue> {
    let payload = pillar78_builders::build_nav_fee_claim_payload(recipient, asset_id, amount)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Compute the deterministic Pillar 8 aggregated bridge hold key for `(asset_id, recipient)`.
#[wasm_bindgen]
pub fn wallet_compute_asset_bridge_hold_key(
    asset_id: &str,
    recipient: &str,
) -> Result<String, JsValue> {
    pillar78_builders::compute_asset_bridge_hold_key(asset_id, recipient)
        .map_err(|e| JsValue::from_str(&e))
}

/// Compute the deterministic Pillar 8 `issuer_id` for `(chain_id, admin_account, registration_nonce)`.
#[wasm_bindgen]
pub fn wallet_compute_credential_issuer_id(
    chain_id: &str,
    admin_account: &str,
    registration_nonce: u64,
) -> Result<String, JsValue> {
    pillar78_builders::compute_credential_issuer_id(chain_id, admin_account, registration_nonce)
        .map_err(|e| JsValue::from_str(&e))
}

/// Compute the deterministic Pillar 8 `credential_id` for `(subject, issuer_id, credential_type)`.
#[wasm_bindgen]
pub fn wallet_compute_credential_id(
    subject: &str,
    issuer_id: &str,
    credential_type: &str,
) -> Result<String, JsValue> {
    pillar78_builders::compute_credential_id(subject, issuer_id, credential_type)
        .map_err(|e| JsValue::from_str(&e))
}

/// Build and validate a Pillar 8 `bridge_hold_claim` operation payload.
#[wasm_bindgen]
pub fn wallet_build_bridge_hold_claim(
    recipient: &str,
    asset_id: &str,
    amount: u64,
) -> Result<JsValue, JsValue> {
    let payload = pillar78_builders::build_bridge_hold_claim_payload(recipient, asset_id, amount)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Build and validate a Pillar 8 `bridge_hold_return` operation payload.
#[wasm_bindgen]
pub fn wallet_build_bridge_hold_return(
    recipient: &str,
    asset_id: &str,
    amount: u64,
    burn: bool,
) -> Result<JsValue, JsValue> {
    let payload =
        pillar78_builders::build_bridge_hold_return_payload(recipient, asset_id, amount, burn)
            .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Build and validate a Pillar 8 `offer_prune_ineligible` operation payload.
#[wasm_bindgen]
pub fn wallet_build_offer_prune_ineligible(
    pruner: &str,
    offer_ids_json: &str,
) -> Result<JsValue, JsValue> {
    let offer_ids: Vec<String> = serde_json::from_str(offer_ids_json)
        .map_err(|e| JsValue::from_str(&format!("offer_ids parse: {e}")))?;
    let payload = pillar78_builders::build_offer_prune_ineligible_payload(pruner, offer_ids)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

#[derive(Debug, Deserialize)]
struct BrowserIssuerRegisterInput {
    admin_account: String,
    domain: String,
    signing_accounts: Vec<String>,
    allowed_credential_types: Vec<String>,
    #[serde(default)]
    vendor_dids: Vec<String>,
    registration_nonce: u64,
}

/// Build and validate a Pillar 8 `issuer_register` operation payload.
#[wasm_bindgen]
pub fn wallet_build_issuer_register(params_json: &str) -> Result<JsValue, JsValue> {
    let input: BrowserIssuerRegisterInput = serde_json::from_str(params_json)
        .map_err(|e| JsValue::from_str(&format!("issuer_register params parse: {e}")))?;
    let payload = pillar78_builders::build_issuer_register_payload(
        &input.admin_account,
        &input.domain,
        input.signing_accounts,
        input.allowed_credential_types,
        input.vendor_dids,
        input.registration_nonce,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Build and validate a Pillar 8 `asset_access_set` operation payload.
#[wasm_bindgen]
pub fn wallet_build_asset_access_set(payload_json: &str) -> Result<JsValue, JsValue> {
    let payload: pillar78_builders::AssetAccessSetPayload = serde_json::from_str(payload_json)
        .map_err(|e| JsValue::from_str(&format!("asset_access_set parse: {e}")))?;
    let validated = pillar78_builders::build_asset_access_set_payload(payload)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&validated)
}

/// Build and validate a Pillar 8 `credential_accept` operation payload.
#[wasm_bindgen]
pub fn wallet_build_credential_accept(
    subject: &str,
    credential_id: &str,
) -> Result<JsValue, JsValue> {
    let payload = pillar78_builders::build_credential_accept_payload(subject, credential_id)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Build and validate a Pillar 8 `credential_delete` operation payload.
#[wasm_bindgen]
pub fn wallet_build_credential_delete(
    caller: &str,
    credential_id: &str,
) -> Result<JsValue, JsValue> {
    let payload = pillar78_builders::build_credential_delete_payload(caller, credential_id)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

/// Sign a Pillar 8 delegated 0-PFT credential acceptance locally with the subject's ML-DSA-65 key.
#[wasm_bindgen]
pub fn wallet_sign_delegated_credential_accept(
    subject_backup_json: String,
    input_json: &str,
) -> Result<JsValue, JsValue> {
    let backup = parse_browser_backup(subject_backup_json)?;
    let input: pillar78_builders::DelegatedCredentialAcceptInput = serde_json::from_str(input_json)
        .map_err(|e| JsValue::from_str(&format!("delegated accept input parse: {e}")))?;
    let signed = pillar78_builders::sign_delegated_credential_accept(&backup, &input)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

/// Verify a Pillar 8 delegated 0-PFT credential acceptance signature.
#[wasm_bindgen]
pub fn wallet_verify_delegated_credential_accept(
    input_json: &str,
    signed_json: &str,
) -> Result<bool, JsValue> {
    let input: pillar78_builders::DelegatedCredentialAcceptInput = serde_json::from_str(input_json)
        .map_err(|e| JsValue::from_str(&format!("delegated accept input parse: {e}")))?;
    let signed: pillar78_builders::SignedDelegatedCredentialAccept =
        serde_json::from_str(signed_json)
            .map_err(|e| JsValue::from_str(&format!("delegated accept sig parse: {e}")))?;
    pillar78_builders::verify_delegated_credential_accept(&input, &signed)
        .map_err(|e| JsValue::from_str(&e))
}

/// Assemble and verify a Pillar 8 `credential_create_and_accept` payload.
#[wasm_bindgen]
pub fn wallet_build_credential_create_and_accept(
    signing_account: &str,
    input_json: &str,
    signed_json: &str,
) -> Result<JsValue, JsValue> {
    let input: pillar78_builders::DelegatedCredentialAcceptInput = serde_json::from_str(input_json)
        .map_err(|e| JsValue::from_str(&format!("delegated accept input parse: {e}")))?;
    let signed: pillar78_builders::SignedDelegatedCredentialAccept =
        serde_json::from_str(signed_json)
            .map_err(|e| JsValue::from_str(&format!("delegated accept sig parse: {e}")))?;
    let payload = pillar78_builders::build_credential_create_and_accept_payload(
        signing_account,
        &input,
        &signed,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&payload)
}

#[cfg(test)]
mod pq_address_wasm_tests {
    use super::{pq_check_address_inner, pq_encode_address_inner};

    #[test]
    fn pq_address_wasm_wrappers_enforce_fips_203_modulus_bound() {
        let chain = "postfiat-test";
        let genesis_hex = "42".repeat(48);
        let owner = [17u8; 48];

        // Valid ML-KEM-1024 key (fill(1) -> coeffs 257 and 16, both < 3329) encodes & checks.
        let valid_kem = [1u8; 1568];
        let encoded = pq_encode_address_inner(chain, &genesis_hex, &owner, &valid_kem)
            .expect("valid ML-KEM-1024 key must encode");
        pq_check_address_inner(chain, &genesis_hex, &encoded)
            .expect("encoded address must pass pq_check_address");

        // fill(31) -> first packed 12-bit coefficient is 0x0f1f = 3871 >= 3329 -> rejected.
        let non_canonical_kem = [31u8; 1568];
        assert_eq!(
            pq_encode_address_inner(chain, &genesis_hex, &owner, &non_canonical_kem),
            Err("invalid ML-KEM-1024 encapsulation key")
        );
    }
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
mod fastpay_recovery_filing_tests {
    use super::build_fastpay_recovery_filing_for_chain;
    use postfiat_crypto_provider::{bytes_to_hex, signature};
    use postfiat_execution::{owned_transfer_v3_signing_bytes, OWNED_TRANSFER_CONTEXT_V3};
    use postfiat_rpc_sdk::root_accounts::{sign_everyday_transaction, EverydayBackup};
    use postfiat_types::root_accounts::EVERYDAY;
    use postfiat_types::*;

    /// A 25-member committee (quorum 17) with 17 responses and 64 inputs: the
    /// chain call builds the compact reveal and cancel directly; the tag 6/7
    /// build the wallet used before (then compacted) refuses the same input.
    #[test]
    fn compact_chain_builds_a_25_member_64_input_reveal_and_cancel() {
        let members: Vec<_> = (0..25u8)
            .map(|i| {
                (
                    format!("member-{i:03}"),
                    signature::keygen_from_seed(EVERYDAY, &[i + 1; 32]).unwrap(),
                )
            })
            .collect();
        let committee = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
            "root-fastpay-test".into(),
            "ab".repeat(48),
            1,
            1,
            1,
            50,
            members
                .iter()
                .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
                .collect(),
            EVERYDAY,
        )
        .unwrap();
        assert_eq!(committee.quorum, 17);
        let mut order = OwnedTransferOrderV3 {
            domain: committee.certificate_domain(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: Some(2),
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: committee.committee_epoch,
                lock_id: String::new(),
                valid_from_height: 4,
                expires_at_height: 6,
                recovery_closes_at_height: 9,
            },
            inputs: (0..64)
                .map(|i| OwnedObjectRef {
                    id: format!("{i:096x}"),
                    version: 1,
                })
                .collect(),
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: bytes_to_hex(&members[0].1.public_key),
                asset: "PFT".into(),
                value: 64,
            }],
            fee: 0,
            nonce: 29,
            memos: vec![],
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        let key = EverydayBackup::generate().unwrap();
        let signed: SignedOwnedTransferOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(
                &key,
                2,
                "fastpay-transfer",
                &serde_json::to_vec(&order).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let message = owned_transfer_v3_signing_bytes(&signed.order);
        let responders = &members[..17];
        let reveal = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                    order: signed.order.clone(),
                    owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
                    owner_signature_hex: signed.owner_signature_hex.clone(),
                    votes: responders
                        .iter()
                        .map(|(id, kp)| OwnedTransferVote {
                            validator_id: id.clone(),
                            signature_hex: bytes_to_hex(
                                &signature::sign(
                                    EVERYDAY,
                                    &kp.private_key,
                                    OWNED_TRANSFER_CONTEXT_V3,
                                    &message,
                                )
                                .unwrap(),
                            ),
                        })
                        .collect(),
                }),
            },
        };
        let signed = FastPaySignedOrderV1::Transfer(signed);
        let cancel = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    submitted_at_height: 9,
                    signed_order: signed.clone(),
                    cancel_attestations: responders
                        .iter()
                        .map(|(id, kp)| {
                            let mut a = FastPayCancelAttestationV1 {
                                schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                                domain: committee.certificate_domain(),
                                committee_epoch: committee.committee_epoch,
                                lock_id: signed.recovery().lock_id.clone(),
                                inputs: signed.inputs().to_vec(),
                                validator_id: id.clone(),
                                signature_hex: String::new(),
                            };
                            a.signature_hex = bytes_to_hex(
                                &signature::sign(
                                    EVERYDAY,
                                    &kp.private_key,
                                    FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                                    &a.signing_bytes().unwrap(),
                                )
                                .unwrap(),
                            );
                            a
                        })
                        .collect(),
                },
            },
        };
        let committee_json = serde_json::to_string(&committee).unwrap();
        let chain = r#"{"block_height":9,"fastpay_compact_recovery_activation_height":10}"#;
        for (filing, compact_kind) in [
            (&reveal, "fast_pay_compact_recovery_reveal"),
            (&cancel, "fast_pay_compact_recovery_decision"),
        ] {
            let json = serde_json::to_string(filing).unwrap();
            let built = build_fastpay_recovery_filing_for_chain(&committee_json, &json, chain)
                .unwrap_or_else(|error| panic!("{compact_kind}: {error}"));
            let built: serde_json::Value = serde_json::from_str(&built).unwrap();
            assert_eq!(built["operation"]["kind"], compact_kind);
            // The tag 6/7 build the wallet used before compacting refuses it.
            assert!(postfiat_rpc_sdk::build_fastpay_recovery_filing_in_form(
                &committee,
                filing.operation.clone(),
                false
            )
            .is_err());
        }
        // Before the activation height the chain call keeps the tag 6/7 form.
        let early = r#"{"block_height":8,"fastpay_compact_recovery_activation_height":10}"#;
        assert!(build_fastpay_recovery_filing_for_chain(
            &committee_json,
            &serde_json::to_string(&reveal).unwrap(),
            early
        )
        .is_err());
    }
}
