//! Option D post-quantum root + everyday account WASM bindings.
//!
//! Root identity: SLH-DSA-SHA2-256s (`pf<64-hex>` 32-byte RootAddress).
//! Everyday signer: ML-DSA-87 appointed via `AppointEverydayKey` (epoch 0 -> 1).

use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature};
use postfiat_rpc_sdk::root_accounts::{
    cosign_owned_deposit, phrase, sign_control, sign_everyday_transaction_for_hash, Domain,
    EverydayBackup, Operation, RootBackup,
};
use postfiat_rpc_sdk::TransferFeeQuoteSummary;
use postfiat_types::root_accounts::{ChainHash, RootAddress, EVERYDAY};
use postfiat_types::{
    AssetTransactionOperation, FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1,
    OfferTransactionOperation, OwnedDepositV1, OwnedTransferOrderV3, OwnedUnwrapOrderV3,
    PaymentMemo, SignedAssetTransaction, SignedOfferTransaction, SignedOwnedDepositV1,
    SignedOwnedTransferOrderV3, SignedOwnedUnwrapOrderV3, SignedPaymentV2, SignedTransfer,
    UnsignedAssetTransaction, UnsignedOfferTransaction, UnsignedPaymentV2, UnsignedTransfer,
    ADDRESS_NAMESPACE, PAYMENT_V2_TRANSACTION_KIND, TRANSFER_TRANSACTION_KIND,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use wasm_bindgen::prelude::*;
use zeroize::Zeroizing;

use crate::nft_signing::{
    cidv1_raw_from_bytes, encode_envelope, envelope_signing_preimage, sha3_384_hex,
    MAX_SINGLE_ENVELOPE_BYTES,
};
use crate::{check_wallet_fee, to_json_js_value};

pub const SIGNATURE_ALGORITHM_ML_DSA_87: u32 = 2;
pub const DOMAIN_MESSAGE_KEY_BIND: &[u8] = b"postfiat-l1-v2/message-key-bind/v1";
pub const XWING_PUBKEY_BYTES: usize = 1216;

fn default_envelope_version() -> u32 {
    1
}

fn parse_fixed_hex_err<const N: usize>(label: &str, hex_str: &str) -> Result<[u8; N], String> {
    let bytes = hex_to_bytes(hex_str).map_err(|e| format!("{label} hex decode: {e}"))?;
    bytes
        .try_into()
        .map_err(|_| format!("{label} must be {N} bytes"))
}

fn build_domain_err(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
) -> Result<Domain, String> {
    let genesis = parse_fixed_hex_err::<48>("genesis_hash", genesis_hash_hex)?;
    let domain = Domain {
        chain_id: chain_id.to_string(),
        chain_hash: ChainHash::Sha3_384,
        genesis,
        protocol_version,
    };
    domain
        .validate()
        .map_err(|e| format!("domain validation: {e}"))?;
    Ok(domain)
}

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

fn secret_input(hex: &str) -> Result<Zeroizing<[u8; 32]>, String> {
    if hex.len() != 64 {
        return Err("expected 256 bits".into());
    }
    let bytes = Zeroizing::new(hex_to_bytes(hex).map_err(|_| "invalid entropy encoding")?);
    let mut out = Zeroizing::new([0; 32]);
    out.copy_from_slice(&bytes);
    Ok(out)
}

// Neither exported backup contains the mnemonic seed or the other role's input.
fn option_d_inputs(
    phrase: &str,
    passphrase: &str,
    chain: &str,
    account: u32,
) -> Result<(phrase::Secret, phrase::Secret), String> {
    phrase::inputs(phrase, passphrase, chain, account)
}

/// Option D recovery from a checksummed 256-bit English phrase.
#[wasm_bindgen]
pub fn root_wallet_keygen_from_mnemonic(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    mnemonic: String,
    passphrase: String,
    account_index: u32,
) -> Result<JsValue, JsValue> {
    let phrase = Zeroizing::new(mnemonic);
    let password = Zeroizing::new(passphrase);
    let (root, everyday) = option_d_inputs(&phrase, &password, chain_id, account_index)
        .map_err(|e| JsValue::from_str(&e))?;
    root_wallet_keygen(
        chain_id,
        genesis_hash_hex,
        protocol_version,
        bytes_to_hex(root.as_slice()),
        bytes_to_hex(everyday.as_slice()),
    )
}

#[test]
fn option_d_enforces_mnemonic_entropy_and_separates_roles() {
    let weak = "abandon ".repeat(11) + "about";
    assert!(option_d_inputs(&weak, "", "test", 0).is_err());
    let strong = "abandon ".repeat(23) + "art";
    let (root, everyday) = option_d_inputs(&strong, "", "test", 0).unwrap();
    let (other, next) = option_d_inputs(&strong, "", "test", 1).unwrap();
    assert_ne!(root.as_slice(), everyday.as_slice());
    assert_ne!(other.as_slice(), root.as_slice());
    assert_ne!(next.as_slice(), everyday.as_slice());
    assert_eq!(everyday.len(), 32);
    // Expected values from Python's hashlib and hmac.
    for (chain, account, expected) in [
        (
            "test",
            1,
            "b9480ecd757012e18486884d04b4f7d9211ecdef26c5ab872ebd290334aeb2aa01a9218df9749b71cd1966e7ffafbc321df63821c36f452dc72346909b831bae",
        ),
        (
            "other",
            0,
            "42e3d5368cca37edc8bf2a6c973079178b9864e3136a9776efbf995e08876fc8b87833182aa3e2751c56fed2954df046442933b6fb3b1db29eafc25e2af47a7e",
        ),
    ] {
        let (root, everyday) = option_d_inputs(&strong, "", chain, account).unwrap();
        assert_eq!(bytes_to_hex(&[&root[..], &everyday[..]].concat()), expected);
    }
}

/// Deterministically derive an Option D SLH-DSA-SHA2-256s root account + ML-DSA-87 everyday key
/// from 32-byte root entropy hex and 32-byte everyday seed hex.
#[wasm_bindgen]
pub fn root_wallet_keygen(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    root_entropy_hex: String,
    everyday_seed_hex: String,
) -> Result<JsValue, JsValue> {
    let everyday_seed_hex = Zeroizing::new(everyday_seed_hex);
    let root_entropy_hex = Zeroizing::new(root_entropy_hex);
    let domain = build_domain(chain_id, genesis_hash_hex, protocol_version)?;
    let root_entropy = secret_input(&root_entropy_hex).map_err(|e| JsValue::from_str(&e))?;
    let everyday_seed = secret_input(&everyday_seed_hex).map_err(|e| JsValue::from_str(&e))?;
    if *root_entropy == *everyday_seed {
        return Err(JsValue::from_str("independent everyday entropy required"));
    }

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

    let root_json =
        Zeroizing::new(serde_json::to_string(&root).map_err(|_| JsValue::from_str("root backup"))?);
    let everyday_json = Zeroizing::new(
        serde_json::to_string(&everyday).map_err(|_| JsValue::from_str("everyday backup"))?,
    );
    let output = to_json_js_value(&serde_json::json!({
        "address": root.address.to_string(),
        "checksummed_address": root.address.checksummed(),
        "root_public_key_hex": bytes_to_hex(&root_pk),
        "everyday_public_key_hex": bytes_to_hex(&everyday_kp.public_key),
        "chain_id": chain_id,
    }))?;
    js_sys::Reflect::set(
        &output,
        &"root_backup_json".into(),
        &JsValue::from_str(&root_json),
    )?;
    js_sys::Reflect::set(
        &output,
        &"everyday_backup_json".into(),
        &JsValue::from_str(&everyday_json),
    )?;
    Ok(output)
}

/// Sign an initial `AppointEverydayKey` control transaction (sequence 1, epoch 0 -> 1)
/// using the SLH-DSA-SHA2-256s root key and ML-DSA-87 everyday consent.
#[wasm_bindgen]
pub fn root_wallet_appoint_everyday(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    root_backup_json: String,
    everyday_backup_json: String,
    fee: u64,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let root_backup_json = Zeroizing::new(root_backup_json);
    check_wallet_fee(fee).map_err(|e| js_sys::Error::new(&e))?;
    let domain = build_domain(chain_id, genesis_hash_hex, protocol_version)?;
    let root: RootBackup = serde_json::from_str(&root_backup_json)
        .map_err(|e| JsValue::from_str(&format!("root backup parse: {e}")))?;
    let everyday: EverydayBackup = serde_json::from_str(&everyday_backup_json)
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
    everyday_backup_json: String,
    key_epoch: u64,
    quote_json: &str,
    intent_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let everyday: EverydayBackup = serde_json::from_str(&everyday_backup_json)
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
        orchard_deposit_binding: None,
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
    everyday_backup_json: String,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let everyday: EverydayBackup = serde_json::from_str(&everyday_backup_json)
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
        orchard_deposit_binding: None,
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
    everyday_backup_json: String,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let everyday: EverydayBackup = serde_json::from_str(&everyday_backup_json)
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
    everyday_backup_json: String,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let everyday: EverydayBackup = serde_json::from_str(&everyday_backup_json)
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
    everyday_backup_json: String,
    key_epoch: u64,
    fields_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let everyday: EverydayBackup = serde_json::from_str(&everyday_backup_json)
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
    everyday_backup_json: String,
    key_epoch: u64,
    family: &str,
    unsigned_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let everyday: EverydayBackup = serde_json::from_str(&everyday_backup_json)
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

// ---------------------------------------------------------------------------
// Option D typed FastPay helpers (owned deposit, cosign, transfer, unwrap)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum CosignOwnedDepositInput {
    Primary(FastLanePrimaryTransactionV1),
    Signed(SignedOwnedDepositV1),
}

pub fn sign_owned_deposit_inner(
    everyday_backup_json: &str,
    key_epoch: u64,
    deposit_json: &str,
) -> Result<FastLanePrimaryTransactionV1, String> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| format!("everyday backup parse: {e}"))?;
    let deposit: OwnedDepositV1 =
        serde_json::from_str(deposit_json).map_err(|e| format!("owned deposit parse: {e}"))?;
    check_wallet_fee(deposit.fee_pft)?;
    let input = serde_json::to_vec(&deposit).map_err(|e| format!("owned deposit encode: {e}"))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        "owned-deposit",
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| format!("everyday owned-deposit sign: {e}"))?;
    serde_json::from_slice(&signed_bytes).map_err(|e| format!("signed owned-deposit decode: {e}"))
}

