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

#[test]
fn escrow_security_v2_signed_schedule_on_legacy_genesis() {
    let root = unique_test_dir("escrow-security-v2-governance");
    let dir = root.join("validator-0");
    let genesis = Genesis::new("escrow-security-legacy");
    assert_eq!(genesis.escrow_security_v2_activation_height, None);
    init_with_genesis(dir.clone(), "validator-0".into(), genesis.clone()).unwrap();
    let chain = initialized_chain(root, dir, 1);
    let kind = postfiat_types::GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT;
    let (batch_file, slot) = signed_amendment_batch(&chain, kind, 10, 1, &[0], "schedule").unwrap();
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    for height in [10, 11] {
        assert_eq!(
            governance_amendment_lifecycle_rejection(&batch.amendments[0], height)
                .unwrap()
                .0,
            "invalid_escrow_security_v2_activation_height"
        );
    }
    assert!(slot < 10);
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: chain.dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(
        genesis_hash(&chain.store.read_genesis().unwrap()),
        genesis_hash(&genesis)
    );
    let governance = chain.store.read_governance().unwrap();
    for rules in [
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance),
        asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::strict(),
            &genesis,
            &governance,
        ),
    ] {
        assert_eq!(rules.escrow_security_v2_activation_height, Some(10));
    }
    let mut explicit = genesis;
    explicit.escrow_security_v2_activation_height = Some(20);
    assert_eq!(
        postfiat_types::escrow_security_v2_activation_height(&explicit, &governance),
        Some(20)
    );
}

#[test]
fn dex_limit_price_signed_schedule_keeps_genesis_and_reaches_both_execution_paths() {
    let c = chain("dex-limit-price", 1);
    let kind = postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT;
    let (batch_file, slot) = signed_amendment_batch(&c, kind, 10, 1, &[0], "schedule").unwrap();
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    assert!(slot < 10);
    assert_eq!(
        governance_amendment_lifecycle_rejection(&batch.amendments[0], 10).unwrap().0,
        "invalid_dex_limit_price_v1_activation_height"
    );
    let before = c.store.read_governance().unwrap();
    assert_eq!(before.dex_limit_price_v1_activation_height(), None);
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(c.store.read_genesis().unwrap(), c.genesis);
    let governance = c.store.read_governance().unwrap();
    for rules in [
        asset_execution_compatibility_for_genesis_and_governance(&c.genesis, &governance),
        asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::strict(),
            &c.genesis,
            &governance,
        ),
    ] {
        assert_eq!(rules.dex_limit_price_v1_activation_height, Some(10));
    }
}

#[test]
fn fee_schedule_v2_signed_cutover_requires_v1_and_a_future_height() {
    let c = chain("fee-schedule", 1);
    let kind = postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT;
    let (batch_file, slot) = signed_amendment_batch(&c, kind, 10, 1, &[0], "schedule").unwrap();
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    assert!(slot < 10);
    assert_eq!(
        governance_amendment_lifecycle_rejection(&batch.amendments[0], 10).unwrap().0,
        "invalid_fee_schedule_v2_activation_height"
    );
    let before = c.store.read_governance().unwrap();
    assert_eq!(before.fee_schedule_v2_activation_height(), None);
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(c.store.read_genesis().unwrap(), c.genesis);
    let governance = c.store.read_governance().unwrap();
    for rules in [
        asset_execution_compatibility_for_genesis_and_governance(&c.genesis, &governance),
        asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::strict(),
            &c.genesis,
            &governance,
        ),
    ] {
        assert!(!rules
            .with_fee_schedule_v1_activation_height(None)
            .fee_schedule_v2_active(10));
        let active = rules.with_fee_schedule_v1_activation_height(Some(1));
        assert!(!active.fee_schedule_v2_active(9));
        assert!(active.fee_schedule_v2_active(10));
    }
}

