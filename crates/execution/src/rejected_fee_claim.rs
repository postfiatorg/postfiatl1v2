// Fee claim for rejected transactions (XRPL `tec` semantics) and the governed
// destination-memo rule.
//
// A certified transparent block may contain a transaction that execution
// rejects. Before `rejected_tx_fee_activation_height` such a rejection is free.
// From that height, the batch executor passes every rejected receipt through a
// `claim_rejected_*_fee` function. The claim re-verifies, against the ledger as
// it stood before the transaction (rejections never mutate it), that the
// transaction:
//
// 1. passes its envelope `validate()` (well formed, within size limits);
// 2. matches this chain's domain: chain id, genesis hash, protocol version,
//    address namespace, transaction kind;
// 3. authenticates: ML-DSA-65, signature valid, the key derives the payer's
//    address, and the key equals any key already bound to the account;
// 4. uses exactly the payer's next sequence;
// 5. declares at least the minimum fee, and the payer can pay that fee while
//    keeping the account reserve.
//
// If all five hold and the rejection is not an expiry or a disabled feature
// (`FEE_CLAIM_EXCLUDED_REJECTION_CODES`), the declared fee is debited and
// burned, the sequence is consumed, a still-unbound public key is bound (as on
// any first spend), and the receipt code becomes `tec_<original code>`.
// Nothing else changes. Otherwise the original receipt is returned unchanged.

/// Rejections that are never fee-claimed even when the transaction
/// authenticates and can pay: the signer's own validity window has passed, or
/// the feature the transaction uses is disabled at this height (XRPL
/// `tefMAX_LEDGER` / `temDISABLED`).
pub const FEE_CLAIM_EXCLUDED_REJECTION_CODES: &[&str] = &[
    "root_profile_inactive",
    "everyday_scheme_retired",
    "guard_limit_exceeded",
    "guard_requires_root",
    "guard_meter_overflow",
    "bad_guard_height",
    "swap_expired",
    "atomic_swap_paused",
    "atomic_swap_not_active",
    "account_set_not_active",
    "issued_payment_v2_not_active",
    "yolo_target_inactive",
];

/// Whether a rejection code may be fee-claimed, provided the transaction also
/// passes the authentication, sequence and fee-affordability checks.
pub fn rejection_code_is_fee_claimable(code: &str) -> bool {
    !FEE_CLAIM_EXCLUDED_REJECTION_CODES.contains(&code)
        && !code.starts_with(postfiat_types::RECEIPT_CODE_FEE_CLAIMED_PREFIX)
}

/// Rejects a covered payment that carries no memo when the destination has
/// `ACCOUNT_FLAG_REQUIRE_MEMO` and `require_memo_activation_height` is active.
fn require_destination_memo(
    ledger: &LedgerState,
    destination: &str,
    memo_count: usize,
    compatibility: AssetExecutionCompatibility,
    block_height: u64,
) -> Result<(), (&'static str, String)> {
    if memo_count > 0 || !compatibility.require_memo_active(block_height) {
        return Ok(());
    }
    if ledger
        .account(destination)
        .is_some_and(postfiat_types::Account::requires_memo)
    {
        return Err((
            postfiat_types::RECEIPT_CODE_DESTINATION_MEMO_REQUIRED,
            format!("destination `{destination}` requires at least one memo"),
        ));
    }
    Ok(())
}

struct FeeClaimDebit {
    payer: String,
    public_key_hex: String,
    balance_after_fee: u64,
    sequence: u64,
}

struct SingleSignerFeeClaim<'a> {
    chain_id: &'a str,
    genesis_hash: &'a str,
    protocol_version: u32,
    address_namespace: &'a str,
    transaction_kind: &'a str,
    expected_transaction_kind: &'a str,
    signature_algorithm_id: &'a str,
    envelope_algorithm_id: &'a str,
    payer: &'a str,
    public_key_hex: &'a str,
    signature_hex: &'a str,
    signing_bytes: &'a [u8],
    sequence: u64,
    fee: u64,
    minimum_fee: u64,
}

