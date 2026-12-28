use crate::apply_owned_deposit_for_profile;
use crate::fastswap_bridge::execute_fastlane_redeem;
use crate::fastswap_checkpoint::anchor_fastlane_checkpoint;

use postfiat_crypto_provider::bytes_to_hex;
use postfiat_types::{
    FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1, FastPayOrderRecoveryV1, LedgerState,
    OwnedCertificateDomain, Receipt, FASTPAY_COMPACT_QUORUM_CAP,
};

pub const FASTLANE_DEPOSIT_APPLIED: &str = "fastlane_deposit_applied";
pub const OWNED_DEPOSIT_APPLIED: &str = "owned_deposit_applied";
pub const OWNED_DEPOSIT_NO_FASTPAY_COMMITTEE: &str = "owned_deposit_no_fastpay_committee";
/// Admission and block building refuse an owned deposit with this code once the
/// FastPay fence limit is reached; block execution does not check the limit.
pub const OWNED_DEPOSIT_FASTPAY_FENCE_LIMIT: &str = "owned_deposit_fastpay_fence_limit";
pub const FASTLANE_EXIT_REDEEMED: &str = "fastlane_exit_redeemed";
pub const FASTLANE_CHECKPOINT_ANCHORED: &str = "fastlane_checkpoint_anchored";
pub const FASTLANE_CONTROL_APPLIED: &str = "fastlane_control_applied";
pub const FASTPAY_RECOVERY_CERTIFICATE_REVEALED: &str = "fastpay_recovery_certificate_revealed";
pub const FASTPAY_RECOVERY_CONFIRMED: &str = "fastpay_recovery_confirmed";
pub const FASTPAY_RECOVERY_CANCELLED: &str = "fastpay_recovery_cancelled";

/// Accepted receipt codes [`execute_fastlane_primary_transaction`] emits for
/// `operation`; finality reporting matches against these.
pub fn fastlane_primary_accepted_receipt_codes(
    operation: &FastLanePrimaryOperationV1,
) -> &'static [&'static str] {
    match operation {
        FastLanePrimaryOperationV1::Deposit { .. } => &[FASTLANE_DEPOSIT_APPLIED],
        FastLanePrimaryOperationV1::OwnedDeposit { .. } => &[OWNED_DEPOSIT_APPLIED],
        FastLanePrimaryOperationV1::Redeem { .. } => &[FASTLANE_EXIT_REDEEMED],
        FastLanePrimaryOperationV1::AnchorCheckpoint { .. } => &[FASTLANE_CHECKPOINT_ANCHORED],
        FastLanePrimaryOperationV1::Control { .. }
        | FastLanePrimaryOperationV1::IssuerControl { .. } => &[FASTLANE_CONTROL_APPLIED],
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. }
        | FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. } => &[
            FASTPAY_RECOVERY_CERTIFICATE_REVEALED,
            FASTPAY_RECOVERY_CONFIRMED,
        ],
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. }
        | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. } => {
            &[FASTPAY_RECOVERY_CONFIRMED, FASTPAY_RECOVERY_CANCELLED]
        }
    }
}

fn confirmed_receipt(
    tx_id: String,
    ledger: &LedgerState,
    certificate: Option<&postfiat_types::FastPayCertificateV1>,
    minimum_fee: u64,
) -> Receipt {
    let receipt = Receipt::accepted(tx_id, "FastPay recovery confirmed certified payment")
        .with_code(FASTPAY_RECOVERY_CONFIRMED);
    // Root orders pay in native atoms even when moving an issued asset.
    // On legacy accounts only a native order burns native supply.
    let root = ledger.everyday_key_owners.is_some();
    let burn = match certificate {
        Some(postfiat_types::FastPayCertificateV1::Transfer(c))
            if root
                || c.order
                    .outputs
                    .first()
                    .is_some_and(|o| o.asset == crate::OWNED_NATIVE_ASSET) =>
        {
            c.order.fee
        }
        Some(postfiat_types::FastPayCertificateV1::Unwrap(c))
            if root || c.order.asset == crate::OWNED_NATIVE_ASSET =>
        {
            c.order.fee
        }
        _ => return receipt,
    };
    receipt.with_fee_policy(burn, burn, minimum_fee, 0)
}

fn fastpay_recovery_context(
    ledger: &LedgerState,
    domain: &OwnedCertificateDomain,
    recovery: &FastPayOrderRecoveryV1,
    finalized_height: u64,
) -> Result<
    (
        postfiat_types::FastPayRecoveryPolicyV1,
        postfiat_types::FastPayRecoveryCommitteeV1,
    ),
    &'static str,
> {
    crate::fastpay_order_context(ledger, domain, recovery, finalized_height)
        .map(|(policy, committee)| (policy.clone(), committee.clone()))
}

pub fn execute_fastlane_primary_transaction(
    ledger: &mut LedgerState,
    transaction: &FastLanePrimaryTransactionV1,
    finalized_height: u64,
) -> Receipt {
    execute_fastlane_primary_transaction_with_compatibility(
        ledger,
        transaction,
        finalized_height,
        crate::AssetExecutionCompatibility::strict(),
    )
}

/// Quote both deposit forms from the complete signed primary transaction.
pub fn deposit_floor_v1(transaction: &FastLanePrimaryTransactionV1) -> Option<u64> {
    deposit_floor_for_schedule(transaction, false)
}

pub fn deposit_floor_for_schedule(
    transaction: &FastLanePrimaryTransactionV1,
    v2: bool,
) -> Option<u64> {
    use postfiat_types::root_accounts::{deposit::DepositWitness, EVERYDAY, ROOT};

    let (algorithm, signature) = match &transaction.operation {
        FastLanePrimaryOperationV1::Deposit { signed } => (&signed.algorithm_id, &signed.signature),
        FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
            (&signed.algorithm_id, &signed.signature)
        }
        _ => return None,
    };
    // Owned deposits encode a raw everyday signature followed by the root
    // signature. FastLane deposits use the tagged root witness instead.
    let guarded =
        v2 && matches!(
            &transaction.operation,
            FastLanePrimaryOperationV1::OwnedDeposit { .. }
        ) && algorithm == EVERYDAY.algorithm_id()
            && signature.len() == EVERYDAY.signature_len() + ROOT.signature_len();
    let approval = guarded
        || (algorithm == ROOT.algorithm_id()
            && DepositWitness::decode(signature).is_ok_and(|witness| witness.everyday.is_some()));
    crate::signed_fee_v1(
        serde_json::to_vec(transaction),
        crate::TxFamily::FastPayDeposit,
        if guarded {
            ROOT.algorithm_id()
        } else {
            algorithm
        },
        approval,
        crate::TRANSFER_ACCOUNT_CREATION_FEE,
        false,
    )
}

/// Price the complete signed JSON envelope, including any nested handoff QC.
/// A sponsor uses a fixed-width zero signature when computing the quote.
pub fn certificate_floor_v1(transaction: &FastLanePrimaryTransactionV1) -> Option<u64> {
    use crate::fee_schedule_v1::{minimum_fee_v1, SigScheme, TxFamily, TxMetrics};
    use postfiat_types::{FastLaneControlActionV1, FastSwapOwnerAuthority};
    let votes = match &transaction.operation {
        FastLanePrimaryOperationV1::Redeem { signed, .. } => signed.exit_effects_qc.votes.len(),
        FastLanePrimaryOperationV1::AnchorCheckpoint { certificate, .. } => certificate.votes.len(),
        FastLanePrimaryOperationV1::Control { certificate, .. }
        | FastLanePrimaryOperationV1::IssuerControl { certificate, .. } => {
            let nested = match &certificate.action {
                FastLaneControlActionV1::ActivateCommittee {
                    final_checkpoint, ..
                } => final_checkpoint.votes.len(),
                _ => 0,
            };
            certificate.votes.len().checked_add(nested)?
        }
        FastLanePrimaryOperationV1::Deposit { .. }
        | FastLanePrimaryOperationV1::OwnedDeposit { .. }
        | FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. }
        | FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. }
        | FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
        | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. } => return None,
    };
    let bytes = serde_json::to_vec(transaction).ok()?.len();
    let mut metrics = TxMetrics::new(TxFamily::FastLaneCertificate, bytes.try_into().ok()?);
    metrics.quorum_votes = votes.try_into().ok()?;
    metrics.creation_reserve = crate::TRANSFER_ACCOUNT_CREATION_FEE;
    if let FastLanePrimaryOperationV1::IssuerControl { approval, .. } = &transaction.operation {
        metrics.sig_scheme = SigScheme::for_algorithm(
            &approval.algorithm_id,
            matches!(
                approval.instruction.authority,
                FastSwapOwnerAuthority::Dual { .. }
            ),
        );
    }
    minimum_fee_v1(&metrics)
}

