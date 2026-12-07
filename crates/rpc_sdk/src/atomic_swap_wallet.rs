use super::wallet_sdk::WalletAccount;
use super::*;

pub fn wallet_sign_atomic_swap_from_quote<'a>(
    owner_0_backup: impl Into<WalletAccount<'a>>,
    owner_1_backup: impl Into<WalletAccount<'a>>,
    quote_request: &RpcRequest,
    quote: &AtomicSwapFeeQuoteSummary,
) -> Result<postfiat_types::SignedAtomicSwapTransaction, WalletSdkError> {
    wallet_sign_atomic_swap_from_quote_with_fee_limit(
        WalletFeeLimit::default(),
        owner_0_backup,
        owner_1_backup,
        quote_request,
        quote,
    )
}

pub fn wallet_sign_atomic_swap_from_quote_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    owner_0_backup: impl Into<WalletAccount<'a>>,
    owner_1_backup: impl Into<WalletAccount<'a>>,
    quote_request: &RpcRequest,
    quote: &AtomicSwapFeeQuoteSummary,
) -> Result<postfiat_types::SignedAtomicSwapTransaction, WalletSdkError> {
    fee_limit.check(quote.unsigned_transaction.leg_0.fee)?;
    fee_limit.check(quote.unsigned_transaction.leg_1.fee)?;
    validate_atomic_swap_quote_summary_for_request(quote, quote_request).map_err(|error| {
        WalletSdkError::new(format!(
            "atomic swap quote does not match its request: {error}"
        ))
    })?;
    let mut unsigned = quote.unsigned_transaction.clone();
    let owner_0_backup = owner_0_backup.into();
    let owner_1_backup = owner_1_backup.into();
    unsigned.leg_0.everyday_intent =
        owner_0_backup.everyday_intent(unsigned.leg_0.everyday_intent)?;
    unsigned.leg_1.everyday_intent =
        owner_1_backup.everyday_intent(unsigned.leg_1.everyday_intent)?;
    let key_0 = owner_0_backup.key(
        &unsigned.chain_id,
        &unsigned.genesis_hash,
        unsigned.protocol_version,
    )?;
    let key_1 = owner_1_backup.key(
        &unsigned.chain_id,
        &unsigned.genesis_hash,
        unsigned.protocol_version,
    )?;
    let owner_0 = owner_0_backup.address(&key_0.public_key);
    let owner_1 = owner_1_backup.address(&key_1.public_key);
    if unsigned.leg_0.owner != owner_0 {
        return Err(WalletSdkError::new(format!(
            "atomic swap leg_0 owner `{}` does not match wallet address `{owner_0}`",
            unsigned.leg_0.owner
        )));
    }
    if unsigned.leg_1.owner != owner_1 {
        return Err(WalletSdkError::new(format!(
            "atomic swap leg_1 owner `{}` does not match wallet address `{owner_1}`",
            unsigned.leg_1.owner
        )));
    }
    if unsigned.signature_algorithm_id != key_0.scheme.algorithm_id()
        || unsigned.signature_algorithm_id != key_1.scheme.algorithm_id()
    {
        return Err(WalletSdkError::new(
            "atomic swap authorization algorithms must match signature_algorithm_id",
        ));
    }
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    let error = "atomic swap wallet signature self-verification failed";
    let signature_0 = owner_0_backup.sign(
        &key_0,
        postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        error,
    )?;
    let signature_1 = owner_1_backup.sign(
        &key_1,
        postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        error,
    )?;
    let signed = postfiat_types::SignedAtomicSwapTransaction {
        authorization_0: postfiat_types::AtomicSwapAuthorization {
            everyday_approval: None,
            owner: owner_0,
            algorithm_id: key_0.scheme.algorithm_id().to_string(),
            public_key_hex: crypto_bytes_to_hex(&key_0.public_key),
            signature_hex: crypto_bytes_to_hex(&signature_0),
        },
        authorization_1: postfiat_types::AtomicSwapAuthorization {
            everyday_approval: None,
            owner: owner_1,
            algorithm_id: key_1.scheme.algorithm_id().to_string(),
            public_key_hex: crypto_bytes_to_hex(&key_1.public_key),
            signature_hex: crypto_bytes_to_hex(&signature_1),
        },
        unsigned,
    };
    signed.validate().map_err(WalletSdkError::new)?;
    Ok(signed)
}
