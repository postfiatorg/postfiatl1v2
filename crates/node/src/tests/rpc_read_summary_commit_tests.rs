//! `rpc_read_summary.v1` on a transactional chain with a FastPay committee and
//! a NAV asset: its `status`, `server_info` inputs and
//! `fastpay_recovery_committee` answers equal the store's right after every
//! commit, including the block where a key rotation or an admission takes
//! effect, and it is never answered for another store or an older commit.

use super::replicated_state_activation::{activation_test_journal, apply_activation_journal};
use super::*;

const WORK_COUNTERS: [&str; 14] = [
    "read_transactions",
    "write_transactions",
    "committed_write_transactions",
    "records_read",
    "records_written",
    "bytes_read",
    "bytes_written",
    "pages_read",
    "pages_written",
    "full_history_scans",
    "full_history_records_read",
    "full_history_bytes_read",
    "fsync_count",
    "durable_commit_micros",
];

/// The storage work counters count the reading call's own database work; the
/// summary read does none. Every other field must be equal.
fn without_work_counters(report: &StatusReport) -> serde_json::Value {
    let mut value = serde_json::to_value(report).expect("status json");
    if let Some(storage) = value
        .get_mut("storage")
        .and_then(serde_json::Value::as_object_mut)
    {
        for key in WORK_COUNTERS {
            storage.remove(key);
        }
    }
    value
}

pub(super) struct SummaryChain {
    pub(super) root: PathBuf,
    pub(super) dir: PathBuf,
    pub(super) store: NodeStore,
    pub(super) validators: Vec<String>,
}

