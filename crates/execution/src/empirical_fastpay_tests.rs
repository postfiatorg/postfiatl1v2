#[test]
#[ignore = "opt-in fee sizing"]
fn empirical_fee_fastpay() {
    use crate::tests::fee_measure::measure;
    use postfiat_types::{OwnedUnwrapCertificateV3, OwnedUnwrapOrderV3, OwnedUnwrapVote};

    let mut n = net(6);
    n.ledger.owned_objects[0].value = 10_000;
    let domain = n.committee.certificate_domain();
    let policy = policy();
    let keys: Vec<_> = n
        .keys
        .iter()
        .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
        .collect();
    let context = FastPayRecoveryVerificationContext {
        validator_public_keys: &keys,
        expected_domain: &domain,
        committee_epoch: 7,
        policy: &policy,
        quorum: 5,
        strict_votes: false,
        profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
    };
    let mut order = n.order(&n.bob, 1, 100, 110, 120);
    order.fee = 100;
    order.outputs[0].value = 9_900;
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    let transfer = n.certificate(&order, 0..5);
    let bytes = |state: &LedgerState| serde_json::to_vec(state).unwrap().len();
    measure(
        "fastpay_certificate",
        serde_json::to_vec(&transfer).unwrap().len(),
        fastpay_minimum_fee_atoms(owned_transfer_v3_signing_bytes(&order).len(), 1, 1).unwrap(),
        |_| n.ledger.clone(),
        |state| {
            let out = apply_owned_transfer_certificate_v3_with_fee_v1(
                state, &transfer, context, 105, true,
            )
            .unwrap();
            assert_eq!(out.consumed, 1);
        },
        bytes,
    );

    let mut unwrap = OwnedUnwrapOrderV3 {
        domain: domain.clone(),
        recovery: order.recovery,
        inputs: order.inputs,
        to_address: postfiat_crypto_provider::address_from_public_key(&party(12).0.public_key),
        amount: 9_900,
        asset: "PFT".into(),
        fee: 100,
        nonce: 2,
        memos: vec![],
    };
    unwrap.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&unwrap);
    let message = owned_unwrap_v3_signing_bytes(&unwrap);
    let cert = OwnedUnwrapCertificateV3 {
        order: unwrap,
        owner_pubkey_hex: n.alice.1.clone(),
        owner_signature_hex: sign(&n.alice.0, &message, OWNED_UNWRAP_CONTEXT_V3),
        votes: n.keys[..5]
            .iter()
            .map(|(id, k)| OwnedUnwrapVote {
                validator_id: id.clone(),
                signature_hex: sign(k, &message, OWNED_UNWRAP_CONTEXT_V3),
            })
            .collect(),
    };
    measure(
        "fastpay_unwrap",
        serde_json::to_vec(&cert).unwrap().len(),
        fastpay_minimum_fee_atoms(message.len(), 1, 0).unwrap(),
        |_| n.ledger.clone(),
        |state| {
            let out =
                apply_owned_unwrap_certificate_v3_with_fee_v1(state, &cert, context, 105, true)
                    .unwrap();
            assert_eq!(out.credited, 9_900);
        },
        bytes,
    );
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
#[ignore = "opt-in fee sizing, compact root-profile committees"]
fn provisional_shapes_fastpay() {
    empirical_fee_fastpay(); // The original ML-DSA-65 5/6 control.
    measure_compact_committee(6, 5);
    measure_compact_committee(25, 17);
}

