use super::*;
use std::fs;
use std::path::PathBuf;

struct TestDirGuard(PathBuf);

impl Drop for TestDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) struct SignedGovernanceHarness {
    _guard: TestDirGuard,
    data_dir: PathBuf,
    store: NodeStore,
    genesis: Genesis,
    validators: Vec<String>,
    split_key_files: Vec<(String, PathBuf)>,
}

impl SignedGovernanceHarness {
    fn new(label: &str, consensus_v2_activation: Option<u64>) -> Self {
        let data_dir = unique_test_dir(label);
        if let Some(activation_height) = consensus_v2_activation {
            init_consensus_v2(InitConsensusV2Options {
                data_dir: data_dir.clone(),
                chain_id: label.to_string(),
                node_id: "validator-0".to_string(),
                validator_count: 3,
                activation_height,
                storage_activation_height: None,
            })
            .expect("init consensus v2 node");
        } else {
            init(InitOptions {
                data_dir: data_dir.clone(),
                chain_id: label.to_string(),
                node_id: "validator-0".to_string(),
                validator_count: 3,
            })
            .expect("init node");
        }
        Self::from_initialized_test_dir(data_dir)
    }

    /// Takes ownership of the temporary node directory and removes it on drop.
    pub(super) fn from_initialized_test_dir(data_dir: PathBuf) -> Self {
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let validators = local_validator_ids(genesis.validator_count).expect("validators");
        let validator_keys =
            read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
        let split_key_files = write_split_validator_key_files(&data_dir, &validator_keys);
        Self {
            _guard: TestDirGuard(data_dir.clone()),
            data_dir,
            store,
            genesis,
            validators,
            split_key_files,
        }
    }

    fn build_signed_batch(
        &self,
        name: &str,
        kind: &str,
        value: u32,
        activation_height: u64,
    ) -> io::Result<PathBuf> {
        let amendment_file = self.data_dir.join(format!("{name}.amendment.json"));
        ratify_governance(RatifyGovernanceOptions {
            data_dir: self.data_dir.clone(),
            validators: self.validators.clone(),
            support: self.validators.clone(),
            kind: kind.to_string(),
            value,
            activation_height,
            veto_until_height: 0,
            paused: false,
            amendment_file: amendment_file.clone(),
        })?;
        let slot = read_chain_tip_or_reconstruct_for_genesis(&self.store, &self.genesis)?
            .height
            .saturating_add(1);
        let mut auth_files = Vec::new();
        for (validator, key_file) in &self.split_key_files {
            let auth_file = self.data_dir.join(format!("{name}-{validator}.auth.json"));
            sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                data_dir: self.data_dir.clone(),
                amendment_file: amendment_file.clone(),
                validator: validator.clone(),
                validator_key_file: key_file.clone(),
                proposal_slot: slot,
                expires_at_height: slot + 5,
                authorization_file: auth_file.clone(),
            })?;
            auth_files.push(auth_file);
        }
        let signed_file = self.data_dir.join(format!("{name}.signed.json"));
        assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
            data_dir: self.data_dir.clone(),
            amendment_file,
            authorization_files: auth_files,
            proposal_slot: slot,
            output_file: signed_file.clone(),
        })?;
        let batch_file = self.data_dir.join(format!("{name}.batch.json"));
        create_governance_batch(GovernanceBatchOptions {
            data_dir: self.data_dir.clone(),
            amendment_file: Some(signed_file),
            registry_update_file: None,
            batch_file: batch_file.clone(),
        })?;
        Ok(batch_file)
    }

    pub(super) fn apply_signed_amendment(
        &self,
        name: &str,
        kind: &str,
        value: u32,
        activation_height: u64,
    ) -> io::Result<Vec<Receipt>> {
        let batch_file = self.build_signed_batch(name, kind, value, activation_height)?;
        apply_governance_batch(ApplyBatchOptions {
            data_dir: self.data_dir.clone(),
            batch_file,
            certificate_file: None,
        })
    }

    fn verify_replay_bundle(
        &self,
        name: &str,
    ) -> io::Result<GovernanceAmendmentReplayVerifyReport> {
        let governance = self.store.read_governance()?;
        let bundle = GovernanceAmendmentReplayBundle {
            schema: "postfiat-cobalt-amendment-replay-bundle-v0".to_string(),
            ordered_amendment_count: governance.amendments.len(),
            ordered_activation_record_count: governance.amendment_activation_records.len(),
            ordered_supersession_record_count: governance.amendment_supersession_records.len(),
            ordered_rollback_record_count: governance.amendment_rollback_records.len(),
            ordered_amendments: governance.amendments.clone(),
            ordered_activation_records: governance.amendment_activation_records.clone(),
            ordered_supersession_records: governance.amendment_supersession_records.clone(),
            ordered_rollback_records: governance.amendment_rollback_records.clone(),
            final_governance: GovernanceAmendmentReplayFinalGovernance {
                active_validator_count: governance.active_validator_count,
                crypto_policy_version: governance.crypto_policy_version,
                bridge_witness_epoch: governance.bridge_witness_epoch,
                authority_mode: governance.authority_mode,
                amendment_count: governance.amendments.len(),
                latest_amendment_id: governance
                    .amendments
                    .last()
                    .map(|a| a.amendment_id.clone())
                    .unwrap_or_default(),
                amendment_activation_record_count: governance.amendment_activation_records.len(),
                latest_amendment_activation_record_id: governance
                    .amendment_activation_records
                    .last()
                    .map(|r| r.activation_record_id.clone())
                    .unwrap_or_default(),
                amendment_supersession_record_count: governance
                    .amendment_supersession_records
                    .len(),
                latest_amendment_supersession_record_id: governance
                    .amendment_supersession_records
                    .last()
                    .map(|r| r.supersession_record_id.clone())
                    .unwrap_or_default(),
                amendment_rollback_record_count: governance.amendment_rollback_records.len(),
                latest_amendment_rollback_record_id: governance
                    .amendment_rollback_records
                    .last()
                    .map(|r| r.rollback_record_id.clone())
                    .unwrap_or_default(),
            },
        };
        let bundle_file = self.data_dir.join(format!("{name}.replay-bundle.json"));
        atomic_write(
            &bundle_file,
            serde_json::to_string_pretty(&bundle).map_err(invalid_data)?,
        )?;
        verify_governance_amendment_replay_bundle(GovernanceAmendmentReplayVerifyOptions {
            bundle_file,
        })
    }
}