impl SummaryChain {
    /// Four validators and transactional storage from block 1; block 1
    /// installs FastPay epoch 1 over the genesis keys and a NAV asset. (The
    /// block clock needs consensus v2, whose blocks need a precommit QC that
    /// this self-certified fixture does not build.)
    pub(super) fn new(label: &str) -> Self {
        let root = unique_test_dir(&format!("postfiat-read-summary-{label}"));
        let dir = root.join("validator-0");
        let chain_id = format!("postfiat-read-summary-{label}");
        let mut genesis = Genesis::try_new_with_validator_count(&chain_id, 4).expect("genesis");
        genesis.ordered_history_v2_activation_height = Some(1);
        genesis.validate().expect("valid genesis");
        lifecycle_queries::init_with_genesis(dir.clone(), "validator-0".to_owned(), genesis.clone())
            .expect("init");
        let store = NodeStore::new(&dir);
        let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE)).expect("keys");
        let mut ledger = store.read_ledger().expect("ledger");
        ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
            schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
            activation_height: 1,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
        });
        ledger.fastpay_recovery_committees.push(
            postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
                genesis.chain_id.clone(),
                genesis_hash(&genesis),
                genesis.protocol_version,
                1,
                1,
                1_000,
                keys.validators
                    .iter()
                    .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
                    .collect(),
            )
            .expect("epoch 1"),
        );
        let issuer = "read-summary-issuer".to_string();
        let profile = postfiat_types::NavProofProfile::new(
            issuer.clone(),
            postfiat_types::NAV_PROFILE_VERIFIER_MULTI_FETCH.to_string(),
            "vault_bridge:read-summary".to_string(),
            100,
            0,
            100,
            0,
            0,
            1,
            0,
            "77".repeat(48),
            String::new(),
            String::new(),
            0,
            0,
        )
        .expect("NAV profile");
        let asset = postfiat_types::NavTrackedAsset::new(
            "52".repeat(48),
            issuer.clone(),
            issuer.clone(),
            profile.profile_id.clone(),
            "SOURCE_UNIT",
            issuer,
        )
        .expect("NAV asset");
        ledger.nav_proof_profiles.push(profile);
        ledger.nav_assets.push(asset);
        let chain = Self {
            root,
            dir,
            store,
            validators: local_validator_ids(4).expect("validator ids"),
        };
        let journal = chain.empty_block_journal(&ledger);
        apply_activation_journal(&chain.store, &journal);
        assert!(chain.store.transactional_storage_active().expect("active"));
        chain
    }

    fn empty_block_journal(&self, ledger: &LedgerState) -> OrderedCommitDeltaJournal {
        let genesis = self.store.read_genesis().expect("genesis");
        let batch = postfiat_mempool_dag::build_transaction_batch(
            &mempool_batch_domain(&genesis),
            Vec::new(),
        )
        .expect("empty batch")
        .batch;
        activation_test_journal(
            &self.store,
            &genesis,
            &self.store.read_governance().expect("governance"),
            ledger,
            BATCH_KIND_TRANSPARENT,
            &batch.batch_id,
            &batch,
            &[],
            false,
        )
    }

    pub(super) fn tip(&self) -> u64 {
        self.store.read_chain_tip().expect("tip").height
    }

    /// One block with a faucet transfer, through the validator's commit path.
    pub(super) fn commit_block(&self) {
        let write = self.transfer_block_write();
        let lock = self.store.lock_ordered_commit().expect("commit lock");
        write_ordered_commit_with_journal_timed_locked(&self.store, &lock, write)
            .expect("commit block");
    }

    pub(super) fn transfer_block_write(&self) -> OrderedCommitWrite {
        self.transfer_block_write_under(&self.store.read_governance().expect("governance"))
    }

    /// One block with a faucet transfer that also commits `governance`, as a
    /// block applying a ratified amendment does.
    fn commit_block_with_governance(&self, governance: GovernanceState) {
        let mut write = self.transfer_block_write_under(&governance);
        write.governance = Some(governance);
        let lock = self.store.lock_ordered_commit().expect("commit lock");
        write_ordered_commit_with_journal_timed_locked(&self.store, &lock, write)
            .expect("commit block");
    }

    fn transfer_block_write_under(&self, governance: &GovernanceState) -> OrderedCommitWrite {
        let genesis = self.store.read_genesis().expect("genesis");
        let mut ledger = self.store.read_ledger().expect("ledger");
        let faucet = read_transfer_key_file(&self.dir, None).expect("faucet key");
        let transfer =
            build_signed_transfer(&genesis, &ledger, &self.dir, None, faucet.address, 1)
                .expect("transfer");
        let batch = postfiat_mempool_dag::build_transaction_batch(
            &mempool_batch_domain(&genesis),
            vec![transfer],
        )
        .expect("batch")
        .batch;
        let receipts = execute_transparent_batch(
            &genesis,
            governance,
            &mut ledger,
            &batch,
            self.tip() + 1,
            AssetExecutionCompatibility::strict(),
        );
        assert!(receipts[0].accepted, "{receipts:?}");
        self.block_write(&genesis, governance, &ledger, &batch, &receipts)
    }

    fn block_write(
        &self,
        genesis: &Genesis,
        governance: &GovernanceState,
        ledger: &LedgerState,
        batch: &TransactionBatch,
        receipts: &[Receipt],
    ) -> OrderedCommitWrite {
        let tip = self.store.read_chain_tip().expect("tip");
        let block_height = tip.height + 1;
        let (proposed, ordered_history) =
            proposed_ordered_state(&self.store, genesis, &batch.batch_id, block_height)
                .expect("ordered history");
        let mut ordered_batches = proposed;
        if ordered_history.is_none() {
            ordered_batches.pop();
        } else {
            ordered_batches.clear();
        }
        let validator_keys =
            read_validator_key_file(&self.dir.join(VALIDATOR_KEYS_FILE)).expect("keys");
        let certificate_validators = active_validator_ids(governance).expect("validator ids");
        let commit = prepare_ordered_commit(OrderedCommitPlan {
            genesis,
            governance,
            ledger,
            ordered_batches: &ordered_batches,
            ordered_history: ordered_history.as_ref(),
            shielded: &self.store.read_shielded().expect("shielded"),
            bridge: &self.store.read_bridge().expect("bridge"),
            block_height,
            parent_hash: tip.block_hash,
            batch_kind: BATCH_KIND_TRANSPARENT,
            batch_id: &batch.batch_id,
            payload: batch,
            batch_receipts: receipts,
            archived_payload_json: None,
            validator_keys: Some(&validator_keys),
            external_certificate: None,
            external_validator_registry: None,
            external_certificate_preverified: false,
            historical_replay: None,
            certificate_validators: &certificate_validators,
            fastpay_pre_state_effects: &[],
        })
        .expect("prepare empty block");
        OrderedCommitWrite {
            ledger: Some(ledger.clone()),
            governance: None,
            shielded: None,
            bridge: None,
            commit,
            validator_registry: None,
        }
    }

    /// A governed registry update taking effect in the next block, committed
    /// through the validator's commit path (the live mechanism).
    fn registry_update(
        &mut self,
        tag: &str,
        operation: &str,
        subject: &str,
        previous: Option<ValidatorRegistryEntry>,
        new: Option<ValidatorRegistryEntry>,
    ) {
        let registry =
            read_validator_registry_file(&self.dir.join(VALIDATOR_REGISTRY_FILE)).expect("registry");
        let mut updated = registry.clone();
        updated.validators.retain(|record| record.node_id != subject);
        if let Some(entry) = &new {
            updated
                .validators
                .push(validator_registry_record_from_entry(entry));
        }
        sort_validator_registry_records(&mut updated.validators);
        let mut new_validators = self.validators.clone();
        if operation == VALIDATOR_REGISTRY_OP_ADMIT {
            new_validators.push(subject.to_string());
            new_validators.sort();
        }
        let write_entry = |name: &str, entry: &Option<ValidatorRegistryEntry>| {
            entry.as_ref().map(|entry| {
                let file = self.root.join(format!("{tag}-{name}.json"));
                atomic_write(&file, serde_json::to_vec(entry).expect("entry")).expect("entry");
                file
            })
        };
        let update_file = self.root.join(format!("{tag}-update.json"));
        create_validator_registry_update(ValidatorRegistryUpdateOptions {
            data_dir: self.dir.clone(),
            validators: self.validators.clone(),
            support: self.validators.clone(),
            activation_height: self.tip() + 1,
            previous_registry_root: validator_registry_root(&registry, &self.validators)
                .expect("previous root"),
            new_registry_root: validator_registry_root(&updated, &new_validators)
                .expect("new root"),
            previous_validators: self.validators.clone(),
            new_validators: new_validators.clone(),
            operation: operation.to_string(),
            subject_node_id: subject.to_string(),
            previous_record_file: write_entry("previous", &previous),
            new_record_file: write_entry("new", &new),
            update_file: update_file.clone(),
        })
        .expect("registry update");
        let batch_file = self.root.join(format!("{tag}-batch.json"));
        create_governance_batch(GovernanceBatchOptions {
            data_dir: self.dir.clone(),
            amendment_file: None,
            registry_update_file: Some(update_file),
            batch_file: batch_file.clone(),
        })
        .expect("governance batch");
        let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
            data_dir: self.dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .expect("commit registry update");
        assert!(
            receipts.iter().any(|receipt| receipt.accepted),
            "{receipts:?}"
        );
        self.validators = new_validators;
    }

    fn rotate_key(&mut self, validator: &str, seed: u8) {
        let registry =
            read_validator_registry_file(&self.dir.join(VALIDATOR_REGISTRY_FILE)).expect("registry");
        let record = registry
            .validators
            .iter()
            .find(|record| record.node_id == validator)
            .expect("validator");
        let previous = ValidatorRegistryEntry {
            node_id: record.node_id.clone(),
            algorithm_id: record.algorithm_id.clone(),
            public_key_hex: record.public_key_hex.clone(),
            active: true,
        };
        let new = ValidatorRegistryEntry {
            public_key_hex: bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[seed; 32]).public_key),
            ..previous.clone()
        };
        let tag = format!("rotate-{validator}-{}", self.tip());
        self.registry_update(
            &tag,
            VALIDATOR_REGISTRY_OP_ROTATE_KEY,
            validator,
            Some(previous),
            Some(new),
        );
    }

    fn admit(&mut self, validator: &str, seed: u8) {
        let new = ValidatorRegistryEntry {
            node_id: validator.to_string(),
            algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[seed; 32]).public_key),
            active: true,
        };
        let tag = format!("admit-{validator}-{}", self.tip());
        self.registry_update(&tag, VALIDATOR_REGISTRY_OP_ADMIT, validator, None, Some(new));
    }

    /// `status`, the `server_info` registry count and `fastpay_recovery_committee`
    /// (current, each epoch, an unknown one) from the summary, then from the
    /// store with the summary removed: equal except the work counters. Returns
    /// the store's status. Restores the summary.
    pub(super) fn assert_summary_equals_store(&self, case: &str) -> StatusReport {
        let summary_path = self.dir.join(crate::rpc_read_summary::RPC_READ_SUMMARY_FILE);
        let summary_bytes = std::fs::read(&summary_path)
            .unwrap_or_else(|error| panic!("{case}: the commit wrote no summary: {error}"));
        let (from_summary, summary_count) = status_from_rpc_read_summary(&self.dir)
            .expect("summary read")
            .unwrap_or_else(|| panic!("{case}: the summary does not name the tip"));
        let committee = |epoch| {
            fastpay_recovery_committee(&self.dir, epoch)
                .map(|report| serde_json::to_value(report).expect("committee json"))
                .map_err(|error| (error.kind(), error.to_string()))
        };
        let epochs = [None, Some(1), Some(2)];
        let summary_committees = epochs.map(committee);
        std::fs::remove_file(&summary_path).expect("remove summary");
        let from_store = status(NodeOptions {
            data_dir: self.dir.clone(),
        })
        .expect("store status");
        let store_count = self
            .store
            .read_governance()
            .expect("governance")
            .validator_registry_updates
            .len() as u64;
        let store_committees = epochs.map(committee);
        std::fs::write(&summary_path, summary_bytes).expect("restore summary");
        assert_eq!(
            without_work_counters(&from_summary),
            without_work_counters(&from_store),
            "{case}: status from the summary differs from the store's"
        );
        assert_eq!(summary_count, store_count, "{case}: registry update count");
        assert_eq!(summary_committees, store_committees, "{case}: committee");
        from_store
    }
}

