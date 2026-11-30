use super::*;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Barrier, Mutex};

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "pf-signer-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        super::test_roots::register(&p);
        Self(p)
    }
    fn state(&self) -> PathBuf {
        self.0.join("state")
    }
    fn open(&self, initialize: bool) -> SignerGuard {
        SignerGuard::open(
            &self.state(),
            initialize,
            vec!["test-key".into()],
            initialize.then(domain),
            None,
        )
        .unwrap()
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn public() -> ValidatorPublicKey {
    ValidatorPublicKey {
        node_id: "validator-0".into(),
        algorithm_id: ML_DSA_65_ALGORITHM.into(),
        public_key_hex: "ab".repeat(1952),
    }
}
fn vote(height: u64, view: u64, phase: ConsensusV2Phase) -> ConsensusV2Vote {
    ConsensusV2Vote {
        schema: "postfiat-consensus-vote-v2".into(),
        domain: ConsensusV2Domain {
            schema: "postfiat-consensus-domain-v2".into(),
            chain_id: "guard-test".into(),
            genesis_hash: "a".repeat(96),
            protocol_version: 1,
            committee_epoch: 1,
            committee_root: "b".repeat(96),
        },
        round: ConsensusV2Round { height, view },
        phase,
        block: None,
        validator: "validator-0".into(),
        signature: ConsensusV2Signature {
            algorithm_id: ML_DSA_65_ALGORITHM.into(),
            signer: "validator-0".into(),
            public_key_hex: public().public_key_hex,
            signature_hex: "00".into(),
        },
    }
}
fn bytes(v: &ConsensusV2Vote) -> Vec<u8> {
    consensus_v2_vote_signing_bytes(v).unwrap()
}

#[test]
fn guard_persists_before_signing_and_refuses_conflict_after_restart() {
    let d = Directory::new();
    let p = public();
    let v = vote(9, 2, ConsensusV2Phase::Prepare);
    let mut guard = d.open(true);
    guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&v))
        .unwrap();
    drop(guard); // Crash after reservation and before signature is equally safe.
    let mut guard = d.open(false);
    guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&v))
        .unwrap();
    let mut conflict = v.clone();
    conflict.domain.committee_root = "c".repeat(96);
    assert!(guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&conflict))
        .unwrap_err()
        .to_string()
        .contains("double_sign"));
    conflict.domain.protocol_version = 2;
    assert!(guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&conflict))
        .is_err());
    guard
        .reserve(
            &p,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(10, 0, ConsensusV2Phase::Prepare)),
        )
        .unwrap();
    assert!(guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&v))
        .unwrap_err()
        .to_string()
        .contains("stale_round"));
}

#[test]
fn guard_serializes_conflicting_concurrent_requests() {
    let d = Directory::new();
    let shared = Arc::new(Mutex::new(d.open(true)));
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|i| {
            let shared = shared.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut v = vote(1, 0, ConsensusV2Phase::Prepare);
                v.domain.committee_root = if i == 0 { "b" } else { "c" }.repeat(96);
                barrier.wait();
                shared
                    .lock()
                    .unwrap()
                    .reserve(&public(), CONSENSUS_V2_VOTE_CONTEXT, &bytes(&v))
                    .is_ok()
            })
        })
        .collect();
    assert_eq!(
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .filter(|v| *v)
            .count(),
        1
    );
}

#[test]
fn guard_separates_phase_but_refuses_another_chain_and_key_aliases() {
    let d = Directory::new();
    let mut guard = d.open(true);
    let p = public();
    let v = vote(3, 0, ConsensusV2Phase::Prepare);
    guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&v))
        .unwrap();
    guard
        .reserve(
            &p,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(3, 0, ConsensusV2Phase::Precommit)),
        )
        .unwrap();
    // The guard is bound to one domain: another chain is refused, never a
    // fresh family (this assertion accepted it before domain binding).
    let mut other_chain = v.clone();
    other_chain.domain.chain_id = "another-chain".into();
    assert!(guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&other_chain))
        .unwrap_err()
        .to_string()
        .contains("validator_signer_domain_refused"));
    let mut alias = p.clone();
    alias.node_id = "alias".into();
    let mut other_id = v.clone();
    other_id.validator = alias.node_id.clone();
    assert!(guard
        .reserve(&alias, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&other_id))
        .unwrap_err()
        .to_string()
        .contains("double_sign"));
    alias.public_key_hex.make_ascii_uppercase();
    assert!(guard
        .reserve(&alias, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&other_id))
        .is_err());
}

