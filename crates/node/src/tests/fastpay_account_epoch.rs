use super::fastpay_payment_safety::{
    commit_fastlane_primary_for_test, copy_fastpay_node_dir, rewrite_fastpay_node_id,
};
use super::*;
use postfiat_crypto_provider::signature;
use postfiat_rpc_sdk::root_accounts::{
    sign_control, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::{
    root_accounts::{everyday_lane_context, ChainHash, RootAddress, EVERYDAY},
    *,
};

pub(super) mod registrations {
    include!("../../../types/test_support/validator_registrations.rs");
}

fn certify(dir: &Path, batch: &Path, kind: &str) -> PathBuf {
    super::genesis_external_lane_tests::release_path::signed_batch_certificate(
        dir, batch, "epoch", kind, &dir.join(VALIDATOR_KEYS_FILE),
    )
}

fn commit_control(dir: &Path, signed: &str) {
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: dir.to_owned(),
        signed_asset_transaction_json: signed.to_string(),
    })
    .unwrap();
    let batch_file = dir.join("control.batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: dir.to_owned(),
        batch_file: batch_file.clone(),
        max_transactions: 1,
    })
    .unwrap();
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: dir.to_owned(),
        certificate_file: Some(certify(dir, &batch_file, BATCH_KIND_TRANSPARENT)),
        batch_file,
    })
    .unwrap();
    assert_eq!(receipts.len(), 1);
    assert!(receipts[0].accepted, "{receipts:?}");
}

#[test]
fn six_member_fastpay_certificate_survives_root_key_replacement() {
    exercise_epoch(false, false);
}

#[test]
fn six_member_replay_and_restart_recovery() {
    exercise_epoch(true, false);
}

#[test]
fn owned_deposit_settlement_window_boundary() {
    exercise_epoch(false, true);
}

#[test]
#[ignore = "started by the six-member fixture"]
fn replay_and_restart_recovery() {
    let dir = PathBuf::from(std::env::var_os("POSTFIAT_TEST_RESTART_DIR").unwrap());
    let cert_json = fs::read_to_string(dir.join("retry-certificate.json")).unwrap();
    let cert: OwnedUnwrapCertificateV3 = serde_json::from_str(&cert_json).unwrap();
    let recovered = read_fastpay_ledger(&NodeStore::new(&dir)).unwrap();
    assert_eq!(recovered.account(&cert.order.to_address).unwrap().balance, 98);
    assert_eq!(recovered.fastpay_version_fences.iter().filter(|f| f.lock_id == cert.order.recovery.lock_id).count(), 1);
    let retry = owned_unwrap_apply_report(NodeOptions {data_dir: dir.clone()}, &cert_json).unwrap();
    assert_eq!((retry.quorum, retry.credited), (5, 0));
    fs::write(dir.join("restart-verified"), b"ok").unwrap();
}