/// Review point 5: the states at risk are present (FastPay committee and
/// policy, NAV asset) and both paths answer them equally.
#[test]
fn read_summary_equals_the_store_with_fastpay_committee_and_nav_asset() {
    let chain = SummaryChain::new("equal");
    chain.commit_block();
    let report = chain.assert_summary_equals_store("empty block");
    assert_eq!(report.block_height, 2);
    assert_eq!(report.active_nav_profiles.len(), 1, "NAV asset present");
    let health = report.fastpay_committee.expect("FastPay committee present");
    assert_eq!(health.active.as_ref().expect("epoch 1").eligible_signers, 4);
    let committee = fastpay_recovery_committee(&chain.dir, None).expect("committee");
    assert_eq!(committee.committee.committee_epoch, 1);
    let _ = std::fs::remove_dir_all(&chain.root);
}

/// Review point 1. On the block where a key rotation takes effect, the
/// summary's FastPay committee health is the one `status` reads from the
/// store right after that commit (the rotated key), not the one of the
/// registry file before the commit mirrors it.
#[test]
fn read_summary_fastpay_health_uses_the_rotated_key_on_the_rotation_block() {
    let mut chain = SummaryChain::new("rotation");
    chain.commit_block();
    chain.rotate_key("validator-3", 93);
    let report = chain.assert_summary_equals_store("key rotation block");
    let health = report.fastpay_committee.expect("FastPay committee");
    assert_eq!(
        health.active.as_ref().expect("epoch 1").eligible_signers,
        3,
        "validator-3's epoch-1 key is rotated away"
    );
    chain.commit_block();
    chain.assert_summary_equals_store("block after the rotation");
    let _ = std::fs::remove_dir_all(&chain.root);
}

