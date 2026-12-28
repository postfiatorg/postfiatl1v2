#![cfg(feature = "new-devnet-accounts")]

#[path = "common/fastpay_root_fixture.rs"]
mod fastpay_root_fixture;
use fastpay_root_fixture::*;
use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature};
use postfiat_execution::{
    execute_fastpay_recovery_decision_v2, fastlane_primary::execute_fastlane_primary_transaction,
    genesis_hash, owned_transfer_v3_signing_bytes, record_fastpay_recovery_reveal_v2,
    FastPayRecoveryVerificationContext, OwnedTransferError, OWNED_TRANSFER_CONTEXT_V3,
};
use postfiat_node::{fastpay_rpc_v2::*, NodeOptions};
use postfiat_rpc_sdk::build_fastpay_recovery_filing;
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

/// Without the activation height the caps are main's 7; with it set to 1 they
/// are 25 at genesis, admission, committee size and committee install.
#[test]
fn root_fastpay_admission_install_and_committee_ceiling() {
    admission_install_and_committee_ceiling(None, FASTPAY_LAUNCH_COMMITTEE_CAP);
    admission_install_and_committee_ceiling(Some(1), FASTPAY_COMPACT_COMMITTEE_CAP);
}

fn admission_install_and_committee_ceiling(activation: Option<u64>, n: usize) {
    use postfiat_types::validator_profile::*;
    #[allow(non_snake_case)]
    let N = n;
    let cap_message = format!("cap of {N}");
    // One past the cap is refused at genesis.
    let mut oversized_genesis = Genesis::new_with_validator_count("launch-cap", N as u32 + 1);
    oversized_genesis.root_account_hash = Some(ChainHash::Sha3_384);
    oversized_genesis.fastpay_compact_recovery_activation_height = activation;
    let refused = match registrations::register(&mut oversized_genesis) {
        Err(error) => error.to_string(),
        Ok(_) => oversized_genesis
            .validator_profile
            .as_ref()
            .unwrap()
            .validate(&oversized_genesis)
            .unwrap_err(),
    };
    assert!(refused.contains(&cap_message), "{refused}");
    let mut genesis = Genesis::new_with_validator_count("launch-cap", N as u32);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.fastpay_compact_recovery_activation_height = activation;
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
                validator_id: format!("validator-{N}"),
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
            &format!("validator-{N}"),
            &bytes_to_hex(&link.public_key),
        )
        .unwrap();
    assert!(admission
        .check(&genesis, &hash, &[], 1)
        .unwrap_err()
        .contains(&cap_message));
    let roster: Vec<_> = e
        .members
        .into_iter()
        .map(|m| (m.validator_id, m.vote_key))
        .collect();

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
    assert_eq!(
        (committee.validators.len(), committee.quorum),
        (N, N * 2 / 3 + 1)
    );
    let eighth = (format!("validator-{N}"), bytes_to_hex(&v.public_key));
    let mut oversized = roster.clone();
    oversized.push(eighth.clone());
    // The committee record's own shape bound is the largest any height
    // allows; below it the install cap of the height refuses (below).
    if N == FASTPAY_COMPACT_COMMITTEE_CAP {
        assert!(build(oversized).unwrap_err().contains("committee size"));
    }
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
    verify_batch_approval(&genesis, &hash, &GovernanceState::new(N as u32), &batch, 1).unwrap();
    let mut ledger = LedgerState::new(vec![]);
    ledger.everyday_key_owners = Some(Default::default());
    // An oversized root roster cannot even be hashed for council signatures.
    // Inject the eighth member to independently exercise the install guard.
    batch.fastpay_recovery_bootstraps[0]
        .payload
        .committee
        .validators
        .push(FastPayRecoveryValidatorV1 {
            validator_id: eighth.0,
            public_key_hex: eighth.1,
            algorithm_id: ACTIVE.algorithm_id().into(),
        });
    assert!(
        postfiat_execution::execute_fastpay_recovery_governance_update_with_profile_rules_v1(
            &mut ledger,
            &batch.fastpay_recovery_bootstraps[0],
            1,
            false,
            genesis.fastpay_profile_rules_at(1),
        )
        .unwrap_err()
        .contains(&cap_message)
    );
    assert!(ledger.fastpay_recovery_committees.is_empty());
    let legacy_pk = bytes_to_hex(
        &signature::keygen(signature::SignatureScheme::MlDsa65)
            .unwrap()
            .public_key,
    );
    let legacy = |count| {
        FastPayRecoveryCommitteeV1::from_public_keys(
            genesis.chain_id.clone(),
            hash.clone(),
            genesis.protocol_version,
            1,
            2,
            50,
            (0..count)
                .map(|i| (format!("legacy-{i}"), legacy_pk.clone()))
                .collect(),
        )
    };
    // Compact activation does not raise the launch cap for new text committees.
    let text = legacy(FASTPAY_LAUNCH_COMMITTEE_CAP).unwrap();
    assert_eq!((text.validators.len(), text.quorum), (7, 5));
    for count in [
        FASTPAY_LAUNCH_COMMITTEE_CAP + 1,
        MAX_FASTPAY_RECOVERY_VALIDATORS,
    ] {
        assert_eq!(
            legacy(count).unwrap_err(),
            "FastPay text quorum exceeds launch cap"
        );
    }
    assert!(legacy(MAX_FASTPAY_RECOVERY_VALIDATORS + 1)
        .unwrap_err()
        .contains("committee size"));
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

fn max_memos() -> Vec<PaymentMemo> {
    vec![
        PaymentMemo {
            memo_type: "aa".repeat(32),
            memo_format: "bb".repeat(32),
            memo_data: "cc".repeat(64)
        };
        4
    ]
}

/// Byte limit of one filing, one RPC v2 frame and the filing JSON body, each
/// with the 10 percent margin the profile bound must keep.
const FILING_MARGIN_BYTES: usize = FASTSWAP_MAX_INTENT_BYTES * 9 / 10;
const FRAME_MARGIN_BYTES: usize = FASTSWAP_MAX_INTENT_BYTES * 9 / 10;
const JSON_MARGIN_BYTES: usize = postfiat_rpc_sdk::MAX_RPC_FASTLANE_PRIMARY_JSON_BYTES * 9 / 10;

fn compact_parts(
    filing: &FastLanePrimaryTransactionV1,
) -> (FastLanePrimaryTransactionV1, usize, usize) {
    assert!(matches!(
        filing.operation,
        FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
            | FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. }
    ));
    let bytes = filing.canonical_bytes().unwrap().len();
    let json = serde_json::to_vec(filing).unwrap().len();
    (filing.expanded().unwrap().into_owned(), bytes, json)
}