#[test]
fn guard_refuses_missing_corrupt_reinitialized_or_shared_state() {
    let d = Directory::new();
    let guard = d.open(true);
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
    assert!(SignerGuard::open(
        &d.state(),
        true,
        vec!["test-key".into()],
        Some(domain()),
        None
    )
    .is_err());
    drop(guard);
    assert!(SignerGuard::open(&d.state(), false, vec!["other-key".into()], None, None).is_err());
    std::fs::write(d.state().join("state.json"), b"{torn").unwrap();
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
    std::fs::remove_file(d.state().join("state.json")).unwrap();
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
}

#[test]
fn guard_poisoned_after_a_failed_durable_write_never_authorizes_a_signature() {
    let d = Directory::new();
    let mut guard = d.open(true);
    std::fs::remove_file(d.state().join("state.json")).unwrap();
    std::fs::create_dir(d.state().join("state.json")).unwrap(); // atomic rename must fail
    let msg = bytes(&vote(1, 0, ConsensusV2Phase::Prepare));
    assert!(guard
        .reserve(&public(), CONSENSUS_V2_VOTE_CONTEXT, &msg)
        .is_err());
    std::fs::remove_dir(d.state().join("state.json")).unwrap();
    assert!(!guard.available());
    assert!(guard
        .reserve(&public(), CONSENSUS_V2_VOTE_CONTEXT, &msg)
        .is_err());
    assert!(guard
        .reserve(&public(), TRANSPORT_AUTH_CONTEXT, b"transport")
        .is_err());
}

