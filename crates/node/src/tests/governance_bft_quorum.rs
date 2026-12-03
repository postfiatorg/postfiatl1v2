//! Governance BFT quorum v1: every signed governance action needs a declared
//! quorum and signatures from at least the BFT quorum of the active
//! validators. The reviewer's cases (one validator scheduling or pulling an
//! activation height earlier, one validator rotating another validator's
//! registry key) and every plain amendment kind the code accepts.

use super::*;

struct C {
    root: PathBuf,
    dir: PathBuf,
    store: NodeStore,
    genesis: Genesis,
    validators: Vec<String>,
    keys: ValidatorKeyFile,
}

impl Drop for C {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn chain(label: &str, size: u32) -> C {
    let root = unique_test_dir(&format!("postfiat-gov-bft-{label}"));
    let dir = root.join("validator-0");
    init(InitOptions {
        data_dir: dir.clone(),
        chain_id: format!("gov-bft-{label}"),
        node_id: "validator-0".to_string(),
        validator_count: size,
    })
    .unwrap();
    initialized_chain(root, dir, size)
}

fn initialized_chain(root: PathBuf, dir: PathBuf, size: u32) -> C {
    let store = NodeStore::new(&dir);
    let genesis = store.read_genesis().unwrap();
    let validators = local_validator_ids(size).unwrap();
    let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE)).unwrap();
    C {
        root,
        dir,
        store,
        genesis,
        validators,
        keys,
    }
}

fn tip(c: &C) -> u64 {
    c.store.read_chain_tip().map(|t| t.height).unwrap_or(0)
}

/// Schedules the gate in governance state, as of `height`.
fn schedule_gate(c: &C, height: u64) {
    let mut governance = c.store.read_governance().unwrap();
    governance.amendments.push(gate_amendment(c, height));
    c.store.write_governance(&governance).unwrap();
}

fn gate_amendment(c: &C, height: u64) -> GovernanceAmendment {
    GovernanceAmendment {
        amendment_id: format!("gov-bft-gate-{height}"),
        chain_id: c.genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&c.genesis),
        protocol_version: c.genesis.protocol_version,
        instance_id: "test".to_string(),
        proposal_id: "test".to_string(),
        certificate_id: "test".to_string(),
        proposer: c.validators[0].clone(),
        validators: c.validators.clone(),
        quorum: c.validators.len(),
        support: c.validators.clone(),
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
        kind: postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT
            .to_string(),
        value: height as u32,
        activation_height: height,
        veto_until_height: 0,
        paused: false,
    }
}

/// An amendment of `kind`/`value` declared with `quorum`, signed by
/// `signers`, assembled into a governance batch file.
fn signed_amendment_batch(
    c: &C,
    kind: &str,
    value: u32,
    quorum: usize,
    signers: &[usize],
    tag: &str,
) -> io::Result<(PathBuf, u64)> {
    let amendment = postfiat_consensus_cobalt::ratify_governance_amendment_with_lifecycle(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig {
            validators: c.validators.clone(),
            quorum,
        },
        kind,
        value,
        signers.iter().map(|&i| c.validators[i].clone()).collect(),
        GovernanceAmendmentLifecycle {
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
        },
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let amendment_file = c.root.join(format!("{tag}.json"));
    atomic_write(&amendment_file, serde_json::to_vec(&amendment).unwrap()).unwrap();
    let slot = tip(c) + 1;
    let key_files = write_split_validator_key_files(&c.root, &c.keys);
    let mut auths = Vec::new();
    for &i in signers {
        let (v, k) = &key_files[i];
        let auth = c.root.join(format!("{tag}-{v}-auth.json"));
        sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
            data_dir: c.dir.clone(),
            amendment_file: amendment_file.clone(),
            validator: v.clone(),
            validator_key_file: k.clone(),
            proposal_slot: slot,
            expires_at_height: slot + 5,
            authorization_file: auth.clone(),
        })?;
        auths.push(auth);
    }
    let signed = c.root.join(format!("{tag}.signed.json"));
    assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
        data_dir: c.dir.clone(),
        amendment_file,
        authorization_files: auths,
        proposal_slot: slot,
        output_file: signed.clone(),
    })?;
    let batch_file = c.root.join(format!("{tag}.batch.json"));
    create_governance_batch(GovernanceBatchOptions {
        data_dir: c.dir.clone(),
        amendment_file: Some(signed),
        registry_update_file: None,
        batch_file: batch_file.clone(),
    })?;
    Ok((batch_file, slot))
}

fn verify(c: &C, batch: &GovernanceActionBatch, slot: u64, gate: bool) -> io::Result<()> {
    let mut governance = c.store.read_governance().unwrap();
    if gate {
        governance.amendments.push(gate_amendment(c, slot));
    }
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    crate::consensus_artifacts::verify_live_signed_governance_batch(
        &c.genesis,
        &governance,
        &registry,
        batch,
        slot,
    )
}

/// Every plain amendment kind the Cobalt validation accepts, in its order.
fn plain_kinds() -> Vec<&'static str> {
    vec![
        postfiat_types::GOVERNANCE_KIND_VALIDATOR_SET,
        postfiat_types::GOVERNANCE_KIND_CRYPTO_POLICY,
        postfiat_types::GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH,
        postfiat_types::GOVERNANCE_KIND_AUTHORITY_MODE,
        postfiat_types::GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT,
        postfiat_types::SOLANA_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
        postfiat_types::PQ_REHEARSAL_V1,
        postfiat_types::GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS,
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ORCHARD_POOL_PAUSE,
        postfiat_types::GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE,
    ]
}

/// The list above is the whole plain-kind match in the Cobalt validation:
/// adding a kind there without adding it here fails this test.
#[test]
fn governance_bft_kind_list_matches_the_cobalt_whitelist() {
    let source = include_str!("../../../consensus_cobalt/src/internal_validation.rs");
    let start = source
        .rfind("    match kind {\n        GOVERNANCE_KIND_VALIDATOR_SET")
        .unwrap();
    let end = start + source[start..].find("=> Ok(()),").unwrap();
    let arms = source[start..end].matches("GOVERNANCE_KIND_").count()
        + source[start..end]
            .matches("SOLANA_ACTIVATION_HEIGHT")
            .count()
        + source[start..end].matches("PQ_REHEARSAL_V1").count();
    assert_eq!(arms, plain_kinds().len());
}

/// For every plain kind: without the rule a quorum of 4 of 6 passes the
/// signature check (today's behaviour, kept for replay); with it 4 of 6 is
/// refused and 5 of 6 is not refused for quorum; a duplicate signer and a
/// signer outside the active set are refused either way.
#[test]
fn governance_bft_every_plain_kind_needs_the_bft_quorum() {
    let c = chain("kinds", 6);
    let mut rows = Vec::new();
    for kind in plain_kinds() {
        let tag = kind.replace([':', '/'], "-");
        let mut built = None;
        // A `validator_set` value above the registry's six records is
        // refused before its signatures are read.
        let values: &[u32] = if kind == postfiat_types::GOVERNANCE_KIND_VALIDATOR_SET {
            &[6]
        } else {
            &[1_000, 1, 2, 0, 3]
        };
        for &value in values {
            if let Ok(four) = signed_amendment_batch(
                &c,
                kind,
                value,
                4,
                &[0, 1, 2, 3],
                &format!("{tag}-q4-{value}"),
            ) {
                let five = signed_amendment_batch(
                    &c,
                    kind,
                    value,
                    5,
                    &[0, 1, 2, 3, 4],
                    &format!("{tag}-q5-{value}"),
                )
                .expect("same value at quorum 5");
                built = Some((value, four, five));
                break;
            }
        }
        let Some((value, (four_file, slot), (five_file, _))) = built else {
            // `authority_mode` cannot be built as a signed label amendment at
            // all (`ratify` refuses it whatever the quorum).
            let reason =
                signed_amendment_batch(&c, kind, 1, 5, &[0, 1, 2, 3, 4], &format!("{tag}-why"))
                    .unwrap_err();
            assert_eq!(
                kind,
                postfiat_types::GOVERNANCE_KIND_AUTHORITY_MODE,
                "{kind}: {reason}"
            );
            rows.push(format!(
                "{kind}: not buildable as a signed amendment ({reason})"
            ));
            continue;
        };
        let four = read_governance_action_batch_file(&four_file).unwrap();
        let five = read_governance_action_batch_file(&five_file).unwrap();
        let old_four = verify(&c, &four, slot, false);
        let new_four = verify(&c, &four, slot, true).expect_err("4 of 6 refused with the rule");
        let new_five = verify(&c, &five, slot, true);
        if let Err(error) = &new_five {
            assert!(
                !error.to_string().contains("governance_bft_quorum_v1"),
                "{kind}: 5 of 6 refused for quorum: {error}"
            );
        }
        // A kind with its own stricter rule may refuse 4 of 6 for that reason.
        let own_rule = old_four.is_err();
        if !own_rule {
            assert!(
                new_four.to_string().contains("governance_bft_quorum_v1"),
                "{kind}: {new_four}"
            );
        }
        // Duplicate signer: the fifth authorization replaced by the fourth.
        let mut duplicate = five.clone();
        let auths = &mut duplicate.amendments[0].signed_authorizations;
        auths[4] = auths[3].clone();
        assert!(
            verify(&c, &duplicate, slot, true).is_err(),
            "{kind}: duplicate signer"
        );
        // Non-member: the fifth authorization claims validator-9.
        let mut outsider = five.clone();
        let amendment = &mut outsider.amendments[0];
        amendment.signed_authorizations[4].validator = "validator-9".to_string();
        amendment.support[4] = "validator-9".to_string();
        assert!(
            verify(&c, &outsider, slot, true).is_err(),
            "{kind}: non-member signer"
        );
        rows.push(format!(
            "{kind} value {value}: without rule 4/6 {}; with rule 4/6 refused, 5/6 {}",
            if own_rule {
                "refused by its own rule"
            } else {
                "passes"
            },
            match &new_five {
                Ok(()) => "passes".to_string(),
                Err(error) => format!(
                    "refused for another reason ({})",
                    error.to_string().chars().take(60).collect::<String>()
                ),
            }
        ));
    }
    for row in &rows {
        eprintln!("gov-bft | {row}");
    }
    assert_eq!(rows.len(), plain_kinds().len());
}

/// Reviewer's case: one validator, as proposer, schedules an activation
/// height, another pulls it earlier, another schedules asset_gate_v1. All
/// three apply today; with the rule each is refused on the apply path and the
/// voter's rebuild.
#[test]
fn governance_bft_one_validator_cannot_schedule_or_pull_activation_heights() {
    let without = chain("gate-old", 6);
    let kind = postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT;
    for (signer, value, tag) in [(3usize, 500u32, "a"), (4, 3, "b")] {
        let (batch, _) = signed_amendment_batch(&without, kind, value, 1, &[signer], tag).unwrap();
        let receipts = apply_governance_batch(ApplyBatchOptions {
            data_dir: without.dir.clone(),
            batch_file: batch,
            certificate_file: None,
        })
        .unwrap();
        assert!(receipts[0].accepted, "{receipts:?}");
    }
    assert_eq!(
        without
            .store
            .read_governance()
            .unwrap()
            .fastpay_fee_v1_activation_height(),
        Some(3)
    );
    eprintln!("gov-bft | without the rule: validator-3 alone scheduled 500, validator-4 alone pulled it to 3");

    let with = chain("gate-new", 6);
    // Built before the rule is scheduled: once it is, the assembler itself
    // refuses (checked below), so these batches reach the voter and apply
    // paths only as a dishonest proposer would bring them.
    let built: Vec<_> = [
        (3usize, kind, 500u32, "a"),
        (
            2,
            postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
            9,
            "c",
        ),
    ]
    .into_iter()
    .map(|(signer, kind, value, tag)| {
        let (batch, _) = signed_amendment_batch(&with, kind, value, 1, &[signer], tag).unwrap();
        (signer, kind, batch)
    })
    .collect();
    schedule_gate(&with, 1);
    let assembler = signed_amendment_batch(&with, kind, 500, 1, &[3], "after").unwrap_err();
    assert!(
        assembler.to_string().contains("governance_bft_quorum_v1"),
        "{assembler}"
    );
    for (signer, kind, batch) in built {
        let voter = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
            &with.store,
            "governance",
            &batch,
            None,
            None,
        );
        let voter_error = voter.expect_err("voter refuses");
        assert!(
            voter_error.to_string().contains("governance_bft_quorum_v1"),
            "{voter_error}"
        );
        let applied = apply_governance_batch(ApplyBatchOptions {
            data_dir: with.dir.clone(),
            batch_file: batch,
            certificate_file: None,
        })
        .expect_err("apply refuses");
        assert!(
            applied.to_string().contains("governance_bft_quorum_v1"),
            "{applied}"
        );
        eprintln!("gov-bft | with the rule: validator-{signer} alone, {kind}: {applied}");
    }
    let (batch, _) = signed_amendment_batch(&with, kind, 500, 5, &[0, 1, 2, 3, 4], "bft").unwrap();
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: with.dir.clone(),
        batch_file: batch,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
}