fn fee_claim_requested(
    receipt: &Receipt,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> bool {
    !receipt.accepted
        && compatibility.rejected_tx_fee_active(block_height)
        && rejection_code_is_fee_claimable(&receipt.code)
}

/// Checks 2-5 of the module comment for a single-signer envelope.
#[cfg(test)]
fn single_signer_fee_claim_debit(
    genesis: &Genesis,
    ledger: &LedgerState,
    claim: SingleSignerFeeClaim<'_>,
    block_height: u64,
) -> Option<FeeClaimDebit> {
    family_fee_claim_debit(genesis, ledger, claim, block_height, None, Vec::new)
}

fn family_fee_claim_debit(
    genesis: &Genesis,
    ledger: &LedgerState,
    claim: SingleSignerFeeClaim<'_>,
    block_height: u64,
    auth: Option<&postfiat_types::RootBusinessAuthorization>,
    body: impl FnOnce() -> Vec<u8>,
) -> Option<FeeClaimDebit> {
    if auth.is_some() && genesis.root_account_hash.is_none() {
        return None;
    }
    if claim.chain_id != genesis.chain_id
        || claim.genesis_hash != genesis_hash(genesis)
        || claim.protocol_version != genesis.protocol_version
        || claim.address_namespace != ADDRESS_NAMESPACE
        || claim.transaction_kind != claim.expected_transaction_kind
        || claim.envelope_algorithm_id != claim.signature_algorithm_id
    {
        return None;
    }
    let scheme = account_schemes(genesis, auth.is_some())
        .parse(claim.signature_algorithm_id)
        .ok()?;
    let public_key = hex_to_bytes(claim.public_key_hex).ok()?;
    let signature = hex_to_bytes(claim.signature_hex).ok()?;
    let account = ledger.account(claim.payer)?;
    // Do not pay for a first signature verification on a pre-auth rejection
    // that cannot possibly fund a fee claim.
    if claim.fee < claim.minimum_fee || account.balance < claim.fee {
        return None;
    }
    verify_account_signature(
        genesis,
        ledger,
        claim.payer,
        scheme,
        &public_key,
        claim.signing_bytes,
        &signature,
        Some(block_height),
    )
    .ok()?;
    if auth.is_some() && account.root_authority.as_ref().is_none_or(|a| a.epoch == 0) {
        return None;
    }
    let expected_sequence = family_signer_counter(
        ledger,
        account,
        claim.public_key_hex,
        auth,
        block_height,
        body,
    )
    .ok()?
    .checked_add(1)?;
    if claim.sequence != expected_sequence || claim.fee < claim.minimum_fee {
        return None;
    }
    let balance_after_fee = account.balance.checked_sub(claim.fee)?;
    if account_reserve_violation(claim.payer, balance_after_fee).is_some() {
        return None;
    }
    Some(FeeClaimDebit {
        payer: claim.payer.to_string(),
        public_key_hex: claim.public_key_hex.to_string(),
        balance_after_fee,
        sequence: expected_sequence,
    })
}

fn apply_fee_claim_debit(ledger: &mut LedgerState, debit: &FeeClaimDebit, bind_key: bool) -> bool {
    let Some(account) = ledger.account_mut(&debit.payer) else {
        return false;
    };
    if bind_key && account.public_key_hex.is_none() {
        account.public_key_hex = Some(debit.public_key_hex.clone());
    }
    account.balance = debit.balance_after_fee;
    account.sequence = debit.sequence;
    true
}

fn fee_claimed_receipt(
    rejected: Receipt,
    fee_charged: u64,
    minimum_fee: u64,
    state_expansion_fee: u64,
) -> Receipt {
    let message = format!(
        "{}; fee of {fee_charged} atoms claimed and burned, sequence consumed",
        rejected.message
    );
    Receipt::rejected(
        rejected.tx_id,
        format!(
            "{}{}",
            postfiat_types::RECEIPT_CODE_FEE_CLAIMED_PREFIX,
            rejected.code
        ),
        message,
    )
    .with_fee_policy_and_state_expansion(
        fee_charged,
        fee_charged,
        minimum_fee,
        ACCOUNT_RESERVE,
        state_expansion_fee,
    )
}

fn claim_single_signer_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    receipt: Receipt,
    claim: SingleSignerFeeClaim<'_>,
    state_expansion_fee: u64,
    block_height: u64,
) -> Receipt {
    claim_family_fee(
        genesis,
        ledger,
        receipt,
        claim,
        state_expansion_fee,
        block_height,
        None,
        Vec::new,
    )
}

