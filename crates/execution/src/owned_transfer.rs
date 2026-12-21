// On-chain execution of FastPay owned-value transfers.
//
// Applies a certified `OwnedTransferOrder` to `LedgerState.owned_objects`,
// enforcing single-consumption (version monotonicity) and single-asset value
// conservation. The certificate itself is produced + verified off-chain by the
// consensusless fast path (`crates/fastpay-prototype`); this is the
// deterministic state transition that lands the certified transfer in the
// ledger. Replays are rejected because a consumed input's version no longer
// matches (the object is retired).
//
// NOTE: this file is `include!`-ed at the execution crate root alongside the
// other source components, so it shares their scope — `LedgerState` is already in scope
// (via entrypoints.rs). We use full paths for everything else to avoid
// duplicate-import conflicts across the shared root scope.

pub const OWNED_TRANSFER_CONTEXT: &[u8] = b"postfiat-l1-v2/owned-transfer/v2";
pub const OWNED_UNWRAP_CONTEXT: &[u8] = b"postfiat-l1-v2/owned-unwrap/v2";

/// The only asset the wrap bridge may mint. `wrap_to_owned` debits the native
/// `Account.balance`, so a non-native `asset` label would mint an object that
/// claims to be an issued asset while actually being native-PFT-backed.
/// Issued-asset deposits require a trustline-debiting consensus deposit path
/// (FastSwapV1 packet P6); until then they fail closed here.
pub const OWNED_NATIVE_ASSET: &str = postfiat_types::NATIVE_PFT_ASSET;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnedTransferError {
    EmptyInputs,
    EmptyOutputs,
    DuplicateInput,
    UnknownInput,
    VersionMismatch,
    NotOwner,
    Overflow,
    MixedAssets,
    NotConserved,
    OwnerAuthFailed,
    InsufficientQuorum {
        have: usize,
        need: usize,
    },
    ResourceLimitExceeded,
    UnsupportedAsset,
    InvalidDomain,
    InvalidSequence,
    Expired,
    DuplicateOutput,
    InvalidRecovery,
    NotYetValid,
    VersionFenced,
    InsufficientFee {
        fee: u64,
        required: u64,
    },
    AccountOwnedObjectCapExceeded {
        owner_pubkey_hex: String,
        current: usize,
        limit: usize,
    },
}

/// Deterministic Sui-inspired minimum FastPay fee (active at `fastpay_fee_v1_activation_height`).
pub fn fastpay_minimum_fee_atoms(
    weight_bytes: usize,
    inputs_consumed: usize,
    outputs_created: usize,
) -> Result<u64, OwnedTransferError> {
    let byte_quanta =
        u64::try_from(weight_bytes.div_ceil(postfiat_types::FASTPAY_FEE_BYTE_QUANTUM))
            .map_err(|_| OwnedTransferError::Overflow)?;
    let byte_fee = byte_quanta
        .checked_mul(postfiat_types::FASTPAY_FEE_PER_BYTE_QUANTUM_ATOMS)
        .ok_or(OwnedTransferError::Overflow)?;
    let net_new_objects = u64::try_from(outputs_created.saturating_sub(inputs_consumed))
        .map_err(|_| OwnedTransferError::Overflow)?;
    let new_object_fee = net_new_objects
        .checked_mul(postfiat_types::FASTPAY_FEE_PER_NEW_OBJECT_ATOMS)
        .ok_or(OwnedTransferError::Overflow)?;
    let input_fee = u64::try_from(inputs_consumed)
        .map_err(|_| OwnedTransferError::Overflow)?
        .checked_mul(postfiat_types::FASTPAY_FEE_PER_INPUT_ATOMS)
        .ok_or(OwnedTransferError::Overflow)?;

    postfiat_types::FASTPAY_MIN_BASE_FEE_ATOMS
        .checked_add(byte_fee)
        .and_then(|v| v.checked_add(new_object_fee))
        .and_then(|v| v.checked_add(input_fee))
        .ok_or(OwnedTransferError::Overflow)
}