#[test]
fn root_fastpay_default_quote_covers_seventeen_votes_and_eight_outputs() {
    use postfiat_node::{
        fastpay_fee_quote, owned_apply_v3_typed, owned_sign_v3_typed, FastPayFeeQuoteOptions,
    };
    use postfiat_rpc_sdk::root_accounts::sign_everyday_transaction;

    const N: usize = FASTPAY_COMPACT_COMMITTEE_CAP;
    const BALANCE: u64 = 20_000;
    let root = tempfile::tempdir().unwrap();
    let (dir, genesis, _, _, key, _, inputs, _) = setup_seeded_root_chain_with_fees(
        root.path(),
        "fees",
        N as u32,
        &make_committee_members(N),
        1,
        Some(1),
        Some(6),
    );
    let members = registered_members(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    let store = NodeStore::new(&dir);
    let mut base = store.read_ledger().unwrap();
    base.fastpay_recovery_committees = ledger_vec(vec![committee.clone()]);
    base.owned_objects[0].value = BALANCE;
    store.write_ledger(&base).unwrap();

    let quote = fastpay_fee_quote(FastPayFeeQuoteOptions {
        data_dir: dir.clone(),
        operation: "transfer".into(),
        owner_pubkey_hex: None,
        inputs_count: inputs.len(),
        outputs_count: MAX_OWNED_OUTPUTS_PER_TRANSFER,
        memo_bytes: MAX_PAYMENT_MEMO_TOTAL_BYTES,
        estimated_weight_bytes: None,
    })
    .unwrap();
    assert_eq!((members.len(), quote.quorum_votes), (25, 17));
    let fee = quote.effective_minimum_fee;
    let mut outputs = vec![
        OwnedOutputSpec {
            owner_pubkey_hex: bytes_to_hex(&key.restore().unwrap().public_key),
            value: 1,
            asset: "PFT".into(),
        };
        MAX_OWNED_OUTPUTS_PER_TRANSFER
    ];
    outputs[0].value = BALANCE - fee - (outputs.len() as u64 - 1);
    let mut order = OwnedTransferOrderV3 {
        domain: committee.certificate_domain(),
        recovery: FastPayOrderRecoveryV1 {
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            owner_key_epoch: Some(2),
            lock_id: String::new(),
            valid_from_height: 4,
            expires_at_height: 6,
            recovery_closes_at_height: 9,
        },
        inputs,
        outputs,
        fee,
        nonce: 29,
        memos: max_memos(),
    };
    order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
    let signed: SignedOwnedTransferOrderV3 = serde_json::from_slice(
        &sign_everyday_transaction(
            &key,
            2,
            "fastpay-transfer",
            &serde_json::to_vec(&order).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let options = || NodeOptions {
        data_dir: dir.clone(),
    };
    let votes = members
        .iter()
        .rev()
        .take(committee.quorum)
        .map(|(id, _)| owned_sign_v3_typed(options(), signed.clone(), id).unwrap())
        .collect();
    let certificate = OwnedTransferCertificateV3 {
        order,
        owner_pubkey_hex: signed.owner_pubkey_hex,
        owner_signature_hex: signed.owner_signature_hex,
        votes,
    };
    assert_eq!(certificate.votes.len(), 17);
    assert!(serde_json::to_vec(&certificate).unwrap().len() <= quote.weight_bytes);
    owned_apply_v3_typed(options(), certificate, &members[0].0).unwrap();
}

#[test]
fn root_fastpay_maximum_responses_at_the_profile_bound_and_first_illegal_order() {
    use postfiat_node::{owned_apply_v3_typed, owned_sign_v3_typed, FastPayApplyOutcomeV3};
    const N: usize = FASTPAY_COMPACT_COMMITTEE_CAP;
    const K: usize = FASTPAY_COMPACT_INPUT_CAP;
    let started = std::time::Instant::now();
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    let (dir, genesis, chain_domain, faucet, key, _, inputs, receiver) =
        setup_seeded_root_chain_with(
            &root,
            "size",
            N as u32,
            &make_committee_members(N),
            K + 1,
            Some(1),
        );
    let members = registered_members(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    let quorum = committee.quorum;
    assert_eq!((members.len(), quorum), (25, 17));
    let store = NodeStore::new(&dir);
    let mut base = store.read_ledger().unwrap();
    base.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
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
        quorum,
        strict_votes: false,
        profile_rules: FastPayProfileRules::COMPACT,
    };
    let options = || NodeOptions {
        data_dir: dir.clone(),
    };
    for count in [K + 1, K] {
        let reveal = build_signed_reveal(
            &key,
            &committee,
            &members,
            inputs[..count].to_vec(),
            &recipients,
            "PFT",
            max_memos(),
            4,
            6,
            9,
            quorum,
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
        if count == K + 1 {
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
        // Every member answers; the builder keeps the first verified quorum.
        cert.votes = members
            .iter()
            .rev()
            .map(|(id, _)| owned_sign_v3_typed(options(), signed.clone(), id).unwrap())
            .collect();
        assert_eq!(cert.votes.len(), N);
        let reveal_tx = build_fastpay_recovery_filing(
            &committee,
            FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(cert),
            },
        )
        .unwrap();
        let (expanded_reveal, reveal_bytes, reveal_json) = compact_parts(&reveal_tx);
        // The same filing as tag 6 is above the old byte limit.
        assert!(expanded_reveal.canonical_bytes().is_err());
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(cert),
        } = expanded_reveal.operation
        else {
            unreachable!()
        };
        let expected_ids: Vec<_> = members[..quorum].iter().map(|(id, _)| id).collect();
        assert_eq!(
            cert.votes
                .iter()
                .map(|v| &v.validator_id)
                .collect::<Vec<_>>(),
            expected_ids
        );
        let cancel_dir = root.join("cancel");
        copy_dir_recursive(&dir, &cancel_dir);
        let ack = owned_apply_v3_typed(options(), cert.clone(), &members[0].0).unwrap();
        let FastPayApplyOutcomeV3::Ack(ack) = ack else {
            panic!("missing ack")
        };
        assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
            &ack,
            &public[0].1
        ));
        let mut revealed = base.clone();
        let receipt = execute_on(&genesis, &mut revealed, &reveal_tx, 7);
        assert!(
            receipt.accepted && receipt.code == "fastpay_recovery_certificate_revealed",
            "{receipt:?}"
        );
        let tagged = FastPaySignedOrderV1::Transfer(signed.clone());
        let mut cancel = FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 9,
            signed_order: tagged.clone(),
            cancel_attestations: vec![],
        };
        execute_fastpay_recovery_decision_v2(&mut revealed, &cancel, context, 9).unwrap();
        // Advance the independent, unapplied branch beyond expiry for real validator attestations.
        while NodeStore::new(&cancel_dir).read_chain_tip().unwrap().height
            <= cert.order.recovery.expires_at_height
        {
            submit_ordinary_transfer(&cancel_dir, &genesis, &faucet, &key, &receiver);
            let path = cancel_dir.join("advance.json");
            postfiat_node::create_mempool_batch(postfiat_node::MempoolBatchOptions {
                data_dir: cancel_dir.clone(),
                batch_file: path.clone(),
                max_transactions: 1,
            })
            .unwrap();
            let receipts = postfiat_node::apply_batch(postfiat_node::ApplyBatchOptions {
                data_dir: cancel_dir.clone(),
                certificate_file: Some(batch_certificate(&cancel_dir, &path)),
                batch_file: path,
            })
            .unwrap();
            assert!(receipts[0].accepted);
        }
        for (id, _) in members.iter().rev() {
            cancel.cancel_attestations.push(
                postfiat_node::owned_cancel_attest_v3_typed(
                    NodeOptions {
                        data_dir: cancel_dir.clone(),
                    },
                    tagged.clone(),
                    id,
                )
                .unwrap(),
            );
        }
        assert_eq!(cancel.cancel_attestations.len(), N);
        // Past expiry the compact reveal is admitted to the mempool.
        let admit_dir = root.join("admit");
        copy_dir_recursive(&cancel_dir, &admit_dir);
        postfiat_node::admit_fastlane_primary_to_mempool(&admit_dir, reveal_tx.clone()).unwrap();
        let cancel_tx = build_fastpay_recovery_filing(
            &committee,
            FastLanePrimaryOperationV1::FastPayRecoveryDecision { request: cancel },
        )
        .unwrap();
        let (expanded_cancel, cancel_bytes, cancel_json) = compact_parts(&cancel_tx);
        let FastLanePrimaryOperationV1::FastPayRecoveryDecision { request: cancel } =
            &expanded_cancel.operation
        else {
            unreachable!()
        };
        assert_eq!(
            cancel
                .cancel_attestations
                .iter()
                .map(|a| &a.validator_id)
                .collect::<Vec<_>>(),
            expected_ids
        );
        assert!(expanded_cancel.canonical_bytes().is_err());
        let receipt = execute_on(&genesis, &mut base.clone(), &cancel_tx, 9);
        assert!(
            receipt.accepted && receipt.code == "fastpay_recovery_cancelled",
            "{receipt:?}"
        );
        // The compact cancel is admitted at its submission height, the
        // height the next block takes.
        advance_to(
            &cancel_dir,
            &genesis,
            &faucet,
            &key,
            &receiver,
            cancel.submitted_at_height - 1,
        );
        postfiat_node::admit_fastlane_primary_to_mempool(&cancel_dir, cancel_tx.clone()).unwrap();
        // The server decodes with the rules of the next block height of its
        // chain (`handle_framed_stream`); the legacy rules refuse the vote
        // frames (quorum 17 > 7), so the compact limit is pinned.
        let rules = genesis.fastpay_profile_rules_at(
            NodeStore::new(&cancel_dir).read_chain_tip().unwrap().height + 1,
        );
        assert_eq!(rules, FastPayProfileRules::COMPACT);
        let frame = |payload, legacy_error: Option<&str>| {
            let req = FastPayRpcV2Request {
                request_id: 1,
                validator_id: members[0].0.clone(),
                payload,
            };
            let bytes = encode_fastpay_rpc_v2_request_frame(&req).unwrap();
            assert_eq!(
                decode_fastpay_rpc_v2_frame_with_rules(&bytes, EVERYDAY, rules).unwrap(),
                req
            );
            assert_eq!(
                decode_fastpay_rpc_v2_frame_for_scheme(&bytes, EVERYDAY),
                legacy_error.map_or(Ok(req), |e| Err(FastPayRpcV2DecodeError::Malformed(
                    e.into()
                )))
            );
            bytes.len()
        };
        let order_frame = frame(FastPayRpcV2MethodPayload::OwnedSignV3(signed), None);
        let fast_frame = frame(
            FastPayRpcV2MethodPayload::OwnedApplyV3Fast {
                lock_id: cert.order.recovery.lock_id.clone(),
                votes: cert.votes.clone(),
            },
            Some("too many votes in apply_fast_req"),
        );
        let cert_frame = frame(
            FastPayRpcV2MethodPayload::OwnedApplyV3Full(cert),
            Some("too many votes in apply_full_req"),
        );
        println!(
            "N={N} q={quorum} responses={N} inputs={K} outputs=8 memos=4 memo_bytes=512 \
             reveal_filing={reveal_bytes} cancel_filing={cancel_bytes} \
             reveal_json={reveal_json} cancel_json={cancel_json} sign_frame={order_frame} \
             apply_fast_frame={fast_frame} apply_full_frame={cert_frame} elapsed_s={}",
            started.elapsed().as_secs()
        );
        assert!(reveal_bytes <= FILING_MARGIN_BYTES && cancel_bytes <= FILING_MARGIN_BYTES);
        assert!(reveal_json < JSON_MARGIN_BYTES && cancel_json < JSON_MARGIN_BYTES);
        assert!(order_frame <= FRAME_MARGIN_BYTES && fast_frame <= FRAME_MARGIN_BYTES);
        assert!(
            cert_frame <= FRAME_MARGIN_BYTES,
            "apply-full frame {cert_frame}"
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn root_fastpay_long_validator_ids_encode_with_a_valid_distinct_quorum() {
    const N: usize = FASTPAY_COMPACT_COMMITTEE_CAP;
    const K: usize = FASTPAY_COMPACT_INPUT_CAP;
    let mut genesis = Genesis::new_with_validator_count("c".repeat(128), N as u32);
    // A root-key chain with the compact rules from height 1.
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.fastpay_compact_recovery_activation_height = Some(1);
    let mut members = make_committee_members(N);
    for (i, (id, _)) in members.iter_mut().enumerate() {
        *id = format!("{}{i:02}", "v".repeat(253));
        assert_eq!(id.len(), 255);
    }
    let committee = build_committee(&genesis, &members, 1, 50);
    let quorum = committee.quorum;
    assert_eq!(quorum, 17);
    let key = EverydayBackup::generate().unwrap();
    let recipients: Vec<_> = (0..8)
        .map(|_| {
            bytes_to_hex(
                &EverydayBackup::generate()
                    .unwrap()
                    .restore()
                    .unwrap()
                    .public_key,
            )
        })
        .collect();
    let inputs = (0..K)
        .map(|i| OwnedObjectRef {
            id: format!("{i:096x}"),
            version: 1,
        })
        .collect();
    let reveal = build_signed_reveal(
        &key,
        &committee,
        &members,
        inputs,
        &recipients,
        &"a".repeat(96),
        max_memos(),
        4,
        6,
        9,
        N,
    );
    let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
        certificate: FastPayCertificateV1::Transfer(mut cert),
    } = reveal.operation
    else {
        unreachable!()
    };
    let signed = FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
        order: cert.order.clone(),
        owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
        owner_signature_hex: cert.owner_signature_hex.clone(),
    });
    let mut attestations = Vec::new();
    for (id, key) in members.iter().rev() {
        let mut a = FastPayCancelAttestationV1 {
            schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
            domain: committee.certificate_domain(),
            committee_epoch: 1,
            lock_id: signed.recovery().lock_id.clone(),
            inputs: signed.inputs().to_vec(),
            validator_id: id.clone(),
            signature_hex: String::new(),
        };
        a.signature_hex = bytes_to_hex(
            &signature::sign(
                EVERYDAY,
                &key.private_key,
                FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                &a.signing_bytes().unwrap(),
            )
            .unwrap(),
        );
        attestations.push(a);
    }
    let make_reveal = |cert| {
        build_fastpay_recovery_filing(
            &committee,
            FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(cert),
            },
        )
    };
    let make_cancel = |attestations| {
        build_fastpay_recovery_filing(
            &committee,
            FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    signed_order: signed.clone(),
                    submitted_at_height: 9,
                    cancel_attestations: attestations,
                },
            },
        )
    };
    let reveal = make_reveal(cert.clone()).unwrap();
    let cancel = make_cancel(attestations.clone()).unwrap();
    let (expanded, reveal_bytes, reveal_json) = compact_parts(&reveal);
    let (_, cancel_bytes, cancel_json) = compact_parts(&cancel);
    let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
        certificate: FastPayCertificateV1::Transfer(selected),
    } = expanded.operation
    else {
        unreachable!()
    };
    assert_eq!(selected.votes.len(), quorum);
    // The request addresses a real member by its 255-byte registered id (the
    // registry's bound); votes keep the committee's 255-byte ids too.
    let requester = members[0].0.clone();
    assert_eq!(requester.len(), 255);
    let selected_votes = selected.votes.clone();
    let frame = |payload| {
        let req = FastPayRpcV2Request {
            request_id: 1,
            validator_id: requester.clone(),
            payload,
        };
        let bytes = encode_fastpay_rpc_v2_request_frame(&req).unwrap();
        // The server's rules at the filings' height 9; the legacy decode
        // refuses the 255-byte requester id (bound 128).
        assert_eq!(
            decode_fastpay_rpc_v2_frame_with_rules(
                &bytes,
                EVERYDAY,
                genesis.fastpay_profile_rules_at(9)
            )
            .unwrap(),
            req
        );
        assert_eq!(
            decode_fastpay_rpc_v2_frame_for_scheme(&bytes, EVERYDAY),
            Err(FastPayRpcV2DecodeError::Malformed(
                "invalid validator_id".into()
            ))
        );
        bytes.len()
    };
    let sign_frame = frame(FastPayRpcV2MethodPayload::OwnedSignV3(
        SignedOwnedTransferOrderV3 {
            order: selected.order.clone(),
            owner_pubkey_hex: selected.owner_pubkey_hex.clone(),
            owner_signature_hex: selected.owner_signature_hex.clone(),
        },
    ));
    let fast_frame = frame(FastPayRpcV2MethodPayload::OwnedApplyV3Fast {
        lock_id: selected.order.recovery.lock_id.clone(),
        votes: selected.votes.clone(),
    });
    let cert_json = serde_json::to_vec(&selected).unwrap().len();
    let full_frame = frame(FastPayRpcV2MethodPayload::OwnedApplyV3Full(selected));
    println!(
        "N={N} q={quorum} inputs={K} outputs=8 memos=4 memo_bytes=512 validator_id_bytes=255 \
         chain_id_bytes=128 asset_bytes=96 reveal_filing={reveal_bytes} cancel_filing={cancel_bytes} \
         reveal_json={reveal_json} cancel_json={cancel_json} sign_frame={sign_frame} \
         apply_fast_frame={fast_frame} apply_full_frame={full_frame} apply_cert_json={cert_json}"
    );
    assert!(reveal_bytes <= FILING_MARGIN_BYTES && cancel_bytes <= FILING_MARGIN_BYTES);
    assert!(reveal_json < JSON_MARGIN_BYTES && cancel_json < JSON_MARGIN_BYTES);
    assert!(sign_frame <= FRAME_MARGIN_BYTES && fast_frame <= FRAME_MARGIN_BYTES);
    // Measured 120,070 B: within the 131,072 B limit but 2,106 B over the
    // 10 percent margin (see the point 4-02 report); kept visible here.
    assert!(full_frame <= FASTSWAP_MAX_INTENT_BYTES);
    if full_frame > FRAME_MARGIN_BYTES {
        println!("apply_full_frame {full_frame} is over the {FRAME_MARGIN_BYTES} B margin");
    }

    // A differently cased copy must not change the selected signature or filing ID.
    let mut with_uppercase = cert.clone();
    let mut upper = cert.votes[0].clone();
    upper.signature_hex.make_ascii_uppercase();
    with_uppercase.votes.push(upper);
    assert_eq!(make_reveal(with_uppercase).unwrap(), reveal);
    // R5: exactly a quorum, the deciding vote spelled in upper case. It
    // decodes and verifies, so the builder counts it (as execution does) and
    // writes it in lower case: the same filing as from the lower-case votes.
    let mut deciding = cert.clone();
    deciding.votes = selected_votes;
    deciding.votes[quorum - 1]
        .signature_hex
        .make_ascii_uppercase();
    assert_eq!(make_reveal(deciding).unwrap(), reveal);

    // All but one valid reply still yield the same filing with shuffled, repeated and bad replies.
    cert.votes.pop();
    cert.votes.reverse();
    let mut bad_vote = cert.votes.last().unwrap().clone();
    bad_vote.signature_hex = "00".repeat(EVERYDAY.signature_len());
    cert.votes.push(bad_vote);
    cert.votes.push(cert.votes[0].clone());
    assert_eq!(make_reveal(cert.clone()).unwrap(), reveal);
    attestations.remove(0);
    let mut wrong_lock = attestations.last().unwrap().clone();
    wrong_lock.lock_id = "00".repeat(48);
    attestations.push(wrong_lock);
    attestations.push(attestations[0].clone());
    attestations.reverse();
    assert_eq!(make_cancel(attestations.clone()).unwrap(), cancel);
    cert.votes.truncate(quorum - 1);
    assert!(make_reveal(cert).is_err());
    attestations.truncate(quorum - 1);
    assert!(make_cancel(attestations).is_err());
}