/// Reviewer's case: validator-0 alone rotates validator-3's registry key to a
/// key it generated. Applies today; refused with the rule; the same rotation
/// signed by 5 of the 6 validators before the change applies.
#[test]
fn governance_bft_one_validator_cannot_rotate_another_validators_key() {
    for (label, gate, signers) in [
        ("regrot-old", false, vec![0usize]),
        ("regrot-new", true, vec![0usize]),
        ("regrot-bft", true, vec![0usize, 1, 2, 4, 5]),
    ] {
        let c = chain(label, 6);
        let registry_path = c.dir.join(VALIDATOR_REGISTRY_FILE);
        let registry = read_validator_registry_file(&registry_path).unwrap();
        let attacker_key = ml_dsa_65_keygen_from_seed(&[222; 32]);
        let mut rotated = registry.clone();
        let record = rotated
            .validators
            .iter_mut()
            .find(|r| r.node_id == "validator-3")
            .unwrap();
        let previous = ValidatorRegistryEntry {
            node_id: record.node_id.clone(),
            algorithm_id: record.algorithm_id.clone(),
            public_key_hex: record.public_key_hex.clone(),
            active: true,
        };
        record.public_key_hex = bytes_to_hex(&attacker_key.public_key);
        let new = ValidatorRegistryEntry {
            public_key_hex: record.public_key_hex.clone(),
            ..previous.clone()
        };
        let slot = tip(&c) + 1;
        let request = ValidatorRegistryUpdateRequest {
            activation_height: slot,
            previous_registry_root: validator_registry_root(&registry, &c.validators).unwrap(),
            new_registry_root: validator_registry_root(&rotated, &c.validators).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: c.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-3".to_string(),
            previous_record: Some(previous),
            new_record: Some(new),
        };
        let update = certify_validator_registry_update(
            &cobalt_domain(&c.genesis),
            &EssentialSubsetConfig {
                validators: c.validators.clone(),
                quorum: signers.len(),
            },
            request,
            signers.iter().map(|&i| c.validators[i].clone()).collect(),
        )
        .unwrap();
        let update_file = c.root.join("update.json");
        write_validator_registry_update_file(&update_file, &update).unwrap();
        let key_files = write_split_validator_key_files(&c.root, &c.keys);
        let mut auths = Vec::new();
        for &i in &signers {
            let auth = c.root.join(format!("update-auth-{i}.json"));
            sign_validator_registry_update_authorization(
                ValidatorRegistryAuthorizationSignOptions {
                    data_dir: c.dir.clone(),
                    update_file: update_file.clone(),
                    validator: key_files[i].0.clone(),
                    validator_key_file: key_files[i].1.clone(),
                    proposal_slot: slot,
                    expires_at_height: slot + 5,
                    authorization_file: auth.clone(),
                },
            )
            .unwrap();
            auths.push(auth);
        }
        let signed = c.root.join("update.signed.json");
        let assembled =
            assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
                data_dir: c.dir.clone(),
                update_file,
                authorization_files: auths,
                proposal_slot: slot,
                output_file: signed.clone(),
            });
        assembled.unwrap();
        // The rule is scheduled after assembly, so a minority batch reaches
        // the apply path as a dishonest proposer would bring it.
        if gate {
            schedule_gate(&c, 1);
        }
        let batch_file = c.root.join("regrot.batch.json");
        create_governance_batch(GovernanceBatchOptions {
            data_dir: c.dir.clone(),
            amendment_file: None,
            registry_update_file: Some(signed),
            batch_file: batch_file.clone(),
        })
        .unwrap();
        let applied = apply_governance_batch(ApplyBatchOptions {
            data_dir: c.dir.clone(),
            batch_file,
            certificate_file: None,
        });
        let now = read_validator_registry_file(&registry_path)
            .unwrap()
            .validators
            .into_iter()
            .find(|r| r.node_id == "validator-3")
            .unwrap()
            .public_key_hex;
        let taken = now == bytes_to_hex(&attacker_key.public_key);
        eprintln!(
            "gov-bft | {label}: signers {signers:?}: {:?}; validator-3 key replaced: {taken}",
            applied
                .as_ref()
                .map(|r| r.iter().map(|x| x.code.clone()).collect::<Vec<_>>())
        );
        match label {
            "regrot-new" => {
                let error = applied.unwrap_err();
                assert!(
                    error.to_string().contains("governance_bft_quorum_v1"),
                    "{error}"
                );
                assert!(!taken);
            }
            _ => {
                assert!(applied.unwrap().iter().all(|r| r.accepted));
                assert!(taken);
            }
        }
    }
}

/// Unsigned governance-agent dry-run records are refused once the rule is on.
#[test]
fn governance_bft_refuses_unsigned_dry_run_records() {
    let c = chain("dry-run", 4);
    let (file, slot) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        1_000,
        3,
        &[0, 1, 2],
        "base",
    )
    .unwrap();
    let mut batch = read_governance_action_batch_file(&file).unwrap();
    batch.amendments.clear();
    let text = String::new;
    batch
        .governance_agent_dry_runs
        .push(GovernanceAgentDryRunAmendment {
            schema: GOVERNANCE_AGENT_DRY_RUN_AMENDMENT_SCHEMA.to_string(),
            dry_run_id: text(),
            chain_id: c.genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&c.genesis),
            protocol_version: c.genesis.protocol_version,
            action_mode: GOVERNANCE_AGENT_ACTION_MODE_DRY_RUN_VALIDATE.to_string(),
            expected_previous_dry_run_id: text(),
            bundle_hash: text(),
            architecture_statement_hash: text(),
            objective_statement_hash: text(),
            ruleset_source_bundle_hash: text(),
            ruleset_hash: text(),
            compiled_policy_ruleset_hash: text(),
            compiled_policy_hash: text(),
            replay_bundle_root: text(),
            replay_bundle_uri: text(),
            report_root: text(),
            report_uri: text(),
            validator_registry_root_before: text(),
            validator_registry_root_after: text(),
            registry_mutation_count: 0,
        });
    let error = verify(&c, &batch, slot, true).unwrap_err();
    assert!(
        error.to_string().contains("dry-run records are refused"),
        "{error}"
    );
}

/// The genesis option turns the rule on from the first block.
#[test]
fn governance_bft_genesis_option_and_earliest_height() {
    let mut genesis = Genesis::new_with_validator_count("gov-bft-genesis", 4);
    let mut governance = GovernanceState::new(4);
    assert!(!postfiat_types::governance_bft_quorum_v1_active(
        &genesis,
        &governance,
        1
    ));
    genesis.governance_bft_quorum_v1_activation_height = Some(1);
    assert!(postfiat_types::governance_bft_quorum_v1_active(
        &genesis,
        &governance,
        1
    ));
    // The genesis bytes change only when the option is set.
    let plain = Genesis::new_with_validator_count("gov-bft-genesis", 4);
    assert!(!plain
        .to_json()
        .unwrap()
        .contains("governance_bft_quorum_v1"));
    // Earliest of genesis and governance wins.
    genesis.governance_bft_quorum_v1_activation_height = Some(50);
    let c = chain("earliest", 4);
    governance.amendments.push(gate_amendment(&c, 30));
    assert_eq!(
        postfiat_types::governance_bft_quorum_v1_activation_height(&genesis, &governance),
        Some(30)
    );
}

/// Part 3 of the review: a signer's input lock is on the object version, not
/// on the committee root. A lock taken under one root refuses a different
/// order on the same input version under another root; the same order is
/// still accepted (idempotent), and a different input is unaffected.
#[test]
fn owned_input_locks_hold_across_registry_roots() {
    let root = unique_test_dir("postfiat-owned-locks-cross-root");
    std::fs::create_dir_all(&root).unwrap();
    let input = postfiat_types::OwnedObjectRef {
        id: "aa".repeat(32),
        version: 7,
    };
    let other = postfiat_types::OwnedObjectRef {
        id: "bb".repeat(32),
        version: 7,
    };
    let epoch_one = "11".repeat(48);
    let epoch_two = "22".repeat(48);
    reserve_owned_input_locks(
        &root,
        std::slice::from_ref(&input),
        &epoch_one,
        "order-a",
        "owned_sign_v3",
    )
    .unwrap();
    let conflict = reserve_owned_input_locks(
        &root,
        std::slice::from_ref(&input),
        &epoch_two,
        "order-b",
        "owned_sign_v3",
    )
    .unwrap_err();
    assert!(
        conflict.to_string().contains("equivocation refused"),
        "{conflict}"
    );
    reserve_owned_input_locks(
        &root,
        std::slice::from_ref(&input),
        &epoch_two,
        "order-a",
        "owned_sign_v3",
    )
    .unwrap();
    reserve_owned_input_locks(
        &root,
        std::slice::from_ref(&other),
        &epoch_two,
        "order-b",
        "owned_sign_v3",
    )
    .unwrap();
    // The next version of the same object is a different lock.
    let next = postfiat_types::OwnedObjectRef {
        id: input.id.clone(),
        version: 8,
    };
    reserve_owned_input_locks(
        &root,
        std::slice::from_ref(&next),
        &epoch_two,
        "order-c",
        "owned_sign_v3",
    )
    .unwrap();
    // Version 7 must not match version 70.
    let seventy = postfiat_types::OwnedObjectRef {
        id: input.id.clone(),
        version: 70,
    };
    reserve_owned_input_locks(
        &root,
        std::slice::from_ref(&seventy),
        &epoch_one,
        "order-d",
        "owned_sign_v3",
    )
    .unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

/// The drafting tools ask for every declared validator before the gate and
/// for the BFT quorum once the gate is active at the next block, so the
/// gate's own first activation on a running chain is unanimous.
#[test]
fn governance_bft_ratify_tools_draft_at_the_bft_quorum_after_the_gate() {
    let c = chain("ratify-draft", 6);
    let draft = |label: &str| {
        ratify_governance(RatifyGovernanceOptions {
            data_dir: c.dir.clone(),
            validators: c.validators.clone(),
            support: c.validators.clone(),
            kind: postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT.to_string(),
            value: 500,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            amendment_file: c.root.join(format!("{label}.amendment.json")),
        })
        .unwrap()
    };
    let gate_draft = ratify_governance(RatifyGovernanceOptions {
        data_dir: c.dir.clone(),
        validators: c.validators.clone(),
        support: c.validators.clone(),
        kind: postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT
            .to_string(),
        value: 10,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: c.root.join("gate.amendment.json"),
    })
    .unwrap();
    assert_eq!(gate_draft.quorum, 6, "the gate itself is drafted unanimous");
    assert_eq!(draft("before").quorum, 6);
    let next = tip(&c) + 1;
    // Scheduled for a later block: not active at the next block yet.
    schedule_gate(&c, next + 1);
    assert_eq!(draft("scheduled").quorum, 6);
    schedule_gate(&c, next);
    assert_eq!(draft("active").quorum, 5, "⌊2·6/3⌋ + 1");
    let set = ratify_validator_set(RatifyValidatorSetOptions {
        data_dir: c.dir.clone(),
        validators: c.validators.clone(),
        support: c.validators[..5].to_vec(),
        validator_count: 6,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: c.root.join("set.amendment.json"),
    })
    .unwrap();
    assert_eq!(set.quorum, 5);
}

/// After `governance_bft_quorum_v1` activates, kinds with stricter thresholds
/// keep them when drafted: first-release Solana exit decisions stay unanimous,
/// `PQ_EXIT_FREEZE_UNTIL_V1` keeps `pq_exit_freeze_quorum`, and registering
/// the Solana exit route descriptor stays unanimous while other route profiles
/// draft at the BFT quorum.
#[test]
fn governance_bft_drafting_preserves_stricter_kind_quorums_after_gate() {
    let c = chain("stricter-draft", 6);
    schedule_gate(&c, tip(&c) + 1);

    // 1. First-release Solana exit decisions (`!second`) stay unanimous.
    postfiat_types::solana_exit::set_first_release_for_tests(Some(1));
    postfiat_types::solana_exit::set_second_release_for_tests(None);
    for (label, kind) in [
        ("solana-open", postfiat_types::solana_exit::OPEN),
        ("solana-close", postfiat_types::solana_exit::CLOSE),
    ] {
        let draft = ratify_governance(RatifyGovernanceOptions {
            data_dir: c.dir.clone(),
            validators: c.validators.clone(),
            support: c.validators.clone(),
            kind: kind.to_string(),
            value: 1,
            activation_height: 1,
            veto_until_height: 0,
            paused: false,
            amendment_file: c.root.join(format!("{label}.amendment.json")),
        })
        .unwrap();
        assert_eq!(draft.quorum, 6, "{label} must stay unanimous");
    }
    postfiat_types::solana_exit::set_first_release_for_tests(None);
    postfiat_types::solana_exit::use_second_release_table_for_tests();

    // 2. Emergency PQ exit freeze keeps its elevated supermajority.
    let root = unique_test_dir("postfiat-gov-bft-pq-draft");
    let dir = root.join("validator-0");
    super::pq_payment_activation::rehearsal_genesis(&dir);
    let pq = initialized_chain(root, dir, 6);
    schedule_gate(&pq, tip(&pq) + 1);
    let freeze = ratify_governance(RatifyGovernanceOptions {
        data_dir: pq.dir.clone(),
        validators: pq.validators.clone(),
        support: pq.validators.clone(),
        kind: postfiat_types::PQ_EXIT_FREEZE_UNTIL_V1.to_string(),
        value: 100,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: pq.root.join("pq-freeze.amendment.json"),
    })
    .unwrap();
    assert_eq!(
        freeze.quorum,
        postfiat_types::pq_exit_freeze_quorum(pq.validators.len())
    );
    assert_eq!(freeze.quorum, 6);

    // 3. Vault bridge route profile registration: the Solana exit descriptor
    // stays unanimous, while other route profiles draft at the BFT quorum.
    let solana_profile = postfiat_types::solana_exit::descriptor();
    let solana_profile_file = c.root.join("solana-exit-profile.json");
    std::fs::write(
        &solana_profile_file,
        serde_json::to_vec_pretty(&solana_profile).unwrap(),
    )
    .unwrap();
    let solana_batch =
        create_vault_bridge_route_profile_governance(VaultBridgeRouteProfileGovernanceOptions {
            data_dir: c.dir.clone(),
            profile_file: solana_profile_file,
            tier4_finality_bootstrap_file: None,
            validators: c.validators.clone(),
            support: c.validators.clone(),
            veto_until_height: 0,
            amendment_file: c.root.join("solana-profile.amendment.json"),
            batch_file: c.root.join("solana-profile.batch.json"),
        })
        .unwrap();
    assert_eq!(
        solana_batch.vault_bridge_route_profile_activations[0]
            .amendment
            .quorum,
        6
    );

    let mut other_profile = solana_profile;
    other_profile.route_epoch += 1;
    let other_profile_file = c.root.join("other-route-profile.json");
    std::fs::write(
        &other_profile_file,
        serde_json::to_vec_pretty(&other_profile).unwrap(),
    )
    .unwrap();
    let other_batch =
        create_vault_bridge_route_profile_governance(VaultBridgeRouteProfileGovernanceOptions {
            data_dir: c.dir.clone(),
            profile_file: other_profile_file,
            tier4_finality_bootstrap_file: None,
            validators: c.validators.clone(),
            support: c.validators[..5].to_vec(),
            veto_until_height: 0,
            amendment_file: c.root.join("other-profile.amendment.json"),
            batch_file: c.root.join("other-profile.batch.json"),
        })
        .unwrap();
    assert_eq!(
        other_batch.vault_bridge_route_profile_activations[0]
            .amendment
            .quorum,
        5
    );
}

/// Genesis rejects `governance_bft_quorum_v1_activation_height: Some(0)`, and
/// `init_from_genesis_file` with `"governance_bft_quorum_v1_activation_height": 1`
/// refuses a 1-of-6 governance batch at block 1 while accepting a 5-of-6 batch.
#[test]
fn governance_bft_init_from_genesis_file_enforces_gate_at_block_one() {
    let root = unique_test_dir("postfiat-gov-bft-genesis-file");
    std::fs::create_dir_all(&root).unwrap();

    // `Some(0)` is rejected by `Genesis::validate()` and by `init_from_genesis_file`.
    let mut zero_genesis = Genesis::new_with_validator_count("gov-bft-zero", 6);
    zero_genesis.governance_bft_quorum_v1_activation_height = Some(0);
    let validate_err = zero_genesis.validate().unwrap_err();
    assert!(
        validate_err.contains("governance_bft_quorum_v1_activation_height must be positive"),
        "{validate_err}"
    );
    let zero_file = root.join("genesis-zero.json");
    std::fs::write(&zero_file, zero_genesis.to_json().unwrap()).unwrap();
    let zero_dir = root.join("zero-node");
    let init_err = init_from_genesis_file(InitFromGenesisFileOptions {
        data_dir: zero_dir.clone(),
        node_id: "validator-0".to_string(),
        genesis_file: zero_file,
    })
    .unwrap_err();
    assert!(
        init_err
            .to_string()
            .contains("governance_bft_quorum_v1_activation_height must be positive"),
        "{init_err}"
    );
    assert!(!zero_dir.exists());

    // `"governance_bft_quorum_v1_activation_height": 1` activates at block 1.
    let mut genesis = Genesis::new_with_validator_count("gov-bft-genesis-one", 6);
    genesis.governance_bft_quorum_v1_activation_height = Some(1);
    let genesis_json = genesis.to_json().unwrap();
    assert!(
        genesis_json.contains("\"governance_bft_quorum_v1_activation_height\": 1")
            || genesis_json.contains("\"governance_bft_quorum_v1_activation_height\":1"),
        "{genesis_json}"
    );
    let genesis_file = root.join("genesis-one.json");
    std::fs::write(&genesis_file, genesis_json).unwrap();
    let dir = root.join("validator-0");
    init_from_genesis_file(InitFromGenesisFileOptions {
        data_dir: dir.clone(),
        node_id: "validator-0".to_string(),
        genesis_file,
    })
    .unwrap();

    let store = NodeStore::new(&dir);
    let loaded_genesis = store.read_genesis().unwrap();
    assert_eq!(
        loaded_genesis.governance_bft_quorum_v1_activation_height,
        Some(1)
    );
    let validators = local_validator_ids(6).unwrap();
    let keys = read_validator_key_file(&dir.join(VALIDATOR_KEYS_FILE)).unwrap();
    let key_files = write_split_validator_key_files(&root, &keys);
    let kind = postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT;

    let mut one_amendment = postfiat_consensus_cobalt::ratify_governance_amendment_with_lifecycle(
        &cobalt_domain(&loaded_genesis),
        &EssentialSubsetConfig {
            validators: validators.clone(),
            quorum: 1,
        },
        kind,
        500,
        vec![validators[0].clone()],
        GovernanceAmendmentLifecycle {
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
        },
    )
    .unwrap();
    let one_amendment_file = root.join("one.amendment.json");
    atomic_write(
        &one_amendment_file,
        serde_json::to_vec(&one_amendment).unwrap(),
    )
    .unwrap();
    let one_auth_file = root.join("one-v0.auth.json");
    let one_auth = sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
        data_dir: dir.clone(),
        amendment_file: one_amendment_file.clone(),
        validator: key_files[0].0.clone(),
        validator_key_file: key_files[0].1.clone(),
        proposal_slot: 1,
        expires_at_height: 6,
        authorization_file: one_auth_file.clone(),
    })
    .unwrap();
    let assemble_err = assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
        data_dir: dir.clone(),
        amendment_file: one_amendment_file,
        authorization_files: vec![one_auth_file],
        proposal_slot: 1,
        output_file: root.join("one.signed.json"),
    })
    .unwrap_err();
    assert!(
        assemble_err.to_string().contains("governance_bft_quorum_v1"),
        "{assemble_err}"
    );

    // Even if a dishonest proposer bypasses assembly, block 1 refuses 1-of-6.
    one_amendment.signed_authorizations = vec![one_auth];
    let one_batch =
        build_governance_action_batch(&loaded_genesis, vec![one_amendment], Vec::new()).unwrap();
    let one_batch_file = root.join("one.batch.json");
    write_governance_action_batch_file(&one_batch_file, &one_batch).unwrap();
    let apply_err = apply_governance_batch(ApplyBatchOptions {
        data_dir: dir.clone(),
        batch_file: one_batch_file,
        certificate_file: None,
    })
    .unwrap_err();
    assert!(
        apply_err.to_string().contains("governance_bft_quorum_v1"),
        "{apply_err}"
    );

    // A 5-of-6 governance batch applies at block 1.
    let c = C {
        root: root.clone(),
        dir: dir.clone(),
        store,
        genesis: loaded_genesis,
        validators,
        keys,
    };
    let (five_batch_file, _) =
        signed_amendment_batch(&c, kind, 500, 5, &[0, 1, 2, 3, 4], "five").unwrap();
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file: five_batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
}

