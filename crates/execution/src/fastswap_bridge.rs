use postfiat_crypto_provider::{
    address_from_public_key, bytes_to_hex, hash_bytes, hex_to_bytes, ml_dsa_65_verify_with_context,
};
use postfiat_types::{
    AssetDefinition, FastAssetDefinitionHashV1, FastAssetIdV1, FastAssetObjectV1, FastAssetRuleV1,
    FastLaneDepositReceiptV1, FastLaneExitCertificateV1, FastLaneExitClaimV1,
    FastLaneExitEffectsV1, FastLaneRedeemReceiptV1, FastLaneReserveBalanceV1, FastLaneStateV1,
    FastObjectIdV1, FastObjectKeyV1, FastObjectOriginV1, FastSwapCommitteeV1,
    FastSwapExitClaimIdV1, LedgerState, SignedFastLaneDepositV1, SignedFastLaneExitIntentV1,
    SignedFastLaneRedeemV1, FASTLANE_DEPOSIT_CONTEXT_V1, FASTLANE_EXIT_CONTEXT_V1,
    FASTLANE_EXIT_VOTE_CONTEXT_V1, FASTSWAP_ML_DSA_65,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FastLaneBridgeError {
    DomainMismatch,
    InvalidSignature,
    SourceKeyMismatch,
    InvalidSequence,
    ZeroAmount,
    InsufficientFee,
    AssetRuleMismatch,
    AssetRuleInactive,
    AssetDefinitionMismatch,
    AccountMissing,
    TrustlineMissing,
    TrustlineUnauthorized,
    TrustlineFrozen,
    HolderPermitInvalid,
    InsufficientBalance,
    AmountOverflow,
    DuplicateDeposit,
    DepositReceiptRejected,
    DepositObjectCollision,
    InvalidExit,
    ExitObjectMissing,
    ExitObjectReserved,
    ExitObjectFrozen,
    ExitOwnerMismatch,
    ExitAmountMismatch,
    ExitClaimCollision,
    ExitCertificateBelowQuorum,
    ExitCertificateMixed,
    UnknownExitValidator,
    InvalidExitVoteSignature,
    ExitClaimMismatch,
    ExitAlreadyRedeemed,
    RetiredCommitteeNotCheckpointed,
    DestinationLimitExceeded,
    SolvencyMismatch(FastAssetIdV1),
    Codec,
}

pub fn validate_fastlane_exit(
    state: &FastLaneStateV1,
    signed: &SignedFastLaneExitIntentV1,
) -> Result<FastLaneExitEffectsV1, FastLaneBridgeError> {
    validate_fastlane_exit_with_accounts(state, None, signed)
}

pub fn validate_fastlane_exit_with_accounts(
    state: &FastLaneStateV1,
    accounts: Option<&LedgerState>,
    signed: &SignedFastLaneExitIntentV1,
) -> Result<FastLaneExitEffectsV1, FastLaneBridgeError> {
    validate_fastlane_exit_at_height(state, accounts, signed, None)
}

pub fn validate_fastlane_exit_at_height(
    state: &FastLaneStateV1,
    accounts: Option<&LedgerState>,
    signed: &SignedFastLaneExitIntentV1,
    first_effective_height: Option<u64>,
) -> Result<FastLaneExitEffectsV1, FastLaneBridgeError> {
    check_exit_authorization(state, accounts, signed, None, first_effective_height)?;
    let intent = &signed.intent;
    let mut total = 0_u64;
    for key in &intent.inputs {
        let object = state
            .objects
            .get(key)
            .ok_or(FastLaneBridgeError::ExitObjectMissing)?;
        if state.reservations.contains_key(key) {
            return Err(FastLaneBridgeError::ExitObjectReserved);
        }
        if !matches!(
            object.control_state,
            postfiat_types::FastAssetControlStateV1::Spendable
        ) {
            return Err(FastLaneBridgeError::ExitObjectFrozen);
        }
        if !object.matches_owner(&intent.owner_address, &intent.owner_pubkey) {
            return Err(FastLaneBridgeError::ExitOwnerMismatch);
        }
        if object.asset_id != intent.asset_id || object.asset_rule_hash != intent.asset_rule_hash {
            return Err(FastLaneBridgeError::AssetRuleMismatch);
        }
        total = total
            .checked_add(object.amount_atoms)
            .ok_or(FastLaneBridgeError::AmountOverflow)?;
    }
    if total != intent.amount_atoms {
        return Err(FastLaneBridgeError::ExitAmountMismatch);
    }
    let exit_id = intent.exit_id().map_err(|_| FastLaneBridgeError::Codec)?;
    let mut claim_preimage = Vec::new();
    claim_preimage.extend_from_slice(&exit_id.0);
    claim_preimage.extend_from_slice(&intent.asset_id.0);
    claim_preimage.extend_from_slice(&intent.asset_rule_hash.0);
    claim_preimage.extend_from_slice(&intent.amount_atoms.to_be_bytes());
    append_string(&mut claim_preimage, &intent.destination_address)?;
    let claim_digest = hash_bytes("postfiat.fastlane.exit_claim_id.v1", &claim_preimage);
    let claim = FastLaneExitClaimV1 {
        owner_address: accounts
            .filter(|l| l.everyday_key_owners.is_some())
            .map(|_| intent.owner_address.clone()),
        exit_claim_id: FastSwapExitClaimIdV1(
            claim_digest
                .try_into()
                .map_err(|_| FastLaneBridgeError::Codec)?,
        ),
        committee: intent.committee.clone(),
        owner_pubkey: intent.owner_pubkey.clone(),
        destination_address: intent.destination_address.clone(),
        asset_id: intent.asset_id,
        asset_rule_hash: intent.asset_rule_hash,
        amount_atoms: intent.amount_atoms,
    };
    Ok(FastLaneExitEffectsV1 {
        exit_id,
        consumed: intent.inputs.clone(),
        claim,
    })
}

pub(super) fn inputs_name_owner<'a>(
    state: &FastLaneStateV1,
    inputs: impl Iterator<Item = &'a FastObjectKeyV1>,
    owner: &str,
) -> bool {
    let mut inputs = inputs.peekable();
    inputs.peek().is_some()
        && inputs.all(|key| {
            state
                .objects
                .get(key)
                .is_some_and(|object| object.owner_address.as_deref() == Some(owner))
        })
}

pub fn validate_fastlane_exit_authorization(
    state: &FastLaneStateV1,
    accounts: Option<&LedgerState>,
    signed: &SignedFastLaneExitIntentV1,
) -> Result<(), FastLaneBridgeError> {
    check_exit_authorization(state, accounts, signed, None, None)
}

/// Reissue a vote for the exact exit already recorded in the validator store.
pub fn validate_applied_fastlane_exit(
    state: &FastLaneStateV1,
    accounts: Option<&LedgerState>,
    signed: &SignedFastLaneExitIntentV1,
    effects: &FastLaneExitEffectsV1,
) -> Result<(), FastLaneBridgeError> {
    if signed
        .intent
        .exit_id()
        .map_err(|_| FastLaneBridgeError::Codec)?
        != effects.exit_id
    {
        return Err(FastLaneBridgeError::ExitClaimMismatch);
    }
    check_exit_authorization(state, accounts, signed, Some(effects), None)
}

fn check_exit_authorization(
    state: &FastLaneStateV1,
    accounts: Option<&LedgerState>,
    signed: &SignedFastLaneExitIntentV1,
    applied: Option<&FastLaneExitEffectsV1>,
    height: Option<u64>,
) -> Result<(), FastLaneBridgeError> {
    let intent = &signed.intent;
    if intent.committee != state.committee
        || intent.amount_atoms == 0
        || intent.destination_address.is_empty()
    {
        return Err(FastLaneBridgeError::InvalidExit);
    }
    let canonical = intent
        .canonical_bytes()
        .map_err(|_| FastLaneBridgeError::Codec)?;
    if let Some(ledger) = accounts.filter(|l| l.everyday_key_owners.is_some()) {
        if !postfiat_types::root_accounts::RootAddress::is_canonical(&intent.destination_address)
            || !match applied {
                Some(effects) => {
                    effects.claim.owner_address.as_ref() == Some(&intent.owner_address)
                        && effects.claim.owner_pubkey == intent.owner_pubkey
                        && effects.consumed == intent.inputs
                }
                None => inputs_name_owner(state, intent.inputs.iter(), &intent.owner_address),
            }
            || !crate::fastswap::verify_object_authority(
                ledger,
                &intent.owner_address,
                &signed.algorithm_id,
                &intent.owner_pubkey,
                FASTLANE_EXIT_CONTEXT_V1,
                &canonical,
                &signed.signature,
                height,
                applied.is_some(),
            )
        {
            return Err(FastLaneBridgeError::InvalidSignature);
        }
    } else if signed.algorithm_id != FASTSWAP_ML_DSA_65
        || address_from_public_key(&intent.owner_pubkey) != intent.owner_address
        || !ml_dsa_65_verify_with_context(
            &intent.owner_pubkey,
            &canonical,
            &signed.signature,
            FASTLANE_EXIT_CONTEXT_V1,
        )
    {
        return Err(FastLaneBridgeError::InvalidSignature);
    }
    let rule = state
        .asset_rules
        .get(&intent.asset_rule_hash)
        .ok_or(FastLaneBridgeError::AssetRuleMismatch)?;
    if !rule.fast_lane_enabled || rule.asset_id != intent.asset_id {
        return Err(FastLaneBridgeError::AssetRuleInactive);
    }
    Ok(())
}

