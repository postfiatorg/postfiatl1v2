fn certificate_at_bound(
    unwrap: bool,
) -> (postfiat_types::FastPayCertificateV1, Vec<(String, String)>) {
    use postfiat_crypto_provider::{bytes_to_hex, ml_dsa_65_keygen_from_seed};
    use postfiat_types::*;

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
    // New text committees stop at the launch cap. Historical certificates
    // still exercise the full 128-vote decoder and execution boundary.
    let register = |keys| FastPayRecoveryCommitteeV1::from_public_keys(
        "fastpay-bound-test".into(),
        "11".repeat(48),
        3,
        7,
        90,
        110,
        keys,
    );
    register(public_keys[..FASTPAY_LAUNCH_COMMITTEE_CAP].to_vec()).unwrap();
    for count in [FASTPAY_LAUNCH_COMMITTEE_CAP + 1, public_keys.len()] {
        assert_eq!(
            register(public_keys[..count].to_vec()).unwrap_err(),
            "FastPay text quorum exceeds launch cap"
        );
    }
    // V2 registry root of the deterministic roster above at 117110071.
    let domain = OwnedCertificateDomain {
        schema: OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.into(),
        chain_id: "fastpay-bound-test".into(),
        genesis_hash: "11".repeat(48),
        protocol_version: 3,
        registry_id: "815244a0a64d8f5959bc09ea9658ad7ee7facd0a855552146124bb64221032176648a6c4dc9ac5712b7278180045a8fe".into(),
    };
    (signed_v3_certificate(unwrap, domain, &validators), public_keys)
}

