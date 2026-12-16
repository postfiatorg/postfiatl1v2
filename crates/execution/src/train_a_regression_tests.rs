use crate::tests::{
    execute_asset_transaction_with_compatibility, execute_offer_transaction_with_compatibility,
    fixture_account, fixture_address, fixture_algorithm, fixture_profile, fixture_public,
    fixture_sign,
};
use postfiat_crypto_provider::{bytes_to_hex, ml_dsa_65_keygen_from_seed, MlDsa65KeyPair};
use postfiat_types::{
    asset_bridge_hold_key, escrow_id, fastpay_transfer_lock_id_v1, issued_asset_id, nft_id,
    offer_id, Account, AssetBurnOperation, AssetClawbackOperation, AssetCreateOperation,
    AssetTransactionOperation, BridgeHoldClaimOperation, BridgeHoldReturnOperation,
    EscrowCreateOperation, EscrowTransactionOperation, FastAssetDefinitionHashV1, FastAssetIdV1,
    FastAssetRuleV1, FastHolderPermitV1, FastLaneControlActionV1, FastLaneControlCertificateV1,
    FastLaneControlVoteV1, FastPayOrderRecoveryV1, FastPayRecoveryCommitteeV1,
    FastPayRecoveryPolicyV1, FastSwapChainDomainV1, FastSwapCommitteeDomainV1,
    FastSwapCommitteeRootV1, FastSwapCommitteeV1, FastSwapOpaqueHashV1, FastSwapValidatorV1,
    Genesis, IssuedPaymentOperation, LedgerState, NftBurnOperation, NftMintOperation,
    NftTransactionOperation, OfferCreateOperation, OfferPruneIneligibleOperation,
    OfferTransactionOperation, OwnedObject, OwnedObjectRef, OwnedOutputSpec, OwnedTransferOrderV3,
    SignedAssetTransaction, SignedEscrowTransaction, SignedFastLaneDepositV1, SignedNftTransaction,
    SignedOfferTransaction, SignedOwnedTransferOrderV3, TrustLine, TrustSetOperation,
    UnsignedAssetTransaction, UnsignedEscrowTransaction, UnsignedNftTransaction,
    UnsignedOfferTransaction, ADDRESS_NAMESPACE, ASSET_BURN_TRANSACTION_KIND,
    ASSET_CLAWBACK_TRANSACTION_KIND, ASSET_CREATE_TRANSACTION_KIND,
    BRIDGE_HOLD_CLAIM_TRANSACTION_KIND, BRIDGE_HOLD_RETURN_TRANSACTION_KIND,
    ESCROW_CREATE_TRANSACTION_KIND, FASTLANE_CONTROL_CONTEXT_V1, FASTLANE_DEPOSIT_CONTEXT_V1,
    FASTPAY_ORDER_RECOVERY_SCHEMA_V1, FASTPAY_RECOVERY_POLICY_SCHEMA_V1,
    FASTSWAP_SCHEMA_VERSION_V1, ISSUED_PAYMENT_TRANSACTION_KIND, MAX_CLAWBACK_LOCKED_TARGETS,
    MAX_OFFER_PRUNE_BATCH, MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP, NFT_BURN_TRANSACTION_KIND,
    NFT_COLLECTION_FLAG_BURN_LOCKED, NFT_COLLECTION_FLAG_TRANSFER_LOCKED, NFT_FLAG_ISSUER_BURNABLE,
    NFT_FLAG_TRANSFERABLE, NFT_MIGRATED_SERIAL_BIT, NFT_MINT_TRANSACTION_KIND,
    OFFER_CREATE_TRANSACTION_KIND, OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND,
    TRUST_SET_TRANSACTION_KIND,
};

use crate::fastswap_bridge::{
    asset_definition_hash, execute_fastlane_deposit_with_compatibility, FastLaneBridgeError,
};
use crate::fastswap_control::{
    execute_control_with_issuer, register_fastlane_asset_rule, register_fastlane_holder_permit,
    register_fastswap_committee,
};
use crate::{
    credit_issued_asset_from_shielded_pool_with_compatibility, ensure_owned_object_capacity_v2,
    ensure_shielded_entry_allowed_with_compatibility,
    execute_escrow_transaction_with_compatibility, execute_nft_transaction_with_compatibility,
    fastpay_minimum_fee_atoms, genesis_hash, issued_asset_supply,
    migrate_nfts_to_keyed_state_if_needed, owned_transfer_v3_signing_bytes,
    route_bridge_credit_to_hold, validate_owned_transfer_v3_admission_with_fee_v1,
    AssetExecutionCompatibility, OwnedTransferError, NATIVE_PFT_ESCROW_ASSET_ID,
    OWNED_NATIVE_ASSET, OWNED_TRANSFER_CONTEXT_V3, TRUSTLINE_STATE_EXPANSION_FEE,
};

struct TestKey {
    address: String,
    public_key_hex: String,
    keypair: MlDsa65KeyPair,
}

fn test_key(seed_byte: u8) -> TestKey {
    let keypair = ml_dsa_65_keygen_from_seed(&[seed_byte; 32]);
    let address = fixture_address(&keypair.public_key);
    let public_key_hex = fixture_public(&keypair);
    TestKey {
        address,
        public_key_hex,
        keypair,
    }
}

fn test_genesis() -> Genesis {
    fixture_profile(Genesis::new_with_validator_count(
        "postfiat-train-a-test",
        1,
    ))
}

fn funded_account(key: &TestKey, balance: u64) -> Account {
    fixture_account(
        key.address.clone(),
        balance,
        Some(key.public_key_hex.clone()),
    )
}

fn find_line<'a>(ledger: &'a LedgerState, account: &str, asset_id: &str) -> Option<&'a TrustLine> {
    ledger
        .trustlines
        .iter()
        .find(|line| line.account == account && line.asset_id == asset_id)
}

