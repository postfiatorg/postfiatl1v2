pub const OWNED_TRANSFER_CONTEXT_V3: &[u8] = b"postfiat-l1-v2/owned-transfer/v3";
pub const OWNED_UNWRAP_CONTEXT_V3: &[u8] = b"postfiat-l1-v2/owned-unwrap/v3";
pub const FASTPAY_APPLY_ACK_CONTEXT_V1: &[u8] = b"postfiat-l1-v2/fastpay-apply-ack/v1";

#[derive(Debug, Clone, Copy)]
pub struct FastPayRecoveryVerificationContext<'a> {
    pub validator_public_keys: &'a [(String, String)],
    pub expected_domain: &'a postfiat_types::OwnedCertificateDomain,
    pub committee_epoch: u64,
    pub policy: &'a postfiat_types::FastPayRecoveryPolicyV1,
    pub quorum: usize,
    /// Governed vote rule at admission, or at the original reveal for confirmation.
    pub strict_votes: bool,
    /// FastPay profile rules at the verification height (voter and input
    /// caps); from `AssetExecutionCompatibility::fastpay_profile_rules`.
    pub profile_rules: postfiat_types::FastPayProfileRules,
}

fn append_fastpay_v3_text(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
    bytes.extend_from_slice(value.as_bytes());
}

pub fn owned_transfer_v3_signing_bytes(order: &postfiat_types::OwnedTransferOrderV3) -> Vec<u8> {
    let mut bytes = b"postfiat.owned-transfer.v3\0".to_vec();
    let preimage = postfiat_types::fastpay_transfer_lock_preimage_v1(order);
    bytes.extend_from_slice(&(preimage.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&preimage);
    append_fastpay_v3_text(&mut bytes, &order.recovery.lock_id);
    bytes
}

pub fn owned_unwrap_v3_signing_bytes(order: &postfiat_types::OwnedUnwrapOrderV3) -> Vec<u8> {
    let mut bytes = b"postfiat.owned-unwrap.v3\0".to_vec();
    let preimage = postfiat_types::fastpay_unwrap_lock_preimage_v1(order);
    bytes.extend_from_slice(&(preimage.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&preimage);
    append_fastpay_v3_text(&mut bytes, &order.recovery.lock_id);
    bytes
}

pub fn fastpay_transfer_order_digest_v3(order: &postfiat_types::OwnedTransferOrderV3) -> String {
    postfiat_crypto_provider::bytes_to_hex(&postfiat_crypto_provider::hash_bytes(
        "postfiat.fastpay.transfer-order.v3",
        &owned_transfer_v3_signing_bytes(order),
    ))
}

pub fn fastpay_unwrap_order_digest_v3(order: &postfiat_types::OwnedUnwrapOrderV3) -> String {
    postfiat_crypto_provider::bytes_to_hex(&postfiat_crypto_provider::hash_bytes(
        "postfiat.fastpay.unwrap-order.v3",
        &owned_unwrap_v3_signing_bytes(order),
    ))
}

pub fn fastpay_apply_ack_signing_bytes_v1(
    acknowledgement: &postfiat_types::FastPayApplyAckV1,
) -> Result<Vec<u8>, OwnedTransferError> {
    acknowledgement
        .validate_signing_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    let mut bytes = b"postfiat.fastpay.apply-ack.v1\0".to_vec();
    for value in [
        acknowledgement.schema.as_str(),
        acknowledgement.domain.schema.as_str(),
        acknowledgement.domain.chain_id.as_str(),
        acknowledgement.domain.genesis_hash.as_str(),
        acknowledgement.domain.registry_id.as_str(),
        acknowledgement.lock_id.as_str(),
        acknowledgement.order_digest.as_str(),
        acknowledgement.certificate_digest.as_str(),
        acknowledgement.terminal_state_digest.as_str(),
        acknowledgement.validator_id.as_str(),
    ] {
        append_fastpay_v3_text(&mut bytes, value);
    }
    bytes.extend_from_slice(&acknowledgement.domain.protocol_version.to_le_bytes());
    bytes.extend_from_slice(&acknowledgement.committee_epoch.to_le_bytes());
    Ok(bytes)
}

pub fn verify_fastpay_apply_ack_v1(
    acknowledgement: &postfiat_types::FastPayApplyAckV1,
    validator_public_key_hex: &str,
) -> bool {
    let Ok(bytes) = fastpay_apply_ack_signing_bytes_v1(acknowledgement) else {
        return false;
    };
    let (Ok(public_key), Ok(signature)) = (
        postfiat_crypto_provider::hex_to_bytes(validator_public_key_hex),
        postfiat_crypto_provider::hex_to_bytes(&acknowledgement.signature_hex),
    ) else {
        return false;
    };
    postfiat_types::validator_profile::verify_committee_key(
        &public_key,
        &bytes,
        &signature,
        FASTPAY_APPLY_ACK_CONTEXT_V1,
    )
}

/// One signed fence status against one validator public key.
pub fn verify_fastpay_fence_status_v2(
    status: &postfiat_types::FastPayFenceStatusV2,
    validator_public_key_hex: &str,
) -> bool {
    let Ok(bytes) = status.signing_bytes() else {
        return false;
    };
    verify_fastpay_fence_status_signature_v2(
        validator_public_key_hex,
        &bytes,
        &status.signature_hex,
    )
}

fn verify_fastpay_fence_status_signature_v2(
    validator_public_key_hex: &str,
    bytes: &[u8],
    signature_hex: &str,
) -> bool {
    let (Ok(public_key), Ok(signature)) = (
        postfiat_crypto_provider::hex_to_bytes(validator_public_key_hex),
        postfiat_crypto_provider::hex_to_bytes(signature_hex),
    ) else {
        return false;
    };
    postfiat_types::validator_profile::verify_committee_key(
        &public_key,
        bytes,
        &signature,
        postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
    )
}

/// The client check: a quorum of distinct committee members signed the same
/// answer for `lock_id` (`postfiat_types::verify_fastpay_fence_status_quorum_v2`
/// with the registered committee suite under the fence status context).
pub fn verify_fastpay_fence_status_quorum_ml_dsa_v2(
    statuses: &[postfiat_types::FastPayFenceStatusV2],
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
    pinned_registry_root: &str,
    lock_id: &str,
) -> Result<postfiat_types::FastPayFenceStatusQuorumV2, postfiat_types::FastPayFenceStatusRefusalV2>
{
    postfiat_types::verify_fastpay_fence_status_quorum_v2(
        statuses,
        committee,
        pinned_registry_root,
        lock_id,
        verify_fastpay_fence_status_signature_v2,
    )
}

/// The owner and committee sign the epoch and the start height.
/// The owner signature additionally binds that interval's epoch in its FIPS context.
#[derive(Clone, Copy)]
enum FastPayAuthorityUse {
    Vote,
    Certificate,
    Cancel,
}

impl FastPayAuthorityUse {
    fn business_height(self, height: u64) -> u64 {
        if matches!(self, Self::Vote) {
            height.saturating_add(1)
        } else {
            height
        }
    }
}

fn eligible_fastpay_owner<'a>(
    ledger: &'a LedgerState,
    key: &str,
    recovery: &postfiat_types::FastPayOrderRecoveryV1,
    usage: FastPayAuthorityUse,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    height: u64,
) -> Result<OwnedAccountAuthority<'a>, OwnedTransferError> {
    let authority = fastpay_owner_profile(ledger, key, recovery, usage)?;
    if ledger.everyday_key_owners.is_some() {
        let suite_height = usage.business_height(height);
        if ledger.everyday_retired(suite_height) {
            return Err(OwnedTransferError::InvalidRecovery);
        }
        check_fastpay_suites(policy, suite_height, false)?;
    }
    Ok(authority)
}

fn fastpay_owner_profile<'a>(
    ledger: &'a LedgerState,
    key: &str,
    recovery: &postfiat_types::FastPayOrderRecoveryV1,
    usage: FastPayAuthorityUse,
) -> Result<OwnedAccountAuthority<'a>, OwnedTransferError> {
    if ledger.everyday_key_owners.is_none() {
        return recovery
            .owner_key_epoch
            .is_none()
            .then_some(OwnedAccountAuthority::Legacy)
            .ok_or(OwnedTransferError::InvalidRecovery);
    }
    #[cfg(feature = "new-devnet-accounts")]
    {
        if let Some((holder, scheme)) = independent_object_owner(ledger, key) {
            let root = holder
                .root_authority
                .as_ref()
                .ok_or(OwnedTransferError::OwnerAuthFailed)?;
            let epoch = recovery
                .owner_key_epoch
                .ok_or(OwnedTransferError::OwnerAuthFailed)?;
            let original = root
                .epoch_at_start(epoch, recovery.valid_from_height)
                .ok_or(OwnedTransferError::OwnerAuthFailed)?;
            let row = match usage {
                FastPayAuthorityUse::Certificate => original,
                FastPayAuthorityUse::Vote if root.epoch == epoch => original,
                FastPayAuthorityUse::Cancel => root
                    .epochs
                    .last()
                    .ok_or(OwnedTransferError::OwnerAuthFailed)?,
                _ => return Err(OwnedTransferError::OwnerAuthFailed),
            };
            return Ok(OwnedAccountAuthority::ObjectKey(
                row,
                scheme,
                &holder.address,
            ));
        }
        let binding = appointed_binding(ledger, key).ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let account = ledger
            .account(&binding.owner)
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let auth = account
            .root_authority
            .as_ref()
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let epoch = recovery
            .owner_key_epoch
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let original = auth
            .epoch_at_start(epoch, recovery.valid_from_height)
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let row = match usage {
            FastPayAuthorityUse::Certificate => Some(original),
            FastPayAuthorityUse::Vote | FastPayAuthorityUse::Cancel => {
                auth.epochs.last().filter(|r| {
                    r.epoch == auth.epoch
                        && r.superseded_at_height.is_none()
                        && account.public_key_hex.as_deref() == Some(key)
                        && (matches!(usage, FastPayAuthorityUse::Cancel) || epoch == r.epoch)
                })
            }
        }
        .filter(|r| r.public_key_hex == key)
        .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        Ok(OwnedAccountAuthority::Epoch(row))
    }
    #[cfg(not(feature = "new-devnet-accounts"))]
    {
        let _ = (key, usage);
        Err(OwnedTransferError::OwnerAuthFailed)
    }
}