#[allow(clippy::too_many_arguments)]
fn claim_family_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    receipt: Receipt,
    claim: SingleSignerFeeClaim<'_>,
    state_expansion_fee: u64,
    block_height: u64,
    auth: Option<&postfiat_types::RootBusinessAuthorization>,
    body: impl FnOnce() -> Vec<u8>,
) -> Receipt {
    let fee = claim.fee;
    let minimum_fee = claim.minimum_fee;
    let Some(debit) = family_fee_claim_debit(genesis, ledger, claim, block_height, auth, body)
    else {
        return receipt;
    };
    if auth.is_some() {
        let payer = ledger
            .account_mut(&debit.payer)
            .expect("verified fee payer");
        commit_family_signer(
            payer,
            true,
            &debit.public_key_hex,
            block_height,
            debit.sequence,
        );
        payer.balance = debit.balance_after_fee;
        return fee_claimed_receipt(receipt, fee, minimum_fee, state_expansion_fee);
    }
    if genesis.root_account_hash.is_some() {
        let Some(account) = ledger.account_mut(&debit.payer) else {
            return receipt;
        };
        if meter_native_debit(genesis, account, Some(block_height), u128::from(fee)).is_err() {
            return receipt;
        }
    }
    // A failed v1 proof consumes replay protection without a first-spend key binding.
    if !apply_fee_claim_debit(ledger, &debit, receipt.code != "invalid_proof") {
        return receipt;
    }
    fee_claimed_receipt(receipt, fee, minimum_fee, state_expansion_fee)
}

/// Fee claim for a rejected `transparent_transfer` receipt.
pub fn claim_rejected_transfer_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transfer: &SignedTransfer,
    receipt: Receipt,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    if !everyday_intent_matches(
        transfer.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transfer.unsigned.from,
        &transfer.algorithm_id,
    ) {
        return receipt;
    }
    if genesis.root_account_hash.is_some()
        && destination_address_rejection_for_genesis(
            genesis,
            &transfer_destination_addresses(transfer),
        )
        .is_some()
    {
        return receipt;
    }

    // A bound Orchard deposit funding transfer is refused outside its atomic
    // deposit; claiming its fee there would still debit the signer and consume
    // the sequence the deposit needs.
    if transfer.unsigned.orchard_deposit_binding.is_some() {
        return receipt;
    }
    if !fee_claim_requested(&receipt, block_height, compatibility) || transfer.validate().is_err() {
        return receipt;
    }
    let unsigned = &transfer.unsigned;
    let state_expansion_fee = transfer_state_expansion_fee(ledger, transfer);
    let minimum_fee = if compatibility.fee_schedule_v1_for_genesis(genesis, block_height) {
        let Some(fee) = signed_fee_v1(
            serde_json::to_vec(transfer),
            TxFamily::TransparentTransfer,
            &transfer.algorithm_id,
            false,
            state_expansion_fee,
            state_expansion_fee > 0,
        ) else {
            return receipt;
        };
        fee
    } else {
        minimum_transfer_fee_for_ledger(ledger, transfer)
    };
    let signing_bytes = unsigned.signing_bytes();
    claim_single_signer_fee(
        genesis,
        ledger,
        receipt,
        SingleSignerFeeClaim {
            chain_id: &unsigned.chain_id,
            genesis_hash: &unsigned.genesis_hash,
            protocol_version: unsigned.protocol_version,
            address_namespace: &unsigned.address_namespace,
            transaction_kind: &unsigned.transaction_kind,
            expected_transaction_kind: TRANSFER_TRANSACTION_KIND,
            signature_algorithm_id: &unsigned.signature_algorithm_id,
            envelope_algorithm_id: &transfer.algorithm_id,
            payer: &unsigned.from,
            public_key_hex: &transfer.public_key_hex,
            signature_hex: &transfer.signature_hex,
            signing_bytes: &signing_bytes,
            sequence: unsigned.sequence,
            fee: unsigned.fee,
            minimum_fee,
        },
        state_expansion_fee,
        block_height,
    )
}

