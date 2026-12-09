use super::*;

struct EscrowCase {
    genesis: Genesis,
    owner_key: MlDsa65KeyPair,
    recipient_key: MlDsa65KeyPair,
    ledger: LedgerState,
    compatibility: AssetExecutionCompatibility,
}

impl EscrowCase {
    fn new(activation: Option<u64>) -> Self {
        let mut genesis = fixture_genesis("postfiat-local");
        genesis.escrow_security_v2_activation_height = activation;
        let owner_key = ml_dsa_65_keygen().unwrap();
        let recipient_key = ml_dsa_65_keygen().unwrap();
        let ledger = LedgerState::new(
            [&owner_key, &recipient_key]
                .into_iter()
                .map(|key| fixture_account(fixture_address(&key.public_key), 1_000, None))
                .collect(),
        );
        Self {
            genesis,
            owner_key,
            recipient_key,
            ledger,
            compatibility: AssetExecutionCompatibility::strict(),
        }
    }

    fn create(&mut self, height: u64, condition: &str, cancel_after: u64) -> Receipt {
        let operation = EscrowCreateOperation {
            owner: fixture_address(&self.owner_key.public_key),
            recipient: fixture_address(&self.recipient_key.public_key),
            asset_id: NATIVE_PFT_ESCROW_ASSET_ID.into(),
            amount: 50,
            condition: condition.into(),
            finish_after: 1,
            cancel_after,
        };
        let tx = signed_escrow_transaction_with_minimum_fee(
            &self.genesis,
            &self.ledger,
            &self.owner_key,
            ESCROW_CREATE_TRANSACTION_KIND,
            1,
            EscrowTransactionOperation::EscrowCreate(operation),
        );
        execute_escrow_transaction_with_compatibility(
            &self.genesis,
            &mut self.ledger,
            &tx,
            height,
            self.compatibility,
        )
    }

    fn finish(&mut self, height: u64, fulfillment: &str) -> Receipt {
        let escrow = &self.ledger.escrows[0];
        let operation = EscrowFinishOperation {
            escrow_id: escrow.escrow_id.clone(),
            owner: escrow.owner.clone(),
            recipient: escrow.recipient.clone(),
            fulfillment: fulfillment.into(),
        };
        let tx = signed_escrow_transaction_with_minimum_fee(
            &self.genesis,
            &self.ledger,
            &self.recipient_key,
            ESCROW_FINISH_TRANSACTION_KIND,
            1,
            EscrowTransactionOperation::EscrowFinish(operation),
        );
        execute_escrow_transaction_with_compatibility(
            &self.genesis,
            &mut self.ledger,
            &tx,
            height,
            self.compatibility,
        )
    }
}

#[test]
fn escrow_security_v2_requires_a_canonical_digest_and_its_preimage() {
    let mut case = EscrowCase::new(Some(3));
    let digest = postfiat_types::escrow_condition_hash("secret").unwrap();
    let before = case.ledger.clone();
    for invalid in [
        "secret",
        &digest[..95],
        &digest.to_uppercase(),
        &"g".repeat(96),
    ] {
        assert_eq!(case.create(3, invalid, 0).code, "bad_escrow_condition");
        assert_eq!(case.ledger, before);
    }
    assert!(case.create(3, &digest, 0).accepted);
    assert_eq!(case.ledger.escrows[0].condition, digest);
    let locked = case.ledger.clone();
    for wrong in [&digest[..], "wrong", ""] {
        assert_eq!(case.finish(4, wrong).code, "escrow_condition_unsatisfied");
        assert_eq!(case.ledger, locked);
    }
    assert!(case.finish(4, "secret").accepted);
    assert_eq!(case.ledger.escrows[0].state, ESCROW_STATE_FINISHED);

    // Even the commitment to an empty string requires a nonempty fulfillment.
    let mut empty = EscrowCase::new(Some(1));
    assert!(
        empty
            .create(1, &postfiat_types::escrow_condition_hash("").unwrap(), 0)
            .accepted
    );
    assert_eq!(empty.finish(2, "").code, "escrow_condition_unsatisfied");
}

#[test]
fn escrow_security_v2_finish_expires_at_cancel_after() {
    let mut case = EscrowCase::new(Some(3));
    assert!(case.create(3, "", 7).accepted);
    let locked = case.ledger.clone();
    for height in [7, 8] {
        assert_eq!(case.finish(height, "").code, "escrow_expired");
        assert_eq!(case.ledger, locked);
    }
    assert!(case.finish(6, "").accepted);
}

#[test]
fn escrow_security_v2_preserves_unset_and_pre_activation_receipts() {
    for activation in [None, Some(4)] {
        let mut case = EscrowCase::new(activation);
        assert!(case.create(1, "legacy-condition", 2).accepted);
        assert!(case.finish(3, "legacy-condition").accepted);
    }

    // Finish uses its own block height, including for an already-open escrow.
    let mut case = EscrowCase::new(Some(4));
    assert!(case.create(1, "", 4).accepted);
    assert_eq!(case.finish(4, "").code, "escrow_expired");
}

#[test]
fn escrow_security_v2_governed_activation_preserves_open_plaintext_conditions() {
    let mut legacy = EscrowCase::new(None);
    assert!(legacy.create(9, "legacy secret", 0).accepted);
    let rules =
        AssetExecutionCompatibility::strict().with_escrow_security_v2_activation_height(Some(10));
    legacy.compatibility = rules;
    assert_eq!(
        legacy.finish(11, "wrong").code,
        "escrow_condition_unsatisfied"
    );
    assert!(legacy.finish(11, "legacy secret").accepted);
    assert_eq!(legacy.ledger.escrows[0].state, ESCROW_STATE_FINISHED);

    let mut new = EscrowCase::new(None);
    new.compatibility = rules;
    let digest = postfiat_types::escrow_condition_hash("new secret").unwrap();
    assert_eq!(
        new.create(10, "new secret", 13).code,
        "bad_escrow_condition"
    );
    assert!(new.create(10, &digest, 13).accepted);
    let locked = new.ledger.clone();
    assert_eq!(new.finish(11, &digest).code, "escrow_condition_unsatisfied");
    for height in [13, 14] {
        assert_eq!(new.finish(height, "new secret").code, "escrow_expired");
        assert_eq!(new.ledger, locked);
    }
    assert!(new.finish(12, "new secret").accepted);
}