#[test]
fn guard_refuses_symlink_and_world_readable_state() {
    let d = Directory::new();
    drop(d.open(true));
    let path = d.state().join("state.json");
    let moved = d.0.join("moved.json");
    std::fs::rename(&path, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &path).unwrap();
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
    std::fs::remove_file(&path).unwrap();
    std::fs::rename(&moved, &path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
}

#[test]
fn guard_refuses_writable_ancestors_and_valid_json_checksum_tampering() {
    let d = Directory::new();
    drop(d.open(true));
    std::fs::set_permissions(&d.0, std::fs::Permissions::from_mode(0o770)).unwrap();
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
    std::fs::set_permissions(&d.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = d.state().join("state.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    state["state"]["schema"] = "another-schema".into();
    std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
}

#[test]
fn decoder_refuses_malformed_trailing_and_spoofed_identity() {
    let v = vote(1, 0, ConsensusV2Phase::Prepare);
    let mut msg = bytes(&v);
    msg.extend_from_slice(b"round.height=2\n");
    assert!(decode_slot(&public(), CONSENSUS_V2_VOTE_CONTEXT, &msg).is_err());
    let mut bad = v.clone();
    bad.validator = "validator-1".into();
    assert!(decode_slot(&public(), CONSENSUS_V2_VOTE_CONTEXT, &bytes(&bad)).is_err());
    assert!(decode_slot(&public(), CONSENSUS_V2_VOTE_CONTEXT, b"schema=99999:x").is_err());
    assert!(decode_slot(
        &public(),
        BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
        b"arbitrary bytes"
    )
    .is_err());
}

#[test]
fn decoder_uses_outer_round_with_nested_qc_and_both_optional_roots() {
    let v = vote(9, 3, ConsensusV2Phase::Prepare);
    let block = ConsensusV2BlockRef {
        height: 9,
        block_id: "a".repeat(96),
        parent_block_id: "b".repeat(96),
        payload_hash: "c".repeat(96),
        state_root: "d".repeat(96),
        bridge_exit_root: Some("e".repeat(96)),
        pftl_uniswap_receipt_root: Some("f".repeat(96)),
        external_lane_export_root: None,
    };
    let qc = ConsensusV2QcRef {
        certificate_id: "a".repeat(96),
        round: ConsensusV2Round {
            height: 8,
            view: 99,
        },
        phase: ConsensusV2Phase::Precommit,
        block: block.clone(),
    };
    let proposal = ConsensusV2Proposal {
        schema: "postfiat-consensus-proposal-v2".into(),
        domain: v.domain.clone(),
        round: v.round,
        block,
        valid_qc: Some(qc.clone()),
        timeout_certificate_id: Some("b".repeat(96)),
        proposer: v.validator.clone(),
        signature: v.signature.clone(),
    };
    let slot = decode_slot(
        &public(),
        CONSENSUS_V2_PROPOSAL_CONTEXT,
        &consensus_v2_proposal_signing_bytes(&proposal).unwrap(),
    )
    .unwrap();
    assert_eq!((slot.height, slot.view), (9, 3));
    let timeout = ConsensusV2TimeoutVote {
        schema: "postfiat-consensus-timeout-vote-v2".into(),
        domain: v.domain,
        round: v.round,
        phase: v.phase,
        high_qc: Some(qc),
        validator: v.validator,
        signature: v.signature,
    };
    let slot = decode_slot(
        &public(),
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &consensus_v2_timeout_vote_signing_bytes(&timeout).unwrap(),
    )
    .unwrap();
    assert_eq!((slot.height, slot.view), (9, 3));
}

#[test]
fn decoder_matches_every_legacy_runtime_encoder_variant() {
    use crate::consensus_artifacts::{
        block_certificate_vote_message, block_proposal_signature_message,
        block_timeout_vote_message,
    };
    use crate::storage_commit::BlockEvidence;
    let genesis = Genesis::new("guard-legacy");
    let root = "a".repeat(96);
    let fence: postfiat_types::FastPayVersionFenceV1 = serde_json::from_value(serde_json::json!({
        "schema":"postfiat-fastpay-version-fence-v1", "operation":"transfer",
        "origin":"ordered_recovery", "committee_epoch":1, "registry_root":root,
        "lock_id":root, "inputs":[{"id":"owned", "version":0}],
        "decision":"cancelled", "decided_at_height":8,
        "next_versions":[{"id":"owned", "version":1}]
    }))
    .unwrap();
    let effects = [fence];
    let check = |context: &[u8], message: Vec<u8>| {
        let slot = decode_slot(&public(), context, &message).unwrap();
        assert_eq!((slot.height, slot.view), (9, 3));
        assert_eq!(slot.chain_id, genesis.chain_id);
    };
    // Variants 4 and 5 carry the external-lane export root, without and with
    // the other two roots.
    for variant in 0..6 {
        let evidence = BlockEvidence {
            height: 9,
            view: 3,
            parent_hash: &root,
            proposer: "validator-0",
            batch_kind: "transparent",
            batch_id: &root,
            state_root: &root,
            bridge_exit_root: (2..=3)
                .contains(&variant)
                .then_some(root.as_str())
                .or((variant == 5).then_some(root.as_str())),
            pftl_uniswap_receipt_root: (variant == 3 || variant == 5).then_some(root.as_str()),
            external_lane_export_root: (variant >= 4).then_some(root.as_str()),
            receipt_ids: &[],
            fastpay_pre_state_effects: if variant >= 1 { &effects } else { &[] },
        };
        for registry in ["", root.as_str()] {
            check(
                BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                block_certificate_vote_message(&genesis, &evidence, "validator-0", true, registry)
                    .unwrap(),
            );
        }
        let proposal = BlockProposalFile {
            schema: "postfiat-block-proposal-v1".into(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            block_height: 9,
            view: 3,
            parent_hash: root.clone(),
            proposer: "validator-0".into(),
            batch_kind: "transparent".into(),
            batch_id: root.clone(),
            payload_hash: root.clone(),
            state_root: root.clone(),
            bridge_exit_root: evidence.bridge_exit_root.map(str::to_string),
            pftl_uniswap_receipt_root: evidence.pftl_uniswap_receipt_root.map(str::to_string),
            external_lane_export_root: evidence.external_lane_export_root.map(str::to_string),
            receipt_count: 0,
            receipt_ids: vec![],
            fastpay_pre_state_effects: evidence.fastpay_pre_state_effects.to_vec(),
            signature: None,
        };
        check(
            BLOCK_PROPOSAL_SIGNATURE_CONTEXT,
            block_proposal_signature_message(&proposal).unwrap(),
        );
    }
    for registry in ["", root.as_str()] {
        check(
            BLOCK_TIMEOUT_SIGNATURE_CONTEXT,
            block_timeout_vote_message(&genesis, 9, 3, &root, "validator-0", registry).unwrap(),
        );
    }
}

fn domain() -> GuardDomain {
    GuardDomain {
        chain_id: "guard-test".into(),
        genesis_hash: "a".repeat(96),
    }
}

#[test]
fn initialization_floor_refuses_earlier_rounds_of_its_domain_across_restart() {
    let d = Directory::new();
    let p = public();
    let open = |initialize: bool, floor| {
        SignerGuard::open(
            &d.state(),
            initialize,
            vec!["test-key".into()],
            initialize.then(domain),
            floor,
        )
    };
    assert!(open(true, Some(0)).is_err());
    let mut guard = open(true, Some(10)).unwrap();
    for view in [0, 7, u64::MAX] {
        assert!(guard
            .reserve(
                &p,
                CONSENSUS_V2_VOTE_CONTEXT,
                &bytes(&vote(9, view, ConsensusV2Phase::Prepare))
            )
            .unwrap_err()
            .to_string()
            .contains("validator_signer_stale_round"));
    }
    drop(guard);
    // A floor is never set or changed on restart.
    assert!(open(false, Some(11)).is_err());
    let mut guard = open(false, None).unwrap();
    for phase in [ConsensusV2Phase::Prepare, ConsensusV2Phase::Precommit] {
        assert!(guard
            .reserve(
                &p,
                CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
                &timeout_bytes(9, 3, phase)
            )
            .unwrap_err()
            .to_string()
            .contains("validator_signer_stale_round"));
    }
    guard
        .reserve(
            &p,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(10, 0, ConsensusV2Phase::Prepare)),
        )
        .unwrap();
}

fn timeout_bytes(height: u64, view: u64, phase: ConsensusV2Phase) -> Vec<u8> {
    let v = vote(height, view, phase);
    consensus_v2_timeout_vote_signing_bytes(&ConsensusV2TimeoutVote {
        schema: "postfiat-consensus-timeout-vote-v2".into(),
        domain: v.domain,
        round: v.round,
        phase: v.phase,
        high_qc: None,
        validator: v.validator,
        signature: v.signature,
    })
    .unwrap()
}

#[test]
fn guard_is_bound_to_its_initialized_domain_and_checks_it_on_open() {
    let d = Directory::new();
    let p = public();
    let open = |initialize: bool, domain: Option<GuardDomain>| {
        SignerGuard::open(
            &d.state(),
            initialize,
            vec!["test-key".into()],
            domain,
            None,
        )
    };
    assert!(open(true, None)
        .err()
        .expect("initialization needs a domain")
        .to_string()
        .contains("--chain-id"));
    let mut guard = open(true, Some(domain())).unwrap();
    for (chain_id, genesis_hash) in [("bogus", "a".repeat(96)), ("guard-test", "b".repeat(96))] {
        let mut foreign = vote(5, 0, ConsensusV2Phase::Prepare);
        foreign.domain.chain_id = chain_id.into();
        foreign.domain.genesis_hash = genesis_hash;
        assert!(guard
            .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&foreign))
            .unwrap_err()
            .to_string()
            .contains("validator_signer_domain_refused"));
    }
    // A refused foreign request leaves no family and no floor behind.
    guard
        .reserve(
            &p,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(5, 0, ConsensusV2Phase::Prepare)),
        )
        .unwrap();
    drop(guard);
    let mut other = domain();
    other.genesis_hash = "c".repeat(96);
    assert!(open(false, Some(other))
        .err()
        .expect("another domain on restart")
        .to_string()
        .contains("validator_signer_state_domain_mismatch"));
    assert!(open(false, Some(domain())).is_ok());
}