const GROUP_A_KINDS: &[&str] = &[
    postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
];

const GROUP_B_KINDS: &[&str] = &[
    postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
];

const GROUP_D_EXTENSION_EARLIEST_KINDS: &[&str] = &[
    postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
    postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
    postfiat_types::SOLANA_ACTIVATION_HEIGHT,
];

fn consensus_v2_for_kind(kind: &str) -> Option<u64> {
    (kind == postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT)
        .then_some(100)
}

#[test]
fn governance_group_a_second_amendment_verifies_governance_and_blocks() {
    let mut failures = Vec::new();
    for kind in GROUP_A_KINDS {
        let harness = SignedGovernanceHarness::new(
            &format!("gov-replay-a-2nd-{kind}"),
            consensus_v2_for_kind(kind),
        );
        for (step, (tag, value)) in [("first-500", 500u32), ("second-300", 300u32)]
            .into_iter()
            .enumerate()
        {
            let receipts = harness
                .apply_signed_amendment(tag, kind, value, 0)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            if let Err(error) = verify_blocks(NodeOptions {
                data_dir: harness.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} step {} ({tag}) verify_blocks: {error}",
                    step + 1
                ));
            }
            if let Err(error) = verify_governance(NodeOptions {
                data_dir: harness.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} step {} ({tag}) verify_governance: {error}",
                    step + 1
                ));
            }
            if let Err(error) = harness.verify_replay_bundle(tag) {
                failures.push(format!(
                    "{kind} step {} ({tag}) verify_replay_bundle: {error}",
                    step + 1
                ));
            }
        }
        let governance = harness.store.read_governance().expect("governance");
        assert_eq!(governance.amendment_supersession_records.len(), 1);
        assert_eq!(
            governance.amendment_supersession_records[0].previous_value,
            500
        );
        assert_eq!(governance.amendment_supersession_records[0].new_value, 300);
        assert_eq!(governance_amendment_current_value(&governance, kind), 300);
    }
    assert!(
        failures.is_empty(),
        "Group A 2nd-amendment verification failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn governance_group_a_third_amendment_after_non_improving_and_rollback_verify() {
    let mut failures = Vec::new();
    for kind in GROUP_A_KINDS {
        // Supersession after non-improving 2nd: 500 -> 600 -> 300
        let harness = SignedGovernanceHarness::new(
            &format!("gov-replay-a-3rd-{kind}"),
            consensus_v2_for_kind(kind),
        );
        for (step, (tag, value)) in [
            ("first-500", 500u32),
            ("second-600", 600u32),
            ("third-300", 300u32),
        ]
        .into_iter()
        .enumerate()
        {
            let receipts = harness
                .apply_signed_amendment(tag, kind, value, 0)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            if let Err(error) = verify_blocks(NodeOptions {
                data_dir: harness.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->300 step {} ({tag}) verify_blocks: {error}",
                    step + 1
                ));
            }
            if let Err(error) = verify_governance(NodeOptions {
                data_dir: harness.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->300 step {} ({tag}) verify_governance: {error}",
                    step + 1
                ));
            }
            if let Err(error) = harness.verify_replay_bundle(tag) {
                failures.push(format!(
                    "{kind} 500->600->300 step {} ({tag}) verify_replay_bundle: {error}",
                    step + 1
                ));
            }
        }
        let governance = harness.store.read_governance().expect("governance");
        assert_eq!(governance.amendment_supersession_records.len(), 2);
        assert_eq!(
            governance.amendment_supersession_records[0].previous_value,
            500
        );
        assert_eq!(
            governance.amendment_supersession_records[1].previous_value,
            500
        );
        assert_eq!(governance_amendment_current_value(&governance, kind), 300);

        // Rollback after non-improving 2nd: 500 -> 600 -> 500 (activation_height=1 for distinct id)
        let rb = SignedGovernanceHarness::new(
            &format!("gov-replay-a-rb-{kind}"),
            consensus_v2_for_kind(kind),
        );
        for (step, (tag, value, act)) in [
            ("first-500", 500u32, 0u64),
            ("second-600", 600u32, 0u64),
            ("third-500-rb", 500u32, 1u64),
        ]
        .into_iter()
        .enumerate()
        {
            let receipts = rb
                .apply_signed_amendment(tag, kind, value, act)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            if let Err(error) = verify_blocks(NodeOptions {
                data_dir: rb.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->500 step {} ({tag}) verify_blocks: {error}",
                    step + 1
                ));
            }
            if let Err(error) = verify_governance(NodeOptions {
                data_dir: rb.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->500 step {} ({tag}) verify_governance: {error}",
                    step + 1
                ));
            }
            if let Err(error) = rb.verify_replay_bundle(tag) {
                failures.push(format!(
                    "{kind} 500->600->500 step {} ({tag}) verify_replay_bundle: {error}",
                    step + 1
                ));
            }
        }
        let rb_gov = rb.store.read_governance().expect("governance");
        assert_eq!(rb_gov.amendment_rollback_records.len(), 1);
        assert_eq!(rb_gov.amendment_rollback_records[0].previous_value, 500);
        assert_eq!(rb_gov.amendment_rollback_records[0].restored_value, 500);
    }
    assert!(
        failures.is_empty(),
        "Group A 3rd-amendment/rollback verification failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn governance_group_b_third_amendment_after_non_improving_and_rollback_verify() {
    let mut failures = Vec::new();
    for kind in GROUP_B_KINDS {
        // Supersession after non-improving 2nd: 500 -> 600 -> 300
        let harness = SignedGovernanceHarness::new(
            &format!("gov-replay-b-3rd-{kind}"),
            consensus_v2_for_kind(kind),
        );
        for (step, (tag, value)) in [
            ("first-500", 500u32),
            ("second-600", 600u32),
            ("third-300", 300u32),
        ]
        .into_iter()
        .enumerate()
        {
            let receipts = harness
                .apply_signed_amendment(tag, kind, value, 0)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            if let Err(error) = verify_blocks(NodeOptions {
                data_dir: harness.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->300 step {} ({tag}) verify_blocks: {error}",
                    step + 1
                ));
            }
            if let Err(error) = verify_governance(NodeOptions {
                data_dir: harness.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->300 step {} ({tag}) verify_governance: {error}",
                    step + 1
                ));
            }
            if let Err(error) = harness.verify_replay_bundle(tag) {
                failures.push(format!(
                    "{kind} 500->600->300 step {} ({tag}) verify_replay_bundle: {error}",
                    step + 1
                ));
            }
        }
        let governance = harness.store.read_governance().expect("governance");
        assert_eq!(governance.amendment_supersession_records.len(), 2);
        assert_eq!(
            governance.amendment_supersession_records[0].previous_value,
            500
        );
        assert_eq!(
            governance.amendment_supersession_records[1].previous_value,
            500
        );
        assert_eq!(governance_amendment_current_value(&governance, kind), 300);

        // Rollback after non-improving 2nd: 500 -> 600 -> 500 (activation_height=1 for distinct id)
        let rb = SignedGovernanceHarness::new(
            &format!("gov-replay-b-rb-{kind}"),
            consensus_v2_for_kind(kind),
        );
        for (step, (tag, value, act)) in [
            ("first-500", 500u32, 0u64),
            ("second-600", 600u32, 0u64),
            ("third-500-rb", 500u32, 1u64),
        ]
        .into_iter()
        .enumerate()
        {
            let receipts = rb
                .apply_signed_amendment(tag, kind, value, act)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            if let Err(error) = verify_blocks(NodeOptions {
                data_dir: rb.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->500 step {} ({tag}) verify_blocks: {error}",
                    step + 1
                ));
            }
            if let Err(error) = verify_governance(NodeOptions {
                data_dir: rb.data_dir.clone(),
            }) {
                failures.push(format!(
                    "{kind} 500->600->500 step {} ({tag}) verify_governance: {error}",
                    step + 1
                ));
            }
            if let Err(error) = rb.verify_replay_bundle(tag) {
                failures.push(format!(
                    "{kind} 500->600->500 step {} ({tag}) verify_replay_bundle: {error}",
                    step + 1
                ));
            }
        }
        let rb_gov = rb.store.read_governance().expect("governance");
        assert_eq!(rb_gov.amendment_rollback_records.len(), 1);
        assert_eq!(rb_gov.amendment_rollback_records[0].previous_value, 500);
        assert_eq!(rb_gov.amendment_rollback_records[0].restored_value, 500);
        // Also check rollback verifier directly (separate from supersession verifier).
        if let Err(error) = verify_governance_amendment_rollback_records(&rb.genesis, &rb_gov) {
            failures.push(format!(
                "{kind} 500->600->500 direct rollback verify: {error}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "Group B 3rd-amendment/rollback verification failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn governance_extension_earliest_kinds_record_zero_previous_and_verify() {
    for kind in GROUP_D_EXTENSION_EARLIEST_KINDS {
        let harness = SignedGovernanceHarness::new(&format!("gov-replay-d-3rd-{kind}"), None);
        for (tag, value) in [
            ("first-500", 500u32),
            ("second-600", 600u32),
            ("third-300", 300u32),
        ] {
            let receipts = harness
                .apply_signed_amendment(tag, kind, value, 0)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            assert!(
                verify_blocks(NodeOptions {
                    data_dir: harness.data_dir.clone(),
                })
                .unwrap_or_else(|error| panic!("{kind} {tag} verify_blocks: {error}"))
                .verified
            );
            assert!(
                verify_governance(NodeOptions {
                    data_dir: harness.data_dir.clone(),
                })
                .unwrap_or_else(|error| panic!("{kind} {tag} verify_governance: {error}"))
                .verified
            );
            assert!(
                harness
                    .verify_replay_bundle(tag)
                    .unwrap_or_else(|error| panic!("{kind} {tag} verify_replay_bundle: {error}"))
                    .verified
            );
        }
        let governance = harness.store.read_governance().expect("governance");
        assert_eq!(governance.amendment_activation_records.len(), 3);
        assert!(governance
            .amendment_activation_records
            .iter()
            .all(|r| r.previous_value == 0));
        assert_eq!(governance.amendment_supersession_records.len(), 2);
        assert!(governance
            .amendment_supersession_records
            .iter()
            .all(|r| r.previous_value == 0));

        // Rollback 500 -> 600 -> 500 with distinct amendment id.
        let rb = SignedGovernanceHarness::new(&format!("gov-replay-d-rb-{kind}"), None);
        for (tag, value, act) in [
            ("first-500", 500u32, 0u64),
            ("second-600", 600u32, 0u64),
            ("third-500-rb", 500u32, 1u64),
        ] {
            let receipts = rb
                .apply_signed_amendment(tag, kind, value, act)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            assert!(
                verify_blocks(NodeOptions {
                    data_dir: rb.data_dir.clone(),
                })
                .unwrap_or_else(|error| panic!("{kind} {tag} verify_blocks: {error}"))
                .verified
            );
            assert!(
                verify_governance(NodeOptions {
                    data_dir: rb.data_dir.clone(),
                })
                .unwrap_or_else(|error| panic!("{kind} {tag} verify_governance: {error}"))
                .verified
            );
            assert!(
                rb.verify_replay_bundle(tag)
                    .unwrap_or_else(|error| panic!("{kind} {tag} verify_replay_bundle: {error}"))
                    .verified
            );
        }
        let rb_gov = rb.store.read_governance().expect("governance");
        assert_eq!(rb_gov.amendment_rollback_records.len(), 1);
        assert_eq!(rb_gov.amendment_rollback_records[0].previous_value, 0);
        assert_eq!(rb_gov.amendment_rollback_records[0].restored_value, 500);
    }
}

#[test]
fn governance_last_wins_kinds_preserve_latest_previous_value() {
    let cases: &[(&str, [u32; 3])] = &[
        (
            GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
            [500, 600, 300],
        ),
        (
            GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            [500, 600, 300],
        ),
        (
            GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
            [500, 600, 300],
        ),
        (GOVERNANCE_KIND_CRYPTO_POLICY, [2, 4, 3]),
    ];
    for &(kind, [v1, v2, v3]) in cases {
        let harness = SignedGovernanceHarness::new(&format!("gov-replay-lw-3rd-{kind}"), None);
        for (tag, value) in [("first", v1), ("second", v2), ("third", v3)] {
            let receipts = harness
                .apply_signed_amendment(tag, kind, value, 0)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            assert!(
                verify_blocks(NodeOptions {
                    data_dir: harness.data_dir.clone(),
                })
                .expect("verify_blocks")
                .verified
            );
            assert!(
                verify_governance(NodeOptions {
                    data_dir: harness.data_dir.clone(),
                })
                .expect("verify_governance")
                .verified
            );
            assert!(
                harness
                    .verify_replay_bundle(tag)
                    .expect("replay bundle")
                    .verified
            );
        }
        let governance = harness.store.read_governance().expect("governance");
        assert_eq!(governance.amendment_supersession_records.len(), 2);
        assert_eq!(
            governance.amendment_supersession_records[0].previous_value,
            v1
        );
        assert_eq!(
            governance.amendment_supersession_records[1].previous_value,
            v2
        );
        assert_eq!(governance_amendment_current_value(&governance, kind), v3);

        // Rollback v1 -> v2 -> v1 with distinct amendment id.
        let rb = SignedGovernanceHarness::new(&format!("gov-replay-lw-rb-{kind}"), None);
        for (tag, value, act) in [
            ("first", v1, 0u64),
            ("second", v2, 0u64),
            ("third-rb", v1, 1u64),
        ] {
            let receipts = rb
                .apply_signed_amendment(tag, kind, value, act)
                .unwrap_or_else(|error| panic!("{kind} {tag} apply failed: {error}"));
            assert!(receipts[0].accepted, "{kind} {tag}: {receipts:?}");
            assert!(
                verify_blocks(NodeOptions {
                    data_dir: rb.data_dir.clone(),
                })
                .expect("verify_blocks")
                .verified
            );
            assert!(
                verify_governance(NodeOptions {
                    data_dir: rb.data_dir.clone(),
                })
                .expect("verify_governance")
                .verified
            );
            assert!(
                rb.verify_replay_bundle(tag)
                    .expect("replay bundle")
                    .verified
            );
        }
        let rb_gov = rb.store.read_governance().expect("governance");
        assert_eq!(rb_gov.amendment_rollback_records.len(), 1);
        assert_eq!(rb_gov.amendment_rollback_records[0].previous_value, v2);
        assert_eq!(rb_gov.amendment_rollback_records[0].restored_value, v1);
    }
}

#[test]
fn governance_amendment_current_value_every_arm_verifies_supersession_and_rollback() {
    #[derive(Clone, Copy)]
    enum KindSemantics {
        EarliestWins,
        LastWins,
        LastWinsBinary,
        LastWinsPqFamily,
    }

    let classified: &[(&str, KindSemantics)] = &[
        // Direct-field last-wins kinds (6)
        (GOVERNANCE_KIND_VALIDATOR_SET, KindSemantics::LastWins),
        (GOVERNANCE_KIND_CRYPTO_POLICY, KindSemantics::LastWins),
        (GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH, KindSemantics::LastWins),
        (GOVERNANCE_KIND_AUTHORITY_MODE, KindSemantics::LastWinsBinary),
        (GOVERNANCE_KIND_ORCHARD_POOL_PAUSE, KindSemantics::LastWinsBinary),
        (GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE, KindSemantics::LastWinsBinary),
        // Amendment-log last-wins kinds, including the most recent schedule for this grid.
        (
            "dex_tick_lot_v1:PFT:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa:10:2",
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            KindSemantics::LastWins,
        ),
        (
            GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS,
            KindSemantics::LastWins,
        ),
        (
            postfiat_types::PQ_REHEARSAL_V1,
            KindSemantics::LastWinsPqFamily,
        ),
        // Earliest-wins one-way activation kinds.
        (
            postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (postfiat_types::GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT, KindSemantics::EarliestWins),
        (postfiat_types::GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT, KindSemantics::EarliestWins),
        (
            postfiat_types::GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
        (
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT,
            KindSemantics::EarliestWins,
        ),
    ];

    // Pin the exact match arm count of `governance_amendment_current_value`: adding a new kind
    // arm there without covering it here fails this test.
    let source = include_str!("../execution_actions.rs");
    let fn_start = source
        .find("pub(super) fn governance_amendment_current_value(")
        .expect("governance_amendment_current_value definition");
    let fn_end = fn_start
        + source[fn_start..]
            .find("_ => 0,")
            .expect("governance_amendment_current_value fallback arm");
    let match_body = &source[fn_start..fn_end];
    let arrow_count = match_body.matches("=>").count();
    assert_eq!(
        arrow_count,
        classified.len(),
        "governance_amendment_current_value has {arrow_count} arms but this test classifies {}",
        classified.len()
    );
    let named_arm_count = match_body.matches("GOVERNANCE_KIND_").count()
        + match_body.matches("is_pq_rehearsal_kind").count()
        + match_body.matches("DEX_GRID_PREFIX").count();
    assert_eq!(
        named_arm_count,
        classified.len(),
        "governance_amendment_current_value has {named_arm_count} named kinds/predicates but this test classifies {}",
        classified.len()
    );

    let genesis = Genesis::new("postfiat-gov-current-value-coverage");
    let domain_genesis_hash = genesis_hash(&genesis);
    let make_amendment = |id: &str, kind: &str, value: u32| GovernanceAmendment {
        amendment_id: id.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: domain_genesis_hash.clone(),
        protocol_version: genesis.protocol_version,
        instance_id: format!("instance-{id}"),
        proposal_id: format!("proposal-{id}"),
        certificate_id: format!("certificate-{id}"),
        proposer: "validator-0".to_string(),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        kind: kind.to_string(),
        value,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        support: vec!["validator-0".to_string()],
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
    };

    for &(kind, semantics) in classified {
        match semantics {
            KindSemantics::EarliestWins => {
                // Non-monotonic 3-amendment supersession: 500 -> 600 -> 300.
                let mut state = GovernanceState::new(genesis.validator_count);
                for (h, v) in [(1u64, 500u32), (2, 600), (3, 300)] {
                    apply_governance_amendment_with_lifecycle_records(
                        &mut state,
                        make_amendment(&format!("{kind}-sup-{h}"), kind, v),
                        &format!("batch-{h}"),
                        h,
                    );
                }
                assert_eq!(state.amendment_supersession_records.len(), 2, "{kind}");
                assert_eq!(
                    state.amendment_supersession_records[0].previous_value, 500,
                    "{kind}"
                );
                assert_eq!(
                    state.amendment_supersession_records[1].previous_value, 500,
                    "{kind}"
                );
                verify_governance_amendment_activation_records(&genesis, &state)
                    .unwrap_or_else(|e| panic!("{kind} activation verify: {e}"));
                verify_governance_amendment_supersession_records(&genesis, &state)
                    .unwrap_or_else(|e| panic!("{kind} supersession verify: {e}"));
                verify_governance_amendment_rollback_records(&genesis, &state)
                    .unwrap_or_else(|e| panic!("{kind} rollback verify: {e}"));

                // Tampering 1st supersession previous_value to 0 (Group A bug) must fail.
                let mut bad_zero = state.clone();
                bad_zero.amendment_supersession_records[0].previous_value = 0;
                bad_zero.amendment_supersession_records[0].supersession_record_id =
                    governance_amendment_supersession_record_id(
                        &bad_zero.amendment_supersession_records[0],
                    );
                let err = verify_governance_amendment_supersession_records(&genesis, &bad_zero)
                    .expect_err(
                        "zero previous_value must fail for materialized earliest-wins kind",
                    );
                assert!(
                    err.to_string().contains("previous value mismatch"),
                    "{kind}: {err}"
                );

                // Tampering 2nd supersession previous_value to 600 (Group B bug) must fail.
                let mut bad_last = state;
                bad_last.amendment_supersession_records[1].previous_value = 600;
                bad_last.amendment_supersession_records[1].supersession_record_id =
                    governance_amendment_supersession_record_id(
                        &bad_last.amendment_supersession_records[1],
                    );
                let err = verify_governance_amendment_supersession_records(&genesis, &bad_last)
                    .expect_err("non-minimum previous_value must fail for earliest-wins kind");
                assert!(
                    err.to_string().contains("previous value mismatch"),
                    "{kind}: {err}"
                );

                // Rollback after non-improving 2nd: 500 -> 600 -> 500.
                let mut rb = GovernanceState::new(genesis.validator_count);
                for (h, v) in [(1u64, 500u32), (2, 600), (3, 500)] {
                    apply_governance_amendment_with_lifecycle_records(
                        &mut rb,
                        make_amendment(&format!("{kind}-rb-{h}"), kind, v),
                        &format!("rb-batch-{h}"),
                        h,
                    );
                }
                assert_eq!(rb.amendment_rollback_records.len(), 1, "{kind}");
                assert_eq!(
                    rb.amendment_rollback_records[0].previous_value, 500,
                    "{kind}"
                );
                verify_governance_amendment_activation_records(&genesis, &rb)
                    .unwrap_or_else(|e| panic!("{kind} rb activation verify: {e}"));
                verify_governance_amendment_supersession_records(&genesis, &rb)
                    .unwrap_or_else(|e| panic!("{kind} rb supersession verify: {e}"));
                verify_governance_amendment_rollback_records(&genesis, &rb)
                    .unwrap_or_else(|e| panic!("{kind} rb rollback verify: {e}"));

                let mut bad_rb = rb;
                bad_rb.amendment_rollback_records[0].previous_value = 600;
                bad_rb.amendment_rollback_records[0].rollback_record_id =
                    governance_amendment_rollback_record_id(&bad_rb.amendment_rollback_records[0]);
                let err = verify_governance_amendment_rollback_records(&genesis, &bad_rb)
                    .expect_err(
                        "non-minimum rollback previous_value must fail for earliest-wins kind",
                    );
                assert!(
                    err.to_string().contains("previous value mismatch"),
                    "{kind}: {err}"
                );
            }
            KindSemantics::LastWins => {
                let mut state = GovernanceState::new(genesis.validator_count);
                for (h, v) in [(1u64, 500u32), (2, 600), (3, 300)] {
                    apply_governance_amendment_with_lifecycle_records(
                        &mut state,
                        make_amendment(&format!("{kind}-lw-{h}"), kind, v),
                        &format!("lw-batch-{h}"),
                        h,
                    );
                }
                assert_eq!(
                    state.amendment_supersession_records[0].previous_value, 500,
                    "{kind}"
                );
                assert_eq!(
                    state.amendment_supersession_records[1].previous_value, 600,
                    "{kind}"
                );
                verify_governance_amendment_activation_records(&genesis, &state)
                    .unwrap_or_else(|e| panic!("{kind} lw activation verify: {e}"));
                verify_governance_amendment_supersession_records(&genesis, &state)
                    .unwrap_or_else(|e| panic!("{kind} lw supersession verify: {e}"));

                let mut bad_lw = state;
                bad_lw.amendment_supersession_records[1].previous_value = 500;
                bad_lw.amendment_supersession_records[1].supersession_record_id =
                    governance_amendment_supersession_record_id(
                        &bad_lw.amendment_supersession_records[1],
                    );
                let err = verify_governance_amendment_supersession_records(&genesis, &bad_lw)
                    .expect_err("non-latest previous_value must fail for last-wins kind");
                assert!(
                    err.to_string().contains("previous value mismatch"),
                    "{kind}: {err}"
                );

                let mut rb = GovernanceState::new(genesis.validator_count);
                for (h, v) in [(1u64, 500u32), (2, 600), (3, 500)] {
                    apply_governance_amendment_with_lifecycle_records(
                        &mut rb,
                        make_amendment(&format!("{kind}-lw-rb-{h}"), kind, v),
                        &format!("lw-rb-batch-{h}"),
                        h,
                    );
                }
                assert_eq!(rb.amendment_rollback_records.len(), 1, "{kind}");
                assert_eq!(
                    rb.amendment_rollback_records[0].previous_value, 600,
                    "{kind}"
                );
                verify_governance_amendment_rollback_records(&genesis, &rb)
                    .unwrap_or_else(|e| panic!("{kind} lw rollback verify: {e}"));
            }
            KindSemantics::LastWinsBinary => {
                let mut rb = GovernanceState::new(genesis.validator_count);
                for (h, v) in [(1u64, 1u32), (2, 0), (3, 1)] {
                    apply_governance_amendment_with_lifecycle_records(
                        &mut rb,
                        make_amendment(&format!("{kind}-bin-{h}"), kind, v),
                        &format!("bin-batch-{h}"),
                        h,
                    );
                }
                assert_eq!(rb.amendment_supersession_records.len(), 2, "{kind}");
                assert_eq!(
                    rb.amendment_supersession_records[0].previous_value, 1,
                    "{kind}"
                );
                assert_eq!(
                    rb.amendment_supersession_records[1].previous_value, 0,
                    "{kind}"
                );
                assert_eq!(rb.amendment_rollback_records.len(), 1, "{kind}");
                assert_eq!(rb.amendment_rollback_records[0].previous_value, 0, "{kind}");
                verify_governance_amendment_activation_records(&genesis, &rb)
                    .unwrap_or_else(|e| panic!("{kind} bin activation verify: {e}"));
                verify_governance_amendment_supersession_records(&genesis, &rb)
                    .unwrap_or_else(|e| panic!("{kind} bin supersession verify: {e}"));
                verify_governance_amendment_rollback_records(&genesis, &rb)
                    .unwrap_or_else(|e| panic!("{kind} bin rollback verify: {e}"));
            }
            KindSemantics::LastWinsPqFamily => {
                let mut state = GovernanceState::new(genesis.validator_count);
                for (h, k, v) in [
                    (1u64, postfiat_types::PQ_REHEARSAL_V1, 500u32),
                    (2, "pq_payment_rehearsal_v1:fee:1", 600),
                    (3, postfiat_types::PQ_REHEARSAL_V1, 500),
                ] {
                    apply_governance_amendment_with_lifecycle_records(
                        &mut state,
                        make_amendment(&format!("pq-{h}"), k, v),
                        &format!("pq-batch-{h}"),
                        h,
                    );
                }
                assert_eq!(state.amendment_supersession_records[0].previous_value, 500);
                assert_eq!(state.amendment_supersession_records[1].previous_value, 600);
                assert_eq!(state.amendment_rollback_records.len(), 1);
                assert_eq!(state.amendment_rollback_records[0].previous_value, 600);
                verify_governance_amendment_activation_records(&genesis, &state)
                    .expect("pq activation verify");
                verify_governance_amendment_supersession_records(&genesis, &state)
                    .expect("pq supersession verify");
                verify_governance_amendment_rollback_records(&genesis, &state)
                    .expect("pq rollback verify");
            }
        }
    }

    // Also verify Group D earliest-wins extension kinds (absent from governance_amendment_current_value)
    // reject any nonzero previous_value when tampered.
    for kind in GROUP_D_EXTENSION_EARLIEST_KINDS {
        let mut ext = GovernanceState::new(genesis.validator_count);
        for (h, v) in [(1u64, 500u32), (2, 600), (3, 300)] {
            apply_governance_amendment_with_lifecycle_records(
                &mut ext,
                make_amendment(&format!("{kind}-ext-{h}"), kind, v),
                &format!("ext-batch-{h}"),
                h,
            );
        }
        verify_governance_amendment_activation_records(&genesis, &ext)
            .unwrap_or_else(|e| panic!("{kind} ext activation verify: {e}"));
        verify_governance_amendment_supersession_records(&genesis, &ext)
            .unwrap_or_else(|e| panic!("{kind} ext supersession verify: {e}"));

        let mut bad_ext = ext;
        bad_ext.amendment_supersession_records[0].previous_value = 500;
        bad_ext.amendment_supersession_records[0].supersession_record_id =
            governance_amendment_supersession_record_id(&bad_ext.amendment_supersession_records[0]);
        let err = verify_governance_amendment_supersession_records(&genesis, &bad_ext)
            .expect_err("nonzero previous_value must fail for extension kind");
        assert!(
            err.to_string().contains("previous value mismatch"),
            "{kind}: {err}"
        );
    }
}

#[test]
#[ignore = "opt-in fee sizing"]
fn empirical_fee_governance() {
    let h = SignedGovernanceHarness::new("fee-sizing", None);
    let path = h
        .build_signed_batch("fee", GROUP_A_KINDS[0], 500, 0)
        .unwrap();
    let batch = read_governance_action_batch_file(&path).unwrap();
    let registry = read_validator_registry_file(&h.data_dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let parent = (
        h.store.read_governance().unwrap(),
        h.store.read_ledger().unwrap(),
    );
    assert!(batch.root_approval.is_none());
    assert_eq!(batch.amendments.len(), 1);
    super::fee_measure::measure(
        "governance",
        serde_json::to_vec(&batch).unwrap().len(),
        0,
        |_| parent.clone(),
        |(gov, ledger)| {
            verify_governance_action_batch_id(&h.genesis, &batch).unwrap();
            crate::consensus_artifacts::verify_live_signed_governance_batch(
                &h.genesis, gov, &registry, &batch, 1,
            )
            .unwrap();
            let receipts = crate::execution_actions::execute_governance_batch(
                gov,
                Some(ledger),
                Some(&h.genesis),
                &batch,
                1,
            );
            assert_eq!(receipts.len(), 1);
            assert!(receipts[0].accepted, "{receipts:?}");
        },
        |state| serde_json::to_vec(state).unwrap().len(),
    );
}