pub fn apply_fastlane_exit(
    state: &mut FastLaneStateV1,
    effects: &FastLaneExitEffectsV1,
) -> Result<(), FastLaneBridgeError> {
    effects
        .canonical_bytes()
        .map_err(|_| FastLaneBridgeError::Codec)?;
    if let Some(existing) = state.exit_claims.get(&effects.claim.exit_claim_id) {
        return if existing == &effects.claim
            && effects
                .consumed
                .iter()
                .all(|key| !state.objects.contains_key(key))
        {
            Ok(())
        } else {
            Err(FastLaneBridgeError::ExitClaimCollision)
        };
    }
    let mut next = state.clone();
    let mut total = 0_u64;
    for key in &effects.consumed {
        if next.reservations.contains_key(key) {
            return Err(FastLaneBridgeError::ExitObjectReserved);
        }
        let object = next
            .objects
            .remove(key)
            .ok_or(FastLaneBridgeError::ExitObjectMissing)?;
        if object.owner_address != effects.claim.owner_address
            || !object.matches_owner(
                effects.claim.owner_address.as_deref().unwrap_or(""),
                &effects.claim.owner_pubkey,
            )
            || object.asset_id != effects.claim.asset_id
            || object.asset_rule_hash != effects.claim.asset_rule_hash
            || !matches!(
                object.control_state,
                postfiat_types::FastAssetControlStateV1::Spendable
            )
        {
            return Err(FastLaneBridgeError::ExitClaimMismatch);
        }
        total = total
            .checked_add(object.amount_atoms)
            .ok_or(FastLaneBridgeError::AmountOverflow)?;
    }
    if total != effects.claim.amount_atoms {
        return Err(FastLaneBridgeError::ExitAmountMismatch);
    }
    if next
        .exit_claims
        .insert(effects.claim.exit_claim_id, effects.claim.clone())
        .is_some()
    {
        return Err(FastLaneBridgeError::ExitClaimCollision);
    }
    *state = next;
    Ok(())
}

pub fn verify_fastlane_exit_certificate(
    committee: &FastSwapCommitteeV1,
    certificate: &FastLaneExitCertificateV1,
) -> Result<(), FastLaneBridgeError> {
    committee
        .validate()
        .map_err(|_| FastLaneBridgeError::ExitCertificateMixed)?;
    certificate
        .validate_canonical_order()
        .map_err(|_| FastLaneBridgeError::ExitCertificateMixed)?;
    if certificate.effects.claim.committee != committee.domain
        || certificate.votes.len() < usize::from(committee.domain.quorum)
    {
        return Err(FastLaneBridgeError::ExitCertificateBelowQuorum);
    }
    let exit_id = certificate.effects.exit_id;
    let effects_digest = certificate
        .effects
        .digest()
        .map_err(|_| FastLaneBridgeError::Codec)?;
    for vote in &certificate.votes {
        if vote.committee != committee.domain
            || vote.exit_id != exit_id
            || vote.effects_digest != effects_digest
        {
            return Err(FastLaneBridgeError::ExitCertificateMixed);
        }
        let validator = committee
            .validators
            .iter()
            .find(|row| row.validator_id == vote.validator_id)
            .ok_or(FastLaneBridgeError::UnknownExitValidator)?;
        if !committee.verify_member_signature(
            &validator.public_key,
            &vote
                .signing_bytes()
                .map_err(|_| FastLaneBridgeError::Codec)?,
            &vote.signature,
            FASTLANE_EXIT_VOTE_CONTEXT_V1,
        ) {
            return Err(FastLaneBridgeError::InvalidExitVoteSignature);
        }
    }
    Ok(())
}

pub fn execute_fastlane_redeem(
    ledger: &mut LedgerState,
    signed: &SignedFastLaneRedeemV1,
    committee: &FastSwapCommitteeV1,
    committee_redemption_authorized: bool,
) -> Result<FastLaneRedeemReceiptV1, FastLaneBridgeError> {
    audit_ledger_fixture!(
        ledger,
        "execute_fastlane_redeem",
        execute_fastlane_redeem(ledger, signed, committee, committee_redemption_authorized)
    );
    if signed.claim.committee != committee.domain
        || signed.exit_effects_qc.effects.claim != signed.claim
    {
        return Err(FastLaneBridgeError::ExitClaimMismatch);
    }
    // A retired signature alone cannot spend a migrated object. Require
    // the exact original record as well as the original committee's QC.
    let active = committee_redemption_authorized
        && ledger
            .fastswap_committees
            .last()
            .is_none_or(|current| current == committee);
    if !active {
        let carried = ledger.fastswap_committees.contains(committee)
            && crate::fastswap_checkpoint::latest_handoff(ledger)
                .is_some_and(|snapshot| snapshot.contains_claim(&signed.claim));
        if !carried {
            return Err(FastLaneBridgeError::RetiredCommitteeNotCheckpointed);
        }
    }
    verify_fastlane_exit_certificate(committee, &signed.exit_effects_qc)?;
    if ledger
        .redeemed_fast_lane_exit_claims
        .contains(&signed.claim.exit_claim_id)
    {
        return Err(FastLaneBridgeError::ExitAlreadyRedeemed);
    }

    let mut next = ledger.clone();
    debit_reserve(
        &mut next.fast_lane_reserves,
        signed.claim.asset_id,
        signed.claim.amount_atoms,
    )?;
    if signed.claim.asset_id == FastAssetIdV1::native_pft() {
        let account = next
            .account_mut(&signed.claim.destination_address)
            .ok_or(FastLaneBridgeError::AccountMissing)?;
        account.balance = account
            .balance
            .checked_add(signed.claim.amount_atoms)
            .ok_or(FastLaneBridgeError::AmountOverflow)?;
    } else {
        let asset_hex = bytes_to_hex(&signed.claim.asset_id.0);
        let requires_authorization = next
            .asset_definition(&asset_hex)
            .ok_or(FastLaneBridgeError::AssetDefinitionMismatch)?
            .requires_authorization;
        let line = next
            .trustlines
            .iter_mut()
            .find(|row| {
                row.account == signed.claim.destination_address && row.asset_id == asset_hex
            })
            .ok_or(FastLaneBridgeError::TrustlineMissing)?;
        if requires_authorization && !line.authorized {
            return Err(FastLaneBridgeError::TrustlineUnauthorized);
        }
        if line.frozen {
            return Err(FastLaneBridgeError::TrustlineFrozen);
        }
        line.balance = line
            .balance
            .checked_add(signed.claim.amount_atoms)
            .ok_or(FastLaneBridgeError::AmountOverflow)?;
        if line.balance > line.limit {
            return Err(FastLaneBridgeError::DestinationLimitExceeded);
        }
    }
    next.redeemed_fast_lane_exit_claims
        .push(signed.claim.exit_claim_id);
    next.redeemed_fast_lane_exit_claims.sort();
    *ledger = next;
    Ok(FastLaneRedeemReceiptV1 {
        exit_claim_id: signed.claim.exit_claim_id,
        accepted: true,
        code: "fastlane_exit_redeemed".to_owned(),
        destination_address: signed.claim.destination_address.clone(),
        asset_id: signed.claim.asset_id,
        amount_atoms: signed.claim.amount_atoms,
    })
}

pub fn asset_definition_hash(
    definition: &AssetDefinition,
) -> Result<FastAssetDefinitionHashV1, FastLaneBridgeError> {
    let asset_id = hex_to_bytes(&definition.asset_id)
        .map_err(|_| FastLaneBridgeError::AssetDefinitionMismatch)?;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(asset_id.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&asset_id);
    append_string(&mut bytes, &definition.issuer)?;
    append_string(&mut bytes, &definition.code)?;
    bytes.extend_from_slice(&definition.version.to_be_bytes());
    bytes.push(definition.precision);
    append_string(&mut bytes, &definition.display_name)?;
    match definition.max_supply {
        Some(value) => {
            bytes.push(1);
            bytes.extend_from_slice(&value.to_be_bytes());
        }
        None => bytes.push(0),
    }
    bytes.push(u8::from(definition.requires_authorization));
    bytes.push(u8::from(definition.freeze_enabled));
    bytes.push(u8::from(definition.clawback_enabled));
    let digest = hash_bytes("postfiat.fastlane.asset_definition.v1", &bytes);
    Ok(FastAssetDefinitionHashV1(
        digest.try_into().map_err(|_| FastLaneBridgeError::Codec)?,
    ))
}

