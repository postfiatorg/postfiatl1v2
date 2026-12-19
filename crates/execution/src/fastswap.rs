use postfiat_crypto_provider::{
    address_from_public_key, hash_bytes, ml_dsa_65_verify_with_context,
};
use postfiat_types::{
    FastAssetAmountV1, FastAssetControlStateV1, FastAssetIdV1, FastAssetObjectV1, FastLaneStateV1,
    FastObjectIdV1, FastObjectKeyV1, FastObjectOriginV1, FastSwapCodecError, FastSwapDecisionV1,
    FastSwapEffectsV1, FastSwapIdV1, FastSwapIntentIdV1, FastSwapPartyV1, FastSwapPolicySnapshotV1,
    FastSwapQuoteRoundingV1, FastSwapReceiptV1, SignedFastSwapIntentV1, FASTSWAP_INTENT_CONTEXT_V1,
    FASTSWAP_MAX_OUTPUTS, FASTSWAP_ML_DSA_65,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastSwapErrorClass {
    ByzantineInput,
    Retryable,
    LocalFatal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FastSwapAdmissionError {
    Codec(FastSwapCodecError),
    DomainMismatch,
    PolicyMissing,
    PolicyMismatch,
    PolicyPaused,
    PolicyFenced,
    PolicyOutsideHeightWindow,
    PolicyRatioInvalid,
    AuthorizationMalformed(u8),
    AuthorizationInvalid(u8),
    OwnerAddressMismatch(u8),
    NotReciprocal,
    UnsupportedHolderPermit,
    HolderPermitRevoked,
    AssetGateRejected,
    InputMissing(FastObjectKeyV1),
    InputFrozen(FastObjectKeyV1),
    InputOwnerMismatch(FastObjectKeyV1),
    InputAssetMismatch(FastObjectKeyV1),
    DuplicateInput(FastObjectKeyV1),
    InputReserved(FastObjectKeyV1),
    AmountOverflow,
    AssetConservation,
    FeeConservation,
    OutputLimit,
    OutputCollision(FastObjectKeyV1),
}

impl FastSwapAdmissionError {
    pub fn class(&self) -> FastSwapErrorClass {
        match self {
            Self::InputReserved(_) => FastSwapErrorClass::Retryable,
            Self::OutputCollision(_) => FastSwapErrorClass::LocalFatal,
            _ => FastSwapErrorClass::ByzantineInput,
        }
    }
}

impl From<FastSwapCodecError> for FastSwapAdmissionError {
    fn from(value: FastSwapCodecError) -> Self {
        Self::Codec(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedFastSwapV1 {
    pub swap_id: FastSwapIdV1,
    pub intent_id: FastSwapIntentIdV1,
    pub effects: FastSwapEffectsV1,
}

/// Before voting, the certificates do not exist yet. At settlement both
/// certificates, including every carried vote, contribute to the exact split.
pub fn check_fastswap_fee(
    signed: &SignedFastSwapIntentV1,
    certificates: Option<(
        &postfiat_types::FastSwapCertificateV1,
        &postfiat_types::FastSwapCertificateV1,
    )>,
    height: u64,
    activation: Option<u64>,
) -> Result<(), FastSwapAdmissionError> {
    use crate::fee_schedule_v1::{minimum_fee_v1, TxFamily, TxMetrics};
    if activation.is_none_or(|a| a == 0 || height < a) {
        return Ok(());
    }
    let (bytes, votes) = match certificates {
        Some((lock, decision)) => (
            serde_json::to_vec(&(signed, lock, decision)),
            lock.votes
                .len()
                .checked_add(decision.votes.len())
                .ok_or(FastSwapAdmissionError::AmountOverflow)? as u64,
        ),
        None => (
            serde_json::to_vec(signed),
            2 * u64::from(signed.intent.domain.quorum),
        ),
    };
    let payload = bytes.map_err(|_| FastSwapAdmissionError::AmountOverflow)?;
    let floor = minimum_fee_v1(&TxMetrics {
        quorum_votes: votes,
        ..TxMetrics::new(TxFamily::FastSwapSettlement, payload.len() as u64)
    })
    .ok_or(FastSwapAdmissionError::AmountOverflow)?;
    let half = floor.div_ceil(2);
    if signed.intent.party_0.fee_burn_pft < half || signed.intent.party_1.fee_burn_pft < half {
        return Err(FastSwapAdmissionError::FeeConservation);
    }
    Ok(())
}

pub fn validate_fastswap_admission(
    state: &FastLaneStateV1,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
) -> Result<PreparedFastSwapV1, FastSwapAdmissionError> {
    validate_fastswap_admission_inner(state, None, signed, finalized_height, false, false)
}

/// Recomputes the effects of a FastSwap intent already decided by a quorum-signed
/// CONFIRM certificate: ignores `prepare_fences` (which only stop new preparation)
/// and skips live L1 asset-gate admission checks (which governed signing time).
pub fn validate_fastswap_certified_effects(
    state: &FastLaneStateV1,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
) -> Result<PreparedFastSwapV1, FastSwapAdmissionError> {
    validate_fastswap_admission_inner(state, None, signed, finalized_height, false, true)
}

/// Fast-lane intent admission with live L1 ledger enforcement (Train A Pillar 8 M1):
/// checks `ledger.revoked_fast_lane_holder_permits` and `asset_gate(...)` for every gated
/// asset leg at `finalized_height`.
pub fn validate_fastswap_admission_with_ledger(
    state: &FastLaneStateV1,
    ledger: &postfiat_types::LedgerState,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
) -> Result<PreparedFastSwapV1, FastSwapAdmissionError> {
    validate_fastswap_admission_inner(state, Some(ledger), signed, finalized_height, true, false)
}

pub fn validate_fastswap_admission_inner(
    state: &FastLaneStateV1,
    ledger: Option<&postfiat_types::LedgerState>,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
    enforce_asset_gate: bool,
    allow_fenced_certified: bool,
) -> Result<PreparedFastSwapV1, FastSwapAdmissionError> {
    let effective = if ledger.is_some_and(|l| l.everyday_key_owners.is_some()) {
        finalized_height
            .checked_add(1)
            .ok_or(FastSwapAdmissionError::DomainMismatch)?
    } else {
        finalized_height
    };
    validate_fastswap_at_height(
        state,
        ledger,
        signed,
        finalized_height,
        effective,
        enforce_asset_gate,
        allow_fenced_certified,
    )
}

pub fn validate_fastswap_at_height(
    state: &FastLaneStateV1,
    ledger: Option<&postfiat_types::LedgerState>,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
    first_effective_height: u64,
    enforce_asset_gate: bool,
    allow_fenced_certified: bool,
) -> Result<PreparedFastSwapV1, FastSwapAdmissionError> {
    signed.intent.validate_canonical_shape()?;
    if signed.intent.domain != state.committee {
        return Err(FastSwapAdmissionError::DomainMismatch);
    }
    let policy = state
        .policy_snapshots
        .get(&signed.intent.policy_hash)
        .ok_or(FastSwapAdmissionError::PolicyMissing)?;
    if !allow_fenced_certified && state.prepare_fences.contains_key(&policy.policy_epoch) {
        return Err(FastSwapAdmissionError::PolicyFenced);
    }
    validate_policy(policy, signed, finalized_height)?;
    validate_asset_rules(state, ledger, signed, finalized_height)?;
    if let Some(ledger) = ledger.filter(|_| enforce_asset_gate && !allow_fenced_certified) {
        validate_fastswap_ledger_asset_gate(ledger, signed, finalized_height)?;
    }
    if signed.intent.owner_authorities.is_some()
        && ledger.is_none_or(|l| l.everyday_key_owners.is_none())
    {
        return Err(FastSwapAdmissionError::DomainMismatch);
    }
    validate_reciprocal(signed)?;
    validate_authorization(
        state,
        ledger,
        signed,
        0,
        first_effective_height,
        allow_fenced_certified,
    )?;
    validate_authorization(
        state,
        ledger,
        signed,
        1,
        first_effective_height,
        allow_fenced_certified,
    )?;

    let swap_id = signed.swap_id()?;
    let intent_id = signed.intent.intent_id()?;
    let mut consumed = BTreeSet::new();
    let mut input_totals = BTreeMap::<FastAssetIdV1, u128>::new();
    for party in [&signed.intent.party_0, &signed.intent.party_1] {
        validate_party_inputs(state, party, swap_id, &mut consumed, &mut input_totals)?;
    }

    let mut created = Vec::with_capacity(6);
    let mut output_index = 0_u16;
    create_party_outputs(
        swap_id,
        &signed.intent.party_0,
        &signed.intent.party_1,
        &mut output_index,
        &mut created,
    )?;
    create_party_outputs(
        swap_id,
        &signed.intent.party_1,
        &signed.intent.party_0,
        &mut output_index,
        &mut created,
    )?;
    if created.len() > FASTSWAP_MAX_OUTPUTS {
        return Err(FastSwapAdmissionError::OutputLimit);
    }
    let mut created_keys = BTreeSet::new();
    for object in &created {
        if state.objects.contains_key(&object.key) || !created_keys.insert(object.key) {
            return Err(FastSwapAdmissionError::OutputCollision(object.key));
        }
    }

    let total_fee = signed
        .intent
        .party_0
        .fee_burn_pft
        .checked_add(signed.intent.party_1.fee_burn_pft)
        .ok_or(FastSwapAdmissionError::AmountOverflow)?;
    let fee_burns = if total_fee == 0 {
        Vec::new()
    } else {
        vec![FastAssetAmountV1 {
            asset_id: FastAssetIdV1::native_pft(),
            amount_atoms: total_fee,
        }]
    };
    verify_conservation(&input_totals, &created, &fee_burns)?;

    let consumed = consumed.into_iter().collect::<Vec<_>>();
    let receipt = FastSwapReceiptV1 {
        swap_id,
        accepted: true,
        code: "fastswap_applied".to_owned(),
        consumed_count: consumed
            .len()
            .try_into()
            .map_err(|_| FastSwapAdmissionError::OutputLimit)?,
        created_count: created
            .len()
            .try_into()
            .map_err(|_| FastSwapAdmissionError::OutputLimit)?,
    };
    let effects = FastSwapEffectsV1 {
        domain: signed.intent.domain.clone(),
        swap_id,
        policy_hash: signed.intent.policy_hash,
        decision: FastSwapDecisionV1::Confirm,
        consumed,
        created,
        fee_burns,
        receipt,
    };
    effects.digest()?;
    Ok(PreparedFastSwapV1 {
        swap_id,
        intent_id,
        effects,
    })
}

fn validate_policy(
    policy: &FastSwapPolicySnapshotV1,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
) -> Result<(), FastSwapAdmissionError> {
    policy.validate()?;
    if policy.policy_hash != signed.intent.policy_hash
        || policy.domain != signed.intent.domain.chain
        || policy.nav_epoch != signed.intent.nav_epoch
        || policy.market_envelope_hash != signed.intent.market_envelope_hash
        || policy.pair_asset_0 != signed.intent.party_0.offered_asset_id
        || policy.pair_asset_1 != signed.intent.party_1.offered_asset_id
        || policy.asset_rule_hash_0 != signed.intent.party_0.offered_asset_rule_hash
        || policy.asset_rule_hash_1 != signed.intent.party_1.offered_asset_rule_hash
    {
        return Err(FastSwapAdmissionError::PolicyMismatch);
    }
    if policy.paused {
        return Err(FastSwapAdmissionError::PolicyPaused);
    }
    if finalized_height < policy.valid_from_height
        || finalized_height > policy.valid_through_height
        || finalized_height > signed.intent.expires_at_height
        || signed.intent.expires_at_height > policy.valid_through_height
    {
        return Err(FastSwapAdmissionError::PolicyOutsideHeightWindow);
    }
    if policy.price_denominator == 0 {
        return Err(FastSwapAdmissionError::PolicyRatioInvalid);
    }
    let offered = u128::from(signed.intent.party_0.offered_amount);
    let expected_numerator = offered
        .checked_mul(policy.price_numerator)
        .ok_or(FastSwapAdmissionError::AmountOverflow)?;
    let expected = match policy.rounding {
        FastSwapQuoteRoundingV1::Exact => {
            if expected_numerator % policy.price_denominator != 0 {
                return Err(FastSwapAdmissionError::PolicyRatioInvalid);
            }
            expected_numerator / policy.price_denominator
        }
        FastSwapQuoteRoundingV1::Down => expected_numerator / policy.price_denominator,
    };
    if expected != u128::from(signed.intent.party_1.offered_amount) {
        return Err(FastSwapAdmissionError::PolicyRatioInvalid);
    }
    Ok(())
}

fn validate_reciprocal(signed: &SignedFastSwapIntentV1) -> Result<(), FastSwapAdmissionError> {
    let first = &signed.intent.party_0;
    let second = &signed.intent.party_1;
    if first.receives_asset_id != second.offered_asset_id
        || second.receives_asset_id != first.offered_asset_id
        || first.receives_asset_rule_hash != second.offered_asset_rule_hash
        || second.receives_asset_rule_hash != first.offered_asset_rule_hash
        || first.receives_amount != second.offered_amount
        || second.receives_amount != first.offered_amount
    {
        return Err(FastSwapAdmissionError::NotReciprocal);
    }
    Ok(())
}

fn validate_asset_rules(
    state: &FastLaneStateV1,
    ledger: Option<&postfiat_types::LedgerState>,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
) -> Result<(), FastSwapAdmissionError> {
    for party in [&signed.intent.party_0, &signed.intent.party_1] {
        let rule = state
            .asset_rules
            .get(&party.offered_asset_rule_hash)
            .ok_or(FastSwapAdmissionError::PolicyMismatch)?;
        if rule.asset_id != party.offered_asset_id
            || rule.rule_hash()? != party.offered_asset_rule_hash
            || !rule.fast_lane_enabled
            || finalized_height < rule.valid_from_height
            || finalized_height > rule.valid_through_height
        {
            return Err(FastSwapAdmissionError::PolicyMismatch);
        }
    }
    for recipient in [&signed.intent.party_0, &signed.intent.party_1] {
        let received_rule_hash = recipient.receives_asset_rule_hash;
        let rule = state
            .asset_rules
            .get(&received_rule_hash)
            .ok_or(FastSwapAdmissionError::PolicyMismatch)?;
        match (
            rule.requires_authorization,
            recipient.receives_holder_permit_id,
        ) {
            (false, None) => {}
            (false, Some(_)) => return Err(FastSwapAdmissionError::UnsupportedHolderPermit),
            (true, Some(permit_id)) => {
                if state
                    .revoked_holder_permits
                    .get(&permit_id)
                    .is_some_and(|revoked_at| finalized_height >= *revoked_at)
                {
                    return Err(FastSwapAdmissionError::HolderPermitRevoked);
                }
                let permit = state
                    .holder_permits
                    .get(&permit_id)
                    .ok_or(FastSwapAdmissionError::UnsupportedHolderPermit)?;
                if permit.asset_id != recipient.receives_asset_id
                    || !permit_owner_matches(
                        ledger,
                        permit,
                        &recipient.owner_pubkey,
                        &recipient.owner_address,
                    )
                    || finalized_height < permit.valid_from_height
                    || finalized_height > permit.valid_through_height
                {
                    return Err(FastSwapAdmissionError::UnsupportedHolderPermit);
                }
            }
            (true, None) => return Err(FastSwapAdmissionError::UnsupportedHolderPermit),
        }
    }
    Ok(())
}

fn validate_fastswap_ledger_asset_gate(
    ledger: &postfiat_types::LedgerState,
    signed: &SignedFastSwapIntentV1,
    finalized_height: u64,
) -> Result<(), FastSwapAdmissionError> {
    let pairs = [
        (&signed.intent.party_0, &signed.intent.party_1),
        (&signed.intent.party_1, &signed.intent.party_0),
    ];
    for (sender, receiver) in pairs {
        if let Some(permit_id) = receiver.receives_holder_permit_id {
            let permit_hex = postfiat_crypto_provider::bytes_to_hex(&permit_id.0);
            if ledger
                .revoked_fast_lane_holder_permits
                .get(&permit_hex)
                .is_some_and(|revoked_at| finalized_height >= *revoked_at)
            {
                return Err(FastSwapAdmissionError::HolderPermitRevoked);
            }
        }
        if sender.offered_asset_id == FastAssetIdV1::native_pft() {
            continue;
        }
        let asset_hex = postfiat_crypto_provider::bytes_to_hex(&sender.offered_asset_id.0);
        let Some(asset) = ledger.asset_definition(&asset_hex) else {
            return Err(FastSwapAdmissionError::AssetGateRejected);
        };
        if !matches!(
            crate::asset_gate(
                ledger,
                asset,
                Some(&sender.owner_address),
                Some(&receiver.owner_address),
                crate::AssetMovementOpKind::FastLaneIntent,
                finalized_height,
            ),
            crate::AssetGateOutcome::Allow
        ) {
            return Err(FastSwapAdmissionError::AssetGateRejected);
        }
    }
    Ok(())
}

pub(super) fn permit_owner_matches(
    ledger: Option<&postfiat_types::LedgerState>,
    permit: &postfiat_types::FastHolderPermitV1,
    key: &[u8],
    owner: &str,
) -> bool {
    match ledger.and_then(|l| l.everyday_key_owners.as_ref()) {
        Some(index) => {
            permit
                .recovery_address
                .as_deref()
                .is_none_or(|address| address == owner)
                && index
                    .get(&postfiat_types::root_accounts::everyday_key_fingerprint(
                        &permit.owner_pubkey,
                    ))
                    .is_some_and(|binding| binding.owner == owner)
        }
        None => permit.recovery_address.is_none() && permit.owner_pubkey == key,
    }
}

/// Historical keys are eligible only while recomputing effects bound by a previously
/// verified DecisionQC. New votes check the current ledger appointment.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_lane_authority(
    ledger: &postfiat_types::LedgerState,
    address: &str,
    algorithm: &str,
    key: &[u8],
    domain: &[u8],
    message: &[u8],
    signature: &[u8],
    certified: bool,
) -> bool {
    #[cfg(feature = "new-devnet-accounts")]
    if certified {
        let Some(scheme) = postfiat_types::root_accounts::everyday_scheme(algorithm) else {
            return false;
        };
        let Some(authority) = ledger
            .account(address)
            .and_then(|account| account.root_authority.as_ref())
        else {
            return false;
        };
        let public = postfiat_crypto_provider::bytes_to_hex(key);
        return authority.epochs.iter().rev().any(|row| {
            !row.guard
                && row.everyday_scheme == algorithm
                && row.public_key_hex == public
                && postfiat_crypto_provider::signature::verify(
                    scheme,
                    key,
                    &postfiat_types::root_accounts::everyday_lane_context(domain, row.epoch),
                    message,
                    signature,
                )
                .is_ok()
        });
    }
    let _ = certified;
    crate::verify_lane_account(ledger, address, algorithm, key, domain, message, signature)
}

/// Authenticate an instruction on an already-versioned lane object. Certified effects
/// retain their original signer epoch when an account subsequently changes policy.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_object_authority(
    ledger: &postfiat_types::LedgerState,
    owner: &str,
    algorithm: &str,
    key: &[u8],
    domain: &[u8],
    message: &[u8],
    signature: &[u8],
    height: Option<u64>,
    certified: bool,
) -> bool {
    use postfiat_types::root_accounts::{deposit, everyday_scheme, ROOT};
    let Some(account) = ledger.account(owner) else {
        return false;
    };
    let Some(authority) = &account.root_authority else {
        return false;
    };
    if algorithm != ROOT.algorithm_id() {
        if certified {
            if height.is_some_and(|h| {
                everyday_scheme(algorithm)
                    .is_none_or(|scheme| !ledger.allows_appointment(scheme, h))
            }) {
                return false;
            }
            return verify_lane_authority(
                ledger, owner, algorithm, key, domain, message, signature, true,
            );
        }
        let Some(scheme) = everyday_scheme(algorithm) else {
            return false;
        };
        return !account.spending_guard_enabled()
            && height.map_or_else(
                || {
                    ledger.everyday_cutoff().is_none()
                        && scheme == postfiat_types::root_accounts::EVERYDAY
                },
                |h| ledger.allows_appointment(scheme, h),
            )
            && super::verify_lane_account(
                ledger, owner, algorithm, key, domain, message, signature,
            );
    }
    let Ok(w) = deposit::DepositWitness::decode_object(signature) else {
        return false;
    };
    if !cfg!(feature = "new-devnet-accounts") || w.epoch == 0 {
        return false;
    }
    let dual = w.everyday.is_some();
    if !certified
        && (authority.epoch != w.epoch
            || height.is_none_or(|h| dual == ledger.requires_account_recovery(account, h)))
    {
        return false;
    }
    let Some(row) = w
        .epoch
        .checked_sub(1)
        .and_then(|i| usize::try_from(i).ok())
        .and_then(|i| authority.epochs.get(i))
    else {
        return false;
    };
    if postfiat_crypto_provider::bytes_to_hex(w.root_key)
        != row
            .rotated_root
            .as_deref()
            .unwrap_or(&authority.root_public_key_hex)
        || row.epoch != w.epoch
        || height.is_some_and(|h| h < row.active_from_height)
    {
        return false;
    }
    if !dual && height.is_some_and(|h| !ledger.everyday_retired(h)) {
        return false;
    }
    if let Some(day) = w.everyday {
        let Some(scheme) = everyday_scheme(&row.everyday_scheme) else {
            return false;
        };
        if height.is_some_and(|h| !ledger.allows_appointment(scheme, h))
            || row.public_key_hex != postfiat_crypto_provider::bytes_to_hex(key)
            || postfiat_crypto_provider::signature::verify(
                scheme,
                key,
                domain,
                &deposit::signing_bytes(message, w.epoch, true, 0),
                day,
            )
            .is_err()
        {
            return false;
        }
    } else if key != w.root_key {
        return false;
    }
    postfiat_crypto_provider::signature::verify(
        ROOT,
        w.root_key,
        domain,
        &deposit::signing_bytes(message, w.epoch, dual, u8::from(dual)),
        w.root,
    )
    .is_ok()
}

fn validate_authorization(
    state: &FastLaneStateV1,
    ledger: Option<&postfiat_types::LedgerState>,
    signed: &SignedFastSwapIntentV1,
    role: u8,
    height: u64,
    certified: bool,
) -> Result<(), FastSwapAdmissionError> {
    let (party, authorization) = if role == 0 {
        (&signed.intent.party_0, &signed.authorization_0)
    } else {
        (&signed.intent.party_1, &signed.authorization_1)
    };
    if let Some(ledger) = ledger.filter(|l| l.everyday_key_owners.is_some()) {
        if authorization.role != role
            || authorization.public_key != party.owner_pubkey
            || !crate::fastswap_bridge::inputs_name_owner(
                state,
                party.asset_inputs.iter().chain(&party.fee_inputs),
                &party.owner_address,
            )
        {
            return Err(FastSwapAdmissionError::OwnerAddressMismatch(role));
        }
        use postfiat_types::{
            root_accounts::{
                deposit::DepositWitness, everyday_lane_context, everyday_scheme, ROOT,
            },
            FastSwapOwnerAuthority as Mode,
        };
        let body = signed.intent.owner_signing_bytes(role)?;
        let mode = signed
            .intent
            .owner_authorities
            .map(|terms| terms[usize::from(role)]);
        let account = ledger
            .account(&party.owner_address)
            .ok_or(FastSwapAdmissionError::AuthorizationInvalid(role))?;
        let binding = account
            .root_authority
            .as_ref()
            .ok_or(FastSwapAdmissionError::AuthorizationInvalid(role))?;
        let valid = match mode {
            Some(Mode::Dual { epoch } | Mode::Recovery { epoch }) => {
                authorization.algorithm_id == ROOT.algorithm_id()
                    && DepositWitness::decode_object(&authorization.signature).is_ok_and(|w| {
                        w.epoch == epoch
                            && w.everyday.is_some() == matches!(mode, Some(Mode::Dual { .. }))
                    })
                    && verify_object_authority(
                        ledger,
                        &party.owner_address,
                        &authorization.algorithm_id,
                        &authorization.public_key,
                        FASTSWAP_INTENT_CONTEXT_V1,
                        &body,
                        &authorization.signature,
                        Some(height),
                        certified,
                    )
            }
            Some(Mode::Everyday { epoch }) => {
                let row = epoch
                    .checked_sub(1)
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| binding.epochs.get(i));
                row.is_some_and(|r| {
                    r.epoch == epoch
                        && !r.guard
                        && r.active_from_height <= height
                        && (certified || binding.epoch == epoch)
                        && r.everyday_scheme == authorization.algorithm_id
                        && r.public_key_hex
                            == postfiat_crypto_provider::bytes_to_hex(&authorization.public_key)
                        && everyday_scheme(&r.everyday_scheme).is_some_and(|scheme| {
                            ledger.allows_appointment(scheme, height)
                                && postfiat_crypto_provider::signature::verify(
                                    scheme,
                                    &authorization.public_key,
                                    &everyday_lane_context(FASTSWAP_INTENT_CONTEXT_V1, epoch),
                                    &body,
                                    &authorization.signature,
                                )
                                .is_ok()
                        })
                })
            }
            None => {
                everyday_scheme(&authorization.algorithm_id)
                    .is_some_and(|scheme| ledger.allows_appointment(scheme, height))
                    && (certified || !account.spending_guard_enabled())
                    && verify_lane_authority(
                        ledger,
                        &party.owner_address,
                        &authorization.algorithm_id,
                        &authorization.public_key,
                        FASTSWAP_INTENT_CONTEXT_V1,
                        &body,
                        &authorization.signature,
                        certified,
                    )
            }
        };
        return valid
            .then_some(())
            .ok_or(FastSwapAdmissionError::AuthorizationInvalid(role));
    }
    if authorization.role != role
        || authorization.algorithm_id != FASTSWAP_ML_DSA_65
        || authorization.public_key != party.owner_pubkey
    {
        return Err(FastSwapAdmissionError::AuthorizationMalformed(role));
    }
    if address_from_public_key(&authorization.public_key) != party.owner_address {
        return Err(FastSwapAdmissionError::OwnerAddressMismatch(role));
    }
    let bytes = signed.intent.canonical_bytes()?;
    if !ml_dsa_65_verify_with_context(
        &authorization.public_key,
        &bytes,
        &authorization.signature,
        FASTSWAP_INTENT_CONTEXT_V1,
    ) {
        return Err(FastSwapAdmissionError::AuthorizationInvalid(role));
    }
    Ok(())
}

fn validate_party_inputs(
    state: &FastLaneStateV1,
    party: &FastSwapPartyV1,
    swap_id: FastSwapIdV1,
    consumed: &mut BTreeSet<FastObjectKeyV1>,
    input_totals: &mut BTreeMap<FastAssetIdV1, u128>,
) -> Result<(), FastSwapAdmissionError> {
    let mut offered_total = 0_u128;
    for key in &party.asset_inputs {
        let object = validate_input(
            state,
            *key,
            party,
            party.offered_asset_id,
            party.offered_asset_rule_hash,
            swap_id,
            consumed,
        )?;
        offered_total = offered_total
            .checked_add(u128::from(object.amount_atoms))
            .ok_or(FastSwapAdmissionError::AmountOverflow)?;
        add_total(input_totals, object.asset_id, object.amount_atoms)?;
    }
    if offered_total
        != u128::from(party.offered_amount)
            .checked_add(u128::from(party.asset_change))
            .ok_or(FastSwapAdmissionError::AmountOverflow)?
    {
        return Err(FastSwapAdmissionError::AssetConservation);
    }

    let native = FastAssetIdV1::native_pft();
    let mut fee_total = 0_u128;
    for key in &party.fee_inputs {
        let object = validate_input(
            state,
            *key,
            party,
            native,
            postfiat_types::FastAssetRuleHashV1::ZERO,
            swap_id,
            consumed,
        )?;
        fee_total = fee_total
            .checked_add(u128::from(object.amount_atoms))
            .ok_or(FastSwapAdmissionError::AmountOverflow)?;
        add_total(input_totals, object.asset_id, object.amount_atoms)?;
    }
    // Each side posts at least one native atom under the same exclusive
    // reservation as the traded inputs. Cancel returns it, confirm burns it.
    if party.fee_burn_pft == 0
        || fee_total
            != u128::from(party.fee_burn_pft)
                .checked_add(u128::from(party.fee_change))
                .ok_or(FastSwapAdmissionError::AmountOverflow)?
    {
        return Err(FastSwapAdmissionError::FeeConservation);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_input<'state>(
    state: &'state FastLaneStateV1,
    key: FastObjectKeyV1,
    party: &FastSwapPartyV1,
    expected_asset: FastAssetIdV1,
    expected_rule: postfiat_types::FastAssetRuleHashV1,
    swap_id: FastSwapIdV1,
    consumed: &mut BTreeSet<FastObjectKeyV1>,
) -> Result<&'state FastAssetObjectV1, FastSwapAdmissionError> {
    if !consumed.insert(key) {
        return Err(FastSwapAdmissionError::DuplicateInput(key));
    }
    let object = state
        .objects
        .get(&key)
        .ok_or(FastSwapAdmissionError::InputMissing(key))?;
    if object.control_state != FastAssetControlStateV1::Spendable {
        return Err(FastSwapAdmissionError::InputFrozen(key));
    }
    if !object.matches_owner(&party.owner_address, &party.owner_pubkey) {
        return Err(FastSwapAdmissionError::InputOwnerMismatch(key));
    }
    if object.asset_id != expected_asset || object.asset_rule_hash != expected_rule {
        return Err(FastSwapAdmissionError::InputAssetMismatch(key));
    }
    if let Some(reservation) = state.reservations.get(&key) {
        if reservation.swap_id != swap_id {
            return Err(FastSwapAdmissionError::InputReserved(key));
        }
    }
    Ok(object)
}

fn create_party_outputs(
    swap_id: FastSwapIdV1,
    offered_by: &FastSwapPartyV1,
    recipient: &FastSwapPartyV1,
    output_index: &mut u16,
    created: &mut Vec<FastAssetObjectV1>,
) -> Result<(), FastSwapAdmissionError> {
    push_output(
        swap_id,
        recipient,
        offered_by.offered_asset_id,
        offered_by.offered_asset_rule_hash,
        offered_by.offered_amount,
        false,
        output_index,
        created,
    )?;
    if offered_by.asset_change > 0 {
        push_output(
            swap_id,
            offered_by,
            offered_by.offered_asset_id,
            offered_by.offered_asset_rule_hash,
            offered_by.asset_change,
            true,
            output_index,
            created,
        )?;
    }
    if offered_by.fee_change > 0 {
        push_output(
            swap_id,
            offered_by,
            FastAssetIdV1::native_pft(),
            postfiat_types::FastAssetRuleHashV1::ZERO,
            offered_by.fee_change,
            true,
            output_index,
            created,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn push_output(
    swap_id: FastSwapIdV1,
    party: &FastSwapPartyV1,
    asset_id: FastAssetIdV1,
    asset_rule_hash: postfiat_types::FastAssetRuleHashV1,
    amount_atoms: u64,
    is_change: bool,
    output_index: &mut u16,
    created: &mut Vec<FastAssetObjectV1>,
) -> Result<(), FastSwapAdmissionError> {
    if amount_atoms == 0 {
        return Err(FastSwapAdmissionError::AssetConservation);
    }
    let owner_pubkey = party.owner_pubkey.clone();
    let index = *output_index;
    *output_index = output_index
        .checked_add(1)
        .ok_or(FastSwapAdmissionError::OutputLimit)?;
    let mut preimage = Vec::with_capacity(48 + 2 + owner_pubkey.len() + 48 + 48 + 8 + 1);
    preimage.extend_from_slice(&swap_id.0);
    preimage.extend_from_slice(&index.to_be_bytes());
    preimage.extend_from_slice(&(owner_pubkey.len() as u32).to_be_bytes());
    preimage.extend_from_slice(&owner_pubkey);
    preimage.extend_from_slice(&asset_id.0);
    preimage.extend_from_slice(&asset_rule_hash.0);
    preimage.extend_from_slice(&amount_atoms.to_be_bytes());
    preimage.push(u8::from(is_change));
    let digest = hash_bytes("postfiat.fastswap.output.v1", &preimage);
    let object_id: [u8; 32] = digest[..32]
        .try_into()
        .map_err(|_| FastSwapAdmissionError::AmountOverflow)?;
    created.push(FastAssetObjectV1 {
        owner_address: postfiat_types::root_accounts::RootAddress::is_canonical(
            &party.owner_address,
        )
        .then(|| party.owner_address.clone()),
        key: FastObjectKeyV1 {
            object_id: FastObjectIdV1(object_id),
            version: 1,
        },
        owner_pubkey,
        asset_id,
        asset_rule_hash,
        amount_atoms,
        control_state: FastAssetControlStateV1::Spendable,
        origin: if is_change {
            FastObjectOriginV1::Change {
                operation_id: swap_id,
                output_index: index,
            }
        } else {
            FastObjectOriginV1::FastSwapOutput {
                swap_id,
                output_index: index,
            }
        },
    });
    Ok(())
}

fn add_total(
    totals: &mut BTreeMap<FastAssetIdV1, u128>,
    asset: FastAssetIdV1,
    amount: u64,
) -> Result<(), FastSwapAdmissionError> {
    let value = totals.entry(asset).or_default();
    *value = value
        .checked_add(u128::from(amount))
        .ok_or(FastSwapAdmissionError::AmountOverflow)?;
    Ok(())
}

fn verify_conservation(
    inputs: &BTreeMap<FastAssetIdV1, u128>,
    created: &[FastAssetObjectV1],
    burns: &[FastAssetAmountV1],
) -> Result<(), FastSwapAdmissionError> {
    let mut outputs = BTreeMap::<FastAssetIdV1, u128>::new();
    for object in created {
        add_total(&mut outputs, object.asset_id, object.amount_atoms)?;
    }
    for burn in burns {
        add_total(&mut outputs, burn.asset_id, burn.amount_atoms)?;
    }
    if inputs != &outputs {
        return Err(FastSwapAdmissionError::AssetConservation);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::{ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context};
    use postfiat_types::{
        FastAssetDefinitionHashV1, FastAssetRuleHashV1, FastAssetRuleV1, FastHolderPermitIdV1,
        FastHolderPermitV1, FastSwapAuthorizationV1, FastSwapChainDomainV1,
        FastSwapCommitteeDomainV1, FastSwapCommitteeRootV1, FastSwapMarketEnvelopeHashV1,
        FastSwapOpaqueHashV1, FastSwapPolicyHashV1, FastSwapReservationV1, FastSwapRfqHashV1,
        FASTSWAP_SCHEMA_VERSION_V1,
    };

    struct Fixture {
        state: FastLaneStateV1,
        signed: SignedFastSwapIntentV1,
    }

    fn object(
        id: u8,
        owner: &[u8],
        asset: FastAssetIdV1,
        rule: FastAssetRuleHashV1,
        amount: u64,
    ) -> FastAssetObjectV1 {
        FastAssetObjectV1 {
            owner_address: None,
            key: FastObjectKeyV1 {
                object_id: FastObjectIdV1([id; 32]),
                version: 1,
            },
            owner_pubkey: owner.to_vec(),
            asset_id: asset,
            asset_rule_hash: rule,
            amount_atoms: amount,
            control_state: FastAssetControlStateV1::Spendable,
            origin: FastObjectOriginV1::Deposit {
                deposit_id: postfiat_types::FastSwapDepositIdV1([id; 48]),
            },
        }
    }

    #[test]
    fn fee_schedule_v1_fastswap_height_and_party_split() {
        let mut signed = fixture().signed;
        assert!(check_fastswap_fee(&signed, None, 9, Some(10)).is_ok());
        assert!(check_fastswap_fee(&signed, None, 10, None).is_ok());
        assert_eq!(
            check_fastswap_fee(&signed, None, 10, Some(10)),
            Err(FastSwapAdmissionError::FeeConservation)
        );
        signed.intent.party_0.fee_burn_pft = 501;
        signed.intent.party_1.fee_burn_pft = 499;
        assert!(check_fastswap_fee(&signed, None, 10, Some(10)).is_err());
        signed.intent.party_0.fee_burn_pft = 500;
        signed.intent.party_1.fee_burn_pft = 500;
        assert!(check_fastswap_fee(&signed, None, 10, Some(10)).is_ok());

        // A larger carried quorum exceeds the flat floor at settlement.
        let cert = settlement_certificate(&signed);
        let settlement = Some((&cert, &cert));
        assert!(check_fastswap_fee(&signed, settlement, 10, Some(10)).is_err());
        price_settlement_half(&mut signed, &cert);
        assert!(check_fastswap_fee(&signed, settlement, 10, Some(10)).is_ok());
        signed.intent.party_1.fee_burn_pft -= 1;
        assert!(check_fastswap_fee(&signed, settlement, 10, Some(10)).is_err());
    }

    #[test]
    fn fee_schedule_v1_fastswap_settlement_fee_at_a_512_byte_step() {
        // The fixture's ML-DSA signatures are randomized, so the payload length
        // changes from run to run. Fix their bytes so that, with both fees at
        // 500, the payload ends one byte below a 512-byte step (511) or exactly
        // on one (0). Raising both fees to four digits adds two bytes, which
        // crosses the step.
        for rem in [511, 0] {
            let mut signed = fixture().signed;
            signed.intent.party_0.fee_burn_pft = 500;
            signed.intent.party_1.fee_burn_pft = 500;
            let cert = settlement_certificate(&signed);
            let len = |signed: &SignedFastSwapIntentV1| {
                serde_json::to_vec(&(signed, &cert, &cert)).unwrap().len()
            };
            signed.authorization_0.signature.fill(0);
            signed.authorization_1.signature.fill(0);
            // Each byte changed from 0 to 10 adds one character to the JSON.
            let unpadded = len(&signed);
            let mut pad = (rem + 512 - unpadded % 512) % 512;
            // The next step raises the half only when the step count is odd.
            if (unpadded + pad).div_ceil(512) % 2 == 0 {
                pad += 512;
            }
            signed.authorization_0.signature[..pad].fill(10);
            let pinned = len(&signed);
            assert_eq!(pinned % 512, rem);
            assert_eq!(pinned.div_ceil(512) % 2, 1);

            let settlement = Some((&cert, &cert));
            let half = price_settlement_half(&mut signed, &cert);
            assert!(check_fastswap_fee(&signed, settlement, 10, Some(10)).is_ok());
            signed.intent.party_0.fee_burn_pft = half - 1;
            assert!(check_fastswap_fee(&signed, settlement, 10, Some(10)).is_err());
            signed.intent.party_0.fee_burn_pft = half;
            signed.intent.party_1.fee_burn_pft = half - 1;
            assert!(check_fastswap_fee(&signed, settlement, 10, Some(10)).is_err());
        }
    }

    /// A settlement certificate with 17 votes and full-length signatures.
    fn settlement_certificate(
        signed: &SignedFastSwapIntentV1,
    ) -> postfiat_types::FastSwapCertificateV1 {
        use postfiat_types::{
            FastSwapCertificateV1, FastSwapEffectsDigestV1, FastSwapIdV1, FastSwapPhaseV1,
            FastSwapVoteV1,
        };
        FastSwapCertificateV1 {
            votes: (0..17)
                .map(|i| FastSwapVoteV1 {
                    domain: signed.intent.domain.clone(),
                    swap_id: FastSwapIdV1::ZERO,
                    phase: FastSwapPhaseV1::Precommit,
                    round: 0,
                    decision: None,
                    justification_digest: None,
                    effects_digest: FastSwapEffectsDigestV1::ZERO,
                    receipt_digest: None,
                    validator_id: format!("validator-{i}"),
                    signature: vec![255; postfiat_crypto_provider::ML_DSA_65_SIGNATURE_BYTES],
                })
                .collect(),
        }
    }

    /// Sets both parties' `fee_burn_pft` to half the settlement floor of the
    /// payload `check_fastswap_fee` measures, and returns that half. The fee
    /// fields are part of that payload, so measure again after setting them
    /// until the half stops changing.
    fn price_settlement_half(
        signed: &mut SignedFastSwapIntentV1,
        cert: &postfiat_types::FastSwapCertificateV1,
    ) -> u64 {
        let mut half = 0;
        loop {
            let bytes = serde_json::to_vec(&(&*signed, cert, cert)).unwrap().len() as u64;
            let next = (bytes.div_ceil(512) + 34 * 16 + 500 + 37).div_ceil(2);
            if next == half {
                return half;
            }
            half = next;
            signed.intent.party_0.fee_burn_pft = half;
            signed.intent.party_1.fee_burn_pft = half;
        }
    }

    fn fixture() -> Fixture {
        let first_key = ml_dsa_65_keygen_from_seed(&[1; 32]);
        let second_key = ml_dsa_65_keygen_from_seed(&[2; 32]);
        let asset_0 = FastAssetIdV1([1; 48]);
        let asset_1 = FastAssetIdV1([2; 48]);
        let asset_rule_0 = FastAssetRuleV1 {
            asset_id: asset_0,
            asset_definition_hash: FastAssetDefinitionHashV1([11; 48]),
            issuer_address: "issuer-0".to_owned(),
            issuer_control_pubkey: vec![21; 64],
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 100,
            valid_through_height: 120,
        };
        let asset_rule_1 = FastAssetRuleV1 {
            asset_id: asset_1,
            asset_definition_hash: FastAssetDefinitionHashV1([12; 48]),
            issuer_address: "issuer-1".to_owned(),
            issuer_control_pubkey: vec![22; 64],
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 100,
            valid_through_height: 120,
        };
        let rule_0 = asset_rule_0.rule_hash().expect("rule 0");
        let rule_1 = asset_rule_1.rule_hash().expect("rule 1");
        let native = FastAssetIdV1::native_pft();
        let domain = FastSwapCommitteeDomainV1 {
            chain: FastSwapChainDomainV1 {
                chain_id: "postfiat-test".to_owned(),
                genesis_hash: FastSwapOpaqueHashV1([3; 48]),
                protocol_version: 1,
            },
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1([4; 48]),
            validator_count: 6,
            quorum: 5,
        };
        let envelope = FastSwapMarketEnvelopeHashV1([6; 48]);
        let mut policy = FastSwapPolicySnapshotV1 {
            domain: domain.chain.clone(),
            policy_epoch: 1,
            policy_hash: FastSwapPolicyHashV1::ZERO,
            pair_asset_0: asset_0,
            pair_asset_1: asset_1,
            asset_rule_hash_0: rule_0,
            asset_rule_hash_1: rule_1,
            price_numerator: 1,
            price_denominator: 8,
            rounding: FastSwapQuoteRoundingV1::Exact,
            nav_epoch: 59,
            market_envelope_hash: envelope,
            valid_from_height: 100,
            valid_through_height: 120,
            fee_schedule_hash: FastSwapOpaqueHashV1([9; 48]),
            max_inputs_per_party: 16,
            max_outputs: 8,
            paused: false,
        };
        let policy_hash = policy.computed_hash().expect("policy hash");
        policy.policy_hash = policy_hash;
        let first_asset = object(1, &first_key.public_key, asset_0, rule_0, 10);
        let first_fee = object(
            2,
            &first_key.public_key,
            native,
            FastAssetRuleHashV1::ZERO,
            10,
        );
        let second_asset = object(3, &second_key.public_key, asset_1, rule_1, 3);
        let second_fee = object(
            4,
            &second_key.public_key,
            native,
            FastAssetRuleHashV1::ZERO,
            10,
        );
        let party_0 = FastSwapPartyV1 {
            owner_address: address_from_public_key(&first_key.public_key),
            owner_pubkey: first_key.public_key.clone(),
            offered_asset_id: asset_0,
            offered_asset_rule_hash: rule_0,
            offered_amount: 8,
            receives_asset_id: asset_1,
            receives_asset_rule_hash: rule_1,
            receives_holder_permit_id: None,
            receives_amount: 1,
            asset_inputs: vec![first_asset.key],
            fee_inputs: vec![first_fee.key],
            asset_change: 2,
            fee_change: 9,
            fee_burn_pft: 1,
        };
        let party_1 = FastSwapPartyV1 {
            owner_address: address_from_public_key(&second_key.public_key),
            owner_pubkey: second_key.public_key.clone(),
            offered_asset_id: asset_1,
            offered_asset_rule_hash: rule_1,
            offered_amount: 1,
            receives_asset_id: asset_0,
            receives_asset_rule_hash: rule_0,
            receives_holder_permit_id: None,
            receives_amount: 8,
            asset_inputs: vec![second_asset.key],
            fee_inputs: vec![second_fee.key],
            asset_change: 2,
            fee_change: 9,
            fee_burn_pft: 1,
        };
        let intent = postfiat_types::FastSwapIntentV1 {
            owner_authorities: None,
            domain: domain.clone(),
            policy_hash,
            rfq_hash: FastSwapRfqHashV1([7; 48]),
            market_envelope_hash: envelope,
            nav_epoch: 59,
            expires_at_height: 120,
            nonce: [8; 32],
            party_0,
            party_1,
        };
        let bytes = intent.canonical_bytes().expect("intent bytes");
        let authorization_0 = FastSwapAuthorizationV1 {
            role: 0,
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            public_key: first_key.public_key,
            signature: ml_dsa_65_sign_with_context(
                &first_key.private_key,
                &bytes,
                FASTSWAP_INTENT_CONTEXT_V1,
            )
            .expect("first signature"),
        };
        let authorization_1 = FastSwapAuthorizationV1 {
            role: 1,
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            public_key: second_key.public_key,
            signature: ml_dsa_65_sign_with_context(
                &second_key.private_key,
                &bytes,
                FASTSWAP_INTENT_CONTEXT_V1,
            )
            .expect("second signature"),
        };
        let state = FastLaneStateV1 {
            schema_version: 1,
            committee: domain,
            objects: [first_asset, first_fee, second_asset, second_fee]
                .into_iter()
                .map(|object| (object.key, object))
                .collect(),
            reservations: BTreeMap::new(),
            swaps: BTreeMap::new(),
            imported_deposits: BTreeSet::new(),
            exit_claims: BTreeMap::new(),
            terminal_tombstones: BTreeMap::new(),
            asset_rules: BTreeMap::from([(rule_0, asset_rule_0), (rule_1, asset_rule_1)]),
            holder_permits: BTreeMap::new(),
            revoked_holder_permits: BTreeMap::new(),
            policy_snapshots: BTreeMap::from([(policy_hash, policy)]),
            prepare_fences: BTreeMap::new(),
            pending_fee_burns: BTreeMap::new(),
            anchored_checkpoints: BTreeSet::new(),
        };
        Fixture {
            state,
            signed: SignedFastSwapIntentV1 {
                intent,
                authorization_0,
                authorization_1,
            },
        }
    }

    #[test]
    fn lock_deposit_and_fenced_carry() {
        use postfiat_types::{
            FastSwapEffectsDigestV1, FastSwapLocalStatusV1, FastSwapRecordV1, FastSwapReservationV1,
        };
        let mut f = fixture();
        let swap_id = f.signed.swap_id().unwrap();
        let intent_id = f.signed.intent.intent_id().unwrap();
        let party = &mut f.signed.intent.party_0;
        party.fee_change += party.fee_burn_pft;
        party.fee_burn_pft = 0;
        assert_eq!(
            validate_party_inputs(
                &f.state,
                party,
                swap_id,
                &mut BTreeSet::new(),
                &mut BTreeMap::new()
            ),
            Err(FastSwapAdmissionError::FeeConservation)
        );
        f.state.policy_snapshots.clear();
        let effects_digest = FastSwapEffectsDigestV1::ZERO;
        f.state.swaps.insert(
            swap_id,
            FastSwapRecordV1 {
                swap_id,
                intent_id,
                effects_digest,
                expires_at_height: 50,
                status: FastSwapLocalStatusV1::Prepared,
                highest_precommit_round: 0,
                highest_new_round_vote: 0,
                decision_lock_round: None,
                decision_lock_value: None,
                lock_certificate_digest: None,
                decision_certificate_digest: None,
            },
        );
        for k in party.asset_inputs.iter().chain(&party.fee_inputs) {
            f.state.reservations.insert(
                *k,
                FastSwapReservationV1 {
                    swap_id,
                    intent_id,
                    effects_digest,
                },
            );
        }
        assert!(!crate::fastswap_checkpoint::fastlane_checkpoint_drain_ready(&f.state));
        assert!(crate::fastswap_checkpoint::fastlane_checkpoint_rotation_ready(&f.state));
        let mut ledger = postfiat_types::LedgerState::empty();
        for o in f.state.objects.values() {
            if let Some(row) = ledger
                .fast_lane_reserves
                .iter_mut()
                .find(|r| r.asset_id == o.asset_id)
            {
                row.amount_atoms += u128::from(o.amount_atoms)
            } else {
                ledger
                    .fast_lane_reserves
                    .push(postfiat_types::FastLaneReserveBalanceV1 {
                        asset_id: o.asset_id,
                        amount_atoms: o.amount_atoms.into(),
                    })
            }
        }
        let mut checkpoint =
            crate::fastswap_checkpoint::build_fastlane_checkpoint(&f.state, &ledger, None, 1)
                .unwrap();
        let id = checkpoint.checkpoint_id().unwrap();
        checkpoint.handoff.as_mut().unwrap().pending[0].expires_at_height += 1;
        assert_ne!(id, checkpoint.checkpoint_id().unwrap());
        checkpoint.handoff.as_mut().unwrap().pending.clear();
        assert!(checkpoint.checkpoint_id().is_err());
    }

    #[test]
    fn valid_dual_auth_swap_produces_deterministic_conserved_effects() {
        let mut fixture = self::fixture();
        let mut ledger = postfiat_types::LedgerState::new(Vec::new());
        if crate::tests::root_fixture_enabled() {
            let keys = [
                ml_dsa_65_keygen_from_seed(&[1; 32]),
                ml_dsa_65_keygen_from_seed(&[2; 32]),
            ];
            for (party, key) in [
                &mut fixture.signed.intent.party_0,
                &mut fixture.signed.intent.party_1,
            ]
            .into_iter()
            .zip(&keys)
            {
                party.owner_address = crate::tests::fixture_address(&key.public_key);
                party.owner_pubkey =
                    postfiat_crypto_provider::hex_to_bytes(&crate::tests::fixture_public(key))
                        .unwrap();
                ledger.accounts.push(crate::tests::fixture_account(
                    &party.owner_address,
                    1000,
                    None,
                ));
                for input in party.asset_inputs.iter().chain(&party.fee_inputs) {
                    let object = fixture.state.objects.get_mut(input).unwrap();
                    object.owner_address = Some(party.owner_address.clone());
                    object.owner_pubkey.clone_from(&party.owner_pubkey);
                }
            }
            crate::tests::initialize_appointment_index(&mut ledger);
            let message = fixture.signed.intent.canonical_bytes().unwrap();
            for (auth, key) in [
                &mut fixture.signed.authorization_0,
                &mut fixture.signed.authorization_1,
            ]
            .into_iter()
            .zip(&keys)
            {
                auth.algorithm_id = crate::tests::fixture_algorithm().into();
                auth.public_key =
                    postfiat_crypto_provider::hex_to_bytes(&crate::tests::fixture_public(key))
                        .unwrap();
                auth.signature = crate::tests::fixture_context_sign(
                    key,
                    FASTSWAP_INTENT_CONTEXT_V1,
                    &message,
                    true,
                );
            }
        }
        let check = |state: &FastLaneStateV1,
                     signed: &SignedFastSwapIntentV1,
                     ledger: &postfiat_types::LedgerState| {
            validate_fastswap_admission_inner(state, Some(ledger), signed, 110, false, false)
        };
        let first = check(&fixture.state, &fixture.signed, &ledger).expect("valid admission");
        let second = check(&fixture.state, &fixture.signed, &ledger).expect("deterministic repeat");
        assert_eq!(first, second);
        assert_eq!(first.effects.receipt.code, "fastswap_applied");
        assert!(first.effects.receipt.accepted);
        assert_eq!(first.effects.consumed.len(), 4);
        assert_eq!(first.effects.created.len(), 6);
        if crate::tests::root_fixture_enabled() {
            for object in &first.effects.created {
                let owner = [
                    &fixture.signed.intent.party_0,
                    &fixture.signed.intent.party_1,
                ]
                .into_iter()
                .find(|party| party.owner_pubkey == object.owner_pubkey)
                .unwrap();
                assert_eq!(
                    object.owner_address.as_deref(),
                    Some(owner.owner_address.as_str())
                );
            }
        }
        assert_eq!(first.effects.fee_burns[0].amount_atoms, 2);

        #[cfg(feature = "new-devnet-accounts")]
        if crate::tests::root_fixture_enabled() {
            assert!(validate_fastswap_admission(&fixture.state, &fixture.signed, 110).is_err());
            let before_rotation = ledger.clone();
            let address = &fixture.signed.intent.party_0.owner_address;
            let account = ledger.account_mut(address).unwrap();
            account.public_key_hex = Some(crate::tests::fixture_public(
                &ml_dsa_65_keygen_from_seed(&[9; 32]),
            ));
            account.root_authority.as_mut().unwrap().epoch += 1;
            assert!(check(&fixture.state, &fixture.signed, &ledger).is_err());
            assert_eq!(
                validate_fastswap_admission_inner(
                    &fixture.state,
                    Some(&ledger),
                    &fixture.signed,
                    110,
                    false,
                    true
                )
                .unwrap(),
                first
            );
            let party = &fixture.signed.intent.party_0;
            for input in party.asset_inputs.iter().chain(&party.fee_inputs) {
                fixture.state.objects.get_mut(input).unwrap().owner_address = None;
            }
            assert!(check(&fixture.state, &fixture.signed, &before_rotation).is_err());
        }
    }

    #[test]
    fn conservation_property_holds_across_ten_thousand_amount_splits() {
        let asset_0 = FastAssetIdV1([41; 48]);
        let asset_1 = FastAssetIdV1([42; 48]);
        let native = FastAssetIdV1::native_pft();
        let rule_0 = FastAssetRuleHashV1([51; 48]);
        let rule_1 = FastAssetRuleHashV1([52; 48]);
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for case in 0_u64..10_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let offered_0 = state % 1_000_000 + 1;
            let change_0 = state.rotate_left(11) % 1_000_000 + 1;
            let offered_1 = state.rotate_left(23) % 1_000_000 + 1;
            let change_1 = state.rotate_left(37) % 1_000_000 + 1;
            let fee_0 = state.rotate_left(43) % 10_000 + 1;
            let fee_1 = state.rotate_left(53) % 10_000 + 1;
            let fee_change_0 = state.rotate_left(3) % 10_000 + 1;
            let fee_change_1 = state.rotate_left(29) % 10_000 + 1;
            let inputs = BTreeMap::from([
                (asset_0, u128::from(offered_0) + u128::from(change_0)),
                (asset_1, u128::from(offered_1) + u128::from(change_1)),
                (
                    native,
                    u128::from(fee_0)
                        + u128::from(fee_1)
                        + u128::from(fee_change_0)
                        + u128::from(fee_change_1),
                ),
            ]);
            let mut created = vec![
                object(61, &[1], asset_0, rule_0, offered_0),
                object(62, &[2], asset_0, rule_0, change_0),
                object(63, &[3], asset_1, rule_1, offered_1),
                object(64, &[4], asset_1, rule_1, change_1),
                object(65, &[5], native, FastAssetRuleHashV1::ZERO, fee_change_0),
                object(66, &[6], native, FastAssetRuleHashV1::ZERO, fee_change_1),
            ];
            let burns = vec![FastAssetAmountV1 {
                asset_id: native,
                amount_atoms: fee_0 + fee_1,
            }];
            verify_conservation(&inputs, &created, &burns).expect("conserved split");
            created[usize::try_from(case % 6).expect("small index")].amount_atoms += 1;
            assert_eq!(
                verify_conservation(&inputs, &created, &burns),
                Err(FastSwapAdmissionError::AssetConservation)
            );
        }
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn both_lane_owners_sign_each_mode_epoch_and_first_effective_height() {
        use postfiat_crypto_provider::{bytes_to_hex, signature};
        use postfiat_types::{
            root_accounts::{
                deposit, everyday_lane_context, ChainHash, EverydayEpoch, RootAddress, EVERYDAY,
                ROOT,
            },
            FastSwapOwnerAuthority as Mode, RootAuthority,
        };
        let days = [21, 22].map(|k| signature::keygen_from_seed(EVERYDAY, &[k; 32]).unwrap());
        let roots = [31, 32].map(|k| signature::root_key_from_seeds(&[k; 96]));
        let day = Mode::Everyday { epoch: 1 };
        let dual = Mode::Dual { epoch: 1 };
        let recover = Mode::Recovery { epoch: 1 };
        for roles in [[day, dual], [dual, day], [dual, dual], [recover, recover]] {
            let mut fixture = self::fixture();
            let mut ledger = postfiat_types::LedgerState::new(vec![]);
            ledger.everyday_retirement_height = Some(112);
            fixture.signed.intent.owner_authorities = Some(roles);
            for (i, party) in [
                &mut fixture.signed.intent.party_0,
                &mut fixture.signed.intent.party_1,
            ]
            .into_iter()
            .enumerate()
            {
                let address = RootAddress::derive(
                    ChainHash::Sha3_384,
                    roots[i].public_key.as_slice().try_into().unwrap(),
                )
                .to_string();
                let account = ledger.ensure_account(&address);
                account.public_key_hex = Some(bytes_to_hex(&days[i].public_key));
                account.root_authority = Some(RootAuthority {
                    epoch: 1,
                    root_public_key_hex: bytes_to_hex(&roots[i].public_key),
                    everyday_scheme: EVERYDAY.algorithm_id().into(),
                    root_sequence: None,
                    free_edit: false,
                    protection_fees: 0,
                    spending: Default::default(),
                    epochs: vec![EverydayEpoch {
                        rotated_root: None,
                        epoch: 1,
                        everyday_scheme: EVERYDAY.algorithm_id().into(),
                        public_key_hex: bytes_to_hex(&days[i].public_key),
                        guard: roles[i] != day,
                        active_from_height: 1,
                        superseded_at_height: None,
                    }],
                });
                party.owner_address = address;
                party.owner_pubkey = if roles[i] == recover {
                    roots[i].public_key.clone()
                } else {
                    days[i].public_key.clone()
                };
                for key in party.asset_inputs.iter().chain(&party.fee_inputs) {
                    let obj = fixture.state.objects.get_mut(key).unwrap();
                    obj.owner_address = Some(party.owner_address.clone());
                    obj.owner_pubkey = days[i].public_key.clone();
                }
            }
            crate::tests::initialize_appointment_index(&mut ledger);
            let intent = &fixture.signed.intent;
            assert_eq!(
                postfiat_types::FastSwapIntentV1::decode_canonical(
                    &intent.canonical_bytes().unwrap()
                )
                .unwrap(),
                *intent
            );
            for (i, auth) in [
                &mut fixture.signed.authorization_0,
                &mut fixture.signed.authorization_1,
            ]
            .into_iter()
            .enumerate()
            {
                let body = intent.owner_signing_bytes(i as u8).unwrap();
                let party = if i == 0 {
                    &intent.party_0
                } else {
                    &intent.party_1
                };
                auth.public_key = party.owner_pubkey.clone();
                if roles[i] == day {
                    auth.algorithm_id = EVERYDAY.algorithm_id().into();
                    auth.signature = signature::sign(
                        EVERYDAY,
                        &days[i].private_key,
                        &everyday_lane_context(FASTSWAP_INTENT_CONTEXT_V1, 1),
                        &body,
                    )
                    .unwrap();
                } else {
                    let both = roles[i] == dual;
                    let approval = both.then(|| {
                        signature::sign(
                            EVERYDAY,
                            &days[i].private_key,
                            FASTSWAP_INTENT_CONTEXT_V1,
                            &deposit::signing_bytes(&body, 1, true, 0),
                        )
                        .unwrap()
                    });
                    let proof = signature::sign(
                        ROOT,
                        &roots[i].private_key,
                        FASTSWAP_INTENT_CONTEXT_V1,
                        &deposit::signing_bytes(&body, 1, both, u8::from(both)),
                    )
                    .unwrap();
                    auth.algorithm_id = ROOT.algorithm_id().into();
                    auth.signature = deposit::DepositWitness {
                        epoch: 1,
                        root_key: &roots[i].public_key,
                        everyday: approval.as_deref(),
                        root: &proof,
                    }
                    .encode_object();
                }
            }
            let check = |signed: &SignedFastSwapIntentV1, tip| {
                validate_fastswap_admission_inner(
                    &fixture.state,
                    Some(&ledger),
                    signed,
                    tip,
                    false,
                    false,
                )
            };
            let tip = if roles[0] == recover { 111 } else { 110 };
            let expected = check(&fixture.signed, tip).unwrap();
            assert_eq!(expected.effects.consumed.len(), 4);
            assert!(check(&fixture.signed, 221 - tip).is_err());
            let mut changed = fixture.signed.clone();
            changed.authorization_1.signature[0] ^= 1;
            assert_eq!(changed.swap_id().unwrap(), expected.swap_id);
            assert!(check(&changed, tip).is_err());
            changed = fixture.signed.clone();
            changed.intent.owner_authorities.as_mut().unwrap()[1] = Mode::Dual { epoch: 2 };
            assert_ne!(changed.swap_id().unwrap(), expected.swap_id);
            assert!(check(&changed, tip).is_err());
        }
    }

    #[test]
    fn second_leg_signature_substitution_fails_before_effects() {
        let mut fixture = fixture();
        fixture.signed.authorization_1.signature[0] ^= 1;
        assert_eq!(
            validate_fastswap_admission(&fixture.state, &fixture.signed, 110),
            Err(FastSwapAdmissionError::AuthorizationInvalid(1))
        );
    }

    #[test]
    fn one_reserved_input_rejects_the_complete_swap_without_mutation() {
        let mut fixture = fixture();
        let before = fixture.state.clone();
        let prepared = validate_fastswap_admission(&fixture.state, &fixture.signed, 110)
            .expect("initial admission");
        let key = fixture.signed.intent.party_0.asset_inputs[0];
        fixture.state.reservations.insert(
            key,
            FastSwapReservationV1 {
                swap_id: FastSwapIdV1([99; 48]),
                intent_id: prepared.intent_id,
                effects_digest: prepared.effects.digest().expect("digest"),
            },
        );
        assert_eq!(
            validate_fastswap_admission(&fixture.state, &fixture.signed, 110),
            Err(FastSwapAdmissionError::InputReserved(key))
        );
        assert_eq!(fixture.state.objects, before.objects);
    }

    #[test]
    fn quote_ratio_and_expiry_fail_closed() {
        let mut mispriced = fixture();
        mispriced
            .state
            .policy_snapshots
            .get_mut(&mispriced.signed.intent.policy_hash)
            .expect("policy")
            .price_numerator = 2;
        assert_eq!(
            validate_fastswap_admission(&mispriced.state, &mispriced.signed, 110),
            Err(FastSwapAdmissionError::Codec(
                FastSwapCodecError::NonCanonical("policy snapshot")
            ))
        );
        let fixture = fixture();
        assert_eq!(
            validate_fastswap_admission(&fixture.state, &fixture.signed, 121),
            Err(FastSwapAdmissionError::PolicyOutsideHeightWindow)
        );
    }

    #[test]
    fn authorization_required_asset_accepts_only_exact_live_holder_permit() {
        let mut fixture = fixture();
        let old_hash = fixture.signed.intent.party_1.offered_asset_rule_hash;
        let mut rule = fixture
            .state
            .asset_rules
            .remove(&old_hash)
            .expect("asset 1 rule");
        rule.requires_authorization = true;
        let new_hash = rule.rule_hash().expect("authorized rule hash");
        fixture.state.asset_rules.insert(new_hash, rule);
        fixture.signed.intent.party_1.offered_asset_rule_hash = new_hash;
        fixture.signed.intent.party_0.receives_asset_rule_hash = new_hash;

        assert_eq!(
            validate_asset_rules(&fixture.state, None, &fixture.signed, 110),
            Err(FastSwapAdmissionError::UnsupportedHolderPermit)
        );

        let mut permit = FastHolderPermitV1 {
            recovery_address: None,
            permit_id: FastHolderPermitIdV1::ZERO,
            asset_id: fixture.signed.intent.party_0.receives_asset_id,
            owner_pubkey: fixture.signed.intent.party_0.owner_pubkey.clone(),
            valid_from_height: 100,
            valid_through_height: 120,
            consensus_receipt_digest: FastSwapOpaqueHashV1([91; 48]),
        };
        permit.permit_id = permit.computed_id().expect("permit id");
        fixture.signed.intent.party_0.receives_holder_permit_id = Some(permit.permit_id);
        fixture
            .state
            .holder_permits
            .insert(permit.permit_id, permit.clone());
        validate_asset_rules(&fixture.state, None, &fixture.signed, 110)
            .expect("live exact permit");

        fixture
            .state
            .holder_permits
            .get_mut(&permit.permit_id)
            .expect("permit")
            .valid_through_height = 109;
        assert_eq!(
            validate_asset_rules(&fixture.state, None, &fixture.signed, 110),
            Err(FastSwapAdmissionError::UnsupportedHolderPermit)
        );
    }
}
