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
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    let tx: SignedAssetTransaction = serde_json::from_str(signed).unwrap();
    assert!(receipts.iter().any(|r| r.tx_id == asset_transaction_tx_id(&tx)));
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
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
    genesis.governance_bft_quorum_v1_activation_height = deposit_only.then_some(3);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let governor = postfiat_rpc_sdk::root_accounts::GovernanceBackup::generate().unwrap();
    genesis.account_governance = Some(postfiat_types::root_accounts::GovernanceRoster {
        threshold: 1, members: vec![governor.member("account-governor".into())],
    });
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
    let keys = read_validator_key_file(&first.join(VALIDATOR_KEYS_FILE)).unwrap();
    let committee = FastPayRecoveryCommitteeV1::from_public_keys(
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
    let payload_file = root_dir.join("policy.json");
    let batch_file = root_dir.join("bootstrap.json");
    atomic_write(&payload_file, serde_json::to_vec(&payload).unwrap()).unwrap();
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: first.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        veto_until_height: 0,
        payload_file,
        amendment_file: root_dir.join("amendment.json"),
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let mut batch: postfiat_types::GovernanceActionBatch = serde_json::from_slice(&fs::read(&batch_file).unwrap()).unwrap();
    batch.root_approval = Some(postfiat_types::root_accounts::GovernanceApproval {
        lane_control: None,
        relay_fee: None,
        successor: None,
        cancel_parameter_nonce: None,
        nonce: 1, inclusion_height: 1, next_roster: None, roster_effective_height: None, cancel_roster_nonce: None, retire_everyday_at: None, witnesses: vec![],
    });
    governor.approve(&domain, &mut batch, "account-governor", 0).unwrap();
    atomic_write(&batch_file, serde_json::to_vec(&batch).unwrap()).unwrap();
    assert!(
        apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
            data_dir: first.clone(),
            batch_file,
            certificate_file: None
        })
        .unwrap()[0]
            .accepted
    );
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
        everyday_intent: None,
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
                postfiat_crypto_provider::ML_DSA_65_ALGORITHM.into(), stop,
            );
            let before = ledger.clone();
            let result = crate::execution_actions::execute_fastlane_primary_for_chain(&genesis, &mut ledger, &deposit_tx, height);
            assert_eq!(result.accepted, accepted, "{result:?}");
            if !accepted { assert_eq!(ledger, before); }
        }
        exercise_issued_owned_custody(&genesis, &domain, &root, &old, &base, &deposit_tx, &committee, height);
        exercise_independent_object(&genesis, &domain, &root, &old, &base, &deposit_tx, &committee, height);
        // Replay the second governance nonce after the first batch installed a
        // FastPay committee in the ledger. The certificate pass needs that accepted parent.
        let approval: postfiat_types::root_accounts::GovernanceApproval = serde_json::from_value(
            serde_json::json!({"nonce":2, "inclusion_height":height, "retire_everyday_at":height+10})
        ).unwrap();
        let id = postfiat_types::root_accounts::account_policy_batch_id(domain.chain_hash, &domain.genesis, &approval).unwrap();
        let mut policy = GovernanceActionBatch::new(id, Vec::new());
        policy.root_approval = Some(approval);
        governor.approve(&domain, &mut policy, "account-governor", 0).unwrap();
        let batch_file = root_dir.join("governed-retirement.batch");
        atomic_write(&batch_file,serde_json::to_vec(&policy).unwrap()).unwrap();
        assert!(apply_governance_batch(ApplyBatchOptions { data_dir:first.clone(), batch_file, certificate_file:None }).unwrap()[0].accepted);
        let verified = verify_blocks(NodeOptions { data_dir: first.clone() }).unwrap();
        assert_eq!(verified.block_count, usize::try_from(height).unwrap());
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
    let change_id = |order: &OwnedUnwrapOrderV3| {
        let mut scratch = (*NodeStore::new(&first).read_block_ledger().unwrap()).clone();
        postfiat_execution::apply_fastpay_unwrap_v3_outputs(
            &mut scratch, order, &signed.owner_pubkey_hex, false, true, Some(tip + 1),
        ).unwrap().change_object.unwrap().id
    };
    let canonical = change_id(&signed.order);
    let mut later = signed.order.clone();
    later.recovery.recovery_closes_at_height += 1;
    later.recovery.lock_id = fastpay_unwrap_lock_id_v1(&later);
    assert_ne!(canonical, change_id(&later));
    let mut another_recipient = signed.order.clone();
    another_recipient.to_address = root.address.to_string();
    another_recipient.recovery.lock_id = fastpay_unwrap_lock_id_v1(&another_recipient);
    assert_ne!(canonical, change_id(&another_recipient));
    assert_eq!(canonical, change_id(&signed.order));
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

    // Both certificates are genuinely signed and pending first anchoring on this peer.
    let effects = fastpay_pre_state_effects_for_next_block(&minority_store, &local_suffix).unwrap();
    assert_eq!(effects.len(), 2);
    let parent_cert = FastPayCertificateV1::Unwrap(earlier_cert.clone());
    let change_id = postfiat_execution::account_fastpay_certificate_outputs(&local_suffix, &parent_cert).unwrap().remove(0);
    let change = local_suffix.owned_objects.iter().find(|object|object.id == change_id).unwrap();
    assert!(change.value > 2);
    let mut child = signed.clone();
    child.order.inputs = vec![OwnedObjectRef { id: change.id.clone(), version: change.version }];
    child.order.amount = 1;
    child.order.nonce += 20;
    child.order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&child.order);
    child.owner_signature_hex = bytes_to_hex(&signature::sign(EVERYDAY, &key.private_key,
        &everyday_lane_context(postfiat_execution::OWNED_UNWRAP_CONTEXT_V3, 1),
        &postfiat_execution::owned_unwrap_v3_signing_bytes(&child.order)).unwrap());
    let child_error = owned_unwrap_sign_v3(minority_options(), &serde_json::to_string(&child).unwrap(), &validators[4]).unwrap_err();
    assert!(child_error.to_string().contains("waiting for its first certified block"), "{child_error}");
    let mut child_fence = effects[0].clone();
    child_fence.inputs = child.order.inputs;
    let mut candidate = effects.clone();
    candidate.push(child_fence);
    let candidate_error = crate::block_replay_wallet::validate_fastpay_anchor_height(&local_suffix, &candidate, tip + 1).unwrap_err();
    assert!(candidate_error.to_string().contains("certified parent"));
    assert_eq!(read_fastpay_ledger(&minority_store).unwrap(), local_suffix);
    let work = crate::account_block_budget::owner_and_votes(cert.owner_signature_hex.len(), cert.votes.len());
    let mut capacity = genesis.clone();
    capacity.account_verification_units = std::num::NonZeroU32::new(
        (8 * postfiat_types::root_accounts::ROOT_VERIFY_FEE + work) as u32,
    );
    crate::account_block_budget::check_direct_capacity(&capacity, &[], work).unwrap();
    assert!(crate::account_block_budget::check_direct_capacity(&capacity, &effects[..1], work).is_err());
    let transparent = postfiat_mempool_dag::build_transaction_batch(&mempool_batch_domain(&genesis), vec![]).unwrap().batch;
    crate::account_block_budget::check_batch(&capacity, &transparent, &effects[..1]).unwrap();
    assert!(crate::account_block_budget::check_batch(&capacity, &transparent, &effects).is_err());

    // Check the external budget before either proposal or certified reconciliation can mutate the overlay.
    let before = local_suffix.clone();
    let shielded = minority_store.read_shielded().unwrap();
    for certified in [false, true] {
        let refused = crate::account_block_budget::block_effects(&minority_store, &capacity,
            &mut local_suffix, &shielded, &transparent, Some(&effects), certified).unwrap_err();
        assert!(refused.to_string().contains("budget"), "{refused}");
        assert_eq!(local_suffix, before);
    }

    if !transactional {
        // Each independent chain anchors the same quorum certificate beside a
        // different payload and must reproduce its receipt and supply on replay.
        for kind in ["bridge", "shielded", "governance"] {
            let dir = root_dir.join(format!("ordered-{kind}"));
            copy_fastpay_node_dir(&first, &dir);
            let options = NodeOptions { data_dir: dir.clone() };
            owned_unwrap_apply_v3(options.clone(), &cert_json, &validators[0]).unwrap();
            let batch_file = dir.join("section.batch.json");
            let apply = ApplyBatchOptions {data_dir:dir.clone(),batch_file:batch_file.clone(),certificate_file:None};
            let receipts = if kind == "bridge" {
                create_bridge_domain_batch(BridgeDomainBatchOptions {
                    data_dir:dir.clone(),domain_id:"account-bridge".into(),name:"Local bridge".into(),
                    source_chain:String::new(),target_chain:String::new(),bridge_id:String::new(),door_account:String::new(),
                    inbound_cap:100, outbound_cap:100, batch_file,
                }).unwrap();
                apply_bridge_batch(apply).unwrap()
            } else if kind == "shielded" {
                create_shielded_migrate_batch(ShieldMigrateBatchOptions {data_dir:dir.clone(),note_id:"unfunded-note".into(),target_pool:"orchard".into(),memo:"phase fixture".into(),batch_file}).unwrap();
                apply_shielded_batch(apply).unwrap()
            } else {
                let approval: postfiat_types::root_accounts::GovernanceApproval = serde_json::from_value(
                    serde_json::json!({"nonce":2, "inclusion_height":tip+1, "retire_everyday_at":tip+12})
                ).unwrap();
                let id = postfiat_types::root_accounts::account_policy_batch_id(domain.chain_hash, &domain.genesis, &approval).unwrap();
                let mut policy = GovernanceActionBatch::new(id, Vec::new());
                policy.root_approval = Some(approval);
                governor.approve(&domain, &mut policy, "account-governor", 0).unwrap();
                atomic_write(&batch_file,serde_json::to_vec(&policy).unwrap()).unwrap();
                apply_governance_batch(apply).unwrap()
            };
            assert_eq!(receipts.len(),2,"{kind}: {receipts:?}");
            assert!(receipts[0].accepted,"{kind}: {receipts:?}");
            assert_eq!(receipts[1].accepted,kind != "shielded","{kind}: {receipts:?}");
            assert_eq!(receipts[0].tx_id,postfiat_execution::fastpay_unwrap_order_digest_v3(&cert.order));
            assert_eq!(receipts[0].fee_burned,1);
            assert_eq!(verify_blocks(options).unwrap().block_count,(tip+1) as usize);
        }
    }
    // Member zero anchors its applied certificate in the actual replacement block.
    owned_unwrap_apply_v3(options(0), &cert_json, &validators[0]).unwrap();
    for (i, id) in validators.iter().enumerate() {
        commit_control(&options(i).data_dir, if i == 2 { &guard } else { &rotate });
        assert!(owned_unwrap_sign_v3(options(i), &signed_json, id).is_err());
    }
    let canonical = NodeStore::new(&options(1).data_dir).read_blocks().unwrap().blocks.pop().unwrap();
    assert!(canonical.fastpay_pre_state_effects.is_empty());
    let block_file = root_dir.join("canonical-block.json");
    atomic_write(&block_file, serde_json::to_vec(&canonical).unwrap()).unwrap();
    let batch_file = options(1).data_dir.join("control.batch.json");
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
    assert!(checked(&guard_only).is_err());
    let mut both = FastPaySignedOrderV1::Unwrap(guard_only);
    postfiat_rpc_sdk::root_accounts::cosign_fastpay_order(&root, &domain, 2, &mut both).unwrap();
    let FastPaySignedOrderV1::Unwrap(approved) = both else {
        unreachable!()
    };
    checked(&approved).unwrap();
    // The committee retains its own suite. Only the account's appointed owner changes.
    {
        use postfiat_types::root_accounts::{EverydayEpoch, EverydaySuccessor, KeyAppointment, ScheduledAccountParameters, SUCCESSOR, everyday_key_fingerprint};
        let mut next = guard_ledger.clone();
        let scheme = SUCCESSOR.algorithm_id();
        let backup = EverydayBackup::generate_for(scheme).unwrap();
        let owner_key = backup.restore().unwrap().public_key;
        let owner_hex = bytes_to_hex(&owner_key);
        next.everyday_retirement_height = Some(tip + 1);
        next.account_parameters = Some(ScheduledAccountParameters {nonce:1, successor:EverydaySuccessor {scheme:scheme.into(),effective_height:tip + 1}});
        let payer = next.account_mut(&root.address.to_string()).unwrap();
        payer.public_key_hex = Some(owner_hex.clone());
        let auth = payer.root_authority.as_mut().unwrap();
        auth.epochs.last_mut().unwrap().superseded_at_height = Some(tip + 1);
        auth.epoch += 1;
        auth.everyday_scheme = scheme.into();
        let epoch = auth.epoch;
        auth.epochs.push(EverydayEpoch {epoch,everyday_scheme:scheme.into(),public_key_hex:owner_hex,
            guard:true,active_from_height:tip + 1,superseded_at_height:None});
        next.everyday_key_owners.as_mut().unwrap().insert(everyday_key_fingerprint(&owner_key),KeyAppointment{owner:root.address.to_string(),epoch});
        let mut policy=payload.policy.clone();
        policy.retired_schemes.insert(EVERYDAY.algorithm_id().into(),tip+1);
        let authorize=|order:&SignedOwnedUnwrapOrderV3|postfiat_execution::validate_owned_unwrap_v3_admission(
            &next,order,&committee.certificate_domain(),1,&policy,tip+1);
        let successor=signed_at(&backup,epoch,tip+1);
        assert!(authorize(&successor).is_err());
        assert!(authorize(&approved).is_err());
        let mut dual=FastPaySignedOrderV1::Unwrap(successor);
        postfiat_rpc_sdk::root_accounts::cosign_fastpay_order(&root,&domain,epoch,&mut dual).unwrap();
        let FastPaySignedOrderV1::Unwrap(successor)=dual else {unreachable!()};
        authorize(&successor).unwrap();
        let object=&next.owned_objects.iter().find(|o|o.id==signed.order.inputs[0].id).unwrap();
        let terms=RecoverOwnedObject {rebind_descriptor:None,account:root.address.to_string(),epoch,input:signed.order.inputs[0].clone(),asset:object.asset.clone(),amount:object.value};
        let sequence=next.account(&terms.account).unwrap().root_authority.as_ref().unwrap().root_sequence()+1;
        let cold:SignedAssetTransaction=serde_json::from_slice(&postfiat_rpc_sdk::root_accounts::sign_owned_recovery(&root,&domain,terms,sequence,1000).unwrap()).unwrap();
        let rules=postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(&genesis).with_rejected_tx_fee_activation_height(Some(1));
        let before=next.clone();
        assert!(!postfiat_execution::execute_asset_transaction_with_compatibility(&genesis,&mut next,&cold,tip+1,rules).accepted);
        let rejection=Receipt::rejected(postfiat_execution::asset_transaction_tx_id(&cold),"insufficient_funds","fee fixture");
        let fee=postfiat_execution::claim_rejected_asset_transaction_fee(&genesis,&mut next,&cold,rejection,tip+1,rules);
        assert_eq!(fee.fee_charged,0);
        assert_eq!(next,before);
    }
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
    let anchor = blocks.blocks.last().unwrap();
    let fence = &anchor.fastpay_pre_state_effects[0];
    let FastPayRecoveryDecisionV1::Confirmed { order_digest, .. } = &fence.decision else { unreachable!() };
    let control_tx: SignedAssetTransaction = serde_json::from_str(&rotate).unwrap();
    assert_eq!(anchor.receipt_ids, vec![asset_transaction_tx_id(&control_tx), order_digest.clone()]);
    let direct_finality = tx_finality(TxFinalityQueryOptions {data_dir: options(0).data_dir, tx_id: order_digest.clone(), audit_block_log: false}).unwrap();
    assert_eq!(direct_finality.receipt_index, 1);
    assert_eq!(direct_finality.receipt.fee_burned, 1);
    assert!(!direct_finality.transaction_rows.is_empty());
    assert!(direct_finality.transaction_rows.iter().all(|row|row.transaction_index == 1));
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
    // A finalized reveal remains payable at its recorded terms after suite retirement.
    let mut expired = NodeStore::new(recovery).read_ledger().unwrap();
    let cutoff = tip + 3;
    expired.everyday_retirement_height = Some(cutoff);
    let terms = |input: &OwnedObject| RecoverOwnedObject {
        account: root.address.to_string(),
        epoch: 2,
        input: OwnedObjectRef { id: input.id.clone(), version: input.version },
        asset: input.asset.clone(),
        amount: input.value,
        rebind_descriptor: None,
    };
    let redeem = |state: &mut LedgerState, op, h| {
        let wire = postfiat_rpc_sdk::root_accounts::sign_owned_recovery(&root, &domain, op, 3, 2000).unwrap();
        let signed = serde_json::from_slice(&wire).unwrap();
        let rules = postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(&genesis);
        postfiat_execution::execute_asset_transaction_with_compatibility(&genesis, state, &signed, h, rules)
    };
    let original = expired.owned_objects.iter().find(|o| o.id == signed.order.inputs[0].id).unwrap().clone();
    let before = expired.clone();
    assert!(!redeem(&mut expired, terms(&original), cutoff).accepted);
    assert_eq!(expired, before);
    let late = cutoff + 10;
    let fixed = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: late,
                signed_order: FastPaySignedOrderV1::Unwrap(signed.clone()),
                cancel_attestations: Vec::new(),
            },
        },
    };
    let receipt = crate::execution_actions::execute_fastlane_primary_for_chain(&genesis, &mut expired, &fixed, late);
    assert_eq!(receipt.code, postfiat_execution::fastlane_primary::FASTPAY_RECOVERY_CONFIRMED, "{receipt:?}");
    assert_eq!(expired.account(&recipient).unwrap().balance, 98);
    let change = expired.owned_objects.iter().find(|o| o.value == 1).unwrap().clone();
    assert_eq!(change.owner_address, original.owner_address);
    assert!(!expired.owned_objects.iter().any(|o| o.id == original.id));
    let balance = expired.account(&root.address.to_string()).unwrap().balance;
    let receipt = redeem(&mut expired, terms(&change), late + 1);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(expired.account(&root.address.to_string()).unwrap().balance, balance + 1 - 2000);
    let after = expired.clone();
    assert!(!redeem(&mut expired, terms(&change), late + 1).accepted);
    assert_eq!(expired, after);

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