/// The committee and account use EVERYDAY. A guarded wrap also requires ROOT.
fn check_fastpay_suites(
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    height: u64,
    guarded: bool,
) -> Result<(), OwnedTransferError> {
    use postfiat_types::root_accounts::{EVERYDAY, ROOT};
    if policy.retired_schemes.iter().any(|(id, stop)| {
        height >= *stop && (id == EVERYDAY.algorithm_id() || (guarded && id == ROOT.algorithm_id()))
    }) {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    Ok(())
}

pub fn check_fastpay_anchor_height(
    ledger: &LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
    block_height: u64,
) -> Result<(), OwnedTransferError> {
    if ledger.everyday_key_owners.is_none() {
        return Ok(());
    }
    let parent = block_height
        .checked_sub(1)
        .ok_or(OwnedTransferError::NotYetValid)?;
    check_fastpay_direct_window(ledger, certificate, parent, block_height)
}

pub fn check_fastpay_direct_window(
    ledger: &LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
    parent: u64,
    admission_height: u64,
) -> Result<(), OwnedTransferError> {
    if ledger.everyday_key_owners.is_none() {
        return Ok(());
    }
    if let postfiat_types::FastPayCertificateV1::Transfer(cert) = certificate {
        let first_spend = admission_height
            .checked_add(1)
            .ok_or(OwnedTransferError::InvalidRecovery)?;
        check_independent_output_suites(ledger, &cert.order.outputs, first_spend)?;
    }
    let recovery = certificate.recovery();
    if parent < recovery.valid_from_height {
        return Err(OwnedTransferError::NotYetValid);
    }
    if parent > recovery.expires_at_height {
        return Err(OwnedTransferError::Expired);
    }
    if !ledger.fastpay_recovery_committees.iter().any(|c| {
        c.committee_epoch == recovery.committee_epoch
            && c.registry_root == certificate.domain().registry_id
            && (c.valid_from_height..=c.new_orders_through_height)
                .contains(&recovery.valid_from_height)
    }) {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    fastpay_owner_profile(
        ledger,
        fastpay_certificate_owner(certificate),
        recovery,
        FastPayAuthorityUse::Certificate,
    )?;
    let policy = ledger
        .fastpay_recovery_policy
        .as_ref()
        .ok_or(OwnedTransferError::InvalidRecovery)?;
    if ledger.everyday_retired(admission_height) {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    check_fastpay_suites(policy, admission_height, false)
}

fn validate_fastpay_v3_recovery(
    domain: &postfiat_types::OwnedCertificateDomain,
    recovery: &postfiat_types::FastPayOrderRecoveryV1,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    expected_lock_id: &str,
) -> Result<(), OwnedTransferError> {
    if domain != expected_domain
        || domain.schema != postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3
        || expected_domain.schema != postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3
        || current_height < policy.activation_height
        || recovery.committee_epoch != expected_committee_epoch
        || recovery.lock_id != expected_lock_id
        || recovery.validate(policy).is_err()
    {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    if current_height < recovery.valid_from_height {
        return Err(OwnedTransferError::NotYetValid);
    }
    if current_height > recovery.expires_at_height {
        return Err(OwnedTransferError::Expired);
    }
    Ok(())
}

pub fn transfer_v3_semantic_order(
    order: &postfiat_types::OwnedTransferOrderV3,
) -> postfiat_types::OwnedTransferOrder {
    postfiat_types::OwnedTransferOrder {
        domain: order.domain.clone(),
        inputs: order.inputs.clone(),
        outputs: order.outputs.clone(),
        fee: order.fee,
        nonce: order.nonce,
        memos: order.memos.clone(),
    }
}

pub fn unwrap_v3_semantic_order(
    order: &postfiat_types::OwnedUnwrapOrderV3,
) -> postfiat_types::OwnedUnwrapOrder {
    postfiat_types::OwnedUnwrapOrder {
        domain: order.domain.clone(),
        inputs: order.inputs.clone(),
        to_address: order.to_address.clone(),
        amount: order.amount,
        asset: order.asset.clone(),
        fee: order.fee,
        nonce: order.nonce,
        memos: order.memos.clone(),
    }
}

fn verify_fastpay_votes_v3<VoteId, VoteSignature>(
    strict_votes: bool,
    scheme: postfiat_crypto_provider::SignatureScheme,
    signing_bytes: &[u8],
    context: &[u8],
    validator_pks: &[(String, String)],
    votes: &[(VoteId, VoteSignature)],
) -> Result<usize, OwnedTransferError>
where
    VoteId: AsRef<str>,
    VoteSignature: AsRef<str>,
{
    let mut seen = std::collections::BTreeSet::new();
    let mut valid = 0;
    for (validator_id, signature_hex) in votes {
        let validator_id = validator_id.as_ref();
        if !seen.insert(validator_id) {
            return Err(OwnedTransferError::InvalidRecovery);
        }
        let Some((_, public_key_hex)) = validator_pks
            .iter()
            .find(|(candidate, _)| candidate == validator_id)
        else {
            return Err(OwnedTransferError::InvalidRecovery);
        };
        let signature_hex = signature_hex.as_ref();
        // Historical replay counts only verified votes. After activation we
        // authenticate every listed voter, even after reaching quorum.
        if strict_votes
            && (public_key_hex.len() != 2 * scheme.public_key_len()
                || signature_hex.len() != 2 * scheme.signature_len())
        {
            return Err(OwnedTransferError::InvalidRecovery);
        }
        let verified = match (
            postfiat_crypto_provider::hex_to_bytes(public_key_hex),
            postfiat_crypto_provider::hex_to_bytes(signature_hex),
        ) {
            (Ok(public_key), Ok(signature)) => postfiat_crypto_provider::signature::verify(
                scheme,
                &public_key,
                context,
                signing_bytes,
                &signature,
            )
            .is_ok(),
            _ => false,
        };
        if verified {
            valid += 1;
        } else if strict_votes {
            return Err(OwnedTransferError::InvalidRecovery);
        }
    }
    Ok(valid)
}

/// A full certificate is available at direct apply, ordered recovery and
/// fence replay. The order alone cannot determine its serialized length.
#[derive(Clone, Copy, Debug, Default)]
pub struct FastPayFeeSchedule {
    pub activation: Option<u64>,
    pub corrections: Option<u64>,
    pub pruning: Option<u64>,
}

impl FastPayFeeSchedule {
    pub fn resolve(genesis: &Genesis, governance: &postfiat_types::GovernanceState) -> Self {
        Self {
            activation: postfiat_types::fee_schedule_v1_activation_height(genesis, governance),
            corrections: governance.fee_schedule_v2_activation_height(),
            pruning: postfiat_types::fastpay_pruning_v1_activation_height(genesis, governance),
        }
    }

    fn from_rules(rules: AssetExecutionCompatibility) -> Self {
        Self {
            activation: rules.fee_schedule_v1_activation_height,
            corrections: rules.fee_schedule_v2_activation_height,
            pruning: rules.fastpay_pruning_v1_activation_height,
        }
    }

    fn active(self, height: u64) -> bool {
        self.activation.is_some_and(|a| a > 0 && height >= a)
    }

    /// New votes must cover the settlement floor even if the proposed order
    /// starts earlier. Only an already signed quorum can use the migration.
    pub fn for_vote(self) -> Self {
        Self { corrections: None, ..self }
    }

    fn requires_floor(self, height: u64, valid_from: u64) -> bool {
        self.active(height)
            && (!self.corrections.is_some_and(|h| h > 0 && height >= h)
                || self.active(valid_from))
    }

    pub fn check_transfer(
        self,
        cert: &postfiat_types::OwnedTransferCertificateV3,
        height: u64,
    ) -> Result<u64, OwnedTransferError> {
        if !self.requires_floor(height, cert.order.recovery.valid_from_height) {
            return Ok(0);
        }
        self.check(
            height,
            cert.order.fee,
            TxMetrics {
                quorum_votes: cert.votes.len() as u64,
                input_count: cert.order.inputs.len() as u64,
                output_count: cert.order.outputs.len() as u64,
                ..TxMetrics::new(
                    TxFamily::FastPayCert,
                    serde_json::to_vec(cert)
                        .map_err(|_| OwnedTransferError::InvalidDomain)?
                        .len() as u64,
                )
            },
        )
    }

    pub fn check_unwrap(
        self,
        cert: &postfiat_types::OwnedUnwrapCertificateV3,
        height: u64,
    ) -> Result<u64, OwnedTransferError> {
        if !self.requires_floor(height, cert.order.recovery.valid_from_height) {
            return Ok(0);
        }
        self.check(
            height,
            cert.order.fee,
            TxMetrics {
                quorum_votes: cert.votes.len() as u64,
                input_count: cert.order.inputs.len() as u64,
                ..TxMetrics::new(
                    TxFamily::FastPayUnwrap,
                    serde_json::to_vec(cert)
                        .map_err(|_| OwnedTransferError::InvalidDomain)?
                        .len() as u64,
                )
            },
        )
    }

    pub fn check_certificate(
        self,
        certificate: &postfiat_types::FastPayCertificateV1,
        height: u64,
    ) -> Result<u64, OwnedTransferError> {
        match certificate {
            postfiat_types::FastPayCertificateV1::Transfer(cert) => {
                self.check_transfer(cert, height)
            }
            postfiat_types::FastPayCertificateV1::Unwrap(cert) => self.check_unwrap(cert, height),
        }
    }

    fn check(self, height: u64, fee: u64, mut m: TxMetrics) -> Result<u64, OwnedTransferError> {
        m.fastpay_pruning_active = self.pruning.is_some_and(|a| a > 0 && height >= a);
        let required = minimum_fee_v1(&m).ok_or(OwnedTransferError::Overflow)?;
        if fee < required {
            return Err(OwnedTransferError::InsufficientFee { fee, required });
        }
        Ok(required)
    }
}

fn validate_fastpay_transfer_v3_fee_v1(
    order: &postfiat_types::OwnedTransferOrderV3,
    signing_bytes_len: usize,
) -> Result<(), OwnedTransferError> {
    let required =
        fastpay_minimum_fee_atoms(signing_bytes_len, order.inputs.len(), order.outputs.len())?;
    if order.fee < required {
        return Err(OwnedTransferError::InsufficientFee {
            fee: order.fee,
            required,
        });
    }
    Ok(())
}

fn validate_fastpay_unwrap_v3_fee_v1(
    order: &postfiat_types::OwnedUnwrapOrderV3,
    signing_bytes_len: usize,
    input_value: u64,
) -> Result<(), OwnedTransferError> {
    let required_spend = unwrap_principal(order.amount, &order.asset, order.fee)?;
    let change = input_value
        .checked_sub(required_spend)
        .ok_or(OwnedTransferError::NotConserved)?;
    let outputs_created = usize::from(change > 0);
    let required =
        fastpay_minimum_fee_atoms(signing_bytes_len, order.inputs.len(), outputs_created)?;
    if order.fee < required {
        return Err(OwnedTransferError::InsufficientFee {
            fee: order.fee,
            required,
        });
    }
    Ok(())
}

pub fn validate_owned_transfer_v3_admission(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedTransferOrderV3,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
) -> Result<(), OwnedTransferError> {
    validate_owned_transfer_v3_admission_with_fee_v1(
        ledger,
        signed,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        false,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn validate_owned_transfer_v3_admission_with_fee_v1(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedTransferOrderV3,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    fee_v1_active: bool,
    profile_rules: postfiat_types::FastPayProfileRules,
) -> Result<(), OwnedTransferError> {
    validate_transfer_admission_for(
        ledger,
        signed,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        fee_v1_active,
        FastPayAuthorityUse::Vote,
        profile_rules,
    )
}

fn check_independent_output_suites(
    ledger: &LedgerState,
    outputs: &[postfiat_types::OwnedOutputSpec],
    first_spend: u64,
) -> Result<(), OwnedTransferError> {
    if ledger.everyday_key_owners.is_some() {
        for output in outputs {
            if let Some((_holder, suite)) =
                independent_object_owner(ledger, &output.owner_pubkey_hex)
            {
                if suite != postfiat_types::root_accounts::EVERYDAY
                    || ledger.everyday_retired(first_spend)
                {
                    return Err(OwnedTransferError::InvalidRecovery);
                }
                if let Some(policy) = &ledger.fastpay_recovery_policy {
                    check_fastpay_suites(policy, first_spend, false)?;
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_transfer_admission_for(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedTransferOrderV3,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    fee_v1_active: bool,
    usage: FastPayAuthorityUse,
    profile_rules: postfiat_types::FastPayProfileRules,
) -> Result<(), OwnedTransferError> {
    let expected_lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&signed.order);
    validate_fastpay_v3_recovery(
        &signed.order.domain,
        &signed.order.recovery,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        &expected_lock_id,
    )?;
    if matches!(usage, FastPayAuthorityUse::Vote) {
        let first_spend = current_height
            .checked_add(2)
            .ok_or(OwnedTransferError::InvalidRecovery)?;
        check_independent_output_suites(ledger, &signed.order.outputs, first_spend)?;
    }
    let signing_bytes = owned_transfer_v3_signing_bytes(&signed.order);
    if !crate::verify_owned_owner_authorization(
        &signed.owner_pubkey_hex,
        &signed.owner_signature_hex,
        &signing_bytes,
        OWNED_TRANSFER_CONTEXT_V3,
        eligible_fastpay_owner(
            ledger,
            &signed.owner_pubkey_hex,
            &signed.order.recovery,
            usage,
            policy,
            current_height,
        )?,
    ) {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }
    if fee_v1_active {
        validate_fastpay_transfer_v3_fee_v1(&signed.order, signing_bytes.len())?;
    }
    prepare_fastpay_transfer(
        ledger,
        &transfer_v3_semantic_order(&signed.order),
        &signed.owner_pubkey_hex,
        fee_v1_active,
        matches!(usage, FastPayAuthorityUse::Cancel),
        Some(usage.business_height(current_height)),
        Some(&signed.order.recovery.lock_id),
        profile_rules,
    )
    .map(|_| ())
}

pub fn validate_owned_unwrap_v3_admission(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedUnwrapOrderV3,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
) -> Result<(), OwnedTransferError> {
    validate_owned_unwrap_v3_admission_with_fee_v1(
        ledger,
        signed,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        false,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn validate_owned_unwrap_v3_admission_with_fee_v1(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedUnwrapOrderV3,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    fee_v1_active: bool,
    profile_rules: postfiat_types::FastPayProfileRules,
) -> Result<(), OwnedTransferError> {
    validate_unwrap_admission_for(
        ledger,
        signed,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        fee_v1_active,
        FastPayAuthorityUse::Vote,
        profile_rules,
    )
}

#[allow(clippy::too_many_arguments)]
fn validate_unwrap_admission_for(
    ledger: &LedgerState,
    signed: &postfiat_types::SignedOwnedUnwrapOrderV3,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    fee_v1_active: bool,
    usage: FastPayAuthorityUse,
    profile_rules: postfiat_types::FastPayProfileRules,
) -> Result<(), OwnedTransferError> {
    let expected_lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&signed.order);
    validate_fastpay_v3_recovery(
        &signed.order.domain,
        &signed.order.recovery,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        &expected_lock_id,
    )?;
    let signing_bytes = owned_unwrap_v3_signing_bytes(&signed.order);
    if !crate::verify_owned_owner_authorization(
        &signed.owner_pubkey_hex,
        &signed.owner_signature_hex,
        &signing_bytes,
        OWNED_UNWRAP_CONTEXT_V3,
        eligible_fastpay_owner(
            ledger,
            &signed.owner_pubkey_hex,
            &signed.order.recovery,
            usage,
            policy,
            current_height,
        )?,
    ) {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }
    let semantic = unwrap_v3_semantic_order(&signed.order);
    let height = Some(usage.business_height(current_height));
    let (_, input_value) = prepare_fastpay_unwrap(
        ledger,
        &semantic,
        &signed.owner_pubkey_hex,
        false,
        height,
        profile_rules,
    )?;
    if semantic.asset != OWNED_NATIVE_ASSET {
        settle_fastpay_unwrap(
            &mut ledger.clone(),
            &semantic,
            &signed.owner_pubkey_hex,
            fee_v1_active,
            false,
            height,
            Some(&signed.order.recovery.lock_id),
            profile_rules,
        )?;
    }
    if fee_v1_active {
        validate_fastpay_unwrap_v3_fee_v1(&signed.order, signing_bytes.len(), input_value)?;
    }
    Ok(())
}

fn certificate_owner_from_account<'a>(
    authority: OwnedAccountAuthority<'a>,
    owner_key: &str,
    recovery: &postfiat_types::FastPayOrderRecoveryV1,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    height: u64,
) -> Result<OwnedAccountAuthority<'a>, OwnedTransferError> {
    #[cfg(feature = "new-devnet-accounts")]
    if let OwnedAccountAuthority::Appointed(Some(account)) = authority {
        let root = account
            .root_authority
            .as_ref()
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let epoch = recovery
            .owner_key_epoch
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        let row = root
            .epoch_at_start(epoch, recovery.valid_from_height)
            .ok_or(OwnedTransferError::OwnerAuthFailed)?;
        // Offline verification receives the finalized tip. The certificate can
        // first settle in its successor; the order validity window still uses the tip.
        if let Ok(bytes) = postfiat_crypto_provider::hex_to_bytes(owner_key) {
            if let Some(object) =
                postfiat_types::root_accounts::object_key::ObjectKey::decode(&bytes)
            {
                if object.owner.to_string() != account.address {
                    return Err(OwnedTransferError::NotOwner);
                }
                check_fastpay_suites(policy, height.saturating_add(1), false)?;
                return Ok(OwnedAccountAuthority::ObjectKey(
                    row,
                    object.scheme,
                    &account.address,
                ));
            }
        }
        check_fastpay_suites(policy, height.saturating_add(1), false)?;
        return Ok(OwnedAccountAuthority::Epoch(row));
    }
    let _ = (policy, height, owner_key);
    if matches!(authority, OwnedAccountAuthority::Legacy) && recovery.owner_key_epoch.is_some() {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    Ok(authority)
}

pub fn verify_owned_transfer_certificate_v3(
    certificate: &postfiat_types::OwnedTransferCertificateV3,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    quorum: usize,
) -> Result<usize, OwnedTransferError> {
    verify_owned_transfer_certificate_v3_with_owner_profile(
        certificate,
        FastPayRecoveryVerificationContext {
            validator_public_keys: validator_pks,
            expected_domain,
            committee_epoch: expected_committee_epoch,
            policy,
            quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        },
        current_height,
        OwnedAccountAuthority::Legacy,
    )
}

pub fn verify_owned_transfer_certificate_v3_with_owner_profile(
    certificate: &postfiat_types::OwnedTransferCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
    authority: OwnedAccountAuthority<'_>,
) -> Result<usize, OwnedTransferError> {
    let FastPayRecoveryVerificationContext {
        validator_public_keys: validator_pks,
        expected_domain,
        committee_epoch: expected_committee_epoch,
        policy,
        quorum,
        strict_votes,
        profile_rules,
    } = context;
    certificate
        .validate_commitment_shape_for(profile_rules)
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    let expected_lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&certificate.order);
    validate_fastpay_v3_recovery(
        &certificate.order.domain,
        &certificate.order.recovery,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        &expected_lock_id,
    )?;
    let authority = certificate_owner_from_account(
        authority,
        &certificate.owner_pubkey_hex,
        &certificate.order.recovery,
        policy,
        current_height,
    )?;
    let signing_bytes = owned_transfer_v3_signing_bytes(&certificate.order);
    if !crate::verify_owned_owner_authorization(
        &certificate.owner_pubkey_hex,
        &certificate.owner_signature_hex,
        &signing_bytes,
        OWNED_TRANSFER_CONTEXT_V3,
        authority,
    ) {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }
    let votes = certificate
        .votes
        .iter()
        .map(|vote| (vote.validator_id.as_str(), vote.signature_hex.as_str()))
        .collect::<Vec<_>>();
    let valid = verify_fastpay_votes_v3(
        strict_votes,
        authority.committee_scheme(),
        &signing_bytes,
        OWNED_TRANSFER_CONTEXT_V3,
        validator_pks,
        &votes,
    )?;
    if valid < quorum {
        return Err(OwnedTransferError::InsufficientQuorum {
            have: valid,
            need: quorum,
        });
    }
    Ok(valid)
}

pub fn verify_owned_unwrap_certificate_v3(
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
    validator_pks: &[(String, String)],
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    quorum: usize,
) -> Result<usize, OwnedTransferError> {
    verify_owned_unwrap_certificate_v3_with_owner_profile(
        certificate,
        FastPayRecoveryVerificationContext {
            validator_public_keys: validator_pks,
            expected_domain,
            committee_epoch: expected_committee_epoch,
            policy,
            quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        },
        current_height,
        OwnedAccountAuthority::Legacy,
    )
}

pub fn verify_owned_unwrap_certificate_v3_with_owner_profile(
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
    authority: OwnedAccountAuthority<'_>,
) -> Result<usize, OwnedTransferError> {
    let FastPayRecoveryVerificationContext {
        validator_public_keys: validator_pks,
        expected_domain,
        committee_epoch: expected_committee_epoch,
        policy,
        quorum,
        strict_votes,
        profile_rules,
    } = context;
    certificate
        .validate_commitment_shape_for(profile_rules)
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    let expected_lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&certificate.order);
    validate_fastpay_v3_recovery(
        &certificate.order.domain,
        &certificate.order.recovery,
        expected_domain,
        expected_committee_epoch,
        policy,
        current_height,
        &expected_lock_id,
    )?;
    let authority = certificate_owner_from_account(
        authority,
        &certificate.owner_pubkey_hex,
        &certificate.order.recovery,
        policy,
        current_height,
    )?;
    let signing_bytes = owned_unwrap_v3_signing_bytes(&certificate.order);
    if !crate::verify_owned_owner_authorization(
        &certificate.owner_pubkey_hex,
        &certificate.owner_signature_hex,
        &signing_bytes,
        OWNED_UNWRAP_CONTEXT_V3,
        authority,
    ) {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }
    let votes = certificate
        .votes
        .iter()
        .map(|vote| (vote.validator_id.as_str(), vote.signature_hex.as_str()))
        .collect::<Vec<_>>();
    let valid = verify_fastpay_votes_v3(
        strict_votes,
        authority.committee_scheme(),
        &signing_bytes,
        OWNED_UNWRAP_CONTEXT_V3,
        validator_pks,
        &votes,
    )?;
    if valid < quorum {
        return Err(OwnedTransferError::InsufficientQuorum {
            have: valid,
            need: quorum,
        });
    }
    Ok(valid)
}

pub fn apply_owned_transfer_certificate_v3(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::OwnedTransferCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    verification_height: u64,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    apply_owned_transfer_certificate_v3_with_fee_v1(
        ledger,
        certificate,
        context,
        verification_height,
        false,
    )
}

pub fn apply_owned_transfer_certificate_v3_with_fee_v1(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::OwnedTransferCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    verification_height: u64,
    fee_v1_active: bool,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "apply_owned_transfer_certificate_v3_with_fee_v1",
        apply_owned_transfer_certificate_v3_with_fee_v1(
            ledger,
            certificate,
            context,
            verification_height,
            fee_v1_active
        )
    );
    apply_owned_transfer_certificate_v3_at_decision(
        ledger,
        certificate,
        context,
        verification_height,
        certificate.order.recovery.valid_from_height,
        postfiat_types::FastPayFenceOriginV1::Consensusless,
        fee_v1_active,
    )
}

/// Once the full certificate was admitted by a finalized reveal, its suite
/// is judged at that block. A later decision has to match the retained body.
fn settlement_suite_height(
    ledger: &LedgerState,
    lock: &str,
    origin: postfiat_types::FastPayFenceOriginV1,
    verification_height: u64,
    decision_height: u64,
) -> u64 {
    if origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery {
        if let Some(reveal) = ledger
            .fastpay_recovery_reveals
            .iter()
            .find(|r| r.lock_id == lock)
        {
            return reveal.revealed_at_height;
        }
    }
    if origin == postfiat_types::FastPayFenceOriginV1::Consensusless {
        return verification_height.saturating_add(1);
    }
    verification_height.max(decision_height)
}

fn apply_owned_transfer_certificate_v3_at_decision(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::OwnedTransferCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    verification_height: u64,
    decision_height: u64,
    origin: postfiat_types::FastPayFenceOriginV1,
    fee_v1_active: bool,
) -> Result<OwnedTransferOutcome, OwnedTransferError> {
    verify_owned_transfer_certificate_v3_with_owner_profile(
        certificate,
        context,
        verification_height,
        eligible_fastpay_owner(
            ledger,
            &certificate.owner_pubkey_hex,
            &certificate.order.recovery,
            FastPayAuthorityUse::Certificate,
            context.policy,
            settlement_suite_height(
                ledger,
                &certificate.order.recovery.lock_id,
                origin,
                verification_height,
                decision_height,
            ),
        )?,
    )?;
    if fee_v1_active {
        let signing_bytes_len = owned_transfer_v3_signing_bytes(&certificate.order).len();
        validate_fastpay_transfer_v3_fee_v1(&certificate.order, signing_bytes_len)?;
    }
    ensure_fastpay_inputs_unfenced(ledger, &certificate.order.inputs)?;
    let fence = transfer_confirmed_fence(certificate, decision_height, origin)?;
    ensure_fastpay_obligation_capacity(ledger, &fence.lock_id, std::iter::empty())?;
    let outcome = apply_fastpay_transfer_v3_outputs(
        ledger,
        &certificate.order,
        &certificate.owner_pubkey_hex,
        fee_v1_active,
        true,
        Some(
            if origin == postfiat_types::FastPayFenceOriginV1::Consensusless {
                verification_height.saturating_add(1)
            } else {
                decision_height
            },
        ),
        context.profile_rules,
    )?;
    ledger.fastpay_version_fences.push(fence);
    Ok(outcome)
}

pub fn apply_owned_unwrap_certificate_v3(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    verification_height: u64,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    apply_owned_unwrap_certificate_v3_with_fee_v1(
        ledger,
        certificate,
        context,
        verification_height,
        false,
    )
}

pub fn apply_owned_unwrap_certificate_v3_with_fee_v1(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    verification_height: u64,
    fee_v1_active: bool,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "apply_owned_unwrap_certificate_v3_with_fee_v1",
        apply_owned_unwrap_certificate_v3_with_fee_v1(
            ledger,
            certificate,
            context,
            verification_height,
            fee_v1_active
        )
    );
    apply_owned_unwrap_certificate_v3_at_decision(
        ledger,
        certificate,
        context,
        verification_height,
        certificate.order.recovery.valid_from_height,
        postfiat_types::FastPayFenceOriginV1::Consensusless,
        fee_v1_active,
    )
}

fn apply_owned_unwrap_certificate_v3_at_decision(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
    context: FastPayRecoveryVerificationContext<'_>,
    verification_height: u64,
    decision_height: u64,
    origin: postfiat_types::FastPayFenceOriginV1,
    fee_v1_active: bool,
) -> Result<OwnedUnwrapOutcome, OwnedTransferError> {
    verify_owned_unwrap_certificate_v3_with_owner_profile(
        certificate,
        context,
        verification_height,
        eligible_fastpay_owner(
            ledger,
            &certificate.owner_pubkey_hex,
            &certificate.order.recovery,
            FastPayAuthorityUse::Certificate,
            context.policy,
            settlement_suite_height(
                ledger,
                &certificate.order.recovery.lock_id,
                origin,
                verification_height,
                decision_height,
            ),
        )?,
    )?;
    let height = if origin == postfiat_types::FastPayFenceOriginV1::Consensusless {
        verification_height.saturating_add(1)
    } else {
        decision_height
    };
    if fee_v1_active {
        let (_, input_value) = prepare_fastpay_unwrap(
            ledger,
            &unwrap_v3_semantic_order(&certificate.order),
            &certificate.owner_pubkey_hex,
            true,
            Some(height),
            context.profile_rules,
        )?;
        let signing_bytes_len = owned_unwrap_v3_signing_bytes(&certificate.order).len();
        validate_fastpay_unwrap_v3_fee_v1(&certificate.order, signing_bytes_len, input_value)?;
    }
    ensure_fastpay_inputs_unfenced(ledger, &certificate.order.inputs)?;
    let fence = unwrap_confirmed_fence(certificate, decision_height, origin)?;
    ensure_fastpay_obligation_capacity(ledger, &fence.lock_id, std::iter::empty())?;
    let outcome = apply_fastpay_unwrap_v3_outputs(
        ledger,
        &certificate.order,
        &certificate.owner_pubkey_hex,
        fee_v1_active,
        true,
        Some(height),
        context.profile_rules,
    )?;
    ledger.fastpay_version_fences.push(fence);
    Ok(outcome)
}

pub fn fastpay_transfer_certificate_digest_v3(
    certificate: &postfiat_types::OwnedTransferCertificateV3,
) -> Result<String, OwnedTransferError> {
    let mut bytes = owned_transfer_v3_signing_bytes(&certificate.order);
    append_fastpay_v3_text(&mut bytes, &certificate.owner_pubkey_hex);
    append_fastpay_v3_text(&mut bytes, &certificate.owner_signature_hex);
    let mut votes = certificate.votes.iter().collect::<Vec<_>>();
    votes.sort_by(|left, right| left.validator_id.cmp(&right.validator_id));
    let mut seen = std::collections::BTreeSet::new();
    bytes.extend_from_slice(&(votes.len() as u64).to_le_bytes());
    for vote in votes {
        if !seen.insert(vote.validator_id.as_str()) {
            return Err(OwnedTransferError::InvalidRecovery);
        }
        append_fastpay_v3_text(&mut bytes, &vote.validator_id);
        append_fastpay_v3_text(&mut bytes, &vote.signature_hex);
    }
    Ok(postfiat_crypto_provider::bytes_to_hex(
        &postfiat_crypto_provider::hash_bytes(
            postfiat_types::FASTPAY_CERTIFICATE_DIGEST_DOMAIN_V1,
            &bytes,
        ),
    ))
}

pub fn fastpay_unwrap_certificate_digest_v3(
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
) -> Result<String, OwnedTransferError> {
    let mut bytes = owned_unwrap_v3_signing_bytes(&certificate.order);
    append_fastpay_v3_text(&mut bytes, &certificate.owner_pubkey_hex);
    append_fastpay_v3_text(&mut bytes, &certificate.owner_signature_hex);
    let mut votes = certificate.votes.iter().collect::<Vec<_>>();
    votes.sort_by(|left, right| left.validator_id.cmp(&right.validator_id));
    let mut seen = std::collections::BTreeSet::new();
    bytes.extend_from_slice(&(votes.len() as u64).to_le_bytes());
    for vote in votes {
        if !seen.insert(vote.validator_id.as_str()) {
            return Err(OwnedTransferError::InvalidRecovery);
        }
        append_fastpay_v3_text(&mut bytes, &vote.validator_id);
        append_fastpay_v3_text(&mut bytes, &vote.signature_hex);
    }
    Ok(postfiat_crypto_provider::bytes_to_hex(
        &postfiat_crypto_provider::hash_bytes(
            postfiat_types::FASTPAY_CERTIFICATE_DIGEST_DOMAIN_V1,
            &bytes,
        ),
    ))
}

/// Historical entry point for pruning v1, including its quiet-block pre-pass.
pub fn begin_fastpay_pruning_block(
    ledger: &mut LedgerState,
    activation: Option<u64>,
    height: u64,
    direct_effects: &[postfiat_types::FastPayVersionFenceV1],
) {
    begin_fastpay_pruning_block_with_redemption(ledger, activation, height, direct_effects, false);
}

/// Reconciliation has already restored the parent or applied the supplied
/// effects. Protect those exact locks, not every historical fence. This
/// releases capacity before execution even on a saturated, busy parent.
pub fn begin_fastpay_pruning_block_with_redemption(
    ledger: &mut LedgerState,
    activation: Option<u64>,
    height: u64,
    direct_effects: &[postfiat_types::FastPayVersionFenceV1],
    permanent: bool,
) {
    if activation.is_some_and(|start| height >= start) {
        ledger.fastpay_mint_version.get_or_insert(1);
        if permanent || direct_effects.is_empty() {
            prune_finalized_fastpay_records(ledger, activation, height, direct_effects);
        }
    }
}

/// Collect at the ordered block boundary, after reconciling speculative state.
/// The current block's direct effects must remain available to phased execution
/// and the inverse journal. A later block can retire them.
pub fn prune_finalized_fastpay_records(
    ledger: &mut LedgerState,
    activation: Option<u64>,
    height: u64,
    direct_effects: &[postfiat_types::FastPayVersionFenceV1],
) {
    if activation.is_none_or(|start| height < start) || ledger.fastpay_version_fences.is_empty() {
        return;
    }
    use std::collections::{BTreeMap, BTreeSet};
    let keep: BTreeSet<_> = direct_effects.iter().map(|f| f.lock_id.as_str()).collect();
    let versions: BTreeMap<_, _> = ledger
        .owned_objects
        .iter()
        .map(|object| (object.id.as_str(), object.version))
        .collect();
    let mut terminal = BTreeSet::new();
    let mut spent = BTreeSet::new();
    let mut mint_version = ledger.fastpay_mint_version.unwrap_or(1);
    for fence in &ledger.fastpay_version_fences {
        if keep.contains(fence.lock_id.as_str())
            || (fence.origin == postfiat_types::FastPayFenceOriginV1::OrderedRecovery
                && fence.decided_at_height >= height)
            || fence.inputs.is_empty()
            || !fence
                .inputs
                .iter()
                .all(|i| versions.get(i.id.as_str()).is_none_or(|v| *v > i.version))
        {
            continue;
        }
        // A valid fence has already checked version + 1 for every input.
        // Keep an unadvanceable fence rather than weakening its replay guard.
        let Some(next) = fence
            .inputs
            .iter()
            .map(|i| i.version)
            .max()
            .and_then(|v| v.checked_add(1))
        else {
            continue;
        };
        mint_version = mint_version.max(next);
        terminal.insert(fence.lock_id.clone());
        spent.extend(fence.inputs.iter().map(|i| (i.id.clone(), i.version)));
    }
    if !ledger.fastpay_recovery_reveals.is_empty() {
        let decided: BTreeSet<_> = ledger
            .fastpay_version_fences
            .iter()
            .map(|f| f.lock_id.as_str())
            .collect();
        ledger.fastpay_recovery_reveals.retain(|r| {
            !decided.contains(r.lock_id.as_str())
                && !r
                    .certificate
                    .inputs()
                    .iter()
                    .any(|i| spent.contains(&(i.id.clone(), i.version)))
        });
    }
    if !terminal.is_empty() {
        ledger.fastpay_mint_version = Some(mint_version);
        ledger
            .fastpay_version_fences
            .retain(|f| !terminal.contains(&f.lock_id));
    }
}

/// A retained reveal already owns its eventual terminal fence slot. Validators
/// include their outstanding local reservations when promising a new vote.
pub fn ensure_fastpay_obligation_capacity<'a>(
    ledger: &'a LedgerState,
    lock: &'a str,
    local: impl Iterator<Item = &'a str>,
) -> Result<(), OwnedTransferError> {
    fastpay_obligation_capacity(ledger, local.chain(std::iter::once(lock)), 0)
}

/// Whether the ledger can still take a lock ID it has never seen, the same
/// condition [`ensure_fastpay_obligation_capacity`] applies to a new lock.
pub fn ensure_fastpay_new_lock_capacity(ledger: &LedgerState) -> Result<(), OwnedTransferError> {
    fastpay_obligation_capacity(ledger, std::iter::empty(), 1)
}

fn fastpay_obligation_capacity<'a>(
    ledger: &'a LedgerState,
    extra: impl Iterator<Item = &'a str>,
    fresh: usize,
) -> Result<(), OwnedTransferError> {
    if ledger.everyday_key_owners.is_none() {
        return if ledger.fastpay_version_fences.len() < postfiat_types::MAX_FASTPAY_VERSION_FENCES {
            Ok(())
        } else {
            Err(OwnedTransferError::ResourceLimitExceeded)
        };
    }
    let obligations: std::collections::BTreeSet<_> = ledger
        .fastpay_version_fences
        .iter()
        .map(|f| f.lock_id.as_str())
        .chain(
            ledger
                .fastpay_recovery_reveals
                .iter()
                .map(|r| r.lock_id.as_str()),
        )
        .chain(extra)
        .collect();
    if obligations.len().saturating_add(fresh) > postfiat_types::MAX_FASTPAY_VERSION_FENCES {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    Ok(())
}

fn check_reveal_commitment(
    ledger: &LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
    rules: postfiat_types::FastPayProfileRules,
) -> Result<(), OwnedTransferError> {
    if certificate.inputs().len() > rules.input_limit(ledger.everyday_key_owners.is_some()) {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    let memos = match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(c) => &c.order.memos,
        postfiat_types::FastPayCertificateV1::Unwrap(c) => &c.order.memos,
    };
    validate_owned_memos(memos)?;
    input_commitment::check(ledger, certificate.inputs(), memos, rules.requires_input_commitment())
}

fn ensure_current_fastpay_reveal_inputs(
    ledger: &LedgerState,
    inputs: &[postfiat_types::OwnedObjectRef],
) -> Result<(), OwnedTransferError> {
    for input in inputs {
        let object = ledger
            .owned_object(&input.id)
            .ok_or(OwnedTransferError::UnknownInput)?;
        if object.version != input.version {
            return Err(OwnedTransferError::VersionMismatch);
        }
    }
    Ok(())
}

fn ensure_fastpay_inputs_unfenced(
    ledger: &LedgerState,
    inputs: &[postfiat_types::OwnedObjectRef],
) -> Result<(), OwnedTransferError> {
    if inputs
        .iter()
        .any(|input| ledger.fastpay_input_fenced(input))
    {
        return Err(OwnedTransferError::VersionFenced);
    }
    Ok(())
}

fn next_fastpay_versions(
    inputs: &[postfiat_types::OwnedObjectRef],
) -> Result<Vec<postfiat_types::OwnedObjectRef>, OwnedTransferError> {
    inputs
        .iter()
        .map(|input| {
            Ok(postfiat_types::OwnedObjectRef {
                id: input.id.clone(),
                version: input
                    .version
                    .checked_add(1)
                    .ok_or(OwnedTransferError::Overflow)?,
            })
        })
        .collect()
}

fn transfer_confirmed_fence(
    certificate: &postfiat_types::OwnedTransferCertificateV3,
    decision_height: u64,
    origin: postfiat_types::FastPayFenceOriginV1,
) -> Result<postfiat_types::FastPayVersionFenceV1, OwnedTransferError> {
    let fence = postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
        operation: postfiat_types::FastPayOperationKindV1::Transfer,
        origin,
        committee_epoch: certificate.order.recovery.committee_epoch,
        registry_root: certificate.order.domain.registry_id.clone(),
        lock_id: certificate.order.recovery.lock_id.clone(),
        inputs: certificate.order.inputs.clone(),
        decision: postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: fastpay_transfer_order_digest_v3(&certificate.order),
            certificate_digest: fastpay_transfer_certificate_digest_v3(certificate)?,
        },
        certificate: Some(postfiat_types::FastPayCertificateV1::Transfer(
            certificate.clone(),
        )),
        decided_at_height: decision_height,
        next_versions: next_fastpay_versions(&certificate.order.inputs)?,
    };
    fence
        .validate_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    Ok(fence)
}

fn unwrap_confirmed_fence(
    certificate: &postfiat_types::OwnedUnwrapCertificateV3,
    decision_height: u64,
    origin: postfiat_types::FastPayFenceOriginV1,
) -> Result<postfiat_types::FastPayVersionFenceV1, OwnedTransferError> {
    let fence = postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
        operation: postfiat_types::FastPayOperationKindV1::Unwrap,
        origin,
        committee_epoch: certificate.order.recovery.committee_epoch,
        registry_root: certificate.order.domain.registry_id.clone(),
        lock_id: certificate.order.recovery.lock_id.clone(),
        inputs: certificate.order.inputs.clone(),
        decision: postfiat_types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: fastpay_unwrap_order_digest_v3(&certificate.order),
            certificate_digest: fastpay_unwrap_certificate_digest_v3(certificate)?,
        },
        certificate: Some(postfiat_types::FastPayCertificateV1::Unwrap(
            certificate.clone(),
        )),
        decided_at_height: decision_height,
        next_versions: next_fastpay_versions(&certificate.order.inputs)?,
    };
    fence
        .validate_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    Ok(fence)
}

#[derive(Debug, Clone)]
pub enum FastPayDecisionBranch<'a> {
    Replay {
        fence: &'a postfiat_types::FastPayVersionFenceV1,
        order_committee: &'a postfiat_types::FastPayRecoveryCommitteeV1,
    },
    Confirm {
        certificate: &'a postfiat_types::FastPayCertificateV1,
        order_committee: &'a postfiat_types::FastPayRecoveryCommitteeV1,
    },
    Cancel {
        cancel_committee: Option<&'a postfiat_types::FastPayRecoveryCommitteeV1>,
    },
}