/// Every plain amendment kind the Cobalt validation accepts, in its order, by
/// constant name (for the source comparison) and by value.
macro_rules! plain_kind_table {
    ($($kind:ident),* $(,)?) => {
        fn plain_kinds() -> Vec<&'static str> {
            vec![$(postfiat_types::$kind),*]
        }

        fn plain_kind_names() -> Vec<&'static str> {
            vec![$(stringify!($kind)),*]
        }
    };
}

plain_kind_table!(
    GOVERNANCE_KIND_VALIDATOR_SET,
    GOVERNANCE_KIND_CRYPTO_POLICY,
    GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH,
    GOVERNANCE_KIND_AUTHORITY_MODE,
    GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT,
    SOLANA_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_GOVERNANCE_BFT_QUORUM_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FASTPAY_COMMITTEE_RULES_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FASTPAY_RECOVERY_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT,
    PQ_REHEARSAL_V1,
    GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_MAX_NAV_AGE_BLOCKS,
    GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_ORCHARD_POOL_PAUSE,
    GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE,
    GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT,
    GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT,
);

/// The list above is the whole plain-kind match in the Cobalt validation:
/// adding, removing or renaming a kind there without doing the same here fails
/// this test.
#[test]
fn governance_bft_kind_list_matches_the_cobalt_whitelist() {
    let source = include_str!("../../../consensus_cobalt/src/internal_validation.rs");
    let start = source
        .rfind("    match kind {\n        GOVERNANCE_KIND_VALIDATOR_SET")
        .unwrap();
    let end = start + source[start..].find("other => Err(").unwrap();
    let arms: Vec<&str> = source[start..end]
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|token| {
            token.starts_with("GOVERNANCE_KIND_")
                || *token == "SOLANA_ACTIVATION_HEIGHT"
                || *token == "PQ_REHEARSAL_V1"
        })
        .collect();
    let names = plain_kind_names();
    let arm_set: std::collections::BTreeSet<&str> = arms.iter().copied().collect();
    let name_set: std::collections::BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(arm_set.len(), arms.len(), "duplicate arm in the Cobalt match");
    assert_eq!(name_set.len(), names.len(), "duplicate kind in plain_kinds");
    assert_eq!(arm_set, name_set);
    let values: std::collections::BTreeSet<&str> = plain_kinds().into_iter().collect();
    assert_eq!(values.len(), names.len(), "two kind constants share a value");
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

const RULE: &str = postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT;
const FIVE: &[usize] = &[0, 2, 3, 4, 5];
const BINDING: &str = "signed authorization binding mismatch";

// The CLI refuses to sign an expired authorization or a future slot. Sign the
// actual test inputs so only the binding check, not a bad signature, fails.
fn resign_rule(c: &C, file: &Path, slot: u64, expiry: u64) -> PathBuf {
    use crate::consensus_artifacts::{
        governance_amendment_authorization_signing_bytes,
        GOVERNANCE_AUTHORIZATION_SIGNATURE_CONTEXT_V2,
    };
    let mut amendment = read_governance_action_batch_file(file)
        .unwrap()
        .amendments
        .remove(0);
    let mut votes = std::mem::take(&mut amendment.signed_authorizations);
    for vote in &mut votes {
        vote.proposal_slot = slot;
        vote.expires_at_height = expiry;
        let key = validator_key_record(&c.keys, &vote.validator).unwrap();
        vote.signature_hex = bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &hex_to_bytes(&key.private_key_hex).unwrap(),
                &governance_amendment_authorization_signing_bytes(&amendment, vote).unwrap(),
                GOVERNANCE_AUTHORIZATION_SIGNATURE_CONTEXT_V2,
            )
            .unwrap(),
        );
    }
    amendment.signed_authorizations = votes;
    let batch = build_governance_action_batch(&c.genesis, vec![amendment], vec![]).unwrap();
    let path = c.root.join("resigned.batch.json");
    write_governance_action_batch_file(&path, &batch).unwrap();
    path
}