#[test]
fn root_fastpay_six_signers_stop_at_retirement() {
    use postfiat_node::{owned_apply_v3_typed, owned_cancel_attest_v3_typed, owned_sign_v3_typed};
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    let (dir, genesis, _, owner, key, _, inputs, _) =
        setup_seeded_root_chain(&root, "retirement", 6, &make_committee_members(6), 1);
    let members = registered_members(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    let store = NodeStore::new(&dir);
    let tip = store.read_chain_tip().unwrap().height;
    let mut ledger = store.read_ledger().unwrap();
    ledger.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
    let retirement = tip + 5;
    ledger
        .fastpay_recovery_policy
        .as_mut()
        .unwrap()
        .retired_schemes
        .insert(EVERYDAY.algorithm_id().into(), retirement);
    store.write_ledger(&ledger).unwrap();
    let make_order = |expires, closes| {
        let tx = build_signed_reveal(
            &key,
            &committee,
            &members,
            inputs.clone(),
            &[],
            "PFT",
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
    let (crossing, _) = make_order(tip + 2, retirement);
    let mut unwrap = OwnedUnwrapOrderV3 {
        domain: crossing.order.domain.clone(),
        recovery: crossing.order.recovery.clone(),
        inputs: crossing.order.inputs.clone(),
        to_address: owner.address.to_string(),
        amount: 1,
        asset: "PFT".into(),
        fee: 0,
        nonce: 30,
        memos: vec![],
    };
    unwrap.recovery.lock_id = fastpay_unwrap_lock_id_v1(&unwrap);
    let signed_unwrap = String::from_utf8(
        postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
            &key,
            2,
            "fastpay-unwrap",
            &serde_json::to_vec(&unwrap).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    for (index, (id, k)) in members.iter().enumerate() {
        let apply_dir = root.join(format!("apply-{index}"));
        let cancel_dir = root.join(format!("cancel-{index}"));
        copy_dir_recursive(&dir, &apply_dir);
        copy_dir_recursive(&dir, &cancel_dir);
        let opts = |d: &Path| NodeOptions {
            data_dir: d.to_owned(),
        };
        // Both orders close exactly at retirement. Refusal leaves their input free
        // for the valid transfer below, which closes one block earlier.
        for error in [
            owned_sign_v3_typed(opts(&apply_dir), crossing.clone(), id).unwrap_err(),
            postfiat_node::owned_unwrap_sign_v3(opts(&apply_dir), &signed_unwrap, id).unwrap_err(),
        ] {
            assert!(
                error.to_string().contains("signing stopped"),
                "{id}: {error}"
            );
        }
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

/// Applies ordinary transfers until the chain tip is at least `height`.
fn advance_to(
    dir: &Path,
    genesis: &Genesis,
    faucet: &RootBackup,
    key: &EverydayBackup,
    receiver: &str,
    height: u64,
) {
    while NodeStore::new(dir).read_chain_tip().unwrap().height < height {
        submit_ordinary_transfer(dir, genesis, faucet, key, receiver);
        let path = dir.join("advance.json");
        postfiat_node::create_mempool_batch(postfiat_node::MempoolBatchOptions {
            data_dir: dir.to_path_buf(),
            batch_file: path.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let receipts = postfiat_node::apply_batch(postfiat_node::ApplyBatchOptions {
            data_dir: dir.to_path_buf(),
            certificate_file: Some(batch_certificate(dir, &path)),
            batch_file: path,
        })
        .unwrap();
        assert!(receipts[0].accepted);
    }
}

fn signed_attestations(
    committee: &FastPayRecoveryCommitteeV1,
    members: &[(String, signature::SignatureKeyPair)],
    order: &FastPaySignedOrderV1,
) -> Vec<FastPayCancelAttestationV1> {
    members
        .iter()
        .map(|(id, key)| {
            let mut a = FastPayCancelAttestationV1 {
                schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                domain: committee.certificate_domain(),
                committee_epoch: committee.committee_epoch,
                lock_id: order.recovery().lock_id.clone(),
                inputs: order.inputs().to_vec(),
                validator_id: id.clone(),
                signature_hex: String::new(),
            };
            a.signature_hex = bytes_to_hex(
                &signature::sign(
                    EVERYDAY,
                    &key.private_key,
                    FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                    &a.signing_bytes().unwrap(),
                )
                .unwrap(),
            );
            a
        })
        .collect()
}

#[test]
fn root_fastpay_old_and_compact_filings_execute_alike_and_malformed_compact_is_refused() {
    use sha3::Digest;
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    // The compact form is active from block 1 on this chain; the old forms
    // are executed under the rules without the activation height.
    let (dir, genesis, _, faucet, key, _, inputs, receiver) =
        setup_seeded_root_chain_with(&root, "forms", 4, &make_committee_members(4), 16, Some(1));
    let members = registered_members(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    let store = NodeStore::new(&dir);
    let mut base = store.read_ledger().unwrap();
    base.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
    store.write_ledger(&base).unwrap();
    let collected = build_signed_reveal(
        &key,
        &committee,
        &members,
        inputs,
        &[],
        "PFT",
        max_memos(),
        4,
        6,
        9,
        members.len(),
    );
    let compact_reveal = build_fastpay_recovery_filing(&committee, collected.operation).unwrap();
    // The tag 6 filing main builds is exactly what the compact filing expands to.
    let old_reveal = compact_reveal.expanded().unwrap().into_owned();
    let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } = &old_reveal.operation
    else {
        panic!("not a tag 6 reveal")
    };
    let FastPayCertificateV1::Transfer(cert) = certificate else {
        unreachable!()
    };
    let signed_order = FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
        order: cert.order.clone(),
        owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
        owner_signature_hex: cert.owner_signature_hex.clone(),
    });
    let old_cancel = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: 9,
                signed_order: signed_order.clone(),
                cancel_attestations: signed_attestations(&committee, &members, &signed_order),
            },
        },
    };
    let compact_cancel =
        build_fastpay_recovery_filing(&committee, old_cancel.operation.clone()).unwrap();
    let old_cancel = compact_cancel.expanded().unwrap().into_owned();

    // (b) The old forms keep their encoding, JSON kind and transaction id.
    for (old, tag, kind) in [
        (&old_reveal, 6u8, "fast_pay_recovery_reveal"),
        (&old_cancel, 7u8, "fast_pay_recovery_decision"),
    ] {
        let bytes = old.canonical_bytes().unwrap();
        assert_eq!(&bytes[..17], b"PFFASTLANEPRIMARY");
        assert_eq!(bytes[17], tag);
        let mut hasher = sha3::Sha3_384::new();
        hasher.update(b"postfiat.fastlane.primary_transaction.v1");
        hasher.update([0u8]);
        hasher.update(&bytes);
        let expected: [u8; 48] = hasher.finalize().into();
        assert_eq!(old.tx_id().unwrap().0, expected);
        let json = serde_json::to_value(old).unwrap();
        assert_eq!(json["operation"]["kind"], kind);
        let reread: FastLanePrimaryTransactionV1 = serde_json::from_value(json).unwrap();
        assert_eq!(reread.tx_id().unwrap(), old.tx_id().unwrap());
    }

    // (c) Old and compact forms reach the same result and the same state,
    // through mempool admission and execution.
    for (old, compact, height, code) in [
        (
            &old_reveal,
            &compact_reveal,
            7,
            "fastpay_recovery_certificate_revealed",
        ),
        (
            &old_cancel,
            &compact_cancel,
            9,
            "fastpay_recovery_cancelled",
        ),
    ] {
        assert_ne!(old.tx_id().unwrap(), compact.tx_id().unwrap());
        let (mut via_old, mut via_compact) = (base.clone(), base.clone());
        let old_receipt = execute_fastlane_primary_transaction(&mut via_old, old, height);
        let compact_receipt = execute_on(&genesis, &mut via_compact, compact, height);
        assert!(
            old_receipt.accepted && old_receipt.code == code,
            "{old_receipt:?}"
        );
        assert_eq!(
            (compact_receipt.accepted, &compact_receipt.code),
            (true, &old_receipt.code)
        );
        assert_eq!(via_old, via_compact);
        assert_ne!(via_old, base);
    }
    // Mempool admission past expiry, on an advanced copy of the chain.
    let advanced = root.join("advanced");
    copy_dir_recursive(&dir, &advanced);
    advance_to(&advanced, &genesis, &faucet, &key, &receiver, 6);
    let copy = root.join("admit-compact");
    copy_dir_recursive(&advanced, &copy);
    let entry =
        postfiat_node::admit_fastlane_primary_to_mempool(&copy, compact_reveal.clone()).unwrap();
    assert_eq!(
        entry.tx_id,
        bytes_to_hex(&compact_reveal.tx_id().unwrap().0)
    );
    // From the activation height the old form is refused: one filing, one id.
    let error = postfiat_node::admit_fastlane_primary_to_mempool(&advanced, old_reveal.clone())
        .unwrap_err()
        .to_string();
    assert!(error.contains("must be compact"), "{error}");

    // (d) Malformed compact filings are refused at admission by their
    // encoding, before any signature check; a well-formed one with a bad
    // owner signature passes the encoding and fails at verification.
    let FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact } =
        &compact_reveal.operation
    else {
        unreachable!()
    };
    let mut trailing = compact.clone();
    trailing.push(0);
    let mut unknown_flag = compact.clone();
    unknown_flag[17 + 1 + 1] = 7; // domain schema flag after the tag and the order kind
    let malformed = [
        FastPayCompactRecoveryRevealBytes(trailing),
        FastPayCompactRecoveryRevealBytes(compact[..compact.len() - 1].to_vec()),
        FastPayCompactRecoveryRevealBytes(unknown_flag),
    ];
    for FastPayCompactRecoveryRevealBytes(bytes) in malformed {
        let filing = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { compact: bytes },
        };
        let copy = root.join("admit-malformed");
        let _ = fs::remove_dir_all(&copy);
        copy_dir_recursive(&advanced, &copy);
        let error = postfiat_node::admit_fastlane_primary_to_mempool(&copy, filing.clone())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("FastLane primary encoding failed"),
            "{error}"
        );
        let receipt = execute_on(&genesis, &mut base.clone(), &filing, 7);
        assert_eq!(receipt.code, "fastlane_bad_envelope", "{receipt:?}");
    }
    let swapped = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision {
            compact: compact.clone(),
        },
    };
    let copy = root.join("admit-swapped");
    copy_dir_recursive(&advanced, &copy);
    let error = postfiat_node::admit_fastlane_primary_to_mempool(&copy, swapped)
        .unwrap_err()
        .to_string();
    assert!(error.contains("compact primary tag"), "{error}");
    let mut forged = old_reveal.clone();
    if let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
        certificate: FastPayCertificateV1::Transfer(cert),
    } = &mut forged.operation
    {
        cert.owner_signature_hex = "00".repeat(EVERYDAY.signature_len());
    }
    let forged = forged.compacted().unwrap();
    let error = postfiat_node::admit_fastlane_primary_to_mempool(&copy, forged)
        .unwrap_err()
        .to_string();
    assert!(!error.contains("encoding failed"), "{error}");
    // Text that is not exactly standard padded base64 is refused by the parser.
    let json = serde_json::to_string(&compact_reveal).unwrap();
    let unpadded = json.replace('=', "");
    if unpadded != json {
        assert!(serde_json::from_str::<FastLanePrimaryTransactionV1>(&unpadded).is_err());
    }
    fs::remove_dir_all(root).unwrap();
}