#[cfg(feature = "new-devnet-accounts")]
fn measure_compact_committee(validators: u32, quorum: usize) {
    use crate::tests::{
        fee_measure::measure, fixture_account, fixture_address, fixture_context_sign,
        fixture_profile, fixture_public, initialize_appointment_index, root_fixture_enabled,
    };
    use postfiat_crypto_provider::signature;
    use postfiat_types::{validator_profile::ACTIVE, *};

    assert!(root_fixture_enabled(), "set PFT_TEST_ROOT_ACCOUNTS=1");
    let mut genesis = Genesis::new_with_validator_count("fastpay-v3-execution", validators);
    genesis.fastpay_compact_recovery_activation_height = Some(1);
    genesis.fastpay_recovery_v2_activation_height = Some(1);
    genesis.fastpay_pruning_v1_activation_height = Some(1);
    let genesis = fixture_profile(genesis);
    genesis.validate().unwrap();
    let rules = genesis.fastpay_profile_rules_at(105);
    assert!(rules.compact_filings());
    let members = &genesis.validator_profile.as_ref().unwrap().validators;
    let keys: Vec<_> = members
        .iter()
        .map(|m| (m.binding.validator_id.clone(), m.binding.vote_key.clone()))
        .collect();
    let committee = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        genesis.chain_id.clone(),
        crate::genesis_hash(&genesis),
        genesis.protocol_version,
        7,
        90,
        110,
        keys.clone(),
        ACTIVE,
    )
    .unwrap();
    assert_eq!(committee.quorum, quorum);
    let domain = committee.certificate_domain();
    let policy = policy();
    let context = FastPayRecoveryVerificationContext {
        validator_public_keys: &keys,
        expected_domain: &domain,
        committee_epoch: 7,
        policy: &policy,
        quorum,
        strict_votes: false,
        profile_rules: rules,
    };
    let alice = party(11).0;
    let bob = party(12).0;
    let mut ledger = LedgerState::new(
        [&alice, &bob]
            .map(|k| {
                fixture_account(
                    fixture_address(&k.public_key),
                    10_000,
                    Some(fixture_public(k)),
                )
            })
            .to_vec(),
    );
    initialize_appointment_index(&mut ledger);
    execute_fastpay_recovery_governance_update_with_profile_rules_v1(
        &mut ledger,
        &recovery_governance_update(policy.clone(), committee),
        80,
        false,
        rules,
    )
    .unwrap();
    ledger.owned_objects.push(OwnedObject {
        id: OBJECT.into(),
        version: 1,
        owner_pubkey_hex: fixture_public(&alice),
        owner_address: Some(fixture_address(&alice.public_key)),
        value: 10_000,
        asset: "PFT".into(),
    });
    // Use the active validator keys from account_profile_tests::fixture_profile.
    let votes = |lane: &[u8], message: &[u8]| {
        keys.iter()
            .take(quorum)
            .enumerate()
            .map(|(i, (id, public))| {
                let key = crate::tests::fixture_vote_key(i);
                assert_eq!(&bytes_to_hex(&key.public_key), public);
                let sig = signature::sign(ACTIVE, &key.private_key, lane, message).unwrap();
                (id.clone(), bytes_to_hex(&sig))
            })
            .collect::<Vec<_>>()
    };
    let mut order = OwnedTransferOrderV3 {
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
            id: OBJECT.into(),
            version: 1,
        }],
        outputs: vec![OwnedOutputSpec {
            owner_pubkey_hex: fixture_public(&bob),
            asset: "PFT".into(),
            value: 9_900,
        }],
        fee: 100,
        nonce: 1,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
    let message = owned_transfer_v3_signing_bytes(&order);
    let transfer = OwnedTransferCertificateV3 {
        order,
        owner_pubkey_hex: fixture_public(&alice),
        owner_signature_hex: bytes_to_hex(&fixture_context_sign(
            &alice,
            OWNED_TRANSFER_CONTEXT_V3,
            &message,
            true,
        )),
        votes: votes(OWNED_TRANSFER_CONTEXT_V3, &message)
            .into_iter()
            .map(|(validator_id, signature_hex)| OwnedTransferVote {
                validator_id,
                signature_hex,
            })
            .collect(),
    };
    // Only recovery filings use tag 9. The original harness sizes certificate JSON.
    let filing_size = |kind: &str, certificate| {
        use fastpay_compact_filing::{
            decode_compact_fastpay_filing, encode_compact_fastpay_filing,
        };
        let tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate },
        };
        let raw = encode_compact_fastpay_filing(&tx).unwrap();
        assert_eq!(decode_compact_fastpay_filing(&raw).unwrap(), tx);
        eprintln!(
            "{kind} {quorum}/{validators} compact reveal: {} B",
            raw.len()
        );
    };
    filing_size("transfer", FastPayCertificateV1::Transfer(transfer.clone()));
    let bytes = |state: &LedgerState| serde_json::to_vec(state).unwrap().len();
    measure(
        &format!("fastpay_certificate_compact_{quorum}"),
        serde_json::to_vec(&transfer).unwrap().len(),
        fastpay_minimum_fee_atoms(message.len(), 1, 1).unwrap(),
        |_| ledger.clone(),
        |state| {
            let out = apply_owned_transfer_certificate_v3_with_fee_v1(
                state, &transfer, context, 105, true,
            )
            .unwrap();
            assert_eq!(out.consumed, 1);
        },
        bytes,
    );
    let mut unwrap = OwnedUnwrapOrderV3 {
        domain: domain.clone(),
        recovery: transfer.order.recovery,
        inputs: transfer.order.inputs,
        to_address: fixture_address(&bob.public_key),
        amount: 9_900,
        asset: "PFT".into(),
        fee: 100,
        nonce: 2,
        memos: vec![],
    };
    unwrap.recovery.lock_id = fastpay_unwrap_lock_id_v1(&unwrap);
    let message = owned_unwrap_v3_signing_bytes(&unwrap);
    let cert = OwnedUnwrapCertificateV3 {
        order: unwrap,
        owner_pubkey_hex: fixture_public(&alice),
        owner_signature_hex: bytes_to_hex(&fixture_context_sign(
            &alice,
            OWNED_UNWRAP_CONTEXT_V3,
            &message,
            true,
        )),
        votes: votes(OWNED_UNWRAP_CONTEXT_V3, &message)
            .into_iter()
            .map(|(validator_id, signature_hex)| OwnedUnwrapVote {
                validator_id,
                signature_hex,
            })
            .collect(),
    };
    filing_size("unwrap", FastPayCertificateV1::Unwrap(cert.clone()));
    measure(
        &format!("fastpay_unwrap_compact_{quorum}"),
        serde_json::to_vec(&cert).unwrap().len(),
        fastpay_minimum_fee_atoms(message.len(), 1, 0).unwrap(),
        |_| ledger.clone(),
        |state| {
            let out =
                apply_owned_unwrap_certificate_v3_with_fee_v1(state, &cert, context, 105, true)
                    .unwrap();
            assert_eq!(out.credited, 9_900);
        },
        bytes,
    );
}