/// FastPay signing eligibility, holding, and committee preparation follow the
/// governed active validator set across `remove` of `validator-5` and `admit`
/// of `validator-6`, including immediately at each boundary block before the
/// next block commits.
#[test]
fn fastpay_signing_and_committee_prepare_follow_governed_membership() {
    let c = chain("fastpay-membership", 6);
    let registry_path = c.dir.join(VALIDATOR_REGISTRY_FILE);
    let genesis_registry = read_validator_registry_file(&registry_path).unwrap();
    let genesis_keys: Vec<(String, String)> = genesis_registry
        .validators
        .iter()
        .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
        .collect();
    let epoch1 = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
        c.genesis.chain_id.clone(),
        genesis_hash(&c.genesis),
        c.genesis.protocol_version,
        1,
        11,
        10_000,
        genesis_keys,
    )
    .unwrap();
    let key_files = write_split_validator_key_files(&c.root, &c.keys);

    // Block 1: remove validator-5 (activation_height = 1).
    let v5_record = genesis_registry
        .validators
        .iter()
        .find(|r| r.node_id == "validator-5")
        .unwrap();
    let v5_previous = ValidatorRegistryEntry {
        node_id: v5_record.node_id.clone(),
        algorithm_id: v5_record.algorithm_id.clone(),
        public_key_hex: v5_record.public_key_hex.clone(),
        active: true,
    };
    let mut after_remove = genesis_registry.clone();
    after_remove
        .validators
        .retain(|r| r.node_id != "validator-5");
    let after_remove_ids: Vec<String> = (0..5).map(|i| format!("validator-{i}")).collect();
    let remove_update = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig::all_of(c.validators.clone()),
        ValidatorRegistryUpdateRequest {
            activation_height: 1,
            previous_registry_root: validator_registry_root(&genesis_registry, &c.validators)
                .unwrap(),
            new_registry_root: validator_registry_root(&after_remove, &after_remove_ids).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: after_remove_ids.clone(),
            operation: VALIDATOR_REGISTRY_OP_REMOVE.to_string(),
            subject_node_id: "validator-5".to_string(),
            previous_record: Some(v5_previous),
            new_record: None,
        },
        c.validators.clone(),
    )
    .unwrap();
    let remove_update_file = c.root.join("remove-v5.update.json");
    write_validator_registry_update_file(&remove_update_file, &remove_update).unwrap();
    let remove_auths: Vec<PathBuf> = (0..6)
        .map(|i| {
            let auth = c.root.join(format!("remove-v5-auth-{i}.json"));
            sign_validator_registry_update_authorization(
                ValidatorRegistryAuthorizationSignOptions {
                    data_dir: c.dir.clone(),
                    update_file: remove_update_file.clone(),
                    validator: key_files[i].0.clone(),
                    validator_key_file: key_files[i].1.clone(),
                    proposal_slot: 1,
                    expires_at_height: 6,
                    authorization_file: auth.clone(),
                },
            )
            .unwrap();
            auth
        })
        .collect();
    let remove_signed = c.root.join("remove-v5.signed.json");
    assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
        data_dir: c.dir.clone(),
        update_file: remove_update_file,
        authorization_files: remove_auths,
        proposal_slot: 1,
        output_file: remove_signed.clone(),
    })
    .unwrap();
    let remove_batch = c.root.join("remove-v5.batch.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: c.dir.clone(),
        amendment_file: None,
        registry_update_file: Some(remove_signed),
        batch_file: remove_batch.clone(),
    })
    .unwrap();
    let remove_receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file: remove_batch,
        certificate_file: None,
    })
    .unwrap();
    assert!(remove_receipts.iter().all(|r| r.accepted));

    // Immediately after block 1 commit (validator_registry.json dropped validator-5
    // while governance.active_validators still retains it until block 2):
    assert!(
        verify_blocks(NodeOptions {
            data_dir: c.dir.clone(),
        })
        .expect("verify_blocks right after remove")
        .verified
    );
    assert!(
        crate::fastpay_recovery_node::fastpay_local_signer_eligible(&c.dir, &epoch1, "validator-5")
            .is_err(),
        "removed validator-5 must fail closed"
    );
    assert!(
        crate::fastpay_recovery_node::local_fastpay_signer_public_key(
            &c.dir,
            &epoch1,
            "validator-5"
        )
        .is_err(),
        "removed validator-5 must not sign"
    );
    assert!(
        crate::fastpay_recovery_node::fastpay_local_signer_eligible(&c.dir, &epoch1, "validator-0")
            .unwrap()
    );

    // Block 2: admit validator-6 (signed by the 5 active validators at slot 2).
    let v6_key = ml_dsa_65_keygen_from_seed(&[66; 32]);
    let v6_entry = ValidatorRegistryEntry {
        node_id: "validator-6".to_string(),
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: bytes_to_hex(&v6_key.public_key),
        active: true,
    };
    let mut after_admit = after_remove.clone();
    after_admit
        .validators
        .push(validator_registry_record_from_entry(&v6_entry));
    sort_validator_registry_records(&mut after_admit.validators);
    let mut after_admit_ids = after_remove_ids.clone();
    after_admit_ids.push("validator-6".to_string());
    after_admit_ids.sort();
    let admit_update = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig::all_of(after_remove_ids.clone()),
        ValidatorRegistryUpdateRequest {
            activation_height: 2,
            previous_registry_root: validator_registry_root(&after_remove, &after_remove_ids)
                .unwrap(),
            new_registry_root: validator_registry_root(&after_admit, &after_admit_ids).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: after_remove_ids.clone(),
            new_validators: after_admit_ids.clone(),
            operation: VALIDATOR_REGISTRY_OP_ADMIT.to_string(),
            subject_node_id: "validator-6".to_string(),
            previous_record: None,
            new_record: Some(v6_entry.clone()),
        },
        after_remove_ids.clone(),
    )
    .unwrap();
    let admit_update_file = c.root.join("admit-v6.update.json");
    write_validator_registry_update_file(&admit_update_file, &admit_update).unwrap();
    let admit_auths: Vec<PathBuf> = (0..5)
        .map(|i| {
            let auth = c.root.join(format!("admit-v6-auth-{i}.json"));
            sign_validator_registry_update_authorization(
                ValidatorRegistryAuthorizationSignOptions {
                    data_dir: c.dir.clone(),
                    update_file: admit_update_file.clone(),
                    validator: key_files[i].0.clone(),
                    validator_key_file: key_files[i].1.clone(),
                    proposal_slot: 2,
                    expires_at_height: 8,
                    authorization_file: auth.clone(),
                },
            )
            .unwrap();
            auth
        })
        .collect();
    let admit_signed = c.root.join("admit-v6.signed.json");
    assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
        data_dir: c.dir.clone(),
        update_file: admit_update_file,
        authorization_files: admit_auths,
        proposal_slot: 2,
        output_file: admit_signed.clone(),
    })
    .unwrap();
    let admit_batch = c.root.join("admit-v6.batch.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: c.dir.clone(),
        amendment_file: None,
        registry_update_file: Some(admit_signed),
        batch_file: admit_batch.clone(),
    })
    .unwrap();
    let admit_receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file: admit_batch,
        certificate_file: None,
    })
    .unwrap();
    assert!(admit_receipts.iter().all(|r| r.accepted));
    assert!(
        verify_blocks(NodeOptions {
            data_dir: c.dir.clone(),
        })
        .expect("verify_blocks right after admit")
        .verified
    );

    // Against epoch-1 (validator-0..5): admitted validator-6 is an eligible
    // holder (false), not unknown and not a signer; removed validator-5 fails closed.
    assert!(
        !crate::fastpay_recovery_node::fastpay_local_signer_eligible(&c.dir, &epoch1, "validator-6")
            .unwrap()
    );
    assert!(
        crate::fastpay_recovery_node::local_fastpay_signer_public_key(
            &c.dir,
            &epoch1,
            "validator-6"
        )
        .is_err()
    );
    assert!(
        crate::fastpay_recovery_node::fastpay_local_signer_eligible(&c.dir, &epoch1, "validator-5")
            .is_err()
    );
    assert!(
        crate::fastpay_recovery_node::fastpay_local_signer_eligible(&c.dir, &epoch1, "validator-0")
            .unwrap()
    );

    // Install epoch-1 FastPay recovery state and prepare epoch-2 over the
    // governed active set (validator-0..4 + validator-6).
    let mut ledger = c.store.read_ledger().unwrap();
    ledger.fastpay_recovery_policy = Some(postfiat_types::FastPayRecoveryPolicyV1 {
        schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.to_string(),
        activation_height: 11,
        max_validity_blocks: 100,
        max_recovery_blocks: 100,
    });
    ledger.fastpay_recovery_committees.push(epoch1);
    c.store.write_ledger(&ledger).unwrap();

    let prepared = fastpay_committee_prepare(FastPayCommitteePrepareOptions {
        data_dir: c.dir.clone(),
        registry_file: None,
        valid_from_height: None,
        new_orders_through_height: None,
        verify_batch_file: None,
        proposal_slot: None,
        min_window_blocks: None,
        commitment_version: None,
    })
    .unwrap();
    assert_eq!(prepared["record"]["quorum"], 5);
    let epoch2: postfiat_types::FastPayRecoveryCommitteeV1 =
        serde_json::from_value(prepared["record"].clone()).unwrap();
    let expected_epoch2_keys: Vec<(String, String)> = after_admit
        .validators
        .iter()
        .map(|record| (record.node_id.clone(), record.public_key_hex.clone()))
        .collect();
    assert_eq!(epoch2.validator_public_keys(), expected_epoch2_keys);
    assert!(
        crate::fastpay_recovery_node::fastpay_local_signer_eligible(&c.dir, &epoch2, "validator-6")
            .unwrap()
    );
    assert_eq!(
        crate::fastpay_recovery_node::local_fastpay_signer_public_key(
            &c.dir,
            &epoch2,
            "validator-6"
        )
        .unwrap(),
        v6_key.public_key
    );
    assert!(
        crate::fastpay_recovery_node::fastpay_local_signer_eligible(&c.dir, &epoch2, "validator-5")
            .is_err()
    );
}