/// Fee claim for a rejected `payment_v2` receipt.
pub fn claim_rejected_payment_v2_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    payment: &SignedPaymentV2,
    receipt: Receipt,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    if !everyday_intent_matches(
        payment.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &payment.unsigned.from,
        &payment.algorithm_id,
    ) {
        return receipt;
    }
    if genesis.root_account_hash.is_some()
        && destination_address_rejection_for_genesis(
            genesis,
            &payment_v2_destination_addresses(payment),
        )
        .is_some()
    {
        return receipt;
    }

    if !fee_claim_requested(&receipt, block_height, compatibility)
        || payment
            .validate_with_allowed_schemes(&account_schemes(genesis, false))
            .is_err()
    {
        return receipt;
    }
    let unsigned = &payment.unsigned;
    let state_expansion_fee = payment_v2_state_expansion_fee(ledger, payment);
    let minimum_fee = if compatibility.fee_schedule_v1_for_genesis(genesis, block_height) {
        let Some(fee) = signed_fee_v1(
            serde_json::to_vec(payment),
            TxFamily::TransparentTransfer,
            &payment.algorithm_id,
            false,
            state_expansion_fee,
            state_expansion_fee > 0,
        ) else {
            return receipt;
        };
        fee
    } else {
        minimum_payment_v2_fee_for_ledger(ledger, payment)
    };
    let signing_bytes = unsigned.signing_bytes();
    claim_single_signer_fee(
        genesis,
        ledger,
        receipt,
        SingleSignerFeeClaim {
            chain_id: &unsigned.chain_id,
            genesis_hash: &unsigned.genesis_hash,
            protocol_version: unsigned.protocol_version,
            address_namespace: &unsigned.address_namespace,
            transaction_kind: &unsigned.transaction_kind,
            expected_transaction_kind: PAYMENT_V2_TRANSACTION_KIND,
            signature_algorithm_id: &unsigned.signature_algorithm_id,
            envelope_algorithm_id: &payment.algorithm_id,
            payer: &unsigned.from,
            public_key_hex: &payment.public_key_hex,
            signature_hex: &payment.signature_hex,
            signing_bytes: &signing_bytes,
            sequence: unsigned.sequence,
            fee: unsigned.fee,
            minimum_fee,
        },
        state_expansion_fee,
        block_height,
    )
}

