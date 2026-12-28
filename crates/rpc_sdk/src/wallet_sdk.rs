use super::*;
use postfiat_crypto_provider::{signature, AllowedSchemes, SignatureKeyPair, TX_SIGNATURE_CONTEXT};
use serde_json::{Map, Value};
use zeroize::Zeroizing;

/// Local signing policy in native PFT atoms, per signing account.
pub const DEFAULT_MAX_SIGNED_FEE_ATOMS: u64 = 100_000;

#[derive(Clone, Copy, Debug)]
pub struct WalletFeeLimit(pub u64);

impl Default for WalletFeeLimit {
    fn default() -> Self {
        Self(DEFAULT_MAX_SIGNED_FEE_ATOMS)
    }
}

impl WalletFeeLimit {
    pub fn check(self, fee: u64) -> Result<(), WalletSdkError> {
        if fee > self.0 {
            return Err(WalletSdkError::new(format!(
                "Fee exceeds wallet limit of {} atoms (quoted {fee})",
                self.0
            )));
        }
        Ok(())
    }
}

/// Signing identity selected by the wallet. Appointments bind an everyday
/// backup to the public account and chain domain supplied by the caller.
#[derive(Clone, Copy)]
pub enum WalletAccount<'a> {
    Legacy(&'a WalletBackupFile),
    #[cfg(feature = "new-devnet-accounts")]
    Appointed {
        chain_hash: postfiat_types::root_accounts::ChainHash,
        backup: &'a crate::root_accounts::EverydayBackup,
        chain_id: &'a str,
        genesis_hash: &'a str,
        protocol_version: u32,
        owner: postfiat_types::root_accounts::RootAddress,
        epoch: u64,
    },
}

impl<'a> From<&'a WalletBackupFile> for WalletAccount<'a> {
    fn from(backup: &'a WalletBackupFile) -> Self {
        Self::Legacy(backup)
    }
}

impl WalletAccount<'_> {
    pub(super) fn everyday_intent(
        self,
        supplied: Option<postfiat_types::root_accounts::EverydayIntent>,
    ) -> Result<Option<postfiat_types::root_accounts::EverydayIntent>, WalletSdkError> {
        #[cfg(feature = "new-devnet-accounts")]
        if let Self::Appointed {
            epoch, chain_hash, ..
        } = self
        {
            let intent = postfiat_types::root_accounts::EverydayIntent { epoch, chain_hash };
            if supplied.is_some_and(|value| value != intent) {
                return Err(WalletSdkError::new(
                    "intent epoch differs from the active appointment",
                ));
            }
            return Ok(Some(intent));
        }
        if supplied.is_some() {
            return Err(WalletSdkError::new(
                "everyday intent requires an appointed account",
            ));
        }
        Ok(None)
    }

    pub(super) fn key(
        self,
        chain: &str,
        genesis: &str,
        version: u32,
    ) -> Result<SignatureKeyPair, WalletSdkError> {
        let _ = (genesis, version);
        match self {
            Self::Legacy(backup) => {
                if chain != backup.chain_id {
                    return Err(WalletSdkError::new(format!(
                        "chain_id `{chain}` does not match wallet backup chain_id `{}`",
                        backup.chain_id
                    )));
                }
                derive_account_signing_key(backup)
            }
            #[cfg(feature = "new-devnet-accounts")]
            Self::Appointed {
                backup,
                chain_id,
                genesis_hash,
                protocol_version,
                epoch,
                ..
            } => {
                if epoch == 0
                    || chain_id != chain
                    || genesis_hash != genesis
                    || protocol_version != version
                {
                    return Err(WalletSdkError::new(
                        "wallet appointment epoch or chain domain mismatch",
                    ));
                }
                backup.restore().map_err(WalletSdkError::new)
            }
        }
    }

    pub(super) fn address(self, public: &[u8]) -> String {
        match self {
            Self::Legacy(_) => address_from_public_key(public),
            #[cfg(feature = "new-devnet-accounts")]
            Self::Appointed { owner, .. } => owner.to_string(),
        }
    }

    pub(super) fn sign(
        self,
        key: &SignatureKeyPair,
        lane: &[u8],
        message: &[u8],
        error: &str,
    ) -> Result<Vec<u8>, WalletSdkError> {
        let context: std::borrow::Cow<'_, [u8]> = match self {
            Self::Legacy(_) => std::borrow::Cow::Borrowed(lane),
            #[cfg(feature = "new-devnet-accounts")]
            Self::Appointed { epoch, .. } if lane == TX_SIGNATURE_CONTEXT => {
                std::borrow::Cow::Owned(postfiat_types::root_accounts::everyday_context(epoch))
            }
            #[cfg(feature = "new-devnet-accounts")]
            Self::Appointed { epoch, .. } => std::borrow::Cow::Owned(
                postfiat_types::root_accounts::everyday_lane_context(lane, epoch),
            ),
        };
        let sig = signature::sign(key.scheme, &key.private_key, context.as_ref(), message)
            .map_err(|e| WalletSdkError::new(e.to_string()))?;
        signature::verify(key.scheme, &key.public_key, context.as_ref(), message, &sig)
            .map_err(|_| WalletSdkError::new(error))?;
        Ok(sig)
    }

    fn check_destinations(self, fields: &[(&'static str, &str)]) -> Result<(), WalletSdkError> {
        #[cfg(feature = "new-devnet-accounts")]
        if matches!(self, Self::Appointed { .. }) {
            return fields
                .iter()
                .all(|(_, dest)| postfiat_types::root_accounts::RootAddress::is_canonical(dest))
                .then_some(())
                .ok_or_else(|| {
                    WalletSdkError::new(
                        "invalid_recipient_address: expected a canonical root account destination",
                    )
                });
        }
        wallet_require_canonical_destinations(fields)
    }
}

pub fn wallet_backup_from_master_seed(
    chain_id: impl Into<String>,
    master_seed_hex: impl AsRef<str>,
    account_index: u32,
) -> Result<WalletBackupFile, WalletSdkError> {
    let chain_id = chain_id.into();
    validate_wallet_chain_id(&chain_id)?;
    let mut backup = WalletBackupFile {
        schema: WALLET_BACKUP_FILE_SCHEMA.to_string(),
        algorithm_id: AllowedSchemes::ml_dsa_65_only()
            .default_scheme()
            .algorithm_id()
            .into(),
        kdf: WALLET_DERIVATION_KDF.to_string(),
        derivation_domain: WALLET_DERIVATION_DOMAIN.to_string(),
        chain_id,
        account_index,
        key_role: WALLET_KEY_ROLE_TRANSPARENT_SPEND.to_string(),
        master_seed_hex: String::new(),
        child_seed: String::new(),
        checksum: String::new(),
    };
    let raw = master_seed_hex.as_ref();
    let hex = if let Some(encoded) = raw.strip_prefix("pfseed1-") {
        let (hex, _) = encoded
            .split_once('-')
            .ok_or_else(|| WalletSdkError::new("missing seed checksum"))?;
        let seed = Zeroizing::new(wallet_master_seed_bytes(hex)?);
        if recovery_code(&seed).as_str() != raw {
            return Err(WalletSdkError::new("invalid seed checksum"));
        }
        hex
    } else {
        raw
    };
    let child = derive_child(&backup, hex)?;
    backup.child_seed = crypto_bytes_to_hex(child.as_slice());
    backup.checksum = backup_checksum(&backup);
    validate_wallet_backup_file(&backup)?;
    Ok(backup)
}

pub fn wallet_identity_from_backup(
    backup: &WalletBackupFile,
) -> Result<WalletIdentity, WalletSdkError> {
    let key_pair = derive_account_signing_key(backup)?;
    let address = address_from_public_key(&key_pair.public_key);
    let address_checksummed = postfiat_crypto_provider::display_address(&address);
    Ok(WalletIdentity {
        algorithm_id: key_pair.scheme.algorithm_id().into(),
        kdf: backup.kdf.clone(),
        derivation_domain: backup.derivation_domain.clone(),
        chain_id: backup.chain_id.clone(),
        account_index: backup.account_index,
        key_role: backup.key_role.clone(),
        address,
        address_checksummed,
        public_key_hex: crypto_bytes_to_hex(&key_pair.public_key),
        private_key_material_redacted: true,
    })
}

/// The wallet signs only canonical lowercase destination addresses. Callers
/// that accept human input normalize it first with
/// `postfiat_crypto_provider::parse_address`.
fn wallet_require_canonical_destinations(
    fields: &[(&'static str, &str)],
) -> Result<(), WalletSdkError> {
    match postfiat_execution::destination_address_rejection(fields) {
        Some((code, message)) => Err(WalletSdkError::new(format!(
            "wallet refuses to sign: {code}: {message}"
        ))),
        None => Ok(()),
    }
}

pub fn validate_transfer_quote_for_request(
    request: &RpcRequest,
    quote: &TransferFeeQuoteSummary,
) -> Result<(), WalletSdkError> {
    validate_request(request, None, Some(RpcRequestKind::TransferFeeQuote))
        .map_err(|error| WalletSdkError::new(format!("transfer quote request invalid: {error}")))?;
    let params = request
        .params
        .as_object()
        .ok_or_else(|| WalletSdkError::new("transfer quote request params must be an object"))?;
    if ["memo_type", "memo_format", "memo_data"]
        .iter()
        .any(|field_name| params.contains_key(*field_name))
    {
        return Err(WalletSdkError::new(
            "transparent transfer quote request must not contain payment memo fields",
        ));
    }
    let expected_from = params
        .get("from")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| WalletSdkError::new("transfer quote request from is missing"))?;
    let expected_to = params
        .get("to")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| WalletSdkError::new("transfer quote request to is missing"))?;
    let expected_amount = params
        .get("amount")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| WalletSdkError::new("transfer quote request amount is missing"))?;
    for (field_name, expected, observed) in [
        ("from", expected_from, quote.from.as_str()),
        ("to", expected_to, quote.to.as_str()),
    ] {
        if expected != observed {
            return Err(WalletSdkError::new(format!(
                "transfer quote {field_name} `{observed}` does not match request `{expected}`"
            )));
        }
    }
    if expected_amount != quote.amount {
        return Err(WalletSdkError::new(format!(
            "transfer quote amount `{}` does not match request `{expected_amount}`",
            quote.amount
        )));
    }
    if let Some(expected_sequence) = params.get("sequence").and_then(serde_json::Value::as_u64) {
        if expected_sequence != quote.sequence {
            return Err(WalletSdkError::new(format!(
                "transfer quote sequence `{}` does not match request `{expected_sequence}`",
                quote.sequence
            )));
        }
    }
    Ok(())
}