pub fn execute_fastlane_deposit(
    ledger: &mut LedgerState,
    signed: &SignedFastLaneDepositV1,
    expected_domain: &postfiat_types::FastSwapChainDomainV1,
    rule: &FastAssetRuleV1,
    finalized_height: u64,
) -> Result<FastLaneDepositReceiptV1, FastLaneBridgeError> {
    execute_fastlane_deposit_with_compatibility(
        ledger,
        signed,
        expected_domain,
        rule,
        finalized_height,
        crate::AssetExecutionCompatibility::strict(),
    )
}

pub fn execute_fastlane_deposit_with_compatibility(
    ledger: &mut LedgerState,
    signed: &SignedFastLaneDepositV1,
    expected_domain: &postfiat_types::FastSwapChainDomainV1,
    rule: &FastAssetRuleV1,
    finalized_height: u64,
    compatibility: crate::AssetExecutionCompatibility,
) -> Result<FastLaneDepositReceiptV1, FastLaneBridgeError> {
    audit_ledger_fixture!(
        ledger,
        "execute_fastlane_deposit_with_compatibility",
        execute_fastlane_deposit_with_compatibility(
            ledger,
            signed,
            expected_domain,
            rule,
            finalized_height,
            compatibility
        )
    );
    if compatibility.fee_schedule_v1_active(finalized_height) {
        let transaction = postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::Deposit {
                signed: signed.clone(),
            },
        };
        if crate::fastlane_primary::deposit_floor_v1(&transaction)
            .is_none_or(|required| signed.deposit.fee_pft < required)
        {
            return Err(FastLaneBridgeError::InsufficientFee);
        }
    }
    apply_fastlane_deposit_after_fee_check(
        ledger,
        signed,
        expected_domain,
        rule,
        finalized_height,
        compatibility,
    )
}

pub(super) fn apply_fastlane_deposit_after_fee_check(
    ledger: &mut LedgerState,
    signed: &SignedFastLaneDepositV1,
    expected_domain: &postfiat_types::FastSwapChainDomainV1,
    rule: &FastAssetRuleV1,
    finalized_height: u64,
    compatibility: crate::AssetExecutionCompatibility,
) -> Result<FastLaneDepositReceiptV1, FastLaneBridgeError> {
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
        return Err(FastLaneBridgeError::InvalidSignature);
    }

    if &deposit.domain != expected_domain {
        return Err(FastLaneBridgeError::DomainMismatch);
    }
    if deposit.amount_atoms == 0 || deposit.fee_pft == 0 {
        return Err(FastLaneBridgeError::ZeroAmount);
    }
    let root_debit = if signed.algorithm_id == postfiat_types::root_accounts::ROOT.algorithm_id() {
        let hash = compatibility
            .deposit_account_hash
            .filter(|_| cfg!(feature = "new-devnet-accounts"))
            .ok_or(FastLaneBridgeError::InvalidSignature)?;
        Some(
            crate::deposit_authority::VerifiedDeposit::verify(
                hash,
                ledger,
                &deposit.source_address,
                &deposit.source_pubkey,
                &deposit
                    .signing_bytes()
                    .map_err(|_| FastLaneBridgeError::Codec)?,
                &signed.signature,
                finalized_height,
                deposit.sequence,
                (!compatibility.fee_schedule_v1_active(finalized_height))
                    .then_some(deposit.fee_pft),
            )
            .ok_or(FastLaneBridgeError::InvalidSignature)?,
        )
    } else {
        None
    };
    if root_accounts_active {
        if root_debit.is_none()
            && (!postfiat_types::root_accounts::everyday_scheme(&signed.algorithm_id)
                .is_some_and(|s| ledger.allows_appointment(s, finalized_height))
                || ledger
                    .account(&deposit.source_address)
                    .is_some_and(|a| a.spending_guard_enabled())
                || !crate::verify_lane_account(
                    ledger,
                    &deposit.source_address,
                    &signed.algorithm_id,
                    &deposit.source_pubkey,
                    FASTLANE_DEPOSIT_CONTEXT_V1,
                    &deposit
                        .signing_bytes()
                        .map_err(|_| FastLaneBridgeError::Codec)?,
                    &signed.signature,
                ))
        {
            return Err(FastLaneBridgeError::InvalidSignature);
        }
    } else {
        if signed.algorithm_id != FASTSWAP_ML_DSA_65
            || !ml_dsa_65_verify_with_context(
                &deposit.source_pubkey,
                &deposit
                    .signing_bytes()
                    .map_err(|_| FastLaneBridgeError::Codec)?,
                &signed.signature,
                FASTLANE_DEPOSIT_CONTEXT_V1,
            )
        {
            return Err(FastLaneBridgeError::InvalidSignature);
        }
        if address_from_public_key(&deposit.source_pubkey) != deposit.source_address {
            return Err(FastLaneBridgeError::SourceKeyMismatch);
        }
    }
    let owner_address = if root_accounts_active {
        Some(
            crate::appointed_object_owner(ledger, &bytes_to_hex(&deposit.destination_owner_pubkey))
                .ok_or(FastLaneBridgeError::AccountMissing)?,
        )
    } else {
        None
    };
    if rule.asset_id != deposit.asset_id
        || rule.rule_hash().map_err(|_| FastLaneBridgeError::Codec)? != deposit.asset_rule_hash
    {
        return Err(FastLaneBridgeError::AssetRuleMismatch);
    }
    if !rule.fast_lane_enabled
        || finalized_height < rule.valid_from_height
        || finalized_height > rule.valid_through_height
    {
        return Err(FastLaneBridgeError::AssetRuleInactive);
    }
    match (
        rule.requires_authorization,
        deposit.destination_holder_permit_id,
    ) {
        (false, None) => {}
        (false, Some(_)) | (true, None) => return Err(FastLaneBridgeError::HolderPermitInvalid),
        (true, Some(permit_id)) => {
            let permit = ledger
                .fast_lane_holder_permits
                .iter()
                .find(|permit| permit.permit_id == permit_id)
                .ok_or(FastLaneBridgeError::HolderPermitInvalid)?;
            if permit.computed_id().ok() != Some(permit_id)
                || permit.asset_id != deposit.asset_id
                || !crate::fastswap::permit_owner_matches(
                    Some(ledger),
                    permit,
                    &deposit.destination_owner_pubkey,
                    owner_address.as_deref().unwrap_or(""),
                )
                || finalized_height < permit.valid_from_height
                || finalized_height > permit.valid_through_height
                || ledger
                    .revoked_fast_lane_holder_permits
                    .get(&bytes_to_hex(&permit_id.0))
                    .is_some_and(|revoked_at| finalized_height >= *revoked_at)
            {
                return Err(FastLaneBridgeError::HolderPermitInvalid);
            }
        }
    }
    // Train A: once the asset gate is active, the destination's current
    // eligibility is decided by the central gate before anything is written.
    if compatibility.asset_gate_v1_active(finalized_height)
        && deposit.asset_id != FastAssetIdV1::native_pft()
    {
        let asset = ledger
            .asset_definition(&bytes_to_hex(&deposit.asset_id.0))
            .ok_or(FastLaneBridgeError::AssetDefinitionMismatch)?;
        let destination = owner_address
            .clone()
            .unwrap_or_else(|| address_from_public_key(&deposit.destination_owner_pubkey));
        if !matches!(
            crate::asset_gate(
                ledger,
                asset,
                Some(&deposit.source_address),
                Some(&destination),
                crate::AssetMovementOpKind::FastLaneDeposit,
                finalized_height,
            ),
            crate::AssetGateOutcome::Allow
        ) {
            return Err(FastLaneBridgeError::TrustlineUnauthorized);
        }
    }
    let deposit_id = match &root_debit {
        Some(verified) => {
            postfiat_types::FastSwapDepositIdV1(verified.object_id(b"postfiat.fastlane-deposit.v2"))
        }
        None => deposit
            .deposit_id()
            .map_err(|_| FastLaneBridgeError::Codec)?,
    };
    if ledger
        .fast_lane_deposit_receipts
        .iter()
        .any(|receipt| receipt.deposit_id == deposit_id)
    {
        return Err(FastLaneBridgeError::DuplicateDeposit);
    }

    let mut next = ledger.clone();
    let account_index = next
        .account_position(&deposit.source_address)
        .ok_or(FastLaneBridgeError::AccountMissing)?;
    let account = &next.accounts[account_index];
    if root_debit.is_none() && account.sequence.checked_add(1) != Some(deposit.sequence) {
        return Err(FastLaneBridgeError::InvalidSequence);
    }
    if root_debit.is_none()
        && account
            .public_key_hex
            .as_ref()
            .is_some_and(|value| value != &bytes_to_hex(&deposit.source_pubkey))
    {
        return Err(FastLaneBridgeError::SourceKeyMismatch);
    }
    if deposit.asset_id == FastAssetIdV1::native_pft() {
        let debit = deposit
            .amount_atoms
            .checked_add(deposit.fee_pft)
            .ok_or(FastLaneBridgeError::AmountOverflow)?;
        let account = &mut next.accounts[account_index];
        account.balance = account
            .balance
            .checked_sub(debit)
            .ok_or(FastLaneBridgeError::InsufficientBalance)?;
        if root_debit.is_none() {
            account.sequence = deposit.sequence;
        }
    } else {
        let asset_id_hex = bytes_to_hex(&deposit.asset_id.0);
        let definition = next
            .asset_definition(&asset_id_hex)
            .ok_or(FastLaneBridgeError::AssetDefinitionMismatch)?;
        if asset_definition_hash(definition)? != rule.asset_definition_hash
            || definition.issuer != rule.issuer_address
            || definition.requires_authorization != rule.requires_authorization
            || definition.freeze_enabled != rule.freeze_enabled
            || definition.clawback_enabled != rule.clawback_enabled
        {
            return Err(FastLaneBridgeError::AssetDefinitionMismatch);
        }
        let line_index = next
            .trustlines
            .iter()
            .position(|line| {
                line.account == deposit.source_address && line.asset_id == asset_id_hex
            })
            .ok_or(FastLaneBridgeError::TrustlineMissing)?;
        if rule.requires_authorization && !next.trustlines[line_index].authorized {
            return Err(FastLaneBridgeError::TrustlineUnauthorized);
        }
        if next.trustlines[line_index].frozen {
            return Err(FastLaneBridgeError::TrustlineFrozen);
        }
        next.trustlines[line_index].balance = next.trustlines[line_index]
            .balance
            .checked_sub(deposit.amount_atoms)
            .ok_or(FastLaneBridgeError::InsufficientBalance)?;
        let account = &mut next.accounts[account_index];
        account.balance = account
            .balance
            .checked_sub(deposit.fee_pft)
            .ok_or(FastLaneBridgeError::InsufficientBalance)?;
        if root_debit.is_none() {
            account.sequence = deposit.sequence;
        }
    }
    if root_accounts_active {
        let account = &mut next.accounts[account_index];
        if account.balance < crate::ACCOUNT_RESERVE {
            return Err(FastLaneBridgeError::InsufficientBalance);
        }
        if let Some(verified) = root_debit {
            verified.commit(account, finalized_height, deposit.sequence);
        } else {
            let auth = account
                .root_authority
                .as_mut()
                .ok_or(FastLaneBridgeError::SourceKeyMismatch)?;
            let native = u128::from(deposit.fee_pft)
                + if deposit.asset_id == FastAssetIdV1::native_pft() {
                    u128::from(deposit.amount_atoms)
                } else {
                    0
                };
            auth.spending = auth
                .spending
                .after_debit(
                    finalized_height,
                    compatibility.account_window_blocks,
                    native,
                )
                .map_err(|_| FastLaneBridgeError::InsufficientBalance)?;
        }
    }
    add_reserve(
        &mut next.fast_lane_reserves,
        deposit.asset_id,
        deposit.amount_atoms,
    )?;
    let initial_object_key = initial_deposit_object_key(deposit_id, deposit)?;
    let receipt = FastLaneDepositReceiptV1 {
        owner_address,
        deposit_id,
        accepted: true,
        code: "fastlane_deposit_applied".to_owned(),
        destination_owner_pubkey: deposit.destination_owner_pubkey.clone(),
        asset_id: deposit.asset_id,
        asset_rule_hash: deposit.asset_rule_hash,
        amount_atoms: deposit.amount_atoms,
        initial_object_key,
    };
    next.fast_lane_deposit_receipts.push(receipt.clone());
    *ledger = next;
    Ok(receipt)
}

