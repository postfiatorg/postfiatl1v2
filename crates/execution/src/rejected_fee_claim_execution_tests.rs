// Rejected-transaction fee claim (`tec_` receipts) and the require-memo
// account flag. Both rules are governed by activation heights carried in
// `AssetExecutionCompatibility`; these tests drive the execution entry points
// exactly as the transparent batch executor does (execute, then claim).

const FEE_CLAIM_HEIGHT: u64 = 50;

fn fee_claim_rules(activation_height: Option<u64>) -> AssetExecutionCompatibility {
    AssetExecutionCompatibility::strict().with_rejected_tx_fee_activation_height(activation_height)
}

fn memo_and_fee_claim_rules(height: u64) -> AssetExecutionCompatibility {
    fee_claim_rules(Some(height)).with_require_memo_activation_height(Some(height))
}

fn transfer_in_block(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transfer: &SignedTransfer,
    block_height: u64,
    rules: AssetExecutionCompatibility,
) -> Receipt {
    let receipt = execute_transfer_with_compatibility(genesis, ledger, transfer, block_height, rules);
    claim_rejected_transfer_fee(genesis, ledger, transfer, receipt, block_height, rules)
}

fn payment_v2_in_block(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    payment: &SignedPaymentV2,
    block_height: u64,
    rules: AssetExecutionCompatibility,
) -> Receipt {
    let receipt =
        execute_payment_v2_with_compatibility(genesis, ledger, payment, block_height, rules);
    claim_rejected_payment_v2_fee(genesis, ledger, payment, receipt, block_height, rules)
}

fn asset_in_block(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedAssetTransaction,
    block_height: u64,
    rules: AssetExecutionCompatibility,
) -> Receipt {
    let receipt = execute_asset_transaction_with_compatibility(
        genesis,
        ledger,
        transaction,
        block_height,
        rules,
    );
    claim_rejected_asset_transaction_fee(genesis, ledger, transaction, receipt, block_height, rules)
}

fn seeded_key(seed: u8) -> MlDsa65KeyPair {
    ml_dsa_65_keygen_from_seed(&[seed; 32])
}

fn receipt_bytes(receipt: &Receipt) -> Vec<u8> {
    serde_json::to_vec(receipt).expect("serialize receipt")
}

struct FeeClaimFixture {
    genesis: Genesis,
    ledger: LedgerState,
    sender_key: MlDsa65KeyPair,
    sender: String,
    recipient: String,
}

/// Sender with an unbound key (first spend binds it) and a funded recipient.
fn fee_claim_fixture(sender_balance: u64) -> FeeClaimFixture {
    let genesis = fixture_genesis("postfiat-local");
    let sender_key = seeded_key(7);
    let recipient_key = seeded_key(8);
    let sender = fixture_address(&sender_key.public_key);
    let recipient = fixture_address(&recipient_key.public_key);
    let ledger = LedgerState::new(vec![
        fixture_account(sender.clone(), sender_balance, None),
        fixture_account(
            recipient.clone(),
            1_000,
            Some(bytes_to_hex(&recipient_key.public_key)),
        ),
    ]);
    FeeClaimFixture {
        genesis,
        ledger,
        sender_key,
        sender,
        recipient,
    }
}

fn set_require_memo(ledger: &mut LedgerState, address: &str) {
    ledger.account_mut(address).expect("flagged account").flags =
        postfiat_types::ACCOUNT_FLAG_REQUIRE_MEMO;
}