pub fn wallet_sign_transfer_from_quote<'a>(
    backup: impl Into<WalletAccount<'a>>,
    request: &RpcRequest,
    quote: &TransferFeeQuoteSummary,
) -> Result<SignedTransfer, WalletSdkError> {
    wallet_sign_transfer_from_quote_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        request,
        quote,
    )
}

pub fn wallet_sign_transfer_from_quote_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    request: &RpcRequest,
    quote: &TransferFeeQuoteSummary,
) -> Result<SignedTransfer, WalletSdkError> {
    validate_transfer_quote_for_request(request, quote)?;
    let backup = backup.into();
    let key = backup.key(&quote.chain_id, &quote.genesis_hash, quote.protocol_version)?;
    let address = backup.address(&key.public_key);
    if quote.from != address {
        return Err(WalletSdkError::new(format!(
            "transfer quote sender `{}` does not match wallet address `{}`",
            quote.from, address
        )));
    }
    wallet_sign_transfer_from_fields_with_fee_limit(
        fee_limit,
        backup,
        WalletSignTransferFields {
            chain_id: quote.chain_id.clone(),
            genesis_hash: quote.genesis_hash.clone(),
            protocol_version: quote.protocol_version,
            to: quote.to.clone(),
            amount: quote.amount,
            fee: quote.minimum_fee,
            sequence: quote.sequence,
        },
    )
}

pub fn wallet_sign_transfer_from_fields<'a>(
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignTransferFields,
) -> Result<SignedTransfer, WalletSdkError> {
    wallet_sign_transfer_from_fields_with_fee_limit(WalletFeeLimit::default(), backup, fields)
}

pub fn wallet_sign_transfer_from_fields_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignTransferFields,
) -> Result<SignedTransfer, WalletSdkError> {
    fee_limit.check(fields.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &fields.chain_id,
        &fields.genesis_hash,
        fields.protocol_version,
    )?;
    if fields.amount == 0 {
        return Err(WalletSdkError::new(
            "wallet transfer amount must be nonzero",
        ));
    }
    if fields.fee == 0 {
        return Err(WalletSdkError::new("wallet transfer fee must be nonzero"));
    }
    if fields.sequence == 0 {
        return Err(WalletSdkError::new(
            "wallet transfer sequence must be nonzero",
        ));
    }
    backup.check_destinations(&[("transfer.to", fields.to.as_str())])?;

    let from = backup.address(&key_pair.public_key);
    let public_key_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let unsigned = UnsignedTransfer {
        everyday_intent: backup.everyday_intent(None)?,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        from,
        to: fields.to,
        amount: fields.amount,
        fee: fields.fee,
        sequence: fields.sequence,
        orchard_deposit_binding: None,
    };
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    let signature = backup.sign(
        &key_pair,
        TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        "wallet transfer signature verification failed",
    )?;
    let signed = SignedTransfer {
        unsigned,
        algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        public_key_hex,
        signature_hex: crypto_bytes_to_hex(&signature),
    };
    signed.validate().map_err(WalletSdkError::new)?;
    Ok(signed)
}

pub fn wallet_sign_payment_v2_from_fields<'a>(
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignPaymentV2Fields,
) -> Result<SignedPaymentV2, WalletSdkError> {
    wallet_sign_payment_v2_from_fields_with_fee_limit(WalletFeeLimit::default(), backup, fields)
}

pub fn wallet_sign_payment_v2_from_fields_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignPaymentV2Fields,
) -> Result<SignedPaymentV2, WalletSdkError> {
    fee_limit.check(fields.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &fields.chain_id,
        &fields.genesis_hash,
        fields.protocol_version,
    )?;
    if fields.amount == 0 {
        return Err(WalletSdkError::new("wallet payment amount must be nonzero"));
    }
    if fields.fee == 0 {
        return Err(WalletSdkError::new("wallet payment fee must be nonzero"));
    }
    if fields.sequence == 0 {
        return Err(WalletSdkError::new(
            "wallet payment sequence must be nonzero",
        ));
    }
    backup.check_destinations(&[("payment.to", fields.to.as_str())])?;

    let from = backup.address(&key_pair.public_key);
    let public_key_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let unsigned = UnsignedPaymentV2 {
        everyday_intent: backup.everyday_intent(None)?,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        from,
        to: fields.to,
        amount: fields.amount,
        fee: fields.fee,
        sequence: fields.sequence,
        memos: fields.memos,
    };
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    let signature = backup.sign(
        &key_pair,
        TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        "wallet payment v2 signature verification failed",
    )?;
    let signed = SignedPaymentV2 {
        unsigned,
        algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        public_key_hex,
        signature_hex: crypto_bytes_to_hex(&signature),
    };
    signed.validate().map_err(WalletSdkError::new)?;
    Ok(signed)
}

pub fn wallet_sign_asset_transaction_from_quote<'a>(
    backup: impl Into<WalletAccount<'a>>,
    quote_response: &RpcResponse,
) -> Result<SignedAssetTransaction, WalletSdkError> {
    wallet_sign_asset_transaction_from_quote_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        quote_response,
    )
}

pub fn wallet_sign_asset_transaction_from_quote_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    quote_response: &RpcResponse,
) -> Result<SignedAssetTransaction, WalletSdkError> {
    let result = validated_summary_result(quote_response, RpcResponseKind::AssetFeeQuote)
        .map_err(|error| WalletSdkError::new(format!("asset fee quote invalid: {error}")))?;
    let operation: AssetTransactionOperation = serde_json::from_value(
        field(result, "operation")
            .map_err(|error| {
                WalletSdkError::new(format!("asset fee quote operation missing: {error}"))
            })?
            .clone(),
    )
    .map_err(|error| {
        WalletSdkError::new(format!("asset fee quote operation parse failed: {error}"))
    })?;
    operation.validate().map_err(WalletSdkError::new)?;
    wallet_sign_asset_transaction_from_fields_with_fee_limit(
        fee_limit,
        backup,
        WalletSignAssetTransactionFields {
            chain_id: clean_string_field(result, "chain_id")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            genesis_hash: string_field(result, "genesis_hash")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            protocol_version: nonzero_u32_field(result, "protocol_version")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            source: clean_string_field(result, "source")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            fee: nonzero_u64_field(result, "minimum_fee")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            sequence: nonzero_u64_field(result, "sequence")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            operation,
        },
    )
}

pub fn wallet_sign_asset_transaction_from_fields<'a>(
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignAssetTransactionFields,
) -> Result<SignedAssetTransaction, WalletSdkError> {
    wallet_sign_asset_transaction_from_fields_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        fields,
    )
}