/// Fee claim for a rejected asset-transaction receipt, including the
/// governed vault-bridge route rejection raised before execution.
pub fn claim_rejected_asset_transaction_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    receipt: Receipt,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return receipt;
    }

    if matches!(&transaction.unsigned.operation, AssetTransactionOperation::AssetBurn(burn) if burn.orchard_delivery.is_some())
    {
        // Bound burns execute only in the matching atomic shielded entry.
        return receipt;
    }
    if genesis.root_account_hash.is_some()
        && destination_address_rejection_for_genesis(
            genesis,
            &asset_transaction_destination_addresses(transaction),
        )
        .is_some()
    {
        return receipt;
    }

    let mut compatibility = compatibility.with_fee_schedule_v1_genesis(genesis);
    let v1 = compatibility.fee_schedule_v1_active(block_height);
    if v1 {
        if asset_fee_family_v1(&transaction.unsigned.operation) == Some(TxFamily::Sp1Groth16Asset) {
            // Only a verifier failure may trigger the proof claim. In particular an
            // admission, precondition or authentication failure is a free skip.
            if receipt.code != "invalid_proof"
                || receipt.tx_id != asset_transaction_tx_id(transaction)
            {
                return receipt;
            }
            compatibility =
                compatibility.with_rejected_tx_fee_activation_height(Some(block_height));
        }
        let reserve = asset_transaction_state_expansion_fee_with_compatibility(
            ledger,
            transaction,
            block_height,
            compatibility,
        );
        if asset_fee_v1(transaction, reserve).is_none_or(|floor| transaction.unsigned.fee < floor) {
            return receipt;
        }
    }
    if !fee_claim_requested(&receipt, block_height, compatibility)
        || verify_settlement_fee_observers(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        )
        .is_err()
    {
        return receipt;
    }
    #[cfg(feature = "new-devnet-accounts")]
    if transaction.unsigned.root_business.is_some()
        || matches!(
            transaction.unsigned.operation,
            AssetTransactionOperation::RootPayment(_)
                | AssetTransactionOperation::RecoverOwnedObject(_)
        )
    {
        if !fee_claim_requested(&receipt, block_height, compatibility) {
            return receipt;
        }
        return match root_accounts::claim_business_fee(
            genesis,
            ledger,
            transaction,
            block_height,
            compatibility,
        ) {
            Some((minimum, expansion)) => {
                fee_claimed_receipt(receipt, transaction.unsigned.fee, minimum, expansion)
            }
            None => receipt,
        };
    }
    if genesis.root_account_hash.is_some()
        && ledger
            .account(&transaction.unsigned.source)
            .is_some_and(|a| a.spending_guard_enabled())
        && everyday_asset_needs_root(ledger, &transaction.unsigned.operation, block_height)
    {
        return receipt;
    }
    if transaction.unsigned.uses_root_authority()
        || !fee_claim_requested(&receipt, block_height, compatibility)
        || transaction
            .validate_for_account_schemes(
                !compatibility.bridge_verification_rules_active(block_height),
                &account_schemes(genesis, false),
            )
            .is_err()
    {
        return receipt;
    }
    let unsigned = &transaction.unsigned;
    let (minimum_fee, state_expansion_fee) = if v1 || genesis.root_account_hash.is_some() {
        (
            minimum_asset_transaction_fee_for_ledger_with_compatibility(
                ledger,
                transaction,
                block_height,
                compatibility,
            ),
            asset_transaction_state_expansion_fee_with_compatibility(
                ledger,
                transaction,
                block_height,
                compatibility,
            ),
        )
    } else {
        (
            minimum_asset_transaction_fee_for_ledger(ledger, transaction),
            asset_transaction_state_expansion_fee(ledger, transaction),
        )
    };
    let signing_bytes = unsigned.signing_bytes();
    claim_single_signer_fee(
        genesis,
        ledger,
        receipt,
        SingleSignerFeeClaim {
            chain_id: &unsigned.chain_id,
            genesis_hash: &unsigned.genesis_hash,
            protocol_version: unsigned.protocol_version,
            address_namespace: &unsigned.address_namespace,
            transaction_kind: &unsigned.transaction_kind,
            expected_transaction_kind: unsigned.operation.transaction_kind(),
            signature_algorithm_id: &unsigned.signature_algorithm_id,
            envelope_algorithm_id: &transaction.algorithm_id,
            payer: &unsigned.source,
            public_key_hex: &transaction.public_key_hex,
            signature_hex: &transaction.signature_hex,
            signing_bytes: &signing_bytes,
            sequence: unsigned.sequence,
            fee: unsigned.fee,
            minimum_fee,
        },
        state_expansion_fee,
        block_height,
    )
}