#[allow(clippy::too_many_arguments)]
fn exercise_independent_object(
    genesis: &Genesis,
    domain: &Domain,
    root: &RootBackup,
    old: &EverydayBackup,
    base: &LedgerState,
    template: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    height: u64,
) {
    use postfiat_rpc_sdk::root_accounts::{
        sign_owned_recovery, sign_spending_guard, sign_transaction_with_object_key,
    };
    use postfiat_types::root_accounts::{
        object_key::ObjectKey, EverydaySuccessor, ScheduledAccountParameters, SUCCESSOR,
    };
    let mut ledger = base.clone();
    let dedicated = EverydayBackup::generate().unwrap();
    let descriptor = ObjectKey::encode(
        root.address,
        EVERYDAY,
        &dedicated.restore().unwrap().public_key,
    )
    .unwrap();
    let mut deposit = template.clone();
    let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut deposit.operation else {
        unreachable!()
    };
    signed.deposit.destination_owner_pubkey = descriptor.clone();
    let source = old.restore().unwrap();
    signed.signature = signature::sign(
        EVERYDAY,
        &source.private_key,
        &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
        &signed.deposit.signing_bytes().unwrap(),
    )
    .unwrap();
    let receipt = crate::execution_actions::execute_fastlane_primary_for_chain(
        genesis,
        &mut ledger,
        &deposit,
        height,
    );
    assert!(receipt.accepted, "{receipt:?}");
    let object = ledger.owned_objects.last().unwrap().clone();
    assert_eq!(
        object.owner_address.as_deref(),
        Some(root.address.to_string().as_str())
    );
    assert_eq!(object.owner_pubkey_hex, bytes_to_hex(&descriptor));
    let account = root.address.to_string();
    let rules =
        postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(genesis);
    let control = |state: &mut LedgerState, wire: Vec<u8>, h| {
        let signed = serde_json::from_slice(&wire).unwrap();
        postfiat_execution::execute_asset_transaction_with_compatibility(
            genesis, state, &signed, h, rules,
        )
    };
    let sign_order = |key: &EverydayBackup, descriptor: &[u8], object: &OwnedObject, epoch, h| {
        let order = OwnedUnwrapOrderV3 {
            domain: committee.certificate_domain(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: Some(epoch),
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: 1,
                lock_id: String::new(),
                valid_from_height: h,
                expires_at_height: h + 1,
                recovery_closes_at_height: h + 3,
            },
            inputs: vec![OwnedObjectRef {
                id: object.id.clone(),
                version: object.version,
            }],
            to_address: account.clone(),
            asset: "PFT".into(),
            amount: 98,
            fee: 1,
            nonce: 5,
            memos: vec![],
        };
        let wire = sign_transaction_with_object_key(
            key,
            epoch,
            "fastpay-unwrap",
            &serde_json::to_vec(&order).unwrap(),
            Some(descriptor),
        )
        .unwrap();
        serde_json::from_slice::<SignedOwnedUnwrapOrderV3>(&wire).unwrap()
    };
    let admit = |state: &LedgerState, order: &SignedOwnedUnwrapOrderV3, h| {
        postfiat_execution::validate_owned_unwrap_v3_admission(
            state,
            order,
            &committee.certificate_domain(),
            1,
            state.fastpay_recovery_policy.as_ref().unwrap(),
            h,
        )
    };
    let day_order = sign_order(&dedicated, &descriptor, &object, 1, height);
    admit(&ledger, &day_order, height).unwrap();
    let mut wrong = day_order.clone();
    wrong.owner_pubkey_hex = bytes_to_hex(&source.public_key);
    assert!(admit(&ledger, &wrong, height).is_err());

    let next = EverydayBackup::generate().unwrap();
    let wire = sign_control(
        root,
        domain,
        Operation::Replace(next.consent(domain, root.address, 1).unwrap()),
        2,
        1,
        2000,
    )
    .unwrap();
    assert!(control(&mut ledger, wire, height + 1).accepted);
    assert!(admit(&ledger, &day_order, height + 1).is_err());
    admit(
        &ledger,
        &sign_order(&dedicated, &descriptor, &object, 2, height + 1),
        height + 1,
    )
    .unwrap();
    let wire = sign_spending_guard(root, domain, 2, 3, true, Some(0), 2000).unwrap();
    assert!(control(&mut ledger, wire, height + 2).accepted);
    let unsigned = sign_order(&dedicated, &descriptor, &object, 3, height + 2);
    assert!(admit(&ledger, &unsigned, height + 2).is_err());
    let mut order = FastPaySignedOrderV1::Unwrap(unsigned);
    postfiat_rpc_sdk::root_accounts::cosign_fastpay_order(root, domain, 3, &mut order).unwrap();
    let FastPaySignedOrderV1::Unwrap(both) = order else {
        unreachable!()
    };
    admit(&ledger, &both, height + 2).unwrap();

    let cutoff = height + 4;
    ledger.everyday_retirement_height = Some(cutoff);
    ledger.account_parameters = Some(ScheduledAccountParameters {
        nonce: 1,
        successor: EverydaySuccessor {
            scheme: SUCCESSOR.algorithm_id().into(),
            effective_height: cutoff,
        },
    });
    let successor = EverydayBackup::generate_for(SUCCESSOR.algorithm_id()).unwrap();
    let wire = sign_control(
        root,
        domain,
        Operation::Replace(successor.consent(domain, root.address, 3).unwrap()),
        4,
        3,
        2000,
    )
    .unwrap();
    assert!(control(&mut ledger, wire, cutoff).accepted);
    assert!(admit(&ledger, &both, cutoff).is_err());
    let new_key = EverydayBackup::generate_for(SUCCESSOR.algorithm_id()).unwrap();
    let fresh = ObjectKey::encode(
        root.address,
        SUCCESSOR,
        &new_key.restore().unwrap().public_key,
    )
    .unwrap();
    let mut terms = RecoverOwnedObject {
        account: account.clone(),
        epoch: 4,
        input: OwnedObjectRef {
            id: object.id.clone(),
            version: object.version,
        },
        asset: object.asset.clone(),
        amount: object.value,
        rebind_descriptor: Some(bytes_to_hex(&descriptor)),
    };
    let before = ledger.clone();
    let wire = sign_owned_recovery(root, domain, terms.clone(), 5, 2000).unwrap();
    assert!(!control(&mut ledger, wire, cutoff + 1).accepted);
    assert_eq!(ledger, before);
    terms.rebind_descriptor = Some(bytes_to_hex(&fresh));
    let wire = sign_owned_recovery(root, domain, terms, 5, 2000).unwrap();
    let receipt = control(&mut ledger, wire.clone(), cutoff + 1);
    assert!(receipt.accepted, "{receipt:?}");
    let rebound = ledger.owned_objects.last().unwrap();
    assert_ne!(rebound.id, object.id);
    assert_eq!(rebound.value, object.value);
    assert_eq!(rebound.owner_address, object.owner_address);
    assert_eq!(
        ledger.account(&account).unwrap().balance,
        before.account(&account).unwrap().balance - 2000
    );
    let mut order =
        FastPaySignedOrderV1::Unwrap(sign_order(&new_key, &fresh, rebound, 4, cutoff + 1));
    postfiat_rpc_sdk::root_accounts::cosign_fastpay_order(root, domain, 4, &mut order).unwrap();
    let FastPaySignedOrderV1::Unwrap(both) = order else {
        unreachable!()
    };
    admit(&ledger, &both, cutoff + 1).unwrap();
    let committed = ledger.clone();
    assert!(!control(&mut ledger, wire, cutoff + 2).accepted);
    assert_eq!(ledger, committed);
}