pub fn wallet_sign_asset_transaction_from_fields_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignAssetTransactionFields,
) -> Result<SignedAssetTransaction, WalletSdkError> {
    fee_limit.check(fields.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &fields.chain_id,
        &fields.genesis_hash,
        fields.protocol_version,
    )?;
    if fields.fee == 0 {
        return Err(WalletSdkError::new(
            "wallet asset transaction fee must be nonzero",
        ));
    }
    if fields.sequence == 0 {
        return Err(WalletSdkError::new(
            "wallet asset transaction sequence must be nonzero",
        ));
    }

    let source = backup.address(&key_pair.public_key);
    if fields.source != source {
        return Err(WalletSdkError::new(format!(
            "asset transaction source `{}` does not match wallet address `{}`",
            fields.source, source
        )));
    }
    let public_key_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: backup.everyday_intent(None)?,
        root_business: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: fields.operation.transaction_kind().to_string(),
        signature_algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        source,
        fee: fields.fee,
        sequence: fields.sequence,
        operation: fields.operation,
    };
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    let signature = backup.sign(
        &key_pair,
        TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        "wallet asset transaction signature verification failed",
    )?;
    let signed = SignedAssetTransaction {
        unsigned,
        algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        public_key_hex,
        signature_hex: crypto_bytes_to_hex(&signature),
    };
    signed.validate().map_err(WalletSdkError::new)?;
    backup.check_destinations(
        &postfiat_execution::asset_transaction_destination_addresses(&signed),
    )?;
    Ok(signed)
}

pub fn wallet_sign_escrow_transaction_from_quote<'a>(
    backup: impl Into<WalletAccount<'a>>,
    quote_response: &RpcResponse,
) -> Result<SignedEscrowTransaction, WalletSdkError> {
    wallet_sign_escrow_transaction_from_quote_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        quote_response,
    )
}

pub fn wallet_sign_escrow_transaction_from_quote_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    quote_response: &RpcResponse,
) -> Result<SignedEscrowTransaction, WalletSdkError> {
    let result = validated_summary_result(quote_response, RpcResponseKind::EscrowFeeQuote)
        .map_err(|error| WalletSdkError::new(format!("escrow fee quote invalid: {error}")))?;
    let operation: EscrowTransactionOperation = serde_json::from_value(
        field(result, "operation")
            .map_err(|error| {
                WalletSdkError::new(format!("escrow fee quote operation missing: {error}"))
            })?
            .clone(),
    )
    .map_err(|error| {
        WalletSdkError::new(format!("escrow fee quote operation parse failed: {error}"))
    })?;
    operation.validate().map_err(WalletSdkError::new)?;
    wallet_sign_escrow_transaction_from_fields_with_fee_limit(
        fee_limit,
        backup,
        WalletSignEscrowTransactionFields {
            chain_id: clean_string_field(result, "chain_id")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            genesis_hash: string_field(result, "genesis_hash")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            protocol_version: nonzero_u32_field(result, "protocol_version")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            source: clean_string_field(result, "source")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            fee: nonzero_u64_field(result, "minimum_fee")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            sequence: nonzero_u64_field(result, "sequence")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            operation,
        },
    )
}

pub fn wallet_sign_escrow_transaction_from_fields<'a>(
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignEscrowTransactionFields,
) -> Result<SignedEscrowTransaction, WalletSdkError> {
    wallet_sign_escrow_transaction_from_fields_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        fields,
    )
}

pub fn wallet_sign_escrow_transaction_from_fields_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignEscrowTransactionFields,
) -> Result<SignedEscrowTransaction, WalletSdkError> {
    fee_limit.check(fields.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &fields.chain_id,
        &fields.genesis_hash,
        fields.protocol_version,
    )?;
    if fields.fee == 0 {
        return Err(WalletSdkError::new(
            "wallet escrow transaction fee must be nonzero",
        ));
    }
    if fields.sequence == 0 {
        return Err(WalletSdkError::new(
            "wallet escrow transaction sequence must be nonzero",
        ));
    }

    let source = backup.address(&key_pair.public_key);
    if fields.source != source {
        return Err(WalletSdkError::new(format!(
            "escrow transaction source `{}` does not match wallet address `{}`",
            fields.source, source
        )));
    }
    let public_key_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let unsigned = UnsignedEscrowTransaction {
        everyday_intent: backup.everyday_intent(None)?,
        root_business: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: fields.operation.transaction_kind().to_string(),
        signature_algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        source,
        fee: fields.fee,
        sequence: fields.sequence,
        operation: fields.operation,
    };
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    let signature = backup.sign(
        &key_pair,
        TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        "wallet escrow transaction signature verification failed",
    )?;
    let signed = SignedEscrowTransaction {
        unsigned,
        algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        public_key_hex,
        signature_hex: crypto_bytes_to_hex(&signature),
    };
    signed.validate().map_err(WalletSdkError::new)?;
    backup.check_destinations(
        &postfiat_execution::escrow_transaction_destination_addresses(&signed),
    )?;
    Ok(signed)
}

pub fn wallet_sign_nft_transaction_from_quote<'a>(
    backup: impl Into<WalletAccount<'a>>,
    quote_response: &RpcResponse,
) -> Result<SignedNftTransaction, WalletSdkError> {
    wallet_sign_nft_transaction_from_quote_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        quote_response,
    )
}

pub fn wallet_sign_nft_transaction_from_quote_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    quote_response: &RpcResponse,
) -> Result<SignedNftTransaction, WalletSdkError> {
    let result = validated_summary_result(quote_response, RpcResponseKind::NftFeeQuote)
        .map_err(|error| WalletSdkError::new(format!("nft fee quote invalid: {error}")))?;
    let operation: NftTransactionOperation = serde_json::from_value(
        field(result, "operation")
            .map_err(|error| {
                WalletSdkError::new(format!("nft fee quote operation missing: {error}"))
            })?
            .clone(),
    )
    .map_err(|error| {
        WalletSdkError::new(format!("nft fee quote operation parse failed: {error}"))
    })?;
    operation.validate().map_err(WalletSdkError::new)?;
    wallet_sign_nft_transaction_from_fields_with_fee_limit(
        fee_limit,
        backup,
        WalletSignNftTransactionFields {
            chain_id: clean_string_field(result, "chain_id")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            genesis_hash: string_field(result, "genesis_hash")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            protocol_version: nonzero_u32_field(result, "protocol_version")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            source: clean_string_field(result, "source")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            fee: nonzero_u64_field(result, "minimum_fee")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            sequence: nonzero_u64_field(result, "sequence")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            operation,
        },
    )
}

pub fn wallet_sign_nft_transaction_from_fields<'a>(
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignNftTransactionFields,
) -> Result<SignedNftTransaction, WalletSdkError> {
    wallet_sign_nft_transaction_from_fields_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        fields,
    )
}

pub fn wallet_sign_nft_transaction_from_fields_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignNftTransactionFields,
) -> Result<SignedNftTransaction, WalletSdkError> {
    fee_limit.check(fields.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &fields.chain_id,
        &fields.genesis_hash,
        fields.protocol_version,
    )?;
    if fields.fee == 0 {
        return Err(WalletSdkError::new(
            "wallet nft transaction fee must be nonzero",
        ));
    }
    if fields.sequence == 0 {
        return Err(WalletSdkError::new(
            "wallet nft transaction sequence must be nonzero",
        ));
    }

    let source = backup.address(&key_pair.public_key);
    if fields.source != source {
        return Err(WalletSdkError::new(format!(
            "nft transaction source `{}` does not match wallet address `{}`",
            fields.source, source
        )));
    }
    let public_key_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let unsigned = UnsignedNftTransaction {
        everyday_intent: backup.everyday_intent(None)?,
        root_business: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: fields.operation.transaction_kind().to_string(),
        signature_algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        source,
        fee: fields.fee,
        sequence: fields.sequence,
        operation: fields.operation,
    };
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    let signature = backup.sign(
        &key_pair,
        TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        "wallet nft transaction signature verification failed",
    )?;
    let signed = SignedNftTransaction {
        unsigned,
        algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        public_key_hex,
        signature_hex: crypto_bytes_to_hex(&signature),
    };
    signed.validate().map_err(WalletSdkError::new)?;
    backup.check_destinations(&postfiat_execution::nft_transaction_destination_addresses(
        &signed,
    ))?;
    Ok(signed)
}

/// Whether a key that is on one side only may stand for a value on the other
/// side. This is the Python wallet's `_ABSENT_EQUALS`, for the offer
/// operations (`python/postfiat_rpc/wallet.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AbsentField {
    /// The key has to be on both sides. That is also the rule for a key that
    /// the operation's Rust type does not have.
    Required,
    /// A `#[serde(default)]` integer: an absent key is `0`.
    IntegerZero,
}