fn sign_asset_tx(
    genesis: &Genesis,
    signer: &TestKey,
    sequence: u64,
    fee: u64,
    kind: &str,
    operation: AssetTransactionOperation,
) -> SignedAssetTransaction {
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: kind.to_string(),
        signature_algorithm_id: fixture_algorithm().into(),
        source: signer.address.clone(),
        fee,
        sequence,
        operation,
    };
    let signature =
        fixture_sign(&signer.keypair, &unsigned.signing_bytes()).expect("sign asset tx");
    SignedAssetTransaction {
        unsigned,
        algorithm_id: fixture_algorithm().into(),
        public_key_hex: signer.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

fn sign_escrow_tx(
    genesis: &Genesis,
    signer: &TestKey,
    sequence: u64,
    fee: u64,
    kind: &str,
    operation: EscrowTransactionOperation,
) -> SignedEscrowTransaction {
    let unsigned = UnsignedEscrowTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: kind.to_string(),
        signature_algorithm_id: fixture_algorithm().into(),
        source: signer.address.clone(),
        fee,
        sequence,
        operation,
    };
    let signature =
        fixture_sign(&signer.keypair, &unsigned.signing_bytes()).expect("sign escrow tx");
    SignedEscrowTransaction {
        unsigned,
        algorithm_id: fixture_algorithm().into(),
        public_key_hex: signer.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

fn sign_nft_tx(
    genesis: &Genesis,
    signer: &TestKey,
    sequence: u64,
    fee: u64,
    kind: &str,
    operation: NftTransactionOperation,
) -> SignedNftTransaction {
    let unsigned = UnsignedNftTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: kind.to_string(),
        signature_algorithm_id: fixture_algorithm().into(),
        source: signer.address.clone(),
        fee,
        sequence,
        operation,
    };
    let signature = fixture_sign(&signer.keypair, &unsigned.signing_bytes()).expect("sign nft tx");
    SignedNftTransaction {
        unsigned,
        algorithm_id: fixture_algorithm().into(),
        public_key_hex: signer.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

fn sign_offer_tx(
    genesis: &Genesis,
    signer: &TestKey,
    sequence: u64,
    fee: u64,
    kind: &str,
    operation: OfferTransactionOperation,
) -> SignedOfferTransaction {
    let unsigned = UnsignedOfferTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: kind.to_string(),
        signature_algorithm_id: fixture_algorithm().into(),
        source: signer.address.clone(),
        fee,
        sequence,
        operation,
    };
    let signature =
        fixture_sign(&signer.keypair, &unsigned.signing_bytes()).expect("sign offer tx");
    SignedOfferTransaction {
        unsigned,
        algorithm_id: fixture_algorithm().into(),
        public_key_hex: signer.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

#[allow(clippy::too_many_arguments)]
fn create_gated_asset(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    issuer: &TestKey,
    code: &str,
    requires_authorization: bool,
    clawback_enabled: bool,
    compatibility: AssetExecutionCompatibility,
    height: u64,
) -> String {
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let tx = sign_asset_tx(
        genesis,
        issuer,
        seq,
        50_000,
        ASSET_CREATE_TRANSACTION_KIND,
        AssetTransactionOperation::AssetCreate(AssetCreateOperation {
            issuer: issuer.address.clone(),
            code: code.to_string(),
            version: 1,
            precision: 6,
            display_name: format!("Test {code}"),
            max_supply: Some(1_000_000_000),
            requires_authorization,
            freeze_enabled: true,
            clawback_enabled,
        }),
    );
    let receipt =
        execute_asset_transaction_with_compatibility(genesis, ledger, &tx, height, compatibility);
    assert!(receipt.accepted, "asset_create failed: {receipt:?}");
    issued_asset_id(&genesis.chain_id, &issuer.address, code, 1).expect("issued_asset_id")
}

#[allow(clippy::too_many_arguments)]
fn set_trustline(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    signer: &TestKey,
    issuer: &str,
    account: &str,
    asset_id: &str,
    limit: u64,
    authorized: bool,
    frozen: bool,
    compatibility: AssetExecutionCompatibility,
    height: u64,
) {
    let seq = ledger.account(&signer.address).unwrap().sequence + 1;
    let tx = sign_asset_tx(
        genesis,
        signer,
        seq,
        50_000,
        TRUST_SET_TRANSACTION_KIND,
        AssetTransactionOperation::TrustSet(TrustSetOperation {
            account: account.to_string(),
            asset_id: asset_id.to_string(),
            issuer: issuer.to_string(),
            limit,
            authorized,
            frozen,
            reserve_paid: TRUSTLINE_STATE_EXPANSION_FEE,
        }),
    );
    let receipt =
        execute_asset_transaction_with_compatibility(genesis, ledger, &tx, height, compatibility);
    assert!(receipt.accepted, "trust_set failed: {receipt:?}");
}

#[test]
fn pillar8_m1_closes_issued_payment_and_shielded_bypasses_and_preserves_return_only_exits() {
    let genesis = test_genesis();
    let issuer = test_key(1);
    let alice = test_key(2);
    let bob = test_key(3);
    let mut ledger = LedgerState::new(vec![
        funded_account(&issuer, 10_000_000),
        funded_account(&alice, 10_000_000),
        funded_account(&bob, 10_000_000),
    ]);
    let compat =
        AssetExecutionCompatibility::strict().with_asset_gate_v1_activation_height(Some(10));

    let gated_id = create_gated_asset(
        &genesis,
        &mut ledger,
        &issuer,
        "GUSD",
        true,
        true,
        compat,
        10,
    );
    let open_id = create_gated_asset(
        &genesis,
        &mut ledger,
        &issuer,
        "OUSD",
        false,
        false,
        compat,
        10,
    );

    // 1) Bypass path #1 closed: issued_payment to unauthorized Alice MUST reject post-activation.
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let pay_unauth = sign_asset_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: issuer.address.clone(),
            to: alice.address.clone(),
            asset_id: gated_id.clone(),
            issuer: issuer.address.clone(),
            amount: 500,
        }),
    );
    let receipt = execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &pay_unauth,
        10,
        compat,
    );
    assert!(!receipt.accepted);
    assert_eq!(receipt.code, "asset_gate_recipient_ineligible");
    assert!(
        find_line(&ledger, &alice.address, &gated_id).is_none(),
        "rejected gated payment must not create an implicit trustline"
    );

    // Pre-activation height 9 preserves historical replay semantics (creates implicit authorized line).
    let mut pre_ledger = ledger.clone();
    let pre_receipt = execute_asset_transaction_with_compatibility(
        &genesis,
        &mut pre_ledger,
        &pay_unauth,
        9,
        compat,
    );
    assert!(
        pre_receipt.accepted,
        "pre-activation replay must remain unchanged: {pre_receipt:?}"
    );
    assert!(
        find_line(&pre_ledger, &alice.address, &gated_id)
            .unwrap()
            .authorized
    );

    // 2) Bypass path #2 closed: gated asset barred from shielded pool entry and exit.
    let entry_err = ensure_shielded_entry_allowed_with_compatibility(
        &ledger,
        &alice.address,
        &gated_id,
        10,
        compat,
    )
    .unwrap_err();
    assert_eq!(entry_err.0, "gated_asset_shielded_pool_forbidden");
    let exit_err = credit_issued_asset_from_shielded_pool_with_compatibility(
        &mut ledger,
        &alice.address,
        &gated_id,
        100,
        10,
        compat,
    )
    .unwrap_err();
    assert_eq!(exit_err.0, "gated_asset_shielded_pool_forbidden");

    // Ungated asset CAN exit shielded pool, and implicit line is created with authorized = false!
    credit_issued_asset_from_shielded_pool_with_compatibility(
        &mut ledger,
        &alice.address,
        &open_id,
        100,
        10,
        compat,
    )
    .unwrap();
    let implicit_open = find_line(&ledger, &alice.address, &open_id).unwrap();
    assert!(
        !implicit_open.authorized,
        "implicit lines must NEVER set authorized = true"
    );
    assert_eq!(implicit_open.balance, 100);
    ensure_shielded_entry_allowed_with_compatibility(&ledger, &alice.address, &open_id, 10, compat)
        .unwrap();

    // Returning full implicit ungated balance back to issuer auto-prunes the empty implicit line.
    let seq = ledger.account(&alice.address).unwrap().sequence + 1;
    let return_open = sign_asset_tx(
        &genesis,
        &alice,
        seq,
        50_000,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: alice.address.clone(),
            to: issuer.address.clone(),
            asset_id: open_id.clone(),
            issuer: issuer.address.clone(),
            amount: 100,
        }),
    );
    let r = execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &return_open,
        10,
        compat,
    );
    assert!(r.accepted, "{r:?}");
    assert!(
        find_line(&ledger, &alice.address, &open_id).is_none(),
        "empty implicit line should be auto-pruned on zero balance"
    );

    // 3) Authorize Alice & Bob explicitly, fund Alice with 1_000 gated units, then revoke Alice.
    set_trustline(
        &genesis,
        &mut ledger,
        &alice,
        &issuer.address,
        &alice.address,
        &gated_id,
        10_000,
        false,
        false,
        compat,
        10,
    );
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &alice.address,
        &gated_id,
        10_000,
        true,
        false,
        compat,
        10,
    );
    set_trustline(
        &genesis,
        &mut ledger,
        &bob,
        &issuer.address,
        &bob.address,
        &gated_id,
        10_000,
        false,
        false,
        compat,
        10,
    );
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &bob.address,
        &gated_id,
        10_000,
        true,
        false,
        compat,
        10,
    );

    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let fund_alice = sign_asset_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: issuer.address.clone(),
            to: alice.address.clone(),
            asset_id: gated_id.clone(),
            issuer: issuer.address.clone(),
            amount: 1_000,
        }),
    );
    assert!(
        execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &fund_alice,
            10,
            compat
        )
        .accepted
    );

    // Issuer revokes Alice's authorization (line stays non-frozen).
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &alice.address,
        &gated_id,
        10_000,
        false,
        false,
        compat,
        11,
    );

    // Revoked Alice CANNOT send to authorized Bob (local transfer blocked).
    let seq = ledger.account(&alice.address).unwrap().sequence + 1;
    let send_to_bob = sign_asset_tx(
        &genesis,
        &alice,
        seq,
        50_000,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: alice.address.clone(),
            to: bob.address.clone(),
            asset_id: gated_id.clone(),
            issuer: issuer.address.clone(),
            amount: 200,
        }),
    );
    let r = execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &send_to_bob,
        11,
        compat,
    );
    assert!(!r.accepted);
    assert_eq!(r.code, "asset_gate_sender_ineligible");

    // Revoked Alice CAN exit via Return-only paths: payment to issuer AND asset_burn!
    let seq = ledger.account(&alice.address).unwrap().sequence + 1;
    let return_to_issuer = sign_asset_tx(
        &genesis,
        &alice,
        seq,
        50_000,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: alice.address.clone(),
            to: issuer.address.clone(),
            asset_id: gated_id.clone(),
            issuer: issuer.address.clone(),
            amount: 300,
        }),
    );
    let r = execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &return_to_issuer,
        11,
        compat,
    );
    assert!(
        r.accepted,
        "return-to-issuer exit must succeed for revoked holder: {r:?}"
    );

    let seq = ledger.account(&alice.address).unwrap().sequence + 1;
    let burn_exit = sign_asset_tx(
        &genesis,
        &alice,
        seq,
        50_000,
        ASSET_BURN_TRANSACTION_KIND,
        AssetTransactionOperation::AssetBurn(AssetBurnOperation {
            orchard_delivery: None,
            owner: alice.address.clone(),
            asset_id: gated_id.clone(),
            issuer: issuer.address.clone(),
            amount: 700,
        }),
    );
    let r =
        execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &burn_exit, 11, compat);
    assert!(
        r.accepted,
        "asset_burn exit must succeed for revoked holder: {r:?}"
    );
    assert_eq!(
        find_line(&ledger, &alice.address, &gated_id)
            .unwrap()
            .balance,
        0
    );
}