/// Sign an Option D FastPay owned deposit with the appointed ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_owned_deposit(
    everyday_backup_json: String,
    key_epoch: u64,
    deposit_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let signed = sign_owned_deposit_inner(&everyday_backup_json, key_epoch, deposit_json)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

pub fn cosign_owned_deposit_inner(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    root_backup_json: &str,
    key_epoch: u64,
    signed_deposit_json: &str,
) -> Result<FastLanePrimaryTransactionV1, String> {
    let domain = build_domain_err(chain_id, genesis_hash_hex, protocol_version)?;
    let root: RootBackup =
        serde_json::from_str(root_backup_json).map_err(|e| format!("root backup parse: {e}"))?;
    let parsed: CosignOwnedDepositInput = serde_json::from_str(signed_deposit_json)
        .map_err(|e| format!("signed owned deposit parse: {e}"))?;
    let mut signed = match parsed {
        CosignOwnedDepositInput::Primary(FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::OwnedDeposit { signed },
        }) => signed,
        CosignOwnedDepositInput::Primary(_) => {
            return Err("expected OwnedDeposit primary transaction".to_string());
        }
        CosignOwnedDepositInput::Signed(signed) => signed,
    };
    check_wallet_fee(signed.deposit.fee_pft)?;
    cosign_owned_deposit(&root, &domain, key_epoch, &mut signed)
        .map_err(|e| format!("root cosign owned-deposit: {e}"))?;
    Ok(FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::OwnedDeposit { signed },
    })
}

/// Add offline SLH-DSA-SHA2-256s root co-signature to an everyday-signed FastPay owned deposit
/// for guarded Option D accounts. Accepts either `FastLanePrimaryTransactionV1` or `SignedOwnedDepositV1` JSON.
#[wasm_bindgen]
pub fn root_wallet_cosign_owned_deposit(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    root_backup_json: String,
    key_epoch: u64,
    signed_deposit_json: &str,
) -> Result<JsValue, JsValue> {
    let root_backup_json = Zeroizing::new(root_backup_json);
    let cosigned = cosign_owned_deposit_inner(
        chain_id,
        genesis_hash_hex,
        protocol_version,
        &root_backup_json,
        key_epoch,
        signed_deposit_json,
    )
    .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&cosigned)
}