fn authorize_submission(
    ledger: &LedgerState,
    transaction: &FastLanePrimaryTransactionV1,
    fee: &postfiat_types::FastLaneSubmissionFeeV1,
    rules: crate::AssetExecutionRules<'_>,
) -> Result<(), &'static str> {
    let payer = ledger.account(&fee.fee_payer).ok_or("missing_sender")?;
    if payer.sequence.checked_add(1) != Some(fee.sequence) {
        return Err("bad_sequence");
    }
    payer
        .balance
        .checked_sub(fee.fee_pft)
        .filter(|b| *b >= crate::required_account_reserve(&fee.fee_payer))
        .ok_or("insufficient_funds")?;
    let (key, signature) = crate::fee_schedule_v1::fee_payer_witness(
        rules.deposit_account_hash,
        payer,
        &fee.public_key_hex,
        &fee.signature_hex,
    )?;
    let bytes = transaction
        .submission_fee_signing_bytes()
        .map_err(|_| "fastlane_bad_envelope")?;
    if !postfiat_crypto_provider::ml_dsa_65_verify_with_context(
        &key,
        &bytes,
        &signature,
        postfiat_types::FASTLANE_SUBMISSION_FEE_CONTEXT_V1,
    ) {
        return Err("bad_signature");
    }
    Ok(())
}