fn assert_refused_before_vote_and_apply(c: &C, bad: PathBuf, reason: &str) {
    let height = tip(c);
    let state = c.store.read_governance().unwrap();
    let proposal_file = c.root.join("proposal.json");
    let propose = |batch_file| {
        propose_batch(BatchProposalOptions {
            data_dir: c.dir.clone(),
            verify_block_log: false,
            batch_kind: Some("governance".into()),
            batch_file,
            proposal_file: proposal_file.clone(),
            view: Some(0),
            timeout_certificate_file: None,
            key_file: None,
            validator_id: None,
        })
    };
    let error = propose(bad.clone()).unwrap_err();
    assert!(error.to_string().contains(reason), "proposer: {error}");

    // Give the voter a well-formed header at the current height. It must
    // reject the batch during re-execution, before comparing state roots.
    let (good, slot) = signed_amendment_batch(c, RULE, 501, 5, FIVE, "control").unwrap();
    propose(good).unwrap();
    let vote_file = c.root.join("vote.json");
    let error = create_block_vote(BlockVoteOptions {
        data_dir: c.dir.clone(),
        verify_block_log: false,
        key_file: c.dir.join(VALIDATOR_KEYS_FILE),
        validator_id: Some(c.validators[0].clone()),
        batch_file: Some(bad.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(slot),
        vote_file: vote_file.clone(),
    })
    .unwrap_err();
    assert!(error.to_string().contains(reason), "voter: {error}");
    assert!(!vote_file.exists());
    let error = apply_batch_file(c, bad).unwrap_err();
    assert!(error.to_string().contains(reason), "apply: {error}");
    assert_eq!(tip(c), height);
    assert_eq!(c.store.read_governance().unwrap(), state);
}

#[test]
fn governance_bft_expired_vote_is_refused_at_build_vote_and_apply() {
    let c = chain("expired", 6);
    schedule_gate(&c, 1);
    let (file, slot) = signed_amendment_batch(&c, RULE, 500, 5, FIVE, "rule").unwrap();
    let expired = resign_rule(&c, &file, slot, slot - 1);
    assert_refused_before_vote_and_apply(&c, expired, BINDING);
    let last_valid = resign_rule(&c, &file, slot, slot);
    assert!(apply_batch_file(&c, last_valid).unwrap()[0].accepted);
}

#[test]
fn governance_bft_unexpired_vote_for_previous_slot_is_refused() {
    let c = chain("stale-slot", 6);
    schedule_gate(&c, 1);
    let (file, slot) = signed_amendment_batch(&c, RULE, 500, 5, FIVE, "stale").unwrap();
    let (other, _) = signed_amendment_batch(&c, RULE, 600, 5, FIVE, "other").unwrap();
    assert!(apply_batch_file(&c, other).unwrap()[0].accepted);
    assert_eq!(tip(&c), slot);
    assert_refused_before_vote_and_apply(&c, file, BINDING);
}

#[test]
fn governance_bft_prior_epoch_votes_are_refused_even_with_current_slot_and_keys() {
    let mut c = chain("stale-epoch", 6);
    schedule_gate(&c, 1);
    let (file, slot) = signed_amendment_batch(&c, RULE, 500, 5, FIVE, "rule").unwrap();
    // No voter is the rotated member. All five signatures verify against
    // the old committee at the exact slot we will use after rotation.
    let stale = resign_rule(&c, &file, slot + 1, slot + 5);
    let batch = read_governance_action_batch_file(&stale).unwrap();
    verify(&c, &batch, slot + 1, true).unwrap();
    let old_key = registry_key(&c, 1);
    let rotation = signed_rotation_batch(&c, 1, slot, FIVE, "rotate").unwrap();
    assert!(apply_batch_file(&c, rotation).unwrap()[0].accepted);
    assert_ne!(registry_key(&c, 1), old_key);
    let rotated = ml_dsa_65_keygen_from_seed(&[181; 32]);
    c.keys.validators[1].public_key_hex = bytes_to_hex(&rotated.public_key);
    c.keys.validators[1].private_key_hex = bytes_to_hex(&rotated.private_key);
    write_validator_key_file(&c.dir.join(VALIDATOR_KEYS_FILE), &c.keys).unwrap();
    assert_eq!(tip(&c), slot);
    assert_refused_before_vote_and_apply(&c, stale, BINDING);
}

#[test]
fn governance_bft_replay_and_fresh_duplicate_have_distinct_outcomes() {
    let c = chain("replay", 6);
    schedule_gate(&c, 1);
    let (raw, slot) = signed_amendment_batch(&c, RULE, 500, 5, FIVE, "original").unwrap();
    let first = apply_batch_file(&c, raw.clone()).unwrap();
    assert!(first[0].accepted);
    let state = c.store.read_governance().unwrap();
    let old = read_governance_action_batch_file(&raw).unwrap();
    assert!(verify(&c, &old, slot + 1, true)
        .unwrap_err()
        .to_string()
        .contains(BINDING));
    assert_refused_before_vote_and_apply(&c, raw, "already applied");

    let parent = c.root.join("before-duplicate");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&c.dir, &parent);
    let (fresh, next) = signed_amendment_batch(&c, RULE, 500, 5, FIVE, "duplicate").unwrap();
    assert_eq!(next, slot + 1);
    let second = apply_batch_file(&c, fresh).unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].tx_id, first[0].tx_id);
    assert!(!second[0].accepted);
    assert_eq!(second[0].code, "duplicate_amendment");
    assert_eq!(tip(&c), next);
    assert_eq!(c.store.read_governance().unwrap(), state);
    let expected = [first[0].clone(), second[0].clone()];
    assert_eq!(c.store.read_receipts().unwrap(), expected);

    // Simulate restart with the second block journaled, before its receipt
    // was appended. Recovery must retain both occurrences in commit order.
    let block = c.store.read_blocks().unwrap().blocks.pop().unwrap();
    let journal = OrderedCommitDeltaJournal {
        schema: "postfiat-ordered-commit-delta-journal-v1".into(),
        height: next,
        ledger: None,
        governance: Some(state),
        shielded: None,
        bridge: None,
        receipt_delta: second,
        ordered_batch_id: block.header.batch_id.clone(),
        archive_entry: c.store.read_batch_archive().unwrap().batches.pop().unwrap(),
        block,
        validator_registry: None,
    };
    let partial = c.root.join("after-receipt");
    super::fastpay_payment_safety::copy_fastpay_node_dir(&parent, &partial);
    let partial = NodeStore::new(&partial);
    partial.append_receipt_record(&expected[1]).unwrap();
    for recovered in [NodeStore::new(&parent), partial] {
        apply_ordered_commit_delta_journal(&recovered, &journal).unwrap();
        assert_eq!(recovered.read_receipts().unwrap(), expected);
    }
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
        retired_schemes: Default::default(),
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

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn profile_activation_never_reads_the_legacy_registry() {
    let store = NodeStore::new(unique_test_dir(
        "profile-activation-without-legacy-registry",
    ));
    let mut genesis = Genesis::new_with_validator_count("profile-activation", 6);
    let state = GovernanceState::new(6);
    assert!(live_validator_registry_after_due_updates(&store, &genesis, &state, 3).is_err());
    genesis.validator_profile = Some(postfiat_types::validator_profile::ValidatorGenesis {
        nonce_hex: String::new(),
        validators: Vec::new(),
        governance: Vec::new(),
        governance_threshold: 1,
    });
    for height in 2..=5 {
        assert!(
            live_validator_registry_after_due_updates(&store, &genesis, &state, height)
                .expect("profile activation uses the validator change journal")
                .is_none()
        );
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn retired_lane_keeps_only_members_with_an_ml_lane_key() {
    use postfiat_types::validator_profile::*;
    let mut genesis = Genesis::new_with_validator_count("profile-lane", 6);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    let (_, keys) = super::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    let action = |nonce, first_effective, change| ValidatorChange {
        nonce,
        first_effective,
        change,
        previous_roster: String::new(),
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    let mut governance = GovernanceState::new(7);
    governance.active_validators = (0..7).map(|i| format!("validator-{i}")).collect();
    governance.validator_changes = vec![
        action(
            1,
            2,
            Change::Retire {
                readiness_digest: String::new(),
                cancel_rotation_nonce: None,
            },
        ),
        action(
            2,
            3,
            Change::Admit {
                binding: Box::new(ValidatorBinding {
                    validator_id: "validator-6".into(),
                    vote_key: String::new(),
                    emergency_key: "11".repeat(EMERGENCY.public_key_len()),
                    link_key: "22".repeat(EMERGENCY.public_key_len()),
                }),
                vote_proof: None,
                emergency_proof: String::new(),
                link_proof: String::new(),
            },
        ),
    ];
    let registry = ValidatorRegistry { validators: vec![] };
    for height in [2, 3, 4] {
        let lane =
            crate::consensus_artifacts::lane_registry_at(&genesis, &governance, &registry, height)
                .unwrap();
        assert_eq!(lane.validators.len(), 6, "lane roster at height {height}");
        validate_validator_registry(&lane).unwrap();
        assert!(lane
            .validators
            .iter()
            .all(|v| v.algorithm_id == ACTIVE.algorithm_id()));
    }
    let root = unique_test_dir("retired-lane-holder");
    std::fs::create_dir_all(&root).unwrap();
    let store = NodeStore::new(&root);
    store.write_genesis(&genesis).unwrap();
    store.write_governance(&governance).unwrap();
    write_validator_registry_file(&root.join(VALIDATOR_REGISTRY_FILE), &registry).unwrap();
    let committee = postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        1,
        10_000,
        keys.iter()
            .enumerate()
            .map(|(i, (key, _, _))| (format!("validator-{i}"), bytes_to_hex(&key.public_key)))
            .collect(),
        ACTIVE,
    )
    .unwrap();
    let active = governance.active_validators.clone();
    let batch = unsigned_fastpay_recovery_governance_batch(
        &genesis,
        postfiat_types::FastPayRecoveryGovernancePayloadV1 {
            policy: postfiat_types::FastPayRecoveryPolicyV1 {
                schema: postfiat_types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
                retired_schemes: Default::default(),
                activation_height: 1,
                max_validity_blocks: 5,
                max_recovery_blocks: 5,
            },
            committee: committee.clone(),
        },
        active.clone(),
        active.clone(),
        0,
    )
    .expect("full governance roster can install the eligible lane roster");
    let bootstrap = &batch.fastpay_recovery_bootstraps[0];
    assert_eq!(bootstrap.amendment.validators, active);
    assert!(bootstrap.validate_payload_binding().is_err());
    for height in [2, 3] {
        store
            .write_chain_tip(&ChainTipState {
                schema: CHAIN_TIP_SCHEMA.into(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                height,
                block_hash: String::new(),
                state_root: String::new(),
                ordered_batch_count: 0,
                receipt_count: 0,
                history_base_height: 0,
            })
            .unwrap();
        let eligible =
            |id| crate::fastpay_recovery_node::fastpay_local_signer_eligible(&root, &committee, id);
        assert!(eligible("validator-0").unwrap());
        assert!(!eligible("validator-6").expect("admitted validator must be an unsigned holder"));
        assert!(eligible("unknown").is_err());
        let lane = crate::consensus_artifacts::lane_registry_at(
            &genesis,
            &governance,
            &registry,
            height + 1,
        )
        .unwrap();
        let lane_members = crate::consensus_artifacts::lane_validator_ids(&genesis, &lane, &active);
        verify_fastpay_committee_rules_v1(true, &active, &lane, &lane_members, bootstrap).unwrap();
        let key = crate::fastpay_recovery_node::local_fastpay_signer_public_key(
            &root,
            &committee,
            "validator-0",
        )
        .unwrap();
        assert_eq!(key, keys[0].0.public_key);
        assert!(
            crate::fastpay_recovery_node::local_fastpay_signer_public_key(
                &root,
                &committee,
                "validator-6"
            )
            .is_err()
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn signed_profile_council_cannot_apply_legacy_roster_actions() {
    use postfiat_crypto_provider::signature::{sign, verify};
    use postfiat_types::validator_profile::{
        Approval, GovernanceBatchApproval, GOVERNANCE_CONTEXT,
    };
    use serde_json::json;

    let mut genesis = Genesis::new_with_validator_count("council-scope", 6);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    let (council, _) = super::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    let domain = genesis_hash(&genesis);
    let mut state = GovernanceState::new(6);
    state.active_validators = local_validator_ids(6).unwrap();
    let before = state.clone();
    let mut common = json!({
        "chain_id": "", "genesis_hash": "", "protocol_version": 1, "instance_id": "",
        "proposal_id": "", "certificate_id": "", "proposer": "", "validators": [],
        "quorum": 0, "support": [], "votes": []
    });
    let mut amendment = common.clone();
    amendment["amendment_id"] = "".into();
    amendment["kind"] = crate::GOVERNANCE_KIND_VALIDATOR_SET.into();
    amendment["value"] = 4.into();
    for (field, value) in [
        ("schema", json!("")),
        ("update_id", json!("")),
        ("activation_height", json!(2)),
        ("previous_registry_root", json!("")),
        ("new_registry_root", json!("")),
        ("operation", json!("")),
        ("subject_node_id", json!("")),
    ] {
        common[field] = value;
    }
    let transition = json!({
        "schema":"","transition_id":"","chain_id":"","genesis_hash":"",
        "from_authority_mode":0,"to_authority_mode":0,"transition_kind":"",
        "old_registry_root":"","cobalt_lock_hash":"","trust_graph_root":"",
        "cobalt_registry_root":"","amendment_sequence":0,"activation_height":2,
        "cobalt_protocol_version":0,"authority_scope":"","validators":[],
        "approval_quorum":0,"approvals":[]
    });
    for (field, item) in [
        ("amendments", amendment),
        ("validator_registry_updates", common),
        ("cobalt_authority_transitions", transition),
    ] {
        let mut wire = json!({"batch_id": "test"});
        wire[field] = json!([item]);
        let mut batch: GovernanceActionBatch = serde_json::from_value(wire).unwrap();
        let mut approval = GovernanceBatchApproval {
            nonce: 1,
            inclusion_height: 1,
            signatures: vec![],
        };
        let message = approval
            .signing_message(&genesis, &domain, &batch, "council-0")
            .unwrap();
        let signature = sign(
            council.scheme,
            &council.private_key,
            GOVERNANCE_CONTEXT,
            &message,
        )
        .unwrap();
        verify(
            council.scheme,
            &council.public_key,
            GOVERNANCE_CONTEXT,
            &message,
            &signature,
        )
        .unwrap();
        approval.signatures.push(Approval {
            position: 0,
            signature: bytes_to_hex(&signature),
        });
        batch.profile_approval = Some(approval);
        let receipts = crate::execution_actions::execute_governance_batch_with_replay(
            &mut state,
            None,
            Some(&genesis),
            &batch,
            1,
            false,
            &[],
            None,
        );
        assert_eq!(receipts.len(), 1);
        assert!(!receipts[0].accepted, "{field}");
        assert_eq!(receipts[0].code, "governance_approval_refused");
        assert_eq!(state, before);
        assert_eq!(
            verify_governance_action_batch_id(&genesis, &batch)
                .unwrap_err()
                .to_string(),
            "profile validator roster requires a validator change",
            "{field}"
        );
    }
}

#[test]
fn dex_grid_signed_schedule_is_pair_specific_and_binds_both_execution_paths() {
    let c = chain("dex-grid", 1);
    let quote = "a".repeat(96);
    let kind = format!("dex_tick_lot_v1:PFT:{quote}:10:2");
    let (batch_file, _) = signed_amendment_batch(&c, &kind, 10, 1, &[0], "grid").unwrap();
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    assert_eq!(
        governance_amendment_lifecycle_rejection(&batch.amendments[0], 10)
            .unwrap()
            .0,
        "invalid_dex_grid_height"
    );
    let before = c.store.read_governance().unwrap();
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(c.store.read_genesis().unwrap(), c.genesis);
    let mut governance = c.store.read_governance().unwrap();
    let op = OfferTransactionOperation::OfferCreate(OfferCreateOperation {
        owner: "owner".into(),
        taker_gets_asset_id: quote.clone(),
        taker_gets_amount: 1,
        taker_pays_asset_id: "PFT".into(),
        taker_pays_amount: 10,
        expiration_height: 0,
    });
    let old = asset_execution_compatibility_for_genesis_and_governance(&c.genesis, &before);
    for rules in [
        asset_execution_compatibility_for_genesis_and_governance(&c.genesis, &governance),
        asset_execution_compatibility_with_chain_activation(
            AssetExecutionCompatibility::strict(),
            &c.genesis,
            &governance,
        ),
    ] {
        assert_ne!(old.cache_key(), rules.cache_key());
        assert!(rules.validate_offer_grid(&op, 9).is_ok());
        assert_eq!(
            rules.validate_offer_grid(&op, 10).unwrap_err().0,
            "offer_invalid_tick"
        );
    }
    assert_eq!(
        governance.dex_grid("PFT", &quote, 10),
        governance.dex_grid(&quote, "PFT", 10)
    );
    assert!(governance.dex_grid("PFT", &"b".repeat(96), 10).is_none());
    // Scheduling a later grid never changes a replay below its height.
    let first = governance.dex_grid("PFT", &quote, 10).unwrap();
    let mut next = batch.amendments[0].clone();
    next.kind = format!("dex_tick_lot_v1:PFT:{quote}:20:4");
    next.value = 20;
    governance.amendments.push(next.clone());
    assert_eq!(governance.dex_grid("PFT", &quote, 19), Some(first));
    assert_ne!(governance.dex_grid("PFT", &quote, 20), Some(first));
    next.kind = kind;
    governance.amendments.push(next);
    assert_eq!(governance.dex_grid("PFT", &quote, 20), Some(first));
}

#[test]
fn switch_regression_signed_legacy_extension_replays() {
    let c = chain("signed-extension", 1);
    let (batch_file, slot) = signed_amendment_batch(
        &c,
        postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
        10,
        1,
        &[0],
        "memo",
    )
    .unwrap();
    let batch = read_governance_action_batch_file(&batch_file).unwrap();
    let mut wire = serde_json::to_value(&batch).unwrap();
    wire["operator_note"] = serde_json::json!("archive");
    atomic_write(&batch_file, serde_json::to_vec(&wire).unwrap()).unwrap();
    let parsed = read_governance_action_batch_file(&batch_file).unwrap();
    assert_eq!(batch, parsed);
    verify(&c, &parsed, slot, false).unwrap();
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    assert!(receipts[0].accepted, "{receipts:?}");
    let tip = c.store.read_chain_tip().unwrap();
    crate::cobalt_authority::TEST_RELEASE.set(Some(slot + 1));
    let replay = verify_blocks(NodeOptions { data_dir: c.dir.clone() }).unwrap();
    crate::cobalt_authority::TEST_RELEASE.set(None);
    assert_eq!(replay.tip_hash, tip.block_hash);
    assert_eq!(replay.state_root, tip.state_root);
}

fn signed_upgrade_batch(extra_field: bool) -> io::Result<()> {
    let c = chain("wire-upgrade", 1);
    let kind = postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT;
    let (path, slot) = signed_amendment_batch(&c, kind, 10, 1, &[0], "schedule")?;
    let original = read_governance_action_batch_file(&path)?;
    verify(&c, &original, slot, false)?;
    let canonical = serde_json::to_string(&original)?;
    assert!(!canonical.contains("validator_decision_"));
    if extra_field {
        let mut input = serde_json::to_value(&original)?;
        input["operator_note"] = "scheduled".into();
        atomic_write(&path, serde_json::to_vec_pretty(&input)?)?;
    }
    let decoded = read_governance_action_batch_file(&path)?;
    verify_governance_action_batch_id(&c.genesis, &decoded)?;
    verify(&c, &decoded, slot, false)?;
    assert_eq!(decoded.batch_id, original.batch_id);
    assert!(
        canonical_governance_replay_batch_payload_json(BATCH_KIND_GOVERNANCE, &path)? == canonical
    );
    let rows = apply_governance_batch(ApplyBatchOptions {
        data_dir: c.dir.clone(),
        batch_file: path,
        certificate_file: None,
    })?;
    assert!(rows.len() == 1 && rows[0].accepted);
    let archive = c.store.read_batch_archive()?;
    let entry = archive
        .find(BATCH_KIND_GOVERNANCE, &original.batch_id)
        .unwrap();
    assert!(entry.payload_json == canonical);
    assert_eq!(
        entry.payload_hash,
        batch_archive_payload_hash(
            &c.genesis,
            BATCH_KIND_GOVERNANCE,
            &original.batch_id,
            &canonical
        )?
    );
    assert!(
        verify_blocks(NodeOptions {
            data_dir: c.dir.clone()
        })?
        .verified
    );
    Ok(())
}

#[test]
fn policy_upgrade_legacy_writer() -> io::Result<()> {
    signed_upgrade_batch(false)
}

#[test]
fn policy_upgrade_legacy_reader_with_metadata() -> io::Result<()> {
    signed_upgrade_batch(true)
}

#[test]
#[ignore = "requires two node builds with identical features"]
fn policy_upgrade_cross_version_governance() -> io::Result<()> {
    use std::process::Command;

    let old = std::env::var_os("POSTFIAT_TEST_MAIN_NODE").expect("main node");
    let new = std::env::var_os("POSTFIAT_TEST_HEAD_NODE").expect("upgrade node");
    let c = chain("wire-cross-version", 1);
    let kind = postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT;
    let (path, _) = signed_amendment_batch(&c, kind, 10, 1, &[0], "schedule")?;
    let original = read_governance_action_batch_file(&path)?;
    let mut extended = serde_json::to_value(&original)?;
    extended["operator_note"] = "scheduled".into();
    let annotated = c.root.join("annotated.json");
    atomic_write(&annotated, serde_json::to_vec_pretty(&extended)?)?;

    // Each reader receives the same initial state and input file.
    let mut expected = None;
    for (input, name) in [(&path, "plain"), (&annotated, "annotated")] {
        for (writer, label, reader) in [(&old, "main", &new), (&new, "upgrade", &old)] {
            let dir = c.root.join(format!("{name}-{label}"));
            super::fastpay_payment_safety::copy_fastpay_node_dir(&c.dir, &dir);
            let result = Command::new(writer)
                .args(["apply-governance-batch", "--data-dir"])
                .arg(&dir)
                .arg("--batch-file")
                .arg(input)
                .output()?;
            assert!(result.status.success(), "{label} refused {name}");
            let rows: Vec<Receipt> = serde_json::from_slice(&result.stdout)?;
            assert!(rows.len() == 1 && rows[0].accepted);
            let store = NodeStore::new(&dir);
            let archive = store.read_batch_archive()?;
            let entry = archive
                .find(BATCH_KIND_GOVERNANCE, &original.batch_id)
                .unwrap();
            assert!(entry.payload_json == serde_json::to_string(&original)?);
            let identity = (
                entry.payload_hash.clone(),
                store.read_chain_tip()?.state_root,
            );
            assert_eq!(expected.get_or_insert_with(|| identity.clone()), &identity);
            let replay = Command::new(reader)
                .args(["verify-state", "--data-dir"])
                .arg(&dir)
                .output()?;
            assert!(
                replay.status.success(),
                "peer could not replay {name} from {label}"
            );
            let report: serde_json::Value = serde_json::from_slice(&replay.stdout)?;
            assert_eq!(report["verified"], true);
            println!("{label} committed {name}, archive and state matched, peer replayed");
        }
    }
    Ok(())
}
