pub use BridgeChainDomain as FastSwapChainDomainV1;
pub use BridgeCodecError as FastSwapCodecError;
pub use BridgeCommitteeRoot as FastSwapCommitteeRootV1;
pub use BridgeOpaqueHash48 as FastSwapOpaqueHashV1;
pub const FASTSWAP_MAX_INTENT_BYTES: usize = 128 * 1024;
pub const FASTSWAP_MAX_VALIDATORS: usize =
    crate::validator_profile::PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT;
pub const FASTLANE_SIGNED_ROW_BYTES: usize = 32 * 1024;
pub const FASTLANE_QC_BYTES: usize = 64
    + FASTSWAP_MAX_VALIDATORS
        * (FASTLANE_SIGNED_ROW_BYTES + 8 + postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES);
const _: () = assert!(
    postfiat_crypto_provider::ML_DSA_65_SIGNATURE_BYTES
        <= postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
);
fn fastlane_encoder() -> Encoder {
    Encoder {
        bytes: Vec::new(),
        limit: FASTLANE_QC_BYTES + BRIDGE_MAX_CANONICAL_BYTES,
    }
}

pub const FASTSWAP_MAX_STRING_BYTES: usize = 4096;

pub const FASTSWAP_SCHEMA_VERSION_V1: u32 = 1;
pub const FASTSWAP_SCHEMA_VERSION_ML_DSA_87: u32 = 2;
pub const FASTSWAP_INTENT_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastswap/intent/v1";
pub const FASTSWAP_VOTE_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastswap/vote/v1";
pub const FASTLANE_DEPOSIT_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastlane/deposit/v1";
pub const OWNED_DEPOSIT_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/owned-deposit/v1";
pub const FASTLANE_CHECKPOINT_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastlane/checkpoint/v1";
pub const FASTLANE_CONTROL_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastlane/control/v1";
pub const FASTLANE_ASSET_CONTROL_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastlane/asset-control/v1";
pub const FASTLANE_EXIT_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastlane/exit/v1";
pub const FASTLANE_EXIT_VOTE_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastlane/exit-vote/v1";
pub const FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1: &str = "fastswap_v1_bootstrap:";
pub const FASTSWAP_MAX_ASSET_INPUTS_PER_PARTY: usize = 16;
pub const FASTSWAP_MAX_FEE_INPUTS_PER_PARTY: usize = 4;
pub const FASTSWAP_MAX_OUTPUTS: usize = 8;
pub const FASTSWAP_ML_DSA_65: &str = "ML-DSA-65";

hash48_newtype!(FastAssetIdV1);
hash48_newtype!(FastAssetRuleHashV1);
hash48_newtype!(FastSwapPolicyHashV1);
hash48_newtype!(FastSwapIntentIdV1);
hash48_newtype!(FastSwapIdV1);
hash48_newtype!(FastSwapEffectsDigestV1);
hash48_newtype!(FastSwapReceiptDigestV1);
hash48_newtype!(FastSwapCertificateDigestV1);
hash48_newtype!(FastSwapMarketEnvelopeHashV1);
hash48_newtype!(FastSwapRfqHashV1);
hash48_newtype!(FastSwapDepositIdV1);
hash48_newtype!(FastSwapExitClaimIdV1);
hash48_newtype!(FastSwapControlCertificateIdV1);
hash48_newtype!(FastAssetDefinitionHashV1);
hash48_newtype!(FastHolderPermitIdV1);
hash48_newtype!(FastLaneCheckpointIdV1);
hash48_newtype!(FastLaneExitIdV1);
hash48_newtype!(FastLaneExitEffectsDigestV1);
hash48_newtype!(FastSwapBootstrapIdV1);