/// `validator_registry_for_committed_block` rolls back only updates whose
/// effect is actually reflected in the registry at `>= block_height`:
/// 1. A future-scheduled `remove` (height 10) preceding an applied `rotate_key`
///    (height 2) is skipped at `block_height = 3` instead of failing rollback.
/// 2. An unapplied `HistoryCheckpointState`-style boundary `remove` (where the
///    subject record is still present in the checkpoint registry) is left
///    untouched, whereas a live registry that already dropped the subject is
///    rolled back to the exact certifying registry.
#[test]
fn validator_registry_for_committed_block_skips_unreflected_future_and_checkpoint_updates() {
    let c = chain("committed-block-rollback", 6);
    let genesis_registry =
        read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();

    // Case 1: future-scheduled remove (activation_height = 10) followed by
    // applied rotate_key (activation_height = 2), evaluated at block_height = 3.
    let v5_record = genesis_registry
        .validators
        .iter()
        .find(|r| r.node_id == "validator-5")
        .unwrap();
    let v5_previous = ValidatorRegistryEntry {
        node_id: v5_record.node_id.clone(),
        algorithm_id: v5_record.algorithm_id.clone(),
        public_key_hex: v5_record.public_key_hex.clone(),
        active: true,
    };
    let mut removed_registry = genesis_registry.clone();
    removed_registry
        .validators
        .retain(|r| r.node_id != "validator-5");
    let removed_ids: Vec<String> = (0..5).map(|i| format!("validator-{i}")).collect();
    let future_remove = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig::all_of(c.validators.clone()),
        ValidatorRegistryUpdateRequest {
            activation_height: 10,
            previous_registry_root: validator_registry_root(&genesis_registry, &c.validators)
                .unwrap(),
            new_registry_root: validator_registry_root(&removed_registry, &removed_ids).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: removed_ids.clone(),
            operation: VALIDATOR_REGISTRY_OP_REMOVE.to_string(),
            subject_node_id: "validator-5".to_string(),
            previous_record: Some(v5_previous.clone()),
            new_record: None,
        },
        c.validators.clone(),
    )
    .unwrap();

    let v1_record = genesis_registry
        .validators
        .iter()
        .find(|r| r.node_id == "validator-1")
        .unwrap();
    let v1_previous = ValidatorRegistryEntry {
        node_id: v1_record.node_id.clone(),
        algorithm_id: v1_record.algorithm_id.clone(),
        public_key_hex: v1_record.public_key_hex.clone(),
        active: true,
    };
    let rotated_v1_key = ml_dsa_65_keygen_from_seed(&[177; 32]);
    let v1_new = ValidatorRegistryEntry {
        public_key_hex: bytes_to_hex(&rotated_v1_key.public_key),
        ..v1_previous.clone()
    };
    let mut rotated_registry = genesis_registry.clone();
    rotated_registry
        .validators
        .iter_mut()
        .find(|r| r.node_id == "validator-1")
        .unwrap()
        .public_key_hex = v1_new.public_key_hex.clone();
    let applied_rotate = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig::all_of(c.validators.clone()),
        ValidatorRegistryUpdateRequest {
            activation_height: 2,
            previous_registry_root: validator_registry_root(&genesis_registry, &c.validators)
                .unwrap(),
            new_registry_root: validator_registry_root(&rotated_registry, &c.validators).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: c.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-1".to_string(),
            previous_record: Some(v1_previous),
            new_record: Some(v1_new),
        },
        c.validators.clone(),
    )
    .unwrap();

    let mut governance = GovernanceState::new(6);
    governance.validator_registry_updates = vec![future_remove, applied_rotate];
    let reconstructed =
        validator_registry_for_committed_block(&rotated_registry, &governance, 3).unwrap();
    assert_eq!(reconstructed, rotated_registry);

    // Case 2: boundary remove at activation_height = 5.
    let boundary_remove = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig::all_of(c.validators.clone()),
        ValidatorRegistryUpdateRequest {
            activation_height: 5,
            previous_registry_root: validator_registry_root(&genesis_registry, &c.validators)
                .unwrap(),
            new_registry_root: validator_registry_root(&removed_registry, &removed_ids).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: removed_ids,
            operation: VALIDATOR_REGISTRY_OP_REMOVE.to_string(),
            subject_node_id: "validator-5".to_string(),
            previous_record: Some(v5_previous),
            new_record: None,
        },
        c.validators.clone(),
    )
    .unwrap();
    let mut boundary_gov = GovernanceState::new(6);
    boundary_gov.validator_registry_updates = vec![boundary_remove];

    // Unapplied checkpoint registry still retains validator-5: left untouched.
    let checkpoint_reconstructed =
        validator_registry_for_committed_block(&genesis_registry, &boundary_gov, 5).unwrap();
    assert_eq!(checkpoint_reconstructed, genesis_registry);

    // Live registry already dropped validator-5: rolled back to certifying set.
    let live_reconstructed =
        validator_registry_for_committed_block(&removed_registry, &boundary_gov, 5).unwrap();
    assert_eq!(live_reconstructed, genesis_registry);
}

/// A batch with a quorum-signed key rotation of `validator_index`, binding
/// the current registry root and activating at `activation_height`.
fn signed_rotation_batch(
    c: &C,
    validator_index: usize,
    activation_height: u64,
    signers: &[usize],
    tag: &str,
) -> io::Result<PathBuf> {
    signed_rotation_batch_to_root(c, validator_index, activation_height, signers, tag, None)
}

/// As `signed_rotation_batch`, declaring `new_root` (when given) instead of
/// the root the rotation produces.
fn signed_rotation_batch_to_root(
    c: &C,
    validator_index: usize,
    activation_height: u64,
    signers: &[usize],
    tag: &str,
    new_root: Option<String>,
) -> io::Result<PathBuf> {
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let mut rotated = registry.clone();
    let record = &mut rotated.validators[validator_index];
    let previous = ValidatorRegistryEntry {
        node_id: record.node_id.clone(),
        algorithm_id: record.algorithm_id.clone(),
        public_key_hex: record.public_key_hex.clone(),
        active: true,
    };
    let key = ml_dsa_65_keygen_from_seed(&[180 + validator_index as u8; 32]);
    record.public_key_hex = bytes_to_hex(&key.public_key);
    let new = ValidatorRegistryEntry {
        public_key_hex: record.public_key_hex.clone(),
        ..previous.clone()
    };
    let update = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig {
            validators: c.validators.clone(),
            quorum: signers.len(),
        },
        ValidatorRegistryUpdateRequest {
            activation_height,
            previous_registry_root: validator_registry_root(&registry, &c.validators).unwrap(),
            new_registry_root: new_root
                .unwrap_or_else(|| validator_registry_root(&rotated, &c.validators).unwrap()),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: c.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: previous.node_id.clone(),
            previous_record: Some(previous),
            new_record: Some(new),
        },
        signers.iter().map(|&i| c.validators[i].clone()).collect(),
    )
    .unwrap();
    let update_file = c.root.join(format!("{tag}.json"));
    write_validator_registry_update_file(&update_file, &update).unwrap();
    let key_files = write_split_validator_key_files(&c.root, &c.keys);
    let slot = tip(c) + 1;
    let mut auths = Vec::new();
    for &i in signers {
        let auth = c.root.join(format!("{tag}-{i}.auth.json"));
        sign_validator_registry_update_authorization(ValidatorRegistryAuthorizationSignOptions {
            data_dir: c.dir.clone(),
            update_file: update_file.clone(),
            validator: key_files[i].0.clone(),
            validator_key_file: key_files[i].1.clone(),
            proposal_slot: slot,
            expires_at_height: slot + 5,
            authorization_file: auth.clone(),
        })
        .unwrap();
        auths.push(auth);
    }
    let signed = c.root.join(format!("{tag}.signed.json"));
    assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
        data_dir: c.dir.clone(),
        update_file,
        authorization_files: auths,
        proposal_slot: slot,
        output_file: signed.clone(),
    })?;
    let batch_file = c.root.join(format!("{tag}.batch.json"));
    create_governance_batch(GovernanceBatchOptions {
        data_dir: c.dir.clone(),
        amendment_file: None,
        registry_update_file: Some(signed),
        batch_file: batch_file.clone(),
    })?;
    Ok(batch_file)
}

fn apply_batch_file(c: &C, batch_file: PathBuf) -> io::Result<Vec<Receipt>> {
    apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file,
        certificate_file: None,
    })
}

fn registry_key(c: &C, index: usize) -> String {
    read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE))
        .unwrap()
        .validators[index]
        .public_key_hex
        .clone()
}

/// Two quorum-signed updates binding the same registry root, both due at
/// block 3: before this rule both were recorded and the second failed its
/// previous-root check at activation, so no node could commit block 3. Now
/// the second is refused while the first is pending, the activation block
/// commits, and an update binding the new root is accepted afterwards.
#[test]
fn governance_bft_refuses_a_second_registry_update_while_one_is_pending() {
    let mut c = chain("pending-registry", 6);
    schedule_gate(&c, 1);
    let first = signed_rotation_batch(&c, 4, 3, &[0, 1, 2, 3, 4], "rotate-4").unwrap();
    let receipts = apply_batch_file(&c, first).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 1);

    // The node refuses to assemble a second update while one is pending...
    let error = signed_rotation_batch(&c, 5, 3, &[0, 1, 2, 3, 4], "rotate-5-draft")
        .unwrap_err()
        .to_string();
    assert!(error.contains("is pending until block 3"), "{error}");
    // ...and refuses it at apply, as a dishonest proposer would bring it
    // (assembled while the rule is hidden from the local state).
    let gated = c.store.read_governance().unwrap();
    let mut ungated = gated.clone();
    ungated.amendments.clear();
    c.store.write_governance(&ungated).unwrap();
    let second = signed_rotation_batch(&c, 5, 3, &[0, 1, 2, 3, 4], "rotate-5").unwrap();
    c.store.write_governance(&gated).unwrap();
    let error = apply_batch_file(&c, second).unwrap_err().to_string();
    assert!(
        error.contains("is pending until block 3"),
        "second registry update was not refused while the first is pending: {error}"
    );
    assert_eq!(tip(&c), 1);
    assert_eq!(
        c.store
            .read_governance()
            .unwrap()
            .validator_registry_updates
            .len(),
        1
    );

    // Blocks 2 and 3 commit; block 3 activates the first rotation.
    for tag in ["filler-2", "activation-3"] {
        let (batch_file, _) = signed_amendment_batch(
            &c,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            500,
            5,
            &[0, 1, 2, 3, 5],
            tag,
        )
        .unwrap();
        apply_batch_file(&c, batch_file).unwrap_or_else(|e| panic!("{tag}: {e}"));
    }
    assert_eq!(tip(&c), 3);
    let rotated_4 = ml_dsa_65_keygen_from_seed(&[184; 32]);
    assert_eq!(registry_key(&c, 4), bytes_to_hex(&rotated_4.public_key));
    c.keys.validators[4].public_key_hex = bytes_to_hex(&rotated_4.public_key);
    c.keys.validators[4].private_key_hex = bytes_to_hex(&rotated_4.private_key);
    write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();

    // The first update is resolved: one binding the new root is accepted.
    let next = signed_rotation_batch(&c, 5, 6, &[0, 1, 2, 3, 5], "rotate-5-after").unwrap();
    let receipts = apply_batch_file(&c, next).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
}

/// Two registry updates in one batch: refused at admission and, should a
/// batch reach execution unverified, the second is rejected there too. Below
/// the gate the batch verifies and executes exactly as before.
#[test]
fn governance_bft_refuses_two_registry_updates_in_one_batch() {
    let c = chain("pending-registry-batch", 6);
    let first = signed_rotation_batch(&c, 4, 5, &[0, 1, 2, 3, 4], "batch-4").unwrap();
    let second = signed_rotation_batch(&c, 5, 5, &[0, 1, 2, 3, 4], "batch-5").unwrap();
    let mut batch = read_governance_action_batch_file(&first).unwrap();
    batch
        .validator_registry_updates
        .extend(read_governance_action_batch_file(&second).unwrap().validator_registry_updates);
    let slot = tip(&c) + 1;

    let error = verify(&c, &batch, slot, true).unwrap_err().to_string();
    assert!(
        error.contains("one validator registry update per governance batch"),
        "{error}"
    );
    verify(&c, &batch, slot, false).unwrap();

    let mut gated = c.store.read_governance().unwrap();
    gated.amendments.push(gate_amendment(&c, slot));
    let receipts = crate::execution_actions::execute_governance_batch(
        &mut gated,
        None,
        Some(&c.genesis),
        &batch,
        slot,
    );
    let codes: Vec<_> = receipts.iter().map(|r| r.code.as_str()).collect();
    assert_eq!(
        codes,
        ["accepted", "validator_registry_update_pending"]
    );
    assert_eq!(gated.validator_registry_updates.len(), 1);

    let mut legacy = c.store.read_governance().unwrap();
    let receipts = crate::execution_actions::execute_governance_batch(
        &mut legacy,
        None,
        Some(&c.genesis),
        &batch,
        slot,
    );
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(legacy.validator_registry_updates.len(), 2);
}

