//! Regression tests for the review of PR #365: the FastPay committee rules v1
//! (who may install a committee, what it may contain), recovery from a lapsed
//! order window, owned deposits with no committee, the signing path after a
//! validator is admitted or removed, and rotating a key back.

use super::fastpay_payment_safety::{
    commit_fastlane_primary_for_test, copy_fastpay_node_dir, rewrite_fastpay_node_id,
    signed_owned_deposit_for_test, CERT_FEE,
};
use super::*;

struct Chain {
    root: PathBuf,
    dir: PathBuf,
    store: NodeStore,
    genesis: Genesis,
    validators: Vec<String>,
    keys: ValidatorKeyFile,
    faucet: DevKeyFile,
    owner: postfiat_crypto_provider::MlDsa65KeyPair,
    sequence: u64,
}

impl Chain {
    /// `size` validators, FastPay epoch 1 over the genesis keys admitting
    /// orders from height 2 through `epoch1_through`.
    fn new(label: &str, size: usize, epoch1_through: u64) -> Self {
        let root = unique_test_dir(&format!("postfiat-fastpay-rules-v1-{label}"));
        let dir = root.join("validator-0");
        init(InitOptions {
            data_dir: dir.clone(),
            chain_id: format!("postfiat-fastpay-rules-v1-{label}"),
            node_id: "validator-0".to_string(),
            validator_count: size as u32,
        })
        .expect("init");
        let store = NodeStore::new(&dir);
        let genesis = store.read_genesis().expect("genesis");
        let validators = local_validator_ids(size as u32).expect("validator IDs");
        let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE)).expect("keys");
        let epoch1 = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            genesis.chain_id.clone(),
            genesis_hash(&genesis),
            genesis.protocol_version,
            1,
            2,
            epoch1_through,
            keys.validators
                .iter()
                .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
                .collect(),
        )
        .expect("epoch 1");
        let payload_file = root.join("epoch1-payload.json");
        atomic_write(
            &payload_file,
            serde_json::to_vec(&postfiat_types::FastPayRecoveryGovernancePayloadV1 {
                policy: postfiat_types::FastPayRecoveryPolicyV1 {
                    retired_schemes: Default::default(),
                    schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
                    activation_height: 2,
                    max_validity_blocks: 4,
                    max_recovery_blocks: 4,
                },
                committee: epoch1,
            })
            .unwrap(),
        )
        .unwrap();
        let bootstrap_file = root.join("epoch1-bootstrap.json");
        create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
            data_dir: dir.clone(),
            validators: validators.clone(),
            support: validators.clone(),
            veto_until_height: 0,
            payload_file,
            amendment_file: root.join("epoch1-amendment.json"),
            batch_file: bootstrap_file.clone(),
        })
        .expect("epoch 1 bootstrap");
        let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
            data_dir: dir.clone(),
            batch_file: bootstrap_file,
            certificate_file: None,
        })
        .expect("apply epoch 1");
        assert!(receipts[0].accepted, "{receipts:?}");
        let faucet = read_transfer_key_file(&dir, None).expect("faucet key");
        Self {
            root,
            dir,
            store,
            genesis,
            validators,
            keys,
            faucet,
            owner: ml_dsa_65_keygen_from_seed(&[97; 32]),
            sequence: 0,
        }
    }

    fn tip(&self) -> u64 {
        self.store.read_chain_tip().unwrap().height
    }

    /// Schedules the FastPay committee rules v1 from `height` (state only).
    fn schedule_rules_v1(&self, height: u64) {
        let mut governance = self.store.read_governance().unwrap();
        governance.amendments.push(GovernanceAmendment {
            amendment_id: format!("fastpay-rules-v1-{height}"),
            chain_id: self.genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&self.genesis),
            protocol_version: self.genesis.protocol_version,
            instance_id: "test".to_string(),
            proposal_id: "test".to_string(),
            certificate_id: "test".to_string(),
            proposer: self.validators[0].clone(),
            validators: self.validators.clone(),
            quorum: self.validators.len(),
            support: self.validators.clone(),
            votes: Vec::new(),
            signed_authorizations: Vec::new(),
            kind: postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT
                .to_string(),
            value: height as u32,
            activation_height: height,
            veto_until_height: 0,
            paused: false,
        });
        self.store.write_governance(&governance).unwrap();
    }

    fn deposit_transaction(&mut self, value: u64) -> postfiat_types::FastLanePrimaryTransactionV1 {
        self.sequence += 1;
        signed_owned_deposit_for_test(
            &self.genesis,
            &self.faucet,
            self.owner.public_key.clone(),
            self.sequence,
            value,
            [self.sequence as u8; 32],
        )
    }

    fn deposit(&mut self, value: u64) {
        let transaction = self.deposit_transaction(value);
        let receipt = commit_fastlane_primary_for_test(
            &self.dir,
            &format!("deposit-{}", self.sequence),
            transaction,
        );
        assert!(receipt.accepted, "{receipt:?}");
    }

    fn prepare(
        &self,
        verify_batch_file: Option<PathBuf>,
        proposal_slot: Option<u64>,
    ) -> io::Result<serde_json::Value> {
        self.prepare_through(None, verify_batch_file, proposal_slot)
    }

    fn prepare_through(
        &self,
        new_orders_through_height: Option<u64>,
        verify_batch_file: Option<PathBuf>,
        proposal_slot: Option<u64>,
    ) -> io::Result<serde_json::Value> {
        fastpay_committee_prepare(FastPayCommitteePrepareOptions {
            data_dir: self.dir.clone(),
            registry_file: None,
            valid_from_height: None,
            new_orders_through_height,
            verify_batch_file,
            proposal_slot,
            min_window_blocks: Some(1),
            commitment_version: None,
        })
    }

    /// Builds the install batch for `payload` with `support` as signers,
    /// signs it with their current keys at the next slot, and assembles it.
    /// Returns the batch file and the slot, or the assembly error.
    fn sign_install(
        &self,
        label: &str,
        payload: &postfiat_types::FastPayRecoveryGovernancePayloadV1,
        signers: &[usize],
    ) -> io::Result<(PathBuf, u64)> {
        let support: Vec<String> = signers
            .iter()
            .map(|&i| self.validators[i].clone())
            .collect();
        let payload_file = self.root.join(format!("{label}-payload.json"));
        let amendment_file = self.root.join(format!("{label}-amendment.json"));
        atomic_write(&payload_file, serde_json::to_vec(payload).unwrap()).unwrap();
        create_fastpay_recovery_governance_bootstrap(FastPayRecoveryGovernanceBootstrapOptions {
            data_dir: self.dir.clone(),
            validators: self.validators.clone(),
            support,
            veto_until_height: 0,
            payload_file: payload_file.clone(),
            amendment_file: amendment_file.clone(),
            batch_file: self.root.join(format!("{label}-unsigned.json")),
        })?;
        self.sign_amendment(label, &amendment_file, &payload_file, signers)
    }

    fn sign_amendment(
        &self,
        label: &str,
        amendment_file: &Path,
        payload_file: &Path,
        signers: &[usize],
    ) -> io::Result<(PathBuf, u64)> {
        let slot = self.tip() + 1;
        let key_files = write_split_validator_key_files(&self.root, &self.keys);
        let mut authorizations = Vec::new();
        for &index in signers {
            let (validator, key_file) = &key_files[index];
            let file = self.root.join(format!("{label}-{validator}-auth.json"));
            sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                data_dir: self.dir.clone(),
                amendment_file: amendment_file.to_path_buf(),
                validator: validator.clone(),
                validator_key_file: key_file.clone(),
                proposal_slot: slot,
                expires_at_height: slot + 6,
                authorization_file: file.clone(),
            })?;
            authorizations.push(file);
        }
        let signed_amendment_file = self.root.join(format!("{label}-amendment.signed.json"));
        assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
            data_dir: self.dir.clone(),
            amendment_file: amendment_file.to_path_buf(),
            authorization_files: authorizations,
            proposal_slot: slot,
            output_file: signed_amendment_file.clone(),
        })?;
        let batch_file = self.root.join(format!("{label}-batch.json"));
        assemble_signed_fastpay_recovery_governance_bootstrap(
            SignedFastPayRecoveryGovernanceBootstrapOptions {
                data_dir: self.dir.clone(),
                payload_file: payload_file.to_path_buf(),
                signed_amendment_file,
                proposal_slot: slot,
                batch_file: batch_file.clone(),
            },
        )?;
        Ok((batch_file, slot))
    }

    fn apply(&self, batch_file: &Path) -> io::Result<Vec<Receipt>> {
        apply_governance_batch(ApplyBatchOptions {
            data_dir: self.dir.clone(),
            batch_file: batch_file.to_path_buf(),
            certificate_file: None,
        })
    }

    /// A governed rotation of `validator`'s registry key (the live mechanism).
    fn rotate_key(
        &mut self,
        validator: &str,
        replacement: &postfiat_crypto_provider::MlDsa65KeyPair,
    ) {
        let registry_path = self.dir.join(VALIDATOR_REGISTRY_FILE);
        let registry = read_validator_registry_file(&registry_path).unwrap();
        let mut rotated = registry.clone();
        let record = rotated
            .validators
            .iter_mut()
            .find(|record| record.node_id == validator)
            .unwrap();
        let old_entry = ValidatorRegistryEntry {
            node_id: record.node_id.clone(),
            algorithm_id: record.algorithm_id.clone(),
            public_key_hex: record.public_key_hex.clone(),
            active: true,
        };
        record.public_key_hex = bytes_to_hex(&replacement.public_key);
        let new_entry = ValidatorRegistryEntry {
            public_key_hex: record.public_key_hex.clone(),
            ..old_entry.clone()
        };
        let tag = format!("{validator}-{}", self.tip());
        let previous_file = self.root.join(format!("{tag}-previous-entry.json"));
        let new_file = self.root.join(format!("{tag}-new-entry.json"));
        atomic_write(&previous_file, serde_json::to_vec(&old_entry).unwrap()).unwrap();
        atomic_write(&new_file, serde_json::to_vec(&new_entry).unwrap()).unwrap();
        let update_file = self.root.join(format!("{tag}-update.json"));
        create_validator_registry_update(ValidatorRegistryUpdateOptions {
            data_dir: self.dir.clone(),
            validators: self.validators.clone(),
            support: self.validators.clone(),
            activation_height: self.tip() + 1,
            previous_registry_root: validator_registry_root(&registry, &self.validators).unwrap(),
            new_registry_root: validator_registry_root(&rotated, &self.validators).unwrap(),
            previous_validators: self.validators.clone(),
            new_validators: self.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: validator.to_string(),
            previous_record_file: Some(previous_file),
            new_record_file: Some(new_file),
            update_file: update_file.clone(),
        })
        .expect("rotation update");
        let batch_file = self.root.join(format!("{tag}-rotation-batch.json"));
        create_governance_batch(GovernanceBatchOptions {
            data_dir: self.dir.clone(),
            amendment_file: None,
            registry_update_file: Some(update_file),
            batch_file: batch_file.clone(),
        })
        .unwrap();
        let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
            data_dir: self.dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .expect("commit rotation");
        assert!(
            receipts.iter().any(|receipt| receipt.accepted),
            "{receipts:?}"
        );
        let member = self
            .keys
            .validators
            .iter_mut()
            .find(|record| record.node_id == validator)
            .unwrap();
        member.public_key_hex = bytes_to_hex(&replacement.public_key);
        member.private_key_hex = bytes_to_hex(&replacement.private_key);
        write_validator_key_file(&self.dir.join(VALIDATOR_KEYS_FILE), &self.keys).unwrap();
    }

    fn health(&self) -> postfiat_types::FastPayCommitteeHealthV1 {
        status(NodeOptions {
            data_dir: self.dir.clone(),
        })
        .unwrap()
        .fastpay_committee
        .unwrap()
    }

    /// One payment of a funded input, signed and applied by `signers` on
    /// copies of this node's data directory, under `committee`.
    fn pay(
        &self,
        label: &str,
        committee: &postfiat_types::FastPayRecoveryCommitteeV1,
        signers: &[usize],
    ) -> usize {
        let owner_hex = bytes_to_hex(&self.owner.public_key);
        let input = self
            .store
            .read_ledger()
            .unwrap()
            .owned_objects
            .into_iter()
            .find(|object| object.owner_pubkey_hex == owner_hex && object.value == 99 + CERT_FEE)
            .expect("funded input");
        let height = self.tip();
        let mut order = postfiat_types::OwnedTransferOrderV3 {
            domain: committee.certificate_domain(),
            recovery: postfiat_types::FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: committee.committee_epoch,
                lock_id: "00".repeat(48),
                valid_from_height: height,
                expires_at_height: height + 4,
                recovery_closes_at_height: height + 8,
            },
            inputs: vec![postfiat_types::OwnedObjectRef {
                id: input.id.clone(),
                version: input.version,
            }],
            outputs: vec![postfiat_types::OwnedOutputSpec {
                owner_pubkey_hex: format!("{label}-recipient"),
                value: 99,
                asset: input.asset.clone(),
            }],
            fee: CERT_FEE,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        let signature = ml_dsa_65_sign_with_context(
            &self.owner.private_key,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        )
        .unwrap();
        let signed = postfiat_types::SignedOwnedTransferOrderV3 {
            order: order.clone(),
            owner_pubkey_hex: owner_hex.clone(),
            owner_signature_hex: bytes_to_hex(&signature),
        };
        let signed_json = serde_json::to_string(&signed).unwrap();
        let dirs: Vec<PathBuf> = signers
            .iter()
            .map(|&index| {
                let dir = self.root.join(format!("{label}-copy-{index}"));
                copy_fastpay_node_dir(&self.dir, &dir);
                rewrite_fastpay_node_id(&dir, &self.validators[index]);
                dir
            })
            .collect();
        let votes: Vec<postfiat_types::OwnedTransferVote> = signers
            .iter()
            .zip(&dirs)
            .map(|(&index, dir)| {
                serde_json::from_str(
                    &owned_sign_v3(
                        NodeOptions {
                            data_dir: dir.clone(),
                        },
                        &signed_json,
                        &self.validators[index],
                    )
                    .unwrap_or_else(|error| panic!("{} vote: {error}", self.validators[index])),
                )
                .unwrap()
            })
            .collect();
        let certificate = serde_json::to_string(&postfiat_types::OwnedTransferCertificateV3 {
            order,
            owner_pubkey_hex: owner_hex,
            owner_signature_hex: signed.owner_signature_hex,
            votes,
        })
        .unwrap();
        for (&index, dir) in signers.iter().zip(&dirs) {
            let ack: postfiat_types::FastPayApplyAckV1 = serde_json::from_str(
                &owned_apply_v3(
                    NodeOptions {
                        data_dir: dir.clone(),
                    },
                    &certificate,
                    &self.validators[index],
                )
                .unwrap_or_else(|error| panic!("{} apply: {error}", self.validators[index])),
            )
            .expect("signed ack");
            assert!(postfiat_execution::verify_fastpay_apply_ack_v1(
                &ack,
                &self.keys.validators[index].public_key_hex
            ));
        }
        signers.len()
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn epoch2_payload(
    chain: &Chain,
    keys: Vec<(String, String)>,
    from: u64,
    through: u64,
) -> postfiat_types::FastPayRecoveryGovernancePayloadV1 {
    let ledger = chain.store.read_ledger().unwrap();
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        chain.genesis.chain_id.clone(),
        genesis_hash(&chain.genesis),
        chain.genesis.protocol_version,
        2,
        from,
        through,
        keys,
    )
    .unwrap();
    postfiat_types::FastPayRecoveryGovernancePayloadV1 {
        policy: ledger.fastpay_recovery_policy.unwrap(),
        committee,
    }
}