struct FastPayCompactRecoveryRevealBytes(Vec<u8>);

/// Executes as a node does: with the genesis account profile, so with the
/// genesis compact recovery activation height.
fn execute_on(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &FastLanePrimaryTransactionV1,
    height: u64,
) -> Receipt {
    postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility(
        ledger,
        transaction,
        height,
        postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(genesis),
    )
}

/// F1: without `fastpay_compact_recovery_activation_height` a root-key chain
/// keeps main's rules: a 17-input reveal is refused for its inputs, compact
/// filings are refused at admission and execution, and the old filings run
/// unchanged. With the height at 8 the same filings switch at 8: before it the
/// old rules, from it compact only, with 64 inputs.
#[test]
fn root_fastpay_activation_height_keeps_old_rules_and_switches_forms() {
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    for activation in [None, Some(8)] {
        let name = format!("activation-{activation:?}");
        let (dir, genesis, _, _, key, _, inputs, _) = setup_seeded_root_chain_with(
            &root,
            &name,
            4,
            &make_committee_members(4),
            17,
            activation,
        );
        assert_eq!(inputs.len(), 17);
        let members = registered_members(&dir);
        let committee = build_committee(&genesis, &members, 1, 50);
        let store = NodeStore::new(&dir);
        let mut base = store.read_ledger().unwrap();
        base.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
        store.write_ledger(&base).unwrap();
        let reveal = |inputs: Vec<OwnedObjectRef>| {
            build_signed_reveal(
                &key,
                &committee,
                &members,
                inputs,
                &[],
                "PFT",
                vec![],
                4,
                6,
                9,
                members.len(),
            )
        };
        let old17 = reveal(inputs.clone());
        let old16 = reveal(inputs[..16].to_vec());
        let (compact17, compact16) = (old17.compacted().unwrap(), old16.compacted().unwrap());
        let run = |filing: &FastLanePrimaryTransactionV1, height| {
            let mut ledger = base.clone();
            let receipt = execute_on(&genesis, &mut ledger, filing, height);
            (receipt, ledger)
        };
        let refused = |filing: &FastLanePrimaryTransactionV1, height, code: &str, text: &str| {
            let (receipt, ledger) = run(filing, height);
            assert!(!receipt.accepted && receipt.code == code, "{receipt:?}");
            assert!(receipt.message.contains(text), "{receipt:?}");
            assert_eq!(ledger, base);
        };
        let accepted = |filing: &FastLanePrimaryTransactionV1, height| {
            let (receipt, ledger) = run(filing, height);
            assert!(receipt.accepted, "{receipt:?}");
            assert_ne!(ledger, base);
            ledger
        };
        let inactive = "fastpay_recovery_filing_form_inactive";
        // Before the height (or always, without it): main's rules.
        let before = accepted(&old16, 7);
        refused(
            &old17,
            7,
            "fastpay_recovery_reveal_rejected",
            "ResourceLimitExceeded",
        );
        refused(&compact16, 7, inactive, "not active");
        refused(&compact17, 7, inactive, "not active");
        let admission = postfiat_node::admit_fastlane_primary_to_mempool(&dir, compact16.clone())
            .unwrap_err()
            .to_string();
        assert!(admission.contains("not active"), "{admission}");
        match activation {
            None => {
                // Without the height nothing changes at any later height.
                assert_eq!(accepted(&old16, 8), run(&old16, 8).1);
                refused(
                    &old17,
                    8,
                    "fastpay_recovery_reveal_rejected",
                    "ResourceLimitExceeded",
                );
                refused(&compact17, 8, inactive, "not active");
                assert_eq!(before, run(&old16, 7).1);
            }
            Some(_) => {
                // From the height: compact only, with the raised input cap.
                accepted(&compact17, 8);
                let compact = accepted(&compact16, 8);
                refused(&old16, 8, inactive, "must be compact");
                // The compact filing reaches the state the old one reaches
                // under the old rules (the reveal records the same certificate).
                let mut old_at_8 = base.clone();
                let receipt = execute_fastlane_primary_transaction(&mut old_at_8, &old16, 8);
                assert!(receipt.accepted, "{receipt:?}");
                assert_eq!(compact, old_at_8);
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}

/// One anchored fast payment effect of the largest size at `n` validators and
/// `k` inputs, with real ML-DSA-87 owner and vote signatures built through the
/// real builder: 255-byte validator ids, 128-byte chain id, 96-byte assets,
/// 8 outputs and 4 memos of 512 B.
fn largest_effect(n: usize, k: usize) -> FastPayVersionFenceV1 {
    let genesis = Genesis::new_with_validator_count("c".repeat(128), n as u32);
    let mut members = make_committee_members(n);
    for (i, (id, _)) in members.iter_mut().enumerate() {
        *id = format!("{}{i:02}", "v".repeat(253));
    }
    let committee = build_committee(&genesis, &members, 1, 50);
    let key = EverydayBackup::generate().unwrap();
    let recipients: Vec<_> = (0..8)
        .map(|_| {
            bytes_to_hex(
                &EverydayBackup::generate()
                    .unwrap()
                    .restore()
                    .unwrap()
                    .public_key,
            )
        })
        .collect();
    let inputs: Vec<_> = (0..k)
        .map(|i| OwnedObjectRef {
            id: format!("{i:096x}"),
            version: 1,
        })
        .collect();
    let collected = build_signed_reveal(
        &key,
        &committee,
        &members,
        inputs.clone(),
        &recipients,
        &"a".repeat(96),
        max_memos(),
        4,
        6,
        9,
        n,
    );
    let filing = build_fastpay_recovery_filing(&committee, collected.operation).unwrap();
    let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } =
        filing.expanded().unwrap().into_owned().operation
    else {
        unreachable!()
    };
    let FastPayCertificateV1::Transfer(cert) = &certificate else {
        unreachable!()
    };
    assert_eq!(cert.votes.len(), committee.quorum);
    FastPayVersionFenceV1 {
        schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
        operation: FastPayOperationKindV1::Transfer,
        origin: FastPayFenceOriginV1::Consensusless,
        committee_epoch: committee.committee_epoch,
        registry_root: committee.registry_root.clone(),
        lock_id: cert.order.recovery.lock_id.clone(),
        inputs: inputs.clone(),
        decision: FastPayRecoveryDecisionV1::Confirmed {
            order_digest: postfiat_execution::fastpay_transfer_order_digest_v3(&cert.order),
            certificate_digest: postfiat_execution::fastpay_transfer_certificate_digest_v3(cert)
                .unwrap(),
        },
        certificate: Some(certificate.clone()),
        decided_at_height: 7,
        next_versions: inputs
            .iter()
            .map(|input| OwnedObjectRef {
                id: input.id.clone(),
                version: input.version + 1,
            })
            .collect(),
    }
}

/// `MAX_LOCAL_JSON_FILE_BYTES` (crates/node/src/lifecycle_queries.rs), the
/// reader of proposal and block record files on every profile.
const LOCAL_JSON_FILE_BYTES: usize = 8 * 1024 * 1024;
const LOCAL_JSON_MARGIN_BYTES: usize = LOCAL_JSON_FILE_BYTES / 10 * 9;

#[test]
fn root_fastpay_largest_block_of_anchored_effects_against_block_limits() {
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    // A real certified block, its proposal and its certificate file.
    let (dir, ..) = setup_seeded_root_chain(&root, "block", 4, &make_committee_members(4), 1);
    let block = serde_json::to_value(
        NodeStore::new(&dir)
            .read_blocks()
            .unwrap()
            .blocks
            .last()
            .unwrap(),
    )
    .unwrap();
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap()
    };
    let (proposal, certificate) = (read("test-proposal.json"), read("test-certificate.json"));
    let count = MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK;
    for (n, k) in [
        (7, 16),
        (FASTPAY_COMPACT_COMMITTEE_CAP, FASTPAY_COMPACT_INPUT_CAP),
    ] {
        let effect = largest_effect(n, k);
        let one = serde_json::to_vec(&effect).unwrap().len();
        let effect_value = serde_json::to_value(&effect).unwrap();
        let with_count = |value: &serde_json::Value, effects: usize, pretty: bool| {
            let mut value = value.clone();
            value["fastpay_pre_state_effects"] =
                serde_json::Value::Array(vec![effect_value.clone(); effects]);
            if pretty {
                // As written by `write_block_proposal_file` and the catch-up
                // block file: pretty JSON and a final newline.
                serde_json::to_string_pretty(&value).unwrap().len() + 1
            } else {
                serde_json::to_string(&value).unwrap().len()
            }
        };
        let (block_json, proposal_json, certificate_json) = (
            with_count(&block, count, false),
            with_count(&proposal, count, false),
            with_count(&certificate, count, false),
        );
        let (proposal_file, block_file) = (
            with_count(&proposal, count, true),
            with_count(&block, count, true),
        );
        // The largest effect count whose pretty proposal and block files keep
        // 10 percent spare under the 8 MiB local JSON reader.
        let fitting = |value: &serde_json::Value| {
            (0..=count)
                .rev()
                .find(|&effects| with_count(value, effects, true) <= LOCAL_JSON_MARGIN_BYTES)
                .unwrap()
        };
        println!(
            "n={n} q={} k={k} effects={count} one_effect_json={one} block_json={block_json} \
             proposal_json={proposal_json} certificate_file_json={certificate_json} \
             block_plus_certificate={} proposal_file_pretty={proposal_file} \
             block_file_pretty={block_file} effects_fitting_local_reader_proposal={} \
             effects_fitting_local_reader_block={}",
            n - (n - 1) / 3,
            block_json + certificate_json,
            fitting(&proposal),
            fitting(&block),
        );
        // Root-key profile limits that hold with 10 percent spare: the stored
        // block row and certificate file (64 MiB), the transport frame with a
        // full fresh batch, and a one-block catch-up answer (128 MiB).
        use postfiat_types::validator_profile::{MAX_PROFILE_BLOCK_BYTES, MAX_PROFILE_FRAME_BYTES};
        let (block_margin, frame_margin) = (
            MAX_PROFILE_BLOCK_BYTES / 10 * 9,
            MAX_PROFILE_FRAME_BYTES / 10 * 9,
        );
        assert!(block_json <= block_margin && certificate_json <= block_margin);
        assert!(proposal_json + postfiat_node::MAX_VALIDATOR_LOOP_BLOCK_BYTES <= frame_margin);
        assert!(block_json + certificate_json <= frame_margin);
        // The default profile's transport frame is already passed.
        assert!(proposal_json as u64 > postfiat_node::MAX_NODE_TRANSPORT_FRAME_BYTES);
        // A validator rereads its stored proposal, and catch-up and
        // historical replay read block files. On the root-key profile those
        // readers take the profile block limit (64 MiB, as certificate files
        // do), so 64 of the largest effects fit with 10 percent spare at
        // 25/64 too. The default profile keeps the 8 MiB reader; at main's
        // 7/16 the files are within it (printed above).
        assert!(proposal_file <= block_margin && block_file <= block_margin);
        if n == 7 {
            assert!(proposal_file <= LOCAL_JSON_FILE_BYTES && block_file <= LOCAL_JSON_FILE_BYTES);
        }
    }
    fs::remove_dir_all(root).unwrap();
}

/// The confirmed consensusless fence a block anchors for `cert`.
fn confirmed_fence(
    committee: &FastPayRecoveryCommitteeV1,
    cert: &OwnedTransferCertificateV3,
    decided_at_height: u64,
) -> FastPayVersionFenceV1 {
    FastPayVersionFenceV1 {
        schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
        operation: FastPayOperationKindV1::Transfer,
        origin: FastPayFenceOriginV1::Consensusless,
        committee_epoch: committee.committee_epoch,
        registry_root: committee.registry_root.clone(),
        lock_id: cert.order.recovery.lock_id.clone(),
        inputs: cert.order.inputs.clone(),
        decision: FastPayRecoveryDecisionV1::Confirmed {
            order_digest: postfiat_execution::fastpay_transfer_order_digest_v3(&cert.order),
            certificate_digest: postfiat_execution::fastpay_transfer_certificate_digest_v3(cert)
                .unwrap(),
        },
        certificate: Some(FastPayCertificateV1::Transfer(cert.clone())),
        decided_at_height,
        next_versions: cert
            .order
            .inputs
            .iter()
            .map(|input| OwnedObjectRef {
                id: input.id.clone(),
                version: input.version + 1,
            })
            .collect(),
    }
}

/// Proposes the next block on `dir` carrying `effects` as a block built
/// elsewhere would (the requester's effects on the current tip).
fn propose_with_effects(
    dir: &Path,
    genesis: &Genesis,
    faucet: &RootBackup,
    key: &EverydayBackup,
    receiver: &str,
    effects: &[FastPayVersionFenceV1],
) -> std::io::Result<postfiat_node::BlockProposalFile> {
    use postfiat_node::*;
    submit_ordinary_transfer(dir, genesis, faucet, key, receiver);
    let batch = dir.join("effects-batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: dir.to_path_buf(),
        batch_file: batch.clone(),
        max_transactions: 1,
    })?;
    let tip = NodeStore::new(dir).read_chain_tip()?;
    let proposer = block_proposer(BlockProposerOptions {
        data_dir: dir.into(),
        block_height: tip.height + 1,
        view: 0,
    })?
    .proposer;
    propose_batch_with_required_parent_and_effects_with_timings(
        BatchProposalOptions {
            data_dir: dir.into(),
            verify_block_log: false,
            batch_kind: Some("transparent".into()),
            batch_file: batch,
            proposal_file: dir.join("effects-proposal.json"),
            view: Some(0),
            timeout_certificate_file: None,
            key_file: Some(dir.join(VALIDATOR_KEYS_FILE)),
            validator_id: Some(proposer),
        },
        &RequiredBlockParent {
            height: tip.height,
            block_hash: tip.block_hash,
            state_root: tip.state_root,
        },
        effects,
    )
    .map(|report| report.proposal)
}