fn ensure_owned_object_capacity(
    current: usize,
    consumed: usize,
    created: usize,
) -> Result<(), OwnedTransferError> {
    if created <= consumed {
        return Ok(());
    }
    let additional = created - consumed;
    let next = current
        .checked_add(additional)
        .ok_or(OwnedTransferError::ResourceLimitExceeded)?;
    if next > postfiat_types::MAX_OWNED_OBJECTS {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    Ok(())
}

fn ensure_owned_object_capacity_v2(
    ledger: &LedgerState,
    owner_pubkey_hex: &str,
    inputs_consumed: usize,
    output_owners: &[&str],
) -> Result<(), OwnedTransferError> {
    let outputs_created = output_owners.len();
    if outputs_created > inputs_consumed {
        let additional = outputs_created - inputs_consumed;
        let next_total = ledger
            .owned_objects
            .len()
            .checked_add(additional)
            .ok_or(OwnedTransferError::ResourceLimitExceeded)?;
        if next_total > postfiat_types::MAX_OWNED_OBJECTS_GLOBAL_V2 {
            return Err(OwnedTransferError::ResourceLimitExceeded);
        }
    }
    let cap_key = |key| {
        if ledger.everyday_key_owners.is_some() {
            let address =
                fastpay_output_address(ledger, key, true).ok_or(OwnedTransferError::NotOwner)?;
            ledger
                .account(address)
                .and_then(|a| a.public_key_hex.as_deref())
                .ok_or(OwnedTransferError::NotOwner)
        } else {
            Ok(key)
        }
    };
    let owner_pubkey_hex = cap_key(owner_pubkey_hex)?;
    let mut created_by_owner = std::collections::BTreeMap::<&str, usize>::new();
    for target_pk in output_owners {
        *created_by_owner.entry(cap_key(target_pk)?).or_insert(0) += 1;
    }
    // Count existing objects for growing owners in one ledger traversal. Keep owner
    // checks in sorted order so orders with multiple cap failures report the same error.
    let mut existing_by_owner = std::collections::BTreeMap::new();
    for (&target_pk, &created) in &created_by_owner {
        let consumed = if target_pk == owner_pubkey_hex {
            inputs_consumed
        } else {
            0
        };
        if created > consumed {
            existing_by_owner.insert(target_pk, 0usize);
        }
    }
    if existing_by_owner.is_empty() {
        return Ok(());
    }
    for (key, count) in &mut existing_by_owner {
        *count = if ledger.everyday_key_owners.is_some() {
            current_appointed_owner(ledger, key)
                .map_or(0, |address| ledger.owned_count_for_address(address))
        } else {
            ledger.owned_count_for(key)
        };
    }
    for (target_pk, current_for_owner) in existing_by_owner {
        let created_for_owner = created_by_owner[target_pk];
        let consumed_for_owner = if target_pk == owner_pubkey_hex {
            inputs_consumed
        } else {
            0
        };
        let next_for_owner = current_for_owner
            .saturating_sub(consumed_for_owner)
            .checked_add(created_for_owner)
            .ok_or(OwnedTransferError::Overflow)?;
        if next_for_owner > postfiat_types::MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP {
            return Err(OwnedTransferError::AccountOwnedObjectCapExceeded {
                owner_pubkey_hex: target_pk.to_string(),
                current: current_for_owner,
                limit: postfiat_types::MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP,
            });
        }
    }
    Ok(())
}

fn append_owned_certificate_domain(
    out: &mut Vec<u8>,
    domain: &postfiat_types::OwnedCertificateDomain,
) {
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

fn valid_owned_certificate_domain(domain: &postfiat_types::OwnedCertificateDomain) -> bool {
    domain.schema == postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2
        && !domain.chain_id.is_empty()
        && domain.chain_id.len() <= 128
        && domain.protocol_version > 0
        && postfiat_crypto_provider::hex_to_bytes(&domain.genesis_hash)
            .is_ok_and(|bytes| bytes.len() == 48)
        && postfiat_crypto_provider::hex_to_bytes(&domain.registry_id)
            .is_ok_and(|bytes| bytes.len() == 48)
}

/// Canonical, domain-separated bytes covered by the owner authorization AND
/// every validator vote on an owned-transfer order. Owner and validators sign
/// these exact bytes, so a validator vote binds the validator to the order.
pub fn owned_transfer_signing_bytes(order: &postfiat_types::OwnedTransferOrder) -> Vec<u8> {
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

/// Canonical bytes covered by the owner authorization and validator votes on
/// an owned-unwrap order.
pub fn owned_unwrap_signing_bytes(order: &postfiat_types::OwnedUnwrapOrder) -> Vec<u8> {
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

/// Verify a consensusless certificate: owner authorization + count valid
/// validator votes (each checked against the provided pubkey set). Returns
/// `Some(valid_count)` if owner auth passes (caller checks >= quorum), or `None`
/// if owner auth fails.
pub fn verify_owned_certificate(
    cert: &postfiat_types::OwnedTransferCertificate,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
) -> Option<usize> {
    verify_owned_certificate_with_owner_profile(
        cert,
        validator_pks,
        expected_domain,
        OwnedAccountAuthority::Legacy,
    )
}

pub fn verify_owned_certificate_with_owner_profile(
    cert: &postfiat_types::OwnedTransferCertificate,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    authority: OwnedAccountAuthority<'_>,
) -> Option<usize> {
    if &cert.order.domain != expected_domain || !valid_owned_certificate_domain(expected_domain) {
        return None;
    }
    let bytes = owned_transfer_signing_bytes(&cert.order);
    if !verify_owned_owner_authorization(
        &cert.owner_pubkey_hex,
        &cert.owner_signature_hex,
        &bytes,
        OWNED_TRANSFER_CONTEXT,
        authority,
    ) {
        return None;
    }
    let mut valid = 0usize;
    let mut seen_validators = std::collections::BTreeSet::new();
    for vote in &cert.votes {
        if !seen_validators.insert(vote.validator_id.as_str()) {
            return None;
        }
        let Some((_, pk_hex)) = validator_pks
            .iter()
            .find(|(id, _)| *id == vote.validator_id)
        else {
            continue;
        };
        let (Ok(pk), Ok(sig)) = (
            postfiat_crypto_provider::hex_to_bytes(pk_hex),
            postfiat_crypto_provider::hex_to_bytes(&vote.signature_hex),
        ) else {
            continue;
        };
        if postfiat_crypto_provider::signature::verify(
            authority.committee_scheme(),
            &pk,
            OWNED_TRANSFER_CONTEXT,
            &bytes,
            &sig,
        )
        .is_ok()
        {
            valid += 1;
        }
    }
    Some(valid)
}

/// Verify an owned-unwrap certificate. Returns `Some(valid_count)` if owner
/// auth passes; caller enforces quorum.
pub fn verify_owned_unwrap_certificate(
    cert: &postfiat_types::OwnedUnwrapCertificate,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
) -> Option<usize> {
    verify_owned_unwrap_certificate_with_owner_profile(
        cert,
        validator_pks,
        expected_domain,
        OwnedAccountAuthority::Legacy,
    )
}

pub fn verify_owned_unwrap_certificate_with_owner_profile(
    cert: &postfiat_types::OwnedUnwrapCertificate,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    authority: OwnedAccountAuthority<'_>,
) -> Option<usize> {
    if &cert.order.domain != expected_domain || !valid_owned_certificate_domain(expected_domain) {
        return None;
    }
    let bytes = owned_unwrap_signing_bytes(&cert.order);
    if !verify_owned_owner_authorization(
        &cert.owner_pubkey_hex,
        &cert.owner_signature_hex,
        &bytes,
        OWNED_UNWRAP_CONTEXT,
        authority,
    ) {
        return None;
    }
    let mut valid = 0usize;
    let mut seen_validators = std::collections::BTreeSet::new();
    for vote in &cert.votes {
        if !seen_validators.insert(vote.validator_id.as_str()) {
            return None;
        }
        let Some((_, pk_hex)) = validator_pks
            .iter()
            .find(|(id, _)| *id == vote.validator_id)
        else {
            continue;
        };
        let (Ok(pk), Ok(sig)) = (
            postfiat_crypto_provider::hex_to_bytes(pk_hex),
            postfiat_crypto_provider::hex_to_bytes(&vote.signature_hex),
        ) else {
            continue;
        };
        if postfiat_crypto_provider::signature::verify(
            authority.committee_scheme(),
            &pk,
            OWNED_UNWRAP_CONTEXT,
            &bytes,
            &sig,
        )
        .is_ok()
        {
            valid += 1;
        }
    }
    Some(valid)
}

/// Validate owner authorization and all live-state/resource rules before a
/// validator persists a transfer lock.
pub fn validate_owned_transfer_admission(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedTransferOrder,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
) -> Result<(), OwnedTransferError> {
    if &signed.order.domain != expected_domain || !valid_owned_certificate_domain(expected_domain) {
        return Err(OwnedTransferError::InvalidDomain);
    }
    let signing_bytes = owned_transfer_signing_bytes(&signed.order);
    if !verify_owned_owner_authorization(
        &signed.owner_pubkey_hex,
        &signed.owner_signature_hex,
        &signing_bytes,
        OWNED_TRANSFER_CONTEXT,
        object_owner_profile(ledger, &signed.owner_pubkey_hex),
    ) {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }
    prepare_owned_transfer(ledger, &signed.order, &signed.owner_pubkey_hex).map(|_| ())
}

/// Unwrap shares transfer input locks and therefore receives the same
/// fail-closed admission validation.
pub fn validate_owned_unwrap_admission(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedUnwrapOrder,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
) -> Result<(), OwnedTransferError> {
    if &signed.order.domain != expected_domain || !valid_owned_certificate_domain(expected_domain) {
        return Err(OwnedTransferError::InvalidDomain);
    }
    let signing_bytes = owned_unwrap_signing_bytes(&signed.order);
    if !verify_owned_owner_authorization(
        &signed.owner_pubkey_hex,
        &signed.owner_signature_hex,
        &signing_bytes,
        OWNED_UNWRAP_CONTEXT,
        object_owner_profile(ledger, &signed.owner_pubkey_hex),
    ) {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }
    prepare_owned_unwrap(ledger, &signed.order, &signed.owner_pubkey_hex).map(|_| ())
}

#[derive(Clone, Copy)]
pub enum OwnedAccountAuthority<'a> {
    Legacy,
    Appointed(Option<&'a postfiat_types::Account>),
    #[cfg(feature = "new-devnet-accounts")]
    Epoch(&'a postfiat_types::root_accounts::EverydayEpoch),
    #[cfg(feature = "new-devnet-accounts")]
    ObjectKey(
        &'a postfiat_types::root_accounts::EverydayEpoch,
        SignatureScheme,
        &'a str,
    ),
}

impl OwnedAccountAuthority<'_> {
    pub(crate) fn committee_scheme(self) -> postfiat_crypto_provider::SignatureScheme {
        if matches!(self, Self::Legacy) {
            postfiat_crypto_provider::SignatureScheme::MlDsa65
        } else {
            postfiat_types::validator_profile::ACTIVE
        }
    }
}

fn object_owner_profile<'a>(ledger: &'a LedgerState, owner: &str) -> OwnedAccountAuthority<'a> {
    if ledger.everyday_key_owners.is_none() {
        return OwnedAccountAuthority::Legacy;
    }
    let account = account_for_appointed_key(ledger, owner);
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(auth) = account.and_then(|a| a.root_authority.as_ref()) {
        if let Some(row) = auth
            .epochs
            .last()
            .filter(|r| r.epoch == auth.epoch && r.superseded_at_height.is_none())
        {
            return OwnedAccountAuthority::Epoch(row);
        }
    }
    OwnedAccountAuthority::Appointed(account)
}

pub(crate) fn verify_owned_owner_authorization(
    owner_pubkey_hex: &str,
    owner_signature_hex: &str,
    signing_bytes: &[u8],
    context: &[u8],
    authority: OwnedAccountAuthority<'_>,
) -> bool {
    let (Ok(owner_pk), Ok(owner_sig)) = (
        postfiat_crypto_provider::hex_to_bytes(owner_pubkey_hex),
        postfiat_crypto_provider::hex_to_bytes(owner_signature_hex),
    ) else {
        return false;
    };
    #[cfg(feature = "new-devnet-accounts")]
    if let OwnedAccountAuthority::Epoch(row) = authority {
        use postfiat_types::root_accounts::{everyday_lane_context, EVERYDAY};
        return row.public_key_hex == owner_pubkey_hex
            && row.everyday_scheme == EVERYDAY.algorithm_id()
            && owner_sig.len() == EVERYDAY.signature_len()
            && verify_signature(
                EVERYDAY,
                &owner_pk,
                &everyday_lane_context(context, row.epoch),
                signing_bytes,
                &owner_sig,
            )
            .is_ok();
    }
    #[cfg(feature = "new-devnet-accounts")]
    if let OwnedAccountAuthority::ObjectKey(row, scheme, owner) = authority {
        use postfiat_types::root_accounts::{
            everyday_lane_context, object_key::ObjectKey, EVERYDAY,
        };
        let Some(descriptor) = ObjectKey::decode(&owner_pk) else {
            return false;
        };
        if scheme != EVERYDAY
            || descriptor.scheme != EVERYDAY
            || descriptor.owner.to_string() != owner
            || owner_sig.len() != EVERYDAY.signature_len()
        {
            return false;
        }
        let object_message = ObjectKey::order_message(&owner_pk, signing_bytes);
        return verify_signature(
            EVERYDAY,
            descriptor.public_key,
            &everyday_lane_context(context, row.epoch),
            &object_message,
            &owner_sig,
        )
        .is_ok();
    }
    if let OwnedAccountAuthority::Appointed(account) = authority {
        #[cfg(feature = "new-devnet-accounts")]
        return account.is_some_and(|account| {
            verify_appointed_key(
                postfiat_types::root_accounts::EVERYDAY,
                account,
                &owner_pk,
                context,
                signing_bytes,
                &owner_sig,
            )
            .is_ok()
        });
        #[cfg(not(feature = "new-devnet-accounts"))]
        {
            let _ = account;
            return false;
        }
    }
    postfiat_crypto_provider::ml_dsa_65_verify_with_context(
        &owner_pk,
        signing_bytes,
        &owner_sig,
        context,
    )
}

/// Apply a CERTIFIED owned-transfer — the production path. Verifies the
/// certificate (owner auth + >= `quorum` valid validator votes) before applying;
/// a bare submitted order is never trusted.
pub fn apply_owned_certificate(
    ledger: &mut LedgerState,
    cert: &postfiat_types::OwnedTransferCertificate,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    quorum: usize,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "apply_owned_certificate",
        apply_owned_certificate(ledger, cert, validator_pks, expected_domain, quorum)
    );
    if &cert.order.domain != expected_domain || !valid_owned_certificate_domain(expected_domain) {
        return Err(OwnedTransferError::InvalidDomain);
    }
    let valid_votes = verify_owned_certificate_with_owner_profile(
        cert,
        validator_pks,
        expected_domain,
        object_owner_profile(ledger, &cert.owner_pubkey_hex),
    )
    .ok_or(OwnedTransferError::OwnerAuthFailed)?;
    if valid_votes < quorum {
        return Err(OwnedTransferError::InsufficientQuorum {
            have: valid_votes,
            need: quorum,
        });
    }
    apply_owned_transfer(ledger, &cert.order, &cert.owner_pubkey_hex)
}

/// Apply a CERTIFIED owned-unwrap. Verifies owner auth and validator quorum
/// before crediting the account lane.
pub fn apply_owned_unwrap_certificate(
    ledger: &mut LedgerState,
    cert: &postfiat_types::OwnedUnwrapCertificate,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    quorum: usize,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "apply_owned_unwrap_certificate",
        apply_owned_unwrap_certificate(ledger, cert, validator_pks, expected_domain, quorum)
    );
    if &cert.order.domain != expected_domain || !valid_owned_certificate_domain(expected_domain) {
        return Err(OwnedTransferError::InvalidDomain);
    }
    let valid_votes = verify_owned_unwrap_certificate_with_owner_profile(
        cert,
        validator_pks,
        expected_domain,
        object_owner_profile(ledger, &cert.owner_pubkey_hex),
    )
    .ok_or(OwnedTransferError::OwnerAuthFailed)?;
    if valid_votes < quorum {
        return Err(OwnedTransferError::InsufficientQuorum {
            have: valid_votes,
            need: quorum,
        });
    }
    apply_owned_unwrap(ledger, &cert.order, &cert.owner_pubkey_hex)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedTransferOutcome {
    pub consumed: usize,
    pub created: Vec<postfiat_types::OwnedObject>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedUnwrapOutcome {
    pub consumed: usize,
    pub credited: u64,
    pub credited_to: String,
    pub change_object: Option<postfiat_types::OwnedObject>,
}

/// Apply a certified owned-transfer to the ledger. Consume input objects at
/// their current versions, mint outputs at fresh content-addressed ids, enforce
/// single-asset value conservation. `owner_pubkey_hex` is the certificate owner
/// and must own every input.
pub fn apply_owned_transfer(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    apply_owned_transfer_with_cap_v2(ledger, order, owner_pubkey_hex, false)
}

pub(crate) fn apply_owned_transfer_with_cap_v2(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "apply_owned_transfer_with_cap_v2",
        apply_owned_transfer_with_cap_v2(ledger, order, owner_pubkey_hex, cap_v2)
    );
    apply_fastpay_transfer_outputs(ledger, order, owner_pubkey_hex, cap_v2, false)
}

pub fn apply_fastpay_transfer_outputs(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    apply_fastpay_transfer_outputs_at_height(
        ledger,
        order,
        owner_pubkey_hex,
        cap_v2,
        certified,
        None,
    )
}

pub fn apply_fastpay_transfer_outputs_at_height(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    settle_transfer_with_origin(
        ledger,
        order,
        owner_pubkey_hex,
        cap_v2,
        certified,
        height,
        None,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
}

pub fn apply_fastpay_transfer_v3_outputs(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedTransferOrderV3,
    owner: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    settle_transfer_with_origin(
        ledger,
        &transfer_v3_semantic_order(order),
        owner,
        cap_v2,
        certified,
        height,
        Some(&order.recovery.lock_id),
        rules,
    )
}

#[allow(clippy::too_many_arguments)]
fn settle_transfer_with_origin(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
    lock_id: Option<&str>,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    let (mut consume_indices, mut created) = prepare_fastpay_transfer(
        ledger,
        order,
        owner_pubkey_hex,
        cap_v2,
        certified,
        height,
        lock_id,
        rules,
    )?;

    let input_owner = common_input_owner(ledger, &consume_indices);
    // Retire consumed inputs (descending so swap_remove keeps earlier indices valid).
    consume_indices.sort_unstable_by(|a, b| b.cmp(a));
    for idx in consume_indices {
        ledger.owned_objects.swap_remove(idx);
    }
    // Mint outputs at fresh content-addressed ids.
    for output in &mut created {
        output.owner_address = if output.owner_pubkey_hex == owner_pubkey_hex {
            input_owner.clone()
        } else {
            fastpay_output_address(ledger, &output.owner_pubkey_hex, certified).map(str::to_owned)
        };
    }
    ledger.owned_objects.extend(created.iter().cloned());
    Ok(OwnedTransferOutcome {
        consumed: order.inputs.len(),
        created,
    })
}

fn owned_version_reserved(ledger: &LedgerState, input: &postfiat_types::OwnedObjectRef) -> bool {
    ledger
        .fastpay_recovery_reveals
        .iter()
        .any(|row| row.certificate.inputs().contains(input))
        || ledger.fastpay_input_fenced(input)
}

/// Issued objects name their owner account so issuer and holder policies also apply in custody.
fn validate_owned_issued_movement(
    ledger: &LedgerState,
    id: &str,
    from: &str,
    to: &str,
    height: u64,
) -> Result<(), OwnedTransferError> {
    if !cfg!(feature = "new-devnet-accounts") || ledger.everyday_key_owners.is_none() {
        return Err(OwnedTransferError::UnsupportedAsset);
    }
    let asset = ledger
        .asset_definition(id)
        .ok_or(OwnedTransferError::UnsupportedAsset)?;
    // Freeze and authorization follow the recorded owner account on every movement.
    match asset_gate(
        ledger,
        asset,
        Some(from),
        Some(to),
        AssetMovementOpKind::IssuedPayment,
        height,
    ) {
        AssetGateOutcome::Allow | AssetGateOutcome::AllowReturnOnly => Ok(()),
        _ => Err(OwnedTransferError::NotOwner),
    }
}

fn credit_owned_issued(
    ledger: &mut LedgerState,
    recipient: &str,
    id: &str,
    amount: u64,
    height: u64,
) -> Result<(), OwnedTransferError> {
    let asset = ledger
        .asset_definition(id)
        .ok_or(OwnedTransferError::UnsupportedAsset)?;
    // A transfer back to its issuer redeems that amount of outstanding supply.
    if asset.issuer == recipient {
        return Ok(());
    }
    credit_issued_asset_balance_from_custody_gated(
        ledger,
        recipient,
        id,
        amount,
        AssetMovementOpKind::FastLaneRedeem,
        height,
        AssetExecutionCompatibility::strict().with_asset_gate_v1_activation_height(Some(0)),
        "FastPay redemption",
    )
    .map_err(|_| OwnedTransferError::NotConserved)
}

/// Only an active appointment can receive a new key-addressed output.
fn independent_object_owner<'a>(
    ledger: &'a LedgerState,
    key: &str,
) -> Option<(&'a postfiat_types::Account, SignatureScheme)> {
    use postfiat_types::root_accounts::object_key::ObjectKey;
    if ledger.everyday_key_owners.is_none() || !ObjectKey::encoded_width(key.len() / 2) {
        return None;
    }
    let bytes = postfiat_crypto_provider::hex_to_bytes(key).ok()?;
    let descriptor = ObjectKey::decode(&bytes)?;
    if bytes_to_hex(&bytes) != key
        || postfiat_crypto_provider::signature::validate_public_key(
            descriptor.scheme,
            descriptor.public_key,
        )
        .is_err()
    {
        return None;
    }
    let account = ledger.account(&descriptor.owner.to_string())?;
    account
        .root_authority
        .as_ref()
        .filter(|row| row.epoch != 0)?;
    Some((account, descriptor.scheme))
}

fn appointed_object_owner(ledger: &LedgerState, key: &str) -> Option<String> {
    fastpay_output_address(ledger, key, false).map(str::to_owned)
}

fn appointed_binding<'a>(
    ledger: &'a LedgerState,
    key: &str,
) -> Option<&'a postfiat_types::root_accounts::KeyAppointment> {
    let bytes = postfiat_crypto_provider::hex_to_bytes(key).ok()?;
    ledger.everyday_key_owners.as_ref()?.get(
        &postfiat_types::root_accounts::everyday_key_fingerprint(&bytes),
    )
}