#[test]
fn open_removes_temporaries_a_crash_left_before_rename() {
    let d = Directory::new();
    let p = public();
    let mut guard = d.open(true);
    guard
        .reserve(
            &p,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(4, 0, ConsensusV2Phase::Prepare)),
        )
        .unwrap();
    drop(guard);
    let stale = d.state().join("state.4242.1793000000000000000.tmp");
    std::fs::write(&stale, b"{torn").unwrap();
    let keep = d.state().join("unrelated.tmp");
    std::fs::write(&keep, b"").unwrap();
    let mut guard = d.open(false);
    assert!(!stale.exists());
    assert!(keep.exists());
    // The committed state, not the temporary, was loaded.
    assert!(guard
        .reserve(
            &p,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(3, 0, ConsensusV2Phase::Prepare))
        )
        .unwrap_err()
        .to_string()
        .contains("validator_signer_stale_round"));
}

fn reserve_code(guard: &mut SignerGuard, context: &[u8], message: &[u8]) -> Result<(), String> {
    guard
        .reserve(&public(), context, message)
        .map_err(|error| error.to_string())
}

/// The node's cross-phase rule (`require_consensus_v2_monotone_round`): once
/// any consensus-v2 vote phase signed round r, no vote phase signs below r.
/// The signer keeps it itself, across a restart, so a node that lost or
/// rewrote its own safety file cannot ask for an older-round vote.
#[test]
fn guard_refuses_a_vote_below_a_round_another_phase_signed() {
    let d = Directory::new();
    let mut guard = d.open(true);
    let vote_bytes = |h, v, phase| bytes(&vote(h, v, phase));
    reserve_code(
        &mut guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(7, 4, ConsensusV2Phase::Prepare),
    )
    .unwrap();
    drop(guard);
    let mut guard = d.open(false);
    for (context, message) in [
        (
            CONSENSUS_V2_VOTE_CONTEXT,
            vote_bytes(7, 3, ConsensusV2Phase::Prepare),
        ),
        (
            CONSENSUS_V2_VOTE_CONTEXT,
            vote_bytes(7, 3, ConsensusV2Phase::Precommit),
        ),
        (
            CONSENSUS_V2_VOTE_CONTEXT,
            vote_bytes(6, 9, ConsensusV2Phase::Prepare),
        ),
        (
            CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
            timeout_bytes(7, 3, ConsensusV2Phase::Precommit),
        ),
    ] {
        let error = reserve_code(&mut guard, context, &message).unwrap_err();
        assert!(error.contains("validator_signer_stale_round"), "{error}");
    }
    // The same round and later rounds still sign in every phase.
    reserve_code(
        &mut guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &vote_bytes(7, 4, ConsensusV2Phase::Prepare),
    )
    .unwrap();
    reserve_code(
        &mut guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &vote_bytes(7, 4, ConsensusV2Phase::Precommit),
    )
    .unwrap();
    reserve_code(
        &mut guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &vote_bytes(7, 5, ConsensusV2Phase::Prepare),
    )
    .unwrap();
    // Precommit at (7,4) is now below prepare at (7,5) for a new request.
    let error = reserve_code(
        &mut guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(7, 4, ConsensusV2Phase::Precommit),
    )
    .unwrap_err();
    assert!(error.contains("validator_signer_stale_round"), "{error}");
}