#[test]
fn pillar8_m1_aggregated_bridge_holds_claim_return_and_supply_reconciliation() {
    let genesis = test_genesis();
    let issuer = test_key(10);
    let recipient = test_key(11);
    let mut ledger = LedgerState::new(vec![
        funded_account(&issuer, 10_000_000),
        funded_account(&recipient, 10_000_000),
    ]);
    let compat =
        AssetExecutionCompatibility::strict().with_asset_gate_v1_activation_height(Some(10));
    let gated_id = create_gated_asset(
        &genesis,
        &mut ledger,
        &issuer,
        "BGUSD",
        true,
        true,
        compat,
        10,
    );
    let gated_def = ledger.asset_definition(&gated_id).unwrap().clone();

    // Two consecutive bridge credits for ineligible recipient aggregate into ONE hold entry.
    let ev1 = route_bridge_credit_to_hold(
        &mut ledger,
        &gated_def,
        &recipient.address,
        400,
        "bridge-ref-1",
        "asset_gate_recipient_ineligible",
        10,
    )
    .expect("hold credit 1");
    let ev2 = route_bridge_credit_to_hold(
        &mut ledger,
        &gated_def,
        &recipient.address,
        600,
        "bridge-ref-2",
        "asset_gate_recipient_ineligible",
        11,
    )
    .expect("hold credit 2");
    assert_eq!(ev1.hold_key, ev2.hold_key);
    assert_eq!(
        ev1.hold_key,
        asset_bridge_hold_key(&gated_id, &recipient.address)
    );
    assert_eq!(ledger.asset_bridge_holds.len(), 1);
    let hold = ledger
        .asset_bridge_hold(&gated_id, &recipient.address)
        .unwrap();
    assert_eq!(hold.amount, 1_000);
    assert_eq!(hold.credit_count, 2);
    assert_eq!(issued_asset_supply(&ledger, &gated_id).unwrap(), 1_000);

    // bridge_hold_claim fails while recipient is still ineligible.
    let seq = ledger.account(&recipient.address).unwrap().sequence + 1;
    let claim_fail = sign_asset_tx(
        &genesis,
        &recipient,
        seq,
        50_000,
        BRIDGE_HOLD_CLAIM_TRANSACTION_KIND,
        AssetTransactionOperation::BridgeHoldClaim(BridgeHoldClaimOperation {
            asset_id: gated_id.clone(),
            recipient: recipient.address.clone(),
            amount: 400,
        }),
    );
    let r = execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &claim_fail,
        12,
        compat,
    );
    assert!(!r.accepted);
    assert_eq!(r.code, "asset_gate_recipient_ineligible");

    // bridge_hold_return SUCCEEDS even while recipient is ineligible (Return-only exit!).
    let seq = ledger.account(&recipient.address).unwrap().sequence + 1;
    let return_ok = sign_asset_tx(
        &genesis,
        &recipient,
        seq,
        50_000,
        BRIDGE_HOLD_RETURN_TRANSACTION_KIND,
        AssetTransactionOperation::BridgeHoldReturn(BridgeHoldReturnOperation {
            asset_id: gated_id.clone(),
            recipient: recipient.address.clone(),
            amount: 250,
            burn: true,
        }),
    );
    let r =
        execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &return_ok, 12, compat);
    assert!(r.accepted, "{r:?}");
    assert_eq!(r.bridge_hold_events.len(), 1);
    assert_eq!(r.bridge_hold_events[0].reason_code, "bridge_hold_burned");
    assert_eq!(issued_asset_supply(&ledger, &gated_id).unwrap(), 750);

    // After issuer authorizes recipient, bridge_hold_claim claims remaining 750 and deletes hold entry.
    set_trustline(
        &genesis,
        &mut ledger,
        &recipient,
        &issuer.address,
        &recipient.address,
        &gated_id,
        10_000,
        false,
        false,
        compat,
        13,
    );
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &recipient.address,
        &gated_id,
        10_000,
        true,
        false,
        compat,
        13,
    );
    let seq = ledger.account(&recipient.address).unwrap().sequence + 1;
    let claim_ok = sign_asset_tx(
        &genesis,
        &recipient,
        seq,
        50_000,
        BRIDGE_HOLD_CLAIM_TRANSACTION_KIND,
        AssetTransactionOperation::BridgeHoldClaim(BridgeHoldClaimOperation {
            asset_id: gated_id.clone(),
            recipient: recipient.address.clone(),
            amount: 750,
        }),
    );
    let r =
        execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &claim_ok, 13, compat);
    assert!(r.accepted, "{r:?}");
    assert_eq!(r.bridge_hold_events.len(), 1);
    assert_eq!(r.bridge_hold_events[0].reason_code, "bridge_hold_claimed");
    assert!(ledger
        .asset_bridge_hold(&gated_id, &recipient.address)
        .is_none());
    assert_eq!(
        find_line(&ledger, &recipient.address, &gated_id)
            .unwrap()
            .balance,
        750
    );
    assert_eq!(issued_asset_supply(&ledger, &gated_id).unwrap(), 750);
}