fn account_for_appointed_key<'a>(
    ledger: &'a LedgerState,
    key: &str,
) -> Option<&'a postfiat_types::Account> {
    let binding = appointed_binding(ledger, key)?;
    let account = ledger.account(&binding.owner)?;
    let authority = account.root_authority.as_ref()?;
    (account.public_key_hex.as_deref() == Some(key)
        && authority.epoch > 0
        && authority.epoch == binding.epoch
        && postfiat_types::root_accounts::everyday_scheme(&authority.everyday_scheme).is_some())
    .then_some(account)
}

fn fastpay_output_address<'a>(
    ledger: &'a LedgerState,
    key: &str,
    certified: bool,
) -> Option<&'a str> {
    if let Some((account, _)) = independent_object_owner(ledger, key) {
        return Some(&account.address);
    }
    if certified {
        appointed_binding(ledger, key).map(|binding| binding.owner.as_str())
    } else {
        current_appointed_owner(ledger, key)
    }
}

fn fastpay_input_owned(
    ledger: &LedgerState,
    object: &postfiat_types::OwnedObject,
    key: &str,
    certified: bool,
) -> bool {
    if postfiat_types::root_accounts::object_key::ObjectKey::encoded_width(
        object.owner_pubkey_hex.len() / 2,
    ) || postfiat_types::root_accounts::object_key::ObjectKey::encoded_width(key.len() / 2)
    {
        return object.owner_pubkey_hex == key
            && independent_object_owner(ledger, key).is_some_and(|(account, _)| {
                Some(&account.address) == object.owner_address.as_ref()
            });
    }
    if certified && ledger.everyday_key_owners.is_some() {
        return object
            .owner_address
            .as_deref()
            .is_some_and(|owner| fastpay_output_address(ledger, key, true) == Some(owner));
    }
    current_owned_key(ledger, object) == Some(key)
}

fn current_appointed_owner<'a>(ledger: &'a LedgerState, key: &str) -> Option<&'a str> {
    account_for_appointed_key(ledger, key).map(|a| a.address.as_str())
}

/// Fee quotes count all credentials sharing the account's object limit.
pub fn owned_object_count_for_quota(ledger: &LedgerState, key: &str) -> usize {
    if ledger.everyday_key_owners.is_none() {
        let matches_key = owned_object_filter(ledger, key);
        return ledger
            .owned_objects
            .iter()
            .filter(|object| matches_key(object))
            .count();
    }
    let Some(address) = fastpay_output_address(ledger, key, false) else {
        return 0;
    };
    ledger
        .owned_objects
        .iter()
        .filter(|object| object.owner_address.as_deref() == Some(address))
        .count()
}

/// Resolve the spend credential once per inventory request.
pub fn owned_object_filter<'a>(
    ledger: &'a LedgerState,
    key: &'a str,
) -> impl Fn(&postfiat_types::OwnedObject) -> bool + 'a {
    let address = current_appointed_owner(ledger, key);
    let root = ledger.everyday_key_owners.is_some();
    move |object| {
        if root {
            if postfiat_types::root_accounts::object_key::ObjectKey::encoded_width(
                object.owner_pubkey_hex.len() / 2,
            ) {
                return key == object.owner_pubkey_hex && object.owner_address.is_some();
            }
            address.is_some() && object.owner_address.as_deref() == address
        } else {
            object.owner_address.is_none() && object.owner_pubkey_hex == key
        }
    }
}

pub fn current_owned_key<'a>(
    ledger: &'a LedgerState,
    object: &'a postfiat_types::OwnedObject,
) -> Option<&'a str> {
    match &object.owner_address {
        Some(owner) => {
            if let Some((account, _)) = independent_object_owner(ledger, &object.owner_pubkey_hex) {
                return (owner == &account.address).then_some(object.owner_pubkey_hex.as_str());
            }
            let account = ledger.account(owner)?;
            let appointment = account.root_authority.as_ref()?;
            (appointment.epoch > 0
                && postfiat_types::root_accounts::everyday_scheme(&appointment.everyday_scheme)
                    .is_some())
            .then_some(account.public_key_hex.as_deref()?)
        }
        None if ledger.everyday_key_owners.is_none() => Some(&object.owner_pubkey_hex),
        None => None,
    }
}

fn common_input_owner(ledger: &LedgerState, inputs: &[usize]) -> Option<String> {
    let first = ledger.owned_objects[*inputs.first()?]
        .owner_address
        .as_ref()?;
    inputs
        .iter()
        .all(|i| ledger.owned_objects[*i].owner_address.as_ref() == Some(first))
        .then(|| first.clone())
}

fn prepare_owned_transfer(
    ledger: &LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
) -> Result<Vec<usize>, OwnedTransferError> {
    prepare_owned_transfer_with_cap_v2(ledger, order, owner_pubkey_hex, false)
}