impl FastAssetIdV1 {
    pub fn native_pft() -> Self {
        Self(hash48(b"postfiat.fastlane.asset.native_pft.v1", b"PFT"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FastObjectIdV1(pub [u8; 32]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FastObjectKeyV1 {
    pub object_id: FastObjectIdV1,
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapCommitteeDomainV1 {
    pub chain: FastSwapChainDomainV1,
    pub fastswap_schema_version: u32,
    pub committee_epoch: u64,
    pub committee_root: FastSwapCommitteeRootV1,
    pub validator_count: u16,
    pub quorum: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapValidatorV1 {
    pub validator_id: String,
    pub public_key: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapCommitteeV1 {
    pub domain: FastSwapCommitteeDomainV1,
    pub validators: Vec<FastSwapValidatorV1>,
}

impl FastSwapCommitteeV1 {
    pub fn computed_root(&self) -> Result<FastSwapCommitteeRootV1, FastSwapCodecError> {
        if self.validators.len() != usize::from(self.domain.validator_count)
            || !self
                .validators
                .windows(2)
                .all(|pair| pair[0].validator_id < pair[1].validator_id)
        {
            return Err(FastSwapCodecError::NonCanonical("validator roster"));
        }
        let mut bytes = Vec::new();
        let scheme = self.domain.signature_scheme()?;
        if scheme == crate::validator_profile::ACTIVE {
            bytes.push(crate::compact_vote::compact_scheme_tag(scheme));
        }
        for validator in &self.validators {
            if validator.validator_id.is_empty()
                || validator.validator_id.len() > crate::validator_profile::MAX_VALIDATOR_ID_BYTES
                || validator.public_key.len() != scheme.public_key_len()
            {
                return Err(FastSwapCodecError::NonCanonical("validator key width"));
            }
            append_len_bytes(&mut bytes, validator.validator_id.as_bytes())?;
            append_len_bytes(&mut bytes, &validator.public_key)?;
        }
        Ok(FastSwapCommitteeRootV1(hash48(
            b"postfiat.fastswap.committee.v1",
            &bytes,
        )))
    }

    pub fn validate(&self) -> Result<(), FastSwapCodecError> {
        self.domain.validate()?;
        if self.computed_root()? != self.domain.committee_root {
            return Err(FastSwapCodecError::NonCanonical("committee root"));
        }
        Ok(())
    }

    pub fn verify_member_signature(
        &self,
        key: &[u8],
        message: &[u8],
        signature: &[u8],
        context: &[u8],
    ) -> bool {
        self.domain.signature_scheme().is_ok_and(|scheme| {
            postfiat_crypto_provider::signature::verify(scheme, key, context, message, signature)
                .is_ok()
        })
    }

    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.validate()?;
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPCOMMITTEE")?;
        encode_domain(&mut encoder, &self.domain)?;
        encoder.u16(len_u16(self.validators.len(), "committee validators")?);
        for validator in &self.validators {
            encoder.string(&validator.validator_id)?;
            encoder.bytes(&validator.public_key)?;
        }
        Ok(encoder.finish())
    }
}

impl FastSwapCommitteeDomainV1 {
    pub fn signature_scheme(
        &self,
    ) -> Result<postfiat_crypto_provider::SignatureScheme, FastSwapCodecError> {
        match self.fastswap_schema_version {
            FASTSWAP_SCHEMA_VERSION_V1 => Ok(postfiat_crypto_provider::SignatureScheme::MlDsa65),
            #[cfg(feature = "new-devnet-accounts")]
            FASTSWAP_SCHEMA_VERSION_ML_DSA_87 => Ok(crate::validator_profile::ACTIVE),
            n => Err(FastSwapCodecError::InvalidSchema(n)),
        }
    }

    /// Auxiliary committees use their governed epoch and the suite selected at genesis.
    pub fn matches_validator_profile(&self, selected: bool) -> bool {
        let expected = if selected {
            crate::validator_profile::ACTIVE
        } else {
            postfiat_crypto_provider::SignatureScheme::MlDsa65
        };
        self.signature_scheme() == Ok(expected)
    }

    pub fn validate(&self) -> Result<(), FastSwapCodecError> {
        self.signature_scheme()?;
        if self.chain.chain_id.is_empty() || self.chain.chain_id.len() > FASTSWAP_MAX_STRING_BYTES {
            return Err(FastSwapCodecError::LengthExceeded("chain_id"));
        }
        let n = usize::from(self.validator_count);
        let expected = (2 * n) / 3 + 1;
        if !(4..=FASTSWAP_MAX_VALIDATORS).contains(&n) || usize::from(self.quorum) != expected {
            return Err(FastSwapCodecError::NonCanonical("committee quorum"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastAssetControlStateV1 {
    Spendable,
    Frozen {
        control_certificate_id: FastSwapControlCertificateIdV1,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastObjectOriginV1 {
    Deposit {
        deposit_id: FastSwapDepositIdV1,
    },
    FastSwapOutput {
        swap_id: FastSwapIdV1,
        output_index: u16,
    },
    FastPaymentOutput {
        certificate_id: FastSwapCertificateDigestV1,
        output_index: u16,
    },
    Change {
        operation_id: FastSwapIdV1,
        output_index: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastAssetObjectV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub owner_address: Option<String>,
    pub key: FastObjectKeyV1,
    pub owner_pubkey: Vec<u8>,
    pub asset_id: FastAssetIdV1,
    pub asset_rule_hash: FastAssetRuleHashV1,
    pub amount_atoms: u64,
    pub control_state: FastAssetControlStateV1,
    pub origin: FastObjectOriginV1,
}

impl FastAssetObjectV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTASSETOBJECT")?;
        encode_object(&mut encoder, self)?;
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastAssetRuleV1 {
    pub asset_id: FastAssetIdV1,
    pub asset_definition_hash: FastAssetDefinitionHashV1,
    pub issuer_address: String,
    pub issuer_control_pubkey: Vec<u8>,
    pub requires_authorization: bool,
    pub freeze_enabled: bool,
    pub clawback_enabled: bool,
    pub fast_lane_enabled: bool,
    pub valid_from_height: u64,
    pub valid_through_height: u64,
}

impl FastAssetRuleV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTASSETRULE")?;
        encoder.fixed(&self.asset_id.0)?;
        encoder.fixed(&self.asset_definition_hash.0)?;
        encoder.string(&self.issuer_address)?;
        encoder.bytes(&self.issuer_control_pubkey)?;
        encoder.boolean(self.requires_authorization);
        encoder.boolean(self.freeze_enabled);
        encoder.boolean(self.clawback_enabled);
        encoder.boolean(self.fast_lane_enabled);
        encoder.u64(self.valid_from_height);
        encoder.u64(self.valid_through_height);
        Ok(encoder.finish())
    }

    pub fn rule_hash(&self) -> Result<FastAssetRuleHashV1, FastSwapCodecError> {
        Ok(FastAssetRuleHashV1(hash48(
            b"postfiat.fastlane.asset_rule.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastHolderPermitV1 {
    pub permit_id: FastHolderPermitIdV1,
    pub asset_id: FastAssetIdV1,
    pub owner_pubkey: Vec<u8>,
    /// Immutable recovery owner for a permit issued on the account profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_address: Option<String>,
    pub valid_from_height: u64,
    pub valid_through_height: u64,
    pub consensus_receipt_digest: FastSwapOpaqueHashV1,
}

impl FastHolderPermitV1 {
    fn encode_recovery_owner(&self, encoder: &mut Encoder) -> Result<(), FastSwapCodecError> {
        if let Some(address) = &self.recovery_address {
            if !cfg!(feature = "new-devnet-accounts")
                || !crate::root_accounts::RootAddress::is_canonical(address)
            {
                return Err(FastSwapCodecError::NonCanonical(
                    "holder permit recovery address",
                ));
            }
            encoder.fixed(b"PFPERMITOWNER2")?;
            encoder.string(address)?;
        }
        Ok(())
    }

    pub fn computed_id(&self) -> Result<FastHolderPermitIdV1, FastSwapCodecError> {
        if self.owner_pubkey.is_empty()
            || self.owner_pubkey.len() > FASTSWAP_MAX_INTENT_BYTES
            || self.valid_from_height > self.valid_through_height
        {
            return Err(FastSwapCodecError::NonCanonical("holder permit"));
        }
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTHOLDERPERMIT")?;
        encoder.fixed(&self.asset_id.0)?;
        encoder.bytes(&self.owner_pubkey)?;
        encoder.u64(self.valid_from_height);
        encoder.u64(self.valid_through_height);
        encoder.fixed(&self.consensus_receipt_digest.0)?;
        self.encode_recovery_owner(&mut encoder)?;
        Ok(FastHolderPermitIdV1(hash48(
            b"postfiat.fastlane.holder_permit.v1",
            &encoder.finish(),
        )))
    }

    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        if self.computed_id()? != self.permit_id {
            return Err(FastSwapCodecError::NonCanonical("holder permit id"));
        }
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTHOLDERPERMITSTATE")?;
        encoder.fixed(&self.permit_id.0)?;
        encoder.fixed(&self.asset_id.0)?;
        encoder.bytes(&self.owner_pubkey)?;
        encoder.u64(self.valid_from_height);
        encoder.u64(self.valid_through_height);
        encoder.fixed(&self.consensus_receipt_digest.0)?;
        self.encode_recovery_owner(&mut encoder)?;
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastAssetControlActionV1 {
    Freeze,
    Unfreeze,
    Clawback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastAssetControlCommandV1 {
    pub domain: FastSwapCommitteeDomainV1,
    pub action: FastAssetControlActionV1,
    pub input: FastObjectKeyV1,
    pub issuer_address: String,
    pub issuer_control_pubkey: Vec<u8>,
    pub expires_at_height: u64,
    pub nonce: [u8; 32],
}

impl FastAssetControlCommandV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.domain.validate()?;
        if self.input.version == 0
            || self.issuer_address.is_empty()
            || self.issuer_address.len() > FASTSWAP_MAX_STRING_BYTES
            || self.issuer_control_pubkey.is_empty()
            || self.issuer_control_pubkey.len() > FASTSWAP_MAX_INTENT_BYTES
            || self.expires_at_height == 0
        {
            return Err(FastSwapCodecError::NonCanonical("asset control command"));
        }
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTASSETCONTROL")?;
        encode_domain(&mut encoder, &self.domain)?;
        encoder.u8(match self.action {
            FastAssetControlActionV1::Freeze => 1,
            FastAssetControlActionV1::Unfreeze => 2,
            FastAssetControlActionV1::Clawback => 3,
        });
        encoder.key(self.input)?;
        encoder.string(&self.issuer_address)?;
        encoder.bytes(&self.issuer_control_pubkey)?;
        encoder.u64(self.expires_at_height);
        encoder.fixed(&self.nonce)?;
        Ok(encoder.finish())
    }

    pub fn operation_id(&self) -> Result<FastSwapIdV1, FastSwapCodecError> {
        Ok(FastSwapIdV1(hash48(
            b"postfiat.fastlane.asset_control.operation_id.v1",
            &self.canonical_bytes()?,
        )))
    }

    pub fn intent_id(&self) -> Result<FastSwapIntentIdV1, FastSwapCodecError> {
        Ok(FastSwapIntentIdV1(hash48(
            b"postfiat.fastlane.asset_control.intent_id.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedFastAssetControlCommandV1 {
    pub command: FastAssetControlCommandV1,
    pub algorithm_id: String,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(with = "crate::root_accounts::deposit::wire_signature")
    )]
    pub signature: Vec<u8>,
}

impl SignedFastAssetControlCommandV1 {
    pub fn operation_id(&self) -> Result<FastSwapIdV1, FastSwapCodecError> {
        self.command.operation_id()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneReserveBalanceV1 {
    pub asset_id: FastAssetIdV1,
    #[serde(with = "fastlane_u128_hex_serde")]
    pub amount_atoms: u128,
}

impl FastLaneReserveBalanceV1 {
    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANERESERVE")?;
        encoder.fixed(&self.asset_id.0)?;
        encoder.u128(self.amount_atoms);
        Ok(encoder.finish())
    }
}

mod fastlane_u128_hex_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(value: &u128, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&format!("{value:032x}"))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<u128, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        if value.len() != 32 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(serde::de::Error::custom(
                "expected a 32-character hexadecimal FastLane amount",
            ));
        }
        u128::from_str_radix(&value, 16).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneDepositV1 {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    pub domain: FastSwapChainDomainV1,
    pub source_address: String,
    pub source_pubkey: Vec<u8>,
    pub sequence: u64,
    pub fee_pft: u64,
    pub destination_owner_pubkey: Vec<u8>,
    pub destination_holder_permit_id: Option<FastHolderPermitIdV1>,
    pub asset_id: FastAssetIdV1,
    pub asset_rule_hash: FastAssetRuleHashV1,
    pub amount_atoms: u64,
    pub nonce: [u8; 32],
}

impl FastLaneDepositV1 {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANEDEPOSIT")?;
        encoder.string(&self.domain.chain_id)?;
        encoder.fixed(&self.domain.genesis_hash.0)?;
        encoder.u32(self.domain.protocol_version);
        encoder.string(&self.source_address)?;
        encoder.bytes(&self.source_pubkey)?;
        encoder.u64(self.sequence);
        encoder.u64(self.fee_pft);
        encoder.bytes(&self.destination_owner_pubkey)?;
        match self.destination_holder_permit_id {
            Some(permit_id) => {
                encoder.u8(1);
                encoder.fixed(&permit_id.0)?;
            }
            None => encoder.u8(0),
        }
        encoder.fixed(&self.asset_id.0)?;
        encoder.fixed(&self.asset_rule_hash.0)?;
        encoder.u64(self.amount_atoms);
        encoder.fixed(&self.nonce)?;
        let mut bytes = encoder.finish();
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut bytes);
        }
        Ok(bytes)
    }

    pub fn deposit_id(&self) -> Result<FastSwapDepositIdV1, FastSwapCodecError> {
        Ok(FastSwapDepositIdV1(hash48(
            b"postfiat.fastlane.deposit_id.v1",
            &self.signing_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedFastLaneDepositV1 {
    pub deposit: FastLaneDepositV1,
    pub algorithm_id: String,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(with = "crate::root_accounts::deposit::wire_signature")
    )]
    pub signature: Vec<u8>,
}

/// Consensus-ordered account-to-FastPay deposit. Unlike the retired
/// `wrap_owned` RPC, every debit field is authorized by the source account and
/// the resulting object ID is derived deterministically from this envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedDepositV1 {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    pub domain: FastSwapChainDomainV1,
    pub source_address: String,
    pub source_pubkey: Vec<u8>,
    pub sequence: u64,
    pub fee_pft: u64,
    pub destination_owner_pubkey: Vec<u8>,
    pub asset: String,
    pub amount_atoms: u64,
    pub valid_through_height: u64,
    pub nonce: [u8; 32],
}

impl OwnedDepositV1 {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFOWNEDDEPOSIT")?;
        encoder.string(&self.domain.chain_id)?;
        encoder.fixed(&self.domain.genesis_hash.0)?;
        encoder.u32(self.domain.protocol_version);
        encoder.string(&self.source_address)?;
        encoder.bytes(&self.source_pubkey)?;
        encoder.u64(self.sequence);
        encoder.u64(self.fee_pft);
        encoder.bytes(&self.destination_owner_pubkey)?;
        encoder.string(&self.asset)?;
        encoder.u64(self.amount_atoms);
        encoder.u64(self.valid_through_height);
        encoder.fixed(&self.nonce)?;
        let mut bytes = encoder.finish();
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut bytes);
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOwnedDepositV1 {
    pub deposit: OwnedDepositV1,
    pub algorithm_id: String,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(with = "crate::root_accounts::deposit::wire_signature")
    )]
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneDepositReceiptV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub owner_address: Option<String>,
    pub deposit_id: FastSwapDepositIdV1,
    pub accepted: bool,
    pub code: String,
    pub destination_owner_pubkey: Vec<u8>,
    pub asset_id: FastAssetIdV1,
    pub asset_rule_hash: FastAssetRuleHashV1,
    pub amount_atoms: u64,
    pub initial_object_key: FastObjectKeyV1,
}

impl FastLaneDepositReceiptV1 {
    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANEDEPOSITRECEIPT")?;
        encoder.fixed(&self.deposit_id.0)?;
        encoder.boolean(self.accepted);
        encoder.string(&self.code)?;
        encoder.bytes(&self.destination_owner_pubkey)?;
        encoder.fixed(&self.asset_id.0)?;
        encoder.fixed(&self.asset_rule_hash.0)?;
        encoder.u64(self.amount_atoms);
        encoder.key(self.initial_object_key)?;
        if let Some(owner) = &self.owner_address {
            encoder.string(owner)?;
        }
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneExitClaimV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub owner_address: Option<String>,
    pub exit_claim_id: FastSwapExitClaimIdV1,
    pub committee: FastSwapCommitteeDomainV1,
    pub owner_pubkey: Vec<u8>,
    pub destination_address: String,
    pub asset_id: FastAssetIdV1,
    pub asset_rule_hash: FastAssetRuleHashV1,
    pub amount_atoms: u64,
}

impl FastAssetObjectV1 {
    pub fn matches_owner(&self, address: &str, key: &[u8]) -> bool {
        match self.owner_address.as_deref() {
            Some(owner) => owner == address,
            None => self.owner_pubkey == key,
        }
    }
}

impl FastLaneExitClaimV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANEEXITCLAIM")?;
        encoder.fixed(&self.exit_claim_id.0)?;
        encode_domain(&mut encoder, &self.committee)?;
        encoder.bytes(&self.owner_pubkey)?;
        encoder.string(&self.destination_address)?;
        encoder.fixed(&self.asset_id.0)?;
        encoder.fixed(&self.asset_rule_hash.0)?;
        encoder.u64(self.amount_atoms);
        if let Some(owner) = &self.owner_address {
            encoder.string(owner)?;
        }
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedFastLaneRedeemV1 {
    pub claim: FastLaneExitClaimV1,
    pub exit_effects_qc: FastLaneExitCertificateV1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneExitIntentV1 {
    pub committee: FastSwapCommitteeDomainV1,
    pub owner_address: String,
    pub owner_pubkey: Vec<u8>,
    pub inputs: Vec<FastObjectKeyV1>,
    pub asset_id: FastAssetIdV1,
    pub asset_rule_hash: FastAssetRuleHashV1,
    pub amount_atoms: u64,
    pub destination_address: String,
    pub nonce: [u8; 32],
}

impl FastLaneExitIntentV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        if self.inputs.is_empty() || !strictly_sorted_unique(&self.inputs) {
            return Err(FastSwapCodecError::NonCanonical("exit inputs"));
        }
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANEEXIT")?;
        encode_domain(&mut encoder, &self.committee)?;
        encoder.string(&self.owner_address)?;
        encoder.bytes(&self.owner_pubkey)?;
        encoder.keys(&self.inputs)?;
        encoder.fixed(&self.asset_id.0)?;
        encoder.fixed(&self.asset_rule_hash.0)?;
        encoder.u64(self.amount_atoms);
        encoder.string(&self.destination_address)?;
        encoder.fixed(&self.nonce)?;
        Ok(encoder.finish())
    }

    pub fn exit_id(&self) -> Result<FastLaneExitIdV1, FastSwapCodecError> {
        Ok(FastLaneExitIdV1(hash48(
            b"postfiat.fastlane.exit_id.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedFastLaneExitIntentV1 {
    pub intent: FastLaneExitIntentV1,
    pub algorithm_id: String,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(with = "crate::root_accounts::deposit::wire_signature")
    )]
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneExitEffectsV1 {
    pub exit_id: FastLaneExitIdV1,
    pub consumed: Vec<FastObjectKeyV1>,
    pub claim: FastLaneExitClaimV1,
}

impl FastLaneExitEffectsV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        if self.consumed.is_empty() || !strictly_sorted_unique(&self.consumed) {
            return Err(FastSwapCodecError::NonCanonical("exit effects inputs"));
        }
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANEEXITEFFECT")?;
        encoder.fixed(&self.exit_id.0)?;
        encoder.keys(&self.consumed)?;
        encoder.bytes(&self.claim.canonical_bytes()?)?;
        Ok(encoder.finish())
    }

    pub fn digest(&self) -> Result<FastLaneExitEffectsDigestV1, FastSwapCodecError> {
        Ok(FastLaneExitEffectsDigestV1(hash48(
            b"postfiat.fastlane.exit_effects.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneExitVoteV1 {
    pub committee: FastSwapCommitteeDomainV1,
    pub exit_id: FastLaneExitIdV1,
    pub effects_digest: FastLaneExitEffectsDigestV1,
    pub validator_id: String,
    pub signature: Vec<u8>,
}

impl FastLaneExitVoteV1 {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANEEXITVOTE")?;
        encode_domain(&mut encoder, &self.committee)?;
        encoder.fixed(&self.exit_id.0)?;
        encoder.fixed(&self.effects_digest.0)?;
        encoder.string(&self.validator_id)?;
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneExitCertificateV1 {
    pub effects: FastLaneExitEffectsV1,
    pub votes: Vec<FastLaneExitVoteV1>,
}

impl FastLaneExitCertificateV1 {
    pub fn validate_canonical_order(&self) -> Result<(), FastSwapCodecError> {
        if self.votes.iter().any(|v| {
            v.validator_id.len() > crate::validator_profile::MAX_VALIDATOR_ID_BYTES
                || v.signature.len() > postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
        }) || self.votes.is_empty()
            || self.votes.len() > FASTSWAP_MAX_VALIDATORS
            || !self
                .votes
                .windows(2)
                .all(|pair| pair[0].validator_id < pair[1].validator_id)
        {
            return Err(FastSwapCodecError::NonCanonical("exit vote order"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneRedeemReceiptV1 {
    pub exit_claim_id: FastSwapExitClaimIdV1,
    pub accepted: bool,
    pub code: String,
    pub destination_address: String,
    pub asset_id: FastAssetIdV1,
    pub amount_atoms: u64,
}

/// Account instruction accompanying an independently certified issuer action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastLaneIssuerInstruction {
    pub committee: FastSwapCommitteeDomainV1,
    pub action: FastLaneControlActionV1,
    pub issuer: String,
    pub public_key: Vec<u8>,
    pub authority: FastSwapOwnerAuthority,
    pub inclusion_height: u64,
}

pub const FASTLANE_ISSUER_INSTRUCTION_CONTEXT: &[u8] = b"postfiat.fastlane.issuer-instruction.v1";

impl FastLaneIssuerInstruction {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        if !cfg!(feature = "new-devnet-accounts")
            || self.authority.epoch() == 0
            || self.inclusion_height == 0
            || !crate::root_accounts::RootAddress::is_canonical(&self.issuer)
            || !matches!(
                self.action,
                FastLaneControlActionV1::RegisterAssetRule { .. }
                    | FastLaneControlActionV1::RegisterHolderPermit { .. }
                    | FastLaneControlActionV1::RevokeHolderPermit { .. }
            )
        {
            return Err(FastSwapCodecError::NonCanonical("issuer instruction"));
        }
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFISSUERCONTROL1")?;
        encode_domain(&mut encoder, &self.committee)?;
        encoder.bytes(&self.action.canonical_bytes()?)?;
        encoder.string(&self.issuer)?;
        encoder.bytes(&self.public_key)?;
        encoder.u8(match self.authority {
            FastSwapOwnerAuthority::Everyday { .. } => 0,
            FastSwapOwnerAuthority::Dual { .. } => 1,
            FastSwapOwnerAuthority::Recovery { .. } => 2,
        });
        encoder.u64(self.authority.epoch());
        encoder.u64(self.inclusion_height);
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedFastLaneIssuerInstruction {
    pub instruction: FastLaneIssuerInstruction,
    pub algorithm_id: String,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(with = "crate::root_accounts::deposit::wire_signature")
    )]
    pub signature: Vec<u8>,
}

impl SignedFastLaneIssuerInstruction {
    pub fn verification_work(&self) -> u64 {
        use crate::root_accounts::{everyday_work, ROOT_VERIFY_FEE};
        match self.instruction.authority {
            FastSwapOwnerAuthority::Everyday { .. } => everyday_work(&self.algorithm_id),
            FastSwapOwnerAuthority::Dual { .. } => ROOT_VERIFY_FEE * 2,
            FastSwapOwnerAuthority::Recovery { .. } => ROOT_VERIFY_FEE,
        }
    }
}

/// Optional on the wire to preserve historical primary bytes and ids.
/// The sponsor signs the entire primary with only signature_hex cleared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneSubmissionFeeV1 {
    pub fee_payer: String,
    pub sequence: u64,
    pub fee_pft: u64,
    pub public_key_hex: String,
    pub signature_hex: String,
}

pub const FASTLANE_SUBMISSION_FEE_CONTEXT_V1: &[u8] = b"postfiat.fastlane.submission_fee.v1";

/// Dedicated ML-DSA-65 fee accounts are fundable by ordinary transfers on
/// both profiles. A fee key never authorizes a root or appointed account.
pub fn fee_payer_address_v1(hash: Option<root_accounts::ChainHash>, key: &[u8]) -> String {
    match hash {
        None => postfiat_crypto_provider::address_from_public_key(key),
        Some(hash) => {
            let digest = hash.digest(&[b"postfiat.address.v2\0ML-DSA-65\0", key]);
            root_accounts::RootAddress(digest[..32].try_into().expect("fixed hash prefix"))
                .to_string()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FastLanePrimaryOperationV1 {
    Deposit {
        signed: SignedFastLaneDepositV1,
    },
    OwnedDeposit {
        signed: SignedOwnedDepositV1,
    },
    Redeem {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        submission_fee: Option<FastLaneSubmissionFeeV1>,
        signed: SignedFastLaneRedeemV1,
    },
    AnchorCheckpoint {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        submission_fee: Option<FastLaneSubmissionFeeV1>,
        certificate: FastLaneCheckpointCertificateV1,
    },
    Control {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        submission_fee: Option<FastLaneSubmissionFeeV1>,
        certificate: FastLaneControlCertificateV1,
    },
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    IssuerControl {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        submission_fee: Option<FastLaneSubmissionFeeV1>,
        certificate: FastLaneControlCertificateV1,
        approval: SignedFastLaneIssuerInstruction,
    },
    FastPayRecoveryReveal {
        certificate: FastPayCertificateV1,
    },
    FastPayRecoveryDecision {
        request: FastPayRecoveryDecisionRequestV1,
    },
    /// A reveal in the compact form of `fastpay_compact_filing` (tag 9). It
    /// expands to exactly the `FastPayRecoveryReveal` it stands for.
    FastPayCompactRecoveryReveal {
        #[serde(with = "crate::fastpay_compact_filing::base64_bytes")]
        compact: Vec<u8>,
    },
    /// A recovery decision in the compact form (tag 10). It expands to
    /// exactly the `FastPayRecoveryDecision` it stands for.
    FastPayCompactRecoveryDecision {
        #[serde(with = "crate::fastpay_compact_filing::base64_bytes")]
        compact: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FastLaneControlActionV1 {
    RegisterAssetRule {
        rule: FastAssetRuleV1,
    },
    RegisterHolderPermit {
        permit: FastHolderPermitV1,
    },
    RegisterPolicy {
        policy: FastSwapPolicySnapshotV1,
    },
    StopPrepare {
        fence: FastLanePrepareFenceV1,
    },
    ActivateCommittee {
        committee: FastSwapCommitteeV1,
        final_checkpoint: FastLaneCheckpointCertificateV1,
    },
    ActivateProtocol {
        activation_height: u64,
    },
    RevokeHolderPermit {
        permit_id: FastHolderPermitIdV1,
        revoked_at_height: u64,
        reason_code: String,
    },
}

impl FastLaneControlActionV1 {
    pub fn requires_governance_schedule(&self) -> bool {
        match self {
            Self::RegisterAssetRule { rule } => rule.asset_id == FastAssetIdV1::native_pft(),
            Self::RegisterHolderPermit { .. } | Self::RevokeHolderPermit { .. } => false,
            Self::RegisterPolicy { .. }
            | Self::StopPrepare { .. }
            | Self::ActivateCommittee { .. }
            | Self::ActivateProtocol { .. } => true,
        }
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANECONTROL")?;
        match self {
            Self::RegisterAssetRule { rule } => {
                encoder.u8(1);
                encoder.fixed(&rule.rule_hash()?.0)?;
            }
            Self::RegisterPolicy { policy } => {
                policy.validate()?;
                encoder.u8(2);
                encoder.fixed(&policy.policy_hash.0)?;
            }
            Self::StopPrepare { fence } => {
                encoder.u8(3);
                encoder.u64(fence.committee_epoch);
                encoder.u64(fence.policy_epoch);
                encoder.u64(fence.finalized_primary_height);
            }
            Self::ActivateCommittee {
                committee,
                final_checkpoint,
            } => {
                committee.validate()?;
                encoder.u8(4);
                encode_domain(&mut encoder, &committee.domain)?;
                encoder.fixed(&committee.domain.committee_root.0)?;
                let checkpoint = final_checkpoint
                    .votes
                    .first()
                    .ok_or(FastSwapCodecError::NonCanonical("empty final checkpoint"))?;
                encoder.fixed(&checkpoint.checkpoint.checkpoint_id()?.0)?;
            }
            Self::ActivateProtocol { activation_height } => {
                if *activation_height == 0 {
                    return Err(FastSwapCodecError::NonCanonical("activation height"));
                }
                encoder.u8(5);
                encoder.u64(*activation_height);
            }
            Self::RegisterHolderPermit { permit } => {
                if permit.computed_id()? != permit.permit_id {
                    return Err(FastSwapCodecError::NonCanonical("holder permit id"));
                }
                encoder.u8(6);
                encoder.fixed(&permit.permit_id.0)?;
            }
            Self::RevokeHolderPermit {
                permit_id,
                revoked_at_height,
                reason_code,
            } => {
                if reason_code.is_empty() || reason_code.len() > MAX_TEXT_FIELD_BYTES {
                    return Err(FastSwapCodecError::NonCanonical("revoke reason code"));
                }
                encoder.u8(7);
                encoder.fixed(&permit_id.0)?;
                encoder.u64(*revoked_at_height);
                encoder.string(reason_code)?;
            }
        }
        Ok(encoder.finish())
    }

    pub fn digest(&self) -> Result<FastSwapOpaqueHashV1, FastSwapCodecError> {
        Ok(FastSwapOpaqueHashV1(hash48(
            b"postfiat.fastlane.control_action.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneControlVoteV1 {
    pub committee: FastSwapCommitteeDomainV1,
    pub action_digest: FastSwapOpaqueHashV1,
    pub validator_id: String,
    pub signature: Vec<u8>,
}

impl FastLaneControlVoteV1 {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANECONTROLVOTE")?;
        encode_domain(&mut encoder, &self.committee)?;
        encoder.fixed(&self.action_digest.0)?;
        encoder.string(&self.validator_id)?;
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneControlCertificateV1 {
    pub action: FastLaneControlActionV1,
    pub votes: Vec<FastLaneControlVoteV1>,
}

impl FastLaneControlCertificateV1 {
    pub fn validate_canonical_order(&self) -> Result<(), FastSwapCodecError> {
        if self.votes.iter().any(|v| {
            v.validator_id.len() > crate::validator_profile::MAX_VALIDATOR_ID_BYTES
                || v.signature.len() > postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
        }) || self.votes.is_empty()
            || self.votes.len() > FASTSWAP_MAX_VALIDATORS
            || !self
                .votes
                .windows(2)
                .all(|pair| pair[0].validator_id < pair[1].validator_id)
        {
            return Err(FastSwapCodecError::NonCanonical("control vote order"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLanePrimaryTransactionV1 {
    pub operation: FastLanePrimaryOperationV1,
}

impl FastLanePrimaryOperationV1 {
    pub fn submission_fee(&self) -> Option<&FastLaneSubmissionFeeV1> {
        match self {
            Self::Redeem { submission_fee, .. }
            | Self::AnchorCheckpoint { submission_fee, .. }
            | Self::Control { submission_fee, .. }
            | Self::IssuerControl { submission_fee, .. } => submission_fee.as_ref(),
            _ => None,
        }
    }

    pub fn submission_fee_slot(&mut self) -> Option<&mut Option<FastLaneSubmissionFeeV1>> {
        match self {
            Self::Redeem { submission_fee, .. }
            | Self::AnchorCheckpoint { submission_fee, .. }
            | Self::Control { submission_fee, .. }
            | Self::IssuerControl { submission_fee, .. } => Some(submission_fee),
            _ => None,
        }
    }
}

impl FastLanePrimaryTransactionV1 {
    pub fn submission_fee_signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.encode_primary(false)
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.encode_primary(true)
    }

    fn encode_primary(&self, signed_fee: bool) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = match &self.operation {
            FastLanePrimaryOperationV1::AnchorCheckpoint { .. }
            | FastLanePrimaryOperationV1::Control { .. }
            | FastLanePrimaryOperationV1::IssuerControl { .. }
            | FastLanePrimaryOperationV1::Redeem { .. } => fastlane_encoder(),
            _ => Encoder::new(),
        };
        encoder.fixed(b"PFFASTLANEPRIMARY")?;
        match &self.operation {
            FastLanePrimaryOperationV1::Deposit { signed } => {
                encoder.u8(1);
                encoder.bytes(&signed.deposit.signing_bytes()?)?;
                encoder.string(&signed.algorithm_id)?;
                encoder.bytes(&signed.signature)?;
            }
            FastLanePrimaryOperationV1::Redeem { signed, .. } => {
                encoder.u8(2);
                encoder.bytes(&signed.claim.canonical_bytes()?)?;
                encode_exit_certificate(&mut encoder, &signed.exit_effects_qc)?;
            }
            FastLanePrimaryOperationV1::AnchorCheckpoint { certificate, .. } => {
                encoder.u8(3);
                encode_checkpoint_certificate(&mut encoder, certificate)?;
            }
            FastLanePrimaryOperationV1::Control { certificate, .. }
            | FastLanePrimaryOperationV1::IssuerControl { certificate, .. } => {
                if let FastLanePrimaryOperationV1::IssuerControl { approval, .. } = &self.operation
                {
                    if !cfg!(feature = "new-devnet-accounts")
                        || approval.instruction.action != certificate.action
                    {
                        return Err(FastSwapCodecError::NonCanonical("issuer control domain"));
                    }
                    encoder.u8(8);
                    encoder.bytes(&approval.instruction.signing_bytes()?)?;
                    encoder.string(&approval.algorithm_id)?;
                    encoder.bytes(&approval.signature)?;
                } else {
                    encoder.u8(4);
                }
                encoder.bytes(&certificate.action.canonical_bytes()?)?;
                certificate.validate_canonical_order()?;
                encoder.u16(len_u16(certificate.votes.len(), "control votes")?);
                for vote in &certificate.votes {
                    encoder.bytes(&vote.signing_bytes()?)?;
                    encoder.bytes(&vote.signature)?;
                }
            }
            FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
                encoder.u8(5);
                encoder.bytes(&signed.deposit.signing_bytes()?)?;
                encoder.string(&signed.algorithm_id)?;
                encoder.bytes(&signed.signature)?;
            }
            FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
                encoder.u8(6);
                // Tags 6 and 7 keep the bounds of the rules before the
                // compact recovery activation height, so their bytes and ids
                // are exactly main's.
                encoder.bytes(
                    &certificate
                        .canonical_bytes_for(crate::FastPayProfileRules::LEGACY)
                        .map_err(|_| {
                            FastSwapCodecError::NonCanonical("FastPay recovery certificate")
                        })?,
                )?;
            }
            FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
                encoder.u8(7);
                encoder.bytes(
                    &request
                        .canonical_bytes_for(crate::FastPayProfileRules::LEGACY)
                        .map_err(|_| {
                            FastSwapCodecError::NonCanonical("FastPay recovery decision")
                        })?,
                )?;
            }
            // The compact bytes are their own canonical form (tags 9 and 10):
            // valid only when they expand to a filing of the named kind.
            FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact }
            | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { compact } => {
                self.expanded()?;
                return Ok(compact.clone());
            }
        }
        if let Some(fee) = self.operation.submission_fee() {
            encoder.fixed(b"PFFASTLANEFEE1")?;
            encoder.string(&fee.fee_payer)?;
            encoder.u64(fee.sequence);
            encoder.u64(fee.fee_pft);
            encoder.bytes(fee.public_key_hex.as_bytes())?;
            encoder.bytes(if signed_fee {
                fee.signature_hex.as_bytes()
            } else {
                &[]
            })?;
        }
        Ok(encoder.finish())
    }

    /// Whether this filing's form is accepted at a height with `rules`:
    /// compact filings (tags 9 and 10) only on the root-key profile with
    /// [`crate::FastPayProfileRules::compact_filings`]; there tags 6 and 7 are
    /// refused, so one filing has one transaction id. Other operations pass.
    pub fn check_fastpay_filing_form(
        &self,
        root_profile: bool,
        rules: crate::FastPayProfileRules,
    ) -> Result<(), &'static str> {
        let compact_era = root_profile && rules.compact_filings();
        match &self.operation {
            FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
            | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. }
                if !compact_era =>
            {
                Err("compact FastPay recovery filings are not active on this chain at this height")
            }
            FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. }
            | FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. }
                if compact_era =>
            {
                Err("FastPay recovery filings must be compact from the activation height")
            }
            _ => Ok(()),
        }
    }

    /// The filing a compact FastPay operation stands for, decoded from its
    /// compact bytes; every other operation as it is. Refuses malformed
    /// compact bytes and a compact tag that does not match the variant.
    pub fn expanded(&self) -> Result<std::borrow::Cow<'_, Self>, FastSwapCodecError> {
        let (compact, tag) = match &self.operation {
            FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact } => (
                compact,
                crate::fastpay_compact_filing::FASTLANE_PRIMARY_COMPACT_REVEAL_TAG,
            ),
            FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { compact } => (
                compact,
                crate::fastpay_compact_filing::FASTLANE_PRIMARY_COMPACT_DECISION_TAG,
            ),
            _ => return Ok(std::borrow::Cow::Borrowed(self)),
        };
        if compact.get(b"PFFASTLANEPRIMARY".len()) != Some(&tag) {
            return Err(FastSwapCodecError::NonCanonical("compact primary tag"));
        }
        crate::fastpay_compact_filing::decode_compact_fastpay_filing(compact)
            .map(std::borrow::Cow::Owned)
    }

    /// The compact form of a tag 6 or tag 7 FastPay filing; a compact
    /// filing is returned unchanged.
    pub fn compacted(&self) -> Result<Self, FastSwapCodecError> {
        let encode = || crate::fastpay_compact_filing::encode_compact_fastpay_filing(self);
        let operation = match &self.operation {
            FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. } => {
                FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact: encode()? }
            }
            FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. } => {
                FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { compact: encode()? }
            }
            _ => {
                self.canonical_bytes()?;
                return Ok(self.clone());
            }
        };
        Ok(Self { operation })
    }

    pub fn tx_id(&self) -> Result<FastSwapOpaqueHashV1, FastSwapCodecError> {
        #[cfg(feature = "new-devnet-accounts")]
        {
            use crate::root_accounts::{deposit::DepositWitness, ROOT};
            let everyday = match &self.operation {
                FastLanePrimaryOperationV1::Deposit { signed } => {
                    signed.deposit.everyday_intent.unwrap_or_default().id(
                        &signed.deposit.source_address,
                        &signed.algorithm_id,
                        &signed.deposit.signing_bytes()?,
                    )
                }
                FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
                    signed.deposit.everyday_intent.unwrap_or_default().id(
                        &signed.deposit.source_address,
                        &signed.algorithm_id,
                        &signed.deposit.signing_bytes()?,
                    )
                }
                _ => None,
            };
            if let Some(id) = everyday {
                return Ok(FastSwapOpaqueHashV1(id));
            }
            if let FastLanePrimaryOperationV1::Deposit { signed } = &self.operation {
                if signed.algorithm_id == ROOT.algorithm_id() {
                    let body = signed.deposit.signing_bytes()?;
                    let intent = DepositWitness::decode(&signed.signature)
                        .ok()
                        .and_then(|w| w.intent_id(&signed.deposit.source_address, &body))
                        .ok_or(FastSwapCodecError::NonCanonical("deposit intent"))?;
                    return Ok(FastSwapOpaqueHashV1(intent));
                }
            }
        }
        Ok(FastSwapOpaqueHashV1(hash48(
            b"postfiat.fastlane.primary_transaction.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapPartyV1 {
    pub owner_address: String,
    pub owner_pubkey: Vec<u8>,
    pub offered_asset_id: FastAssetIdV1,
    pub offered_asset_rule_hash: FastAssetRuleHashV1,
    pub offered_amount: u64,
    pub receives_asset_id: FastAssetIdV1,
    pub receives_asset_rule_hash: FastAssetRuleHashV1,
    pub receives_holder_permit_id: Option<FastHolderPermitIdV1>,
    pub receives_amount: u64,
    pub asset_inputs: Vec<FastObjectKeyV1>,
    pub fee_inputs: Vec<FastObjectKeyV1>,
    pub asset_change: u64,
    pub fee_change: u64,
    pub fee_burn_pft: u64,
}

impl FastSwapPartyV1 {
    pub fn canonical_order_key(&self) -> (FastAssetIdV1, &str, &[u8]) {
        (
            self.offered_asset_id,
            self.owner_address.as_str(),
            self.owner_pubkey.as_slice(),
        )
    }

    fn validate_bounds(&self) -> Result<(), FastSwapCodecError> {
        if self.owner_address.is_empty()
            || self.owner_address.len() > FASTSWAP_MAX_STRING_BYTES
            || self.owner_pubkey.is_empty()
            || self.owner_pubkey.len() > FASTSWAP_MAX_INTENT_BYTES
        {
            return Err(FastSwapCodecError::LengthExceeded("party identity"));
        }
        if self.asset_inputs.len() > FASTSWAP_MAX_ASSET_INPUTS_PER_PARTY {
            return Err(FastSwapCodecError::LengthExceeded("asset_inputs"));
        }
        if self.fee_inputs.len() > FASTSWAP_MAX_FEE_INPUTS_PER_PARTY {
            return Err(FastSwapCodecError::LengthExceeded("fee_inputs"));
        }
        if !strictly_sorted_unique(&self.asset_inputs) || !strictly_sorted_unique(&self.fee_inputs)
        {
            return Err(FastSwapCodecError::NonCanonical("input order"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode", deny_unknown_fields)]
pub enum FastSwapOwnerAuthority {
    Everyday { epoch: u64 },
    Dual { epoch: u64 },
    Recovery { epoch: u64 },
}

impl FastSwapOwnerAuthority {
    pub fn epoch(self) -> u64 {
        match self {
            Self::Everyday { epoch } | Self::Dual { epoch } | Self::Recovery { epoch } => epoch,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapIntentV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub owner_authorities: Option<[FastSwapOwnerAuthority; 2]>,
    pub domain: FastSwapCommitteeDomainV1,
    pub policy_hash: FastSwapPolicyHashV1,
    pub rfq_hash: FastSwapRfqHashV1,
    pub market_envelope_hash: FastSwapMarketEnvelopeHashV1,
    pub nav_epoch: u64,
    pub expires_at_height: u64,
    pub nonce: [u8; 32],
    pub party_0: FastSwapPartyV1,
    pub party_1: FastSwapPartyV1,
}

impl FastSwapIntentV1 {
    pub fn validate_canonical_shape(&self) -> Result<(), FastSwapCodecError> {
        if self.owner_authorities.is_some_and(|roles| {
            !cfg!(feature = "new-devnet-accounts") || roles.iter().any(|role| role.epoch() == 0)
        }) {
            return Err(FastSwapCodecError::NonCanonical("owner authorities"));
        }
        self.domain.validate()?;
        self.party_0.validate_bounds()?;
        self.party_1.validate_bounds()?;
        if self.party_0.canonical_order_key() >= self.party_1.canonical_order_key() {
            return Err(FastSwapCodecError::NonCanonical("party order"));
        }
        if self.party_0.offered_asset_id == self.party_1.offered_asset_id
            || self.party_0.owner_pubkey == self.party_1.owner_pubkey
        {
            return Err(FastSwapCodecError::NonCanonical("party distinction"));
        }
        Ok(())
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.validate_canonical_shape()?;
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPINTENT")?;
        encode_domain(&mut encoder, &self.domain)?;
        encoder.fixed(&self.policy_hash.0)?;
        encoder.fixed(&self.rfq_hash.0)?;
        encoder.fixed(&self.market_envelope_hash.0)?;
        encoder.u64(self.nav_epoch);
        encoder.u64(self.expires_at_height);
        encoder.fixed(&self.nonce)?;
        encode_party(&mut encoder, &self.party_0)?;
        encode_party(&mut encoder, &self.party_1)?;
        if let Some(roles) = self.owner_authorities {
            encoder.fixed(b"PFA1")?;
            for role in roles {
                encoder.u8(match role {
                    FastSwapOwnerAuthority::Everyday { .. } => 0,
                    FastSwapOwnerAuthority::Dual { .. } => 1,
                    FastSwapOwnerAuthority::Recovery { .. } => 2,
                });
                encoder.u64(role.epoch());
            }
        }
        let bytes = encoder.finish();
        if bytes.len() > FASTSWAP_MAX_INTENT_BYTES {
            return Err(FastSwapCodecError::LengthExceeded("intent"));
        }
        Ok(bytes)
    }

    pub fn decode_canonical(bytes: &[u8]) -> Result<Self, FastSwapCodecError> {
        if bytes.len() > FASTSWAP_MAX_INTENT_BYTES {
            return Err(FastSwapCodecError::LengthExceeded("intent"));
        }
        let mut decoder = Decoder::new(bytes);
        decoder.expect_fixed(b"PFFASTSWAPINTENT")?;
        let domain = decode_domain(&mut decoder)?;
        let policy_hash = FastSwapPolicyHashV1(decoder.array()?);
        let rfq_hash = FastSwapRfqHashV1(decoder.array()?);
        let market_envelope_hash = FastSwapMarketEnvelopeHashV1(decoder.array()?);
        let nav_epoch = decoder.u64()?;
        let expires_at_height = decoder.u64()?;
        let nonce = decoder.array()?;
        let party_0 = decode_party(&mut decoder)?;
        let party_1 = decode_party(&mut decoder)?;
        let owner_authorities =
            if cfg!(feature = "new-devnet-accounts") && decoder.offset < bytes.len() {
                decoder.expect_fixed(b"PFA1")?;
                let mut role = || {
                    let tag = decoder.u8()?;
                    let epoch = decoder.u64()?;
                    match tag {
                        0 => Ok(FastSwapOwnerAuthority::Everyday { epoch }),
                        1 => Ok(FastSwapOwnerAuthority::Dual { epoch }),
                        2 => Ok(FastSwapOwnerAuthority::Recovery { epoch }),
                        _ => Err(FastSwapCodecError::NonCanonical("owner authority")),
                    }
                };
                Some([role()?, role()?])
            } else {
                None
            };
        decoder.finish()?;
        let value = Self {
            owner_authorities,
            domain,
            policy_hash,
            rfq_hash,
            market_envelope_hash,
            nav_epoch,
            expires_at_height,
            nonce,
            party_0,
            party_1,
        };
        value.validate_canonical_shape()?;
        if value.canonical_bytes()?.as_slice() != bytes {
            return Err(FastSwapCodecError::NonCanonical("intent re-encode"));
        }
        Ok(value)
    }

    pub fn owner_signing_bytes(&self, role: u8) -> Result<Vec<u8>, FastSwapCodecError> {
        if role > 1 {
            return Err(FastSwapCodecError::NonCanonical("owner role"));
        }
        let mut bytes = self.canonical_bytes()?;
        if self.owner_authorities.is_some() {
            bytes.push(role);
        }
        Ok(bytes)
    }

    pub fn intent_id(&self) -> Result<FastSwapIntentIdV1, FastSwapCodecError> {
        Ok(FastSwapIntentIdV1(hash48(
            b"postfiat.fastswap.intent_id.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapAuthorizationV1 {
    pub role: u8,
    pub algorithm_id: String,
    pub public_key: Vec<u8>,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(with = "crate::root_accounts::deposit::wire_signature")
    )]
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedFastSwapIntentV1 {
    pub intent: FastSwapIntentV1,
    pub authorization_0: FastSwapAuthorizationV1,
    pub authorization_1: FastSwapAuthorizationV1,
}

impl SignedFastSwapIntentV1 {
    pub fn swap_id(&self) -> Result<FastSwapIdV1, FastSwapCodecError> {
        let mut bytes = Vec::with_capacity(
            48 + self.authorization_0.public_key.len() + self.authorization_1.public_key.len(),
        );
        bytes.extend_from_slice(&self.intent.intent_id()?.0);
        append_len_bytes(&mut bytes, &self.authorization_0.public_key)?;
        append_len_bytes(&mut bytes, &self.authorization_1.public_key)?;
        Ok(FastSwapIdV1(hash48(
            b"postfiat.fastswap.swap_id.v1",
            &bytes,
        )))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastSwapDecisionV1 {
    Confirm,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastSwapPhaseV1 {
    Precommit,
    Commit,
    Effects,
    NewRound,
    CancelApply,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastAssetAmountV1 {
    pub asset_id: FastAssetIdV1,
    pub amount_atoms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapReceiptV1 {
    pub swap_id: FastSwapIdV1,
    pub accepted: bool,
    pub code: String,
    pub consumed_count: u16,
    pub created_count: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapEffectsV1 {
    pub domain: FastSwapCommitteeDomainV1,
    pub swap_id: FastSwapIdV1,
    pub policy_hash: FastSwapPolicyHashV1,
    pub decision: FastSwapDecisionV1,
    pub consumed: Vec<FastObjectKeyV1>,
    pub created: Vec<FastAssetObjectV1>,
    pub fee_burns: Vec<FastAssetAmountV1>,
    pub receipt: FastSwapReceiptV1,
}

impl FastSwapEffectsV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        if self.decision != FastSwapDecisionV1::Confirm
            || !strictly_sorted_unique(&self.consumed)
            || self.created.len() > FASTSWAP_MAX_OUTPUTS
        {
            return Err(FastSwapCodecError::NonCanonical("effects shape"));
        }
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPEFFECT")?;
        encode_domain(&mut encoder, &self.domain)?;
        encoder.fixed(&self.swap_id.0)?;
        encoder.fixed(&self.policy_hash.0)?;
        encoder.u8(1);
        encoder.keys(&self.consumed)?;
        encoder.u16(len_u16(self.created.len(), "created")?);
        for object in &self.created {
            encode_object(&mut encoder, object)?;
        }
        encoder.u16(len_u16(self.fee_burns.len(), "fee_burns")?);
        for burn in &self.fee_burns {
            encoder.fixed(&burn.asset_id.0)?;
            encoder.u64(burn.amount_atoms);
        }
        encoder.fixed(&self.receipt.swap_id.0)?;
        encoder.boolean(self.receipt.accepted);
        encoder.string(&self.receipt.code)?;
        encoder.u16(self.receipt.consumed_count);
        encoder.u16(self.receipt.created_count);
        Ok(encoder.finish())
    }

    pub fn digest(&self) -> Result<FastSwapEffectsDigestV1, FastSwapCodecError> {
        Ok(FastSwapEffectsDigestV1(hash48(
            b"postfiat.fastswap.effects.v1",
            &self.canonical_bytes()?,
        )))
    }
}

impl FastSwapReceiptV1 {
    pub fn digest(&self) -> Result<FastSwapReceiptDigestV1, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPRECEIPT")?;
        encoder.fixed(&self.swap_id.0)?;
        encoder.boolean(self.accepted);
        encoder.string(&self.code)?;
        encoder.u16(self.consumed_count);
        encoder.u16(self.created_count);
        Ok(FastSwapReceiptDigestV1(hash48(
            b"postfiat.fastswap.receipt.v1",
            &encoder.finish(),
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapVoteV1 {
    pub domain: FastSwapCommitteeDomainV1,
    pub swap_id: FastSwapIdV1,
    pub phase: FastSwapPhaseV1,
    pub round: u64,
    pub decision: Option<FastSwapDecisionV1>,
    pub justification_digest: Option<FastSwapCertificateDigestV1>,
    pub effects_digest: FastSwapEffectsDigestV1,
    pub receipt_digest: Option<FastSwapReceiptDigestV1>,
    pub validator_id: String,
    pub signature: Vec<u8>,
}

impl FastSwapVoteV1 {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.domain.validate()?;
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPVOTE")?;
        encode_domain(&mut encoder, &self.domain)?;
        encoder.fixed(&self.swap_id.0)?;
        encoder.u8(phase_code(self.phase));
        encoder.u64(self.round);
        encoder.option_u8(self.decision.map(decision_code));
        encoder.option_hash(self.justification_digest.map(|value| value.0))?;
        encoder.fixed(&self.effects_digest.0)?;
        encoder.option_hash(self.receipt_digest.map(|value| value.0))?;
        encoder.string(&self.validator_id)?;
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapCertificateV1 {
    pub votes: Vec<FastSwapVoteV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapEquivocationEvidenceV1 {
    pub first: FastSwapVoteV1,
    pub second: FastSwapVoteV1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapNewRoundVoteV1 {
    pub domain: FastSwapCommitteeDomainV1,
    pub swap_id: FastSwapIdV1,
    pub target_round: u64,
    pub highest_voted_round: u64,
    pub locked_round: Option<u64>,
    pub locked_value: Option<FastSwapDecisionV1>,
    pub locked_certificate_digest: Option<FastSwapCertificateDigestV1>,
    pub terminal_decision: Option<FastSwapDecisionV1>,
    pub terminal_certificate_digest: Option<FastSwapCertificateDigestV1>,
    pub effects_digest: FastSwapEffectsDigestV1,
    pub validator_id: String,
    pub signature: Vec<u8>,
}

impl FastSwapNewRoundVoteV1 {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.domain.validate()?;
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPNEWROUND")?;
        encode_domain(&mut encoder, &self.domain)?;
        encoder.fixed(&self.swap_id.0)?;
        encoder.u64(self.target_round);
        encoder.u64(self.highest_voted_round);
        encoder.option_u64(self.locked_round);
        encoder.option_u8(self.locked_value.map(decision_code));
        encoder.option_hash(self.locked_certificate_digest.map(|value| value.0))?;
        encoder.option_u8(self.terminal_decision.map(decision_code));
        encoder.option_hash(self.terminal_certificate_digest.map(|value| value.0))?;
        encoder.fixed(&self.effects_digest.0)?;
        encoder.string(&self.validator_id)?;
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapNewRoundCertificateV1 {
    pub votes: Vec<FastSwapNewRoundVoteV1>,
}

impl FastSwapNewRoundCertificateV1 {
    pub fn validate_canonical_order(&self) -> Result<(), FastSwapCodecError> {
        if self.votes.iter().any(|v| {
            v.validator_id.len() > crate::validator_profile::MAX_VALIDATOR_ID_BYTES
                || v.signature.len() > postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
        }) || self.votes.is_empty()
            || self.votes.len() > FASTSWAP_MAX_VALIDATORS
            || !self
                .votes
                .windows(2)
                .all(|pair| pair[0].validator_id < pair[1].validator_id)
        {
            return Err(FastSwapCodecError::NonCanonical(
                "new-round certificate vote order",
            ));
        }
        Ok(())
    }

    pub fn digest(&self) -> Result<FastSwapCertificateDigestV1, FastSwapCodecError> {
        self.validate_canonical_order()?;
        let mut bytes = Vec::new();
        for vote in &self.votes {
            append_len_bytes(&mut bytes, &vote.signing_bytes()?)?;
            append_len_bytes(&mut bytes, &vote.signature)?;
        }
        Ok(FastSwapCertificateDigestV1(hash48(
            b"postfiat.fastswap.new_round_certificate.v1",
            &bytes,
        )))
    }
}

impl FastSwapCertificateV1 {
    pub fn validate_canonical_order(&self) -> Result<(), FastSwapCodecError> {
        if self.votes.iter().any(|v| {
            v.validator_id.len() > crate::validator_profile::MAX_VALIDATOR_ID_BYTES
                || v.signature.len() > postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
        }) || self.votes.is_empty()
            || self.votes.len() > FASTSWAP_MAX_VALIDATORS
        {
            return Err(FastSwapCodecError::LengthExceeded("certificate votes"));
        }
        if !self
            .votes
            .windows(2)
            .all(|pair| pair[0].validator_id < pair[1].validator_id)
        {
            return Err(FastSwapCodecError::NonCanonical("certificate vote order"));
        }
        Ok(())
    }

    pub fn digest(&self) -> Result<FastSwapCertificateDigestV1, FastSwapCodecError> {
        self.validate_canonical_order()?;
        let mut bytes = Vec::new();
        for vote in &self.votes {
            append_len_bytes(&mut bytes, &vote.signing_bytes()?)?;
            append_len_bytes(&mut bytes, &vote.signature)?;
        }
        Ok(FastSwapCertificateDigestV1(hash48(
            b"postfiat.fastswap.certificate.v1",
            &bytes,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapProposalV1 {
    pub domain: FastSwapCommitteeDomainV1,
    pub swap_id: FastSwapIdV1,
    pub round: u64,
    pub decision: FastSwapDecisionV1,
    pub effects_digest: FastSwapEffectsDigestV1,
    pub leader_id: String,
    pub new_round_qc: Option<FastSwapNewRoundCertificateV1>,
    pub justification: Option<FastSwapCertificateV1>,
}

// Internally tagged controls buffer their JSON fields before selecting the action.
#[cfg(feature = "new-devnet-accounts")]
fn read_fastswap_price<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u128, D::Error> {
    serde_json::Number::deserialize(input)?
        .as_u128()
        .ok_or_else(|| {
            serde::de::Error::custom("FastSwap price must be an unsigned 128-bit integer")
        })
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
#[test]
fn tagged_policy_prices_retain_the_complete_unsigned_range() {
    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    #[serde(tag = "kind")]
    enum Control {
        Register {
            #[serde(deserialize_with = "read_fastswap_price")]
            price: u128,
        },
    }
    for price in [0, u64::MAX.into(), u128::from(u64::MAX) + 1, u128::MAX] {
        let control = Control::Register { price };
        let encoded = serde_json::to_string(&control).unwrap();
        assert_eq!(serde_json::from_str::<Control>(&encoded).unwrap(), control);
        assert_eq!(encoded, format!(r#"{{"kind":"Register","price":{price}}}"#));
    }
    for price in [
        "-1",
        "1.5",
        "1e2",
        "340282366920938463463374607431768211456",
    ] {
        let encoded = format!(r#"{{"kind":"Register","price":{price}}}"#);
        assert!(serde_json::from_str::<Control>(&encoded).is_err());
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapPolicySnapshotV1 {
    pub domain: FastSwapChainDomainV1,
    pub policy_epoch: u64,
    pub policy_hash: FastSwapPolicyHashV1,
    pub pair_asset_0: FastAssetIdV1,
    pub pair_asset_1: FastAssetIdV1,
    pub asset_rule_hash_0: FastAssetRuleHashV1,
    pub asset_rule_hash_1: FastAssetRuleHashV1,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(deserialize_with = "read_fastswap_price")
    )]
    pub price_numerator: u128,
    #[cfg_attr(
        feature = "new-devnet-accounts",
        serde(deserialize_with = "read_fastswap_price")
    )]
    pub price_denominator: u128,
    pub rounding: FastSwapQuoteRoundingV1,
    pub nav_epoch: u64,
    pub market_envelope_hash: FastSwapMarketEnvelopeHashV1,
    pub valid_from_height: u64,
    pub valid_through_height: u64,
    pub fee_schedule_hash: FastSwapOpaqueHashV1,
    pub max_inputs_per_party: u16,
    pub max_outputs: u16,
    pub paused: bool,
}

impl FastSwapPolicySnapshotV1 {
    pub fn computed_hash(&self) -> Result<FastSwapPolicyHashV1, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPPOLICY")?;
        encoder.string(&self.domain.chain_id)?;
        encoder.fixed(&self.domain.genesis_hash.0)?;
        encoder.u32(self.domain.protocol_version);
        encoder.u64(self.policy_epoch);
        encoder.fixed(&self.pair_asset_0.0)?;
        encoder.fixed(&self.pair_asset_1.0)?;
        encoder.fixed(&self.asset_rule_hash_0.0)?;
        encoder.fixed(&self.asset_rule_hash_1.0)?;
        encoder.u128(self.price_numerator);
        encoder.u128(self.price_denominator);
        encoder.u8(match self.rounding {
            FastSwapQuoteRoundingV1::Exact => 1,
            FastSwapQuoteRoundingV1::Down => 2,
        });
        encoder.u64(self.nav_epoch);
        encoder.fixed(&self.market_envelope_hash.0)?;
        encoder.u64(self.valid_from_height);
        encoder.u64(self.valid_through_height);
        encoder.fixed(&self.fee_schedule_hash.0)?;
        encoder.u16(self.max_inputs_per_party);
        encoder.u16(self.max_outputs);
        encoder.boolean(self.paused);
        Ok(FastSwapPolicyHashV1(hash48(
            b"postfiat.fastswap.policy.v1",
            &encoder.finish(),
        )))
    }

    pub fn validate(&self) -> Result<(), FastSwapCodecError> {
        if self.domain.chain_id.is_empty()
            || self.domain.chain_id.len() > FASTSWAP_MAX_STRING_BYTES
            || self.pair_asset_0 >= self.pair_asset_1
            || self.price_denominator == 0
            || self.valid_from_height > self.valid_through_height
            || self.max_inputs_per_party == 0
            || usize::from(self.max_inputs_per_party) > FASTSWAP_MAX_ASSET_INPUTS_PER_PARTY
            || self.max_outputs == 0
            || usize::from(self.max_outputs) > FASTSWAP_MAX_OUTPUTS
            || self.computed_hash()? != self.policy_hash
        {
            return Err(FastSwapCodecError::NonCanonical("policy snapshot"));
        }
        Ok(())
    }

    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.validate()?;
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPPOLICYSTATE")?;
        encoder.fixed(&self.policy_hash.0)?;
        encoder.string(&self.domain.chain_id)?;
        encoder.fixed(&self.domain.genesis_hash.0)?;
        encoder.u32(self.domain.protocol_version);
        encoder.u64(self.policy_epoch);
        encoder.fixed(&self.pair_asset_0.0)?;
        encoder.fixed(&self.pair_asset_1.0)?;
        encoder.fixed(&self.asset_rule_hash_0.0)?;
        encoder.fixed(&self.asset_rule_hash_1.0)?;
        encoder.u128(self.price_numerator);
        encoder.u128(self.price_denominator);
        encoder.u8(match self.rounding {
            FastSwapQuoteRoundingV1::Exact => 1,
            FastSwapQuoteRoundingV1::Down => 2,
        });
        encoder.u64(self.nav_epoch);
        encoder.fixed(&self.market_envelope_hash.0)?;
        encoder.u64(self.valid_from_height);
        encoder.u64(self.valid_through_height);
        encoder.fixed(&self.fee_schedule_hash.0)?;
        encoder.u16(self.max_inputs_per_party);
        encoder.u16(self.max_outputs);
        encoder.boolean(self.paused);
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapGovernanceBootstrapPayloadV1 {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip_deserializing))]
    pub issuer_approvals: Vec<SignedFastLaneIssuerInstruction>,
    pub committee: FastSwapCommitteeV1,
    pub asset_rules: Vec<FastAssetRuleV1>,
    pub policies: Vec<FastSwapPolicySnapshotV1>,
    pub activation_height: u64,
}

impl FastSwapGovernanceBootstrapPayloadV1 {
    pub fn validate_payload(&self) -> Result<(), FastSwapCodecError> {
        self.committee.validate()?;
        if self.committee.domain.committee_epoch != 1
            || self.activation_height == 0
            || self.issuer_approvals.len() > self.asset_rules.len()
            || self.asset_rules.len() > FASTSWAP_MAX_OUTPUTS * 8
            || self.policies.len() > FASTSWAP_MAX_OUTPUTS * 8
        {
            return Err(FastSwapCodecError::NonCanonical(
                "FastSwap governance bootstrap bounds",
            ));
        }
        let rule_hashes = self
            .asset_rules
            .iter()
            .map(|rule| {
                if !rule.fast_lane_enabled || rule.valid_from_height > rule.valid_through_height {
                    return Err(FastSwapCodecError::NonCanonical("bootstrap asset rule"));
                }
                rule.rule_hash()
            })
            .collect::<Result<Vec<_>, _>>()?;
        if !strictly_sorted_unique(&rule_hashes) {
            return Err(FastSwapCodecError::NonCanonical(
                "bootstrap asset rule order",
            ));
        }
        for policy in &self.policies {
            policy.validate()?;
            if policy.domain != self.committee.domain.chain {
                return Err(FastSwapCodecError::NonCanonical(
                    "bootstrap policy chain domain",
                ));
            }
        }
        if !self.policies.windows(2).all(|pair| {
            (pair[0].policy_epoch, pair[0].policy_hash)
                < (pair[1].policy_epoch, pair[1].policy_hash)
        }) {
            return Err(FastSwapCodecError::NonCanonical("bootstrap policy order"));
        }
        Ok(())
    }

    pub fn payload_canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.validate_payload()?;
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTSWAPBOOTSTRAP")?;
        encode_domain(&mut encoder, &self.committee.domain)?;
        encoder.u16(len_u16(self.asset_rules.len(), "bootstrap asset rules")?);
        for rule in &self.asset_rules {
            encoder.fixed(&rule.rule_hash()?.0)?;
        }
        encoder.u16(len_u16(self.policies.len(), "bootstrap policies")?);
        for policy in &self.policies {
            encoder.fixed(&policy.policy_hash.0)?;
        }
        if !self.issuer_approvals.is_empty() {
            encoder.fixed(b"PFISSUERAPPROVALS1")?;
            encoder.u16(len_u16(self.issuer_approvals.len(), "issuer approvals")?);
            for signed in &self.issuer_approvals {
                let intent = signed.instruction.signing_bytes()?;
                encoder.fixed(&hash48(b"postfiat.fastlane.bootstrap.issuer.v1", &intent))?;
            }
        }
        encoder.u64(self.activation_height);
        Ok(encoder.finish())
    }

    pub fn bootstrap_id(&self) -> Result<FastSwapBootstrapIdV1, FastSwapCodecError> {
        Ok(FastSwapBootstrapIdV1(hash48(
            b"postfiat.fastswap.governance_bootstrap.v1",
            &self.payload_canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapGovernanceBootstrapV1 {
    pub amendment: GovernanceAmendment,
    pub payload: FastSwapGovernanceBootstrapPayloadV1,
}

impl FastSwapGovernanceBootstrapV1 {
    pub fn validate_payload(&self) -> Result<(), FastSwapCodecError> {
        self.payload.validate_payload()
    }

    pub fn payload_canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.payload.payload_canonical_bytes()
    }

    pub fn bootstrap_id(&self) -> Result<FastSwapBootstrapIdV1, FastSwapCodecError> {
        self.payload.bootstrap_id()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastSwapQuoteRoundingV1 {
    Exact,
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapReservationV1 {
    pub swap_id: FastSwapIdV1,
    pub intent_id: FastSwapIntentIdV1,
    pub effects_digest: FastSwapEffectsDigestV1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapTerminalTombstoneV1 {
    pub swap_id: FastSwapIdV1,
    pub decision: FastSwapDecisionV1,
    pub decision_certificate_digest: FastSwapCertificateDigestV1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastSwapLocalStatusV1 {
    Prepared,
    DecisionLocked,
    DecidedConfirm,
    Applied,
    DecidedCancel,
    Cancelled,
    Superseded,
    Checkpointed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapRecordV1 {
    pub swap_id: FastSwapIdV1,
    pub intent_id: FastSwapIntentIdV1,
    pub effects_digest: FastSwapEffectsDigestV1,
    pub expires_at_height: u64,
    pub status: FastSwapLocalStatusV1,
    pub highest_precommit_round: u64,
    pub highest_new_round_vote: u64,
    pub decision_lock_round: Option<u64>,
    pub decision_lock_value: Option<FastSwapDecisionV1>,
    pub lock_certificate_digest: Option<FastSwapCertificateDigestV1>,
    pub decision_certificate_digest: Option<FastSwapCertificateDigestV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneStateV1 {
    pub schema_version: u32,
    pub committee: FastSwapCommitteeDomainV1,
    pub objects: BTreeMap<FastObjectKeyV1, FastAssetObjectV1>,
    pub reservations: BTreeMap<FastObjectKeyV1, FastSwapReservationV1>,
    pub swaps: BTreeMap<FastSwapIdV1, FastSwapRecordV1>,
    pub imported_deposits: BTreeSet<FastSwapDepositIdV1>,
    pub exit_claims: BTreeMap<FastSwapExitClaimIdV1, FastLaneExitClaimV1>,
    pub terminal_tombstones: BTreeMap<FastSwapIdV1, FastSwapTerminalTombstoneV1>,
    pub asset_rules: BTreeMap<FastAssetRuleHashV1, FastAssetRuleV1>,
    pub holder_permits: BTreeMap<FastHolderPermitIdV1, FastHolderPermitV1>,
    pub policy_snapshots: BTreeMap<FastSwapPolicyHashV1, FastSwapPolicySnapshotV1>,
    pub prepare_fences: BTreeMap<u64, FastLanePrepareFenceV1>,
    pub pending_fee_burns: BTreeMap<FastAssetIdV1, u128>,
    #[serde(default)]
    pub anchored_checkpoints: BTreeSet<FastLaneCheckpointIdV1>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub revoked_holder_permits: BTreeMap<FastHolderPermitIdV1, u64>,
}

impl FastLaneStateV1 {
    pub fn empty(committee: FastSwapCommitteeDomainV1) -> Self {
        Self {
            schema_version: FASTSWAP_SCHEMA_VERSION_V1,
            committee,
            objects: BTreeMap::new(),
            reservations: BTreeMap::new(),
            swaps: BTreeMap::new(),
            imported_deposits: BTreeSet::new(),
            exit_claims: BTreeMap::new(),
            terminal_tombstones: BTreeMap::new(),
            asset_rules: BTreeMap::new(),
            holder_permits: BTreeMap::new(),
            policy_snapshots: BTreeMap::new(),
            prepare_fences: BTreeMap::new(),
            pending_fee_burns: BTreeMap::new(),
            anchored_checkpoints: BTreeSet::new(),
            revoked_holder_permits: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLanePrepareFenceV1 {
    pub committee_epoch: u64,
    pub policy_epoch: u64,
    pub finalized_primary_height: u64,
}

impl FastLanePrepareFenceV1 {
    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut encoder = Encoder::new();
        encoder.fixed(b"PFFASTLANEPREPAREFENCE")?;
        encoder.u64(self.committee_epoch);
        encoder.u64(self.policy_epoch);
        encoder.u64(self.finalized_primary_height);
        Ok(encoder.finish())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapCapabilitiesV1 {
    pub schema: String,
    pub enabled: bool,
    pub committee: FastSwapCommitteeDomainV1,
    pub phases: Vec<FastSwapPhaseV1>,
    pub terminal_receipt_code: String,
    #[serde(default)]
    pub wire_codecs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapStatusResponseV1 {
    pub schema: String,
    pub swap_id: FastSwapIdV1,
    pub record: Option<FastSwapRecordV1>,
    pub terminal_tombstone: Option<FastSwapTerminalTombstoneV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapEffectsResponseV1 {
    pub schema: String,
    pub swap_id: FastSwapIdV1,
    pub effects: Option<FastSwapEffectsV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapVoteEvidenceResponseV1 {
    pub schema: String,
    pub validator_id: String,
    pub swap_id: FastSwapIdV1,
    pub phase: FastSwapPhaseV1,
    pub round: u64,
    pub vote: Option<FastSwapVoteV1>,
    pub new_round_vote: Option<FastSwapNewRoundVoteV1>,
    #[serde(default)]
    pub certificate: Option<FastSwapCertificateV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapPreviewResponseV1 {
    pub schema: String,
    pub validator_id: String,
    pub committee: FastSwapCommitteeDomainV1,
    pub effects: FastSwapEffectsV1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapObjectsResponseV1 {
    pub schema: String,
    pub validator_id: String,
    pub committee: FastSwapCommitteeDomainV1,
    pub objects: Vec<FastAssetObjectV1>,
    pub next_cursor: Option<FastObjectKeyV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastSwapPolicyResponseV1 {
    pub schema: String,
    pub validator_id: String,
    pub policy: Option<FastSwapPolicySnapshotV1>,
}

pub mod fastlane_pages;

/// Canonical preimages of the four lane roots at a fenced epoch boundary.
/// Primary controls and spent claim IDs remain authoritative on the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneHandoffV1 {
    #[serde(with = "fastlane_pages")]
    pub objects: Vec<FastAssetObjectV1>,
    #[serde(with = "fastlane_pages")]
    pub exit_claims: Vec<FastLaneExitClaimV1>,
    #[serde(with = "fastlane_pages")]
    pub terminals: Vec<FastSwapTerminalTombstoneV1>,
    #[serde(with = "fastlane_pages")]
    pub imported_deposits: Vec<FastSwapDepositIdV1>,
    #[serde(with = "fastlane_pages")]
    pub reservations: Vec<(FastObjectKeyV1, FastSwapReservationV1)>,
    #[serde(with = "fastlane_pages")]
    pub pending: Vec<FastSwapRecordV1>,
}

impl FastLaneHandoffV1 {
    /// Same framing and domains as the historical root-only checkpoint.
    pub fn roots(&self) -> Result<[FastSwapOpaqueHashV1; 4], FastSwapCodecError> {
        if !self.objects.windows(2).all(|p| p[0].key < p[1].key)
            || !self
                .exit_claims
                .windows(2)
                .all(|p| p[0].exit_claim_id < p[1].exit_claim_id)
            || !self
                .terminals
                .windows(2)
                .all(|p| p[0].swap_id < p[1].swap_id)
            || !strictly_sorted_unique(&self.imported_deposits)
        {
            return Err(FastSwapCodecError::NonCanonical("handoff ordering"));
        }
        let mut bytes = Vec::new();
        for object in &self.objects {
            append_len_bytes(&mut bytes, &object.canonical_bytes()?)?;
        }
        let objects = hash48(b"postfiat.fastlane.live_objects.v1", &bytes);
        bytes.clear();
        for claim in &self.exit_claims {
            append_len_bytes(&mut bytes, &claim.canonical_bytes()?)?;
        }
        let claims = hash48(b"postfiat.fastlane.exit_claims.v1", &bytes);
        bytes.clear();
        for row in &self.terminals {
            bytes.extend_from_slice(&row.swap_id.0);
            bytes.push(decision_code(row.decision));
            bytes.extend_from_slice(&row.decision_certificate_digest.0);
        }
        let terminals = hash48(b"postfiat.fastlane.terminals.v1", &bytes);
        bytes.clear();
        for id in &self.imported_deposits {
            bytes.extend_from_slice(&id.0);
        }
        let deposits = hash48(b"postfiat.fastlane.deposits.v1", &bytes);
        Ok([objects, claims, terminals, deposits].map(FastSwapOpaqueHashV1))
    }

    pub fn contains_claim(&self, claim: &FastLaneExitClaimV1) -> bool {
        self.exit_claims
            .binary_search_by_key(&claim.exit_claim_id, |row| row.exit_claim_id)
            .is_ok_and(|index| self.exit_claims[index] == *claim)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneCheckpointV1 {
    pub previous_checkpoint_id: Option<FastLaneCheckpointIdV1>,
    pub committee: FastSwapCommitteeDomainV1,
    pub live_object_root: FastSwapOpaqueHashV1,
    pub live_object_totals: Vec<FastLaneReserveBalanceV1>,
    pub exit_claim_root: FastSwapOpaqueHashV1,
    pub exit_claim_totals: Vec<FastLaneReserveBalanceV1>,
    pub pending_fee_burn_totals: Vec<FastLaneReserveBalanceV1>,
    pub terminal_root: FastSwapOpaqueHashV1,
    pub highest_wal_sequence: u64,
    pub active_policy_hashes: Vec<FastSwapPolicyHashV1>,
    pub imported_deposit_root: FastSwapOpaqueHashV1,
    pub redeemed_exit_claim_root: FastSwapOpaqueHashV1,
    pub drain_ready: bool,
    pub fenced_policy_epochs: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<Box<FastLaneHandoffV1>>,
}

impl FastLaneCheckpointV1 {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        if !self
            .live_object_totals
            .windows(2)
            .all(|pair| pair[0].asset_id < pair[1].asset_id)
            || !self
                .exit_claim_totals
                .windows(2)
                .all(|pair| pair[0].asset_id < pair[1].asset_id)
            || !self
                .pending_fee_burn_totals
                .windows(2)
                .all(|pair| pair[0].asset_id < pair[1].asset_id)
            || !strictly_sorted_unique(&self.active_policy_hashes)
            || !strictly_sorted_unique(&self.fenced_policy_epochs)
        {
            return Err(FastSwapCodecError::NonCanonical("checkpoint ordering"));
        }
        let mut encoder = Encoder::new();
        // Bind presence to the signed domain. The existing roots bind every
        // record without expanding the signing message by the snapshot size.
        if let Some(handoff) = &self.handoff {
            handoff.check_locks()?;
            let root = handoff.page_root()?;
            if self.drain_ready != handoff.pending.is_empty()
                || handoff.roots()?
                    != [
                        self.live_object_root,
                        self.exit_claim_root,
                        self.terminal_root,
                        self.imported_deposit_root,
                    ]
            {
                return Err(FastSwapCodecError::NonCanonical("handoff roots"));
            }
            encoder.fixed(b"PFFASTLANEHANDOFF2")?;
            encoder.fixed(&root)?;
        } else {
            encoder.fixed(b"PFFASTLANECHECKPOINT")?;
        }
        encoder.option_hash(self.previous_checkpoint_id.map(|value| value.0))?;
        encode_domain(&mut encoder, &self.committee)?;
        encoder.fixed(&self.live_object_root.0)?;
        encode_asset_totals(&mut encoder, &self.live_object_totals)?;
        encoder.fixed(&self.exit_claim_root.0)?;
        encode_asset_totals(&mut encoder, &self.exit_claim_totals)?;
        encode_asset_totals(&mut encoder, &self.pending_fee_burn_totals)?;
        encoder.fixed(&self.terminal_root.0)?;
        encoder.u64(self.highest_wal_sequence);
        encoder.u16(len_u16(self.active_policy_hashes.len(), "policy hashes")?);
        for hash in &self.active_policy_hashes {
            encoder.fixed(&hash.0)?;
        }
        encoder.fixed(&self.imported_deposit_root.0)?;
        encoder.fixed(&self.redeemed_exit_claim_root.0)?;
        encoder.boolean(self.drain_ready);
        encoder.u16(len_u16(
            self.fenced_policy_epochs.len(),
            "fenced policy epochs",
        )?);
        for epoch in &self.fenced_policy_epochs {
            encoder.u64(*epoch);
        }
        let bytes = encoder.finish();
        if bytes.len() + 4 + crate::validator_profile::MAX_VALIDATOR_ID_BYTES
            > FASTLANE_SIGNED_ROW_BYTES
        {
            return Err(FastSwapCodecError::LengthExceeded(
                "checkpoint voting bytes",
            ));
        }
        Ok(bytes)
    }

    pub fn checkpoint_id(&self) -> Result<FastLaneCheckpointIdV1, FastSwapCodecError> {
        Ok(FastLaneCheckpointIdV1(hash48(
            b"postfiat.fastlane.checkpoint.v1",
            &self.canonical_bytes()?,
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneCheckpointVoteV1 {
    pub checkpoint: FastLaneCheckpointV1,
    pub validator_id: String,
    pub signature: Vec<u8>,
}

impl FastLaneCheckpointVoteV1 {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        let mut bytes = self.checkpoint.canonical_bytes()?;
        append_len_bytes(&mut bytes, self.validator_id.as_bytes())?;
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastLaneCheckpointCertificateV1 {
    pub votes: Vec<FastLaneCheckpointVoteV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastLaneCheckpointStatusV1 {
    pub schema: String,
    pub checkpoint: FastLaneCheckpointV1,
    pub vote: FastLaneCheckpointVoteV1,
    pub drain_ready: bool,
    pub rotation_ready: bool,
}

impl FastLaneCheckpointCertificateV1 {
    pub fn validate_canonical_order(&self) -> Result<(), FastSwapCodecError> {
        if self.votes.iter().any(|v| {
            v.validator_id.len() > crate::validator_profile::MAX_VALIDATOR_ID_BYTES
                || v.signature.len() > postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
        }) || self.votes.is_empty()
            || self.votes.len() > FASTSWAP_MAX_VALIDATORS
            || !self
                .votes
                .windows(2)
                .all(|pair| pair[0].validator_id < pair[1].validator_id)
        {
            return Err(FastSwapCodecError::NonCanonical("checkpoint vote order"));
        }
        Ok(())
    }

    pub fn state_commitment_bytes(&self) -> Result<Vec<u8>, FastSwapCodecError> {
        self.validate_canonical_order()?;
        let mut encoder = fastlane_encoder();
        encoder.limit = FASTLANE_QC_BYTES;
        encoder.fixed(b"PFFASTLANECHECKPOINTCERT")?;
        encoder.u16(len_u16(self.votes.len(), "checkpoint votes")?);
        for vote in &self.votes {
            encoder.bytes(&vote.signing_bytes()?)?;
            encoder.bytes(&vote.signature)?;
        }
        Ok(encoder.finish())
    }
}

fn strictly_sorted_unique<T: Ord>(values: &[T]) -> bool {
    values.windows(2).all(|pair| pair[0] < pair[1])
}

fn encode_asset_totals(
    encoder: &mut Encoder,
    totals: &[FastLaneReserveBalanceV1],
) -> Result<(), FastSwapCodecError> {
    encoder.u16(len_u16(totals.len(), "asset totals")?);
    for total in totals {
        encoder.fixed(&total.asset_id.0)?;
        encoder.u128(total.amount_atoms);
    }
    Ok(())
}

fn encode_exit_certificate(
    encoder: &mut Encoder,
    certificate: &FastLaneExitCertificateV1,
) -> Result<(), FastSwapCodecError> {
    certificate.validate_canonical_order()?;
    encoder.bytes(&certificate.effects.canonical_bytes()?)?;
    encoder.u16(len_u16(certificate.votes.len(), "exit votes")?);
    for vote in &certificate.votes {
        encoder.bytes(&vote.signing_bytes()?)?;
        encoder.bytes(&vote.signature)?;
    }
    Ok(())
}

fn encode_checkpoint_certificate(
    encoder: &mut Encoder,
    certificate: &FastLaneCheckpointCertificateV1,
) -> Result<(), FastSwapCodecError> {
    certificate.validate_canonical_order()?;
    encoder.u16(len_u16(certificate.votes.len(), "checkpoint votes")?);
    for vote in &certificate.votes {
        encoder.bytes(&vote.signing_bytes()?)?;
        encoder.bytes(&vote.signature)?;
    }
    Ok(())
}

fn decision_code(value: FastSwapDecisionV1) -> u8 {
    match value {
        FastSwapDecisionV1::Confirm => 1,
        FastSwapDecisionV1::Cancel => 2,
    }
}

fn phase_code(value: FastSwapPhaseV1) -> u8 {
    match value {
        FastSwapPhaseV1::Precommit => 1,
        FastSwapPhaseV1::Commit => 2,
        FastSwapPhaseV1::Effects => 3,
        FastSwapPhaseV1::NewRound => 4,
        FastSwapPhaseV1::CancelApply => 5,
    }
}

impl Encoder {
    fn key(&mut self, key: FastObjectKeyV1) -> Result<(), FastSwapCodecError> {
        self.fixed(&key.object_id.0)?;
        self.u64(key.version);
        Ok(())
    }
    fn keys(&mut self, keys: &[FastObjectKeyV1]) -> Result<(), FastSwapCodecError> {
        self.u16(len_u16(keys.len(), "keys")?);
        for key in keys {
            self.key(*key)?;
        }
        Ok(())
    }
    fn option_u8(&mut self, value: Option<u8>) {
        match value {
            Some(value) => {
                self.u8(1);
                self.u8(value);
            }
            None => self.u8(0),
        }
    }
    fn option_u64(&mut self, value: Option<u64>) {
        match value {
            Some(value) => {
                self.u8(1);
                self.u64(value);
            }
            None => self.u8(0),
        }
    }
    fn option_hash(&mut self, value: Option<[u8; 48]>) -> Result<(), FastSwapCodecError> {
        match value {
            Some(value) => {
                self.u8(1);
                self.fixed(&value)?;
            }
            None => self.u8(0),
        }
        Ok(())
    }
}

struct Decoder<'bytes> {
    bytes: &'bytes [u8],
    offset: usize,
}

impl<'bytes> Decoder<'bytes> {
    fn new(bytes: &'bytes [u8]) -> Self {
        Self { bytes, offset: 0 }
    }
    fn take(&mut self, length: usize) -> Result<&'bytes [u8], FastSwapCodecError> {
        let end = self
            .offset
            .checked_add(length)
            .ok_or(FastSwapCodecError::UnexpectedEnd)?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or(FastSwapCodecError::UnexpectedEnd)?;
        self.offset = end;
        Ok(value)
    }
    fn expect_fixed(&mut self, expected: &[u8]) -> Result<(), FastSwapCodecError> {
        if self.take(expected.len())? != expected {
            return Err(FastSwapCodecError::NonCanonical("domain tag"));
        }
        Ok(())
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], FastSwapCodecError> {
        self.take(N)?
            .try_into()
            .map_err(|_| FastSwapCodecError::UnexpectedEnd)
    }
    fn u8(&mut self) -> Result<u8, FastSwapCodecError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, FastSwapCodecError> {
        Ok(u16::from_be_bytes(self.array()?))
    }
    fn u32(&mut self) -> Result<u32, FastSwapCodecError> {
        Ok(u32::from_be_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, FastSwapCodecError> {
        Ok(u64::from_be_bytes(self.array()?))
    }
    fn bytes(&mut self, maximum: usize) -> Result<Vec<u8>, FastSwapCodecError> {
        let length = usize::try_from(self.u32()?)
            .map_err(|_| FastSwapCodecError::LengthExceeded("bytes"))?;
        if length > maximum {
            return Err(FastSwapCodecError::LengthExceeded("bytes"));
        }
        Ok(self.take(length)?.to_vec())
    }
    fn string(&mut self, maximum: usize) -> Result<String, FastSwapCodecError> {
        String::from_utf8(self.bytes(maximum)?).map_err(|_| FastSwapCodecError::InvalidUtf8)
    }
    fn key(&mut self) -> Result<FastObjectKeyV1, FastSwapCodecError> {
        Ok(FastObjectKeyV1 {
            object_id: FastObjectIdV1(self.array()?),
            version: self.u64()?,
        })
    }
    fn keys(&mut self, maximum: usize) -> Result<Vec<FastObjectKeyV1>, FastSwapCodecError> {
        let length = usize::from(self.u16()?);
        if length > maximum {
            return Err(FastSwapCodecError::LengthExceeded("keys"));
        }
        (0..length).map(|_| self.key()).collect()
    }
    fn finish(self) -> Result<(), FastSwapCodecError> {
        if self.offset != self.bytes.len() {
            return Err(FastSwapCodecError::TrailingBytes);
        }
        Ok(())
    }
}

fn encode_domain(
    encoder: &mut Encoder,
    domain: &FastSwapCommitteeDomainV1,
) -> Result<(), FastSwapCodecError> {
    domain.validate()?;
    encoder.string(&domain.chain.chain_id)?;
    encoder.fixed(&domain.chain.genesis_hash.0)?;
    encoder.u32(domain.chain.protocol_version);
    encoder.u32(domain.fastswap_schema_version);
    encoder.u64(domain.committee_epoch);
    encoder.fixed(&domain.committee_root.0)?;
    encoder.u16(domain.validator_count);
    encoder.u16(domain.quorum);
    Ok(())
}

fn decode_domain(
    decoder: &mut Decoder<'_>,
) -> Result<FastSwapCommitteeDomainV1, FastSwapCodecError> {
    let domain = FastSwapCommitteeDomainV1 {
        chain: FastSwapChainDomainV1 {
            chain_id: decoder.string(FASTSWAP_MAX_STRING_BYTES)?,
            genesis_hash: FastSwapOpaqueHashV1(decoder.array()?),
            protocol_version: decoder.u32()?,
        },
        fastswap_schema_version: decoder.u32()?,
        committee_epoch: decoder.u64()?,
        committee_root: FastSwapCommitteeRootV1(decoder.array()?),
        validator_count: decoder.u16()?,
        quorum: decoder.u16()?,
    };
    domain.validate()?;
    Ok(domain)
}

fn encode_party(encoder: &mut Encoder, party: &FastSwapPartyV1) -> Result<(), FastSwapCodecError> {
    party.validate_bounds()?;
    encoder.string(&party.owner_address)?;
    encoder.bytes(&party.owner_pubkey)?;
    encoder.fixed(&party.offered_asset_id.0)?;
    encoder.fixed(&party.offered_asset_rule_hash.0)?;
    encoder.u64(party.offered_amount);
    encoder.fixed(&party.receives_asset_id.0)?;
    encoder.fixed(&party.receives_asset_rule_hash.0)?;
    encoder.option_hash(party.receives_holder_permit_id.map(|value| value.0))?;
    encoder.u64(party.receives_amount);
    encoder.keys(&party.asset_inputs)?;
    encoder.keys(&party.fee_inputs)?;
    encoder.u64(party.asset_change);
    encoder.u64(party.fee_change);
    encoder.u64(party.fee_burn_pft);
    Ok(())
}

fn decode_party(decoder: &mut Decoder<'_>) -> Result<FastSwapPartyV1, FastSwapCodecError> {
    let owner_address = decoder.string(FASTSWAP_MAX_STRING_BYTES)?;
    let owner_pubkey = decoder.bytes(FASTSWAP_MAX_INTENT_BYTES)?;
    let offered_asset_id = FastAssetIdV1(decoder.array()?);
    let offered_asset_rule_hash = FastAssetRuleHashV1(decoder.array()?);
    let offered_amount = decoder.u64()?;
    let receives_asset_id = FastAssetIdV1(decoder.array()?);
    let receives_asset_rule_hash = FastAssetRuleHashV1(decoder.array()?);
    let receives_holder_permit_id = match decoder.u8()? {
        0 => None,
        1 => Some(FastHolderPermitIdV1(decoder.array()?)),
        value => return Err(FastSwapCodecError::InvalidBoolean(value)),
    };
    let value = FastSwapPartyV1 {
        owner_address,
        owner_pubkey,
        offered_asset_id,
        offered_asset_rule_hash,
        offered_amount,
        receives_asset_id,
        receives_asset_rule_hash,
        receives_holder_permit_id,
        receives_amount: decoder.u64()?,
        asset_inputs: decoder.keys(FASTSWAP_MAX_ASSET_INPUTS_PER_PARTY)?,
        fee_inputs: decoder.keys(FASTSWAP_MAX_FEE_INPUTS_PER_PARTY)?,
        asset_change: decoder.u64()?,
        fee_change: decoder.u64()?,
        fee_burn_pft: decoder.u64()?,
    };
    value.validate_bounds()?;
    Ok(value)
}

fn encode_object(
    encoder: &mut Encoder,
    object: &FastAssetObjectV1,
) -> Result<(), FastSwapCodecError> {
    encoder.key(object.key)?;
    encoder.bytes(&object.owner_pubkey)?;
    encoder.fixed(&object.asset_id.0)?;
    encoder.fixed(&object.asset_rule_hash.0)?;
    encoder.u64(object.amount_atoms);
    // 0 and 1 are the historical control-state tags. This prefix is self-delimiting.
    if let Some(owner) = &object.owner_address {
        encoder.u8(2);
        encoder.string(owner)?;
    }
    match object.control_state {
        FastAssetControlStateV1::Spendable => encoder.u8(0),
        FastAssetControlStateV1::Frozen {
            control_certificate_id,
        } => {
            encoder.u8(1);
            encoder.fixed(&control_certificate_id.0)?;
        }
    }
    match object.origin {
        FastObjectOriginV1::Deposit { deposit_id } => {
            encoder.u8(0);
            encoder.fixed(&deposit_id.0)?;
        }
        FastObjectOriginV1::FastSwapOutput {
            swap_id,
            output_index,
        } => {
            encoder.u8(1);
            encoder.fixed(&swap_id.0)?;
            encoder.u16(output_index);
        }
        FastObjectOriginV1::FastPaymentOutput {
            certificate_id,
            output_index,
        } => {
            encoder.u8(2);
            encoder.fixed(&certificate_id.0)?;
            encoder.u16(output_index);
        }
        FastObjectOriginV1::Change {
            operation_id,
            output_index,
        } => {
            encoder.u8(3);
            encoder.fixed(&operation_id.0)?;
            encoder.u16(output_index);
        }
    }
    Ok(())
}

#[cfg(test)]
mod fastswap_types_tests {
    use super::*;

    fn key(byte: u8) -> FastObjectKeyV1 {
        FastObjectKeyV1 {
            object_id: FastObjectIdV1([byte; 32]),
            version: 1,
        }
    }

    fn party(owner: &str, pubkey: u8, offered: u8, receives: u8) -> FastSwapPartyV1 {
        FastSwapPartyV1 {
            owner_address: owner.to_owned(),
            owner_pubkey: vec![pubkey; 64],
            offered_asset_id: FastAssetIdV1([offered; 48]),
            offered_asset_rule_hash: FastAssetRuleHashV1([offered + 10; 48]),
            offered_amount: 8,
            receives_asset_id: FastAssetIdV1([receives; 48]),
            receives_asset_rule_hash: FastAssetRuleHashV1([receives + 10; 48]),
            receives_holder_permit_id: None,
            receives_amount: 1,
            asset_inputs: vec![key(pubkey)],
            fee_inputs: vec![key(pubkey + 20)],
            asset_change: 2,
            fee_change: 9,
            fee_burn_pft: 1,
        }
    }

    fn intent() -> FastSwapIntentV1 {
        let mut first = party("pf-a", 1, 1, 2);
        let mut second = party("pf-b", 2, 2, 1);
        second.offered_amount = first.receives_amount;
        second.receives_amount = first.offered_amount;
        first.receives_asset_rule_hash = second.offered_asset_rule_hash;
        second.receives_asset_rule_hash = first.offered_asset_rule_hash;
        FastSwapIntentV1 {
            owner_authorities: None,
            domain: FastSwapCommitteeDomainV1 {
                chain: FastSwapChainDomainV1 {
                    chain_id: "postfiat-test".to_owned(),
                    genesis_hash: FastSwapOpaqueHashV1([3; 48]),
                    protocol_version: 1,
                },
                fastswap_schema_version: 1,
                committee_epoch: 7,
                committee_root: FastSwapCommitteeRootV1([4; 48]),
                validator_count: 6,
                quorum: 5,
            },
            policy_hash: FastSwapPolicyHashV1([5; 48]),
            rfq_hash: FastSwapRfqHashV1([6; 48]),
            market_envelope_hash: FastSwapMarketEnvelopeHashV1([7; 48]),
            nav_epoch: 59,
            expires_at_height: 100,
            nonce: [8; 32],
            party_0: first,
            party_1: second,
        }
    }

    #[test]
    fn committee_domain_requires_exact_bft_quorum_for_every_supported_size() {
        for validator_count in 4usize..=FASTSWAP_MAX_VALIDATORS {
            let mut domain = intent().domain;
            domain.validator_count = u16::try_from(validator_count).expect("validator count");
            domain.quorum = u16::try_from((2 * validator_count) / 3 + 1).expect("quorum");
            assert_eq!(domain.validate(), Ok(()));

            let mut below = domain.clone();
            below.quorum -= 1;
            assert_eq!(
                below.validate(),
                Err(FastSwapCodecError::NonCanonical("committee quorum"))
            );

            let mut above = domain;
            above.quorum += 1;
            assert_eq!(
                above.validate(),
                Err(FastSwapCodecError::NonCanonical("committee quorum"))
            );
        }

        for validator_count in [0u16, 1, 2, 3, 26, 64, 65, u16::MAX] {
            let mut domain = intent().domain;
            domain.validator_count = validator_count;
            domain.quorum = 1;
            assert_eq!(
                domain.validate(),
                Err(FastSwapCodecError::NonCanonical("committee quorum"))
            );
        }
    }

    #[test]
    fn intent_encoding_is_canonical_and_rejects_trailing_bytes() {
        let intent = intent();
        let encoded = intent.canonical_bytes().expect("canonical intent");
        assert_eq!(
            FastSwapIntentV1::decode_canonical(&encoded).expect("decode"),
            intent
        );
        let mut trailing = encoded;
        trailing.push(0);
        assert_eq!(
            FastSwapIntentV1::decode_canonical(&trailing),
            Err(FastSwapCodecError::TrailingBytes)
        );
    }

    #[test]
    fn fastswap_intent_conformance_vector_is_frozen() {
        let intent = intent();
        let encoded = intent.canonical_bytes().expect("canonical intent");
        assert_eq!(encoded.len(), 1127);
        assert_eq!(
            hex(&intent.intent_id().expect("id").0),
            "b66cf7d768f3cb0a39f278ab1332dad09f6b4951efb40f45aa72c9cab37f3c2d5a5c41291834ac39ac7c57034370bf17"
        );
    }

    fn hex(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut output = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            output.push(DIGITS[(byte >> 4) as usize] as char);
            output.push(DIGITS[(byte & 0x0f) as usize] as char);
        }
        output
    }

    #[test]
    fn intent_hash_changes_for_every_economic_domain_class() {
        let baseline = intent();
        let baseline_id = baseline.intent_id().expect("id");
        let mut cases = Vec::new();
        let mut changed = baseline.clone();
        changed.expires_at_height += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.party_0.offered_amount += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.party_1.receives_amount += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.policy_hash.0[0] ^= 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.domain.committee_epoch += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.party_0.asset_inputs[0].version += 1;
        cases.push(changed);
        for changed in cases {
            assert_ne!(changed.intent_id().expect("changed id"), baseline_id);
        }
    }

    #[test]
    fn owned_deposit_encoding_binds_every_authorization_and_economic_field() {
        let baseline = OwnedDepositV1 {
            everyday_intent: None,
            domain: FastSwapChainDomainV1 {
                chain_id: "postfiat-owned-deposit-vector".to_owned(),
                genesis_hash: FastSwapOpaqueHashV1([81; 48]),
                protocol_version: 1,
            },
            source_address: "pf-source".to_owned(),
            source_pubkey: vec![82; 64],
            sequence: 7,
            fee_pft: 2,
            destination_owner_pubkey: vec![83; 64],
            asset: "PFT".to_owned(),
            amount_atoms: 40,
            valid_through_height: 100,
            nonce: [84; 32],
        };
        let baseline_bytes = baseline.signing_bytes().expect("baseline bytes");
        assert!(baseline_bytes.starts_with(b"PFOWNEDDEPOSIT"));

        let mut cases = Vec::new();
        let mut changed = baseline.clone();
        changed.domain.chain_id.push('x');
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.domain.genesis_hash.0[0] ^= 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.domain.protocol_version += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.source_address.push('x');
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.source_pubkey[0] ^= 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.sequence += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.fee_pft += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.destination_owner_pubkey[0] ^= 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.asset.push('x');
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.amount_atoms += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.valid_through_height += 1;
        cases.push(changed);
        let mut changed = baseline.clone();
        changed.nonce[0] ^= 1;
        cases.push(changed);

        for changed in cases {
            assert_ne!(
                changed.signing_bytes().expect("changed bytes"),
                baseline_bytes
            );
        }

        let transaction = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::OwnedDeposit {
                signed: SignedOwnedDepositV1 {
                    deposit: baseline,
                    algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
                    signature: vec![85; 96],
                },
            },
        };
        let transaction_bytes = transaction.canonical_bytes().expect("transaction bytes");
        assert!(transaction_bytes.starts_with(b"PFFASTLANEPRIMARY"));
        assert_eq!(transaction_bytes[b"PFFASTLANEPRIMARY".len()], 5);
    }

    #[test]
    fn duplicate_or_unsorted_inputs_fail_closed() {
        let mut duplicate = intent();
        duplicate
            .party_0
            .asset_inputs
            .push(duplicate.party_0.asset_inputs[0]);
        assert_eq!(
            duplicate.canonical_bytes(),
            Err(FastSwapCodecError::NonCanonical("input order"))
        );
    }
}