impl AbsentField {
    /// The rule for `field` of the operation with the JSON tag `variant`, or
    /// of an object that no offer operation type describes.
    pub(crate) fn of(variant: Option<&str>, field: &str) -> Self {
        match (variant, field) {
            // `OfferCreateOperation.expiration_height` is
            // `#[serde(default, skip_serializing_if = "is_zero_u64")]`.
            (Some(postfiat_types::OFFER_CREATE_TRANSACTION_KIND), "expiration_height") => {
                Self::IntegerZero
            }
            _ => Self::Required,
        }
    }

    fn value(self) -> Option<Value> {
        match self {
            Self::Required => None,
            Self::IntegerZero => Some(Value::from(0)),
        }
    }
}

/// The first place where an offer operation is not the requested one: the
/// operation a node quoted, or the operation the wallet would sign.
/// `path` is the field's path from the operation, spelled as the Python wallet
/// spells it (`operation.expiration_height`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferOperationDifference {
    path: String,
    requested: Option<Value>,
    quoted: Option<Value>,
    /// What the operation's Rust type reads into the key when it is absent,
    /// when it reads anything at all.
    absent_value: Option<Value>,
}

impl OfferOperationDifference {
    /// The field's path from the operation, as the Python wallet spells it.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Both sides have the field, with values that differ.
    fn between(path: impl Into<String>, requested: &Value, quoted: &Value) -> Self {
        Self {
            path: path.into(),
            requested: Some(requested.clone()),
            quoted: Some(quoted.clone()),
            absent_value: None,
        }
    }

    /// Only one side has the field.
    fn one_sided(
        path: impl Into<String>,
        requested: Option<&Value>,
        quoted: Option<&Value>,
        rule: AbsentField,
    ) -> Self {
        Self {
            path: path.into(),
            requested: requested.cloned(),
            quoted: quoted.cloned(),
            absent_value: rule.value(),
        }
    }

    /// The difference as one sentence. `other` names the side the request is
    /// compared with: the quote, or the operation the wallet would sign.
    fn sentence(&self, other: &str) -> String {
        // A field's name is the last part of its path.
        let field = self.path.rsplit('.').next().unwrap_or(&self.path);
        let said = match (&self.requested, &self.quoted) {
            (Some(requested), Some(quoted)) => {
                format!("the request asks for {requested} and the {other} has {quoted}")
            }
            (Some(requested), None) => {
                let absent = match &self.absent_value {
                    Some(absent_value) => format!(" (which the chain reads as {absent_value})"),
                    None => String::new(),
                };
                format!("the {other} has no {field}{absent} and the request asks for {requested}")
            }
            (None, Some(quoted)) => {
                format!("the request has no {field} and the {other} has {quoted}")
            }
            (None, None) => format!("neither has {field}"),
        };
        format!("offer quote {} is not the requested one: {said}", self.path)
    }
}

impl std::fmt::Display for OfferOperationDifference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.sentence("quote"))
    }
}

/// The JSON types the comparison keeps apart. Like the Python wallet it does
/// not coerce: `25` is not `25.0`, and `true` is not `1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JsonType {
    Null,
    Bool,
    Integer,
    Float,
    String,
    Array,
    Object,
}

fn json_type(value: &Value) -> JsonType {
    match value {
        Value::Null => JsonType::Null,
        Value::Bool(_) => JsonType::Bool,
        Value::Number(number) if number.is_f64() => JsonType::Float,
        Value::Number(_) => JsonType::Integer,
        Value::String(_) => JsonType::String,
        Value::Array(_) => JsonType::Array,
        Value::Object(_) => JsonType::Object,
    }
}

/// Whether `value` is what `rule` says an absent key means.
fn is_absent_value(rule: AbsentField, value: Option<&Value>) -> bool {
    match (value, rule.value()) {
        (Some(value), Some(absent_value)) => {
            json_type(value) == json_type(&absent_value) && value == &absent_value
        }
        _ => false,
    }
}

/// The Python wallet's `_strict_difference`: the first place `quoted` differs
/// from `requested`, or `None`. A key on one side only is a difference unless
/// `AbsentField` gives absence exactly the other side's value.
///
/// `variant` is the JSON tag of the operation the object belongs to. An object
/// that no offer operation type describes has every key required. The offer
/// operations have no nested struct, so that is also how a nested object is
/// compared.
fn strict_difference(
    requested: &Value,
    quoted: &Value,
    path: &str,
    variant: Option<&str>,
) -> Option<OfferOperationDifference> {
    if json_type(requested) != json_type(quoted) {
        return Some(OfferOperationDifference::between(path, requested, quoted));
    }
    match (requested, quoted) {
        (Value::Object(requested), Value::Object(quoted)) => {
            object_difference(requested, quoted, path, variant)
        }
        (Value::Array(requested_items), Value::Array(quoted_items)) => {
            if requested_items.len() != quoted_items.len() {
                return Some(OfferOperationDifference::between(path, requested, quoted));
            }
            requested_items
                .iter()
                .zip(quoted_items)
                .enumerate()
                .find_map(|(index, (left, right))| {
                    strict_difference(left, right, &format!("{path}[{index}]"), variant)
                })
        }
        _ => (requested != quoted)
            .then(|| OfferOperationDifference::between(path, requested, quoted)),
    }
}

fn object_difference(
    requested: &Map<String, Value>,
    quoted: &Map<String, Value>,
    path: &str,
    variant: Option<&str>,
) -> Option<OfferOperationDifference> {
    // Keys on one side only, in sorted order as the Python wallet reports them.
    let on_one_side = || {
        requested
            .keys()
            .chain(quoted.keys())
            .filter(|key| !(requested.contains_key(*key) && quoted.contains_key(*key)))
            .collect::<std::collections::BTreeSet<_>>()
    };
    for key in on_one_side() {
        let rule = AbsentField::of(variant, key);
        let value = quoted.get(key).or_else(|| requested.get(key));
        if !is_absent_value(rule, value) {
            return Some(OfferOperationDifference::one_sided(
                format!("{path}.{key}"),
                requested.get(key),
                quoted.get(key),
                rule,
            ));
        }
    }
    for key in requested.keys().filter(|key| quoted.contains_key(*key)) {
        let found = strict_difference(
            &requested[key],
            &quoted[key],
            &format!("{path}.{key}"),
            None,
        );
        if found.is_some() {
            return found;
        }
    }
    None
}

/// The Python wallet's `_operation_difference`: the first place the quoted
/// `operation` of an offer quote is not the operation the caller requested.
///
/// - Both must be objects with the same `operation` tag.
/// - A field on both sides must be equal in value and in JSON type.
/// - A field on one side only is a difference, unless the operation's Rust
///   type reads the absent key as exactly the other side's value. For offers
///   that is only `offer_create.expiration_height`: it is `#[serde(default)]`,
///   so a request that asks for `0` matches the node's quote for an offer with
///   no expiry, which leaves the key out.
///
/// The rule is the Python wallet's, and both run the same vectors
/// (`docs/fixtures/wallets/offer-operation-difference-vectors-v1.json`). Where
/// the two are not the same: the Python wallet compares the tag with `==`,
/// which takes `1` and `true` for the same tag. Here they are two tags. Both
/// refuse either way, and a quote whose tag is not a string is refused by the
/// quote validator before this runs.
pub fn offer_operation_difference(
    requested: &Value,
    quoted: &Value,
) -> Option<OfferOperationDifference> {
    let (requested, quoted) = match (requested.as_object(), quoted.as_object()) {
        (Some(requested), Some(quoted)) => (requested, quoted),
        _ => {
            return Some(OfferOperationDifference::between(
                "operation.operation",
                requested,
                quoted,
            ));
        }
    };
    // The Python wallet compares `dict.get("operation")`, which is None for a
    // missing key and for a null alike.
    let tag =
        |operation: &Map<String, Value>| operation.get("operation").cloned().unwrap_or(Value::Null);
    let (requested_tag, quoted_tag) = (tag(requested), tag(quoted));
    if requested_tag != quoted_tag {
        return Some(OfferOperationDifference::between(
            "operation.operation",
            &requested_tag,
            &quoted_tag,
        ));
    }
    object_difference(requested, quoted, "operation", requested_tag.as_str())
}

/// The operation a caller asked for: the `operation_json` of its
/// `offer_fee_quote` request, as JSON. It has to be a JSON object.
pub fn offer_quote_requested_operation(request: &RpcRequest) -> Result<Value, WalletSdkError> {
    let params = request
        .params
        .as_object()
        .ok_or_else(|| WalletSdkError::new("offer quote request params must be an object"))?;
    requested_offer_operation(params)
}