/// Review points 1 and 5: the same on the block where an admission takes
/// effect, and the block after it.
#[test]
fn read_summary_equals_the_store_on_and_after_an_admission_block() {
    let mut chain = SummaryChain::new("admission");
    chain.commit_block();
    chain.admit("validator-4", 94);
    chain.assert_summary_equals_store("admission block");
    chain.commit_block();
    chain.assert_summary_equals_store("block after the admission");
    let _ = std::fs::remove_dir_all(&chain.root);
}

/// Review point 2. A summary is answered only for the store instance and the
/// meta it was written from: not after `postfiat-storage-verify` changes the
/// verification fields at the same tip, and not for another database file
/// at the same tip once the tip sidecar names that file.
#[test]
fn read_summary_is_answered_only_for_the_store_and_meta_it_was_written_from() {
    let chain = SummaryChain::new("binding");
    chain.commit_block();
    let genesis = chain.store.read_genesis().expect("genesis");
    postfiat_storage::transactional::release_inactive_shared_transactional_stores()
        .expect("close idle handles");
    postfiat_storage::transactional::verify_existing_generation(
        &chain.dir,
        &genesis.chain_id,
        &genesis_hash(&genesis),
    )
    .expect("postfiat-storage-verify");
    let from_store = status(NodeOptions {
        data_dir: chain.dir.clone(),
    })
    .expect("store status");
    if let Some((from_summary, _)) =
        status_from_rpc_read_summary(&chain.dir).expect("summary read")
    {
        assert_eq!(
            without_work_counters(&from_summary),
            without_work_counters(&from_store),
            "a summary from before postfiat-storage-verify is answered"
        );
    }

    chain.commit_block();
    assert!(crate::rpc_read_summary::current_rpc_read_summary(&chain.store).is_some());
    let db_path = chain
        .store
        .transactional_store()
        .expect("store")
        .database_path()
        .to_path_buf();
    postfiat_storage::transactional::release_inactive_shared_transactional_stores()
        .expect("close idle handles");
    // Another database file at the same tip (a rebuild, a restore): a copy
    // renamed over the live path has a new inode.
    let copy = db_path.with_extension("copy");
    std::fs::copy(&db_path, &copy).expect("copy database");
    std::fs::rename(&copy, &db_path).expect("replace database");
    reconcile_transactional_tip_sidecar(&chain.dir)
        .expect("tip sidecar")
        .expect("transactional storage active");
    assert!(
        crate::fastpay_recovery_node::validated_chain_tip_generation_sidecar(&chain.dir).is_some(),
        "the tip sidecar names the live database file"
    );
    assert!(
        crate::rpc_read_summary::current_rpc_read_summary(&chain.store).is_none(),
        "a summary written from another database file is answered"
    );
    let _ = std::fs::remove_dir_all(&chain.root);
}