fn signed_v3_certificate(
    unwrap: bool,
    domain: postfiat_types::OwnedCertificateDomain,
    validators: &[(String, postfiat_crypto_provider::MlDsa65KeyPair)],
) -> postfiat_types::FastPayCertificateV1 {
    use postfiat_crypto_provider::{
        bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
    };
    use postfiat_types::*;

    let owner = ml_dsa_65_keygen_from_seed(&[200; 32]);
    let owner_pubkey_hex = bytes_to_hex(&owner.public_key);
    let recovery = FastPayOrderRecoveryV1 {
        owner_key_epoch: None,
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
    if unwrap {
        let mut order = OwnedUnwrapOrderV3 {
            domain,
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
            domain,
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
    }
}

#[test]
fn fastpay_strict_votes_activation_boundary() {
    use postfiat_types::{FastPayCertificateV1, FastPayProfileRules};

    let validators = recovery_validator_keys();
    let keys = validators
        .iter()
        .map(|(id, key)| (id.clone(), postfiat_crypto_provider::bytes_to_hex(&key.public_key)))
        .collect::<Vec<_>>();
    let domain = domain();
    let policy = policy();
    let h = 105;
    let unset = AssetExecutionCompatibility::strict();
    let scheduled = unset.with_fastpay_strict_votes_v1_activation_height(Some(h));
    for unwrap in [false, true] {
        let mut cert = signed_v3_certificate(unwrap, domain.clone(), &validators);
        // Well-formed signature from the wrong voter, after three valid votes.
        match &mut cert {
            FastPayCertificateV1::Transfer(c) => c.votes[3].signature_hex = c.votes[0].signature_hex.clone(),
            FastPayCertificateV1::Unwrap(c) => c.votes[3].signature_hex = c.votes[0].signature_hex.clone(),
        }
        for profile_rules in [FastPayProfileRules::LEGACY, FastPayProfileRules::COMPACT] {
            let verify = |rules: AssetExecutionCompatibility, height| {
                let context = FastPayRecoveryVerificationContext {
                    validator_public_keys: &keys,
                    expected_domain: &domain,
                    committee_epoch: 7,
                    policy: &policy,
                    quorum: 3,
                    strict_votes: rules.fastpay_strict_votes_v1_active_at(height),
                    profile_rules,
                };
                match &cert {
                    FastPayCertificateV1::Transfer(c) => verify_owned_transfer_certificate_v3_with_owner_profile(
                        c, context, height, OwnedAccountAuthority::Legacy,
                    ),
                    FastPayCertificateV1::Unwrap(c) => verify_owned_unwrap_certificate_v3_with_owner_profile(
                        c, context, height, OwnedAccountAuthority::Legacy,
                    ),
                }
            };
            assert_eq!(verify(unset, h), Ok(3));
            assert_eq!(verify(scheduled, h - 1), Ok(3));
            for height in [h, h + 1] {
                assert_eq!(verify(scheduled, height), Err(OwnedTransferError::InvalidRecovery));
            }
        }
    }
}

#[test]
fn fastpay_strict_votes_check_lengths_and_hex_even_after_quorum() {
    use postfiat_crypto_provider::SignatureScheme;
    let (cert, keys) = signed_certificate("bad-vote");
    let bytes = owned_transfer_v3_signing_bytes(&cert.order);
    let mut votes = cert.votes.into_iter().map(|v| (v.validator_id, v.signature_hex)).collect::<Vec<_>>();
    let check = |keys: &[(String, String)], votes: &[(String, String)]| {
        let verify = |strict| verify_fastpay_votes_v3(
            strict, SignatureScheme::MlDsa65, &bytes, OWNED_TRANSFER_CONTEXT_V3, keys, votes,
        );
        assert_eq!(verify(false), Ok(3));
        assert_eq!(verify(true), Err(OwnedTransferError::InvalidRecovery));
    };
    let mut pks = keys.clone();
    let sig = votes[3].1.clone();
    let invalid = |s: &str| [s[2..].to_owned(), format!("{s}00"), format!("zz{}", &s[2..])];
    for bad in invalid(&keys[3].1) {
        pks[3].1 = bad;
        check(&pks, &votes);
    }
    for bad in invalid(&sig) {
        votes[3].1 = bad;
        check(&keys, &votes);
    }
}

#[test]
fn fastpay_strict_votes_confirm_uses_reveal_height_but_redeem_uses_block_height() {
    use crate::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility as execute;
    use postfiat_types::*;

    let (mut cert, keys) = signed_certificate("cross-height");
    cert.votes[3].signature_hex = cert.votes[0].signature_hex.clone();
    let mut parent = ledger_with_input(&cert);
    parent.fastpay_recovery_committees.push(
        FastPayRecoveryCommitteeV1::from_public_keys(
            domain().chain_id, domain().genesis_hash, 3, 7, 90, 110, keys,
        ).unwrap(),
    );
    let h = cert.order.recovery.recovery_closes_at_height - 1;
    let decision = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: recovery_request(&cert, h + 1),
        },
    };
    let reveal = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(cert),
        },
    };
    for v2 in [None, Some(1)] {
        let rules = AssetExecutionCompatibility::strict()
            .with_fastpay_recovery_v2_activation_height(v2)
            .with_fastpay_strict_votes_v1_activation_height(Some(h));
        let mut ledger = parent.clone();
        let rejected = execute(&mut ledger, &reveal, h, rules);
        assert!(!rejected.accepted, "{rejected:?}");
        assert_eq!(ledger, parent);
        let recorded = execute(&mut ledger, &reveal, h - 1, rules);
        assert!(recorded.accepted, "{recorded:?}");
        assert_eq!(ledger.fastpay_recovery_reveals[0].revealed_at_height, h - 1);
        // A stored body claiming admission at activation must be rechecked strictly.
        let mut late = ledger.clone();
        late.fastpay_recovery_reveals[0].revealed_at_height = h;
        let rejected = execute(&mut late, &decision, h + 1, rules);
        assert!(rejected.message.contains("InvalidRecovery"), "{rejected:?}");

        let redemption = rules.with_fastpay_redemption_v1_activation_height(Some(h));
        let rejected = execute(&mut ledger, &reveal, h + 1, redemption);
        assert!(rejected.message.contains("InvalidRecovery"), "{rejected:?}");
        let historical = redemption.with_fastpay_strict_votes_v1_activation_height(None);
        let redeemed = execute(&mut ledger.clone(), &reveal, h + 1, historical);
        assert!(redeemed.accepted, "{redeemed:?}");
        let confirmed = execute(&mut ledger, &decision, h + 1, rules);
        assert_eq!(confirmed.code, "fastpay_recovery_confirmed", "{confirmed:?}");
    }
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
        strict_votes: false,
        profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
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
    let owner = RootAddress::derive(ChainHash::Sha3_384, &[0xaa; 64]).to_string();
    let old_hex = bytes_to_hex(&old.public_key);
    let mut account = Account::new(&owner, 100, Some(old_hex.clone()));
    account.root_authority = Some(RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        epochs: Vec::new(),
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
    let auth = account.root_authority.as_mut().unwrap();
    auth.epoch = 2;
    auth.epochs[0].superseded_at_height = Some(100);
    auth.epochs.push(EverydayEpoch {
        rotated_root: None,
        epoch: 2,
        public_key_hex: bytes_to_hex(&replacement.public_key),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        guard: false,
        active_from_height: 100,
        superseded_at_height: None,
    });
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
        strict_votes: false,
        profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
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
        transfer.recovery.owner_key_epoch = Some(epoch);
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
                    state, &signed, domain, 7, &policy, expired, postfiat_types::FastPayProfileRules::LEGACY,
                );
                if active {
                    admission.unwrap();
                    cancel.unwrap();
                    for decide in [execute_fastpay_recovery_decision_v1, execute_fastpay_recovery_decision_v2] {
                        let mut copy = state.clone();
                        assert!(decide(&mut copy, &request, context, closes).is_err());
                        assert_eq!(&copy, state);
                    }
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

#[cfg(feature = "new-devnet-accounts")]
mod certified_epoch_tests {
    use super::*;
    use postfiat_crypto_provider::{
        bytes_to_hex, signature,
    };
    use postfiat_types::{root_accounts::*, *};

    fn exercise(path: &str) {
        let old = signature::keygen_from_seed(EVERYDAY, &[31; 32]).unwrap();
        let next = signature::keygen_from_seed(EVERYDAY, &[32; 32]).unwrap();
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
        let keys = (0..6)
            .map(|i| (format!("member-{i}"), signature::keygen_from_seed(validator_profile::ACTIVE, &[i; 32]).unwrap()))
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
        let policy = policy();
        let ctx = FastPayRecoveryVerificationContext {
            validator_public_keys: &pks,
            expected_domain: &domain,
            committee_epoch: 7,
            policy: &policy,
            quorum: committee.quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        assert_eq!(committee.quorum, 5);
        let mut order = OwnedUnwrapOrderV3 {
            domain: domain.clone(),
            recovery: signed_certificate("payment").0.order.recovery,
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
        order.recovery.owner_key_epoch = Some(1);
        if path == "transfer" {
            let receiver = signature::keygen_from_seed(EVERYDAY, &[33; 32]).unwrap();
            let receiver_next = signature::keygen_from_seed(EVERYDAY, &[34; 32]).unwrap();
            let receiver_hex = bytes_to_hex(&receiver.public_key);
            let mut receiver_account = account(
                1,
                &receiver_hex,
                vec![key(false, 1, &receiver_hex, 90, None)],
            );
            receiver_account.address.clone_from(&recipient);
            receiver_account.root_authority.as_mut().unwrap().root_public_key_hex = "13".repeat(64);
            ledger.accounts.push(receiver_account);
            crate::tests::initialize_appointment_index(&mut ledger);
            let mut transfer = OwnedTransferOrderV3 {
                domain: domain.clone(),
                recovery: order.recovery,
                inputs: order.inputs,
                outputs: vec![OwnedOutputSpec {
                    owner_pubkey_hex: receiver_hex.clone(),
                    asset: "PFT".into(),
                    value: 99,
                }],
                fee: 1,
                nonce: 2,
                memos: vec![],
            };
            transfer.recovery.lock_id = fastpay_transfer_lock_id_v1(&transfer);
            let bytes = owned_transfer_v3_signing_bytes(&transfer);
            let signed = SignedOwnedTransferOrderV3 {
                owner_pubkey_hex: public.clone(),
                order: transfer.clone(),
                owner_signature_hex: bytes_to_hex(
                    &signature::sign(
                        EVERYDAY,
                        &old.private_key,
                        &everyday_lane_context(OWNED_TRANSFER_CONTEXT_V3, 1),
                        &bytes,
                    )
                    .unwrap(),
                ),
            };
            validate_owned_transfer_v3_admission(&ledger, &signed, &domain, 7, &policy, 100)
                .unwrap();
            let votes = keys
                .iter()
                .take(committee.quorum)
                .map(|(id, k)| OwnedTransferVote {
                    validator_id: id.clone(),
                    signature_hex: bytes_to_hex(
                        &signature::sign(
                            validator_profile::ACTIVE,
                            &k.private_key,
                            OWNED_TRANSFER_CONTEXT_V3,
                            &bytes,
                        )
                        .unwrap(),
                    ),
                })
                .collect();
            let cert = OwnedTransferCertificateV3 {
                order: transfer,
                owner_pubkey_hex: public.clone(),
                owner_signature_hex: signed.owner_signature_hex.clone(),
                votes,
            };
            for (address, previous, replacement) in [
                (&owner, &public, &next),
                (&recipient, &receiver_hex, &receiver_next),
            ] {
                let hex = bytes_to_hex(&replacement.public_key);
                let mut rotated = account(
                    2,
                    &hex,
                    vec![
                        key(false, 1, previous, 90, Some(101)),
                        key(false, 2, &hex, 101, None),
                    ],
                );
                rotated.address.clone_from(address);
                *ledger.account_mut(address).unwrap() = rotated;
                ledger.everyday_key_owners.as_mut().unwrap().insert(
                    everyday_key_fingerprint(&replacement.public_key),
                    KeyAppointment {
                        owner: address.clone(),
                        epoch: 2,
                    },
                );
            }
            // The recipient's offline verifier reads the sender's finalized account history.
            verify_owned_transfer_certificate_v3_with_owner_profile(
                &cert,
                ctx,
                101,
                OwnedAccountAuthority::Appointed(ledger.account(&owner)),
            )
            .unwrap();
            let check_recipient = |ledger: &LedgerState| {
                assert_eq!(ledger.owned_objects.len(), 1);
                let coin = &ledger.owned_objects[0];
                assert_eq!(coin.value, 99);
                assert_eq!(coin.owner_address.as_deref(), Some(recipient.as_str()));
                assert_eq!(
                    current_owned_key(ledger, coin),
                    Some(bytes_to_hex(&receiver_next.public_key).as_str())
                );
            };
            let mut direct = ledger.clone();
            apply_owned_transfer_certificate_v3(&mut direct, &cert, ctx, 101).unwrap();
            check_recipient(&direct);
            record_fastpay_recovery_reveal_v2(
                &mut ledger,
                FastPayCertificateV1::Transfer(cert),
                ctx,
                111,
            )
            .unwrap();
            let request = FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: 120,
                signed_order: FastPaySignedOrderV1::Transfer(signed),
                cancel_attestations: vec![],
            };
            execute_fastpay_recovery_decision_v2(&mut ledger, &request, ctx, 120).unwrap();
            check_recipient(&ledger);
            return;
        }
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
            .take(committee.quorum)
            .map(|(id, k)| {
                validate_owned_unwrap_v3_admission(&ledger, &signed, &domain, 7, &policy, 100)
                    .unwrap();
                OwnedUnwrapVote {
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
                }
            })
            .collect();
        let cert = OwnedUnwrapCertificateV3 {
            order,
            owner_pubkey_hex: public.clone(),
            owner_signature_hex: signed.owner_signature_hex.clone(),
            votes,
        };
        let mut revealed_before_rotation = ledger.clone();
        if path == "next-block-suites" {
            let mut scheduled = policy.clone();
            scheduled.retired_schemes.insert(EVERYDAY.algorithm_id().into(), 103);
            let with_schedule = FastPayRecoveryVerificationContext {policy: &scheduled, ..ctx};
            for (tip, allowed) in [(101, true), (102, false), (103, false)] {
                let result = verify_owned_unwrap_certificate_v3_with_owner_profile(
                    &cert, with_schedule, tip, OwnedAccountAuthority::Appointed(ledger.account(&owner)),
                );
                assert_eq!(result.is_ok(), allowed, "offline verifier at {tip}: {result:?}");
            }
            return;
        }
        if path == "cancel-suites" {
            let mut scheduled = policy.clone();
            scheduled.retired_schemes.insert(EVERYDAY.algorithm_id().into(), 113);
            let cancel = FastPaySignedOrderV1::Unwrap(signed.clone());
            for (tip, allowed) in [(111, true), (112, false), (113, false)] {
                let result = validate_fastpay_cancel_attestation_request_v1(&ledger, &cancel, &domain, 7, &scheduled, tip, postfiat_types::FastPayProfileRules::LEGACY);
                assert_eq!(result.is_ok(), allowed, "cancel attestation at {tip}: {result:?}");
            }
            return;
        }
        if path == "recovery" {
            record_fastpay_recovery_reveal_v1(&mut revealed_before_rotation,
                FastPayCertificateV1::Unwrap(cert.clone()), ctx, 111).unwrap();
        }
        let guard = path == "guard";
        let new_hex = if guard {
            public.clone()
        } else {
            bytes_to_hex(&next.public_key)
        };
        let change = if path == "strict" { 100 } else { 101 };
        *ledger.account_mut(&owner).unwrap() = account(
            2u64,
            &new_hex,
            vec![
                key(false, 1, &public, 90, Some(change)),
                key(guard, 2, &new_hex, change, None),
            ],
        );
        ledger.everyday_key_owners.as_mut().unwrap().insert(
            everyday_key_fingerprint(if guard {
                &old.public_key
            } else {
                &next.public_key
            }),
            KeyAppointment {
                owner: owner.clone(),
                epoch: 2,
            },
        );
        let request = FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 120,
            signed_order: FastPaySignedOrderV1::Unwrap(signed.clone()),
            cancel_attestations: vec![],
        };
        assert!(
            validate_owned_unwrap_v3_admission(&ledger, &signed, &domain, 7, &policy, 101).is_err()
        );
        assert!(validate_fastpay_cancel_attestation_request_v1(
            &ledger,
            &request.signed_order,
            &domain,
            7,
            &policy,
            111,
            postfiat_types::FastPayProfileRules::LEGACY,
        )
        .is_err());
        for decide in [
            execute_fastpay_recovery_decision_v1,
            execute_fastpay_recovery_decision_v2,
        ] {
            assert!(decide(&mut ledger.clone(), &request, ctx, 120).is_err());
        }
        let wrapped = FastPayCertificateV1::Unwrap(cert.clone());
        ledger.fastpay_recovery_committees.push(committee.clone());
        ledger.fastpay_recovery_policy = Some(policy.clone());
        if path == "stalled" {
            // An uncertified order on a separate input can still be cancelled.
            let mut stalled = cert.order.clone();
            let mut coin = ledger.owned_objects[0].clone();
            coin.id = "stalled".into();
            stalled.inputs[0].id.clone_from(&coin.id);
            ledger.owned_objects.push(coin);
            stalled.recovery.lock_id = fastpay_unwrap_lock_id_v1(&stalled);
            let witness = SignedOwnedUnwrapOrderV3 {
                owner_pubkey_hex: bytes_to_hex(&next.public_key),
                owner_signature_hex: bytes_to_hex(&signature::sign(EVERYDAY, &next.private_key,
                    &everyday_lane_context(OWNED_UNWRAP_CONTEXT_V3, 2),
                    &owned_unwrap_v3_signing_bytes(&stalled)).unwrap()),
                order: stalled,
            };
            let mut cancel = FastPayRecoveryDecisionRequestV1 {
                submitted_at_height: 200, signed_order: FastPaySignedOrderV1::Unwrap(witness), ..request
            };
            validate_fastpay_cancel_attestation_request_v1(&ledger, &cancel.signed_order, &domain, 7, &policy, 200, postfiat_types::FastPayProfileRules::LEGACY).unwrap();
            for (id, validator) in keys.iter().take(committee.quorum) {
                let mut attestation = FastPayCancelAttestationV1 {
                    schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(), domain: domain.clone(),
                    committee_epoch: 7, lock_id: cancel.signed_order.recovery().lock_id.clone(),
                    inputs: cancel.signed_order.inputs().to_vec(), validator_id: id.clone(), signature_hex: String::new(),
                };
                attestation.signature_hex = bytes_to_hex(&signature::sign(validator_profile::ACTIVE, &validator.private_key,
                    FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1, &attestation.signing_bytes().unwrap()).unwrap());
                cancel.cancel_attestations.push(attestation);
            }
            for decide in [execute_fastpay_recovery_decision_v1, execute_fastpay_recovery_decision_v2] {
                let mut copy = ledger.clone();
                let fence = decide(&mut copy, &cancel, ctx, 200).unwrap();
                assert_eq!(fence.decision, FastPayRecoveryDecisionV1::Cancelled);
                assert_eq!(copy.owned_objects.iter().find(|o| o.id == "stalled").unwrap().version, 2);
                assert_eq!(copy.owned_objects.iter().find(|o| o.id == "payment").unwrap().version, 1);
            }
            return;
        }
        if path == "retirement" {
            for stop in [103, 120] {
                let mut scheduled = ledger.clone();
                let mut new_policy = policy.clone();
                new_policy
                    .retired_schemes
                    .insert(EVERYDAY.algorithm_id().into(), stop);
                let update = recovery_governance_update(new_policy.clone(), committee.clone());
                assert_eq!(
                    execute_fastpay_recovery_governance_update_v1(&mut scheduled, &update, 101),
                    Ok(FastPayRecoveryGovernanceOutcomeV1::RetirementScheduled)
                );
                let cutoff = FastPayRecoveryVerificationContext {
                    policy: &new_policy,
                    ..ctx
                };
                if stop == 103 {
                    for (tip, allowed) in [(stop - 2, true), (stop - 1, false), (stop, false)] {
                        let vote = validate_owned_unwrap_v3_admission(
                            &revealed_before_rotation, &signed, &domain, 7, &new_policy, tip,
                        );
                        assert_eq!(vote.is_ok(), allowed, "settlement window boundary at {tip}");
                        let applied = apply_owned_unwrap_certificate_v3(
                            &mut scheduled.clone(), &cert, cutoff, tip,
                        );
                        assert_eq!(applied.is_ok(), allowed, "settlement window boundary at {tip}");
                    }
                    assert!(check_fastpay_anchor_height(&scheduled, &wrapped, stop - 1).is_ok());
                    assert!(check_fastpay_anchor_height(&scheduled, &wrapped, stop).is_err());
                    assert!(record_fastpay_recovery_reveal_v2(
                        &mut scheduled.clone(),
                        wrapped.clone(),
                        cutoff,
                        111
                    )
                    .is_err());
                } else {
                    record_fastpay_recovery_reveal_v2(&mut scheduled, wrapped.clone(), cutoff, 111)
                        .unwrap();
                    execute_fastpay_recovery_decision_v2(&mut scheduled, &request, cutoff, stop)
                        .unwrap();
                    assert_eq!(scheduled.account(&recipient).unwrap().balance, 98);
                }
                let undo = recovery_governance_update(policy.clone(), committee.clone());
                assert!(
                    execute_fastpay_recovery_governance_update_v1(&mut scheduled, &undo, 102)
                        .is_err()
                );
            }
            return;
        }
        if path == "direct" {
            assert!(check_fastpay_anchor_height(&ledger, &wrapped, 100).is_err());
            assert!(check_fastpay_anchor_height(&ledger, &wrapped, 101).is_ok());
            assert!(check_fastpay_anchor_height(&ledger, &wrapped, 111).is_ok());
            assert!(check_fastpay_anchor_height(&ledger, &wrapped, 112).is_err());
            assert!(record_fastpay_recovery_reveal_v2(
                &mut ledger.clone(),
                wrapped.clone(),
                ctx,
                110
            )
            .is_err());
            assert!(record_fastpay_recovery_reveal_v2(
                &mut ledger.clone(),
                wrapped.clone(),
                ctx,
                120
            )
            .is_err());
        }
        match path {
            "recovery" => {
                for v2 in [false, true] {
                    let reveal = if v2 { record_fastpay_recovery_reveal_v2 } else { record_fastpay_recovery_reveal_v1 };
                    let decide = if v2 { execute_fastpay_recovery_decision_v2 } else { execute_fastpay_recovery_decision_v1 };
                    let mut after = ledger.clone();
                    reveal(&mut after, wrapped.clone(), ctx, 111).unwrap();
                    decide(&mut after, &request, ctx, 120).unwrap();
                    assert_eq!(after.account(&recipient).unwrap().balance, 98);
                    let mut before = ledger.clone();
                    let authority = before.account_mut(&owner).unwrap().root_authority.as_mut().unwrap();
                    authority.epochs[0].superseded_at_height = Some(112);
                    authority.epochs[1].active_from_height = 112;
                    before.fastpay_recovery_reveals.clone_from(&revealed_before_rotation.fastpay_recovery_reveals);
                    decide(&mut before, &request, ctx, 120).unwrap();
                    assert_eq!(before.account(&recipient).unwrap().balance, 98);
                }
                return;
            }
            "strict" => {
                assert!(apply_owned_unwrap_certificate_v3(&mut ledger, &cert, ctx, 101).is_err());
                return;
            }
            _ => {
                apply_owned_unwrap_certificate_v3(&mut ledger, &cert, ctx, 101).unwrap();
            }
        }
        assert_eq!(ledger.account(&recipient).unwrap().balance, 98);
        assert_eq!(
            current_owned_key(&ledger, &ledger.owned_objects[0]),
            Some(new_hex.as_str())
        );
    }
    #[test]
    fn certified_epoch_reserves_capacity_once_per_obligation() {
        let mut ledger = LedgerState::empty();
        ledger.everyday_key_owners = Some(Default::default());
        let locks: Vec<_> = (0..MAX_FASTPAY_VERSION_FENCES)
            .map(|id| id.to_string())
            .collect();
        let reservations = || locks.iter().flat_map(|id| [id.as_str(), id.as_str()]);
        ensure_fastpay_obligation_capacity(&ledger, &locks[0], reservations()).unwrap();
        assert_eq!(
            ensure_fastpay_obligation_capacity(&ledger, "another", reservations()),
            Err(OwnedTransferError::ResourceLimitExceeded)
        );
    }

    #[test]
    fn new_lock_capacity_matches_the_obligation_capacity() {
        for everyday in [false, true] {
            let mut ledger = LedgerState::empty();
            if everyday {
                ledger.everyday_key_owners = Some(Default::default());
            }
            let fence = |lock_id: String| FastPayVersionFenceV1 {
                schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
                operation: FastPayOperationKindV1::Transfer,
                origin: FastPayFenceOriginV1::OrderedRecovery,
                committee_epoch: 1,
                registry_root: "11".repeat(48),
                lock_id,
                inputs: vec![],
                decision: FastPayRecoveryDecisionV1::Cancelled,
                certificate: None,
                decided_at_height: 1,
                next_versions: vec![],
            };
            ledger.fastpay_version_fences =
                (0..MAX_FASTPAY_VERSION_FENCES - 1).map(|id| fence(id.to_string())).collect();
            assert_eq!(ensure_fastpay_new_lock_capacity(&ledger), Ok(()));
            ledger.fastpay_version_fences.push(fence("last".into()));
            assert_eq!(
                ensure_fastpay_new_lock_capacity(&ledger),
                Err(OwnedTransferError::ResourceLimitExceeded)
            );
            assert_eq!(
                ensure_fastpay_obligation_capacity(&ledger, "new", std::iter::empty()),
                Err(OwnedTransferError::ResourceLimitExceeded)
            );
        }
    }

    #[test]
    fn certified_epoch_transfer_follows_both_rotated_accounts() {
        exercise("transfer");
    }
    #[test]
    fn offline_verifier_next_block_suite_boundary() {
        exercise("next-block-suites");
    }
    #[test]
    fn cancel_attestation_next_block_suite_boundary() {
        exercise("cancel-suites");
    }
    #[test]
    fn certified_epoch_suite_retirement() {
        exercise("retirement");
    }
    #[test]
    fn certified_epoch_direct() {
        exercise("direct");
    }
    #[test]
    fn certified_epoch_recovery() {
        exercise("recovery");
    }
    #[test]
    fn certified_epoch_stalled_order_recovers_with_committee_attestations() {
        exercise("stalled");
    }
    #[test]
    fn certified_epoch_guard() {
        exercise("guard");
    }
    #[test]
    fn certified_epoch_strict_cutoff() {
        exercise("strict");
    }
}