pub fn import_finalized_fastlane_deposit(
    state: &mut FastLaneStateV1,
    receipt: &FastLaneDepositReceiptV1,
) -> Result<(), FastLaneBridgeError> {
    if !receipt.accepted || receipt.code != "fastlane_deposit_applied" {
        return Err(FastLaneBridgeError::DepositReceiptRejected);
    }
    if state.imported_deposits.contains(&receipt.deposit_id) {
        if let Some(existing) = state.objects.get(&receipt.initial_object_key) {
            if existing.owner_address != receipt.owner_address
                || existing.asset_id != receipt.asset_id
                || existing.asset_rule_hash != receipt.asset_rule_hash
                || existing.amount_atoms != receipt.amount_atoms
                || existing.owner_pubkey != receipt.destination_owner_pubkey
            {
                return Err(FastLaneBridgeError::DuplicateDeposit);
            }
        }
        // An absent initial object is the expected state after a finalized
        // swap or exit consumes it. `imported_deposits` is durable and the
        // receipt comes from canonical consensus state, so replay must verify
        // without resurrecting the already-consumed object.
        return Ok(());
    }
    if state.objects.contains_key(&receipt.initial_object_key) {
        return Err(FastLaneBridgeError::DepositObjectCollision);
    }
    let rule = state
        .asset_rules
        .get(&receipt.asset_rule_hash)
        .ok_or(FastLaneBridgeError::AssetRuleMismatch)?;
    if rule.asset_id != receipt.asset_id || !rule.fast_lane_enabled {
        return Err(FastLaneBridgeError::AssetRuleMismatch);
    }
    state.objects.insert(
        receipt.initial_object_key,
        FastAssetObjectV1 {
            owner_address: receipt.owner_address.clone(),
            key: receipt.initial_object_key,
            owner_pubkey: receipt.destination_owner_pubkey.clone(),
            asset_id: receipt.asset_id,
            asset_rule_hash: receipt.asset_rule_hash,
            amount_atoms: receipt.amount_atoms,
            control_state: postfiat_types::FastAssetControlStateV1::Spendable,
            origin: FastObjectOriginV1::Deposit {
                deposit_id: receipt.deposit_id,
            },
        },
    );
    state.imported_deposits.insert(receipt.deposit_id);
    Ok(())
}

pub fn verify_fastlane_solvency(
    ledger: &LedgerState,
    state: &FastLaneStateV1,
) -> Result<(), FastLaneBridgeError> {
    let mut liabilities = BTreeMap::<FastAssetIdV1, u128>::new();
    for object in state.objects.values() {
        add_total(
            &mut liabilities,
            object.asset_id,
            u128::from(object.amount_atoms),
        )?;
    }
    let redeemed = ledger
        .redeemed_fast_lane_exit_claims
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    for claim in state.exit_claims.values() {
        if redeemed.contains(&claim.exit_claim_id) {
            continue;
        }
        add_total(
            &mut liabilities,
            claim.asset_id,
            u128::from(claim.amount_atoms),
        )?;
    }
    for (asset_id, amount) in &state.pending_fee_burns {
        add_total(&mut liabilities, *asset_id, *amount)?;
    }
    let reserves = ledger
        .fast_lane_reserves
        .iter()
        .map(|reserve| (reserve.asset_id, reserve.amount_atoms))
        .collect::<BTreeMap<_, _>>();
    let assets = reserves
        .keys()
        .chain(liabilities.keys())
        .copied()
        .collect::<BTreeSet<_>>();
    for asset in assets {
        if reserves.get(&asset).copied().unwrap_or(0)
            != liabilities.get(&asset).copied().unwrap_or(0)
        {
            return Err(FastLaneBridgeError::SolvencyMismatch(asset));
        }
    }
    Ok(())
}

fn initial_deposit_object_key(
    deposit_id: postfiat_types::FastSwapDepositIdV1,
    deposit: &postfiat_types::FastLaneDepositV1,
) -> Result<FastObjectKeyV1, FastLaneBridgeError> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&deposit_id.0);
    bytes.extend_from_slice(&deposit.asset_id.0);
    bytes.extend_from_slice(&deposit.asset_rule_hash.0);
    bytes.extend_from_slice(&deposit.amount_atoms.to_be_bytes());
    bytes.extend_from_slice(&(deposit.destination_owner_pubkey.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&deposit.destination_owner_pubkey);
    let digest = hash_bytes("postfiat.fastlane.deposit_object.v1", &bytes);
    Ok(FastObjectKeyV1 {
        object_id: FastObjectIdV1(
            digest[..32]
                .try_into()
                .map_err(|_| FastLaneBridgeError::Codec)?,
        ),
        version: 1,
    })
}