/// The node signs one timeout vote per round (`highest_timeout_round >=
/// round` refuses). The signer keeps one per round whatever the phase; the
/// identical request is still answered.
#[test]
fn guard_signs_one_timeout_vote_per_round_whatever_its_phase() {
    let d = Directory::new();
    let mut guard = d.open(true);
    let prepare = timeout_bytes(3, 1, ConsensusV2Phase::Prepare);
    reserve_code(&mut guard, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, &prepare).unwrap();
    reserve_code(&mut guard, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, &prepare).unwrap();
    let error = reserve_code(
        &mut guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(3, 1, ConsensusV2Phase::Precommit),
    )
    .unwrap_err();
    assert!(error.contains("validator_signer_double_sign"), "{error}");
    reserve_code(
        &mut guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(3, 2, ConsensusV2Phase::Precommit),
    )
    .unwrap();
}

/// The cross-phase rule covers consensus-v2 votes only: a legacy block
/// certificate vote keeps its own family and is not refused by it.
#[test]
fn guard_cross_phase_rule_leaves_other_contexts_alone() {
    let d = Directory::new();
    let mut guard = d.open(true);
    reserve_code(
        &mut guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(8, 0, ConsensusV2Phase::Precommit)),
    )
    .unwrap();
    // A legacy block-certificate vote at a lower height is its own family.
    let legacy = serde_json::to_vec(&serde_json::json!([
        "guard-test",
        "a".repeat(96),
        1,
        2,
        0,
        "b".repeat(96),
        "validator-0",
        "transparent",
        "c".repeat(96),
        "d".repeat(96),
        [],
        "validator-0",
        true
    ]))
    .unwrap();
    reserve_code(&mut guard, BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, &legacy).unwrap();
}