#[test]
fn pillar8_m1_dex_anti_poisoning_prune_and_bounded_clawback() {
    let genesis = test_genesis();
    let issuer = test_key(20);
    let bad_maker = test_key(21);
    let good_maker = test_key(22);
    let taker = test_key(23);
    let pruner = test_key(24);
    let mut ledger = LedgerState::new(vec![
        funded_account(&issuer, 50_000_000),
        funded_account(&bad_maker, 50_000_000),
        funded_account(&good_maker, 50_000_000),
        funded_account(&taker, 50_000_000),
        funded_account(&pruner, 50_000_000),
    ]);
    let compat =
        AssetExecutionCompatibility::strict().with_asset_gate_v1_activation_height(Some(10));
    let gated_id = create_gated_asset(
        &genesis,
        &mut ledger,
        &issuer,
        "DEXG",
        true,
        true,
        compat,
        10,
    );
    let gated_def = ledger.asset_definition(&gated_id).unwrap().clone();

    for k in [&bad_maker, &good_maker, &taker] {
        set_trustline(
            &genesis,
            &mut ledger,
            k,
            &issuer.address,
            &k.address,
            &gated_id,
            100_000,
            false,
            false,
            compat,
            10,
        );
        set_trustline(
            &genesis,
            &mut ledger,
            &issuer,
            &issuer.address,
            &k.address,
            &gated_id,
            100_000,
            true,
            false,
            compat,
            10,
        );
    }
    for (k, amt) in [(&bad_maker, 5_000_u64), (&good_maker, 5_000_u64)] {
        let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
        let tx = sign_asset_tx(
            &genesis,
            &issuer,
            seq,
            50_000,
            ISSUED_PAYMENT_TRANSACTION_KIND,
            AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
                from: issuer.address.clone(),
                to: k.address.clone(),
                asset_id: gated_id.clone(),
                issuer: issuer.address.clone(),
                amount: amt,
            }),
        );
        assert!(
            execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &tx, 10, compat)
                .accepted
        );
    }

    // bad_maker posts 2 offers selling gated asset for PFT; good_maker posts 1 offer behind them.
    let bad_seq_1 = ledger.account(&bad_maker.address).unwrap().sequence + 1;
    let bad_offer_1 = offer_id(&genesis.chain_id, &bad_maker.address, bad_seq_1).unwrap();
    let tx = sign_offer_tx(
        &genesis,
        &bad_maker,
        bad_seq_1,
        50_000,
        OFFER_CREATE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferCreate(OfferCreateOperation {
            owner: bad_maker.address.clone(),
            taker_gets_asset_id: gated_id.clone(),
            taker_gets_amount: 100,
            taker_pays_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            taker_pays_amount: 100,
            expiration_height: 0,
        }),
    );
    assert!(
        execute_offer_transaction_with_compatibility(&genesis, &mut ledger, &tx, 10, compat)
            .accepted
    );

    let bad_seq_2 = ledger.account(&bad_maker.address).unwrap().sequence + 1;
    let bad_offer_2 = offer_id(&genesis.chain_id, &bad_maker.address, bad_seq_2).unwrap();
    let tx = sign_offer_tx(
        &genesis,
        &bad_maker,
        bad_seq_2,
        50_000,
        OFFER_CREATE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferCreate(OfferCreateOperation {
            owner: bad_maker.address.clone(),
            taker_gets_asset_id: gated_id.clone(),
            taker_gets_amount: 100,
            taker_pays_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            taker_pays_amount: 50,
            expiration_height: 0,
        }),
    );
    assert!(
        execute_offer_transaction_with_compatibility(&genesis, &mut ledger, &tx, 10, compat)
            .accepted
    );

    let good_seq = ledger.account(&good_maker.address).unwrap().sequence + 1;
    let good_offer = offer_id(&genesis.chain_id, &good_maker.address, good_seq).unwrap();
    let tx = sign_offer_tx(
        &genesis,
        &good_maker,
        good_seq,
        50_000,
        OFFER_CREATE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferCreate(OfferCreateOperation {
            owner: good_maker.address.clone(),
            taker_gets_asset_id: gated_id.clone(),
            taker_gets_amount: 100,
            taker_pays_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            taker_pays_amount: 100,
            expiration_height: 0,
        }),
    );
    assert!(
        execute_offer_transaction_with_compatibility(&genesis, &mut ledger, &tx, 10, compat)
            .accepted
    );

    // bad_maker also creates a 3rd offer and an escrow for bounded clawback testing.
    let bad_seq_3 = ledger.account(&bad_maker.address).unwrap().sequence + 1;
    let bad_offer_3 = offer_id(&genesis.chain_id, &bad_maker.address, bad_seq_3).unwrap();
    let tx = sign_offer_tx(
        &genesis,
        &bad_maker,
        bad_seq_3,
        50_000,
        OFFER_CREATE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferCreate(OfferCreateOperation {
            owner: bad_maker.address.clone(),
            taker_gets_asset_id: gated_id.clone(),
            taker_gets_amount: 500,
            taker_pays_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            taker_pays_amount: 50_000,
            expiration_height: 0,
        }),
    );
    assert!(
        execute_offer_transaction_with_compatibility(&genesis, &mut ledger, &tx, 10, compat)
            .accepted
    );

    let esc_seq = ledger.account(&bad_maker.address).unwrap().sequence + 1;
    let bad_escrow = escrow_id(&genesis.chain_id, &bad_maker.address, esc_seq).unwrap();
    let esc_tx = sign_escrow_tx(
        &genesis,
        &bad_maker,
        esc_seq,
        50_000,
        ESCROW_CREATE_TRANSACTION_KIND,
        EscrowTransactionOperation::EscrowCreate(EscrowCreateOperation {
            owner: bad_maker.address.clone(),
            recipient: good_maker.address.clone(),
            asset_id: gated_id.clone(),
            amount: 400,
            finish_after: 100,
            cancel_after: 200,
            condition: String::new(),
        }),
    );
    assert!(
        execute_escrow_transaction_with_compatibility(&genesis, &mut ledger, &esc_tx, 10, compat)
            .accepted
    );

    // Revoke bad_maker's authorization!
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &bad_maker.address,
        &gated_id,
        100_000,
        false,
        false,
        compat,
        11,
    );

    // Pruner cannot prune good_offer (still eligible!).
    let p_seq = ledger.account(&pruner.address).unwrap().sequence + 1;
    let prune_good = sign_offer_tx(
        &genesis,
        &pruner,
        p_seq,
        50_000,
        OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferPruneIneligible(OfferPruneIneligibleOperation {
            pruner: pruner.address.clone(),
            offer_ids: vec![good_offer.clone()],
        }),
    );
    let r = execute_offer_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &prune_good,
        11,
        compat,
    );
    assert!(!r.accepted);
    assert_eq!(r.code, "offer_still_eligible");

    // Pruner CAN prune bad_offer_1 permissionlessly.
    let p_seq = ledger.account(&pruner.address).unwrap().sequence + 1;
    let prune_bad = sign_offer_tx(
        &genesis,
        &pruner,
        p_seq,
        50_000,
        OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferPruneIneligible(OfferPruneIneligibleOperation {
            pruner: pruner.address.clone(),
            offer_ids: vec![bad_offer_1.clone()],
        }),
    );
    let r =
        execute_offer_transaction_with_compatibility(&genesis, &mut ledger, &prune_bad, 11, compat);
    assert!(r.accepted, "{r:?}");
    assert_eq!(ledger.offer(&bad_offer_1).unwrap().state, "canceled");

    // Taker crosses the book: skips bad_offer_2 inline (canceling it!) and fills good_offer!
    let t_seq = ledger.account(&taker.address).unwrap().sequence + 1;
    {
        let v1 = compat.with_fee_schedule_v1_activation_height(Some(11));
        let sign = |fee| {
            sign_offer_tx(
                &genesis,
                &taker,
                t_seq,
                fee,
                OFFER_CREATE_TRANSACTION_KIND,
                OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                    owner: taker.address.clone(),
                    taker_gets_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
                    taker_gets_amount: 150,
                    taker_pays_asset_id: gated_id.clone(),
                    taker_pays_amount: 150,
                    expiration_height: 0,
                }),
            )
        };
        let quote = |tx: &SignedOfferTransaction, rules| {
            crate::offer_fee_estimate_with_compatibility(&genesis, &ledger, tx, 11, rules)
        };
        let sample = sign(50);
        let base = (serde_json::to_vec(&sample).unwrap().len() as u64).div_ceil(512)
            + crate::fee_schedule_v1::SigScheme::for_algorithm(&sample.algorithm_id, false).fee();
        let floor = base + 10;
        if genesis.root_account_hash.is_none() {
            assert_eq!(floor, 32);
        }
        assert!(!quote(&sample, compat).will_create_residual_offer);
        let open = v1.with_asset_gate_v1_activation_height(None);
        assert_eq!(quote(&sample, open).minimum_fee, base);
        for fee in [base, floor - 1, floor] {
            let tx = sign(fee);
            let estimate = quote(&tx, v1);
            assert_eq!(estimate.estimated_cross_count, 1);
            assert!(estimate.will_create_residual_offer);
            assert_eq!(estimate.minimum_fee, floor);
            let mut state = ledger.clone();
            let receipt =
                execute_offer_transaction_with_compatibility(&genesis, &mut state, &tx, 11, v1);
            assert_eq!(receipt.minimum_fee, floor);
            if fee < floor {
                assert_eq!(receipt.code, "fee_too_low");
                assert_eq!(receipt.fee_burned, 0);
                assert!(receipt.offer_fills.is_empty());
                assert_eq!(state, ledger);
            } else {
                assert_eq!(receipt.code, "partially_filled");
                assert_eq!(receipt.fee_burned, floor);
                assert_eq!(receipt.state_expansion_fee, 10);
                assert_eq!(receipt.offer_fills.len(), estimate.estimated_cross_count);
                let remaining = state.offer(receipt.offer_id.as_ref().unwrap()).unwrap();
                assert_eq!(remaining.taker_gets_amount_remaining, 50);
                assert_eq!(remaining.taker_pays_amount_remaining, 50);
                assert_eq!(state.offer(&bad_offer_2).unwrap().state, "canceled");
            }
        }
    }
    let taker_tx = sign_offer_tx(
        &genesis,
        &taker,
        t_seq,
        50_000,
        OFFER_CREATE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferCreate(OfferCreateOperation {
            owner: taker.address.clone(),
            taker_gets_asset_id: NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            taker_gets_amount: 100,
            taker_pays_asset_id: gated_id.clone(),
            taker_pays_amount: 100,
            expiration_height: 0,
        }),
    );
    let r =
        execute_offer_transaction_with_compatibility(&genesis, &mut ledger, &taker_tx, 11, compat);
    assert!(
        r.accepted,
        "taker must bypass poisoned offer and fill good_offer: {r:?}"
    );
    assert_eq!(
        ledger.offer(&bad_offer_2).unwrap().state,
        "canceled",
        "skipped poisoned offer must be canceled inline"
    );
    assert_eq!(
        find_line(&ledger, &taker.address, &gated_id)
            .unwrap()
            .balance,
        100
    );

    // Add a bridge hold for bad_maker too (300 atoms).
    route_bridge_credit_to_hold(
        &mut ledger,
        &gated_def,
        &bad_maker.address,
        300,
        "bridge-bad-1",
        "asset_gate_recipient_ineligible",
        11,
    )
    .unwrap();

    // Bounded asset_clawback rejects >64 targets.
    let i_seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let over_limit = sign_asset_tx(
        &genesis,
        &issuer,
        i_seq,
        50_000,
        ASSET_CLAWBACK_TRANSACTION_KIND,
        AssetTransactionOperation::AssetClawback(AssetClawbackOperation {
            owned_inputs: Vec::new(),
            issuer: issuer.address.clone(),
            owner: bad_maker.address.clone(),
            asset_id: gated_id.clone(),
            amount: 1,
            offer_ids: (0..=MAX_CLAWBACK_LOCKED_TARGETS)
                .map(|i| format!("{i:096x}"))
                .collect(),
            escrow_ids: Vec::new(),
            include_bridge_hold: false,
        }),
    );
    let r = execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &over_limit,
        12,
        compat,
    );
    assert!(!r.accepted);
    assert_eq!(r.code, "clawback_target_limit_exceeded");

    // Bounded sweep across free line (4_100) + hold (300) + bad_offer_3 (500) + bad_escrow (400) = 5_300!
    let i_seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let clawback = sign_asset_tx(
        &genesis,
        &issuer,
        i_seq,
        50_000,
        ASSET_CLAWBACK_TRANSACTION_KIND,
        AssetTransactionOperation::AssetClawback(AssetClawbackOperation {
            owned_inputs: Vec::new(),
            issuer: issuer.address.clone(),
            owner: bad_maker.address.clone(),
            asset_id: gated_id.clone(),
            amount: 5_300,
            offer_ids: vec![bad_offer_3.clone()],
            escrow_ids: vec![bad_escrow.clone()],
            include_bridge_hold: true,
        }),
    );
    let r =
        execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &clawback, 12, compat);
    assert!(r.accepted, "bounded clawback failed: {r:?}");
    assert_eq!(
        find_line(&ledger, &bad_maker.address, &gated_id)
            .unwrap()
            .balance,
        0
    );
    assert!(ledger
        .asset_bridge_hold(&gated_id, &bad_maker.address)
        .is_none());
    assert_eq!(ledger.offer(&bad_offer_3).unwrap().state, "canceled");
    assert_eq!(ledger.escrow(&bad_escrow).unwrap().state, "canceled");

    if genesis.root_account_hash.is_some() {
        let id = "01".repeat(32);
        ledger
            .everyday_key_owners
            .get_or_insert_with(Default::default);
        let compat = compat.with_account_profile(&genesis);
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            id: id.clone(),
            version: 1,
            owner_address: Some(bad_maker.address.clone()),
            owner_pubkey_hex: bad_maker.public_key_hex.clone(),
            value: 91,
            asset: gated_id.clone(),
        });
        let supply = issued_asset_supply(&ledger, &gated_id).unwrap();
        let sweep = |state: &mut LedgerState, owner: &str, version, amount| {
            let transaction = sign_asset_tx(
                &genesis,
                &issuer,
                state.account(&issuer.address).unwrap().sequence + 1,
                50_000,
                ASSET_CLAWBACK_TRANSACTION_KIND,
                AssetTransactionOperation::AssetClawback(AssetClawbackOperation {
                    owner: owner.into(),
                    issuer: issuer.address.clone(),
                    asset_id: gated_id.clone(),
                    amount,
                    offer_ids: vec![],
                    escrow_ids: vec![],
                    include_bridge_hold: false,
                    owned_inputs: vec![postfiat_types::OwnedObjectRef {
                        id: id.clone(),
                        version,
                    }],
                }),
            );
            execute_asset_transaction_with_compatibility(&genesis, state, &transaction, 12, compat)
        };
        let before = ledger.clone();
        for (owner, version, amount) in [
            (&good_maker.address, 1, 5),
            (&bad_maker.address, 2, 5),
            (&bad_maker.address, 1, 92),
        ] {
            assert!(!sweep(&mut ledger, owner, version, amount).accepted);
            assert_eq!(ledger, before);
        }
        let accepted = sweep(&mut ledger, &bad_maker.address, 1, 31);
        assert!(accepted.accepted, "{accepted:?}");
        let object = ledger
            .owned_objects
            .iter()
            .find(|object| object.id == id)
            .unwrap();
        assert_eq!((object.version, object.value), (2, 60));
        assert_eq!(
            issued_asset_supply(&ledger, &gated_id).unwrap(),
            supply - 31
        );
        let remaining = ledger.clone();
        assert!(!sweep(&mut ledger, &bad_maker.address, 1, 60).accepted);
        assert_eq!(ledger, remaining);
        assert!(sweep(&mut ledger, &bad_maker.address, 2, 60).accepted);
        assert!(ledger.owned_objects.iter().all(|object| object.id != id));
        assert_eq!(
            issued_asset_supply(&ledger, &gated_id).unwrap(),
            supply - 91
        );
    }

    // Check offer_prune_ineligible rejects > MAX_OFFER_PRUNE_BATCH.
    let p_seq = ledger.account(&pruner.address).unwrap().sequence + 1;
    let prune_too_many = sign_offer_tx(
        &genesis,
        &pruner,
        p_seq,
        50_000,
        OFFER_PRUNE_INELIGIBLE_TRANSACTION_KIND,
        OfferTransactionOperation::OfferPruneIneligible(OfferPruneIneligibleOperation {
            pruner: pruner.address.clone(),
            offer_ids: (0..=MAX_OFFER_PRUNE_BATCH)
                .map(|i| format!("{i:096x}"))
                .collect(),
        }),
    );
    let r = execute_offer_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &prune_too_many,
        12,
        compat,
    );
    assert!(!r.accepted);
    assert_eq!(r.code, "offer_prune_batch_limit_exceeded");
}

