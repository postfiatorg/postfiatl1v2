#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedTransfer {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub transaction_kind: String,
    pub signature_algorithm_id: String,
    pub from: String,
    pub to: String,
    pub amount: u64,
    pub fee: u64,
    pub sequence: u64,
    /// `orchard_deposit_binding_v1`: digest of the one Orchard deposit action this
    /// burn-sink funding transfer pays for (see
    /// `postfiat_privacy_orchard::orchard_deposit_funding_binding`). Signed when
    /// present; absent on every ordinary transfer, so legacy signing bytes,
    /// transaction ids and serialized forms are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_deposit_binding: Option<String>,
}

/// Domain tag that prefixes a signed `UnsignedTransfer::orchard_deposit_binding`.
pub const ORCHARD_DEPOSIT_BINDING_SIGNING_DOMAIN: &[u8] =
    b"postfiat.transfer.orchard-deposit-binding.v1\0";
/// Lower-hex length of `UnsignedTransfer::orchard_deposit_binding` (48-byte digest).
pub const ORCHARD_DEPOSIT_BINDING_HEX_LEN: usize = 96;

impl UnsignedTransfer {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(binding) = &self.orchard_deposit_binding {
            validate_lower_hex_len(
                "transfer.orchard_deposit_binding",
                binding,
                ORCHARD_DEPOSIT_BINDING_HEX_LEN,
            )?;
        }
        validate_text_field("transfer.chain_id", &self.chain_id)?;
        validate_lower_hex_len("transfer.genesis_hash", &self.genesis_hash, 96)?;
        if self.protocol_version == 0 {
            return Err("transfer protocol_version must be nonzero".to_string());
        }
        validate_text_field("transfer.address_namespace", &self.address_namespace)?;
        validate_text_field("transfer.transaction_kind", &self.transaction_kind)?;
        validate_text_field(
            "transfer.signature_algorithm_id",
            &self.signature_algorithm_id,
        )?;
        validate_text_field("transfer.from", &self.from)?;
        validate_text_field("transfer.to", &self.to)?;
        Ok(())
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "postfiat.transfer.v1\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nfrom={}\nto={}\namount={}\nfee={}\nsequence={}\n",
            self.chain_id,
            self.genesis_hash,
            self.protocol_version,
            self.address_namespace,
            self.transaction_kind,
            self.signature_algorithm_id,
            self.from,
            self.to,
            self.amount,
            self.fee,
            self.sequence
        )
        .into_bytes();
        if let Some(binding) = &self.orchard_deposit_binding {
            out.extend_from_slice(ORCHARD_DEPOSIT_BINDING_SIGNING_DOMAIN);
            out.extend_from_slice(binding.as_bytes());
            out.push(b'\n');
        }
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut out);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedTransfer {
    pub unsigned: UnsignedTransfer,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl SignedTransfer {
    pub fn validate(&self) -> Result<(), String> {
        #[cfg(feature = "new-devnet-accounts")]
        if root_accounts::RootAddress::is_canonical(&self.unsigned.from) {
            return self
                .validate_with_allowed_schemes(&account_envelope_schemes(&self.algorithm_id));
        }
        self.validate_with_allowed_schemes(&postfiat_crypto_provider::AllowedSchemes::default())
    }

    pub fn validate_with_allowed_schemes(
        &self,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        self.unsigned.validate()?;
        validate_text_field("transfer.algorithm_id", &self.algorithm_id)?;
        validate_lower_hex_max(
            "transfer.public_key_hex",
            &self.public_key_hex,
            transfer_public_key_hex_cap(allowed),
        )?;
        validate_lower_hex_max(
            "transfer.signature_hex",
            &self.signature_hex,
            transfer_signature_hex_cap(allowed),
        )?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentMemo {
    #[serde(default)]
    pub memo_type: String,
    #[serde(default)]
    pub memo_format: String,
    #[serde(default)]
    pub memo_data: String,
}

impl PaymentMemo {
    pub fn byte_len(&self) -> usize {
        hex_encoded_byte_len(&self.memo_type)
            .saturating_add(hex_encoded_byte_len(&self.memo_format))
            .saturating_add(hex_encoded_byte_len(&self.memo_data))
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_optional_lower_hex_max(
            "payment.memo_type",
            &self.memo_type,
            MAX_PAYMENT_MEMO_TYPE_BYTES,
        )?;
        validate_optional_lower_hex_max(
            "payment.memo_format",
            &self.memo_format,
            MAX_PAYMENT_MEMO_FORMAT_BYTES,
        )?;
        validate_optional_lower_hex_max(
            "payment.memo_data",
            &self.memo_data,
            MAX_PAYMENT_MEMO_DATA_BYTES,
        )?;
        if self.memo_type.is_empty() && self.memo_format.is_empty() && self.memo_data.is_empty() {
            return Err("payment memo must contain at least one field".to_string());
        }
        Ok(())
    }
}

fn validate_native_payment_memos(memos: &[PaymentMemo]) -> Result<(), String> {
    if memos.len() > MAX_PAYMENT_MEMOS {
        return Err(format!(
            "payment memos must not exceed {MAX_PAYMENT_MEMOS} entries"
        ));
    }
    for memo in memos {
        memo.validate()?;
    }
    let memo_bytes = memos.iter().map(PaymentMemo::byte_len).sum::<usize>();
    if memo_bytes > MAX_PAYMENT_MEMO_TOTAL_BYTES {
        return Err(format!(
            "payment memo bytes must not exceed {MAX_PAYMENT_MEMO_TOTAL_BYTES}"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedPaymentV2 {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub transaction_kind: String,
    pub signature_algorithm_id: String,
    pub from: String,
    pub to: String,
    pub amount: u64,
    pub fee: u64,
    pub sequence: u64,
    #[serde(default)]
    pub memos: Vec<PaymentMemo>,
}

impl UnsignedPaymentV2 {
    pub fn memo_bytes(&self) -> usize {
        self.memos
            .iter()
            .map(PaymentMemo::byte_len)
            .fold(0usize, usize::saturating_add)
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("payment.chain_id", &self.chain_id)?;
        validate_lower_hex_len("payment.genesis_hash", &self.genesis_hash, 96)?;
        if self.protocol_version == 0 {
            return Err("payment protocol_version must be nonzero".to_string());
        }
        validate_text_field("payment.address_namespace", &self.address_namespace)?;
        validate_text_field("payment.transaction_kind", &self.transaction_kind)?;
        if self.transaction_kind != PAYMENT_V2_TRANSACTION_KIND {
            return Err(format!(
                "payment transaction_kind must be `{PAYMENT_V2_TRANSACTION_KIND}`"
            ));
        }
        validate_text_field(
            "payment.signature_algorithm_id",
            &self.signature_algorithm_id,
        )?;
        validate_text_field("payment.from", &self.from)?;
        validate_text_field("payment.to", &self.to)?;
        if self.amount == 0 {
            return Err("payment amount must be nonzero".to_string());
        }
        validate_native_payment_memos(&self.memos)
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "postfiat.payment.v2\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nfrom={}\nto={}\namount={}\nfee={}\nsequence={}\nmemo_count={}\n",
            self.chain_id,
            self.genesis_hash,
            self.protocol_version,
            self.address_namespace,
            self.transaction_kind,
            self.signature_algorithm_id,
            self.from,
            self.to,
            self.amount,
            self.fee,
            self.sequence,
            self.memos.len()
        )
        .into_bytes();
        for (index, memo) in self.memos.iter().enumerate() {
            out.extend_from_slice(
                format!(
                    "memo[{index}].type_bytes={}\nmemo[{index}].type={}\nmemo[{index}].format_bytes={}\nmemo[{index}].format={}\nmemo[{index}].data_bytes={}\nmemo[{index}].data={}\n",
                    hex_encoded_byte_len(&memo.memo_type),
                    memo.memo_type,
                    hex_encoded_byte_len(&memo.memo_format),
                    memo.memo_format,
                    hex_encoded_byte_len(&memo.memo_data),
                    memo.memo_data
                )
                .as_bytes(),
            );
        }
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut out);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedPaymentV2 {
    pub unsigned: UnsignedPaymentV2,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl SignedPaymentV2 {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_allowed_schemes(&account_envelope_schemes(&self.algorithm_id))
    }

    pub fn validate_with_allowed_schemes(
        &self,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        self.unsigned.validate()?;
        validate_text_field("payment.algorithm_id", &self.algorithm_id)?;
        validate_lower_hex_max(
            "payment.public_key_hex",
            &self.public_key_hex,
            transfer_public_key_hex_cap(allowed),
        )?;
        validate_lower_hex_max(
            "payment.signature_hex",
            &self.signature_hex,
            transfer_signature_hex_cap(allowed),
        )?;
        Ok(())
    }

    pub fn tx_id_preimage_bytes(&self) -> Vec<u8> {
        let mut bytes = self.unsigned.signing_bytes();
        bytes.extend_from_slice(b"algorithm=");
        bytes.extend_from_slice(self.algorithm_id.as_bytes());
        bytes.extend_from_slice(b"\npublic_key=");
        bytes.extend_from_slice(self.public_key_hex.as_bytes());
        bytes.extend_from_slice(b"\nsignature=");
        bytes.extend_from_slice(self.signature_hex.as_bytes());
        bytes.extend_from_slice(b"\n");
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetCreateOperation {
    pub issuer: String,
    pub code: String,
    pub version: u32,
    pub precision: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_supply: Option<u64>,
    #[serde(default)]
    pub requires_authorization: bool,
    #[serde(default)]
    pub freeze_enabled: bool,
    #[serde(default)]
    pub clawback_enabled: bool,
}

impl AssetCreateOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("asset_create.issuer", &self.issuer)?;
        validate_issued_asset_code(&self.code)?;
        if self.version == 0 {
            return Err("asset_create.version must be nonzero".to_string());
        }
        if self.precision > MAX_ISSUED_ASSET_PRECISION {
            return Err(format!(
                "asset_create.precision must not exceed {MAX_ISSUED_ASSET_PRECISION}"
            ));
        }
        validate_optional_text_field(
            "asset_create.display_name",
            &self.display_name,
            MAX_ISSUED_ASSET_DISPLAY_NAME_BYTES,
        )?;
        if self.max_supply == Some(0) {
            return Err("asset_create.max_supply must be nonzero when present".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "issuer={}\ncode_bytes={}\ncode={}\nversion={}\nprecision={}\ndisplay_name_bytes={}\ndisplay_name={}\nmax_supply_present={}\nmax_supply={}\nrequires_authorization={}\nfreeze_enabled={}\nclawback_enabled={}\n",
            self.issuer,
            self.code.len(),
            self.code,
            self.version,
            self.precision,
            self.display_name.len(),
            self.display_name,
            self.max_supply.is_some(),
            self.max_supply.unwrap_or_default(),
            self.requires_authorization,
            self.freeze_enabled,
            self.clawback_enabled
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustSetOperation {
    pub account: String,
    pub issuer: String,
    pub asset_id: String,
    pub limit: u64,
    #[serde(default)]
    pub authorized: bool,
    #[serde(default)]
    pub frozen: bool,
    #[serde(default)]
    pub reserve_paid: u64,
}

impl TrustSetOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("trust_set.account", &self.account)?;
        validate_text_field("trust_set.issuer", &self.issuer)?;
        if self.account == self.issuer {
            return Err("trust_set.account must differ from trust_set.issuer".to_string());
        }
        validate_lower_hex_len(
            "trust_set.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.limit == 0 {
            return Err("trust_set.limit must be nonzero".to_string());
        }
        trustline_id(&self.account, &self.issuer, &self.asset_id)?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "account={}\nissuer={}\nasset_id={}\nlimit={}\nauthorized={}\nfrozen={}\nreserve_paid={}\n",
            self.account,
            self.issuer,
            self.asset_id,
            self.limit,
            self.authorized,
            self.frozen,
            self.reserve_paid
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedPaymentOperation {
    pub from: String,
    pub to: String,
    pub issuer: String,
    pub asset_id: String,
    pub amount: u64,
}

impl IssuedPaymentOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("issued_payment.from", &self.from)?;
        validate_text_field("issued_payment.to", &self.to)?;
        validate_text_field("issued_payment.issuer", &self.issuer)?;
        validate_lower_hex_len(
            "issued_payment.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err("issued_payment.amount must be nonzero".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "from={}\nto={}\nissuer={}\nasset_id={}\namount={}\n",
            self.from, self.to, self.issuer, self.asset_id, self.amount
        )
        .into_bytes()
    }
}

/// Issued-asset payment with the same memo envelope as `payment_v2`, so a
/// holder can attribute an issued-asset deposit to an account that requires
/// memos. The memo-less `issued_payment` encoding is left untouched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedPaymentV2Operation {
    pub from: String,
    pub to: String,
    pub issuer: String,
    pub asset_id: String,
    pub amount: u64,
    #[serde(default)]
    pub memos: Vec<PaymentMemo>,
}

impl IssuedPaymentV2Operation {
    /// The value-moving part, executed by the same issued-payment rules.
    pub fn payment(&self) -> IssuedPaymentOperation {
        IssuedPaymentOperation {
            from: self.from.clone(),
            to: self.to.clone(),
            issuer: self.issuer.clone(),
            asset_id: self.asset_id.clone(),
            amount: self.amount,
        }
    }

    pub fn memo_bytes(&self) -> usize {
        self.memos
            .iter()
            .map(PaymentMemo::byte_len)
            .fold(0usize, usize::saturating_add)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.payment().validate()?;
        if self.memos.len() > MAX_PAYMENT_MEMOS {
            return Err(format!(
                "issued_payment_v2 memos must not exceed {MAX_PAYMENT_MEMOS} entries"
            ));
        }
        for memo in &self.memos {
            memo.validate()?;
        }
        if self.memo_bytes() > MAX_PAYMENT_MEMO_TOTAL_BYTES {
            return Err(format!(
                "issued_payment_v2 memo bytes must not exceed {MAX_PAYMENT_MEMO_TOTAL_BYTES}"
            ));
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut out = self.payment().signing_bytes();
        out.extend_from_slice(format!("memo_count={}\n", self.memos.len()).as_bytes());
        for (index, memo) in self.memos.iter().enumerate() {
            out.extend_from_slice(
                format!(
                    "memo[{index}].type_bytes={}\nmemo[{index}].type={}\nmemo[{index}].format_bytes={}\nmemo[{index}].format={}\nmemo[{index}].data_bytes={}\nmemo[{index}].data={}\n",
                    hex_encoded_byte_len(&memo.memo_type),
                    memo.memo_type,
                    hex_encoded_byte_len(&memo.memo_format),
                    memo.memo_format,
                    hex_encoded_byte_len(&memo.memo_data),
                    memo.memo_data
                )
                .as_bytes(),
            );
        }
        out
    }
}

/// Owner-signed account settings change. `set_flags` and `clear_flags` are
/// disjoint masks over `ACCOUNT_ALLOWED_FLAGS`; the only flag today is
/// `ACCOUNT_FLAG_REQUIRE_MEMO`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSetOperation {
    pub account: String,
    #[serde(default)]
    pub set_flags: u32,
    #[serde(default)]
    pub clear_flags: u32,
}

impl AccountSetOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("account_set.account", &self.account)?;
        if self.set_flags & !ACCOUNT_ALLOWED_FLAGS != 0 {
            return Err(format!(
                "account_set.set_flags contains unsupported bits {:#010x}",
                self.set_flags & !ACCOUNT_ALLOWED_FLAGS
            ));
        }
        if self.clear_flags & !ACCOUNT_ALLOWED_FLAGS != 0 {
            return Err(format!(
                "account_set.clear_flags contains unsupported bits {:#010x}",
                self.clear_flags & !ACCOUNT_ALLOWED_FLAGS
            ));
        }
        if self.set_flags & self.clear_flags != 0 {
            return Err("account_set.set_flags and clear_flags must be disjoint".to_string());
        }
        if self.set_flags | self.clear_flags == 0 {
            return Err("account_set must set or clear at least one flag".to_string());
        }
        Ok(())
    }

    /// Flags after applying this change to `current`.
    pub fn apply_to(&self, current: u32) -> u32 {
        (current | self.set_flags) & !self.clear_flags
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "account={}\nset_flags={}\nclear_flags={}\n",
            self.account, self.set_flags, self.clear_flags
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetBurnOperation {
    /// Signed commitment to the AssetOrchard note this burn funds. Root-account
    /// chains always require it on an ingress burn; every other chain requires it
    /// from `orchard_deposit_binding_v1`. Absent on ordinary burns, so their
    /// serialized form and signing bytes are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchard_delivery: Option<String>,
    pub owner: String,
    pub issuer: String,
    pub asset_id: String,
    pub amount: u64,
}

impl AssetBurnOperation {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(digest) = &self.orchard_delivery {
            validate_lower_hex_len("asset_burn.orchard_delivery", digest, 96)?;
        }
        validate_text_field("asset_burn.owner", &self.owner)?;
        validate_text_field("asset_burn.issuer", &self.issuer)?;
        validate_lower_hex_len(
            "asset_burn.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err("asset_burn.amount must be nonzero".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "owner={}\nissuer={}\nasset_id={}\namount={}\n",
            self.owner, self.issuer, self.asset_id, self.amount
        )
        .into_bytes();
        if let Some(delivery) = &self.orchard_delivery {
            bytes.extend_from_slice(b"postfiat.account.orchard-delivery.v1\0");
            bytes.extend_from_slice(delivery.as_bytes());
        }
        bytes
    }
}

fn is_false_bool(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetClawbackOperation {
    pub owner: String,
    pub issuer: String,
    pub asset_id: String,
    pub amount: u64,
    /// Optional bounded list of open offers owned by `owner` selling `asset_id` to sweep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offer_ids: Vec<String>,
    /// Optional bounded list of open escrows owned by `owner` locking `asset_id` to sweep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escrow_ids: Vec<String>,
    /// When true, also sweep `owner`'s aggregated `(asset_id, owner)` bridge hold.
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub include_bridge_hold: bool,
    /// Exact outstanding versions covered by the issuing account's instruction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub owned_inputs: Vec<OwnedObjectRef>,
}

impl AssetClawbackOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("asset_clawback.owner", &self.owner)?;
        validate_text_field("asset_clawback.issuer", &self.issuer)?;
        if self.owner == self.issuer {
            return Err("asset_clawback.owner must differ from asset_clawback.issuer".to_string());
        }
        validate_lower_hex_len(
            "asset_clawback.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err("asset_clawback.amount must be nonzero".to_string());
        }
        let target_count = self
            .offer_ids
            .len()
            .saturating_add(self.escrow_ids.len())
            .saturating_add(self.owned_inputs.len())
            .saturating_add(usize::from(self.include_bridge_hold));
        if target_count > MAX_CLAWBACK_LOCKED_TARGETS {
            return Err(format!(
                "asset_clawback locked targets must not exceed {MAX_CLAWBACK_LOCKED_TARGETS}"
            ));
        }
        let mut seen_offers = BTreeSet::new();
        for offer_id in &self.offer_ids {
            validate_lower_hex_len("asset_clawback.offer_id", offer_id, OFFER_ID_HEX_LEN)?;
            if !seen_offers.insert(offer_id.as_str()) {
                return Err(format!("duplicate asset_clawback offer_id `{offer_id}`"));
            }
        }
        let mut seen_escrows = BTreeSet::new();
        for escrow_id in &self.escrow_ids {
            validate_lower_hex_len("asset_clawback.escrow_id", escrow_id, ESCROW_ID_HEX_LEN)?;
            if !seen_escrows.insert(escrow_id.as_str()) {
                return Err(format!("duplicate asset_clawback escrow_id `{escrow_id}`"));
            }
        }
        let mut seen_owned = BTreeSet::new();
        for input in &self.owned_inputs {
            validate_lower_hex_len("asset_clawback.owned_input", &input.id, 64)?;
            if input.version == 0 || !seen_owned.insert(&input.id) {
                return Err("invalid or repeated asset_clawback owned version".into());
            }
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "owner={}\nissuer={}\nasset_id={}\namount={}\n",
            self.owner, self.issuer, self.asset_id, self.amount
        )
        .into_bytes();
        if !self.offer_ids.is_empty() {
            bytes.extend_from_slice(format!("offer_ids={}\n", self.offer_ids.join(",")).as_bytes());
        }
        if !self.escrow_ids.is_empty() {
            bytes.extend_from_slice(
                format!("escrow_ids={}\n", self.escrow_ids.join(",")).as_bytes(),
            );
        }
        if self.include_bridge_hold {
            bytes.extend_from_slice(b"include_bridge_hold=true\n");
        }
        for input in &self.owned_inputs {
            bytes.extend_from_slice(
                format!("owned_input={}:{}\n", input.id, input.version).as_bytes(),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeHoldClaimOperation {
    pub recipient: String,
    pub asset_id: String,
    pub amount: u64,
}

impl BridgeHoldClaimOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("bridge_hold_claim.recipient", &self.recipient)?;
        validate_lower_hex_len(
            "bridge_hold_claim.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err("bridge_hold_claim.amount must be nonzero".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "recipient={}\nasset_id={}\namount={}\n",
            self.recipient, self.asset_id, self.amount
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeHoldReturnOperation {
    pub recipient: String,
    pub asset_id: String,
    pub amount: u64,
    /// `true` burns held units permanently; `false` returns units to issuer (decrements supply).
    #[serde(default)]
    pub burn: bool,
}

impl BridgeHoldReturnOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("bridge_hold_return.recipient", &self.recipient)?;
        validate_lower_hex_len(
            "bridge_hold_return.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err("bridge_hold_return.amount must be nonzero".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "recipient={}\nasset_id={}\namount={}\nburn={}\n",
            self.recipient, self.asset_id, self.amount, self.burn
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavAssetRegisterOperation {
    pub issuer: String,
    pub asset_id: String,
    pub reserve_operator: String,
    pub proof_profile: String,
    pub valuation_unit: String,
    pub redemption_account: String,
}

impl NavAssetRegisterOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_asset_register.issuer", &self.issuer)?;
        validate_lower_hex_len(
            "nav_asset_register.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_text_field(
            "nav_asset_register.reserve_operator",
            &self.reserve_operator,
        )?;
        validate_text_field("nav_asset_register.proof_profile", &self.proof_profile)?;
        validate_text_field("nav_asset_register.valuation_unit", &self.valuation_unit)?;
        validate_text_field(
            "nav_asset_register.redemption_account",
            &self.redemption_account,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "issuer={}\nasset_id={}\nreserve_operator={}\nproof_profile={}\nvaluation_unit={}\nredemption_account={}\n",
            self.issuer,
            self.asset_id,
            self.reserve_operator,
            self.proof_profile,
            self.valuation_unit,
            self.redemption_account
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavReserveSubmitOperation {
    pub issuer: String,
    pub submitter: String,
    pub asset_id: String,
    pub epoch: u64,
    pub nav_per_unit: u64,
    pub circulating_supply: u64,
    pub verified_net_assets: u64,
    pub proof_profile: String,
    pub source_root: String,
    pub attestor_root: String,
    pub reserve_packet_hash: String,
    /// For ledger-transparent profiles: on-ledger accounts whose native
    /// balances back this packet. Consensus verifies their sum equals
    /// verified_net_assets at execution time.
    #[serde(default)]
    pub reserve_accounts: Vec<String>,
    /// Groth16 proof calldata for sp1-groth16 profiles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sp1_proof_bytes: Vec<u8>,
    /// SP1 public-values blob committed by the Groth16 proof.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sp1_public_values: Vec<u8>,
    /// In genesis route order. Empty retains the historical wire and signing bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_provenance: Vec<NavSourceEvidenceV1>,
}

impl NavReserveSubmitOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_reserve_submit.issuer", &self.issuer)?;
        validate_text_field("nav_reserve_submit.submitter", &self.submitter)?;
        validate_lower_hex_len(
            "nav_reserve_submit.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.epoch == 0 {
            return Err("nav_reserve_submit.epoch must be nonzero".to_string());
        }
        if self.nav_per_unit == 0 {
            return Err("nav_reserve_submit.nav_per_unit must be nonzero".to_string());
        }
        validate_text_field("nav_reserve_submit.proof_profile", &self.proof_profile)?;
        validate_lower_hex_len("nav_reserve_submit.source_root", &self.source_root, 96)?;
        validate_lower_hex_len("nav_reserve_submit.attestor_root", &self.attestor_root, 96)?;
        validate_lower_hex_len(
            "nav_reserve_submit.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        nav_reserve_packet_id(&self.asset_id, self.epoch, &self.reserve_packet_hash)?;
        if self.reserve_accounts.len() > MAX_NAV_RESERVE_ACCOUNTS {
            return Err(format!(
                "nav_reserve_submit.reserve_accounts exceeds maximum of {MAX_NAV_RESERVE_ACCOUNTS}"
            ));
        }
        for account in &self.reserve_accounts {
            validate_text_field("nav_reserve_submit.reserve_accounts entry", account)?;
        }
        if self.sp1_proof_bytes.len() > DEFAULT_MAX_NAV_SP1_PROOF_BYTES as usize {
            return Err(format!(
                "nav_reserve_submit.sp1_proof_bytes exceeds maximum of {DEFAULT_MAX_NAV_SP1_PROOF_BYTES}"
            ));
        }
        if self.sp1_public_values.len() > DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES as usize {
            return Err(format!(
                "nav_reserve_submit.sp1_public_values exceeds maximum of {DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES}"
            ));
        }
        if self.source_provenance.len() > NAV_RESERVE_MAX_SOURCES_V1 as usize {
            return Err("too many NAV source statements".into());
        }
        for evidence in &self.source_provenance {
            evidence.validate()?;
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "issuer={}\nsubmitter={}\nasset_id={}\nepoch={}\nnav_per_unit={}\ncirculating_supply={}\nverified_net_assets={}\nproof_profile={}\nsource_root={}\nattestor_root={}\nreserve_packet_hash={}\nreserve_accounts={}\nsp1_proof_bytes={}\nsp1_public_values={}\n",
            self.issuer,
            self.submitter,
            self.asset_id,
            self.epoch,
            self.nav_per_unit,
            self.circulating_supply,
            self.verified_net_assets,
            self.proof_profile,
            self.source_root,
            self.attestor_root,
            self.reserve_packet_hash,
            self.reserve_accounts.join(","),
            bytes_to_lower_hex(&self.sp1_proof_bytes),
            bytes_to_lower_hex(&self.sp1_public_values),
        )
        .into_bytes();
        if !self.source_provenance.is_empty() {
            bytes.extend_from_slice(b"source_provenance_v1=");
            bytes.extend(serde_json::to_vec(&self.source_provenance).expect("NAV evidence"));
            bytes.push(b'\n');
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavReserveChallengeOperation {
    pub challenger: String,
    pub asset_id: String,
    pub epoch: u64,
    pub reserve_packet_hash: String,
    pub challenge_hash: String,
    /// Bond escrowed by the challenger; must meet the asset profile's
    /// min_challenge_bond. Resolved deterministically at finalization.
    #[serde(default)]
    pub bond: u64,
}

impl NavReserveChallengeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_reserve_challenge.challenger", &self.challenger)?;
        validate_lower_hex_len(
            "nav_reserve_challenge.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.epoch == 0 {
            return Err("nav_reserve_challenge.epoch must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "nav_reserve_challenge.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "nav_reserve_challenge.challenge_hash",
            &self.challenge_hash,
            96,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "challenger={}\nasset_id={}\nepoch={}\nreserve_packet_hash={}\nchallenge_hash={}\nbond={}\n",
            self.challenger,
            self.asset_id,
            self.epoch,
            self.reserve_packet_hash,
            self.challenge_hash,
            self.bond
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavEpochFinalizeOperation {
    pub issuer: String,
    pub asset_id: String,
    pub epoch: u64,
    pub reserve_packet_hash: String,
}

impl NavEpochFinalizeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_epoch_finalize.issuer", &self.issuer)?;
        validate_lower_hex_len(
            "nav_epoch_finalize.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.epoch == 0 {
            return Err("nav_epoch_finalize.epoch must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "nav_epoch_finalize.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "issuer={}\nasset_id={}\nepoch={}\nreserve_packet_hash={}\n",
            self.issuer, self.asset_id, self.epoch, self.reserve_packet_hash
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketOpsFinalizeOperation {
    pub issuer: String,
    pub asset_id: String,
    pub envelope_hash: String,
    pub envelope: MarketOpsEnvelope,
    pub policy_inputs: MarketOpsPolicyInputs,
}

impl MarketOpsFinalizeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("market_ops_finalize.issuer", &self.issuer)?;
        validate_lower_hex_len(
            "market_ops_finalize.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len("market_ops_finalize.envelope_hash", &self.envelope_hash, 96)?;
        self.envelope.validate_basic()?;
        self.policy_inputs.validate()?;
        if self.envelope.asset_id != market_ops_asset_id(&self.asset_id)? {
            return Err(
                "market_ops_finalize.envelope.asset_id must match operation asset_id".to_string(),
            );
        }
        if self.envelope_hash != bytes_to_lower_hex(&self.envelope.envelope_hash()) {
            return Err(
                "market_ops_finalize.envelope_hash must match envelope.envelope_hash".to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "issuer={}\nasset_id={}\nenvelope_hash={}\n",
            self.issuer, self.asset_id, self.envelope_hash
        )
        .into_bytes();
        append_market_ops_envelope_signing_bytes(&mut bytes, &self.envelope);
        append_market_ops_policy_inputs_signing_bytes(&mut bytes, &self.policy_inputs);
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketOpsPolicyRegisterOperation {
    pub issuer: String,
    pub asset_id: String,
    pub policy: MarketOpsPolicyRegistration,
}

impl MarketOpsPolicyRegisterOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("market_ops_policy_register.issuer", &self.issuer)?;
        validate_lower_hex_len(
            "market_ops_policy_register.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        self.policy.validate()?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes =
            format!("issuer={}\nasset_id={}\n", self.issuer, self.asset_id).into_bytes();
        append_market_ops_policy_registration_signing_bytes(&mut bytes, &self.policy);
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FxFixRegisterOperationV1 {
    pub operator: String,
    pub packet: FxFixPacketV1,
}

impl FxFixRegisterOperationV1 {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }
    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_signer_address(algorithm, "fx_fix_register_v1.operator", &self.operator)?;
        self.packet.validate_for_signer(algorithm)?;
        if self.packet.operator != self.operator {
            return Err("fx_fix_register_v1 operator must match packet operator".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\npacket_hash={}\n",
            self.operator, self.packet.packet_hash
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FxFixPauseOperationV1 {
    pub operator: String,
    pub fix_packet_hash: String,
    pub paused: bool,
}

impl FxFixPauseOperationV1 {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }
    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_signer_address(algorithm, "fx_fix_pause_v1.operator", &self.operator)?;
        validate_lower_hex_len(
            "fx_fix_pause_v1.fix_packet_hash",
            &self.fix_packet_hash,
            FX_FIX_PACKET_HASH_HEX_LEN,
        )
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\nfix_packet_hash={}\npaused={}\n",
            self.operator, self.fix_packet_hash, self.paused
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FxFixReservationCreateOperationV1 {
    pub operator: String,
    pub fix_packet_hash: String,
    pub action_binding_hash: String,
    pub base_atoms: u64,
    pub quote_atoms: u64,
    pub wallet_intent_hash: String,
    pub reservation_nonce: String,
    pub expires_at_height: u64,
}

impl FxFixReservationCreateOperationV1 {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }
    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_signer_address(
            algorithm,
            "fx_fix_reservation_create_v1.operator",
            &self.operator,
        )?;
        validate_lower_hex_len(
            "fx_fix_reservation_create_v1.fix_packet_hash",
            &self.fix_packet_hash,
            FX_FIX_PACKET_HASH_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "fx_fix_reservation_create_v1.action_binding_hash",
            &self.action_binding_hash,
            FX_FIX_ACTION_BINDING_HASH_HEX_LEN,
        )?;
        if self.base_atoms == 0 {
            return Err("fx_fix_reservation_create_v1.base_atoms must be nonzero".to_string());
        }
        if self.quote_atoms == 0 {
            return Err("fx_fix_reservation_create_v1.quote_atoms must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "fx_fix_reservation_create_v1.wallet_intent_hash",
            &self.wallet_intent_hash,
            FX_FIX_WALLET_INTENT_HASH_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "fx_fix_reservation_create_v1.reservation_nonce",
            &self.reservation_nonce,
            FX_FIX_RESERVATION_NONCE_HEX_LEN,
        )?;
        if self.expires_at_height == 0 {
            return Err(
                "fx_fix_reservation_create_v1.expires_at_height must be nonzero".to_string(),
            );
        }
        Ok(())
    }

    pub fn reservation_id(&self) -> Result<String, String> {
        fx_fix_reservation_id(
            &self.fix_packet_hash,
            &self.operator,
            &self.action_binding_hash,
            self.base_atoms,
            self.quote_atoms,
            &self.wallet_intent_hash,
            &self.reservation_nonce,
        )
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\nfix_packet_hash={}\naction_binding_hash={}\nbase_atoms={}\nquote_atoms={}\nwallet_intent_hash={}\nreservation_nonce={}\nexpires_at_height={}\n",
            self.operator,
            self.fix_packet_hash,
            self.action_binding_hash,
            self.base_atoms,
            self.quote_atoms,
            self.wallet_intent_hash,
            self.reservation_nonce,
            self.expires_at_height,
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FxFixReservationReleaseOperationV1 {
    pub operator: String,
    pub reservation_id: String,
}

impl FxFixReservationReleaseOperationV1 {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }
    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_signer_address(
            algorithm,
            "fx_fix_reservation_release_v1.operator",
            &self.operator,
        )?;
        validate_lower_hex_len(
            "fx_fix_reservation_release_v1.reservation_id",
            &self.reservation_id,
            FX_FIX_RESERVATION_ID_HEX_LEN,
        )
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\nreservation_id={}\n",
            self.operator, self.reservation_id
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavMintAtNavOperation {
    pub issuer: String,
    pub to: String,
    pub asset_id: String,
    pub amount: u64,
    pub epoch: u64,
    pub reserve_packet_hash: String,
    #[serde(default)]
    pub settlement_asset_id: String,
    #[serde(default)]
    pub settlement_bucket_id: String,
    #[serde(default)]
    pub settlement_allocation_id: String,
    #[serde(default)]
    pub settlement_amount_atoms: u64,
}

impl NavMintAtNavOperation {
    pub fn has_vault_bridge_settlement(&self) -> bool {
        !self.settlement_asset_id.is_empty()
            || !self.settlement_bucket_id.is_empty()
            || !self.settlement_allocation_id.is_empty()
            || self.settlement_amount_atoms != 0
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_mint_at_nav.issuer", &self.issuer)?;
        validate_text_field("nav_mint_at_nav.to", &self.to)?;
        if self.issuer == self.to {
            return Err("nav_mint_at_nav.to must differ from issuer".to_string());
        }
        validate_lower_hex_len(
            "nav_mint_at_nav.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err("nav_mint_at_nav.amount must be nonzero".to_string());
        }
        if self.epoch == 0 {
            return Err("nav_mint_at_nav.epoch must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "nav_mint_at_nav.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        if self.has_vault_bridge_settlement() {
            validate_lower_hex_len(
                "nav_mint_at_nav.settlement_asset_id",
                &self.settlement_asset_id,
                ISSUED_ASSET_ID_HEX_LEN,
            )?;
            if self.settlement_asset_id == self.asset_id {
                return Err(
                    "nav_mint_at_nav.settlement_asset_id must differ from asset_id".to_string(),
                );
            }
            validate_lower_hex_len(
                "nav_mint_at_nav.settlement_bucket_id",
                &self.settlement_bucket_id,
                VAULT_BRIDGE_BUCKET_ID_HEX_LEN,
            )?;
            validate_lower_hex_len(
                "nav_mint_at_nav.settlement_allocation_id",
                &self.settlement_allocation_id,
                VAULT_BRIDGE_ALLOCATION_ID_HEX_LEN,
            )?;
            if self.settlement_amount_atoms == 0 {
                return Err("nav_mint_at_nav.settlement_amount_atoms must be nonzero when settlement is present".to_string());
            }
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "issuer={}\nto={}\nasset_id={}\namount={}\nepoch={}\nreserve_packet_hash={}\n",
            self.issuer, self.to, self.asset_id, self.amount, self.epoch, self.reserve_packet_hash
        )
        .into_bytes();
        if self.has_vault_bridge_settlement() {
            bytes.extend_from_slice(
                format!(
                    "settlement_asset_id={}\nsettlement_bucket_id={}\nsettlement_allocation_id={}\nsettlement_amount_atoms={}\n",
                    self.settlement_asset_id,
                    self.settlement_bucket_id,
                    self.settlement_allocation_id,
                    self.settlement_amount_atoms
                )
                .as_bytes(),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavRedeemAtNavOperation {
    pub owner: String,
    pub issuer: String,
    pub asset_id: String,
    pub amount: u64,
    pub epoch: u64,
    pub reserve_packet_hash: String,
}

impl NavRedeemAtNavOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_redeem_at_nav.owner", &self.owner)?;
        validate_text_field("nav_redeem_at_nav.issuer", &self.issuer)?;
        if self.owner == self.issuer {
            return Err("nav_redeem_at_nav.owner must differ from issuer".to_string());
        }
        validate_lower_hex_len(
            "nav_redeem_at_nav.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err("nav_redeem_at_nav.amount must be nonzero".to_string());
        }
        if self.epoch == 0 {
            return Err("nav_redeem_at_nav.epoch must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "nav_redeem_at_nav.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "owner={}\nissuer={}\nasset_id={}\namount={}\nepoch={}\nreserve_packet_hash={}\n",
            self.owner,
            self.issuer,
            self.asset_id,
            self.amount,
            self.epoch,
            self.reserve_packet_hash
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavHaltOperation {
    pub issuer: String,
    pub asset_id: String,
    pub halted: bool,
    pub reason: String,
}

impl NavHaltOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_halt.issuer", &self.issuer)?;
        validate_lower_hex_len("nav_halt.asset_id", &self.asset_id, ISSUED_ASSET_ID_HEX_LEN)?;
        validate_optional_text_field("nav_halt.reason", &self.reason, 128)?;
        if self.halted && self.reason.is_empty() {
            return Err("nav_halt.reason must be nonempty when halting".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "issuer={}\nasset_id={}\nhalted={}\nreason={}\n",
            self.issuer, self.asset_id, self.halted, self.reason
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavProfileRegisterOperation {
    pub registrant: String,
    pub verifier_kind: String,
    #[serde(default)]
    pub source_class: String,
    #[serde(default)]
    pub max_snapshot_age_blocks: u64,
    #[serde(default)]
    pub challenge_window_blocks: u64,
    #[serde(default)]
    pub max_epoch_gap_blocks: u64,
    #[serde(default)]
    pub settle_deadline_blocks: u64,
    #[serde(default)]
    pub min_challenge_bond: u64,
    #[serde(default)]
    pub min_attestations: u64,
    #[serde(default)]
    pub tolerance_bp: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub bridge_observer_min_confirmations: u64,
    #[serde(default)]
    pub valuation_policy_hash: String,
    /// Exact governed vault-route profile hash. This remains separate from
    /// the verifier-specific valuation policy committed by SP1 public values.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vault_bridge_route_policy_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sp1_program_vkey: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sp1_proof_encoding: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub max_proof_bytes: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub max_public_values_bytes: u64,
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
}

impl NavProfileRegisterOperation {
    pub fn effective_source_class(&self) -> &str {
        if self.source_class.is_empty() {
            NAV_PROFILE_SOURCE_CLASS_LEDGER
        } else {
            &self.source_class
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_profile_register.registrant", &self.registrant)?;
        self.to_profile().map(|_| ())
    }

    /// Derive the exact immutable profile that consensus will register.
    ///
    /// Public tooling uses this helper so profile IDs cannot drift from the
    /// execution path through a second implementation of the profile preimage.
    pub fn to_profile(&self) -> Result<NavProofProfile, String> {
        validate_text_field("nav_profile_register.registrant", &self.registrant)?;
        let constructor_verifier_kind =
            if self.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1 {
                NAV_PROFILE_VERIFIER_SP1_GROTH16
            } else {
                self.verifier_kind.as_str()
            };
        let mut profile = NavProofProfile::new_with_bridge_observer_min_confirmations(
            &self.registrant,
            constructor_verifier_kind,
            self.effective_source_class(),
            self.max_snapshot_age_blocks,
            self.challenge_window_blocks,
            self.max_epoch_gap_blocks,
            self.settle_deadline_blocks,
            self.min_challenge_bond,
            self.min_attestations,
            self.tolerance_bp,
            self.bridge_observer_min_confirmations,
            &self.valuation_policy_hash,
            &self.sp1_program_vkey,
            &self.sp1_proof_encoding,
            self.max_proof_bytes,
            self.max_public_values_bytes,
        )?;
        if !self.vault_bridge_route_policy_hash.is_empty() {
            profile = profile
                .with_vault_bridge_route_policy_hash(self.vault_bridge_route_policy_hash.clone())?;
        }
        if !self.public_values_schema.is_empty()
            || !self.source_manifest_hash.is_empty()
            || !self.valuation_unit_id.is_empty()
            || self.max_observation_span_blocks != 0
            || self.allow_controlled_sources
        {
            profile = profile.with_nav_reserve_bindings(
                self.public_values_schema.clone(),
                self.source_manifest_hash.clone(),
                self.valuation_unit_id.clone(),
                self.max_observation_span_blocks,
                self.allow_controlled_sources,
            )?;
        }
        Ok(profile)
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "registrant={}\nverifier_kind={}\nsource_class={}\nmax_snapshot_age_blocks={}\nchallenge_window_blocks={}\nmax_epoch_gap_blocks={}\nsettle_deadline_blocks={}\nmin_challenge_bond={}\nmin_attestations={}\ntolerance_bp={}\nvaluation_policy_hash={}\n",
            self.registrant,
            self.verifier_kind,
            self.source_class,
            self.max_snapshot_age_blocks,
            self.challenge_window_blocks,
            self.max_epoch_gap_blocks,
            self.settle_deadline_blocks,
            self.min_challenge_bond,
            self.min_attestations,
            self.tolerance_bp,
            self.valuation_policy_hash,
        );
        if self.bridge_observer_min_confirmations != 0 {
            out.push_str(&format!(
                "bridge_observer_min_confirmations={}\n",
                self.bridge_observer_min_confirmations
            ));
        }
        if !self.vault_bridge_route_policy_hash.is_empty() {
            out.push_str(&format!(
                "vault_bridge_route_policy_hash={}\n",
                self.vault_bridge_route_policy_hash
            ));
        }
        if !self.sp1_program_vkey.is_empty() {
            out.push_str(&format!("sp1_program_vkey={}\n", self.sp1_program_vkey));
        }
        if !self.sp1_proof_encoding.is_empty() {
            out.push_str(&format!("sp1_proof_encoding={}\n", self.sp1_proof_encoding));
        }
        if self.max_proof_bytes != 0 {
            out.push_str(&format!("max_proof_bytes={}\n", self.max_proof_bytes));
        }
        if self.max_public_values_bytes != 0 {
            out.push_str(&format!(
                "max_public_values_bytes={}\n",
                self.max_public_values_bytes
            ));
        }
        if !self.public_values_schema.is_empty() {
            out.push_str(&format!(
                "public_values_schema={}\n",
                self.public_values_schema
            ));
        }
        if !self.source_manifest_hash.is_empty() {
            out.push_str(&format!(
                "source_manifest_hash={}\n",
                self.source_manifest_hash
            ));
        }
        if !self.valuation_unit_id.is_empty() {
            out.push_str(&format!("valuation_unit_id={}\n", self.valuation_unit_id));
        }
        if self.max_observation_span_blocks != 0 {
            out.push_str(&format!(
                "max_observation_span_blocks={}\n",
                self.max_observation_span_blocks
            ));
        }
        if self.allow_controlled_sources {
            out.push_str("allow_controlled_sources=true\n");
        }
        out.into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavAttestorRegisterOperation {
    pub attestor: String,
    pub domain: String,
    #[serde(default)]
    pub bond: u64,
}

impl NavAttestorRegisterOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_attestor_register.attestor", &self.attestor)?;
        validate_text_field("nav_attestor_register.domain", &self.domain)?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "attestor={}\ndomain={}\nbond={}\n",
            self.attestor, self.domain, self.bond
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavReserveAttestOperation {
    pub attestor: String,
    pub asset_id: String,
    pub epoch: u64,
    pub reserve_packet_hash: String,
    pub pass: bool,
    pub observation_root: String,
}

impl NavReserveAttestOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_reserve_attest.attestor", &self.attestor)?;
        validate_lower_hex_len(
            "nav_reserve_attest.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.epoch == 0 {
            return Err("nav_reserve_attest.epoch must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "nav_reserve_attest.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "nav_reserve_attest.observation_root",
            &self.observation_root,
            96,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "attestor={}\nasset_id={}\nepoch={}\nreserve_packet_hash={}\npass={}\nobservation_root={}\n",
            self.attestor,
            self.asset_id,
            self.epoch,
            self.reserve_packet_hash,
            self.pass,
            self.observation_root
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavRedeemSettleOperation {
    pub issuer: String,
    pub asset_id: String,
    pub redemption_id: String,
    pub settlement_receipt_hash: String,
    #[serde(default)]
    pub settlement_asset_id: String,
    #[serde(default)]
    pub settlement_bucket_id: String,
    #[serde(default)]
    pub settlement_allocation_id: String,
    #[serde(default)]
    pub settlement_amount_atoms: u64,
}

impl NavRedeemSettleOperation {
    pub fn has_vault_bridge_settlement(&self) -> bool {
        !self.settlement_asset_id.is_empty()
            || !self.settlement_bucket_id.is_empty()
            || !self.settlement_allocation_id.is_empty()
            || self.settlement_amount_atoms != 0
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nav_redeem_settle.issuer", &self.issuer)?;
        validate_lower_hex_len(
            "nav_redeem_settle.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "nav_redeem_settle.redemption_id",
            &self.redemption_id,
            NAV_REDEMPTION_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "nav_redeem_settle.settlement_receipt_hash",
            &self.settlement_receipt_hash,
            96,
        )?;
        if self.has_vault_bridge_settlement() {
            validate_lower_hex_len(
                "nav_redeem_settle.settlement_asset_id",
                &self.settlement_asset_id,
                ISSUED_ASSET_ID_HEX_LEN,
            )?;
            if self.settlement_asset_id == self.asset_id {
                return Err(
                    "nav_redeem_settle.settlement_asset_id must differ from asset_id".to_string(),
                );
            }
            validate_lower_hex_len(
                "nav_redeem_settle.settlement_bucket_id",
                &self.settlement_bucket_id,
                VAULT_BRIDGE_BUCKET_ID_HEX_LEN,
            )?;
            validate_lower_hex_len(
                "nav_redeem_settle.settlement_allocation_id",
                &self.settlement_allocation_id,
                VAULT_BRIDGE_ALLOCATION_ID_HEX_LEN,
            )?;
            if self.settlement_amount_atoms == 0 {
                return Err("nav_redeem_settle.settlement_amount_atoms must be nonzero when settlement is present".to_string());
            }
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "issuer={}\nasset_id={}\nredemption_id={}\nsettlement_receipt_hash={}\n",
            self.issuer, self.asset_id, self.redemption_id, self.settlement_receipt_hash
        )
        .into_bytes();
        if self.has_vault_bridge_settlement() {
            bytes.extend_from_slice(
                format!(
                    "settlement_asset_id={}\nsettlement_bucket_id={}\nsettlement_allocation_id={}\nsettlement_amount_atoms={}\n",
                    self.settlement_asset_id,
                    self.settlement_bucket_id,
                    self.settlement_allocation_id,
                    self.settlement_amount_atoms
                )
                .as_bytes(),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeDepositProposeOperation {
    pub proposer: String,
    pub asset_id: String,
    pub evidence_root: String,
    pub evidence: VaultBridgeDepositEvidence,
    pub policy_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_proof_kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_proof_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_public_values_hash: String,
    /// Actual Groth16 proof for proof-native route kinds. Legacy observer and
    /// hash-only route epochs leave this empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_proof_bytes: Vec<u8>,
    /// Canonical public values committed by `source_proof_bytes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_public_values: Vec<u8>,
    pub expires_at_height: u64,
}

impl VaultBridgeDepositProposeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_deposit_propose.proposer", &self.proposer)?;
        validate_lower_hex_len(
            "vault_bridge_deposit_propose.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_propose.evidence_root",
            &self.evidence_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        self.evidence.validate()?;
        validate_vault_bridge_policy_hash(
            "vault_bridge_deposit_propose.policy_hash",
            &self.policy_hash,
        )?;
        validate_vault_bridge_deposit_source_proof_fields(
            "vault_bridge_deposit_propose",
            &self.source_proof_kind,
            &self.source_proof_hash,
            &self.source_public_values_hash,
        )?;
        if self.source_proof_bytes.len() > DEFAULT_MAX_NAV_SP1_PROOF_BYTES as usize {
            return Err(format!(
                "vault_bridge_deposit_propose.source_proof_bytes exceeds maximum of {DEFAULT_MAX_NAV_SP1_PROOF_BYTES}"
            ));
        }
        if self.source_public_values.len() > DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES as usize {
            return Err(format!(
                "vault_bridge_deposit_propose.source_public_values exceeds maximum of {DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES}"
            ));
        }
        let proof_native = matches!(
            self.source_proof_kind.as_str(),
            NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1
                | NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1
                | SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1
                | NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1
        );
        if proof_native
            && (self.source_proof_bytes.is_empty() || self.source_public_values.is_empty())
        {
            return Err(
                "proof-native vault bridge deposit requires proof bytes and public values"
                    .to_string(),
            );
        }
        if !proof_native
            && (!self.source_proof_bytes.is_empty() || !self.source_public_values.is_empty())
        {
            return Err(
                "proof bytes are only valid for the proof-native vault bridge verifier".to_string(),
            );
        }
        if self.expires_at_height == 0 {
            return Err(
                "vault_bridge_deposit_propose.expires_at_height must be nonzero".to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "proposer={}\nasset_id={}\nevidence_root={}\npolicy_hash={}\nsource_proof_kind={}\nsource_proof_hash={}\nsource_public_values_hash={}\nexpires_at_height={}\n",
            self.proposer,
            self.asset_id,
            self.evidence_root,
            self.policy_hash,
            self.source_proof_kind,
            self.source_proof_hash,
            self.source_public_values_hash,
            self.expires_at_height
        )
        .into_bytes();
        self.evidence.append_signing_bytes(&mut bytes, "evidence");
        if !self.source_proof_bytes.is_empty() || !self.source_public_values.is_empty() {
            bytes.extend_from_slice(
                format!(
                    "source_proof_bytes={}\nsource_public_values={}\n",
                    bytes_to_lower_hex(&self.source_proof_bytes),
                    bytes_to_lower_hex(&self.source_public_values),
                )
                .as_bytes(),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArcHeaderSyncOperation {
    pub submitter: String,
    pub policy_hash: String,
    pub route_epoch: u64,
    pub proof: Vec<u8>,
    pub public_values: Vec<u8>,
}

impl ArcHeaderSyncOperation {
    fn validate(&self) -> Result<(), String> {
        validate_text_field("arc_header_sync.submitter", &self.submitter)?;
        validate_vault_bridge_policy_hash("arc_header_sync.policy_hash", &self.policy_hash)?;
        if self.route_epoch == 0
            || self.proof.is_empty()
            || self.proof.len() > DEFAULT_MAX_NAV_SP1_PROOF_BYTES as usize
        {
            return Err("invalid Arc header sync epoch or proof size".into());
        }
        ArcHeaderSyncV1::decode(&self.public_values).map(|_| ())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArcDepositCancelOperation {
    pub submitter: String,
    pub asset_id: String,
    pub evidence_root: String,
    /// A notice supplies the deposit preimage, never authority to mint.
    /// Omitting it retains the historical signing bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unadmitted: Option<Box<VaultBridgeDepositEvidence>>,
}

impl ArcDepositCancelOperation {
    fn validate(&self) -> Result<(), String> {
        validate_text_field("arc_deposit_cancel.submitter", &self.submitter)?;
        validate_lower_hex_len(
            "arc_deposit_cancel.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if let Some(evidence) = &self.unadmitted {
            if evidence.route_binding.is_empty()
                || vault_bridge_deposit_evidence_root(evidence)? != self.evidence_root
            {
                return Err("invalid Arc exclusion notice".into());
            }
        }
        validate_lower_hex_len(
            "arc_deposit_cancel.evidence_root",
            &self.evidence_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeDepositChallengeOperation {
    pub challenger: String,
    pub asset_id: String,
    pub evidence_root: String,
    pub challenge_hash: String,
    pub bond: u64,
}

impl VaultBridgeDepositChallengeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field(
            "vault_bridge_deposit_challenge.challenger",
            &self.challenger,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_challenge.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_challenge.evidence_root",
            &self.evidence_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_challenge.challenge_hash",
            &self.challenge_hash,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "challenger={}\nasset_id={}\nevidence_root={}\nchallenge_hash={}\nbond={}\n",
            self.challenger, self.asset_id, self.evidence_root, self.challenge_hash, self.bond
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeDepositAttestOperation {
    pub attestor: String,
    pub asset_id: String,
    pub evidence_root: String,
    pub pass: bool,
    pub observation_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation: Option<VaultBridgeDepositObservation>,
}

impl VaultBridgeDepositAttestOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_deposit_attest.attestor", &self.attestor)?;
        validate_lower_hex_len(
            "vault_bridge_deposit_attest.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_attest.evidence_root",
            &self.evidence_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_attest.observation_root",
            &self.observation_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        if let Some(observation) = &self.observation {
            observation.validate()?;
            let expected_root = vault_bridge_deposit_observation_root(observation)?;
            if self.observation_root != expected_root {
                return Err(
                    "vault_bridge_deposit_attest.observation_root does not match observation"
                        .to_string(),
                );
            }
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "attestor={}\nasset_id={}\nevidence_root={}\npass={}\nobservation_root={}\n",
            self.attestor, self.asset_id, self.evidence_root, self.pass, self.observation_root
        )
        .into_bytes();
        if let Some(observation) = &self.observation {
            observation.append_signing_bytes(&mut bytes, "observation");
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeDepositFinalizeOperation {
    pub finalizer: String,
    pub asset_id: String,
    pub evidence_root: String,
}

impl VaultBridgeDepositFinalizeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_deposit_finalize.finalizer", &self.finalizer)?;
        validate_lower_hex_len(
            "vault_bridge_deposit_finalize.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_finalize.evidence_root",
            &self.evidence_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "finalizer={}\nasset_id={}\nevidence_root={}\n",
            self.finalizer, self.asset_id, self.evidence_root
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeFastIngressLifecycleOperation {
    pub operator: String,
    pub asset_id: String,
    pub route_profile_hash: String,
    pub source_assertion_id: String,
    pub source_proof_kind: String,
    pub source_proof_hash: String,
    pub source_public_values_hash: String,
    pub source_proof_bytes: Vec<u8>,
    pub source_public_values: Vec<u8>,
}

impl VaultBridgeFastIngressLifecycleOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("fast_ingress_lifecycle.operator", &self.operator)?;
        validate_lower_hex_len(
            "fast_ingress_lifecycle.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_vault_bridge_policy_hash(
            "fast_ingress_lifecycle.route_profile_hash",
            &self.route_profile_hash,
        )?;
        validate_lower_hex_len(
            "fast_ingress_lifecycle.source_assertion_id",
            &self.source_assertion_id,
            64,
        )?;
        validate_vault_bridge_deposit_source_proof_fields(
            "fast_ingress_lifecycle",
            &self.source_proof_kind,
            &self.source_proof_hash,
            &self.source_public_values_hash,
        )?;
        if self.source_proof_kind != NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1
            || self.source_proof_bytes.is_empty()
            || self.source_public_values.is_empty()
            || self.source_proof_bytes.len() > DEFAULT_MAX_NAV_SP1_PROOF_BYTES as usize
            || self.source_public_values.len() > DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES as usize
        {
            return Err("fast-ingress lifecycle requires a bounded bonded SP1 proof".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\nasset_id={}\nroute_profile_hash={}\nsource_assertion_id={}\nsource_proof_kind={}\nsource_proof_hash={}\nsource_public_values_hash={}\nsource_proof_bytes={}\nsource_public_values={}\n",
            self.operator,
            self.asset_id,
            self.route_profile_hash,
            self.source_assertion_id,
            self.source_proof_kind,
            self.source_proof_hash,
            self.source_public_values_hash,
            bytes_to_lower_hex(&self.source_proof_bytes),
            bytes_to_lower_hex(&self.source_public_values),
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeDepositClaimOperation {
    pub claimer: String,
    pub asset_id: String,
    pub evidence_root: String,
    pub policy_hash: String,
    /// Required by source-series claims. Zero is retained only for historical
    /// replay; the route binding proves the supplied epoch exactly.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub route_epoch: u32,
    pub recipient: String,
    pub amount_atoms: u64,
}

impl VaultBridgeDepositClaimOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_deposit_claim.claimer", &self.claimer)?;
        validate_lower_hex_len(
            "vault_bridge_deposit_claim.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_deposit_claim.evidence_root",
            &self.evidence_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_vault_bridge_policy_hash(
            "vault_bridge_deposit_claim.policy_hash",
            &self.policy_hash,
        )?;
        validate_text_field("vault_bridge_deposit_claim.recipient", &self.recipient)?;
        if self.amount_atoms == 0 {
            return Err("vault_bridge_deposit_claim.amount_atoms must be nonzero".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "claimer={}\nasset_id={}\nevidence_root={}\npolicy_hash={}\nrecipient={}\namount_atoms={}\n",
            self.claimer,
            self.asset_id,
            self.evidence_root,
            self.policy_hash,
            self.recipient,
            self.amount_atoms
        )
        .into_bytes();
        // Preserve byte-identical historical signing payloads. New
        // source-series claims bind the route epoch explicitly.
        if self.route_epoch != 0 {
            bytes.extend_from_slice(format!("route_epoch={}\n", self.route_epoch).as_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeReceiptSubmitOperation {
    pub operator: String,
    pub asset_id: String,
    pub source_domain: String,
    pub source_asset: String,
    pub claim_type: String,
    pub amount_atoms: u64,
    pub source_tx_or_attestation: String,
    pub finality_ref: String,
    pub vault_id: String,
    pub policy_hash: String,
    pub expires_at_height: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_deposit_evidence: Option<VaultBridgeDepositEvidence>,
}

impl VaultBridgeReceiptSubmitOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_receipt_submit.operator", &self.operator)?;
        validate_lower_hex_len(
            "vault_bridge_receipt_submit.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_text_field(
            "vault_bridge_receipt_submit.source_domain",
            &self.source_domain,
        )?;
        validate_text_field(
            "vault_bridge_receipt_submit.source_asset",
            &self.source_asset,
        )?;
        validate_text_field("vault_bridge_receipt_submit.claim_type", &self.claim_type)?;
        if self.amount_atoms == 0 {
            return Err("vault_bridge_receipt_submit.amount_atoms must be nonzero".to_string());
        }
        validate_text_field(
            "vault_bridge_receipt_submit.source_tx_or_attestation",
            &self.source_tx_or_attestation,
        )?;
        validate_text_field(
            "vault_bridge_receipt_submit.finality_ref",
            &self.finality_ref,
        )?;
        validate_text_field("vault_bridge_receipt_submit.vault_id", &self.vault_id)?;
        validate_vault_bridge_policy_hash(
            "vault_bridge_receipt_submit.policy_hash",
            &self.policy_hash,
        )?;
        validate_vault_bridge_receipt_bridge_deposit_fields(
            &self.claim_type,
            &self.source_domain,
            &self.source_asset,
            self.amount_atoms,
            &self.source_tx_or_attestation,
            &self.finality_ref,
            &self.vault_id,
            self.bridge_deposit_evidence.as_ref(),
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "operator={}\nasset_id={}\nsource_domain_bytes={}\nsource_domain={}\nsource_asset={}\nclaim_type={}\namount_atoms={}\nsource_tx_or_attestation_bytes={}\nsource_tx_or_attestation={}\nfinality_ref_bytes={}\nfinality_ref={}\nvault_id={}\npolicy_hash={}\nexpires_at_height={}\n",
            self.operator,
            self.asset_id,
            self.source_domain.len(),
            self.source_domain,
            self.source_asset,
            self.claim_type,
            self.amount_atoms,
            self.source_tx_or_attestation.len(),
            self.source_tx_or_attestation,
            self.finality_ref.len(),
            self.finality_ref,
            self.vault_id,
            self.policy_hash,
            self.expires_at_height
        )
        .into_bytes();
        bytes.extend_from_slice(
            format!(
                "bridge_deposit_evidence_present={}\n",
                self.bridge_deposit_evidence.is_some()
            )
            .as_bytes(),
        );
        if let Some(evidence) = &self.bridge_deposit_evidence {
            evidence.append_signing_bytes(&mut bytes, "bridge_deposit_evidence");
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeReceiptCountOperation {
    pub operator: String,
    pub asset_id: String,
    pub receipt_id: String,
    pub haircut_bps: u64,
    pub counted_value_atoms: u64,
    pub evidence_root: String,
    pub policy_hash: String,
}

impl VaultBridgeReceiptCountOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_receipt_count.operator", &self.operator)?;
        validate_lower_hex_len(
            "vault_bridge_receipt_count.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_receipt_count.receipt_id",
            &self.receipt_id,
            VAULT_BRIDGE_RECEIPT_ID_HEX_LEN,
        )?;
        if self.haircut_bps > 10_000 {
            return Err("vault_bridge_receipt_count.haircut_bps exceeds 10000".to_string());
        }
        validate_lower_hex_len(
            "vault_bridge_receipt_count.evidence_root",
            &self.evidence_root,
            96,
        )?;
        validate_vault_bridge_policy_hash(
            "vault_bridge_receipt_count.policy_hash",
            &self.policy_hash,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\nasset_id={}\nreceipt_id={}\nhaircut_bps={}\ncounted_value_atoms={}\nevidence_root={}\npolicy_hash={}\n",
            self.operator,
            self.asset_id,
            self.receipt_id,
            self.haircut_bps,
            self.counted_value_atoms,
            self.evidence_root,
            self.policy_hash
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeMintFromReceiptsOperation {
    pub issuer: String,
    pub to: String,
    pub asset_id: String,
    pub bucket_id: String,
    pub amount_atoms: u64,
    pub receipt_ids: Vec<String>,
    pub epoch: u64,
    pub reserve_packet_hash: String,
}

impl VaultBridgeMintFromReceiptsOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_mint_from_receipts.issuer", &self.issuer)?;
        validate_text_field("vault_bridge_mint_from_receipts.to", &self.to)?;
        if self.issuer == self.to {
            return Err("vault_bridge_mint_from_receipts.to must differ from issuer".to_string());
        }
        validate_lower_hex_len(
            "vault_bridge_mint_from_receipts.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_mint_from_receipts.bucket_id",
            &self.bucket_id,
            VAULT_BRIDGE_BUCKET_ID_HEX_LEN,
        )?;
        if self.amount_atoms == 0 {
            return Err("vault_bridge_mint_from_receipts.amount_atoms must be nonzero".to_string());
        }
        if self.receipt_ids.is_empty() {
            return Err("vault_bridge_mint_from_receipts.receipt_ids must be nonempty".to_string());
        }
        if self.receipt_ids.len() > MAX_VAULT_BRIDGE_MINT_RECEIPTS {
            return Err(format!(
                "vault_bridge_mint_from_receipts.receipt_ids exceeds maximum of {MAX_VAULT_BRIDGE_MINT_RECEIPTS}"
            ));
        }
        for receipt_id in &self.receipt_ids {
            validate_lower_hex_len(
                "vault_bridge_mint_from_receipts.receipt_id",
                receipt_id,
                VAULT_BRIDGE_RECEIPT_ID_HEX_LEN,
            )?;
        }
        if self.epoch == 0 {
            return Err("vault_bridge_mint_from_receipts.epoch must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "vault_bridge_mint_from_receipts.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "issuer={}\nto={}\nasset_id={}\nbucket_id={}\namount_atoms={}\nreceipt_count={}\nepoch={}\nreserve_packet_hash={}\n",
            self.issuer,
            self.to,
            self.asset_id,
            self.bucket_id,
            self.amount_atoms,
            self.receipt_ids.len(),
            self.epoch,
            self.reserve_packet_hash
        )
        .into_bytes();
        for (index, receipt_id) in self.receipt_ids.iter().enumerate() {
            bytes.extend_from_slice(format!("receipt[{index}]={receipt_id}\n").as_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeBurnToRedeemOperation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub venue: Option<VenueAdmission>,
    pub owner: String,
    pub issuer: String,
    pub asset_id: String,
    pub bucket_id: String,
    pub amount_atoms: u64,
    pub epoch: u64,
    pub reserve_packet_hash: String,
    pub destination_ref: String,
}

impl VaultBridgeBurnToRedeemOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_burn_to_redeem.owner", &self.owner)?;
        validate_text_field("vault_bridge_burn_to_redeem.issuer", &self.issuer)?;
        if self.owner == self.issuer {
            return Err("vault_bridge_burn_to_redeem.owner must differ from issuer".to_string());
        }
        validate_lower_hex_len(
            "vault_bridge_burn_to_redeem.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_burn_to_redeem.bucket_id",
            &self.bucket_id,
            VAULT_BRIDGE_BUCKET_ID_HEX_LEN,
        )?;
        if self.amount_atoms == 0 {
            return Err("vault_bridge_burn_to_redeem.amount_atoms must be nonzero".to_string());
        }
        if self.epoch == 0 {
            return Err("vault_bridge_burn_to_redeem.epoch must be nonzero".to_string());
        }
        validate_lower_hex_len(
            "vault_bridge_burn_to_redeem.reserve_packet_hash",
            &self.reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        validate_text_field(
            "vault_bridge_burn_to_redeem.destination_ref",
            &self.destination_ref,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "owner={}\nissuer={}\nasset_id={}\nbucket_id={}\namount_atoms={}\nepoch={}\nreserve_packet_hash={}\ndestination_ref_bytes={}\ndestination_ref={}\n",
            self.owner,
            self.issuer,
            self.asset_id,
            self.bucket_id,
            self.amount_atoms,
            self.epoch,
            self.reserve_packet_hash,
            self.destination_ref.len(),
            self.destination_ref,
        )
        .into_bytes();
        if let Some(admission) = &self.venue {
            bytes.extend(serde_json::to_vec(admission).expect("venue fields"));
            bytes.push(b'\n');
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeRedeemSettleOperation {
    pub issuer_or_redemption_account: String,
    pub asset_id: String,
    pub redemption_id: String,
    pub settlement_receipt_hash: String,
    pub settled_atoms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub withdrawal_observations: Vec<VaultBridgeWithdrawalExecutionAttestation>,
}

impl VaultBridgeRedeemSettleOperation {
    pub fn account_observer_work(&self) -> u64 {
        self.withdrawal_observations
            .iter()
            .map(|a| {
                a.account_grant.as_ref().map_or(
                    if a.observer_scheme.is_some() {
                        root_accounts::ROOT_VERIFY_FEE
                    } else {
                        1
                    },
                    |g| {
                        root_accounts::ROOT_VERIFY_FEE
                            + root_accounts::approval_work(g.authority.everyday_approval.as_deref())
                    },
                )
            })
            .sum()
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }

    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_text_field(
            "vault_bridge_redeem_settle.issuer_or_redemption_account",
            &self.issuer_or_redemption_account,
        )?;
        validate_lower_hex_len(
            "vault_bridge_redeem_settle.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_redeem_settle.redemption_id",
            &self.redemption_id,
            VAULT_BRIDGE_REDEMPTION_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_redeem_settle.settlement_receipt_hash",
            &self.settlement_receipt_hash,
            96,
        )?;
        if self.settled_atoms == 0 {
            return Err("vault_bridge_redeem_settle.settled_atoms must be nonzero".to_string());
        }
        if self.withdrawal_observations.len() > MAX_NAV_ATTESTATIONS_PER_PACKET {
            return Err(format!(
                "vault_bridge_redeem_settle.withdrawal_observations exceeds maximum of {MAX_NAV_ATTESTATIONS_PER_PACKET}"
            ));
        }
        let mut attestors = BTreeSet::new();
        for attestation in &self.withdrawal_observations {
            if root_accounts::everyday_scheme(algorithm).is_some() {
                if !root_accounts::RootAddress::is_canonical(&attestation.attestor) {
                    return Err("withdrawal attestor requires a root account address".into());
                }
            } else if attestation.signature_hex.len() > MAX_TRANSFER_SIGNATURE_HEX_LEN {
                return Err("withdrawal attestation signature exceeds legacy limit".into());
            }
            attestation.validate()?;
            if !attestors.insert(attestation.attestor.clone()) {
                return Err(
                    "vault_bridge_redeem_settle has duplicate withdrawal observation attestors"
                        .to_string(),
                );
            }
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "issuer_or_redemption_account={}\nasset_id={}\nredemption_id={}\nsettlement_receipt_hash={}\nsettled_atoms={}\n",
            self.issuer_or_redemption_account,
            self.asset_id,
            self.redemption_id,
            self.settlement_receipt_hash,
            self.settled_atoms
        )
        .into_bytes();
        for (index, attestation) in self.withdrawal_observations.iter().enumerate() {
            bytes.extend_from_slice(
                format!(
                    "withdrawal_observation[{index}].attestor={}\nwithdrawal_observation[{index}].observation_root={}\nwithdrawal_observation[{index}].signature_hex={}\n",
                    attestation.attestor,
                    attestation.observation_root,
                    attestation.signature_hex,
                )
                .as_bytes(),
            );
            if let Some(scheme) = &attestation.observer_scheme {
                bytes.extend_from_slice(b"withdrawal.observer.scheme.v1\0");
                bytes.extend_from_slice(scheme.as_bytes());
            }
            if let Some(grant) = &attestation.account_grant {
                bytes.extend_from_slice(b"withdrawal.observer.grant.v1\0");
                bytes.extend_from_slice(&grant.expires_at_height.to_be_bytes());
                grant.authority.append_witness(&mut bytes);
            }
            attestation.observation.append_signing_bytes(
                &mut bytes,
                &format!("withdrawal_observation[{index}].observation"),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeBucketImpairOperation {
    pub operator: String,
    pub asset_id: String,
    pub bucket_id: String,
    pub updated_counted_value_atoms: u64,
    pub impairment_factor_bps: u64,
    pub reason_hash: String,
    pub policy_hash: String,
}

impl VaultBridgeBucketImpairOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("vault_bridge_bucket_impair.operator", &self.operator)?;
        validate_lower_hex_len(
            "vault_bridge_bucket_impair.asset_id",
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_bucket_impair.bucket_id",
            &self.bucket_id,
            VAULT_BRIDGE_BUCKET_ID_HEX_LEN,
        )?;
        if self.impairment_factor_bps > 10_000 {
            return Err(
                "vault_bridge_bucket_impair.impairment_factor_bps exceeds 10000".to_string(),
            );
        }
        validate_lower_hex_len(
            "vault_bridge_bucket_impair.reason_hash",
            &self.reason_hash,
            96,
        )?;
        validate_vault_bridge_policy_hash(
            "vault_bridge_bucket_impair.policy_hash",
            &self.policy_hash,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\nasset_id={}\nbucket_id={}\nupdated_counted_value_atoms={}\nimpairment_factor_bps={}\nreason_hash={}\npolicy_hash={}\n",
            self.operator,
            self.asset_id,
            self.bucket_id,
            self.updated_counted_value_atoms,
            self.impairment_factor_bps,
            self.reason_hash,
            self.policy_hash
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultBridgeNavSubscriptionAllocateOperation {
    pub operator: String,
    pub nav_asset_id: String,
    pub settlement_asset_id: String,
    pub settlement_bucket_id: String,
    pub settlement_receipt_id: String,
    pub settlement_amount_atoms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume_supply_owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume_supply_allocation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_recipient: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription_id: Option<String>,
}

impl VaultBridgeNavSubscriptionAllocateOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field(
            "vault_bridge_nav_subscription_allocate.operator",
            &self.operator,
        )?;
        validate_lower_hex_len(
            "vault_bridge_nav_subscription_allocate.nav_asset_id",
            &self.nav_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_nav_subscription_allocate.settlement_asset_id",
            &self.settlement_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.settlement_asset_id == self.nav_asset_id {
            return Err(
                "vault_bridge_nav_subscription_allocate.settlement_asset_id must differ from nav_asset_id"
                    .to_string(),
            );
        }
        validate_lower_hex_len(
            "vault_bridge_nav_subscription_allocate.settlement_bucket_id",
            &self.settlement_bucket_id,
            VAULT_BRIDGE_BUCKET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "vault_bridge_nav_subscription_allocate.settlement_receipt_id",
            &self.settlement_receipt_id,
            VAULT_BRIDGE_RECEIPT_ID_HEX_LEN,
        )?;
        if self.settlement_amount_atoms == 0 {
            return Err(
                "vault_bridge_nav_subscription_allocate.settlement_amount_atoms must be nonzero"
                    .to_string(),
            );
        }
        match (
            self.consume_supply_owner.as_ref(),
            self.consume_supply_allocation_id.as_ref(),
            self.nav_recipient.as_ref(),
        ) {
            (None, None, None) => {}
            (Some(owner), Some(allocation_id), Some(nav_recipient)) => {
                validate_text_field(
                    "vault_bridge_nav_subscription_allocate.consume_supply_owner",
                    owner,
                )?;
                validate_lower_hex_len(
                    "vault_bridge_nav_subscription_allocate.consume_supply_allocation_id",
                    allocation_id,
                    VAULT_BRIDGE_ALLOCATION_ID_HEX_LEN,
                )?;
                validate_text_field(
                    "vault_bridge_nav_subscription_allocate.nav_recipient",
                    nav_recipient,
                )?;
                if owner != nav_recipient {
                    return Err(
                        "vault_bridge_nav_subscription_allocate.consume_supply_owner must match nav_recipient"
                            .to_string(),
                    );
                }
            }
            _ => {
                return Err(
                    "vault_bridge_nav_subscription_allocate consume-supply fields must be all present or all absent"
                        .to_string(),
                );
            }
        }
        if let Some(subscription_id) = self.subscription_id.as_ref() {
            validate_text_field(
                "vault_bridge_nav_subscription_allocate.subscription_id",
                subscription_id,
            )?;
            if self.nav_recipient.is_none() {
                return Err(
                    "vault_bridge_nav_subscription_allocate.subscription_id requires nav_recipient"
                        .to_string(),
                );
            }
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "operator={}\nnav_asset_id={}\nsettlement_asset_id={}\nsettlement_bucket_id={}\nsettlement_receipt_id={}\nsettlement_amount_atoms={}\n",
            self.operator,
            self.nav_asset_id,
            self.settlement_asset_id,
            self.settlement_bucket_id,
            self.settlement_receipt_id,
            self.settlement_amount_atoms
        )
        .into_bytes();
        if let (Some(owner), Some(allocation_id), Some(nav_recipient)) = (
            self.consume_supply_owner.as_ref(),
            self.consume_supply_allocation_id.as_ref(),
            self.nav_recipient.as_ref(),
        ) {
            bytes.extend_from_slice(
                format!(
                    "consume_supply_owner={owner}\nconsume_supply_allocation_id={allocation_id}\nnav_recipient={nav_recipient}\n"
                )
                .as_bytes(),
            );
        }
        if let Some(subscription_id) = self.subscription_id.as_ref() {
            bytes.extend_from_slice(format!("subscription_id={subscription_id}\n").as_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapRouteInitOperation {
    pub operator: String,
    pub route_id: String,
    pub route_config_digest: String,
    pub route_trust_class: String,
    pub native_nav_asset_id: String,
    pub settlement_asset_id: String,
    pub handoff_controller: String,
    pub settlement_adapter: String,
    pub wrapped_navcoin_token: String,
    pub ethereum_chain_id: u64,
    pub route_supply_cap_atoms: u64,
    pub packet_notional_cap_atoms: u64,
    pub latest_finalized_nav_epoch: u64,
    pub return_finality_blocks: u64,
    /// Whether wallets may route public live value through this route.
    ///
    /// Controlled rehearsal routes must keep this false. The consensus state
    /// machine may still exercise their capped, operator-attested transitions.
    #[serde(default, skip_serializing_if = "pftl_uniswap_false")]
    pub live_value_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ethereum_verification_policy: Option<EthereumRouteVerificationPolicyV1>,
}

impl PftlUniswapRouteInitOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_route_init.operator", &self.operator)?;
        validate_text_field("pftl_uniswap_route_init.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_route_init.route_config_digest",
            &self.route_config_digest,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_text_field(
            "pftl_uniswap_route_init.route_trust_class",
            &self.route_trust_class,
        )?;
        if self.route_trust_class == "CONTROLLED" && self.live_value_enabled {
            return Err(
                "pftl_uniswap_route_init CONTROLLED trust class cannot enable public live value"
                    .to_string(),
            );
        }
        validate_lower_hex_len(
            "pftl_uniswap_route_init.native_nav_asset_id",
            &self.native_nav_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_route_init.settlement_asset_id",
            &self.settlement_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.native_nav_asset_id == self.settlement_asset_id {
            return Err(
                "pftl_uniswap_route_init native and settlement assets must differ".to_string(),
            );
        }
        validate_evm_address_text(
            "pftl_uniswap_route_init.handoff_controller",
            &self.handoff_controller,
        )?;
        validate_evm_address_text(
            "pftl_uniswap_route_init.settlement_adapter",
            &self.settlement_adapter,
        )?;
        validate_evm_address_text(
            "pftl_uniswap_route_init.wrapped_navcoin_token",
            &self.wrapped_navcoin_token,
        )?;
        if self.ethereum_chain_id == 0
            || self.route_supply_cap_atoms == 0
            || self.packet_notional_cap_atoms == 0
            || self.return_finality_blocks == 0
        {
            return Err(
                "pftl_uniswap_route_init chain, cap, and finality fields must be nonzero"
                    .to_string(),
            );
        }
        if let Some(policy) = &self.ethereum_verification_policy {
            policy.validate().map_err(|error| {
                format!("pftl_uniswap_route_init Ethereum verification policy: {error:?}")
            })?;
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "operator={}\nroute_id={}\nroute_family={}\nroute_config_digest={}\nroute_trust_class={}\nnative_nav_asset_id={}\nsettlement_asset_id={}\nhandoff_controller={}\nsettlement_adapter={}\nwrapped_navcoin_token={}\nethereum_chain_id={}\nroute_supply_cap_atoms={}\npacket_notional_cap_atoms={}\nlatest_finalized_nav_epoch={}\nreturn_finality_blocks={}\n",
            self.operator,
            self.route_id,
            PFTL_UNISWAP_ROUTE_FAMILY_PRIMARY_MINT,
            self.route_config_digest,
            self.route_trust_class,
            self.native_nav_asset_id,
            self.settlement_asset_id,
            self.handoff_controller,
            self.settlement_adapter,
            self.wrapped_navcoin_token,
            self.ethereum_chain_id,
            self.route_supply_cap_atoms,
            self.packet_notional_cap_atoms,
            self.latest_finalized_nav_epoch,
            self.return_finality_blocks
        )
        .into_bytes();
        if self.live_value_enabled {
            bytes.extend_from_slice(b"live_value_enabled=true\n");
        }
        if let Some(policy) = &self.ethereum_verification_policy {
            bytes.extend_from_slice(
                format!(
                    "ethereum_verification_policy_commitment={}\n",
                    bytes_to_hex(&hash48(
                        b"postfiat.ethereum.route-verification-policy.v1",
                        &[
                            policy.authority_epoch.to_be_bytes().as_slice(),
                            policy.committee_root.0.as_slice(),
                            policy.minimum_confirmations.to_be_bytes().as_slice(),
                            policy.handoff_controller_code_hash.as_slice(),
                            policy.wrapped_navcoin_code_hash.as_slice(),
                        ]
                        .concat()
                    ))
                )
                .as_bytes(),
            );
        }
        bytes
    }
}

fn pftl_uniswap_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapPrimarySubscribeOperation {
    pub subscriber: String,
    pub route_id: String,
    pub settlement_asset_id: String,
    pub subscription_nonce: String,
    pub settlement_value_atoms: u64,
    pub nav_price_settlement_atoms_per_nav_atom: u64,
    pub pricing_nav_epoch: u64,
    pub pricing_reserve_packet_hash: String,
}

impl PftlUniswapPrimarySubscribeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field(
            "pftl_uniswap_primary_subscribe.subscriber",
            &self.subscriber,
        )?;
        validate_text_field("pftl_uniswap_primary_subscribe.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_subscribe.settlement_asset_id",
            &self.settlement_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_subscribe.subscription_nonce",
            &self.subscription_nonce,
            64,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_subscribe.pricing_reserve_packet_hash",
            &self.pricing_reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        if self.settlement_value_atoms == 0
            || self.nav_price_settlement_atoms_per_nav_atom == 0
            || self.pricing_nav_epoch == 0
        {
            return Err(
                "pftl_uniswap_primary_subscribe amount, price, and epoch must be nonzero"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "subscriber={}\nroute_id={}\nsettlement_asset_id={}\nsubscription_nonce={}\nsettlement_value_atoms={}\nnav_price_settlement_atoms_per_nav_atom={}\npricing_nav_epoch={}\npricing_reserve_packet_hash={}\n",
            self.subscriber,
            self.route_id,
            self.settlement_asset_id,
            self.subscription_nonce,
            self.settlement_value_atoms,
            self.nav_price_settlement_atoms_per_nav_atom,
            self.pricing_nav_epoch,
            self.pricing_reserve_packet_hash
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapRouteInitV2Operation {
    pub operator: String,
    pub route_id: String,
    pub route_config_digest: String,
    pub native_nav_asset_id: String,
    pub settlement_asset_id: String,
    /// Existing proof-backed NAV supply placed under this route at creation.
    /// Zero is valid only when the asset has no untracked issued supply.
    #[serde(default)]
    pub opening_inventory_atoms: u64,
    /// PFTL holder whose entire balance becomes the opening route inventory.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub opening_inventory_holder: String,
    pub handoff_controller: String,
    pub settlement_adapter: String,
    pub wrapped_navcoin_token: String,
    pub ethereum_chain_id: u64,
    pub route_supply_cap_atoms: u64,
    pub packet_notional_cap_atoms: u64,
    pub latest_finalized_nav_epoch: u64,
    pub return_finality_blocks: u64,
    pub route_epoch: u64,
    pub outbound_verification_class: String,
    pub return_verification_class: String,
    pub live_value_enabled: bool,
    pub ethereum_verification_policy: EthereumRouteVerificationPolicyV1,
    pub primary_market_policy: PftlUniswapPrimaryMarketPolicyV2,
}

impl PftlUniswapRouteInitV2Operation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_route_init_v2.operator", &self.operator)?;
        validate_text_field("pftl_uniswap_route_init_v2.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_route_init_v2.route_config_digest",
            &self.route_config_digest,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_route_init_v2.native_nav_asset_id",
            &self.native_nav_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_route_init_v2.settlement_asset_id",
            &self.settlement_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.native_nav_asset_id == self.settlement_asset_id {
            return Err(
                "pftl_uniswap_route_init_v2 native and settlement assets must differ".to_string(),
            );
        }
        if self.opening_inventory_atoms == 0 {
            if !self.opening_inventory_holder.is_empty() {
                return Err(
                    "pftl_uniswap_route_init_v2 zero opening inventory requires an empty holder"
                        .to_string(),
                );
            }
        } else {
            validate_text_field(
                "pftl_uniswap_route_init_v2.opening_inventory_holder",
                &self.opening_inventory_holder,
            )?;
            if self.opening_inventory_atoms > self.route_supply_cap_atoms {
                return Err(
                    "pftl_uniswap_route_init_v2 opening inventory exceeds the route supply cap"
                        .to_string(),
                );
            }
        }
        validate_evm_address_text(
            "pftl_uniswap_route_init_v2.handoff_controller",
            &self.handoff_controller,
        )?;
        validate_evm_address_text(
            "pftl_uniswap_route_init_v2.settlement_adapter",
            &self.settlement_adapter,
        )?;
        validate_evm_address_text(
            "pftl_uniswap_route_init_v2.wrapped_navcoin_token",
            &self.wrapped_navcoin_token,
        )?;
        self.primary_market_policy.validate()?;
        self.ethereum_verification_policy
            .validate()
            .map_err(|error| format!("pftl_uniswap_route_init_v2 policy: {error:?}"))?;
        if self.ethereum_chain_id == 0
            || self.route_supply_cap_atoms == 0
            || self.packet_notional_cap_atoms == 0
            || self.latest_finalized_nav_epoch == 0
            || self.return_finality_blocks == 0
            || self.route_epoch == 0
        {
            return Err(
                "pftl_uniswap_route_init_v2 chain, caps, epochs, and finality must be nonzero"
                    .to_string(),
            );
        }
        if self.outbound_verification_class != PFTL_UNISWAP_TRUST_CLASS_TRUSTLESS_FINALITY
            || self.return_verification_class != PFTL_UNISWAP_TRUST_CLASS_BFT_CHECKPOINT
        {
            return Err(
                "pftl_uniswap_route_init_v2 requires TRUSTLESS_FINALITY outbound and BFT_CHECKPOINT return verification"
                .to_string(),
            );
        }
        if self.live_value_enabled {
            return Err(
                "pftl_uniswap_route_init_v2 must create the production route with live value disabled"
                    .to_string(),
            );
        }
        if self.primary_market_policy.issue_capacity_atoms > self.route_supply_cap_atoms
            || self.primary_market_policy.redeem_capacity_atoms > self.route_supply_cap_atoms
            || self.packet_notional_cap_atoms > self.primary_market_policy.max_order_atoms
        {
            return Err(
                "pftl_uniswap_route_init_v2 policy capacities must fit the route supply cap and packet notional cap must fit max order"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let ethereum_policy_commitment = bytes_to_hex(&hash48(
            b"postfiat.ethereum.route-verification-policy.v1",
            &[
                self.ethereum_verification_policy
                    .authority_epoch
                    .to_be_bytes()
                    .as_slice(),
                self.ethereum_verification_policy
                    .committee_root
                    .0
                    .as_slice(),
                self.ethereum_verification_policy
                    .minimum_confirmations
                    .to_be_bytes()
                    .as_slice(),
                self.ethereum_verification_policy
                    .handoff_controller_code_hash
                    .as_slice(),
                self.ethereum_verification_policy
                    .wrapped_navcoin_code_hash
                    .as_slice(),
            ]
            .concat(),
        ));
        format!(
            "operator={}\nroute_id={}\nroute_family={}\nroute_schema_version={}\nroute_config_digest={}\nnative_nav_asset_id={}\nsettlement_asset_id={}\nopening_inventory_atoms={}\nopening_inventory_holder={}\nhandoff_controller={}\nsettlement_adapter={}\nwrapped_navcoin_token={}\nethereum_chain_id={}\nroute_supply_cap_atoms={}\npacket_notional_cap_atoms={}\nlatest_finalized_nav_epoch={}\nreturn_finality_blocks={}\nroute_epoch={}\noutbound_verification_class={}\nreturn_verification_class={}\nlive_value_enabled={}\nethereum_verification_policy_commitment={}\nprimary_market_policy_hash={}\n",
            self.operator,
            self.route_id,
            PFTL_UNISWAP_ROUTE_FAMILY_PRIMARY_MINT,
            PFTL_UNISWAP_ROUTE_SCHEMA_V2,
            self.route_config_digest,
            self.native_nav_asset_id,
            self.settlement_asset_id,
            self.opening_inventory_atoms,
            self.opening_inventory_holder,
            self.handoff_controller,
            self.settlement_adapter,
            self.wrapped_navcoin_token,
            self.ethereum_chain_id,
            self.route_supply_cap_atoms,
            self.packet_notional_cap_atoms,
            self.latest_finalized_nav_epoch,
            self.return_finality_blocks,
            self.route_epoch,
            self.outbound_verification_class,
            self.return_verification_class,
            self.live_value_enabled,
            ethereum_policy_commitment,
            self.primary_market_policy.policy_hash,
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapOrderReserveOperation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_source_asset_id: Option<String>,
    pub subscriber: String,
    pub route_id: String,
    pub reservation_id: String,
    pub ethereum_recipient: String,
    pub route_epoch: u64,
    pub policy_epoch: u64,
    pub policy_hash: String,
    pub mint_amount_atoms: u64,
    pub max_settlement_value_atoms: u64,
    pub expires_at_height: u64,
}

impl PftlUniswapOrderReserveOperation {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(asset) = &self.settlement_source_asset_id {
            validate_lower_hex_len(
                "settlement_source_asset_id",
                asset,
                VAULT_BRIDGE_HEX_HASH_LEN,
            )?;
        }
        validate_text_field("pftl_uniswap_order_reserve.subscriber", &self.subscriber)?;
        validate_text_field("pftl_uniswap_order_reserve.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_order_reserve.reservation_id",
            &self.reservation_id,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_evm_address_text(
            "pftl_uniswap_order_reserve.ethereum_recipient",
            &self.ethereum_recipient,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_order_reserve.policy_hash",
            &self.policy_hash,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        if self.route_epoch == 0
            || self.policy_epoch == 0
            || self.mint_amount_atoms == 0
            || self.max_settlement_value_atoms == 0
            || self.expires_at_height == 0
        {
            return Err(
                "pftl_uniswap_order_reserve epoch, amount, value, and expiry fields must be nonzero"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "subscriber={}\nroute_id={}\nreservation_id={}\nethereum_recipient={}\nroute_epoch={}\npolicy_epoch={}\npolicy_hash={}\nmint_amount_atoms={}\nmax_settlement_value_atoms={}\nexpires_at_height={}\n",
            self.subscriber,
            self.route_id,
            self.reservation_id,
            self.ethereum_recipient,
            self.route_epoch,
            self.policy_epoch,
            self.policy_hash,
            self.mint_amount_atoms,
            self.max_settlement_value_atoms,
            self.expires_at_height,
        )
        .into_bytes();
        if let Some(asset) = &self.settlement_source_asset_id {
            bytes.extend_from_slice(format!("settlement_source_asset_id={asset}\n").as_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapOrderReleaseOperation {
    pub releaser: String,
    pub route_id: String,
    pub reservation_id: String,
}

impl PftlUniswapOrderReleaseOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_order_release.releaser", &self.releaser)?;
        validate_text_field("pftl_uniswap_order_release.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_order_release.reservation_id",
            &self.reservation_id,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "releaser={}\nroute_id={}\nreservation_id={}\n",
            self.releaser, self.route_id, self.reservation_id
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapPrimarySubscribeV2Operation {
    pub subscriber: String,
    pub route_id: String,
    pub reservation_id: String,
    pub subscription_nonce: String,
    pub settlement_asset_id: String,
    pub settlement_value_atoms: u64,
    pub pricing_nav_epoch: u64,
    pub pricing_reserve_packet_hash: String,
}

impl PftlUniswapPrimarySubscribeV2Operation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field(
            "pftl_uniswap_primary_subscribe_v2.subscriber",
            &self.subscriber,
        )?;
        validate_text_field("pftl_uniswap_primary_subscribe_v2.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_subscribe_v2.reservation_id",
            &self.reservation_id,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_subscribe_v2.subscription_nonce",
            &self.subscription_nonce,
            64,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_subscribe_v2.settlement_asset_id",
            &self.settlement_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_subscribe_v2.pricing_reserve_packet_hash",
            &self.pricing_reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        if self.settlement_value_atoms == 0 || self.pricing_nav_epoch == 0 {
            return Err(
                "pftl_uniswap_primary_subscribe_v2 value and NAV epoch must be nonzero".to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "subscriber={}\nroute_id={}\nreservation_id={}\nsubscription_nonce={}\nsettlement_asset_id={}\nsettlement_value_atoms={}\npricing_nav_epoch={}\npricing_reserve_packet_hash={}\n",
            self.subscriber,
            self.route_id,
            self.reservation_id,
            self.subscription_nonce,
            self.settlement_asset_id,
            self.settlement_value_atoms,
            self.pricing_nav_epoch,
            self.pricing_reserve_packet_hash,
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapRedemptionFundOperation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub funding_sequence: Option<u64>,
    pub funder: String,
    pub route_id: String,
    pub settlement_asset_id: String,
    pub funding_nonce: String,
    pub amount_atoms: u64,
}

impl PftlUniswapRedemptionFundOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_redemption_fund.funder", &self.funder)?;
        validate_text_field("pftl_uniswap_redemption_fund.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_redemption_fund.settlement_asset_id",
            &self.settlement_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_redemption_fund.funding_nonce",
            &self.funding_nonce,
            64,
        )?;
        if self.amount_atoms == 0 {
            return Err("pftl_uniswap_redemption_fund amount must be nonzero".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "funder={}\nroute_id={}\nsettlement_asset_id={}\nfunding_nonce={}\namount_atoms={}\n",
            self.funder,
            self.route_id,
            self.settlement_asset_id,
            self.funding_nonce,
            self.amount_atoms,
        )
        .into_bytes();
        if let Some(sequence) = self.funding_sequence {
            bytes.extend_from_slice(format!("funding_sequence={sequence}\n").as_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapPrimaryRedeemOperation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_source_asset_id: Option<String>,
    pub owner: String,
    pub settlement_recipient: String,
    pub route_id: String,
    pub redemption_nonce: String,
    pub nav_amount_atoms: u64,
    pub min_settlement_value_atoms: u64,
    pub route_epoch: u64,
    pub policy_epoch: u64,
    pub policy_hash: String,
    pub pricing_nav_epoch: u64,
    pub pricing_reserve_packet_hash: String,
    pub expires_at_height: u64,
}

impl PftlUniswapPrimaryRedeemOperation {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(asset) = &self.settlement_source_asset_id {
            validate_lower_hex_len(
                "settlement_source_asset_id",
                asset,
                VAULT_BRIDGE_HEX_HASH_LEN,
            )?;
        }
        validate_text_field("pftl_uniswap_primary_redeem.owner", &self.owner)?;
        validate_text_field(
            "pftl_uniswap_primary_redeem.settlement_recipient",
            &self.settlement_recipient,
        )?;
        validate_text_field("pftl_uniswap_primary_redeem.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_redeem.redemption_nonce",
            &self.redemption_nonce,
            64,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_redeem.policy_hash",
            &self.policy_hash,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_primary_redeem.pricing_reserve_packet_hash",
            &self.pricing_reserve_packet_hash,
            NAV_RESERVE_PACKET_ID_HEX_LEN,
        )?;
        if self.nav_amount_atoms == 0
            || self.min_settlement_value_atoms == 0
            || self.route_epoch == 0
            || self.policy_epoch == 0
            || self.pricing_nav_epoch == 0
            || self.expires_at_height == 0
        {
            return Err(
                "pftl_uniswap_primary_redeem amount, epochs, minimum output, and expiry must be nonzero"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "owner={}\nsettlement_recipient={}\nroute_id={}\nredemption_nonce={}\nnav_amount_atoms={}\nmin_settlement_value_atoms={}\nroute_epoch={}\npolicy_epoch={}\npolicy_hash={}\npricing_nav_epoch={}\npricing_reserve_packet_hash={}\nexpires_at_height={}\n",
            self.owner,
            self.settlement_recipient,
            self.route_id,
            self.redemption_nonce,
            self.nav_amount_atoms,
            self.min_settlement_value_atoms,
            self.route_epoch,
            self.policy_epoch,
            self.policy_hash,
            self.pricing_nav_epoch,
            self.pricing_reserve_packet_hash,
            self.expires_at_height,
        )
        .into_bytes();
        if let Some(asset) = &self.settlement_source_asset_id {
            bytes.extend_from_slice(format!("settlement_source_asset_id={asset}\n").as_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapRouteEpochAdvanceOperation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_source_asset_ids: Option<Vec<String>>,
    pub operator: String,
    pub route_id: String,
    pub prior_route_epoch: u64,
    pub next_route_epoch: u64,
    pub next_route_config_digest: String,
    pub live_value_enabled: bool,
    pub next_primary_market_policy: PftlUniswapPrimaryMarketPolicyV2,
}

impl PftlUniswapRouteEpochAdvanceOperation {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(assets) = &self.settlement_source_asset_ids {
            if assets.len() > MAX_PFTL_UNISWAP_ROUTE_ENTRIES {
                return Err("too many settlement sources".to_string());
            }
            let mut unique = std::collections::BTreeSet::new();
            for asset in assets {
                validate_lower_hex_len(
                    "settlement_source_asset_id",
                    asset,
                    VAULT_BRIDGE_HEX_HASH_LEN,
                )?;
                if !unique.insert(asset) {
                    return Err("duplicate settlement source".to_string());
                }
            }
        }
        validate_text_field("pftl_uniswap_route_epoch_advance.operator", &self.operator)?;
        validate_text_field("pftl_uniswap_route_epoch_advance.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_route_epoch_advance.next_route_config_digest",
            &self.next_route_config_digest,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        self.next_primary_market_policy.validate()?;
        if self.prior_route_epoch == 0
            || self.next_route_epoch != self.prior_route_epoch.saturating_add(1)
        {
            return Err(
                "pftl_uniswap_route_epoch_advance next route epoch must increment prior epoch by one"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "operator={}\nroute_id={}\nprior_route_epoch={}\nnext_route_epoch={}\nnext_route_config_digest={}\nlive_value_enabled={}\nnext_primary_market_policy_hash={}\n",
            self.operator,
            self.route_id,
            self.prior_route_epoch,
            self.next_route_epoch,
            self.next_route_config_digest,
            self.live_value_enabled,
            self.next_primary_market_policy.policy_hash,
        )
        .into_bytes();
        if let Some(assets) = &self.settlement_source_asset_ids {
            bytes.extend_from_slice(
                format!("settlement_source_asset_count={}\n", assets.len()).as_bytes(),
            );
            for asset in assets {
                bytes.extend_from_slice(format!("settlement_source_asset_id={asset}\n").as_bytes());
            }
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapRouteBridgePolicyUpdateOperation {
    pub issuer: String,
    pub route_id: String,
    pub authority_epoch: u64,
    pub committee_root: String,
    pub minimum_confirmations: u32,
    pub handoff_controller_code_hash: String,
    pub wrapped_navcoin_code_hash: String,
}

impl PftlUniswapRouteBridgePolicyUpdateOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field(
            "pftl_uniswap_route_bridge_policy_update.issuer",
            &self.issuer,
        )?;
        validate_text_field(
            "pftl_uniswap_route_bridge_policy_update.route_id",
            &self.route_id,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_route_bridge_policy_update.committee_root",
            &self.committee_root,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_route_bridge_policy_update.handoff_controller_code_hash",
            &self.handoff_controller_code_hash,
            64,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_route_bridge_policy_update.wrapped_navcoin_code_hash",
            &self.wrapped_navcoin_code_hash,
            64,
        )?;
        self.ethereum_verification_policy()?
            .validate()
            .map_err(|error| {
                format!("pftl_uniswap_route_bridge_policy_update policy: {error:?}")
            })?;
        // Epoch 1 is the route-creation epoch, so an update always targets 2+.
        if self.authority_epoch < 2 {
            return Err(
                "pftl_uniswap_route_bridge_policy_update authority epoch must follow an existing epoch"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// The complete policy the route holds after this update is applied.
    pub fn ethereum_verification_policy(
        &self,
    ) -> Result<EthereumRouteVerificationPolicyV1, String> {
        fn fixed<const N: usize>(field: &str, value: &str) -> Result<[u8; N], String> {
            decode_lower_hex_exact(field, value, N)?
                .try_into()
                .map_err(|_| {
                    format!("pftl_uniswap_route_bridge_policy_update.{field} must be {N} bytes")
                })
        }
        Ok(EthereumRouteVerificationPolicyV1 {
            authority_epoch: self.authority_epoch,
            committee_root: FastSwapCommitteeRootV1(fixed("committee_root", &self.committee_root)?),
            minimum_confirmations: self.minimum_confirmations,
            handoff_controller_code_hash: fixed(
                "handoff_controller_code_hash",
                &self.handoff_controller_code_hash,
            )?,
            wrapped_navcoin_code_hash: fixed(
                "wrapped_navcoin_code_hash",
                &self.wrapped_navcoin_code_hash,
            )?,
        })
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "issuer={}\nroute_id={}\nauthority_epoch={}\ncommittee_root={}\nminimum_confirmations={}\nhandoff_controller_code_hash={}\nwrapped_navcoin_code_hash={}\n",
            self.issuer,
            self.route_id,
            self.authority_epoch,
            self.committee_root,
            self.minimum_confirmations,
            self.handoff_controller_code_hash,
            self.wrapped_navcoin_code_hash,
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapRoutePauseOperation {
    pub operator: String,
    pub route_id: String,
    pub paused: bool,
}

impl PftlUniswapRoutePauseOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_route_pause.operator", &self.operator)?;
        validate_text_field("pftl_uniswap_route_pause.route_id", &self.route_id)
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "operator={}\nroute_id={}\npaused={}\n",
            self.operator, self.route_id, self.paused,
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapExportDebitOperation {
    pub owner: String,
    pub route_id: String,
    pub packet_hash: String,
    pub export_nonce: String,
    pub ethereum_recipient: String,
    pub amount_atoms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reservation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_value_atoms: Option<u64>,
    pub destination_deadline_seconds: u64,
    pub refund_delay_blocks: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ethereum_packet_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ethereum_packet_schema_version: Option<u32>,
}

impl PftlUniswapExportDebitOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_export_debit.owner", &self.owner)?;
        validate_text_field("pftl_uniswap_export_debit.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_export_debit.packet_hash",
            &self.packet_hash,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        if let Some(reservation_id) = &self.reservation_id {
            validate_lower_hex_len(
                "pftl_uniswap_export_debit.reservation_id",
                reservation_id,
                VAULT_BRIDGE_HEX_HASH_LEN,
            )?;
        }
        validate_lower_hex_len(
            "pftl_uniswap_export_debit.export_nonce",
            &self.export_nonce,
            64,
        )?;
        if let Some(packet_digest) = &self.ethereum_packet_digest {
            validate_lower_hex_len(
                "pftl_uniswap_export_debit.ethereum_packet_digest",
                packet_digest,
                64,
            )?;
        }
        if self
            .ethereum_packet_schema_version
            .is_some_and(|version| version == 0)
        {
            return Err(
                "pftl_uniswap_export_debit.ethereum_packet_schema_version must be nonzero"
                    .to_string(),
            );
        }
        validate_evm_address_text(
            "pftl_uniswap_export_debit.ethereum_recipient",
            &self.ethereum_recipient,
        )?;
        if self.amount_atoms == 0
            || self.settlement_value_atoms == Some(0)
            || self.destination_deadline_seconds == 0
            || self.refund_delay_blocks == 0
        {
            return Err(
                "pftl_uniswap_export_debit amount, deadline, and refund delay must be nonzero"
                    .to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "owner={}\nroute_id={}\npacket_hash={}\nexport_nonce={}\nethereum_recipient={}\namount_atoms={}\ndestination_deadline_seconds={}\nrefund_delay_blocks={}\n",
            self.owner,
            self.route_id,
            self.packet_hash,
            self.export_nonce,
            self.ethereum_recipient,
            self.amount_atoms,
            self.destination_deadline_seconds,
            self.refund_delay_blocks
        )
        .into_bytes();
        if let Some(settlement_value_atoms) = self.settlement_value_atoms {
            bytes.extend_from_slice(
                format!("settlement_value_atoms={settlement_value_atoms}\n").as_bytes(),
            );
        }
        if let Some(reservation_id) = &self.reservation_id {
            bytes.extend_from_slice(format!("reservation_id={reservation_id}\n").as_bytes());
        }
        if let Some(packet_digest) = &self.ethereum_packet_digest {
            bytes.extend_from_slice(format!("ethereum_packet_digest={packet_digest}\n").as_bytes());
        }
        if let Some(schema_version) = self.ethereum_packet_schema_version {
            bytes.extend_from_slice(
                format!("ethereum_packet_schema_version={schema_version}\n").as_bytes(),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapDestinationConsumeOperation {
    pub operator: String,
    pub route_id: String,
    pub packet_hash: String,
    pub ethereum_consume_tx_hash: String,
    pub consumed_height: u64,
    pub finalized_height: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_event_proof: Option<EthereumExternalEventProofV1>,
}

impl PftlUniswapDestinationConsumeOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_destination_consume.operator", &self.operator)?;
        validate_text_field("pftl_uniswap_destination_consume.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_destination_consume.packet_hash",
            &self.packet_hash,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_destination_consume.ethereum_consume_tx_hash",
            &self.ethereum_consume_tx_hash,
            64,
        )?;
        if self.consumed_height == 0 || self.finalized_height == 0 {
            return Err("pftl_uniswap_destination_consume heights must be nonzero".to_string());
        }
        if let Some(proof) = &self.external_event_proof {
            proof.validate_bounds().map_err(|error| {
                format!("pftl_uniswap_destination_consume Ethereum proof: {error:?}")
            })?;
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "operator={}\nroute_id={}\npacket_hash={}\nethereum_consume_tx_hash={}\nconsumed_height={}\nfinalized_height={}\n",
            self.operator,
            self.route_id,
            self.packet_hash,
            self.ethereum_consume_tx_hash,
            self.consumed_height,
            self.finalized_height
        )
        .into_bytes();
        append_external_event_proof_commitment(&mut bytes, self.external_event_proof.as_ref());
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapRefundSourceOperation {
    pub operator: String,
    pub route_id: String,
    pub packet_hash: String,
    pub non_consumption_proof_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_event_proof: Option<EthereumExternalEventProofV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finalized_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_receipt_height: Option<u64>,
}

impl PftlUniswapRefundSourceOperation {
    pub fn cancellation_heights(&self) -> Result<Option<(u64, u64, u64)>, &'static str> {
        match (
            self.cancelled_height,
            self.finalized_height,
            self.source_receipt_height,
        ) {
            (None, None, None) => Ok(None),
            (Some(c), Some(f), Some(h)) if c > 0 && f > 0 && h > 0 => Ok(Some((c, f, h))),
            _ => Err("pftl_uniswap_cancel_heights_invalid"),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.cancellation_heights()?;
        validate_text_field("pftl_uniswap_refund_source.operator", &self.operator)?;
        validate_text_field("pftl_uniswap_refund_source.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_refund_source.packet_hash",
            &self.packet_hash,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_refund_source.non_consumption_proof_hash",
            &self.non_consumption_proof_hash,
            VAULT_BRIDGE_HEX_HASH_LEN,
        )?;
        if let Some(proof) = &self.external_event_proof {
            proof
                .validate_bounds()
                .map_err(|error| format!("pftl_uniswap_refund_source Ethereum proof: {error:?}"))?;
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Result<Vec<u8>, &'static str> {
        let heights = self.cancellation_heights()?;
        let mut bytes = format!(
            "operator={}\nroute_id={}\npacket_hash={}\nnon_consumption_proof_hash={}\n",
            self.operator, self.route_id, self.packet_hash, self.non_consumption_proof_hash
        )
        .into_bytes();
        append_external_event_proof_commitment(&mut bytes, self.external_event_proof.as_ref());
        if let Some((cancelled, finalized, source)) = heights {
            bytes.extend_from_slice(format!(
                "cancelled_height={cancelled}\nfinalized_height={finalized}\nsource_receipt_height={source}\n"
            ).as_bytes());
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PftlUniswapReturnImportOperation {
    pub operator: String,
    pub route_id: String,
    pub burn_event_hash: String,
    pub ethereum_chain_id: u64,
    pub bridge_controller: String,
    pub wrapped_navcoin_token: String,
    pub native_nav_asset_id: String,
    pub ethereum_sender: String,
    pub pftl_recipient: String,
    pub amount_atoms: u64,
    pub return_nonce: String,
    pub burn_height: u64,
    pub finalized_height: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_event_proof: Option<EthereumExternalEventProofV1>,
}

impl PftlUniswapReturnImportOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("pftl_uniswap_return_import.operator", &self.operator)?;
        validate_text_field("pftl_uniswap_return_import.route_id", &self.route_id)?;
        validate_lower_hex_len(
            "pftl_uniswap_return_import.burn_event_hash",
            &self.burn_event_hash,
            64,
        )?;
        if self.ethereum_chain_id == 0 {
            return Err("pftl_uniswap_return_import.ethereum_chain_id must be nonzero".to_string());
        }
        validate_evm_address_text(
            "pftl_uniswap_return_import.bridge_controller",
            &self.bridge_controller,
        )?;
        validate_evm_address_text(
            "pftl_uniswap_return_import.wrapped_navcoin_token",
            &self.wrapped_navcoin_token,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_return_import.native_nav_asset_id",
            &self.native_nav_asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        validate_evm_address_text(
            "pftl_uniswap_return_import.ethereum_sender",
            &self.ethereum_sender,
        )?;
        validate_text_field(
            "pftl_uniswap_return_import.pftl_recipient",
            &self.pftl_recipient,
        )?;
        validate_lower_hex_len(
            "pftl_uniswap_return_import.return_nonce",
            &self.return_nonce,
            64,
        )?;
        if self.amount_atoms == 0 || self.burn_height == 0 || self.finalized_height == 0 {
            return Err(
                "pftl_uniswap_return_import amount and heights must be nonzero".to_string(),
            );
        }
        if let Some(proof) = &self.external_event_proof {
            proof
                .validate_bounds()
                .map_err(|error| format!("pftl_uniswap_return_import Ethereum proof: {error:?}"))?;
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "operator={}\nroute_id={}\nburn_event_hash={}\nethereum_chain_id={}\nbridge_controller={}\nwrapped_navcoin_token={}\nnative_nav_asset_id={}\nethereum_sender={}\npftl_recipient={}\namount_atoms={}\nreturn_nonce={}\nburn_height={}\nfinalized_height={}\n",
            self.operator,
            self.route_id,
            self.burn_event_hash,
            self.ethereum_chain_id,
            self.bridge_controller,
            self.wrapped_navcoin_token,
            self.native_nav_asset_id,
            self.ethereum_sender,
            self.pftl_recipient,
            self.amount_atoms,
            self.return_nonce,
            self.burn_height,
            self.finalized_height
        )
        .into_bytes();
        append_external_event_proof_commitment(&mut bytes, self.external_event_proof.as_ref());
        bytes
    }
}

/// `external_lane_export_v1`: exports native PFT from the sender into a
/// genesis external lane, payable on Base by the lock contract's `release`
/// (`docs/specs/pft-erc20-base-bridge-phase3-export-design-20261105.md`).
/// Recognised and refused with `external_lane_export_not_supported` until
/// the export accounting and the Base path are built.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalLaneExportOperationV1 {
    pub sender: String,
    pub lane_id: String,
    pub amount_atoms: u64,
    /// The Base address paid: `0x` and 40 lower-case hex digits, not zero.
    pub base_recipient: String,
}

impl ExternalLaneExportOperationV1 {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }
    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_signer_address(algorithm, "external_lane_export_v1.sender", &self.sender)?;
        validate_external_lane_id(&self.lane_id)?;
        if self.amount_atoms == 0 {
            return Err("external_lane_export_v1.amount_atoms must be positive".to_string());
        }
        validate_lane_hex(
            "external_lane_export_v1.base_recipient",
            &self.base_recipient,
            EXTERNAL_LANE_EVM_ADDRESS_HEX_LEN,
        )?;
        if self.base_recipient[2..].bytes().all(|byte| byte == b'0') {
            return Err(
                "external_lane_export_v1.base_recipient must not be the zero address".to_string(),
            );
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "sender={}\nlane_id={}\namount_atoms={}\nbase_recipient={}\n",
            self.sender, self.lane_id, self.amount_atoms, self.base_recipient
        )
        .into_bytes()
    }
}

/// `external_lane_release_v1`: releases native PFT from a genesis external
/// lane against a Base `Locked` event proven by a bridge-committee checkpoint
/// (`docs/specs/pft-erc20-base-bridge-phase2-design-20261026.md` section 5).
/// The release is keyed by the Lock: source chain, lock contract and nonce.
/// Any account may submit it and pays the fee; the recipient and the amount
/// must equal the proven Lock's, so a submitter cannot redirect it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalLaneReleaseOperationV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finality: Option<BaseFinalityProof>,
    pub submitter: String,
    pub lane_id: String,
    pub source_chain_id: u64,
    pub lock_contract_address: String,
    pub lock_nonce: u64,
    pub amount_atoms: u64,
    pub recipient: String,
    pub proof: EthereumExternalEventProofV1,
}

impl ExternalLaneReleaseOperationV1 {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }
    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_signer_address(
            algorithm,
            "external_lane_release_v1.submitter",
            &self.submitter,
        )?;
        validate_external_lane_id(&self.lane_id)?;
        if !EXTERNAL_LANE_SOURCE_CHAIN_IDS.contains(&self.source_chain_id) {
            return Err(format!(
                "external_lane_release_v1.source_chain_id {} is not Base mainnet or Base Sepolia",
                self.source_chain_id
            ));
        }
        validate_lane_hex(
            "external_lane_release_v1.lock_contract_address",
            &self.lock_contract_address,
            EXTERNAL_LANE_EVM_ADDRESS_HEX_LEN,
        )?;
        if self.amount_atoms == 0 {
            return Err("external_lane_release_v1.amount_atoms must be positive".to_string());
        }
        validate_signer_address(
            algorithm,
            "external_lane_release_v1.recipient",
            &self.recipient,
        )?;
        self.proof
            .validate_bounds()
            .map_err(|error| format!("external_lane_release_v1 proof: {error:?}"))
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "submitter={}\nlane_id={}\nsource_chain_id={}\nlock_contract_address={}\nlock_nonce={}\namount_atoms={}\nrecipient={}\n",
            self.submitter,
            self.lane_id,
            self.source_chain_id,
            self.lock_contract_address,
            self.lock_nonce,
            self.amount_atoms,
            self.recipient
        )
        .into_bytes();
        append_external_event_proof_commitment(&mut bytes, Some(&self.proof));
        if let Some(finality) = &self.finality {
            bytes.extend(hash48(
                b"postfiat.base.finality.v1",
                &serde_json::to_vec(finality).unwrap(),
            ));
        }
        bytes
    }
}

fn append_external_event_proof_commitment(
    bytes: &mut Vec<u8>,
    proof: Option<&EthereumExternalEventProofV1>,
) {
    if let Some(proof) = proof {
        let commitment = proof.commitment().unwrap_or_else(|_| {
            let fallback = serde_json::to_vec(proof).unwrap_or_default();
            FastSwapOpaqueHashV1(hash48(
                b"postfiat.ethereum.invalid-external-event-proof.v1",
                &fallback,
            ))
        });
        bytes.extend_from_slice(
            format!(
                "external_event_proof_commitment={}\n",
                bytes_to_hex(&commitment.0)
            )
            .as_bytes(),
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EverydayKeyAppointment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<root_accounts::RootRotation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_scheme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_limit: Option<u64>,
    pub account: String,
    pub epoch: u64,
    pub consent_signature_base64: String,
    /// Length-delimited binary key transported in the existing asset envelope.
    pub everyday_public_key_base64: String,
}
impl EverydayKeyAppointment {
    pub fn rotation_bytes(
        &self,
        chain: &str,
        genesis: &str,
        protocol: u32,
        current: &str,
        next: &str,
    ) -> Vec<u8> {
        serde_json::to_vec(&(self.consent_bytes(chain, genesis, protocol), current, next))
            .expect("rotation tuple")
    }

    pub fn rotation_work(&self) -> u64 {
        if self.rotation.is_some() {
            root_accounts::ROOT_VERIFY_FEE
        } else {
            0
        }
    }

    pub fn scheme(&self) -> Result<postfiat_crypto_provider::signature::SignatureScheme, String> {
        match self.everyday_scheme.as_deref() {
            None => Ok(root_accounts::EVERYDAY),
            Some(id)
                if id == root_accounts::SUCCESSOR.algorithm_id()
                    && root_accounts::SUCCESSOR.is_built() =>
            {
                Ok(root_accounts::SUCCESSOR)
            }
            _ => Err("unknown everyday appointment scheme".into()),
        }
    }

    pub fn consent_bytes(&self, chain: &str, genesis: &str, protocol: u32) -> Vec<u8> {
        // Separate fields even if a caller supplies arbitrary domain strings.
        serde_json::to_vec(&(
            chain,
            genesis,
            protocol,
            &self.account,
            self.epoch,
            self.everyday_scheme
                .as_deref()
                .unwrap_or(root_accounts::EVERYDAY.algorithm_id()),
            &self.everyday_public_key_base64,
        ))
        .expect("tuple of scalars")
    }

    pub fn verify_consent(&self, chain: &str, genesis: &str, protocol: u32) -> Result<(), String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let len = self.scheme()?.signature_len();
        if self.consent_signature_base64.len() != len.div_ceil(3) * 4 {
            return Err("invalid appointment consent width".into());
        }
        let signature = STANDARD
            .decode(&self.consent_signature_base64)
            .map_err(|_| "invalid consent encoding")?;
        postfiat_crypto_provider::signature::verify(
            self.scheme()?,
            &self.everyday_key()?,
            root_accounts::CONSENT_CONTEXT,
            &self.consent_bytes(chain, genesis, protocol),
            &signature,
        )
        .map_err(|_| "invalid appointment consent".into())
    }

    pub fn everyday_key(&self) -> Result<Vec<u8>, String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let len = self.scheme()?.public_key_len();
        if self.everyday_public_key_base64.len() != len.div_ceil(3) * 4 {
            return Err("invalid everyday key length".into());
        }
        let key = STANDARD
            .decode(&self.everyday_public_key_base64)
            .map_err(|_| "invalid everyday key encoding".to_owned())?;
        if key.len() != len {
            return Err("invalid everyday key length".into());
        }
        Ok(key)
    }
    fn validate(&self) -> Result<(), String> {
        if self.epoch != 0 && self.initial_limit.is_some() {
            return Err("only first appointment can select a spending limit".into());
        }
        if let Some(r) = &self.rotation {
            if self.epoch == 0
                || r.next_root_hex.len() != 2 * root_accounts::ROOT.public_key_len()
                || r.acceptance_base64.len() != root_accounts::ROOT.signature_len().div_ceil(3) * 4
            {
                return Err("invalid root rotation epoch or width".into());
            }
        }
        validate_text_field("appointment.account", &self.account)?;
        if self.consent_signature_base64.len() != self.scheme()?.signature_len().div_ceil(3) * 4 {
            return Err("invalid appointment consent width".into());
        }
        self.everyday_key().map(|_| ())
    }
    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "account={}\nepoch={}\neveryday_public_key_base64={}\nconsent_signature_base64={}\n",
            self.account,
            self.epoch,
            self.everyday_public_key_base64,
            self.consent_signature_base64
        )
        .into_bytes();
        if let Some(limit) = self.initial_limit {
            bytes.extend_from_slice(&limit.to_be_bytes());
        }
        if let Some(scheme) = &self.everyday_scheme {
            bytes.extend_from_slice(&(scheme.len() as u32).to_be_bytes());
            bytes.extend_from_slice(scheme.as_bytes());
        }
        if let Some(rotation) = &self.rotation {
            bytes.extend_from_slice(root_accounts::ROTATION_CONTEXT);
            bytes.extend(serde_json::to_vec(rotation).expect("rotation witness"));
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootPayment {
    pub account: String,
    pub epoch: u64,
    pub recipient: String,
    pub amount: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memos: Vec<PaymentMemo>,
    /// Absent for a direct root recovery after everyday scheme retirement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_approval: Option<String>,
}

impl RootPayment {
    pub fn approval_bytes(
        &self,
        chain: &str,
        digest: &str,
        version: u32,
        sequence: u64,
        fee: u64,
    ) -> Vec<u8> {
        let mut bytes = serde_json::to_vec(&(
            chain,
            digest,
            version,
            "root_native_payment",
            2u8,
            &self.account,
            self.epoch,
            sequence,
            fee,
            &self.recipient,
            self.amount,
        ))
        .expect("scalar payment fields");
        if !self.memos.is_empty() {
            bytes.extend(serde_json::to_vec(&self.memos).expect("payment memos"));
        }
        bytes
    }
}

/// Unwrap a single retired, address-bound native object to the same owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoverOwnedObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebind_descriptor: Option<String>,
    pub account: String,
    pub epoch: u64,
    pub input: OwnedObjectRef,
    pub asset: String,
    pub amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastPayGuardEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    pub account: String,
    pub epoch: u64,
    pub enabled: bool,
}

impl FastPayGuardEdit {
    /// The original on/off form selects a zero everyday allowance when enabled.
    pub fn spending_limit(&self) -> Option<u64> {
        self.enabled.then_some(self.limit.unwrap_or(0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FundProtection {
    pub funder: String,
    pub recipient: String,
    pub amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "operation")]
pub enum AssetTransactionOperation {
    #[serde(rename = "root_native_payment")]
    RootPayment(RootPayment),
    #[serde(rename = "recover_owned_object_v1")]
    RecoverOwnedObject(RecoverOwnedObject),
    #[serde(rename = "fund_protection")]
    FundProtection(FundProtection),
    #[serde(rename = "appoint_everyday_key")]
    AppointEverydayKey(EverydayKeyAppointment),
    #[serde(rename = "set_fastpay_guard")]
    SetFastPayGuard(FastPayGuardEdit),
    #[serde(rename = "replace_everyday_key")]
    ReplaceEverydayKey(EverydayKeyAppointment),
    #[serde(rename = "yolo_target_register_v1")]
    YoloTargetRegisterV1(YoloTargetRegisterOperationV1),
    #[serde(rename = "yolo_target_submit_v1")]
    YoloTargetSubmitV1(YoloTargetSubmitOperationV1),
    #[serde(rename = "asset_create")]
    AssetCreate(AssetCreateOperation),
    #[serde(rename = "trust_set")]
    TrustSet(TrustSetOperation),
    #[serde(rename = "issued_payment")]
    IssuedPayment(IssuedPaymentOperation),
    #[serde(rename = "issued_payment_v2")]
    IssuedPaymentV2(IssuedPaymentV2Operation),
    #[serde(rename = "account_set")]
    AccountSet(AccountSetOperation),
    #[serde(rename = "asset_burn")]
    AssetBurn(AssetBurnOperation),
    #[serde(rename = "asset_clawback")]
    AssetClawback(AssetClawbackOperation),
    #[serde(rename = "nav_asset_register")]
    NavAssetRegister(NavAssetRegisterOperation),
    #[serde(rename = "nav_reserve_submit")]
    NavReserveSubmit(NavReserveSubmitOperation),
    #[serde(rename = "nav_reserve_challenge")]
    NavReserveChallenge(NavReserveChallengeOperation),
    #[serde(rename = "nav_epoch_finalize")]
    NavEpochFinalize(NavEpochFinalizeOperation),
    #[serde(rename = "market_ops_policy_register")]
    MarketOpsPolicyRegister(MarketOpsPolicyRegisterOperation),
    #[serde(rename = "market_ops_finalize")]
    MarketOpsFinalize(MarketOpsFinalizeOperation),
    #[serde(rename = "fx_fix_register_v1")]
    FxFixRegisterV1(FxFixRegisterOperationV1),
    #[serde(rename = "fx_fix_pause_v1")]
    FxFixPauseV1(FxFixPauseOperationV1),
    #[serde(rename = "fx_fix_reservation_create_v1")]
    FxFixReservationCreateV1(FxFixReservationCreateOperationV1),
    #[serde(rename = "fx_fix_reservation_release_v1")]
    FxFixReservationReleaseV1(FxFixReservationReleaseOperationV1),
    #[serde(rename = "nav_mint_at_nav")]
    NavMintAtNav(NavMintAtNavOperation),
    #[serde(rename = "nav_redeem_at_nav")]
    NavRedeemAtNav(NavRedeemAtNavOperation),
    #[serde(rename = "nav_halt")]
    NavHalt(NavHaltOperation),
    #[serde(rename = "nav_profile_register")]
    NavProfileRegister(NavProfileRegisterOperation),
    #[serde(rename = "nav_redeem_settle")]
    NavRedeemSettle(NavRedeemSettleOperation),
    #[serde(rename = "nav_reserve_attest")]
    NavReserveAttest(NavReserveAttestOperation),
    #[serde(rename = "nav_attestor_register")]
    NavAttestorRegister(NavAttestorRegisterOperation),
    #[serde(rename = "vault_bridge_deposit_propose")]
    VaultBridgeDepositPropose(VaultBridgeDepositProposeOperation),
    #[serde(rename = "vault_bridge_deposit_challenge")]
    VaultBridgeDepositChallenge(VaultBridgeDepositChallengeOperation),
    #[serde(rename = "vault_bridge_deposit_attest")]
    VaultBridgeDepositAttest(VaultBridgeDepositAttestOperation),
    #[serde(rename = "vault_bridge_deposit_finalize")]
    VaultBridgeDepositFinalize(VaultBridgeDepositFinalizeOperation),
    #[serde(rename = "solana_bridge_proof_v1")]
    SolanaBridgeProof(SolanaProofOperation),
    #[serde(rename = "vault_bridge_deposit_claim")]
    VaultBridgeDepositClaim(VaultBridgeDepositClaimOperation),
    #[serde(rename = "vault_bridge_fast_ingress_lifecycle")]
    VaultBridgeFastIngressLifecycle(VaultBridgeFastIngressLifecycleOperation),
    #[serde(rename = "vault_bridge_receipt_submit")]
    VaultBridgeReceiptSubmit(VaultBridgeReceiptSubmitOperation),
    #[serde(rename = "vault_bridge_receipt_count")]
    VaultBridgeReceiptCount(VaultBridgeReceiptCountOperation),
    #[serde(rename = "vault_bridge_mint_from_receipts")]
    VaultBridgeMintFromReceipts(VaultBridgeMintFromReceiptsOperation),
    #[serde(rename = "vault_bridge_burn_to_redeem")]
    VaultBridgeBurnToRedeem(VaultBridgeBurnToRedeemOperation),
    #[serde(rename = "vault_bridge_redeem_settle")]
    VaultBridgeRedeemSettle(VaultBridgeRedeemSettleOperation),
    #[serde(rename = "vault_bridge_bucket_impair")]
    VaultBridgeBucketImpair(VaultBridgeBucketImpairOperation),
    #[serde(rename = "vault_bridge_nav_subscription_allocate")]
    VaultBridgeNavSubscriptionAllocate(VaultBridgeNavSubscriptionAllocateOperation),
    #[serde(rename = "pftl_uniswap_route_init")]
    PftlUniswapRouteInit(PftlUniswapRouteInitOperation),
    #[serde(rename = "pftl_uniswap_primary_subscribe")]
    PftlUniswapPrimarySubscribe(PftlUniswapPrimarySubscribeOperation),
    #[serde(rename = "pftl_uniswap_route_init_v2")]
    PftlUniswapRouteInitV2(PftlUniswapRouteInitV2Operation),
    #[serde(rename = "pftl_uniswap_order_reserve")]
    PftlUniswapOrderReserve(PftlUniswapOrderReserveOperation),
    #[serde(rename = "pftl_uniswap_order_release")]
    PftlUniswapOrderRelease(PftlUniswapOrderReleaseOperation),
    #[serde(rename = "pftl_uniswap_primary_subscribe_v2")]
    PftlUniswapPrimarySubscribeV2(PftlUniswapPrimarySubscribeV2Operation),
    #[serde(rename = "pftl_uniswap_redemption_fund")]
    PftlUniswapRedemptionFund(PftlUniswapRedemptionFundOperation),
    #[serde(rename = "pftl_uniswap_primary_redeem")]
    PftlUniswapPrimaryRedeem(PftlUniswapPrimaryRedeemOperation),
    #[serde(rename = "pftl_uniswap_route_epoch_advance")]
    PftlUniswapRouteEpochAdvance(PftlUniswapRouteEpochAdvanceOperation),
    #[serde(rename = "pftl_uniswap_route_pause")]
    PftlUniswapRoutePause(PftlUniswapRoutePauseOperation),
    #[serde(rename = "pftl_uniswap_export_debit")]
    PftlUniswapExportDebit(PftlUniswapExportDebitOperation),
    #[serde(rename = "pftl_uniswap_destination_consume")]
    PftlUniswapDestinationConsume(PftlUniswapDestinationConsumeOperation),
    #[serde(rename = "pftl_uniswap_refund_source")]
    PftlUniswapRefundSource(PftlUniswapRefundSourceOperation),
    #[serde(rename = "pftl_uniswap_return_import")]
    PftlUniswapReturnImport(PftlUniswapReturnImportOperation),
    #[serde(rename = "pftl_uniswap_route_bridge_policy_update")]
    PftlUniswapRouteBridgePolicyUpdate(PftlUniswapRouteBridgePolicyUpdateOperation),
    #[serde(rename = "external_lane_release_v1")]
    ExternalLaneReleaseV1(ExternalLaneReleaseOperationV1),
    #[serde(rename = "external_lane_export_v1")]
    ExternalLaneExportV1(ExternalLaneExportOperationV1),
    #[serde(rename = "bridge_hold_claim")]
    BridgeHoldClaim(BridgeHoldClaimOperation),
    #[serde(rename = "bridge_hold_return")]
    BridgeHoldReturn(BridgeHoldReturnOperation),
    #[serde(rename = "arc_header_sync_v1")]
    ArcHeaderSync(ArcHeaderSyncOperation),
    #[serde(rename = "arc_deposit_cancel_v1")]
    ArcDepositCancel(ArcDepositCancelOperation),
}

impl<'de> Deserialize<'de> for AssetTransactionOperation {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let mut value = serde_json::Value::deserialize(deserializer)?;
        let operation = value
            .as_object_mut()
            .and_then(|object| object.remove("operation"))
            .ok_or_else(|| serde::de::Error::custom("missing operation"))?;
        let operation = operation
            .as_str()
            .ok_or_else(|| serde::de::Error::custom("operation must be a string"))?;
        macro_rules! decode_operation {
            ($operation_type:ty, $variant:ident) => {
                serde_json::from_value::<$operation_type>(value)
                    .map(Self::$variant)
                    .map_err(serde::de::Error::custom)
            };
        }
        match operation {
            "yolo_target_register_v1" => {
                decode_operation!(YoloTargetRegisterOperationV1, YoloTargetRegisterV1)
            }
            "yolo_target_submit_v1" => {
                decode_operation!(YoloTargetSubmitOperationV1, YoloTargetSubmitV1)
            }
            "asset_create" => decode_operation!(AssetCreateOperation, AssetCreate),
            "trust_set" => decode_operation!(TrustSetOperation, TrustSet),
            "issued_payment" => decode_operation!(IssuedPaymentOperation, IssuedPayment),
            "issued_payment_v2" => {
                decode_operation!(IssuedPaymentV2Operation, IssuedPaymentV2)
            }
            #[cfg(feature = "new-devnet-accounts")]
            "appoint_everyday_key" => decode_operation!(EverydayKeyAppointment, AppointEverydayKey),
            #[cfg(feature = "new-devnet-accounts")]
            #[cfg(feature = "new-devnet-accounts")]
            "recover_owned_object_v1" if cfg!(feature = "new-devnet-accounts") => {
                decode_operation!(RecoverOwnedObject, RecoverOwnedObject)
            }
            "root_native_payment" => decode_operation!(RootPayment, RootPayment),
            "set_fastpay_guard" => decode_operation!(FastPayGuardEdit, SetFastPayGuard),
            #[cfg(feature = "new-devnet-accounts")]
            "replace_everyday_key" => decode_operation!(EverydayKeyAppointment, ReplaceEverydayKey),
            #[cfg(feature = "new-devnet-accounts")]
            "fund_protection" => decode_operation!(FundProtection, FundProtection),
            "account_set" => decode_operation!(AccountSetOperation, AccountSet),
            "asset_burn" => decode_operation!(AssetBurnOperation, AssetBurn),
            "asset_clawback" => decode_operation!(AssetClawbackOperation, AssetClawback),
            "nav_asset_register" => {
                decode_operation!(NavAssetRegisterOperation, NavAssetRegister)
            }
            "nav_reserve_submit" => {
                decode_operation!(NavReserveSubmitOperation, NavReserveSubmit)
            }
            "nav_reserve_challenge" => {
                decode_operation!(NavReserveChallengeOperation, NavReserveChallenge)
            }
            "nav_epoch_finalize" => {
                decode_operation!(NavEpochFinalizeOperation, NavEpochFinalize)
            }
            "market_ops_policy_register" => {
                decode_operation!(MarketOpsPolicyRegisterOperation, MarketOpsPolicyRegister)
            }
            "market_ops_finalize" => {
                decode_operation!(MarketOpsFinalizeOperation, MarketOpsFinalize)
            }
            "fx_fix_register_v1" => {
                decode_operation!(FxFixRegisterOperationV1, FxFixRegisterV1)
            }
            "fx_fix_pause_v1" => decode_operation!(FxFixPauseOperationV1, FxFixPauseV1),
            "fx_fix_reservation_create_v1" => {
                decode_operation!(FxFixReservationCreateOperationV1, FxFixReservationCreateV1)
            }
            "fx_fix_reservation_release_v1" => decode_operation!(
                FxFixReservationReleaseOperationV1,
                FxFixReservationReleaseV1
            ),
            "nav_mint_at_nav" => decode_operation!(NavMintAtNavOperation, NavMintAtNav),
            "nav_redeem_at_nav" => decode_operation!(NavRedeemAtNavOperation, NavRedeemAtNav),
            "nav_halt" => decode_operation!(NavHaltOperation, NavHalt),
            "nav_profile_register" => {
                decode_operation!(NavProfileRegisterOperation, NavProfileRegister)
            }
            "nav_redeem_settle" => {
                decode_operation!(NavRedeemSettleOperation, NavRedeemSettle)
            }
            "nav_reserve_attest" => {
                decode_operation!(NavReserveAttestOperation, NavReserveAttest)
            }
            "nav_attestor_register" => {
                decode_operation!(NavAttestorRegisterOperation, NavAttestorRegister)
            }
            "arc_header_sync_v1" => decode_operation!(ArcHeaderSyncOperation, ArcHeaderSync),
            "arc_deposit_cancel_v1" => {
                decode_operation!(ArcDepositCancelOperation, ArcDepositCancel)
            }
            "vault_bridge_deposit_propose" => decode_operation!(
                VaultBridgeDepositProposeOperation,
                VaultBridgeDepositPropose
            ),
            "vault_bridge_deposit_challenge" => decode_operation!(
                VaultBridgeDepositChallengeOperation,
                VaultBridgeDepositChallenge
            ),
            "vault_bridge_deposit_attest" => {
                decode_operation!(VaultBridgeDepositAttestOperation, VaultBridgeDepositAttest)
            }
            "vault_bridge_deposit_finalize" => decode_operation!(
                VaultBridgeDepositFinalizeOperation,
                VaultBridgeDepositFinalize
            ),
            "solana_bridge_proof_v1" => decode_operation!(SolanaProofOperation, SolanaBridgeProof),
            "vault_bridge_deposit_claim" => {
                decode_operation!(VaultBridgeDepositClaimOperation, VaultBridgeDepositClaim)
            }
            "vault_bridge_fast_ingress_lifecycle" => decode_operation!(
                VaultBridgeFastIngressLifecycleOperation,
                VaultBridgeFastIngressLifecycle
            ),
            "vault_bridge_receipt_submit" => {
                decode_operation!(VaultBridgeReceiptSubmitOperation, VaultBridgeReceiptSubmit)
            }
            "vault_bridge_receipt_count" => {
                decode_operation!(VaultBridgeReceiptCountOperation, VaultBridgeReceiptCount)
            }
            "vault_bridge_mint_from_receipts" => decode_operation!(
                VaultBridgeMintFromReceiptsOperation,
                VaultBridgeMintFromReceipts
            ),
            "vault_bridge_burn_to_redeem" => {
                decode_operation!(VaultBridgeBurnToRedeemOperation, VaultBridgeBurnToRedeem)
            }
            "vault_bridge_redeem_settle" => {
                decode_operation!(VaultBridgeRedeemSettleOperation, VaultBridgeRedeemSettle)
            }
            "vault_bridge_bucket_impair" => {
                decode_operation!(VaultBridgeBucketImpairOperation, VaultBridgeBucketImpair)
            }
            "vault_bridge_nav_subscription_allocate" => decode_operation!(
                VaultBridgeNavSubscriptionAllocateOperation,
                VaultBridgeNavSubscriptionAllocate
            ),
            "pftl_uniswap_route_init" => {
                decode_operation!(PftlUniswapRouteInitOperation, PftlUniswapRouteInit)
            }
            "pftl_uniswap_primary_subscribe" => decode_operation!(
                PftlUniswapPrimarySubscribeOperation,
                PftlUniswapPrimarySubscribe
            ),
            "pftl_uniswap_route_init_v2" => {
                decode_operation!(PftlUniswapRouteInitV2Operation, PftlUniswapRouteInitV2)
            }
            "pftl_uniswap_order_reserve" => {
                decode_operation!(PftlUniswapOrderReserveOperation, PftlUniswapOrderReserve)
            }
            "pftl_uniswap_order_release" => {
                decode_operation!(PftlUniswapOrderReleaseOperation, PftlUniswapOrderRelease)
            }
            "pftl_uniswap_primary_subscribe_v2" => decode_operation!(
                PftlUniswapPrimarySubscribeV2Operation,
                PftlUniswapPrimarySubscribeV2
            ),
            "pftl_uniswap_redemption_fund" => decode_operation!(
                PftlUniswapRedemptionFundOperation,
                PftlUniswapRedemptionFund
            ),
            "pftl_uniswap_primary_redeem" => {
                decode_operation!(PftlUniswapPrimaryRedeemOperation, PftlUniswapPrimaryRedeem)
            }
            "pftl_uniswap_route_epoch_advance" => decode_operation!(
                PftlUniswapRouteEpochAdvanceOperation,
                PftlUniswapRouteEpochAdvance
            ),
            "pftl_uniswap_route_pause" => {
                decode_operation!(PftlUniswapRoutePauseOperation, PftlUniswapRoutePause)
            }
            "pftl_uniswap_export_debit" => {
                decode_operation!(PftlUniswapExportDebitOperation, PftlUniswapExportDebit)
            }
            "pftl_uniswap_destination_consume" => decode_operation!(
                PftlUniswapDestinationConsumeOperation,
                PftlUniswapDestinationConsume
            ),
            "pftl_uniswap_refund_source" => {
                decode_operation!(PftlUniswapRefundSourceOperation, PftlUniswapRefundSource)
            }
            "pftl_uniswap_return_import" => {
                decode_operation!(PftlUniswapReturnImportOperation, PftlUniswapReturnImport)
            }
            "pftl_uniswap_route_bridge_policy_update" => decode_operation!(
                PftlUniswapRouteBridgePolicyUpdateOperation,
                PftlUniswapRouteBridgePolicyUpdate
            ),
            "external_lane_release_v1" => {
                decode_operation!(ExternalLaneReleaseOperationV1, ExternalLaneReleaseV1)
            }
            "external_lane_export_v1" => {
                decode_operation!(ExternalLaneExportOperationV1, ExternalLaneExportV1)
            }
            "bridge_hold_claim" => {
                decode_operation!(BridgeHoldClaimOperation, BridgeHoldClaim)
            }
            "bridge_hold_return" => {
                decode_operation!(BridgeHoldReturnOperation, BridgeHoldReturn)
            }
            other => Err(serde::de::Error::custom(format!(
                "unknown asset operation `{other}`"
            ))),
        }
    }
}

impl AssetTransactionOperation {
    pub fn requires_root_profile(&self) -> bool {
        self.is_root_control() || matches!(self, Self::FundProtection(_))
    }

    pub fn root_control_epoch(&self) -> Option<u64> {
        match self {
            Self::AppointEverydayKey(op) | Self::ReplaceEverydayKey(op) => Some(op.epoch),
            Self::RecoverOwnedObject(op) => Some(op.epoch),
            Self::RootPayment(op) => Some(op.epoch),
            Self::SetFastPayGuard(op) => Some(op.epoch),
            _ => None,
        }
    }

    pub fn is_key_edit(&self) -> bool {
        matches!(
            self,
            Self::AppointEverydayKey(_) | Self::ReplaceEverydayKey(_) | Self::SetFastPayGuard(_)
        )
    }

    pub fn is_root_control(&self) -> bool {
        self.root_control_epoch().is_some()
    }

    pub fn can_use_prepaid_edit(&self, source: &Account) -> bool {
        let Some(auth) = &source.root_authority else {
            return false;
        };
        match self {
            Self::ReplaceEverydayKey(_) => true,
            Self::SetFastPayGuard(edit) if edit.enabled => {
                !auth.epochs.last().is_some_and(|row| row.guard)
                    || edit
                        .spending_limit()
                        .is_some_and(|limit| auth.spending.limit.is_some_and(|old| limit < old))
            }
            _ => false,
        }
    }

    pub fn has_prepaid_edit(&self, source: &Account) -> bool {
        self.can_use_prepaid_edit(source)
            && source.root_authority.as_ref().is_some_and(|a| a.free_edit)
    }

    /// A protective edit uses its ear-marked fees before the spendable balance.
    pub fn spendable_fee(&self, source: &Account, fee: u64) -> u64 {
        if self.can_use_prepaid_edit(source) {
            fee.saturating_sub(
                source
                    .root_authority
                    .as_ref()
                    .map_or(0, |auth| auth.protection_fees),
            )
        } else {
            fee
        }
    }

    pub fn transaction_kind(&self) -> &'static str {
        match self {
            Self::YoloTargetRegisterV1(_) => YOLO_TARGET_REGISTER_TRANSACTION_KIND_V1,
            Self::YoloTargetSubmitV1(_) => YOLO_TARGET_SUBMIT_TRANSACTION_KIND_V1,
            Self::AssetCreate(_) => ASSET_CREATE_TRANSACTION_KIND,
            Self::TrustSet(_) => TRUST_SET_TRANSACTION_KIND,
            Self::IssuedPayment(_) => ISSUED_PAYMENT_TRANSACTION_KIND,
            Self::IssuedPaymentV2(_) => ISSUED_PAYMENT_V2_TRANSACTION_KIND,
            Self::FundProtection(_) => "fund_protection",
            Self::AppointEverydayKey(_) => "appoint_everyday_key",
            Self::ReplaceEverydayKey(_) => "replace_everyday_key",
            Self::RecoverOwnedObject(_) => "recover_owned_object_v1",
            Self::RootPayment(_) => "root_native_payment",
            Self::SetFastPayGuard(_) => "set_fastpay_guard",
            Self::AccountSet(_) => ACCOUNT_SET_TRANSACTION_KIND,
            Self::AssetBurn(_) => ASSET_BURN_TRANSACTION_KIND,
            Self::AssetClawback(_) => ASSET_CLAWBACK_TRANSACTION_KIND,
            Self::NavAssetRegister(_) => NAV_ASSET_REGISTER_TRANSACTION_KIND,
            Self::NavReserveSubmit(_) => NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            Self::NavReserveChallenge(_) => NAV_RESERVE_CHALLENGE_TRANSACTION_KIND,
            Self::NavEpochFinalize(_) => NAV_EPOCH_FINALIZE_TRANSACTION_KIND,
            Self::MarketOpsPolicyRegister(_) => MARKET_OPS_POLICY_REGISTER_TRANSACTION_KIND,
            Self::MarketOpsFinalize(_) => MARKET_OPS_FINALIZE_TRANSACTION_KIND,
            Self::FxFixRegisterV1(_) => FX_FIX_REGISTER_TRANSACTION_KIND_V1,
            Self::FxFixPauseV1(_) => FX_FIX_PAUSE_TRANSACTION_KIND_V1,
            Self::FxFixReservationCreateV1(_) => FX_FIX_RESERVATION_CREATE_TRANSACTION_KIND_V1,
            Self::FxFixReservationReleaseV1(_) => FX_FIX_RESERVATION_RELEASE_TRANSACTION_KIND_V1,
            Self::NavMintAtNav(_) => NAV_MINT_AT_NAV_TRANSACTION_KIND,
            Self::NavRedeemAtNav(_) => NAV_REDEEM_AT_NAV_TRANSACTION_KIND,
            Self::NavHalt(_) => NAV_HALT_TRANSACTION_KIND,
            Self::NavProfileRegister(_) => NAV_PROFILE_REGISTER_TRANSACTION_KIND,
            Self::NavRedeemSettle(_) => NAV_REDEEM_SETTLE_TRANSACTION_KIND,
            Self::NavReserveAttest(_) => NAV_RESERVE_ATTEST_TRANSACTION_KIND,
            Self::NavAttestorRegister(_) => NAV_ATTESTOR_REGISTER_TRANSACTION_KIND,
            Self::ArcHeaderSync(_) => ARC_HEADER_SYNC_V1,
            Self::ArcDepositCancel(_) => ARC_DEPOSIT_CANCEL_V1,
            Self::VaultBridgeDepositPropose(_) => VAULT_BRIDGE_DEPOSIT_PROPOSE_TRANSACTION_KIND,
            Self::VaultBridgeDepositChallenge(_) => VAULT_BRIDGE_DEPOSIT_CHALLENGE_TRANSACTION_KIND,
            Self::VaultBridgeDepositAttest(_) => VAULT_BRIDGE_DEPOSIT_ATTEST_TRANSACTION_KIND,
            Self::VaultBridgeDepositFinalize(_) => VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND,
            Self::SolanaBridgeProof(_) => "solana_bridge_proof_v1",
            Self::VaultBridgeDepositClaim(_) => VAULT_BRIDGE_DEPOSIT_CLAIM_TRANSACTION_KIND,
            Self::VaultBridgeFastIngressLifecycle(_) => {
                VAULT_BRIDGE_FAST_INGRESS_LIFECYCLE_TRANSACTION_KIND
            }
            Self::VaultBridgeReceiptSubmit(_) => VAULT_BRIDGE_RECEIPT_SUBMIT_TRANSACTION_KIND,
            Self::VaultBridgeReceiptCount(_) => VAULT_BRIDGE_RECEIPT_COUNT_TRANSACTION_KIND,
            Self::VaultBridgeMintFromReceipts(_) => {
                VAULT_BRIDGE_MINT_FROM_RECEIPTS_TRANSACTION_KIND
            }
            Self::VaultBridgeBurnToRedeem(_) => VAULT_BRIDGE_BURN_TO_REDEEM_TRANSACTION_KIND,
            Self::VaultBridgeRedeemSettle(_) => VAULT_BRIDGE_REDEEM_SETTLE_TRANSACTION_KIND,
            Self::VaultBridgeBucketImpair(_) => VAULT_BRIDGE_BUCKET_IMPAIR_TRANSACTION_KIND,
            Self::VaultBridgeNavSubscriptionAllocate(_) => {
                VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND
            }
            Self::PftlUniswapRouteInit(_) => PFTL_UNISWAP_ROUTE_INIT_TRANSACTION_KIND,
            Self::PftlUniswapPrimarySubscribe(_) => PFTL_UNISWAP_PRIMARY_SUBSCRIBE_TRANSACTION_KIND,
            Self::PftlUniswapRouteInitV2(_) => PFTL_UNISWAP_ROUTE_INIT_V2_TRANSACTION_KIND,
            Self::PftlUniswapOrderReserve(_) => PFTL_UNISWAP_ORDER_RESERVE_TRANSACTION_KIND,
            Self::PftlUniswapOrderRelease(_) => PFTL_UNISWAP_ORDER_RELEASE_TRANSACTION_KIND,
            Self::PftlUniswapPrimarySubscribeV2(_) => {
                PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND
            }
            Self::PftlUniswapRedemptionFund(_) => PFTL_UNISWAP_REDEMPTION_FUND_TRANSACTION_KIND,
            Self::PftlUniswapPrimaryRedeem(_) => PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
            Self::PftlUniswapRouteEpochAdvance(_) => {
                PFTL_UNISWAP_ROUTE_EPOCH_ADVANCE_TRANSACTION_KIND
            }
            Self::PftlUniswapRoutePause(_) => PFTL_UNISWAP_ROUTE_PAUSE_TRANSACTION_KIND,
            Self::PftlUniswapExportDebit(_) => PFTL_UNISWAP_EXPORT_DEBIT_TRANSACTION_KIND,
            Self::PftlUniswapDestinationConsume(_) => {
                PFTL_UNISWAP_DESTINATION_CONSUME_TRANSACTION_KIND
            }
            Self::PftlUniswapRefundSource(_) => PFTL_UNISWAP_REFUND_SOURCE_TRANSACTION_KIND,
            Self::PftlUniswapReturnImport(_) => PFTL_UNISWAP_RETURN_IMPORT_TRANSACTION_KIND,
            Self::PftlUniswapRouteBridgePolicyUpdate(_) => {
                PFTL_UNISWAP_ROUTE_BRIDGE_POLICY_UPDATE_TRANSACTION_KIND
            }
            Self::ExternalLaneReleaseV1(_) => EXTERNAL_LANE_RELEASE_TRANSACTION_KIND_V1,
            Self::ExternalLaneExportV1(_) => EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1,
            Self::BridgeHoldClaim(_) => BRIDGE_HOLD_CLAIM_TRANSACTION_KIND,
            Self::BridgeHoldReturn(_) => BRIDGE_HOLD_RETURN_TRANSACTION_KIND,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer("")
    }

    pub fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        match self {
            Self::YoloTargetRegisterV1(operation) => operation.validate(),
            Self::YoloTargetSubmitV1(operation) => operation.validate(),
            Self::AssetCreate(operation) => operation.validate(),
            Self::TrustSet(operation) => operation.validate(),
            Self::IssuedPayment(operation) => operation.validate(),
            Self::IssuedPaymentV2(operation) => operation.validate(),
            Self::AppointEverydayKey(op) | Self::ReplaceEverydayKey(op) => op.validate(),
            Self::RecoverOwnedObject(op) => {
                if !root_accounts::RootAddress::is_canonical(&op.account)
                    || op.epoch == 0
                    || op.amount == 0
                    || op.input.version == 0
                {
                    return Err("invalid object recovery terms".into());
                }
                if op.asset != "PFT" {
                    validate_lower_hex_len(
                        "recover_owned_object.asset",
                        &op.asset,
                        ISSUED_ASSET_ID_HEX_LEN,
                    )?;
                }
                if let Some(encoded) = &op.rebind_descriptor {
                    let bytes = postfiat_crypto_provider::hex_to_bytes(encoded)
                        .map_err(|_| "invalid replacement descriptor")?;
                    let object = root_accounts::object_key::ObjectKey::decode(&bytes)
                        .ok_or("invalid replacement descriptor")?;
                    if object.owner.to_string() != op.account
                        || postfiat_crypto_provider::bytes_to_hex(&bytes) != *encoded
                    {
                        return Err("replacement descriptor must name the recovery owner".into());
                    }
                }
                validate_lower_hex_len("recover_owned_object.input.id", &op.input.id, 64)
            }
            Self::RootPayment(op) => {
                if !root_accounts::RootAddress::is_canonical(&op.account)
                    || !root_accounts::RootAddress::is_canonical(&op.recipient)
                    || op.amount == 0
                {
                    return Err(
                        "root payment requires canonical addresses and a positive amount".into(),
                    );
                }
                validate_native_payment_memos(&op.memos)?;
                if let Some(sig) = &op.everyday_approval {
                    validate_everyday_approval("payment.everyday_approval", sig)?;
                }
                Ok(())
            }
            Self::SetFastPayGuard(op) => {
                if !op.enabled && op.limit.is_some() {
                    return Err("a disabled guard cannot specify a limit".into());
                }
                validate_text_field("guard.account", &op.account)
            }
            Self::FundProtection(op) => {
                if !root_accounts::RootAddress::is_canonical(&op.funder)
                    || !root_accounts::RootAddress::is_canonical(&op.recipient)
                    || op.amount == 0
                {
                    return Err(
                        "fund_protection requires a root recipient and a positive amount".into(),
                    );
                }
                Ok(())
            }
            Self::AccountSet(operation) => operation.validate(),
            Self::AssetBurn(operation) => operation.validate(),
            Self::AssetClawback(operation) => operation.validate(),
            Self::NavAssetRegister(operation) => operation.validate(),
            Self::NavReserveSubmit(operation) => operation.validate(),
            Self::NavReserveChallenge(operation) => operation.validate(),
            Self::NavEpochFinalize(operation) => operation.validate(),
            Self::MarketOpsPolicyRegister(operation) => operation.validate(),
            Self::MarketOpsFinalize(operation) => operation.validate(),
            Self::FxFixRegisterV1(operation) => operation.validate_for_signer(algorithm),
            Self::FxFixPauseV1(operation) => operation.validate_for_signer(algorithm),
            Self::FxFixReservationCreateV1(operation) => operation.validate_for_signer(algorithm),
            Self::FxFixReservationReleaseV1(operation) => operation.validate_for_signer(algorithm),
            Self::NavMintAtNav(operation) => operation.validate(),
            Self::NavRedeemAtNav(operation) => operation.validate(),
            Self::NavHalt(operation) => operation.validate(),
            Self::NavProfileRegister(operation) => operation.validate(),
            Self::NavRedeemSettle(operation) => operation.validate(),
            Self::NavReserveAttest(operation) => operation.validate(),
            Self::NavAttestorRegister(operation) => operation.validate(),
            Self::ArcHeaderSync(op) => op.validate(),
            Self::ArcDepositCancel(op) => op.validate(),
            Self::VaultBridgeDepositPropose(operation) => operation.validate(),
            Self::VaultBridgeDepositChallenge(operation) => operation.validate(),
            Self::VaultBridgeDepositAttest(operation) => operation.validate(),
            Self::VaultBridgeDepositFinalize(operation) => operation.validate(),
            Self::SolanaBridgeProof(operation) => operation.validate(),
            Self::VaultBridgeDepositClaim(operation) => operation.validate(),
            Self::VaultBridgeFastIngressLifecycle(operation) => operation.validate(),
            Self::VaultBridgeReceiptSubmit(operation) => operation.validate(),
            Self::VaultBridgeReceiptCount(operation) => operation.validate(),
            Self::VaultBridgeMintFromReceipts(operation) => operation.validate(),
            Self::VaultBridgeBurnToRedeem(operation) => operation.validate(),
            Self::VaultBridgeRedeemSettle(operation) => operation.validate_for_signer(algorithm),
            Self::VaultBridgeBucketImpair(operation) => operation.validate(),
            Self::VaultBridgeNavSubscriptionAllocate(operation) => operation.validate(),
            Self::PftlUniswapRouteInit(operation) => operation.validate(),
            Self::PftlUniswapPrimarySubscribe(operation) => operation.validate(),
            Self::PftlUniswapRouteInitV2(operation) => operation.validate(),
            Self::PftlUniswapOrderReserve(operation) => operation.validate(),
            Self::PftlUniswapOrderRelease(operation) => operation.validate(),
            Self::PftlUniswapPrimarySubscribeV2(operation) => operation.validate(),
            Self::PftlUniswapRedemptionFund(operation) => operation.validate(),
            Self::PftlUniswapPrimaryRedeem(operation) => operation.validate(),
            Self::PftlUniswapRouteEpochAdvance(operation) => operation.validate(),
            Self::PftlUniswapRoutePause(operation) => operation.validate(),
            Self::PftlUniswapExportDebit(operation) => operation.validate(),
            Self::PftlUniswapDestinationConsume(operation) => operation.validate(),
            Self::PftlUniswapRefundSource(operation) => operation.validate(),
            Self::PftlUniswapReturnImport(operation) => operation.validate(),
            Self::PftlUniswapRouteBridgePolicyUpdate(operation) => operation.validate(),
            Self::ExternalLaneReleaseV1(operation) => operation.validate_for_signer(algorithm),
            Self::ExternalLaneExportV1(operation) => operation.validate_for_signer(algorithm),
            Self::BridgeHoldClaim(operation) => operation.validate(),
            Self::BridgeHoldReturn(operation) => operation.validate(),
        }
    }

    fn source_matches(&self, source: &str) -> bool {
        self.source_matches_with_legacy_vault_bridge_consume_supply_operator(source, false)
    }

    fn source_matches_with_legacy_vault_bridge_consume_supply_operator(
        &self,
        source: &str,
        allow_legacy_vault_bridge_consume_supply_operator: bool,
    ) -> bool {
        match self {
            Self::YoloTargetRegisterV1(operation) => operation.registrant == source,
            Self::YoloTargetSubmitV1(operation) => operation.submitter == source,
            Self::AssetCreate(operation) => operation.issuer == source,
            Self::TrustSet(operation) => operation.account == source || operation.issuer == source,
            Self::IssuedPayment(operation) => operation.from == source,
            Self::IssuedPaymentV2(operation) => operation.from == source,
            Self::AppointEverydayKey(op) | Self::ReplaceEverydayKey(op) => op.account == source,
            Self::RecoverOwnedObject(op) => op.account == source,
            Self::RootPayment(op) => op.account == source,
            Self::SetFastPayGuard(op) => op.account == source,
            Self::FundProtection(op) => op.funder == source,
            Self::AccountSet(operation) => operation.account == source,
            Self::AssetBurn(operation) => operation.owner == source,
            Self::AssetClawback(operation) => operation.issuer == source,
            Self::NavAssetRegister(operation) => operation.issuer == source,
            Self::NavReserveSubmit(operation) => operation.submitter == source,
            Self::NavReserveChallenge(operation) => operation.challenger == source,
            Self::NavEpochFinalize(operation) => operation.issuer == source,
            Self::MarketOpsPolicyRegister(operation) => operation.issuer == source,
            Self::MarketOpsFinalize(operation) => operation.issuer == source,
            Self::FxFixRegisterV1(operation) => operation.operator == source,
            Self::FxFixPauseV1(operation) => operation.operator == source,
            Self::FxFixReservationCreateV1(operation) => operation.operator == source,
            Self::FxFixReservationReleaseV1(operation) => operation.operator == source,
            Self::NavMintAtNav(operation) => operation.issuer == source,
            Self::NavRedeemAtNav(operation) => operation.owner == source,
            Self::NavHalt(operation) => operation.issuer == source,
            Self::NavProfileRegister(operation) => operation.registrant == source,
            Self::NavRedeemSettle(operation) => operation.issuer == source,
            Self::NavReserveAttest(operation) => operation.attestor == source,
            Self::NavAttestorRegister(operation) => operation.attestor == source,
            Self::ArcHeaderSync(op) => op.submitter == source,
            Self::ArcDepositCancel(op) => op.submitter == source,
            Self::VaultBridgeDepositPropose(operation) => operation.proposer == source,
            Self::VaultBridgeDepositChallenge(operation) => operation.challenger == source,
            Self::VaultBridgeDepositAttest(operation) => operation.attestor == source,
            Self::VaultBridgeDepositFinalize(operation) => operation.finalizer == source,
            Self::SolanaBridgeProof(operation) => operation.submitter == source,
            Self::VaultBridgeDepositClaim(operation) => operation.claimer == source,
            Self::VaultBridgeFastIngressLifecycle(operation) => operation.operator == source,
            Self::VaultBridgeReceiptSubmit(operation) => operation.operator == source,
            Self::VaultBridgeReceiptCount(operation) => operation.operator == source,
            Self::VaultBridgeMintFromReceipts(operation) => operation.issuer == source,
            Self::VaultBridgeBurnToRedeem(operation) => operation.owner == source,
            Self::VaultBridgeRedeemSettle(operation) => {
                operation.issuer_or_redemption_account == source
            }
            Self::VaultBridgeBucketImpair(operation) => operation.operator == source,
            Self::VaultBridgeNavSubscriptionAllocate(operation) => {
                if allow_legacy_vault_bridge_consume_supply_operator
                    && operation.consume_supply_owner.is_some()
                    && operation.operator == source
                {
                    true
                } else {
                    operation
                        .consume_supply_owner
                        .as_ref()
                        .map_or(operation.operator == source, |owner| owner == source)
                }
            }
            Self::PftlUniswapRouteInit(operation) => operation.operator == source,
            Self::PftlUniswapPrimarySubscribe(operation) => operation.subscriber == source,
            Self::PftlUniswapRouteInitV2(operation) => operation.operator == source,
            Self::PftlUniswapOrderReserve(operation) => operation.subscriber == source,
            Self::PftlUniswapOrderRelease(operation) => operation.releaser == source,
            Self::PftlUniswapPrimarySubscribeV2(operation) => operation.subscriber == source,
            Self::PftlUniswapRedemptionFund(operation) => operation.funder == source,
            Self::PftlUniswapPrimaryRedeem(operation) => operation.owner == source,
            Self::PftlUniswapRouteEpochAdvance(operation) => operation.operator == source,
            Self::PftlUniswapRoutePause(operation) => operation.operator == source,
            Self::PftlUniswapExportDebit(operation) => operation.owner == source,
            Self::PftlUniswapDestinationConsume(operation) => operation.operator == source,
            Self::PftlUniswapRefundSource(operation) => operation.operator == source,
            Self::PftlUniswapReturnImport(operation) => operation.operator == source,
            Self::PftlUniswapRouteBridgePolicyUpdate(operation) => operation.issuer == source,
            Self::ExternalLaneReleaseV1(operation) => operation.submitter == source,
            Self::ExternalLaneExportV1(operation) => operation.sender == source,
            Self::BridgeHoldClaim(operation) => operation.recipient == source,
            Self::BridgeHoldReturn(operation) => operation.recipient == source,
        }
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!("operation={}\n", self.transaction_kind()).into_bytes();
        match self {
            Self::YoloTargetRegisterV1(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::YoloTargetSubmitV1(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::AssetCreate(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::TrustSet(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::IssuedPayment(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::IssuedPaymentV2(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::AppointEverydayKey(op) | Self::ReplaceEverydayKey(op) => {
                bytes.extend(op.signing_bytes())
            }
            Self::RecoverOwnedObject(op) => {
                bytes.extend(serde_json::to_vec(op).expect("scalar object terms"))
            }
            Self::RootPayment(op) => {
                bytes.extend(serde_json::to_vec(op).expect("scalar payment fields"))
            }
            Self::SetFastPayGuard(op) => {
                bytes.extend(
                    serde_json::to_vec(&(&op.account, op.epoch, op.enabled)).expect("scalar tuple"),
                );
                if let Some(limit) = op.limit {
                    bytes.extend(limit.to_be_bytes());
                }
            }
            Self::FundProtection(op) => bytes.extend(
                format!(
                    "funder={}\nrecipient={}\namount={}\n",
                    op.funder, op.recipient, op.amount
                )
                .as_bytes(),
            ),
            Self::AccountSet(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::AssetBurn(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::AssetClawback(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::NavAssetRegister(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::NavReserveSubmit(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::NavReserveChallenge(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::NavEpochFinalize(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::MarketOpsPolicyRegister(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::MarketOpsFinalize(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::FxFixRegisterV1(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::FxFixPauseV1(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::FxFixReservationCreateV1(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::FxFixReservationReleaseV1(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::NavMintAtNav(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::NavRedeemAtNav(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::NavHalt(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::NavProfileRegister(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::NavRedeemSettle(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::NavReserveAttest(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::NavAttestorRegister(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::ArcHeaderSync(op) => {
                bytes.extend(serde_json::to_vec(op).expect("Arc transaction fields"))
            }
            Self::ArcDepositCancel(op) => {
                bytes.extend(serde_json::to_vec(op).expect("Arc transaction fields"))
            }
            Self::VaultBridgeDepositPropose(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeDepositChallenge(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeDepositAttest(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeDepositFinalize(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::SolanaBridgeProof(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeDepositClaim(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeFastIngressLifecycle(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeReceiptSubmit(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeReceiptCount(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeMintFromReceipts(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeBurnToRedeem(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeRedeemSettle(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeBucketImpair(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::VaultBridgeNavSubscriptionAllocate(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapRouteInit(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapPrimarySubscribe(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapRouteInitV2(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapOrderReserve(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapOrderRelease(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapPrimarySubscribeV2(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapRedemptionFund(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapPrimaryRedeem(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapRouteEpochAdvance(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapRoutePause(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapExportDebit(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapDestinationConsume(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapRefundSource(operation) => {
                // Invalid envelopes still need an infallible ID for rejection.
                // Never give a malformed tuple the legacy signing preimage.
                match operation.signing_bytes() {
                    Ok(payload) => bytes.extend_from_slice(&payload),
                    Err(_) => {
                        bytes.extend_from_slice(b"invalid_refund_heights_v1\n");
                        bytes.extend_from_slice(
                            &serde_json::to_vec(operation)
                                .expect("refund fields have a canonical JSON encoding"),
                        );
                    }
                }
            }
            Self::PftlUniswapReturnImport(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::PftlUniswapRouteBridgePolicyUpdate(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::ExternalLaneReleaseV1(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::ExternalLaneExportV1(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
            Self::BridgeHoldClaim(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::BridgeHoldReturn(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootBusinessAuthorization {
    pub epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_approval: Option<String>,
}

impl RootBusinessAuthorization {
    pub fn approval_bytes(mut body: Vec<u8>, epoch: u64) -> Vec<u8> {
        body.extend_from_slice(b"postfiat.account.business.approval.v1\0");
        body.push(2);
        body.extend_from_slice(&epoch.to_be_bytes());
        body
    }

    fn append_mode(&self, body: &mut Vec<u8>) {
        body.extend_from_slice(b"postfiat.account.business.root.v1\0");
        body.push(if self.everyday_approval.is_some() {
            2
        } else {
            3
        });
        body.extend_from_slice(&self.epoch.to_be_bytes());
    }

    fn append_witness(&self, body: &mut Vec<u8>) {
        self.append_mode(body);
        if let Some(signature) = &self.everyday_approval {
            body.extend_from_slice(signature.as_bytes());
        }
    }

    fn validate(&self, scheme: &str, source: &str) -> Result<(), String> {
        if !cfg!(feature = "new-devnet-accounts")
            || scheme != root_accounts::ROOT.algorithm_id()
            || !root_accounts::RootAddress::is_canonical(source)
        {
            return Err("business authorization requires a root account business operation".into());
        }
        if let Some(sig) = &self.everyday_approval {
            validate_everyday_approval("asset.everyday_approval", sig)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedAssetTransaction {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub root_business: Option<RootBusinessAuthorization>,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub transaction_kind: String,
    pub signature_algorithm_id: String,
    pub source: String,
    pub fee: u64,
    pub sequence: u64,
    #[serde(flatten)]
    pub operation: AssetTransactionOperation,
}

impl UnsignedAssetTransaction {
    pub fn root_epoch(&self) -> Option<u64> {
        self.root_business
            .as_ref()
            .map(|auth| auth.epoch)
            .or_else(|| self.operation.root_control_epoch())
    }

    pub fn uses_root_authority(&self) -> bool {
        self.root_epoch().is_some()
    }

    pub fn business_approval_bytes(&self, epoch: u64) -> Vec<u8> {
        RootBusinessAuthorization::approval_bytes(self.business_signing_bytes(), epoch)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_legacy_vault_bridge_consume_supply_operator(false)
    }

    pub fn validate_with_legacy_vault_bridge_consume_supply_operator(
        &self,
        allow_legacy_vault_bridge_consume_supply_operator: bool,
    ) -> Result<(), String> {
        self.validate_for_signer(
            allow_legacy_vault_bridge_consume_supply_operator,
            &self.signature_algorithm_id,
        )
    }

    fn validate_for_signer(
        &self,
        allow_legacy_vault_bridge_consume_supply_operator: bool,
        algorithm: &str,
    ) -> Result<(), String> {
        if let Some(auth) = &self.root_business {
            if self.operation.is_root_control() {
                return Err(
                    "business authorization requires a root account business operation".into(),
                );
            }
            auth.validate(&self.signature_algorithm_id, &self.source)?;
        }
        validate_text_field("asset_tx.chain_id", &self.chain_id)?;
        validate_lower_hex_len("asset_tx.genesis_hash", &self.genesis_hash, 96)?;
        if self.protocol_version == 0 {
            return Err("asset_tx.protocol_version must be nonzero".to_string());
        }
        validate_text_field("asset_tx.address_namespace", &self.address_namespace)?;
        validate_text_field("asset_tx.transaction_kind", &self.transaction_kind)?;
        if self.transaction_kind != self.operation.transaction_kind() {
            return Err(format!(
                "asset_tx.transaction_kind must match operation `{}`",
                self.operation.transaction_kind()
            ));
        }
        validate_text_field(
            "asset_tx.signature_algorithm_id",
            &self.signature_algorithm_id,
        )?;
        validate_text_field("asset_tx.source", &self.source)?;
        let role_algorithm = if self.root_business.is_some() {
            root_accounts::EVERYDAY.algorithm_id()
        } else {
            algorithm
        };
        self.operation.validate_for_signer(role_algorithm)?;
        let source_matches = if allow_legacy_vault_bridge_consume_supply_operator {
            self.operation
                .source_matches_with_legacy_vault_bridge_consume_supply_operator(&self.source, true)
        } else {
            self.operation.source_matches(&self.source)
        };
        if !source_matches {
            return Err("asset_tx.source is not authorized by operation fields".to_string());
        }
        Ok(())
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut out = self.business_signing_bytes();
        if let Some(auth) = &self.root_business {
            auth.append_witness(&mut out);
        }
        out
    }

    fn business_signing_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "postfiat.asset_transaction.v1\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nsource={}\nfee={}\nsequence={}\n",
            self.chain_id,
            self.genesis_hash,
            self.protocol_version,
            self.address_namespace,
            self.transaction_kind,
            self.signature_algorithm_id,
            self.source,
            self.fee,
            self.sequence
        )
        .into_bytes();
        out.extend_from_slice(&self.operation.signing_bytes());
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut out);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedAssetTransaction {
    pub unsigned: UnsignedAssetTransaction,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl SignedAssetTransaction {
    pub fn everyday_tx_id(&self) -> Option<String> {
        if !cfg!(feature = "new-devnet-accounts")
            || root_accounts::everyday_scheme(&self.algorithm_id).is_none()
        {
            return None;
        }
        let mut unsigned = self.unsigned.clone();
        if let AssetTransactionOperation::VaultBridgeRedeemSettle(op) = &mut unsigned.operation {
            for attestation in &mut op.withdrawal_observations {
                attestation.signature_hex.clear();
                if let Some(day) = attestation
                    .account_grant
                    .as_mut()
                    .and_then(|g| g.authority.everyday_approval.as_mut())
                {
                    day.clear();
                }
            }
        }
        self.unsigned
            .everyday_intent
            .unwrap_or_default()
            .id(
                &self.unsigned.source,
                &self.algorithm_id,
                &unsigned.signing_bytes(),
            )
            .map(|id| bytes_to_hex(&id))
    }

    pub fn account_intent(&self) -> Option<root_accounts::AccountIntent> {
        if !self.unsigned.uses_root_authority() {
            return None;
        }
        root_accounts::AccountIntent::from_root(&self.unsigned.source, &self.public_key_hex, || {
            if let Some(mode) = &self.unsigned.root_business {
                let mut unsigned = self.unsigned.clone();
                if let AssetTransactionOperation::VaultBridgeRedeemSettle(settle) =
                    &mut unsigned.operation
                {
                    for a in &mut settle.withdrawal_observations {
                        a.signature_hex.clear();
                        if let Some(day) = a
                            .account_grant
                            .as_mut()
                            .and_then(|g| g.authority.everyday_approval.as_mut())
                        {
                            day.clear();
                        }
                    }
                }
                let mut body = unsigned.business_signing_bytes();
                mode.append_mode(&mut body);
                return body;
            }
            let mut unsigned = self.unsigned.clone();
            match &mut unsigned.operation {
                AssetTransactionOperation::AppointEverydayKey(key)
                | AssetTransactionOperation::ReplaceEverydayKey(key) => {
                    key.consent_signature_base64.clear();
                    if let Some(r) = &mut key.rotation {
                        r.acceptance_base64.clear();
                    }
                }
                AssetTransactionOperation::RootPayment(pay) => {
                    if let Some(witness) = &mut pay.everyday_approval {
                        witness.clear();
                    }
                }
                _ => {}
            }
            unsigned.business_signing_bytes()
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_legacy_vault_bridge_consume_supply_operator(false)
    }

    pub fn validate_with_legacy_vault_bridge_consume_supply_operator(
        &self,
        allow_legacy_vault_bridge_consume_supply_operator: bool,
    ) -> Result<(), String> {
        self.validate_for_account_schemes(
            allow_legacy_vault_bridge_consume_supply_operator,
            &account_operation_schemes(&self.algorithm_id, self.unsigned.uses_root_authority()),
        )
    }

    pub fn validate_for_account_schemes(
        &self,
        allow_legacy_vault_bridge_consume_supply_operator: bool,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        self.unsigned.validate_for_signer(
            allow_legacy_vault_bridge_consume_supply_operator,
            allowed.default_scheme().algorithm_id(),
        )?;
        validate_text_field("asset_tx.algorithm_id", &self.algorithm_id)?;
        validate_lower_hex_max(
            "asset_tx.public_key_hex",
            &self.public_key_hex,
            transfer_public_key_hex_cap(allowed),
        )?;
        validate_lower_hex_max(
            "asset_tx.signature_hex",
            &self.signature_hex,
            transfer_signature_hex_cap(allowed),
        )?;
        Ok(())
    }

    pub fn tx_id_preimage_bytes(&self) -> Vec<u8> {
        let mut bytes = self.unsigned.signing_bytes();
        bytes.extend_from_slice(b"algorithm=");
        bytes.extend_from_slice(self.algorithm_id.as_bytes());
        bytes.extend_from_slice(b"\npublic_key=");
        bytes.extend_from_slice(self.public_key_hex.as_bytes());
        bytes.extend_from_slice(b"\nsignature=");
        bytes.extend_from_slice(self.signature_hex.as_bytes());
        bytes.extend_from_slice(b"\n");
        bytes
    }
}

/// The mode and epoch of each owner are covered by both signatures on the swap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum SwapRootAuthority {
    Dual { epoch: u64 },
    Recovery { epoch: u64 },
}

impl SwapRootAuthority {
    pub fn epoch(self) -> u64 {
        match self {
            Self::Dual { epoch } | Self::Recovery { epoch } => epoch,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtomicSwapLeg {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub root_authority: Option<SwapRootAuthority>,
    pub owner: String,
    pub recipient: String,
    pub issuer: String,
    pub asset_id: String,
    pub amount: u64,
    pub sequence: u64,
    pub fee: u64,
}

impl AtomicSwapLeg {
    fn validate(&self, field: &str, algorithm: &str) -> Result<(), String> {
        if self.root_authority.is_some()
            && (!cfg!(feature = "new-devnet-accounts")
                || root_accounts::everyday_scheme(algorithm).is_none())
        {
            return Err(format!(
                "{field} root authority requires an appointed-account swap"
            ));
        }
        validate_signer_address(algorithm, &format!("{field}.owner"), &self.owner)?;
        validate_signer_address(algorithm, &format!("{field}.recipient"), &self.recipient)?;
        validate_signer_address(algorithm, &format!("{field}.issuer"), &self.issuer)?;
        validate_lower_hex_len(
            &format!("{field}.asset_id"),
            &self.asset_id,
            ISSUED_ASSET_ID_HEX_LEN,
        )?;
        if self.amount == 0 {
            return Err(format!("{field}.amount must be nonzero"));
        }
        if self.owner == self.issuer || self.recipient == self.issuer {
            return Err(format!(
                "{field} issuer legs are not supported in atomic swap v1"
            ));
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "owner={}\nrecipient={}\nissuer={}\nasset_id={}\namount={}\nsequence={}\nfee={}\n",
            self.owner,
            self.recipient,
            self.issuer,
            self.asset_id,
            self.amount,
            self.sequence,
            self.fee
        )
        .into_bytes();
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut bytes);
        }
        if let Some(role) = self.root_authority {
            bytes.extend_from_slice(b"swap-account-mode\0");
            bytes.push(match role {
                SwapRootAuthority::Dual { .. } => 2,
                SwapRootAuthority::Recovery { .. } => 3,
            });
            bytes.extend_from_slice(&role.epoch().to_be_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedAtomicSwapTransaction {
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub signature_algorithm_id: String,
    pub rfq_hash: String,
    pub market_envelope_hash: String,
    pub nav_epoch: u64,
    pub expires_at_height: u64,
    pub swap_nonce: String,
    pub leg_0: AtomicSwapLeg,
    pub leg_1: AtomicSwapLeg,
}

impl UnsignedAtomicSwapTransaction {
    pub fn wholly_root_authorized(&self) -> bool {
        self.leg_0.root_authority.is_some() && self.leg_1.root_authority.is_some()
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_for_signer(&self.signature_algorithm_id)
    }

    fn validate_for_signer(&self, algorithm: &str) -> Result<(), String> {
        validate_text_field("atomic_swap.chain_id", &self.chain_id)?;
        validate_lower_hex_len("atomic_swap.genesis_hash", &self.genesis_hash, 96)?;
        if self.protocol_version == 0 {
            return Err("atomic_swap.protocol_version must be nonzero".to_string());
        }
        validate_text_field("atomic_swap.address_namespace", &self.address_namespace)?;
        validate_text_field(
            "atomic_swap.signature_algorithm_id",
            &self.signature_algorithm_id,
        )?;
        validate_lower_hex_len("atomic_swap.rfq_hash", &self.rfq_hash, 96)?;
        validate_lower_hex_len(
            "atomic_swap.market_envelope_hash",
            &self.market_envelope_hash,
            96,
        )?;
        validate_lower_hex_len("atomic_swap.swap_nonce", &self.swap_nonce, 96)?;
        self.leg_0.validate("atomic_swap.leg_0", algorithm)?;
        self.leg_1.validate("atomic_swap.leg_1", algorithm)?;
        if self.leg_0.owner == self.leg_1.owner {
            return Err("atomic_swap owners must differ".to_string());
        }
        if self.leg_0.owner != self.leg_1.recipient || self.leg_1.owner != self.leg_0.recipient {
            return Err("atomic_swap legs must be reciprocal".to_string());
        }
        if self.leg_0.asset_id == self.leg_1.asset_id {
            return Err("atomic_swap assets must differ".to_string());
        }
        if (&self.leg_0.asset_id, &self.leg_0.owner) >= (&self.leg_1.asset_id, &self.leg_1.owner) {
            return Err("atomic_swap legs must use canonical (asset_id, owner) order".to_string());
        }
        Ok(())
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        // The v1 signing layout retains the exact ruled `market_policy_hash`
        // key label even though the wire field names its envelope-hash value.
        let mut bytes = format!(
            "{}\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\nsignature_algorithm_id={}\nrfq_hash={}\nmarket_policy_hash={}\nnav_epoch={}\nexpires_at_height={}\nswap_nonce={}\nleg_0=\n",
            ATOMIC_SWAP_TRANSACTION_SIGNING_DOMAIN,
            self.chain_id,
            self.genesis_hash,
            self.protocol_version,
            self.address_namespace,
            self.signature_algorithm_id,
            self.rfq_hash,
            self.market_envelope_hash,
            self.nav_epoch,
            self.expires_at_height,
            self.swap_nonce
        )
        .into_bytes();
        bytes.extend_from_slice(&self.leg_0.signing_bytes());
        bytes.extend_from_slice(b"leg_1=\n");
        bytes.extend_from_slice(&self.leg_1.signing_bytes());
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtomicSwapAuthorization {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub everyday_approval: Option<String>,
    pub owner: String,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl AtomicSwapAuthorization {
    fn validate(
        &self,
        field: &str,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        validate_signer_address(
            allowed.default_scheme().algorithm_id(),
            &format!("{field}.owner"),
            &self.owner,
        )?;
        validate_text_field(&format!("{field}.algorithm_id"), &self.algorithm_id)?;
        validate_lower_hex_max(
            &format!("{field}.public_key_hex"),
            &self.public_key_hex,
            transfer_public_key_hex_cap(allowed),
        )?;
        validate_lower_hex_max(
            &format!("{field}.signature_hex"),
            &self.signature_hex,
            transfer_signature_hex_cap(allowed),
        )
    }

    pub fn root_business(&self, leg: &AtomicSwapLeg) -> Option<RootBusinessAuthorization> {
        leg.root_authority.map(|role| RootBusinessAuthorization {
            epoch: role.epoch(),
            everyday_approval: self.everyday_approval.clone(),
        })
    }

    fn append_tx_id_preimage_bytes(&self, bytes: &mut Vec<u8>) {
        if let Some(extra) = &self.everyday_approval {
            bytes.extend_from_slice(b"swap-everyday-approval\0");
            bytes.extend_from_slice(extra.as_bytes());
        }
        bytes.extend_from_slice(b"algorithm=");
        bytes.extend_from_slice(self.algorithm_id.as_bytes());
        bytes.extend_from_slice(b"\npublic_key=");
        bytes.extend_from_slice(self.public_key_hex.as_bytes());
        bytes.extend_from_slice(b"\nsignature=");
        bytes.extend_from_slice(self.signature_hex.as_bytes());
        bytes.extend_from_slice(b"\n");
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedAtomicSwapTransaction {
    pub unsigned: UnsignedAtomicSwapTransaction,
    pub authorization_0: AtomicSwapAuthorization,
    pub authorization_1: AtomicSwapAuthorization,
}

impl SignedAtomicSwapTransaction {
    pub fn everyday_tx_id(&self) -> Option<String> {
        let leg = &self.unsigned.leg_0;
        leg.everyday_intent
            .unwrap_or_default()
            .id(
                &leg.owner,
                &self.authorization_0.algorithm_id,
                &self.unsigned.signing_bytes(),
            )
            .map(|id| bytes_to_hex(&id))
    }

    pub fn account_intent(&self) -> Option<root_accounts::AccountIntent> {
        [
            (&self.unsigned.leg_0, &self.authorization_0),
            (&self.unsigned.leg_1, &self.authorization_1),
        ]
        .into_iter()
        .find_map(|(leg, auth)| {
            leg.root_authority?;
            root_accounts::AccountIntent::from_root(&leg.owner, &auth.public_key_hex, || {
                self.unsigned.signing_bytes()
            })
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_allowed_schemes(&account_envelope_schemes(
            &self.unsigned.signature_algorithm_id,
        ))
    }

    pub fn validate_with_allowed_schemes(
        &self,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        self.unsigned
            .validate_for_signer(allowed.default_scheme().algorithm_id())?;
        for (field, leg, auth) in [
            (
                "atomic_swap.authorization_0",
                &self.unsigned.leg_0,
                &self.authorization_0,
            ),
            (
                "atomic_swap.authorization_1",
                &self.unsigned.leg_1,
                &self.authorization_1,
            ),
        ] {
            if auth.owner != leg.owner {
                return Err(format!("{field} owner must match its leg owner"));
            }
            if let Some(mode) = leg.root_authority {
                if auth.algorithm_id != root_accounts::ROOT.algorithm_id()
                    || matches!(mode, SwapRootAuthority::Dual { .. })
                        != auth.everyday_approval.is_some()
                {
                    return Err(format!("{field} does not match signed root mode"));
                }
                let role = auth.root_business(leg).expect("signed root mode");
                role.validate(&auth.algorithm_id, &leg.owner)?;
                let root = account_operation_schemes(&auth.algorithm_id, true);
                validate_lower_hex_len(
                    "swap root public key",
                    &auth.public_key_hex,
                    2 * root.default_scheme().public_key_len(),
                )?;
                validate_lower_hex_len(
                    "swap root signature",
                    &auth.signature_hex,
                    2 * root.default_scheme().signature_len(),
                )?;
            } else {
                if auth.algorithm_id != self.unsigned.signature_algorithm_id
                    || auth.everyday_approval.is_some()
                {
                    return Err(
                        "atomic_swap authorization algorithms must match signature_algorithm_id"
                            .into(),
                    );
                }
                auth.validate(field, allowed)?;
            }
        }
        Ok(())
    }

    pub fn tx_id_preimage_bytes(&self) -> Vec<u8> {
        let mut bytes = self.unsigned.signing_bytes();
        self.authorization_0.append_tx_id_preimage_bytes(&mut bytes);
        self.authorization_1.append_tx_id_preimage_bytes(&mut bytes);
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscrowCreateOperation {
    pub owner: String,
    pub recipient: String,
    pub asset_id: String,
    pub amount: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub condition: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub finish_after: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub cancel_after: u64,
}

impl EscrowCreateOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("escrow_create.owner", &self.owner)?;
        validate_text_field("escrow_create.recipient", &self.recipient)?;
        if self.owner == self.recipient {
            return Err("escrow_create.owner must differ from recipient".to_string());
        }
        validate_escrow_asset_id(&self.asset_id)?;
        if self.amount == 0 {
            return Err("escrow_create.amount must be nonzero".to_string());
        }
        validate_optional_text_field(
            "escrow_create.condition",
            &self.condition,
            MAX_ESCROW_CONDITION_BYTES,
        )?;
        if self.condition.is_empty() && self.finish_after == 0 && self.cancel_after == 0 {
            return Err(
                "escrow_create must declare condition, finish_after, or cancel_after".to_string(),
            );
        }
        if self.finish_after != 0
            && self.cancel_after != 0
            && self.cancel_after <= self.finish_after
        {
            return Err("escrow_create.cancel_after must be greater than finish_after".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "owner={}\nrecipient={}\nasset_id={}\namount={}\ncondition_bytes={}\ncondition={}\nfinish_after={}\ncancel_after={}\n",
            self.owner,
            self.recipient,
            self.asset_id,
            self.amount,
            self.condition.len(),
            self.condition,
            self.finish_after,
            self.cancel_after
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscrowFinishOperation {
    pub escrow_id: String,
    pub owner: String,
    pub recipient: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fulfillment: String,
}

impl EscrowFinishOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_lower_hex_len(
            "escrow_finish.escrow_id",
            &self.escrow_id,
            ESCROW_ID_HEX_LEN,
        )?;
        validate_text_field("escrow_finish.owner", &self.owner)?;
        validate_text_field("escrow_finish.recipient", &self.recipient)?;
        if self.owner == self.recipient {
            return Err("escrow_finish.owner must differ from recipient".to_string());
        }
        validate_optional_text_field(
            "escrow_finish.fulfillment",
            &self.fulfillment,
            MAX_ESCROW_FULFILLMENT_BYTES,
        )?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "escrow_id={}\nowner={}\nrecipient={}\nfulfillment_bytes={}\nfulfillment={}\n",
            self.escrow_id,
            self.owner,
            self.recipient,
            self.fulfillment.len(),
            self.fulfillment
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscrowCancelOperation {
    pub escrow_id: String,
    pub owner: String,
}

impl EscrowCancelOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_lower_hex_len(
            "escrow_cancel.escrow_id",
            &self.escrow_id,
            ESCROW_ID_HEX_LEN,
        )?;
        validate_text_field("escrow_cancel.owner", &self.owner)?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!("escrow_id={}\nowner={}\n", self.escrow_id, self.owner).into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation")]
pub enum EscrowTransactionOperation {
    #[serde(rename = "escrow_create")]
    EscrowCreate(EscrowCreateOperation),
    #[serde(rename = "escrow_finish")]
    EscrowFinish(EscrowFinishOperation),
    #[serde(rename = "escrow_cancel")]
    EscrowCancel(EscrowCancelOperation),
}

impl EscrowTransactionOperation {
    pub fn transaction_kind(&self) -> &'static str {
        match self {
            Self::EscrowCreate(_) => ESCROW_CREATE_TRANSACTION_KIND,
            Self::EscrowFinish(_) => ESCROW_FINISH_TRANSACTION_KIND,
            Self::EscrowCancel(_) => ESCROW_CANCEL_TRANSACTION_KIND,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::EscrowCreate(operation) => operation.validate(),
            Self::EscrowFinish(operation) => operation.validate(),
            Self::EscrowCancel(operation) => operation.validate(),
        }
    }

    fn source_matches(&self, source: &str) -> bool {
        match self {
            Self::EscrowCreate(operation) => operation.owner == source,
            Self::EscrowFinish(operation) => operation.recipient == source,
            Self::EscrowCancel(operation) => operation.owner == source,
        }
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!("operation={}\n", self.transaction_kind()).into_bytes();
        match self {
            Self::EscrowCreate(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::EscrowFinish(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::EscrowCancel(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedEscrowTransaction {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub root_business: Option<RootBusinessAuthorization>,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub transaction_kind: String,
    pub signature_algorithm_id: String,
    pub source: String,
    pub fee: u64,
    pub sequence: u64,
    #[serde(flatten)]
    pub operation: EscrowTransactionOperation,
}

impl UnsignedEscrowTransaction {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(auth) = &self.root_business {
            auth.validate(&self.signature_algorithm_id, &self.source)?;
        }
        validate_text_field("escrow_tx.chain_id", &self.chain_id)?;
        validate_lower_hex_len("escrow_tx.genesis_hash", &self.genesis_hash, 96)?;
        if self.protocol_version == 0 {
            return Err("escrow_tx.protocol_version must be nonzero".to_string());
        }
        validate_text_field("escrow_tx.address_namespace", &self.address_namespace)?;
        validate_text_field("escrow_tx.transaction_kind", &self.transaction_kind)?;
        if self.transaction_kind != self.operation.transaction_kind() {
            return Err(format!(
                "escrow_tx.transaction_kind must match operation `{}`",
                self.operation.transaction_kind()
            ));
        }
        validate_text_field(
            "escrow_tx.signature_algorithm_id",
            &self.signature_algorithm_id,
        )?;
        validate_text_field("escrow_tx.source", &self.source)?;
        self.operation.validate()?;
        if !self.operation.source_matches(&self.source) {
            return Err("escrow_tx.source is not authorized by operation fields".to_string());
        }
        Ok(())
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = self.business_signing_bytes();
        if let Some(auth) = &self.root_business {
            auth.append_witness(&mut bytes);
        }
        bytes
    }

    pub fn business_signing_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "postfiat.escrow_transaction.v1\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nsource={}\nfee={}\nsequence={}\n",
            self.chain_id,
            self.genesis_hash,
            self.protocol_version,
            self.address_namespace,
            self.transaction_kind,
            self.signature_algorithm_id,
            self.source,
            self.fee,
            self.sequence
        )
        .into_bytes();
        out.extend_from_slice(&self.operation.signing_bytes());
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut out);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEscrowTransaction {
    pub unsigned: UnsignedEscrowTransaction,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl SignedEscrowTransaction {
    pub fn everyday_tx_id(&self) -> Option<String> {
        if !cfg!(feature = "new-devnet-accounts")
            || root_accounts::everyday_scheme(&self.algorithm_id).is_none()
        {
            return None;
        }
        self.unsigned
            .everyday_intent
            .unwrap_or_default()
            .id(
                &self.unsigned.source,
                &self.algorithm_id,
                &self.unsigned.signing_bytes(),
            )
            .map(|id| bytes_to_hex(&id))
    }

    pub fn account_intent(&self) -> Option<root_accounts::AccountIntent> {
        let mode = self.unsigned.root_business.as_ref()?;
        root_accounts::AccountIntent::from_root(&self.unsigned.source, &self.public_key_hex, || {
            let mut body = self.unsigned.business_signing_bytes();
            mode.append_mode(&mut body);
            body
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_allowed_schemes(&account_operation_schemes(
            &self.algorithm_id,
            self.unsigned.root_business.is_some(),
        ))
    }

    pub fn validate_with_allowed_schemes(
        &self,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        self.unsigned.validate()?;
        validate_text_field("escrow_tx.algorithm_id", &self.algorithm_id)?;
        validate_lower_hex_max(
            "escrow_tx.public_key_hex",
            &self.public_key_hex,
            transfer_public_key_hex_cap(allowed),
        )?;
        validate_lower_hex_max(
            "escrow_tx.signature_hex",
            &self.signature_hex,
            transfer_signature_hex_cap(allowed),
        )?;
        Ok(())
    }

    pub fn tx_id_preimage_bytes(&self) -> Vec<u8> {
        let mut bytes = self.unsigned.signing_bytes();
        bytes.extend_from_slice(b"algorithm=");
        bytes.extend_from_slice(self.algorithm_id.as_bytes());
        bytes.extend_from_slice(b"\npublic_key=");
        bytes.extend_from_slice(self.public_key_hex.as_bytes());
        bytes.extend_from_slice(b"\nsignature=");
        bytes.extend_from_slice(self.signature_hex.as_bytes());
        bytes.extend_from_slice(b"\n");
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NftMintOperation {
    pub issuer: String,
    pub collection_id: String,
    pub serial: u64,
    pub owner: String,
    pub metadata_hash: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub metadata_uri: String,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub flags: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub collection_flags: u32,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub issuer_transfer_fee: u64,
}

impl NftMintOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("nft_mint.issuer", &self.issuer)?;
        validate_nft_collection_id(&self.collection_id)?;
        if self.serial == 0 {
            return Err("nft_mint.serial must be nonzero".to_string());
        }
        validate_text_field("nft_mint.owner", &self.owner)?;
        validate_lower_hex_max(
            "nft_mint.metadata_hash",
            &self.metadata_hash,
            MAX_NFT_METADATA_HASH_BYTES * 2,
        )?;
        validate_optional_text_field(
            "nft_mint.metadata_uri",
            &self.metadata_uri,
            MAX_NFT_METADATA_URI_BYTES,
        )?;
        if self.flags & !NFT_ALLOWED_FLAGS != 0 {
            return Err("nft_mint.flags contains unsupported bits".to_string());
        }
        if self.collection_flags & !NFT_COLLECTION_ALLOWED_FLAGS != 0 {
            return Err("nft_mint.collection_flags contains unsupported bits".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "issuer={}\ncollection_id_bytes={}\ncollection_id={}\nserial={}\nowner={}\nmetadata_hash_bytes={}\nmetadata_hash={}\nmetadata_uri_bytes={}\nmetadata_uri={}\nflags={}\n",
            self.issuer,
            self.collection_id.len(),
            self.collection_id,
            self.serial,
            self.owner,
            hex_encoded_byte_len(&self.metadata_hash),
            self.metadata_hash,
            self.metadata_uri.len(),
            self.metadata_uri,
            self.flags
        )
        .into_bytes();
        if self.collection_flags != 0 {
            bytes.extend_from_slice(
                format!("collection_flags={}\n", self.collection_flags).as_bytes(),
            );
        }
        if self.issuer_transfer_fee != 0 {
            bytes.extend_from_slice(
                format!("issuer_transfer_fee={}\n", self.issuer_transfer_fee).as_bytes(),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NftTransferOperation {
    pub nft_id: String,
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub issuer: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub issuer_transfer_fee: u64,
}

impl NftTransferOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_lower_hex_len("nft_transfer.nft_id", &self.nft_id, NFT_ID_HEX_LEN)?;
        validate_text_field("nft_transfer.from", &self.from)?;
        validate_text_field("nft_transfer.to", &self.to)?;
        if self.from == self.to {
            return Err("nft_transfer.from must differ from nft_transfer.to".to_string());
        }
        if !self.issuer.is_empty() {
            validate_text_field("nft_transfer.issuer", &self.issuer)?;
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!(
            "nft_id={}\nfrom={}\nto={}\n",
            self.nft_id, self.from, self.to
        )
        .into_bytes();
        if !self.issuer.is_empty() {
            bytes.extend_from_slice(format!("issuer={}\n", self.issuer).as_bytes());
        }
        if self.issuer_transfer_fee != 0 {
            bytes.extend_from_slice(
                format!("issuer_transfer_fee={}\n", self.issuer_transfer_fee).as_bytes(),
            );
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NftBurnOperation {
    pub nft_id: String,
    pub owner: String,
    /// Optional issuer address for issuer-initiated burn when
    /// `nft.flags & NFT_FLAG_ISSUER_BURNABLE != 0`.
    /// Omitted (empty) for standard owner-initiated burn.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub issuer: String,
}

impl NftBurnOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_lower_hex_len("nft_burn.nft_id", &self.nft_id, NFT_ID_HEX_LEN)?;
        validate_text_field("nft_burn.owner", &self.owner)?;
        if !self.issuer.is_empty() {
            validate_text_field("nft_burn.issuer", &self.issuer)?;
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!("nft_id={}\nowner={}\n", self.nft_id, self.owner).into_bytes();
        if !self.issuer.is_empty() {
            bytes.extend_from_slice(format!("issuer={}\n", self.issuer).as_bytes());
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NftOfferAction {
    Create {
        sell: bool,
        price: u64,
        expires: u64,
    },
    Cancel {
        id: String,
    },
    Accept {
        id: String,
    },
    Broker {
        bid: String,
        ask: String,
        fee: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NftOfferOperation {
    pub nft_id: String,
    pub action: NftOfferAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation")]
pub enum NftTransactionOperation {
    #[serde(rename = "nft_offer")]
    NftOffer(NftOfferOperation),
    #[serde(rename = "nft_mint")]
    NftMint(NftMintOperation),
    #[serde(rename = "nft_transfer")]
    NftTransfer(NftTransferOperation),
    #[serde(rename = "nft_burn")]
    NftBurn(NftBurnOperation),
}

impl NftTransactionOperation {
    pub fn transaction_kind(&self) -> &'static str {
        match self {
            Self::NftOffer(_) => "nft_offer",
            Self::NftMint(_) => NFT_MINT_TRANSACTION_KIND,
            Self::NftTransfer(_) => NFT_TRANSFER_TRANSACTION_KIND,
            Self::NftBurn(_) => NFT_BURN_TRANSACTION_KIND,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::NftOffer(op) => {
                validate_lower_hex_len("nft_id", &op.nft_id, NFT_ID_HEX_LEN)?;
                match &op.action {
                    NftOfferAction::Create { price, expires, .. }
                        if *price == 0 || *expires == 0 =>
                    {
                        Err("zero price or expiry".into())
                    }
                    NftOfferAction::Create { .. } => Ok(()),
                    NftOfferAction::Cancel { id } | NftOfferAction::Accept { id } => {
                        validate_lower_hex_len("offer.id", id, 96)
                    }
                    NftOfferAction::Broker { bid, ask, .. } => {
                        validate_lower_hex_len("offer.bid", bid, 96)?;
                        validate_lower_hex_len("offer.ask", ask, 96)
                    }
                }
            }
            Self::NftMint(operation) => operation.validate(),
            Self::NftTransfer(operation) => operation.validate(),
            Self::NftBurn(operation) => operation.validate(),
        }
    }

    fn source_matches(&self, source: &str) -> bool {
        match self {
            Self::NftOffer(_) => true, // The signed source is the actor.
            Self::NftMint(operation) => operation.issuer == source,
            Self::NftTransfer(operation) => operation.from == source,
            Self::NftBurn(operation) => {
                if operation.issuer.is_empty() {
                    operation.owner == source
                } else {
                    operation.issuer == source
                }
            }
        }
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!("operation={}\n", self.transaction_kind()).into_bytes();
        match self {
            Self::NftOffer(op) => {
                bytes.extend(serde_json::to_vec(op).expect("fixed NFT order fields"));
                bytes.push(b'\n');
            }
            Self::NftMint(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::NftTransfer(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::NftBurn(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedNftTransaction {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub root_business: Option<RootBusinessAuthorization>,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub transaction_kind: String,
    pub signature_algorithm_id: String,
    pub source: String,
    pub fee: u64,
    pub sequence: u64,
    #[serde(flatten)]
    pub operation: NftTransactionOperation,
}

impl UnsignedNftTransaction {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(auth) = &self.root_business {
            auth.validate(&self.signature_algorithm_id, &self.source)?;
        }
        validate_text_field("nft_tx.chain_id", &self.chain_id)?;
        validate_lower_hex_len("nft_tx.genesis_hash", &self.genesis_hash, 96)?;
        if self.protocol_version == 0 {
            return Err("nft_tx.protocol_version must be nonzero".to_string());
        }
        validate_text_field("nft_tx.address_namespace", &self.address_namespace)?;
        validate_text_field("nft_tx.transaction_kind", &self.transaction_kind)?;
        if self.transaction_kind != self.operation.transaction_kind() {
            return Err(format!(
                "nft_tx.transaction_kind must match operation `{}`",
                self.operation.transaction_kind()
            ));
        }
        validate_text_field(
            "nft_tx.signature_algorithm_id",
            &self.signature_algorithm_id,
        )?;
        validate_text_field("nft_tx.source", &self.source)?;
        self.operation.validate()?;
        if !self.operation.source_matches(&self.source) {
            return Err("nft_tx.source is not authorized by operation fields".to_string());
        }
        Ok(())
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = self.business_signing_bytes();
        if let Some(auth) = &self.root_business {
            auth.append_witness(&mut bytes);
        }
        bytes
    }

    pub fn business_signing_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "postfiat.nft_transaction.v1\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nsource={}\nfee={}\nsequence={}\n",
            self.chain_id,
            self.genesis_hash,
            self.protocol_version,
            self.address_namespace,
            self.transaction_kind,
            self.signature_algorithm_id,
            self.source,
            self.fee,
            self.sequence
        )
        .into_bytes();
        out.extend_from_slice(&self.operation.signing_bytes());
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut out);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedNftTransaction {
    pub unsigned: UnsignedNftTransaction,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl SignedNftTransaction {
    pub fn everyday_tx_id(&self) -> Option<String> {
        if !cfg!(feature = "new-devnet-accounts")
            || root_accounts::everyday_scheme(&self.algorithm_id).is_none()
        {
            return None;
        }
        self.unsigned
            .everyday_intent
            .unwrap_or_default()
            .id(
                &self.unsigned.source,
                &self.algorithm_id,
                &self.unsigned.signing_bytes(),
            )
            .map(|id| bytes_to_hex(&id))
    }

    pub fn account_intent(&self) -> Option<root_accounts::AccountIntent> {
        let mode = self.unsigned.root_business.as_ref()?;
        root_accounts::AccountIntent::from_root(&self.unsigned.source, &self.public_key_hex, || {
            let mut body = self.unsigned.business_signing_bytes();
            mode.append_mode(&mut body);
            body
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_allowed_schemes(&account_operation_schemes(
            &self.algorithm_id,
            self.unsigned.root_business.is_some(),
        ))
    }

    pub fn validate_with_allowed_schemes(
        &self,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        self.unsigned.validate()?;
        validate_text_field("nft_tx.algorithm_id", &self.algorithm_id)?;
        validate_lower_hex_max(
            "nft_tx.public_key_hex",
            &self.public_key_hex,
            transfer_public_key_hex_cap(allowed),
        )?;
        validate_lower_hex_max(
            "nft_tx.signature_hex",
            &self.signature_hex,
            transfer_signature_hex_cap(allowed),
        )?;
        Ok(())
    }

    pub fn tx_id_preimage_bytes(&self) -> Vec<u8> {
        let mut bytes = self.unsigned.signing_bytes();
        bytes.extend_from_slice(b"algorithm=");
        bytes.extend_from_slice(self.algorithm_id.as_bytes());
        bytes.extend_from_slice(b"\npublic_key=");
        bytes.extend_from_slice(self.public_key_hex.as_bytes());
        bytes.extend_from_slice(b"\nsignature=");
        bytes.extend_from_slice(self.signature_hex.as_bytes());
        bytes.extend_from_slice(b"\n");
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferCreateOperation {
    pub owner: String,
    pub taker_gets_asset_id: String,
    pub taker_gets_amount: u64,
    pub taker_pays_asset_id: String,
    pub taker_pays_amount: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub expiration_height: u64,
}

impl OfferCreateOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("offer_create.owner", &self.owner)?;
        validate_dex_asset_id(
            "offer_create.taker_gets_asset_id",
            &self.taker_gets_asset_id,
        )?;
        validate_dex_asset_id(
            "offer_create.taker_pays_asset_id",
            &self.taker_pays_asset_id,
        )?;
        if self.taker_gets_asset_id == self.taker_pays_asset_id {
            return Err("offer_create assets must differ".to_string());
        }
        if self.taker_gets_amount == 0 {
            return Err("offer_create.taker_gets_amount must be nonzero".to_string());
        }
        if self.taker_pays_amount == 0 {
            return Err("offer_create.taker_pays_amount must be nonzero".to_string());
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "owner={}\ntaker_gets_asset_id={}\ntaker_gets_amount={}\ntaker_pays_asset_id={}\ntaker_pays_amount={}\nexpiration_height={}\n",
            self.owner,
            self.taker_gets_asset_id,
            self.taker_gets_amount,
            self.taker_pays_asset_id,
            self.taker_pays_amount,
            self.expiration_height
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferCancelOperation {
    pub offer_id: String,
    pub owner: String,
}

impl OfferCancelOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_lower_hex_len("offer_cancel.offer_id", &self.offer_id, OFFER_ID_HEX_LEN)?;
        validate_text_field("offer_cancel.owner", &self.owner)?;
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!("offer_id={}\nowner={}\n", self.offer_id, self.owner).into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferPruneIneligibleOperation {
    pub pruner: String,
    /// 1..=64 distinct open offer IDs (96 lowercase hex each).
    pub offer_ids: Vec<String>,
}

impl OfferPruneIneligibleOperation {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_field("offer_prune_ineligible.pruner", &self.pruner)?;
        if self.offer_ids.is_empty() || self.offer_ids.len() > MAX_OFFER_PRUNE_BATCH {
            return Err(format!(
                "offer_prune_ineligible.offer_ids must contain 1..={MAX_OFFER_PRUNE_BATCH} offer IDs"
            ));
        }
        let mut seen = BTreeSet::new();
        for offer_id in &self.offer_ids {
            validate_lower_hex_len(
                "offer_prune_ineligible.offer_id",
                offer_id,
                OFFER_ID_HEX_LEN,
            )?;
            if !seen.insert(offer_id.as_str()) {
                return Err(format!(
                    "duplicate offer_prune_ineligible offer_id `{offer_id}`"
                ));
            }
        }
        Ok(())
    }

    fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "pruner={}\noffer_ids={}\n",
            self.pruner,
            self.offer_ids.join(",")
        )
        .into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation")]
pub enum OfferTransactionOperation {
    #[serde(rename = "offer_create")]
    OfferCreate(OfferCreateOperation),
    #[serde(rename = "offer_cancel")]
    OfferCancel(OfferCancelOperation),
    #[serde(rename = "offer_prune_ineligible")]
    OfferPruneIneligible(OfferPruneIneligibleOperation),
}

impl OfferTransactionOperation {
    pub fn transaction_kind(&self) -> &'static str {
        match self {
            Self::OfferCreate(_) => OFFER_CREATE_TRANSACTION_KIND,
            Self::OfferCancel(_) => OFFER_CANCEL_TRANSACTION_KIND,
            Self::OfferPruneIneligible(_) => OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::OfferCreate(operation) => operation.validate(),
            Self::OfferCancel(operation) => operation.validate(),
            Self::OfferPruneIneligible(operation) => operation.validate(),
        }
    }

    fn source_matches(&self, source: &str) -> bool {
        match self {
            Self::OfferCreate(operation) => operation.owner == source,
            Self::OfferCancel(operation) => operation.owner == source,
            Self::OfferPruneIneligible(operation) => operation.pruner == source,
        }
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = format!("operation={}\n", self.transaction_kind()).into_bytes();
        match self {
            Self::OfferCreate(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::OfferCancel(operation) => bytes.extend_from_slice(&operation.signing_bytes()),
            Self::OfferPruneIneligible(operation) => {
                bytes.extend_from_slice(&operation.signing_bytes())
            }
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsignedOfferTransaction {
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everyday_intent: Option<crate::root_accounts::EverydayIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub root_business: Option<RootBusinessAuthorization>,
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub address_namespace: String,
    pub transaction_kind: String,
    pub signature_algorithm_id: String,
    pub source: String,
    pub fee: u64,
    pub sequence: u64,
    #[serde(flatten)]
    pub operation: OfferTransactionOperation,
}

impl UnsignedOfferTransaction {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(auth) = &self.root_business {
            auth.validate(&self.signature_algorithm_id, &self.source)?;
        }
        validate_text_field("offer_tx.chain_id", &self.chain_id)?;
        validate_lower_hex_len("offer_tx.genesis_hash", &self.genesis_hash, 96)?;
        if self.protocol_version == 0 {
            return Err("offer_tx.protocol_version must be nonzero".to_string());
        }
        validate_text_field("offer_tx.address_namespace", &self.address_namespace)?;
        validate_text_field("offer_tx.transaction_kind", &self.transaction_kind)?;
        if self.transaction_kind != self.operation.transaction_kind() {
            return Err(format!(
                "offer_tx.transaction_kind must match operation `{}`",
                self.operation.transaction_kind()
            ));
        }
        validate_text_field(
            "offer_tx.signature_algorithm_id",
            &self.signature_algorithm_id,
        )?;
        validate_text_field("offer_tx.source", &self.source)?;
        self.operation.validate()?;
        if !self.operation.source_matches(&self.source) {
            return Err("offer_tx.source is not authorized by operation fields".to_string());
        }
        Ok(())
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        let mut bytes = self.business_signing_bytes();
        if let Some(auth) = &self.root_business {
            auth.append_witness(&mut bytes);
        }
        bytes
    }

    pub fn business_signing_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "postfiat.offer_transaction.v1\nchain_id={}\ngenesis_hash={}\nprotocol_version={}\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id={}\nsource={}\nfee={}\nsequence={}\n",
            self.chain_id,
            self.genesis_hash,
            self.protocol_version,
            self.address_namespace,
            self.transaction_kind,
            self.signature_algorithm_id,
            self.source,
            self.fee,
            self.sequence
        )
        .into_bytes();
        out.extend_from_slice(&self.operation.signing_bytes());
        if let Some(intent) = self.everyday_intent {
            intent.append_signed(&mut out);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOfferTransaction {
    pub unsigned: UnsignedOfferTransaction,
    pub algorithm_id: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl SignedOfferTransaction {
    pub fn everyday_tx_id(&self) -> Option<String> {
        if !cfg!(feature = "new-devnet-accounts")
            || root_accounts::everyday_scheme(&self.algorithm_id).is_none()
        {
            return None;
        }
        self.unsigned
            .everyday_intent
            .unwrap_or_default()
            .id(
                &self.unsigned.source,
                &self.algorithm_id,
                &self.unsigned.signing_bytes(),
            )
            .map(|id| bytes_to_hex(&id))
    }

    pub fn account_intent(&self) -> Option<root_accounts::AccountIntent> {
        let mode = self.unsigned.root_business.as_ref()?;
        root_accounts::AccountIntent::from_root(&self.unsigned.source, &self.public_key_hex, || {
            let mut body = self.unsigned.business_signing_bytes();
            mode.append_mode(&mut body);
            body
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_with_allowed_schemes(&account_operation_schemes(
            &self.algorithm_id,
            self.unsigned.root_business.is_some(),
        ))
    }

    pub fn validate_with_allowed_schemes(
        &self,
        allowed: &postfiat_crypto_provider::AllowedSchemes,
    ) -> Result<(), String> {
        self.unsigned.validate()?;
        validate_text_field("offer_tx.algorithm_id", &self.algorithm_id)?;
        validate_lower_hex_max(
            "offer_tx.public_key_hex",
            &self.public_key_hex,
            transfer_public_key_hex_cap(allowed),
        )?;
        validate_lower_hex_max(
            "offer_tx.signature_hex",
            &self.signature_hex,
            transfer_signature_hex_cap(allowed),
        )?;
        Ok(())
    }

    pub fn tx_id_preimage_bytes(&self) -> Vec<u8> {
        let mut bytes = self.unsigned.signing_bytes();
        bytes.extend_from_slice(b"algorithm=");
        bytes.extend_from_slice(self.algorithm_id.as_bytes());
        bytes.extend_from_slice(b"\npublic_key=");
        bytes.extend_from_slice(self.public_key_hex.as_bytes());
        bytes.extend_from_slice(b"\nsignature=");
        bytes.extend_from_slice(self.signature_hex.as_bytes());
        bytes.extend_from_slice(b"\n");
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransactionBatch {
    pub batch_id: String,
    #[serde(default)]
    pub transactions: Vec<SignedTransfer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub payments_v2: Vec<SignedPaymentV2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asset_transactions: Vec<SignedAssetTransaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub atomic_swap_transactions: Vec<SignedAtomicSwapTransaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fastlane_primary_transactions: Vec<FastLanePrimaryTransactionV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escrow_transactions: Vec<SignedEscrowTransaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nft_transactions: Vec<SignedNftTransaction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offer_transactions: Vec<SignedOfferTransaction>,
    /// Set only on an empty heartbeat batch: the block height it is for,
    /// which makes its batch id unique. Absent on every other batch, so their
    /// bytes and ids are unchanged. Accepted only from the genesis
    /// `heartbeat_block_activation_height` on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heartbeat_height: Option<u64>,
}

impl TransactionBatch {
    pub fn new(batch_id: impl Into<String>, transactions: Vec<SignedTransfer>) -> Self {
        Self {
            batch_id: batch_id.into(),
            transactions,
            payments_v2: Vec::new(),
            asset_transactions: Vec::new(),
            atomic_swap_transactions: Vec::new(),
            fastlane_primary_transactions: Vec::new(),
            escrow_transactions: Vec::new(),
            nft_transactions: Vec::new(),
            offer_transactions: Vec::new(),
            heartbeat_height: None,
        }
    }

    pub fn new_with_payments_v2(
        batch_id: impl Into<String>,
        transactions: Vec<SignedTransfer>,
        payments_v2: Vec<SignedPaymentV2>,
    ) -> Self {
        Self {
            batch_id: batch_id.into(),
            transactions,
            payments_v2,
            asset_transactions: Vec::new(),
            atomic_swap_transactions: Vec::new(),
            fastlane_primary_transactions: Vec::new(),
            escrow_transactions: Vec::new(),
            nft_transactions: Vec::new(),
            offer_transactions: Vec::new(),
            heartbeat_height: None,
        }
    }

    pub fn new_with_asset_transactions(
        batch_id: impl Into<String>,
        transactions: Vec<SignedTransfer>,
        payments_v2: Vec<SignedPaymentV2>,
        asset_transactions: Vec<SignedAssetTransaction>,
    ) -> Self {
        Self {
            batch_id: batch_id.into(),
            transactions,
            payments_v2,
            asset_transactions,
            atomic_swap_transactions: Vec::new(),
            fastlane_primary_transactions: Vec::new(),
            escrow_transactions: Vec::new(),
            nft_transactions: Vec::new(),
            offer_transactions: Vec::new(),
            heartbeat_height: None,
        }
    }

    pub fn new_with_escrow_transactions(
        batch_id: impl Into<String>,
        transactions: Vec<SignedTransfer>,
        payments_v2: Vec<SignedPaymentV2>,
        asset_transactions: Vec<SignedAssetTransaction>,
        escrow_transactions: Vec<SignedEscrowTransaction>,
    ) -> Self {
        Self {
            batch_id: batch_id.into(),
            transactions,
            payments_v2,
            asset_transactions,
            atomic_swap_transactions: Vec::new(),
            fastlane_primary_transactions: Vec::new(),
            escrow_transactions,
            nft_transactions: Vec::new(),
            offer_transactions: Vec::new(),
            heartbeat_height: None,
        }
    }

    pub fn new_with_nft_transactions(
        batch_id: impl Into<String>,
        transactions: Vec<SignedTransfer>,
        payments_v2: Vec<SignedPaymentV2>,
        asset_transactions: Vec<SignedAssetTransaction>,
        escrow_transactions: Vec<SignedEscrowTransaction>,
        nft_transactions: Vec<SignedNftTransaction>,
    ) -> Self {
        Self {
            batch_id: batch_id.into(),
            transactions,
            payments_v2,
            asset_transactions,
            atomic_swap_transactions: Vec::new(),
            fastlane_primary_transactions: Vec::new(),
            escrow_transactions,
            nft_transactions,
            offer_transactions: Vec::new(),
            heartbeat_height: None,
        }
    }

    pub fn new_with_offer_transactions(
        batch_id: impl Into<String>,
        transactions: Vec<SignedTransfer>,
        payments_v2: Vec<SignedPaymentV2>,
        asset_transactions: Vec<SignedAssetTransaction>,
        escrow_transactions: Vec<SignedEscrowTransaction>,
        nft_transactions: Vec<SignedNftTransaction>,
        offer_transactions: Vec<SignedOfferTransaction>,
    ) -> Self {
        Self {
            batch_id: batch_id.into(),
            transactions,
            payments_v2,
            asset_transactions,
            atomic_swap_transactions: Vec::new(),
            fastlane_primary_transactions: Vec::new(),
            escrow_transactions,
            nft_transactions,
            offer_transactions,
            heartbeat_height: None,
        }
    }

    pub fn new_with_fastlane_primary_transactions(
        batch_id: impl Into<String>,
        fastlane_primary_transactions: Vec<FastLanePrimaryTransactionV1>,
    ) -> Self {
        let mut batch = Self::new(batch_id, Vec::new());
        batch.fastlane_primary_transactions = fastlane_primary_transactions;
        batch
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_atomic_swap_transactions(
        batch_id: impl Into<String>,
        transactions: Vec<SignedTransfer>,
        payments_v2: Vec<SignedPaymentV2>,
        asset_transactions: Vec<SignedAssetTransaction>,
        atomic_swap_transactions: Vec<SignedAtomicSwapTransaction>,
        escrow_transactions: Vec<SignedEscrowTransaction>,
        nft_transactions: Vec<SignedNftTransaction>,
        offer_transactions: Vec<SignedOfferTransaction>,
    ) -> Self {
        Self {
            batch_id: batch_id.into(),
            transactions,
            payments_v2,
            asset_transactions,
            atomic_swap_transactions,
            fastlane_primary_transactions: Vec::new(),
            escrow_transactions,
            nft_transactions,
            offer_transactions,
            heartbeat_height: None,
        }
    }

    pub fn transaction_count(&self) -> usize {
        self.transactions
            .len()
            .saturating_add(self.payments_v2.len())
            .saturating_add(self.asset_transactions.len())
            .saturating_add(self.atomic_swap_transactions.len())
            .saturating_add(self.fastlane_primary_transactions.len())
            .saturating_add(self.escrow_transactions.len())
            .saturating_add(self.nft_transactions.len())
            .saturating_add(self.offer_transactions.len())
    }

    pub fn is_empty(&self) -> bool {
        self.transactions.is_empty()
            && self.payments_v2.is_empty()
            && self.asset_transactions.is_empty()
            && self.atomic_swap_transactions.is_empty()
            && self.fastlane_primary_transactions.is_empty()
            && self.escrow_transactions.is_empty()
            && self.nft_transactions.is_empty()
            && self.offer_transactions.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolEntry {
    pub tx_id: String,
    pub transfer: SignedTransfer,
}

impl MempoolEntry {
    pub fn new(tx_id: impl Into<String>, transfer: SignedTransfer) -> Self {
        Self {
            tx_id: tx_id.into(),
            transfer,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolPaymentV2Entry {
    pub tx_id: String,
    pub payment: SignedPaymentV2,
}

impl MempoolPaymentV2Entry {
    pub fn new(tx_id: impl Into<String>, payment: SignedPaymentV2) -> Self {
        Self {
            tx_id: tx_id.into(),
            payment,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolAssetTransactionEntry {
    pub tx_id: String,
    pub transaction: SignedAssetTransaction,
    /// Local queue metadata. Peers derive their own slot on admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    pub root_control_due_height: Option<u64>,
}

impl MempoolAssetTransactionEntry {
    pub fn new(tx_id: impl Into<String>, transaction: SignedAssetTransaction) -> Self {
        Self {
            tx_id: tx_id.into(),
            transaction,
            root_control_due_height: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolAtomicSwapEntry {
    pub tx_id: String,
    pub transaction: SignedAtomicSwapTransaction,
}

impl MempoolAtomicSwapEntry {
    pub fn new(tx_id: impl Into<String>, transaction: SignedAtomicSwapTransaction) -> Self {
        Self {
            tx_id: tx_id.into(),
            transaction,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolFastLanePrimaryEntry {
    pub tx_id: String,
    pub transaction: FastLanePrimaryTransactionV1,
}

impl MempoolFastLanePrimaryEntry {
    pub fn new(tx_id: impl Into<String>, transaction: FastLanePrimaryTransactionV1) -> Self {
        Self {
            tx_id: tx_id.into(),
            transaction,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolEscrowTransactionEntry {
    pub tx_id: String,
    pub transaction: SignedEscrowTransaction,
}

impl MempoolEscrowTransactionEntry {
    pub fn new(tx_id: impl Into<String>, transaction: SignedEscrowTransaction) -> Self {
        Self {
            tx_id: tx_id.into(),
            transaction,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolNftTransactionEntry {
    pub tx_id: String,
    pub transaction: SignedNftTransaction,
}

impl MempoolNftTransactionEntry {
    pub fn new(tx_id: impl Into<String>, transaction: SignedNftTransaction) -> Self {
        Self {
            tx_id: tx_id.into(),
            transaction,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolOfferTransactionEntry {
    pub tx_id: String,
    pub transaction: SignedOfferTransaction,
}

impl MempoolOfferTransactionEntry {
    pub fn new(tx_id: impl Into<String>, transaction: SignedOfferTransaction) -> Self {
        Self {
            tx_id: tx_id.into(),
            transaction,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MempoolState {
    #[serde(default)]
    pub pending: Vec<MempoolEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_payment_v2: Vec<MempoolPaymentV2Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_asset_transactions: Vec<MempoolAssetTransactionEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_atomic_swaps: Vec<MempoolAtomicSwapEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_fastlane_primary: Vec<MempoolFastLanePrimaryEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_escrow_transactions: Vec<MempoolEscrowTransactionEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_nft_transactions: Vec<MempoolNftTransactionEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_offer_transactions: Vec<MempoolOfferTransactionEntry>,
}

impl MempoolState {
    pub fn empty() -> Self {
        Self {
            pending: Vec::new(),
            pending_payment_v2: Vec::new(),
            pending_asset_transactions: Vec::new(),
            pending_atomic_swaps: Vec::new(),
            pending_fastlane_primary: Vec::new(),
            pending_escrow_transactions: Vec::new(),
            pending_nft_transactions: Vec::new(),
            pending_offer_transactions: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.pending
            .len()
            .saturating_add(self.pending_payment_v2.len())
            .saturating_add(self.pending_asset_transactions.len())
            .saturating_add(self.pending_atomic_swaps.len())
            .saturating_add(self.pending_fastlane_primary.len())
            .saturating_add(self.pending_escrow_transactions.len())
            .saturating_add(self.pending_nft_transactions.len())
            .saturating_add(self.pending_offer_transactions.len())
    }

    pub fn ordinary_count(&self) -> usize {
        self.len()
            - self
                .pending_asset_transactions
                .iter()
                .filter(|entry| entry.transaction.unsigned.operation.is_key_edit())
                .count()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
            && self.pending_payment_v2.is_empty()
            && self.pending_asset_transactions.is_empty()
            && self.pending_atomic_swaps.is_empty()
            && self.pending_fastlane_primary.is_empty()
            && self.pending_escrow_transactions.is_empty()
            && self.pending_nft_transactions.is_empty()
            && self.pending_offer_transactions.is_empty()
    }

    pub fn has_sender_sequence(&self, from: &str, sequence: u64) -> bool {
        self.pending.iter().any(|entry| {
            entry.transfer.unsigned.from == from && entry.transfer.unsigned.sequence == sequence
        }) || self.pending_payment_v2.iter().any(|entry| {
            entry.payment.unsigned.from == from && entry.payment.unsigned.sequence == sequence
        }) || self.pending_asset_transactions.iter().any(|entry| {
            !entry.transaction.unsigned.uses_root_authority()
                && entry.transaction.unsigned.source == from
                && entry.transaction.unsigned.sequence == sequence
        }) || self.pending_atomic_swaps.iter().any(|entry| {
            (entry.transaction.unsigned.leg_0.owner == from
                && entry.transaction.unsigned.leg_0.sequence == sequence)
                || (entry.transaction.unsigned.leg_1.owner == from
                    && entry.transaction.unsigned.leg_1.sequence == sequence)
        }) || self
            .pending_fastlane_primary
            .iter()
            .any(|entry| match &entry.transaction.operation {
                FastLanePrimaryOperationV1::Deposit { signed } => {
                    signed.deposit.source_address == from && signed.deposit.sequence == sequence
                }
                FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
                    signed.deposit.source_address == from && signed.deposit.sequence == sequence
                }
                op => op
                    .submission_fee()
                    .is_some_and(|f| f.fee_payer == from && f.sequence == sequence),
            })
            || self.pending_escrow_transactions.iter().any(|entry| {
                entry.transaction.unsigned.source == from
                    && entry.transaction.unsigned.sequence == sequence
            })
            || self.pending_nft_transactions.iter().any(|entry| {
                entry.transaction.unsigned.source == from
                    && entry.transaction.unsigned.sequence == sequence
            })
            || self.pending_offer_transactions.iter().any(|entry| {
                entry.transaction.unsigned.source == from
                    && entry.transaction.unsigned.sequence == sequence
            })
    }
}

/// Receipt code prefix for a fee-claimed rejection (XRPL `tec` class): the
/// transaction was in a certified block, was validly signed, used the
/// expected sequence and could pay its fee while keeping the account reserve,
/// but its effect failed. The receipt is `accepted: false`, the fee in
/// `fee_charged`/`fee_burned` was debited and burned, the sender's sequence
/// advanced, and nothing else changed. The suffix is the effect-level
/// rejection code, e.g. `tec_insufficient_funds`.
pub const RECEIPT_CODE_FEE_CLAIMED_PREFIX: &str = "tec_";
/// Effect-level rejection of a covered payment to an account whose
/// `ACCOUNT_FLAG_REQUIRE_MEMO` is set when the payment carries no memo.
pub const RECEIPT_CODE_DESTINATION_MEMO_REQUIRED: &str = "destination_memo_required";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub tx_id: String,
    pub accepted: bool,
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub fee_charged: u64,
    #[serde(default)]
    pub fee_burned: u64,
    #[serde(default)]
    pub minimum_fee: u64,
    #[serde(default)]
    pub account_reserve: u64,
    #[serde(default)]
    pub state_expansion_fee: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub nft_issuer_transfer_fee: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nft_issuer_transfer_fee_recipient: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub nft_collection_flags: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offer_fills: Vec<OfferFillReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atomic_swap_legs: Option<Vec<AtomicSwapLegReceipt>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bridge_hold_events: Vec<AssetBridgeHoldReceiptEventV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtomicSwapLegReceipt {
    pub owner: String,
    pub recipient: String,
    pub asset_id: String,
    pub amount: u64,
    pub fee_charged: u64,
    pub pre_sequence: u64,
    pub post_sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferFillReceipt {
    pub fill_index: u64,
    pub maker_offer_id: String,
    pub maker_owner: String,
    pub taker: String,
    pub maker_sends_asset_id: String,
    pub maker_sends_amount: u64,
    pub taker_sends_asset_id: String,
    pub taker_sends_amount: u64,
    pub maker_taker_gets_remaining: u64,
    pub maker_taker_pays_remaining: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_maker_state: Option<String>,
}

impl Receipt {
    pub fn accepted(tx_id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            tx_id: tx_id.into(),
            accepted: true,
            code: "accepted".to_string(),
            message: message.into(),
            fee_charged: 0,
            fee_burned: 0,
            minimum_fee: 0,
            account_reserve: 0,
            state_expansion_fee: 0,
            nft_issuer_transfer_fee: 0,
            nft_issuer_transfer_fee_recipient: None,
            nft_collection_flags: 0,
            offer_id: None,
            offer_fills: Vec::new(),
            atomic_swap_legs: None,
            bridge_hold_events: Vec::new(),
        }
    }

    pub fn rejected(
        tx_id: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            tx_id: tx_id.into(),
            accepted: false,
            code: code.into(),
            message: message.into(),
            fee_charged: 0,
            fee_burned: 0,
            minimum_fee: 0,
            account_reserve: 0,
            state_expansion_fee: 0,
            nft_issuer_transfer_fee: 0,
            nft_issuer_transfer_fee_recipient: None,
            nft_collection_flags: 0,
            offer_id: None,
            offer_fills: Vec::new(),
            atomic_swap_legs: None,
            bridge_hold_events: Vec::new(),
        }
    }

    /// True for a rejected receipt whose fee was claimed (see
    /// `RECEIPT_CODE_FEE_CLAIMED_PREFIX`).
    pub fn is_fee_claimed(&self) -> bool {
        !self.accepted && self.code.starts_with(RECEIPT_CODE_FEE_CLAIMED_PREFIX)
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = code.into();
        self
    }

    pub fn with_offer_id(mut self, offer_id: impl Into<String>) -> Self {
        self.offer_id = Some(offer_id.into());
        self
    }

    pub fn with_offer_fills(mut self, fills: Vec<OfferFillReceipt>) -> Self {
        self.offer_fills = fills;
        self
    }

    pub fn with_atomic_swap_legs(mut self, legs: Vec<AtomicSwapLegReceipt>) -> Self {
        self.atomic_swap_legs = Some(legs);
        self
    }

    pub fn with_bridge_hold_events(mut self, events: Vec<AssetBridgeHoldReceiptEventV1>) -> Self {
        self.bridge_hold_events = events;
        self
    }

    pub fn with_fee_policy(
        mut self,
        fee_charged: u64,
        fee_burned: u64,
        minimum_fee: u64,
        account_reserve: u64,
    ) -> Self {
        self.fee_charged = fee_charged;
        self.fee_burned = fee_burned;
        self.minimum_fee = minimum_fee;
        self.account_reserve = account_reserve;
        self
    }

    pub fn with_fee_policy_and_state_expansion(
        mut self,
        fee_charged: u64,
        fee_burned: u64,
        minimum_fee: u64,
        account_reserve: u64,
        state_expansion_fee: u64,
    ) -> Self {
        self.fee_charged = fee_charged;
        self.fee_burned = fee_burned;
        self.minimum_fee = minimum_fee;
        self.account_reserve = account_reserve;
        self.state_expansion_fee = state_expansion_fee;
        self
    }

    pub fn with_nft_issuer_transfer_fee(mut self, fee: u64, recipient: impl Into<String>) -> Self {
        self.nft_issuer_transfer_fee = fee;
        self.nft_issuer_transfer_fee_recipient = Some(recipient.into());
        self
    }

    pub fn with_nft_collection_flags(mut self, collection_flags: u32) -> Self {
        self.nft_collection_flags = collection_flags;
        self
    }
}

impl ParseError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ParseError {}

include!("transactions_validation_helpers.rs");