/// Below the gate a second pending update is still recorded, as before.
#[test]
fn registry_update_pending_rule_is_inactive_below_the_gate() {
    let c = chain("pending-registry-legacy", 6);
    for (index, tag) in [(4, "legacy-4"), (5, "legacy-5")] {
        let batch_file = signed_rotation_batch(&c, index, 4, &[0, 1, 2, 3, 4], tag).unwrap();
        let receipts = apply_batch_file(&c, batch_file).unwrap();
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    }
    assert_eq!(
        c.store
            .read_governance()
            .unwrap()
            .validator_registry_updates
            .len(),
        2
    );
}

/// Second read of #401: a pending update with a well-formed but wrong new
/// registry root was recorded, failed at its activation block, and the
/// one-pending rule then refused every correction. With the gate the update
/// is projected onto the current registry at admission and must produce the
/// root it declares; a corrected update is then accepted and activates.
#[test]
fn governance_bft_refuses_a_registry_update_whose_root_does_not_follow() {
    let c = chain("pending-bad-root", 6);
    let bad_root = Some("aa".repeat(48));
    // Assembled before the gate: below it nothing changes.
    let bad =
        signed_rotation_batch_to_root(&c, 4, 3, &[0, 1, 2, 3, 4], "bad-root", bad_root.clone())
            .unwrap();
    schedule_gate(&c, 1);
    let error = signed_rotation_batch_to_root(&c, 4, 3, &[0, 1, 2, 3, 4], "bad-draft", bad_root)
        .unwrap_err()
        .to_string();
    assert!(error.contains("new validator registry root mismatch"), "{error}");
    let error = apply_batch_file(&c, bad.clone()).unwrap_err().to_string();
    assert!(error.contains("new validator registry root mismatch"), "{error}");
    assert_eq!(tip(&c), 0);
    // Execution refuses it too, should it arrive unverified.
    let mut governance = c.store.read_governance().unwrap();
    let receipts = execute_with_registry(&c, &mut governance, &bad, 1);
    assert_eq!(receipts[0].code, "validator_registry_update_cannot_activate");
    assert!(receipts[0].message.contains("new validator registry root mismatch"));
    assert!(governance.validator_registry_updates.is_empty());
    assert!(c
        .store
        .read_governance()
        .unwrap()
        .validator_registry_updates
        .is_empty());

    // The correct update is admitted and activates at block 3.
    let good = signed_rotation_batch(&c, 4, 3, &[0, 1, 2, 3, 4], "good-root").unwrap();
    let receipts = apply_batch_file(&c, good).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    for tag in ["bad-root-filler-2", "bad-root-activation-3"] {
        let (batch_file, _) = signed_amendment_batch(
            &c,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            500,
            5,
            &[0, 1, 2, 3, 5],
            tag,
        )
        .unwrap();
        apply_batch_file(&c, batch_file).unwrap_or_else(|e| panic!("{tag}: {e}"));
    }
    assert_eq!(tip(&c), 3);
    let rotated_4 = ml_dsa_65_keygen_from_seed(&[184; 32]);
    assert_eq!(registry_key(&c, 4), bytes_to_hex(&rotated_4.public_key));
}

/// Second read of #401: an update scheduled at `u64::MAX` stayed pending
/// forever and blocked every later registry change. With the gate an
/// activation height more than the horizon ahead is refused at admission.
#[test]
fn governance_bft_refuses_a_registry_update_beyond_the_horizon() {
    let c = chain("pending-horizon", 6);
    let far = signed_rotation_batch(&c, 4, u64::MAX, &[0, 1, 2, 3, 4], "far").unwrap();
    schedule_gate(&c, 1);
    let error = apply_batch_file(&c, far.clone()).unwrap_err().to_string();
    assert!(error.contains("blocks ahead"), "{error}");
    let mut governance = c.store.read_governance().unwrap();
    let receipts = execute_with_registry(&c, &mut governance, &far, 1);
    assert_eq!(receipts[0].code, "validator_registry_update_cannot_activate");
    assert!(governance.validator_registry_updates.is_empty());
    let error = signed_rotation_batch(&c, 4, 2 + 100_000, &[0, 1, 2, 3, 4], "past-horizon")
        .unwrap_err()
        .to_string();
    assert!(error.contains("blocks ahead"), "{error}");
    let edge = signed_rotation_batch(&c, 4, 1 + 100_000, &[0, 1, 2, 3, 4], "at-horizon").unwrap();
    let receipts = apply_batch_file(&c, edge).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
}

/// Executes the batch file as a block does, with the current registry.
fn execute_with_registry(
    c: &C,
    governance: &mut GovernanceState,
    batch_file: &Path,
    height: u64,
) -> Vec<Receipt> {
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    crate::execution_actions::execute_governance_batch_with_replay(
        governance,
        None,
        Some(&c.genesis),
        &read_governance_action_batch_file(batch_file).unwrap(),
        height,
        false,
        &[],
        Some(&registry),
    )
}

/// A batch with a quorum-signed key rotation of `validator_index` to
/// `new_public_key_hex`, binding the current registry root.
fn signed_key_rotation_batch(
    c: &C,
    validator_index: usize,
    new_public_key_hex: &str,
    tag: &str,
) -> io::Result<PathBuf> {
    signed_key_rotation_batch_by(c, validator_index, new_public_key_hex, tag, &[0, 1, 2, 3, 4])
}

/// As `signed_key_rotation_batch`, signed by `signers`.
fn signed_key_rotation_batch_by(
    c: &C,
    validator_index: usize,
    new_public_key_hex: &str,
    tag: &str,
    signers: &[usize],
) -> io::Result<PathBuf> {
    signed_key_rotation_batch_activating(c, validator_index, new_public_key_hex, tag, signers, 0)
}

/// As `signed_key_rotation_batch_by`, activating `delay` blocks after its
/// proposal slot.
fn signed_key_rotation_batch_activating(
    c: &C,
    validator_index: usize,
    new_public_key_hex: &str,
    tag: &str,
    signers: &[usize],
    delay: u64,
) -> io::Result<PathBuf> {
    let signers = signers.to_vec();
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let mut rotated = registry.clone();
    let record = &mut rotated.validators[validator_index];
    let previous = ValidatorRegistryEntry {
        node_id: record.node_id.clone(),
        algorithm_id: record.algorithm_id.clone(),
        public_key_hex: record.public_key_hex.clone(),
        active: true,
    };
    record.public_key_hex = new_public_key_hex.to_string();
    let new = ValidatorRegistryEntry {
        public_key_hex: new_public_key_hex.to_string(),
        ..previous.clone()
    };
    let slot = tip(c) + 1;
    let update = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig {
            validators: c.validators.clone(),
            quorum: signers.len(),
        },
        ValidatorRegistryUpdateRequest {
            activation_height: slot + delay,
            previous_registry_root: validator_registry_root(&registry, &c.validators).unwrap(),
            new_registry_root: validator_registry_root(&rotated, &c.validators).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: c.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: previous.node_id.clone(),
            previous_record: Some(previous),
            new_record: Some(new),
        },
        signers.iter().map(|&i| c.validators[i].clone()).collect(),
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let update_file = c.root.join(format!("{tag}.json"));
    write_validator_registry_update_file(&update_file, &update).unwrap();
    let key_files = write_split_validator_key_files(&c.root, &c.keys);
    let mut auths = Vec::new();
    for i in signers {
        let auth = c.root.join(format!("{tag}-{i}.auth.json"));
        sign_validator_registry_update_authorization(ValidatorRegistryAuthorizationSignOptions {
            data_dir: c.dir.clone(),
            update_file: update_file.clone(),
            validator: key_files[i].0.clone(),
            validator_key_file: key_files[i].1.clone(),
            proposal_slot: slot,
            expires_at_height: slot + 5,
            authorization_file: auth.clone(),
        })?;
        auths.push(auth);
    }
    let signed = c.root.join(format!("{tag}.signed.json"));
    assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
        data_dir: c.dir.clone(),
        update_file,
        authorization_files: auths,
        proposal_slot: slot,
        output_file: signed.clone(),
    })?;
    let batch_file = c.root.join(format!("{tag}.batch.json"));
    create_governance_batch(GovernanceBatchOptions {
        data_dir: c.dir.clone(),
        amendment_file: None,
        registry_update_file: Some(signed),
        batch_file: batch_file.clone(),
    })?;
    Ok(batch_file)
}

/// Five validator ids registered with one ML-DSA key are one signer: with
/// the rule on, their five signatures do not make the quorum of five.
#[test]
fn governance_bft_counts_one_public_key_once() {
    let mut c = chain("shared-key", 6);
    let shared = c.keys.validators[0].clone();
    let mut registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    for index in 1..5 {
        c.keys.validators[index].public_key_hex = shared.public_key_hex.clone();
        c.keys.validators[index].private_key_hex = shared.private_key_hex.clone();
        registry.validators[index].public_key_hex = shared.public_key_hex.clone();
    }
    write_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
    write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();
    schedule_gate(&c, 1);
    let result = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        500,
        5,
        &[0, 1, 2, 3, 4],
        "one-key-five-ids",
    )
    .and_then(|(batch_file, _)| {
        apply_governance_batch(ApplyBatchOptions {
            data_dir: c.dir.clone(),
            batch_file,
            certificate_file: None,
        })
    });
    assert!(
        result
            .as_ref()
            .map_or(true, |receipts| !receipts.iter().any(|r| r.accepted)),
        "one ML-DSA key was accepted as five distinct governance authorizations: {result:?}"
    );
    assert_eq!(tip(&c), 0);

    // The same five signatures, counted by id and by key.
    let mut governance = c.store.read_governance().unwrap();
    governance.amendments.clear();
    c.store.write_governance(&governance).unwrap();
    let (batch_file, slot) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        500,
        5,
        &[0, 1, 2, 3, 4],
        "one-key-five-ids-legacy",
    )
    .unwrap();
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    verify(&c, &batch, slot, false).unwrap();
    let error = verify(&c, &batch, slot, true).unwrap_err().to_string();
    assert!(error.contains("share one public key"), "{error}");
}

/// A rotation to a key another active validator already has is refused with
/// the rule on, and recorded as before below it.
#[test]
fn governance_bft_refuses_a_rotation_to_another_validators_key() {
    for gate in [false, true] {
        let c = chain(if gate { "dup-rotation-new" } else { "dup-rotation-old" }, 6);
        if gate {
            schedule_gate(&c, 1);
        }
        let taken = c.keys.validators[0].public_key_hex.clone();
        let result = signed_key_rotation_batch(&c, 5, &taken, "dup-rotation")
            .and_then(|batch_file| {
                apply_governance_batch(ApplyBatchOptions {
                    data_dir: c.dir.clone(),
                    batch_file,
                    certificate_file: None,
                })
            });
        if gate {
            let error = result.unwrap_err().to_string();
            assert!(
                error.contains("`validator-0` and `validator-5` share one public key"),
                "{error}"
            );
        } else {
            let receipts = result.unwrap();
            assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        }
    }
}

fn apply_file(c: &C, batch_file: PathBuf) -> io::Result<Vec<Receipt>> {
    apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file,
        certificate_file: None,
    })
}

/// Second read of #403: a `validator_set` amendment activated registered ids
/// sharing a key (only the old active set was checked). With the gate the
/// projected active set must be unique; below it the amendment verifies as
/// before.
#[test]
fn governance_bft_refuses_a_validator_set_that_activates_a_shared_key() {
    let mut c = chain("validator-set-shared-key", 6);
    let mut governance = c.store.read_governance().unwrap();
    set_active_validator_ids(&mut governance, c.validators[..4].to_vec()).unwrap();
    c.store.write_governance(&governance).unwrap();
    let mut registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    registry.validators[5].public_key_hex = registry.validators[0].public_key_hex.clone();
    write_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
    c.validators.truncate(4);
    let (batch_file, slot) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_VALIDATOR_SET,
        6,
        3,
        &[0, 1, 2],
        "activate-shared-key",
    )
    .unwrap();
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    verify(&c, &batch, slot, false).unwrap();
    let error = verify(&c, &batch, slot, true).unwrap_err().to_string();
    assert!(
        error.contains("validator_set amendment: validators `validator-0` and `validator-5` share one public key"),
        "{error}"
    );
}