struct FastLanePermitFixture {
    ledger: LedgerState,
    compat: AssetExecutionCompatibility,
    permit: FastHolderPermitV1,
    cert: FastLaneControlCertificateV1,
    chain_domain: FastSwapChainDomainV1,
    rule: FastAssetRuleV1,
    signed_deposit: SignedFastLaneDepositV1,
}

/// A gated asset with a registered FastLane rule and holder permit, a signed
/// `RevokeHolderPermit` certificate for `revoked_at_height`, and a deposit to
/// the permit's holder.
fn fastlane_permit_fixture(revoked_at_height: u64) -> FastLanePermitFixture {
    let genesis = test_genesis();
    let issuer = test_key(30);
    let holder = test_key(31);
    let scheme = genesis.account_signature_scheme(false);
    let vals = [32, 33, 34, 35].map(|seed| {
        postfiat_crypto_provider::signature::keygen_from_seed(scheme, &[seed; 32]).unwrap()
    });
    let mut ledger = LedgerState::new(vec![
        funded_account(&issuer, 50_000_000),
        funded_account(&holder, 50_000_000),
    ]);
    if genesis.root_account_hash.is_some() {
        crate::tests::initialize_appointment_index(&mut ledger);
    }
    let compat =
        AssetExecutionCompatibility::strict().with_asset_gate_v1_activation_height(Some(1));
    let gated_id = create_gated_asset(
        &genesis,
        &mut ledger,
        &issuer,
        "FLG",
        true,
        false,
        compat,
        1,
    );
    set_trustline(
        &genesis,
        &mut ledger,
        &holder,
        &issuer.address,
        &holder.address,
        &gated_id,
        10_000,
        false,
        false,
        compat,
        1,
    );
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &holder.address,
        &gated_id,
        10_000,
        true,
        false,
        compat,
        1,
    );
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let fund = sign_asset_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: issuer.address.clone(),
            to: holder.address.clone(),
            asset_id: gated_id.clone(),
            issuer: issuer.address.clone(),
            amount: 500,
        }),
    );
    assert!(
        execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &fund, 1, compat)
            .accepted
    );

    let chain_domain = FastSwapChainDomainV1 {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: FastSwapOpaqueHashV1([1; 48]),
        protocol_version: 1,
    };
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: chain_domain.clone(),
            fastswap_schema_version: if genesis.root_account_hash.is_some() {
                2
            } else {
                FASTSWAP_SCHEMA_VERSION_V1
            },
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1([0; 48]),
            validator_count: 4,
            quorum: 3,
        },
        validators: vals
            .iter()
            .enumerate()
            .map(|(i, v)| FastSwapValidatorV1 {
                validator_id: format!("val-{i}"),
                public_key: v.public_key.clone(),
            })
            .collect(),
    };
    committee.domain.committee_root = committee.computed_root().unwrap();
    register_fastswap_committee(&mut ledger, committee.clone(), None).unwrap();

    let asset_bytes: [u8; 48] = postfiat_crypto_provider::hex_to_bytes(&gated_id)
        .unwrap()
        .try_into()
        .unwrap();
    let fast_asset_id = FastAssetIdV1(asset_bytes);
    let def = ledger.asset_definition(&gated_id).unwrap().clone();
    let rule = FastAssetRuleV1 {
        asset_id: fast_asset_id,
        asset_definition_hash: asset_definition_hash(&def)
            .unwrap_or(FastAssetDefinitionHashV1::ZERO),
        issuer_address: issuer.address.clone(),
        issuer_control_pubkey: postfiat_crypto_provider::hex_to_bytes(&issuer.public_key_hex)
            .unwrap(),
        fast_lane_enabled: true,
        requires_authorization: true,
        freeze_enabled: true,
        clawback_enabled: false,
        valid_from_height: 1,
        valid_through_height: 1_000,
    };
    register_fastlane_asset_rule(&mut ledger, rule.clone()).unwrap();

    let mut permit = FastHolderPermitV1 {
        recovery_address: genesis
            .root_account_hash
            .as_ref()
            .map(|_| holder.address.clone()),
        permit_id: postfiat_types::FastHolderPermitIdV1([0; 48]),
        asset_id: fast_asset_id,
        owner_pubkey: postfiat_crypto_provider::hex_to_bytes(&holder.public_key_hex).unwrap(),
        valid_from_height: 1,
        valid_through_height: 1_000,
        consensus_receipt_digest: FastSwapOpaqueHashV1([9; 48]),
    };
    permit.permit_id = permit.computed_id().unwrap();
    register_fastlane_holder_permit(&mut ledger, permit.clone()).unwrap();

    let action = FastLaneControlActionV1::RevokeHolderPermit {
        permit_id: permit.permit_id,
        revoked_at_height,
        reason_code: "compliance_revoked".to_string(),
    };
    let action_digest = action.digest().unwrap();
    let votes = vals
        .iter()
        .enumerate()
        .take(3)
        .map(|(i, v)| {
            let mut vote = FastLaneControlVoteV1 {
                committee: committee.domain.clone(),
                action_digest,
                validator_id: format!("val-{i}"),
                signature: Vec::new(),
            };
            vote.signature = postfiat_crypto_provider::signature::sign(
                scheme,
                &v.private_key,
                FASTLANE_CONTROL_CONTEXT_V1,
                &vote.signing_bytes().unwrap(),
            )
            .unwrap();
            vote
        })
        .collect();
    let cert = FastLaneControlCertificateV1 { action, votes };
    // Deposit referencing the revoked permit MUST fail with HolderPermitInvalid!
    let deposit = postfiat_types::FastLaneDepositV1 {
        everyday_intent: None,
        domain: chain_domain.clone(),
        source_address: holder.address.clone(),
        source_pubkey: postfiat_crypto_provider::hex_to_bytes(&holder.public_key_hex).unwrap(),
        sequence: ledger.account(&holder.address).unwrap().sequence + 1,
        nonce: [1; 32],
        asset_id: fast_asset_id,
        asset_rule_hash: rule.rule_hash().unwrap(),
        amount_atoms: 100,
        fee_pft: 100,
        destination_owner_pubkey: postfiat_crypto_provider::hex_to_bytes(&holder.public_key_hex)
            .unwrap(),
        destination_holder_permit_id: Some(permit.permit_id),
    };
    let dep_sig = crate::tests::fixture_context_sign(
        &holder.keypair,
        FASTLANE_DEPOSIT_CONTEXT_V1,
        &deposit.signing_bytes().unwrap(),
        true,
    );
    let signed_deposit = SignedFastLaneDepositV1 {
        deposit,
        algorithm_id: fixture_algorithm().into(),
        signature: dep_sig,
    };
    FastLanePermitFixture {
        ledger,
        compat,
        permit,
        cert,
        chain_domain,
        rule,
        signed_deposit,
    }
}

#[test]
fn pillar8_m1_fastlane_revoke_holder_permit_blocks_deposit() {
    let FastLanePermitFixture {
        mut ledger,
        compat,
        permit,
        cert,
        chain_domain,
        rule,
        signed_deposit,
    } = fastlane_permit_fixture(5);
    let approval = ledger.everyday_key_owners.as_ref().map(|_| {
        let issuer = test_key(30);
        let instruction = postfiat_types::FastLaneIssuerInstruction {
            committee: cert.votes[0].committee.clone(),
            action: cert.action.clone(),
            issuer: issuer.address,
            public_key: postfiat_crypto_provider::hex_to_bytes(&issuer.public_key_hex).unwrap(),
            authority: postfiat_types::FastSwapOwnerAuthority::Everyday { epoch: 1 },
            inclusion_height: 5,
        };
        let signature = crate::tests::fixture_context_sign(
            &issuer.keypair,
            postfiat_types::FASTLANE_ISSUER_INSTRUCTION_CONTEXT,
            &instruction.signing_bytes().unwrap(),
            true,
        );
        postfiat_types::SignedFastLaneIssuerInstruction {
            instruction,
            algorithm_id: fixture_algorithm().into(),
            signature,
        }
    });
    execute_control_with_issuer(&mut ledger, &cert, 5, compat, approval.as_ref()).unwrap();
    assert_eq!(
        ledger
            .revoked_fast_lane_holder_permits
            .get(&bytes_to_hex(&permit.permit_id.0)),
        Some(&5)
    );

    // Deposit referencing the revoked permit MUST fail with HolderPermitInvalid!
    let err = execute_fastlane_deposit_with_compatibility(
        &mut ledger,
        &signed_deposit,
        &chain_domain,
        &rule,
        6,
        AssetExecutionCompatibility::strict().with_account_profile(&test_genesis()),
    )
    .unwrap_err();
    assert_eq!(err, FastLaneBridgeError::HolderPermitInvalid);
}

/// Point 5 (A10, B06): `RevokeHolderPermit` is refused while `asset_gate_v1`
/// is not active, and writes nothing.
#[test]
fn fastlane_revoke_holder_permit_is_refused_before_the_asset_gate() {
    let fixture = fastlane_permit_fixture(5);
    let transaction = postfiat_types::FastLanePrimaryTransactionV1 {
        operation: postfiat_types::FastLanePrimaryOperationV1::Control {
            certificate: fixture.cert.clone(),
        },
    };
    let mut ledger = fixture.ledger.clone();
    let receipt =
        crate::fastlane_primary::execute_fastlane_primary_transaction(&mut ledger, &transaction, 5);
    assert!(!receipt.accepted, "{receipt:?}");
    assert_eq!(receipt.code, "fastlane_control_rejected");
    assert!(ledger.revoked_fast_lane_holder_permits.is_empty());
    assert_eq!(ledger, fixture.ledger);
}