/// The reviewer's quorum-1 amendment: kind bound to `payload`, quorum 1,
/// supported and signed by validator-0 alone.
fn quorum_one_batch(
    chain: &Chain,
    label: &str,
    payload: &postfiat_types::FastPayRecoveryGovernancePayloadV1,
) -> io::Result<(PathBuf, u64)> {
    let kind = format!(
        "{}{}",
        postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
        payload.payload_id().unwrap()
    );
    let amendment = postfiat_consensus_cobalt::ratify_governance_amendment_with_lifecycle(
        &cobalt_domain(&chain.genesis),
        &EssentialSubsetConfig {
            validators: chain.validators.clone(),
            quorum: 1,
        },
        &kind,
        postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1,
        vec![chain.validators[0].clone()],
        GovernanceAmendmentLifecycle {
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
        },
    )
    .expect("a quorum-1 amendment is well formed");
    let amendment_file = chain.root.join(format!("{label}-amendment.json"));
    atomic_write(&amendment_file, serde_json::to_vec(&amendment).unwrap()).unwrap();
    let payload_file = chain.root.join(format!("{label}-payload.json"));
    atomic_write(&payload_file, serde_json::to_vec(payload).unwrap()).unwrap();
    chain.sign_amendment(label, &amendment_file, &payload_file, &[0])
}

