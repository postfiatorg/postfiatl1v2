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