fn requested_offer_operation(params: &Map<String, Value>) -> Result<Value, WalletSdkError> {
    let operation_json = params
        .get("operation_json")
        .and_then(Value::as_str)
        .ok_or_else(|| WalletSdkError::new("offer quote request operation_json is missing"))?;
    let operation: Value = serde_json::from_str(operation_json).map_err(|error| {
        WalletSdkError::new(format!(
            "offer quote request operation_json is not JSON: {error}"
        ))
    })?;
    if !operation.is_object() {
        return Err(WalletSdkError::new(
            "offer quote request operation_json must be a JSON object",
        ));
    }
    Ok(operation)
}

/// Checks an `offer_fee_quote` response against the request that produced it,
/// before anything is signed: the response id must be the request id, the
/// quoted `source` and (when the request names one) `sequence` must be the
/// requested ones, and every field of the quoted operation must be the
/// requested one ([`offer_operation_difference`]). This is the rule the Python
/// wallet applies before it calls the signer (`check_signing_quote`).
pub fn validate_offer_quote_for_request(
    request: &RpcRequest,
    quote_response: &RpcResponse,
) -> Result<(), WalletSdkError> {
    offer_quote_checked_for_request(request, quote_response).map(|_| ())
}

/// [`validate_offer_quote_for_request`], returning the validated quote result
/// and the operation the caller requested.
fn offer_quote_checked_for_request<'a>(
    request: &RpcRequest,
    quote_response: &'a RpcResponse,
) -> Result<(&'a Value, Value), WalletSdkError> {
    let result = validated_summary_result(quote_response, RpcResponseKind::OfferFeeQuote)
        .map_err(|error| WalletSdkError::new(format!("offer fee quote invalid: {error}")))?;
    validate_request(
        request,
        Some(&quote_response.id),
        Some(RpcRequestKind::OfferFeeQuote),
    )
    .map_err(|error| WalletSdkError::new(format!("offer quote request invalid: {error}")))?;
    let params = request
        .params
        .as_object()
        .ok_or_else(|| WalletSdkError::new("offer quote request params must be an object"))?;
    let expected_source = params
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| WalletSdkError::new("offer quote request source is missing"))?;
    let quoted_source = result
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| WalletSdkError::new("offer quote source is missing"))?;
    if expected_source != quoted_source {
        return Err(WalletSdkError::new(format!(
            "offer quote source `{quoted_source}` does not match request `{expected_source}`"
        )));
    }
    if let Some(expected_sequence) = params.get("sequence").and_then(Value::as_u64) {
        let quoted_sequence = result
            .get("sequence")
            .and_then(Value::as_u64)
            .ok_or_else(|| WalletSdkError::new("offer quote sequence is missing"))?;
        if expected_sequence != quoted_sequence {
            return Err(WalletSdkError::new(format!(
                "offer quote sequence `{quoted_sequence}` does not match request `{expected_sequence}`"
            )));
        }
    }
    let requested = requested_offer_operation(params)?;
    let quoted = result
        .get("operation")
        .ok_or_else(|| WalletSdkError::new("offer quote operation is missing"))?;
    match offer_operation_difference(&requested, quoted) {
        Some(difference) => Err(WalletSdkError::new(difference.to_string())),
        None => Ok((result, requested)),
    }
}

/// What is said when an offer quote would be signed without the request that
/// produced it. The command line and the browser export add how the request is
/// passed there.
pub const OFFER_QUOTE_REQUEST_REQUIRED: &str =
    "offer quote signing needs the request that produced it: the wallet signs an offer only for \
     the offer_fee_quote request the caller sent";

/// Signs the `offer_fee_quote` in `quote_response`, but only when it is for
/// the `offer_fee_quote` `request` the caller sent
/// ([`validate_offer_quote_for_request`]). This is the only way the wallet
/// signs an offer quote: a quote is what a node chose to answer, and on its own
/// it lets the node choose the amounts, the assets and the expiry of an offer,
/// and the offer a cancellation cancels.
///
/// The request is the one that was sent, as it was sent. It may carry the
/// proxy parent pins a wallet proxy adds (`proxy_required_current_height` and
/// the other `proxy_required_*` keys): they are checked as the node reads them
/// and take no part in the comparison.
///
/// What is signed must also hold every field of the requested operation. It is
/// this SDK's `OfferTransactionOperation`, which does not hold a field it does
/// not know. A quote that echoes such a field is refused, because the signature
/// would leave it out.
pub fn wallet_sign_offer_transaction_for_request<'a>(
    backup: impl Into<WalletAccount<'a>>,
    request: &RpcRequest,
    quote_response: &RpcResponse,
) -> Result<SignedOfferTransaction, WalletSdkError> {
    wallet_sign_offer_transaction_for_request_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        request,
        quote_response,
    )
}

pub fn wallet_sign_offer_transaction_for_request_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    request: &RpcRequest,
    quote_response: &RpcResponse,
) -> Result<SignedOfferTransaction, WalletSdkError> {
    let (result, requested) = offer_quote_checked_for_request(request, quote_response)?;
    sign_validated_offer_quote(fee_limit, backup, result, &requested)
}

/// Signs nothing.
///
/// This is the signer that took a quote and no request. The quote is what a
/// node chose to answer. With no request to compare it with, the node chose
/// what was signed: for an offer that has an expiry, its amounts, its assets
/// and its expiry; for a cancellation, the offer it cancels. An offer quote is
/// signed only by [`wallet_sign_offer_transaction_for_request`].
///
/// The name and the arguments are kept so that a caller which has not been
/// changed yet still compiles, and gets this error where it used to sign.
pub fn wallet_sign_offer_transaction_from_quote(
    _backup: &WalletBackupFile,
    _quote_response: &RpcResponse,
) -> Result<SignedOfferTransaction, WalletSdkError> {
    Err(WalletSdkError::new(format!(
        "{OFFER_QUOTE_REQUEST_REQUIRED} (pass it to wallet_sign_offer_transaction_for_request)"
    )))
}

/// The first field of `requested` that would not be signed as the caller asked
/// for it, when `operation` is the operation the wallet would sign.
///
/// `operation` is the typed `OfferTransactionOperation`, which holds only the
/// fields this SDK knows. Read from JSON it leaves every other field out
/// without a word. So it is written back out as JSON and compared with the
/// request by [`offer_operation_difference`], which keeps the one equivalence:
/// an `offer_create` `expiration_height` that is absent is `0`.
fn offer_operation_not_preserved(
    requested: &Value,
    operation: &OfferTransactionOperation,
) -> Result<Option<OfferOperationDifference>, WalletSdkError> {
    let signed = serde_json::to_value(operation).map_err(|error| {
        WalletSdkError::new(format!("offer operation does not serialize: {error}"))
    })?;
    Ok(offer_operation_difference(requested, &signed))
}

/// Signs the operation of `result`, a validated `offer_fee_quote` result that
/// is for the request whose operation is `requested`
/// ([`validate_offer_quote_for_request`]).
fn sign_validated_offer_quote<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    result: &Value,
    requested: &Value,
) -> Result<SignedOfferTransaction, WalletSdkError> {
    let operation: OfferTransactionOperation = serde_json::from_value(
        field(result, "operation")
            .map_err(|error| {
                WalletSdkError::new(format!("offer fee quote operation missing: {error}"))
            })?
            .clone(),
    )
    .map_err(|error| {
        WalletSdkError::new(format!("offer fee quote operation parse failed: {error}"))
    })?;
    // What is signed is the typed operation. A field it does not hold would be
    // left out of the signature, and the comparison with the quote cannot see
    // that when the quote echoes the request. So that is refused here, before
    // anything is signed.
    if let Some(difference) = offer_operation_not_preserved(requested, &operation)? {
        return Err(WalletSdkError::new(
            difference.sentence("operation the wallet would sign"),
        ));
    }
    operation.validate().map_err(WalletSdkError::new)?;
    wallet_sign_offer_transaction_from_fields_with_fee_limit(
        fee_limit,
        backup,
        WalletSignOfferTransactionFields {
            chain_id: clean_string_field(result, "chain_id")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            genesis_hash: string_field(result, "genesis_hash")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            protocol_version: nonzero_u32_field(result, "protocol_version")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            source: clean_string_field(result, "source")
                .map_err(|error| WalletSdkError::new(error.to_string()))?
                .to_string(),
            fee: nonzero_u64_field(result, "minimum_fee")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            sequence: nonzero_u64_field(result, "sequence")
                .map_err(|error| WalletSdkError::new(error.to_string()))?,
            operation,
        },
    )
}

pub fn wallet_sign_offer_transaction_from_fields<'a>(
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignOfferTransactionFields,
) -> Result<SignedOfferTransaction, WalletSdkError> {
    wallet_sign_offer_transaction_from_fields_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        fields,
    )
}