type FastPayOrderContext<'a> = (
    &'a postfiat_types::FastPayRecoveryPolicyV1,
    &'a postfiat_types::FastPayRecoveryCommitteeV1,
);

fn fastpay_order_context<'a>(
    ledger: &'a LedgerState,
    domain: &postfiat_types::OwnedCertificateDomain,
    recovery: &postfiat_types::FastPayOrderRecoveryV1,
    finalized_height: u64,
) -> Result<FastPayOrderContext<'a>, &'static str> {
    let policy = ledger
        .fastpay_recovery_policy
        .as_ref()
        .ok_or("FastPay recovery policy is not active")?;
    policy
        .validate()
        .map_err(|_| "FastPay recovery policy is invalid")?;
    if finalized_height < policy.activation_height {
        return Err("FastPay recovery policy has not activated");
    }
    let committee = ledger
        .fastpay_recovery_committees
        .iter()
        .find(|committee| {
            committee.committee_epoch == recovery.committee_epoch
                && committee.registry_root == domain.registry_id
        })
        .ok_or("FastPay recovery committee is unknown")?;
    committee
        .validate()
        .map_err(|_| "FastPay recovery committee is invalid")?;
    if committee.certificate_domain() != *domain
        || recovery.valid_from_height < committee.valid_from_height
        || recovery.valid_from_height > committee.new_orders_through_height
    {
        return Err("FastPay order is outside its committee domain or admission window");
    }
    Ok((policy, committee))
}

pub fn resolve_fastpay_order_committee<'a>(
    ledger: &'a LedgerState,
    domain: &postfiat_types::OwnedCertificateDomain,
    recovery: &postfiat_types::FastPayOrderRecoveryV1,
    current_height: u64,
) -> Result<FastPayOrderContext<'a>, OwnedTransferError> {
    fastpay_order_context(ledger, domain, recovery, current_height)
        .map_err(|_| OwnedTransferError::InvalidRecovery)
}

/// Select exactly the witness the executor would use. An ambiguous or
/// mismatched reveal must never be treated as absence of a reveal.
fn fastpay_selected_reveal<'a>(
    ledger: &'a LedgerState,
    order: &postfiat_types::FastPaySignedOrderV1,
    v2: bool,
) -> Result<Option<&'a postfiat_types::FastPayRecoveryRevealV1>, OwnedTransferError> {
    let mut reveals = ledger
        .fastpay_recovery_reveals
        .iter()
        .filter(|r| r.lock_id == order.recovery().lock_id)
        .collect::<Vec<_>>();
    if v2 {
        reveals.sort_by(|a, b| {
            (&a.order_digest, &a.certificate_digest).cmp(&(&b.order_digest, &b.certificate_digest))
        });
        reveals.dedup_by(|a, b| a.order_digest == b.order_digest);
    } else {
        reveals.sort_by(|a, b| a.certificate_digest.cmp(&b.certificate_digest));
        reveals.dedup_by(|a, b| a.certificate_digest == b.certificate_digest);
    }
    let reveal = match reveals.as_slice() {
        [] => return Ok(None),
        [r] => *r,
        _ => return Err(OwnedTransferError::InvalidRecovery),
    };
    if reveal.order_digest != fastpay_signed_order_digest(order)
        || reveal.certificate.operation() != order.operation()
        || reveal.certificate.inputs() != order.inputs()
    {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    if v2
        && !recovery_owner_matches(
            ledger,
            &reveal.certificate,
            fastpay_signed_order_owner(order),
        )
    {
        return Err(OwnedTransferError::OwnerAuthFailed);
    }
    Ok(Some(reveal))
}

fn fastpay_cancel_committee<'a>(
    ledger: &'a LedgerState,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    empty: bool,
) -> Result<Option<&'a postfiat_types::FastPayRecoveryCommitteeV1>, OwnedTransferError> {
    match fastpay_cancel_relevant_committees(ledger, policy, current_height).as_slice() {
        [] if ledger.everyday_key_owners.is_none() && empty => Ok(None),
        [] => Err(OwnedTransferError::InvalidRecovery),
        [committee] => Ok(Some(*committee)),
        _ => Err(OwnedTransferError::NotYetValid),
    }
}

pub fn resolve_fastpay_decision_branch<'a>(
    ledger: &'a LedgerState,
    request: &postfiat_types::FastPayRecoveryDecisionRequestV1,
    current_height: u64,
    profile_rules: postfiat_types::FastPayProfileRules,
    recovery_v2: bool,
) -> Result<FastPayDecisionBranch<'a>, OwnedTransferError> {
    resolve_fastpay_decision_branch_with_effects(
        ledger,
        request,
        current_height,
        profile_rules,
        recovery_v2,
        &[],
    )
}