fn attacker_keys(chain: &Chain) -> Vec<(String, String)> {
    chain
        .validators
        .iter()
        .enumerate()
        .map(|(i, id)| {
            (
                id.clone(),
                bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[150 + i as u8; 32]).public_key),
            )
        })
        .collect()
}

fn registered_keys(chain: &Chain) -> Vec<(String, String)> {
    let mut keys: Vec<(String, String)> = chain
        .keys
        .validators
        .iter()
        .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
        .collect();
    keys.sort();
    keys
}

/// Review item 1. Without the rules (today's chains) one validator installs a
/// committee of keys it made, with a quorum-1 amendment: this replays as
/// before. With the rules, the same batch, a quorum-1 batch for the correct
/// committee, and a BFT-signed batch with wrong keys are all refused on the
/// signed path; a correct committee signed by 3 of 4 (one validator down) is
/// installed.
#[test]
fn fastpay_rules_v1_refuse_minority_or_foreign_committee_installs() {
    // Without the rules: the hole the reviewer found, unchanged.
    let old = Chain::new("q1-old", 4, 100);
    let payload = epoch2_payload(&old, attacker_keys(&old), 101, 200);
    let (batch, _) = quorum_one_batch(&old, "q1", &payload).expect("assembles without the rules");
    let receipts = old.apply(&batch).expect("applies without the rules");
    assert_eq!(receipts[0].code, "fastpay_recovery_committee_rotated");
    eprintln!(
        "rules-v1 | without rules: quorum-1 batch from validator-0 with its own keys: {}",
        receipts[0].code
    );

    let chain = Chain::new("q1-new", 4, 1_100);
    chain.schedule_rules_v1(1);
    // The same attack.
    let payload = epoch2_payload(&chain, attacker_keys(&chain), 1_101, 2_100);
    let error = quorum_one_batch(&chain, "q1", &payload).unwrap_err();
    assert!(
        error.to_string().contains("fastpay_committee_rules_v1"),
        "{error}"
    );
    eprintln!("rules-v1 | with rules: quorum-1, foreign keys: {error}");
    // Quorum 1, correct committee (the record `fastpay-committee-prepare` builds).
    let honest: postfiat_types::FastPayRecoveryGovernancePayloadV1 =
        serde_json::from_value(chain.prepare(None, None).unwrap()["payload"].clone()).unwrap();
    assert_eq!(
        honest.committee.validator_public_keys(),
        registered_keys(&chain)
    );
    let error = quorum_one_batch(&chain, "q1-honest", &honest).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("needs signatures from at least 3"),
        "{error}"
    );
    eprintln!("rules-v1 | with rules: quorum-1, correct committee: {error}");
    // BFT-signed, foreign keys.
    let error = chain
        .sign_install("bft-foreign", &payload, &[0, 1, 2])
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("committee key is not its registered validator key"),
        "{error}"
    );
    eprintln!("rules-v1 | with rules: 3 of 4 signers, foreign keys: {error}");
    // Committee member IDs were already bound to the amendment's validator
    // set (`validate_payload_binding`); a subset is refused before signing.
    let three = epoch2_payload(&chain, registered_keys(&chain)[..3].to_vec(), 1_101, 2_100);
    let error = chain.sign_install("three", &three, &[0, 1, 2]).unwrap_err();
    assert!(
        error.to_string().contains("payload binding is invalid"),
        "{error}"
    );
    // A three-validator chain: its correctly built committee tolerates no
    // fault, so the rules refuse it and the prepare command does too.
    let small = Chain::new("q1-small", 3, 1_100);
    small.schedule_rules_v1(1);
    let small_payload = epoch2_payload(&small, registered_keys(&small), 1_101, 2_100);
    let error = small
        .sign_install("small", &small_payload, &[0, 1, 2])
        .unwrap_err();
    assert!(error.to_string().contains("tolerates no fault"), "{error}");
    let error = small.prepare(None, None).unwrap_err();
    assert!(error.to_string().contains("tolerates no fault"), "{error}");
    eprintln!("rules-v1 | with rules: 3-validator committee: {error}");
    // Correct committee, validator-3 down: 3 of 4 sign.
    let (batch, slot) = chain
        .sign_install("honest", &honest, &[0, 1, 2])
        .expect("assemble");
    let verified = chain
        .prepare(Some(batch.clone()), Some(slot))
        .expect("verify-batch");
    assert_eq!(verified["batch_verification"]["signatures"], 3);
    let wrong_slot = chain
        .prepare(Some(batch.clone()), Some(slot + 1))
        .unwrap_err();
    assert!(
        wrong_slot.to_string().contains("is not the next block"),
        "{wrong_slot}"
    );
    let receipts = chain.apply(&batch).expect("apply 3 of 4");
    assert_eq!(receipts[0].code, "fastpay_recovery_committee_rotated");
    eprintln!(
        "rules-v1 | with rules: correct committee signed by validator-0,1,2 (validator-3 down): \
         {}; --verify-batch with slot+1: {wrong_slot}",
        receipts[0].code
    );
}