#[test]
fn pre_activation_rejections_and_acceptances_replay_byte_for_byte() {
    let fixture = fee_claim_fixture(100);
    let unfunded = signed_transfer_with_minimum_fee(
        &fixture.genesis,
        &fixture.sender_key,
        fixture.recipient.clone(),
        10_000,
        1,
    );
    let funded = signed_transfer_with_minimum_fee(
        &fixture.genesis,
        &fixture.sender_key,
        fixture.recipient.clone(),
        5,
        1,
    );
    let memo_less = signed_payment_v2_with_minimum_fee(
        &fixture.genesis,
        &fixture.sender_key,
        fixture.recipient.clone(),
        10_000,
        1,
        Vec::new(),
    );
    // A recipient flag can only be set after require-memo activation, but even
    // a flag present in state must not change pre-activation execution.
    let mut flagged_ledger = fixture.ledger.clone();
    set_require_memo(&mut flagged_ledger, &fixture.recipient);
    let memo_less_funded = signed_payment_v2_with_minimum_fee(
        &fixture.genesis,
        &fixture.sender_key,
        fixture.recipient.clone(),
        5,
        1,
        Vec::new(),
    );

    for rules in [
        AssetExecutionCompatibility::strict(),
        fee_claim_rules(None),
        // Ratified but not yet reached.
        memo_and_fee_claim_rules(FEE_CLAIM_HEIGHT + 1),
    ] {
        for transfer in [&unfunded, &funded] {
            let mut legacy_ledger = fixture.ledger.clone();
            let legacy = execute_transfer(&fixture.genesis, &mut legacy_ledger, transfer);
            let mut governed_ledger = fixture.ledger.clone();
            let governed = transfer_in_block(
                &fixture.genesis,
                &mut governed_ledger,
                transfer,
                FEE_CLAIM_HEIGHT,
                rules,
            );
            assert_eq!(receipt_bytes(&governed), receipt_bytes(&legacy));
            assert_eq!(governed_ledger, legacy_ledger);
        }
        let mut legacy_ledger = fixture.ledger.clone();
        let legacy = execute_payment_v2(&fixture.genesis, &mut legacy_ledger, &memo_less);
        let mut governed_ledger = fixture.ledger.clone();
        let governed = payment_v2_in_block(
            &fixture.genesis,
            &mut governed_ledger,
            &memo_less,
            FEE_CLAIM_HEIGHT,
            rules,
        );
        assert_eq!(legacy.code, "insufficient_funds");
        assert_eq!(receipt_bytes(&governed), receipt_bytes(&legacy));
        assert_eq!(governed_ledger, fixture.ledger);
        assert_eq!(governed_ledger, legacy_ledger);

        let mut legacy_ledger = flagged_ledger.clone();
        let legacy = execute_payment_v2(&fixture.genesis, &mut legacy_ledger, &memo_less_funded);
        let mut governed_ledger = flagged_ledger.clone();
        let governed = payment_v2_in_block(
            &fixture.genesis,
            &mut governed_ledger,
            &memo_less_funded,
            FEE_CLAIM_HEIGHT,
            rules,
        );
        assert!(legacy.accepted, "{legacy:?}");
        assert_eq!(receipt_bytes(&governed), receipt_bytes(&legacy));
        assert_eq!(governed_ledger, legacy_ledger);
    }
}

#[test]
fn legacy_payment_scheme_errors_preserve_receipt_text_and_ledger() {
    let _historical_fixture = crate::tests::pin_historical_fixture();
    let fixture = fee_claim_fixture(1_000);
    let rules = fee_claim_rules(Some(FEE_CLAIM_HEIGHT));
    let valid = signed_payment_v2_with_minimum_fee(
        &fixture.genesis,
        &fixture.sender_key,
        fixture.recipient.clone(),
        1,
        1,
        vec![],
    );
    for (signed_id, outer_id, expected_code, message) in [
        (
            "unknown",
            "ML-DSA-65",
            "unsupported_signature_algorithm",
            "unsupported algorithm `unknown`",
        ),
        (
            "ML-DSA-65",
            "ML-DSA-87",
            "signature_algorithm_mismatch",
            "signed envelope algorithm does not match signed payload",
        ),
    ] {
        let mut payment = valid.clone();
        payment.unsigned.signature_algorithm_id = signed_id.into();
        payment.algorithm_id = outer_id.into();
        let mut ledger = fixture.ledger.clone();
        let receipt = payment_v2_in_block(
            &fixture.genesis,
            &mut ledger,
            &payment,
            FEE_CLAIM_HEIGHT,
            rules,
        );
        assert_receipt_reason(&receipt, expected_code, message);
        assert_eq!(ledger, fixture.ledger);

        let effect = Receipt::rejected(payment_v2_tx_id(&payment), "insufficient_funds", "fixture");
        let claimed = claim_rejected_payment_v2_fee(
            &fixture.genesis,
            &mut ledger,
            &payment,
            effect.clone(),
            FEE_CLAIM_HEIGHT,
            rules,
        );
        assert_eq!(claimed, effect);
        assert_eq!(ledger, fixture.ledger);
    }
}