#[allow(clippy::too_many_arguments)]
fn exercise_issued_owned_custody(
    genesis: &Genesis,
    domain: &Domain,
    root: &RootBackup,
    wallet: &EverydayBackup,
    base: &LedgerState,
    template: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    height: u64,
) {
    let mut ledger = base.clone();
    let holder = root.address.to_string();
    let issuer = RootAddress([9; 32]).to_string();
    let key = wallet.restore().unwrap();
    let public = bytes_to_hex(&key.public_key);
    let mut asset = AssetDefinition::new(&genesis.chain_id, &issuer, "WRP", 1, 0).unwrap();
    asset.max_supply = Some(100);
    let id = asset.asset_id.clone();
    ledger.asset_definitions.push(asset);
    let mut line = TrustLine::new(&holder, &issuer, &id, 100, 0).unwrap();
    line.balance = 100;
    ledger.trustlines.push(line);
    let deposit = |state: &mut LedgerState, asset: &str, amount: u64| {
        let mut tx = template.clone();
        let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut tx.operation else {
            unreachable!()
        };
        signed.deposit.asset = asset.into();
        signed.deposit.amount_atoms = amount;
        signed.deposit.sequence = state.account(&holder).unwrap().sequence + 1;
        signed.signature = signature::sign(
            EVERYDAY,
            &key.private_key,
            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
            &signed.deposit.signing_bytes().unwrap(),
        )
        .unwrap();
        crate::execution_actions::execute_fastlane_primary_for_chain(genesis, state, &tx, height)
    };
    let native = ledger.account(&holder).unwrap().balance;
    ledger
        .asset_definitions
        .last_mut()
        .unwrap()
        .clawback_enabled = true;
    let definition = ledger.asset_definitions.last_mut().unwrap();
    definition.requires_authorization = true;
    definition.freeze_enabled = true;
    ledger.trustlines.last_mut().unwrap().authorized = false;
    let before = ledger.clone();
    assert!(!deposit(&mut ledger, &id, 100).accepted);
    assert_eq!(ledger, before);
    ledger.trustlines.last_mut().unwrap().authorized = true;
    ledger.trustlines.last_mut().unwrap().frozen = true;
    let frozen = ledger.clone();
    assert!(!deposit(&mut ledger, &id, 100).accepted);
    assert_eq!(ledger, frozen);
    ledger.trustlines.last_mut().unwrap().frozen = false;
    let before = ledger.clone();
    assert!(!deposit(&mut ledger, &id, 101).accepted);
    assert_eq!(ledger, before);
    let receipt = deposit(&mut ledger, &id, 100);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(ledger.account(&holder).unwrap().balance, native - 1);
    assert!(deposit(&mut ledger, "PFT", 2).accepted);
    let issued = ledger.owned_objects[0].clone();
    let fee = ledger.owned_objects[1].clone();
    let input = |object: &OwnedObject| OwnedObjectRef {
        id: object.id.clone(),
        version: object.version,
    };
    let output = |asset: &str, value| OwnedOutputSpec {
        owner_pubkey_hex: public.clone(),
        asset: asset.into(),
        value,
    };
    let mut order = OwnedTransferOrder {
        domain: committee.certificate_domain(),
        inputs: vec![input(&issued), input(&fee)],
        outputs: vec![output(&id, 80), output(&id, 20), output("PFT", 1)],
        fee: 1,
        nonce: 33,
        memos: vec![],
    };
    let before = ledger.clone();
    order.outputs[0].value -= 1;
    assert!(
        postfiat_execution::apply_fastpay_transfer_outputs_at_height(
            &mut ledger,
            &order,
            &public,
            false,
            false,
            Some(height)
        )
        .is_err()
    );
    assert_eq!(ledger, before);
    order.outputs[0].value += 1;
    for (authorized, frozen) in [(false, false), (true, true)] {
        let line = ledger.trustlines.last_mut().unwrap();
        line.authorized = authorized;
        line.frozen = frozen;
        let before = ledger.clone();
        assert!(postfiat_execution::apply_fastpay_transfer_outputs_at_height(
            &mut ledger, &order, &public, false, false, Some(height)
        ).is_err());
        assert_eq!(ledger, before);
    }
    let line = ledger.trustlines.last_mut().unwrap();
    line.authorized = true;
    line.frozen = false;
    let transfer = postfiat_execution::apply_fastpay_transfer_outputs_at_height(
        &mut ledger,
        &order,
        &public,
        false,
        false,
        Some(height),
    )
    .unwrap();
    assert_eq!(
        postfiat_execution::issued_asset_supply(&ledger, &id).unwrap(),
        100
    );
    let mut unwrap = OwnedUnwrapOrder {
        domain: committee.certificate_domain(),
        inputs: vec![input(&transfer.created[0])],
        to_address: holder.clone(),
        amount: 45,
        asset: id.clone(),
        fee: 1,
        nonce: 34,
        memos: vec![],
    };
    let before = ledger.clone();
    assert!(postfiat_execution::apply_fastpay_unwrap_outputs_at_height(
        &mut ledger,
        &unwrap,
        &public,
        false,
        false,
        Some(height)
    )
    .is_err());
    assert_eq!(ledger, before);
    unwrap.inputs.push(input(&transfer.created[2]));
    let unwrap_result = postfiat_execution::apply_fastpay_unwrap_outputs_at_height(
        &mut ledger,
        &unwrap,
        &public,
        false,
        false,
        Some(height),
    )
    .unwrap();
    let change = unwrap_result.change_object.unwrap();
    assert_eq!(change.value, 35);
    assert_eq!(change.asset, id);
    assert_eq!(
        ledger
            .trustline_for_account_asset(&holder, &id)
            .unwrap()
            .balance,
        45
    );
    assert_eq!(ledger.account(&holder).unwrap().balance, native - 4);
    assert_eq!(
        postfiat_execution::issued_asset_supply(&ledger, &id).unwrap(),
        100
    );
    ledger.everyday_retirement_height = Some(height);
    let terms = RecoverOwnedObject {
        account: holder.clone(),
        epoch: 1,
        input: input(&change),
        asset: id.clone(),
        amount: 35,
        rebind_descriptor: None,
    };
    let sequence = ledger
        .account(&holder)
        .unwrap()
        .root_authority
        .as_ref()
        .unwrap()
        .root_sequence()
        + 1;
    let signed =
        postfiat_rpc_sdk::root_accounts::sign_owned_recovery(root, domain, terms, sequence, 2000)
            .unwrap();
    let tx = serde_json::from_slice(&signed).unwrap();
    let rules =
        postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(genesis);
    let result = postfiat_execution::execute_asset_transaction_with_compatibility(
        genesis,
        &mut ledger,
        &tx,
        height,
        rules,
    );
    assert!(result.accepted, "{result:?}");
    assert_eq!(
        ledger
            .trustline_for_account_asset(&holder, &id)
            .unwrap()
            .balance,
        80
    );
    assert_eq!(ledger.account(&holder).unwrap().balance, native - 2004);
    assert_eq!(
        postfiat_execution::issued_asset_supply(&ledger, &id).unwrap(),
        100
    );
    let settled = ledger.clone();
    assert!(
        !postfiat_execution::execute_asset_transaction_with_compatibility(
            genesis,
            &mut ledger,
            &tx,
            height,
            rules
        )
        .accepted
    );
    assert_eq!(ledger, settled);
}