/// Point 5 (A10, B11): a deposit honours the recorded revocation height.
#[test]
fn fastlane_deposit_honours_the_recorded_revocation_height() {
    let fixture = fastlane_permit_fixture(8);
    let mut ledger = fixture.ledger.clone();
    ledger
        .revoked_fast_lane_holder_permits
        .insert(bytes_to_hex(&fixture.permit.permit_id.0), 8);
    let before = execute_fastlane_deposit_with_compatibility(
        &mut ledger.clone(),
        &fixture.signed_deposit,
        &fixture.chain_domain,
        &fixture.rule,
        6,
        AssetExecutionCompatibility::strict().with_account_profile(&test_genesis()),
    );
    assert!(before.is_ok(), "{before:?}");
    let at = execute_fastlane_deposit_with_compatibility(
        &mut ledger,
        &fixture.signed_deposit,
        &fixture.chain_domain,
        &fixture.rule,
        8,
        AssetExecutionCompatibility::strict().with_account_profile(&test_genesis()),
    );
    assert_eq!(at.unwrap_err(), FastLaneBridgeError::HolderPermitInvalid);
}

/// Point 8 (B10): with the asset gate active, a FastLane deposit to a
/// destination whose line the issuer has since unauthorized is refused before
/// anything is written, even with a still-valid permit and an eligible source.
#[test]
fn fastlane_deposit_checks_the_destination_through_the_asset_gate() {
    let genesis = test_genesis();
    let issuer = test_key(30);
    let holder = test_key(31);
    let source = test_key(36);
    let FastLanePermitFixture {
        mut ledger,
        compat,
        permit,
        chain_domain,
        rule,
        ..
    } = fastlane_permit_fixture(5);
    let gated_id = bytes_to_hex(&rule.asset_id.0);
    ledger.accounts.push(funded_account(&source, 50_000_000));
    set_trustline(
        &genesis,
        &mut ledger,
        &source,
        &issuer.address,
        &source.address,
        &gated_id,
        10_000,
        false,
        false,
        compat,
        1,
    );
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &source.address,
        &gated_id,
        10_000,
        true,
        false,
        compat,
        1,
    );
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let fund = sign_asset_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: issuer.address.clone(),
            to: source.address.clone(),
            asset_id: gated_id.clone(),
            issuer: issuer.address.clone(),
            amount: 500,
        }),
    );
    assert!(
        execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &fund, 1, compat)
            .accepted
    );
    // The issuer withdraws the destination's authorization.
    set_trustline(
        &genesis,
        &mut ledger,
        &issuer,
        &issuer.address,
        &holder.address,
        &gated_id,
        10_000,
        false,
        false,
        compat,
        1,
    );
    let deposit = postfiat_types::FastLaneDepositV1 {
        everyday_intent: None,
        domain: chain_domain.clone(),
        source_address: source.address.clone(),
        source_pubkey: postfiat_crypto_provider::hex_to_bytes(&source.public_key_hex).unwrap(),
        sequence: ledger.account(&source.address).unwrap().sequence + 1,
        nonce: [2; 32],
        asset_id: rule.asset_id,
        asset_rule_hash: rule.rule_hash().unwrap(),
        amount_atoms: 100,
        fee_pft: 100,
        destination_owner_pubkey: postfiat_crypto_provider::hex_to_bytes(&holder.public_key_hex)
            .unwrap(),
        destination_holder_permit_id: Some(permit.permit_id),
    };
    let signature = crate::tests::fixture_context_sign(
        &source.keypair,
        FASTLANE_DEPOSIT_CONTEXT_V1,
        &deposit.signing_bytes().unwrap(),
        true,
    );
    let signed = SignedFastLaneDepositV1 {
        deposit,
        algorithm_id: fixture_algorithm().into(),
        signature,
    };
    // Before the gate the old rules apply: the permit alone decides.
    assert!(execute_fastlane_deposit_with_compatibility(
        &mut ledger.clone(),
        &signed,
        &chain_domain,
        &rule,
        6,
        AssetExecutionCompatibility::strict().with_account_profile(&test_genesis())
    )
    .is_ok());
    let before = ledger.clone();
    let refused = crate::fastswap_bridge::execute_fastlane_deposit_with_compatibility(
        &mut ledger,
        &signed,
        &chain_domain,
        &rule,
        6,
        compat.with_account_profile(&test_genesis()),
    );
    assert_eq!(
        refused.unwrap_err(),
        FastLaneBridgeError::TrustlineUnauthorized
    );
    assert_eq!(ledger, before);
}

#[test]
fn pillar4_keyed_nft_migration_tombstones_issuer_burn_and_spam_guard() {
    let genesis = test_genesis();
    let issuer = test_key(40);
    let owner = test_key(41);
    let mut ledger = LedgerState::new(vec![
        funded_account(&issuer, 50_000_000),
        funded_account(&owner, 50_000_000),
    ]);
    let compat =
        AssetExecutionCompatibility::strict().with_nft_scaling_v1_activation_height(Some(10));

    // Mint a legacy NFT at height 5 (pre-activation -> stored in Vec `ledger.nfts`).
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let legacy_mint = sign_nft_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        NFT_MINT_TRANSACTION_KIND,
        NftTransactionOperation::NftMint(NftMintOperation {
            issuer: issuer.address.clone(),
            collection_id: "COL-A".to_string(),
            serial: 1,
            owner: owner.address.clone(),
            metadata_hash: "11".repeat(48),
            metadata_uri: "ipfs://legacy-1".to_string(),
            flags: NFT_FLAG_TRANSFERABLE | NFT_FLAG_ISSUER_BURNABLE,
            collection_flags: 0,
            issuer_transfer_fee: 0,
        }),
    );
    assert!(
        execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &legacy_mint, 5, compat)
            .accepted
    );
    let legacy_id = nft_id(&genesis.chain_id, &issuer.address, "COL-A", 1).unwrap();
    assert_eq!(ledger.nfts.len(), 1);
    assert!(ledger.nfts_by_id.is_empty());

    // Pre-activation: NftBurnOperation with `issuer` set MUST reject (`nft_issuer_burn_not_active`).
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let early_issuer_burn = sign_nft_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        NFT_BURN_TRANSACTION_KIND,
        NftTransactionOperation::NftBurn(NftBurnOperation {
            nft_id: legacy_id.clone(),
            owner: owner.address.clone(),
            issuer: issuer.address.clone(),
        }),
    );
    let r = execute_nft_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &early_issuer_burn,
        9,
        compat,
    );
    assert!(!r.accepted);
    assert_eq!(r.code, "nft_issuer_burn_not_active");

    // At activation height 10: deterministic migration moves `ledger.nfts` -> `nfts_by_id` + `nft_collection_policies`.
    migrate_nfts_to_keyed_state_if_needed(&mut ledger, 10, compat);
    assert!(ledger.nfts.is_empty());
    assert!(ledger.nfts_by_id.contains_key(&legacy_id));
    assert_eq!(ledger.nft_collection_policies.len(), 1);

    // Post-activation: issuer burns `legacy_id` using `NFT_FLAG_ISSUER_BURNABLE`!
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let issuer_burn = sign_nft_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        NFT_BURN_TRANSACTION_KIND,
        NftTransactionOperation::NftBurn(NftBurnOperation {
            nft_id: legacy_id.clone(),
            owner: owner.address.clone(),
            issuer: issuer.address.clone(),
        }),
    );
    let r =
        execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &issuer_burn, 10, compat);
    assert!(
        r.accepted,
        "issuer burn with NFT_FLAG_ISSUER_BURNABLE must succeed: {r:?}"
    );
    assert!(!ledger.nfts_by_id.contains_key(&legacy_id));
    assert!(ledger.used_nft_serials.contains_key(&legacy_id));

    // Burn-then-remint of the same serial MUST reject with `nft_serial_already_used`!
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let remint = sign_nft_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        NFT_MINT_TRANSACTION_KIND,
        NftTransactionOperation::NftMint(NftMintOperation {
            issuer: issuer.address.clone(),
            collection_id: "COL-A".to_string(),
            serial: 1,
            owner: owner.address.clone(),
            metadata_hash: "22".repeat(48),
            metadata_uri: "ipfs://remint-1".to_string(),
            flags: NFT_FLAG_TRANSFERABLE,
            collection_flags: 0,
            issuer_transfer_fee: 0,
        }),
    );
    let r = execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &remint, 11, compat);
    assert!(!r.accepted);
    assert_eq!(r.code, "nft_serial_already_used");

    // Non-issuer-burnable NFT cannot be burned by issuer (`nft_not_issuer_burnable`).
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    // A native serial; bit 63 is reserved for migrated records.
    let plain_serial = 42;
    let mint_non_issuer_burn = sign_nft_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        NFT_MINT_TRANSACTION_KIND,
        NftTransactionOperation::NftMint(NftMintOperation {
            issuer: issuer.address.clone(),
            collection_id: "COL-A".to_string(),
            serial: plain_serial,
            owner: issuer.address.clone(),
            metadata_hash: "33".repeat(48),
            metadata_uri: "ipfs://plain-42".to_string(),
            flags: NFT_FLAG_TRANSFERABLE,
            collection_flags: 0,
            issuer_transfer_fee: 0,
        }),
    );
    assert!(
        execute_nft_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &mint_non_issuer_burn,
            11,
            compat
        )
        .accepted
    );
    let plain_id = nft_id(&genesis.chain_id, &issuer.address, "COL-A", plain_serial).unwrap();

    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let bad_issuer_burn = sign_nft_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        NFT_BURN_TRANSACTION_KIND,
        NftTransactionOperation::NftBurn(NftBurnOperation {
            nft_id: plain_id,
            owner: issuer.address.clone(),
            issuer: issuer.address.clone(),
        }),
    );
    let r = execute_nft_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &bad_issuer_burn,
        11,
        compat,
    );
    assert!(!r.accepted);
    assert_eq!(r.code, "nft_not_issuer_burnable");

    // Unsolicited permanent-lock spam guard: TRANSFER_LOCKED | BURN_LOCKED to owner != issuer MUST reject!
    let seq = ledger.account(&issuer.address).unwrap().sequence + 1;
    let spam_mint = sign_nft_tx(
        &genesis,
        &issuer,
        seq,
        50_000,
        NFT_MINT_TRANSACTION_KIND,
        NftTransactionOperation::NftMint(NftMintOperation {
            issuer: issuer.address.clone(),
            collection_id: "SPAM-COL".to_string(),
            serial: 1,
            owner: owner.address.clone(),
            metadata_hash: "44".repeat(48),
            metadata_uri: "ipfs://spam".to_string(),
            flags: 0,
            collection_flags: NFT_COLLECTION_FLAG_TRANSFER_LOCKED | NFT_COLLECTION_FLAG_BURN_LOCKED,
            issuer_transfer_fee: 0,
        }),
    );
    let r =
        execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &spam_mint, 11, compat);
    assert!(!r.accepted);
    assert_eq!(r.code, "nft_unsolicited_permanent_lock_forbidden");
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn independent_object_keys_share_the_registered_accounts_quota() {
    if !crate::tests::root_fixture_enabled() {
        return;
    }
    use postfiat_types::root_accounts::{object_key::ObjectKey, EVERYDAY};
    let owner = test_key(50);
    let separate = test_key(52);
    let descriptor = ObjectKey::encode(
        owner.address.parse().unwrap(),
        EVERYDAY,
        &postfiat_crypto_provider::hex_to_bytes(&separate.public_key_hex).unwrap(),
    )
    .unwrap();
    let descriptor = bytes_to_hex(&descriptor);
    let mut ledger = LedgerState::new(vec![funded_account(&owner, 10_000)]);
    crate::tests::initialize_appointment_index(&mut ledger);
    let cap = MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP;
    for i in 0..cap {
        ledger.owned_objects.push(OwnedObject {
            id: format!("obj-{i:05}"),
            owner_address: Some(owner.address.clone()),
            owner_pubkey_hex: if i == 0 {
                descriptor.clone()
            } else {
                owner.public_key_hex.clone()
            },
            asset: OWNED_NATIVE_ASSET.into(),
            value: 1,
            version: 1,
        });
    }
    for key in [&descriptor, &owner.public_key_hex] {
        assert_eq!(crate::owned_object_count_for_quota(&ledger, key), cap);
        ensure_owned_object_capacity_v2(&ledger, key, 1, &[&descriptor]).unwrap();
        assert!(matches!(ensure_owned_object_capacity_v2(
            &ledger, key, 1, &[&descriptor, &owner.public_key_hex]
        ), Err(OwnedTransferError::AccountOwnedObjectCapExceeded { current, .. }) if current == cap));
    }
    assert_eq!(
        ledger
            .owned_objects
            .iter()
            .filter(|o| crate::owned_object_filter(&ledger, &descriptor)(o))
            .count(),
        1
    );
}

