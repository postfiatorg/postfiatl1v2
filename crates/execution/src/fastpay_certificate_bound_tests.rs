fn certificate_at_bound(
    unwrap: bool,
) -> (postfiat_types::FastPayCertificateV1, Vec<(String, String)>) {
    use postfiat_crypto_provider::{
        bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
    };
    use postfiat_types::*;

    let owner = ml_dsa_65_keygen_from_seed(&[200; 32]);
    let owner_pubkey_hex = bytes_to_hex(&owner.public_key);
    let validators = (0..MAX_FASTPAY_RECOVERY_VALIDATORS)
        .map(|i| {
            (
                format!("validator-{i:03}"),
                ml_dsa_65_keygen_from_seed(&[i as u8; 32]),
            )
        })
        .collect::<Vec<_>>();
    let public_keys = validators
        .iter()
        .map(|(id, key)| (id.clone(), bytes_to_hex(&key.public_key)))
        .collect::<Vec<_>>();
    let committee = FastPayRecoveryCommitteeV1::from_public_keys(
        "fastpay-bound-test".into(),
        "11".repeat(48),
        3,
        7,
        90,
        110,
        public_keys.clone(),
    )
    .unwrap();
    let recovery = FastPayOrderRecoveryV1 {
        schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
        committee_epoch: 7,
        lock_id: String::new(),
        valid_from_height: 100,
        expires_at_height: 110,
        recovery_closes_at_height: 120,
    };
    let inputs = vec![OwnedObjectRef {
        id: "bound-input".into(),
        version: 1,
    }];
    let sign = |key: &[u8], bytes: &[u8], context: &[u8]| {
        bytes_to_hex(&ml_dsa_65_sign_with_context(key, bytes, context).unwrap())
    };
    let certificate = if unwrap {
        let mut order = OwnedUnwrapOrderV3 {
            domain: committee.certificate_domain(),
            recovery,
            inputs,
            to_address: "recipient".into(),
            amount: 99,
            asset: "PFT".into(),
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
        let bytes = owned_unwrap_v3_signing_bytes(&order);
        FastPayCertificateV1::Unwrap(OwnedUnwrapCertificateV3 {
            order,
            owner_pubkey_hex,
            owner_signature_hex: sign(&owner.private_key, &bytes, OWNED_UNWRAP_CONTEXT_V3),
            votes: validators
                .iter()
                .map(|(id, key)| OwnedUnwrapVote {
                    validator_id: id.clone(),
                    signature_hex: sign(&key.private_key, &bytes, OWNED_UNWRAP_CONTEXT_V3),
                })
                .collect(),
        })
    } else {
        let mut order = OwnedTransferOrderV3 {
            domain: committee.certificate_domain(),
            recovery,
            inputs,
            outputs: vec![OwnedOutputSpec {
                owner_pubkey_hex: owner_pubkey_hex.clone(),
                value: 99,
                asset: "PFT".into(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        let bytes = owned_transfer_v3_signing_bytes(&order);
        FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
            order,
            owner_pubkey_hex,
            owner_signature_hex: sign(&owner.private_key, &bytes, OWNED_TRANSFER_CONTEXT_V3),
            votes: validators
                .iter()
                .map(|(id, key)| OwnedTransferVote {
                    validator_id: id.clone(),
                    signature_hex: sign(&key.private_key, &bytes, OWNED_TRANSFER_CONTEXT_V3),
                })
                .collect(),
        })
    };
    (certificate, public_keys)
}

fn assert_certificate_bound(unwrap: bool) {
    use postfiat_types::*;
    let (certificate, public_keys) = certificate_at_bound(unwrap);
    let policy = policy();
    let context = FastPayRecoveryVerificationContext {
        validator_public_keys: &public_keys,
        expected_domain: certificate.domain(),
        committee_epoch: 7,
        policy: &policy,
        quorum: FastPayRecoveryCommitteeV1::expected_quorum(public_keys.len()).unwrap(),
    };
    let apply = |ledger: &mut LedgerState, certificate: &FastPayCertificateV1| match certificate {
        FastPayCertificateV1::Transfer(value) => {
            apply_owned_transfer_certificate_v3(ledger, value, context, 105).map(|_| ())
        }
        FastPayCertificateV1::Unwrap(value) => {
            apply_owned_unwrap_certificate_v3(ledger, value, context, 105).map(|_| ())
        }
    };
    let owner = match &certificate {
        FastPayCertificateV1::Transfer(value) => &value.owner_pubkey_hex,
        FastPayCertificateV1::Unwrap(value) => &value.owner_pubkey_hex,
    };
    let mut ledger = LedgerState::empty();
    ledger.owned_objects.push(OwnedObject {
        owner_address: None,
        id: "bound-input".into(),
        version: 1,
        owner_pubkey_hex: owner.clone(),
        value: 100,
        asset: "PFT".into(),
    });
    let before = ledger.clone();
    apply(&mut ledger, &certificate).expect("128 verified voters apply");
    ledger.fastpay_version_fences[0]
        .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
        .expect("accepted fence is V2-encodable");
    let mut revealed = before.clone();
    record_fastpay_recovery_reveal_v1(&mut revealed, certificate.clone(), context, 111)
        .expect("128 verified voters reveal")
        .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
        .expect("accepted reveal is V2-encodable");

    for mutation in [
        "129 votes",
        "unknown voter",
        "empty",
        "duplicate",
        "reordered",
    ] {
        let mut changed = certificate.clone();
        // Both operations have the same vote fields but distinct wire types.
        macro_rules! mutate_votes {
            ($votes:expr) => {{
                let votes = &mut $votes;
                match mutation {
                    "129 votes" => {
                        let mut extra = votes[0].clone();
                        extra.validator_id = "unknown-extra".into();
                        votes.push(extra);
                    }
                    "unknown voter" => votes[0].validator_id = "unknown".into(),
                    "empty" => votes.clear(),
                    "duplicate" => votes[1] = votes[0].clone(),
                    _ => votes.reverse(),
                }
            }};
        }
        match &mut changed {
            FastPayCertificateV1::Transfer(value) => mutate_votes!(value.votes),
            FastPayCertificateV1::Unwrap(value) => mutate_votes!(value.votes),
        }
        if mutation == "129 votes" {
            assert!(changed.validate_commitment_shape().is_err());
            assert!(changed.canonical_bytes().is_err());
            let mut fence = ledger.fastpay_version_fences[0].clone();
            fence.certificate = Some(changed.clone());
            assert!(fence
                .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
                .is_err());
            fence
                .state_commitment_bytes()
                .expect("legacy V1 stays encodable");
        } else if mutation == "unknown voter" {
            changed
                .validate_commitment_shape()
                .expect("membership is checked at acceptance");
        }
        let mut applied = before.clone();
        let mut revealed = before.clone();
        if mutation == "reordered" {
            apply(&mut applied, &changed).expect("arrival order remains accepted");
            assert_eq!(
                ledger.fastpay_version_fences[0]
                    .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
                    .unwrap(),
                applied.fastpay_version_fences[0]
                    .state_commitment_bytes_for_version(FastPayRecoveryCommitmentVersion::V2)
                    .unwrap(),
            );
        } else {
            assert_eq!(
                apply(&mut applied, &changed),
                Err(OwnedTransferError::InvalidRecovery),
                "{mutation}"
            );
            assert_eq!(applied, before, "apply: {mutation}");
            assert_eq!(
                record_fastpay_recovery_reveal_v1(&mut revealed, changed, context, 111),
                Err(OwnedTransferError::InvalidRecovery),
                "{mutation}",
            );
            assert_eq!(revealed, before, "reveal: {mutation}");
        }
    }
}

#[test]
fn transfer_certificate_bounds_and_unknown_voters_reject_before_mutation() {
    assert_certificate_bound(false);
}

#[test]
fn unwrap_certificate_bounds_and_unknown_voters_reject_before_mutation() {
    assert_certificate_bound(true);
}

#[test]
fn v2_installation_rejects_historical_overbound_certificates_atomically() {
    use postfiat_types::*;
    let validators = recovery_validator_keys()
        .iter()
        .map(|(id, key)| {
            (
                id.clone(),
                postfiat_crypto_provider::bytes_to_hex(&key.public_key),
            )
        })
        .collect::<Vec<_>>();
    let mut old = FastPayRecoveryCommitteeV1::from_public_keys(
        domain().chain_id,
        domain().genesis_hash,
        3,
        7,
        90,
        110,
        validators.clone(),
    )
    .unwrap();
    old.schema = FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1.into();
    old.registry_root = old.computed_root().unwrap();
    let (mut certificate, _) =
        signed_certificate_for_domain("historical-overbound", old.certificate_domain());
    let next = FastPayRecoveryCommitteeV1::from_public_keys(
        old.chain_id.clone(),
        old.genesis_hash.clone(),
        3,
        8,
        111,
        140,
        validators,
    )
    .unwrap();
    for i in certificate.votes.len()..=MAX_FASTPAY_RECOVERY_VALIDATORS {
        let mut vote = certificate.votes[0].clone();
        vote.validator_id = format!("historical-unknown-{i:03}");
        certificate.votes.push(vote);
    }
    // Reproduce previously accepted retained state without passing new admission.
    let fence =
        transfer_confirmed_fence(&certificate, 100, FastPayFenceOriginV1::Consensusless).unwrap();
    let reveal = FastPayRecoveryRevealV1 {
        schema: FASTPAY_RECOVERY_REVEAL_SCHEMA_V1.into(),
        lock_id: certificate.order.recovery.lock_id.clone(),
        order_digest: fastpay_transfer_order_digest_v3(&certificate.order),
        certificate_digest: fastpay_transfer_certificate_digest_v3(&certificate).unwrap(),
        revealed_at_height: 111,
        certificate: FastPayCertificateV1::Transfer(certificate),
    };
    for retained_reveal in [false, true] {
        let mut ledger = LedgerState::empty();
        ledger.fastpay_recovery_policy = Some(policy());
        ledger.fastpay_recovery_committees.push(old.clone());
        if retained_reveal {
            ledger.fastpay_recovery_reveals.push(reveal.clone());
        } else {
            ledger.fastpay_version_fences.push(fence.clone());
        }
        let v1 = if retained_reveal {
            reveal.state_commitment_bytes()
        } else {
            fence.state_commitment_bytes()
        }
        .unwrap();
        let before = ledger.clone();
        let error = execute_fastpay_recovery_governance_update_v1(
            &mut ledger,
            &recovery_governance_update(policy(), next.clone()),
            100,
        )
        .expect_err("V2 cannot install over a 129-vote historical record");
        assert!(error.contains("validator bound"), "{error}");
        assert_eq!(ledger, before);
        let after = if retained_reveal {
            ledger.fastpay_recovery_reveals[0].state_commitment_bytes()
        } else {
            ledger.fastpay_version_fences[0].state_commitment_bytes()
        }
        .unwrap();
        assert_eq!(v1, after, "historical V1 bytes are never rewritten");
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn fresh_fastpay_orders_and_recovery_requests_follow_the_address_after_rotation() {
    use postfiat_crypto_provider::{bytes_to_hex, signature};
    use postfiat_types::{root_accounts::*, *};

    let old = signature::keygen_from_seed(EVERYDAY, &[101; 32]).unwrap();
    let replacement = signature::keygen_from_seed(EVERYDAY, &[102; 32]).unwrap();
    let owner = RootAddress([44; 32]).to_string();
    let old_hex = bytes_to_hex(&old.public_key);
    let mut account = Account::new(&owner, 100, Some(old_hex.clone()));
    account.root_authority = Some(RootAuthority {
        free_edit: true,
        protection_fees: 0,
        root_public_key_hex: "aa".repeat(64),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 1,
    });
    let mut ledger = LedgerState::new(vec![account]);
    crate::tests::initialize_appointment_index(&mut ledger);
    ledger.owned_objects.push(OwnedObject {
        id: "rotation-input".into(),
        version: 1,
        owner_address: Some(owner.clone()),
        owner_pubkey_hex: old_hex,
        value: 100,
        asset: "PFT".into(),
    });
    let mut rotated = ledger.clone();
    let account = rotated.account_mut(&owner).unwrap();
    account.public_key_hex = Some(bytes_to_hex(&replacement.public_key));
    account.root_authority.as_mut().unwrap().epoch = 2;
    rotated.everyday_key_owners.as_mut().unwrap().insert(
        everyday_key_fingerprint(&replacement.public_key),
        KeyAppointment {
            owner: owner.clone(),
            epoch: 2,
        },
    );
    let (template, _) = signed_certificate("rotation-input");
    let domain = &template.order.domain;
    let policy = policy();
    let context = FastPayRecoveryVerificationContext {
        validator_public_keys: &[],
        expected_domain: domain,
        committee_epoch: 7,
        policy: &policy,
        quorum: 3,
    };
    for (key, epoch) in [(&old, 1), (&replacement, 2)] {
        let public = bytes_to_hex(&key.public_key);
        let sign = |domain: &[u8], bytes: &[u8]| {
            bytes_to_hex(
                &signature::sign(
                    EVERYDAY,
                    &key.private_key,
                    &everyday_lane_context(domain, epoch),
                    bytes,
                )
                .unwrap(),
            )
        };
        let mut transfer = template.order.clone();
        transfer.outputs = vec![OwnedOutputSpec {
            owner_pubkey_hex: public.clone(),
            value: 99,
            asset: "PFT".into(),
        }];
        transfer.recovery.lock_id = fastpay_transfer_lock_id_v1(&transfer);
        let mut unwrap = OwnedUnwrapOrderV3 {
            domain: domain.clone(),
            recovery: transfer.recovery.clone(),
            inputs: transfer.inputs.clone(),
            to_address: owner.clone(),
            amount: 99,
            asset: "PFT".into(),
            fee: 1,
            nonce: transfer.nonce,
            memos: vec![],
        };
        unwrap.recovery.lock_id = fastpay_unwrap_lock_id_v1(&unwrap);
        for signed in [
            FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
                owner_signature_hex: sign(
                    OWNED_TRANSFER_CONTEXT_V3,
                    &owned_transfer_v3_signing_bytes(&transfer),
                ),
                owner_pubkey_hex: public.clone(),
                order: transfer,
            }),
            FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                owner_signature_hex: sign(
                    OWNED_UNWRAP_CONTEXT_V3,
                    &owned_unwrap_v3_signing_bytes(&unwrap),
                ),
                owner_pubkey_hex: public.clone(),
                order: unwrap,
            }),
        ] {
            let at = signed.recovery().valid_from_height;
            let expired = signed.recovery().expires_at_height + 1;
            let closes = signed.recovery().recovery_closes_at_height;
            let request = FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: closes,
                signed_order: signed.clone(),
                cancel_attestations: vec![],
            };
            for (state, active) in [(&ledger, epoch == 1), (&rotated, epoch == 2)] {
                let admission = match &signed {
                    FastPaySignedOrderV1::Transfer(v) => {
                        validate_owned_transfer_v3_admission(state, v, domain, 7, &policy, at)
                    }
                    FastPaySignedOrderV1::Unwrap(v) => {
                        validate_owned_unwrap_v3_admission(state, v, domain, 7, &policy, at)
                    }
                };
                let cancel = validate_fastpay_cancel_attestation_request_v1(
                    state, &signed, domain, 7, &policy, expired,
                );
                if active {
                    admission.unwrap();
                    cancel.unwrap();
                    execute_fastpay_recovery_decision_v1(
                        &mut state.clone(),
                        &request,
                        context,
                        closes,
                    )
                    .unwrap();
                } else {
                    assert_eq!(admission, Err(OwnedTransferError::OwnerAuthFailed));
                    assert_eq!(cancel, Err(OwnedTransferError::OwnerAuthFailed));
                    for decide in [
                        execute_fastpay_recovery_decision_v1,
                        execute_fastpay_recovery_decision_v2,
                    ] {
                        let mut copy = state.clone();
                        assert_eq!(
                            decide(&mut copy, &request, context, closes),
                            Err(OwnedTransferError::OwnerAuthFailed)
                        );
                        assert_eq!(&copy, state);
                    }
                }
            }
        }
    }
}