#[test]
fn hash_governance_schedules_and_cancels_exact_lane_controls() {
    use postfiat_execution::fastswap_control::execute_fastlane_control;
    use postfiat_rpc_sdk::root_accounts::GovernanceBackup;
    use postfiat_types::root_accounts::{
        account_policy_batch_id, GovernanceApproval, GovernanceRoster, LaneControlChange,
    };
    let governors = [
        GovernanceBackup::generate().unwrap(),
        GovernanceBackup::generate().unwrap(),
    ];
    let mut genesis = Genesis::new_with_validator_count("lane-account-control", 6);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    genesis.account_governance = Some(GovernanceRoster {
        members: governors
            .iter()
            .enumerate()
            .map(|(i, key)| key.member(format!("governor-{i}")))
            .collect(),
        threshold: 2,
    });
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let keys: Vec<_> = (0..6)
        .map(|i| postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[57 + i; 32]))
        .collect();
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: FastSwapChainDomainV1 {
                chain_id: domain.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
                protocol_version: domain.protocol_version,
            },
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1::ZERO,
            validator_count: 6,
            quorum: 5,
        },
        validators: keys
            .iter()
            .enumerate()
            .map(|(i, k)| FastSwapValidatorV1 {
                validator_id: format!("validator-{i}"),
                public_key: k.public_key.clone(),
            })
            .collect(),
    };
    committee.domain.committee_root = committee.computed_root().unwrap();
    let mut ledger = LedgerState::empty();
    ledger.everyday_key_owners = Some(Default::default());
    ledger.fastswap_committees.push(committee.clone());
    let mut governance = GovernanceState::new(6);
    let action = FastLaneControlActionV1::ActivateProtocol {
        activation_height: 12,
    };
    let reservation = LaneControlChange::Schedule {
        committee: committee.domain.clone(),
        action_digest: action.digest().unwrap(),
        effective_height: 8,
    };
    let signed_batch = |nonce, height, change: LaneControlChange| {
        let approval: GovernanceApproval = serde_json::from_value(serde_json::json!({
            "nonce":nonce,"inclusion_height":height,"lane_control":change
        }))
        .unwrap();
        let id = account_policy_batch_id(domain.chain_hash, &domain.genesis, &approval).unwrap();
        let mut batch = GovernanceActionBatch::new(id, vec![]);
        batch.root_approval = Some(approval);
        for (i, signer) in governors.iter().enumerate() {
            signer
                .approve(&domain, &mut batch, &format!("governor-{i}"), i as u16)
                .unwrap();
        }
        batch
    };
    let apply =
        |gov: &mut GovernanceState, state: &mut LedgerState, batch: &GovernanceActionBatch, h| {
            crate::execution_actions::execute_governance_batch_with_replay(
                gov,
                Some(state),
                Some(&genesis),
                batch,
                h,
                false,
                &[],
                None,
            )
        };
    let cert = |action: FastLaneControlActionV1| {
        let digest = action.digest().unwrap();
        let votes = keys
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, key)| {
                let mut vote = FastLaneControlVoteV1 {
                    committee: committee.domain.clone(),
                    action_digest: digest,
                    validator_id: format!("validator-{i}"),
                    signature: vec![],
                };
                vote.signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                    &key.private_key,
                    &vote.signing_bytes().unwrap(),
                    FASTLANE_CONTROL_CONTEXT_V1,
                )
                .unwrap();
                vote
            })
            .collect();
        FastLaneControlCertificateV1 { action, votes }
    };
    let temp = unique_test_dir("scheduled-lane-admission");
    let template = temp.join("genesis");
    fs::create_dir_all(&temp).unwrap();
    init_with_genesis_and_faucet(
        template.clone(),
        "validator-0".into(),
        genesis.clone(),
        GenesisFaucetKeyTarget::WriteOutsideDataDir(temp.join("faucet.json")),
    )
    .unwrap();
    let cases = std::cell::Cell::new(0);
    let check_primary = |state: &LedgerState, operation: FastLanePrimaryOperationV1,
                           height: u64, expected: bool| {
        let case = cases.get() + 1;
        cases.set(case);
        let dir = temp.join(format!("case-{case}"));
        copy_fastpay_node_dir(&template, &dir);
        let store = NodeStore::new(&dir);
        store.write_ledger(state).unwrap();
        let mut tip = store.read_chain_tip().unwrap();
        tip.height = height - 1;
        store.write_chain_tip(&tip).unwrap();
        let transaction = FastLanePrimaryTransactionV1 {
            operation,
        };
        let result = admit_fastlane_primary_to_mempool(&dir, transaction.clone());
        assert_eq!(result.is_ok(), expected, "lane admission at {height}: {result:?}");
        let mempool = store.read_mempool().unwrap();
        assert_eq!(mempool.pending_fastlane_primary.len(), usize::from(expected));
        if expected {
            assert_eq!(mempool.pending_fastlane_primary[0].transaction, transaction);
        }
        assert_eq!(&store.read_ledger().unwrap(), state);
        let mut applied = state.clone();
        let receipt = crate::execution_actions::execute_fastlane_primary_for_chain_with_compatibility(
            &genesis, &mut applied, &transaction, height,
            postfiat_execution::AssetExecutionCompatibility::strict(),
        );
        assert_eq!(receipt.accepted, expected, "{receipt:?}");
        assert_eq!((receipt.fee_charged, receipt.fee_burned), (0, 0));
        if expected {
            assert_eq!(applied.accounts, state.accounts);
            if matches!(transaction.operation, FastLanePrimaryOperationV1::Control { .. }) {
                assert!(applied.scheduled_lane_control.is_none());
            }
        } else {
            assert_eq!(&applied, state);
        }
    };
    let check_admission = |state: &LedgerState, certificate: &FastLaneControlCertificateV1,
                           height: u64, expected: bool| {
        check_primary(state, FastLanePrimaryOperationV1::Control { certificate: certificate.clone() }, height, expected);
    };
    let certificate = cert(action);
    let batch = signed_batch(1, 2, reservation.clone());
    let initial = (governance.clone(), ledger.clone());
    let mut one = batch.clone();
    one.root_approval.as_mut().unwrap().witnesses.pop();
    assert!(!apply(&mut governance, &mut ledger, &one, 2)[0].accepted);
    assert_eq!((&governance, &ledger), (&initial.0, &initial.1));
    check_admission(&ledger, &certificate, 8, false);
    assert!(execute_fastlane_control(&mut ledger, &certificate, 8).is_err());
    assert_eq!(ledger, initial.1);
    assert!(apply(&mut governance, &mut ledger, &batch, 2)[0].accepted);
    let pending = (governance.clone(), ledger.clone());
    assert!(execute_fastlane_control(&mut ledger, &certificate, 7).is_err());
    assert!(execute_fastlane_control(
        &mut ledger,
        &cert(FastLaneControlActionV1::ActivateProtocol {
            activation_height: 13
        }),
        8
    )
    .is_err());
    assert!(!apply(&mut governance, &mut ledger, &batch, 2)[0].accepted);
    assert!(
        !apply(
            &mut governance,
            &mut ledger,
            &signed_batch(2, 3, reservation.clone()),
            3
        )[0]
        .accepted
    );
    assert!(
        !apply(
            &mut governance,
            &mut ledger,
            &signed_batch(2, 3, LaneControlChange::Cancel { scheduled_nonce: 2 }),
            3
        )[0]
        .accepted
    );
    assert_eq!((&governance, &ledger), (&pending.0, &pending.1));
    assert!(
        apply(
            &mut governance,
            &mut ledger,
            &signed_batch(2, 3, LaneControlChange::Cancel { scheduled_nonce: 1 }),
            3
        )[0]
        .accepted
    );
    assert!(execute_fastlane_control(&mut ledger, &certificate, 8).is_err());
    assert!(
        apply(
            &mut governance,
            &mut ledger,
            &signed_batch(3, 4, reservation),
            4
        )[0]
        .accepted
    );
    let mut short = certificate.clone();
    short.votes.pop();
    let pending = ledger.clone();
    assert!(execute_fastlane_control(&mut ledger, &short, 8).is_err());
    assert_eq!(ledger, pending);
    check_admission(&ledger, &short, 8, false);
    check_admission(&ledger, &certificate, 8, true);
    execute_fastlane_control(&mut ledger, &certificate, 8).unwrap();
    assert_eq!(ledger.fastswap_activation_height, Some(12));
    assert!(ledger.scheduled_lane_control.is_none());
    let settled = ledger.clone();
    assert!(execute_fastlane_control(&mut ledger, &certificate, 8).is_err());
    assert_eq!(ledger, settled);

    // After activation, exercise each administrative action with its normal lane preconditions.
    let execute_scheduled = |governance: &mut GovernanceState,
                             ledger: &mut LedgerState,
                             action: FastLaneControlActionV1,
                             nonce,
                             inclusion: u64| {
        let height = inclusion + 1;
        let reservation = LaneControlChange::Schedule {
            committee: committee.domain.clone(),
            action_digest: action.digest().unwrap(),
            effective_height: height,
        };
        let certificate = cert(action);
        let before = ledger.clone();
        check_admission(ledger, &certificate, height, false);
        assert!(execute_fastlane_control(ledger, &certificate, height).is_err());
        assert_eq!(*ledger, before);
        let batch = signed_batch(nonce, inclusion, reservation);
        let receipts = apply(governance, ledger, &batch, inclusion);
        assert!(receipts[0].accepted, "{receipts:?}");
        let mut short = certificate.clone();
        short.votes.pop();
        let pending = ledger.clone();
        assert!(execute_fastlane_control(ledger, &short, height).is_err());
        assert_eq!(*ledger, pending);
        check_admission(ledger, &short, height, false);
        check_admission(ledger, &certificate, height, true);
        execute_fastlane_control(ledger, &certificate, height).unwrap();
        assert!(ledger.scheduled_lane_control.is_none());
    };
    let mut rules = Vec::new();
    for code in ["ONE", "TWO"] {
        let definition = AssetDefinition::new(&genesis.chain_id, "issuer", code, 1, 6).unwrap();
        let rule = FastAssetRuleV1 {
            asset_id: FastAssetIdV1(
                hex_to_bytes(&definition.asset_id)
                    .unwrap()
                    .try_into()
                    .unwrap(),
            ),
            asset_definition_hash: postfiat_execution::fastswap_bridge::asset_definition_hash(
                &definition,
            )
            .unwrap(),
            issuer_address: definition.issuer.clone(),
            issuer_control_pubkey: keys[0].public_key.clone(),
            requires_authorization: false,
            freeze_enabled: false,
            clawback_enabled: false,
            fast_lane_enabled: true,
            valid_from_height: 1,
            valid_through_height: 100,
        };
        ledger.asset_definitions.push(definition);
        postfiat_execution::fastswap_control::register_fastlane_asset_rule(
            &mut ledger,
            rule.clone(),
        )
        .unwrap();
        rules.push(rule);
    }
    rules.sort_by_key(|rule| rule.asset_id);
    let mut policy = FastSwapPolicySnapshotV1 {
        domain: committee.domain.chain.clone(),
        policy_epoch: 1,
        policy_hash: FastSwapPolicyHashV1::ZERO,
        pair_asset_0: rules[0].asset_id,
        pair_asset_1: rules[1].asset_id,
        asset_rule_hash_0: rules[0].rule_hash().unwrap(),
        asset_rule_hash_1: rules[1].rule_hash().unwrap(),
        price_numerator: u128::from(u64::MAX) + 1,
        price_denominator: u128::MAX,
        rounding: FastSwapQuoteRoundingV1::Exact,
        nav_epoch: 1,
        market_envelope_hash: FastSwapMarketEnvelopeHashV1([21; 48]),
        valid_from_height: 12,
        valid_through_height: 100,
        fee_schedule_hash: FastSwapOpaqueHashV1([22; 48]),
        max_inputs_per_party: 1,
        max_outputs: 2,
        paused: false,
    };
    policy.policy_hash = policy.computed_hash().unwrap();
    execute_scheduled(
        &mut governance,
        &mut ledger,
        FastLaneControlActionV1::RegisterPolicy {
            policy: policy.clone(),
        },
        4,
        11,
    );
    assert_eq!(ledger.fastswap_policy_snapshots, vec![policy.clone()]);
    let fence = FastLanePrepareFenceV1 {
        committee_epoch: 1,
        policy_epoch: 1,
        finalized_primary_height: 14,
    };
    execute_scheduled(
        &mut governance,
        &mut ledger,
        FastLaneControlActionV1::StopPrepare {
            fence: fence.clone(),
        },
        5,
        13,
    );
    assert_eq!(ledger.fast_lane_prepare_fences, vec![fence.clone()]);

    let mut lane = FastLaneStateV1::empty(committee.domain.clone());
    lane.policy_snapshots.insert(policy.policy_hash, policy);
    lane.prepare_fences.insert(fence.policy_epoch, fence);
    let checkpoint =
        postfiat_execution::fastswap_checkpoint::build_fastlane_checkpoint(&lane, &ledger, None, 1)
            .unwrap();
    let votes = keys
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, key)| {
            let mut vote = FastLaneCheckpointVoteV1 {
                checkpoint: checkpoint.clone(),
                validator_id: format!("validator-{i}"),
                signature: vec![],
            };
            vote.signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                &key.private_key,
                &vote.signing_bytes().unwrap(),
                FASTLANE_CHECKPOINT_CONTEXT_V1,
            )
            .unwrap();
            vote
        })
        .collect();
    let final_checkpoint = FastLaneCheckpointCertificateV1 { votes };
    let mut short_checkpoint = final_checkpoint.clone();
    short_checkpoint.votes.pop();
    check_primary(&ledger, FastLanePrimaryOperationV1::AnchorCheckpoint { certificate: short_checkpoint }, 15, false);
    check_primary(&ledger, FastLanePrimaryOperationV1::AnchorCheckpoint { certificate: final_checkpoint.clone() }, 15, true);
    postfiat_execution::fastswap_checkpoint::anchor_fastlane_checkpoint(
        &mut ledger,
        &final_checkpoint,
    )
    .unwrap();
    let mut successor = committee.clone();
    successor.domain.committee_epoch = 2;
    successor.domain.committee_root = successor.computed_root().unwrap();
    execute_scheduled(
        &mut governance,
        &mut ledger,
        FastLaneControlActionV1::ActivateCommittee {
            committee: successor.clone(),
            final_checkpoint,
        },
        6,
        15,
    );
    assert_eq!(ledger.fastswap_committees.last(), Some(&successor));
    assert_eq!(cases.get(), 14);
    fs::remove_dir_all(temp).unwrap();
}
