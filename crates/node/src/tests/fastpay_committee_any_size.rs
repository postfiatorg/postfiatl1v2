use super::fastpay_payment_safety::{
    commit_fastlane_primary_for_test, copy_fastpay_node_dir, rewrite_fastpay_node_id,
    signed_owned_deposit_for_test, CERT_FEE,
};
use super::*;

/// All admitted text sizes, the first refused size and larger compact rosters.
const SIZES: [usize; 8] = [4, 5, 6, 7, 8, 10, 16, 25];

/// Health settings without the expiry lead time, for fixtures whose order
/// windows are a few blocks long.
fn quiet() -> postfiat_types::FastPayCommitteeHealthSettingsV1 {
    postfiat_types::FastPayCommitteeHealthSettingsV1::default().without_expiry()
}

fn health_of(data_dir: &Path) -> postfiat_types::FastPayCommitteeHealthV1 {
    status(NodeOptions {
        data_dir: data_dir.to_path_buf(),
    })
    .expect("status")
    .fastpay_committee
    .expect("status reports the FastPay committee")
}

fn owner_signed_transfer(
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
    domain: postfiat_types::OwnedCertificateDomain,
    committee_epoch: u64,
    valid_from: u64,
    input: postfiat_types::OwnedObjectRef,
    value: u64,
    asset: String,
    nonce: u64,
) -> postfiat_types::SignedOwnedTransferOrderV3 {
    let mut order = postfiat_types::OwnedTransferOrderV3 {
        domain,
        recovery: postfiat_types::FastPayOrderRecoveryV1 {
            owner_key_epoch: None,
            schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
            committee_epoch,
            lock_id: "00".repeat(48),
            valid_from_height: valid_from,
            expires_at_height: valid_from + 4,
            recovery_closes_at_height: valid_from + 8,
        },
        inputs: vec![input],
        outputs: vec![postfiat_types::OwnedOutputSpec {
            owner_pubkey_hex: "committee-any-size-recipient".to_string(),
            value: value - CERT_FEE,
            asset,
        }],
        fee: CERT_FEE,
        nonce,
        memos: Vec::new(),
    };
    order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
    let owner_signature = ml_dsa_65_sign_with_context(
        &owner.private_key,
        &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
    )
    .unwrap();
    postfiat_types::SignedOwnedTransferOrderV3 {
        order,
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex: bytes_to_hex(&owner_signature),
    }
}