#[test]
fn pillar2_fastpay_fee_v1_formula_admission_and_account_soft_cap() {
    // Contract §2.2 worked examples:
    for (bytes, expected) in [(0, 25), (511, 26), (512, 26), (513, 27)] {
        assert_eq!(fastpay_minimum_fee_atoms(bytes, 0, 0).unwrap(), expected);
    }
    assert_eq!(fastpay_minimum_fee_atoms(4 * 256, 2_048, 0).unwrap(), 2_075);
    #[cfg(target_pointer_width = "64")]
    assert!(fastpay_minimum_fee_atoms(0, 0, usize::MAX).is_err());
    assert_eq!(fastpay_minimum_fee_atoms(500, 1, 1).unwrap(), 27);
    assert_eq!(fastpay_minimum_fee_atoms(700, 1, 2).unwrap(), 1_028);
    assert_eq!(fastpay_minimum_fee_atoms(1_200, 5, 1).unwrap(), 33);
    assert_eq!(fastpay_minimum_fee_atoms(400, 1, 0).unwrap(), 27);

    // Per-account soft cap (4_096): net-new objects rejected, consolidation/unwrap allowed!
    let owner = test_key(50);
    let mut ledger = LedgerState::empty();
    for i in 0..MAX_OWNED_OBJECTS_PER_ACCOUNT_SOFT_CAP {
        ledger.owned_objects.push(OwnedObject {
            owner_address: None,
            id: format!("obj-{i:05}"),
            owner_pubkey_hex: owner.public_key_hex.clone(),
            asset: OWNED_NATIVE_ASSET.to_string(),
            value: 100,
            version: 1,
        });
    }
    let two_outputs = [owner.public_key_hex.as_str(), owner.public_key_hex.as_str()];
    let cap_err = ensure_owned_object_capacity_v2(&ledger, &owner.public_key_hex, 1, &two_outputs)
        .unwrap_err();
    assert!(matches!(
        cap_err,
        OwnedTransferError::AccountOwnedObjectCapExceeded { .. }
    ));
    // Consolidation (2 inputs -> 1 output) and unwrap (1 input -> 0 outputs) ALWAYS succeed!
    let one_output = [owner.public_key_hex.as_str()];
    ensure_owned_object_capacity_v2(&ledger, &owner.public_key_hex, 2, &one_output).unwrap();
    ensure_owned_object_capacity_v2(&ledger, &owner.public_key_hex, 1, &[]).unwrap();

    // Admission enforces fee_v1 when active and allows 0-fee pre-activation!
    let val = test_key(51);
    let committee = FastPayRecoveryCommitteeV1::from_public_keys(
        "postfiat-train-a-test".to_string(),
        "aa".repeat(48),
        1,
        1,
        1,
        100,
        vec![("val-0".to_string(), bytes_to_hex(&val.keypair.public_key))],
    )
    .expect("committee");
    let domain = committee.certificate_domain();
    let policy = FastPayRecoveryPolicyV1 {
        retired_schemes: Default::default(),
        schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
        activation_height: 1,
        max_validity_blocks: 50,
        max_recovery_blocks: 50,
    };
    let mut single_ledger = LedgerState::new(vec![funded_account(&owner, 1000)]);
    if crate::tests::root_fixture_enabled() {
        crate::tests::initialize_appointment_index(&mut single_ledger);
    }
    single_ledger.owned_objects.push(OwnedObject {
        owner_address: crate::tests::root_fixture_enabled().then(|| owner.address.clone()),
        id: "owned-1".to_string(),
        owner_pubkey_hex: owner.public_key_hex.clone(),
        asset: OWNED_NATIVE_ASSET.to_string(),
        value: 10_000,
        version: 1,
    });
    let mut order = OwnedTransferOrderV3 {
        domain: domain.clone(),
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: crate::tests::root_fixture_enabled().then_some(1),
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch: 1,
            lock_id: "00".repeat(48),
            valid_from_height: 1,
            expires_at_height: 20,
            recovery_closes_at_height: 40,
        },
        inputs: vec![OwnedObjectRef {
            id: "owned-1".to_string(),
            version: 1,
        }],
        outputs: vec![OwnedOutputSpec {
            owner_pubkey_hex: owner.public_key_hex.clone(),
            asset: OWNED_NATIVE_ASSET.to_string(),
            value: 10_000,
        }],
        fee: 0,
        nonce: 1,
        memos: Vec::new(),
    };
    order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
    let signing = owned_transfer_v3_signing_bytes(&order);
    let sig = crate::tests::fixture_context_sign(
        &owner.keypair,
        OWNED_TRANSFER_CONTEXT_V3,
        &signing,
        true,
    );
    let signed = SignedOwnedTransferOrderV3 {
        order,
        owner_pubkey_hex: owner.public_key_hex.clone(),
        owner_signature_hex: bytes_to_hex(&sig),
    };
    // Pre-activation (fee_v1_active = false): 0-fee self-transfer passes admission!
    validate_owned_transfer_v3_admission_with_fee_v1(
        &single_ledger,
        &signed,
        &domain,
        1,
        &policy,
        10,
        false,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
    .unwrap();
    // Post-activation (fee_v1_active = true): 0-fee self-transfer rejects with InsufficientFee!
    let err = validate_owned_transfer_v3_admission_with_fee_v1(
        &single_ledger,
        &signed,
        &domain,
        1,
        &policy,
        10,
        true,
        postfiat_types::FastPayProfileRules::LEGACY,
    )
    .unwrap_err();
    assert!(matches!(err, OwnedTransferError::InsufficientFee { .. }));
}

/// Point 9 (A12): after NFT scaling, a native mint cannot use a serial with
/// the migrated-serial bit; before activation the old rules are unchanged.
#[test]
fn native_nft_mints_cannot_use_the_migrated_serial_bit_after_nft_scaling() {
    let genesis = test_genesis();
    let issuer = test_key(74);
    let owner = test_key(75);
    let ledger = LedgerState::new(vec![
        funded_account(&issuer, 10_000_000),
        funded_account(&owner, 10_000_000),
    ]);
    let mint = sign_nft_tx(
        &genesis,
        &issuer,
        1,
        50_000,
        NFT_MINT_TRANSACTION_KIND,
        NftTransactionOperation::NftMint(NftMintOperation {
            issuer: issuer.address.clone(),
            collection_id: "COL".to_string(),
            serial: NFT_MIGRATED_SERIAL_BIT | 7,
            owner: owner.address.clone(),
            metadata_hash: "11".repeat(48),
            metadata_uri: "ipfs://x".to_string(),
            flags: NFT_FLAG_TRANSFERABLE,
            collection_flags: 0,
            issuer_transfer_fee: 0,
        }),
    );
    let scheduled =
        AssetExecutionCompatibility::strict().with_nft_scaling_v1_activation_height(Some(10));
    let before = execute_nft_transaction_with_compatibility(
        &genesis,
        &mut ledger.clone(),
        &mint,
        9,
        scheduled,
    );
    assert!(before.accepted, "{before:?}");
    let after = execute_nft_transaction_with_compatibility(
        &genesis,
        &mut ledger.clone(),
        &mint,
        10,
        scheduled,
    );
    assert_eq!(after.code, "nft_migrated_serial_reserved", "{after:?}");
}