/// Review item 1, the consensus path itself: a batch that skips the assembler
/// is refused by `apply_governance_batch` once the rules are in force.
#[test]
fn fastpay_rules_v1_apply_path_refuses_unassembled_quorum_one_batch() {
    let chain = Chain::new("q1-apply", 4, 100);
    let payload = epoch2_payload(&chain, attacker_keys(&chain), 101, 200);
    // Assemble before the rules exist, then schedule them for the next block.
    let (batch, _) = quorum_one_batch(&chain, "q1", &payload).expect("assembles");
    chain.schedule_rules_v1(chain.tip() + 1);
    let error = chain.apply(&batch).unwrap_err();
    assert!(
        error.to_string().contains("fastpay_committee_rules_v1"),
        "{error}"
    );
    assert_eq!(
        chain
            .store
            .read_ledger()
            .unwrap()
            .fastpay_recovery_committees
            .len(),
        1
    );
    eprintln!("rules-v1 | apply path with rules: {error}");
}

/// The rules switch on through an ordinary governance amendment, scheduled
/// strictly after its block; the earliest height wins.
#[test]
fn fastpay_rules_v1_activate_through_governance() {
    let chain = Chain::new("activate", 4, 100);
    let ratify = |label: &str, height: u32| -> io::Result<Vec<Receipt>> {
        let amendment = postfiat_consensus_cobalt::ratify_governance_amendment_with_lifecycle(
            &cobalt_domain(&chain.genesis),
            &EssentialSubsetConfig::all_of(chain.validators.clone()),
            postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT,
            height,
            chain.validators.clone(),
            GovernanceAmendmentLifecycle {
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
            },
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let amendment_file = chain.root.join(format!("{label}.json"));
        atomic_write(&amendment_file, serde_json::to_vec(&amendment).unwrap()).unwrap();
        let batch_file = chain.root.join(format!("{label}-batch.json"));
        create_governance_batch(GovernanceBatchOptions {
            data_dir: chain.dir.clone(),
            amendment_file: Some(amendment_file),
            registry_update_file: None,
            batch_file: batch_file.clone(),
        })?;
        apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
            data_dir: chain.dir.clone(),
            batch_file,
            certificate_file: None,
        })
    };
    let too_early = ratify("early", 2).unwrap_err();
    assert!(
        too_early
            .to_string()
            .contains("invalid_fastpay_committee_rules_v1_activation_height"),
        "{too_early}"
    );
    let scheduled = ratify("scheduled", 40).unwrap();
    assert!(scheduled[0].accepted, "{scheduled:?}");
    let later = ratify("later", 60).unwrap();
    assert!(later[0].accepted, "{later:?}");
    let governance = chain.store.read_governance().unwrap();
    assert_eq!(
        governance.fastpay_committee_rules_v1_activation_height(),
        Some(40)
    );
    assert!(!governance.fastpay_committee_rules_v1_active(39));
    assert!(governance.fastpay_committee_rules_v1_active(40));
}