fn prepare_owned_transfer_with_cap_v2(
    ledger: &LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
) -> Result<Vec<usize>, OwnedTransferError> {
    prepare_fastpay_transfer(
        ledger,
        order,
        owner_pubkey_hex,
        cap_v2,
        false,
        None,
        None,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
    .map(|(inputs, _)| inputs)
}

/// Pruning retains a global floor for retired fences. A fence still in the
/// ledger can require a higher version for this particular output ID.
fn fastpay_object_mint_version(ledger: &LedgerState, id: &str) -> Result<u64, OwnedTransferError> {
    let Some(floor) = ledger.fastpay_mint_version else {
        return Ok(1);
    };
    let highest = ledger
        .fastpay_version_fences
        .iter()
        .flat_map(|fence| &fence.inputs)
        .filter(|input| input.id == id)
        .map(|input| input.version)
        .max();
    match highest {
        Some(version) => Ok(floor.max(version.checked_add(1).ok_or(OwnedTransferError::Overflow)?)),
        None => Ok(floor),
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_fastpay_transfer(
    ledger: &LedgerState,
    order: &postfiat_types::OwnedTransferOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
    lock_id: Option<&str>,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<(Vec<usize>, Vec<postfiat_types::OwnedObject>), OwnedTransferError> {
    if order.inputs.is_empty() {
        return Err(OwnedTransferError::EmptyInputs);
    }
    if order.outputs.is_empty() {
        return Err(OwnedTransferError::EmptyOutputs);
    }
    if order.inputs.len() > rules.input_limit(ledger.everyday_key_owners.is_some())
        || order.outputs.len() > postfiat_types::MAX_OWNED_OUTPUTS_PER_TRANSFER
    {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    validate_owned_memos(&order.memos)?;
    input_commitment::check(
        ledger,
        &order.inputs,
        &order.memos,
        rules.requires_input_commitment(),
    )?;
    if cap_v2 {
        let output_owners = order
            .outputs
            .iter()
            .map(|o| o.owner_pubkey_hex.as_str())
            .collect::<Vec<_>>();
        ensure_owned_object_capacity_v2(
            ledger,
            owner_pubkey_hex,
            order.inputs.len(),
            &output_owners,
        )?;
    } else {
        ensure_owned_object_capacity(
            ledger.owned_objects.len(),
            order.inputs.len(),
            order.outputs.len(),
        )?;
    }

    let issued = if ledger.everyday_key_owners.is_some() {
        order
            .outputs
            .iter()
            .find(|o| o.asset != OWNED_NATIVE_ASSET)
            .map(|o| o.asset.as_str())
    } else {
        None
    };
    let mut fee_inputs = 0u64;
    let mut fee_outputs = 0u64;
    let mut input_value = 0u64;
    let mut output_value = 0u64;
    let mut asset: Option<&str> = None;
    let mut consume_indices = Vec::with_capacity(order.inputs.len());
    let mut input_ids = std::collections::BTreeSet::new();
    for input in &order.inputs {
        if !input_ids.insert(input.id.as_str()) {
            return Err(OwnedTransferError::DuplicateInput);
        }
        let index = ledger
            .owned_object_position(&input.id)
            .ok_or(OwnedTransferError::UnknownInput)?;
        let object = &ledger.owned_objects[index];
        if object.version != input.version {
            return Err(OwnedTransferError::VersionMismatch);
        }
        if !fastpay_input_owned(ledger, object, owner_pubkey_hex, certified) {
            return Err(OwnedTransferError::NotOwner);
        }
        if let Some(principal) = issued {
            if object.asset == OWNED_NATIVE_ASSET {
                fee_inputs = fee_inputs
                    .checked_add(object.value)
                    .ok_or(OwnedTransferError::Overflow)?;
            } else if object.asset == principal {
                input_value = input_value
                    .checked_add(object.value)
                    .ok_or(OwnedTransferError::Overflow)?;
            } else {
                return Err(OwnedTransferError::MixedAssets);
            }
        } else {
            input_value = input_value
                .checked_add(object.value)
                .ok_or(OwnedTransferError::Overflow)?;
            match asset {
                None => asset = Some(object.asset.as_str()),
                Some(expected) if expected == object.asset => {}
                Some(_) => return Err(OwnedTransferError::MixedAssets),
            }
        }
        consume_indices.push(index);
    }
    let asset = issued.or(asset).ok_or(OwnedTransferError::EmptyInputs)?;
    let account = fastpay_creation_account(ledger, owner_pubkey_hex, certified)?;
    let mut created =
        owned_transfer_outputs_for_account(account, owner_pubkey_hex, order, lock_id)?;
    for object in &mut created {
        object.version = fastpay_object_mint_version(ledger, &object.id)?;
    }
    let mut output_ids = std::collections::BTreeSet::new();
    for (output, object) in order.outputs.iter().zip(&created) {
        if ledger.everyday_key_owners.is_some()
            && fastpay_output_address(ledger, &output.owner_pubkey_hex, certified).is_none()
        {
            return Err(OwnedTransferError::NotOwner);
        }
        if issued.is_some() && output.asset == OWNED_NATIVE_ASSET {
            fee_outputs = fee_outputs
                .checked_add(output.value)
                .ok_or(OwnedTransferError::Overflow)?;
        } else if output.asset == asset {
            if issued.is_some() {
                let source = fastpay_output_address(ledger, owner_pubkey_hex, certified)
                    .ok_or(OwnedTransferError::NotOwner)?;
                let recipient = fastpay_output_address(ledger, &output.owner_pubkey_hex, certified)
                    .ok_or(OwnedTransferError::NotOwner)?;
                validate_owned_issued_movement(
                    ledger,
                    asset,
                    source,
                    recipient,
                    height.ok_or(OwnedTransferError::InvalidDomain)?,
                )?;
            }
            output_value = output_value
                .checked_add(output.value)
                .ok_or(OwnedTransferError::Overflow)?;
        } else {
            return Err(OwnedTransferError::MixedAssets);
        }
        if output.value == 0 {
            return Err(OwnedTransferError::NotConserved);
        }
        if !output_ids.insert(&object.id) || ledger.owned_object(&object.id).is_some() {
            return Err(OwnedTransferError::DuplicateOutput);
        }
    }
    let conserved = if issued.is_some() {
        input_value == output_value && fee_outputs.checked_add(order.fee) == Some(fee_inputs)
    } else {
        output_value.checked_add(order.fee) == Some(input_value)
    };
    if !conserved {
        return Err(OwnedTransferError::NotConserved);
    }
    Ok((consume_indices, created))
}

/// Apply a certified owned-unwrap to the ledger. Consumes one or more owned
/// objects, credits `order.amount` to the account lane, and mints one owned
/// change object back to the owner when the selected input value exceeds
/// amount + fee.
pub fn apply_owned_unwrap(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    apply_owned_unwrap_with_cap_v2(ledger, order, owner_pubkey_hex, false)
}

pub(crate) fn apply_owned_unwrap_with_cap_v2(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "apply_owned_unwrap_with_cap_v2",
        apply_owned_unwrap_with_cap_v2(ledger, order, owner_pubkey_hex, cap_v2)
    );
    apply_fastpay_unwrap_outputs(ledger, order, owner_pubkey_hex, cap_v2, false)
}

pub fn apply_fastpay_unwrap_outputs(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    apply_fastpay_unwrap_outputs_at_height(ledger, order, owner_pubkey_hex, cap_v2, certified, None)
}

pub fn apply_fastpay_unwrap_outputs_at_height(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    settle_unwrap_with_origin(
        ledger,
        order,
        owner_pubkey_hex,
        cap_v2,
        certified,
        height,
        None,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
}

pub fn apply_fastpay_unwrap_v3_outputs(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedUnwrapOrderV3,
    owner: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    settle_unwrap_with_origin(
        ledger,
        &unwrap_v3_semantic_order(order),
        owner,
        cap_v2,
        certified,
        height,
        Some(&order.recovery.lock_id),
        rules,
    )
}

#[allow(clippy::too_many_arguments)]
fn settle_unwrap_with_origin(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
    lock_id: Option<&str>,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    if order.asset != OWNED_NATIVE_ASSET {
        if !cfg!(feature = "new-devnet-accounts")
            || ledger.everyday_key_owners.is_none()
            || height.is_none()
        {
            return Err(OwnedTransferError::UnsupportedAsset);
        }
        let mut staged = ledger.clone();
        let outcome = settle_fastpay_unwrap(
            &mut staged,
            order,
            owner_pubkey_hex,
            cap_v2,
            certified,
            height,
            lock_id,
            rules,
        )?;
        *ledger = staged;
        return Ok(outcome);
    }
    settle_fastpay_unwrap(
        ledger,
        order,
        owner_pubkey_hex,
        cap_v2,
        certified,
        height,
        lock_id,
        rules,
    )
}

fn unwrap_principal(amount: u64, asset: &str, fee: u64) -> Result<u64, OwnedTransferError> {
    if asset == OWNED_NATIVE_ASSET {
        amount.checked_add(fee).ok_or(OwnedTransferError::Overflow)
    } else {
        Ok(amount)
    }
}

#[allow(clippy::too_many_arguments)]
fn settle_fastpay_unwrap(
    ledger: &mut LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
    cap_v2: bool,
    certified: bool,
    height: Option<u64>,
    lock_id: Option<&str>,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    let (mut consume_indices, input_value) =
        prepare_fastpay_unwrap(ledger, order, owner_pubkey_hex, certified, height, rules)?;
    let required = unwrap_principal(order.amount, &order.asset, order.fee)?;
    let change = input_value - required;
    if cap_v2 {
        let output_owners: Vec<&str> = if change > 0 {
            vec![owner_pubkey_hex]
        } else {
            Vec::new()
        };
        ensure_owned_object_capacity_v2(
            ledger,
            owner_pubkey_hex,
            order.inputs.len(),
            &output_owners,
        )?;
    } else {
        ensure_owned_object_capacity(
            ledger.owned_objects.len(),
            order.inputs.len(),
            usize::from(change > 0),
        )?;
    }

    let credited_native = if order.asset == OWNED_NATIVE_ASSET {
        Some(
            ledger
                .account(&order.to_address)
                .map_or(0, |account| account.balance)
                .checked_add(order.amount)
                .ok_or(OwnedTransferError::Overflow)?,
        )
    } else {
        None
    };

    let change_object = if change > 0 {
        let spec = postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: owner_pubkey_hex.to_string(),
            value: change,
            asset: order.asset.clone(),
        };
        let account = fastpay_creation_account(ledger, owner_pubkey_hex, certified)?;
        let intent = fastpay_creation_intent(account, owner_pubkey_hex, lock_id, || {
            owned_unwrap_signing_bytes(order)
        })?;
        let id = fastpay_created_id(intent.as_ref(), owner_pubkey_hex, order.nonce, 0, &spec);
        if ledger.owned_object(&id).is_some() {
            return Err(OwnedTransferError::DuplicateOutput);
        }
        Some(postfiat_types::OwnedObject {
            owner_address: common_input_owner(ledger, &consume_indices),
            version: fastpay_object_mint_version(ledger, &id)?,
            id,
            owner_pubkey_hex: owner_pubkey_hex.to_string(),
            value: change,
            asset: order.asset.clone(),
        })
    } else {
        None
    };

    consume_indices.sort_unstable_by(|a, b| b.cmp(a));
    for idx in consume_indices {
        ledger.owned_objects.swap_remove(idx);
    }

    if let Some(object) = &change_object {
        ledger.owned_objects.push(object.clone());
    }
    if let Some(balance) = credited_native {
        ledger.ensure_account(&order.to_address).balance = balance;
    } else {
        credit_owned_issued(
            ledger,
            &order.to_address,
            &order.asset,
            order.amount,
            height.ok_or(OwnedTransferError::InvalidDomain)?,
        )?;
    }

    Ok(OwnedUnwrapOutcome {
        consumed: order.inputs.len(),
        credited: order.amount,
        credited_to: order.to_address.clone(),
        change_object,
    })
}

fn prepare_owned_unwrap(
    ledger: &LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
) -> Result<(Vec<usize>, u64), OwnedTransferError> {
    prepare_fastpay_unwrap(
        ledger,
        order,
        owner_pubkey_hex,
        false,
        None,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
}

#[allow(clippy::too_many_arguments)]
fn prepare_fastpay_unwrap(
    ledger: &LedgerState,
    order: &postfiat_types::OwnedUnwrapOrder,
    owner_pubkey_hex: &str,
    certified: bool,
    height: Option<u64>,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<(Vec<usize>, u64), OwnedTransferError> {
    if order.inputs.is_empty() {
        return Err(OwnedTransferError::EmptyInputs);
    }
    if order.amount == 0 || order.asset.is_empty() || order.to_address.is_empty() {
        return Err(OwnedTransferError::NotConserved);
    }
    if ledger.everyday_key_owners.is_some()
        && !postfiat_types::root_accounts::RootAddress::is_canonical(&order.to_address)
    {
        return Err(OwnedTransferError::InvalidDomain);
    }
    let issued = order.asset != OWNED_NATIVE_ASSET;
    if issued {
        if !cfg!(feature = "new-devnet-accounts") || ledger.everyday_key_owners.is_none() {
            return Err(OwnedTransferError::UnsupportedAsset);
        }
        let h = height.ok_or(OwnedTransferError::UnsupportedAsset)?;
        let owner = fastpay_output_address(ledger, owner_pubkey_hex, certified)
            .ok_or(OwnedTransferError::NotOwner)?;
        validate_owned_issued_movement(ledger, &order.asset, owner, &order.to_address, h)?;
    }
    if order.inputs.len() > rules.input_limit(ledger.everyday_key_owners.is_some()) {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    validate_owned_memos(&order.memos)?;
    input_commitment::check(
        ledger,
        &order.inputs,
        &order.memos,
        rules.requires_input_commitment(),
    )?;

    let mut input_value = 0u64;
    let mut fee_inputs = 0u64;
    let mut consume_indices = Vec::with_capacity(order.inputs.len());
    let mut input_ids = std::collections::BTreeSet::new();
    for input in &order.inputs {
        if !input_ids.insert(input.id.as_str()) {
            return Err(OwnedTransferError::DuplicateInput);
        }
        let index = ledger
            .owned_object_position(&input.id)
            .ok_or(OwnedTransferError::UnknownInput)?;
        let object = &ledger.owned_objects[index];
        if object.version != input.version {
            return Err(OwnedTransferError::VersionMismatch);
        }
        if !fastpay_input_owned(ledger, object, owner_pubkey_hex, certified) {
            return Err(OwnedTransferError::NotOwner);
        }
        if object.asset == order.asset {
            input_value = input_value
                .checked_add(object.value)
                .ok_or(OwnedTransferError::Overflow)?;
        } else if issued && object.asset == OWNED_NATIVE_ASSET {
            fee_inputs = fee_inputs
                .checked_add(object.value)
                .ok_or(OwnedTransferError::Overflow)?;
        } else {
            return Err(OwnedTransferError::MixedAssets);
        }
        consume_indices.push(index);
    }

    let required = unwrap_principal(order.amount, &order.asset, order.fee)?;
    if input_value < required || (issued && fee_inputs != order.fee) {
        return Err(OwnedTransferError::NotConserved);
    }
    let change = input_value - required;
    ensure_owned_object_capacity(
        ledger.owned_objects.len(),
        order.inputs.len(),
        usize::from(change > 0),
    )?;
    Ok((consume_indices, input_value))
}

fn validate_owned_memos(memos: &[postfiat_types::PaymentMemo]) -> Result<(), OwnedTransferError> {
    if memos.len() > postfiat_types::MAX_PAYMENT_MEMOS {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    let mut total_bytes = 0usize;
    for memo in memos {
        memo.validate()
            .map_err(|_| OwnedTransferError::ResourceLimitExceeded)?;
        total_bytes = total_bytes
            .checked_add(memo.byte_len())
            .ok_or(OwnedTransferError::ResourceLimitExceeded)?;
    }
    if total_bytes > postfiat_types::MAX_PAYMENT_MEMO_TOTAL_BYTES {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    Ok(())
}

fn fastpay_creation_account<'a>(
    ledger: &'a LedgerState,
    owner: &str,
    certified: bool,
) -> Result<Option<&'a postfiat_types::Account>, OwnedTransferError> {
    if ledger.everyday_key_owners.is_none() {
        return Ok(None);
    }
    fastpay_output_address(ledger, owner, certified)
        .and_then(|address| ledger.account(address))
        .map(Some)
        .ok_or(OwnedTransferError::NotOwner)
}

fn fastpay_creation_intent(
    account: Option<&postfiat_types::Account>,
    owner: &str,
    lock_id: Option<&str>,
    order_bytes: impl FnOnce() -> Vec<u8>,
) -> Result<Option<postfiat_types::root_accounts::AccountIntent>, OwnedTransferError> {
    let Some(account) = account else {
        return Ok(None);
    };
    let authority = account
        .root_authority
        .as_ref()
        .ok_or(OwnedTransferError::NotOwner)?;
    postfiat_types::root_accounts::AccountIntent::from_root(
        &account.address,
        &authority.root_public_key_hex,
        || {
            let mut body = b"postfiat.fastpay.creation.v2\0".to_vec();
            body.extend_from_slice(&(owner.len() as u64).to_be_bytes());
            body.extend_from_slice(owner.as_bytes());
            match lock_id {
                Some(lock) => {
                    body.push(1);
                    body.extend_from_slice(lock.as_bytes());
                }
                None => {
                    body.push(0);
                    body.extend(order_bytes());
                }
            }
            body
        },
    )
    .map(Some)
    .ok_or(OwnedTransferError::NotOwner)
}

fn fastpay_created_id(
    intent: Option<&postfiat_types::root_accounts::AccountIntent>,
    owner: &str,
    nonce: u64,
    index: usize,
    spec: &postfiat_types::OwnedOutputSpec,
) -> String {
    if let Some(intent) = intent {
        return account_fastpay_output_id(intent, index);
    }
    owned_output_id(owner, nonce, index, spec)
}

fn account_fastpay_output_id(
    intent: &postfiat_types::root_accounts::AccountIntent,
    index: usize,
) -> String {
    let id = intent.chain_hash.digest(&[
        b"postfiat.fastpay.output.v2\0",
        intent.id.as_bytes(),
        &(index as u64).to_be_bytes(),
    ]);
    bytes_to_hex(&id[..32])
}

/// Object IDs reserved by this unanchored certificate. An unwrap may produce change at index zero.
pub fn account_fastpay_certificate_outputs(
    ledger: &LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
) -> Result<Vec<String>, OwnedTransferError> {
    use postfiat_types::FastPayCertificateV1;
    let (owner, outputs) = match certificate {
        FastPayCertificateV1::Transfer(c) => (c.owner_pubkey_hex.as_str(), c.order.outputs.len()),
        FastPayCertificateV1::Unwrap(c) => (c.owner_pubkey_hex.as_str(), 1),
    };
    if outputs > postfiat_types::MAX_OWNED_OUTPUTS_PER_TRANSFER {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    let account = fastpay_creation_account(ledger, owner, true)?;
    let intent = fastpay_creation_intent(
        account,
        owner,
        Some(&certificate.recovery().lock_id),
        Vec::new,
    )?
    .ok_or(OwnedTransferError::NotOwner)?;
    Ok((0..outputs)
        .map(|index| account_fastpay_output_id(&intent, index))
        .collect())
}

/// Derive the output IDs for a verified order from its unsigned terms and authenticated owner.
pub fn owned_transfer_outputs_for_account(
    account: Option<&postfiat_types::Account>,
    owner: &str,
    order: &postfiat_types::OwnedTransferOrder,
    lock_id: Option<&str>,
) -> Result<Vec<postfiat_types::OwnedObject>, OwnedTransferError> {
    let intent = fastpay_creation_intent(account, owner, lock_id, || {
        owned_transfer_signing_bytes(order)
    })?;
    Ok(order
        .outputs
        .iter()
        .enumerate()
        .map(|(index, spec)| postfiat_types::OwnedObject {
            owner_address: None,
            id: fastpay_created_id(intent.as_ref(), owner, order.nonce, index, spec),
            version: 1,
            owner_pubkey_hex: spec.owner_pubkey_hex.clone(),
            value: spec.value,
            asset: spec.asset.clone(),
        })
        .collect())
}

/// Construct the exact content-addressed outputs of an authenticated transfer.
/// This is deterministic construction only; callers must verify authorization.
pub fn owned_transfer_output_objects(
    owner: &str,
    nonce: u64,
    outputs: &[postfiat_types::OwnedOutputSpec],
) -> Vec<postfiat_types::OwnedObject> {
    outputs
        .iter()
        .enumerate()
        .map(|(index, spec)| postfiat_types::OwnedObject {
            owner_address: None,
            id: owned_output_id(owner, nonce, index, spec),
            version: 1,
            owner_pubkey_hex: spec.owner_pubkey_hex.clone(),
            value: spec.value,
            asset: spec.asset.clone(),
        })
        .collect()
}

fn owned_output_id(
    owner: &str,
    nonce: u64,
    index: usize,
    spec: &postfiat_types::OwnedOutputSpec,
) -> String {
    let mut material = Vec::new();
    material.extend_from_slice(owner.as_bytes());
    material.extend(&nonce.to_le_bytes());
    material.extend(&(index as u64).to_le_bytes());
    material.extend_from_slice(spec.owner_pubkey_hex.as_bytes());
    material.extend(&spec.value.to_le_bytes());
    material.extend_from_slice(spec.asset.as_bytes());
    let h = postfiat_crypto_provider::hash_bytes("postfiat.owned-output.v1", &material);
    postfiat_crypto_provider::bytes_to_hex(&h[..32])
}

/// Wrap: debit an account balance and mint an owned object of equal value
/// (account lane -> owned lane). Value-conserving within the ledger. Native
/// PFT only: the debit always comes from `Account.balance`, so any other
/// asset label is rejected rather than minting a mislabeled object.
pub fn wrap_to_owned(
    ledger: &mut LedgerState,
    from_address: &str,
    owner_pubkey_hex: String,
    amount: u64,
    asset: String,
    object_id: String,
) -> Result<postfiat_types::OwnedObject, OwnedTransferError> {
    if asset != OWNED_NATIVE_ASSET {
        return Err(OwnedTransferError::UnsupportedAsset);
    }
    if amount == 0 {
        return Err(OwnedTransferError::NotConserved);
    }
    if ledger.owned_object(&object_id).is_some() {
        return Err(OwnedTransferError::DuplicateOutput);
    }
    ensure_owned_object_capacity(ledger.owned_objects.len(), 0, 1)?;
    let owner_address = appointed_object_owner(ledger, &owner_pubkey_hex);
    if ledger.everyday_key_owners.is_some() && owner_address.is_none() {
        return Err(OwnedTransferError::NotOwner);
    }
    let version = fastpay_object_mint_version(ledger, &object_id)?;
    {
        let account = ledger
            .account_mut(from_address)
            .ok_or(OwnedTransferError::UnknownInput)?;
        if account.balance < amount {
            return Err(OwnedTransferError::NotConserved);
        }
        account.balance -= amount;
    }
    let obj = postfiat_types::OwnedObject {
        owner_address,
        id: object_id,
        version,
        owner_pubkey_hex,
        value: amount,
        asset,
    };
    ledger.owned_objects.push(obj.clone());
    Ok(obj)
}

/// The ID of the FastPay object a signed deposit creates: the first 32 bytes of
/// `postfiat.owned-deposit-object.v1` over the deposit's signing bytes. Wallets
/// derive it from what they signed; `tests/fixtures/owned_deposit_object_v1.json`
/// pins it for the Python wallet.
pub fn owned_deposit_object_id(
    deposit: &postfiat_types::OwnedDepositV1,
) -> Result<String, OwnedTransferError> {
    let signing_bytes = deposit
        .signing_bytes()
        .map_err(|_| OwnedTransferError::InvalidDomain)?;
    let object_hash =
        postfiat_crypto_provider::hash_bytes("postfiat.owned-deposit-object.v1", &signing_bytes);
    Ok(postfiat_crypto_provider::bytes_to_hex(&object_hash[..32]))
}

/// Apply a source-account-signed deposit through the consensus-ordered primary
/// lane. The transition is constructed on a clone and published only after all
/// authorization, sequence, expiry, balance, and collision checks succeed.
pub fn apply_owned_deposit(
    ledger: &mut LedgerState,
    signed: &postfiat_types::SignedOwnedDepositV1,
    finalized_height: u64,
) -> Result<postfiat_types::OwnedObject, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "apply_owned_deposit",
        apply_owned_deposit(ledger, signed, finalized_height)
    );
    apply_owned_deposit_for_profile(
        ledger,
        signed,
        finalized_height,
        crate::AssetExecutionCompatibility::strict(),
    )
}

fn apply_owned_deposit_for_profile(
    ledger: &mut LedgerState,
    signed: &postfiat_types::SignedOwnedDepositV1,
    finalized_height: u64,
    compatibility: crate::AssetExecutionCompatibility,
) -> Result<postfiat_types::OwnedObject, OwnedTransferError> {
    let root_accounts_active =
        compatibility.root_accounts_active || ledger.everyday_key_owners.is_some();
    let deposit = &signed.deposit;
    if !crate::everyday_intent_matches(
        deposit.everyday_intent,
        compatibility.deposit_account_hash,
        ledger,
        &deposit.source_address,
        &signed.algorithm_id,
    ) {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }

    let issued = deposit.asset != OWNED_NATIVE_ASSET;
    if issued && (!cfg!(feature = "new-devnet-accounts") || ledger.everyday_key_owners.is_none()) {
        return Err(OwnedTransferError::UnsupportedAsset);
    }
    if deposit.amount_atoms == 0 || deposit.fee_pft == 0 {
        return Err(OwnedTransferError::NotConserved);
    }
    if deposit.valid_through_height < finalized_height {
        return Err(OwnedTransferError::Expired);
    }
    let mut source_guarded = false;
    if root_accounts_active {
        use postfiat_types::root_accounts::{everyday_lane_context, EVERYDAY, ROOT};
        let bytes = deposit
            .signing_bytes()
            .map_err(|_| OwnedTransferError::InvalidDomain)?;
        let (everyday, approval) = signed
            .signature
            .split_at_checked(EVERYDAY.signature_len())
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        if signed.algorithm_id != EVERYDAY.algorithm_id()
            || !crate::verify_lane_account(
                ledger,
                &deposit.source_address,
                &signed.algorithm_id,
                &deposit.source_pubkey,
                postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
                &bytes,
                everyday,
            )
        {
            return Err(OwnedTransferError::OwnerAuthFailed);
        }
        let dest_ok = deposit.destination_owner_pubkey.len() == EVERYDAY.public_key_len()
            || postfiat_types::root_accounts::object_key::ObjectKey::decode(
                &deposit.destination_owner_pubkey,
            )
            .is_some_and(|d| d.scheme == EVERYDAY);
        if !dest_ok {
            return Err(OwnedTransferError::OwnerAuthFailed);
        }
        let first_spend = finalized_height
            .checked_add(1)
            .ok_or(OwnedTransferError::InvalidRecovery)?;
        if ledger.everyday_retired(first_spend) {
            return Err(OwnedTransferError::InvalidRecovery);
        }
        let auth = ledger
            .account(&deposit.source_address)
            .and_then(|account| account.root_authority.as_ref())
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let guarded = auth.epochs.last().is_some_and(|row| row.guard);
        source_guarded = guarded;
        if let Some(policy) = &ledger.fastpay_recovery_policy {
            check_fastpay_suites(policy, first_spend, guarded)?;
        }
        let ok = if guarded {
            hex_to_bytes(auth.active_root()).is_ok_and(|pk| {
                verify_signature(
                    ROOT,
                    &pk,
                    &everyday_lane_context(postfiat_types::OWNED_DEPOSIT_CONTEXT_V1, auth.epoch),
                    &bytes,
                    approval,
                )
                .is_ok()
            })
        } else {
            approval.is_empty()
        };
        if !ok {
            return Err(OwnedTransferError::OwnerAuthFailed);
        }
    } else {
        if signed.algorithm_id != postfiat_crypto_provider::ML_DSA_65_ALGORITHM
            || !postfiat_crypto_provider::ml_dsa_65_verify_with_context(
                &deposit.source_pubkey,
                &deposit
                    .signing_bytes()
                    .map_err(|_| OwnedTransferError::InvalidDomain)?,
                &signed.signature,
                postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
            )
        {
            return Err(OwnedTransferError::OwnerAuthFailed);
        }
        if postfiat_crypto_provider::address_from_public_key(&deposit.source_pubkey)
            != deposit.source_address
            || deposit.destination_owner_pubkey.len()
                != postfiat_crypto_provider::ML_DSA_65_PUBLIC_KEY_BYTES
        {
            return Err(OwnedTransferError::OwnerAuthFailed);
        }
    }
    let owner_key = bytes_to_hex(&deposit.destination_owner_pubkey);
    let owner_address = if root_accounts_active {
        Some(appointed_object_owner(ledger, &owner_key).ok_or(OwnedTransferError::NotOwner)?)
    } else {
        None
    };
    let object_id = owned_deposit_object_id(deposit)?;
    if ledger.owned_object(&object_id).is_some() {
        return Err(OwnedTransferError::DuplicateOutput);
    }
    ensure_owned_object_capacity(ledger.owned_objects.len(), 0, 1)?;
    let mut next = ledger.clone();
    if issued {
        let recipient = owner_address
            .as_deref()
            .ok_or(OwnedTransferError::NotOwner)?;
        validate_owned_issued_movement(
            &next,
            &deposit.asset,
            &deposit.source_address,
            recipient,
            finalized_height,
        )?;
        debit_issued_asset_balance(
            &mut next,
            &deposit.source_address,
            &deposit.asset,
            deposit.amount_atoms,
            "FastPay deposit",
        )
        .map_err(|_| OwnedTransferError::NotConserved)?;
    }
    let account = next
        .account_mut(&deposit.source_address)
        .ok_or(OwnedTransferError::UnknownInput)?;
    if account.sequence.checked_add(1) != Some(deposit.sequence) {
        return Err(OwnedTransferError::InvalidSequence);
    }
    let source_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&deposit.source_pubkey);
    if account
        .public_key_hex
        .as_ref()
        .is_some_and(|public_key| public_key != &source_pubkey_hex)
    {
        return Err(OwnedTransferError::NotOwner);
    }
    let native_amount = if issued { 0 } else { deposit.amount_atoms };
    let debit = native_amount
        .checked_add(deposit.fee_pft)
        .ok_or(OwnedTransferError::Overflow)?;
    account.balance = account
        .balance
        .checked_sub(debit)
        .ok_or(OwnedTransferError::NotConserved)?;
    if root_accounts_active {
        if account.balance < crate::ACCOUNT_RESERVE {
            return Err(OwnedTransferError::NotConserved);
        }
        let auth = account
            .root_authority
            .as_mut()
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        if !source_guarded {
            auth.spending = auth
                .spending
                .after_debit(
                    finalized_height,
                    compatibility.account_window_blocks,
                    debit.into(),
                )
                .map_err(|_| OwnedTransferError::NotConserved)?;
        }
        account.sequence = deposit.sequence;
    } else {
        account.sequence = deposit.sequence;
    }
    if !root_accounts_active && account.public_key_hex.is_none() {
        account.public_key_hex = Some(source_pubkey_hex);
    }
    let object = postfiat_types::OwnedObject {
        owner_address,
        version: fastpay_object_mint_version(ledger, &object_id)?,
        id: object_id,
        owner_pubkey_hex: owner_key,
        value: deposit.amount_atoms,
        asset: deposit.asset.clone(),
    };
    next.owned_objects.push(object.clone());
    *ledger = next;
    Ok(object)
}

/// Unwrap: retire an owned object and credit its value to an account balance
/// (owned lane -> account lane). Only the object's owner may unwrap it.
pub fn unwrap_from_owned(
    ledger: &mut LedgerState,
    object_id: &str,
    owner_pubkey_hex: &str,
    to_address: &str,
) -> Result<u64, OwnedTransferError> {
    let idx = ledger
        .owned_object_position(object_id)
        .ok_or(OwnedTransferError::UnknownInput)?;
    if current_owned_key(ledger, &ledger.owned_objects[idx]) != Some(owner_pubkey_hex) {
        return Err(OwnedTransferError::NotOwner);
    }
    if ledger.owned_objects[idx].asset != OWNED_NATIVE_ASSET {
        return Err(OwnedTransferError::UnsupportedAsset);
    }
    if to_address.is_empty()
        || (ledger.everyday_key_owners.is_some()
            && !postfiat_types::root_accounts::RootAddress::is_canonical(to_address))
    {
        return Err(OwnedTransferError::NotConserved);
    }
    let credited_balance = ledger
        .account(to_address)
        .map(|account| account.balance)
        .unwrap_or_default()
        .checked_add(ledger.owned_objects[idx].value)
        .ok_or(OwnedTransferError::Overflow)?;
    let obj = ledger.owned_objects.swap_remove(idx);
    let account = ledger.ensure_account(to_address);
    account.balance = credited_balance;
    Ok(obj.value)
}

#[cfg(test)]
mod owned_transfer_tests {
    use super::*;

    fn domain() -> postfiat_types::OwnedCertificateDomain {
        postfiat_types::OwnedCertificateDomain {
            schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
            chain_id: "postfiat-owned-test".to_string(),
            genesis_hash: "ab".repeat(48),
            protocol_version: 1,
            registry_id: "cd".repeat(48),
        }
    }

    fn object(id: &str, owner: &str, value: u64, asset: &str) -> postfiat_types::OwnedObject {
        postfiat_types::OwnedObject {
            owner_address: None,
            id: id.into(),
            version: 1,
            owner_pubkey_hex: owner.into(),
            value,
            asset: asset.into(),
        }
    }

    #[test]
    fn signed_input_commitment_detects_same_version_substitution() {
        let mut ledger = LedgerState::empty();
        let o = object("a", "alice", 42, "PFT");
        let m = fastpay_input_commitment([&o].into_iter());
        assert_eq!(m.memo_data, "48995e05d106bedb52beaf11b309a8b47819506e0c9fba3905b8b05752cb8d2ab7df5daf919ce28a9c1aa3d70b0663d9");
        ledger.owned_objects.push(o.clone());
        let mut order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: o.id,
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "alice".into(),
                value: 42,
                asset: "PFT".into(),
            }],
            fee: 0,
            nonce: 7,
            memos: vec![m.clone()],
        };
        let genesis: Genesis = serde_json::from_str(include_str!(
            "../../node/testdata/wan-devnet-height-2-seed/genesis.json"
        ))
        .unwrap();
        let rules = genesis.fastpay_profile_rules_at(1);
        assert!(!rules.requires_input_commitment());
        let mut strict = genesis.clone();
        strict.fastpay_require_input_commitment = true;
        assert_ne!(genesis_hash(&genesis), genesis_hash(&strict));
        let strict_rules = strict.fastpay_profile_rules_at(1);
        assert!(strict_rules.requires_input_commitment());
        let signed = owned_transfer_signing_bytes(&order);
        let mut valid = ledger.clone();
        apply_owned_transfer(&mut valid, &order, "alice").unwrap();
        ledger.owned_objects[0].owner_address = Some("different".into());
        let before = ledger.clone();
        assert_eq!(
            apply_owned_transfer(&mut ledger, &order, "alice").unwrap_err(),
            OwnedTransferError::InvalidDomain
        );
        assert_eq!(ledger, before);
        order.memos.push(m);
        assert!(apply_owned_transfer(&mut ledger, &order, "alice").is_err());
        order.memos.clear();
        ledger.owned_objects[0].owner_address = None;
        assert_ne!(owned_transfer_signing_bytes(&order), signed);
        assert!(prepare_fastpay_transfer(
            &ledger,
            &order,
            "alice",
            false,
            false,
            None,
            None,
            strict_rules
        )
        .is_err());
        assert!(prepare_fastpay_transfer(
            &ledger, &order, "alice", false, false, None, None, rules
        )
        .is_ok());
    }

    #[test]
    fn owned_object_capacity_allows_retirement_but_rejects_growth_at_the_cap() {
        ensure_owned_object_capacity(postfiat_types::MAX_OWNED_OBJECTS, 1, 1)
            .expect("non-growing transition remains valid at the cap");
        assert_eq!(
            ensure_owned_object_capacity(postfiat_types::MAX_OWNED_OBJECTS, 0, 1),
            Err(OwnedTransferError::ResourceLimitExceeded)
        );
    }

    #[test]
    fn owned_object_capacity_property_rejects_growth_across_the_limit() {
        let cap = postfiat_types::MAX_OWNED_OBJECTS;
        for offset in 0..=64 {
            for consumed in 0..=8 {
                for created in 0..=8 {
                    let current = cap.saturating_sub(offset);
                    let expected =
                        created <= consumed || current.saturating_add(created - consumed) <= cap;
                    assert_eq!(
                        ensure_owned_object_capacity(current, consumed, created).is_ok(),
                        expected,
                        "current={current} consumed={consumed} created={created}"
                    );
                }
            }
        }
        assert_eq!(
            ensure_owned_object_capacity(usize::MAX, 0, 1),
            Err(OwnedTransferError::ResourceLimitExceeded)
        );
    }

    #[test]
    fn applies_conserving_transfer() {
        let mut ledger = LedgerState::empty();
        ledger
            .owned_objects
            .push(object("aa", "ownerA", 100, "PFT"));
        let order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "aa".into(),
                version: 1,
            }],
            outputs: vec![
                postfiat_types::OwnedOutputSpec {
                    owner_pubkey_hex: "recipient".into(),
                    value: 90,
                    asset: "PFT".into(),
                },
                postfiat_types::OwnedOutputSpec {
                    owner_pubkey_hex: "ownerA".into(),
                    value: 9,
                    asset: "PFT".into(),
                },
            ],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        let out = apply_owned_transfer(&mut ledger, &order, "ownerA").expect("apply");
        assert_eq!(out.consumed, 1);
        assert_eq!(out.created.len(), 2);
        // Frozen IDs from the pre-extraction implementation. Output order,
        // owner, amount, asset, nonce and version must remain wire compatible.
        assert_eq!(
            out.created[0].id,
            "04d5cbf9e4bbd9403688f1c4ab1556eaac70ef35a692abbf28abb4d74d534d98"
        );
        assert_eq!(
            out.created[1].id,
            "78392faf369acb000e0ced2d43b6542e081a8a10b63bd250df38424eb55f4ed3"
        );
        assert_eq!(
            out.created,
            owned_transfer_output_objects("ownerA", 1, &order.outputs)
        );
        for (object, spec) in out.created.iter().zip(&order.outputs) {
            assert_eq!(object.version, 1);
            assert_eq!(object.owner_pubkey_hex, spec.owner_pubkey_hex);
            assert_eq!(object.value, spec.value);
            assert_eq!(object.asset, spec.asset);
        }
        // Frozen IDs from the pre-extraction implementation. Output order,
        // owner, amount, asset, nonce and version must remain wire compatible.
        assert_eq!(
            out.created[0].id,
            "04d5cbf9e4bbd9403688f1c4ab1556eaac70ef35a692abbf28abb4d74d534d98"
        );
        assert_eq!(
            out.created[1].id,
            "78392faf369acb000e0ced2d43b6542e081a8a10b63bd250df38424eb55f4ed3"
        );
        assert_eq!(
            out.created,
            owned_transfer_output_objects("ownerA", 1, &order.outputs)
        );
        for (object, spec) in out.created.iter().zip(&order.outputs) {
            assert_eq!(object.version, 1);
            assert_eq!(object.owner_pubkey_hex, spec.owner_pubkey_hex);
            assert_eq!(object.value, spec.value);
            assert_eq!(object.asset, spec.asset);
        }
        assert_eq!(out.created.iter().map(|o| o.value).sum::<u64>(), 99);
        assert!(ledger.owned_objects.iter().all(|o| o.id != "aa"));
        assert_eq!(ledger.owned_objects.len(), 2);
    }

    #[test]
    fn rejects_replay_of_consumed_input() {
        let mut ledger = LedgerState::empty();
        ledger
            .owned_objects
            .push(object("aa", "ownerA", 100, "PFT"));
        let order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "aa".into(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "ownerA".into(),
                value: 100,
                asset: "PFT".into(),
            }],
            fee: 0,
            nonce: 1,
            memos: Vec::new(),
        };
        apply_owned_transfer(&mut ledger, &order, "ownerA").expect("first");
        assert_eq!(
            apply_owned_transfer(&mut ledger, &order, "ownerA").unwrap_err(),
            OwnedTransferError::UnknownInput
        );
    }

    #[test]
    fn rejects_non_conserving_wrong_owner_and_version() {
        let mut ledger = LedgerState::empty();
        ledger
            .owned_objects
            .push(object("aa", "ownerA", 100, "PFT"));
        // non-conserving
        let bad = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "aa".into(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "ownerA".into(),
                value: 200,
                asset: "PFT".into(),
            }],
            fee: 0,
            nonce: 1,
            memos: Vec::new(),
        };
        assert_eq!(
            apply_owned_transfer(&mut ledger, &bad, "ownerA").unwrap_err(),
            OwnedTransferError::NotConserved
        );
        // wrong owner
        let wrong = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "aa".into(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "x".into(),
                value: 100,
                asset: "PFT".into(),
            }],
            fee: 0,
            nonce: 2,
            memos: Vec::new(),
        };
        assert_eq!(
            apply_owned_transfer(&mut ledger, &wrong, "notTheOwner").unwrap_err(),
            OwnedTransferError::NotOwner
        );
        // version mismatch
        let vm = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "aa".into(),
                version: 99,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "ownerA".into(),
                value: 100,
                asset: "PFT".into(),
            }],
            fee: 0,
            nonce: 3,
            memos: Vec::new(),
        };
        assert_eq!(
            apply_owned_transfer(&mut ledger, &vm, "ownerA").unwrap_err(),
            OwnedTransferError::VersionMismatch
        );
    }

    #[test]
    fn wrap_and_unwrap_bridge_is_value_conserving() {
        let mut ledger = LedgerState::empty();
        ledger.accounts.push(postfiat_types::Account {
            root_authority: None,
            address: "alice".into(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        // wrap: 100 balance -> 100 owned object
        let obj = wrap_to_owned(
            &mut ledger,
            "alice",
            "alicepk".into(),
            100,
            "PFT".into(),
            "obj1".into(),
        )
        .expect("wrap");
        assert_eq!(obj.value, 100);
        assert_eq!(ledger.account("alice").map(|a| a.balance).unwrap_or(0), 0);
        assert_eq!(ledger.owned_objects.len(), 1);
        // unwrap: 100 owned -> 100 balance credited to bob
        let credited = unwrap_from_owned(&mut ledger, "obj1", "alicepk", "bob").expect("unwrap");
        assert_eq!(credited, 100);
        assert!(ledger.owned_objects.is_empty());
        assert_eq!(ledger.account("bob").map(|a| a.balance).unwrap_or(0), 100);
    }

    #[test]
    fn wrap_rejects_non_native_asset_without_mutation() {
        let mut ledger = LedgerState::empty();
        ledger.accounts.push(postfiat_types::Account {
            root_authority: None,
            address: "alice".into(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        for asset in ["pfUSDC", "a651", "pft", ""] {
            assert_eq!(
                wrap_to_owned(
                    &mut ledger,
                    "alice",
                    "alicepk".into(),
                    50,
                    asset.into(),
                    "obj".into()
                )
                .unwrap_err(),
                OwnedTransferError::UnsupportedAsset,
                "asset {asset:?} must be rejected"
            );
        }
        assert_eq!(ledger.account("alice").map(|a| a.balance), Some(100));
        assert!(ledger.owned_objects.is_empty());
    }

    #[test]
    fn wrap_rejects_duplicate_object_id_without_mutation() {
        let mut ledger = LedgerState::empty();
        ledger.accounts.push(postfiat_types::Account {
            root_authority: None,
            address: "alice".into(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        ledger
            .owned_objects
            .push(object("already-live", "existing-owner", 25, "PFT"));
        let before = ledger.clone();

        assert_eq!(
            wrap_to_owned(
                &mut ledger,
                "alice",
                "new-owner".into(),
                50,
                "PFT".into(),
                "already-live".into(),
            )
            .expect_err("a live object id must never be overwritten or duplicated"),
            OwnedTransferError::DuplicateOutput
        );
        assert_eq!(ledger, before, "collision rejection must be atomic");
    }

    #[test]
    fn unwrap_rejects_non_native_asset_without_mutation() {
        let mut ledger = LedgerState::empty();
        ledger
            .owned_objects
            .push(object("issued", "owner", 70, "pfUSDC"));
        let before = ledger.clone();

        assert_eq!(
            unwrap_from_owned(&mut ledger, "issued", "owner", "recipient")
                .expect_err("issued custody must never credit the native PFT account field"),
            OwnedTransferError::UnsupportedAsset
        );
        assert_eq!(
            ledger, before,
            "wrong-lane unwrap must not consume its input"
        );
    }

    #[test]
    fn unwrap_overflow_rejects_without_consuming_input() {
        let mut ledger = LedgerState::empty();
        ledger.accounts.push(postfiat_types::Account {
            root_authority: None,
            address: "recipient".into(),
            balance: u64::MAX,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        ledger
            .owned_objects
            .push(object("native", "owner", 1, OWNED_NATIVE_ASSET));
        let before = ledger.clone();

        assert_eq!(
            unwrap_from_owned(&mut ledger, "native", "owner", "recipient")
                .expect_err("credit overflow must fail before consuming the object"),
            OwnedTransferError::Overflow
        );
        assert_eq!(ledger, before, "overflow rejection must be atomic");
    }

    #[test]
    fn certified_unwrap_rejects_non_native_asset_and_overflow_without_mutation() {
        let mut ledger = LedgerState::empty();
        ledger.accounts.push(postfiat_types::Account {
            root_authority: None,
            address: "recipient".into(),
            balance: u64::MAX,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        ledger
            .owned_objects
            .push(object("issued", "owner", 1, "pfUSDC"));
        let wrong_asset = postfiat_types::OwnedUnwrapOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "issued".into(),
                version: 1,
            }],
            to_address: "recipient".into(),
            amount: 1,
            asset: "pfUSDC".into(),
            fee: 0,
            nonce: 1,
            memos: Vec::new(),
        };
        let before_wrong_asset = ledger.clone();
        assert_eq!(
            apply_owned_unwrap(&mut ledger, &wrong_asset, "owner")
                .expect_err("issued custody must not unwrap into native PFT"),
            OwnedTransferError::UnsupportedAsset
        );
        assert_eq!(ledger, before_wrong_asset);

        ledger.owned_objects[0].asset = OWNED_NATIVE_ASSET.into();
        let mut native = wrong_asset;
        native.asset = OWNED_NATIVE_ASSET.into();
        let before_overflow = ledger.clone();
        assert_eq!(
            apply_owned_unwrap(&mut ledger, &native, "owner")
                .expect_err("credit overflow must fail before certified input consumption"),
            OwnedTransferError::Overflow
        );
        assert_eq!(ledger, before_overflow, "certified unwrap must be atomic");
    }

    #[test]
    fn wrap_rejects_insufficient_balance_and_unwrap_rejects_non_owner() {
        let mut ledger = LedgerState::empty();
        ledger.accounts.push(postfiat_types::Account {
            root_authority: None,
            address: "alice".into(),
            balance: 10,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        // insufficient balance
        assert_eq!(
            wrap_to_owned(
                &mut ledger,
                "alice",
                "k".into(),
                100,
                "PFT".into(),
                "o".into()
            )
            .unwrap_err(),
            OwnedTransferError::NotConserved
        );
        // unknown account
        assert_eq!(
            wrap_to_owned(
                &mut ledger,
                "ghost",
                "k".into(),
                1,
                "PFT".into(),
                "o".into()
            )
            .unwrap_err(),
            OwnedTransferError::UnknownInput
        );
        // unwrap as non-owner rejected
        ledger.accounts[0].balance = 100;
        wrap_to_owned(
            &mut ledger,
            "alice",
            "alicepk".into(),
            50,
            "PFT".into(),
            "obj".into(),
        )
        .expect("wrap");
        assert_eq!(
            unwrap_from_owned(&mut ledger, "obj", "wrongpk", "bob").unwrap_err(),
            OwnedTransferError::NotOwner
        );
    }

    #[test]
    fn certified_unwrap_credits_amount_and_mints_change() {
        let mut ledger = LedgerState::empty();
        let owner_kp = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
        let owner_pk_hex = postfiat_crypto_provider::bytes_to_hex(&owner_kp.public_key);
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: "obj".into(),
            version: 1,
            owner_pubkey_hex: owner_pk_hex.clone(),
            value: 200,
            asset: "PFT".into(),
        });
        let order = postfiat_types::OwnedUnwrapOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "obj".into(),
                version: 1,
            }],
            to_address: "alice".into(),
            amount: 75,
            asset: "PFT".into(),
            fee: 5,
            nonce: 42,
            memos: Vec::new(),
        };
        let sb = owned_unwrap_signing_bytes(&order);
        let owner_sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner_kp.private_key,
            &sb,
            OWNED_UNWRAP_CONTEXT,
        )
        .unwrap();
        let vs: Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)> = (0..3)
            .map(|i| {
                (
                    format!("v{i}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen().unwrap(),
                )
            })
            .collect();
        let pks: Vec<(String, String)> = vs
            .iter()
            .map(|(id, kp)| {
                (
                    id.clone(),
                    postfiat_crypto_provider::bytes_to_hex(&kp.public_key),
                )
            })
            .collect();
        let votes = vs
            .iter()
            .map(|(id, kp)| {
                let sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &kp.private_key,
                    &sb,
                    OWNED_UNWRAP_CONTEXT,
                )
                .unwrap();
                postfiat_types::OwnedUnwrapVote {
                    validator_id: id.clone(),
                    signature_hex: postfiat_crypto_provider::bytes_to_hex(&sig),
                }
            })
            .collect();
        let cert = postfiat_types::OwnedUnwrapCertificate {
            order,
            owner_pubkey_hex: owner_pk_hex.clone(),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_sig),
            votes,
        };

        let out = apply_owned_unwrap_certificate(&mut ledger, &cert, &pks, &domain(), 3)
            .expect("unwrap apply");
        assert_eq!(out.consumed, 1);
        assert_eq!(out.credited, 75);
        assert_eq!(ledger.account("alice").map(|a| a.balance), Some(75));
        assert!(ledger.owned_objects.iter().all(|o| o.id != "obj"));
        let change = out.change_object.expect("change");
        assert_eq!(change.owner_pubkey_hex, owner_pk_hex);
        assert_eq!(change.value, 120);
        assert_eq!(ledger.owned_objects, vec![change]);
    }

    #[test]
    fn certified_unwrap_combines_fragmented_inputs() {
        let mut ledger = LedgerState::empty();
        let owner_kp = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
        let owner_pk_hex = postfiat_crypto_provider::bytes_to_hex(&owner_kp.public_key);
        for index in 0..20 {
            ledger.owned_objects.push(postfiat_types::OwnedObject {
                owner_address: None,
                id: format!("obj-{index}"),
                version: 1,
                owner_pubkey_hex: owner_pk_hex.clone(),
                value: 100,
                asset: "PFT".into(),
            });
        }
        let order = postfiat_types::OwnedUnwrapOrder {
            domain: domain(),
            inputs: (0..20)
                .map(|index| postfiat_types::OwnedObjectRef {
                    id: format!("obj-{index}"),
                    version: 1,
                })
                .collect(),
            to_address: "alice".into(),
            amount: 1950,
            asset: "PFT".into(),
            fee: 0,
            nonce: 43,
            memos: Vec::new(),
        };
        let sb = owned_unwrap_signing_bytes(&order);
        let owner_sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner_kp.private_key,
            &sb,
            OWNED_UNWRAP_CONTEXT,
        )
        .unwrap();
        let vs: Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)> = (0..3)
            .map(|i| {
                (
                    format!("v{i}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen().unwrap(),
                )
            })
            .collect();
        let pks: Vec<(String, String)> = vs
            .iter()
            .map(|(id, kp)| {
                (
                    id.clone(),
                    postfiat_crypto_provider::bytes_to_hex(&kp.public_key),
                )
            })
            .collect();
        let votes = vs
            .iter()
            .map(|(id, kp)| {
                let sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &kp.private_key,
                    &sb,
                    OWNED_UNWRAP_CONTEXT,
                )
                .unwrap();
                postfiat_types::OwnedUnwrapVote {
                    validator_id: id.clone(),
                    signature_hex: postfiat_crypto_provider::bytes_to_hex(&sig),
                }
            })
            .collect();
        let cert = postfiat_types::OwnedUnwrapCertificate {
            order,
            owner_pubkey_hex: owner_pk_hex.clone(),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_sig),
            votes,
        };

        let out = apply_owned_unwrap_certificate(&mut ledger, &cert, &pks, &domain(), 3)
            .expect("unwrap apply");
        assert_eq!(out.consumed, 20);
        assert_eq!(out.credited, 1950);
        assert_eq!(ledger.account("alice").map(|a| a.balance), Some(1950));
        let change = out.change_object.expect("change");
        assert_eq!(change.owner_pubkey_hex, owner_pk_hex);
        assert_eq!(change.value, 50);
        assert_eq!(ledger.owned_objects, vec![change]);
    }

    #[test]
    fn certified_unwrap_rejects_bad_owner_auth_and_low_quorum() {
        let mut ledger = LedgerState::empty();
        let owner_kp = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
        let owner_pk_hex = postfiat_crypto_provider::bytes_to_hex(&owner_kp.public_key);
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: "obj".into(),
            version: 1,
            owner_pubkey_hex: owner_pk_hex.clone(),
            value: 100,
            asset: "PFT".into(),
        });
        let order = postfiat_types::OwnedUnwrapOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "obj".into(),
                version: 1,
            }],
            to_address: "alice".into(),
            amount: 100,
            asset: "PFT".into(),
            fee: 0,
            nonce: 7,
            memos: Vec::new(),
        };
        let sb = owned_unwrap_signing_bytes(&order);
        let owner_sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner_kp.private_key,
            &sb,
            OWNED_UNWRAP_CONTEXT,
        )
        .unwrap();
        let vs: Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)> = (0..2)
            .map(|i| {
                (
                    format!("v{i}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen().unwrap(),
                )
            })
            .collect();
        let pks: Vec<(String, String)> = vs
            .iter()
            .map(|(id, kp)| {
                (
                    id.clone(),
                    postfiat_crypto_provider::bytes_to_hex(&kp.public_key),
                )
            })
            .collect();
        let votes = vs
            .iter()
            .map(|(id, kp)| {
                let sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &kp.private_key,
                    &sb,
                    OWNED_UNWRAP_CONTEXT,
                )
                .unwrap();
                postfiat_types::OwnedUnwrapVote {
                    validator_id: id.clone(),
                    signature_hex: postfiat_crypto_provider::bytes_to_hex(&sig),
                }
            })
            .collect();
        let cert = postfiat_types::OwnedUnwrapCertificate {
            order,
            owner_pubkey_hex: owner_pk_hex,
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_sig),
            votes,
        };

        assert_eq!(
            apply_owned_unwrap_certificate(&mut ledger, &cert, &pks, &domain(), 3).unwrap_err(),
            OwnedTransferError::InsufficientQuorum { have: 2, need: 3 }
        );
        let mut bad = cert.clone();
        bad.owner_signature_hex = "00".into();
        assert_eq!(
            apply_owned_unwrap_certificate(&mut ledger, &bad, &pks, &domain(), 2).unwrap_err(),
            OwnedTransferError::OwnerAuthFailed
        );
    }

    #[test]
    fn certified_apply_verifies_owner_auth_and_quorum() {
        let mut ledger = LedgerState::empty();
        let owner_kp = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
        let owner_pk_hex = postfiat_crypto_provider::bytes_to_hex(&owner_kp.public_key);
        let mint = |id: &str| postfiat_types::OwnedObject {
            owner_address: None,
            id: id.into(),
            version: 1,
            owner_pubkey_hex: owner_pk_hex.clone(),
            value: 100,
            asset: "PFT".into(),
        };
        let order_over = |input_id: &str, nonce: u64| postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: input_id.into(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: owner_pk_hex.clone(),
                value: 100,
                asset: "PFT".into(),
            }],
            fee: 0,
            nonce,
            memos: Vec::new(),
        };
        let sign_cert =
            |order: postfiat_types::OwnedTransferOrder,
             vs: &[(String, postfiat_crypto_provider::MlDsa65KeyPair)]| {
                let sb = owned_transfer_signing_bytes(&order);
                let owner_sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &owner_kp.private_key,
                    &sb,
                    OWNED_TRANSFER_CONTEXT,
                )
                .unwrap();
                let votes: Vec<postfiat_types::OwnedTransferVote> = vs
                    .iter()
                    .map(|(id, kp)| {
                        let sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                            &kp.private_key,
                            &sb,
                            OWNED_TRANSFER_CONTEXT,
                        )
                        .unwrap();
                        postfiat_types::OwnedTransferVote {
                            validator_id: id.clone(),
                            signature_hex: postfiat_crypto_provider::bytes_to_hex(&sig),
                        }
                    })
                    .collect();
                postfiat_types::OwnedTransferCertificate {
                    order,
                    owner_pubkey_hex: owner_pk_hex.clone(),
                    owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_sig),
                    votes,
                }
            };
        let vs: Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)> = (0..3)
            .map(|i| {
                (
                    format!("v{i}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen().unwrap(),
                )
            })
            .collect();
        let pks: Vec<(String, String)> = vs
            .iter()
            .map(|(id, kp)| {
                (
                    id.clone(),
                    postfiat_crypto_provider::bytes_to_hex(&kp.public_key),
                )
            })
            .collect();

        // quorum 3 with 3 valid votes -> applies
        ledger.owned_objects.push(mint("obj"));
        let cert = sign_cert(order_over("obj", 1), &vs);
        let out =
            apply_owned_certificate(&mut ledger, &cert, &pks, &domain(), 3).expect("cert apply");
        assert_eq!(out.consumed, 1);

        // insufficient quorum (need 4, have 3) -> rejected
        ledger.owned_objects.push(mint("obj2"));
        let cert2 = sign_cert(order_over("obj2", 2), &vs);
        assert_eq!(
            apply_owned_certificate(&mut ledger, &cert2, &pks, &domain(), 4).unwrap_err(),
            OwnedTransferError::InsufficientQuorum { have: 3, need: 4 }
        );
        // tampered owner signature -> OwnerAuthFailed
        let mut bad = cert2.clone();
        bad.owner_signature_hex = "00".into();
        assert_eq!(
            apply_owned_certificate(&mut ledger, &bad, &pks, &domain(), 3).unwrap_err(),
            OwnedTransferError::OwnerAuthFailed
        );
    }

    #[test]
    fn foreign_domain_certificate_is_rejected_without_state_mutation() {
        let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
        let suite = if crate::tests::root_fixture_enabled() {
            postfiat_types::validator_profile::ACTIVE
        } else {
            postfiat_crypto_provider::signature::SignatureScheme::MlDsa65
        };
        let validator =
            postfiat_crypto_provider::signature::keygen(suite).expect("validator keygen");
        let owner_pubkey_hex = crate::tests::fixture_public(&owner);
        let order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "domain-object".to_string(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: owner_pubkey_hex.clone(),
                value: 100,
                asset: "PFT".to_string(),
            }],
            fee: 0,
            nonce: 7,
            memos: Vec::new(),
        };
        let signing_bytes = owned_transfer_signing_bytes(&order);
        let owner_signature = crate::tests::fixture_context_sign(
            &owner,
            OWNED_TRANSFER_CONTEXT,
            &signing_bytes,
            true,
        );
        let vote_signature = postfiat_crypto_provider::signature::sign(
            suite,
            &validator.private_key,
            OWNED_TRANSFER_CONTEXT,
            &signing_bytes,
        )
        .expect("validator sign");
        let cert = postfiat_types::OwnedTransferCertificate {
            order,
            owner_pubkey_hex: owner_pubkey_hex.clone(),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_signature),
            votes: vec![postfiat_types::OwnedTransferVote {
                validator_id: "validator-0".to_string(),
                signature_hex: postfiat_crypto_provider::bytes_to_hex(&vote_signature),
            }],
        };
        let validator_pks = vec![(
            "validator-0".to_string(),
            postfiat_crypto_provider::bytes_to_hex(&validator.public_key),
        )];
        let mut expected_domain = domain();
        expected_domain.chain_id = "postfiat-other-chain".to_string();
        let address = crate::tests::fixture_address(&owner.public_key);
        let mut ledger = LedgerState::new(vec![crate::tests::fixture_account(
            &address,
            1000,
            Some(owner_pubkey_hex.clone()),
        )]);
        let mut input = object("domain-object", &owner_pubkey_hex, 100, "PFT");
        if crate::tests::root_fixture_enabled() {
            crate::tests::initialize_appointment_index(&mut ledger);
            input.owner_address = Some(address.clone());
        }
        ledger.owned_objects.push(input);
        let before = ledger.clone();

        assert_eq!(
            apply_owned_certificate(&mut ledger, &cert, &validator_pks, &expected_domain, 1)
                .expect_err("foreign-domain certificate must fail closed"),
            OwnedTransferError::InvalidDomain
        );
        assert_eq!(ledger, before);
        let result =
            apply_owned_certificate(&mut ledger, &cert, &validator_pks, &domain(), 1).unwrap();
        assert_eq!(result.created[0].owner_pubkey_hex, owner_pubkey_hex);
        if crate::tests::root_fixture_enabled() {
            assert_eq!(
                result.created[0].owner_address.as_deref(),
                Some(address.as_str())
            );
            eprintln!("PROFILE_RECEIPT\towned_transfer\ttrue\taccepted\tverified owner and registered validator vote");
        }
    }

    #[test]
    fn duplicate_validator_vote_is_rejected_in_transfer_and_unwrap_certificates() {
        let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner");
        let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
        let validator = postfiat_crypto_provider::ml_dsa_65_keygen().expect("validator");
        let validator_pks = vec![(
            "validator-0".to_string(),
            postfiat_crypto_provider::bytes_to_hex(&validator.public_key),
        )];

        let transfer_order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "object-0".to_string(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: owner_pubkey_hex.clone(),
                value: 100,
                asset: "PFT".to_string(),
            }],
            fee: 0,
            nonce: 1,
            memos: Vec::new(),
        };
        let transfer_bytes = owned_transfer_signing_bytes(&transfer_order);
        let transfer_owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner.private_key,
            &transfer_bytes,
            OWNED_TRANSFER_CONTEXT,
        )
        .expect("owner transfer sign");
        let transfer_vote_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &validator.private_key,
            &transfer_bytes,
            OWNED_TRANSFER_CONTEXT,
        )
        .expect("validator transfer sign");
        let transfer_vote = postfiat_types::OwnedTransferVote {
            validator_id: "validator-0".to_string(),
            signature_hex: postfiat_crypto_provider::bytes_to_hex(&transfer_vote_signature),
        };
        let transfer_cert = postfiat_types::OwnedTransferCertificate {
            order: transfer_order,
            owner_pubkey_hex: owner_pubkey_hex.clone(),
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&transfer_owner_signature),
            votes: vec![transfer_vote.clone(), transfer_vote],
        };
        assert_eq!(
            verify_owned_certificate(&transfer_cert, &validator_pks, &domain()),
            None
        );

        let unwrap_order = postfiat_types::OwnedUnwrapOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "object-0".to_string(),
                version: 1,
            }],
            to_address: "pf-recipient".to_string(),
            amount: 100,
            asset: "PFT".to_string(),
            fee: 0,
            nonce: 2,
            memos: Vec::new(),
        };
        let unwrap_bytes = owned_unwrap_signing_bytes(&unwrap_order);
        let unwrap_owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner.private_key,
            &unwrap_bytes,
            OWNED_UNWRAP_CONTEXT,
        )
        .expect("owner unwrap sign");
        let unwrap_vote_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &validator.private_key,
            &unwrap_bytes,
            OWNED_UNWRAP_CONTEXT,
        )
        .expect("validator unwrap sign");
        let unwrap_vote = postfiat_types::OwnedUnwrapVote {
            validator_id: "validator-0".to_string(),
            signature_hex: postfiat_crypto_provider::bytes_to_hex(&unwrap_vote_signature),
        };
        let unwrap_cert = postfiat_types::OwnedUnwrapCertificate {
            order: unwrap_order,
            owner_pubkey_hex,
            owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&unwrap_owner_signature),
            votes: vec![unwrap_vote.clone(), unwrap_vote],
        };
        assert_eq!(
            verify_owned_unwrap_certificate(&unwrap_cert, &validator_pks, &domain()),
            None
        );
    }

    #[test]
    fn duplicate_owned_input_is_rejected_without_mutation() {
        let mut ledger = LedgerState::empty();
        ledger
            .owned_objects
            .push(object("object-0", "owner", 100, "PFT"));
        let order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![
                postfiat_types::OwnedObjectRef {
                    id: "object-0".to_string(),
                    version: 1,
                },
                postfiat_types::OwnedObjectRef {
                    id: "object-0".to_string(),
                    version: 1,
                },
            ],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: "owner".to_string(),
                value: 200,
                asset: "PFT".to_string(),
            }],
            fee: 0,
            nonce: 3,
            memos: Vec::new(),
        };
        assert_eq!(
            apply_owned_transfer(&mut ledger, &order, "owner").unwrap_err(),
            OwnedTransferError::DuplicateInput
        );
        assert_eq!(
            ledger.owned_objects,
            vec![object("object-0", "owner", 100, "PFT")]
        );
    }

    #[test]
    fn zero_value_and_existing_output_id_are_rejected_without_mutation() {
        let zero_output = postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: "recipient".to_string(),
            value: 0,
            asset: OWNED_NATIVE_ASSET.to_string(),
        };
        let mut ledger = LedgerState::empty();
        ledger
            .owned_objects
            .push(object("input-zero", "owner", 10, OWNED_NATIVE_ASSET));
        let zero_order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "input-zero".to_string(),
                version: 1,
            }],
            outputs: vec![
                zero_output,
                postfiat_types::OwnedOutputSpec {
                    owner_pubkey_hex: "recipient".to_string(),
                    value: 10,
                    asset: OWNED_NATIVE_ASSET.to_string(),
                },
            ],
            fee: 0,
            nonce: 11,
            memos: Vec::new(),
        };
        let before_zero = ledger.clone();
        assert_eq!(
            apply_owned_transfer(&mut ledger, &zero_order, "owner")
                .expect_err("zero-value owned outputs must fail closed"),
            OwnedTransferError::NotConserved
        );
        assert_eq!(ledger, before_zero);

        let output = postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: "recipient".to_string(),
            value: 10,
            asset: OWNED_NATIVE_ASSET.to_string(),
        };
        let nonce = 12;
        let collision_id = owned_output_id("owner", nonce, 0, &output);
        ledger.owned_objects.push(object(
            &collision_id,
            "someone-else",
            99,
            OWNED_NATIVE_ASSET,
        ));
        let collision_order = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "input-zero".to_string(),
                version: 1,
            }],
            outputs: vec![output],
            fee: 0,
            nonce,
            memos: Vec::new(),
        };
        let before_collision = ledger.clone();
        assert_eq!(
            apply_owned_transfer(&mut ledger, &collision_order, "owner")
                .expect_err("content-addressed output must not collide with live state"),
            OwnedTransferError::DuplicateOutput
        );
        assert_eq!(ledger, before_collision);
    }

    #[test]
    fn fastpay_safety_chaos_gate() {
        // Adversarial scenarios against the certified-apply path.
        let mut ledger = LedgerState::empty();
        let owner_kp = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner");
        let owner_pk_hex = postfiat_crypto_provider::bytes_to_hex(&owner_kp.public_key);
        let vs: Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)> = (0..4)
            .map(|i| {
                (
                    format!("v{i}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen().expect("v"),
                )
            })
            .collect();
        let pks: Vec<(String, String)> = vs
            .iter()
            .map(|(id, kp)| {
                (
                    id.clone(),
                    postfiat_crypto_provider::bytes_to_hex(&kp.public_key),
                )
            })
            .collect();
        let forger = postfiat_crypto_provider::ml_dsa_65_keygen().expect("forger");

        let mk_order = |obj_id: &str, nonce: u64| postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: obj_id.into(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: owner_pk_hex.clone(),
                value: 100,
                asset: "PFT".into(),
            }],
            fee: 0,
            nonce,
            memos: Vec::new(),
        };
        let mk_vote = |order: &postfiat_types::OwnedTransferOrder,
                       id: String,
                       kp: &postfiat_crypto_provider::MlDsa65KeyPair| {
            let sb = owned_transfer_signing_bytes(order);
            let sig = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                &kp.private_key,
                &sb,
                OWNED_TRANSFER_CONTEXT,
            )
            .expect("sign");
            postfiat_types::OwnedTransferVote {
                validator_id: id,
                signature_hex: postfiat_crypto_provider::bytes_to_hex(&sig),
            }
        };
        let owner_sig_hex = |order: &postfiat_types::OwnedTransferOrder| {
            let sb = owned_transfer_signing_bytes(order);
            postfiat_crypto_provider::bytes_to_hex(
                &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &owner_kp.private_key,
                    &sb,
                    OWNED_TRANSFER_CONTEXT,
                )
                .expect("owner sign"),
            )
        };
        let mint = |id: &str| postfiat_types::OwnedObject {
            owner_address: None,
            id: id.into(),
            version: 1,
            owner_pubkey_hex: owner_pk_hex.clone(),
            value: 100,
            asset: "PFT".into(),
        };

        // 4 valid votes (quorum 3) -> applies.
        ledger.owned_objects.push(mint("a"));
        let order_a = mk_order("a", 1);
        let votes_a: Vec<_> = vs
            .iter()
            .map(|(id, kp)| mk_vote(&order_a, id.clone(), kp))
            .collect();
        let cert_a = postfiat_types::OwnedTransferCertificate {
            owner_signature_hex: owner_sig_hex(&order_a),
            order: order_a,
            owner_pubkey_hex: owner_pk_hex.clone(),
            votes: votes_a,
        };
        assert!(
            apply_owned_certificate(&mut ledger, &cert_a, &pks, &domain(), 3).is_ok(),
            "4 valid -> applies"
        );

        // 2 valid + 2 FORGED votes (forger's key labeled v0/v1) -> only 2 valid < 3 -> InsufficientQuorum.
        ledger.owned_objects.push(mint("b"));
        let order_b = mk_order("b", 2);
        let votes_b = vec![
            mk_vote(&order_b, "v2".into(), &vs[2].1),
            mk_vote(&order_b, "v3".into(), &vs[3].1),
            mk_vote(&order_b, "v0".into(), &forger),
            mk_vote(&order_b, "v1".into(), &forger),
        ];
        let cert_b = postfiat_types::OwnedTransferCertificate {
            owner_signature_hex: owner_sig_hex(&order_b),
            order: order_b,
            owner_pubkey_hex: owner_pk_hex.clone(),
            votes: votes_b,
        };
        assert_eq!(
            apply_owned_certificate(&mut ledger, &cert_b, &pks, &domain(), 3).unwrap_err(),
            OwnedTransferError::InsufficientQuorum { have: 2, need: 3 },
            "forged votes don't count"
        );

        // exactly quorum (3 valid) -> applies (boundary).
        ledger.owned_objects.push(mint("c"));
        let order_c = mk_order("c", 3);
        let votes_c = vec![
            mk_vote(&order_c, "v0".into(), &vs[0].1),
            mk_vote(&order_c, "v1".into(), &vs[1].1),
            mk_vote(&order_c, "v2".into(), &vs[2].1),
        ];
        let cert_c = postfiat_types::OwnedTransferCertificate {
            owner_signature_hex: owner_sig_hex(&order_c),
            order: order_c,
            owner_pubkey_hex: owner_pk_hex.clone(),
            votes: votes_c,
        };
        assert!(
            apply_owned_certificate(&mut ledger, &cert_c, &pks, &domain(), 3).is_ok(),
            "exactly quorum -> applies"
        );

        // replay cert_a -> rejected (single-consumption; object a already consumed).
        assert!(
            apply_owned_certificate(&mut ledger, &cert_a, &pks, &domain(), 3).is_err(),
            "replay rejected"
        );
    }

    #[test]
    fn rejects_oversized_transfer_resource_limit() {
        let mut ledger = LedgerState::empty();
        let opk = "ownerA".to_string();
        // One more than MAX_OWNED_INPUTS_PER_TRANSFER -> ResourceLimitExceeded
        let too_many_input_count = postfiat_types::MAX_OWNED_INPUTS_PER_TRANSFER + 1;
        let too_many_inputs = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: (0..too_many_input_count)
                .map(|i| postfiat_types::OwnedObjectRef {
                    id: format!("in{i}"),
                    version: 1,
                })
                .collect(),
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: opk.clone(),
                value: 99,
                asset: "PFT".into(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        assert_eq!(
            apply_owned_transfer(&mut ledger, &too_many_inputs, &opk).unwrap_err(),
            OwnedTransferError::ResourceLimitExceeded
        );
        // 9 outputs (> MAX_OWNED_OUTPUTS_PER_TRANSFER=8) -> rejected
        let too_many_outputs = postfiat_types::OwnedTransferOrder {
            domain: domain(),
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: "x".into(),
                version: 1,
            }],
            outputs: (0..9)
                .map(|_| postfiat_types::OwnedOutputSpec {
                    owner_pubkey_hex: opk.clone(),
                    value: 1,
                    asset: "PFT".into(),
                })
                .collect(),
            fee: 1,
            nonce: 2,
            memos: Vec::new(),
        };
        assert_eq!(
            apply_owned_transfer(&mut ledger, &too_many_outputs, &opk).unwrap_err(),
            OwnedTransferError::ResourceLimitExceeded
        );
    }
}