/// Project only an exact direct fence. A conflicting lock must still be
/// reserved at its parent price until the staged execution rejects it.
pub fn resolve_fastpay_decision_branch_with_effects<'a>(
    ledger: &'a LedgerState,
    request: &postfiat_types::FastPayRecoveryDecisionRequestV1,
    current_height: u64,
    profile_rules: postfiat_types::FastPayProfileRules,
    recovery_v2: bool,
    effects: &'a [postfiat_types::FastPayVersionFenceV1],
) -> Result<FastPayDecisionBranch<'a>, OwnedTransferError> {
    if recovery_v2 {
        request.validate_shape_for(profile_rules)
    } else {
        request.validate_shape()
    }
    .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    let order = &request.signed_order;
    let inputs = order.inputs();
    let recovery = order.recovery();
    if inputs.len() > profile_rules.input_limit(ledger.everyday_key_owners.is_some()) {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    if !recovery_v2 && !request.cancel_attestations.is_empty() {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    if request.submitted_at_height != current_height
        || current_height < recovery.recovery_closes_at_height
    {
        return Err(OwnedTransferError::NotYetValid);
    }
    let (policy, order_committee) =
        resolve_fastpay_order_committee(ledger, order.domain(), recovery, current_height)?;
    if let Some(fence) = ledger
        .fastpay_version_fences
        .iter()
        .chain(effects)
        .find(|f| f.lock_id == recovery.lock_id && f.inputs == inputs)
    {
        return Ok(FastPayDecisionBranch::Replay {
            fence,
            order_committee,
        });
    }
    ensure_fastpay_inputs_unfenced(ledger, inputs)?;
    ensure_fastpay_obligation_capacity(ledger, &recovery.lock_id, std::iter::empty())?;
    if let Some(reveal) = fastpay_selected_reveal(ledger, order, recovery_v2)? {
        return Ok(FastPayDecisionBranch::Confirm {
            certificate: &reveal.certificate,
            order_committee,
        });
    }
    if reveals_overlap_inputs(ledger, inputs) {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    let cancel_committee = if recovery_v2 {
        fastpay_cancel_committee(
            ledger,
            policy,
            current_height,
            request.cancel_attestations.is_empty(),
        )?
    } else {
        None
    };
    if let Some(cm) = cancel_committee {
        cm.validate()
            .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    }
    Ok(FastPayDecisionBranch::Cancel { cancel_committee })
}

pub fn fastpay_certificate_order_digest(
    certificate: &postfiat_types::FastPayCertificateV1,
) -> String {
    match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(c) => {
            fastpay_transfer_order_digest_v3(&c.order)
        }
        postfiat_types::FastPayCertificateV1::Unwrap(c) => fastpay_unwrap_order_digest_v3(&c.order),
    }
}

pub fn record_fastpay_recovery_reveal_v1(
    ledger: &mut LedgerState,
    certificate: postfiat_types::FastPayCertificateV1,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
) -> Result<postfiat_types::FastPayRecoveryRevealV1, OwnedTransferError> {
    record_fastpay_recovery_reveal_v1_with_pricing(
        ledger,
        certificate,
        context,
        current_height,
        false,
    )
}

pub fn record_fastpay_recovery_reveal_v1_with_pricing(
    ledger: &mut LedgerState,
    certificate: postfiat_types::FastPayCertificateV1,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
    pricing_v1_active: bool,
) -> Result<postfiat_types::FastPayRecoveryRevealV1, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "record_fastpay_recovery_reveal_v1",
        record_fastpay_recovery_reveal_v1_with_pricing(
            ledger,
            certificate.clone(),
            context,
            current_height,
            pricing_v1_active
        )
    );
    if ledger.everyday_key_owners.is_some() {
        return record_fastpay_recovery_reveal_v2_with_pricing(
            ledger,
            certificate,
            context,
            current_height,
            pricing_v1_active,
        );
    }
    if pricing_v1_active {
        let digest = fastpay_certificate_order_digest(&certificate);
        if ledger
            .fastpay_recovery_reveals
            .iter()
            .any(|r| r.lock_id == certificate.recovery().lock_id && r.order_digest == digest)
        {
            return Err(OwnedTransferError::InvalidRecovery);
        }
    }
    check_reveal_commitment(ledger, &certificate, context.profile_rules)?;
    if ledger.fastpay_mint_version.is_some() {
        ensure_current_fastpay_reveal_inputs(ledger, certificate.inputs())?;
    }
    let recovery = certificate.recovery();
    if current_height <= recovery.expires_at_height {
        return Err(OwnedTransferError::NotYetValid);
    }
    if current_height >= recovery.recovery_closes_at_height {
        return Err(OwnedTransferError::Expired);
    }
    ensure_fastpay_inputs_unfenced(ledger, certificate.inputs())?;
    if ledger.fastpay_recovery_reveals.len() >= postfiat_types::MAX_FASTPAY_RECOVERY_REVEALS {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    let (order_digest, certificate_digest) = match &certificate {
        postfiat_types::FastPayCertificateV1::Transfer(value) => {
            verify_owned_transfer_certificate_v3_with_owner_profile(
                value,
                context,
                value.order.recovery.expires_at_height,
                eligible_fastpay_owner(
                    ledger,
                    &value.owner_pubkey_hex,
                    &value.order.recovery,
                    FastPayAuthorityUse::Certificate,
                    context.policy,
                    current_height,
                )?,
            )?;
            (
                fastpay_transfer_order_digest_v3(&value.order),
                fastpay_transfer_certificate_digest_v3(value)?,
            )
        }
        postfiat_types::FastPayCertificateV1::Unwrap(value) => {
            verify_owned_unwrap_certificate_v3_with_owner_profile(
                value,
                context,
                value.order.recovery.expires_at_height,
                eligible_fastpay_owner(
                    ledger,
                    &value.owner_pubkey_hex,
                    &value.order.recovery,
                    FastPayAuthorityUse::Certificate,
                    context.policy,
                    current_height,
                )?,
            )?;
            (
                fastpay_unwrap_order_digest_v3(&value.order),
                fastpay_unwrap_certificate_digest_v3(value)?,
            )
        }
    };
    if let Some(existing) = ledger
        .fastpay_recovery_reveals
        .iter()
        .find(|existing| existing.certificate_digest == certificate_digest)
    {
        return Ok(existing.clone());
    }
    let reveal = postfiat_types::FastPayRecoveryRevealV1 {
        schema: postfiat_types::FASTPAY_RECOVERY_REVEAL_SCHEMA_V1.to_string(),
        lock_id: recovery.lock_id.clone(),
        order_digest,
        certificate_digest,
        revealed_at_height: current_height,
        certificate,
    };
    reveal
        .validate_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    ledger.fastpay_recovery_reveals.push(reveal.clone());
    Ok(reveal)
}

pub fn execute_fastpay_recovery_decision_v1(
    ledger: &mut LedgerState,
    request: &postfiat_types::FastPayRecoveryDecisionRequestV1,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
) -> Result<postfiat_types::FastPayVersionFenceV1, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "execute_fastpay_recovery_decision_v1",
        execute_fastpay_recovery_decision_v1(ledger, request, context, current_height)
    );
    if ledger.everyday_key_owners.is_some() {
        return execute_fastpay_recovery_decision_v2(ledger, request, context, current_height);
    }
    request
        .validate_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    if request.submitted_at_height != current_height
        || current_height < request.signed_order.recovery().recovery_closes_at_height
    {
        return Err(OwnedTransferError::NotYetValid);
    }
    let inputs = request.signed_order.inputs();
    if let Some(existing) = ledger.fastpay_version_fences.iter().find(|fence| {
        fence.lock_id == request.signed_order.recovery().lock_id && fence.inputs == inputs
    }) {
        return Ok(existing.clone());
    }
    ensure_fastpay_inputs_unfenced(ledger, inputs)?;
    ensure_fastpay_obligation_capacity(
        ledger,
        &request.signed_order.recovery().lock_id,
        std::iter::empty(),
    )?;

    if let Some(selected) = fastpay_selected_reveal(ledger, &request.signed_order, false)? {
        let certificate = selected.certificate.clone();
        let verification_height = certificate.recovery().expires_at_height;
        match certificate {
            postfiat_types::FastPayCertificateV1::Transfer(value) => {
                apply_owned_transfer_certificate_v3_at_decision(
                    ledger,
                    &value,
                    context,
                    verification_height,
                    current_height,
                    postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
                    false,
                )?;
            }
            postfiat_types::FastPayCertificateV1::Unwrap(value) => {
                apply_owned_unwrap_certificate_v3_at_decision(
                    ledger,
                    &value,
                    context,
                    verification_height,
                    current_height,
                    postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
                    false,
                )?;
            }
        }
        return ledger
            .fastpay_version_fences
            .last()
            .cloned()
            .ok_or(OwnedTransferError::InvalidRecovery);
    }

    // No full certificate exists in ordered recovery state. Re-validate the
    // owner-authorized order and current inputs at the last valid height before
    // atomically advancing the object versions without changing value/owner.
    match &request.signed_order {
        postfiat_types::FastPaySignedOrderV1::Transfer(value) => {
            validate_transfer_admission_for(
                ledger,
                value,
                context.expected_domain,
                context.committee_epoch,
                context.policy,
                value.order.recovery.expires_at_height,
                false,
                FastPayAuthorityUse::Cancel,
                context.profile_rules,
            )?;
        }
        postfiat_types::FastPaySignedOrderV1::Unwrap(value) => {
            validate_unwrap_admission_for(
                ledger,
                value,
                context.expected_domain,
                context.committee_epoch,
                context.policy,
                value.order.recovery.expires_at_height,
                false,
                FastPayAuthorityUse::Cancel,
                context.profile_rules,
            )?;
        }
    }
    let next_versions = next_fastpay_versions(inputs)?;
    let fence = postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
        operation: request.signed_order.operation(),
        origin: postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
        committee_epoch: request.signed_order.recovery().committee_epoch,
        registry_root: context.expected_domain.registry_id.clone(),
        lock_id: request.signed_order.recovery().lock_id.clone(),
        inputs: inputs.to_vec(),
        decision: postfiat_types::FastPayRecoveryDecisionV1::Cancelled,
        certificate: None,
        decided_at_height: current_height,
        next_versions,
    };
    fence
        .validate_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    for (input, next) in inputs.iter().zip(&fence.next_versions) {
        let object = ledger
            .owned_objects
            .iter_mut()
            .find(|object| object.id == input.id && object.version == input.version)
            .ok_or(OwnedTransferError::UnknownInput)?;
        object.version = next.version;
    }
    ledger.fastpay_version_fences.push(fence.clone());
    Ok(fence)
}

// ---------------------------------------------------------------------------
// FastPay recovery v2 (gated by `fastpay_recovery_v2_activation_height`).
//
// `record_fastpay_recovery_reveal_v1` and `execute_fastpay_recovery_decision_v1`
// above are the historical rules, unchanged, and run before activation. The
// v2 functions below run from the activation height on. Differences:
//
// 1. Reveals deduplicate on (lock_id, order_digest), so two quorum subsets of
//    one order are one reveal, and the capacity check runs after that lookup,
//    so re-revealing an existing order succeeds at a full table.
// 2. A decision request is owner-authenticated before an idempotent replay
//    returns an existing fence. The signing key must be the owner: the
//    fence's owner for a replay, the certificate's owner for a confirmation,
//    the inputs' owner for a cancellation.
// 3. A cancellation needs a quorum of validator cancel attestations from the
//    one committee that can still certify or reveal an order on the inputs,
//    and no revealed certificate may spend any of the inputs.
//
// Safety property (3): a payment with a valid certificate can be revealed
// and applied within its window, or its inputs are untouched; no decision
// fences its inputs out from under it. Argument: an honest validator signs a
// vote for order A only if it can lock A's inputs to A's lock id in its
// durable lock table, and signs a cancel attestation for lock L only if it
// can lock the same inputs to L. Two quorums of one committee share an honest
// validator, so a certificate for A and a cancel quorum for any L != A on an
// overlapping input cannot both exist in one committee. The attesting
// committee is the only one whose orders on the inputs can still be revealed
// or certified at the decision height (see `fastpay_cancel_relevant_committees`);
// an order of any other committee either has a closed reveal window or cannot
// yet be signed by an honest validator, which by then sees the cancellation.
// A certificate already revealed blocks the cancellation outright.
// ---------------------------------------------------------------------------

fn validate_signed_order_v3_owner_and_recovery(
    ledger: &LedgerState,
    signed_order: &postfiat_types::FastPaySignedOrderV1,
    expected_domain: &postfiat_types::OwnedCertificateDomain,
    expected_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
) -> Result<(), OwnedTransferError> {
    let lock = &signed_order.recovery().lock_id;
    let reveal = ledger
        .fastpay_recovery_reveals
        .iter()
        .find(|r| &r.lock_id == lock);
    let certificate = reveal.map(|r| &r.certificate).or_else(|| {
        ledger
            .fastpay_version_fences
            .iter()
            .find(|f| &f.lock_id == lock)?
            .certificate
            .as_ref()
    });
    let original_witness = match (certificate, signed_order) {
        (
            Some(postfiat_types::FastPayCertificateV1::Transfer(cert)),
            postfiat_types::FastPaySignedOrderV1::Transfer(signed),
        ) => {
            cert.owner_pubkey_hex == signed.owner_pubkey_hex
                && cert.owner_signature_hex == signed.owner_signature_hex
        }
        (
            Some(postfiat_types::FastPayCertificateV1::Unwrap(cert)),
            postfiat_types::FastPaySignedOrderV1::Unwrap(signed),
        ) => {
            cert.owner_pubkey_hex == signed.owner_pubkey_hex
                && cert.owner_signature_hex == signed.owner_signature_hex
        }
        _ => false,
    };
    let (usage, suite_height) = if original_witness {
        (
            FastPayAuthorityUse::Certificate,
            reveal.map_or(current_height, |r| r.revealed_at_height),
        )
    } else {
        (FastPayAuthorityUse::Cancel, current_height)
    };
    match signed_order {
        postfiat_types::FastPaySignedOrderV1::Transfer(signed) => {
            let expected_lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&signed.order);
            validate_fastpay_v3_recovery(
                &signed.order.domain,
                &signed.order.recovery,
                expected_domain,
                expected_committee_epoch,
                policy,
                signed.order.recovery.expires_at_height,
                &expected_lock_id,
            )?;
            let signing_bytes = owned_transfer_v3_signing_bytes(&signed.order);
            if !crate::verify_owned_owner_authorization(
                &signed.owner_pubkey_hex,
                &signed.owner_signature_hex,
                &signing_bytes,
                OWNED_TRANSFER_CONTEXT_V3,
                eligible_fastpay_owner(
                    ledger,
                    &signed.owner_pubkey_hex,
                    &signed.order.recovery,
                    usage,
                    policy,
                    suite_height,
                )?,
            ) {
                return Err(OwnedTransferError::OwnerAuthFailed);
            }
            Ok(())
        }
        postfiat_types::FastPaySignedOrderV1::Unwrap(signed) => {
            let expected_lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&signed.order);
            validate_fastpay_v3_recovery(
                &signed.order.domain,
                &signed.order.recovery,
                expected_domain,
                expected_committee_epoch,
                policy,
                signed.order.recovery.expires_at_height,
                &expected_lock_id,
            )?;
            let signing_bytes = owned_unwrap_v3_signing_bytes(&signed.order);
            if !crate::verify_owned_owner_authorization(
                &signed.owner_pubkey_hex,
                &signed.owner_signature_hex,
                &signing_bytes,
                OWNED_UNWRAP_CONTEXT_V3,
                eligible_fastpay_owner(
                    ledger,
                    &signed.owner_pubkey_hex,
                    &signed.order.recovery,
                    usage,
                    policy,
                    suite_height,
                )?,
            ) {
                return Err(OwnedTransferError::OwnerAuthFailed);
            }
            Ok(())
        }
    }
}

fn fastpay_signed_order_owner(signed_order: &postfiat_types::FastPaySignedOrderV1) -> &str {
    match signed_order {
        postfiat_types::FastPaySignedOrderV1::Transfer(signed) => &signed.owner_pubkey_hex,
        postfiat_types::FastPaySignedOrderV1::Unwrap(signed) => &signed.owner_pubkey_hex,
    }
}

fn fastpay_signed_order_digest(signed_order: &postfiat_types::FastPaySignedOrderV1) -> String {
    match signed_order {
        postfiat_types::FastPaySignedOrderV1::Transfer(value) => {
            fastpay_transfer_order_digest_v3(&value.order)
        }
        postfiat_types::FastPaySignedOrderV1::Unwrap(value) => {
            fastpay_unwrap_order_digest_v3(&value.order)
        }
    }
}

fn fastpay_certificate_owner(certificate: &postfiat_types::FastPayCertificateV1) -> &str {
    match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(value) => &value.owner_pubkey_hex,
        postfiat_types::FastPayCertificateV1::Unwrap(value) => &value.owner_pubkey_hex,
    }
}

/// Under R1, in-lane FastPay certificates are never root-authorized (everyday key only).
pub fn fastpay_certificate_root_authorized(
    ledger: &LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
) -> Result<bool, OwnedTransferError> {
    fastpay_owner_profile(
        ledger,
        fastpay_certificate_owner(certificate),
        certificate.recovery(),
        FastPayAuthorityUse::Certificate,
    )
    .map(|_| false)
}

fn recovery_owner_matches(
    ledger: &LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
    key: &str,
) -> bool {
    let original = fastpay_certificate_owner(certificate);
    original == key
        || appointed_binding(ledger, original).is_some_and(|binding| {
            current_appointed_owner(ledger, key) == Some(binding.owner.as_str())
        })
}

/// An idempotent replay returns an existing fence only to its owner: the key
/// that signed the certified order (confirmed), or the key that still owns
/// every advanced object (cancelled). A replay changes no state either way.
fn fastpay_replay_owner_matches(
    ledger: &LedgerState,
    fence: &postfiat_types::FastPayVersionFenceV1,
    owner_pubkey_hex: &str,
) -> bool {
    match &fence.decision {
        postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. } => {
            fence.certificate.as_ref().is_some_and(|certificate| {
                recovery_owner_matches(ledger, certificate, owner_pubkey_hex)
            })
        }
        postfiat_types::FastPayRecoveryDecisionV1::Cancelled => {
            !fence.next_versions.is_empty()
                && fence.next_versions.iter().all(|next| {
                    ledger.owned_objects.iter().any(|object| {
                        object.id == next.id
                            && object.version == next.version
                            && current_owned_key(ledger, object) == Some(owner_pubkey_hex)
                    })
                })
        }
    }
}