/// Review item 2. Epoch 1 ends at height 9 and nothing follows. Without the
/// rules no epoch can be installed after that and deposits keep flowing into
/// the dead lane. With the rules: deposits are refused while no committee
/// admits orders now or later, a new epoch is installed that starts one block
/// after its installing block, deposits resume, and an owned object funded
/// before the lapse is paid out under the new epoch.
#[test]
fn fastpay_rules_v1_recover_a_lapsed_window_and_stop_deposits_meanwhile() {
    let mut chain = Chain::new("lapse", 4, 9);
    chain.deposit(99 + CERT_FEE);
    while chain.tip() < 11 {
        chain.deposit(1);
    }
    let lapsed = chain.health();
    assert_eq!(
        (lapsed.state.as_str(), lapsed.severity.as_str()),
        ("inactive", "critical")
    );
    let refused = chain.prepare(None, None).unwrap_err();
    assert!(
        refused.to_string().contains("rotation window closed"),
        "{refused}"
    );
    eprintln!(
        "rules-v1 | lapsed at height {} without rules: deposits accepted; prepare: {refused}",
        chain.tip()
    );

    chain.schedule_rules_v1(chain.tip() + 1);
    let transaction = chain.deposit_transaction(5);
    let error = admit_fastlane_primary_to_mempool(&chain.dir, transaction).unwrap_err();
    // The refused deposit did not use its sequence number.
    chain.sequence -= 1;
    assert!(
        error
            .to_string()
            .contains("owned_deposit_no_fastpay_committee"),
        "{error}"
    );
    let installing = chain.tip() + 1;
    // The rules v1 need a window of at least 1000 blocks; the default (epoch
    // 1's 8 blocks) is refused.
    let short = chain.prepare(None, None).unwrap_err();
    assert!(short.to_string().contains("the minimum is 1000"), "{short}");
    let prepared = chain
        .prepare_through(Some(installing + 1 + 999), None, None)
        .expect("prepare after the lapse");
    assert_eq!(prepared["window_lapsed"], true);
    assert_eq!(prepared["record"]["valid_from_height"], installing + 1);
    let payload: postfiat_types::FastPayRecoveryGovernancePayloadV1 =
        serde_json::from_value(prepared["payload"].clone()).unwrap();
    let (batch, slot) = chain
        .sign_install("recover", &payload, &[0, 1, 2])
        .expect("assemble");
    let verified = chain
        .prepare_through(Some(installing + 1 + 999), Some(batch.clone()), Some(slot))
        .unwrap();
    assert_eq!(
        verified["batch_verification"]["dry_run"],
        "fastpay_recovery_committee_rotated"
    );
    let receipts = chain.apply(&batch).expect("install after the lapse");
    assert_eq!(receipts[0].code, "fastpay_recovery_committee_rotated");
    eprintln!(
        "rules-v1 | with rules: deposit refused ({error}); epoch 2 installed at {installing}, \
         starts {}",
        payload.committee.valid_from_height
    );
    // A future committee exists again: deposits are accepted.
    chain.deposit(1);
    assert!(chain.tip() >= payload.committee.valid_from_height);
    let signed = chain.pay("after-lapse", &payload.committee, &[1, 2, 3]);
    let health = chain.health();
    assert_eq!(health.active.as_ref().unwrap().committee_epoch, 2);
    eprintln!(
        "rules-v1 | after recovery: deposit accepted; payment of the pre-lapse object certified \
         and applied by {signed} of 4 (validator-0 off); status {} {}",
        health.state, health.severity
    );
}

/// Review item 2(c). Epoch 1 pins validator-5's first key. Rotating
/// validator-5's registry key away and then back to that first key is
/// accepted, makes it an eligible epoch-1 signer again, and a payment then
/// completes under epoch 1 with validator-0 off. Precondition: the first
/// private key still exists and was never compromised; a rotated-out key
/// counts toward epoch-1 certificates either way.
#[test]
fn fastpay_rotating_a_key_back_restores_the_epoch_one_spare() {
    let mut chain = Chain::new("rotate-back", 6, 40);
    let first = chain.keys.validators[5].clone();
    chain.deposit(99 + CERT_FEE);
    chain.rotate_key("validator-5", &ml_dsa_65_keygen_from_seed(&[55; 32]));
    let drift = chain.health();
    assert_eq!(drift.active.as_ref().unwrap().eligible_signers, 5);
    assert_eq!(drift.spare_signers, 0);
    assert_eq!(drift.severity, "critical");
    let back = postfiat_crypto_provider::MlDsa65KeyPair {
        public_key: hex_to_bytes(&first.public_key_hex).unwrap(),
        private_key: hex_to_bytes(&first.private_key_hex).unwrap().into(),
    };
    chain.rotate_key("validator-5", &back);
    let restored = chain.health();
    assert_eq!(restored.active.as_ref().unwrap().eligible_signers, 6);
    assert_eq!(restored.spare_signers, 1);
    let epoch1 = chain
        .store
        .read_ledger()
        .unwrap()
        .fastpay_recovery_committees[0]
        .clone();
    let signed = chain.pay("rotate-back", &epoch1, &[1, 2, 3, 4, 5]);
    eprintln!(
        "rules-v1 | rotate validator-5 away: eligible 5 spare 0 {}; rotate back to the epoch-1 \
         key: accepted, eligible 6 spare 1 ({}); epoch-1 payment certified by {signed} of 6 with \
         validator-0 off",
        drift.severity, restored.state
    );
}

fn tip_at(store: &NodeStore, genesis: &Genesis, height: u64) {
    store
        .write_chain_tip(&ChainTipState {
            schema: CHAIN_TIP_SCHEMA.to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            height,
            block_hash: "aa".repeat(48),
            state_root: "bb".repeat(48),
            ordered_batch_count: 0,
            receipt_count: 0,
            history_base_height: 0,
        })
        .unwrap();
}

fn install_epoch_one(
    store: &NodeStore,
    genesis: &Genesis,
    members: Vec<(String, String)>,
) -> postfiat_types::FastPayRecoveryCommitteeV1 {
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        genesis.chain_id.clone(),
        genesis_hash(genesis),
        genesis.protocol_version,
        1,
        11,
        10_000,
        members,
    )
    .unwrap();
    let mut ledger = store.read_ledger().unwrap();
    ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
        retired_schemes: Default::default(),
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
        activation_height: 11,
        max_validity_blocks: 100,
        max_recovery_blocks: 100,
    });
    ledger.fastpay_recovery_committees.push(committee.clone());
    store.write_ledger(&ledger).unwrap();
    committee
}