fn exercise_epoch(transactional: bool, deposit_only: bool) {
    let root_dir = unique_test_dir("fastpay-account-epoch");
    fs::create_dir_all(&root_dir).unwrap();
    let first = root_dir.join("validator-0");
    let mut genesis = Genesis::new_with_validator_count("postfiat-epoch-test", 6);
    genesis.ordered_history_v2_activation_height = transactional.then_some(1);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (council, members) = registrations::register(&mut genesis).unwrap();
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let root = RootBackup::generate(&domain).unwrap();
    let public_file = root_dir.join("faucet-public.json");
    atomic_write(
        &public_file,
        serde_json::to_vec(&serde_json::json!({"address":root.address.to_string(),
        "public_key_hex":bytes_to_hex(&root.public_key(&domain).unwrap())}))
        .unwrap(),
    )
    .unwrap();
    init_with_genesis_and_faucet(
        first.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::PublicAccountFile(public_file),
    )
    .unwrap();
    let validators = local_validator_ids(6).unwrap();
    let keys = ValidatorKeyFile { validators: validators.iter().zip(members).map(|(id,(key,_,_))| ValidatorKeyRecord {
        node_id:id.clone(), algorithm_id:key.scheme.algorithm_id().into(), public_key_hex:bytes_to_hex(&key.public_key),
        private_key_hex:bytes_to_hex(&key.private_key),
    }).collect() };
    write_validator_key_file(&first.join(VALIDATOR_KEYS_FILE), &keys).unwrap();
    let committee = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        2,
        100,
        keys.validators
            .iter()
            .map(|v| (v.node_id.clone(), v.public_key_hex.clone()))
            .collect(),
        validator_profile::ACTIVE,
    )
    .unwrap();
    let payload = FastPayRecoveryGovernancePayloadV1 {
        policy: FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 2,
            max_validity_blocks: 5,
            max_recovery_blocks: 5,
        },
        committee: committee.clone(),
    };
    let batch_file = root_dir.join("bootstrap.json");
    let mut batch = unsigned_fastpay_recovery_governance_batch(&genesis, payload.clone(), validators.clone(), validators.clone(), 0).unwrap();
    let mut approval = validator_profile::GovernanceBatchApproval {nonce:1,inclusion_height:1,signatures:vec![]};
    let message=approval.signing_message(&genesis,&genesis_hash(&genesis),&batch,"council-0").unwrap();
    approval.signatures.push(validator_profile::Approval {position:0, signature:bytes_to_hex(&signature::sign(council.scheme,&council.private_key,validator_profile::GOVERNANCE_CONTEXT,&message).unwrap())});
    batch.profile_approval=Some(approval);
    atomic_write(&batch_file,serde_json::to_vec(&batch).unwrap()).unwrap();
    let cert = certify(&first, &batch_file, BATCH_KIND_GOVERNANCE);
    assert!(apply_governance_batch(ApplyBatchOptions { data_dir:first.clone(),batch_file,certificate_file:Some(cert) }).unwrap()[0].accepted);
    let old = EverydayBackup::generate().unwrap();
    let replacement = EverydayBackup::generate().unwrap();
    let appoint = sign_control(
        &root,
        &domain,
        Operation::Appoint(old.consent(&domain, root.address, 0).unwrap()),
        1,
        0,
        1500,
    )
    .unwrap();
    commit_control(&first, std::str::from_utf8(&appoint).unwrap());
    let key = old.restore().unwrap();
    let deposit = OwnedDepositV1 {
        domain: FastSwapChainDomainV1 {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
            protocol_version: domain.protocol_version,
        },
        source_address: root.address.to_string(),
        source_pubkey: key.public_key.clone(),
        sequence: 1,
        fee_pft: 1,
        destination_owner_pubkey: key.public_key.clone(),
        asset: "PFT".into(),
        amount_atoms: 100,
        valid_through_height: 12,
        nonce: [42; 32],
    };
    let signature = signature::sign(
        EVERYDAY,
        &key.private_key,
        &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
        &deposit.signing_bytes().unwrap(),
    )
    .unwrap();
    let deposit_tx = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::OwnedDeposit {
            signed: SignedOwnedDepositV1 { deposit, signature, algorithm_id: EVERYDAY.algorithm_id().into() },
        },
    };
    if deposit_only {
        let store = NodeStore::new(&first);
        let base = store.read_ledger().unwrap();
        let height = store.read_chain_tip().unwrap().height + 1;
        for (stop, accepted) in [(height + 2, true), (height + 1, false), (height, false)] {
            let mut ledger = base.clone();
            ledger.fastpay_recovery_policy.as_mut().unwrap().retired_schemes.insert(
                EVERYDAY.algorithm_id().into(), stop,
            );
            let before = ledger.clone();
            let result = crate::execution_actions::execute_fastlane_primary_for_chain(&genesis, &mut ledger, &deposit_tx, height);
            assert_eq!(result.accepted, accepted, "{result:?}");
            if !accepted { assert_eq!(ledger, before); }
        }
        fs::remove_dir_all(root_dir).unwrap();
        return;
    }
    let mut second_deposit = deposit_tx.clone();
    let FastLanePrimaryOperationV1::OwnedDeposit { signed: extra } = &mut second_deposit.operation else { unreachable!() };
    extra.deposit.sequence += 1;
    extra.deposit.nonce = [43; 32];
    extra.signature = signature::sign(EVERYDAY, &key.private_key,
        &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1), &extra.deposit.signing_bytes().unwrap()).unwrap();
    let receipt = commit_fastlane_primary_for_test(&first, "deposit", deposit_tx);
    assert!(receipt.accepted, "{receipt:?}");
    let receipt = commit_fastlane_primary_for_test(&first, "second-deposit", second_deposit);
    assert!(receipt.accepted, "{receipt:?}");
    let store = NodeStore::new(&first);
    let tip = store.read_chain_tip().unwrap().height;
    let input = store.read_ledger().unwrap().owned_objects[0].clone();
    let recipient = RootAddress([37; 32]).to_string();
    let mut order = OwnedUnwrapOrderV3 {
        domain: committee.certificate_domain(),
        recovery: FastPayOrderRecoveryV1 {
            owner_key_epoch: Some(1),
            schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
            committee_epoch: 1,
            lock_id: String::new(),
            valid_from_height: tip,
            expires_at_height: tip + 1,
            recovery_closes_at_height: tip + 3,
        },
        inputs: vec![OwnedObjectRef {
            id: input.id,
            version: input.version,
        }],
        to_address: recipient.clone(),
        asset: "PFT".into(),
        amount: 98,
        fee: 1,
        nonce: 1,
        memos: vec![],
    };
    order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
    let owner_signature_hex = bytes_to_hex(
        &signature::sign(
            EVERYDAY,
            &key.private_key,
            &everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1),
            &postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
        )
        .unwrap(),
    );
    let signed = SignedOwnedUnwrapOrderV3 {
        owner_pubkey_hex: bytes_to_hex(&key.public_key),
        owner_signature_hex,
        order,
    };
    let signed_json = serde_json::to_string(&signed).unwrap();
    let options = |i: usize| NodeOptions {
        data_dir: root_dir.join(&validators[i]),
    };
    let mut votes = Vec::new();
    for (i, id) in validators.iter().enumerate() {
        let opts = options(i);
        if i > 0 {
            copy_fastpay_node_dir(&first, &opts.data_dir);
            rewrite_fastpay_node_id(&opts.data_dir, id);
        }
    }
    for (i, id) in validators.iter().take(committee.quorum).enumerate() {
        votes.push(
            serde_json::from_str(&owned_unwrap_sign_v3(options(i), &signed_json, id).unwrap())
                .unwrap(),
        );
    }
    assert_eq!(votes.len(), 5);
    let cert = OwnedUnwrapCertificateV3 {
        order: signed.order.clone(),
        owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
        owner_signature_hex: signed.owner_signature_hex.clone(),
        votes,
    };
    let cert_json = serde_json::to_string(&cert).unwrap();
    let rotate = String::from_utf8(
        sign_control(
            &root,
            &domain,
            Operation::Replace(replacement.consent(&domain, root.address, 1).unwrap()),
            2,
            1,
            0,
        )
        .unwrap(),
    )
    .unwrap();

    let guard = String::from_utf8(
        postfiat_rpc_sdk::root_accounts::sign_fastpay_guard(&root, &domain, 1, true, 0).unwrap(),
    )
    .unwrap();
    let minority = root_dir.join("minority-replay");
    copy_fastpay_node_dir(&options(4).data_dir, &minority);
    let mut earlier = signed.clone();
    let second = store.read_ledger().unwrap().owned_objects[1].clone();
    earlier.order.inputs = vec![OwnedObjectRef { id: second.id, version: second.version }];
    earlier.order.amount = 30;
    earlier.order.nonce += 10;
    earlier.order.recovery.expires_at_height = tip;
    earlier.order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&earlier.order);
    earlier.owner_signature_hex = bytes_to_hex(&signature::sign(EVERYDAY, &key.private_key,
        &everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1),
        &postfiat_execution::owned_unwrap_v3_signing_bytes(&earlier.order)).unwrap());
    let earlier_json = serde_json::to_string(&earlier).unwrap();
    let votes = validators.iter().take(committee.quorum).enumerate().map(|(i, id)| {
        serde_json::from_str(&owned_unwrap_sign_v3(options(i), &earlier_json, id).unwrap()).unwrap()
    }).collect();
    let earlier_cert = OwnedUnwrapCertificateV3 {
        order: earlier.order, owner_pubkey_hex: earlier.owner_pubkey_hex,
        owner_signature_hex: earlier.owner_signature_hex, votes,
    };
    owned_unwrap_apply_v3(NodeOptions { data_dir: minority.clone() },
        &serde_json::to_string(&earlier_cert).unwrap(), &validators[4]).unwrap();
    owned_unwrap_apply_v3(NodeOptions { data_dir: minority.clone() }, &cert_json, &validators[4]).unwrap();
    let minority_options = || NodeOptions { data_dir: minority.clone() };
    let minority_store = NodeStore::new(&minority);
    assert_eq!(minority_store.transactional_storage_active().unwrap(), transactional);
    let mut local_suffix = read_fastpay_ledger(&minority_store).unwrap();
    assert_eq!(local_suffix.account(&recipient).unwrap().balance, 128);

    // Member zero anchors its applied certificate in the actual replacement block.
    owned_unwrap_apply_v3(options(0), &cert_json, &validators[0]).unwrap();
    for (i, id) in validators.iter().enumerate() {
        commit_control(&options(i).data_dir, if i == 2 { &guard } else { &rotate });
        assert!(owned_unwrap_sign_v3(options(i), &signed_json, id).is_err());
    }
    let canonical_store = NodeStore::new(&options(1).data_dir);
    let canonical = canonical_store.read_blocks().unwrap().blocks.pop().unwrap();
    assert!(canonical.fastpay_pre_state_effects.is_empty());
    let block_file = root_dir.join("canonical-block.json");
    atomic_write(&block_file, serde_json::to_vec(&canonical).unwrap()).unwrap();
    let archive = read_archived_batch_for_block(&canonical_store, &canonical)
        .unwrap()
        .expect("canonical block batch in archive");
    let batch_file = root_dir.join("canonical-batch.json");
    fs::write(&batch_file, archive.payload_json.as_bytes()).unwrap();
    let certificate_file = root_dir.join("canonical-certificate.json");
    reconstruct_block_certificate_from_archive(BlockCertificateFromArchiveOptions {
        data_dir: minority.clone(), block_file: block_file.clone(), batch_file: batch_file.clone(),
        certificate_file: certificate_file.clone(),
    }).unwrap();
    apply_batch_with_replay(ApplyBatchOptions {
        data_dir: minority.clone(), batch_file, certificate_file: Some(certificate_file),
    }, Some(block_file)).unwrap();
    assert!(read_fastpay_ledger(&minority_store).unwrap().account(&recipient).is_none_or(|a| a.balance == 0));
    reconcile_certified_fastpay_pre_state_effects(&minority_store, &mut local_suffix,
        &minority_store.read_shielded().unwrap(), &[]).unwrap();
    assert!(local_suffix.account(&recipient).is_none_or(|a| a.balance == 0));
    owned_unwrap_apply_v3(minority_options(), &cert_json, &validators[4]).unwrap();
    fs::write(minority.join("retry-certificate.json"), &cert_json).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::fastpay_account_epoch::replay_and_restart_recovery", "--ignored"])
        .env("POSTFIAT_TEST_RESTART_DIR", &minority)
        .status().unwrap();
    assert!(status.success());
    assert_eq!(fs::read(minority.join("restart-verified")).unwrap(), b"ok");
    let signed_at = |backup: &EverydayBackup, epoch, start| {
        let mut body = signed.order.clone();
        body.nonce += 1;
        body.recovery.owner_key_epoch = Some(epoch);
        body.recovery.valid_from_height = start;
        body.recovery.lock_id = fastpay_unwrap_lock_id_v1(&body);
        let bytes = postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
            backup,
            epoch,
            "fastpay-unwrap",
            &serde_json::to_vec(&body).unwrap(),
        )
        .unwrap();
        serde_json::from_slice::<SignedOwnedUnwrapOrderV3>(&bytes).unwrap()
    };
    let backdated = serde_json::to_string(&signed_at(&old, 1, tip)).unwrap();
    for (i, id) in validators.iter().enumerate() {
        let error = owned_unwrap_sign_v3(options(i), &backdated, id).unwrap_err();
        assert!(error.to_string().contains("OwnerAuthFailed"), "{error}");
    }
    let fresh = serde_json::to_string(&signed_at(&replacement, 2, tip + 1)).unwrap();
    let conflict = owned_unwrap_sign_v3(options(1), &fresh, &validators[1]).unwrap_err();
    assert!(
        conflict.to_string().contains("locked by a different order"),
        "{conflict}"
    );
    owned_unwrap_sign(options(5), &fresh, &validators[5]).unwrap();

    let guard_only = signed_at(&old, 2, tip + 1);
    let guard_ledger = NodeStore::new(&options(2).data_dir).read_ledger().unwrap();
    let checked = |v: &SignedOwnedUnwrapOrderV3| {
        postfiat_execution::validate_owned_unwrap_v3_admission(
            &guard_ledger,
            v,
            &committee.certificate_domain(),
            1,
            &payload.policy,
            tip + 1,
        )
    };
    checked(&guard_only).unwrap();
    let mut tailed = guard_only;
    tailed
        .owner_signature_hex
        .push_str(&"ab".repeat(postfiat_types::root_accounts::ROOT.signature_len()));
    assert_eq!(checked(&tailed), Err(postfiat_execution::OwnedTransferError::OwnerAuthFailed));
    owned_unwrap_apply_v3(options(2), &cert_json, &validators[2]).unwrap();
    let blocks = store.read_blocks().unwrap();
    assert_eq!(
        blocks
            .blocks
            .last()
            .unwrap()
            .fastpay_pre_state_effects
            .len(),
        1
    );
    assert_eq!(
        store
            .read_ledger()
            .unwrap()
            .account(&recipient)
            .unwrap()
            .balance,
        98
    );
    let rows = account_tx_rows_for_fastpay_effects(
        Some(&store.read_ledger().unwrap()),
        blocks.blocks.last().unwrap(),
    )
    .unwrap();
    assert!(rows
        .iter()
        .any(|r| r.from_address == root.address.to_string() && r.to_address == recipient));
    verify_blocks(options(0)).unwrap();

    // The sixth member first sees the certificate after it finalized the replacement.
    let report = owned_unwrap_apply_report(options(5), &cert_json).unwrap();
    assert_eq!(
        (report.credited, report.quorum, report.validator_count),
        (98, 5, 6)
    );
    assert_eq!(
        read_fastpay_ledger(&NodeStore::new(&options(5).data_dir))
            .unwrap()
            .account(&recipient)
            .unwrap()
            .balance,
        98
    );

    // Rotation and expiry alone cannot advance a certified input version.
    let mut cancellation_ledger = NodeStore::new(&options(3).data_dir).read_ledger().unwrap();
    let cancel = |ledger: &mut LedgerState, signed_order| {
        let tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    submitted_at_height: 200,
                    signed_order,
                    cancel_attestations: vec![],
                },
            },
        };
        postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction(ledger, &tx, 200)
    };
    let denied = cancel(
        &mut cancellation_ledger,
        FastPaySignedOrderV1::Unwrap(signed.clone()),
    );
    assert!(
        !denied.accepted && denied.message.contains("OwnerAuthFailed"),
        "{denied:?}"
    );
    let current = postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
        &replacement,
        2,
        "fastpay-cancel-unwrap",
        &serde_json::to_vec(&signed.order).unwrap(),
    )
    .unwrap();
    let before = cancellation_ledger.clone();
    let denied = cancel(
        &mut cancellation_ledger,
        FastPaySignedOrderV1::Unwrap(serde_json::from_slice(&current).unwrap()),
    );
    assert!(!denied.accepted && denied.message.contains("InsufficientQuorum"), "{denied:?}");
    assert_eq!(cancellation_ledger, before);

    let recovery = &options(1).data_dir;
    let reveal = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Unwrap(cert),
        },
    };
    let receipt = commit_fastlane_primary_for_test(recovery, "reveal", reveal);
    assert!(receipt.accepted, "{receipt:?}");
    let signed_order = FastPaySignedOrderV1::Unwrap(signed);
    let error =
        owned_cancel_attest_v3_typed(options(1), signed_order.clone(), &validators[1]).unwrap_err();
    assert!(
        error.to_string().contains("owner") || error.to_string().contains("OwnerAuthFailed"),
        "{error}"
    );
    let decision = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: tip + 3,
                signed_order: FastPaySignedOrderV1::Unwrap(serde_json::from_slice(&current).unwrap()),
                cancel_attestations: vec![],
            },
        },
    };
    let receipt = commit_fastlane_primary_for_test(recovery, "confirm", decision);
    assert_eq!(
        receipt.code,
        postfiat_execution::fastlane_primary::FASTPAY_RECOVERY_CONFIRMED,
        "{receipt:?}"
    );
    assert_eq!(
        NodeStore::new(recovery)
            .read_ledger()
            .unwrap()
            .account(&recipient)
            .unwrap()
            .balance,
        98
    );
    verify_blocks(options(1)).unwrap();

    // A matching local fence cannot bypass the block's actual parent height.
    let recovering_store = NodeStore::new(recovery);
    let error = reconcile_certified_fastpay_pre_state_effects(
        &recovering_store,
        &mut recovering_store.read_ledger().unwrap(),
        &recovering_store.read_shielded().unwrap(),
        &blocks.blocks.last().unwrap().fastpay_pre_state_effects,
    )
    .unwrap_err();
    assert!(error.to_string().contains("Expired"), "{error}");
    fs::remove_dir_all(root_dir).unwrap();
}