pub(super) mod fastpay_rule {
    use super::*;
    use postfiat_types as types;

    fn domain_v3() -> types::OwnedCertificateDomain {
        types::OwnedCertificateDomain {
            schema: types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.to_string(),
            chain_id: "guard-test".into(),
            genesis_hash: "a".repeat(96),
            protocol_version: 1,
            registry_id: "r".repeat(96),
        }
    }

    pub(super) fn order(input: &str, version: u64, to: &str) -> types::OwnedTransferOrderV3 {
        let mut order = types::OwnedTransferOrderV3 {
            domain: domain_v3(),
            recovery: types::FastPayOrderRecoveryV1 {
                schema: types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                committee_epoch: 1,
                lock_id: String::new(),
                valid_from_height: 2,
                expires_at_height: 6,
                recovery_closes_at_height: 10,
            },
            inputs: vec![types::OwnedObjectRef {
                id: input.to_string(),
                version,
            }],
            outputs: vec![types::OwnedOutputSpec {
                owner_pubkey_hex: to.to_string(),
                value: 99,
                asset: "PFT".to_string(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        order.recovery.lock_id = types::fastpay_transfer_lock_id_v1(&order);
        order
    }

    fn vote(guard: &mut SignerGuard, order: &types::OwnedTransferOrderV3) -> Result<(), String> {
        guard
            .reserve_fastpay(
                &public(),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                &postfiat_execution::owned_transfer_v3_signing_bytes(order),
                Some(&serde_json::to_string(order).unwrap()),
            )
            .map_err(|error| error.to_string())
    }

    fn ack(lock_id: &str, order_digest: &str, certificate: char) -> types::FastPayApplyAckV1 {
        types::FastPayApplyAckV1 {
            schema: types::FASTPAY_APPLY_ACK_SCHEMA_V1.to_string(),
            domain: domain_v3(),
            committee_epoch: 1,
            lock_id: lock_id.to_string(),
            order_digest: order_digest.to_string(),
            certificate_digest: certificate.to_string().repeat(96),
            terminal_state_digest: "d".repeat(96),
            validator_id: "validator-0".into(),
            signature_hex: String::new(),
        }
    }

    fn sign_ack(guard: &mut SignerGuard, ack: &types::FastPayApplyAckV1) -> Result<(), String> {
        guard
            .reserve_fastpay(
                &public(),
                postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
                &postfiat_execution::fastpay_apply_ack_signing_bytes_v1(ack).unwrap(),
                Some(&serde_json::to_string(ack).unwrap()),
            )
            .map_err(|error| error.to_string())
    }

    fn status(
        lock_id: &str,
        decision: Option<types::FastPayRecoveryDecisionV1>,
        observed_height: u64,
    ) -> types::FastPayFenceStatusV2 {
        let terminal = decision.is_some();
        types::FastPayFenceStatusV2 {
            schema: types::FASTPAY_FENCE_STATUS_SCHEMA_V2.to_string(),
            chain_id: "guard-test".into(),
            genesis_hash: "a".repeat(96),
            protocol_version: 1,
            committee_epoch: 1,
            registry_root: "b".repeat(96),
            lock_id: lock_id.to_string(),
            decision,
            operation: terminal.then_some(types::FastPayOperationKindV1::Transfer),
            fence_digest: terminal.then(|| "d".repeat(96)),
            anchored_at_or_before_height: terminal.then_some(observed_height),
            observed_height,
            validator_id: "validator-0".into(),
            signature_hex: String::new(),
        }
    }

    fn sign_status(
        guard: &mut SignerGuard,
        status: &types::FastPayFenceStatusV2,
    ) -> Result<(), String> {
        guard
            .reserve_fastpay(
                &public(),
                types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
                &status.signing_bytes().unwrap(),
                Some(&serde_json::to_string(status).unwrap()),
            )
            .map_err(|error| error.to_string())
    }

    /// The node's rule, kept by the signer across a restart: one order per
    /// owned input version. The identical order is answered again.
    #[test]
    fn one_order_per_input_version_survives_a_restart() {
        let d = Directory::new();
        let mut guard = d.open(true);
        let first = order("obj-1", 3, "alice");
        vote(&mut guard, &first).unwrap();
        vote(&mut guard, &first).unwrap();
        drop(guard);
        let mut guard = d.open(false);
        assert_eq!(guard.fastpay_entries(), 2);
        vote(&mut guard, &first).unwrap();
        let error = vote(&mut guard, &order("obj-1", 3, "mallory")).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        // The next version of the same object is another input.
        vote(&mut guard, &order("obj-1", 4, "mallory")).unwrap();
    }

    /// The signed bytes must be the payload's encoding, and a v3 lock id
    /// must be the order's own.
    #[test]
    fn payload_must_encode_the_message_and_carry_its_own_lock_id() {
        let d = Directory::new();
        let mut guard = d.open(true);
        let honest = order("obj-2", 1, "alice");
        let other = order("obj-2", 1, "mallory");
        let error = guard
            .reserve_fastpay(
                &public(),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&other),
                Some(&serde_json::to_string(&honest).unwrap()),
            )
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("validator_signer_message_invalid"),
            "{error}"
        );
        let mut forged = other.clone();
        forged.recovery.lock_id = honest.recovery.lock_id.clone();
        let error = vote(&mut guard, &forged).unwrap_err();
        assert!(
            error.contains("validator_signer_message_invalid"),
            "{error}"
        );
        let error = guard
            .reserve_fastpay(
                &public(),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&honest),
                None,
            )
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("validator_signer_payload_missing"),
            "{error}"
        );
        let mut foreign = order("obj-2", 1, "alice");
        foreign.domain.chain_id = "another-chain".into();
        foreign.recovery.lock_id = types::fastpay_transfer_lock_id_v1(&foreign);
        let error = vote(&mut guard, &foreign).unwrap_err();
        assert!(error.contains("validator_signer_domain_refused"), "{error}");
        // None of the refusals recorded anything.
        assert_eq!(guard.fastpay_entries(), 0);
        vote(&mut guard, &other).unwrap();
    }

