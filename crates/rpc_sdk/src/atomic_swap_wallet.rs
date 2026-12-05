use super::wallet_sdk::{derive_account_signing_key, sign_account_bytes};
use super::*;

pub fn wallet_sign_atomic_swap_from_quote(
    owner_0_backup: &WalletBackupFile,
    owner_1_backup: &WalletBackupFile,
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

pub fn wallet_sign_atomic_swap_from_quote_with_fee_limit(
    fee_limit: WalletFeeLimit,
    owner_0_backup: &WalletBackupFile,
    owner_1_backup: &WalletBackupFile,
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
    let unsigned = quote.unsigned_transaction.clone();
    if owner_0_backup.chain_id != unsigned.chain_id || owner_1_backup.chain_id != unsigned.chain_id
    {
        return Err(WalletSdkError::new(
            "atomic swap quote chain_id does not match both wallet backups",
        ));
    }
    let key_0 = derive_account_signing_key(owner_0_backup)?;
    let key_1 = derive_account_signing_key(owner_1_backup)?;
    let owner_0 = address_from_public_key(&key_0.public_key);
    let owner_1 = address_from_public_key(&key_1.public_key);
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
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    if unsigned.signature_algorithm_id != key_0.scheme.algorithm_id()
        || unsigned.signature_algorithm_id != key_1.scheme.algorithm_id()
    {
        return Err(WalletSdkError::new(
            "atomic swap authorization algorithms must match signature_algorithm_id",
        ));
    }
    let error = "atomic swap wallet signature self-verification failed";
    let signature_0 = sign_account_bytes(&key_0, &signing_bytes, error)?;
    let signature_1 = sign_account_bytes(&key_1, &signing_bytes, error)?;
    let signed = postfiat_types::SignedAtomicSwapTransaction {
        authorization_0: postfiat_types::AtomicSwapAuthorization {
            owner: owner_0,
            algorithm_id: key_0.scheme.algorithm_id().to_string(),
            public_key_hex: crypto_bytes_to_hex(&key_0.public_key),
            signature_hex: crypto_bytes_to_hex(&signature_0),
        },
        authorization_1: postfiat_types::AtomicSwapAuthorization {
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