/// Review point 3. When the data directory refuses to unlink the summary,
/// the commit does not start, so no reader accepts a summary older than a
/// committed block.
#[cfg(unix)]
#[test]
fn read_summary_commit_refuses_to_start_when_the_summary_cannot_be_removed() {
    use std::os::unix::fs::PermissionsExt;
    let chain = SummaryChain::new("unlink");
    chain.commit_block();
    let write = chain.transfer_block_write();
    let lock = chain.store.lock_ordered_commit().expect("commit lock");
    let mode = |mode| {
        std::fs::set_permissions(&chain.dir, std::fs::Permissions::from_mode(mode))
            .expect("chmod data directory")
    };
    mode(0o555);
    let committed = write_ordered_commit_with_journal_timed_locked(&chain.store, &lock, write);
    mode(0o755);
    drop(lock);
    let tip = status(NodeOptions {
        data_dir: chain.dir.clone(),
    })
    .expect("store status")
    .block_height;
    if let Some((from_summary, _)) =
        status_from_rpc_read_summary(&chain.dir).expect("summary read")
    {
        assert_eq!(
            from_summary.block_height, tip,
            "the summary of block {} is answered while the database is at block {tip}",
            from_summary.block_height
        );
    }
    let error = committed.expect_err("the commit must not start");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
    let summary_path = chain
        .dir
        .join(crate::rpc_read_summary::RPC_READ_SUMMARY_FILE);
    let message = error.to_string();
    assert!(
        message.contains("the block commit did not start")
            && message.contains(&summary_path.display().to_string()),
        "the error does not name the summary or say the commit did not start: {message}"
    );
    assert_eq!(tip, 2);
    let _ = std::fs::remove_dir_all(&chain.root);
}

/// The sound-circuits activation height and `*_active` flag, the ingress
/// binding `*_active` flag, and the verifier warm-up decision.
type OrchardActivation = (Option<u64>, Option<bool>, Option<bool>, bool);

/// The Orchard activation fields of a status report and the verifier warm-up
/// decision the validator's round setup takes from it.
fn orchard_activation(report: &StatusReport) -> OrchardActivation {
    (
        report.asset_orchard_sound_circuits_v1_activation_height,
        report.asset_orchard_sound_circuits_v1_active,
        report.orchard_ingress_binding_v1_active,
        should_prewarm_pre_cutover_asset_orchard_verifying_keys_for_status(report),
    )
}

/// Commits a block whose governance sets both Orchard activation heights to
/// `activation_height` (`Some(0)` is an amendment of value 0).
fn commit_orchard_activation(chain: &SummaryChain, activation_height: Option<u64>) {
    let genesis = chain.store.read_genesis().expect("genesis");
    let mut governance = chain.store.read_governance().expect("governance");
    for kind in [
        GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
    ] {
        super::asset_orchard_sound_circuits_cutover_tests::set_governed_activation_height_for_test(
            &genesis,
            &mut governance,
            kind,
            activation_height,
        );
    }
    chain.commit_block_with_governance(governance);
}