/// Second read of #403: a shared key already in the active set when the gate
/// activates. Only a rotation or removal of one of the sharing ids is
/// admitted, its quorum counts distinct keys, and the result must be unique;
/// then ordinary governance works again.
#[test]
fn governance_bft_repairs_a_shared_key_that_predates_the_gate() {
    let mut c = chain("repair-shared-key", 6);
    let mut registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    registry.validators[5].public_key_hex = registry.validators[0].public_key_hex.clone();
    write_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
    c.keys.validators[5].public_key_hex = c.keys.validators[0].public_key_hex.clone();
    c.keys.validators[5].private_key_hex = c.keys.validators[0].private_key_hex.clone();
    write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();
    // Drafted below the gate, applied above it.
    let fee = |c: &C, tag: &str| {
        signed_amendment_batch(
            c,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            500,
            5,
            &[0, 1, 2, 3, 4],
            tag,
        )
        .map(|(file, _)| file)
    };
    let fresh = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[205; 32]).public_key);
    let unrelated = fee(&c, "unrelated-while-shared").unwrap();
    let to_shared_key = signed_key_rotation_batch(
        &c,
        1,
        &fresh,
        "rotate-unrelated-id",
    )
    .unwrap();
    let one_key_twice =
        signed_key_rotation_batch_by(&c, 5, &fresh, "repair-one-key-twice", &[0, 1, 2, 3, 5])
            .unwrap();
    schedule_gate(&c, 1);

    for (label, batch_file) in [("unrelated", unrelated), ("other id", to_shared_key)] {
        let error = apply_file(&c, batch_file).unwrap_err().to_string();
        assert!(
            error.contains("active validator set: validators `validator-0` and `validator-5` share one public key"),
            "{label}: {error}"
        );
    }
    // Five ids sign, but validator-0 and validator-5 are one key: four.
    let error = apply_file(&c, one_key_twice).unwrap_err().to_string();
    assert!(
        error.contains("is signed by 4 distinct validator public keys, below its quorum of 5"),
        "{error}"
    );
    assert_eq!(tip(&c), 0);

    // Five distinct keys rotate validator-5 away from the shared key.
    let repair = signed_key_rotation_batch(&c, 5, &fresh, "repair").unwrap();
    let receipts = apply_file(&c, repair).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 1);
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    assert_eq!(registry.validators[5].public_key_hex, fresh);
    let rotated = ml_dsa_65_keygen_from_seed(&[205; 32]);
    c.keys.validators[5].public_key_hex = fresh.clone();
    c.keys.validators[5].private_key_hex = bytes_to_hex(&rotated.private_key);
    write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();
    let receipts = apply_file(&c, fee(&c, "after-repair").unwrap()).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
}

/// The distinct-key count itself: keys compare as decoded bytes, so the
/// same key in upper- and lower-case hex is one signer.
#[test]
fn governance_bft_distinct_key_count_compares_decoded_keys() {
    let key = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[206; 32]).public_key);
    let other = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[207; 32]).public_key);
    assert_ne!(key, key.to_uppercase());
    let record = |id: &str, hex: &str| ValidatorRegistryRecord {
        node_id: id.to_string(),
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: hex.to_string(),
    };
    let registry = ValidatorRegistry {
        validators: vec![
            record("a", &key),
            record("b", &key.to_uppercase()),
            record("c", &other),
        ],
    };
    let count = |ids: &[&str]| {
        crate::consensus_artifacts::distinct_validator_key_count("test", &registry, ids.iter().copied())
            .unwrap()
    };
    assert_eq!(count(&["a", "b"]), 1);
    assert_eq!(count(&["a", "b", "c"]), 2);
    assert_eq!(count(&["a", "c"]), 2);
    let quorum = |ids: &[&str], quorum| {
        crate::consensus_artifacts::require_distinct_key_quorum(
            "test",
            &registry,
            ids.iter().copied(),
            quorum,
        )
    };
    let error = quorum(&["a", "b", "c"], 3).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert!(error.to_string().contains("signed by 2 distinct validator public keys, below its quorum of 3"));
    quorum(&["a", "b", "c"], 2).unwrap();
    assert!(crate::consensus_artifacts::distinct_validator_key_count("test", &registry, ["missing"]).is_err());
}

/// A chain whose genesis starts the gate at block 1, shrunk at block 1 by a
/// signed `validator_set=4` to ids 0-3 of six registered ids.
fn chain_shrunk_to_four(label: &str) -> C {
    let root = unique_test_dir(&format!("postfiat-gov-bft-{label}"));
    let dir = root.join("validator-0");
    let mut genesis = Genesis::new_with_validator_count(label, 6);
    genesis.governance_bft_quorum_v1_activation_height = Some(1);
    crate::lifecycle_queries::init_with_genesis(dir.clone(), "validator-0".into(), genesis)
        .unwrap();
    let mut c = initialized_chain(root, dir, 6);
    let (shrink, _) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_VALIDATOR_SET,
        4,
        5,
        &[0, 1, 2, 3, 4],
        "shrink",
    )
    .unwrap();
    assert!(apply_file(&c, shrink).unwrap().iter().all(|r| r.accepted));
    assert_eq!(tip(&c), 1);
    c.validators.truncate(4);
    c
}

fn signed_expansion_to_six(c: &C, tag: &str) -> PathBuf {
    signed_amendment_batch(c, postfiat_types::GOVERNANCE_KIND_VALIDATOR_SET, 6, 3, &[0, 1, 2], tag)
        .unwrap()
        .0
}

/// Confirming read of #403: one batch rotating active `validator-0` to the
/// key of inactive `validator-5` and activating ids 4 and 5 passed each
/// projection alone and installed six active ids with five keys. The
/// combined result is now checked and the batch refused.
#[test]
fn governance_bft_refuses_a_combined_rotation_and_validator_set_sharing_a_key() {
    let c = chain_shrunk_to_four("combined-rotation-expansion");
    let taken = c.keys.validators[5].public_key_hex.clone();
    let rotation = signed_key_rotation_batch_by(&c, 0, &taken, "rotate-to-inactive", &[0, 1, 2])
        .unwrap();
    let rotation = read_governance_action_batch_file(&rotation).unwrap();
    let grow = read_governance_action_batch_file(&signed_expansion_to_six(&c, "grow")).unwrap();
    let combined = build_governance_action_batch(
        &c.genesis,
        grow.amendments,
        rotation.validator_registry_updates,
    )
    .unwrap();
    let error = verify(&c, &combined, 2, false).unwrap_err().to_string();
    assert!(
        error.contains(
            "projected active validator set: validators `validator-0` and `validator-5` share one public key"
        ),
        "{error}"
    );
    let file = c.root.join("combined.batch.json");
    write_governance_action_batch_file(&file, &combined).unwrap();
    let error = apply_file(&c, file).unwrap_err().to_string();
    assert!(error.contains("share one public key"), "{error}");
    assert_eq!(tip(&c), 1);
    let governance = c.store.read_governance().unwrap();
    assert_eq!(active_validator_ids(&governance).unwrap().len(), 4);
}

/// Confirming read of #403, across blocks: a rotation of `validator-0` to the
/// key of inactive `validator-5` recorded at block 2 for activation at 4, then
/// a `validator_set=6` at block 3, installed the shared key at 4. The
/// expansion is now refused when admitted, against the pending rotation.
#[test]
fn governance_bft_refuses_a_validator_set_sharing_a_key_with_a_pending_rotation() {
    let c = chain_shrunk_to_four("pending-rotation-expansion");
    let taken = c.keys.validators[5].public_key_hex.clone();
    let rotation =
        signed_key_rotation_batch_activating(&c, 0, &taken, "rotate-later", &[0, 1, 2], 2)
            .unwrap();
    assert!(apply_file(&c, rotation).unwrap().iter().all(|r| r.accepted));
    assert_eq!(tip(&c), 2);
    let governance = c.store.read_governance().unwrap();
    assert_eq!(governance.validator_registry_updates[0].activation_height, 4);
    let expected =
        "projected active validator set: validators `validator-0` and `validator-5` share one public key";
    // The drafting tools verify the batch and refuse it.
    let error = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_VALIDATOR_SET,
        6,
        3,
        &[0, 1, 2],
        "grow",
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains(expected), "{error}");
    // Drafted with the rotation hidden, the node refuses it when applied.
    let mut hidden = governance.clone();
    hidden.validator_registry_updates.clear();
    c.store.write_governance(&hidden).unwrap();
    let grow = signed_expansion_to_six(&c, "grow-hidden");
    c.store.write_governance(&governance).unwrap();
    let error = apply_file(&c, grow).unwrap_err().to_string();
    assert!(error.contains(expected), "{error}");
    assert_eq!(tip(&c), 2);
    let governance = c.store.read_governance().unwrap();
    assert_eq!(active_validator_ids(&governance).unwrap().len(), 4);
}

/// A `validator_set` expansion while an unrelated rotation to a fresh key is
/// pending is admitted, and the rotation then activates over six unique keys.
#[test]
fn governance_bft_admits_a_validator_set_beside_an_unrelated_pending_rotation() {
    let mut c = chain_shrunk_to_four("pending-unrelated-rotation");
    let fresh = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[221; 32]).public_key);
    let rotation =
        signed_key_rotation_batch_activating(&c, 1, &fresh, "rotate-fresh", &[0, 1, 2], 2)
            .unwrap();
    assert!(apply_file(&c, rotation).unwrap().iter().all(|r| r.accepted));
    let receipts = apply_file(&c, signed_expansion_to_six(&c, "grow")).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 3);
    c.validators = local_validator_ids(6).unwrap();
    let (filler, _) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        500,
        5,
        &[0, 1, 2, 3, 4],
        "activation-filler",
    )
    .unwrap();
    assert!(apply_file(&c, filler).unwrap().iter().all(|r| r.accepted));
    assert_eq!(tip(&c), 4);
    let governance = c.store.read_governance().unwrap();
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let active = active_validator_ids(&governance).unwrap();
    assert_eq!(active.len(), 6);
    assert_eq!(registry.validators[1].public_key_hex, fresh);
    assert_eq!(
        crate::consensus_artifacts::distinct_validator_key_count(
            "pending-unrelated",
            &registry,
            active.iter().map(String::as_str)
        )
        .unwrap(),
        6
    );
}

/// Defense in depth: a rotation that reaches its activation over an active
/// set it would give a shared key (here the set is widened behind admission's
/// back) is refused at activation too.
#[test]
fn governance_bft_activation_refuses_a_rotation_sharing_an_active_key() {
    let c = chain_shrunk_to_four("activation-shared-key");
    let taken = c.keys.validators[5].public_key_hex.clone();
    let rotation =
        signed_key_rotation_batch_activating(&c, 0, &taken, "rotate-later", &[0, 1, 2], 2)
            .unwrap();
    assert!(apply_file(&c, rotation).unwrap().iter().all(|r| r.accepted));
    let mut governance = c.store.read_governance().unwrap();
    live_validator_registry_after_due_updates(&c.store, &c.genesis, &governance, 4)
        .unwrap()
        .expect("the rotation activates over four ids");
    set_active_validator_ids(&mut governance, local_validator_ids(6).unwrap()).unwrap();
    let error =
        live_validator_registry_after_due_updates(&c.store, &c.genesis, &governance, 4)
            .unwrap_err()
            .to_string();
    assert!(
        error.contains(
            "live validator registry activation: validators `validator-0` and `validator-5` share one public key"
        ),
        "{error}"
    );
}

/// Second read of #403: a rotation admitted before the gate that activates
/// after it onto another active validator's key must not stall commits at
/// its activation height. It is refused there instead, the same way on
/// every node, and a corrective rotation is admitted after it.
#[test]
fn governance_bft_refuses_a_pre_gate_rotation_sharing_a_key_at_activation() {
    let c = chain("pre-gate-share-at-activation", 6);
    let (gate, _) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
        3,
        5,
        &[0, 1, 2, 3, 4],
        "schedule-gate",
    )
    .unwrap();
    assert!(apply_file(&c, gate).unwrap().iter().all(|r| r.accepted));
    let taken = c.keys.validators[5].public_key_hex.clone();
    let rotation =
        signed_key_rotation_batch_activating(&c, 0, &taken, "pre-gate-share", &[0, 1, 2, 3, 4], 2)
            .unwrap();
    assert!(apply_file(&c, rotation).unwrap().iter().all(|r| r.accepted));
    let filler = |tag: &str, height: u32| {
        signed_amendment_batch(
            &c,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            height,
            5,
            &[0, 1, 2, 3, 4],
            tag,
        )
        .unwrap()
        .0
    };
    assert!(apply_file(&c, filler("at-gate", 500)).unwrap().iter().all(|r| r.accepted));
    assert_eq!(tip(&c), 3);
    let receipts = apply_file(&c, filler("at-activation", 501)).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 4, "the activation block commits");
    let distinct_keys = |c: &C| {
        let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
        let governance = c.store.read_governance().unwrap();
        let active = active_validator_ids(&governance).unwrap();
        crate::consensus_artifacts::distinct_validator_key_count(
            "pre-gate-share",
            &registry,
            active.iter().map(String::as_str),
        )
        .unwrap()
    };
    assert_eq!(distinct_keys(&c), 6, "the rotation does not apply");
    let governance = c.store.read_governance().unwrap();
    assert_eq!(
        governance.refused_validator_registry_update_ids,
        [governance.validator_registry_updates[0].update_id.clone()],
        "the refusal is recorded"
    );
    let fresh = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[231; 32]).public_key);
    let correction = signed_key_rotation_batch(&c, 0, &fresh, "corrective").unwrap();
    assert!(apply_file(&c, correction).unwrap().iter().all(|r| r.accepted));
    assert_eq!(tip(&c), 5);
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    assert_eq!(registry.validators[0].public_key_hex, fresh);
    assert_eq!(distinct_keys(&c), 6);
    // Block replay records the same refusal before the activation block's
    // state root and skips the refused rotation afterwards.
    let report = verify_blocks(NodeOptions {
        data_dir: c.dir.clone(),
    })
    .unwrap();
    assert!(report.verified, "{report:?}");
}

/// A pending rotation recorded before the gate that alone will give two
/// active ids one key does not make every later batch refused: an unrelated
/// batch introduces no shared key of its own and is admitted.
#[test]
fn governance_bft_admits_an_unrelated_batch_beside_a_pending_pre_gate_share() {
    let c = chain("pending-pre-gate-share", 6);
    let taken = c.keys.validators[5].public_key_hex.clone();
    let rotation = signed_key_rotation_batch_activating(
        &c,
        0,
        &taken,
        "pre-gate-rotation",
        &[0, 1, 2, 3, 4],
        3,
    )
    .unwrap();
    assert!(apply_file(&c, rotation).unwrap().iter().all(|r| r.accepted));
    assert_eq!(tip(&c), 1);
    schedule_gate(&c, 2);
    let (filler, _) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        500,
        5,
        &[0, 1, 2, 3, 4],
        "unrelated",
    )
    .unwrap();
    let receipts = apply_file(&c, filler).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 2);
}

