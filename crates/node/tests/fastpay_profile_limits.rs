#![cfg(feature = "new-devnet-accounts")]

#[path = "common/fastpay_root_fixture.rs"]
mod fastpay_root_fixture;
use fastpay_root_fixture::*;
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature};
use postfiat_execution::{
    execute_fastpay_recovery_decision_v2, genesis_hash, owned_transfer_v3_signing_bytes,
    record_fastpay_recovery_reveal_v2, FastPayRecoveryVerificationContext, OwnedTransferError,
    OWNED_TRANSFER_CONTEXT_V3,
};
use postfiat_node::{fastpay_rpc_v2::*, NodeOptions};
use postfiat_rpc_sdk::root_accounts::{sign_control, EverydayBackup, Operation, RootBackup};
use postfiat_storage::NodeStore;
use postfiat_types::{
    root_accounts::{ChainHash, EVERYDAY},
    *,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn unique_root() -> PathBuf {
    std::env::temp_dir().join(format!(
        "postfiat-profile-limits-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn root_fastpay_admission_install_and_committee_ceiling() {
    use postfiat_types::validator_profile::*;
    let mut genesis = Genesis::new_with_validator_count("launch-cap", 16);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (council, _) = registrations::register(&mut genesis).unwrap();
    let profile = genesis.validator_profile.as_ref().unwrap();
    let hash = genesis_hash(&genesis);
    let e = profile.epoch_at(&[], 1).unwrap();
    let (v, emergency, link) = (
        signature::keygen(ACTIVE).unwrap(),
        signature::keygen(EMERGENCY).unwrap(),
        signature::keygen(EMERGENCY).unwrap(),
    );
    let proof = |k: &signature::SignatureKeyPair, context: &[u8], message: &[u8]| {
        bytes_to_hex(&signature::sign(k.scheme, &k.private_key, context, message).unwrap())
    };
    let mut admission = ValidatorChange {
        nonce: 1,
        first_effective: 2,
        previous_roster: bytes_to_hex(&e.digest(ChainHash::Sha3_384).unwrap()),
        change: Change::Admit {
            binding: Box::new(ValidatorBinding {
                validator_id: "validator-16".into(),
                vote_key: bytes_to_hex(&v.public_key),
                emergency_key: bytes_to_hex(&emergency.public_key),
                link_key: bytes_to_hex(&link.public_key),
            }),
            vote_proof: None,
            emergency_proof: String::new(),
            link_proof: String::new(),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    let body = admission.signing_body(&hash).unwrap();
    if let Change::Admit {
        vote_proof,
        emergency_proof,
        link_proof,
        ..
    } = &mut admission.change
    {
        let pop = |key, slot| {
            proof(
                key,
                REGISTRATION_CONTEXT,
                &[body.as_slice(), &[slot]].concat(),
            )
        };
        *vote_proof = Some(pop(&v, 0));
        *emergency_proof = pop(&emergency, 2);
        *link_proof = pop(&link, 3);
    }
    admission.governance.push(Approval {
        position: 0,
        signature: proof(
            &council,
            GOVERNANCE_CONTEXT,
            &admission.approval_message(&hash, "council-0").unwrap(),
        ),
    });
    profile
        .verify_catch_up_admission(
            &hash,
            &admission,
            "validator-16",
            &bytes_to_hex(&link.public_key),
        )
        .unwrap();
    assert!(admission
        .check(&genesis, &hash, &[], 1)
        .unwrap_err()
        .contains("cap of 16"));
    let mut roster: Vec<_> = e
        .members
        .into_iter()
        .map(|m| (m.validator_id, m.vote_key))
        .collect();
    roster.push(("validator-16".into(), bytes_to_hex(&v.public_key)));
    let build = |keys| {
        FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
            genesis.chain_id.clone(),
            hash.clone(),
            genesis.protocol_version,
            1,
            2,
            50,
            keys,
            ACTIVE,
        )
    };
    let committee = build(roster.clone()).unwrap();
    let mut ids: Vec<_> = roster.iter().map(|r| r.0.clone()).collect();
    ids.sort();
    let payload = FastPayRecoveryGovernancePayloadV1 {
        policy: FastPayRecoveryPolicyV1 {
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 2,
            max_validity_blocks: 10,
            max_recovery_blocks: 10,
            retired_schemes: Default::default(),
        },
        committee,
    };
    let mut batch = postfiat_node::unsigned_fastpay_recovery_governance_batch(
        &genesis,
        payload,
        ids.clone(),
        ids,
        0,
    )
    .unwrap();
    let mut approval = GovernanceBatchApproval {
        nonce: 1,
        inclusion_height: 1,
        signatures: vec![],
    };
    let message = approval
        .signing_message(&genesis, &hash, &batch, "council-0")
        .unwrap();
    approval.signatures.push(Approval {
        position: 0,
        signature: proof(&council, GOVERNANCE_CONTEXT, &message),
    });
    batch.profile_approval = Some(approval);
    verify_batch_approval(&genesis, &hash, &GovernanceState::new(16), &batch, 1).unwrap();
    let mut ledger = LedgerState::new(vec![]);
    ledger.everyday_key_owners = Some(Default::default());
    assert!(
        postfiat_execution::execute_fastpay_recovery_governance_update_v1(
            &mut ledger,
            &batch.fastpay_recovery_bootstraps[0],
            1
        )
        .unwrap_err()
        .contains("cap of 16")
    );
    assert!(ledger.fastpay_recovery_committees.is_empty());
    for i in 17..23 {
        let key = signature::keygen(ACTIVE).unwrap();
        roster.push((format!("validator-{i}"), bytes_to_hex(&key.public_key)));
    }
    assert_eq!(build(roster[..22].to_vec()).unwrap().validators.len(), 22);
    assert!(build(roster).unwrap_err().contains("committee size"));
}

fn registered_members(dir: &Path) -> Vec<(String, signature::SignatureKeyPair)> {
    let keys: postfiat_node::ValidatorKeyFile =
        serde_json::from_slice(&fs::read(dir.join(postfiat_node::VALIDATOR_KEYS_FILE)).unwrap())
            .unwrap();
    keys.validators
        .into_iter()
        .map(|v| {
            (
                v.node_id,
                signature::SignatureKeyPair {
                    scheme: EVERYDAY,
                    public_key: hex_to_bytes(&v.public_key_hex).unwrap(),
                    private_key: hex_to_bytes(&v.private_key_hex).unwrap().into(),
                },
            )
        })
        .collect()
}

#[test]
fn root_fastpay_maximum_and_first_illegal_order() {
    use postfiat_node::{owned_apply_v3_typed, owned_sign_v3_typed, FastPayApplyOutcomeV3};
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    let (dir, genesis, chain_domain, _, key, _, inputs, _) =
        setup_seeded_root_chain(&root, "size", 16, &make_committee_members(16), 65);
    let members = registered_members(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    assert_eq!((members.len(), committee.quorum), (16, 11));
    let store = NodeStore::new(&dir);
    let mut base = store.read_ledger().unwrap();
    base.fastpay_recovery_committees = vec![committee.clone()];
    // Eight distinct destinations exercise full public keys in the binary frame.
    let mut recipients = Vec::new();
    for _ in 0..8 {
        let root = RootBackup::generate(&chain_domain).unwrap();
        let everyday = EverydayBackup::generate().unwrap();
        base.accounts
            .push(Account::new(root.address.to_string(), 2_000, None));
        let consent = everyday.consent(&chain_domain, root.address, 0).unwrap();
        let control = sign_control(
            &root,
            &chain_domain,
            Operation::Appoint(consent),
            1,
            0,
            1500,
        )
        .unwrap();
        let receipt = postfiat_execution::execute_asset_transaction(
            &genesis,
            &mut base,
            &serde_json::from_slice(&control).unwrap(),
            3,
        );
        assert!(receipt.accepted, "{receipt:?}");
        recipients.push(bytes_to_hex(&everyday.restore().unwrap().public_key));
    }
    store.write_ledger(&base).unwrap();
    let domain = committee.certificate_domain();
    let public = committee.validator_public_keys();
    let context = FastPayRecoveryVerificationContext {
        validator_public_keys: &public,
        expected_domain: &domain,
        committee_epoch: 1,
        policy: base.fastpay_recovery_policy.as_ref().unwrap(),
        quorum: committee.quorum,
    };
    let options = || NodeOptions {
        data_dir: dir.clone(),
    };
    for count in [65, 64] {
        let memos = vec![
            PaymentMemo {
                memo_type: "aa".repeat(32),
                memo_format: "bb".repeat(32),
                memo_data: "cc".repeat(64)
            };
            4
        ];
        let reveal = build_signed_reveal(
            &key,
            &committee,
            &members,
            inputs[..count].to_vec(),
            &recipients,
            memos,
            4,
            6,
            9,
            committee.quorum,
        );
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(mut cert),
        } = reveal.operation
        else {
            unreachable!()
        };
        let signed = SignedOwnedTransferOrderV3 {
            order: cert.order.clone(),
            owner_signature_hex: cert.owner_signature_hex.clone(),
            owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
        };
        if count == 65 {
            let message = owned_transfer_v3_signing_bytes(&cert.order);
            let owner_context = root_accounts::everyday_lane_context(
                OWNED_TRANSFER_CONTEXT_V3,
                cert.order.recovery.owner_key_epoch.unwrap(),
            );
            signature::verify(
                EVERYDAY,
                &hex_to_bytes(&cert.owner_pubkey_hex).unwrap(),
                &owner_context,
                &message,
                &hex_to_bytes(&cert.owner_signature_hex).unwrap(),
            )
            .unwrap();
            for (v, (_, k)) in cert.votes.iter().zip(&members) {
                signature::verify(
                    EVERYDAY,
                    &k.public_key,
                    OWNED_TRANSFER_CONTEXT_V3,
                    &message,
                    &hex_to_bytes(&v.signature_hex).unwrap(),
                )
                .unwrap();
            }
            let sign = owned_sign_v3_typed(options(), signed, &members[0].0).unwrap_err();
            assert!(
                sign.to_string().contains("resource limit exceeded"),
                "{sign}"
            );
            let apply = owned_apply_v3_typed(options(), cert.clone(), &members[0].0).unwrap_err();
            assert!(
                apply.to_string().contains("resource limit exceeded"),
                "{apply}"
            );
            assert_eq!(
                record_fastpay_recovery_reveal_v2(
                    &mut base.clone(),
                    FastPayCertificateV1::Transfer(cert),
                    context,
                    7
                ),
                Err(OwnedTransferError::ResourceLimitExceeded)
            );
            assert_eq!(store.read_ledger().unwrap(), base);
            continue;
        }
        cert.votes = members
            .iter()
            .take(committee.quorum)
            .map(|(id, _)| owned_sign_v3_typed(options(), signed.clone(), id).unwrap())
            .collect();
        let ack = owned_apply_v3_typed(options(), cert.clone(), &members[0].0).unwrap();
        let FastPayApplyOutcomeV3::Ack(ack) = ack else {
            panic!("missing ack")
        };
        assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
            &ack,
            &public[0].1
        ));
        let envelope = FastPayCertificateV1::Transfer(cert.clone());
        let mut revealed = base.clone();
        record_fastpay_recovery_reveal_v2(&mut revealed, envelope.clone(), context, 7).unwrap();
        let tagged = FastPaySignedOrderV1::Transfer(signed.clone());
        let mut cancel = FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 9,
            signed_order: tagged.clone(),
            cancel_attestations: vec![],
        };
        execute_fastpay_recovery_decision_v2(&mut revealed, &cancel, context, 9).unwrap();
        for (id, k) in members.iter().take(committee.quorum) {
            let mut attestation = FastPayCancelAttestationV1 {
                schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                domain: domain.clone(),
                committee_epoch: 1,
                lock_id: cert.order.recovery.lock_id.clone(),
                inputs: cert.order.inputs.clone(),
                validator_id: id.clone(),
                signature_hex: String::new(),
            };
            attestation.signature_hex = bytes_to_hex(
                &signature::sign(
                    EVERYDAY,
                    &k.private_key,
                    FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                    &attestation.signing_bytes().unwrap(),
                )
                .unwrap(),
            );
            cancel.cancel_attestations.push(attestation);
        }
        let fence =
            execute_fastpay_recovery_decision_v2(&mut base.clone(), &cancel, context, 9).unwrap();
        assert!(matches!(
            fence.decision,
            FastPayRecoveryDecisionV1::Cancelled
        ));
        let frame = |payload| {
            let req = FastPayRpcV2Request {
                request_id: 1,
                validator_id: members[0].0.clone(),
                payload,
            };
            let bytes = encode_fastpay_rpc_v2_request_frame(&req).unwrap();
            assert_eq!(
                decode_fastpay_rpc_v2_frame_for_scheme(&bytes, EVERYDAY).unwrap(),
                req
            );
            bytes.len()
        };
        let order_frame = frame(FastPayRpcV2MethodPayload::OwnedSignV3(signed));
        let cert_frame = frame(FastPayRpcV2MethodPayload::OwnedApplyV3Full(cert));
        let order_size = tagged.canonical_bytes().unwrap().len();
        let cert_size = envelope.canonical_bytes().unwrap().len();
        let decision_size = cancel.canonical_bytes().unwrap().len();
        println!("N=16 q=11 inputs=64 outputs=8 memos=4 memo_bytes=512 signed_order={order_size} certificate={cert_size} decision={decision_size} sign_frame={order_frame} apply_frame={cert_frame}");
        let reveal_tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: envelope,
            },
        };
        let cancel_tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision { request: cancel },
        };
        let reveal_filing = reveal_tx.canonical_bytes().map(|bytes| bytes.len());
        let cancel_filing = cancel_tx.canonical_bytes().map(|bytes| bytes.len());
        println!("reveal_filing={reveal_filing:?} cancel_filing={cancel_filing:?}");
        assert!(
            matches!(reveal_filing, Ok(size) if size <= 131_072)
                && matches!(cancel_filing, Ok(size) if size <= 131_072),
            "both recovery filings must fit in 131,072 bytes"
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn root_fastpay_six_signers_stop_at_retirement() {
    use postfiat_node::{owned_apply_v3_typed, owned_cancel_attest_v3_typed, owned_sign_v3_typed};
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    let (dir, genesis, _, _, key, _, inputs, _) =
        setup_seeded_root_chain(&root, "retirement", 6, &make_committee_members(6), 1);
    let members = registered_members(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    let store = NodeStore::new(&dir);
    let tip = store.read_chain_tip().unwrap().height;
    let mut ledger = store.read_ledger().unwrap();
    ledger.fastpay_recovery_committees = vec![committee.clone()];
    store.write_ledger(&ledger).unwrap();
    let make_order = |expires, closes| {
        let tx = build_signed_reveal(
            &key,
            &committee,
            &members,
            inputs.clone(),
            &[],
            vec![],
            3,
            expires,
            closes,
            committee.quorum,
        );
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(cert),
        } = tx.operation
        else {
            unreachable!()
        };
        let signed = SignedOwnedTransferOrderV3 {
            order: cert.order.clone(),
            owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
            owner_signature_hex: cert.owner_signature_hex.clone(),
        };
        (signed, cert)
    };
    let (vote, cert) = make_order(tip + 2, tip + 4);
    let cancel = FastPaySignedOrderV1::Transfer(make_order(tip - 1, tip + 1).0);
    for (index, (id, k)) in members.iter().enumerate() {
        let apply_dir = root.join(format!("apply-{index}"));
        let cancel_dir = root.join(format!("cancel-{index}"));
        copy_dir_recursive(&dir, &apply_dir);
        copy_dir_recursive(&dir, &cancel_dir);
        let opts = |d: &Path| NodeOptions {
            data_dir: d.to_owned(),
        };
        let v = owned_sign_v3_typed(opts(&apply_dir), vote.clone(), id).unwrap();
        signature::verify(
            EVERYDAY,
            &k.public_key,
            OWNED_TRANSFER_CONTEXT_V3,
            &owned_transfer_v3_signing_bytes(&vote.order),
            &hex_to_bytes(&v.signature_hex).unwrap(),
        )
        .unwrap();
        let ack = owned_apply_v3_typed(opts(&apply_dir), cert.clone(), id).unwrap();
        let postfiat_node::FastPayApplyOutcomeV3::Ack(ack) = ack else {
            panic!("missing ack")
        };
        assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
            &ack,
            &bytes_to_hex(&k.public_key)
        ));
        let a = owned_cancel_attest_v3_typed(opts(&cancel_dir), cancel.clone(), id).unwrap();
        assert!(postfiat_execution::verify_fastpay_cancel_attestation_v1(
            &a,
            &bytes_to_hex(&k.public_key)
        ));
        for stop in [tip, tip - 1] {
            for d in [&cancel_dir, &apply_dir] {
                let store = NodeStore::new(d);
                let mut state = store.read_ledger().unwrap();
                state
                    .fastpay_recovery_policy
                    .as_mut()
                    .unwrap()
                    .retired_schemes
                    .insert(EVERYDAY.algorithm_id().into(), stop);
                store.write_ledger(&state).unwrap();
            }
            for error in [
                owned_sign_v3_typed(opts(&apply_dir), vote.clone(), id).unwrap_err(),
                owned_apply_v3_typed(opts(&apply_dir), cert.clone(), id).unwrap_err(),
                owned_cancel_attest_v3_typed(opts(&cancel_dir), cancel.clone(), id).unwrap_err(),
            ] {
                assert!(
                    error.to_string().contains("signing stopped"),
                    "{id} at {stop}: {error}"
                );
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}