pub fn wallet_sign_offer_transaction_from_fields_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    fields: WalletSignOfferTransactionFields,
) -> Result<SignedOfferTransaction, WalletSdkError> {
    fee_limit.check(fields.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &fields.chain_id,
        &fields.genesis_hash,
        fields.protocol_version,
    )?;
    if fields.fee == 0 {
        return Err(WalletSdkError::new(
            "wallet offer transaction fee must be nonzero",
        ));
    }
    if fields.sequence == 0 {
        return Err(WalletSdkError::new(
            "wallet offer transaction sequence must be nonzero",
        ));
    }

    let source = backup.address(&key_pair.public_key);
    if fields.source != source {
        return Err(WalletSdkError::new(format!(
            "offer transaction source `{}` does not match wallet address `{}`",
            fields.source, source
        )));
    }
    let public_key_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let unsigned = UnsignedOfferTransaction {
        everyday_intent: backup.everyday_intent(None)?,
        root_business: None,
        chain_id: fields.chain_id,
        genesis_hash: fields.genesis_hash,
        protocol_version: fields.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: fields.operation.transaction_kind().to_string(),
        signature_algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        source,
        fee: fields.fee,
        sequence: fields.sequence,
        operation: fields.operation,
    };
    unsigned.validate().map_err(WalletSdkError::new)?;
    let signing_bytes = unsigned.signing_bytes();
    let signature = backup.sign(
        &key_pair,
        TX_SIGNATURE_CONTEXT,
        &signing_bytes,
        "wallet offer transaction signature verification failed",
    )?;
    let signed = SignedOfferTransaction {
        unsigned,
        algorithm_id: key_pair.scheme.algorithm_id().to_string(),
        public_key_hex,
        signature_hex: crypto_bytes_to_hex(&signature),
    };
    signed.validate().map_err(WalletSdkError::new)?;
    Ok(signed)
}

pub fn wallet_sign_owned_transfer_order(
    backup: &WalletBackupFile,
    order: OwnedTransferOrder,
) -> Result<WalletOwnedTransferSignature, WalletSdkError> {
    wallet_sign_owned_transfer_order_with_fee_limit(WalletFeeLimit::default(), backup, order)
}

pub fn wallet_sign_owned_transfer_order_with_fee_limit(
    fee_limit: WalletFeeLimit,
    backup: &WalletBackupFile,
    order: OwnedTransferOrder,
) -> Result<WalletOwnedTransferSignature, WalletSdkError> {
    fee_limit.check(order.fee)?;
    validate_wallet_backup_file(backup)?;
    validate_owned_certificate_domain_for_wallet(backup, &order.domain)?;
    require_owned_certificate_domain_schema(
        &order.domain,
        postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2,
    )?;
    if order.inputs.is_empty() {
        return Err(WalletSdkError::new(
            "owned-transfer order must consume at least one input",
        ));
    }
    if order.outputs.is_empty() {
        return Err(WalletSdkError::new(
            "owned-transfer order must create at least one output",
        ));
    }

    let key_pair = derive_wallet_key_pair(backup)?;
    let owner_pubkey_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let signing_bytes = owned_transfer_signing_bytes(&order);
    let signature = ml_dsa_65_sign_with_context(
        &key_pair.private_key,
        &signing_bytes,
        OWNED_TRANSFER_CONTEXT,
    )
    .map_err(|error| WalletSdkError::new(format!("owned-transfer sign failed: {error}")))?;
    if !ml_dsa_65_verify_with_context(
        &key_pair.public_key,
        &signing_bytes,
        &signature,
        OWNED_TRANSFER_CONTEXT,
    ) {
        return Err(WalletSdkError::new(
            "owned-transfer owner signature verification failed",
        ));
    }

    Ok(WalletOwnedTransferSignature {
        owner_pubkey_hex,
        owner_signature_hex: crypto_bytes_to_hex(&signature),
        order,
    })
}

pub fn wallet_sign_owned_unwrap_order(
    backup: &WalletBackupFile,
    order: OwnedUnwrapOrder,
) -> Result<WalletOwnedUnwrapSignature, WalletSdkError> {
    wallet_sign_owned_unwrap_order_with_fee_limit(WalletFeeLimit::default(), backup, order)
}

pub fn wallet_sign_owned_unwrap_order_with_fee_limit(
    fee_limit: WalletFeeLimit,
    backup: &WalletBackupFile,
    order: OwnedUnwrapOrder,
) -> Result<WalletOwnedUnwrapSignature, WalletSdkError> {
    fee_limit.check(order.fee)?;
    validate_wallet_backup_file(backup)?;
    validate_owned_certificate_domain_for_wallet(backup, &order.domain)?;
    require_owned_certificate_domain_schema(
        &order.domain,
        postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2,
    )?;
    if order.inputs.is_empty() {
        return Err(WalletSdkError::new(
            "owned-unwrap order must consume at least one input",
        ));
    }
    if order.to_address.is_empty() {
        return Err(WalletSdkError::new(
            "owned-unwrap order requires a destination account",
        ));
    }
    if order.amount == 0 {
        return Err(WalletSdkError::new("owned-unwrap amount must be positive"));
    }
    if order.asset.is_empty() {
        return Err(WalletSdkError::new("owned-unwrap asset is required"));
    }

    let key_pair = derive_wallet_key_pair(backup)?;
    let owner_pubkey_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let signing_bytes = owned_unwrap_signing_bytes(&order);
    let signature =
        ml_dsa_65_sign_with_context(&key_pair.private_key, &signing_bytes, OWNED_UNWRAP_CONTEXT)
            .map_err(|error| WalletSdkError::new(format!("owned-unwrap sign failed: {error}")))?;
    if !ml_dsa_65_verify_with_context(
        &key_pair.public_key,
        &signing_bytes,
        &signature,
        OWNED_UNWRAP_CONTEXT,
    ) {
        return Err(WalletSdkError::new(
            "owned-unwrap owner signature verification failed",
        ));
    }

    Ok(WalletOwnedUnwrapSignature {
        owner_pubkey_hex,
        owner_signature_hex: crypto_bytes_to_hex(&signature),
        order,
    })
}

pub fn wallet_sign_owned_transfer_order_v3<'a>(
    backup: impl Into<WalletAccount<'a>>,
    order: postfiat_types::OwnedTransferOrderV3,
    capabilities: &postfiat_types::FastPayRecoveryCapabilitiesV1,
) -> Result<postfiat_types::SignedOwnedTransferOrderV3, WalletSdkError> {
    wallet_sign_owned_transfer_order_v3_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        order,
        capabilities,
    )
}

pub fn wallet_sign_owned_transfer_order_v3_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    order: postfiat_types::OwnedTransferOrderV3,
    capabilities: &postfiat_types::FastPayRecoveryCapabilitiesV1,
) -> Result<postfiat_types::SignedOwnedTransferOrderV3, WalletSdkError> {
    fee_limit.check(order.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &order.domain.chain_id,
        &order.domain.genesis_hash,
        order.domain.protocol_version,
    )?;
    let expected_epoch = match backup {
        WalletAccount::Legacy(_) => None,
        #[cfg(feature = "new-devnet-accounts")]
        WalletAccount::Appointed { epoch, .. } => Some(epoch),
    };
    if expected_epoch != order.recovery.owner_key_epoch {
        return Err(WalletSdkError::new(
            "FastPay order epoch does not match the wallet",
        ));
    }
    validate_fastpay_v3_wallet_context(&order.domain, &order.recovery, capabilities)?;
    if order.inputs.is_empty() || order.outputs.is_empty() {
        return Err(WalletSdkError::new(
            "FastPay v3 transfer requires inputs and outputs",
        ));
    }
    if order.recovery.lock_id != postfiat_types::fastpay_transfer_lock_id_v1(&order) {
        return Err(WalletSdkError::new(
            "FastPay v3 transfer lock ID does not match its order",
        ));
    }
    let owner_pubkey_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let signing_bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&order);
    let signature = backup.sign(
        &key_pair,
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        &signing_bytes,
        "FastPay signature verification failed",
    )?;
    Ok(postfiat_types::SignedOwnedTransferOrderV3 {
        order,
        owner_pubkey_hex,
        owner_signature_hex: crypto_bytes_to_hex(&signature),
    })
}

pub fn wallet_sign_owned_unwrap_order_v3<'a>(
    backup: impl Into<WalletAccount<'a>>,
    order: postfiat_types::OwnedUnwrapOrderV3,
    capabilities: &postfiat_types::FastPayRecoveryCapabilitiesV1,
) -> Result<postfiat_types::SignedOwnedUnwrapOrderV3, WalletSdkError> {
    wallet_sign_owned_unwrap_order_v3_with_fee_limit(
        WalletFeeLimit::default(),
        backup,
        order,
        capabilities,
    )
}