pub fn execute_fastlane_primary_transaction_with_compatibility(
    ledger: &mut LedgerState,
    transaction: &FastLanePrimaryTransactionV1,
    finalized_height: u64,
    compatibility: crate::AssetExecutionRules<'_>,
) -> Receipt {
    execute_fastlane_primary_transaction_with_policy(
        ledger,
        transaction,
        finalized_height,
        compatibility,
        FastPayFilingExecutionPolicy::default(),
    )
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FastPayFilingExecutionPolicy {
    pub pricing_v1_active: bool,
    pub exact_quorum_active: bool,
}

fn untrimmed(tx_id: String) -> Receipt {
    Receipt::rejected(
        tx_id,
        "fastpay_filing_untrimmed_witnesses",
        "FastPay filing requires exactly the committee quorum",
    )
}

pub fn execute_fastlane_primary_transaction_with_policy(
    ledger: &mut LedgerState,
    transaction: &FastLanePrimaryTransactionV1,
    finalized_height: u64,
    compatibility: crate::AssetExecutionRules<'_>,
    policy: FastPayFilingExecutionPolicy,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    let exact_quorum = policy.exact_quorum_active && ledger.everyday_key_owners.is_some();
    let pricing = policy.pricing_v1_active;
    let permanent = compatibility.fastpay_redemption_v1_active(finalized_height);
    audit_ledger_fixture!(
        ledger,
        &crate::engine_fixture_audit::operation_label(
            "fastlane",
            serde_json::to_value(&transaction.operation).unwrap()
        ),
        execute_fastlane_primary_transaction_with_policy(
            ledger,
            transaction,
            finalized_height,
            compatibility,
            policy
        )
    );
    let bad_envelope = |error| {
        Receipt::rejected(
            "fastlane-invalid-id",
            "fastlane_bad_envelope",
            format!("FastLane primary encoding failed: {error:?}"),
        )
    };
    // Compact bytes are canonical after expanded() validates them. Calling
    // tx_id() on these variants would perform that same expansion twice.
    let tx_id = match &transaction.operation {
        FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact }
        | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { compact } => {
            if compact.len() > postfiat_types::FASTSWAP_MAX_INTENT_BYTES {
                return bad_envelope(postfiat_types::FastSwapCodecError::LengthExceeded(
                    "canonical bytes",
                ));
            }
            postfiat_crypto_provider::hash_hex("postfiat.fastlane.primary_transaction.v1", compact)
        }
        _ => match transaction.tx_id() {
            Ok(id) => bytes_to_hex(&id.0),
            Err(error) => return bad_envelope(error),
        },
    };
    let form = transaction.check_fastpay_filing_form(
        ledger.everyday_key_owners.is_some(),
        compatibility.fastpay_profile_rules(finalized_height),
    );
    // Historical expansion checks the complete envelope before we classify
    // any witness count. Malformed bytes have no valid transaction id.
    let expanded = match transaction.expanded() {
        Ok(expanded) => expanded,
        Err(error) => return bad_envelope(error),
    };
    if let Err(error) = form {
        return Receipt::rejected(tx_id, "fastpay_recovery_filing_form_inactive", error);
    }
    let fees = crate::FastPayFeeSchedule::from_rules(compatibility);
    let deposit_minimum = if compatibility.fee_schedule_v1_active(finalized_height) {
        let deposit = match &expanded.operation {
            FastLanePrimaryOperationV1::Deposit { signed } => Some(signed.deposit.fee_pft),
            FastLanePrimaryOperationV1::OwnedDeposit { signed } => Some(signed.deposit.fee_pft),
            _ => None,
        };
        if let Some(paid) = deposit {
            let Some(floor) = deposit_floor_for_schedule(
                transaction,
                compatibility.fee_schedule_v2_active(finalized_height),
            ) else {
                return Receipt::rejected(tx_id, "fee_overflow", "invalid deposit fee metrics");
            };
            if paid < floor {
                return Receipt::rejected(
                    tx_id,
                    "fee_too_low",
                    format!("minimum deposit fee is {floor}"),
                )
                .with_fee_policy(0, 0, floor, 0);
            }
            floor
        } else {
            1
        }
    } else {
        1
    };
    let submission = if compatibility.fee_schedule_v1_active(finalized_height)
        && matches!(
            &expanded.operation,
            FastLanePrimaryOperationV1::Redeem { .. }
                | FastLanePrimaryOperationV1::AnchorCheckpoint { .. }
                | FastLanePrimaryOperationV1::Control { .. }
                | FastLanePrimaryOperationV1::IssuerControl { .. }
        ) {
        let Some(floor) = certificate_floor_v1(transaction) else {
            return Receipt::rejected(tx_id, "fee_overflow", "invalid certificate fee metrics");
        };
        let Some(fee) = transaction
            .operation
            .submission_fee()
            .filter(|fee| fee.fee_pft >= floor)
        else {
            return Receipt::rejected(
                tx_id,
                "fee_too_low",
                format!("minimum certificate fee is {floor}"),
            )
            .with_fee_policy(0, 0, floor, 0);
        };
        if let Err(code) = authorize_submission(ledger, transaction, fee, compatibility) {
            return Receipt::rejected(tx_id, code, "FastLane fee authorization failed");
        }
        Some((fee, floor))
    } else {
        None
    };
    let receipt = match &expanded.operation {
        FastLanePrimaryOperationV1::Deposit { signed } => {
            let Some(rule) = ledger.fast_lane_asset_rules.iter().find(|rule| {
                rule.rule_hash().ok() == Some(signed.deposit.asset_rule_hash)
                    && rule.asset_id == signed.deposit.asset_id
            }) else {
                return Receipt::rejected(
                    tx_id,
                    "fastlane_unknown_asset_rule",
                    "FastLane deposit asset rule is not canonically registered",
                );
            };
            if !ledger
                .fastswap_committees
                .iter()
                .any(|committee| committee.domain.chain == signed.deposit.domain)
            {
                return Receipt::rejected(
                    tx_id,
                    "fastlane_unknown_domain",
                    "FastLane deposit domain has no canonical committee",
                );
            }
            let expected_domain = signed.deposit.domain.clone();
            let rule = rule.clone();
            match crate::fastswap_bridge::apply_fastlane_deposit_after_fee_check(
                ledger,
                signed,
                &expected_domain,
                &rule,
                finalized_height,
                compatibility,
            ) {
                Ok(receipt) if receipt.accepted && receipt.code == FASTLANE_DEPOSIT_APPLIED => {
                    Receipt::accepted(tx_id, "FastLane deposit applied")
                        .with_code(FASTLANE_DEPOSIT_APPLIED)
                        .with_fee_policy(
                            signed.deposit.fee_pft,
                            signed.deposit.fee_pft,
                            deposit_minimum,
                            0,
                        )
                }
                Ok(_) => Receipt::rejected(
                    tx_id,
                    "fastlane_deposit_nonterminal",
                    "FastLane deposit did not produce its accepted receipt code",
                ),
                Err(error) => Receipt::rejected(
                    tx_id,
                    "fastlane_deposit_rejected",
                    format!("FastLane deposit rejected: {error:?}"),
                ),
            }
        }
        FastLanePrimaryOperationV1::OwnedDeposit { signed } => {
            // A deposit into the owned lane can leave it only through a
            // certified unwrap, which needs a committee. With the committee
            // rules active, refuse deposits while none admits orders now or
            // later.
            if compatibility.fastpay_committee_rules_v1_active(finalized_height)
                && !ledger
                    .fastpay_recovery_committees
                    .iter()
                    .any(|committee| committee.new_orders_through_height >= finalized_height)
            {
                return Receipt::rejected(
                    tx_id,
                    OWNED_DEPOSIT_NO_FASTPAY_COMMITTEE,
                    "signed account-to-FastPay deposit refused: no FastPay committee admits \
                     orders now or later, so the funds could not leave the owned lane",
                );
            }
            match apply_owned_deposit_for_profile(ledger, signed, finalized_height, compatibility) {
                Ok(_) => Receipt::accepted(tx_id, "signed account-to-FastPay deposit applied")
                    .with_code(OWNED_DEPOSIT_APPLIED)
                    .with_fee_policy(
                        signed.deposit.fee_pft,
                        signed.deposit.fee_pft,
                        deposit_minimum,
                        0,
                    ),
                Err(error) => Receipt::rejected(
                    tx_id,
                    "owned_deposit_rejected",
                    format!("signed account-to-FastPay deposit rejected: {error:?}"),
                ),
            }
        }
        FastLanePrimaryOperationV1::Redeem { signed, .. } => {
            if (compatibility.root_accounts_active || ledger.everyday_key_owners.is_some())
                && !postfiat_types::root_accounts::RootAddress::is_canonical(
                    &signed.claim.destination_address,
                )
            {
                return Receipt::rejected(
                    tx_id,
                    "invalid_recipient_address",
                    "redeem requires a root account destination",
                );
            }
            let Some(committee) = ledger
                .fastswap_committees
                .iter()
                .find(|committee| committee.domain == signed.claim.committee)
                .cloned()
            else {
                return Receipt::rejected(
                    tx_id,
                    "fastlane_unknown_exit_committee",
                    "FastLane exit committee is not canonically registered",
                );
            };
            let authorized = fastlane_redemption_committee_active(ledger, &committee);
            match execute_fastlane_redeem(ledger, signed, &committee, authorized) {
                Ok(receipt) if receipt.accepted && receipt.code == FASTLANE_EXIT_REDEEMED => {
                    Receipt::accepted(tx_id, "FastLane exit redeemed")
                        .with_code(FASTLANE_EXIT_REDEEMED)
                }
                Ok(_) => Receipt::rejected(
                    tx_id,
                    "fastlane_redeem_nonterminal",
                    "FastLane redemption did not produce its accepted receipt code",
                ),
                Err(error) => Receipt::rejected(
                    tx_id,
                    "fastlane_redeem_rejected",
                    format!("FastLane redemption rejected: {error:?}"),
                ),
            }
        }
        FastLanePrimaryOperationV1::AnchorCheckpoint { certificate, .. } => {
            let native_fee_burn = match certificate
                .votes
                .first()
                .and_then(|vote| {
                    vote.checkpoint
                        .pending_fee_burn_totals
                        .iter()
                        .find(|row| row.asset_id == postfiat_types::FastAssetIdV1::native_pft())
                })
                .map(|row| u64::try_from(row.amount_atoms))
                .transpose()
            {
                Ok(value) => value.unwrap_or(0),
                Err(_) => {
                    return Receipt::rejected(
                        tx_id,
                        "fastlane_checkpoint_native_burn_overflow",
                        "FastLane checkpoint native fee burn does not fit the canonical receipt amount",
                    );
                }
            };
            if let Some((fee, _)) = submission {
                // An idempotent re-anchor cannot report the same reserve burn twice.
                if ledger.fast_lane_checkpoint_anchors.contains(certificate) {
                    return Receipt::rejected(
                        tx_id,
                        "fastlane_checkpoint_rejected",
                        "checkpoint already anchored",
                    );
                }
                if native_fee_burn.checked_add(fee.fee_pft).is_none() {
                    return Receipt::rejected(
                        tx_id,
                        "fee_overflow",
                        "combined checkpoint burn overflow",
                    );
                }
            }
            match anchor_fastlane_checkpoint(ledger, certificate) {
                Ok(_) => {
                    let receipt = Receipt::accepted(tx_id, "FastLane checkpoint anchored")
                        .with_code(FASTLANE_CHECKPOINT_ANCHORED);
                    if native_fee_burn == 0 {
                        receipt
                    } else {
                        receipt.with_fee_policy(native_fee_burn, native_fee_burn, 0, 0)
                    }
                }
                Err(error) => Receipt::rejected(
                    tx_id,
                    "fastlane_checkpoint_rejected",
                    format!("FastLane checkpoint rejected: {error:?}"),
                ),
            }
        }
        FastLanePrimaryOperationV1::Control { certificate, .. }
        | FastLanePrimaryOperationV1::IssuerControl { certificate, .. } => {
            let approval = match &transaction.operation {
                FastLanePrimaryOperationV1::IssuerControl { approval, .. } => Some(approval),
                _ => None,
            };
            match crate::fastswap_control::execute_control_with_issuer(
                ledger,
                certificate,
                finalized_height,
                compatibility,
                approval,
            ) {
                Ok(()) => Receipt::accepted(tx_id, "FastLane control applied")
                    .with_code(FASTLANE_CONTROL_APPLIED),
                Err(error) => Receipt::rejected(
                    tx_id,
                    "fastlane_control_rejected",
                    format!("FastLane control rejected: {error:?}"),
                ),
            }
        }
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
            let minimum_fee = match fees.check_certificate(certificate, finalized_height) {
                Ok(fee) => fee,
                Err(error) => {
                    return Receipt::rejected(tx_id, "fee_too_low", format!("FastPay: {error:?}"))
                }
            };
            let (policy, committee) = match fastpay_recovery_context(
                ledger,
                certificate.domain(),
                certificate.recovery(),
                finalized_height,
            ) {
                Ok(context) => context,
                Err(error) => {
                    return Receipt::rejected(tx_id, "fastpay_recovery_reveal_rejected", error);
                }
            };
            if exact_quorum
                && (certificate.vote_count() != committee.quorum
                    || certificate.vote_count() > FASTPAY_COMPACT_QUORUM_CAP)
            {
                return untrimmed(tx_id);
            }
            let mut prospective = ledger.clone();
            let validator_public_keys = committee.validator_public_keys();
            let domain = committee.certificate_domain();
            let context = crate::FastPayRecoveryVerificationContext {
                validator_public_keys: &validator_public_keys,
                expected_domain: &domain,
                committee_epoch: committee.committee_epoch,
                policy: &policy,
                quorum: committee.quorum,
                strict_votes: compatibility.fastpay_strict_votes_v1_active_at(finalized_height),
                profile_rules: compatibility.fastpay_profile_rules(finalized_height),
            };
            let recovery = certificate.recovery();
            if permanent && finalized_height >= recovery.recovery_closes_at_height {
                return match crate::redeem_fastpay_certificate(
                    &mut prospective,
                    certificate,
                    context,
                    finalized_height,
                    compatibility.fastpay_fee_v1_active(recovery.valid_from_height),
                ) {
                    Ok(()) => {
                        *ledger = prospective;
                        confirmed_receipt(tx_id, ledger, Some(certificate), minimum_fee)
                    }
                    Err(error) => Receipt::rejected(
                        tx_id,
                        "fastpay_recovery_reveal_rejected",
                        format!("FastPay redemption rejected: {error:?}"),
                    ),
                };
            }
            let recorded = if permanent
                || ledger.everyday_key_owners.is_some()
                || compatibility.fastpay_recovery_v2_active(finalized_height)
            {
                crate::record_fastpay_recovery_reveal_v2_with_pricing(
                    &mut prospective,
                    certificate.clone(),
                    context,
                    finalized_height,
                    pricing,
                )
            } else {
                crate::record_fastpay_recovery_reveal_v1_with_pricing(
                    &mut prospective,
                    certificate.clone(),
                    context,
                    finalized_height,
                    pricing,
                )
            };
            match recorded {
                Ok(_) => {
                    *ledger = prospective;
                    Receipt::accepted(tx_id, "FastPay recovery certificate revealed")
                        .with_code(FASTPAY_RECOVERY_CERTIFICATE_REVEALED)
                }
                Err(error) => Receipt::rejected(
                    tx_id,
                    "fastpay_recovery_reveal_rejected",
                    format!("FastPay recovery reveal rejected: {error:?}"),
                ),
            }
        }
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
            let recovery_v2 = permanent
                || ledger.everyday_key_owners.is_some()
                || compatibility.fastpay_recovery_v2_active(finalized_height);
            if !recovery_v2 && !request.cancel_attestations.is_empty() {
                return Receipt::rejected(
                    tx_id,
                    "fastpay_recovery_decision_rejected",
                    "FastPay cancel attestations are not active at this height",
                );
            }
            let (policy, committee) = match fastpay_recovery_context(
                ledger,
                request.signed_order.domain(),
                request.signed_order.recovery(),
                finalized_height,
            ) {
                Ok(context) => context,
                Err(error) => {
                    return Receipt::rejected(tx_id, "fastpay_recovery_decision_rejected", error);
                }
            };
            if exact_quorum {
                let count = request.cancel_attestations.len();
                if count > FASTPAY_COMPACT_QUORUM_CAP {
                    return untrimmed(tx_id);
                }
                let branch = crate::resolve_fastpay_decision_branch(
                    ledger,
                    request,
                    finalized_height,
                    compatibility.fastpay_profile_rules(finalized_height),
                    recovery_v2,
                );
                let required = match branch {
                    Ok(crate::FastPayDecisionBranch::Cancel { cancel_committee }) => {
                        cancel_committee.map(|cm| cm.quorum)
                    }
                    // Confirmation uses the retained certificate. Idempotent
                    // fence replay also needs no fresh cancel attestations.
                    Ok(_) if count == 0 => Some(0),
                    Ok(_) => match crate::fastpay_cancel_relevant_committees(
                        ledger,
                        &policy,
                        finalized_height,
                    )
                    .as_slice()
                    {
                        [cm] => Some(cm.quorum),
                        _ => None,
                    },
                    Err(err) => {
                        return Receipt::rejected(
                            tx_id,
                            "fastpay_recovery_decision_rejected",
                            format!("FastPay recovery decision rejected: {err:?}"),
                        )
                    }
                };
                if required != Some(count) {
                    return untrimmed(tx_id);
                }
            }
            let mut prospective = ledger.clone();
            let validator_public_keys = committee.validator_public_keys();
            let domain = committee.certificate_domain();
            let mut context = crate::FastPayRecoveryVerificationContext {
                validator_public_keys: &validator_public_keys,
                expected_domain: &domain,
                committee_epoch: committee.committee_epoch,
                policy: &policy,
                quorum: committee.quorum,
                strict_votes: compatibility.fastpay_strict_votes_v1_active_at(finalized_height),
                profile_rules: compatibility.fastpay_profile_rules(finalized_height),
            };
            let fence_count = prospective.fastpay_version_fences.len();
            let mut minimum_fee = 0;
            let check_fee = compatibility.fee_schedule_v1_active(finalized_height);
            if check_fee || context.strict_votes {
                if let Ok(Some(reveal)) =
                    crate::fastpay_selected_reveal(&prospective, &request.signed_order, recovery_v2)
                {
                    // Confirm the retained body under the vote rule that admitted it.
                    context.strict_votes =
                        compatibility.fastpay_strict_votes_v1_active_at(reveal.revealed_at_height);
                    if check_fee {
                        minimum_fee =
                            match fees.check_certificate(&reveal.certificate, finalized_height) {
                                Ok(fee) => fee,
                                Err(error) => {
                                    return Receipt::rejected(
                                        tx_id,
                                        "fee_too_low",
                                        format!("FastPay: {error:?}"),
                                    )
                                }
                            };
                    }
                }
            }
            let decided = if recovery_v2 {
                crate::execute_fastpay_decision_with_rules(
                    &mut prospective,
                    request,
                    context,
                    finalized_height,
                    compatibility,
                )
            } else {
                crate::execute_fastpay_recovery_decision_v1(
                    &mut prospective,
                    request,
                    context,
                    finalized_height,
                )
            };
            match decided {
                Ok(fence) => {
                    *ledger = prospective;
                    match fence.decision {
                        postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. } => {
                            // Only the first confirmation debits the inputs. The
                            // receipt distinguishes native and issued fees.
                            let certificate = if ledger.fastpay_version_fences.len() > fence_count {
                                fence.certificate.as_ref()
                            } else {
                                None
                            };
                            confirmed_receipt(tx_id, ledger, certificate, minimum_fee)
                        }
                        postfiat_types::FastPayRecoveryDecisionV1::Cancelled => {
                            Receipt::accepted(tx_id, "FastPay abandoned lock cancelled and fenced")
                                .with_code(FASTPAY_RECOVERY_CANCELLED)
                        }
                    }
                }
                Err(error) => Receipt::rejected(
                    tx_id,
                    "fastpay_recovery_decision_rejected",
                    format!("FastPay recovery decision rejected: {error:?}"),
                ),
            }
        }
        FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
        | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. } => Receipt::rejected(
            tx_id,
            "fastlane_bad_envelope",
            "compact FastPay filing did not expand",
        ),
    };
    let Some((fee, floor)) = submission.filter(|_| receipt.accepted) else {
        return receipt;
    };
    // These certificate operations never remove or debit an account. Debit
    // after success so even a redemption to the sponsor retains its credit.
    let payer = ledger
        .account_mut(&fee.fee_payer)
        .expect("authorized sponsor");
    payer.balance -= fee.fee_pft;
    payer.sequence = fee.sequence;
    payer.public_key_hex = Some(fee.public_key_hex.clone());
    // The only other native burn is checked before anchoring above.
    let total = receipt.fee_burned + fee.fee_pft;
    receipt.with_fee_policy(
        total,
        total,
        floor,
        crate::required_account_reserve(&fee.fee_payer),
    )
}