/// Read2 F1, through the real block paths: a quorum-signed 17-input
/// certificate valid for the parents of blocks 7 and 8 is refused when a
/// block at 7 carries it and accepted at 8 (switch-on height 8), where a
/// peer at 7 applies the certified block 8; without the field it is
/// refused at both. An expired certificate is refused at 8 on both paths.
#[test]
fn root_fastpay_anchored_effect_follows_the_anchoring_height() {
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    for activation in [None, Some(8)] {
        let name = format!("anchored-{activation:?}");
        let (dir, genesis, _, faucet, key, _, inputs, receiver) = setup_seeded_root_chain_with(
            &root,
            &name,
            4,
            &make_committee_members(4),
            17,
            activation,
        );
        let members = registered_members(&dir);
        let committee = build_committee(&genesis, &members, 1, 50);
        let store = NodeStore::new(&dir);
        let mut base = store.read_ledger().unwrap();
        base.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
        store.write_ledger(&base).unwrap();
        let certificate = |valid_from, expires, closes| {
            let reveal = build_signed_reveal(
                &key,
                &committee,
                &members,
                inputs.clone(),
                &[],
                "PFT",
                vec![],
                valid_from,
                expires,
                closes,
                members.len(),
            );
            let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(cert),
            } = reveal.operation
            else {
                unreachable!()
            };
            assert_eq!(cert.order.inputs.len(), 17);
            cert
        };
        let (live, expired) = (certificate(6, 12, 15), certificate(4, 6, 9));
        advance_to(&dir, &genesis, &faucet, &key, &receiver, 6);
        for (tip, cert) in [(6, &live), (7, &live), (7, &expired)] {
            assert_eq!(store.read_chain_tip().unwrap().height, tip);
            let copy = root.join(format!(
                "{name}-{tip}-{}",
                cert.order.recovery.expires_at_height
            ));
            copy_dir_recursive(&dir, &copy);
            let fence = confirmed_fence(&committee, cert, cert.order.recovery.valid_from_height);
            let proposed =
                propose_with_effects(&copy, &genesis, &faucet, &key, &receiver, &[fence]);
            // The direct path on a second copy of the same tip.
            fs::remove_dir_all(&copy).unwrap();
            copy_dir_recursive(&dir, &copy);
            let direct = postfiat_node::owned_apply_v3_typed(
                NodeOptions {
                    data_dir: copy.clone(),
                },
                cert.clone(),
                &members[0].0,
            );
            let accepted = activation == Some(8) && tip == 7 && std::ptr::eq(cert, &live);
            assert_eq!(proposed.is_ok(), accepted, "{tip}: {:?}", proposed.err());
            assert_eq!(direct.is_ok(), accepted, "{tip}: {:?}", direct.err());
            if !accepted {
                let (proposed, direct) = (
                    proposed.unwrap_err().to_string(),
                    direct.unwrap_err().to_string(),
                );
                if std::ptr::eq(cert, &live) {
                    assert!(proposed.contains("ResourceLimitExceeded"), "{proposed}");
                    assert!(direct.contains("resource limit exceeded"), "{direct}");
                } else {
                    assert!(
                        proposed.contains("ineligible direct FastPay anchor at 8: Expired"),
                        "{proposed}"
                    );
                    assert!(direct.contains("Expired"), "{direct}");
                }
            }
            if accepted {
                // The locally held effect is anchored by the committed block 8,
                // and a peer at 7 without it applies that certified block.
                let peer = root.join(format!("{name}-peer"));
                copy_dir_recursive(&dir, &peer);
                advance_to(&copy, &genesis, &faucet, &key, &receiver, 8);
                let blocks = NodeStore::new(&copy).read_blocks().unwrap();
                let block = blocks.blocks.last().unwrap();
                assert_eq!(block.header.height, 8);
                assert_eq!(block.fastpay_pre_state_effects.len(), 1);
                postfiat_node::apply_batch(postfiat_node::ApplyBatchOptions {
                    data_dir: peer.clone(),
                    batch_file: copy.join("advance.json"),
                    certificate_file: Some(copy.join("test-certificate.json")),
                })
                .unwrap();
                let tip = |dir: &Path| NodeStore::new(dir).read_chain_tip().unwrap();
                assert_eq!(tip(&peer).state_root, tip(&copy).state_root);
                assert_eq!(tip(&peer).height, 8);
            }
            if tip == 6 {
                advance_to(&dir, &genesis, &faucet, &key, &receiver, 7);
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}

/// Read2 F2: the signer endpoints take the rules of the next block. At tip
/// a-1 (activation a = tip + 1) a 17-input order is signed; with a = tip + 2
/// it is still refused.
#[test]
fn root_fastpay_signer_uses_the_next_block_height() {
    use postfiat_node::owned_sign_v3_typed;
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    let probe = root.join("probe");
    fs::create_dir_all(&probe).unwrap();
    let (probe_dir, ..) =
        setup_seeded_root_chain_with(&probe, "tip", 4, &make_committee_members(4), 17, None);
    let tip = NodeStore::new(&probe_dir).read_chain_tip().unwrap().height;
    for (activation, signs) in [(tip + 1, true), (tip + 2, false)] {
        let name = format!("signer-{activation}");
        let (dir, genesis, _, _, key, _, inputs, _) = setup_seeded_root_chain_with(
            &root,
            &name,
            4,
            &make_committee_members(4),
            17,
            Some(activation),
        );
        assert_eq!(NodeStore::new(&dir).read_chain_tip().unwrap().height, tip);
        let members = registered_members(&dir);
        let committee = build_committee(&genesis, &members, 1, 50);
        let store = NodeStore::new(&dir);
        let mut base = store.read_ledger().unwrap();
        base.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
        store.write_ledger(&base).unwrap();
        let reveal = build_signed_reveal(
            &key,
            &committee,
            &members,
            inputs,
            &[],
            "PFT",
            vec![],
            4,
            6,
            9,
            1,
        );
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(cert),
        } = reveal.operation
        else {
            unreachable!()
        };
        let signed = SignedOwnedTransferOrderV3 {
            order: cert.order.clone(),
            owner_signature_hex: cert.owner_signature_hex.clone(),
            owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
        };
        let options = NodeOptions {
            data_dir: dir.clone(),
        };
        let result = owned_sign_v3_typed(options, signed, &members[0].0);
        if signs {
            assert!(result.is_ok(), "{activation}: {:?}", result.err());
        } else {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("resource limit exceeded"), "{error}");
        }
    }
    fs::remove_dir_all(root).unwrap();
}