fn assert_receipt_reason(receipt: &Receipt, code: &str, message: &str) {
    assert!(!receipt.accepted);
    assert_eq!(receipt.code, code);
    assert_eq!(receipt.message, message);
}

#[test]
fn legacy_fee_claim_refuses_authenticated_ml_dsa_87_payment() {
    let _historical_fixture = crate::tests::pin_historical_fixture();
    use postfiat_crypto_provider::{signature, SignatureScheme, TX_SIGNATURE_CONTEXT};
    let scheme = SignatureScheme::MlDsa87;
    let key = signature::keygen_from_seed(scheme, &[7; 32]).unwrap();
    let fixture = fee_claim_fixture(1_000);
    let mut payment = signed_payment_v2_with_minimum_fee(
        &fixture.genesis,
        &fixture.sender_key,
        fixture.recipient.clone(),
        10_000,
        1,
        vec![],
    );
    payment.unsigned.signature_algorithm_id = scheme.algorithm_id().into();
    payment.algorithm_id = scheme.algorithm_id().into();
    payment.unsigned.from = fixture_address(&key.public_key);
    payment.public_key_hex = bytes_to_hex(&key.public_key);
    payment.unsigned.fee = 100;
    let bytes = payment.unsigned.signing_bytes();
    let sig = signature::sign(scheme, &key.private_key, TX_SIGNATURE_CONTEXT, &bytes).unwrap();
    signature::verify(scheme, &key.public_key, TX_SIGNATURE_CONTEXT, &bytes, &sig).unwrap();
    payment.signature_hex = bytes_to_hex(&sig);
    let u = &payment.unsigned;
    let original = LedgerState::new(vec![
        fixture_account(&u.from, 1_000, Some(payment.public_key_hex.clone())),
        fixture_account(&u.to, 1_000, None),
    ]);
    let mut ledger = original.clone();
    let rules = fee_claim_rules(Some(FEE_CLAIM_HEIGHT));
    let refusal = payment_v2_in_block(
        &fixture.genesis,
        &mut ledger,
        &payment,
        FEE_CLAIM_HEIGHT,
        rules,
    );
    assert_receipt_reason(
        &refusal,
        "bad_payment_envelope",
        "payment.public_key_hex must not exceed 4096 lowercase hex characters",
    );
    let effect = Receipt::rejected(payment_v2_tx_id(&payment), "insufficient_funds", "fixture");
    assert_eq!(
        claim_rejected_payment_v2_fee(
            &fixture.genesis,
            &mut ledger,
            &payment,
            effect.clone(),
            FEE_CLAIM_HEIGHT,
            rules
        ),
        effect
    );
    // The full ML-87 envelope hits the v1 size cap first. Exercise the debit
    // decision directly with an otherwise valid, funded and correctly sequenced claim.
    let minimum_fee = minimum_payment_v2_fee_for_ledger(&ledger, &payment);
    assert!(minimum_fee <= u.fee);
    let claim = SingleSignerFeeClaim {
        chain_id: &u.chain_id,
        genesis_hash: &u.genesis_hash,
        protocol_version: u.protocol_version,
        address_namespace: &u.address_namespace,
        transaction_kind: &u.transaction_kind,
        expected_transaction_kind: PAYMENT_V2_TRANSACTION_KIND,
        signature_algorithm_id: &u.signature_algorithm_id,
        envelope_algorithm_id: &payment.algorithm_id,
        payer: &u.from,
        public_key_hex: &payment.public_key_hex,
        signature_hex: &payment.signature_hex,
        signing_bytes: &bytes,
        sequence: u.sequence,
        fee: u.fee,
        minimum_fee,
    };
    assert!(single_signer_fee_claim_debit(&fixture.genesis, &ledger, claim, 1).is_none());
    assert_eq!(ledger, original);
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn native_guard_bounds_amount_and_fee_for_both_payment_carriers() {
    if !root_fixture_enabled() { return; }
    let mut fixture = fee_claim_fixture(100_000);
    initialize_appointment_index(&mut fixture.ledger);
    let sender = fixture.ledger.account_mut(&fixture.sender).unwrap();
    let auth = sender.root_authority.as_mut().unwrap();
    auth.epochs.last_mut().unwrap().guard = true;
    let transfer = signed_transfer_with_minimum_fee(&fixture.genesis, &fixture.sender_key,
        fixture.recipient.clone(), 39, 1);
    let payment = signed_payment_v2_with_minimum_fee(&fixture.genesis, &fixture.sender_key,
        fixture.recipient.clone(), 39, 1, vec![sample_memo()]);
    let rules = fee_claim_rules(Some(1));
    macro_rules! exercise {
        ($tx:expr, $execute:ident, $claim:ident, $id:ident) => {{
            let tx = &$tx;
            let total = tx.unsigned.amount + tx.unsigned.fee;
            let meter = |state: &LedgerState| state.account(&fixture.sender).unwrap().root_authority.as_ref().unwrap().spending;
            let with_limit = |limit| {
                let mut state = fixture.ledger.clone();
                state.account_mut(&fixture.sender).unwrap().root_authority.as_mut().unwrap().spending.limit = Some(limit);
                state
            };
            let mut allowed = with_limit(total);
            let receipt = crate::$execute(&fixture.genesis, &mut allowed, tx, 1, rules);
            assert!(receipt.accepted, "{}", receipt.message);
            assert_eq!(meter(&allowed).used, u128::from(total));
            let before = with_limit(total - 1);
            let mut refused = before.clone();
            let receipt = crate::$execute(&fixture.genesis, &mut refused, tx, 1, rules);
            assert_eq!(receipt.code, "guard_limit_exceeded");
            let result = crate::$claim(&fixture.genesis, &mut refused, tx, receipt, 1, rules);
            assert_eq!(result.fee_charged, 0);
            assert_eq!(refused, before);
            let mut fees = with_limit(tx.unsigned.fee);
            let rejection = Receipt::rejected(crate::$id(tx), "insufficient_funds", "insufficient asset balance");
            let result = crate::$claim(&fixture.genesis, &mut fees, tx, rejection.clone(), 1, rules);
            assert_eq!(result.fee_charged, tx.unsigned.fee);
            assert_eq!(meter(&fees).used, u128::from(tx.unsigned.fee));
            let mut fees = with_limit(tx.unsigned.fee - 1);
            let prior = fees.clone();
            assert_eq!(crate::$claim(&fixture.genesis, &mut fees, tx, rejection, 1, rules).fee_charged, 0);
            assert_eq!(fees, prior);
            if let Some(directory) = std::env::var_os("PFT_TEST_AUTHORITY_FIXTURES") {
                let path = std::path::Path::new(&directory).join(format!("{}.json", tx.unsigned.transaction_kind));
                serde_json::to_writer(std::fs::File::create(path).unwrap(), &(&fixture.genesis, &before, 1, tx, tx)).unwrap();
            }
        }};
    }
    exercise!(transfer, execute_transfer_with_compatibility, claim_rejected_transfer_fee, transfer_tx_id);
    exercise!(payment, execute_payment_v2_with_compatibility, claim_rejected_payment_v2_fee, payment_v2_tx_id);
}

#[test]
fn one_pq_check_per_rejected_payment_and_exact_preimage() {
    let mut f = fee_claim_fixture(100);
    let mut tx =
        signed_transfer_with_minimum_fee(&f.genesis, &f.sender_key, f.recipient.clone(), 10000, 1);
    let rules = fee_claim_rules(Some(FEE_CLAIM_HEIGHT));
    crate::verification::CALLS.set(0);
    crate::with_transaction_verification(|| {
        let mut ledger = f.ledger.clone();
        assert!(
            transfer_in_block(&f.genesis, &mut ledger, &tx, FEE_CLAIM_HEIGHT, rules)
                .is_fee_claimed()
        );
        assert_eq!(crate::verification::CALLS.get(), 1);
        tx.unsigned.amount += 1;
        let before = f.ledger.clone();
        assert!(
            !transfer_in_block(&f.genesis, &mut f.ledger, &tx, FEE_CLAIM_HEIGHT, rules)
                .is_fee_claimed()
        );
        assert_eq!(f.ledger, before);
        assert_eq!(crate::verification::CALLS.get(), 2);
    });
    transfer_in_block(&f.genesis, &mut f.ledger, &tx, FEE_CLAIM_HEIGHT, rules);
    assert!(crate::verification::CALLS.get() > 2);
    for (bytes, expected) in [(0, 1), (512, 1), (513, 2), (1024, 2), (1025, 3)] {
        assert_eq!(crate::transparent_fee_floor(bytes, "ML-DSA-65"), expected);
    }
}