pub fn sign_fastpay_transfer_inner(
    everyday_backup_json: &str,
    key_epoch: u64,
    order_json: &str,
    cancel: bool,
) -> Result<SignedOwnedTransferOrderV3, String> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| format!("everyday backup parse: {e}"))?;
    let mut order: OwnedTransferOrderV3 =
        serde_json::from_str(order_json).map_err(|e| format!("FastPay v3 order parse: {e}"))?;
    check_wallet_fee(order.fee)?;
    if !cancel && order.recovery.owner_key_epoch.is_none() {
        order.recovery.owner_key_epoch = Some(key_epoch);
    }
    let family = if cancel {
        "fastpay-cancel-transfer"
    } else {
        "fastpay-transfer"
    };
    let input = serde_json::to_vec(&order).map_err(|e| format!("FastPay v3 order encode: {e}"))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        family,
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| format!("everyday {family} sign: {e}"))?;
    serde_json::from_slice(&signed_bytes).map_err(|e| format!("signed {family} decode: {e}"))
}

/// Sign an Option D FastPay v3 owned transfer order with the appointed ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_fastpay_transfer(
    everyday_backup_json: String,
    key_epoch: u64,
    order_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let signed = sign_fastpay_transfer_inner(&everyday_backup_json, key_epoch, order_json, false)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

/// Sign an Option D FastPay v3 transfer cancellation order with the appointed ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_fastpay_cancel_transfer(
    everyday_backup_json: String,
    key_epoch: u64,
    order_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let signed = sign_fastpay_transfer_inner(&everyday_backup_json, key_epoch, order_json, true)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

pub fn sign_fastpay_unwrap_inner(
    everyday_backup_json: &str,
    key_epoch: u64,
    order_json: &str,
    cancel: bool,
) -> Result<SignedOwnedUnwrapOrderV3, String> {
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| format!("everyday backup parse: {e}"))?;
    let mut order: OwnedUnwrapOrderV3 =
        serde_json::from_str(order_json).map_err(|e| format!("FastPay v3 unwrap parse: {e}"))?;
    check_wallet_fee(order.fee)?;
    if !cancel && order.recovery.owner_key_epoch.is_none() {
        order.recovery.owner_key_epoch = Some(key_epoch);
    }
    let family = if cancel {
        "fastpay-cancel-unwrap"
    } else {
        "fastpay-unwrap"
    };
    let input = serde_json::to_vec(&order).map_err(|e| format!("FastPay v3 unwrap encode: {e}"))?;
    let signed_bytes = sign_everyday_transaction_for_hash(
        &everyday,
        key_epoch,
        family,
        &input,
        ChainHash::Sha3_384,
    )
    .map_err(|e| format!("everyday {family} sign: {e}"))?;
    serde_json::from_slice(&signed_bytes).map_err(|e| format!("signed {family} decode: {e}"))
}

/// Sign an Option D FastPay v3 owned unwrap order with the appointed ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_fastpay_unwrap(
    everyday_backup_json: String,
    key_epoch: u64,
    order_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let signed = sign_fastpay_unwrap_inner(&everyday_backup_json, key_epoch, order_json, false)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