/// Point 4 (A9, B01): before NFT scaling is active, `nft_burn` keeps main's
/// check order (burned, owner, burn-locked); the new order applies only after.
#[test]
fn nft_burn_keeps_the_old_check_order_until_nft_scaling_is_active() {
    let genesis = test_genesis();
    let issuer = test_key(71);
    let owner = test_key(72);
    let other = test_key(73);
    let mut ledger = LedgerState::new(vec![
        funded_account(&issuer, 10_000_000),
        funded_account(&owner, 10_000_000),
        funded_account(&other, 10_000_000),
    ]);
    let mint = sign_nft_tx(
        &genesis,
        &issuer,
        1,
        50_000,
        NFT_MINT_TRANSACTION_KIND,
        NftTransactionOperation::NftMint(NftMintOperation {
            issuer: issuer.address.clone(),
            collection_id: "COL".to_string(),
            serial: 1,
            owner: owner.address.clone(),
            metadata_hash: "11".repeat(48),
            metadata_uri: "ipfs://x".to_string(),
            flags: NFT_FLAG_TRANSFERABLE,
            collection_flags: NFT_COLLECTION_FLAG_BURN_LOCKED,
            issuer_transfer_fee: 0,
        }),
    );
    let strict = AssetExecutionCompatibility::strict();
    let minted =
        execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &mint, 5, strict);
    assert!(minted.accepted, "{minted:?}");
    let id = nft_id(&genesis.chain_id, &issuer.address, "COL", 1).expect("nft id");
    let burn = sign_nft_tx(
        &genesis,
        &other,
        1,
        50_000,
        NFT_BURN_TRANSACTION_KIND,
        NftTransactionOperation::NftBurn(NftBurnOperation {
            nft_id: id,
            owner: other.address.clone(),
            issuer: String::new(),
        }),
    );
    let scheduled = strict.with_nft_scaling_v1_activation_height(Some(10));
    for (height, compatibility) in [(6, strict), (6, scheduled), (9, scheduled)] {
        let receipt = execute_nft_transaction_with_compatibility(
            &genesis,
            &mut ledger.clone(),
            &burn,
            height,
            compatibility,
        );
        assert_eq!(receipt.code, "nft_owner_mismatch", "{receipt:?}");
    }
    let receipt =
        execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &burn, 10, scheduled);
    assert_eq!(receipt.code, "nft_collection_burn_locked", "{receipt:?}");
}

/// Current consensus permits both delivery paths. Changing either one or waiving
/// the fee on return requires a separate activation height to preserve replay.
#[test]
fn burn_locked_nft_requires_consent_on_mint_and_gift() {
    use postfiat_types::{NftTransferOperation, NFT_TRANSFER_TRANSACTION_KIND};

    let genesis = test_genesis();
    let issuer = test_key(76);
    let recipient = test_key(77);
    let compat =
        AssetExecutionCompatibility::strict().with_nft_scaling_v1_activation_height(Some(10));
    let id = nft_id(&genesis.chain_id, &issuer.address, "COL", 1).unwrap();
    let exit_fee = 1_000_000;
    let transfer = |from: &TestKey, to: &TestKey, sequence, issuer_transfer_fee| {
        sign_nft_tx(
            &genesis,
            from,
            sequence,
            50_000,
            NFT_TRANSFER_TRANSACTION_KIND,
            NftTransactionOperation::NftTransfer(NftTransferOperation {
                nft_id: id.clone(),
                from: from.address.clone(),
                to: to.address.clone(),
                issuer: issuer.address.clone(),
                issuer_transfer_fee,
            }),
        )
    };

    for initial_owner in [&recipient, &issuer] {
        let mut ledger = LedgerState::new(vec![
            funded_account(&issuer, 10_000_000),
            funded_account(&recipient, 100_000),
        ]);
        let mint = sign_nft_tx(
            &genesis,
            &issuer,
            1,
            50_000,
            NFT_MINT_TRANSACTION_KIND,
            NftTransactionOperation::NftMint(NftMintOperation {
                issuer: issuer.address.clone(),
                collection_id: "COL".into(),
                serial: 1,
                owner: initial_owner.address.clone(),
                metadata_hash: "11".repeat(48),
                metadata_uri: String::new(),
                flags: NFT_FLAG_TRANSFERABLE,
                collection_flags: NFT_COLLECTION_FLAG_BURN_LOCKED,
                issuer_transfer_fee: exit_fee,
            }),
        );
        let minted =
            execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &mint, 10, compat);
        if initial_owner.address != issuer.address {
            assert_eq!(minted.code, "nft_mint_requires_consent");
            assert!(ledger.nft(&id).is_none());
            continue;
        }
        assert!(minted.accepted, "{minted:?}");
        let gift = transfer(&issuer, &recipient, 2, 0);
        let before = ledger.clone();
        let sent =
            execute_nft_transaction_with_compatibility(&genesis, &mut ledger, &gift, 11, compat);
        assert_eq!(sent.code, "nft_transfer_requires_consent");
        assert_eq!(ledger, before);
    }
}

#[test]
fn nft_offer_signed_atomic_direct_and_brokered_delivery() {
    use postfiat_types::{NftOfferAction::*, NftOfferOperation};
    let genesis = test_genesis();
    let (issuer, buyer, broker) = (test_key(41), test_key(42), test_key(43));
    let mut ledger = LedgerState::new(
        [&issuer, &buyer, &broker]
            .map(|k| funded_account(k, 10_000_000))
            .to_vec(),
    );
    let rules =
        AssetExecutionCompatibility::strict().with_nft_scaling_v1_activation_height(Some(1));
    let mut nft = postfiat_types::NftDefinition::new(
        &genesis.chain_id,
        &issuer.address,
        "ART",
        1,
        &issuer.address,
        "12".repeat(48),
    )
    .unwrap();
    nft.flags = NFT_FLAG_TRANSFERABLE;
    let id = nft.nft_id.clone();
    ledger.nfts_by_id.insert(id.clone(), nft);
    let run = |state: &mut LedgerState, who: &TestKey, action| {
        let seq = state.account(&who.address).unwrap().sequence + 1;
        let tx = sign_nft_tx(
            &genesis,
            who,
            seq,
            50_000,
            "nft_offer",
            NftTransactionOperation::NftOffer(NftOfferOperation {
                nft_id: id.clone(),
                action,
            }),
        );
        let receipt = execute_nft_transaction_with_compatibility(&genesis, state, &tx, 10, rules);
        (receipt, crate::nft_transaction_tx_id(&tx))
    };
    let create = |sell, price| Create {
        sell,
        price,
        expires: 15,
    };
    let (r, order) = run(&mut ledger, &issuer, create(true, 500));
    assert!(r.accepted, "{r:?}");
    assert!(
        !run(&mut ledger, &buyer, Cancel { id: order.clone() })
            .0
            .accepted
    );
    assert!(run(&mut ledger, &issuer, Cancel { id: order }).0.accepted);
    let (_, ask) = run(&mut ledger, &issuer, create(true, 500));
    let (_, bid) = run(&mut ledger, &buyer, create(false, 600));
    let cross = |fee| Broker {
        bid: bid.clone(),
        ask: ask.clone(),
        fee,
    };
    let before = ledger.clone();
    assert!(!run(&mut ledger, &broker, cross(101)).0.accepted);
    assert_eq!(ledger, before);
    let r = run(&mut ledger, &broker, cross(80)).0;
    assert!(r.accepted, "{r:?}");
    assert_eq!(ledger.nft(&id).unwrap().owner, buyer.address);
    assert!(ledger.nft(&id).unwrap().offers.is_empty());
    for (k, delta) in [(&issuer, 520), (&buyer, -600), (&broker, 80 - 50_000)] {
        assert_eq!(
            ledger.account(&k.address).unwrap().balance as i64,
            before.account(&k.address).unwrap().balance as i64 + delta
        );
    }
    assert!(!run(&mut ledger, &broker, cross(80)).0.accepted);
    let (_, bid) = run(&mut ledger, &issuer, create(false, 900));
    assert!(run(&mut ledger, &buyer, Accept { id: bid }).0.accepted);
    let (_, ask) = run(&mut ledger, &issuer, create(true, 900));
    assert!(run(&mut ledger, &buyer, Accept { id: ask }).0.accepted);
    assert_eq!(ledger.nft(&id).unwrap().owner, buyer.address);
}

#[test]
fn fee_schedule_v1_classifies_control_certificates_before_verifying_votes() {
    let _pin = crate::tests::pin_historical_fixture();
    let f = fastlane_permit_fixture(5);
    assert_eq!(f.cert.votes.len(), 3);
    let run = |start, certificate| {
        let tx = postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::Control { certificate },
        };
        let mut ledger = f.ledger.clone();
        let rules = f.compat.with_fee_schedule_v1_activation_height(Some(start));
        let receipt =
            crate::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility(
                &mut ledger,
                &tx,
                5,
                rules,
            );
        (receipt, ledger)
    };
    let (before, previous) = run(6, f.cert.clone());
    assert!(before.accepted);
    assert!(previous
        .revoked_fast_lane_holder_permits
        .contains_key(&bytes_to_hex(&f.permit.permit_id.0)));

    let mut changed_vote = f.cert.clone();
    changed_vote.votes[0].signature[0] ^= 1;
    for certificate in [f.cert, changed_vote] {
        let (receipt, ledger) = run(5, certificate);
        assert_eq!(receipt.code, "unsupported_fee_family");
        assert!(!receipt.accepted);
        assert_eq!(receipt.fee_burned, 0);
        assert_eq!(ledger, f.ledger);
    }
}