fn add_reserve(
    reserves: &mut postfiat_types::LedgerVec<FastLaneReserveBalanceV1>,
    asset_id: FastAssetIdV1,
    amount: u64,
) -> Result<(), FastLaneBridgeError> {
    if let Some(reserve) = reserves.iter_mut().find(|row| row.asset_id == asset_id) {
        reserve.amount_atoms = reserve
            .amount_atoms
            .checked_add(u128::from(amount))
            .ok_or(FastLaneBridgeError::AmountOverflow)?;
    } else {
        reserves.push(FastLaneReserveBalanceV1 {
            asset_id,
            amount_atoms: u128::from(amount),
        });
        reserves.sort_by_key(|row| row.asset_id);
    }
    Ok(())
}

fn debit_reserve(
    reserves: &mut postfiat_types::LedgerVec<FastLaneReserveBalanceV1>,
    asset_id: FastAssetIdV1,
    amount: u64,
) -> Result<(), FastLaneBridgeError> {
    let reserve = reserves
        .iter_mut()
        .find(|row| row.asset_id == asset_id)
        .ok_or(FastLaneBridgeError::InsufficientBalance)?;
    reserve.amount_atoms = reserve
        .amount_atoms
        .checked_sub(u128::from(amount))
        .ok_or(FastLaneBridgeError::InsufficientBalance)?;
    Ok(())
}

fn add_total(
    totals: &mut BTreeMap<FastAssetIdV1, u128>,
    asset_id: FastAssetIdV1,
    amount: u128,
) -> Result<(), FastLaneBridgeError> {
    let total = totals.entry(asset_id).or_default();
    *total = total
        .checked_add(amount)
        .ok_or(FastLaneBridgeError::AmountOverflow)?;
    Ok(())
}