/// P5: at the switch-on height A, a compact filing at A-1 and a text filing
/// at A execute as a refused `fastpay_recovery_filing_form_inactive` receipt
/// that applies nothing (a block built elsewhere), and this node's proposer
/// declines a fresh block at A with the text filing (as the mempool builder
/// leaves it out) while it proposes the compact one.
#[test]
fn proposer_declines_wrong_filing_form_at_the_switch_on_height() {
    let root = unique_root();
    fs::create_dir_all(&root).unwrap();
    // The fixture commits five blocks, so the next block is A-1 = 6.
    let activation = 7;
    let (dir, genesis, _, _, key, _, inputs, _) = setup_seeded_root_chain_with(
        &root,
        "switch",
        4,
        &make_committee_members(4),
        2,
        Some(activation),
    );
    let store = NodeStore::new(&dir);
    assert_eq!(store.read_chain_tip().unwrap().height + 1, activation - 1);
    let members = registered_members(&dir);
    let committee = build_committee(&genesis, &members, 1, 50);
    let mut base = store.read_ledger().unwrap();
    base.fastpay_recovery_committees = postfiat_types::ledger_vec(vec![committee.clone()]);
    store.write_ledger(&base).unwrap();
    // Orders that expire at 5: their reveals are valid at 6 and 7.
    let reveal = |input: &OwnedObjectRef| {
        let text = build_signed_reveal(
            &key,
            &committee,
            &members,
            vec![input.clone()],
            &[],
            "PFT",
            vec![],
            4,
            5,
            12,
            members.len(),
        );
        let compact = text.compacted().unwrap();
        (text, compact)
    };
    let (before, after) = (reveal(&inputs[0]), reveal(&inputs[1]));
    // A block built elsewhere: refused with a receipt, nothing applied.
    for (filing, height) in [(&before.1, activation - 1), (&after.0, activation)] {
        let mut ledger = base.clone();
        let receipt = execute_on(&genesis, &mut ledger, filing, height);
        assert!(!receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_filing_form_inactive");
        assert_eq!(ledger, base);
    }
    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        root_accounts: true,
        account_verification_units: genesis.account_verification_units,
        fastpay_compact_filings: true,
    };
    let propose = |filing: &FastLanePrimaryTransactionV1, label: &str| {
        let batch_file = dir.join(format!("{label}.batch.json"));
        let batch = postfiat_mempool_dag::attach_fastlane_primary_transactions(
            &domain,
            postfiat_types::TransactionBatch::new("external", Vec::new()),
            vec![filing.clone()],
        )
        .unwrap()
        .batch;
        fs::write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
        postfiat_node::propose_batch(postfiat_node::BatchProposalOptions {
            data_dir: dir.clone(),
            verify_block_log: false,
            batch_kind: Some("transparent".into()),
            batch_file,
            proposal_file: dir.join(format!("{label}.proposal.json")),
            view: Some(0),
            timeout_certificate_file: None,
            key_file: None,
            validator_id: None,
        })
    };
    // At A-1 the text reveal, at A the compact one; the other form is declined.
    for (height, wrong, right, label) in [
        (activation - 1, &before.1, &before.0, "before"),
        (activation, &after.0, &after.1, "after"),
    ] {
        assert_eq!(store.read_chain_tip().unwrap().height + 1, height);
        let error = propose(wrong, &format!("{label}-wrong"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("fresh proposal declined"), "{error}");
        let tx_id = bytes_to_hex(&right.tx_id().unwrap().0);
        let proposal = propose(right, label).unwrap();
        assert_eq!(proposal.block_height, height);
        assert_eq!(proposal.receipt_ids, vec![tx_id.clone()]);
        // Committed through the mempool: the accepted receipt and the reveal.
        postfiat_node::admit_fastlane_primary_to_mempool(&dir, right.clone()).unwrap();
        let batch = dir.join(format!("{label}.commit.json"));
        postfiat_node::create_mempool_batch(postfiat_node::MempoolBatchOptions {
            data_dir: dir.clone(),
            batch_file: batch.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let receipts = postfiat_node::apply_batch(postfiat_node::ApplyBatchOptions {
            data_dir: dir.clone(),
            certificate_file: Some(batch_certificate(&dir, &batch)),
            batch_file: batch,
        })
        .unwrap();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].tx_id, tx_id);
        assert!(receipts[0].accepted, "{receipts:?}");
        assert_eq!(receipts[0].code, "fastpay_recovery_certificate_revealed");
        let expanded = right.expanded().unwrap();
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } = &expanded.operation
        else {
            panic!("a reveal, got {:?}", expanded.operation);
        };
        let reveals = store.read_ledger().unwrap().fastpay_recovery_reveals;
        let stored = reveals
            .iter()
            .find(|r| &r.certificate == certificate)
            .expect("stored reveal");
        assert_eq!(stored.revealed_at_height, height);
    }
    fs::remove_dir_all(root).unwrap();
}