pub fn wallet_sign_owned_unwrap_order_v3_with_fee_limit<'a>(
    fee_limit: WalletFeeLimit,
    backup: impl Into<WalletAccount<'a>>,
    order: postfiat_types::OwnedUnwrapOrderV3,
    capabilities: &postfiat_types::FastPayRecoveryCapabilitiesV1,
) -> Result<postfiat_types::SignedOwnedUnwrapOrderV3, WalletSdkError> {
    fee_limit.check(order.fee)?;
    let backup = backup.into();
    let key_pair = backup.key(
        &order.domain.chain_id,
        &order.domain.genesis_hash,
        order.domain.protocol_version,
    )?;
    let expected_epoch = match backup {
        WalletAccount::Legacy(_) => None,
        #[cfg(feature = "new-devnet-accounts")]
        WalletAccount::Appointed { epoch, .. } => Some(epoch),
    };
    if expected_epoch != order.recovery.owner_key_epoch {
        return Err(WalletSdkError::new(
            "FastPay order epoch does not match the wallet",
        ));
    }
    validate_fastpay_v3_wallet_context(&order.domain, &order.recovery, capabilities)?;
    if order.inputs.is_empty() || order.to_address.is_empty() || order.amount == 0 {
        return Err(WalletSdkError::new(
            "FastPay v3 unwrap requires inputs, amount, and destination",
        ));
    }
    if order.recovery.lock_id != postfiat_types::fastpay_unwrap_lock_id_v1(&order) {
        return Err(WalletSdkError::new(
            "FastPay v3 unwrap lock ID does not match its order",
        ));
    }
    let owner_pubkey_hex = crypto_bytes_to_hex(&key_pair.public_key);
    let signing_bytes = postfiat_execution::owned_unwrap_v3_signing_bytes(&order);
    let signature = backup.sign(
        &key_pair,
        postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
        &signing_bytes,
        "FastPay signature verification failed",
    )?;
    Ok(postfiat_types::SignedOwnedUnwrapOrderV3 {
        order,
        owner_pubkey_hex,
        owner_signature_hex: crypto_bytes_to_hex(&signature),
    })
}

pub fn wallet_fastpay_transfer_lock_id_v1(order: &postfiat_types::OwnedTransferOrderV3) -> String {
    postfiat_types::fastpay_transfer_lock_id_v1(order)
}

pub fn wallet_fastpay_unwrap_lock_id_v1(order: &postfiat_types::OwnedUnwrapOrderV3) -> String {
    postfiat_types::fastpay_unwrap_lock_id_v1(order)
}

pub fn wallet_fastpay_transfer_certificate_digest_v3(
    certificate: &postfiat_types::OwnedTransferCertificateV3,
) -> Result<String, WalletSdkError> {
    postfiat_execution::fastpay_transfer_certificate_digest_v3(certificate)
        .map_err(|error| WalletSdkError::new(format!("FastPay certificate digest: {error:?}")))
}

pub fn wallet_fastpay_unwrap_certificate_digest_v3(
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
) -> Result<String, WalletSdkError> {
    postfiat_execution::fastpay_unwrap_certificate_digest_v3(certificate)
        .map_err(|error| WalletSdkError::new(format!("FastPay certificate digest: {error:?}")))
}

pub fn wallet_verify_fastpay_apply_ack_v1(
    acknowledgement: &postfiat_types::FastPayApplyAckV1,
    validator_public_key_hex: &str,
) -> Result<(), WalletSdkError> {
    acknowledgement
        .validate_shape()
        .map_err(|error| WalletSdkError::new(format!("FastPay apply acknowledgement: {error}")))?;
    if !postfiat_execution::verify_fastpay_apply_ack_v1(acknowledgement, validator_public_key_hex) {
        return Err(WalletSdkError::new(
            "FastPay apply acknowledgement signature is invalid",
        ));
    }
    Ok(())
}

fn validate_fastpay_v3_wallet_context(
    domain: &OwnedCertificateDomain,
    recovery: &postfiat_types::FastPayOrderRecoveryV1,
    capabilities: &postfiat_types::FastPayRecoveryCapabilitiesV1,
) -> Result<(), WalletSdkError> {
    capabilities.validate().map_err(WalletSdkError::new)?;
    validate_owned_domain_chain(&domain.chain_id, domain)?;
    require_owned_certificate_domain_schema(
        domain,
        postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3,
    )?;
    if domain != &capabilities.domain
        || recovery.committee_epoch != capabilities.committee_epoch
        || capabilities.current_height < recovery.valid_from_height
        || capabilities.current_height > recovery.expires_at_height
    {
        return Err(WalletSdkError::new(
            "FastPay v3 order does not match the live recovery capability",
        ));
    }
    recovery
        .validate(&capabilities.policy)
        .map_err(WalletSdkError::new)
}

pub(crate) fn owned_transfer_signing_bytes(order: &OwnedTransferOrder) -> Vec<u8> {
    let mut out = b"postfiat.owned-transfer.v2\0".to_vec();
    append_owned_certificate_domain(&mut out, &order.domain);
    out.extend(&(order.inputs.len() as u64).to_le_bytes());
    for input in &order.inputs {
        out.extend(&(input.id.len() as u64).to_le_bytes());
        out.extend(input.id.as_bytes());
        out.extend(&input.version.to_le_bytes());
    }
    out.extend(&(order.outputs.len() as u64).to_le_bytes());
    for output in &order.outputs {
        out.extend(&(output.owner_pubkey_hex.len() as u64).to_le_bytes());
        out.extend(output.owner_pubkey_hex.as_bytes());
        out.extend(&output.value.to_le_bytes());
        out.extend(&(output.asset.len() as u64).to_le_bytes());
        out.extend(output.asset.as_bytes());
    }
    out.extend(&order.fee.to_le_bytes());
    out.extend(&order.nonce.to_le_bytes());
    out.extend(&(order.memos.len() as u64).to_le_bytes());
    for memo in &order.memos {
        out.extend(memo.memo_type.as_bytes());
        out.push(0);
        out.extend(memo.memo_format.as_bytes());
        out.push(0);
        out.extend(memo.memo_data.as_bytes());
        out.push(0);
    }
    out
}