fn append_string(output: &mut Vec<u8>, value: &str) -> Result<(), FastLaneBridgeError> {
    let length: u32 = value
        .len()
        .try_into()
        .map_err(|_| FastLaneBridgeError::Codec)?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(value.as_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::{ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context};
    use postfiat_types::{
        Account, FastHolderPermitIdV1, FastHolderPermitV1, FastLaneExitCertificateV1,
        FastLaneExitIntentV1, FastLaneExitVoteV1, FastSwapCommitteeDomainV1,
        FastSwapCommitteeRootV1, FastSwapCommitteeV1, FastSwapOpaqueHashV1, FastSwapValidatorV1,
        TrustLine, FASTLANE_EXIT_CONTEXT_V1, FASTLANE_EXIT_VOTE_CONTEXT_V1,
        FASTSWAP_SCHEMA_VERSION_V1,
    };

    fn domain() -> postfiat_types::FastSwapChainDomainV1 {
        postfiat_types::FastSwapChainDomainV1 {
            chain_id: "postfiat-fastlane-test".to_owned(),
            genesis_hash: FastSwapOpaqueHashV1([1; 48]),
            protocol_version: 1,
        }
    }

    fn state(rule: FastAssetRuleV1) -> FastLaneStateV1 {
        let rule_hash = rule.rule_hash().expect("rule hash");
        FastLaneStateV1 {
            schema_version: 1,
            committee: FastSwapCommitteeDomainV1 {
                chain: domain(),
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
                committee_epoch: 1,
                committee_root: FastSwapCommitteeRootV1([2; 48]),
                validator_count: 6,
                quorum: 5,
            },
            objects: BTreeMap::new(),
            reservations: BTreeMap::new(),
            swaps: BTreeMap::new(),
            imported_deposits: BTreeSet::new(),
            exit_claims: BTreeMap::new(),
            terminal_tombstones: BTreeMap::new(),
            asset_rules: BTreeMap::from([(rule_hash, rule)]),
            holder_permits: BTreeMap::new(),
            revoked_holder_permits: BTreeMap::new(),
            policy_snapshots: BTreeMap::new(),
            prepare_fences: BTreeMap::new(),
            pending_fee_burns: BTreeMap::new(),
            anchored_checkpoints: BTreeSet::new(),
        }
    }

    fn committee() -> (FastSwapCommitteeV1, Vec<Vec<u8>>) {
        let pairs = (0..6)
            .map(|index| ml_dsa_65_keygen_from_seed(&[index + 20; 32]))
            .collect::<Vec<_>>();
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: domain(),
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
                committee_epoch: 1,
                committee_root: FastSwapCommitteeRootV1::ZERO,
                validator_count: 6,
                quorum: 5,
            },
            validators: pairs
                .iter()
                .enumerate()
                .map(|(index, pair)| FastSwapValidatorV1 {
                    validator_id: format!("validator-{index}"),
                    public_key: pair.public_key.clone(),
                })
                .collect(),
        };
        committee.domain.committee_root = committee.computed_root().expect("committee root");
        let private_keys = pairs
            .into_iter()
            .map(|pair| pair.private_key.to_vec())
            .collect();
        (committee, private_keys)
    }

    #[test]
    fn issued_deposit_debits_trustline_credits_reserve_and_imports_once() {
        let owner = ml_dsa_65_keygen_from_seed(&[7; 32]);
        let issuer = ml_dsa_65_keygen_from_seed(&[8; 32]);
        let owner_address = address_from_public_key(&owner.public_key);
        let issuer_address = address_from_public_key(&issuer.public_key);
        let mut definition =
            AssetDefinition::new(&domain().chain_id, issuer_address.clone(), "USD", 1, 6)
                .expect("asset");
        definition.requires_authorization = true;
        let asset_bytes: [u8; 48] = hex_to_bytes(&definition.asset_id)
            .expect("asset hex")
            .try_into()
            .expect("asset width");
        let asset_id = FastAssetIdV1(asset_bytes);
        let rule = FastAssetRuleV1 {
            asset_id,
            asset_definition_hash: asset_definition_hash(&definition).expect("definition hash"),
            issuer_address: issuer_address.clone(),
            issuer_control_pubkey: issuer.public_key,
            requires_authorization: true,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 100,
            valid_through_height: 200,
        };
        let rule_hash = rule.rule_hash().expect("rule hash");
        let mut line = TrustLine::new(
            owner_address.clone(),
            issuer_address,
            definition.asset_id.clone(),
            1_000,
            0,
        )
        .expect("trustline");
        line.balance = 50;
        line.authorized = true;
        let mut ledger = LedgerState::new_with_assets(
            vec![Account {
                root_authority: None,
                address: owner_address.clone(),
                balance: 100,
                sequence: 0,
                public_key_hex: Some(bytes_to_hex(&owner.public_key)),
                flags: 0,
            }],
            vec![definition],
            vec![line],
        );
        let mut permit = FastHolderPermitV1 {
            recovery_address: None,
            permit_id: FastHolderPermitIdV1::ZERO,
            asset_id,
            owner_pubkey: owner.public_key.clone(),
            valid_from_height: 100,
            valid_through_height: 200,
            consensus_receipt_digest: FastSwapOpaqueHashV1([10; 48]),
        };
        permit.permit_id = permit.computed_id().expect("permit id");
        let deposit = postfiat_types::FastLaneDepositV1 {
            everyday_intent: None,
            domain: domain(),
            source_address: owner_address,
            source_pubkey: owner.public_key.clone(),
            sequence: 1,
            fee_pft: 2,
            destination_owner_pubkey: owner.public_key.clone(),
            destination_holder_permit_id: Some(permit.permit_id),
            asset_id,
            asset_rule_hash: rule_hash,
            amount_atoms: 20,
            nonce: [9; 32],
        };
        let signed = SignedFastLaneDepositV1 {
            signature: ml_dsa_65_sign_with_context(
                &owner.private_key,
                &deposit.signing_bytes().expect("deposit bytes"),
                FASTLANE_DEPOSIT_CONTEXT_V1,
            )
            .expect("deposit sign"),
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            deposit,
        };
        let before = ledger.clone();
        assert_eq!(
            execute_fastlane_deposit(&mut ledger, &signed, &domain(), &rule, 110),
            Err(FastLaneBridgeError::HolderPermitInvalid)
        );
        assert_eq!(ledger, before);
        ledger.fast_lane_holder_permits.push(permit);
        let receipt =
            execute_fastlane_deposit(&mut ledger, &signed, &domain(), &rule, 110).expect("deposit");
        assert_eq!(ledger.accounts[0].balance, 98);
        assert_eq!(ledger.accounts[0].sequence, 1);
        assert_eq!(ledger.trustlines[0].balance, 30);
        assert_eq!(ledger.fast_lane_reserves[0].amount_atoms, 20);

        let mut fast_state = state(rule);
        import_finalized_fastlane_deposit(&mut fast_state, &receipt).expect("import");
        let after = fast_state.clone();
        import_finalized_fastlane_deposit(&mut fast_state, &receipt).expect("idempotent import");
        assert_eq!(fast_state, after);
        verify_fastlane_solvency(&ledger, &fast_state).expect("solvent");
        ledger.fast_lane_reserves[0].amount_atoms -= 1;
        assert!(matches!(
            verify_fastlane_solvency(&ledger, &fast_state),
            Err(FastLaneBridgeError::SolvencyMismatch(id)) if id == asset_id
        ));
        ledger.fast_lane_reserves[0].amount_atoms += 1;
        let mut conflicting = receipt.clone();
        conflicting.amount_atoms += 1;
        assert_eq!(
            import_finalized_fastlane_deposit(&mut fast_state, &conflicting),
            Err(FastLaneBridgeError::DuplicateDeposit),
            "a live initial object still detects a conflicting replay"
        );
        fast_state.objects.remove(&receipt.initial_object_key);
        let consumed = fast_state.clone();
        import_finalized_fastlane_deposit(&mut fast_state, &receipt)
            .expect("consumed deposit replay is idempotent");
        assert_eq!(
            fast_state, consumed,
            "replay must not resurrect a consumed object"
        );
    }

    #[test]
    fn rejected_or_invalid_deposit_never_mutates_ledger_or_fast_state() {
        let owner = ml_dsa_65_keygen_from_seed(&[3; 32]);
        let native = FastAssetIdV1::native_pft();
        let rule = FastAssetRuleV1 {
            asset_id: native,
            asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
            issuer_address: "native".to_owned(),
            issuer_control_pubkey: vec![1],
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 1,
            valid_through_height: 100,
        };
        let address = address_from_public_key(&owner.public_key);
        let mut ledger = LedgerState::new(vec![Account {
            root_authority: None,
            address: address.clone(),
            balance: 5,
            sequence: 0,
            public_key_hex: Some(bytes_to_hex(&owner.public_key)),
            flags: 0,
        }]);
        let before = ledger.clone();
        let deposit = postfiat_types::FastLaneDepositV1 {
            everyday_intent: None,
            domain: domain(),
            source_address: address,
            source_pubkey: owner.public_key,
            sequence: 1,
            fee_pft: 1,
            destination_owner_pubkey: vec![7; 64],
            destination_holder_permit_id: None,
            asset_id: native,
            asset_rule_hash: rule.rule_hash().expect("rule"),
            amount_atoms: 5,
            nonce: [4; 32],
        };
        let signed = SignedFastLaneDepositV1 {
            deposit,
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            signature: vec![0; 3],
        };
        assert_eq!(
            execute_fastlane_deposit(&mut ledger, &signed, &domain(), &rule, 10),
            Err(FastLaneBridgeError::InvalidSignature)
        );
        assert_eq!(ledger, before);
    }

    fn certified_exit() -> (
        LedgerState,
        FastLaneStateV1,
        FastSwapCommitteeV1,
        Vec<Vec<u8>>,
        SignedFastLaneRedeemV1,
    ) {
        let owner = ml_dsa_65_keygen_from_seed(&[11; 32]);
        let owner_address = address_from_public_key(&owner.public_key);
        let native = FastAssetIdV1::native_pft();
        let rule = FastAssetRuleV1 {
            asset_id: native,
            asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
            issuer_address: "native".to_owned(),
            issuer_control_pubkey: vec![1],
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 1,
            valid_through_height: 1_000,
        };
        let rule_hash = rule.rule_hash().expect("rule hash");
        let (committee, private_keys) = committee();
        let key = FastObjectKeyV1 {
            object_id: FastObjectIdV1([12; 32]),
            version: 1,
        };
        let mut fast_state = state(rule);
        fast_state.committee = committee.domain.clone();
        fast_state.objects.insert(
            key,
            FastAssetObjectV1 {
                owner_address: None,
                key,
                owner_pubkey: owner.public_key.clone(),
                asset_id: native,
                asset_rule_hash: rule_hash,
                amount_atoms: 10,
                control_state: postfiat_types::FastAssetControlStateV1::Spendable,
                origin: FastObjectOriginV1::Deposit {
                    deposit_id: postfiat_types::FastSwapDepositIdV1([13; 48]),
                },
            },
        );
        let mut ledger = LedgerState::new(vec![Account {
            root_authority: None,
            address: owner_address.clone(),
            balance: 5,
            sequence: 0,
            public_key_hex: Some(bytes_to_hex(&owner.public_key)),
            flags: 0,
        }]);
        ledger.fast_lane_reserves.push(FastLaneReserveBalanceV1 {
            asset_id: native,
            amount_atoms: 10,
        });
        verify_fastlane_solvency(&ledger, &fast_state).expect("initial solvency");

        let intent = FastLaneExitIntentV1 {
            committee: committee.domain.clone(),
            owner_address: owner_address.clone(),
            owner_pubkey: owner.public_key.clone(),
            inputs: vec![key],
            asset_id: native,
            asset_rule_hash: rule_hash,
            amount_atoms: 10,
            destination_address: owner_address,
            nonce: [14; 32],
        };
        let signed = SignedFastLaneExitIntentV1 {
            signature: ml_dsa_65_sign_with_context(
                &owner.private_key,
                &intent.canonical_bytes().expect("intent bytes"),
                FASTLANE_EXIT_CONTEXT_V1,
            )
            .expect("exit signature"),
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            intent,
        };
        #[cfg(feature = "new-devnet-accounts")]
        {
            use postfiat_crypto_provider::signature::{keygen_from_seed, sign};
            use postfiat_types::root_accounts::{everyday_lane_context, RootAddress, EVERYDAY};
            let root = RootAddress([8; 32]).to_string();
            let mut state = fast_state.clone();
            let mut root_ledger = LedgerState::new(vec![Account::new(&root, 1000, None)]);
            let keys: Vec<_> = [1, 2]
                .into_iter()
                .map(|b| keygen_from_seed(EVERYDAY, &[b; 32]).unwrap())
                .collect();
            let obj = state.objects.get_mut(&key).unwrap();
            obj.owner_address = Some(root.clone());
            obj.owner_pubkey.clone_from(&keys[0].public_key);
            let mut retired = None;
            for (i, signer) in keys.iter().enumerate() {
                let epoch = (i + 1) as u64;
                let a = root_ledger.account_mut(&root).unwrap();
                a.public_key_hex = Some(bytes_to_hex(&signer.public_key));
                a.root_authority = Some(postfiat_types::RootAuthority {
                    root_sequence: None,
                    spending: Default::default(),
                    epochs: Vec::new(),
                    free_edit: false,
                    protection_fees: 0,
                    root_public_key_hex: "00".repeat(64),
                    everyday_scheme: EVERYDAY.algorithm_id().into(),
                    epoch,
                });
                crate::tests::initialize_appointment_index(&mut root_ledger);
                if let Some(old) = retired.as_ref() {
                    assert!(
                        validate_fastlane_exit_with_accounts(&state, Some(&root_ledger), old)
                            .is_err()
                    );
                }
                assert!(
                    validate_fastlane_exit_with_accounts(&state, Some(&root_ledger), &signed)
                        .is_err()
                );
                let mut exit = signed.clone();
                exit.algorithm_id = EVERYDAY.algorithm_id().into();
                exit.intent.owner_address.clone_from(&root);
                exit.intent.destination_address.clone_from(&root);
                exit.intent.owner_pubkey.clone_from(&signer.public_key);
                exit.signature = sign(
                    EVERYDAY,
                    &signer.private_key,
                    &everyday_lane_context(FASTLANE_EXIT_CONTEXT_V1, epoch),
                    &exit.intent.canonical_bytes().unwrap(),
                )
                .unwrap();
                let effects =
                    validate_fastlane_exit_with_accounts(&state, Some(&root_ledger), &exit)
                        .unwrap();
                assert_eq!(effects.claim.owner_address.as_deref(), Some(root.as_str()));
                apply_fastlane_exit(&mut state.clone(), &effects).unwrap();
                retired = Some(exit);
            }
        }
        let effects = validate_fastlane_exit(&fast_state, &signed).expect("valid exit");
        apply_fastlane_exit(&mut fast_state, &effects).expect("apply exit");
        assert!(!fast_state.objects.contains_key(&key));
        assert!(fast_state
            .exit_claims
            .contains_key(&effects.claim.exit_claim_id));
        verify_fastlane_solvency(&ledger, &fast_state).expect("claim remains liability");

        let digest = effects.digest().expect("effects digest");
        let votes = (0..5)
            .map(|index| {
                let mut vote = FastLaneExitVoteV1 {
                    committee: committee.domain.clone(),
                    exit_id: effects.exit_id,
                    effects_digest: digest,
                    validator_id: format!("validator-{index}"),
                    signature: Vec::new(),
                };
                vote.signature = ml_dsa_65_sign_with_context(
                    &private_keys[index],
                    &vote.signing_bytes().expect("vote bytes"),
                    FASTLANE_EXIT_VOTE_CONTEXT_V1,
                )
                .expect("vote signature");
                vote
            })
            .collect();
        let certificate = FastLaneExitCertificateV1 {
            effects: effects.clone(),
            votes,
        };
        verify_fastlane_exit_certificate(&committee, &certificate).expect("exit QC");
        let mut under_quorum = certificate.clone();
        under_quorum.votes.pop();
        assert_eq!(
            verify_fastlane_exit_certificate(&committee, &under_quorum),
            Err(FastLaneBridgeError::ExitCertificateBelowQuorum)
        );
        let mut duplicate_validator = certificate.clone();
        duplicate_validator.votes[4] = duplicate_validator.votes[3].clone();
        assert_eq!(
            verify_fastlane_exit_certificate(&committee, &duplicate_validator),
            Err(FastLaneBridgeError::ExitCertificateMixed)
        );
        let redeem = SignedFastLaneRedeemV1 {
            claim: effects.claim.clone(),
            exit_effects_qc: certificate,
        };
        (ledger, fast_state, committee, private_keys, redeem)
    }

    #[test]
    fn certified_exit_redeems_exactly_once_and_preserves_solvency() {
        let (mut ledger, fast_state, committee, _, redeem) = certified_exit();
        let receipt =
            execute_fastlane_redeem(&mut ledger, &redeem, &committee, true).expect("redeem exit");
        assert!(receipt.accepted);
        assert_eq!(receipt.code, "fastlane_exit_redeemed");
        assert_eq!(ledger.accounts[0].balance, 15);
        assert_eq!(ledger.fast_lane_reserves[0].amount_atoms, 0);
        verify_fastlane_solvency(&ledger, &fast_state).expect("redeemed claim excluded");
        let after = ledger.clone();
        assert_eq!(
            execute_fastlane_redeem(&mut ledger, &redeem, &committee, true),
            Err(FastLaneBridgeError::ExitAlreadyRedeemed)
        );
        assert_eq!(ledger, after);
    }

    fn sign_handoff(
        ledger: &LedgerState,
        state: &FastLaneStateV1,
        keys: &[Vec<u8>],
    ) -> postfiat_types::FastLaneCheckpointCertificateV1 {
        let previous = ledger
            .fast_lane_checkpoint_anchors
            .last()
            .map(|c| c.votes[0].checkpoint.checkpoint_id().unwrap());
        let checkpoint =
            crate::fastswap_checkpoint::build_fastlane_checkpoint(state, ledger, previous, 1)
                .unwrap();
        let votes = keys
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, key)| {
                let mut vote = postfiat_types::FastLaneCheckpointVoteV1 {
                    checkpoint: checkpoint.clone(),
                    validator_id: format!("validator-{i}"),
                    signature: Vec::new(),
                };
                vote.signature = ml_dsa_65_sign_with_context(
                    key,
                    &vote.signing_bytes().unwrap(),
                    postfiat_types::FASTLANE_CHECKPOINT_CONTEXT_V1,
                )
                .unwrap();
                vote
            })
            .collect();
        postfiat_types::FastLaneCheckpointCertificateV1 { votes }
    }

    #[test]
    fn fee_schedule_v1_checkpoint_reserve_burn_never_pays_the_submission_fee() {
        use crate::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility as apply;
        use postfiat_types::{
            FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1, FastLaneSubmissionFeeV1,
            FASTLANE_SUBMISSION_FEE_CONTEXT_V1,
        };
        let (mut ledger, mut lane, committee, keys, _) = certified_exit();
        ledger.fastswap_committees.push(committee);
        lane.pending_fee_burns
            .insert(FastAssetIdV1::native_pft(), 5_000);
        ledger.fast_lane_reserves[0].amount_atoms += 5_000;
        let key = ml_dsa_65_keygen_from_seed(&[77; 32]);
        let sponsor = address_from_public_key(&key.public_key);
        ledger.ensure_account(&sponsor).balance = 10_000;
        let certificate = sign_handoff(&ledger, &lane, &keys);
        let tx = |sequence, fee_pft| {
            let mut tx = FastLanePrimaryTransactionV1 {
                operation: FastLanePrimaryOperationV1::AnchorCheckpoint {
                    certificate: certificate.clone(),
                    submission_fee: Some(FastLaneSubmissionFeeV1 {
                        fee_payer: sponsor.clone(),
                        sequence,
                        fee_pft,
                        public_key_hex: bytes_to_hex(&key.public_key),
                        signature_hex: String::new(),
                    }),
                },
            };
            let sig = ml_dsa_65_sign_with_context(
                &key.private_key,
                &tx.submission_fee_signing_bytes().unwrap(),
                FASTLANE_SUBMISSION_FEE_CONTEXT_V1,
            )
            .unwrap();
            tx.operation
                .submission_fee_slot()
                .unwrap()
                .as_mut()
                .unwrap()
                .signature_hex = bytes_to_hex(&sig);
            tx
        };
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_fee_schedule_v1_activation_height(Some(2));
        let before = ledger.clone();
        assert_eq!(apply(&mut ledger, &tx(1, 0), 2, rules).code, "fee_too_low");
        assert_eq!(
            apply(&mut ledger, &tx(1, 10_001), 2, rules).code,
            "insufficient_funds"
        );
        assert_eq!(ledger, before);
        let paid = tx(1, 1_000);
        let receipt = apply(&mut ledger, &paid, 2, rules);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!((receipt.fee_charged, receipt.fee_burned), (6_000, 6_000));
        assert_eq!(ledger.account(&sponsor).unwrap().balance, 9_000);
        assert_eq!(ledger.fast_lane_reserves[0].amount_atoms, 10);
        let settled = ledger.clone();
        let duplicate = apply(&mut ledger, &tx(2, 1_000), 3, rules);
        assert!(!duplicate.accepted);
        assert_eq!(duplicate.fee_burned, 0);
        assert_eq!(ledger, settled);
    }

    #[test]
    fn fastswap_handoff_preserves_live_value_and_original_exit_qc_across_epochs() {
        use crate::fastlane_primary::execute_fastlane_primary_transaction;
        use crate::fastswap_checkpoint::{anchor_fastlane_checkpoint, FastLaneCheckpointError};
        use crate::fastswap_control::register_fastswap_committee;
        use postfiat_types::{FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1};

        let (mut ledger, mut lane, mut committee, keys, redeem) = certified_exit();
        ledger.fastswap_committees.push(committee.clone());
        let key = FastObjectKeyV1 {
            object_id: FastObjectIdV1([71; 32]),
            version: 1,
        };
        lane.objects.insert(
            key,
            FastAssetObjectV1 {
                owner_address: None,
                key,
                owner_pubkey: redeem.claim.owner_pubkey.clone(),
                asset_id: redeem.claim.asset_id,
                asset_rule_hash: redeem.claim.asset_rule_hash,
                amount_atoms: 30,
                control_state: postfiat_types::FastAssetControlStateV1::Spendable,
                origin: FastObjectOriginV1::Deposit {
                    deposit_id: postfiat_types::FastSwapDepositIdV1([47; 48]),
                },
            },
        );
        ledger.fast_lane_reserves[0].amount_atoms += 30;
        let tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::Redeem {
                submission_fee: None,
                signed: redeem.clone(),
            },
        };
        for epoch in [2, 3] {
            let certificate = sign_handoff(&ledger, &lane, &keys);
            let checkpoint = anchor_fastlane_checkpoint(&mut ledger, &certificate).unwrap();
            let snapshot = checkpoint.handoff.unwrap();
            assert_eq!(snapshot.objects, vec![lane.objects[&key].clone()]);
            assert_eq!(snapshot.exit_claims, vec![redeem.claim.clone()]);
            committee.domain.committee_epoch = epoch;
            if epoch == 2 {
                let mut stale = ledger.clone();
                let newer = sign_handoff(&stale, &lane, &keys);
                anchor_fastlane_checkpoint(&mut stale, &newer).unwrap();
                let before = stale.clone();
                assert!(register_fastswap_committee(
                    &mut stale,
                    committee.clone(),
                    Some(&certificate)
                )
                .is_err());
                assert_eq!(stale, before);
                // Redemption between anchor and activation must not be undone.
                let mut raced = ledger.clone();
                assert!(execute_fastlane_primary_transaction(&mut raced, &tx, 10).accepted);
                register_fastswap_committee(&mut raced, committee.clone(), Some(&certificate))
                    .unwrap();
                let before = raced.clone();
                assert!(!execute_fastlane_primary_transaction(&mut raced, &tx, 11).accepted);
                assert_eq!(raced, before);
            }
            register_fastswap_committee(&mut ledger, committee.clone(), Some(&certificate))
                .unwrap();
            lane.committee = committee.domain.clone();
            verify_fastlane_solvency(&ledger, &lane).unwrap();
            // A quorum cannot silently convert the inherited liability back
            // into an object even when every aggregate still balances.
            let mut omitted = lane.clone();
            omitted.exit_claims.clear();
            omitted.objects.get_mut(&key).unwrap().amount_atoms += 10;
            let bad = sign_handoff(&ledger, &omitted, &keys);
            let before = ledger.clone();
            assert_eq!(
                anchor_fastlane_checkpoint(&mut ledger, &bad),
                Err(FastLaneCheckpointError::InvalidHandoff)
            );
            assert_eq!(ledger, before);
        }
        let mut bad_qc = redeem.clone();
        bad_qc.exit_effects_qc.votes.pop();
        let before = ledger.clone();
        assert_eq!(
            execute_fastlane_redeem(&mut ledger, &bad_qc, &before.fastswap_committees[0], false),
            Err(FastLaneBridgeError::ExitCertificateBelowQuorum)
        );
        let mut substituted = redeem.clone();
        substituted.claim.destination_address.push('x');
        substituted.exit_effects_qc.effects.claim = substituted.claim.clone();
        assert_eq!(
            execute_fastlane_redeem(
                &mut ledger,
                &substituted,
                &before.fastswap_committees[0],
                true
            ),
            Err(FastLaneBridgeError::RetiredCommitteeNotCheckpointed)
        );
        assert_eq!(ledger, before);
        let receipt = execute_fastlane_primary_transaction(&mut ledger, &tx, 12);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger.accounts[0].balance, 15);
        assert_eq!(ledger.fast_lane_reserves[0].amount_atoms, 30);
        verify_fastlane_solvency(&ledger, &lane).unwrap();
        let after = ledger.clone();
        assert!(!execute_fastlane_primary_transaction(&mut ledger, &tx, 13).accepted);
        assert_eq!(ledger, after);
        let final_cert = sign_handoff(&ledger, &lane, &keys);
        let last = anchor_fastlane_checkpoint(&mut ledger, &final_cert).unwrap();
        assert!(last.handoff.unwrap().exit_claims.is_empty());
        assert!(!execute_fastlane_primary_transaction(&mut ledger, &tx, 14).accepted);
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn issuer_controls_follow_the_current_appointment() {
        use postfiat_crypto_provider::signature::{keygen_from_seed, sign};
        use postfiat_types::root_accounts::{everyday_lane_context, RootAddress, EVERYDAY};
        use postfiat_types::{
            FastAssetControlActionV1 as Action, FastAssetControlCommandV1,
            SignedFastAssetControlCommandV1, FASTLANE_ASSET_CONTROL_CONTEXT_V1,
        };
        let owner = RootAddress([3; 32]).to_string();
        let prior = keygen_from_seed(EVERYDAY, &[3; 32]).unwrap();
        let current = keygen_from_seed(EVERYDAY, &[4; 32]).unwrap();
        let asset_id = FastAssetIdV1([1; 48]);
        let rule = FastAssetRuleV1 {
            asset_id,
            asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
            issuer_address: owner.clone(),
            issuer_control_pubkey: prior.public_key.clone(),
            requires_authorization: false,
            freeze_enabled: true,
            clawback_enabled: true,
            fast_lane_enabled: true,
            valid_from_height: 1,
            valid_through_height: 100,
        };
        let asset_rule_hash = rule.rule_hash().unwrap();
        let mut state = state(rule);
        let key = FastObjectKeyV1 {
            object_id: FastObjectIdV1([7; 32]),
            version: 1,
        };
        state.objects.insert(
            key,
            FastAssetObjectV1 {
                owner_address: Some(RootAddress([9; 32]).to_string()),
                key,
                owner_pubkey: vec![4; EVERYDAY.public_key_len()],
                asset_id,
                asset_rule_hash,
                amount_atoms: 10,
                control_state: postfiat_types::FastAssetControlStateV1::Spendable,
                origin: FastObjectOriginV1::Deposit {
                    deposit_id: postfiat_types::FastSwapDepositIdV1([12; 48]),
                },
            },
        );
        let mut account = Account::new(&owner, 100, Some(bytes_to_hex(&current.public_key)));
        account.root_authority = Some(postfiat_types::RootAuthority {
            root_sequence: None,
            spending: Default::default(),
            epochs: Vec::new(),
            free_edit: false,
            protection_fees: 0,
            root_public_key_hex: "00".repeat(64),
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            epoch: 2,
        });
        let mut ledger = LedgerState::new(vec![account]);
        crate::tests::initialize_appointment_index(&mut ledger);
        for action in [Action::Freeze, Action::Unfreeze, Action::Clawback] {
            state.objects.get_mut(&key).unwrap().control_state = if action == Action::Unfreeze {
                postfiat_types::FastAssetControlStateV1::Frozen {
                    control_certificate_id: postfiat_types::FastSwapControlCertificateIdV1([8; 48]),
                }
            } else {
                postfiat_types::FastAssetControlStateV1::Spendable
            };
            for (epoch, signer) in [(1, &prior), (2, &current)] {
                let command = FastAssetControlCommandV1 {
                    domain: state.committee.clone(),
                    action,
                    input: key,
                    issuer_address: owner.clone(),
                    issuer_control_pubkey: signer.public_key.clone(),
                    expires_at_height: 80,
                    nonce: [9; 32],
                };
                let signature = sign(
                    EVERYDAY,
                    &signer.private_key,
                    &everyday_lane_context(FASTLANE_ASSET_CONTROL_CONTEXT_V1, epoch),
                    &command.canonical_bytes().unwrap(),
                )
                .unwrap();
                let signed = SignedFastAssetControlCommandV1 {
                    command,
                    algorithm_id: EVERYDAY.algorithm_id().into(),
                    signature,
                };
                let result =
                    crate::fastswap_asset_control::validate_fast_asset_control_with_accounts(
                        &state,
                        Some(&ledger),
                        &signed,
                        5,
                        false,
                    );
                if epoch == 1 {
                    assert!(result.is_err());
                } else {
                    let prepared = result.unwrap();
                    if action == Action::Clawback {
                        assert_eq!(
                            prepared.effects.created[0].owner_address.as_deref(),
                            Some(owner.as_str())
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn exit_loses_cleanly_to_an_existing_swap_reservation() {
        let owner = ml_dsa_65_keygen_from_seed(&[15; 32]);
        let native = FastAssetIdV1::native_pft();
        let rule = FastAssetRuleV1 {
            asset_id: native,
            asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
            issuer_address: "native".to_owned(),
            issuer_control_pubkey: vec![1],
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 1,
            valid_through_height: 1_000,
        };
        let rule_hash = rule.rule_hash().expect("rule hash");
        let (committee, _) = committee();
        let key = FastObjectKeyV1 {
            object_id: FastObjectIdV1([16; 32]),
            version: 1,
        };
        let mut fast_state = state(rule);
        fast_state.committee = committee.domain.clone();
        fast_state.objects.insert(
            key,
            FastAssetObjectV1 {
                owner_address: None,
                key,
                owner_pubkey: owner.public_key.clone(),
                asset_id: native,
                asset_rule_hash: rule_hash,
                amount_atoms: 10,
                control_state: postfiat_types::FastAssetControlStateV1::Spendable,
                origin: FastObjectOriginV1::Deposit {
                    deposit_id: postfiat_types::FastSwapDepositIdV1([17; 48]),
                },
            },
        );
        fast_state.reservations.insert(
            key,
            postfiat_types::FastSwapReservationV1 {
                swap_id: postfiat_types::FastSwapIdV1([18; 48]),
                intent_id: postfiat_types::FastSwapIntentIdV1([19; 48]),
                effects_digest: postfiat_types::FastSwapEffectsDigestV1([20; 48]),
            },
        );
        let intent = FastLaneExitIntentV1 {
            committee: committee.domain,
            owner_address: address_from_public_key(&owner.public_key),
            owner_pubkey: owner.public_key.clone(),
            inputs: vec![key],
            asset_id: native,
            asset_rule_hash: rule_hash,
            amount_atoms: 10,
            destination_address: "destination".to_owned(),
            nonce: [21; 32],
        };
        let signed = SignedFastLaneExitIntentV1 {
            signature: ml_dsa_65_sign_with_context(
                &owner.private_key,
                &intent.canonical_bytes().expect("intent bytes"),
                FASTLANE_EXIT_CONTEXT_V1,
            )
            .expect("exit signature"),
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            intent,
        };
        assert_eq!(
            validate_fastlane_exit(&fast_state, &signed),
            Err(FastLaneBridgeError::ExitObjectReserved)
        );
    }
}