/// Fee claim for a rejected escrow-transaction receipt.
pub fn claim_rejected_escrow_transaction_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedEscrowTransaction,
    receipt: Receipt,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return receipt;
    }

    if genesis.root_account_hash.is_some()
        && destination_address_rejection_for_genesis(
            genesis,
            &escrow_transaction_destination_addresses(transaction),
        )
        .is_some()
    {
        return receipt;
    }

    if transaction.unsigned.root_business.is_none()
        && genesis.root_account_hash.is_some()
        && ledger
            .account(&transaction.unsigned.source)
            .is_some_and(|a| a.spending_guard_enabled())
        && !matches!(
            transaction.unsigned.operation,
            EscrowTransactionOperation::EscrowFinish(_)
        )
    {
        return receipt;
    }
    if !fee_claim_requested(&receipt, block_height, compatibility)
        || transaction.validate().is_err()
    {
        return receipt;
    }
    let unsigned = &transaction.unsigned;
    let state_expansion_fee = escrow_transaction_state_expansion_fee(ledger, transaction);
    let minimum_fee = if compatibility.fee_schedule_v1_for_genesis(genesis, block_height) {
        let Some(fee) = signed_fee_v1(
            serde_json::to_vec(transaction),
            TxFamily::TransparentTransfer,
            &transaction.algorithm_id,
            transaction
                .unsigned
                .root_business
                .as_ref()
                .is_some_and(|a| a.everyday_approval.is_some()),
            state_expansion_fee,
            false,
        ) else {
            return receipt;
        };
        fee
    } else {
        minimum_escrow_transaction_fee_for_ledger(ledger, transaction)
    };
    let signing_bytes = unsigned.signing_bytes();
    claim_family_fee(
        genesis,
        ledger,
        receipt,
        SingleSignerFeeClaim {
            chain_id: &unsigned.chain_id,
            genesis_hash: &unsigned.genesis_hash,
            protocol_version: unsigned.protocol_version,
            address_namespace: &unsigned.address_namespace,
            transaction_kind: &unsigned.transaction_kind,
            expected_transaction_kind: unsigned.operation.transaction_kind(),
            signature_algorithm_id: &unsigned.signature_algorithm_id,
            envelope_algorithm_id: &transaction.algorithm_id,
            payer: &unsigned.source,
            public_key_hex: &transaction.public_key_hex,
            signature_hex: &transaction.signature_hex,
            signing_bytes: &signing_bytes,
            sequence: unsigned.sequence,
            fee: unsigned.fee,
            minimum_fee,
        },
        state_expansion_fee,
        block_height,
        unsigned.root_business.as_ref(),
        || unsigned.business_signing_bytes(),
    )
}