    /// Owned-lane v2 orders and FastPay v3 orders share the table, as the
    /// node's lock table does.
    #[test]
    fn v2_and_v3_orders_share_one_input_table() {
        let d = Directory::new();
        let mut guard = d.open(true);
        let mut v2_domain = domain_v3();
        v2_domain.schema = "postfiat-owned-certificate-domain-v2".into();
        let v2 = types::OwnedTransferOrder {
            domain: v2_domain,
            inputs: vec![types::OwnedObjectRef {
                id: "obj-3".into(),
                version: 1,
            }],
            outputs: vec![types::OwnedOutputSpec {
                owner_pubkey_hex: "alice".into(),
                value: 99,
                asset: "PFT".into(),
            }],
            fee: 1,
            nonce: 1,
            memos: Vec::new(),
        };
        guard
            .reserve_fastpay(
                &public(),
                postfiat_execution::OWNED_TRANSFER_CONTEXT,
                &postfiat_execution::owned_transfer_signing_bytes(&v2),
                Some(&serde_json::to_string(&v2).unwrap()),
            )
            .unwrap();
        let error = vote(&mut guard, &order("obj-3", 1, "alice")).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
    }

    /// Acknowledgements and fence statuses: one terminal answer per lock,
    /// consistent with the order voted for; no vote after a cancellation;
    /// no "not terminal" at or above a height signed terminal.
    #[test]
    fn terminal_answers_stay_consistent_per_lock() {
        let d = Directory::new();
        let mut guard = d.open(true);
        let voted = order("obj-4", 1, "alice");
        let lock = voted.recovery.lock_id.clone();
        let digest = postfiat_execution::fastpay_transfer_order_digest_v3(&voted);
        vote(&mut guard, &voted).unwrap();
        sign_status(&mut guard, &status(&lock, None, 3)).unwrap();
        let error = sign_ack(&mut guard, &ack(&lock, &"9".repeat(96), 'c')).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        sign_ack(&mut guard, &ack(&lock, &digest, 'c')).unwrap();
        sign_ack(&mut guard, &ack(&lock, &digest, 'c')).unwrap();
        let error = sign_ack(&mut guard, &ack(&lock, &digest, 'e')).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        let confirmed = types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: digest.clone(),
            certificate_digest: "c".repeat(96),
        };
        sign_status(&mut guard, &status(&lock, Some(confirmed.clone()), 5)).unwrap();
        sign_status(&mut guard, &status(&lock, Some(confirmed), 9)).unwrap();
        drop(guard);
        let mut guard = d.open(false);
        sign_status(&mut guard, &status(&lock, None, 4)).unwrap();
        let error = sign_status(&mut guard, &status(&lock, None, 5)).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        let error = sign_status(
            &mut guard,
            &status(&lock, Some(types::FastPayRecoveryDecisionV1::Cancelled), 9),
        )
        .unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");