/// Whether any revealed certificate spends one of `inputs` at the same
/// version. Work: one set of at most `MAX_OWNED_INPUTS_PER_TRANSFER` request
/// inputs, then one lookup per revealed input.
fn reveals_overlap_inputs(ledger: &LedgerState, inputs: &[postfiat_types::OwnedObjectRef]) -> bool {
    let requested = inputs
        .iter()
        .map(|input| (input.id.as_str(), input.version))
        .collect::<std::collections::BTreeSet<_>>();
    ledger.fastpay_recovery_reveals.iter().any(|reveal| {
        reveal
            .certificate
            .inputs()
            .iter()
            .any(|revealed| requested.contains(&(revealed.id.as_str(), revealed.version)))
    })
}

/// The committees whose orders on some input could still be certified or
/// revealed at `current_height`: an order's `valid_from_height` lies inside
/// its committee's admission window, and its reveal window closes at most
/// `max_validity_blocks + max_recovery_blocks` later. A committee whose
/// admission window starts after `current_height` cannot have signed an
/// order yet: an honest validator signs only at a local height at or past
/// the order's `valid_from_height`, where it already sees this decision.
pub fn fastpay_cancel_relevant_committees<'a>(
    ledger: &'a LedgerState,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
) -> Vec<&'a postfiat_types::FastPayRecoveryCommitteeV1> {
    let horizon = policy
        .max_validity_blocks
        .saturating_add(policy.max_recovery_blocks);
    let mut relevant: Vec<_> = ledger
        .fastpay_recovery_committees
        .iter()
        .filter(|committee| {
            committee.valid_from_height <= current_height
                && committee.new_orders_through_height.saturating_add(horizon) >= current_height
        })
        .collect();
    // Root accounts keep the last committee as the witness for a stalled
    // version once its order window closes. It retains its durable vote locks.
    if relevant.is_empty() && ledger.everyday_key_owners.is_some() {
        relevant.extend(
            ledger
                .fastpay_recovery_committees
                .iter()
                .filter(|c| c.valid_from_height <= current_height)
                .max_by_key(|c| c.valid_from_height),
        );
    }
    relevant
}

/// One cancel attestation against one validator public key.
pub fn verify_fastpay_cancel_attestation_v1(
    attestation: &postfiat_types::FastPayCancelAttestationV1,
    validator_public_key_hex: &str,
) -> bool {
    let Ok(bytes) = attestation.signing_bytes() else {
        return false;
    };
    let (Ok(public_key), Ok(signature)) = (
        postfiat_crypto_provider::hex_to_bytes(validator_public_key_hex),
        postfiat_crypto_provider::hex_to_bytes(&attestation.signature_hex),
    ) else {
        return false;
    };
    postfiat_types::validator_profile::verify_committee_key(
        &public_key,
        &bytes,
        &signature,
        postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
    )
}

/// A v2 attestation could coexist with votes for the *same* order. Binding
/// the attestation to a distinct reservation makes the existing durable
/// input locks exclude those votes too, including votes made before activation.
pub fn fastpay_cancel_reservation_id(order_lock: &str) -> String {
    postfiat_crypto_provider::hash_hex(
        "postfiat.fastpay.cancel-reservation.v1",
        order_lock.as_bytes(),
    )
}

/// Keep the original lock in the wire envelope so even a maximum-size
/// compact cancellation can derive its shared header. The signed preimage
/// uses the exclusive reservation, never the payment lock.
pub fn verify_fastpay_cancel_reservation(
    attestation: &postfiat_types::FastPayCancelAttestationV1,
    public_key_hex: &str,
) -> bool {
    let mut reserved = attestation.clone();
    reserved.lock_id = fastpay_cancel_reservation_id(&attestation.lock_id);
    verify_fastpay_cancel_attestation_v1(&reserved, public_key_hex)
}