/// A fee amendment batch signed by five distinct keys (`signers`).
fn filler_batch(c: &C, tag: &str, height: u32, signers: &[usize]) -> PathBuf {
    signed_amendment_batch(
        c,
        postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        height,
        5,
        signers,
        tag,
    )
    .unwrap()
    .0
}

/// A chain of six with the gate at block 3 and a rotation of validator-0
/// onto validator-5's key admitted before it (block 2), due at block 4.
/// Returns at tip 3.
fn chain_with_pre_gate_share_due_at_4(label: &str) -> C {
    let c = chain(label, 6);
    crate::storage_commit::ensure_validator_registry_genesis(&c.store).unwrap();
    let (gate, _) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
        3,
        5,
        &[0, 1, 2, 3, 4],
        "schedule-gate",
    )
    .unwrap();
    assert!(apply_file(&c, gate).unwrap().iter().all(|r| r.accepted));
    let taken = c.keys.validators[5].public_key_hex.clone();
    let rotation =
        signed_key_rotation_batch_activating(&c, 0, &taken, "pre-gate-share", &[0, 1, 2, 3, 4], 2)
            .unwrap();
    assert!(apply_file(&c, rotation).unwrap().iter().all(|r| r.accepted));
    let receipts = apply_file(&c, filler_batch(&c, "at-gate", 500, &[0, 1, 2, 3, 4])).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 3);
    c
}

/// Points validator-`index`'s local key at the key generated from `seed`.
fn use_rotated_key(c: &mut C, index: usize, seed: u8) {
    let key = ml_dsa_65_keygen_from_seed(&[seed; 32]);
    c.keys.validators[index].public_key_hex = bytes_to_hex(&key.public_key);
    c.keys.validators[index].private_key_hex = bytes_to_hex(&key.private_key);
    write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();
}

/// As `chain_with_pre_gate_share_due_at_4`, with the rotation refused at
/// block 4 and a corrective rotation of validator-0 to a fresh key, built on
/// the root before the refusal, applied at block 5. Block 6 is a filler.
/// Returns the chain and the fresh key.
fn chain_with_refused_rotation_and_correction(label: &str) -> (C, String) {
    let mut c = chain_with_pre_gate_share_due_at_4(label);
    let receipts =
        apply_file(&c, filler_batch(&c, "at-activation", 501, &[0, 1, 2, 3, 4])).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 4);
    let governance = c.store.read_governance().unwrap();
    assert_eq!(governance.refused_validator_registry_update_ids.len(), 1);
    let fresh = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[232; 32]).public_key);
    let correction = signed_key_rotation_batch(&c, 0, &fresh, "corrective").unwrap();
    assert!(apply_file(&c, correction).unwrap().iter().all(|r| r.accepted));
    use_rotated_key(&mut c, 0, 232);
    let receipts =
        apply_file(&c, filler_batch(&c, "after-correction", 502, &[0, 1, 2, 3, 4])).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 6);
    (c, fresh)
}

/// Review of 36e1a4c48, point 1: the pfUSDC Tier-4 committee replays only the
/// registry updates that applied. A refused rotation is skipped, so the
/// corrective rotation built on the root before the refusal applies.
#[test]
fn pfusdc_tier4_committee_skips_a_refused_registry_update() {
    let (c, fresh) = chain_with_refused_rotation_and_correction("pfusdc-refused");
    let governance = c.store.read_governance().unwrap();
    let original =
        read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_GENESIS_FILE)).unwrap()
            .validators[0]
            .public_key_hex
            .clone();
    for (height, key) in [(4, &original), (5, &original), (6, &fresh), (7, &fresh)] {
        let (_, committee) =
            crate::pfusdc_tier4::pfusdc_committee_at_height(&c.store, &c.genesis, &governance, height)
                .unwrap_or_else(|error| panic!("committee at {height}: {error}"));
        let record = committee
            .iter()
            .find(|record| record.node_id == "validator-0")
            .expect("validator-0 in the committee");
        assert_eq!(&record.public_key_hex, key, "validator-0 key at {height}");
        assert_eq!(committee.len(), 6, "committee size at {height}");
    }
}

/// Review of 36e1a4c48, point 2: at the refused update's own activation
/// height the commit has already recorded the refusal, so it is not pending
/// there: a corrective rotation proposed for that very block is admitted.
#[test]
fn governance_bft_admits_a_correction_at_the_refused_updates_activation() {
    let mut c = chain_with_pre_gate_share_due_at_4("correction-at-refusal");
    let fresh = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[233; 32]).public_key);
    let correction = signed_key_rotation_batch(&c, 0, &fresh, "corrective-at-4").unwrap();
    let receipts = apply_file(&c, correction).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 4);
    let governance = c.store.read_governance().unwrap();
    assert_eq!(
        governance.refused_validator_registry_update_ids,
        [governance.validator_registry_updates[0].update_id.clone()]
    );
    assert_eq!(governance.validator_registry_updates.len(), 2);
    use_rotated_key(&mut c, 0, 233);
    let receipts =
        apply_file(&c, filler_batch(&c, "after-correction", 502, &[0, 1, 2, 3, 4])).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    assert_eq!(registry.validators[0].public_key_hex, fresh);
    let report = verify_blocks(NodeOptions {
        data_dir: c.dir.clone(),
    })
    .unwrap();
    assert!(report.verified, "{report:?}");
}

/// Review of 36e1a4c48, point 4: with one registry update per batch, a
/// shared key from before the gate is repaired one update at a time. Each
/// step must strictly reduce the sharing and pair no id with a key it did
/// not share before; three ids on one key and two separate pairs both
/// reach a unique set in two steps. Second read of #403, point 4: at six
/// validators, the live chain's size, both leave four distinct keys while
/// the quorum over ids is five; a repair's quorum is the BFT quorum of the
/// active set's distinct keys (three of four), so it is reachable.
#[test]
fn governance_bft_repairs_several_shared_keys_one_update_at_a_time() {
    for (label, shares) in [("one-key", [(4, 0), (5, 0)]), ("two-pairs", [(4, 0), (5, 1)])] {
        let mut c = chain(&format!("repair-stepwise-{label}"), 6);
        let mut registry =
            read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
        for (id, owner) in shares {
            registry.validators[id].public_key_hex =
                registry.validators[owner].public_key_hex.clone();
            c.keys.validators[id] = ValidatorKeyRecord {
                node_id: c.keys.validators[id].node_id.clone(),
                ..c.keys.validators[owner].clone()
            };
        }
        write_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
        write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();
        schedule_gate(&c, 1);
        let other = registry.validators[2].public_key_hex.clone();
        // Refused at assembly (admission runs there) or else when applied.
        let error = match signed_key_rotation_batch(&c, 4, &other, "onto-other") {
            Ok(onto_other) => apply_file(&c, onto_other).unwrap_err().to_string(),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("share one public key"), "{label}: {error}");
        assert_eq!(tip(&c), 0);
        // Not a repair: refused while keys are shared, whatever its quorum.
        let error = signed_amendment_batch(
            &c,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            500,
            4,
            &[0, 1, 2, 3],
            "not-a-repair",
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("share one public key"), "{label}: {error}");
        for (step, (id, seed)) in [(4, 240u8), (5, 241u8)].into_iter().enumerate() {
            let fresh = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[seed; 32]).public_key);
            let repair = signed_key_rotation_batch_by(
                &c,
                id,
                &fresh,
                &format!("repair-{id}"),
                &[0, 1, 2, 3],
            )
            .unwrap_or_else(|error| panic!("{label} step {step}: {error}"));
            let receipts = apply_file(&c, repair)
                .unwrap_or_else(|error| panic!("{label} step {step}: {error}"));
            assert!(receipts.iter().all(|r| r.accepted), "{label}: {receipts:?}");
            assert_eq!(tip(&c), step as u64 + 1);
            use_rotated_key(&mut c, id, seed);
        }
        let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
        let active = active_validator_ids(&c.store.read_governance().unwrap()).unwrap();
        let distinct = crate::consensus_artifacts::distinct_validator_key_count(
            label,
            &registry,
            active.iter().map(String::as_str),
        )
        .unwrap();
        assert_eq!(distinct, 6, "{label}");
        // Unique again: the quorum is five over ids for everything.
        let error = signed_amendment_batch(
            &c,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            500,
            4,
            &[0, 1, 2, 3],
            "four-after-repair",
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("at least 5 of the 6"), "{label}: {error}");
        let receipts = apply_file(&c, filler_batch(&c, "after-repair", 500, &[0, 1, 2, 3, 4]))
            .unwrap();
        assert!(receipts.iter().all(|r| r.accepted), "{label}: {receipts:?}");
    }
}

/// A batch carrying `request`, certified and signed by `signers` at the next
/// proposal slot.
fn signed_registry_request_batch(
    c: &C,
    request: ValidatorRegistryUpdateRequest,
    signers: &[usize],
    tag: &str,
) -> PathBuf {
    let update = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig {
            validators: c.validators.clone(),
            quorum: signers.len(),
        },
        request,
        signers.iter().map(|&i| c.validators[i].clone()).collect(),
    )
    .unwrap();
    let update_file = c.root.join(format!("{tag}.json"));
    write_validator_registry_update_file(&update_file, &update).unwrap();
    let key_files = write_split_validator_key_files(&c.root, &c.keys);
    let slot = tip(c) + 1;
    let mut auths = Vec::new();
    for &i in signers {
        let auth = c.root.join(format!("{tag}-{i}.auth.json"));
        sign_validator_registry_update_authorization(ValidatorRegistryAuthorizationSignOptions {
            data_dir: c.dir.clone(),
            update_file: update_file.clone(),
            validator: key_files[i].0.clone(),
            validator_key_file: key_files[i].1.clone(),
            proposal_slot: slot,
            expires_at_height: slot + 5,
            authorization_file: auth.clone(),
        })
        .unwrap();
        auths.push(auth);
    }
    let signed = c.root.join(format!("{tag}.signed.json"));
    assemble_signed_validator_registry_update(ValidatorRegistryUpdateAssembleOptions {
        data_dir: c.dir.clone(),
        update_file,
        authorization_files: auths,
        proposal_slot: slot,
        output_file: signed.clone(),
    })
    .unwrap();
    let batch_file = c.root.join(format!("{tag}.batch.json"));
    create_governance_batch(GovernanceBatchOptions {
        data_dir: c.dir.clone(),
        amendment_file: None,
        registry_update_file: Some(signed),
        batch_file: batch_file.clone(),
    })
    .unwrap();
    batch_file
}

/// An admission (or, with `reactivate`, a reactivation) of `subject` with
/// `public_key_hex`, binding the current registry and active set and
/// activating at `activation_height`.
fn joining_request(
    c: &C,
    subject: &str,
    public_key_hex: &str,
    reactivate: bool,
    activation_height: u64,
) -> ValidatorRegistryUpdateRequest {
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let entry = |active: bool| ValidatorRegistryEntry {
        node_id: subject.to_string(),
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: public_key_hex.to_string(),
        active,
    };
    let mut joined = registry.clone();
    joined
        .validators
        .push(validator_registry_record_from_entry(&entry(true)));
    sort_validator_registry_records(&mut joined.validators);
    let mut new_validators = c.validators.clone();
    new_validators.push(subject.to_string());
    new_validators.sort();
    ValidatorRegistryUpdateRequest {
        activation_height,
        previous_registry_root: validator_registry_root(&registry, &c.validators).unwrap(),
        new_registry_root: validator_registry_root(&joined, &new_validators).unwrap(),
        previous_trust_graph_root: None,
        new_trust_graph_root: None,
        trust_graph_transition_id: None,
        previous_validators: c.validators.clone(),
        new_validators,
        operation: if reactivate {
            VALIDATOR_REGISTRY_OP_REACTIVATE
        } else {
            VALIDATOR_REGISTRY_OP_ADMIT
        }
        .to_string(),
        subject_node_id: subject.to_string(),
        previous_record: reactivate.then(|| entry(false)),
        new_record: Some(entry(true)),
    }
}

/// Review of 36e1a4c48, point 5: an admission onto an active validator's key,
/// admitted before the gate, is refused at its activation; so is a rotation
/// whose activation height is the gate itself;
/// and the refusal is recorded at an activation block that carries no
/// governance batch. Every case commits and block replay verifies.
#[test]
fn governance_bft_refuses_pre_gate_admit_and_at_gate_shares() {
    struct Case {
        label: &'static str,
        gate: u64,
        activation: u64,
    }
    for case in [
        Case { label: "admit", gate: 3, activation: 4 },
        Case { label: "rotate-at-gate", gate: 3, activation: 3 },
        Case { label: "no-governance-block", gate: 3, activation: 4 },
    ] {
        let c = chain(&format!("pre-gate-{}", case.label), 6);
        let taken = c.keys.validators[0].public_key_hex.clone();
        let signers = [0, 1, 2, 3, 4];
        let (gate, _) = signed_amendment_batch(
            &c,
            postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
            case.gate as u32,
            5,
            &signers,
            "schedule-gate",
        )
        .unwrap();
        assert!(apply_file(&c, gate).unwrap().iter().all(|r| r.accepted));
        let update = match case.label {
            "admit" => signed_registry_request_batch(
                &c,
                joining_request(&c, "validator-6", &taken, false, case.activation),
                &signers,
                "pre-gate-admit",
            ),
            _ => signed_key_rotation_batch_activating(
                &c,
                1,
                &taken,
                "pre-gate-rotate",
                &signers,
                case.activation - 2,
            )
            .unwrap(),
        };
        let receipts = apply_file(&c, update).unwrap();
        assert!(receipts.iter().all(|r| r.accepted), "{}: {receipts:?}", case.label);
        assert_eq!(tip(&c), 2);
        let registry_before =
            read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
        let active_before = active_validator_ids(&c.store.read_governance().unwrap()).unwrap();
        let mut height = 2;
        while height < case.activation {
            height += 1;
            if case.label == "no-governance-block" && height == case.activation {
                commit_non_governance_block(&c);
            } else {
                let receipts = apply_file(
                    &c,
                    filler_batch(&c, &format!("filler-{height}"), 500 + height as u32, &signers),
                )
                .unwrap();
                assert!(receipts.iter().all(|r| r.accepted), "{}: {receipts:?}", case.label);
            }
            assert_eq!(tip(&c), height, "{}", case.label);
        }
        let governance = c.store.read_governance().unwrap();
        assert_eq!(
            governance.refused_validator_registry_update_ids,
            [governance.validator_registry_updates[0].update_id.clone()],
            "{}: the refusal is recorded at block {}",
            case.label,
            case.activation
        );
        let receipts = apply_file(&c, filler_batch(&c, "after", 600, &signers)).unwrap();
        assert!(receipts.iter().all(|r| r.accepted), "{}: {receipts:?}", case.label);
        let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
        assert_eq!(registry, registry_before, "{}: the registry is unchanged", case.label);
        assert_eq!(
            active_validator_ids(&c.store.read_governance().unwrap()).unwrap(),
            active_before,
            "{}: the active set is unchanged",
            case.label
        );
        let report = verify_blocks(NodeOptions {
            data_dir: c.dir.clone(),
        })
        .unwrap();
        assert!(report.verified, "{}: {report:?}", case.label);
    }
}