/// Each admitted text committee has the consensus quorum. Before the
/// rotation the check reports the stale key; after it the committee matches;
/// a certificate with exactly the quorum verifies, one vote short is refused,
/// the rotated validator's old key adds nothing, and every set of n - 1
/// members (any single member off) certifies.
#[test]
fn fastpay_committee_prepare_and_certificate_threshold_at_each_size() {
    for size in SIZES {
        let started = std::time::Instant::now();
        let genesis = Genesis::new_with_validator_count("fastpay-committee-any-size", size as u32);
        let ids: Vec<String> = (0..size)
            .map(|index| format!("validator-{index}"))
            .collect();
        let keys: Vec<postfiat_crypto_provider::MlDsa65KeyPair> = (0..size)
            .map(|index| ml_dsa_65_keygen_from_seed(&[10 + index as u8; 32]))
            .collect();
        let registered: Vec<(String, String)> = ids
            .iter()
            .zip(&keys)
            .map(|(id, key)| (id.clone(), bytes_to_hex(&key.public_key)))
            .collect();
        let rotated = size - 1;
        let old_key = ml_dsa_65_keygen_from_seed(&[200; 32]);
        let mut epoch_one_keys = registered.clone();
        epoch_one_keys[rotated].1 = bytes_to_hex(&old_key.public_key);
        let policy = postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 11,
            max_validity_blocks: 100,
            max_recovery_blocks: 100,
        };
        let mut ledger = LedgerState::empty();
        ledger.fastpay_recovery_policy = Some(policy.clone());
        let epoch_one = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            genesis.chain_id.clone(),
            genesis_hash(&genesis),
            genesis.protocol_version,
            1,
            11,
            10_000,
            epoch_one_keys,
        );
        if size > postfiat_types::FASTPAY_LAUNCH_COMMITTEE_CAP {
            assert_eq!(
                epoch_one.unwrap_err(),
                "FastPay text quorum exceeds launch cap"
            );
            continue;
        }
        ledger.fastpay_recovery_committees.push(epoch_one.unwrap());
        let quorum = postfiat_ordering_fast::bft_quorum_threshold(size).unwrap();
        let faults = size - quorum;

        // The check fires: validator-(n-1) holds a stale key in epoch 1.
        let before = postfiat_types::fastpay_committee_health_v1(
            &ledger.fastpay_recovery_committees,
            2_000,
            &ids,
            &registered,
            quiet(),
        )
        .unwrap();
        assert_eq!(before.state, "drift", "size {size}");
        assert_eq!(
            before.latest.as_ref().unwrap().stale_key_members,
            vec![ids[rotated].clone()]
        );
        assert_eq!(before.spare_signers, size - 1 - quorum);

        let prepared = prepare_next_fastpay_committee(FastPayCommitteeInputs {
            ledger: &ledger,
            installing_height: 2_001,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
            active_validators: &ids,
            registered_keys: &registered,
            member_keys: &registered,
            requested_valid_from_height: None,
            new_orders_through_height: None,
            committee_rules_v1_active: false,
            min_window_blocks: FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS,
            commitment_version: postfiat_types::FastPayRecoveryCommitmentVersion::V2,
        })
        .unwrap_or_else(|error| panic!("size {size}: {error}"));
        let epoch2 = prepared.payload.committee.clone();
        assert_eq!(
            (
                epoch2.committee_epoch,
                epoch2.valid_from_height,
                epoch2.quorum
            ),
            (2, 10_001, quorum),
            "size {size}"
        );
        // Members are in canonical text order (validator-10 before validator-2).
        let mut canonical = registered.clone();
        canonical.sort();
        assert_eq!(epoch2.validator_public_keys(), canonical);

        let batch = unsigned_fastpay_recovery_governance_batch(
            &genesis,
            prepared.payload.clone(),
            ids.clone(),
            ids.clone(),
            0,
        )
        .unwrap();
        assert_eq!(
            postfiat_execution::execute_fastpay_recovery_governance_update_v1(
                &mut ledger,
                &batch.fastpay_recovery_bootstraps[0],
                2_001,
            )
            .unwrap(),
            postfiat_execution::FastPayRecoveryGovernanceOutcomeV1::CommitteeRotated
        );
        let installed = postfiat_types::fastpay_committee_health_v1(
            &ledger.fastpay_recovery_committees,
            2_001,
            &ids,
            &registered,
            quiet(),
        )
        .unwrap();
        assert_eq!(installed.state, "drift", "epoch 1 still admits orders");
        assert!(installed.latest.as_ref().unwrap().matches_validator_set);
        assert!(installed
            .warning
            .as_deref()
            .unwrap()
            .contains("Epoch 2 matches the validator set and admits orders from height 10001"));
        let after = postfiat_types::fastpay_committee_health_v1(
            &ledger.fastpay_recovery_committees,
            10_001,
            &ids,
            &registered,
            quiet(),
        )
        .unwrap();
        assert_eq!(after.state, "ok", "size {size}");
        assert_eq!(after.active.as_ref().unwrap().committee_epoch, 2);
        assert_eq!(after.spare_signers, faults);

        // Certificates under epoch 2.
        let owner = ml_dsa_65_keygen_from_seed(&[250; 32]);
        let signed = owner_signed_transfer(
            &owner,
            epoch2.certificate_domain(),
            2,
            10_001,
            postfiat_types::OwnedObjectRef {
                id: "11".repeat(48),
                version: 1,
            },
            99 + CERT_FEE,
            "PFT".to_string(),
            1,
        );
        let signing_bytes = postfiat_execution::owned_transfer_v3_signing_bytes(&signed.order);
        let sign = |key: &postfiat_crypto_provider::MlDsa65KeyPair| {
            bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &key.private_key,
                    &signing_bytes,
                    postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                )
                .unwrap(),
            )
        };
        let votes: Vec<postfiat_types::OwnedTransferVote> = ids
            .iter()
            .zip(&keys)
            .map(|(id, key)| postfiat_types::OwnedTransferVote {
                validator_id: id.clone(),
                signature_hex: sign(key),
            })
            .collect();
        let verify = |votes: Vec<postfiat_types::OwnedTransferVote>| {
            postfiat_execution::verify_owned_transfer_certificate_v3(
                &postfiat_types::OwnedTransferCertificateV3 {
                    order: signed.order.clone(),
                    owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
                    owner_signature_hex: signed.owner_signature_hex.clone(),
                    votes,
                },
                &epoch2.validator_public_keys(),
                &epoch2.certificate_domain(),
                2,
                &policy,
                10_001,
                epoch2.quorum,
            )
        };
        assert_eq!(verify(votes[..quorum].to_vec()), Ok(quorum), "size {size}");
        assert_eq!(
            verify(votes[..quorum - 1].to_vec()),
            Err(postfiat_execution::OwnedTransferError::InsufficientQuorum {
                have: quorum - 1,
                need: quorum
            }),
            "size {size}: one short of the threshold"
        );
        if quorum >= 2 {
            // q - 1 current members plus the rotated validator signing with
            // its old key: the old key is not counted.
            let mut with_old_key = votes[..quorum - 1].to_vec();
            with_old_key.push(postfiat_types::OwnedTransferVote {
                validator_id: ids[rotated].clone(),
                signature_hex: sign(&old_key),
            });
            assert!(
                matches!(
                    verify(with_old_key),
                    Err(postfiat_execution::OwnedTransferError::InsufficientQuorum { .. })
                ),
                "size {size}: the rotated-out key counted"
            );
        }
        for off in 0..size {
            let others: Vec<_> = votes
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != off)
                .map(|(_, vote)| vote.clone())
                .collect();
            assert_eq!(
                verify(others),
                Ok(size - 1),
                "size {size}, validator-{off} off"
            );
        }
        eprintln!(
            "committee-any-size | n={size} quorum={quorum} f={faults} | prepared epoch 2 \
             valid_from 10001 | before: {} spare {} | after: {} spare {} | q votes ok, q-1 \
             refused, old key not counted, all {size} single-off sets certify | {} ms",
            before.state,
            before.spare_signers,
            after.state,
            after.spare_signers,
            started.elapsed().as_millis()
        );
    }
}