pub(crate) fn owned_unwrap_signing_bytes(order: &OwnedUnwrapOrder) -> Vec<u8> {
    let mut out = b"postfiat.owned-unwrap.v2\0".to_vec();
    append_owned_certificate_domain(&mut out, &order.domain);
    out.extend(&(order.inputs.len() as u64).to_le_bytes());
    for input in &order.inputs {
        out.extend(&(input.id.len() as u64).to_le_bytes());
        out.extend(input.id.as_bytes());
        out.extend(&input.version.to_le_bytes());
    }
    out.extend(&(order.to_address.len() as u64).to_le_bytes());
    out.extend(order.to_address.as_bytes());
    out.extend(&order.amount.to_le_bytes());
    out.extend(&(order.asset.len() as u64).to_le_bytes());
    out.extend(order.asset.as_bytes());
    out.extend(&order.fee.to_le_bytes());
    out.extend(&order.nonce.to_le_bytes());
    out.extend(&(order.memos.len() as u64).to_le_bytes());
    for memo in &order.memos {
        out.extend(memo.memo_type.as_bytes());
        out.push(0);
        out.extend(memo.memo_format.as_bytes());
        out.push(0);
        out.extend(memo.memo_data.as_bytes());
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

/// Fail closed before a wallet signs a FastPay order for a foreign or malformed
/// certificate domain. The genesis and registry values are signed exactly; the
/// validator independently compares them with its live chain configuration.
pub fn validate_owned_certificate_domain_for_wallet(
    backup: &WalletBackupFile,
    domain: &OwnedCertificateDomain,
) -> Result<(), WalletSdkError> {
    validate_owned_domain_chain(&backup.chain_id, domain)
}

fn validate_owned_domain_chain(
    chain_id: &str,
    domain: &OwnedCertificateDomain,
) -> Result<(), WalletSdkError> {
    if !matches!(
        domain.schema.as_str(),
        postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2
            | postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3
    ) {
        return Err(WalletSdkError::new(
            "FastPay certificate domain uses an unsupported schema",
        ));
    }
    if domain.chain_id != chain_id {
        return Err(WalletSdkError::new(format!(
            "FastPay certificate domain chain `{}` does not match wallet chain `{}`",
            domain.chain_id, chain_id
        )));
    }
    if domain.protocol_version == 0 {
        return Err(WalletSdkError::new(
            "FastPay certificate domain protocol version must be nonzero",
        ));
    }
    for (field, value) in [
        ("genesis_hash", domain.genesis_hash.as_str()),
        ("registry_id", domain.registry_id.as_str()),
    ] {
        let bytes = crypto_hex_to_bytes(value).map_err(|error| {
            WalletSdkError::new(format!(
                "FastPay certificate domain {field} is invalid: {error}"
            ))
        })?;
        if bytes.len() != 48 {
            return Err(WalletSdkError::new(format!(
                "FastPay certificate domain {field} must encode 48 bytes"
            )));
        }
    }
    Ok(())
}

fn require_owned_certificate_domain_schema(
    domain: &OwnedCertificateDomain,
    expected: &str,
) -> Result<(), WalletSdkError> {
    if domain.schema != expected {
        return Err(WalletSdkError::new(format!(
            "FastPay order requires certificate domain schema `{expected}`"
        )));
    }
    Ok(())
}

pub fn recovery_code(seed: &[u8; 32]) -> Zeroizing<String> {
    let digest = Zeroizing::new(crypto_hash_bytes("postfiat.recovery.v1", seed));
    let mut out = Zeroizing::new(String::with_capacity(89));
    out.push_str("pfseed1-");
    out.push_str(&Zeroizing::new(crypto_bytes_to_hex(seed)));
    out.push('-');
    out.push_str(&crypto_bytes_to_hex(&digest[..8]));
    out
}

fn backup_checksum(backup: &WalletBackupFile) -> String {
    let body = Zeroizing::new(
        serde_json::to_vec(&(
            &backup.schema,
            &backup.algorithm_id,
            &backup.kdf,
            &backup.derivation_domain,
            &backup.chain_id,
            backup.account_index,
            &backup.key_role,
            &backup.child_seed,
        ))
        .expect("fixed wallet fields"),
    );
    crypto_bytes_to_hex(&crypto_hash_bytes("postfiat.wallet.backup.v2", &body)[..16])
}

pub fn validate_wallet_backup_file(backup: &WalletBackupFile) -> Result<(), WalletSdkError> {
    if backup.schema == WALLET_BACKUP_FILE_SCHEMA {
        if !backup.master_seed_hex.is_empty()
            || backup.checksum != backup_checksum(backup)
            || backup.child_seed.len() != 64
            || !backup
                .child_seed
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(WalletSdkError::new(
                "invalid wallet child or backup checksum",
            ));
        }
    } else if backup.schema != "postfiat-wallet-backup-v1"
        || !backup.child_seed.is_empty()
        || !backup.checksum.is_empty()
    {
        return Err(WalletSdkError::new(format!(
            "wallet backup uses unsupported schema `{}`",
            backup.schema
        )));
    }
    if AllowedSchemes::ml_dsa_65_only()
        .parse(&backup.algorithm_id)
        .is_err()
    {
        return Err(WalletSdkError::new(format!(
            "wallet backup uses unsupported algorithm `{}`",
            backup.algorithm_id
        )));
    }
    if backup.kdf != WALLET_DERIVATION_KDF {
        return Err(WalletSdkError::new(format!(
            "wallet backup uses unsupported KDF `{}`",
            backup.kdf
        )));
    }
    if backup.derivation_domain != WALLET_DERIVATION_DOMAIN {
        return Err(WalletSdkError::new(format!(
            "wallet backup uses unsupported derivation domain `{}`",
            backup.derivation_domain
        )));
    }
    validate_wallet_chain_id(&backup.chain_id)?;
    if backup.key_role != WALLET_KEY_ROLE_TRANSPARENT_SPEND {
        return Err(WalletSdkError::new(format!(
            "wallet backup uses unsupported key role `{}`",
            backup.key_role
        )));
    }
    if backup.schema == WALLET_BACKUP_FILE_SCHEMA {
        return Ok(());
    }
    let normalized_seed =
        Zeroizing::new(normalized_wallet_master_seed_hex(&backup.master_seed_hex)?);
    if backup.master_seed_hex.as_str() != normalized_seed.as_str() {
        return Err(WalletSdkError::new(
            "wallet backup master seed must be lowercase canonical hex",
        ));
    }
    Ok(())
}

fn validate_wallet_chain_id(chain_id: &str) -> Result<(), WalletSdkError> {
    postfiat_types::Genesis::try_new(chain_id.to_string()).map_err(WalletSdkError::new)?;
    Ok(())
}

// Backup v1 fixes ML-DSA-65 independently of the chain admission policy.
pub(super) fn derive_account_signing_key(
    backup: &WalletBackupFile,
) -> Result<SignatureKeyPair, WalletSdkError> {
    let seed = derive_wallet_seed(backup)?;
    let scheme = AllowedSchemes::ml_dsa_65_only()
        .parse(&backup.algorithm_id)
        .map_err(|error| WalletSdkError::new(error.to_string()))?;
    signature::keygen_from_seed(scheme, &seed)
        .map_err(|error| WalletSdkError::new(error.to_string()))
}

pub fn derive_wallet_key_pair(
    backup: &WalletBackupFile,
) -> Result<postfiat_crypto_provider::MlDsa65KeyPair, WalletSdkError> {
    if backup.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err(WalletSdkError::new(format!(
            "wallet backup uses unsupported algorithm `{}`",
            backup.algorithm_id
        )));
    }
    let key = derive_account_signing_key(backup)?;
    Ok(postfiat_crypto_provider::MlDsa65KeyPair {
        public_key: key.public_key,
        private_key: key.private_key,
    })
}

fn derive_wallet_seed(backup: &WalletBackupFile) -> Result<Zeroizing<[u8; 32]>, WalletSdkError> {
    validate_wallet_backup_file(backup)?;
    if backup.schema == WALLET_BACKUP_FILE_SCHEMA {
        return wallet_master_seed_bytes(&backup.child_seed).map(Zeroizing::new);
    }
    derive_child(backup, &backup.master_seed_hex)
}

// Private-only derivation. Keep the v1 address mapping, but give the signer
// only its own role, chain and index child, never its parent or sibling keys.
fn derive_child(
    backup: &WalletBackupFile,
    hex: &str,
) -> Result<Zeroizing<[u8; 32]>, WalletSdkError> {
    let master_seed = Zeroizing::new(wallet_master_seed_bytes(hex)?);
    let master_seed_hex = Zeroizing::new(crypto_bytes_to_hex(&master_seed[..]));
    let derivation_payload = Zeroizing::new(
        serde_json::to_vec(&(
            WALLET_DERIVATION_DOMAIN,
            backup.algorithm_id.as_str(),
            backup.chain_id.as_str(),
            backup.account_index,
            backup.key_role.as_str(),
            master_seed_hex.as_str(),
        ))
        .map_err(|error| WalletSdkError::new(error.to_string()))?,
    );
    let digest = Zeroizing::new(crypto_hash_bytes(
        WALLET_DERIVATION_DOMAIN,
        &derivation_payload,
    ));
    let mut seed = Zeroizing::new([0u8; 32]);
    seed.copy_from_slice(&digest[..32]);
    Ok(seed)
}

fn normalized_wallet_master_seed_hex(seed_hex: &str) -> Result<String, WalletSdkError> {
    let seed = Zeroizing::new(wallet_master_seed_bytes(seed_hex)?);
    Ok(crypto_bytes_to_hex(&seed[..]))
}

fn wallet_master_seed_bytes(seed_hex: &str) -> Result<[u8; 32], WalletSdkError> {
    let bytes = Zeroizing::new(crypto_hex_to_bytes(seed_hex).map_err(|error| {
        WalletSdkError::new(format!("wallet master seed hex is invalid: {error}"))
    })?);
    if bytes.len() != 32 {
        return Err(WalletSdkError::new(format!(
            "wallet master seed hex must decode to 32 bytes, got {}",
            bytes.len()
        )));
    }
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&bytes);
    Ok(seed)
}

#[cfg(test)]
mod backup_tests {
    use super::*;
    #[test]
    fn checksummed_recovery_and_isolated_children() {
        let parent = [0x34; 32];
        let code = recovery_code(&parent);
        let mut child = wallet_backup_from_master_seed("test", code.as_str(), 0).unwrap();
        let sibling = wallet_backup_from_master_seed("test", code.as_str(), 1).unwrap();
        assert_ne!(child.child_seed, sibling.child_seed);
        let mut corrupted = code.clone();
        corrupted.replace_range(8..9, "0");
        assert!(wallet_backup_from_master_seed("test", corrupted.as_str(), 0).is_err());
        let json = serde_json::to_string(&child).unwrap();
        assert!(!json.contains("master_seed_hex") && !json.contains(&"34".repeat(32)));
        let restored = serde_json::from_str(&json).unwrap();
        assert_eq!(
            wallet_identity_from_backup(&child).unwrap(),
            wallet_identity_from_backup(&restored).unwrap()
        );
        child.account_index = 1;
        assert!(wallet_identity_from_backup(&child).is_err());
        child.account_index = 0;
        child.child_seed.replace_range(0..1, "g");
        assert!(wallet_identity_from_backup(&child).is_err());
    }
}