/// Sign an Option D FastPay v3 unwrap cancellation order with the appointed ML-DSA-87 everyday key.
#[wasm_bindgen]
pub fn root_wallet_sign_fastpay_cancel_unwrap(
    everyday_backup_json: String,
    key_epoch: u64,
    order_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let signed = sign_fastpay_unwrap_inner(&everyday_backup_json, key_epoch, order_json, true)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

// ---------------------------------------------------------------------------
// Option D X-Wing message-key seed derivation & ML-DSA-87 messaging helpers
// ---------------------------------------------------------------------------

pub fn derive_message_key_seed_inner(
    root_backup_json: &str,
    chain_id: &str,
) -> Result<Zeroizing<String>, String> {
    let root: RootBackup =
        serde_json::from_str(root_backup_json).map_err(|e| format!("root backup parse: {e}"))?;
    let seed = root
        .derive_message_key_seed(chain_id)
        .map_err(|e| format!("message-key seed derive: {e}"))?;
    Ok(Zeroizing::new(bytes_to_hex(seed.as_slice())))
}

/// Deterministically derive the 32-byte X-Wing message-key seed (64 lowercase hex) from an
/// Option D `RootBackup` using canonical Contract C1 §4.3 HKDF-SHA256
/// (`salt = chain_id`, `info = "postfiat-l1-v2/message-key/v1"`).
/// Feed the returned 32-byte seed into `@noble/post-quantum` `ml_kem768_x25519.keygen(seed)`.
#[wasm_bindgen]
pub fn root_wallet_derive_message_key_seed(
    root_backup_json: String,
    chain_id: &str,
) -> Result<String, JsValue> {
    let root_backup_json = Zeroizing::new(root_backup_json);
    let seed_hex = derive_message_key_seed_inner(&root_backup_json, chain_id)
        .map_err(|e| JsValue::from_str(&e))?;
    Ok((*seed_hex).clone())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionDMessageKeyBindingInput {
    pub chain_id: String,
    pub account: String,
    pub xwing_public_key_hex: String,
    pub created_at_unix_ms: u64,
    pub key_epoch: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedMessageKeyBindingOutput {
    pub chain_id: String,
    pub account: String,
    pub xwing_public_key_hex: String,
    pub key_id_hex: String,
    pub created_at_unix_ms: u64,
    pub key_epoch: u32,
    pub sender_key_epoch: u64,
    pub signature_algorithm: u32,
    pub account_pubkey_hex: String,
    pub signature_hex: String,
    pub binding_bytes_hex: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionDEnvelopeSignInput {
    #[serde(default = "default_envelope_version")]
    pub version: u32,
    pub header_bytes_hex: String,
    #[serde(default)]
    pub encryption_header_bytes_hex: String,
    #[serde(default)]
    pub body_bytes_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedEnvelopeMlDsa87Output {
    pub version: u32,
    pub signature_algorithm: u32,
    pub sender_key_epoch: u64,
    pub sender_pubkey_hex: String,
    pub signature_hex: String,
    pub envelope_bytes_hex: String,
    pub cid_bin_hex: String,
    pub cid_multibase: String,
    pub metadata_hash_sha3_384_hex: String,
}

fn pb_encode_varint(mut value: u64, out: &mut Vec<u8>) {
    while value > 0x7f {
        out.push(((value & 0x7f) as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn pb_decode_varint(buf: &[u8], offset: &mut usize) -> Result<u64, String> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        if *offset >= buf.len() {
            return Err("truncated protobuf varint".to_string());
        }
        let byte = buf[*offset];
        *offset += 1;
        if shift > 63 || (shift == 63 && byte > 1) {
            return Err("protobuf varint overflow".to_string());
        }
        result |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(result);
        }
        shift += 7;
    }
}

fn pb_varint(field_num: u32, value: u64, out: &mut Vec<u8>) {
    if value == 0 {
        return;
    }
    pb_encode_varint(u64::from(field_num) << 3, out);
    pb_encode_varint(value, out);
}

fn pb_bytes(field_num: u32, value: &[u8], out: &mut Vec<u8>) {
    if value.is_empty() {
        return;
    }
    pb_encode_varint((u64::from(field_num) << 3) | 2, out);
    pb_encode_varint(value.len() as u64, out);
    out.extend_from_slice(value);
}

fn pb_string(field_num: u32, value: &str, out: &mut Vec<u8>) {
    pb_bytes(field_num, value.as_bytes(), out);
}

fn compute_option_d_key_binding_preimage(
    chain_id: &str,
    account: &str,
    xwing_public_key: &[u8],
    key_id: &[u8; 32],
    created_at_unix_ms: u64,
    key_epoch: u32,
    sender_key_epoch: u64,
) -> Vec<u8> {
    let chain_b = chain_id.as_bytes();
    let acct_b = account.as_bytes();
    let mut out = Vec::with_capacity(
        DOMAIN_MESSAGE_KEY_BIND.len()
            + 1
            + 4
            + chain_b.len()
            + 4
            + acct_b.len()
            + xwing_public_key.len()
            + 32
            + 8
            + 4
            + 8,
    );
    out.extend_from_slice(DOMAIN_MESSAGE_KEY_BIND);
    out.push(0u8);
    out.extend_from_slice(&(chain_b.len() as u32).to_be_bytes());
    out.extend_from_slice(chain_b);
    out.extend_from_slice(&(acct_b.len() as u32).to_be_bytes());
    out.extend_from_slice(acct_b);
    out.extend_from_slice(xwing_public_key);
    out.extend_from_slice(key_id);
    out.extend_from_slice(&created_at_unix_ms.to_be_bytes());
    out.extend_from_slice(&key_epoch.to_be_bytes());
    if sender_key_epoch > 0 {
        out.extend_from_slice(&sender_key_epoch.to_be_bytes());
    }
    out
}

fn inspect_message_header_sender(header_bytes: &[u8]) -> Result<(String, u64), String> {
    let mut offset = 0usize;
    let mut sender_account = String::new();
    let mut sender_key_epoch = 0u64;
    while offset < header_bytes.len() {
        let tag = pb_decode_varint(header_bytes, &mut offset)?;
        let field_num = u32::try_from(tag >> 3).map_err(|_| "header field number overflow")?;
        let wire_type = tag & 0x07;
        if field_num == 0 {
            return Err("invalid protobuf field number 0 in MessageHeader".to_string());
        }
        match wire_type {
            0 => {
                let value = pb_decode_varint(header_bytes, &mut offset)?;
                if field_num == 17 {
                    sender_key_epoch = value;
                }
            }
            2 => {
                let len = usize::try_from(pb_decode_varint(header_bytes, &mut offset)?)
                    .map_err(|_| "header length overflow")?;
                if offset
                    .checked_add(len)
                    .is_none_or(|end| end > header_bytes.len())
                {
                    return Err("truncated MessageHeader field".to_string());
                }
                let slice = &header_bytes[offset..offset + len];
                offset += len;
                if field_num == 9 {
                    sender_account = std::str::from_utf8(slice)
                        .map_err(|_| "MessageHeader.sender_account is not valid UTF-8")?
                        .to_string();
                }
            }
            1 => {
                if offset + 8 > header_bytes.len() {
                    return Err("truncated 64-bit MessageHeader field".to_string());
                }
                offset += 8;
            }
            5 => {
                if offset + 4 > header_bytes.len() {
                    return Err("truncated 32-bit MessageHeader field".to_string());
                }
                offset += 4;
            }
            _ => return Err(format!("unsupported protobuf wire type {wire_type}")),
        }
    }
    Ok((sender_account, sender_key_epoch))
}

pub fn sign_message_key_binding_inner(
    everyday_backup_json: &str,
    sender_key_epoch: u64,
    binding_input_json: &str,
) -> Result<SignedMessageKeyBindingOutput, String> {
    if sender_key_epoch == 0 {
        return Err("Option D MessageKeyBinding requires sender_key_epoch >= 1".to_string());
    }
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| format!("everyday backup parse: {e}"))?;
    let input: OptionDMessageKeyBindingInput = serde_json::from_str(binding_input_json)
        .map_err(|e| format!("message key binding input parse: {e}"))?;
    if input.chain_id.is_empty() || input.chain_id.len() > 255 {
        return Err("invalid chain_id".to_string());
    }
    if !RootAddress::is_canonical(&input.account) {
        return Err("Option D MessageKeyBinding account must be canonical pf<64-hex>".to_string());
    }
    if input.key_epoch == 0 {
        return Err("MessageKeyBinding key_epoch must be >= 1".to_string());
    }
    let xwing_pk = hex_to_bytes(&input.xwing_public_key_hex)
        .map_err(|e| format!("xwing_public_key hex decode: {e}"))?;
    if xwing_pk.len() != XWING_PUBKEY_BYTES {
        return Err(format!(
            "xwing_public_key must be {XWING_PUBKEY_BYTES} bytes, got {}",
            xwing_pk.len()
        ));
    }

    let kp = everyday
        .restore()
        .map_err(|e| format!("everyday backup restore: {e}"))?;
    if kp.scheme != EVERYDAY {
        return Err("Option D MessageKeyBinding requires an ML-DSA-87 everyday key".to_string());
    }

    postfiat_crypto_provider::mlkem::check_xwing_public(&xwing_pk)?;
    let key_id: [u8; 32] = Sha256::digest(&xwing_pk).into();
    let preimage = compute_option_d_key_binding_preimage(
        &input.chain_id,
        &input.account,
        &xwing_pk,
        &key_id,
        input.created_at_unix_ms,
        input.key_epoch,
        sender_key_epoch,
    );
    let sig = signature::sign(EVERYDAY, &kp.private_key, b"", &preimage)
        .map_err(|e| format!("ML-DSA-87 key-binding sign failed: {e}"))?;
    signature::verify(EVERYDAY, &kp.public_key, b"", &preimage, &sig)
        .map_err(|e| format!("ML-DSA-87 key-binding self-verify failed: {e}"))?;

    let mut binding_bytes = Vec::with_capacity(
        input.chain_id.len()
            + input.account.len()
            + xwing_pk.len()
            + kp.public_key.len()
            + sig.len()
            + 96,
    );
    pb_string(1, &input.chain_id, &mut binding_bytes);
    pb_string(2, &input.account, &mut binding_bytes);
    pb_bytes(3, &xwing_pk, &mut binding_bytes);
    pb_bytes(4, &key_id, &mut binding_bytes);
    pb_varint(5, input.created_at_unix_ms, &mut binding_bytes);
    pb_varint(6, u64::from(input.key_epoch), &mut binding_bytes);
    pb_varint(
        7,
        u64::from(SIGNATURE_ALGORITHM_ML_DSA_87),
        &mut binding_bytes,
    );
    pb_bytes(8, &kp.public_key, &mut binding_bytes);
    pb_bytes(9, &sig, &mut binding_bytes);
    pb_varint(10, sender_key_epoch, &mut binding_bytes);

    Ok(SignedMessageKeyBindingOutput {
        chain_id: input.chain_id,
        account: input.account,
        xwing_public_key_hex: bytes_to_hex(&xwing_pk),
        key_id_hex: bytes_to_hex(&key_id),
        created_at_unix_ms: input.created_at_unix_ms,
        key_epoch: input.key_epoch,
        sender_key_epoch,
        signature_algorithm: SIGNATURE_ALGORITHM_ML_DSA_87,
        account_pubkey_hex: bytes_to_hex(&kp.public_key),
        signature_hex: bytes_to_hex(&sig),
        binding_bytes_hex: bytes_to_hex(&binding_bytes),
    })
}

/// Sign a `postfiat.message.v1.MessageKeyBinding` for an Option D `pf<64-hex>` account using
/// the appointed ML-DSA-87 everyday key (`SIGNATURE_ALGORITHM_ML_DSA_87 = 2`, `sender_key_epoch >= 1`).
#[wasm_bindgen]
pub fn root_wallet_sign_message_key_binding(
    everyday_backup_json: String,
    key_epoch: u64,
    binding_input_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let signed =
        sign_message_key_binding_inner(&everyday_backup_json, key_epoch, binding_input_json)
            .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

pub fn sign_envelope_mldsa87_inner(
    everyday_backup_json: &str,
    key_epoch: u64,
    envelope_input_json: &str,
) -> Result<SignedEnvelopeMlDsa87Output, String> {
    if key_epoch == 0 {
        return Err("Option D ML-DSA-87 envelope signing requires key_epoch >= 1".to_string());
    }
    let everyday: EverydayBackup = serde_json::from_str(everyday_backup_json)
        .map_err(|e| format!("everyday backup parse: {e}"))?;
    let input: OptionDEnvelopeSignInput = serde_json::from_str(envelope_input_json)
        .map_err(|e| format!("envelope sign input parse: {e}"))?;
    if input.version != 1 {
        return Err(format!("unsupported Envelope version {}", input.version));
    }
    let header_bytes = hex_to_bytes(&input.header_bytes_hex)
        .map_err(|e| format!("header_bytes hex decode: {e}"))?;
    if header_bytes.is_empty() {
        return Err("header_bytes must be non-empty".to_string());
    }
    let encryption_header_bytes = if input.encryption_header_bytes_hex.is_empty() {
        Vec::new()
    } else {
        hex_to_bytes(&input.encryption_header_bytes_hex)
            .map_err(|e| format!("encryption_header_bytes hex decode: {e}"))?
    };
    let body_bytes = if input.body_bytes_hex.is_empty() {
        Vec::new()
    } else {
        hex_to_bytes(&input.body_bytes_hex).map_err(|e| format!("body_bytes hex decode: {e}"))?
    };

    // Zero re-serialization check: inspect header_bytes without re-encoding it.
    let (sender_account, header_sender_key_epoch) = inspect_message_header_sender(&header_bytes)?;
    if !RootAddress::is_canonical(&sender_account) {
        return Err(
            "Option D ML-DSA-87 envelope MessageHeader.sender_account must be canonical pf<64-hex>"
                .to_string(),
        );
    }
    if header_sender_key_epoch != 0 && header_sender_key_epoch != key_epoch {
        return Err(format!(
            "MessageHeader.sender_key_epoch ({header_sender_key_epoch}) does not match signing key_epoch ({key_epoch})"
        ));
    }

    let kp = everyday
        .restore()
        .map_err(|e| format!("everyday backup restore: {e}"))?;
    if kp.scheme != EVERYDAY {
        return Err("Option D envelope signing requires an ML-DSA-87 everyday key".to_string());
    }

    let preimage = envelope_signing_preimage(
        input.version,
        &header_bytes,
        &encryption_header_bytes,
        &body_bytes,
    );
    let sig = signature::sign(EVERYDAY, &kp.private_key, b"", &preimage)
        .map_err(|e| format!("ML-DSA-87 envelope sign failed: {e}"))?;
    signature::verify(EVERYDAY, &kp.public_key, b"", &preimage, &sig)
        .map_err(|e| format!("ML-DSA-87 envelope self-verify failed: {e}"))?;

    let envelope_bytes = encode_envelope(
        input.version,
        &header_bytes,
        &encryption_header_bytes,
        &body_bytes,
        SIGNATURE_ALGORITHM_ML_DSA_87,
        &kp.public_key,
        &sig,
    );
    if envelope_bytes.len() > MAX_SINGLE_ENVELOPE_BYTES {
        return Err(format!(
            "signed Envelope exceeds 1 MiB cap: {} bytes",
            envelope_bytes.len()
        ));
    }
    let (cid_bin, cid_multibase) = cidv1_raw_from_bytes(&envelope_bytes);
    let metadata_hash_sha3_384_hex = sha3_384_hex(&envelope_bytes);

    Ok(SignedEnvelopeMlDsa87Output {
        version: input.version,
        signature_algorithm: SIGNATURE_ALGORITHM_ML_DSA_87,
        sender_key_epoch: key_epoch,
        sender_pubkey_hex: bytes_to_hex(&kp.public_key),
        signature_hex: bytes_to_hex(&sig),
        envelope_bytes_hex: bytes_to_hex(&envelope_bytes),
        cid_bin_hex: bytes_to_hex(&cid_bin),
        cid_multibase,
        metadata_hash_sha3_384_hex,
    })
}

/// Sign a raw `postfiat.message.v1.Envelope` (zero re-serialization) using an Option D
/// ML-DSA-87 everyday key (`SIGNATURE_ALGORITHM_ML_DSA_87 = 2`).
#[wasm_bindgen]
pub fn root_wallet_sign_envelope_mldsa87(
    everyday_backup_json: String,
    key_epoch: u64,
    envelope_input_json: &str,
) -> Result<JsValue, JsValue> {
    let everyday_backup_json = Zeroizing::new(everyday_backup_json);
    let signed = sign_envelope_mldsa87_inner(&everyday_backup_json, key_epoch, envelope_input_json)
        .map_err(|e| JsValue::from_str(&e))?;
    to_json_js_value(&signed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_types::root_accounts::{everyday_lane_context, EverydayIntent, ROOT};
    use postfiat_types::{
        FastPayOrderRecoveryV1, FastSwapChainDomainV1, FastSwapOpaqueHashV1,
        OwnedCertificateDomain, OwnedObjectRef, OwnedOutputSpec, FASTPAY_ORDER_RECOVERY_SCHEMA_V1,
        OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3, OWNED_DEPOSIT_CONTEXT_V1,
    };

    fn test_domain() -> (Domain, String) {
        let genesis = [0x42u8; 48];
        let genesis_hex = bytes_to_hex(&genesis);
        (
            Domain {
                chain_id: "postfiat-devnet-2".to_string(),
                chain_hash: ChainHash::Sha3_384,
                genesis,
                protocol_version: 1,
            },
            genesis_hex,
        )
    }

    fn test_backups(domain: &Domain) -> (RootBackup, String, EverydayBackup, String) {
        let root_entropy = [0x10u8; 32];
        let everyday_seed = [0x22u8; 32];
        let root = RootBackup::from_entropy(domain, &root_entropy).expect("root backup");
        let everyday = EverydayBackup::from_seed(&everyday_seed).expect("everyday backup");
        let root_json = serde_json::to_string(&root).expect("root json");
        let everyday_json = serde_json::to_string(&everyday).expect("everyday json");
        (root, root_json, everyday, everyday_json)
    }

    fn test_owned_deposit(
        domain: &Domain,
        root: &RootBackup,
        everyday: &EverydayBackup,
    ) -> OwnedDepositV1 {
        let pubkey = everyday.restore().expect("everyday kp").public_key;
        OwnedDepositV1 {
            everyday_intent: Some(EverydayIntent {
                chain_hash: ChainHash::Sha3_384,
                epoch: 1,
            }),
            domain: FastSwapChainDomainV1 {
                chain_id: domain.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
                protocol_version: domain.protocol_version,
            },
            source_address: root.address.to_string(),
            source_pubkey: pubkey.clone(),
            sequence: 2,
            fee_pft: 500,
            destination_owner_pubkey: pubkey,
            asset: "PFT".to_string(),
            amount_atoms: 1_000_000,
            valid_through_height: 200,
            nonce: [0x55u8; 32],
        }
    }

    fn test_cert_domain(domain: &Domain, genesis_hex: &str) -> OwnedCertificateDomain {
        OwnedCertificateDomain {
            schema: OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: domain.chain_id.clone(),
            genesis_hash: genesis_hex.to_string(),
            protocol_version: domain.protocol_version,
            registry_id: "77".repeat(48),
        }
    }

    #[test]
    fn option_d_owned_deposit_sign_and_cosign_roundtrip() {
        let (domain, genesis_hex) = test_domain();
        let (root, root_json, everyday, everyday_json) = test_backups(&domain);
        let deposit = test_owned_deposit(&domain, &root, &everyday);
        let deposit_json = serde_json::to_string(&deposit).expect("deposit json");

        let primary =
            sign_owned_deposit_inner(&everyday_json, 1, &deposit_json).expect("sign owned deposit");
        let FastLanePrimaryOperationV1::OwnedDeposit { ref signed } = primary.operation else {
            panic!("expected OwnedDeposit operation");
        };
        assert_eq!(signed.algorithm_id, EVERYDAY.algorithm_id());
        assert_eq!(signed.signature.len(), EVERYDAY.signature_len());

        // Cosign directly from FastLanePrimaryTransactionV1 JSON (output of sign_owned_deposit)
        let primary_json = serde_json::to_string(&primary).expect("primary json");
        let cosigned = cosign_owned_deposit_inner(
            &domain.chain_id,
            &genesis_hex,
            domain.protocol_version,
            &root_json,
            1,
            &primary_json,
        )
        .expect("cosign from primary json");
        let FastLanePrimaryOperationV1::OwnedDeposit { signed: dual } = cosigned.operation else {
            panic!("expected cosigned OwnedDeposit");
        };
        assert_eq!(
            dual.signature.len(),
            EVERYDAY.signature_len() + ROOT.signature_len()
        );
        let signing_bytes = dual.deposit.signing_bytes().expect("signing bytes");
        let ctx = everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1);
        signature::verify(
            EVERYDAY,
            &dual.deposit.source_pubkey,
            &ctx,
            &signing_bytes,
            &dual.signature[..EVERYDAY.signature_len()],
        )
        .expect("everyday sig verifies");
        signature::verify(
            ROOT,
            &root.public_key(&domain).expect("root pk"),
            &ctx,
            &signing_bytes,
            &dual.signature[EVERYDAY.signature_len()..],
        )
        .expect("root cosign verifies");

        // Also accepts bare SignedOwnedDepositV1 JSON
        let bare_json = serde_json::to_string(signed).expect("bare signed json");
        let cosigned_bare = cosign_owned_deposit_inner(
            &domain.chain_id,
            &genesis_hex,
            domain.protocol_version,
            &root_json,
            1,
            &bare_json,
        )
        .expect("cosign from bare SignedOwnedDepositV1");
        let FastLanePrimaryOperationV1::OwnedDeposit { signed: dual_bare } =
            cosigned_bare.operation
        else {
            panic!("expected cosigned OwnedDeposit");
        };
        assert_eq!(
            dual_bare.signature.len(),
            EVERYDAY.signature_len() + ROOT.signature_len()
        );

        // Wrong epoch must fail closed
        assert!(cosign_owned_deposit_inner(
            &domain.chain_id,
            &genesis_hex,
            domain.protocol_version,
            &root_json,
            2,
            &primary_json,
        )
        .is_err());
    }

    #[test]
    fn option_d_fastpay_transfer_and_cancel_signing() {
        let (domain, genesis_hex) = test_domain();
        let (_root, _root_json, everyday, everyday_json) = test_backups(&domain);
        let kp = everyday.restore().expect("everyday kp");
        let pubkey_hex = bytes_to_hex(&kp.public_key);

        let order = OwnedTransferOrderV3 {
            domain: test_cert_domain(&domain, &genesis_hex),
            inputs: vec![OwnedObjectRef {
                id: "aa".repeat(32),
                version: 1,
            }],
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: pubkey_hex.clone(),
                value: 9_000,
                asset: "PFT".to_string(),
            }],
            fee: 100,
            nonce: 7,
            memos: vec![],
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: None, // defaulted to signing key_epoch (1)
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 3,
                valid_from_height: 100,
                expires_at_height: 200,
                recovery_closes_at_height: 260,
                lock_id: String::new(),
            },
        };
        let order_json = serde_json::to_string(&order).expect("order json");
        let signed = sign_fastpay_transfer_inner(&everyday_json, 1, &order_json, false)
            .expect("sign fastpay transfer");
        assert_eq!(signed.owner_pubkey_hex, pubkey_hex);
        assert_eq!(signed.order.recovery.owner_key_epoch, Some(1));
        assert!(!signed.order.recovery.lock_id.is_empty());

        let sig_bytes = hex_to_bytes(&signed.owner_signature_hex).expect("sig hex");
        assert_eq!(sig_bytes.len(), EVERYDAY.signature_len());
        let ctx = everyday_lane_context(postfiat_execution::OWNED_TRANSFER_CONTEXT_V3, 1);
        signature::verify(
            EVERYDAY,
            &kp.public_key,
            &ctx,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&signed.order),
            &sig_bytes,
        )
        .expect("fastpay transfer signature verifies");

        // Cancel transfer at a newer epoch (epoch 2 cancelling order created at epoch 1)
        let locked_order_json = serde_json::to_string(&signed.order).expect("locked order json");
        let cancelled = sign_fastpay_transfer_inner(&everyday_json, 2, &locked_order_json, true)
            .expect("sign fastpay cancel transfer");
        let cancel_sig = hex_to_bytes(&cancelled.owner_signature_hex).expect("cancel sig hex");
        let cancel_ctx = everyday_lane_context(postfiat_execution::OWNED_TRANSFER_CONTEXT_V3, 2);
        signature::verify(
            EVERYDAY,
            &kp.public_key,
            &cancel_ctx,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&cancelled.order),
            &cancel_sig,
        )
        .expect("cancel transfer signature verifies");

        // Non-cancel transfer with mismatched owner_key_epoch must fail closed
        assert!(sign_fastpay_transfer_inner(&everyday_json, 2, &locked_order_json, false).is_err());
    }

    #[test]
    fn option_d_fastpay_unwrap_and_cancel_signing() {
        let (domain, genesis_hex) = test_domain();
        let (root, _root_json, everyday, everyday_json) = test_backups(&domain);
        let kp = everyday.restore().expect("everyday kp");
        let pubkey_hex = bytes_to_hex(&kp.public_key);

        let order = OwnedUnwrapOrderV3 {
            domain: test_cert_domain(&domain, &genesis_hex),
            inputs: vec![OwnedObjectRef {
                id: "bb".repeat(32),
                version: 2,
            }],
            to_address: root.address.to_string(),
            amount: 5_000,
            asset: "PFT".to_string(),
            fee: 100,
            nonce: 9,
            memos: vec![],
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 3,
                valid_from_height: 100,
                expires_at_height: 200,
                recovery_closes_at_height: 260,
                lock_id: String::new(),
            },
        };
        let order_json = serde_json::to_string(&order).expect("unwrap order json");
        let signed = sign_fastpay_unwrap_inner(&everyday_json, 1, &order_json, false)
            .expect("sign fastpay unwrap");
        assert_eq!(signed.owner_pubkey_hex, pubkey_hex);
        assert_eq!(signed.order.recovery.owner_key_epoch, Some(1));
        assert!(!signed.order.recovery.lock_id.is_empty());

        let sig_bytes = hex_to_bytes(&signed.owner_signature_hex).expect("sig hex");
        assert_eq!(sig_bytes.len(), EVERYDAY.signature_len());
        let ctx = everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1);
        signature::verify(
            EVERYDAY,
            &kp.public_key,
            &ctx,
            &postfiat_execution::owned_unwrap_v3_signing_bytes(&signed.order),
            &sig_bytes,
        )
        .expect("fastpay unwrap signature verifies");

        // Cancel unwrap at epoch 2
        let locked_json = serde_json::to_string(&signed.order).expect("locked unwrap json");
        let cancelled = sign_fastpay_unwrap_inner(&everyday_json, 2, &locked_json, true)
            .expect("sign fastpay cancel unwrap");
        let cancel_sig = hex_to_bytes(&cancelled.owner_signature_hex).expect("cancel sig");
        let cancel_ctx = everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 2);
        signature::verify(
            EVERYDAY,
            &kp.public_key,
            &cancel_ctx,
            &postfiat_execution::owned_unwrap_v3_signing_bytes(&cancelled.order),
            &cancel_sig,
        )
        .expect("cancel unwrap signature verifies");
    }

    #[test]
    fn option_d_message_key_seed_matches_c1_vector_and_rejects_chain_mismatch() {
        let (domain, _genesis_hex) = test_domain();
        let (_root, root_json, _everyday, _everyday_json) = test_backups(&domain);

        // Matches Contract C1 §4.3 V5 vector for entropy = 0x10 * 32, chain_id = "postfiat-devnet-2".
        const EXPECTED_C1_KEM_SEED: &str =
            "430e4662271619e3e43878bddafd267013540a0e72aec34a4eeb1225af12199a";
        let seed_hex = derive_message_key_seed_inner(&root_json, "postfiat-devnet-2")
            .expect("derive message key seed");
        assert_eq!(seed_hex.as_str(), EXPECTED_C1_KEM_SEED);

        // Agrees byte-for-byte with unified_kdf::derive_c1_message_key_seed.
        let direct =
            crate::unified_kdf::derive_c1_message_key_seed(&[0x10u8; 32], "postfiat-devnet-2")
                .expect("direct c1 seed");
        assert_eq!(bytes_to_hex(direct.as_slice()), EXPECTED_C1_KEM_SEED);

        // Mismatched chain_id must fail closed.
        assert!(derive_message_key_seed_inner(&root_json, "postfiat-mainnet").is_err());
    }

    #[test]
    fn option_d_message_key_binding_mldsa87_roundtrip_and_refusals() {
        let (domain, _genesis_hex) = test_domain();
        let (root, _root_json, everyday, everyday_json) = test_backups(&domain);
        let kp = everyday.restore().expect("everyday kp");
        let xwing_pk = vec![0x1Au8; XWING_PUBKEY_BYTES];
        let input = serde_json::json!({
            "chain_id": domain.chain_id,
            "account": root.address.to_string(),
            "xwing_public_key_hex": bytes_to_hex(&xwing_pk),
            "created_at_unix_ms": 1_764_202_000_000u64,
            "key_epoch": 1u32,
        })
        .to_string();

        let signed = sign_message_key_binding_inner(&everyday_json, 1, &input)
            .expect("sign message key binding");
        assert_eq!(signed.signature_algorithm, SIGNATURE_ALGORITHM_ML_DSA_87);
        assert_eq!(signed.sender_key_epoch, 1);
        assert_eq!(signed.account_pubkey_hex, bytes_to_hex(&kp.public_key));
        let sig_bytes = hex_to_bytes(&signed.signature_hex).expect("sig bytes");
        assert_eq!(sig_bytes.len(), EVERYDAY.signature_len());

        // Verify FIPS 204 pure ML-DSA-87 (empty context) signature over exact C1 §4.3 Option D preimage.
        let key_id: [u8; 32] = Sha256::digest(&xwing_pk).into();
        let expected_preimage = compute_option_d_key_binding_preimage(
            &domain.chain_id,
            &root.address.to_string(),
            &xwing_pk,
            &key_id,
            1_764_202_000_000,
            1,
            1,
        );
        signature::verify(
            EVERYDAY,
            &kp.public_key,
            b"",
            &expected_preimage,
            &sig_bytes,
        )
        .expect("key binding ML-DSA-87 signature verifies");

        // Refusals: epoch 0, wrong X-Wing pubkey length, legacy 42-char account
        assert!(sign_message_key_binding_inner(&everyday_json, 0, &input).is_err());
        let bad_xwing = serde_json::json!({
            "chain_id": domain.chain_id,
            "account": root.address.to_string(),
            "xwing_public_key_hex": "1a".repeat(32),
            "created_at_unix_ms": 1_764_202_000_000u64,
            "key_epoch": 1u32,
        })
        .to_string();
        assert!(sign_message_key_binding_inner(&everyday_json, 1, &bad_xwing).is_err());
        let legacy_acct = serde_json::json!({
            "chain_id": domain.chain_id,
            "account": format!("pf{}", "33".repeat(20)),
            "xwing_public_key_hex": bytes_to_hex(&xwing_pk),
            "created_at_unix_ms": 1_764_202_000_000u64,
            "key_epoch": 1u32,
        })
        .to_string();
        assert!(sign_message_key_binding_inner(&everyday_json, 1, &legacy_acct).is_err());
    }

    #[test]
    fn option_d_envelope_mldsa87_roundtrip_and_refusals() {
        let (domain, _genesis_hex) = test_domain();
        let (root, _root_json, everyday, everyday_json) = test_backups(&domain);
        let kp = everyday.restore().expect("everyday kp");

        // Build a canonical MessageHeader with Option D sender_account (field 9) + sender_key_epoch=1 (field 17).
        let mut header_bytes = Vec::new();
        pb_varint(1, 1, &mut header_bytes);
        pb_string(2, &domain.chain_id, &mut header_bytes);
        pb_string(3, "pf.message.text.v1", &mut header_bytes);
        pb_varint(4, 100, &mut header_bytes);
        pb_varint(5, 4, &mut header_bytes);
        pb_varint(6, 1, &mut header_bytes);
        pb_varint(7, 1, &mut header_bytes);
        pb_varint(8, 1, &mut header_bytes);
        pb_string(9, &root.address.to_string(), &mut header_bytes);
        pb_varint(10, 1_764_202_000_000, &mut header_bytes);
        pb_varint(17, 1, &mut header_bytes);

        let body_bytes = b"hello option d".to_vec();
        let input = serde_json::json!({
            "version": 1u32,
            "header_bytes_hex": bytes_to_hex(&header_bytes),
            "encryption_header_bytes_hex": "",
            "body_bytes_hex": bytes_to_hex(&body_bytes),
        })
        .to_string();

        let signed = sign_envelope_mldsa87_inner(&everyday_json, 1, &input)
            .expect("sign ML-DSA-87 envelope");
        assert_eq!(signed.version, 1);
        assert_eq!(signed.signature_algorithm, SIGNATURE_ALGORITHM_ML_DSA_87);
        assert_eq!(signed.sender_key_epoch, 1);
        assert_eq!(signed.sender_pubkey_hex, bytes_to_hex(&kp.public_key));
        let sig_bytes = hex_to_bytes(&signed.signature_hex).expect("sig bytes");
        assert_eq!(sig_bytes.len(), EVERYDAY.signature_len());

        let preimage = envelope_signing_preimage(1, &header_bytes, &[], &body_bytes);
        signature::verify(EVERYDAY, &kp.public_key, b"", &preimage, &sig_bytes)
            .expect("envelope ML-DSA-87 signature verifies");

        let env_bytes = hex_to_bytes(&signed.envelope_bytes_hex).expect("env bytes");
        let (cid_bin, cid_b32) = cidv1_raw_from_bytes(&env_bytes);
        assert_eq!(signed.cid_bin_hex, bytes_to_hex(&cid_bin));
        assert_eq!(signed.cid_multibase, cid_b32);
        assert_eq!(signed.metadata_hash_sha3_384_hex, sha3_384_hex(&env_bytes));

        // Mismatched key_epoch vs MessageHeader.sender_key_epoch (1) must fail closed
        assert!(sign_envelope_mldsa87_inner(&everyday_json, 2, &input).is_err());
        // Epoch 0 must fail closed
        assert!(sign_envelope_mldsa87_inner(&everyday_json, 0, &input).is_err());

        // Legacy pf<40-hex> sender_account in header must be refused by Option D signer
        let mut legacy_hdr = Vec::new();
        pb_varint(1, 1, &mut legacy_hdr);
        pb_string(9, &format!("pf{}", "33".repeat(20)), &mut legacy_hdr);
        let legacy_input = serde_json::json!({
            "version": 1u32,
            "header_bytes_hex": bytes_to_hex(&legacy_hdr),
            "body_bytes_hex": bytes_to_hex(&body_bytes),
        })
        .to_string();
        assert!(sign_envelope_mldsa87_inner(&everyday_json, 1, &legacy_input).is_err());
    }
}

#[test]
fn option_d_secret_input_is_bounded_and_wiped() {
    use zeroize::{Zeroize, ZeroizeOnDrop};
    fn on_drop<T: ZeroizeOnDrop>() {}
    on_drop::<RootBackup>();
    on_drop::<EverydayBackup>();
    assert!(secret_input(&"ab".repeat(16)).is_err());
    let mut secret = secret_input(&"ab".repeat(32)).unwrap();
    secret.zeroize();
    assert_eq!(*secret, [0; 32]);
}