        let cancelled = order("obj-5", 1, "alice");
        sign_status(
            &mut guard,
            &status(
                &cancelled.recovery.lock_id,
                Some(types::FastPayRecoveryDecisionV1::Cancelled),
                7,
            ),
        )
        .unwrap();
        let error = vote(&mut guard, &cancelled).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
    }

    /// A torn final line was never followed by a signature and is cut off;
    /// any other damaged line refuses to open.
    #[test]
    fn fastpay_record_cuts_a_torn_tail_and_refuses_tampering() {
        let d = Directory::new();
        let mut guard = d.open(true);
        let first = order("obj-6", 1, "alice");
        vote(&mut guard, &first).unwrap();
        drop(guard);
        let wal = d.state().join("fastpay.wal");
        let mut bytes = std::fs::read(&wal).unwrap();
        bytes.extend_from_slice(b"{\"schema\":\"torn");
        std::fs::write(&wal, &bytes).unwrap();
        let mut guard = d.open(false);
        let error = vote(&mut guard, &order("obj-6", 1, "mallory")).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        drop(guard);
        let text = std::fs::read_to_string(&wal).unwrap();
        assert!(text.ends_with('\n'));
        std::fs::write(&wal, text.replace("obj-6", "obj-7")).unwrap();
        let error = SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None)
            .err()
            .expect("tampered record")
            .to_string();
        assert!(error.contains("validator_signer_state_invalid"), "{error}");
    }
}

/// A key that voted on FastPay before it moved: the node's lock table is
/// imported at initialization, and a conflicting order is refused at once.
#[test]
fn imported_owned_locks_refuse_a_conflicting_order_after_the_move() {
    let d = Directory::new();
    let mut guard = d.open(true);
    let voted = fastpay_rule::order("obj-9", 2, "alice");
    let mut locks = serde_json::Map::new();
    locks.insert(
        format!("obj-9:2:{}", voted.domain.registry_id),
        serde_json::Value::String(voted.recovery.lock_id.clone()),
    );
    assert_eq!(guard.import_owned_locks(&[public()], &locks).unwrap(), 1);
    drop(guard);
    let mut guard = d.open(false);
    let conflict = fastpay_rule::order("obj-9", 2, "mallory");
    let error = guard
        .reserve_fastpay(
            &public(),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&conflict),
            Some(&serde_json::to_string(&conflict).unwrap()),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("validator_signer_double_sign"), "{error}");
    guard
        .reserve_fastpay(
            &public(),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&voted),
            Some(&serde_json::to_string(&voted).unwrap()),
        )
        .unwrap();
}
