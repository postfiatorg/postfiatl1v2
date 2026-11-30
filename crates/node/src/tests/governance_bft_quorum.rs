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
        postfiat_types::GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
        postfiat_types::PQ_REHEARSAL_V1,
        postfiat_types::GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS,
        postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
        postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT,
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
        for value in [1_000u32, 1, 2, 0, 3] {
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