/// At every admitted text size, from a real data directory: `fastpay-committee-prepare`
/// builds the next epoch with the consensus quorum, `status` and
/// `fastpay-committee-check` report the stale key, and `top` turns it into a
/// warning.
#[test]
fn fastpay_committee_prepare_and_status_check_from_data_dir_at_each_size() {
    for size in SIZES {
        let root = unique_test_dir(&format!("postfiat-fastpay-committee-size-{size}"));
        init(InitOptions {
            data_dir: root.clone(),
            chain_id: format!("fastpay-committee-size-{size}"),
            node_id: "validator-0".to_string(),
            validator_count: size as u32,
        })
        .expect("init");
        let store = NodeStore::new(&root);
        let genesis = store.read_genesis().unwrap();
        store
            .write_chain_tip(&ChainTipState {
                schema: CHAIN_TIP_SCHEMA.to_string(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height: 1115,
                block_hash: "aa".repeat(48),
                state_root: "bb".repeat(48),
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            })
            .unwrap();
        let registered = load_validator_pubkeys(&root).unwrap();
        assert_eq!(registered.len(), size);
        let rotated_id = format!("validator-{}", size - 1);
        let mut epoch_one_keys = registered.clone();
        epoch_one_keys
            .iter_mut()
            .find(|(id, _)| id == &rotated_id)
            .unwrap()
            .1 = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[201; 32]).public_key);
        let mut ledger = store.read_ledger().unwrap();
        ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
            retired_schemes: Default::default(),
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 11,
            max_validity_blocks: 100,
            max_recovery_blocks: 100,
        });
        let epoch_one = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            genesis.chain_id.clone(),
            genesis_hash(&genesis),
            genesis.protocol_version,
            1,
            11,
            10_000,
            epoch_one_keys,
        );
        if size > postfiat_types::FASTPAY_LAUNCH_COMMITTEE_CAP {
            assert_eq!(
                epoch_one.unwrap_err(),
                "FastPay text quorum exceeds launch cap"
            );
            std::fs::remove_dir_all(root).unwrap();
            continue;
        }
        ledger.fastpay_recovery_committees.push(epoch_one.unwrap());
        store.write_ledger(&ledger).unwrap();
        let quorum = postfiat_ordering_fast::bft_quorum_threshold(size).unwrap();

        let health = health_of(&root);
        assert_eq!(health.state, "drift");
        assert_eq!(
            health.latest.as_ref().unwrap().stale_key_members,
            vec![rotated_id.clone()]
        );
        assert_eq!(
            (
                health.active.as_ref().unwrap().eligible_signers,
                health.spare_signers
            ),
            (size - 1, size - 1 - quorum)
        );
        assert_eq!(fastpay_committee_check(&root).unwrap(), health);
        let status_json = serde_json::to_value(
            status(NodeOptions {
                data_dir: root.clone(),
            })
            .unwrap(),
        )
        .unwrap();
        let warning =
            crate::validator_top::fastpay_committee_top_warning(&status_json).expect("top warns");
        assert_eq!(warning.code, "FASTPAY_COMMITTEE_DRIFT");
        let expected_severity = if size - 1 - quorum == 0 {
            "critical"
        } else {
            "warn"
        };
        assert_eq!(warning.severity, expected_severity, "size {size}");

        let output = fastpay_committee_prepare(FastPayCommitteePrepareOptions {
            data_dir: root.clone(),
            registry_file: None,
            valid_from_height: None,
            new_orders_through_height: None,
            verify_batch_file: None,
            proposal_slot: None,
            min_window_blocks: None,
            commitment_version: None,
        })
        .unwrap_or_else(|error| panic!("size {size}: {error}"));
        assert_eq!(output["committee_size"], size);
        assert_eq!(output["quorum"], quorum);
        assert_eq!(output["record"]["quorum"], quorum);
        assert_eq!(output["fault_tolerance"], size - quorum);
        assert_eq!(output["governance_signers_required"], quorum);
        assert_eq!(
            output["replaced_member_keys"],
            serde_json::json!([rotated_id])
        );
        assert_eq!(output["health_now"]["state"], "drift");
        assert_eq!(output["health_after_rotation"]["state"], "ok");
        assert_eq!(
            output["health_after_rotation"]["spare_signers"],
            size - quorum
        );
        eprintln!(
            "committee-any-size data-dir | n={size} | status: {} eligible {} quorum {} spare {} \
             | top: {} {} | prepare: epoch {} quorum {} f {} signers {} | after: {}",
            health.state,
            health.active.as_ref().unwrap().eligible_signers,
            health.active.as_ref().unwrap().quorum,
            health.spare_signers,
            warning.code,
            warning.severity,
            output["record"]["committee_epoch"],
            output["quorum"],
            output["fault_tolerance"],
            output["governance_signers_required"],
            output["health_after_rotation"]["state"],
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The live sequence on an `n`-validator in-process chain: epoch 1 over the
/// genesis keys, the last validator's key rotated through governance, the
/// check firing, `fastpay-committee-prepare` building epoch 2, all `n`
/// validators signing it, `--verify-batch` checking the signed batch, the
/// install, and then one payment per validator with that validator off. Each
/// payment is signed and applied by the other `n - 1` through
/// `owned_sign_v3` / `owned_apply_v3`, and each signed acknowledgement is
/// checked against the signer's current key. A certificate one vote short of
/// the quorum is refused by `owned_apply_v3`.
fn rotated_committee_pays_with_any_single_validator_off(size: usize) {
    let timer = std::time::Instant::now();
    let mut lap = std::time::Instant::now();
    let mut step = |name: &str, detail: String| {
        eprintln!(
            "rotation n={size} | {name} | {detail} | {} ms",
            lap.elapsed().as_millis()
        );
        lap = std::time::Instant::now();
    };
    let root = unique_test_dir(&format!("postfiat-fastpay-rotation-any-off-{size}"));
    let source_dir = root.join("validator-0");
    init(InitOptions {
        data_dir: source_dir.clone(),
        chain_id: format!("postfiat-fastpay-rotation-any-off-{size}"),
        node_id: "validator-0".to_string(),
        validator_count: size as u32,
    })
    .expect("init");
    let store = NodeStore::new(&source_dir);
    let genesis = store.read_genesis().expect("genesis");
    let validators = local_validator_ids(size as u32).expect("validator IDs");
    let rotated_id = validators[size - 1].clone();
    let genesis_keys =
        read_validator_key_file(&source_dir.join(VALIDATOR_KEYS_FILE)).expect("keys");
    let tip = |store: &NodeStore| store.read_chain_tip().unwrap().height;
    let quorum = postfiat_ordering_fast::bft_quorum_threshold(size).unwrap();

    // Epoch 1 over the genesis keys, orders through height 10.
    let epoch1 = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        2,
        10,
        genesis_keys
            .validators
            .iter()
            .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
            .collect(),
    )
    .expect("epoch 1");
    let policy = postfiat_types::FastPayRecoveryPolicyV1 {
        retired_schemes: Default::default(),
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
        activation_height: 2,
        max_validity_blocks: 4,
        max_recovery_blocks: 4,
    };
    let payload_file = root.join("epoch1-payload.json");
    let bootstrap_file = root.join("epoch1-bootstrap.json");
    atomic_write(
        &payload_file,
        serde_json::to_vec(&postfiat_types::FastPayRecoveryGovernancePayloadV1 {
            policy,
            committee: epoch1.clone(),
        })
        .unwrap(),
    )
    .unwrap();
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: source_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        veto_until_height: 0,
        payload_file,
        amendment_file: root.join("epoch1-amendment.json"),
        batch_file: bootstrap_file.clone(),
    })
    .expect("epoch 1 bootstrap");
    let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
        data_dir: source_dir.clone(),
        batch_file: bootstrap_file,
        certificate_file: None,
    })
    .expect("apply epoch 1");
    assert!(receipts[0].accepted, "{receipts:?}");
    let health = health_of(&source_dir);
    assert_eq!(health.state, "inactive", "epoch 1 starts at height 2");
    step(
        "epoch 1 bootstrap",
        format!(
            "height {}; quorum {}; status: {} ({})",
            tip(&store),
            epoch1.quorum,
            health.state,
            health.warning.unwrap_or_default()
        ),
    );

    // Governed rotation of the last validator's key.
    let registry_path = source_dir.join(VALIDATOR_REGISTRY_FILE);
    let registry = read_validator_registry_file(&registry_path).unwrap();
    let mut rotated = registry.clone();
    let replacement = ml_dsa_65_keygen_from_seed(&[95; 32]);
    let previous = rotated
        .validators
        .iter_mut()
        .find(|v| v.node_id == rotated_id)
        .unwrap();
    let old_entry = ValidatorRegistryEntry {
        node_id: previous.node_id.clone(),
        algorithm_id: previous.algorithm_id.clone(),
        public_key_hex: previous.public_key_hex.clone(),
        active: true,
    };
    previous.public_key_hex = bytes_to_hex(&replacement.public_key);
    let new_entry = ValidatorRegistryEntry {
        public_key_hex: previous.public_key_hex.clone(),
        ..old_entry.clone()
    };
    let previous_entry_file = root.join("previous-entry.json");
    let new_entry_file = root.join("replacement-entry.json");
    atomic_write(
        &previous_entry_file,
        serde_json::to_vec(&old_entry).unwrap(),
    )
    .unwrap();
    atomic_write(&new_entry_file, serde_json::to_vec(&new_entry).unwrap()).unwrap();
    let update_file = root.join("rotation-update.json");
    create_validator_registry_update(ValidatorRegistryUpdateOptions {
        data_dir: source_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        activation_height: tip(&store) + 1,
        previous_registry_root: validator_registry_root(&registry, &validators).unwrap(),
        new_registry_root: validator_registry_root(&rotated, &validators).unwrap(),
        previous_validators: validators.clone(),
        new_validators: validators.clone(),
        operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
        subject_node_id: rotated_id.clone(),
        previous_record_file: Some(previous_entry_file),
        new_record_file: Some(new_entry_file),
        update_file: update_file.clone(),
    })
    .expect("rotation update");
    let batch_file = root.join("rotation-batch.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: source_dir.clone(),
        amendment_file: None,
        registry_update_file: Some(update_file),
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
        data_dir: source_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("commit rotation");
    assert!(
        receipts.iter().any(|receipt| receipt.accepted),
        "{receipts:?}"
    );
    let mut current_keys = genesis_keys.clone();
    let member = current_keys
        .validators
        .iter_mut()
        .find(|v| v.node_id == rotated_id)
        .unwrap();
    member.public_key_hex = bytes_to_hex(&replacement.public_key);
    member.private_key_hex = bytes_to_hex(&replacement.private_key);
    write_validator_key_file(&source_dir.join(VALIDATOR_KEYS_FILE), &current_keys).unwrap();

    // The check fires on status, fastpay-committee-check and top.
    let drift = health_of(&source_dir);
    let differs = |health: &postfiat_types::FastPayCommitteeHealthV1| {
        health
            .findings
            .iter()
            .any(|finding| finding.contains("differs from the validator set"))
    };
    assert!(differs(&drift), "{drift:?}");
    assert_eq!(
        drift.latest.as_ref().unwrap().stale_key_members,
        vec![rotated_id.clone()]
    );
    let active = drift.active.clone().unwrap();
    assert_eq!((active.eligible_signers, active.quorum), (size - 1, quorum));
    assert_eq!(drift.spare_signers, size - 1 - quorum);
    assert!(differs(&fastpay_committee_check(&source_dir).unwrap()));
    let top = crate::validator_top::fastpay_committee_top_warning(
        &serde_json::to_value(
            status(NodeOptions {
                data_dir: source_dir.clone(),
            })
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    step(
        "key rotated; check fires",
        format!(
            "height {}; status {} eligible {}/{} quorum {} spare {}; top [{}] {}: {}",
            tip(&store),
            drift.state,
            active.eligible_signers,
            active.size,
            active.quorum,
            drift.spare_signers,
            top.code,
            top.severity,
            top.message
        ),
    );

    // Prepare epoch 2 from the node's validator set and registry.
    let prepare = |verify_batch_file: Option<PathBuf>,
                   proposal_slot: Option<u64>,
                   new_orders_through_height: Option<u64>| {
        fastpay_committee_prepare(FastPayCommitteePrepareOptions {
            data_dir: source_dir.clone(),
            registry_file: None,
            valid_from_height: None,
            new_orders_through_height,
            verify_batch_file,
            proposal_slot,
            min_window_blocks: Some(1),
            commitment_version: None,
        })
    };
    let prepared = prepare(None, None, None).expect("prepare epoch 2");
    let payload: postfiat_types::FastPayRecoveryGovernancePayloadV1 =
        serde_json::from_value(prepared["payload"].clone()).unwrap();
    let epoch2 = payload.committee.clone();
    assert_eq!(
        (
            epoch2.committee_epoch,
            epoch2.valid_from_height,
            epoch2.quorum
        ),
        (2, 11, quorum)
    );
    assert_eq!(
        prepared["replaced_member_keys"],
        serde_json::json!([rotated_id])
    );
    assert_eq!(prepared["health_after_rotation"]["state"], "ok");

    // All validators sign with their current registry keys.
    let payload_file = root.join("epoch2-payload.json");
    let amendment_file = root.join("epoch2-amendment.unsigned.json");
    let signed_amendment_file = root.join("epoch2-amendment.signed.json");
    let unsigned_batch_file = root.join("epoch2-batch.unsigned.json");
    let batch_file = root.join("epoch2-batch.json");
    atomic_write(&payload_file, serde_json::to_vec(&payload).unwrap()).unwrap();
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: source_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        veto_until_height: 0,
        payload_file: payload_file.clone(),
        amendment_file: amendment_file.clone(),
        batch_file: unsigned_batch_file.clone(),
    })
    .expect("unsigned epoch 2 batch");
    let slot = tip(&store) + 1;
    let key_files = write_split_validator_key_files(&root, &current_keys);
    let authorizations = key_files
        .iter()
        .map(|(validator, key_file)| {
            let authorization_file = root.join(format!("{validator}.epoch2-authorization.json"));
            sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                data_dir: source_dir.clone(),
                amendment_file: amendment_file.clone(),
                validator: validator.clone(),
                validator_key_file: key_file.clone(),
                proposal_slot: slot,
                expires_at_height: slot + 6,
                authorization_file: authorization_file.clone(),
            })
            .expect("sign epoch 2 authorization");
            authorization_file
        })
        .collect::<Vec<_>>();
    assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
        data_dir: source_dir.clone(),
        amendment_file,
        authorization_files: authorizations,
        proposal_slot: slot,
        output_file: signed_amendment_file.clone(),
    })
    .expect("assemble authorizations");
    assemble_signed_fastpay_recovery_governance_bootstrap(
        SignedFastPayRecoveryGovernanceBootstrapOptions {
            data_dir: source_dir.clone(),
            payload_file,
            signed_amendment_file,
            proposal_slot: slot,
            batch_file: batch_file.clone(),
        },
    )
    .expect("assemble signed epoch 2 batch");

    // `--verify-batch`: the signed batch matches, its signatures check at the
    // slot; it needs the slot; a batch for another record is refused.
    let verified = prepare(Some(batch_file.clone()), Some(slot), None).expect("verify batch");
    let verification = &verified["batch_verification"];
    assert_eq!(verification["payload_matches_prepared"], true);
    assert_eq!(verification["signatures"], size);
    assert_eq!(verification["signatures_required"], quorum);
    assert_eq!(verification["signatures_checked"], true);
    let no_slot = prepare(Some(batch_file.clone()), None, None).unwrap_err();
    assert!(no_slot.to_string().contains("--proposal-slot"), "{no_slot}");
    let other = prepare(None, None, Some(epoch2.new_orders_through_height + 1)).unwrap();
    let other_payload_file = root.join("epoch2-other-payload.json");
    atomic_write(
        &other_payload_file,
        serde_json::to_vec(&other["payload"]).unwrap(),
    )
    .unwrap();
    let other_batch_file = root.join("epoch2-other-batch.json");
    create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
        data_dir: source_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        veto_until_height: 0,
        payload_file: other_payload_file,
        amendment_file: root.join("epoch2-other-amendment.json"),
        batch_file: other_batch_file.clone(),
    })
    .unwrap();
    let mismatch = prepare(Some(other_batch_file), None, None).unwrap_err();
    assert!(
        mismatch.to_string().contains("different FastPay committee"),
        "{mismatch}"
    );

    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: source_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply signed epoch 2 batch");
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(receipts[0].code, "fastpay_recovery_committee_rotated");
    let pending = health_of(&source_dir);
    assert!(differs(&pending), "{pending:?}");
    assert!(pending.latest.as_ref().unwrap().matches_validator_set);
    step(
        "epoch 2 signed, verified and installed",
        format!(
            "height {}; {} signatures checked at slot {slot}; other-record batch: {}; status {}: {}",
            tip(&store),
            verification["signatures"],
            mismatch,
            pending.state,
            pending.warning.clone().unwrap_or_default()
        ),
    );

    // Fund one input per validator, then reach the epoch-2 start height.
    let owner = ml_dsa_65_keygen_from_seed(&[96; 32]);
    let owner_pubkey_hex = bytes_to_hex(&owner.public_key);
    let faucet = read_transfer_key_file(&source_dir, None).expect("faucet key");
    let mut sequence = 0u64;
    let deposit = |value: u64, sequence: &mut u64| {
        *sequence += 1;
        let receipt = commit_fastlane_primary_for_test(
            &source_dir,
            &format!("deposit-{sequence}"),
            signed_owned_deposit_for_test(
                &genesis,
                &faucet,
                owner.public_key.clone(),
                *sequence,
                value,
                [*sequence as u8; 32],
            ),
        );
        assert!(receipt.accepted, "{receipt:?}");
    };
    for _ in 0..size {
        deposit(99 + CERT_FEE, &mut sequence);
    }
    while tip(&store) < epoch2.valid_from_height {
        deposit(1, &mut sequence);
    }
    let pay_height = tip(&store);
    let ok = health_of(&source_dir);
    // The fixture's 9-block window is inside the expiry lead time, so the
    // only finding allowed is the expiry alarm.
    assert!(
        ok.state == "ok"
            || ok
                .findings
                .iter()
                .all(|finding| finding.contains("stops admitting orders")),
        "{ok:?}"
    );
    assert_eq!(ok.active.as_ref().unwrap().committee_epoch, 2);
    assert_eq!(ok.spare_signers, size - quorum);
    let inputs: Vec<_> = store
        .read_ledger()
        .unwrap()
        .owned_objects
        .into_iter()
        .filter(|object| {
            object.owner_pubkey_hex == owner_pubkey_hex && object.value == 99 + CERT_FEE
        })
        .collect();
    assert_eq!(inputs.len(), size);
    step(
        "epoch 2 active",
        format!(
            "height {pay_height}; status {} spare {}; {size} funded inputs",
            ok.state, ok.spare_signers
        ),
    );

    let mut data_dirs = vec![source_dir.clone()];
    for validator in validators.iter().skip(1) {
        let data_dir = root.join(validator);
        copy_fastpay_node_dir(&source_dir, &data_dir);
        rewrite_fastpay_node_id(&data_dir, validator);
        data_dirs.push(data_dir);
    }
    let options = |index: usize| NodeOptions {
        data_dir: data_dirs[index].clone(),
    };

    for off in 0..size {
        let input = &inputs[off];
        let signed = owner_signed_transfer(
            &owner,
            epoch2.certificate_domain(),
            2,
            pay_height,
            postfiat_types::OwnedObjectRef {
                id: input.id.clone(),
                version: input.version,
            },
            input.value,
            input.asset.clone(),
            off as u64 + 1,
        );
        let signed_json = serde_json::to_string(&signed).unwrap();
        let signers: Vec<usize> = (0..size).filter(|index| *index != off).collect();
        let votes = signers
            .iter()
            .map(|&index| {
                serde_json::from_str::<postfiat_types::OwnedTransferVote>(
                    &owned_sign_v3(options(index), &signed_json, &validators[index])
                        .unwrap_or_else(|error| panic!("{} vote: {error}", validators[index])),
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        let certificate = |votes: &[postfiat_types::OwnedTransferVote]| {
            serde_json::to_string(&postfiat_types::OwnedTransferCertificateV3 {
                order: signed.order.clone(),
                owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
                owner_signature_hex: signed.owner_signature_hex.clone(),
                votes: votes.to_vec(),
            })
            .unwrap()
        };
        if off == 0 {
            let short = owned_apply_v3(
                options(signers[0]),
                &certificate(&votes[..quorum - 1]),
                &validators[signers[0]],
            )
            .unwrap_err();
            assert!(short.to_string().contains("InsufficientQuorum"), "{short}");
            step(
                "one vote short",
                format!("{} of {quorum} votes: {short}", quorum - 1),
            );
        }
        let full = certificate(&votes);
        for &index in &signers {
            let ack: postfiat_types::FastPayApplyAckV1 = serde_json::from_str(
                &owned_apply_v3(options(index), &full, &validators[index])
                    .unwrap_or_else(|error| panic!("{} apply: {error}", validators[index])),
            )
            .expect("signed ack");
            assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
                &ack,
                &current_keys.validators[index].public_key_hex
            ));
        }
        step(
            "payment",
            format!(
                "{} off: certified by {} of {size} (quorum {quorum}), {} signed acks verified",
                validators[off],
                votes.len(),
                signers.len()
            ),
        );
    }
    eprintln!(
        "rotation n={size} | total | {} ms",
        timer.elapsed().as_millis()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fastpay_rotated_committee_pays_with_any_single_validator_off_n4() {
    rotated_committee_pays_with_any_single_validator_off(4);
}

#[test]
fn fastpay_rotated_committee_pays_with_any_single_validator_off_n6() {
    rotated_committee_pays_with_any_single_validator_off(6);
}

#[test]
fn fastpay_rotated_committee_pays_with_any_single_validator_off_n7() {
    rotated_committee_pays_with_any_single_validator_off(7);
}

/// The health states the rotation tests do not reach: too few signers
/// (stalled), an expired window with nothing after it (inactive), and a
/// validator set that grew or shrank without a new committee (drift).
#[test]
fn fastpay_committee_health_reports_stalled_expired_and_set_changes() {
    let key = |seed: u8| bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[seed; 32]).public_key);
    let ids: Vec<String> = (0..6).map(|index| format!("validator-{index}")).collect();
    let registered: Vec<(String, String)> = ids
        .iter()
        .enumerate()
        .map(|(index, id)| (id.clone(), key(40 + index as u8)))
        .collect();
    let committee = |members: Vec<(String, String)>| {
        postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            "fastpay-health".to_string(),
            "11".repeat(48),
            1,
            1,
            10,
            100,
            members,
        )
        .unwrap()
    };
    let health = |committees: &[postfiat_types::FastPayRecoveryCommitteeV1],
                  height: u64,
                  set: &[String],
                  keys: &[(String, String)]| {
        postfiat_types::fastpay_committee_health_v1(committees, height, set, keys, quiet()).unwrap()
    };
    assert!(
        postfiat_types::fastpay_committee_health_v1(&[], 50, &ids, &registered, quiet()).is_none()
    );

    let ok = health(&[committee(registered.clone())], 50, &ids, &registered);
    assert_eq!(
        (ok.state.as_str(), ok.spare_signers, ok.warning.is_none()),
        ("ok", 1, true)
    );

    // Two stale keys: 4 of 6 can sign, quorum 5.
    let mut two_stale = registered.clone();
    two_stale[4].1 = key(90);
    two_stale[5].1 = key(91);
    let stalled = health(&[committee(two_stale)], 50, &ids, &registered);
    assert_eq!(stalled.state, "stalled");
    assert_eq!(stalled.active.as_ref().unwrap().eligible_signers, 4);
    assert!(stalled
        .warning
        .as_deref()
        .unwrap()
        .starts_with("FastPay is stopped"));
    let top = crate::validator_top::fastpay_committee_top_warning(
        &serde_json::json!({ "fastpay_committee": stalled }),
    )
    .unwrap();
    assert_eq!(
        (top.code.as_str(), top.severity.as_str()),
        ("FASTPAY_COMMITTEE_STALLED", "critical")
    );

    // Past the window with no later epoch.
    let expired = health(&[committee(registered.clone())], 101, &ids, &registered);
    assert_eq!(expired.state, "inactive");
    assert!(expired.active.is_none());
    assert!(expired.warning.unwrap().contains("stopped at height 100"));

    // The validator set grew to seven: validator-6 is not a member.
    let mut seven = ids.clone();
    seven.push("validator-6".to_string());
    let mut seven_keys = registered.clone();
    seven_keys.push(("validator-6".to_string(), key(46)));
    let grown = health(&[committee(registered.clone())], 50, &seven, &seven_keys);
    assert_eq!(grown.state, "drift");
    assert_eq!(
        grown.latest.as_ref().unwrap().validators_not_in_committee,
        vec!["validator-6".to_string()]
    );
    assert_eq!(grown.validator_set_size, 7);

    // validator-5 left the set: still a member, no longer counted as a signer.
    let five = ids[..5].to_vec();
    let shrunk = health(
        &[committee(registered.clone())],
        50,
        &five,
        &registered[..5],
    );
    assert_eq!(shrunk.state, "drift");
    assert_eq!(
        shrunk.latest.as_ref().unwrap().members_not_in_validator_set,
        vec!["validator-5".to_string()]
    );
    assert_eq!(shrunk.active.as_ref().unwrap().eligible_signers, 5);
    assert_eq!(shrunk.spare_signers, 0);
}