/// A later roster cannot attest away an unseen certificate from an earlier
/// one. Until there is a lock handoff proof, require the same signing keys
/// across all started epochs. Expiry alone never supplies negative evidence.
pub fn fastpay_redemption_cancel_committee(
    ledger: &LedgerState,
    height: u64,
) -> Result<&postfiat_types::FastPayRecoveryCommitteeV1, OwnedTransferError> {
    let mut started = ledger.fastpay_recovery_committees.iter()
        .filter(|cm| cm.valid_from_height <= height);
    let latest = started.clone().max_by_key(|cm| cm.valid_from_height)
        .ok_or(OwnedTransferError::InvalidRecovery)?;
    if started.any(|cm| cm.validators != latest.validators || cm.quorum != latest.quorum) {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    Ok(latest)
}

/// Checks the cancel attestations of a request. Exactly one committee may be
/// relevant (`fastpay_cancel_relevant_committees`); while two are (just after
/// a rotation), cancellation waits (`NotYetValid`). Legacy accounts may cancel
/// without attestations after all committee horizons expire.
/// Every attestation must name that committee, the request's lock id and
/// exactly its inputs, come from a distinct member, and verify; any other
/// attestation fails the request. Signatures are checked last.
fn verify_fastpay_cancel_attestations_v1(
    ledger: &LedgerState,
    request: &postfiat_types::FastPayRecoveryDecisionRequestV1,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    permanent: bool,
) -> Result<(), OwnedTransferError> {
    let lock_id = request.signed_order.recovery().lock_id.as_str();
    let committee = if permanent {
        fastpay_redemption_cancel_committee(ledger, current_height)?
    } else {
        let Some(committee) = fastpay_cancel_committee(
            ledger,
            policy,
            current_height,
            request.cancel_attestations.is_empty(),
        )? else {
            return Ok(());
        };
        committee
    };
    if request.cancel_attestations.len() < committee.quorum {
        return Err(OwnedTransferError::InsufficientQuorum {
            have: request.cancel_attestations.len(),
            need: committee.quorum,
        });
    }
    let domain = committee.certificate_domain();
    let inputs = request.signed_order.inputs();
    let mut seen = std::collections::BTreeSet::new();
    let mut keyed = Vec::with_capacity(request.cancel_attestations.len());
    for attestation in &request.cancel_attestations {
        if attestation.domain != domain
            || attestation.committee_epoch != committee.committee_epoch
            || attestation.lock_id != lock_id
            || attestation.inputs != inputs
            || !seen.insert(attestation.validator_id.as_str())
        {
            return Err(OwnedTransferError::InvalidRecovery);
        }
        let Some(member) = committee
            .validators
            .iter()
            .find(|member| member.validator_id == attestation.validator_id)
        else {
            return Err(OwnedTransferError::InvalidRecovery);
        };
        keyed.push((attestation, member.public_key_hex.as_str()));
    }
    let verify = if permanent {
        verify_fastpay_cancel_reservation
    } else {
        verify_fastpay_cancel_attestation_v1
    };
    for (attestation, public_key_hex) in keyed {
        if !verify(attestation, public_key_hex) {
            return Err(OwnedTransferError::InvalidRecovery);
        }
    }
    Ok(())
}

/// Recovery v2 reveal. Cheap checks run first: input count, window, fences,
/// one order-digest hash and one scan of the reveal table. A reveal that is
/// neither a duplicate nor fits the table is refused before any signature
/// check. Worst case per transaction: the fence scan (inputs x fences x fence
/// inputs, unchanged from v1), one scan of at most
/// `MAX_FASTPAY_RECOVERY_REVEALS` reveals, then one owner and at most
/// `MAX_FASTPAY_RECOVERY_VALIDATORS` vote signature checks.
pub fn record_fastpay_recovery_reveal_v2(
    ledger: &mut LedgerState,
    certificate: postfiat_types::FastPayCertificateV1,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
) -> Result<postfiat_types::FastPayRecoveryRevealV1, OwnedTransferError> {
    record_fastpay_recovery_reveal_v2_with_pricing(
        ledger,
        certificate,
        context,
        current_height,
        false,
    )
}

pub fn record_fastpay_recovery_reveal_v2_with_pricing(
    ledger: &mut LedgerState,
    certificate: postfiat_types::FastPayCertificateV1,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
    pricing_v1_active: bool,
) -> Result<postfiat_types::FastPayRecoveryRevealV1, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "record_fastpay_recovery_reveal_v2",
        record_fastpay_recovery_reveal_v2_with_pricing(
            ledger,
            certificate.clone(),
            context,
            current_height,
            pricing_v1_active
        )
    );
    if certificate.inputs().len()
        > context
            .profile_rules
            .input_limit(ledger.everyday_key_owners.is_some())
    {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    check_reveal_commitment(ledger, &certificate, context.profile_rules)?;
    if ledger.fastpay_mint_version.is_some() {
        ensure_current_fastpay_reveal_inputs(ledger, certificate.inputs())?;
    }
    let recovery = certificate.recovery();
    if current_height <= recovery.expires_at_height {
        return Err(OwnedTransferError::NotYetValid);
    }
    if current_height >= recovery.recovery_closes_at_height {
        return Err(OwnedTransferError::Expired);
    }
    if ledger.everyday_key_owners.is_some() {
        ensure_fastpay_obligation_capacity(ledger, &recovery.lock_id, std::iter::empty())?;
        for input in certificate.inputs() {
            let object = ledger
                .owned_objects
                .iter()
                .find(|o| o.id == input.id && o.version == input.version)
                .ok_or(OwnedTransferError::UnknownInput)?;
            if !fastpay_input_owned(
                ledger,
                object,
                fastpay_certificate_owner(&certificate),
                true,
            ) {
                return Err(OwnedTransferError::NotOwner);
            }
        }
    }
    ensure_fastpay_inputs_unfenced(ledger, certificate.inputs())?;
    let order_digest = fastpay_certificate_order_digest(&certificate);
    // A certificate digest covers the order's signing bytes, so an equal
    // certificate digest implies an equal (lock_id, order_digest): one key.
    let existing = ledger.fastpay_recovery_reveals.iter().position(|existing| {
        existing.lock_id == recovery.lock_id && existing.order_digest == order_digest
    });
    if pricing_v1_active && existing.is_some() {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    if existing.is_none()
        && ledger.fastpay_recovery_reveals.len() >= postfiat_types::MAX_FASTPAY_RECOVERY_REVEALS
    {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    // Before pricing activation a duplicate is still verified: an invalid certificate is never accepted,
    // even when it changes nothing.
    let certificate_digest = match &certificate {
        postfiat_types::FastPayCertificateV1::Transfer(value) => {
            verify_owned_transfer_certificate_v3_with_owner_profile(
                value,
                context,
                value.order.recovery.expires_at_height,
                eligible_fastpay_owner(
                    ledger,
                    &value.owner_pubkey_hex,
                    &value.order.recovery,
                    FastPayAuthorityUse::Certificate,
                    context.policy,
                    current_height,
                )?,
            )?;
            fastpay_transfer_certificate_digest_v3(value)?
        }
        postfiat_types::FastPayCertificateV1::Unwrap(value) => {
            verify_owned_unwrap_certificate_v3_with_owner_profile(
                value,
                context,
                value.order.recovery.expires_at_height,
                eligible_fastpay_owner(
                    ledger,
                    &value.owner_pubkey_hex,
                    &value.order.recovery,
                    FastPayAuthorityUse::Certificate,
                    context.policy,
                    current_height,
                )?,
            )?;
            fastpay_unwrap_certificate_digest_v3(value)?
        }
    };
    if let Some(index) = existing {
        return Ok(ledger.fastpay_recovery_reveals[index].clone());
    }
    let reveal = postfiat_types::FastPayRecoveryRevealV1 {
        schema: postfiat_types::FASTPAY_RECOVERY_REVEAL_SCHEMA_V1.to_string(),
        lock_id: recovery.lock_id.clone(),
        order_digest,
        certificate_digest,
        revealed_at_height: current_height,
        certificate,
    };
    reveal
        .validate_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    ledger.fastpay_recovery_reveals.push(reveal.clone());
    Ok(reveal)
}

/// Settle directly from a complete L1 filing or a previously retained
/// certificate. Verify the signed window at its last valid height, while
/// checking spendability and recording the fence at the real block height.
fn settle_fastpay_recovery_certificate(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
    context: FastPayRecoveryVerificationContext<'_>,
    height: u64,
    fee_v1: bool,
) -> Result<(), OwnedTransferError> {
    let expiry = certificate.recovery().expires_at_height;
    let origin = postfiat_types::FastPayFenceOriginV1::OrderedRecovery;
    match certificate {
        postfiat_types::FastPayCertificateV1::Transfer(value) => {
            apply_owned_transfer_certificate_v3_at_decision(
                ledger, value, context, expiry, height, origin, fee_v1,
            )?;
        }
        postfiat_types::FastPayCertificateV1::Unwrap(value) => {
            apply_owned_unwrap_certificate_v3_at_decision(
                ledger, value, context, expiry, height, origin, fee_v1,
            )?;
        }
    }
    Ok(())
}

/// Called only on the transaction's scratch ledger. No reveal slot, second
/// transaction, local vote journal or proposer-specific witness is needed.
pub(crate) fn redeem_fastpay_certificate(
    ledger: &mut LedgerState,
    certificate: &postfiat_types::FastPayCertificateV1,
    context: FastPayRecoveryVerificationContext<'_>,
    height: u64,
    fee_v1: bool,
) -> Result<(), OwnedTransferError> {
    let recovery = certificate.recovery();
    if height < recovery.recovery_closes_at_height {
        return Err(OwnedTransferError::NotYetValid);
    }
    ensure_current_fastpay_reveal_inputs(ledger, certificate.inputs())?;
    let digest = fastpay_certificate_order_digest(certificate);
    if ledger.fastpay_recovery_reveals.iter().any(|r| {
        r.lock_id == recovery.lock_id && r.order_digest != digest
    }) {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    settle_fastpay_recovery_certificate(ledger, certificate, context, height, fee_v1)
}

/// Recovery v2 decision. Order of checks: shape and input count; heights;
/// owner signature (one check) and recovery fields; owner-bound idempotent
/// replay; fences; the revealed certificate for this lock, if any, is
/// confirmed. Otherwise the cancellation path: no revealed certificate may
/// spend an input; the order is re-admitted at its last valid height (owner
/// signature and current ownership); then the cancel attestations (at most
/// `MAX_FASTPAY_RECOVERY_VALIDATORS` signature checks). Worst case per
/// transaction: the fence scan (as in v1), one reveal scan with at most
/// `MAX_OWNED_INPUTS_PER_TRANSFER` set lookups per revealed input, two owner
/// signature checks and at most `MAX_FASTPAY_RECOVERY_VALIDATORS` attestation
/// signature checks (or, on the confirm path, the certificate's checks).
pub fn execute_fastpay_recovery_decision_v2(
    ledger: &mut LedgerState,
    request: &postfiat_types::FastPayRecoveryDecisionRequestV1,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
) -> Result<postfiat_types::FastPayVersionFenceV1, OwnedTransferError> {
    execute_fastpay_decision_with_rules(ledger, request, context, current_height, AssetExecutionCompatibility::strict())
}

pub(crate) fn execute_fastpay_decision_with_rules(
    ledger: &mut LedgerState,
    request: &postfiat_types::FastPayRecoveryDecisionRequestV1,
    context: FastPayRecoveryVerificationContext<'_>,
    current_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Result<postfiat_types::FastPayVersionFenceV1, OwnedTransferError> {
    audit_ledger_fixture!(
        ledger,
        "execute_fastpay_recovery_decision_v2",
        execute_fastpay_decision_with_rules(ledger, request, context, current_height, compatibility)
    );
    let permanent = compatibility.fastpay_redemption_v1_active(current_height);
    request
        .validate_shape_for(context.profile_rules)
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    let inputs = request.signed_order.inputs();
    if inputs.len()
        > context
            .profile_rules
            .input_limit(ledger.everyday_key_owners.is_some())
    {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    if request.submitted_at_height != current_height
        || current_height < request.signed_order.recovery().recovery_closes_at_height
    {
        return Err(OwnedTransferError::NotYetValid);
    }
    validate_signed_order_v3_owner_and_recovery(
        ledger,
        &request.signed_order,
        context.expected_domain,
        context.committee_epoch,
        context.policy,
        current_height,
    )?;
    let lock_id = request.signed_order.recovery().lock_id.as_str();
    if let Some(existing) = ledger
        .fastpay_version_fences
        .iter()
        .find(|fence| fence.lock_id == lock_id && fence.inputs == inputs)
    {
        if permanent {
            return Err(OwnedTransferError::VersionFenced);
        }
        if !fastpay_replay_owner_matches(
            ledger,
            existing,
            fastpay_signed_order_owner(&request.signed_order),
        ) {
            return Err(OwnedTransferError::OwnerAuthFailed);
        }
        return Ok(existing.clone());
    }
    ensure_fastpay_inputs_unfenced(ledger, inputs)?;
    ensure_fastpay_obligation_capacity(
        ledger,
        &request.signed_order.recovery().lock_id,
        std::iter::empty(),
    )?;

    if let Some(selected) = fastpay_selected_reveal(ledger, &request.signed_order, true)? {
        let certificate = selected.certificate.clone();
        settle_fastpay_recovery_certificate(
            ledger, &certificate, context, current_height, permanent && compatibility.fastpay_fee_v1_active(certificate.recovery().valid_from_height),
        )?;
        return ledger
            .fastpay_version_fences
            .last()
            .cloned()
            .ok_or(OwnedTransferError::InvalidRecovery);
    }

    // A revealed certificate of another lock spending one of these inputs
    // must be confirmed by its own decision; this lock cannot cancel it.
    if reveals_overlap_inputs(ledger, inputs) {
        return Err(OwnedTransferError::InvalidRecovery);
    }
    match &request.signed_order {
        postfiat_types::FastPaySignedOrderV1::Transfer(value) => {
            validate_transfer_admission_for(
                ledger,
                value,
                context.expected_domain,
                context.committee_epoch,
                context.policy,
                value.order.recovery.expires_at_height,
                false,
                FastPayAuthorityUse::Cancel,
                context.profile_rules,
            )?;
        }
        postfiat_types::FastPaySignedOrderV1::Unwrap(value) => {
            validate_unwrap_admission_for(
                ledger,
                value,
                context.expected_domain,
                context.committee_epoch,
                context.policy,
                value.order.recovery.expires_at_height,
                false,
                FastPayAuthorityUse::Cancel,
                context.profile_rules,
            )?;
        }
    }
    verify_fastpay_cancel_attestations_v1(ledger, request, context.policy, current_height, permanent)?;
    let next_versions = next_fastpay_versions(inputs)?;
    let fence = postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.to_string(),
        operation: request.signed_order.operation(),
        origin: postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
        committee_epoch: request.signed_order.recovery().committee_epoch,
        registry_root: context.expected_domain.registry_id.clone(),
        lock_id: lock_id.to_string(),
        inputs: inputs.to_vec(),
        decision: postfiat_types::FastPayRecoveryDecisionV1::Cancelled,
        certificate: None,
        decided_at_height: current_height,
        next_versions,
    };
    fence
        .validate_shape()
        .map_err(|_| OwnedTransferError::InvalidRecovery)?;
    for (input, next) in inputs.iter().zip(&fence.next_versions) {
        let object = ledger
            .owned_objects
            .iter_mut()
            .find(|object| object.id == input.id && object.version == input.version)
            .ok_or(OwnedTransferError::UnknownInput)?;
        object.version = next.version;
    }
    ledger.fastpay_version_fences.push(fence.clone());
    Ok(fence)
}

/// What a validator checks before it signs a cancel attestation for
/// `signed_order` (the node adds the durable lock and the signature): the
/// order is well formed for its own committee, owner-signed, past its
/// validity window, and its inputs are still owned by the signer at those
/// versions. Only the owner can therefore lock their objects this way.
pub fn validate_fastpay_cancel_attestation_request_v1(
    ledger: &LedgerState,
    signed_order: &postfiat_types::FastPaySignedOrderV1,
    order_domain: &postfiat_types::OwnedCertificateDomain,
    order_committee_epoch: u64,
    policy: &postfiat_types::FastPayRecoveryPolicyV1,
    current_height: u64,
    profile_rules: postfiat_types::FastPayProfileRules,
) -> Result<(), OwnedTransferError> {
    if signed_order.inputs().is_empty()
        || signed_order.inputs().len()
            > profile_rules.input_limit(ledger.everyday_key_owners.is_some())
    {
        return Err(OwnedTransferError::ResourceLimitExceeded);
    }
    if current_height <= signed_order.recovery().expires_at_height {
        return Err(OwnedTransferError::NotYetValid);
    }
    eligible_fastpay_owner(
        ledger,
        fastpay_signed_order_owner(signed_order),
        signed_order.recovery(),
        FastPayAuthorityUse::Cancel,
        policy,
        current_height.saturating_add(1),
    )?;
    ensure_fastpay_inputs_unfenced(ledger, signed_order.inputs())?;
    match signed_order {
        postfiat_types::FastPaySignedOrderV1::Transfer(value) => validate_transfer_admission_for(
            ledger,
            value,
            order_domain,
            order_committee_epoch,
            policy,
            value.order.recovery.expires_at_height,
            false,
            FastPayAuthorityUse::Cancel,
            profile_rules,
        ),
        postfiat_types::FastPaySignedOrderV1::Unwrap(value) => validate_unwrap_admission_for(
            ledger,
            value,
            order_domain,
            order_committee_epoch,
            policy,
            value.order.recovery.expires_at_height,
            false,
            FastPayAuthorityUse::Cancel,
            profile_rules,
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastPayRecoveryGovernanceOutcomeV1 {
    Bootstrapped,
    CommitteeRotated,
    RetirementScheduled,
}

pub fn execute_fastpay_recovery_governance_update_v1(
    ledger: &mut LedgerState,
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
    finalized_height: u64,
) -> Result<FastPayRecoveryGovernanceOutcomeV1, String> {
    execute_fastpay_recovery_governance_update_with_rules_v1(
        ledger,
        bootstrap,
        finalized_height,
        false,
    )
}

/// [`execute_fastpay_recovery_governance_update_with_rules_v1`] with the
/// committee cap of `profile_rules` (the rules at `finalized_height`, the
/// install height); the function without them keeps the cap of 7.
pub fn execute_fastpay_recovery_governance_update_with_profile_rules_v1(
    ledger: &mut LedgerState,
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
    finalized_height: u64,
    committee_rules_v1_active: bool,
    profile_rules: postfiat_types::FastPayProfileRules,
) -> Result<FastPayRecoveryGovernanceOutcomeV1, String> {
    execute_fastpay_recovery_governance_at_cutover(
        ledger,
        bootstrap,
        finalized_height,
        committee_rules_v1_active,
        profile_rules,
        None,
    )
}

/// A predecessor ending at H-1 can no longer be followed contiguously once
/// the projection has set its successor aside. Only relax the start rule.
pub fn execute_fastpay_recovery_governance_at_cutover(
    ledger: &mut LedgerState,
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
    finalized_height: u64,
    committee_rules_v1_active: bool,
    profile_rules: postfiat_types::FastPayProfileRules,
    cutover: Option<u64>,
) -> Result<FastPayRecoveryGovernanceOutcomeV1, String> {
    let cap = profile_rules.committee_cap();
    if ledger.everyday_key_owners.is_some() && bootstrap.payload.committee.validators.len() > cap {
        return Err(format!(
            "FastPay committee exceeds the active validator cap of {cap}"
        ));
    }
    governance_update_after_cap(
        ledger,
        bootstrap,
        finalized_height,
        committee_rules_v1_active,
        cutover,
    )
}

/// Projection may leave an expired predecessor even without committee
/// rules v1. Use the lapse rule from the cutover block onward.
pub fn fastpay_next_committee_start_height_at_cutover(
    previous: &postfiat_types::FastPayRecoveryCommitteeV1,
    installing_height: u64,
    committee_rules_v1_active: bool,
    cutover: Option<u64>,
) -> Result<u64, String> {
    fastpay_next_committee_start_height_v1(
        previous,
        installing_height,
        committee_rules_v1_active || cutover.is_some_and(|h| installing_height >= h),
    )
}

/// The first height a rotation installed at `installing_height` may start:
/// one block after the previous epoch's last order height while that window
/// is open, and, with the committee rules v1 active, one block after the
/// installing block once the window has lapsed. Starting later than the
/// previous window's end keeps the epochs' order windows apart. That alone
/// does not stop two epochs certifying the same object version: an order's
/// validity can outlast its window, and a signer's input lock is keyed by the
/// committee's registry root, so an honest signer can vote under both epochs.
pub fn fastpay_next_committee_start_height_v1(
    previous: &postfiat_types::FastPayRecoveryCommitteeV1,
    installing_height: u64,
    committee_rules_v1_active: bool,
) -> Result<u64, String> {
    let next_height = previous
        .new_orders_through_height
        .checked_add(1)
        .ok_or_else(|| "FastPay committee admission height overflow".to_string())?;
    if committee_rules_v1_active && installing_height >= next_height {
        return installing_height
            .checked_add(1)
            .ok_or_else(|| "FastPay committee admission height overflow".to_string());
    }
    Ok(next_height)
}

/// Shortest order window the FastPay committee rules v1 accept.
pub const FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1: u64 = 1_000;
/// Longest order window the FastPay committee rules v1 accept. A window that
/// ends near the maximum height would keep any later epoch from starting.
pub const FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1: u64 = 1_000_000;

/// With the committee rules v1, an epoch's order window is between
/// `FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1` and
/// `FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1` blocks long, inclusive.
pub fn fastpay_committee_window_within_rules_v1(
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
) -> Result<(), String> {
    let window = committee
        .new_orders_through_height
        .checked_sub(committee.valid_from_height)
        .and_then(|blocks| blocks.checked_add(1))
        .ok_or_else(|| "FastPay committee order window is invalid".to_string())?;
    if !(FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1..=FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1)
        .contains(&window)
    {
        return Err(format!(
            "fastpay_committee_rules_v1: an order window of {window} blocks is outside \
             {FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1}..={FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1}"
        ));
    }
    Ok(())
}

/// `committee_rules_v1_active`: the governed FastPay committee rules v1 are in
/// force at `finalized_height`. Before them, behaviour is byte-identical to
/// `execute_fastpay_recovery_governance_update_v1`.
pub fn execute_fastpay_recovery_governance_update_with_rules_v1(
    ledger: &mut LedgerState,
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
    finalized_height: u64,
    committee_rules_v1_active: bool,
) -> Result<FastPayRecoveryGovernanceOutcomeV1, String> {
    audit_ledger_fixture!(
        ledger,
        "execute_fastpay_recovery_governance_update_with_rules_v1",
        execute_fastpay_recovery_governance_update_with_rules_v1(
            ledger,
            bootstrap,
            finalized_height,
            committee_rules_v1_active
        )
    );
    execute_fastpay_recovery_governance_update_with_profile_rules_v1(
        ledger,
        bootstrap,
        finalized_height,
        committee_rules_v1_active,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
}

fn governance_update_after_cap(
    ledger: &mut LedgerState,
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
    finalized_height: u64,
    committee_rules_v1_active: bool,
    cutover: Option<u64>,
) -> Result<FastPayRecoveryGovernanceOutcomeV1, String> {
    bootstrap.validate_payload_binding_with_profile(ledger.everyday_key_owners.is_some())?;
    let expected = if ledger.everyday_key_owners.is_some() {
        postfiat_types::validator_profile::ACTIVE
    } else {
        postfiat_crypto_provider::SignatureScheme::MlDsa65
    };
    if bootstrap.payload.committee.scheme()? != expected {
        return Err("FastPay committee suite differs from chain profile".into());
    }
    let next_policy = &bootstrap.payload.policy;
    if !next_policy.retired_schemes.is_empty() && ledger.everyday_key_owners.is_none() {
        return Err("suite retirement requires the root account profile".into());
    }
    if let Some(active) = &ledger.fastpay_recovery_policy {
        if active.retired_schemes != next_policy.retired_schemes {
            let mut expected = active.clone();
            expected
                .retired_schemes
                .clone_from(&next_policy.retired_schemes);
            if expected != *next_policy
                || Some(&bootstrap.payload.committee) != ledger.fastpay_recovery_committees.last()
                || active
                    .retired_schemes
                    .iter()
                    .any(|(s, h)| next_policy.retired_schemes.get(s) != Some(h))
                || next_policy
                    .retired_schemes
                    .iter()
                    .any(|(s, h)| !active.retired_schemes.contains_key(s) && *h <= finalized_height)
            {
                return Err("retirement must add a future permanent cutoff under the installed committee and policy".into());
            }
            ledger.fastpay_recovery_policy = Some(expected);
            return Ok(FastPayRecoveryGovernanceOutcomeV1::RetirementScheduled);
        }
    }
    let mut prospective = ledger.clone();
    let outcome = match (
        prospective.fastpay_recovery_policy.as_ref(),
        prospective.fastpay_recovery_committees.last(),
    ) {
        (None, None) => {
            if !prospective.fastpay_recovery_reveals.is_empty()
                || !prospective.fastpay_version_fences.is_empty()
                || bootstrap.payload.policy.activation_height
                    != bootstrap.payload.committee.valid_from_height
                || bootstrap.payload.policy.activation_height <= finalized_height
            {
                return Err("FastPay recovery bootstrap conflicts with existing state".to_string());
            }
            prospective.fastpay_recovery_policy = Some(bootstrap.payload.policy.clone());
            prospective
                .fastpay_recovery_committees
                .push(bootstrap.payload.committee.clone());
            FastPayRecoveryGovernanceOutcomeV1::Bootstrapped
        }
        (Some(active_policy), Some(previous)) => {
            if active_policy != &bootstrap.payload.policy {
                return Err(
                    "FastPay committee rotation cannot change the recovery policy".to_string(),
                );
            }
            previous.validate()?;
            let next_epoch = previous
                .committee_epoch
                .checked_add(1)
                .ok_or_else(|| "FastPay committee epoch overflow".to_string())?;
            let next_height = fastpay_next_committee_start_height_at_cutover(
                previous,
                finalized_height,
                committee_rules_v1_active,
                cutover,
            )?;
            let next = &bootstrap.payload.committee;
            if (previous.commitment_version()?
                == postfiat_types::FastPayRecoveryCommitmentVersion::V2
                && next.commitment_version()?
                    == postfiat_types::FastPayRecoveryCommitmentVersion::V1)
                || prospective.fastpay_recovery_committees.len()
                    >= postfiat_types::MAX_FASTPAY_RECOVERY_COMMITTEES
                || next.committee_epoch != next_epoch
                || next.valid_from_height != next_height
                || next.valid_from_height <= finalized_height
                || next.chain_id != previous.chain_id
                || next.genesis_hash != previous.genesis_hash
                || next.protocol_version != previous.protocol_version
                || prospective
                    .fastpay_recovery_committees
                    .iter()
                    .any(|existing| {
                        existing.committee_epoch == next.committee_epoch
                            || existing.registry_root == next.registry_root
                    })
            {
                return Err(
                    "FastPay committee rotation is not the next future non-overlapping epoch"
                        .to_string(),
                );
            }
            if committee_rules_v1_active {
                fastpay_committee_window_within_rules_v1(next)?;
            }
            prospective.fastpay_recovery_committees.push(next.clone());
            FastPayRecoveryGovernanceOutcomeV1::CommitteeRotated
        }
        _ => {
            return Err("FastPay recovery policy and committee state are inconsistent".to_string())
        }
    };
    // V1 bytes remain unchanged. A V2 installation over historically accepted
    // unencodable certificates fails atomically; never trim or rewrite history.
    if bootstrap.payload.committee.commitment_version()?
        == postfiat_types::FastPayRecoveryCommitmentVersion::V2
    {
        for reveal in &prospective.fastpay_recovery_reveals {
            reveal.state_commitment_bytes_for_version(
                postfiat_types::FastPayRecoveryCommitmentVersion::V2,
            )?;
        }
        for fence in &prospective.fastpay_version_fences {
            fence.state_commitment_bytes_for_version(
                postfiat_types::FastPayRecoveryCommitmentVersion::V2,
            )?;
        }
    }
    *ledger = prospective;
    Ok(outcome)
}

#[cfg(test)]
mod owned_transfer_recovery_tests {
    use super::*;
    use crate::fastlane_primary::execute_fastlane_primary_transaction;

    include!("fastpay_certificate_bound_tests.rs");

    fn recovery_validator_keys() -> Vec<(String, postfiat_crypto_provider::MlDsa65KeyPair)> {
        (0..4)
            .map(|index| {
                (
                    format!("validator-{index}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[50 + index as u8; 32]),
                )
            })
            .collect()
    }

    fn domain() -> postfiat_types::OwnedCertificateDomain {
        postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            "fastpay-v3-execution".to_string(),
            "11".repeat(48),
            3,
            7,
            90,
            110,
            recovery_validator_keys()
                .into_iter()
                .map(|(validator_id, keypair)| {
                    (
                        validator_id,
                        postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
                    )
                })
                .collect(),
        )
        .expect("execution recovery committee")
        .certificate_domain()
    }

    fn policy() -> postfiat_types::FastPayRecoveryPolicyV1 {
        postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 90,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
        }
    }

    fn signed_certificate(
        input_id: &str,
    ) -> (
        postfiat_types::OwnedTransferCertificateV3,
        Vec<(String, String)>,
    ) {
        signed_certificate_for_domain(input_id, domain())
    }

    fn signed_certificate_for_domain(
        input_id: &str,
        certificate_domain: postfiat_types::OwnedCertificateDomain,
    ) -> (
        postfiat_types::OwnedTransferCertificateV3,
        Vec<(String, String)>,
    ) {
        signed_certificate_with_window(input_id, certificate_domain, 7, 100)
    }

    /// Order valid from `valid_from` for 10 blocks, recovery closing 10 later.
    fn signed_certificate_with_window(
        input_id: &str,
        certificate_domain: postfiat_types::OwnedCertificateDomain,
        committee_epoch: u64,
        valid_from: u64,
    ) -> (
        postfiat_types::OwnedTransferCertificateV3,
        Vec<(String, String)>,
    ) {
        let owner = postfiat_crypto_provider::ml_dsa_65_keygen().expect("owner keygen");
        let owner_pubkey_hex = postfiat_crypto_provider::bytes_to_hex(&owner.public_key);
        let mut order = postfiat_types::OwnedTransferOrderV3 {
            domain: certificate_domain,
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch,
                lock_id: "00".repeat(48),
                valid_from_height: valid_from,
                expires_at_height: valid_from + 10,
                recovery_closes_at_height: valid_from + 20,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: input_id.to_string(),
                version: 1,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: owner_pubkey_hex.clone(),
                value: 99,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let signing_bytes = owned_transfer_v3_signing_bytes(&order);
        let owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &owner.private_key,
            &signing_bytes,
            OWNED_TRANSFER_CONTEXT_V3,
        )
        .expect("owner sign");
        let validators = recovery_validator_keys();
        let votes = validators
            .iter()
            .map(|(validator_id, keypair)| {
                let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &keypair.private_key,
                    &signing_bytes,
                    OWNED_TRANSFER_CONTEXT_V3,
                )
                .expect("validator sign");
                postfiat_types::OwnedTransferVote {
                    validator_id: validator_id.clone(),
                    signature_hex: postfiat_crypto_provider::bytes_to_hex(&signature),
                }
            })
            .collect();
        let public_keys = validators
            .iter()
            .map(|(validator_id, keypair)| {
                (
                    validator_id.clone(),
                    postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
                )
            })
            .collect();
        (
            postfiat_types::OwnedTransferCertificateV3 {
                order,
                owner_pubkey_hex,
                owner_signature_hex: postfiat_crypto_provider::bytes_to_hex(&owner_signature),
                votes,
            },
            public_keys,
        )
    }

    #[test]
    fn v3_certificate_applies_only_inside_window_with_exact_derived_lock() {
        let (certificate, validator_pks) = signed_certificate("input-v3");
        let expected_domain = domain();
        let recovery_policy = policy();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &expected_domain,
            committee_epoch: 7,
            policy: &recovery_policy,
            quorum: 3,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        let mut ledger = LedgerState::empty();
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: "input-v3".to_string(),
            version: 1,
            owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
            value: 100,
            asset: "PFT".to_string(),
        });
        let before = ledger.clone();
        assert_eq!(
            apply_owned_transfer_certificate_v3(&mut ledger, &certificate, context, 111,),
            Err(OwnedTransferError::Expired)
        );
        assert_eq!(ledger, before);

        let outcome = apply_owned_transfer_certificate_v3(&mut ledger, &certificate, context, 110)
            .expect("v3 certificate apply");
        assert_eq!(outcome.consumed, 1);
        assert_eq!(
            outcome
                .created
                .iter()
                .map(|object| object.value)
                .sum::<u64>(),
            99
        );
    }

    #[test]
    fn v3_direct_apply_is_identical_across_honest_validator_tip_heights() {
        let (certificate, validator_pks) = signed_certificate("input-v3-height-stable");
        let expected_domain = domain();
        let recovery_policy = policy();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &expected_domain,
            committee_epoch: 7,
            policy: &recovery_policy,
            quorum: 3,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        let mut early = LedgerState::empty();
        early.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: "input-v3-height-stable".to_string(),
            version: 1,
            owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
            value: 100,
            asset: "PFT".to_string(),
        });
        let mut late = early.clone();

        apply_owned_transfer_certificate_v3(&mut early, &certificate, context, 100)
            .expect("apply at first valid height");
        apply_owned_transfer_certificate_v3(&mut late, &certificate, context, 110)
            .expect("apply at last valid height");

        assert_eq!(
            early, late,
            "local arrival height must not enter replicated state"
        );
        assert_eq!(
            early.fastpay_version_fences[0].decided_at_height,
            certificate.order.recovery.valid_from_height,
            "direct confirmation uses the owner-signed reference height",
        );
    }

    #[test]
    fn v3_tampered_lock_duplicate_vote_and_foreign_epoch_do_not_mutate() {
        let (certificate, validator_pks) = signed_certificate("input-v3-negative");
        let ledger = LedgerState::empty();
        let signed = postfiat_types::SignedOwnedTransferOrderV3 {
            order: certificate.order.clone(),
            owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
            owner_signature_hex: certificate.owner_signature_hex.clone(),
        };
        let mut wrong_lock = signed.clone();
        wrong_lock.order.recovery.lock_id = "ff".repeat(48);
        assert_eq!(
            validate_owned_transfer_v3_admission(
                &ledger,
                &wrong_lock,
                &domain(),
                7,
                &policy(),
                105,
            ),
            Err(OwnedTransferError::InvalidRecovery)
        );

        let mut duplicate = certificate.clone();
        duplicate.votes[1] = duplicate.votes[0].clone();
        assert_eq!(
            verify_owned_transfer_certificate_v3(
                &duplicate,
                &validator_pks,
                &domain(),
                7,
                &policy(),
                105,
                3,
            ),
            Err(OwnedTransferError::InvalidRecovery)
        );
        assert_eq!(
            verify_owned_transfer_certificate_v3(
                &certificate,
                &validator_pks,
                &domain(),
                8,
                &policy(),
                105,
                3,
            ),
            Err(OwnedTransferError::InvalidRecovery)
        );
    }

    #[test]
    fn v3_certificate_digest_is_vote_order_independent_and_duplicate_fail_closed() {
        let (certificate, _) = signed_certificate("input-v3-digest");
        let digest = fastpay_transfer_certificate_digest_v3(&certificate).expect("digest");
        let mut reordered = certificate.clone();
        reordered.votes.reverse();
        assert_eq!(
            fastpay_transfer_certificate_digest_v3(&reordered).expect("reordered digest"),
            digest
        );
        reordered.votes[1] = reordered.votes[0].clone();
        assert_eq!(
            fastpay_transfer_certificate_digest_v3(&reordered),
            Err(OwnedTransferError::InvalidRecovery)
        );
    }

    fn ledger_with_input(certificate: &postfiat_types::OwnedTransferCertificateV3) -> LedgerState {
        let mut ledger = LedgerState::empty();
        ledger.fastpay_recovery_policy = Some(policy());
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: certificate.order.inputs[0].id.clone(),
            version: certificate.order.inputs[0].version,
            owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
            value: 100,
            asset: "PFT".to_string(),
        });
        ledger
    }

    fn recovery_request(
        certificate: &postfiat_types::OwnedTransferCertificateV3,
        height: u64,
    ) -> postfiat_types::FastPayRecoveryDecisionRequestV1 {
        postfiat_types::FastPayRecoveryDecisionRequestV1 {
            schema: postfiat_types::FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string(),
            submitted_at_height: height,
            signed_order: postfiat_types::FastPaySignedOrderV1::Transfer(
                postfiat_types::SignedOwnedTransferOrderV3 {
                    order: certificate.order.clone(),
                    owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
                    owner_signature_hex: certificate.owner_signature_hex.clone(),
                },
            ),
            cancel_attestations: Vec::new(),
        }
    }

    #[test]
    fn abandoned_lock_cancels_at_boundary_and_delayed_certificate_is_fenced() {
        let (certificate, validator_pks) = signed_certificate("input-v3-cancel");
        let expected_domain = domain();
        let recovery_policy = policy();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &expected_domain,
            committee_epoch: 7,
            policy: &recovery_policy,
            quorum: 3,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        let mut ledger = ledger_with_input(&certificate);
        let request = recovery_request(&certificate, 120);
        let fence = execute_fastpay_recovery_decision_v1(&mut ledger, &request, context, 120)
            .expect("cancel abandoned lock");
        assert_eq!(
            fence.decision,
            postfiat_types::FastPayRecoveryDecisionV1::Cancelled
        );
        let advanced = ledger
            .owned_objects
            .iter()
            .find(|object| object.id == "input-v3-cancel")
            .expect("advanced object");
        assert_eq!((advanced.version, advanced.value), (2, 100));
        assert_eq!(
            apply_owned_transfer_certificate_v3(&mut ledger, &certificate, context, 110,),
            Err(OwnedTransferError::VersionFenced)
        );
        assert_eq!(ledger.owned_objects[0].value, 100);
    }

    #[test]
    fn fastpay_pricing_duplicate_before_crypto() {
        use postfiat_types::{FastPayCertificateV1::Transfer, FastPayProfileRules};
        let (cert, keys) = signed_certificate("priced");
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &cert.order.domain,
            committee_epoch: 7,
            policy: &policy(),
            quorum: 3,
            strict_votes: false,
            profile_rules: FastPayProfileRules::LEGACY,
        };
        for record in [
            record_fastpay_recovery_reveal_v1_with_pricing,
            record_fastpay_recovery_reveal_v2_with_pricing,
        ] {
            let mut ledger = ledger_with_input(&cert);
            let mut a = cert.clone();
            a.votes.pop();
            let reveal = record(&mut ledger, Transfer(a.clone()), context, 111, false).unwrap();
            assert_eq!(
                record(&mut ledger, Transfer(a.clone()), context, 111, false).unwrap(),
                reveal
            );
            for different in [false, true] {
                let mut b = cert.clone();
                b.votes.remove(if different { 0 } else { 3 });
                if different {
                    let mut historical = ledger.clone();
                    let prior =
                        record(&mut historical, Transfer(b.clone()), context, 111, false).unwrap();
                    assert_eq!(prior.order_digest, reveal.order_digest);
                }
                assert_eq!(
                    record(&mut ledger, Transfer(b.clone()), context, 111, true),
                    Err(OwnedTransferError::InvalidRecovery)
                );
                b.owner_signature_hex.clear();
                b.votes[0].signature_hex.clear();
                assert_eq!(
                    record(&mut ledger, Transfer(b.clone()), context, 111, true),
                    Err(OwnedTransferError::InvalidRecovery)
                );
                assert!(record(&mut ledger, Transfer(b), context, 111, false).is_err());
                assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
            }
        }
    }

    fn pricing_fixture() -> (
        LedgerState,
        postfiat_types::OwnedTransferCertificateV3,
        Vec<(String, String)>,
    ) {
        use postfiat_types::FastPayRecoveryCommitteeV1;
        let (cert, keys) = signed_certificate("branch");
        let mut ledger = ledger_with_input(&cert);
        let cm = FastPayRecoveryCommitteeV1::from_public_keys(
            "fastpay-v3-execution".into(),
            "11".repeat(48),
            3,
            7,
            90,
            110,
            keys.clone(),
        )
        .unwrap();
        ledger.fastpay_recovery_committees.push(cm);
        ledger.fastpay_recovery_policy = Some(policy());
        (ledger, cert, keys)
    }

    fn pricing_branch<'a>(
        ledger: &'a LedgerState,
        cert: &postfiat_types::OwnedTransferCertificateV3,
        height: u64,
        v2: bool,
    ) -> Result<FastPayDecisionBranch<'a>, OwnedTransferError> {
        resolve_fastpay_decision_branch(
            ledger,
            &recovery_request(cert, height),
            height,
            postfiat_types::FastPayProfileRules::LEGACY,
            v2,
        )
    }

    #[test]
    fn fastpay_pricing_cancel_rotation() {
        use postfiat_types::FastPayRecoveryCommitteeV1;
        let (ledger, cert, keys) = pricing_fixture();
        let cancel_epoch =
            |ledger: &LedgerState, height, v2| match pricing_branch(ledger, &cert, height, v2)? {
                FastPayDecisionBranch::Cancel { cancel_committee } => {
                    Ok(cancel_committee.map(|cm| cm.committee_epoch))
                }
                other => panic!("expected cancellation, got {other:?}"),
            };
        assert_eq!(cancel_epoch(&ledger, 120, false), Ok(None));
        assert_eq!(cancel_epoch(&ledger, 120, true), Ok(Some(7)));
        assert_eq!(cancel_epoch(&ledger, 151, true), Ok(None));
        let mut root = ledger.clone();
        root.everyday_key_owners = Some(Default::default());
        assert_eq!(cancel_epoch(&root, 151, true), Ok(Some(7)));
        let mut two = ledger.clone();
        two.fastpay_recovery_committees.push(
            FastPayRecoveryCommitteeV1::from_public_keys(
                "fastpay-v3-execution".into(),
                "11".repeat(48),
                3,
                8,
                111,
                130,
                keys,
            )
            .unwrap(),
        );
        assert_eq!(
            cancel_epoch(&two, 120, true),
            Err(OwnedTransferError::NotYetValid)
        );
        assert_eq!(cancel_epoch(&two, 151, true), Ok(Some(8)));
    }

    #[test]
    fn fastpay_pricing_retained_order_selection() {
        use postfiat_types::{FastPayCertificateV1::Transfer, FastPayProfileRules};
        let (mut ledger, cert, keys) = pricing_fixture();
        let retained_votes =
            |ledger: &LedgerState, v2| match pricing_branch(ledger, &cert, 120, v2)? {
                FastPayDecisionBranch::Confirm { certificate, .. } => Ok(certificate.vote_count()),
                other => panic!("expected confirmation, got {other:?}"),
            };
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &cert.order.domain,
            committee_epoch: 7,
            policy: &policy(),
            quorum: 3,
            strict_votes: false,
            profile_rules: FastPayProfileRules::LEGACY,
        };
        let mut first =
            record_fastpay_recovery_reveal_v2(&mut ledger, Transfer(cert.clone()), context, 111)
                .unwrap();
        assert_eq!(retained_votes(&ledger, true), Ok(4));
        let mut conflict = ledger.clone();
        first.order_digest = "00".repeat(48);
        conflict.fastpay_recovery_reveals.push(first);
        assert_eq!(
            retained_votes(&conflict, true),
            Err(OwnedTransferError::InvalidRecovery)
        );
        let mut sorted = ledger.clone();
        let mut second = sorted.fastpay_recovery_reveals[0].clone();
        second.certificate_digest = "00".repeat(48);
        if let Transfer(c) = &mut second.certificate {
            c.votes.pop();
        }
        sorted.fastpay_recovery_reveals.push(second);
        assert_eq!(retained_votes(&sorted, true), Ok(3));
        assert_eq!(
            retained_votes(&sorted, false),
            Err(OwnedTransferError::InvalidRecovery)
        );
    }

    #[test]
    fn fastpay_pricing_branch_counts() {
        use postfiat_types::{FastPayCertificateV1::Transfer, FastPayProfileRules};
        use FastPayDecisionBranch::*;
        let (mut ledger, cert, keys) = pricing_fixture();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &cert.order.domain,
            committee_epoch: 7,
            policy: &policy(),
            quorum: 3,
            strict_votes: false,
            profile_rules: FastPayProfileRules::LEGACY,
        };
        let request = recovery_request(&cert, 120);
        // Only a confirmation consumes retained votes. An exact projected
        // fence must select the same replay branch as the committed fence.
        let counts = |ledger: &LedgerState, effects: &[postfiat_types::FastPayVersionFenceV1]| {
            match resolve_fastpay_decision_branch_with_effects(
                ledger,
                &request,
                120,
                FastPayProfileRules::LEGACY,
                true,
                effects,
            )
            .unwrap()
            {
                Cancel { cancel_committee } => (0, cancel_committee.unwrap().quorum, false),
                Confirm { certificate, .. } => (certificate.vote_count(), 0, false),
                Replay { .. } => (0, 0, true),
            }
        };
        assert_eq!(counts(&ledger, &[]), (0, 3, false));
        record_fastpay_recovery_reveal_v2(&mut ledger, Transfer(cert.clone()), context, 111)
            .unwrap();
        assert_eq!(counts(&ledger, &[]), (4, 0, false));
        let parent = ledger.clone();
        execute_fastpay_recovery_decision_v1(&mut ledger, &request, context, 120).unwrap();
        assert_eq!(
            counts(&parent, &ledger.fastpay_version_fences),
            (0, 0, true)
        );
        assert_eq!(counts(&ledger, &[]), (0, 0, true));
    }

    #[test]
    fn complete_certificate_reveal_confirms_after_expiry_and_conserves() {
        let (certificate, validator_pks) = signed_certificate("input-v3-recover-confirm");
        let expected_domain = domain();
        let recovery_policy = policy();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &expected_domain,
            committee_epoch: 7,
            policy: &recovery_policy,
            quorum: 3,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        let mut ledger = ledger_with_input(&certificate);
        let reveal = record_fastpay_recovery_reveal_v1(
            &mut ledger,
            postfiat_types::FastPayCertificateV1::Transfer(certificate.clone()),
            context,
            111,
        )
        .expect("record full certificate reveal");
        assert_eq!(reveal.lock_id, certificate.order.recovery.lock_id);
        assert_eq!(ledger.owned_objects[0].value, 100);

        let request = recovery_request(&certificate, 120);
        let fence = execute_fastpay_recovery_decision_v1(&mut ledger, &request, context, 120)
            .expect("confirm revealed certificate");
        assert!(matches!(
            fence.decision,
            postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }
        ));
        assert!(ledger
            .owned_objects
            .iter()
            .all(|object| object.id != "input-v3-recover-confirm"));
        assert_eq!(
            ledger
                .owned_objects
                .iter()
                .map(|object| object.value)
                .sum::<u64>(),
            99
        );
        assert_eq!(ledger.fastpay_version_fences.len(), 1);
    }

    #[test]
    fn conflicting_recovery_certificates_halt_without_mutation() {
        let (certificate, validator_pks) = signed_certificate("input-v3-conflict");
        let expected_domain = domain();
        let recovery_policy = policy();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &expected_domain,
            committee_epoch: 7,
            policy: &recovery_policy,
            quorum: 3,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        let mut ledger = ledger_with_input(&certificate);
        let reveal = record_fastpay_recovery_reveal_v1(
            &mut ledger,
            postfiat_types::FastPayCertificateV1::Transfer(certificate.clone()),
            context,
            111,
        )
        .expect("first reveal");
        let mut conflicting = reveal;
        conflicting.certificate_digest = "ee".repeat(48);
        ledger.fastpay_recovery_reveals.push(conflicting);
        let before = ledger.clone();
        assert_eq!(
            execute_fastpay_recovery_decision_v1(
                &mut ledger,
                &recovery_request(&certificate, 120),
                context,
                120,
            ),
            Err(OwnedTransferError::InvalidRecovery)
        );
        assert_eq!(ledger, before);
    }

    fn recovery_governance_update(
        policy: postfiat_types::FastPayRecoveryPolicyV1,
        committee: postfiat_types::FastPayRecoveryCommitteeV1,
    ) -> postfiat_types::FastPayRecoveryGovernanceBootstrapV1 {
        let payload = postfiat_types::FastPayRecoveryGovernancePayloadV1 { policy, committee };
        let validator_ids = payload
            .committee
            .validators
            .iter()
            .map(|validator| validator.validator_id.clone())
            .collect::<Vec<_>>();
        let payload_id = payload
            .payload_id()
            .expect("recovery governance payload ID");
        postfiat_types::FastPayRecoveryGovernanceBootstrapV1 {
            amendment: postfiat_types::GovernanceAmendment {
                amendment_id: format!("fastpay-recovery-{payload_id}"),
                chain_id: payload.committee.chain_id.clone(),
                genesis_hash: payload.committee.genesis_hash.clone(),
                protocol_version: payload.committee.protocol_version,
                instance_id: "fastpay-recovery-test".to_string(),
                proposal_id: format!("proposal-{payload_id}"),
                certificate_id: format!("certificate-{payload_id}"),
                proposer: validator_ids[0].clone(),
                validators: validator_ids.clone(),
                quorum: payload.committee.quorum,
                kind: format!(
                    "{}{}",
                    postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
                    payload_id
                ),
                value: postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1,
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
                support: validator_ids,
                votes: Vec::new(),
                signed_authorizations: Vec::new(),
            },
            payload,
        }
    }

    #[test]
    fn governed_committee_rotation_preserves_old_recovery_and_fences_overlap() {
        let policy = policy();
        let validators = recovery_validator_keys()
            .into_iter()
            .map(|(validator_id, keypair)| {
                (
                    validator_id,
                    postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
                )
            })
            .collect::<Vec<_>>();
        let mut first = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            domain().chain_id,
            domain().genesis_hash,
            domain().protocol_version,
            7,
            90,
            110,
            validators.clone(),
        )
        .expect("first recovery committee");
        first.schema = postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1.to_string();
        first.registry_root = first.computed_root().unwrap();
        let second = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            first.chain_id.clone(),
            first.genesis_hash.clone(),
            first.protocol_version,
            8,
            111,
            140,
            validators.clone(),
        )
        .expect("second recovery committee");
        let mut ledger = LedgerState::empty();
        assert_eq!(
            execute_fastpay_recovery_governance_update_v1(
                &mut ledger,
                &recovery_governance_update(policy.clone(), first.clone()),
                80,
            ),
            Ok(FastPayRecoveryGovernanceOutcomeV1::Bootstrapped)
        );
        assert_eq!(
            execute_fastpay_recovery_governance_update_v1(
                &mut ledger,
                &recovery_governance_update(policy.clone(), second.clone()),
                100,
            ),
            Ok(FastPayRecoveryGovernanceOutcomeV1::CommitteeRotated)
        );
        assert_eq!(ledger.fastpay_recovery_policy, Some(policy.clone()));
        assert_eq!(
            ledger.fastpay_recovery_committees,
            vec![first.clone(), second]
        );

        let (old_certificate, _) = signed_certificate_for_domain(
            "old-committee-recovery-input",
            first.certificate_domain(),
        );
        let mut downgraded = ledger.fastpay_recovery_committees.last().unwrap().clone();
        downgraded.committee_epoch += 1;
        downgraded.valid_from_height = 141;
        downgraded.new_orders_through_height = 160;
        downgraded.schema = postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1.to_string();
        downgraded.registry_root = downgraded.computed_root().unwrap();
        let before_downgrade = ledger.clone();
        assert!(execute_fastpay_recovery_governance_update_v1(
            &mut ledger,
            &recovery_governance_update(policy.clone(), downgraded),
            100,
        )
        .is_err());
        assert_eq!(ledger, before_downgrade, "downgrade must reject atomically");
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: old_certificate.order.inputs[0].id.clone(),
            version: old_certificate.order.inputs[0].version,
            owner_pubkey_hex: old_certificate.owner_pubkey_hex.clone(),
            value: 100,
            asset: "PFT".to_string(),
        });
        let old_recovery = postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: recovery_request(&old_certificate, 120),
            },
        };
        let receipt = execute_fastlane_primary_transaction(&mut ledger, &old_recovery, 120);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_cancelled");
        assert_eq!(
            ledger
                .owned_objects
                .iter()
                .find(|object| object.id == "old-committee-recovery-input")
                .expect("old committee input survives cancellation")
                .version,
            2
        );

        let overlapping = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            first.chain_id,
            first.genesis_hash,
            first.protocol_version,
            9,
            140,
            160,
            validators,
        )
        .expect("overlapping recovery committee");
        let before = ledger.clone();
        assert!(execute_fastpay_recovery_governance_update_v1(
            &mut ledger,
            &recovery_governance_update(policy, overlapping),
            120,
        )
        .is_err());
        assert_eq!(ledger, before);
    }

    /// Release-day FastPay rotation: epoch 1 accepts new orders through a
    /// height far above the tip (10000 on the live chain). The epoch-2 record
    /// installed far below it activates exactly at 10001; a payment under
    /// epoch 2 is refused at 10000 and accepted at 10001.
    #[test]
    fn fastpay_epoch_two_installed_far_below_deadline_activates_at_previous_end_plus_one() {
        let policy = policy();
        let validators = recovery_validator_keys()
            .into_iter()
            .map(|(validator_id, keypair)| {
                (
                    validator_id,
                    postfiat_crypto_provider::bytes_to_hex(&keypair.public_key),
                )
            })
            .collect::<Vec<_>>();
        let committee = |epoch, from, through| {
            postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
                domain().chain_id,
                domain().genesis_hash,
                domain().protocol_version,
                epoch,
                from,
                through,
                validators.clone(),
            )
            .expect("recovery committee")
        };
        let epoch1 = committee(1, 90, 10_000);
        let epoch2 = committee(2, 10_001, 20_000);
        let mut ledger = LedgerState::empty();
        assert_eq!(
            execute_fastpay_recovery_governance_update_v1(
                &mut ledger,
                &recovery_governance_update(policy.clone(), epoch1.clone()),
                80,
            ),
            Ok(FastPayRecoveryGovernanceOutcomeV1::Bootstrapped)
        );
        // Only previous end + 1 is accepted, and the install is far below it.
        for valid_from in [10_000, 10_002] {
            let before = ledger.clone();
            assert!(execute_fastpay_recovery_governance_update_v1(
                &mut ledger,
                &recovery_governance_update(
                    policy.clone(),
                    committee(2, valid_from, valid_from + 9_999)
                ),
                100,
            )
            .is_err());
            assert_eq!(ledger, before);
        }
        assert_eq!(
            execute_fastpay_recovery_governance_update_v1(
                &mut ledger,
                &recovery_governance_update(policy.clone(), epoch2.clone()),
                100,
            ),
            Ok(FastPayRecoveryGovernanceOutcomeV1::CommitteeRotated)
        );
        let admitting = |height: u64| {
            ledger
                .fastpay_recovery_committees
                .iter()
                .filter(|c| c.valid_from_height <= height && height <= c.new_orders_through_height)
                .map(|c| c.committee_epoch)
                .collect::<Vec<_>>()
        };
        assert_eq!(admitting(100), vec![1]);
        assert_eq!(admitting(10_000), vec![1]);
        assert_eq!(admitting(10_001), vec![2]);

        let epoch2_domain = epoch2.certificate_domain();
        let (certificate, validator_pks) =
            signed_certificate_with_window("epoch2-input", epoch2_domain.clone(), 2, 10_001);
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &validator_pks,
            expected_domain: &epoch2_domain,
            committee_epoch: 2,
            policy: &policy,
            quorum: epoch2.quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: "epoch2-input".to_string(),
            version: 1,
            owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
            value: 100,
            asset: "PFT".to_string(),
        });
        let signed = postfiat_types::SignedOwnedTransferOrderV3 {
            order: certificate.order.clone(),
            owner_pubkey_hex: certificate.owner_pubkey_hex.clone(),
            owner_signature_hex: certificate.owner_signature_hex.clone(),
        };
        // One block earlier: refused by admission and by apply, ledger unchanged.
        assert_eq!(
            validate_owned_transfer_v3_admission(
                &ledger,
                &signed,
                &epoch2_domain,
                2,
                &policy,
                10_000
            ),
            Err(OwnedTransferError::NotYetValid)
        );
        let before = ledger.clone();
        assert_eq!(
            apply_owned_transfer_certificate_v3(&mut ledger, &certificate, context, 10_000),
            Err(OwnedTransferError::NotYetValid)
        );
        assert_eq!(ledger, before);
        // An epoch-2 order dated 10000 is outside epoch 2's admission window,
        // and an epoch-1 order dated 10001 is past epoch 1's.
        let (early, _) =
            signed_certificate_with_window("early-input", epoch2_domain.clone(), 2, 10_000);
        let (late, _) =
            signed_certificate_with_window("late-input", epoch1.certificate_domain(), 1, 10_001);
        for (certificate, committee) in [(&early, &epoch2), (&late, &epoch1)] {
            let recovery = &certificate.order.recovery;
            assert_eq!(recovery.committee_epoch, committee.committee_epoch);
            let reveal = postfiat_types::FastLanePrimaryTransactionV1 {
                operation: postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                    request: recovery_request(certificate, recovery.recovery_closes_at_height),
                },
            };
            let mut scratch = ledger.clone();
            let receipt = execute_fastlane_primary_transaction(
                &mut scratch,
                &reveal,
                recovery.recovery_closes_at_height,
            );
            assert!(!receipt.accepted, "{receipt:?}");
            assert_eq!(
                receipt.message,
                "FastPay order is outside its committee domain or admission window"
            );
            assert_eq!(scratch, ledger);
        }
        // Exactly previous end + 1: admitted and applied.
        validate_owned_transfer_v3_admission(&ledger, &signed, &epoch2_domain, 2, &policy, 10_001)
            .expect("admitted at 10001");
        let outcome =
            apply_owned_transfer_certificate_v3(&mut ledger, &certificate, context, 10_001)
                .expect("epoch-2 payment applies at 10001");
        assert_eq!(outcome.consumed, 1);
    }

    #[test]
    fn fence_status_context_and_encoding_are_distinct_from_every_fastpay_message() {
        use postfiat_types::{
            FASTLANE_CHECKPOINT_CONTEXT_V1, FASTLANE_DEPOSIT_CONTEXT_V1, FASTLANE_EXIT_CONTEXT_V1,
            FASTLANE_EXIT_VOTE_CONTEXT_V1, FASTPAY_FENCE_STATUS_CONTEXT_V2,
            FASTPAY_FENCE_STATUS_SIGNING_TAG_V2, FASTSWAP_INTENT_CONTEXT_V1,
            FASTSWAP_VOTE_CONTEXT_V1, OWNED_DEPOSIT_CONTEXT_V1,
        };
        // Every ML-DSA context a FastPay or owned-object message is signed
        // under: v1 prototype orders, v2 and v3 votes and owner signatures
        // (a certificate is a set of these votes), apply acknowledgements,
        // deposits and the FastSwap/FastLane messages beside them.
        let existing: [&[u8]; 13] = [
            b"postfiat-l1-v2/owned-transfer/v1",
            OWNED_TRANSFER_CONTEXT,
            OWNED_UNWRAP_CONTEXT,
            OWNED_TRANSFER_CONTEXT_V3,
            OWNED_UNWRAP_CONTEXT_V3,
            FASTPAY_APPLY_ACK_CONTEXT_V1,
            OWNED_DEPOSIT_CONTEXT_V1,
            FASTSWAP_INTENT_CONTEXT_V1,
            FASTSWAP_VOTE_CONTEXT_V1,
            FASTLANE_DEPOSIT_CONTEXT_V1,
            FASTLANE_CHECKPOINT_CONTEXT_V1,
            FASTLANE_EXIT_CONTEXT_V1,
            FASTLANE_EXIT_VOTE_CONTEXT_V1,
        ];
        for context in existing {
            assert_ne!(context, FASTPAY_FENCE_STATUS_CONTEXT_V2);
            assert!(!context.starts_with(FASTPAY_FENCE_STATUS_CONTEXT_V2));
            assert!(!FASTPAY_FENCE_STATUS_CONTEXT_V2.starts_with(context));
        }
        // The signed bytes' leading tags: none is a prefix of another, so no
        // encoding can be parsed as the fence status or the reverse.
        let tags: [&[u8]; 4] = [
            b"postfiat.owned-transfer.v3\0",
            b"postfiat.owned-unwrap.v3\0",
            b"postfiat.fastpay.apply-ack.v1\0",
            FASTPAY_FENCE_STATUS_SIGNING_TAG_V2,
        ];
        for (index, left) in tags.iter().enumerate() {
            for right in &tags[index + 1..] {
                assert!(!left.starts_with(right) && !right.starts_with(left));
            }
        }
    }

    #[test]
    fn fence_status_quorum_verifies_real_ml_dsa_signatures_under_its_context() {
        let keys = recovery_validator_keys();
        let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            "fence-status-ml-dsa".into(),
            "11".repeat(48),
            1,
            1,
            1,
            100,
            keys.iter()
                .map(|(id, key)| {
                    (
                        id.clone(),
                        postfiat_crypto_provider::bytes_to_hex(&key.public_key),
                    )
                })
                .collect(),
        )
        .unwrap();
        let lock_id = "22".repeat(48);
        let sign = |index: usize, context: &[u8]| {
            let mut status = postfiat_types::FastPayFenceStatusV2 {
                schema: postfiat_types::FASTPAY_FENCE_STATUS_SCHEMA_V2.into(),
                chain_id: committee.chain_id.clone(),
                genesis_hash: committee.genesis_hash.clone(),
                protocol_version: 1,
                committee_epoch: 1,
                registry_root: committee.registry_root.clone(),
                lock_id: lock_id.clone(),
                decision: Some(postfiat_types::FastPayRecoveryDecisionV1::Cancelled),
                operation: Some(postfiat_types::FastPayOperationKindV1::Unwrap),
                fence_digest: Some("33".repeat(48)),
                anchored_at_or_before_height: Some(4),
                observed_height: 4 + index as u64,
                validator_id: keys[index].0.clone(),
                signature_hex: String::new(),
            };
            status.signature_hex = postfiat_crypto_provider::bytes_to_hex(
                &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &keys[index].1.private_key,
                    &status.signing_bytes().unwrap(),
                    context,
                )
                .unwrap(),
            );
            status
        };
        let statuses = (0..3)
            .map(|index| sign(index, postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2))
            .collect::<Vec<_>>();
        assert_eq!(committee.quorum, 3);
        let accepted = verify_fastpay_fence_status_quorum_ml_dsa_v2(
            &statuses,
            &committee,
            &committee.registry_root,
            &lock_id,
        )
        .unwrap();
        assert_eq!(accepted.anchored_at_or_before_height, Some(4));
        assert!(verify_fastpay_fence_status_v2(
            &statuses[0],
            &committee.validators[0].public_key_hex
        ));
        let mut altered = statuses.clone();
        altered[1].anchored_at_or_before_height = Some(3);
        altered[1].observed_height = 5;
        // A badly signed status counts for nothing and is reported.
        assert_eq!(
            verify_fastpay_fence_status_quorum_ml_dsa_v2(
                &altered,
                &committee,
                &committee.registry_root,
                &lock_id
            ),
            Err(postfiat_types::FastPayFenceStatusRefusalV2::BelowQuorum {
                agreeing: 2,
                quorum: 3
            })
        );
        let mut beside = statuses.clone();
        beside.push(altered[1].clone());
        let reported = verify_fastpay_fence_status_quorum_ml_dsa_v2(
            &beside,
            &committee,
            &committee.registry_root,
            &lock_id,
        )
        .unwrap();
        assert_eq!(
            reported.invalid[0].reason,
            postfiat_types::FastPayFenceStatusFaultV2::BadSignature
        );
        // The same bytes signed under another FastPay context do not count.
        let mut cross = statuses;
        cross[2] = sign(2, FASTPAY_APPLY_ACK_CONTEXT_V1);
        assert_eq!(
            verify_fastpay_fence_status_quorum_ml_dsa_v2(
                &cross,
                &committee,
                &committee.registry_root,
                &lock_id
            ),
            Err(postfiat_types::FastPayFenceStatusRefusalV2::BelowQuorum {
                agreeing: 2,
                quorum: 3
            })
        );
    }

    /// Six members with real ML-DSA-65 keys (quorum five) and a signer for
    /// their fence statuses on lock `22..`.
    fn ml_dsa_fence_committee() -> (
        postfiat_types::FastPayRecoveryCommitteeV1,
        impl Fn(usize, Option<u64>, u64) -> postfiat_types::FastPayFenceStatusV2,
    ) {
        let keys = (0..6)
            .map(|index| {
                (
                    format!("validator-{index}"),
                    postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[70 + index as u8; 32]),
                )
            })
            .collect::<Vec<_>>();
        let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            "fence-status-ml-dsa".into(),
            "11".repeat(48),
            1,
            1,
            1,
            100,
            keys.iter()
                .map(|(id, key)| {
                    (
                        id.clone(),
                        postfiat_crypto_provider::bytes_to_hex(&key.public_key),
                    )
                })
                .collect(),
        )
        .unwrap();
        assert_eq!(committee.quorum, 5);
        let lock_id = "22".repeat(48);
        let signer = committee.clone();
        let sign = move |index: usize, bound: Option<u64>, observed: u64| {
            let terminal = bound.is_some();
            let mut status = postfiat_types::FastPayFenceStatusV2 {
                schema: postfiat_types::FASTPAY_FENCE_STATUS_SCHEMA_V2.into(),
                chain_id: signer.chain_id.clone(),
                genesis_hash: signer.genesis_hash.clone(),
                protocol_version: 1,
                committee_epoch: 1,
                registry_root: signer.registry_root.clone(),
                lock_id: lock_id.clone(),
                decision: terminal.then_some(postfiat_types::FastPayRecoveryDecisionV1::Cancelled),
                operation: terminal.then_some(postfiat_types::FastPayOperationKindV1::Unwrap),
                fence_digest: terminal.then(|| "33".repeat(48)),
                anchored_at_or_before_height: bound,
                observed_height: observed,
                validator_id: keys[index].0.clone(),
                signature_hex: String::new(),
            };
            status.signature_hex = postfiat_crypto_provider::bytes_to_hex(
                &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &keys[index].1.private_key,
                    &status.signing_bytes().unwrap(),
                    postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
                )
                .unwrap(),
            );
            status
        };
        (committee, sign)
    }

    #[test]
    fn fence_status_false_low_bound_cannot_turn_honest_history_into_a_veto() {
        // R3-N1 with real ML-DSA-65 signatures: six members, quorum five.
        // Members 0-4 said "not terminal" at 6, then terminal by 7; member 5
        // signs the same answer with a false bound 3.
        let (committee, sign) = ml_dsa_fence_committee();
        let lock_id = "22".repeat(48);
        let current = (0..5)
            .map(|index| sign(index, Some(7), 9))
            .collect::<Vec<_>>();
        let historical = (0..5).map(|index| sign(index, None, 6)).collect::<Vec<_>>();
        let liar = sign(5, Some(3), 9);
        let verify = |statuses: &[postfiat_types::FastPayFenceStatusV2]| {
            verify_fastpay_fence_status_quorum_ml_dsa_v2(
                statuses,
                &committee,
                &committee.registry_root,
                &lock_id,
            )
        };
        let forward = [current.clone(), historical.clone(), vec![liar.clone()]].concat();
        let reverse = forward.iter().rev().cloned().collect::<Vec<_>>();
        for statuses in [forward, reverse] {
            let accepted = verify(&statuses).expect("the valid terminal quorum stands");
            assert_eq!(accepted.signers.len(), 6);
            assert_eq!(accepted.anchored_at_or_before_height, Some(7));
            assert!(accepted.contradicting.is_empty());
            assert!(accepted.invalid.is_empty());
            assert_eq!(accepted.inconsistent_bounds, vec![liar.clone()]);
        }
        // Control: the true bound 7 lists nothing.
        let control =
            verify(&[current.clone(), historical, vec![sign(5, Some(7), 9)]].concat()).unwrap();
        assert!(control.contradicting.is_empty() && control.inconsistent_bounds.is_empty());
        // "Not terminal" at the quorum-supported bound is still a contradiction.
        let late = sign(5, None, 7);
        let accepted = verify(&[current, vec![late.clone()]].concat()).unwrap();
        assert_eq!(accepted.contradicting, vec![late]);
    }

    #[test]
    fn fence_status_false_high_observed_height_cannot_blame_honest_terminal_statuses() {
        // The other direction with real ML-DSA-65 signatures: members 0-4 said
        // "not terminal" at 6, members 0-3 then terminal by 10 (short of the
        // quorum); member 5 signs "not terminal" at a false height 20.
        let (committee, sign) = ml_dsa_fence_committee();
        let lock_id = "22".repeat(48);
        let historical = (0..5).map(|index| sign(index, None, 6)).collect::<Vec<_>>();
        let current = (0..4)
            .map(|index| sign(index, Some(10), 20))
            .collect::<Vec<_>>();
        let liar = sign(5, None, 20);
        let verify = |statuses: &[postfiat_types::FastPayFenceStatusV2]| {
            verify_fastpay_fence_status_quorum_ml_dsa_v2(
                statuses,
                &committee,
                &committee.registry_root,
                &lock_id,
            )
        };
        let forward = [historical.clone(), vec![liar.clone()], current.clone()].concat();
        let reverse = forward.iter().rev().cloned().collect::<Vec<_>>();
        for statuses in [forward, reverse] {
            let accepted = verify(&statuses).expect("the valid not-terminal quorum stands");
            assert_eq!(accepted.decision, None);
            assert_eq!(accepted.signers.len(), 6);
            assert!(accepted.contradicting.is_empty());
            assert!(accepted.invalid.is_empty());
            assert_eq!(accepted.inconsistent_bounds, vec![liar.clone()]);
        }
        // Control: the true height 6 lists nothing.
        let control =
            verify(&[historical.clone(), vec![sign(5, None, 6)], current.clone()].concat())
                .unwrap();
        assert!(control.contradicting.is_empty() && control.inconsistent_bounds.is_empty());
        // A terminal status at the quorum-supported height is still a
        // contradiction (three honest terminal statuses keep it short).
        let early = sign(5, Some(6), 20);
        let accepted =
            verify(&[historical, vec![early.clone()], current[..3].to_vec()].concat()).unwrap();
        assert_eq!(accepted.contradicting, vec![early]);
    }

    include!("fastpay_recovery_v2_tests.rs");
}