/// Reviewer's test 1, fixed: validator-6 admitted after genesis is counted as
/// an eligible signer by the health check and its signing path agrees.
#[test]
fn fastpay_review_365_admitted_validator_is_eligible_on_both_paths() {
    let root = unique_test_dir("postfiat-review-365-admitted");
    init(InitOptions {
        data_dir: root.clone(),
        chain_id: "review-365".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 6,
    })
    .expect("init");
    let store = NodeStore::new(&root);
    let genesis = store.read_genesis().unwrap();
    tip_at(&store, &genesis, 50);
    let registry_path = root.join(VALIDATOR_REGISTRY_FILE);
    let mut registry = read_validator_registry_file(&registry_path).unwrap();
    let mut record = registry.validators[0].clone();
    record.node_id = "validator-6".to_string();
    record.public_key_hex = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[66; 32]).public_key);
    registry.validators.push(record);
    write_validator_registry_file(&registry_path, &registry).unwrap();
    let mut governance = store.read_governance().unwrap();
    set_active_validator_ids(
        &mut governance,
        (0..7).map(|i| format!("validator-{i}")).collect(),
    )
    .unwrap();
    store.write_governance(&governance).unwrap();
    let committee = install_epoch_one(
        &store,
        &genesis,
        registry
            .validators
            .iter()
            .map(|r| (r.node_id.clone(), r.public_key_hex.clone()))
            .collect(),
    );
    let health = fastpay_committee_check(&root).unwrap();
    let signer = crate::fastpay_recovery_node::fastpay_local_signer_eligible_for_test(
        &root,
        &committee,
        "validator-6",
    );
    eprintln!(
        "review-365 admitted | health {} eligible {}; signing path for validator-6: {signer:?}",
        health.state,
        health.active.as_ref().unwrap().eligible_signers
    );
    assert_eq!(health.state, "ok");
    assert_eq!(health.active.as_ref().unwrap().eligible_signers, 7);
    assert!(signer.unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

/// Reviewer's test 2, fixed: after validator-3 (a genesis name) is removed,
/// every other validator can still sign, validator-3 cannot, and the health
/// check is critical because validator-3's key still counts in certificates.
#[test]
fn fastpay_review_365_removed_validator_others_still_sign_and_health_is_critical() {
    let root = unique_test_dir("postfiat-review-365-removed");
    init(InitOptions {
        data_dir: root.clone(),
        chain_id: "review-365-removed".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 7,
    })
    .expect("init");
    let store = NodeStore::new(&root);
    let genesis = store.read_genesis().unwrap();
    tip_at(&store, &genesis, 50);
    let registry_path = root.join(VALIDATOR_REGISTRY_FILE);
    let mut registry = read_validator_registry_file(&registry_path).unwrap();
    let members: Vec<(String, String)> = registry
        .validators
        .iter()
        .map(|r| (r.node_id.clone(), r.public_key_hex.clone()))
        .collect();
    registry.validators.retain(|r| r.node_id != "validator-3");
    write_validator_registry_file(&registry_path, &registry).unwrap();
    let mut governance = store.read_governance().unwrap();
    set_active_validator_ids(
        &mut governance,
        (0..7)
            .filter(|i| *i != 3)
            .map(|i| format!("validator-{i}"))
            .collect(),
    )
    .unwrap();
    store.write_governance(&governance).unwrap();
    let committee = install_epoch_one(&store, &genesis, members);
    let health = fastpay_committee_check(&root).unwrap();
    let v0 = crate::fastpay_recovery_node::fastpay_local_signer_eligible_for_test(
        &root,
        &committee,
        "validator-0",
    );
    let v3 = crate::fastpay_recovery_node::fastpay_local_signer_eligible_for_test(
        &root,
        &committee,
        "validator-3",
    );
    eprintln!(
        "review-365 removed | health {} {} eligible {} spare {}; signing path: validator-0 {v0:?}, \
         validator-3 {v3:?}",
        health.state,
        health.severity,
        health.active.as_ref().unwrap().eligible_signers,
        health.spare_signers
    );
    assert!(v0.unwrap());
    assert!(v3.is_err());
    assert_eq!(health.severity, "critical");
    assert_eq!(
        health.active.as_ref().unwrap().members_not_in_validator_set,
        vec!["validator-3".to_string()]
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Review item 3(f): a registry that cannot be read is a critical `error`,
/// on `status` and on `top`, not silence.
#[test]
fn fastpay_health_surfaces_a_registry_read_error_as_critical() {
    let root = unique_test_dir("postfiat-fastpay-health-error");
    init(InitOptions {
        data_dir: root.clone(),
        chain_id: "health-error".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init");
    let store = NodeStore::new(&root);
    let genesis = store.read_genesis().unwrap();
    let registry = read_validator_registry_file(&root.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    install_epoch_one(
        &store,
        &genesis,
        registry
            .validators
            .iter()
            .map(|r| (r.node_id.clone(), r.public_key_hex.clone()))
            .collect(),
    );
    std::fs::write(root.join(VALIDATOR_REGISTRY_FILE), b"{ not json").unwrap();
    let report = status(NodeOptions {
        data_dir: root.clone(),
    })
    .unwrap();
    let health = report.fastpay_committee.clone().unwrap();
    assert_eq!(
        (health.state.as_str(), health.severity.as_str()),
        ("error", "critical")
    );
    let top = crate::validator_top::fastpay_committee_top_warning(
        &serde_json::to_value(&report).unwrap(),
    )
    .unwrap();
    assert_eq!(
        (top.code.as_str(), top.severity.as_str()),
        ("FASTPAY_COMMITTEE_ERROR", "critical")
    );
    eprintln!(
        "rules-v1 | unreadable registry: status {} {}; top [{}] {}",
        health.state, health.severity, top.code, top.message
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Review item 5: a window shorter than the minimum is refused, and a schema-1
/// record can be prepared after a schema-1 record (the live epoch 1) but not
/// after a schema-2 one.
#[test]
fn fastpay_prepare_refuses_short_windows_and_builds_schema_one_on_request() {
    let chain = Chain::new("window", 4, 100);
    let options = |through: Option<u64>, min: Option<u64>, version: Option<u32>| {
        fastpay_committee_prepare(FastPayCommitteePrepareOptions {
            data_dir: chain.dir.clone(),
            registry_file: None,
            valid_from_height: None,
            new_orders_through_height: through,
            verify_batch_file: None,
            proposal_slot: None,
            min_window_blocks: min,
            commitment_version: version,
        })
    };
    let error = options(Some(101), None, None).unwrap_err();
    assert!(error.to_string().contains("the minimum is 1000"), "{error}");
    let error = options(Some(150), Some(1), Some(1)).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("cannot follow a schema-2 record"),
        "{error}"
    );
    // Make the installed epoch 1 a schema-1 record, as on the live chain.
    let mut ledger = chain.store.read_ledger().unwrap();
    let epoch1 = &mut ledger.fastpay_recovery_committees[0];
    epoch1.schema = postfiat_types::FASTPAY_RECOVERY_COMMITTEE_SCHEMA_V1.to_string();
    epoch1.registry_root = epoch1.computed_root().unwrap();
    chain.store.write_ledger(&ledger).unwrap();
    let v1 = options(Some(1_200), Some(1), Some(1)).unwrap();
    assert_eq!(
        (
            v1["previous_committee"]["record_schema"].as_u64(),
            v1["record_schema"].as_u64()
        ),
        (Some(1), Some(1))
    );
    let v2 = options(Some(1_200), Some(1), None).unwrap();
    assert_eq!(v2["record_schema"], 2);
    eprintln!("rules-v1 | window 101..101: {error}; schema-1 after schema-1: ok; default schema 2 dry run: {}", v2["dry_run"]);
}

/// Review item (e): with the rules v1, an order window outside 1000 to
/// 1,000,000 blocks is refused at assembly and by the consensus apply path;
/// exactly 1000 is accepted.
#[test]
fn fastpay_rules_v1_bound_the_order_window() {
    let chain = Chain::new("window-bounds", 4, 1_100);
    chain.schedule_rules_v1(1);
    let keys = registered_keys(&chain);
    for (label, through) in [("short", 1_101 + 998), ("long", 1_101 + 1_000_000)] {
        let payload = epoch2_payload(&chain, keys.clone(), 1_101, through);
        let error = chain.sign_install(label, &payload, &[0, 1, 2]).unwrap_err();
        assert!(
            error.to_string().contains("outside 1000..=1000000"),
            "{error}"
        );
        eprintln!("rules-v1 | window {label} (1101..={through}): {error}");
    }
    // The apply path: assemble without the rules, then turn them on.
    let unchecked = Chain::new("window-apply", 4, 1_100);
    let payload = epoch2_payload(&unchecked, registered_keys(&unchecked), 1_101, 1_101);
    let (batch, _) = unchecked
        .sign_install("one-block", &payload, &[0, 1, 2])
        .expect("assembles without the rules");
    unchecked.schedule_rules_v1(unchecked.tip() + 1);
    let error = unchecked.apply(&batch).unwrap_err();
    assert!(
        error.to_string().contains("outside 1000..=1000000"),
        "{error}"
    );
    eprintln!("rules-v1 | one-block window on the apply path: {error}");
    let payload = epoch2_payload(&chain, keys, 1_101, 1_101 + 999);
    let (batch, _) = chain
        .sign_install("exact", &payload, &[0, 1, 2])
        .expect("1000 blocks");
    assert_eq!(
        chain.apply(&batch).unwrap()[0].code,
        "fastpay_recovery_committee_rotated"
    );
}

/// The reviewer's voter-path check: a validator asked to vote rebuilds the
/// proposal, and with the rules active at the slot it refuses a quorum-1
/// install.
#[test]
fn fastpay_rules_v1_voter_path_refuses_quorum_one_install() {
    let chain = Chain::new("q1-voter", 4, 100);
    let payload = epoch2_payload(&chain, attacker_keys(&chain), 101, 200);
    let (batch, _) = quorum_one_batch(&chain, "q1", &payload).expect("assembles before the rules");
    let before = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
        &chain.store,
        "governance",
        &batch,
        None,
        None,
    );
    assert!(before.is_ok(), "{:?}", before.err());
    chain.schedule_rules_v1(chain.tip() + 1);
    let after = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
        &chain.store,
        "governance",
        &batch,
        None,
        None,
    );
    let error = after.expect_err("the voter refuses");
    assert!(
        error.to_string().contains("fastpay_committee_rules_v1"),
        "{error}"
    );
    eprintln!("rules-v1 | voter rebuild with rules: {error}");
}

/// `top` on a node whose release has no health field but has a committee.
#[test]
fn fastpay_top_warns_when_a_release_reports_no_committee_health() {
    let old_status = serde_json::json!({ "node_id": "validator-0" });
    let committee = serde_json::json!({ "committee": { "committee_epoch": 2 } });
    let warning =
        crate::validator_top::fastpay_committee_unchecked_warning(&old_status, Some(&committee))
            .unwrap();
    assert_eq!(
        (warning.code.as_str(), warning.severity.as_str()),
        ("FASTPAY_COMMITTEE_UNCHECKED", "warn")
    );
    assert!(crate::validator_top::fastpay_committee_unchecked_warning(&old_status, None).is_none());
    let new_status = serde_json::json!({ "fastpay_committee": {} });
    assert!(crate::validator_top::fastpay_committee_unchecked_warning(
        &new_status,
        Some(&committee)
    )
    .is_none());
}

/// A validator_set amendment can shrink the active set to four of six while
/// the registry keeps all six keys. Only the four active keys can sign (the
/// signing path refuses validator-4), so health counts four eligible signers,
/// below the committee quorum of five: stalled, no spare.
#[test]
fn fastpay_health_counts_only_active_validators_as_eligible_signers() {
    let c = Chain::new("health-active-keys", 6, 100_000);
    let mut governance = c.store.read_governance().unwrap();
    set_active_validator_ids(&mut governance, c.validators[..4].to_vec()).unwrap();
    c.store.write_governance(&governance).unwrap();
    tip_at(&c.store, &c.genesis, 50);
    let committee = c.store.read_ledger().unwrap().fastpay_recovery_committees[0].clone();
    for (index, validator) in c.validators.iter().enumerate() {
        let signer = crate::fastpay_recovery_node::fastpay_local_signer_eligible_for_test(
            &c.dir, &committee, validator,
        );
        assert_eq!(
            signer.is_ok_and(|eligible| eligible),
            index < 4,
            "{validator}"
        );
    }
    let health = fastpay_committee_check(&c.dir).unwrap();
    let active = health.active.unwrap();
    assert_eq!(
        (
            active.eligible_signers,
            active.stalled,
            health.spare_signers
        ),
        (4, true, 0),
        "only four active keys can sign, below the five-vote quorum"
    );
    assert_eq!(
        active.members_not_in_validator_set,
        ["validator-4", "validator-5"]
    );
}

/// A chain one fence below the FastPay fence limit with one owned deposit
/// admitted, then moved to the limit.
fn chain_with_deposit_queued_at_the_fence_limit(
    label: &str,
) -> (
    Chain,
    postfiat_types::FastLanePrimaryTransactionV1,
    crate::LedgerState,
) {
    let mut chain = Chain::new(label, 4, 1000);
    chain.deposit(100);
    let fence = |n: usize| postfiat_types::FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
        operation: postfiat_types::FastPayOperationKindV1::Transfer,
        origin: postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
        committee_epoch: 1,
        registry_root: "11".repeat(48),
        lock_id: format!("{n:096x}"),
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: format!("{n:064x}"),
            version: 1,
        }],
        decision: postfiat_types::FastPayRecoveryDecisionV1::Cancelled,
        certificate: None,
        decided_at_height: 1,
        next_versions: vec![postfiat_types::OwnedObjectRef {
            id: format!("{n:064x}"),
            version: 2,
        }],
    };
    let mut below = chain.store.read_ledger().unwrap();
    let pad = postfiat_types::MAX_FASTPAY_VERSION_FENCES - 1 - below.fastpay_version_fences.len();
    below.fastpay_version_fences.extend((0..pad).map(fence));
    chain.store.write_ledger(&below).unwrap();
    let admitted = chain.deposit_transaction(5);
    admit_fastlane_primary_to_mempool(&chain.dir, admitted.clone())
        .expect("admitted below the limit");

    let mut at = below.clone();
    at.fastpay_version_fences.push(fence(pad));
    assert_eq!(
        at.fastpay_version_fences.len(),
        postfiat_types::MAX_FASTPAY_VERSION_FENCES
    );
    chain.store.write_ledger(&at).unwrap();
    (chain, admitted, at)
}

/// At the FastPay fence limit no money can leave the owned lane. Admission
/// refuses an owned deposit there (one fence below, it is admitted), and an
/// honest proposer leaves a deposit admitted earlier out of its block. Block
/// execution does not check the limit: a block that carries the deposit
/// applies it, as before the rule.
#[test]
fn fastpay_owned_deposit_refused_at_the_fence_limit() {
    let (mut chain, admitted, at) = chain_with_deposit_queued_at_the_fence_limit("fence-limit");
    let refused = chain.deposit_transaction(5);
    let error = admit_fastlane_primary_to_mempool(&chain.dir, refused).unwrap_err();
    chain.sequence -= 1;
    let error = error.to_string();
    assert!(
        error.contains("owned_deposit_fastpay_fence_limit"),
        "{error}"
    );
    assert!(error.contains("FastPay fence limit is reached"), "{error}");

    // The deposit admitted below the limit was the only pending entry.
    let error = create_mempool_batch(MempoolBatchOptions {
        data_dir: chain.dir.clone(),
        batch_file: chain.root.join("fence-limit-batch.json"),
        max_transactions: 8,
    })
    .unwrap_err();
    assert!(
        error.to_string().contains("no valid pending transactions"),
        "{error}"
    );

    let height = chain.tip() + 1;
    let mut executed = at.clone();
    let receipt = crate::execution_actions::execute_fastlane_primary_for_chain(
        &chain.genesis,
        &mut executed,
        &admitted,
        height,
    );
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(
        receipt.code,
        postfiat_execution::fastlane_primary::OWNED_DEPOSIT_APPLIED
    );
    assert_ne!(executed, at);
}

/// A deposit admitted below the limit and still queued when the limit is
/// reached is left out of the block and dropped from the mempool, with no
/// receipt.
#[test]
fn fastpay_owned_deposit_queued_at_the_fence_limit_is_dropped_without_receipt() {
    let (chain, admitted, _) = chain_with_deposit_queued_at_the_fence_limit("fence-limit-drop");
    let tx_id = bytes_to_hex(&admitted.tx_id().unwrap().0);
    let pending = |chain: &Chain| -> Vec<String> {
        chain
            .store
            .read_mempool()
            .unwrap()
            .pending_fastlane_primary
            .into_iter()
            .map(|e| e.tx_id)
            .collect()
    };
    assert_eq!(pending(&chain), vec![tx_id.clone()]);
    let receipts_before = chain.store.read_chain_tip().unwrap().receipt_count;
    let error = create_mempool_batch(MempoolBatchOptions {
        data_dir: chain.dir.clone(),
        batch_file: chain.root.join("fence-limit-drop-batch.json"),
        max_transactions: 8,
    })
    .unwrap_err();
    assert!(
        error.to_string().contains("no valid pending transactions"),
        "{error}"
    );
    assert!(pending(&chain).is_empty(), "dropped from the mempool");
    assert_eq!(
        chain.store.read_chain_tip().unwrap().receipt_count,
        receipts_before
    );
    let receipts = chain.store.read_receipts().unwrap_or_default();
    assert!(receipts.iter().all(|r| r.tx_id != tx_id), "no receipt");
}

/// A batch written below the limit still carries the deposit. Once the limit
/// is reached the node declines to originate a fresh proposal from it, signed
/// or not, while a vote's rebuild of the same batch still succeeds.
#[test]
fn fastpay_fresh_proposal_with_a_deposit_at_the_fence_limit_is_declined() {
    let (chain, admitted, at) = chain_with_deposit_queued_at_the_fence_limit("fence-limit-propose");
    let mut below = at.clone();
    below.fastpay_version_fences.pop();
    chain.store.write_ledger(&below).unwrap();
    let batch_file = chain.root.join("fence-limit-propose-batch.json");
    create_mempool_batch(MempoolBatchOptions {
        data_dir: chain.dir.clone(),
        batch_file: batch_file.clone(),
        max_transactions: 8,
    })
    .unwrap();
    assert_eq!(
        read_batch_file(&batch_file)
            .unwrap()
            .fastlane_primary_transactions,
        vec![admitted]
    );
    let propose = |key_file: Option<PathBuf>| {
        propose_batch(BatchProposalOptions {
            data_dir: chain.dir.clone(),
            verify_block_log: false,
            batch_kind: Some(BATCH_KIND_TRANSPARENT.into()),
            batch_file: batch_file.clone(),
            proposal_file: chain.root.join("fence-limit-propose.proposal.json"),
            view: Some(0),
            timeout_certificate_file: None,
            key_file,
            validator_id: None,
        })
    };
    propose(None).expect("below the limit");
    chain.store.write_ledger(&at).unwrap();
    for key_file in [None, Some(chain.dir.join(VALIDATOR_KEYS_FILE))] {
        let error = propose(key_file).unwrap_err().to_string();
        assert!(error.contains("fresh proposal declined"), "{error}");
        assert!(
            error.contains("owned_deposit_fastpay_fence_limit"),
            "{error}"
        );
    }
    let store = NodeStore::new(&chain.dir);
    crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
        &store,
        BATCH_KIND_TRANSPARENT,
        &batch_file,
        Some(0),
        None,
    )
    .expect("a vote rebuilds the block");
}