/// Commits one transfer block (no governance batch).
fn commit_non_governance_block(c: &C) {
    let batch_file = c.root.join(format!("transfer-{}.batch.json", tip(c) + 1));
    create_transfer_batch(BatchTransferOptions {
        data_dir: c.dir.clone(),
        key_file: None,
        to: "pf00000000000000000000000000000000000000a1".to_string(),
        amount: ACCOUNT_RESERVE,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
}

/// Review of 36e1a4c48, point 5: the block clock's committee look-back after a
/// refused rotation. Second read of #403: the refused rotation must name a
/// key the validator no longer had, or skipping it changes nothing. Here
/// validator-1's second rotation, bound to the genesis root, is refused at 5
/// (stale root) after the first applied at 4; its recorded previous key is
/// the genesis key, while blocks above 4 are signed with the first's key.
#[test]
fn block_clock_committee_after_a_refused_rotation_and_correction() {
    let (c, ids, first_key, _) = chain_with_pre_gate_stale_rotation("clock-refused", 1);
    let governance = c.store.read_governance().unwrap();
    assert_eq!(governance.refused_validator_registry_update_ids, [ids[1].clone()]);
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let original =
        read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_GENESIS_FILE)).unwrap()
            .validators[1]
            .public_key_hex
            .clone();
    for (height, key) in [(3, &original), (4, &original), (5, &first_key), (6, &first_key)] {
        let committee = crate::block_clock::committee_at(&governance, &registry, height).unwrap();
        assert_eq!(committee.validators, c.validators, "members at {height}");
        assert_eq!(
            committee.key("validator-1").map(|(_, key)| key),
            Some(key),
            "validator-1 key at {height}"
        );
    }
}

/// A certified key rotation record of `validator_index` to
/// `new_public_key_hex` over `registry`, activating at `activation_height`.
fn rotation_record(
    c: &C,
    registry: &ValidatorRegistry,
    validator_index: usize,
    new_public_key_hex: &str,
    activation_height: u64,
) -> ValidatorRegistryUpdateRecord {
    let mut rotated = registry.clone();
    let record = &mut rotated.validators[validator_index];
    let previous = ValidatorRegistryEntry {
        node_id: record.node_id.clone(),
        algorithm_id: record.algorithm_id.clone(),
        public_key_hex: record.public_key_hex.clone(),
        active: true,
    };
    record.public_key_hex = new_public_key_hex.to_string();
    certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig {
            validators: c.validators.clone(),
            quorum: 5,
        },
        ValidatorRegistryUpdateRequest {
            activation_height,
            previous_registry_root: validator_registry_root(registry, &c.validators).unwrap(),
            new_registry_root: validator_registry_root(&rotated, &c.validators).unwrap(),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: c.validators.clone(),
            new_validators: c.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: previous.node_id.clone(),
            previous_record: Some(previous.clone()),
            new_record: Some(ValidatorRegistryEntry {
                public_key_hex: new_public_key_hex.to_string(),
                ..previous
            }),
        },
        c.validators[..5].to_vec(),
    )
    .unwrap()
}

/// Review of 36e1a4c48, point 5: the refusal at activation projects with the
/// registry root checks activation applies. A rotation binding a root that
/// is no longer current cannot apply at all; it is refused for that (second
/// read of #403, point 2), whether or not it would also share a key.
#[test]
fn refusal_at_activation_refuses_an_update_with_a_stale_root() {
    let c = chain("refusal-stale-root", 6);
    schedule_gate(&c, 1);
    let genesis_registry =
        read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let fresh = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[234; 32]).public_key);
    let applied = rotation_record(&c, &genesis_registry, 1, &fresh, 1);
    let taken = genesis_registry.validators[5].public_key_hex.clone();
    let stale = rotation_record(&c, &genesis_registry, 0, &taken, 2);
    let mut registry = genesis_registry.clone();
    registry.validators[1].public_key_hex = fresh;
    let mut governance = c.store.read_governance().unwrap();
    governance.validator_registry_updates = vec![applied, stale.clone()];
    let refused = crate::block_replay_wallet::validator_registry_updates_refused_at_activation(
        &c.genesis,
        &governance,
        &registry,
        2,
    )
    .unwrap();
    assert_eq!(refused.len(), 1, "the stale-root update is refused");
    assert_eq!(refused[0].update_id, stale.update_id);
    // The same rotation over the root it binds is refused.
    governance.validator_registry_updates = vec![stale.clone()];
    let refused = crate::block_replay_wallet::validator_registry_updates_refused_at_activation(
        &c.genesis,
        &governance,
        &genesis_registry,
        2,
    )
    .unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].update_id, stale.update_id);
}

/// Review of 36e1a4c48, point 5: a reactivation admitted before the gate whose
/// (unchanged) key is now an active validator's is refused at activation.
#[test]
fn refusal_at_activation_covers_a_pre_gate_reactivation() {
    let mut c = chain("refusal-reactivate", 6);
    schedule_gate(&c, 1);
    let mut registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let reused = registry.validators[5].public_key_hex.clone();
    registry.validators.truncate(5);
    registry.validators[0].public_key_hex = reused.clone();
    write_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
    c.validators.truncate(5);
    let update = certify_validator_registry_update(
        &cobalt_domain(&c.genesis),
        &EssentialSubsetConfig {
            validators: c.validators.clone(),
            quorum: 4,
        },
        joining_request(&c, "validator-5", &reused, true, 2),
        c.validators[..4].to_vec(),
    )
    .unwrap();
    let mut governance = c.store.read_governance().unwrap();
    set_active_validator_ids(&mut governance, c.validators.clone()).unwrap();
    governance.validator_registry_updates = vec![update.clone()];
    let refused = crate::block_replay_wallet::validator_registry_updates_refused_at_activation(
        &c.genesis,
        &governance,
        &registry,
        2,
    )
    .unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].update_id, update.update_id);
}

/// The committee epoch counts the registry updates that applied: a refused
/// one changes no committee, so it does not advance the epoch a governance
/// authorization signs (nor the consensus v2 domain, which counts the same
/// way; pfUSDC Tier-4 refuses an epoch change without a committee change).
#[test]
fn governance_bft_committee_epoch_skips_a_refused_registry_update() {
    let (c, _) = chain_with_refused_rotation_and_correction("epoch-refused");
    let batch_file = filler_batch(&c, "epoch-after", 503, &[0, 1, 2, 3, 4]);
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    let epochs: Vec<u64> = batch.amendments[0]
        .signed_authorizations
        .iter()
        .map(|authorization| authorization.committee_epoch)
        .collect();
    assert_eq!(epochs, [1; 5], "only the corrective rotation counts");
    let receipts = apply_file(&c, batch_file).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
}

/// Review of #403: a `validator_set` amendment's value is read before its
/// signatures are checked; a value of `u32::MAX` made every voter build that
/// many ids. A set larger than the registry is refused before any list of
/// its size is built (only the committed set's six ids are).
#[test]
fn governance_bft_refuses_a_validator_set_larger_than_the_registry_unbuilt() {
    let c = chain("validator-set-bound", 6);
    let (batch_file, slot) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_VALIDATOR_SET,
        6,
        5,
        &[0, 1, 2, 3, 4],
        "validator-set-bound",
    )
    .unwrap();
    let mut batch = read_governance_action_batch_file(&batch_file).unwrap();
    batch.amendments[0].value = u32::MAX;
    let built = || crate::consensus_artifacts::LOCAL_VALIDATOR_IDS_BUILT.with(|b| b.get());
    let before = built();
    let error = verify(&c, &batch, slot, true).unwrap_err().to_string();
    assert!(
        error.contains("validator_set amendment value 4294967295 exceeds the 6 validator registry records"),
        "{error}"
    );
    assert!(built() - before <= 6, "built {} ids", built() - before);
}

/// A chain of six with the gate at 4 and two rotations admitted before it,
/// both bound to the genesis registry root: validator-1 onto a fresh key due
/// at 4 (it applies), then validator-`second` due at 5 (its root is stale
/// there). Returns at tip 5 with the update ids and the two keys.
fn chain_with_pre_gate_stale_rotation(label: &str, second: usize) -> (C, Vec<String>, String, String) {
    let mut c = chain(label, 6);
    crate::storage_commit::ensure_validator_registry_genesis(&c.store).unwrap();
    let (gate, _) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
        4,
        5,
        &[0, 1, 2, 3, 4],
        "schedule-gate",
    )
    .unwrap();
    assert!(apply_file(&c, gate).unwrap().iter().all(|r| r.accepted));
    let first_key = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[235; 32]).public_key);
    let first =
        signed_key_rotation_batch_activating(&c, 1, &first_key, "first", &[0, 1, 2, 3, 4], 2)
            .unwrap();
    assert!(apply_file(&c, first).unwrap().iter().all(|r| r.accepted));
    let second_key = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[236; 32]).public_key);
    let second_batch =
        signed_key_rotation_batch_activating(&c, second, &second_key, "second", &[0, 1, 2, 3, 4], 2)
            .unwrap();
    assert!(apply_file(&c, second_batch).unwrap().iter().all(|r| r.accepted));
    assert_eq!(tip(&c), 3);
    let governance = c.store.read_governance().unwrap();
    let ids: Vec<String> = governance
        .validator_registry_updates
        .iter()
        .map(|update| update.update_id.clone())
        .collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(
        governance.validator_registry_updates[0].previous_registry_root,
        governance.validator_registry_updates[1].previous_registry_root,
        "both bound to one root"
    );
    let receipts = apply_file(&c, filler_batch(&c, "at-gate", 500, &[0, 1, 2, 3, 4])).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 4);
    use_rotated_key(&mut c, 1, 235);
    let receipts = apply_file(&c, filler_batch(&c, "at-second", 501, &[0, 1, 2, 3, 4]))
        .unwrap_or_else(|error| panic!("the second's activation height commits: {error}"));
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    assert_eq!(tip(&c), 5);
    (c, ids, first_key, second_key)
}

/// Second read of #403, point 2: two rotations admitted before the gate,
/// both bound to one root; the first applies at the gate, so the second's
/// root is stale at its activation after the gate. It is recorded as
/// refused (the same in replay) and its activation height commits instead
/// of failing for every node.
#[test]
fn governance_bft_refuses_a_pre_gate_update_with_a_stale_root_at_activation() {
    let (c, ids, first_key, second_key) =
        chain_with_pre_gate_stale_rotation("pre-gate-stale-root", 2);
    let governance = c.store.read_governance().unwrap();
    assert_eq!(governance.refused_validator_registry_update_ids, [ids[1].clone()]);
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    assert_eq!(registry.validators[1].public_key_hex, first_key);
    assert_ne!(registry.validators[2].public_key_hex, second_key);
    let receipts = apply_file(&c, filler_batch(&c, "after", 502, &[0, 1, 2, 3, 4])).unwrap();
    assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    let report = verify_blocks(NodeOptions {
        data_dir: c.dir.clone(),
    })
    .unwrap();
    assert!(report.verified, "{report:?}");
}

/// Second read of #403, point 3: the refusal at activation compared sets of
/// sharing ids. Over two pairs (5 on 0's key, 6 on 1's key), a rotation of
/// validator-5 onto validator-1's key admitted before the gate leaves the
/// sharing ids a subset (0 drops out) yet pairs 5 with 1 and 6, so one key
/// ends on three ids. Activation now uses admission's pair rule and refuses it.
#[test]
fn governance_bft_refuses_at_activation_a_pre_gate_move_onto_another_pairs_key() {
    let mut c = chain("pre-gate-move-pairs", 7);
    let mut registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    for (id, owner) in [(5, 0), (6, 1)] {
        registry.validators[id].public_key_hex = registry.validators[owner].public_key_hex.clone();
        c.keys.validators[id] = ValidatorKeyRecord {
            node_id: c.keys.validators[id].node_id.clone(),
            ..c.keys.validators[owner].clone()
        };
    }
    write_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
    write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();
    let (gate, _) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
        3,
        5,
        &[0, 1, 2, 3, 4],
        "schedule-gate",
    )
    .unwrap();
    assert!(apply_file(&c, gate).unwrap().iter().all(|r| r.accepted));
    let onto_pair = registry.validators[1].public_key_hex.clone();
    let rotation =
        signed_key_rotation_batch_activating(&c, 5, &onto_pair, "move", &[0, 1, 2, 3, 4], 2)
            .unwrap();
    assert!(apply_file(&c, rotation).unwrap().iter().all(|r| r.accepted));
    commit_non_governance_block(&c);
    commit_non_governance_block(&c);
    assert_eq!(tip(&c), 4, "the activation height commits");
    let governance = c.store.read_governance().unwrap();
    assert_eq!(
        governance.refused_validator_registry_update_ids,
        [governance.validator_registry_updates[0].update_id.clone()],
        "the move onto another pair's key is refused at activation"
    );
    let registry = read_validator_registry_file(&c.dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    assert_eq!(
        registry.validators[5].public_key_hex,
        registry.validators[0].public_key_hex
    );
}