/// Fee claim for a rejected NFT-transaction receipt.
pub fn claim_rejected_nft_transaction_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedNftTransaction,
    receipt: Receipt,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return receipt;
    }

    if genesis.root_account_hash.is_some()
        && destination_address_rejection_for_genesis(
            genesis,
            &nft_transaction_destination_addresses(transaction),
        )
        .is_some()
    {
        return receipt;
    }

    if transaction.unsigned.root_business.is_none()
        && genesis.root_account_hash.is_some()
        && ledger
            .account(&transaction.unsigned.source)
            .is_some_and(|a| a.spending_guard_enabled())
    {
        return receipt;
    }
    if !fee_claim_requested(&receipt, block_height, compatibility)
        || transaction.validate().is_err()
    {
        return receipt;
    }
    let unsigned = &transaction.unsigned;
    let state_expansion_fee = nft_transaction_state_expansion_fee(ledger, transaction);
    let minimum_fee = if compatibility.fee_schedule_v1_for_genesis(genesis, block_height) {
        let Some(fee) = signed_fee_v1(
            serde_json::to_vec(transaction),
            nft_fee_family_v1(&transaction.unsigned.operation),
            &transaction.algorithm_id,
            transaction
                .unsigned
                .root_business
                .as_ref()
                .is_some_and(|a| a.everyday_approval.is_some()),
            state_expansion_fee,
            false,
        ) else {
            return receipt;
        };
        fee
    } else {
        minimum_nft_transaction_fee_for_ledger(ledger, transaction)
    };
    let signing_bytes = unsigned.signing_bytes();
    claim_family_fee(
        genesis,
        ledger,
        receipt,
        SingleSignerFeeClaim {
            chain_id: &unsigned.chain_id,
            genesis_hash: &unsigned.genesis_hash,
            protocol_version: unsigned.protocol_version,
            address_namespace: &unsigned.address_namespace,
            transaction_kind: &unsigned.transaction_kind,
            expected_transaction_kind: unsigned.operation.transaction_kind(),
            signature_algorithm_id: &unsigned.signature_algorithm_id,
            envelope_algorithm_id: &transaction.algorithm_id,
            payer: &unsigned.source,
            public_key_hex: &transaction.public_key_hex,
            signature_hex: &transaction.signature_hex,
            signing_bytes: &signing_bytes,
            sequence: unsigned.sequence,
            fee: unsigned.fee,
            minimum_fee,
        },
        state_expansion_fee,
        block_height,
        unsigned.root_business.as_ref(),
        || unsigned.business_signing_bytes(),
    )
}

/// Fee claim for a rejected offer-transaction receipt.
pub fn claim_rejected_offer_transaction_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedOfferTransaction,
    receipt: Receipt,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    if !everyday_intent_matches(
        transaction.unsigned.everyday_intent,
        genesis.root_account_hash,
        ledger,
        &transaction.unsigned.source,
        &transaction.algorithm_id,
    ) {
        return receipt;
    }

    if transaction.unsigned.root_business.is_none()
        && genesis.root_account_hash.is_some()
        && ledger
            .account(&transaction.unsigned.source)
            .is_some_and(|a| a.spending_guard_enabled())
        && !matches!(
            transaction.unsigned.operation,
            OfferTransactionOperation::OfferPruneIneligible(_)
        )
    {
        return receipt;
    }
    if !fee_claim_requested(
        &receipt,
        block_height,
        compatibility.without_bridge_bindings(),
    ) || transaction.validate().is_err()
    {
        return receipt;
    }
    let unsigned = &transaction.unsigned;
    let OfferFeeEstimate {
        state_expansion_fee,
        minimum_fee,
        ..
    } = offer_fee_estimate_with_compatibility(
        genesis,
        ledger,
        transaction,
        block_height,
        compatibility,
    );
    let signing_bytes = unsigned.signing_bytes();
    claim_family_fee(
        genesis,
        ledger,
        receipt,
        SingleSignerFeeClaim {
            chain_id: &unsigned.chain_id,
            genesis_hash: &unsigned.genesis_hash,
            protocol_version: unsigned.protocol_version,
            address_namespace: &unsigned.address_namespace,
            transaction_kind: &unsigned.transaction_kind,
            expected_transaction_kind: unsigned.operation.transaction_kind(),
            signature_algorithm_id: &unsigned.signature_algorithm_id,
            envelope_algorithm_id: &transaction.algorithm_id,
            payer: &unsigned.source,
            public_key_hex: &transaction.public_key_hex,
            signature_hex: &transaction.signature_hex,
            signing_bytes: &signing_bytes,
            sequence: unsigned.sequence,
            fee: unsigned.fee,
            minimum_fee,
        },
        state_expansion_fee,
        block_height,
        unsigned.root_business.as_ref(),
        || unsigned.business_signing_bytes(),
    )
}