fn fastlane_redemption_committee_active(
    ledger: &LedgerState,
    committee: &postfiat_types::FastSwapCommitteeV1,
) -> bool {
    ledger.fastswap_committees.last() == Some(committee)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::{
        address_from_public_key, bytes_to_hex, ml_dsa_65_keygen_from_seed,
        ml_dsa_65_sign_with_context,
    };
    use postfiat_types::{
        Account, FastAssetDefinitionHashV1, FastAssetIdV1, FastAssetRuleV1, FastLaneDepositV1,
        FastPayCertificateV1, FastPayOrderRecoveryV1, FastPayRecoveryCommitteeV1,
        FastPayRecoveryDecisionRequestV1, FastPayRecoveryPolicyV1, FastPaySignedOrderV1,
        FastSwapChainDomainV1, FastSwapCommitteeDomainV1, FastSwapCommitteeRootV1,
        FastSwapCommitteeV1, FastSwapOpaqueHashV1, FastSwapValidatorV1, OwnedDepositV1,
        OwnedObject, OwnedObjectRef, OwnedOutputSpec, OwnedTransferCertificateV3,
        OwnedTransferOrderV3, OwnedTransferVote, SignedFastLaneDepositV1, SignedOwnedDepositV1,
        SignedOwnedTransferOrderV3, FASTLANE_DEPOSIT_CONTEXT_V1, FASTPAY_ORDER_RECOVERY_SCHEMA_V1,
        FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1, FASTPAY_RECOVERY_POLICY_SCHEMA_V1,
        FASTSWAP_ML_DSA_65, FASTSWAP_SCHEMA_VERSION_V1, OWNED_DEPOSIT_CONTEXT_V1,
    };

    fn fastpay_ordered_recovery_fixture(
        input_id: &str,
    ) -> (
        LedgerState,
        OwnedTransferCertificateV3,
        SignedOwnedTransferOrderV3,
    ) {
        let owner = ml_dsa_65_keygen_from_seed(&[71; 32]);
        let owner_pubkey_hex = bytes_to_hex(&owner.public_key);
        let validators = (0..4)
            .map(|index| {
                (
                    format!("validator-{index}"),
                    ml_dsa_65_keygen_from_seed(&[72 + index as u8; 32]),
                )
            })
            .collect::<Vec<_>>();
        let committee = FastPayRecoveryCommitteeV1::from_public_keys(
            "fastpay-ordered-recovery".to_string(),
            "73".repeat(48),
            1,
            1,
            90,
            120,
            validators
                .iter()
                .map(|(validator_id, keypair)| {
                    (validator_id.clone(), bytes_to_hex(&keypair.public_key))
                })
                .collect(),
        )
        .expect("recovery committee");
        let mut order = OwnedTransferOrderV3 {
            domain: committee.certificate_domain(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 1,
                lock_id: "00".repeat(48),
                valid_from_height: 100,
                expires_at_height: 105,
                recovery_closes_at_height: 110,
            },
            inputs: vec![OwnedObjectRef {
                id: input_id.to_string(),
                version: 1,
            }],
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: "ordered-recovery-recipient".to_string(),
                value: 99,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let signing_bytes = crate::owned_transfer_v3_signing_bytes(&order);
        let owner_signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context_seed(
            &owner.private_key,
            &signing_bytes,
            crate::OWNED_TRANSFER_CONTEXT_V3,
            &[1; 32],
        )
        .expect("owner signature");
        let signed = SignedOwnedTransferOrderV3 {
            order: order.clone(),
            owner_pubkey_hex: owner_pubkey_hex.clone(),
            owner_signature_hex: bytes_to_hex(&owner_signature),
        };
        let votes = validators
            .iter()
            .map(|(validator_id, keypair)| OwnedTransferVote {
                validator_id: validator_id.clone(),
                signature_hex: bytes_to_hex(
                    &postfiat_crypto_provider::ml_dsa_65_sign_with_context_seed(
                        &keypair.private_key,
                        &signing_bytes,
                        crate::OWNED_TRANSFER_CONTEXT_V3,
                        &[2; 32],
                    )
                    .expect("validator signature"),
                ),
            })
            .collect();
        let certificate = OwnedTransferCertificateV3 {
            order,
            owner_pubkey_hex: owner_pubkey_hex.clone(),
            owner_signature_hex: signed.owner_signature_hex.clone(),
            votes,
        };
        let mut ledger = LedgerState::empty();
        ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 90,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
        });
        ledger.fastpay_recovery_committees.push(committee);
        ledger.owned_objects.push(OwnedObject {
            owner_address: None,
            id: input_id.to_string(),
            version: 1,
            owner_pubkey_hex,
            value: 100,
            asset: "PFT".to_string(),
        });
        (ledger, certificate, signed)
    }

    #[test]
    fn fastpay_fee_activation_replay() {
        let (initial, certificate, signed) = fastpay_ordered_recovery_fixture("fee-replay");
        let reveal = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(certificate),
            },
        };
        let decide = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    submitted_at_height: 110,
                    signed_order: FastPaySignedOrderV1::Transfer(signed),
                    cancel_attestations: vec![],
                },
            },
        };
        let replay = |activation, corrections: Option<u64>| {
            let rules = crate::AssetExecutionCompatibility::strict()
                .with_fee_schedule_v1_activation_height(Some(activation))
                .with_fee_schedule_v2_activation_height(corrections);
            let mut ledger = initial.clone();
            let mut run = |tx, height| {
                execute_fastlane_primary_transaction_with_compatibility(
                    &mut ledger,
                    tx,
                    height,
                    rules,
                )
            };
            let first = run(&reveal, 106);
            let last = run(&decide, 110);
            (first, last, ledger)
        };
        let legacy = replay(107, None);
        assert!(legacy.0.accepted);
        assert_eq!(legacy.1.code, "fee_too_low");
        let bytes = serde_json::to_vec(&legacy).unwrap();
        // Digest of the serialized replay on the pre-cutover implementation.
        assert_eq!(
            postfiat_crypto_provider::hash_hex("fee-replay", &bytes),
            "0dfa624b905c6d7325514ed9d6e2a4a824a4bf398daa2faa451904991721a030d5c2e855651fe95074ce0f0f62ec7561"
        );
        assert_eq!(bytes, serde_json::to_vec(&replay(107, Some(111))).unwrap());
        for (activation, cutover) in [(101, 101), (107, 110), (110, 101)] {
            let (first, last, ledger) = replay(activation, Some(cutover));
            assert!(first.accepted, "{first:?}");
            assert!(last.accepted, "{last:?}");
            assert_eq!((last.fee_burned, last.minimum_fee), (1, 0));
            assert_eq!(ledger.fastpay_version_fences.len(), 1);
        }
        assert_eq!(replay(100, Some(101)).0.code, "fee_too_low");
    }

    #[test]
    fn fee_schedule_v1_fastpay_canonical_certificate_and_pruning() {
        let (mut ledger, mut cert, _) = fastpay_ordered_recovery_fixture("fee-cutover");
        let schedule = crate::FastPayFeeSchedule {
            activation: Some(100),
            corrections: None,
            pruning: Some(101),
        };
        assert_eq!(schedule.check_transfer(&cert, 99), Ok(0));
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_fee_schedule_v1_activation_height(Some(100));
        let before = ledger.clone();
        let tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(cert.clone()),
            },
        };
        let rejected =
            execute_fastlane_primary_transaction_with_compatibility(&mut ledger, &tx, 100, rules);
        assert_eq!(rejected.code, "fee_too_low");
        assert_eq!(ledger, before);
        cert.order.fee = 1_000;
        let bytes = serde_json::to_vec(&cert).unwrap().len() as u64;
        let base = 25 + bytes.div_ceil(512) + 16 * cert.votes.len() as u64 + 1;
        assert_eq!(schedule.check_transfer(&cert, 100), Ok(base + 193));
        assert_eq!(schedule.check_transfer(&cert, 101), Ok(base + 20));
        let unwrap = postfiat_types::OwnedUnwrapCertificateV3 {
            order: postfiat_types::OwnedUnwrapOrderV3 {
                domain: cert.order.domain,
                recovery: cert.order.recovery,
                inputs: cert.order.inputs,
                to_address: cert.order.outputs[0].owner_pubkey_hex.clone(),
                amount: 100,
                asset: "PFT".into(),
                fee: 1_000,
                nonce: 2,
                memos: vec![],
            },
            owner_pubkey_hex: cert.owner_pubkey_hex,
            owner_signature_hex: cert.owner_signature_hex,
            votes: cert
                .votes
                .into_iter()
                .map(|v| postfiat_types::OwnedUnwrapVote {
                    validator_id: v.validator_id,
                    signature_hex: v.signature_hex,
                })
                .collect(),
        };
        let bytes = serde_json::to_vec(&unwrap).unwrap().len() as u64;
        let base = 25 + bytes.div_ceil(512) + 16 * unwrap.votes.len() as u64 + 1;
        assert_eq!(schedule.check_unwrap(&unwrap, 99), Ok(0));
        assert_eq!(schedule.check_unwrap(&unwrap, 100), Ok(base + 162));
        assert_eq!(schedule.check_unwrap(&unwrap, 101), Ok(base + 20));
        let migrated = crate::FastPayFeeSchedule {
            activation: Some(101),
            corrections: Some(102),
            ..schedule
        };
        assert_eq!(migrated.check_unwrap(&unwrap, 101), Ok(base + 20));
        assert_eq!(migrated.check_unwrap(&unwrap, 102), Ok(0));
        assert_eq!(
            migrated.for_vote().check_unwrap(&unwrap, 102),
            Ok(base + 20)
        );
    }

    #[test]
    fn canonical_primary_deposit_is_accepted_once_with_exact_code() {
        let owner = ml_dsa_65_keygen_from_seed(&[41; 32]);
        let validator = ml_dsa_65_keygen_from_seed(&[42; 32]);
        let chain = FastSwapChainDomainV1 {
            chain_id: "fastlane-primary-test".to_owned(),
            genesis_hash: FastSwapOpaqueHashV1([43; 48]),
            protocol_version: 1,
        };
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: chain.clone(),
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
                committee_epoch: 1,
                committee_root: FastSwapCommitteeRootV1::ZERO,
                validator_count: 1,
                quorum: 1,
            },
            validators: vec![FastSwapValidatorV1 {
                validator_id: "validator-0".to_owned(),
                public_key: validator.public_key,
            }],
        };
        committee.domain.committee_root = committee.computed_root().expect("root");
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
            balance: 100,
            sequence: 0,
            public_key_hex: Some(bytes_to_hex(&owner.public_key)),
            flags: 0,
        }]);
        ledger.fastswap_committees.push(committee);
        ledger.fast_lane_asset_rules.push(rule.clone());
        let deposit = FastLaneDepositV1 {
            everyday_intent: None,
            domain: chain,
            source_address: address,
            source_pubkey: owner.public_key.clone(),
            sequence: 1,
            fee_pft: 2,
            destination_owner_pubkey: owner.public_key.clone(),
            destination_holder_permit_id: None,
            asset_id: native,
            asset_rule_hash: rule.rule_hash().expect("rule hash"),
            amount_atoms: 10,
            nonce: [44; 32],
        };
        let signed = SignedFastLaneDepositV1 {
            signature: ml_dsa_65_sign_with_context(
                &owner.private_key,
                &deposit.signing_bytes().expect("deposit bytes"),
                FASTLANE_DEPOSIT_CONTEXT_V1,
            )
            .expect("sign"),
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            deposit,
        };
        let transaction = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::Deposit { signed },
        };
        let rules = crate::AssetExecutionCompatibility::strict()
            .with_fee_schedule_v1_activation_height(Some(11));
        let before = ledger.clone();
        let rejected = execute_fastlane_primary_transaction_with_compatibility(
            &mut ledger,
            &transaction,
            11,
            rules,
        );
        assert_eq!(rejected.code, "fee_too_low");
        assert!(rejected.minimum_fee >= 22);
        assert_eq!(ledger, before);
        let receipt = execute_fastlane_primary_transaction_with_compatibility(
            &mut ledger,
            &transaction,
            10,
            rules,
        );
        assert!(receipt.accepted);
        assert_eq!(receipt.code, "fastlane_deposit_applied");
        assert_eq!(receipt.fee_charged, 2);
        assert_eq!(receipt.fee_burned, 2);
        assert_eq!(ledger.accounts[0].balance, 88);
        assert_eq!(ledger.fast_lane_reserves[0].amount_atoms, 10);
        assert_eq!(ledger.fast_lane_deposit_receipts.len(), 1);
        let after = ledger.clone();
        let duplicate = execute_fastlane_primary_transaction(&mut ledger, &transaction, 10);
        assert!(!duplicate.accepted);
        assert_eq!(ledger, after);

        let retired = ledger.fastswap_committees[0].clone();
        assert!(fastlane_redemption_committee_active(&ledger, &retired));
        let mut replacement = retired.clone();
        replacement.domain.committee_epoch = 2;
        replacement.domain.committee_root = FastSwapCommitteeRootV1::ZERO;
        replacement.domain.committee_root = replacement.computed_root().expect("replacement root");
        ledger.fastswap_committees.push(replacement.clone());
        assert!(!fastlane_redemption_committee_active(&ledger, &retired));
        assert!(fastlane_redemption_committee_active(&ledger, &replacement));
    }

    #[test]
    fn signed_owned_deposit_is_atomic_conserving_and_replay_safe() {
        let owner = ml_dsa_65_keygen_from_seed(&[51; 32]);
        let address = address_from_public_key(&owner.public_key);
        let mut ledger = LedgerState::new(vec![Account {
            root_authority: None,
            address: address.clone(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        }]);
        let deposit = OwnedDepositV1 {
            everyday_intent: None,
            domain: FastSwapChainDomainV1 {
                chain_id: "owned-deposit-test".to_owned(),
                genesis_hash: FastSwapOpaqueHashV1([52; 48]),
                protocol_version: 1,
            },
            source_address: address,
            source_pubkey: owner.public_key.clone(),
            sequence: 1,
            fee_pft: 2,
            destination_owner_pubkey: owner.public_key.clone(),
            asset: "PFT".to_owned(),
            amount_atoms: 40,
            valid_through_height: 20,
            nonce: [53; 32],
        };
        let signed = SignedOwnedDepositV1 {
            signature: ml_dsa_65_sign_with_context(
                &owner.private_key,
                &deposit.signing_bytes().expect("deposit bytes"),
                OWNED_DEPOSIT_CONTEXT_V1,
            )
            .expect("sign"),
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            deposit,
        };
        let transaction = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::OwnedDeposit { signed },
        };

        let rules = crate::AssetExecutionCompatibility::strict()
            .with_fee_schedule_v1_activation_height(Some(11));
        let before = ledger.clone();
        let rejected = execute_fastlane_primary_transaction_with_compatibility(
            &mut ledger,
            &transaction,
            11,
            rules,
        );
        assert_eq!(rejected.code, "fee_too_low");
        assert!(rejected.minimum_fee >= 22);
        assert_eq!(ledger, before);
        let receipt = execute_fastlane_primary_transaction_with_compatibility(
            &mut ledger,
            &transaction,
            10,
            rules,
        );
        assert!(receipt.accepted);
        assert_eq!(receipt.code, "owned_deposit_applied");
        assert_eq!(receipt.fee_charged, 2);
        assert_eq!(receipt.fee_burned, 2);
        assert_eq!(ledger.accounts[0].balance, 58);
        assert_eq!(ledger.accounts[0].sequence, 1);
        assert_eq!(
            ledger.accounts[0].public_key_hex.as_deref(),
            Some(bytes_to_hex(&owner.public_key).as_str())
        );
        assert_eq!(ledger.owned_objects.len(), 1);
        assert_eq!(ledger.owned_objects[0].value, 40);
        assert_eq!(ledger.owned_objects[0].asset, "PFT");

        let conserved = ledger.accounts[0]
            .balance
            .checked_add(ledger.owned_objects[0].value)
            .and_then(|value| value.checked_add(receipt.fee_burned))
            .expect("conserved total");
        assert_eq!(conserved, 100);

        let after = ledger.clone();
        let replay = execute_fastlane_primary_transaction(&mut ledger, &transaction, 10);
        assert!(!replay.accepted);
        assert_eq!(replay.code, "owned_deposit_rejected");
        assert_eq!(ledger, after);
    }

    #[test]
    fn signed_owned_deposit_rejects_the_declared_object_cap_without_mutation() {
        let owner = ml_dsa_65_keygen_from_seed(&[54; 32]);
        let address = address_from_public_key(&owner.public_key);
        let mut ledger = LedgerState::new(vec![Account {
            root_authority: None,
            address: address.clone(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        }]);
        ledger.owned_objects = postfiat_types::ledger_vec(
            (0..postfiat_types::MAX_OWNED_OBJECTS)
                .map(|index| OwnedObject {
                    owner_address: None,
                    id: format!("occupied-object-{index}"),
                    version: 1,
                    owner_pubkey_hex: "occupied-owner".to_string(),
                    value: 1,
                    asset: "PFT".to_string(),
                })
                .collect(),
        );
        let account_before = ledger.accounts[0].clone();
        let deposit = OwnedDepositV1 {
            everyday_intent: None,
            domain: FastSwapChainDomainV1 {
                chain_id: "owned-deposit-test".to_owned(),
                genesis_hash: FastSwapOpaqueHashV1([55; 48]),
                protocol_version: 1,
            },
            source_address: address,
            source_pubkey: owner.public_key.clone(),
            sequence: 1,
            fee_pft: 1,
            destination_owner_pubkey: owner.public_key.clone(),
            asset: "PFT".to_owned(),
            amount_atoms: 40,
            valid_through_height: 20,
            nonce: [56; 32],
        };
        let signed = SignedOwnedDepositV1 {
            signature: ml_dsa_65_sign_with_context(
                &owner.private_key,
                &deposit.signing_bytes().expect("deposit bytes"),
                OWNED_DEPOSIT_CONTEXT_V1,
            )
            .expect("sign"),
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            deposit,
        };
        let receipt = execute_fastlane_primary_transaction(
            &mut ledger,
            &FastLanePrimaryTransactionV1 {
                operation: FastLanePrimaryOperationV1::OwnedDeposit { signed },
            },
            10,
        );

        assert!(!receipt.accepted);
        assert_eq!(receipt.code, "owned_deposit_rejected");
        assert!(receipt.message.contains("ResourceLimitExceeded"));
        assert_eq!(ledger.accounts[0], account_before);
        assert_eq!(
            ledger.owned_objects.len(),
            postfiat_types::MAX_OWNED_OBJECTS
        );
    }

    #[test]
    fn signed_owned_deposit_failure_matrix_never_mutates() {
        let owner = ml_dsa_65_keygen_from_seed(&[61; 32]);
        let address = address_from_public_key(&owner.public_key);
        let base = LedgerState::new(vec![Account {
            root_authority: None,
            address: address.clone(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        }]);
        let deposit = OwnedDepositV1 {
            everyday_intent: None,
            domain: FastSwapChainDomainV1 {
                chain_id: "owned-deposit-test".to_owned(),
                genesis_hash: FastSwapOpaqueHashV1([62; 48]),
                protocol_version: 1,
            },
            source_address: address,
            source_pubkey: owner.public_key.clone(),
            sequence: 1,
            fee_pft: 1,
            destination_owner_pubkey: owner.public_key.clone(),
            asset: "PFT".to_owned(),
            amount_atoms: 10,
            valid_through_height: 20,
            nonce: [63; 32],
        };
        let sign = |deposit: OwnedDepositV1| SignedOwnedDepositV1 {
            signature: ml_dsa_65_sign_with_context(
                &owner.private_key,
                &deposit.signing_bytes().expect("deposit bytes"),
                OWNED_DEPOSIT_CONTEXT_V1,
            )
            .expect("sign"),
            algorithm_id: FASTSWAP_ML_DSA_65.to_owned(),
            deposit,
        };
        let mut cases = Vec::new();
        let mut wrong_asset = deposit.clone();
        wrong_asset.asset = "pfUSDC".to_owned();
        cases.push((sign(wrong_asset), 10));
        let mut wrong_sequence = deposit.clone();
        wrong_sequence.sequence = 2;
        cases.push((sign(wrong_sequence), 10));
        let mut too_large = deposit.clone();
        too_large.amount_atoms = 100;
        cases.push((sign(too_large), 10));
        cases.push((sign(deposit.clone()), 21));
        let mut bad_signature = sign(deposit);
        bad_signature.signature[0] ^= 1;
        cases.push((bad_signature, 10));

        for (signed, height) in cases {
            let mut ledger = base.clone();
            let transaction = FastLanePrimaryTransactionV1 {
                operation: FastLanePrimaryOperationV1::OwnedDeposit { signed },
            };
            let receipt = execute_fastlane_primary_transaction(&mut ledger, &transaction, height);
            assert!(!receipt.accepted);
            assert_eq!(receipt.code, "owned_deposit_rejected");
            assert_eq!(ledger, base);
        }
    }

    #[test]
    fn ordered_fastpay_recovery_cancels_and_permanently_fences_a_late_certificate() {
        let (mut ledger, certificate, signed_order) =
            fastpay_ordered_recovery_fixture("ordered-cancel-input");
        let decision = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string(),
                    submitted_at_height: 110,
                    signed_order: FastPaySignedOrderV1::Transfer(signed_order),
                    cancel_attestations: Vec::new(),
                },
            },
        };
        let receipt = execute_fastlane_primary_transaction(&mut ledger, &decision, 110);
        assert!(receipt.accepted);
        assert_eq!(receipt.code, "fastpay_recovery_cancelled");
        assert_eq!(ledger.owned_objects[0].version, 2);
        assert_eq!(ledger.owned_objects[0].value, 100);
        assert_eq!(ledger.fastpay_version_fences.len(), 1);

        let cancelled = ledger.clone();
        let late_reveal = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(certificate),
            },
        };
        let late = execute_fastlane_primary_transaction(&mut ledger, &late_reveal, 111);
        assert!(!late.accepted);
        assert_eq!(late.code, "fastpay_recovery_reveal_rejected");
        assert_eq!(ledger, cancelled);
    }

    #[test]
    fn ordered_fastpay_recovery_reveal_confirms_exactly_once_with_conservation() {
        let (mut ledger, certificate, signed_order) =
            fastpay_ordered_recovery_fixture("ordered-confirm-input");
        let reveal = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(certificate.clone()),
            },
        };
        let revealed = execute_fastlane_primary_transaction(&mut ledger, &reveal, 106);
        assert!(revealed.accepted);
        assert_eq!(revealed.code, "fastpay_recovery_certificate_revealed");
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
        assert_eq!(ledger.owned_objects[0].value, 100);

        let decision = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string(),
                    submitted_at_height: 110,
                    signed_order: FastPaySignedOrderV1::Transfer(signed_order),
                    cancel_attestations: Vec::new(),
                },
            },
        };
        let confirmed = execute_fastlane_primary_transaction(&mut ledger, &decision, 110);
        assert!(confirmed.accepted);
        assert_eq!(confirmed.code, "fastpay_recovery_confirmed");
        assert!(ledger
            .owned_objects
            .iter()
            .all(|object| object.id != "ordered-confirm-input"));
        assert_eq!(
            ledger
                .owned_objects
                .iter()
                .map(|object| object.value)
                .sum::<u64>()
                + certificate.order.fee,
            100
        );
        assert_eq!(ledger.fastpay_version_fences.len(), 1);
        assert_eq!(
            ledger.fastpay_version_fences[0].certificate,
            Some(FastPayCertificateV1::Transfer(certificate))
        );

        let terminal = ledger.clone();
        let replay = execute_fastlane_primary_transaction(&mut ledger, &decision, 110);
        assert!(replay.accepted);
        assert_eq!(replay.code, "fastpay_recovery_confirmed");
        assert_eq!((replay.fee_charged, replay.fee_burned), (0, 0));
        assert_eq!(ledger, terminal);
    }

    #[test]
    fn fastpay_pricing_legacy_ignores_exact_quorum() {
        let (mut ledger, certificate, signed_order) = fastpay_ordered_recovery_fixture("legacy");
        assert_eq!(certificate.votes.len(), 4);
        assert_eq!(ledger.fastpay_recovery_committees[0].quorum, 3);
        let mut run = |operation, height| {
            execute_fastlane_primary_transaction_with_policy(
                &mut ledger,
                &FastLanePrimaryTransactionV1 { operation },
                height,
                crate::AssetExecutionCompatibility::strict(),
                FastPayFilingExecutionPolicy {
                    pricing_v1_active: true,
                    exact_quorum_active: true,
                },
            )
        };
        assert!(
            run(
                FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                    certificate: FastPayCertificateV1::Transfer(certificate),
                },
                106
            )
            .accepted
        );
        assert!(
            run(
                FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                    request: FastPayRecoveryDecisionRequestV1 {
                        schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                        submitted_at_height: 110,
                        signed_order: FastPaySignedOrderV1::Transfer(signed_order),
                        cancel_attestations: Vec::new(),
                    },
                },
                110
            )
            .accepted
        );
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn fastpay_pricing_exact_quorum_policy() {
        use crate::{owned_unwrap_v3_signing_bytes, OWNED_UNWRAP_CONTEXT_V3};
        use postfiat_crypto_provider::signature;
        use postfiat_types::{root_accounts::*, *};
        let old = signature::keygen_from_seed(EVERYDAY, &[31; 32]).unwrap();

        let owner = RootAddress::derive(ChainHash::Sha3_384, &[0x12; 64]).to_string();
        let recipient = RootAddress::derive(ChainHash::Sha3_384, &[0x13; 64]).to_string();
        let public = bytes_to_hex(&old.public_key);
        let key = |guard, epoch, hex: &str, from, end| EverydayEpoch {
            rotated_root: None,
            epoch,
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            public_key_hex: hex.into(),
            guard,
            active_from_height: from,
            superseded_at_height: end,
        };
        let account = |epoch, hex: &str, epochs| {
            let mut a = Account::new(&owner, 100, Some(hex.into()));
            a.root_authority = Some(RootAuthority {
                root_sequence: None,
                spending: Default::default(),
                root_public_key_hex: "12".repeat(64),
                everyday_scheme: EVERYDAY.algorithm_id().into(),
                epoch,
                epochs,
                free_edit: false,
                protection_fees: 0,
            });
            a
        };
        let mut ledger = LedgerState::new(vec![account(
            1u64,
            &public,
            vec![key(false, 1, &public, 90, None)],
        )]);
        crate::tests::initialize_appointment_index(&mut ledger);
        ledger.owned_objects.push(OwnedObject {
            id: "payment".into(),
            version: 1,
            owner_pubkey_hex: public.clone(),
            owner_address: Some(owner.clone()),
            value: 100,
            asset: "PFT".into(),
        });
        let keys = (0..25)
            .map(|i| {
                (
                    format!("member-{i:02}"),
                    signature::keygen_from_seed(validator_profile::ACTIVE, &[i; 32]).unwrap(),
                )
            })
            .collect::<Vec<_>>();
        let pks = keys
            .iter()
            .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
            .collect::<Vec<_>>();
        let committee = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
            "chain".into(),
            "11".repeat(48),
            3,
            7,
            90,
            110,
            pks.clone(),
            validator_profile::ACTIVE,
        )
        .unwrap();
        let domain = committee.certificate_domain();

        let mut order = OwnedUnwrapOrderV3 {
            domain: domain.clone(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: Some(1),
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: 7,
                lock_id: String::new(),
                valid_from_height: 100,
                expires_at_height: 110,
                recovery_closes_at_height: 120,
            },
            inputs: vec![OwnedObjectRef {
                id: "payment".into(),
                version: 1,
            }],
            to_address: recipient.clone(),
            amount: 98,
            fee: 1,
            asset: "PFT".into(),
            nonce: 1,
            memos: vec![],
        };

        order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
        let bytes = owned_unwrap_v3_signing_bytes(&order);
        let signed = SignedOwnedUnwrapOrderV3 {
            order: order.clone(),
            owner_pubkey_hex: public.clone(),
            owner_signature_hex: bytes_to_hex(
                &signature::sign(
                    EVERYDAY,
                    &old.private_key,
                    &everyday_lane_context(OWNED_UNWRAP_CONTEXT_V3, 1),
                    &bytes,
                )
                .unwrap(),
            ),
        };
        let votes = keys
            .iter()
            .take(18)
            .map(|(id, k)| OwnedUnwrapVote {
                validator_id: id.clone(),
                signature_hex: bytes_to_hex(
                    &signature::sign(
                        validator_profile::ACTIVE,
                        &k.private_key,
                        OWNED_UNWRAP_CONTEXT_V3,
                        &bytes,
                    )
                    .unwrap(),
                ),
            })
            .collect();
        let mut cert = OwnedUnwrapCertificateV3 {
            order,
            owner_pubkey_hex: public.clone(),
            owner_signature_hex: signed.owner_signature_hex.clone(),
            votes,
        };

        ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 90,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
            retired_schemes: Default::default(),
        });
        ledger.fastpay_recovery_committees.push(committee);
        let mut genesis = Genesis::new("chain");
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        genesis.fastpay_compact_recovery_activation_height = Some(1);
        let compatibility =
            crate::AssetExecutionCompatibility::strict().with_account_profile(&genesis);
        let run = |l: &mut LedgerState, op, h, exact| {
            execute_fastlane_primary_transaction_with_policy(
                l,
                &FastLanePrimaryTransactionV1 { operation: op }
                    .compacted()
                    .unwrap(),
                h,
                compatibility,
                FastPayFilingExecutionPolicy {
                    pricing_v1_active: exact,
                    exact_quorum_active: exact,
                },
            )
        };
        let reveal = |c| FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Unwrap(c),
        };
        let decision = |cancel_attestations| FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: 120,
                signed_order: FastPaySignedOrderV1::Unwrap(signed.clone()),
                cancel_attestations,
            },
        };
        for n in [5, 18] {
            let mut truncated = cert.clone();
            truncated.votes.truncate(n);
            let mut tx = FastLanePrimaryTransactionV1 {
                operation: reveal(truncated),
            }
            .compacted()
            .unwrap();
            let FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact } =
                &mut tx.operation
            else {
                unreachable!()
            };
            // Keep the count but remove every encoded vote.
            let vote_bytes = 1 + keys[0].0.len() + 1 + validator_profile::ACTIVE.signature_len();
            compact.truncate(compact.len() - n * vote_bytes);
            assert!(compact.ends_with(&(n as u16).to_be_bytes()));
            let receipt = execute_fastlane_primary_transaction_with_policy(
                &mut ledger,
                &tx,
                111,
                compatibility,
                FastPayFilingExecutionPolicy {
                    pricing_v1_active: true,
                    exact_quorum_active: true,
                },
            );
            assert_eq!(receipt.code, "fastlane_bad_envelope");
            assert_eq!(receipt.tx_id, "fastlane-invalid-id");
        }
        let code = "fastpay_filing_untrimmed_witnesses";
        assert!(run(&mut ledger.clone(), reveal(cert.clone()), 111, false).accepted);
        let untrimmed = run(&mut ledger, reveal(cert.clone()), 111, true);
        assert_eq!(untrimmed.code, code);
        let original = FastLanePrimaryTransactionV1 {
            operation: reveal(cert.clone()),
        }
        .compacted()
        .unwrap();
        assert_eq!(untrimmed.tx_id, bytes_to_hex(&original.tx_id().unwrap().0));
        assert_eq!(run(&mut ledger, decision(vec![]), 120, true).code, code);
        let extra = cert
            .votes
            .iter()
            .map(|v| FastPayCancelAttestationV1 {
                schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                domain: domain.clone(),
                committee_epoch: 7,
                lock_id: cert.order.recovery.lock_id.clone(),
                inputs: cert.order.inputs.clone(),
                validator_id: v.validator_id.clone(),
                signature_hex: v.signature_hex.clone(),
            })
            .collect();
        assert_eq!(run(&mut ledger, decision(extra), 120, true).code, code);
        cert.votes.pop();
        let late = FastLanePrimaryTransactionV1 {
            operation: reveal(cert.clone()),
        }
        .compacted()
        .unwrap();
        let mut redeemed = ledger.clone();
        let permanent = compatibility.with_fastpay_redemption_v1_activation_height(Some(120));
        let redeem = |ledger: &mut LedgerState| {
            execute_fastlane_primary_transaction_with_compatibility(ledger, &late, 500, permanent)
        };
        let receipt = redeem(&mut redeemed);
        assert_eq!(receipt.code, FASTPAY_RECOVERY_CONFIRMED, "{receipt:?}");
        assert_eq!((receipt.fee_charged, receipt.fee_burned), (1, 1));
        assert_eq!(redeemed.account(&recipient).unwrap().balance, 98);
        let before = redeemed.clone();
        assert!(!redeem(&mut redeemed).accepted);
        assert_eq!(redeemed, before);
        assert!(run(&mut ledger, reveal(cert.clone()), 111, true).accepted);
        assert!(!run(&mut ledger, reveal(cert), 111, true).accepted);
        for _ in 0..2 {
            let receipt = run(&mut ledger, decision(vec![]), 120, true);
            assert!(receipt.accepted, "{receipt:?}");
        }
    }
}