#[test]
fn signer_readiness_uses_the_next_profile_epoch() {
    use crate::validator_signer::{
        validator_signer_holds_registered_key, validator_signer_key_matches_registry,
        ValidatorPublicKey, ValidatorSignerDescription,
    };
    use validator_profile::{Change, ValidatorChange, ACTIVE};
    let dir = unique_test_dir("signer-next-profile-epoch");
    fs::create_dir_all(&dir).unwrap();
    let store = NodeStore::new(&dir);
    let mut genesis = Genesis::new_with_validator_count("socket-effective-height", 4);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (_, keys) = registrations::register(&mut genesis).unwrap();
    store.write_genesis(&genesis).unwrap();
    let id = "validator-0";
    let old = &keys[0].0;
    let new = signature::keygen(ACTIVE).unwrap();
    let describe = |key: &signature::SignatureKeyPair| {
        let public = ValidatorPublicKey {
            node_id: id.into(),
            algorithm_id: key.scheme.algorithm_id().into(),
            public_key_hex: bytes_to_hex(&key.public_key),
        };
        ValidatorSignerDescription {
            uid: 0,
            pid: 1,
            durable_double_sign_protection: true,
            fastpay_entries: 0,
            highest_signed_height: None,
            link_keys: vec![],
            committee_keys: vec![],
            vote_keys: vec![public.clone()],
            proposal_keys: vec![public],
        }
    };
    let mut history = genesis.initial_governance();
    let registry = crate::consensus_artifacts::vote_registry_at(
        &genesis,
        &history,
        &ValidatorRegistry { validators: vec![] },
        1,
    )
    .unwrap()
    .1;
    fs::write(
        dir.join(VALIDATOR_REGISTRY_FILE),
        serde_json::to_vec(&registry).unwrap(),
    )
    .unwrap();
    store
        .write_chain_tip(&ChainTipState {
            schema: CHAIN_TIP_SCHEMA.into(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            height: 1,
            block_hash: "1".repeat(96),
            state_root: "2".repeat(96),
            ordered_batch_count: 1,
            receipt_count: 0,
            history_base_height: 0,
        })
        .unwrap();
    for (change, current) in [
        (
            Change::Rotate {
                validator_id: id.into(),
                new_vote_key: bytes_to_hex(&new.public_key),
            },
            &new,
        ),
        (
            Change::Retire {
                readiness_digest: String::new(),
                cancel_rotation_nonce: None,
            },
            &keys[0].1,
        ),
    ] {
        history.validator_changes = vec![ValidatorChange {
            nonce: 1,
            first_effective: 2,
            previous_roster: String::new(),
            change,
            replacement_proof: None,
            fallback_approval: None,
            governance: vec![],
        }];
        store.write_governance(&history).unwrap();
        validator_signer_holds_registered_key(&describe(current), &dir, id).unwrap();
        assert!(validator_signer_key_matches_registry(&describe(current), &dir, id).unwrap());
        assert!(!validator_signer_key_matches_registry(&describe(old), &dir, id).unwrap());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn persisted_profile_checkpoint_checks_each_header_commitment() {
    let parent = unique_test_dir("persisted-profile-checkpoint");
    fs::create_dir_all(&parent).unwrap();
    let dir = parent.join("node");
    let backup = parent.join("test-faucet.json");
    let mut genesis = Genesis::new("persisted-profile-checkpoint");
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let (_, members) = registrations::register(&mut genesis).unwrap();
    init_with_genesis_and_faucet(
        dir.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(backup.clone()),
    )
    .unwrap();
    let key = &members[0].0;
    write_validator_key_file(
        &dir.join(VALIDATOR_KEYS_FILE),
        &ValidatorKeyFile {
            validators: vec![ValidatorKeyRecord {
                node_id: "validator-0".into(),
                algorithm_id: key.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                private_key_hex: bytes_to_hex(&key.private_key),
            }],
        },
    )
    .unwrap();
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let root: RootBackup = serde_json::from_slice(&fs::read(backup).unwrap()).unwrap();
    let appointment = EverydayBackup::generate()
        .unwrap()
        .consent(&domain, root.address, 0)
        .unwrap();
    let tx = sign_control(&root, &domain, Operation::Appoint(appointment), 1, 0, 1500).unwrap();
    commit_control(&dir, std::str::from_utf8(&tx).unwrap());
    let verify = || {
        verify_finalized_checkpoint(NodeOptions {
            data_dir: dir.clone(),
        })
    };
    assert_eq!(verify().unwrap().checkpoint_height, 1);
    let store = NodeStore::new(&dir);
    let original = store.read_blocks().unwrap();
    assert_eq!(original.blocks.len(), 1);
    assert!(original.blocks[0].header.consensus_v2_commit.is_some());
    for field in [
        "pftl_uniswap_receipt_root",
        "external_lane_export_root",
        "block_time_ms",
        "late_votes",
    ] {
        let mut damaged = original.clone();
        let header = &mut damaged.blocks[0].header;
        match field {
            "pftl_uniswap_receipt_root" => header.pftl_uniswap_receipt_root = Some("a".repeat(96)),
            "external_lane_export_root" => header.external_lane_export_root = Some("b".repeat(96)),
            "block_time_ms" => header.block_time_ms = Some(header.block_time_ms.unwrap_or(0) + 1),
            "late_votes" => header.late_votes.push(LateBlockVote {
                block_height: 1,
                block_id: header.block_hash.clone(),
                validator: "validator-0".into(),
                algorithm_id: key.scheme.algorithm_id().into(),
                signature_hex: String::new(),
            }),
            _ => unreachable!(),
        }
        store.write_blocks(&damaged).unwrap();
        assert_eq!(
            store.read_blocks().unwrap().blocks[0]
                .header
                .consensus_v2_commit,
            original.blocks[0].header.consensus_v2_commit
        );
        let error = verify().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error
                .to_string()
                .contains("checkpoint header commitment mismatch"),
            "{field}: {error}"
        );
    }
    store.write_blocks(&original).unwrap();
    assert!(verify().unwrap().verified);
    fs::remove_dir_all(parent).unwrap();
}