/// Fee claim for a rejected atomic swap. Both owners signed the same swap
/// bytes, so both legs pay their declared fee and consume their sequence, but
/// only when both legs authenticate, are correctly sequenced and can pay.
/// An expired swap is never claimed.
pub fn claim_rejected_atomic_swap_fee(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAtomicSwapTransaction,
    receipt: Receipt,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) -> Receipt {
    let compatibility = compatibility.without_bridge_bindings();
    if !fee_claim_requested(&receipt, block_height, compatibility)
        || transaction.validate().is_err()
    {
        return receipt;
    }
    let unsigned = &transaction.unsigned;
    if unsigned.chain_id != genesis.chain_id
        || unsigned.genesis_hash != genesis_hash(genesis)
        || unsigned.protocol_version != genesis.protocol_version
        || unsigned.address_namespace != ADDRESS_NAMESPACE
        || compatibility.atomic_swap_paused
        || !compatibility.atomic_swap_active(block_height)
        || block_height > unsigned.expires_at_height
    {
        return receipt;
    }
    let Ok(scheme) = account_schemes(genesis, false).parse(&unsigned.signature_algorithm_id) else {
        return receipt;
    };
    let minimum_fee_0 = effective_atomic_leg_fee(
        ledger,
        transaction,
        &transaction.unsigned.leg_0,
        compatibility.fee_schedule_v1_for_genesis(genesis, block_height),
    );
    let minimum_fee_1 = effective_atomic_leg_fee(
        ledger,
        transaction,
        &transaction.unsigned.leg_1,
        compatibility.fee_schedule_v1_for_genesis(genesis, block_height),
    );
    let (Some(minimum_fee), Some(state_expansion_fee), Some(fee_charged)) = (
        minimum_fee_0.checked_add(minimum_fee_1),
        atomic_swap_leg_state_expansion_fee(ledger, &unsigned.leg_0)
            .checked_add(atomic_swap_leg_state_expansion_fee(ledger, &unsigned.leg_1)),
        unsigned.leg_0.fee.checked_add(unsigned.leg_1.fee),
    ) else {
        return receipt;
    };
    if [&unsigned.leg_0, &unsigned.leg_1].iter().any(|leg| {
        leg.root_authority.is_some()
            && ledger
                .account(&leg.owner)
                .and_then(|a| a.root_authority.as_ref())
                .is_none_or(|a| a.epoch == 0)
    }) {
        return receipt;
    }
    let signing_bytes = unsigned.signing_bytes();
    let (Ok(prepared_0), Ok(prepared_1)) = (
        prepare_atomic_swap_owner(
            genesis,
            ledger,
            &unsigned.leg_0,
            &transaction.authorization_0,
            scheme,
            &signing_bytes,
            block_height,
            minimum_fee_0,
        ),
        prepare_atomic_swap_owner(
            genesis,
            ledger,
            &unsigned.leg_1,
            &transaction.authorization_1,
            scheme,
            &signing_bytes,
            block_height,
            minimum_fee_1,
        ),
    ) else {
        return receipt;
    };
    // Owners differ (envelope validation), so the two debits are independent;
    // both accounts were read above, so neither application can fail.
    if apply_atomic_swap_owner_fee(
        ledger,
        &unsigned.leg_0,
        &transaction.authorization_0,
        &prepared_0,
    )
    .is_err()
        || apply_atomic_swap_owner_fee(
            ledger,
            &unsigned.leg_1,
            &transaction.authorization_1,
            &prepared_1,
        )
        .is_err()
    {
        return receipt;
    }
    fee_claimed_receipt(receipt, fee_charged, minimum_fee, state_expansion_fee)
        .with_atomic_swap_legs(vec![
            atomic_swap_leg_receipt(&unsigned.leg_0, prepared_0.pre_sequence),
            atomic_swap_leg_receipt(&unsigned.leg_1, prepared_1.pre_sequence),
        ])
}