/// The sound-circuits activation height and both `*_active` flags in `status`
/// from the summary, and the verifier warm-up decision taken from that status,
/// equal the store's with the height unset, set to 0, above the tip (two
/// blocks and one block: the warm-up flips at the latter), at and below it.
#[test]
fn read_summary_reports_the_orchard_activation_as_the_store() {
    let chain = SummaryChain::new("orchard-activation");
    // (case, activation height from the committed block's height, expected).
    type Case = (&'static str, Option<fn(u64) -> u64>, fn(u64) -> OrchardActivation);
    let cases: [Case; 6] = [
        ("unset", None, |_| (None, None, None, true)),
        ("set to 0", Some(|_| 0), |_| (None, None, None, true)),
        ("two blocks above the tip", Some(|tip| tip + 2), |tip| {
            (Some(tip + 2), Some(false), Some(false), true)
        }),
        ("one block above the tip", Some(|tip| tip + 1), |tip| {
            (Some(tip + 1), Some(false), Some(false), false)
        }),
        ("at the tip", Some(|tip| tip), |tip| {
            (Some(tip), Some(true), Some(true), false)
        }),
        ("below the tip", Some(|tip| tip - 2), |tip| {
            (Some(tip - 2), Some(true), Some(true), false)
        }),
    ];
    for (case, activation, expected) in cases {
        let tip = chain.tip() + 1;
        commit_orchard_activation(&chain, activation.map(|height| height(tip)));
        assert_eq!(chain.tip(), tip);
        let options = || NodeOptions {
            data_dir: chain.dir.clone(),
        };
        let from_store = status(options()).expect("store status");
        let (from_summary, _) = status_from_rpc_read_summary(&chain.dir)
            .expect("summary read")
            .unwrap_or_else(|| panic!("{case}: the summary does not name the tip"));
        let from_read_status = read_status(options()).expect("read_status");
        assert_eq!(orchard_activation(&from_store), expected(tip), "{case}: store");
        assert_eq!(
            orchard_activation(&from_summary),
            orchard_activation(&from_store),
            "{case}: status from the summary differs from the store's"
        );
        assert_eq!(
            orchard_activation(&from_read_status),
            orchard_activation(&from_store),
            "{case}: read_status differs from the store's"
        );
        assert_eq!(
            should_prewarm_pre_cutover_asset_orchard_verifying_keys(&chain.dir),
            expected(tip).3,
            "{case}: warm-up decision read from the store"
        );
        chain.assert_summary_equals_store(case);
    }
    let _ = std::fs::remove_dir_all(&chain.root);
}

/// A summary written without the sound-circuits activation height (by a build
/// before the field) is not answered: `status` reads the store, and
/// `rpc-serve`'s start-up check removes it.
#[test]
fn read_summary_without_the_sound_circuits_height_falls_back_to_the_store() {
    let chain = SummaryChain::new("orchard-activation-old");
    let tip = chain.tip() + 1;
    commit_orchard_activation(&chain, Some(tip));
    let summary_path = chain.dir.join(crate::rpc_read_summary::RPC_READ_SUMMARY_FILE);
    let mut summary: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&summary_path).expect("summary")).expect("json");
    summary
        .as_object_mut()
        .expect("summary object")
        .remove("asset_orchard_sound_circuits_v1_activation_height");
    std::fs::write(&summary_path, serde_json::to_vec(&summary).expect("json")).expect("write");
    assert!(
        status_from_rpc_read_summary(&chain.dir)
            .expect("summary read")
            .is_none(),
        "a summary without the sound-circuits activation height is answered"
    );
    let options = || NodeOptions {
        data_dir: chain.dir.clone(),
    };
    let report = read_status(options()).expect("read_status");
    assert_eq!(
        orchard_activation(&report),
        (Some(tip), Some(true), Some(true), false)
    );
    assert_eq!(
        orchard_activation(&report),
        orchard_activation(&status(options()).expect("store status"))
    );
    assert!(crate::rpc_read_summary::validate_rpc_read_summary(&chain.dir).expect("validate"));
    assert!(!summary_path.exists());
    let _ = std::fs::remove_dir_all(&chain.root);
}
