use super::*;
use std::os::unix::fs::PermissionsExt;
use std::sync::Barrier;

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
    let guard = d.open(true);
    guard
        .reserve(&p, CONSENSUS_V2_VOTE_CONTEXT, &bytes(&v))
        .unwrap();
    drop(guard); // Crash after reservation and before signature is equally safe.
    let guard = d.open(false);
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
fn waiter_past_poison_check_refuses_after_writer_sync_failure() {
    for lanes in [false, true] {
        let dir = Directory::new();
        let guard = dir.open(true);
        std::thread::scope(|scope| {
            let (ready, queued) = std::sync::mpsc::sync_channel(0);
            let (release, resume) = std::sync::mpsc::sync_channel(0);
            let shared = &guard;
            let waiter = scope.spawn(move || {
                faults::BEFORE_LOCK.set(Some(Box::new(move || {
                    ready.send(()).unwrap();
                    resume
                        .recv_timeout(std::time::Duration::from_secs(5))
                        .unwrap();
                })));
                if lanes {
                    shared.lanes().map(drop)
                } else {
                    shared.consensus().map(drop)
                }
            });
            queued
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            faults::FAIL_SYNC.set(true);
            let failure = if lanes {
                let order = fastpay_rule::order("waiter", 1, "alice");
                guard.reserve_fastpay(
                    &public(),
                    postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                    &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                    Some(&serde_json::to_string(&order).unwrap()),
                )
            } else {
                guard.reserve(
                    &public(),
                    CONSENSUS_V2_VOTE_CONTEXT,
                    &bytes(&vote(1, 0, ConsensusV2Phase::Prepare)),
                )
            };
            faults::FAIL_SYNC.set(false);
            assert!(failure
                .unwrap_err()
                .to_string()
                .contains("injected sync failure"));
            release.send(()).unwrap();
            assert_eq!(
                waiter.join().unwrap().unwrap_err().to_string(),
                unavailable().to_string()
            );
            assert_eq!(guard.consensus().is_ok(), lanes);
            assert_eq!(guard.lanes().is_ok(), !lanes);
        });
    }
}

#[test]
fn guard_resolves_concurrent_conflicts_and_reopens_with_only_the_winner() {
    let d = Directory::new();
    let guard = d.open(true);
    let votes = ["b", "c"].map(|root| {
        let mut v = vote(1, 0, ConsensusV2Phase::Prepare);
        v.domain.committee_root = root.repeat(96);
        bytes(&v)
    });
    let barrier = Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let guard = &guard;
        let barrier = &barrier;
        let threads = votes.each_ref().map(|message| {
            scope.spawn(move || {
                // Only the guard itself may serialize these reservations.
                barrier.wait();
                reserve_code(guard, CONSENSUS_V2_VOTE_CONTEXT, message)
            })
        });
        threads.map(|thread| thread.join().unwrap())
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    drop(guard);

    let reopened = d.open(false);
    for (message, result) in votes.iter().zip(results) {
        if let Err(error) = &result {
            assert!(error.contains("validator_signer_double_sign"), "{error}");
        }
        assert_eq!(
            reserve_code(&reopened, CONSENSUS_V2_VOTE_CONTEXT, message),
            result
        );
    }
}

#[test]
fn guard_separates_phase_but_refuses_another_chain_and_key_aliases() {
    let d = Directory::new();
    let guard = d.open(true);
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
    let guard = d.open(true);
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
    // Transport authentication has no slot and takes no record lock.
    assert!(guard
        .reserve(&public(), TRANSPORT_AUTH_CONTEXT, b"transport")
        .is_ok());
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
        time_and_late_votes_root: None,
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
        signature: v.signature.clone().into(),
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
            time_and_late_votes_root: None,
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
            block_time_ms: None,
            late_votes: Vec::new(),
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
    let guard = open(true, Some(10)).unwrap();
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
    // A restart may raise the floor, never lower it.
    drop(open(false, Some(5)).unwrap());
    let guard = open(false, Some(11)).unwrap();
    assert!(guard
        .reserve(
            &p,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(10, 0, ConsensusV2Phase::Prepare))
        )
        .unwrap_err()
        .to_string()
        .contains("validator_signer_stale_round"));
    drop(guard);
    let guard = open(false, None).unwrap();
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
            &bytes(&vote(11, 0, ConsensusV2Phase::Prepare)),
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
    let guard = open(true, Some(domain())).unwrap();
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
    let guard = d.open(true);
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
    let guard = d.open(false);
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

fn reserve_code(guard: &SignerGuard, context: &[u8], message: &[u8]) -> Result<(), String> {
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
    let guard = d.open(true);
    let vote_bytes = |h, v, phase| bytes(&vote(h, v, phase));
    reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(7, 4, ConsensusV2Phase::Prepare),
    )
    .unwrap();
    drop(guard);
    let guard = d.open(false);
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
        let error = reserve_code(&guard, context, &message).unwrap_err();
        assert!(error.contains("validator_signer_stale_round"), "{error}");
    }
    // Atomic view abort: after a durable timeout at (7, 4), fresh same-round
    // prepare and precommit votes are refused even across a signer restart.
    for phase in [ConsensusV2Phase::Prepare, ConsensusV2Phase::Precommit] {
        let error =
            reserve_code(&guard, CONSENSUS_V2_VOTE_CONTEXT, &vote_bytes(7, 4, phase)).unwrap_err();
        assert!(error.contains("validator_signer_stale_round"), "{error}");
    }
    // Later rounds still sign in forward phase order: prepare -> precommit -> timeout.
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &vote_bytes(7, 5, ConsensusV2Phase::Prepare),
    )
    .unwrap();
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &vote_bytes(7, 5, ConsensusV2Phase::Precommit),
    )
    .unwrap();
    reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(7, 5, ConsensusV2Phase::Precommit),
    )
    .unwrap();
    // Timeout at (7,4) is now below (7,5) for a new request.
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(7, 4, ConsensusV2Phase::Precommit),
    )
    .unwrap_err();
    assert!(error.contains("validator_signer_stale_round"), "{error}");
}

/// Atomic view abort and in-view phase order (`prepare < precommit < timeout`)
/// are enforced by the signer across restarts for both timeout phases, while
/// preserving forward progression and idempotent retries of already-authorized
/// same-round messages.
#[test]
fn guard_enforces_atomic_view_abort_and_phase_order_across_restarts() {
    let vote_bytes = |h, v, phase| bytes(&vote(h, v, phase));

    // 1. Precommit-phase timeout at (9, 0) blocks fresh prepare(9, 0) and precommit(9, 0) after restart.
    let d1 = Directory::new();
    let guard = d1.open(true);
    reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(9, 0, ConsensusV2Phase::Precommit),
    )
    .unwrap();
    drop(guard);
    let guard = d1.open(false);
    for phase in [ConsensusV2Phase::Prepare, ConsensusV2Phase::Precommit] {
        let error =
            reserve_code(&guard, CONSENSUS_V2_VOTE_CONTEXT, &vote_bytes(9, 0, phase)).unwrap_err();
        assert!(error.contains("validator_signer_stale_round"), "{error}");
    }

    // 2. Precommit at (9, 0) blocks a first prepare(9, 0) after restart, while timeout(9, 0) remains allowed.
    let d2 = Directory::new();
    let guard = d2.open(true);
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &vote_bytes(9, 0, ConsensusV2Phase::Precommit),
    )
    .unwrap();
    drop(guard);
    let guard = d2.open(false);
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &vote_bytes(9, 0, ConsensusV2Phase::Prepare),
    )
    .unwrap_err();
    assert!(error.contains("validator_signer_stale_round"), "{error}");
    reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(9, 0, ConsensusV2Phase::Precommit),
    )
    .unwrap();

    // 3. Forward progression prepare -> precommit -> timeout preserves idempotent retries
    //    of the exact already-authorized messages while rejecting equivocation.
    let d3 = Directory::new();
    let guard = d3.open(true);
    let prepare_msg = vote_bytes(9, 1, ConsensusV2Phase::Prepare);
    let precommit_msg = vote_bytes(9, 1, ConsensusV2Phase::Precommit);
    let timeout_msg = timeout_bytes(9, 1, ConsensusV2Phase::Precommit);
    reserve_code(&guard, CONSENSUS_V2_VOTE_CONTEXT, &prepare_msg).unwrap();
    reserve_code(&guard, CONSENSUS_V2_VOTE_CONTEXT, &precommit_msg).unwrap();
    reserve_code(&guard, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, &timeout_msg).unwrap();
    drop(guard);
    let guard = d3.open(false);
    // Exact retries of already-authorized same-round messages still succeed.
    reserve_code(&guard, CONSENSUS_V2_VOTE_CONTEXT, &prepare_msg).unwrap();
    reserve_code(&guard, CONSENSUS_V2_VOTE_CONTEXT, &precommit_msg).unwrap();
    reserve_code(&guard, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, &timeout_msg).unwrap();
    // A different prepare message at the same already-signed slot is refused as double-sign.
    let mut conflicting_prepare = vote(9, 1, ConsensusV2Phase::Prepare);
    conflicting_prepare.domain.committee_root = "c".repeat(96);
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&conflicting_prepare),
    )
    .unwrap_err();
    assert!(error.contains("validator_signer_double_sign"), "{error}");
}

/// The node signs one timeout vote per round (`highest_timeout_round >=
/// round` refuses). The signer keeps one per round whatever the phase; the
/// identical request is still answered.
#[test]
fn guard_signs_one_timeout_vote_per_round_whatever_its_phase() {
    let d = Directory::new();
    let guard = d.open(true);
    let prepare = timeout_bytes(3, 1, ConsensusV2Phase::Prepare);
    reserve_code(&guard, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, &prepare).unwrap();
    reserve_code(&guard, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, &prepare).unwrap();
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(3, 1, ConsensusV2Phase::Precommit),
    )
    .unwrap_err();
    assert!(error.contains("validator_signer_double_sign"), "{error}");
    reserve_code(
        &guard,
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
    let guard = d.open(true);
    reserve_code(
        &guard,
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
    reserve_code(&guard, BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, &legacy).unwrap();
}

/// Review R-I: one far-future request does not push the floor out of reach.
/// The allowance bounds how far one request (and all requests together) may
/// advance, and refills with wall-clock time so a validator back from a
/// downtime catches up.
#[test]
fn one_far_future_request_is_refused_and_the_allowance_refills() {
    let d = Directory::new();
    let at = |ms: u64| faults::NOW_MS.with(|now| now.set(Some(ms)));
    at(1_000_000);
    let guard = d.open(true);
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(u64::MAX / 2, 0, ConsensusV2Phase::Prepare),
    )
    .unwrap_err();
    assert!(
        error.contains("validator_signer_advance_refused"),
        "{error}"
    );
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(5, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(5, 0, ConsensusV2Phase::Precommit)),
    )
    .unwrap();
    assert_eq!(guard.highest_signed_height(), Some(5));
    // A view jump counts as well.
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(6, u64::MAX / 2, ConsensusV2Phase::Prepare)),
    )
    .unwrap_err();
    assert!(
        error.contains("validator_signer_advance_refused"),
        "{error}"
    );
    // Spend the whole allowance (5 steps went to height 5); the next height
    // waits for the refill.
    let top = ALLOWANCE_CAP;
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(top, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(top + 1, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap_err();
    assert!(
        error.contains("validator_signer_advance_refused"),
        "{error}"
    );
    // After a downtime the allowance has refilled (and survives a restart).
    drop(guard);
    at(1_000_000 + 3_600_000);
    let guard = d.open(false);
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(top + ALLOWANCE_CAP, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    faults::NOW_MS.with(|now| now.set(None));
}

/// The signer signs only what a completed disk sync recorded: a failing sync
/// refuses the request and poisons that record. Removing the sync before
/// signing makes this test fail.
#[test]
fn a_failed_disk_sync_refuses_and_signs_nothing() {
    let fail = |on: bool| faults::FAIL_SYNC.with(|fail| fail.set(on));
    let syncs = || faults::SYNCS.with(std::cell::Cell::get);
    // Consensus.
    let d = Directory::new();
    let guard = d.open(true);
    let before = syncs();
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(1, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    assert!(syncs() >= before + 2, "state file and directory synced");
    fail(true);
    let error = reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(2, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap_err();
    fail(false);
    assert!(
        error.contains("validator_signer_state_unavailable"),
        "{error}"
    );
    assert!(!guard.available());
    // FastPay.
    let d = Directory::new();
    let guard = d.open(true);
    let order = fastpay_rule::order("obj-sync", 1, "alice");
    let message = postfiat_execution::owned_transfer_v3_signing_bytes(&order);
    let payload = serde_json::to_string(&order).unwrap();
    fail(true);
    let error = guard
        .reserve_fastpay(
            &public(),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &message,
            Some(&payload),
        )
        .unwrap_err()
        .to_string();
    fail(false);
    assert!(
        error.contains("validator_signer_state_unavailable"),
        "{error}"
    );
    assert!(guard
        .reserve_fastpay(
            &public(),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &message,
            Some(&payload)
        )
        .is_err());
    // Consensus signing continues: the records have separate locks.
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(1, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    let before = syncs();
    let d = Directory::new();
    let guard = d.open(true);
    assert!(syncs() > before, "initialization syncs the new lane record");
    let before = syncs();
    guard
        .reserve_fastpay(
            &public(),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &message,
            Some(&payload),
        )
        .unwrap();
    assert_eq!(syncs(), before + 1, "one sync per new FastPay entry set");
}

fn consensus_export(marks: Vec<ConsensusSignerMarkV1>, committed: u64) -> ConsensusSignerExportV1 {
    ConsensusSignerExportV1 {
        schema: CONSENSUS_SIGNER_EXPORT_SCHEMA_V1.to_string(),
        validator_id: "validator-0".into(),
        chain_id: "guard-test".into(),
        genesis_hash: "a".repeat(96),
        committed_height: committed,
        marks,
    }
}

/// The node's recorded rounds, imported: the exact rounds it signed are
/// refused, the next view of the same height is allowed, everything at or
/// below the committed height is refused.
#[test]
fn imported_consensus_marks_refuse_the_recorded_round_and_allow_the_next() {
    let d = Directory::new();
    let p = public();
    let guard = d.open(true);
    let mark = |family: &str, height, view| ConsensusSignerMarkV1 {
        family: family.into(),
        height,
        view,
    };
    let count = guard
        .import_consensus_marks(
            std::slice::from_ref(&p),
            std::slice::from_ref(&p),
            &consensus_export(
                vec![mark("v2_prepare", 11, 2), mark("v2_timeout", 11, 1)],
                10,
            ),
        )
        .unwrap();
    // Seven families at the committed height (the timeout family twice, one
    // per phase), and the two recorded marks (the timeout twice).
    assert_eq!(count.read, 11);
    let code = |height, view, phase| {
        reserve_code(
            &guard,
            CONSENSUS_V2_VOTE_CONTEXT,
            &bytes(&vote(height, view, phase)),
        )
    };
    assert!(code(10, 5, ConsensusV2Phase::Prepare)
        .unwrap_err()
        .contains("stale"));
    assert!(code(11, 2, ConsensusV2Phase::Prepare)
        .unwrap_err()
        .contains("double_sign"));
    assert!(code(11, 1, ConsensusV2Phase::Precommit)
        .unwrap_err()
        .contains("stale"));
    // The recorded timeout round is refused (here already below the
    // recorded prepare round).
    let timeout = reserve_code(
        &guard,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        &timeout_bytes(11, 1, ConsensusV2Phase::Precommit),
    )
    .unwrap_err();
    assert!(
        timeout.contains("validator_signer_stale_round"),
        "{timeout}"
    );
    code(11, 2, ConsensusV2Phase::Precommit).unwrap();
    code(11, 3, ConsensusV2Phase::Prepare).unwrap();
    assert_eq!(guard.highest_signed_height(), Some(11));
    // Raise-only: an older export changes nothing.
    let count = guard
        .import_consensus_marks(
            std::slice::from_ref(&p),
            std::slice::from_ref(&p),
            &consensus_export(vec![mark("v2_prepare", 11, 2)], 9),
        )
        .unwrap();
    assert_eq!(count.added, 0);
    code(11, 4, ConsensusV2Phase::Prepare).unwrap();
    // Another validator's export is refused.
    let mut other = consensus_export(Vec::new(), 10);
    other.validator_id = "validator-9".into();
    let error = guard
        .import_consensus_marks(std::slice::from_ref(&p), std::slice::from_ref(&p), &other)
        .unwrap_err()
        .to_string();
    assert!(error.contains("validator_signer_import_empty"), "{error}");
}

/// `validator-signer-lower-marks` lowers a pushed floor, keeps the lowered
/// height itself refused, journals what it changed, and refuses while the
/// signer holds the lock.
#[test]
fn lowering_marks_is_journaled_and_needs_the_signer_stopped() {
    let d = Directory::new();
    let guard = d.open(true);
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(5_000, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    let error = lower_validator_signer_marks(&d.state(), 99, 100, "pushed by a bad node", None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("validator_signer_state_locked"), "{error}");
    drop(guard);
    let lowered =
        lower_validator_signer_marks(&d.state(), 99, 100, "pushed by a bad node", None).unwrap();
    assert_eq!(lowered.len(), 1);
    assert_eq!(lowered[0].height, 5_000);
    let journal = std::fs::read_to_string(d.state().join("lowered.journal")).unwrap();
    assert!(
        journal.contains("pushed by a bad node")
            && journal.contains("\"committed_height\":99")
            && journal.ends_with('\n')
    );
    let guard = d.open(false);
    assert!(reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(100, 9, ConsensusV2Phase::Prepare))
    )
    .unwrap_err()
    .contains("stale"));
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(101, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
}

#[test]
fn lowering_marks_rejects_u64_max() {
    let d = Directory::new();
    drop(d.open(true));
    let error = lower_validator_signer_marks(&d.state(), 100, u64::MAX, "overflow check", None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("validator_signer_state_invalid"), "{error}");
    let error = lower_validator_signer_marks(&d.state(), u64::MAX, 100, "overflow check", None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("validator_signer_state_invalid"), "{error}");
}

#[test]
fn lowering_marks_refuses_committed_height_so_committed_plus_one_stays_closed() {
    let d = Directory::new();
    let guard = d.open(true);
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(101, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(5_000, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    drop(guard);

    let at_committed = lower_validator_signer_marks(&d.state(), 100, 100, "reopens 101", None)
        .unwrap_err()
        .to_string();
    assert!(
        at_committed.contains("validator_signer_state_invalid") && at_committed.contains("101"),
        "{at_committed}"
    );
    let below_committed =
        lower_validator_signer_marks(&d.state(), 100, 99, "below committed", None)
            .unwrap_err()
            .to_string();
    assert!(
        below_committed.contains("validator_signer_state_invalid"),
        "{below_committed}"
    );
    assert!(!d.state().join("lowered.journal").exists());

    let lowered =
        lower_validator_signer_marks(&d.state(), 100, 101, "keep 101 closed", None).unwrap();
    assert_eq!(lowered.len(), 1);
    assert_eq!(lowered[0].height, 5_000);
    let journal = std::fs::read_to_string(d.state().join("lowered.journal")).unwrap();
    let entry: serde_json::Value = serde_json::from_str(journal.trim()).unwrap();
    assert_eq!(entry["committed_height"], 100);
    assert_eq!(entry["to_height"], 101);
    assert!(entry.get("consensus_export_floor").is_none());

    let guard = d.open(false);
    assert!(reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(101, 0, ConsensusV2Phase::Prepare))
    )
    .unwrap_err()
    .contains("stale"));
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(102, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
}

#[test]
fn lowering_marks_respects_consensus_export_and_configured_min_height() {
    let d = Directory::new();
    let guard_keys = vec!["test-key".to_string()];
    let vote_keys = vec![public()];
    let guard = SignerGuard::open(
        &d.state(),
        true,
        guard_keys.clone(),
        Some(domain()),
        Some(150),
    )
    .unwrap();
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(5_000, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
    drop(guard);

    let state_before = std::fs::read(d.state().join("state.json")).unwrap();
    let bind = |committed: u64, to: u64, reason: &str, export: &ConsensusSignerExportV1| {
        lower_validator_signer_marks(
            &d.state(),
            committed,
            to,
            reason,
            Some(LowerMarksConsensusExport {
                export,
                key_fingerprints: &guard_keys,
                vote_keys: &vote_keys,
            }),
        )
    };

    // Lowering to 148 would reopen height 149, which is below min_height 150.
    let below_min = lower_validator_signer_marks(&d.state(), 100, 148, "below floor", None)
        .unwrap_err()
        .to_string();
    assert!(
        below_min.contains("validator_signer_state_invalid"),
        "{below_min}"
    );
    assert_eq!(read_state(&d.state()).unwrap().min_height, Some(150));

    let export = consensus_export(
        vec![ConsensusSignerMarkV1 {
            family: "v2_prepare".into(),
            height: 160,
            view: 2,
        }],
        155,
    );
    // A key set that does not match state.keys is refused.
    let wrong_keys = vec!["other-key".to_string()];
    let key_mismatch = lower_validator_signer_marks(
        &d.state(),
        155,
        160,
        "wrong key file",
        Some(LowerMarksConsensusExport {
            export: &export,
            key_fingerprints: &wrong_keys,
            vote_keys: &vote_keys,
        }),
    )
    .unwrap_err()
    .to_string();
    assert!(
        key_mismatch.contains("validator_signer_state_invalid"),
        "{key_mismatch}"
    );
    // An export for another validator_id is refused without mutating state or journal.
    let mut other_validator = export.clone();
    other_validator.validator_id = "validator-9".into();
    let wrong_validator = bind(155, 160, "other validator export", &other_validator)
        .unwrap_err()
        .to_string();
    assert!(
        wrong_validator.contains("validator_signer_import_empty"),
        "{wrong_validator}"
    );
    let mut bad_schema = export.clone();
    bad_schema.schema = "wrong-schema".into();
    assert!(bind(155, 160, "bad schema", &bad_schema)
        .unwrap_err()
        .to_string()
        .contains("validator_signer_message_invalid"));
    let mut bad_chain = export.clone();
    bad_chain.chain_id = "other-chain".into();
    assert!(bind(155, 160, "bad chain", &bad_chain)
        .unwrap_err()
        .to_string()
        .contains("validator_signer_domain_refused"));
    let mut bad_genesis = export.clone();
    bad_genesis.genesis_hash = "b".repeat(96);
    assert!(bind(155, 160, "bad genesis", &bad_genesis)
        .unwrap_err()
        .to_string()
        .contains("validator_signer_domain_refused"));
    // Export with committed_height == u64::MAX is refused.
    let max_committed = consensus_export(Vec::new(), u64::MAX);
    assert!(bind(155, 160, "export overflow", &max_committed)
        .unwrap_err()
        .to_string()
        .contains("validator_signer_state_invalid"));
    // Export with height == 0 mark or unknown mark family is refused.
    let zero_height_mark = consensus_export(
        vec![ConsensusSignerMarkV1 {
            family: "v2_prepare".into(),
            height: 0,
            view: 0,
        }],
        155,
    );
    assert!(bind(155, 160, "zero height mark", &zero_height_mark)
        .unwrap_err()
        .to_string()
        .contains("validator_signer_message_invalid"));
    let unknown_family_mark = consensus_export(
        vec![ConsensusSignerMarkV1 {
            family: "unknown_family".into(),
            height: 160,
            view: 0,
        }],
        155,
    );
    assert!(bind(155, 160, "unknown family mark", &unknown_family_mark)
        .unwrap_err()
        .to_string()
        .contains("validator_signer_message_invalid"));
    // Export has max mark height 160 -> export_floor is 160.
    let below_export_mark = bind(155, 159, "below export mark", &export)
        .unwrap_err()
        .to_string();
    assert!(
        below_export_mark.contains("validator_signer_state_invalid"),
        "{below_export_mark}"
    );
    // Export with no marks has export_floor = export.committed_height + 1 = 156.
    let committed_only_export = consensus_export(Vec::new(), 155);
    let below_export_committed = bind(150, 155, "below export committed+1", &committed_only_export)
        .unwrap_err()
        .to_string();
    assert!(
        below_export_committed.contains("validator_signer_state_invalid"),
        "{below_export_committed}"
    );
    // None of the refused calls wrote a journal or altered state.json.
    assert!(!d.state().join("lowered.journal").exists());
    assert_eq!(
        std::fs::read(d.state().join("state.json")).unwrap(),
        state_before
    );

    let lowered = bind(155, 160, "repair pushed floor", &export).unwrap();
    assert_eq!(lowered.len(), 1);
    assert_eq!(lowered[0].height, 5_000);
    // Configured min_height is preserved, never lowered.
    assert_eq!(read_state(&d.state()).unwrap().min_height, Some(150));

    let journal = std::fs::read_to_string(d.state().join("lowered.journal")).unwrap();
    let entry: serde_json::Value = serde_json::from_str(journal.trim()).unwrap();
    assert_eq!(entry["committed_height"], 155);
    assert_eq!(entry["to_height"], 160);
    assert_eq!(entry["consensus_export_floor"], 160);
    assert_eq!(entry["consensus_export_validator_id"], "validator-0");
    assert_eq!(entry["old_min_height"], 150);

    let guard = d.open(false);
    assert!(reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(160, 0, ConsensusV2Phase::Prepare))
    )
    .unwrap_err()
    .contains("stale"));
    reserve_code(
        &guard,
        CONSENSUS_V2_VOTE_CONTEXT,
        &bytes(&vote(161, 0, ConsensusV2Phase::Prepare)),
    )
    .unwrap();
}

/// A guard an older version created has no lane record: the first open
/// creates it once and records that; after that a missing record refuses.
#[test]
fn an_older_guard_gets_its_lane_record_once() {
    let d = Directory::new();
    drop(d.open(true));
    // Make it look like an older guard: no flag, no lane record.
    let mut state = read_state(&d.state()).unwrap();
    state.lanes_record = false;
    state.allowance = None;
    write_state(&d.state(), &state).unwrap();
    std::fs::remove_file(d.state().join("lanes.wal")).unwrap();
    drop(d.open(false));
    assert!(d.state().join("lanes.wal").is_file());
    assert!(read_state(&d.state()).unwrap().lanes_record);
    std::fs::remove_file(d.state().join("lanes.wal")).unwrap();
    assert!(SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None).is_err());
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
                owner_key_epoch: None,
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

    fn vote(guard: &SignerGuard, order: &types::OwnedTransferOrderV3) -> Result<(), String> {
        guard
            .reserve_fastpay(
                &public(),
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                &postfiat_execution::owned_transfer_v3_signing_bytes(order),
                Some(&serde_json::to_string(order).unwrap()),
            )
            .map_err(|error| error.to_string())
    }

    #[test]
    fn fastpay_refuses_emergency_signing_key() {
        let d = Directory::new();
        let guard = d.open(true);
        let scheme = types::validator_profile::EMERGENCY;
        let key = ValidatorPublicKey {
            algorithm_id: scheme.algorithm_id().into(),
            public_key_hex: "ab".repeat(scheme.public_key_len()),
            ..public()
        };
        let order = order("obj-1", 1, "alice");
        let error = guard
            .reserve_fastpay(
                &key,
                postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                Some(&serde_json::to_string(&order).unwrap()),
            )
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("validator_signer_scheme_refused"),
            "{error}"
        );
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

    fn sign_ack(guard: &SignerGuard, ack: &types::FastPayApplyAckV1) -> Result<(), String> {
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
        guard: &SignerGuard,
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
        let guard = d.open(true);
        let first = order("obj-1", 3, "alice");
        vote(&guard, &first).unwrap();
        vote(&guard, &first).unwrap();
        drop(guard);
        let guard = d.open(false);
        assert_eq!(guard.fastpay_entries(), 2);
        vote(&guard, &first).unwrap();
        let error = vote(&guard, &order("obj-1", 3, "mallory")).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        // The next version of the same object is another input.
        vote(&guard, &order("obj-1", 4, "mallory")).unwrap();
    }

    /// The signed bytes must be the payload's encoding, and a v3 lock id
    /// must be the order's own.
    #[test]
    fn payload_must_encode_the_message_and_carry_its_own_lock_id() {
        let d = Directory::new();
        let guard = d.open(true);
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
        let error = vote(&guard, &forged).unwrap_err();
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
        let error = vote(&guard, &foreign).unwrap_err();
        assert!(error.contains("validator_signer_domain_refused"), "{error}");
        // None of the refusals recorded anything.
        assert_eq!(guard.fastpay_entries(), 0);
        vote(&guard, &other).unwrap();
    }

    /// Owned-lane v2 orders and FastPay v3 orders share the table, as the
    /// node's lock table does.
    #[test]
    fn v2_and_v3_orders_share_one_input_table() {
        let d = Directory::new();
        let guard = d.open(true);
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
        let error = vote(&guard, &order("obj-3", 1, "alice")).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
    }

    /// Acknowledgements and fence statuses: one terminal answer per lock,
    /// consistent with the order voted for; no vote after a cancellation;
    /// no "not terminal" at or above a height signed terminal.
    #[test]
    fn terminal_answers_stay_consistent_per_lock() {
        let d = Directory::new();
        let guard = d.open(true);
        let voted = order("obj-4", 1, "alice");
        let lock = voted.recovery.lock_id.clone();
        let digest = postfiat_execution::fastpay_transfer_order_digest_v3(&voted);
        vote(&guard, &voted).unwrap();
        sign_status(&guard, &status(&lock, None, 3)).unwrap();
        let error = sign_ack(&guard, &ack(&lock, &"9".repeat(96), 'c')).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        sign_ack(&guard, &ack(&lock, &digest, 'c')).unwrap();
        sign_ack(&guard, &ack(&lock, &digest, 'c')).unwrap();
        // Another certificate of the same order (another quorum subset).
        sign_ack(&guard, &ack(&lock, &digest, 'e')).unwrap();
        let confirmed = types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: digest.clone(),
            certificate_digest: "c".repeat(96),
        };
        sign_status(&guard, &status(&lock, Some(confirmed.clone()), 5)).unwrap();
        sign_status(&guard, &status(&lock, Some(confirmed), 9)).unwrap();
        drop(guard);
        let guard = d.open(false);
        sign_status(&guard, &status(&lock, None, 4)).unwrap();
        let error = sign_status(&guard, &status(&lock, None, 5)).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        let error = sign_status(
            &guard,
            &status(&lock, Some(types::FastPayRecoveryDecisionV1::Cancelled), 9),
        )
        .unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");

        let cancelled = order("obj-5", 1, "alice");
        sign_status(
            &guard,
            &status(
                &cancelled.recovery.lock_id,
                Some(types::FastPayRecoveryDecisionV1::Cancelled),
                7,
            ),
        )
        .unwrap();
        let error = vote(&guard, &cancelled).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
        let error = sign_ack(
            &guard,
            &ack(
                &cancelled.recovery.lock_id,
                &postfiat_execution::fastpay_transfer_order_digest_v3(&cancelled),
                'c',
            ),
        )
        .unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
    }

    /// A torn final line was never followed by a signature and is cut off;
    /// any other damaged line refuses to open.
    #[test]
    fn fastpay_record_cuts_a_torn_tail_and_refuses_tampering() {
        let d = Directory::new();
        let guard = d.open(true);
        let first = order("obj-6", 1, "alice");
        vote(&guard, &first).unwrap();
        drop(guard);
        let wal = d.state().join("lanes.wal");
        let mut bytes = std::fs::read(&wal).unwrap();
        bytes.extend_from_slice(b"{\"schema\":\"torn");
        std::fs::write(&wal, &bytes).unwrap();
        let guard = d.open(false);
        let error = vote(&guard, &order("obj-6", 1, "mallory")).unwrap_err();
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

    /// Review R-A: an acknowledgement and a later fence status confirming
    /// the same order under another certificate digest (another quorum
    /// subset anchored) are both honest and both signed.
    #[test]
    fn a_confirmation_under_another_certificate_digest_is_signed() {
        let d = Directory::new();
        let guard = d.open(true);
        let voted = order("obj-r1", 1, "alice");
        let lock = voted.recovery.lock_id.clone();
        let digest = postfiat_execution::fastpay_transfer_order_digest_v3(&voted);
        vote(&guard, &voted).unwrap();
        sign_ack(&guard, &ack(&lock, &digest, 'c')).unwrap();
        let confirmed_other_cert = types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: digest.clone(),
            certificate_digest: "e".repeat(96),
        };
        sign_status(&guard, &status(&lock, Some(confirmed_other_cert), 5)).unwrap();
        // A confirmation of another order for the lock is still refused.
        let other = types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: "9".repeat(96),
            certificate_digest: "e".repeat(96),
        };
        let error = sign_status(&guard, &status(&lock, Some(other), 6)).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
    }

    /// Review R-A: an acknowledged minority effect that a block rolls back
    /// may later be cancelled through recovery; the acknowledgement does not
    /// refuse the cancellation.
    #[test]
    fn an_acknowledgement_does_not_refuse_a_later_cancellation() {
        let d = Directory::new();
        let guard = d.open(true);
        let voted = order("obj-r1b", 1, "alice");
        let lock = voted.recovery.lock_id.clone();
        let digest = postfiat_execution::fastpay_transfer_order_digest_v3(&voted);
        vote(&guard, &voted).unwrap();
        sign_ack(&guard, &ack(&lock, &digest, 'c')).unwrap();
        sign_status(
            &guard,
            &status(&lock, Some(types::FastPayRecoveryDecisionV1::Cancelled), 9),
        )
        .unwrap();
        // Once cancelled: one terminal answer.
        let confirmed = types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: digest,
            certificate_digest: "c".repeat(96),
        };
        let error = sign_status(&guard, &status(&lock, Some(confirmed), 10)).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
    }

    #[test]
    fn changing_committee_preserves_the_owned_input_reservation() {
        let d = Directory::new();
        let guard = d.open(true);
        vote(&guard, &order("object", 1, "alice")).unwrap();
        drop(guard);
        let guard = d.open(false);
        let mut other = order("object", 1, "bob");
        other.domain.registry_id = "s".repeat(96);
        other.recovery.lock_id = types::fastpay_transfer_lock_id_v1(&other);
        assert!(vote(&guard, &other)
            .unwrap_err()
            .contains("validator_signer_double_sign"));
        vote(&guard, &order("object", 2, "bob")).unwrap();
    }

    #[test]
    fn legacy_owned_input_history_is_checked_across_committees() {
        let d = Directory::new();
        drop(d.open(true));
        let wal = d.state().join("lanes.wal");
        let signer = fastpay::key_tag(&public()).unwrap();
        let legacy = |committee: &str, identity: &str| {
            let schema = "postfiat.validator-signer.fastpay.v1";
            let entries = vec![(format!("in|{signer}|{committee}|coin|2"), identity)];
            let digest = hash_hex(schema, &serde_json::to_vec(&entries).unwrap());
            format!(
                "{}\n",
                serde_json::json!({ "schema": schema, "entries": entries, "digest": digest })
            )
        };
        let first = order("coin", 2, "alice");
        let prior = legacy("old", &first.recovery.lock_id);
        std::fs::write(&wal, &prior).unwrap();
        let guard = d.open(false);
        vote(&guard, &first).unwrap();
        let err = vote(&guard, &order("coin", 2, "bob")).unwrap_err();
        assert!(err.contains("validator_signer_double_sign"), "{err}");
        drop(guard);
        std::fs::write(&wal, prior + &legacy("later", "different")).unwrap();
        let err = SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None)
            .err()
            .expect("conflicting v1 history must fail closed")
            .to_string();
        assert!(err.contains("validator_signer_state_invalid"), "{err}");
    }

    #[test]
    fn v2_wal_schema_separation_prefix_validation_and_malformed_v1_keys_fail_closed() {
        let d = Directory::new();
        let guard = d.open(true);
        let first = order("coin", 2, "alice");
        vote(&guard, &first).unwrap();
        // Terminal fence status (non-input) retains v1 schema while owned-input votes emit v2.
        let confirmed = types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: postfiat_execution::fastpay_transfer_order_digest_v3(&first),
            certificate_digest: "c".repeat(96),
        };
        sign_status(
            &guard,
            &status(&first.recovery.lock_id, Some(confirmed), 10),
        )
        .unwrap();
        drop(guard);

        let wal_path = d.state().join("lanes.wal");
        let wal_text = std::fs::read_to_string(&wal_path).unwrap();
        let lines: Vec<&str> = wal_text.lines().collect();
        assert_eq!(lines.len(), 2);
        let line0: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        let line1: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(line0["schema"], "postfiat.validator-signer.fastpay.v2");
        assert_eq!(line1["schema"], "postfiat.validator-signer.fastpay.v1");

        // Flipping schema without recomputing digest fails checksum.
        let mut tampered = line0.clone();
        tampered["schema"] = serde_json::json!("postfiat.validator-signer.fastpay.v1");
        std::fs::write(&wal_path, format!("{tampered}\n")).unwrap();
        let err = SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None)
            .err()
            .expect("schema tamper must fail checksum")
            .to_string();
        assert!(err.contains("validator_signer_state_invalid"), "{err}");

        let signer = fastpay::key_tag(&public()).unwrap();
        let write_record = |schema: &str, key: &str, value: &str| {
            let entries = vec![(key.to_string(), value.to_string())];
            let digest = hash_hex(schema, &serde_json::to_vec(&entries).unwrap());
            format!(
                "{}\n",
                serde_json::json!({ "schema": schema, "entries": entries, "digest": digest })
            )
        };

        // Mismatched schema/prefix combinations fail closed.
        for (schema, key) in [
            (
                "postfiat.validator-signer.fastpay.v2",
                format!("in|{signer}|reg|coin|2"),
            ),
            (
                "postfiat.validator-signer.fastpay.v1",
                format!("input|{signer}|coin|2"),
            ),
        ] {
            std::fs::write(&wal_path, write_record(schema, &key, "lock")).unwrap();
            let err = SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None)
                .err()
                .expect("mismatched schema/prefix must fail")
                .to_string();
            assert!(err.contains("validator_signer_state_invalid"), "{err}");
        }

        // Malformed or ambiguous legacy v1 input keys fail closed.
        for bad_key in [
            format!("in|{signer}|reg|extra|coin|2"),
            format!("in|{signer}|coin|2"),
            format!("in|{signer}|reg|coin|abc"),
            format!("in|{signer}|reg|coin|+2"),
            format!("in|{signer}|reg|coin|02"),
            "in||reg|coin|2".to_string(),
        ] {
            std::fs::write(
                &wal_path,
                write_record("postfiat.validator-signer.fastpay.v1", &bad_key, "lock"),
            )
            .unwrap();
            let err = SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None)
                .err()
                .expect("malformed v1 key must fail")
                .to_string();
            assert!(err.contains("validator_signer_state_invalid"), "{err}");
        }

        // A v1 record conflicting with a later v2 record fails closed on reopen.
        let v1_line = write_record(
            "postfiat.validator-signer.fastpay.v1",
            &format!("in|{signer}|old-reg|coin|2"),
            "lock-a",
        );
        let v2_line = write_record(
            "postfiat.validator-signer.fastpay.v2",
            &format!("input|{signer}|coin|2"),
            "lock-b",
        );
        std::fs::write(&wal_path, format!("{v1_line}{v2_line}")).unwrap();
        let err = SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None)
            .err()
            .expect("v1 vs v2 conflict must fail closed")
            .to_string();
        assert!(err.contains("validator_signer_state_invalid"), "{err}");
    }

    #[test]
    fn a_conflicting_import_leaves_the_owned_vote_table_unchanged() {
        let d = Directory::new();
        let guard = d.open(true);
        let mut locks = serde_json::Map::new();
        locks.insert("coin:2:first".into(), "one".into());
        locks.insert("coin:2:second".into(), "two".into());
        let err = guard
            .import_owned_locks(&[public()], &locks)
            .unwrap_err()
            .to_string();
        assert!(err.contains("validator_signer_state_invalid"), "{err}");
        assert_eq!(guard.fastpay_entries(), 0);
        locks.insert("coin:2:second".into(), "one".into());
        assert_eq!(
            guard.import_owned_locks(&[public()], &locks).unwrap(),
            ImportCount { read: 2, added: 1 }
        );
        // Importing a conflicting lock against an already-recorded v2 entry also fails closed.
        let mut clash = serde_json::Map::new();
        clash.insert("coin:2:third".into(), "different".into());
        let err = guard
            .import_owned_locks(&[public()], &clash)
            .unwrap_err()
            .to_string();
        assert!(err.contains("validator_signer_state_invalid"), "{err}");
        assert_eq!(guard.fastpay_entries(), 1);
    }

    /// Review R-C: an acknowledgement is not a terminal answer, so a later
    /// "not terminal" fence status is signed; after a terminal fence status
    /// it is not.
    #[test]
    fn not_terminal_after_an_acknowledgement_but_not_after_a_terminal_status() {
        let d = Directory::new();
        let guard = d.open(true);
        let voted = order("obj-r3", 1, "alice");
        let lock = voted.recovery.lock_id.clone();
        let digest = postfiat_execution::fastpay_transfer_order_digest_v3(&voted);
        vote(&guard, &voted).unwrap();
        sign_ack(&guard, &ack(&lock, &digest, 'c')).unwrap();
        sign_status(&guard, &status(&lock, None, 1_000_000)).unwrap();
        let confirmed = types::FastPayRecoveryDecisionV1::Confirmed {
            order_digest: digest,
            certificate_digest: "c".repeat(96),
        };
        sign_status(&guard, &status(&lock, Some(confirmed), 1_000_001)).unwrap();
        let error = sign_status(&guard, &status(&lock, None, 1_000_001)).unwrap_err();
        assert!(error.contains("validator_signer_double_sign"), "{error}");
    }

    /// Review R-H: a guard whose `lanes.wal` is gone refuses to open; it
    /// never starts an empty record that would sign a conflicting order.
    #[test]
    fn a_missing_lane_record_refuses_to_open() {
        let d = Directory::new();
        let guard = d.open(true);
        vote(&guard, &order("obj-r8", 1, "alice")).unwrap();
        drop(guard);
        std::fs::remove_file(d.state().join("lanes.wal")).unwrap();
        let error = SignerGuard::open(&d.state(), false, vec!["test-key".into()], None, None)
            .err()
            .expect("missing lane record")
            .to_string();
        assert!(error.contains("lanes.wal is missing"), "{error}");
    }

    /// An order with more inputs than the protocol allows is refused before
    /// anything is written.
    #[test]
    fn an_order_above_the_protocol_input_limit_writes_nothing() {
        let d = Directory::new();
        let guard = d.open(true);
        let mut big = order("obj-big", 1, "alice");
        big.inputs = (0..=types::MAX_OWNED_INPUTS_PER_TRANSFER)
            .map(|index| types::OwnedObjectRef {
                id: format!("obj-big-{index}"),
                version: 1,
            })
            .collect();
        big.recovery.lock_id = types::fastpay_transfer_lock_id_v1(&big);
        let before = guard.fastpay_entries();
        let error = vote(&guard, &big).unwrap_err();
        assert!(
            error.contains("validator_signer_message_invalid"),
            "{error}"
        );
        assert_eq!(guard.fastpay_entries(), before);
    }

    #[test]
    fn cancel_attestation_shares_input_lock_table_in_both_directions_and_replays_idempotently() {
        let d = Directory::new();
        let guard = d.open(true);
        let attest =
            |guard: &SignerGuard, order: &types::OwnedTransferOrderV3| -> Result<(), String> {
                let attestation = types::FastPayCancelAttestationV1 {
                    schema: types::FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string(),
                    domain: order.domain.clone(),
                    committee_epoch: 1,
                    lock_id: order.recovery.lock_id.clone(),
                    inputs: order.inputs.clone(),
                    validator_id: public().node_id,
                    signature_hex: String::new(),
                };
                let bytes = attestation.signing_bytes().unwrap();
                let payload = serde_json::to_string(&attestation).unwrap();
                guard
                    .reserve_fastpay(
                        &public(),
                        types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                        &bytes,
                        Some(&payload),
                    )
                    .map_err(|error| error.to_string())
            };

        // Direction 1: vote for order A, then cancel attestation for conflicting order B refuses
        // both within the same committee and across a committee change.
        let order_a = order("obj-cancel-1", 1, "alice");
        let order_b = order("obj-cancel-1", 1, "bob");
        let mut order_b_other_committee = order("obj-cancel-1", 1, "bob");
        order_b_other_committee.domain.registry_id = "f".repeat(96);
        order_b_other_committee.recovery.lock_id =
            types::fastpay_transfer_lock_id_v1(&order_b_other_committee);
        vote(&guard, &order_a).unwrap();
        let err = attest(&guard, &order_b).unwrap_err();
        assert!(err.contains("validator_signer_double_sign"), "{err}");
        let err = attest(&guard, &order_b_other_committee).unwrap_err();
        assert!(err.contains("validator_signer_double_sign"), "{err}");
        // Re-attesting for the same lock_id A is allowed (idempotent).
        attest(&guard, &order_a).unwrap();

        // Direction 2: cancel attestation for lock C, then vote for conflicting order D refuses
        // both within the same committee and across a committee change.
        let order_c = order("obj-cancel-2", 1, "carol");
        let order_d = order("obj-cancel-2", 1, "dave");
        let mut order_d_other_committee = order("obj-cancel-2", 1, "dave");
        order_d_other_committee.domain.registry_id = "f".repeat(96);
        order_d_other_committee.recovery.lock_id =
            types::fastpay_transfer_lock_id_v1(&order_d_other_committee);
        attest(&guard, &order_c).unwrap();
        // Idempotent re-attestation for lock C succeeds without extra entries.
        let before = guard.fastpay_entries();
        attest(&guard, &order_c).unwrap();
        assert_eq!(guard.fastpay_entries(), before);
        let err = vote(&guard, &order_d).unwrap_err();
        assert!(err.contains("validator_signer_double_sign"), "{err}");
        let err = vote(&guard, &order_d_other_committee).unwrap_err();
        assert!(err.contains("validator_signer_double_sign"), "{err}");

        // Cancel attestation input reservations use WAL v2 and survive reopen.
        drop(guard);
        let wal_text = std::fs::read_to_string(d.state().join("lanes.wal")).unwrap();
        let lines: Vec<&str> = wal_text.lines().collect();
        assert_eq!(lines.len(), 2);
        let cancel_record: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(
            cancel_record["schema"],
            "postfiat.validator-signer.fastpay.v2"
        );
        let reopened = d.open(false);
        let err = vote(&reopened, &order_d_other_committee).unwrap_err();
        assert!(err.contains("validator_signer_double_sign"), "{err}");
    }

    /// Issue #384, step 4: keep only the entries `keep` accepts, in a new
    /// file renamed over `lanes.wal`. Step 2, refusing every order that closes
    /// at or below the pruned height, is not built here.
    fn compact_lanes(directory: &Path, keep: impl Fn(&str, &str) -> bool) {
        let old = std::fs::read_to_string(directory.join("lanes.wal")).unwrap();
        let mut compacted = Vec::new();
        for line in old.lines() {
            let record: serde_json::Value = serde_json::from_str(line).unwrap();
            let entries: fastpay::Entries =
                serde_json::from_value(record["entries"].clone()).unwrap();
            let entries: fastpay::Entries = entries
                .into_iter()
                .filter(|(key, value)| keep(key, value))
                .collect();
            if !entries.is_empty() {
                compacted.extend(fastpay::FastPayLedger::encode(entries).unwrap().0);
            }
        }
        let new = directory.join("lanes.wal.new");
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)
            .unwrap()
            .write_all(&compacted)
            .unwrap();
        std::fs::rename(new, directory.join("lanes.wal")).unwrap();
    }

    /// Dropping an order's entries once its recovery window has closed lets
    /// the key sign a second order for the same input. Under redemption v1 the
    /// first certificate is still payable then, so the input entries stay.
    #[test]
    fn input_entries_must_outlive_the_recovery_window() {
        let closing = |input: &str, to: &str, close: u64| {
            let mut order = order(input, 1, to);
            order.recovery.valid_from_height = close - 8;
            order.recovery.expires_at_height = close - 4;
            order.recovery.recovery_closes_at_height = close;
            order.recovery.lock_id = types::fastpay_transfer_lock_id_v1(&order);
            order
        };
        let paid = closing("coin-1", "alice", 10);
        let open = closing("coin-2", "alice", 40);
        let second = closing("coin-1", "mallory", 40);
        let pruned_through = 20;
        assert!(paid.recovery.recovery_closes_at_height <= pruned_through);
        assert!(second.recovery.recovery_closes_at_height > pruned_through);
        for keep_inputs in [false, true] {
            let d = Directory::new();
            let guard = d.open(true);
            vote(&guard, &paid).unwrap();
            vote(&guard, &open).unwrap();
            assert!(vote(&guard, &second)
                .unwrap_err()
                .contains("validator_signer_double_sign"));
            drop(guard);
            let closed = paid.recovery.lock_id.as_str();
            compact_lanes(&d.state(), |key, value| {
                let of_closed_lock = value == closed || key.ends_with(closed);
                !of_closed_lock || (keep_inputs && key.starts_with("input|"))
            });
            let guard = d.open(false);
            assert_eq!(guard.fastpay_entries(), if keep_inputs { 3 } else { 2 });
            // An order that is still open keeps its input either way.
            assert!(vote(&guard, &closing("coin-2", "mallory", 41))
                .unwrap_err()
                .contains("validator_signer_double_sign"));
            let answer = vote(&guard, &second);
            if keep_inputs {
                assert!(answer.unwrap_err().contains("validator_signer_double_sign"));
            } else {
                answer.expect("the key signs both orders for coin-1");
            }
        }
    }

    #[test]
    fn root_profile_signer_guard_allows_up_to_64_inputs_and_refuses_65() {
        let d = Directory::new();
        let guard = d.open(true);
        let root_public = ValidatorPublicKey {
            node_id: "validator-0".into(),
            algorithm_id: types::validator_profile::ACTIVE.algorithm_id().into(),
            public_key_hex: "cd".repeat(types::validator_profile::ACTIVE.public_key_len()),
        };
        let make_order = |tag: &str, count: usize| {
            let mut o = order("unused", 1, "alice");
            #[cfg(feature = "new-devnet-accounts")]
            {
                o.recovery.owner_key_epoch = Some(1);
            }
            o.inputs = (0..count)
                .map(|index| types::OwnedObjectRef {
                    id: format!("obj-{tag}-{index}"),
                    version: 1,
                })
                .collect();
            o.recovery.lock_id = types::fastpay_transfer_lock_id_v1(&o);
            o
        };
        let vote_root = |o: &types::OwnedTransferOrderV3| -> Result<(), String> {
            let bytes = postfiat_execution::owned_transfer_v3_signing_bytes(o);
            let payload = serde_json::to_string(o).unwrap();
            guard
                .reserve_fastpay(
                    &root_public,
                    postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                    &bytes,
                    Some(&payload),
                )
                .map_err(|error| error.to_string())
        };
        let attest_root = |o: &types::OwnedTransferOrderV3| -> Result<(), String> {
            let attestation = types::FastPayCancelAttestationV1 {
                schema: types::FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string(),
                domain: o.domain.clone(),
                committee_epoch: 1,
                lock_id: o.recovery.lock_id.clone(),
                inputs: o.inputs.clone(),
                validator_id: root_public.node_id.clone(),
                signature_hex: String::new(),
            };
            let bytes = attestation.signing_bytes().unwrap();
            let payload = serde_json::to_string(&attestation).unwrap();
            guard
                .reserve_fastpay(
                    &root_public,
                    types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                    &bytes,
                    Some(&payload),
                )
                .map_err(|error| error.to_string())
        };

        // 16, 17, and 64 inputs succeed for both order votes and cancel attestations.
        for count in [16usize, 17, types::FASTPAY_COMPACT_INPUT_CAP] {
            let order_vote = make_order(&format!("ord-{count}"), count);
            vote_root(&order_vote).unwrap_or_else(|e| panic!("order vote {count} inputs: {e}"));
            let order_cancel = make_order(&format!("cancel-{count}"), count);
            attest_root(&order_cancel)
                .unwrap_or_else(|e| panic!("cancel attestation {count} inputs: {e}"));
        }

        // 65 inputs is refused for both order votes and cancel attestations without writing WAL entries.
        let before = guard.fastpay_entries();
        let over_order = make_order("ord-65", types::FASTPAY_COMPACT_INPUT_CAP + 1);
        let err = vote_root(&over_order).unwrap_err();
        assert!(err.contains("validator_signer_message_invalid"), "{err}");
        let over_cancel = make_order("cancel-65", types::FASTPAY_COMPACT_INPUT_CAP + 1);
        let err = attest_root(&over_cancel).unwrap_err();
        assert!(err.contains("validator_signer_message_invalid"), "{err}");
        assert_eq!(guard.fastpay_entries(), before);
    }
}

/// A key that voted on FastPay before it moved: the node's lock table is
/// imported at initialization, and a conflicting order is refused at once.
#[test]
fn imported_owned_locks_refuse_a_conflicting_order_after_the_move() {
    let d = Directory::new();
    let guard = d.open(true);
    let voted = fastpay_rule::order("obj-9", 2, "alice");
    let mut locks = serde_json::Map::new();
    locks.insert(
        format!("obj-9:2:{}", voted.domain.registry_id),
        serde_json::Value::String(voted.recovery.lock_id.clone()),
    );
    assert_eq!(
        guard.import_owned_locks(&[public()], &locks).unwrap(),
        ImportCount { read: 1, added: 1 }
    );
    drop(guard);
    let guard = d.open(false);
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
    let mut cross_committee_conflict = fastpay_rule::order("obj-9", 2, "mallory");
    cross_committee_conflict.domain.registry_id = "f".repeat(96);
    cross_committee_conflict.recovery.lock_id =
        postfiat_types::fastpay_transfer_lock_id_v1(&cross_committee_conflict);
    let cross_err = guard
        .reserve_fastpay(
            &public(),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&cross_committee_conflict),
            Some(&serde_json::to_string(&cross_committee_conflict).unwrap()),
        )
        .unwrap_err()
        .to_string();
    assert!(
        cross_err.contains("validator_signer_double_sign"),
        "{cross_err}"
    );
    guard
        .reserve_fastpay(
            &public(),
            postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
            &postfiat_execution::owned_transfer_v3_signing_bytes(&voted),
            Some(&serde_json::to_string(&voted).unwrap()),
        )
        .unwrap();
}

mod fastswap_rule {
    use super::*;
    use postfiat_types::*;

    fn domain() -> FastSwapCommitteeDomainV1 {
        FastSwapCommitteeDomainV1 {
            chain: FastSwapChainDomainV1 {
                chain_id: "guard-test".into(),
                genesis_hash: FastSwapOpaqueHashV1([0xaa; 48]),
                protocol_version: 1,
            },
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
            committee_epoch: 2,
            committee_root: FastSwapCommitteeRootV1([7; 48]),
            validator_count: 6,
            quorum: 5,
        }
    }

    fn object(id: u8, version: u64) -> FastObjectKeyV1 {
        FastObjectKeyV1 {
            object_id: FastObjectIdV1([id; 32]),
            version,
        }
    }

    fn effects(swap: u8, objects: &[FastObjectKeyV1], code: &str) -> FastSwapEffectsV1 {
        FastSwapEffectsV1 {
            domain: domain(),
            swap_id: FastSwapIdV1([swap; 48]),
            policy_hash: FastSwapPolicyHashV1([3; 48]),
            decision: FastSwapDecisionV1::Confirm,
            consumed: objects.to_vec(),
            created: Vec::new(),
            fee_burns: Vec::new(),
            receipt: FastSwapReceiptV1 {
                swap_id: FastSwapIdV1([swap; 48]),
                accepted: true,
                code: code.into(),
                consumed_count: objects.len() as u16,
                created_count: 0,
            },
        }
    }

    fn vote(
        effects: &FastSwapEffectsV1,
        phase: FastSwapPhaseV1,
        round: u64,
        decision: FastSwapDecisionV1,
    ) -> FastSwapVoteV1 {
        FastSwapVoteV1 {
            domain: domain(),
            swap_id: effects.swap_id,
            phase,
            round,
            decision: Some(decision),
            justification_digest: None,
            effects_digest: effects.digest().unwrap(),
            receipt_digest: (phase == FastSwapPhaseV1::Effects)
                .then(|| effects.receipt.digest().unwrap()),
            validator_id: "validator-0".into(),
            signature: Vec::new(),
        }
    }

    fn sign(
        guard: &SignerGuard,
        context: &[u8],
        message: Vec<u8>,
        payload: FastSwapSigningPayloadV1,
    ) -> Result<(), String> {
        guard
            .reserve_fastswap(
                &public(),
                context,
                &message,
                Some(&serde_json::to_string(&payload).unwrap()),
            )
            .map_err(|error| error.to_string())
    }

    fn sign_vote(
        guard: &SignerGuard,
        vote: &FastSwapVoteV1,
        effects: Option<&FastSwapEffectsV1>,
    ) -> Result<(), String> {
        sign(
            guard,
            FASTSWAP_VOTE_CONTEXT_V1,
            vote.signing_bytes().unwrap(),
            FastSwapSigningPayloadV1::Vote {
                vote: vote.clone(),
                effects: effects.cloned(),
            },
        )
    }

    fn prepare(guard: &SignerGuard, effects: &FastSwapEffectsV1) -> Result<(), String> {
        sign_vote(
            guard,
            &vote(
                effects,
                FastSwapPhaseV1::Precommit,
                0,
                FastSwapDecisionV1::Confirm,
            ),
            Some(effects),
        )
    }

    fn new_round(
        guard: &SignerGuard,
        effects: &FastSwapEffectsV1,
        target: u64,
        highest: u64,
        lock: Option<(u64, FastSwapDecisionV1)>,
    ) -> Result<(), String> {
        let vote = FastSwapNewRoundVoteV1 {
            domain: domain(),
            swap_id: effects.swap_id,
            target_round: target,
            highest_voted_round: highest,
            locked_round: lock.map(|(round, _)| round),
            locked_value: lock.map(|(_, value)| value),
            locked_certificate_digest: lock.map(|_| FastSwapCertificateDigestV1([9; 48])),
            terminal_decision: None,
            terminal_certificate_digest: None,
            effects_digest: effects.digest().unwrap(),
            validator_id: "validator-0".into(),
            signature: Vec::new(),
        };
        sign(
            guard,
            FASTSWAP_VOTE_CONTEXT_V1,
            vote.signing_bytes().unwrap(),
            FastSwapSigningPayloadV1::NewRound { vote },
        )
    }

    fn refused(result: Result<(), String>, code: &str) {
        let error = result.expect_err("refused");
        assert!(error.contains(code), "{error}");
    }

    /// One swap per object version and one effects digest per swap, across a
    /// restart; cancel-apply requires prepare and a matching cancel lock, and
    /// never releases reserved objects.
    #[test]
    fn cancel_apply_requires_prepare_matching_cancel_lock_and_never_frees_objects() {
        let d = Directory::new();
        let guard = d.open(true);
        let first = effects(1, &[object(1, 1), object(2, 1)], "fastswap_applied");
        // Cancel-apply before prepare is refused.
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::CancelApply,
                    0,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        prepare(&guard, &first).unwrap();
        prepare(&guard, &first).unwrap();
        drop(guard);
        let guard = d.open(false);
        let other = effects(2, &[object(2, 1)], "fastswap_applied");
        refused(prepare(&guard, &other), "validator_signer_double_sign");
        let same_swap_other_effects = effects(1, &[object(1, 1)], "fastswap_applied");
        refused(
            prepare(&guard, &same_swap_other_effects),
            "validator_signer_double_sign",
        );
        // Cancel-apply without any decision lock is refused.
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::CancelApply,
                    0,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        // Lock confirm at round 0: cancel-apply at round 0 is refused.
        sign_vote(
            &guard,
            &vote(
                &first,
                FastSwapPhaseV1::Commit,
                0,
                FastSwapDecisionV1::Confirm,
            ),
            None,
        )
        .unwrap();
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::CancelApply,
                    0,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        // Lock cancel at round 1: wrong round or wrong effects digest is refused.
        sign_vote(
            &guard,
            &vote(
                &first,
                FastSwapPhaseV1::Commit,
                1,
                FastSwapDecisionV1::Cancel,
            ),
            None,
        )
        .unwrap();
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::CancelApply,
                    0,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(
                &guard,
                &vote(
                    &same_swap_other_effects,
                    FastSwapPhaseV1::CancelApply,
                    1,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        // Matching cancel lock at round 1 succeeds and is idempotent.
        sign_vote(
            &guard,
            &vote(
                &first,
                FastSwapPhaseV1::CancelApply,
                1,
                FastSwapDecisionV1::Cancel,
            ),
            None,
        )
        .unwrap();
        sign_vote(
            &guard,
            &vote(
                &first,
                FastSwapPhaseV1::CancelApply,
                1,
                FastSwapDecisionV1::Cancel,
            ),
            None,
        )
        .unwrap();
        // CancelApply retry at a mismatched round after terminal cancel is refused.
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::CancelApply,
                    0,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::CancelApply,
                    2,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        // Recovery Precommit (round > 0) after terminal cancel is refused.
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::Precommit,
                    2,
                    FastSwapDecisionV1::Confirm,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        drop(guard);
        let guard = d.open(false);
        // Reserved objects are never freed by cancel-apply.
        refused(prepare(&guard, &other), "validator_signer_double_sign");
        refused(effects_vote(&guard, &other), "validator_signer_double_sign");
        // Confirm after cancel and opposite Commit after terminal cancel are refused.
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::Effects,
                    1,
                    FastSwapDecisionV1::Confirm,
                ),
                Some(&first),
            ),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::Effects,
                    2,
                    FastSwapDecisionV1::Confirm,
                ),
                Some(&first),
            ),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(
                &guard,
                &vote(
                    &first,
                    FastSwapPhaseV1::Commit,
                    2,
                    FastSwapDecisionV1::Confirm,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        refused(prepare(&guard, &first), "validator_signer_double_sign");
        // A payload that does not encode the message is refused.
        let fresh = effects(3, &[object(3, 1)], "fastswap_applied");
        let honest = vote(
            &fresh,
            FastSwapPhaseV1::Precommit,
            0,
            FastSwapDecisionV1::Confirm,
        );
        refused(
            sign(
                &guard,
                FASTSWAP_VOTE_CONTEXT_V1,
                vote(
                    &first,
                    FastSwapPhaseV1::Precommit,
                    0,
                    FastSwapDecisionV1::Confirm,
                )
                .signing_bytes()
                .unwrap(),
                FastSwapSigningPayloadV1::Vote {
                    vote: honest,
                    effects: Some(fresh),
                },
            ),
            "validator_signer_message_invalid",
        );
    }

    /// Precommit rounds only go up, commit locks never go back or flip,
    /// and new-round votes advance one at a time without understating the
    /// lock: the node's FastSwap store rules.
    #[test]
    fn rounds_and_locks_follow_the_node_rules() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(4, &[object(4, 1)], "fastswap_applied");
        let at = |phase, round, decision| vote(&swap, phase, round, decision);
        use FastSwapDecisionV1::{Cancel, Confirm};
        use FastSwapPhaseV1::{Commit, Precommit};
        refused(
            sign_vote(&guard, &at(Precommit, 1, Cancel), None),
            "validator_signer_double_sign",
        );
        prepare(&guard, &swap).unwrap();
        sign_vote(&guard, &at(Commit, 0, Confirm), None).unwrap();
        refused(
            sign_vote(&guard, &at(Commit, 0, Cancel), None),
            "validator_signer_double_sign",
        );
        refused(
            new_round(&guard, &swap, 1, 0, None),
            "validator_signer_double_sign",
        );
        new_round(&guard, &swap, 1, 0, Some((0, Confirm))).unwrap();
        // The same vote again is signed; another vote for target 1 is not.
        new_round(&guard, &swap, 1, 0, Some((0, Confirm))).unwrap();
        refused(
            new_round(&guard, &swap, 1, 1, Some((0, Confirm))),
            "validator_signer_double_sign",
        );
        sign_vote(&guard, &at(Precommit, 1, Cancel), None).unwrap();
        refused(
            sign_vote(&guard, &at(Precommit, 1, Confirm), None),
            "validator_signer_double_sign",
        );
        refused(prepare(&guard, &swap), "validator_signer_double_sign");
        drop(guard);
        let guard = d.open(false);
        refused(
            sign_vote(&guard, &at(Commit, 0, Confirm), None),
            "validator_signer_double_sign",
        );
        sign_vote(&guard, &at(Commit, 1, Cancel), None).unwrap();
        refused(
            new_round(&guard, &swap, 2, 1, Some((0, Confirm))),
            "validator_signer_double_sign",
        );
        new_round(&guard, &swap, 2, 1, Some((1, Cancel))).unwrap();
    }

    /// An exit and a swap never hold the same object version.
    #[test]
    fn exit_and_swap_reservations_exclude_each_other() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(5, &[object(5, 1)], "fastswap_applied");
        prepare(&guard, &swap).unwrap();
        let exit_effects = FastLaneExitEffectsV1 {
            exit_id: FastLaneExitIdV1([6; 48]),
            consumed: vec![object(5, 1)],
            claim: FastLaneExitClaimV1 {
                owner_address: None,
                exit_claim_id: FastSwapExitClaimIdV1([6; 48]),
                committee: domain(),
                owner_pubkey: vec![1, 2, 3],
                destination_address: "pf-destination".into(),
                asset_id: FastAssetIdV1([8; 48]),
                asset_rule_hash: FastAssetRuleHashV1([8; 48]),
                amount_atoms: 10,
            },
        };
        let exit_vote = FastLaneExitVoteV1 {
            committee: domain(),
            exit_id: exit_effects.exit_id,
            effects_digest: exit_effects.digest().unwrap(),
            validator_id: "validator-0".into(),
            signature: Vec::new(),
        };
        refused(
            sign(
                &guard,
                FASTLANE_EXIT_VOTE_CONTEXT_V1,
                exit_vote.signing_bytes().unwrap(),
                FastSwapSigningPayloadV1::Exit {
                    vote: exit_vote.clone(),
                    effects: exit_effects.clone(),
                },
            ),
            "validator_signer_double_sign",
        );
    }

    /// Checkpoints: the WAL sequence never goes back for one previous
    /// checkpoint, and one checkpoint per sequence. Control votes: one
    /// action per (epoch, kind, target).
    #[test]
    fn checkpoint_and_control_votes_keep_one_answer_per_slot() {
        let d = Directory::new();
        let guard = d.open(true);
        let checkpoint = |sequence: u64, root: u8| FastLaneCheckpointVoteV1 {
            checkpoint: FastLaneCheckpointV1 {
                previous_checkpoint_id: None,
                committee: domain(),
                live_object_root: FastSwapOpaqueHashV1([root; 48]),
                live_object_totals: Vec::new(),
                exit_claim_root: FastSwapOpaqueHashV1([0; 48]),
                exit_claim_totals: Vec::new(),
                pending_fee_burn_totals: Vec::new(),
                terminal_root: FastSwapOpaqueHashV1([0; 48]),
                highest_wal_sequence: sequence,
                active_policy_hashes: Vec::new(),
                imported_deposit_root: FastSwapOpaqueHashV1([0; 48]),
                redeemed_exit_claim_root: FastSwapOpaqueHashV1([0; 48]),
                drain_ready: false,
                fenced_policy_epochs: Vec::new(),
                handoff: None,
            },
            validator_id: "validator-0".into(),
            signature: Vec::new(),
        };
        let sign_checkpoint = |guard: &SignerGuard, vote: FastLaneCheckpointVoteV1| {
            sign(
                guard,
                FASTLANE_CHECKPOINT_CONTEXT_V1,
                vote.signing_bytes().unwrap(),
                FastSwapSigningPayloadV1::Checkpoint { vote },
            )
        };
        sign_checkpoint(&guard, checkpoint(10, 1)).unwrap();
        sign_checkpoint(&guard, checkpoint(10, 1)).unwrap();
        refused(
            sign_checkpoint(&guard, checkpoint(10, 2)),
            "validator_signer_double_sign",
        );
        refused(
            sign_checkpoint(&guard, checkpoint(9, 1)),
            "validator_signer_stale_round",
        );
        sign_checkpoint(&guard, checkpoint(11, 2)).unwrap();
        // The node's export carries its WAL sequence: no checkpoint below it,
        // for any previous checkpoint.
        let mut export = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: Vec::new(),
            reservations: Vec::new(),
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: Some(20),
        };
        guard.import_fastswap_state(&[public()], &export).unwrap();
        let mut other_previous = checkpoint(19, 3);
        other_previous.checkpoint.previous_checkpoint_id = Some(FastLaneCheckpointIdV1([4; 48]));
        refused(
            sign_checkpoint(&guard, other_previous),
            "validator_signer_stale_round",
        );
        export.checkpoint_floor = Some(15);
        assert_eq!(
            guard
                .import_fastswap_state(&[public()], &export)
                .unwrap()
                .added,
            0
        );
        sign_checkpoint(&guard, checkpoint(20, 3)).unwrap();

        let control = |height: u64| {
            let action = FastLaneControlActionV1::StopPrepare {
                fence: FastLanePrepareFenceV1 {
                    committee_epoch: 2,
                    policy_epoch: 7,
                    finalized_primary_height: height,
                },
            };
            let vote = FastLaneControlVoteV1 {
                committee: domain(),
                action_digest: action.digest().unwrap(),
                validator_id: "validator-0".into(),
                signature: Vec::new(),
            };
            (vote, action)
        };
        let sign_control =
            |guard: &SignerGuard,
             (vote, action): (FastLaneControlVoteV1, FastLaneControlActionV1)| {
                sign(
                    guard,
                    FASTLANE_CONTROL_CONTEXT_V1,
                    vote.signing_bytes().unwrap(),
                    FastSwapSigningPayloadV1::Control { vote, action },
                )
            };
        sign_control(&guard, control(100)).unwrap();
        sign_control(&guard, control(100)).unwrap();
        refused(
            sign_control(&guard, control(101)),
            "validator_signer_double_sign",
        );
    }

    /// The node's state, imported at initialization, counts at once.
    #[test]
    fn imported_fastswap_state_refuses_a_conflicting_prepare() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(7, &[object(7, 1)], "fastswap_applied");
        let export = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![FastSwapSignerExportSwapV1 {
                swap_id: bytes_to_hex(&swap.swap_id.0),
                effects_digest: bytes_to_hex(&swap.digest().unwrap().0),
                highest_precommit_round: 0,
                highest_new_round_vote: 0,
                lock: None,
                terminal: None,
                superseded: false,
            }],
            reservations: vec![(
                bytes_to_hex(&[7; 32]),
                1,
                format!("swap:2:{}", bytes_to_hex(&swap.swap_id.0)),
            )],
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        assert_eq!(
            guard.import_fastswap_state(&[public()], &export).unwrap(),
            ImportCount { read: 3, added: 3 }
        );
        drop(guard);
        let guard = d.open(false);
        refused(
            prepare(&guard, &effects(8, &[object(7, 1)], "fastswap_applied")),
            "validator_signer_double_sign",
        );
        prepare(&guard, &swap).unwrap();
    }

    /// Review R-D: for a target already signed, only the identical vote is
    /// signed again; a different one (here hiding the lock) is refused.
    #[test]
    fn a_new_round_vote_for_a_signed_target_is_only_re_sent_identically() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(20, &[object(20, 1)], "fastswap_applied");
        use FastSwapDecisionV1::Confirm;
        prepare(&guard, &swap).unwrap();
        sign_vote(
            &guard,
            &vote(&swap, FastSwapPhaseV1::Commit, 0, Confirm),
            None,
        )
        .unwrap();
        new_round(&guard, &swap, 1, 0, Some((0, Confirm))).unwrap();
        refused(
            new_round(&guard, &swap, 1, 0, None),
            "validator_signer_double_sign",
        );
        new_round(&guard, &swap, 1, 0, Some((0, Confirm))).unwrap();
        // A skip signs nothing twice and is allowed; going back is not.
        new_round(&guard, &swap, 3, 0, Some((0, Confirm))).unwrap();
        refused(
            new_round(&guard, &swap, 2, 0, Some((0, Confirm))),
            "validator_signer_double_sign",
        );
        drop(guard);
        let guard = d.open(false);
        refused(
            new_round(&guard, &swap, 3, 0, None),
            "validator_signer_double_sign",
        );
        new_round(&guard, &swap, 3, 0, Some((0, Confirm))).unwrap();
    }

    fn effects_vote(guard: &SignerGuard, swap: &FastSwapEffectsV1) -> Result<(), String> {
        sign_vote(
            guard,
            &vote(
                swap,
                FastSwapPhaseV1::Effects,
                0,
                FastSwapDecisionV1::Confirm,
            ),
            Some(swap),
        )
    }

    /// An unchecked effects vote cannot supersede a prepared swap or free its
    /// objects, while honest catch-up confirmation on unreserved objects still
    /// succeeds.
    #[test]
    fn unchecked_effects_vote_cannot_supersede_prepared_swap_or_free_objects() {
        let d = Directory::new();
        let guard = d.open(true);
        let s1 = effects(21, &[object(21, 1), object(22, 1)], "fastswap_applied");
        prepare(&guard, &s1).unwrap();
        let entries_before = guard.fastpay_entries();

        // Fabricated effects vote colliding with prepared s1 is refused atomically.
        let s2 = effects(23, &[object(21, 1), object(23, 1)], "fastswap_applied");
        refused(effects_vote(&guard, &s2), "validator_signer_double_sign");
        assert_eq!(guard.fastpay_entries(), entries_before);

        drop(guard);
        let guard = d.open(false);
        // s1's objects remain held; another swap cannot prepare object(22, 1).
        refused(
            prepare(&guard, &effects(24, &[object(22, 1)], "fastswap_applied")),
            "validator_signer_double_sign",
        );
        // Honest apply on prepared s1 still succeeds.
        effects_vote(&guard, &s1).unwrap();
        // Recovery Precommit (round > 0) and opposite Commit after terminal confirm are refused.
        refused(
            sign_vote(
                &guard,
                &vote(
                    &s1,
                    FastSwapPhaseV1::Precommit,
                    1,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(
                &guard,
                &vote(&s1, FastSwapPhaseV1::Commit, 1, FastSwapDecisionV1::Cancel),
                None,
            ),
            "validator_signer_double_sign",
        );

        // Honest 6th-validator catch_up_confirm on unreserved object(23, 1) succeeds.
        let catch_up = effects(25, &[object(23, 1)], "fastswap_applied");
        effects_vote(&guard, &catch_up).unwrap();
        drop(guard);
        let guard = d.open(false);
        effects_vote(&guard, &catch_up).unwrap();
        refused(
            prepare(&guard, &effects(26, &[object(23, 1)], "fastswap_applied")),
            "validator_signer_double_sign",
        );

        // Effects is refused at or below a cancel decision lock round, and
        // allowed at a higher round before any terminal answer.
        let recovered = effects(27, &[object(27, 1)], "fastswap_applied");
        prepare(&guard, &recovered).unwrap();
        sign_vote(
            &guard,
            &vote(
                &recovered,
                FastSwapPhaseV1::Commit,
                1,
                FastSwapDecisionV1::Cancel,
            ),
            None,
        )
        .unwrap();
        refused(
            sign_vote(
                &guard,
                &vote(
                    &recovered,
                    FastSwapPhaseV1::Effects,
                    0,
                    FastSwapDecisionV1::Confirm,
                ),
                Some(&recovered),
            ),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(
                &guard,
                &vote(
                    &recovered,
                    FastSwapPhaseV1::Effects,
                    1,
                    FastSwapDecisionV1::Confirm,
                ),
                Some(&recovered),
            ),
            "validator_signer_double_sign",
        );
        sign_vote(
            &guard,
            &vote(
                &recovered,
                FastSwapPhaseV1::Effects,
                2,
                FastSwapDecisionV1::Confirm,
            ),
            Some(&recovered),
        )
        .unwrap();
    }

    /// An effects vote carries its effects; without them it is refused.
    #[test]
    fn an_effects_vote_needs_its_effects() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(26, &[object(26, 1)], "fastswap_applied");
        refused(
            sign_vote(
                &guard,
                &vote(
                    &swap,
                    FastSwapPhaseV1::Effects,
                    0,
                    FastSwapDecisionV1::Confirm,
                ),
                None,
            ),
            "validator_signer_message_invalid",
        );
        effects_vote(&guard, &swap).unwrap();
        effects_vote(&guard, &swap).unwrap();
    }

    fn export_for(validator: &str, swap: &FastSwapEffectsV1, round: u64) -> FastSwapSignerExportV1 {
        FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: validator.into(),
            committee_epoch: 2,
            swaps: vec![FastSwapSignerExportSwapV1 {
                swap_id: bytes_to_hex(&swap.swap_id.0),
                effects_digest: bytes_to_hex(&swap.digest().unwrap().0),
                highest_precommit_round: round,
                highest_new_round_vote: 0,
                lock: None,
                terminal: None,
                superseded: false,
            }],
            reservations: swap
                .consumed
                .iter()
                .map(|key| {
                    (
                        bytes_to_hex(&key.object_id.0),
                        key.version,
                        format!("swap:2:{}", bytes_to_hex(&swap.swap_id.0)),
                    )
                })
                .collect(),
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        }
    }

    /// Review R-F: an export for a validator whose key the signer does not
    /// hold is refused, not imported as nothing.
    #[test]
    fn an_export_for_another_validator_is_refused() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(27, &[object(27, 1)], "fastswap_applied");
        let error = guard
            .import_fastswap_state(&[public()], &export_for("validator-9", &swap, 0))
            .unwrap_err()
            .to_string();
        assert!(error.contains("validator_signer_import_empty"), "{error}");
        assert_eq!(guard.fastpay_entries(), 0);
    }

    /// An import on an existing record adds what is missing, raises rounds,
    /// keeps what is recorded, and refuses a conflict before writing.
    #[test]
    fn a_second_import_adds_and_raises_and_refuses_conflicts() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(28, &[object(28, 1)], "fastswap_applied");
        prepare(&guard, &swap).unwrap();
        let count = guard
            .import_fastswap_state(&[public()], &export_for("validator-0", &swap, 2))
            .unwrap();
        assert_eq!(count, ImportCount { read: 3, added: 1 });
        refused(
            sign_vote(
                &guard,
                &vote(
                    &swap,
                    FastSwapPhaseV1::Precommit,
                    2,
                    FastSwapDecisionV1::Cancel,
                ),
                None,
            ),
            "validator_signer_double_sign",
        );
        // A lower round imports nothing.
        let count = guard
            .import_fastswap_state(&[public()], &export_for("validator-0", &swap, 1))
            .unwrap();
        assert_eq!(count, ImportCount { read: 3, added: 0 });
        // Another swap holding the same object conflicts: nothing written.
        let entries = guard.fastpay_entries();
        let other = effects(29, &[object(28, 1)], "fastswap_applied");
        let error = guard
            .import_fastswap_state(&[public()], &export_for("validator-0", &other, 0))
            .unwrap_err()
            .to_string();
        assert!(error.contains("validator_signer_state_invalid"), "{error}");
        assert_eq!(guard.fastpay_entries(), entries);
    }

    /// Review R-G: one swap id has one set of marks whatever committee epoch
    /// the caller names; its id commits to an intent of one epoch.
    #[test]
    fn a_swap_is_one_swap_under_any_committee_epoch() {
        let d = Directory::new();
        let guard = d.open(true);
        let s = effects(30, &[object(30, 1)], "fastswap_applied");
        prepare(&guard, &s).unwrap();
        let mut other = effects(30, &[object(31, 1)], "fastswap_applied");
        other.domain.committee_epoch = 3;
        let mut v = vote(
            &other,
            FastSwapPhaseV1::Precommit,
            0,
            FastSwapDecisionV1::Confirm,
        );
        v.domain.committee_epoch = 3;
        v.effects_digest = other.digest().unwrap();
        refused(
            sign_vote(&guard, &v, Some(&other)),
            "validator_signer_double_sign",
        );
    }

    /// A confirmed swap's consumed objects can never be superseded by a
    /// fabricated effects vote for another swap (no double-spend).
    #[test]
    fn a_confirmed_swap_cannot_be_superseded_by_another_effects_vote() {
        let d = Directory::new();
        let guard = d.open(true);
        let confirmed = effects(40, &[object(40, 1)], "fastswap_applied");
        prepare(&guard, &confirmed).unwrap();
        effects_vote(&guard, &confirmed).unwrap();
        drop(guard);
        let guard = d.open(false);
        let entries_before = guard.fastpay_entries();
        let fabricated = effects(41, &[object(40, 1), object(41, 1)], "fastswap_applied");
        refused(
            effects_vote(&guard, &fabricated),
            "validator_signer_double_sign",
        );
        assert_eq!(guard.fastpay_entries(), entries_before);
        // The confirmed swap remains intact and still holds object(40, 1);
        // object(41, 1) was not reserved by the refused fabricated vote.
        effects_vote(&guard, &confirmed).unwrap();
        refused(
            prepare(&guard, &effects(42, &[object(40, 1)], "fastswap_applied")),
            "validator_signer_double_sign",
        );
        prepare(&guard, &effects(43, &[object(41, 1)], "fastswap_applied")).unwrap();
    }

    /// Once imported as superseded, a swap cannot later receive round-0 prepare,
    /// recovery Precommit, Commit, Effects, CancelApply, or NewRound votes.
    #[test]
    fn a_superseded_swap_cannot_receive_precommit_commit_or_effects_votes() {
        let d = Directory::new();
        let guard = d.open(true);
        let loser = effects(44, &[object(44, 1), object(45, 1)], "fastswap_applied");
        let export = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![FastSwapSignerExportSwapV1 {
                swap_id: bytes_to_hex(&loser.swap_id.0),
                effects_digest: bytes_to_hex(&loser.digest().unwrap().0),
                highest_precommit_round: 1,
                highest_new_round_vote: 0,
                lock: Some((1, "cancel".to_string())),
                terminal: None,
                superseded: true,
            }],
            reservations: Vec::new(),
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        guard.import_fastswap_state(&[public()], &export).unwrap();
        drop(guard);
        let guard = d.open(false);
        use FastSwapDecisionV1::{Cancel, Confirm};
        use FastSwapPhaseV1::{CancelApply, Commit, Precommit};
        refused(prepare(&guard, &loser), "validator_signer_double_sign");
        refused(
            sign_vote(&guard, &vote(&loser, Precommit, 2, Confirm), None),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(&guard, &vote(&loser, Precommit, 2, Cancel), None),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(&guard, &vote(&loser, Commit, 1, Confirm), None),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(&guard, &vote(&loser, Commit, 2, Cancel), None),
            "validator_signer_double_sign",
        );
        refused(effects_vote(&guard, &loser), "validator_signer_double_sign");
        refused(
            sign_vote(&guard, &vote(&loser, CancelApply, 1, Cancel), None),
            "validator_signer_double_sign",
        );
        refused(
            new_round(&guard, &loser, 2, 1, Some((1, Cancel))),
            "validator_signer_double_sign",
        );
    }

    /// Re-import can mark a swap superseded while keeping existing object
    /// reservations, and refuses to move an existing object reservation even if
    /// its recorded holder is cancelled or superseded.
    #[test]
    fn import_cannot_move_existing_object_reservation_even_if_holder_cancelled_or_superseded() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap_entry = |swap: &FastSwapEffectsV1,
                          round: u64,
                          terminal: Option<String>,
                          superseded: bool| FastSwapSignerExportSwapV1 {
            swap_id: bytes_to_hex(&swap.swap_id.0),
            effects_digest: bytes_to_hex(&swap.digest().unwrap().0),
            highest_precommit_round: round,
            highest_new_round_vote: 0,
            lock: None,
            terminal,
            superseded,
        };
        let confirm_terminal = |swap: &FastSwapEffectsV1| {
            format!(
                "confirm|{}|{}",
                bytes_to_hex(&swap.digest().unwrap().0),
                bytes_to_hex(&swap.receipt.digest().unwrap().0),
            )
        };
        let holder = |swap: &FastSwapEffectsV1| format!("swap:2:{}", bytes_to_hex(&swap.swap_id.0));

        let s1 = effects(50, &[object(50, 1), object(51, 1)], "fastswap_applied");
        let s_cancel = effects(52, &[object(52, 1)], "fastswap_applied");
        let s_confirmed = effects(53, &[object(53, 1)], "fastswap_applied");
        let first_export = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![
                swap_entry(&s1, 0, None, false),
                swap_entry(&s_cancel, 0, Some("cancel".to_string()), false),
                swap_entry(&s_confirmed, 0, Some(confirm_terminal(&s_confirmed)), false),
            ],
            reservations: vec![
                (bytes_to_hex(&[50; 32]), 1, holder(&s1)),
                (bytes_to_hex(&[51; 32]), 1, holder(&s1)),
                (bytes_to_hex(&[52; 32]), 1, holder(&s_cancel)),
                (bytes_to_hex(&[53; 32]), 1, holder(&s_confirmed)),
            ],
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        guard
            .import_fastswap_state(&[public()], &first_export)
            .unwrap();

        // Add-only import can mark s1 superseded without moving any fso reservation.
        let supersede_only = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![swap_entry(&s1, 0, None, true)],
            reservations: Vec::new(),
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        guard
            .import_fastswap_state(&[public()], &supersede_only)
            .unwrap();
        assert_eq!(
            guard
                .import_fastswap_state(&[public()], &supersede_only)
                .unwrap()
                .added,
            0
        );
        drop(guard);
        let guard = d.open(false);

        // Superseded s1 is blocked from further voting.
        refused(prepare(&guard, &s1), "validator_signer_double_sign");
        refused(effects_vote(&guard, &s1), "validator_signer_double_sign");
        refused(
            new_round(&guard, &s1, 1, 0, None),
            "validator_signer_double_sign",
        );

        let entries_before = guard.fastpay_entries();

        // Moving an object held by superseded s1 is refused atomically.
        let s2 = effects(54, &[object(50, 1)], "fastswap_applied");
        let move_superseded = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![
                swap_entry(&s1, 0, None, true),
                swap_entry(&s2, 0, Some(confirm_terminal(&s2)), false),
            ],
            reservations: vec![(bytes_to_hex(&[50; 32]), 1, holder(&s2))],
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        let error = guard
            .import_fastswap_state(&[public()], &move_superseded)
            .unwrap_err()
            .to_string();
        assert!(error.contains("validator_signer_state_invalid"), "{error}");
        assert_eq!(guard.fastpay_entries(), entries_before);

        // Moving an object held by cancelled s_cancel is also refused atomically.
        let s3 = effects(55, &[object(52, 1)], "fastswap_applied");
        let move_cancelled = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![
                swap_entry(&s_cancel, 0, Some("cancel".to_string()), false),
                swap_entry(&s3, 0, None, false),
            ],
            reservations: vec![(bytes_to_hex(&[52; 32]), 1, holder(&s3))],
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        let error = guard
            .import_fastswap_state(&[public()], &move_cancelled)
            .unwrap_err()
            .to_string();
        assert!(error.contains("validator_signer_state_invalid"), "{error}");
        assert_eq!(guard.fastpay_entries(), entries_before);

        // Moving an object held by confirmed s_confirmed is also refused.
        let s4 = effects(56, &[object(53, 1)], "fastswap_applied");
        let move_confirmed = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![
                swap_entry(&s_confirmed, 0, None, true),
                swap_entry(&s4, 0, None, false),
            ],
            reservations: vec![(bytes_to_hex(&[53; 32]), 1, holder(&s4))],
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        let error = guard
            .import_fastswap_state(&[public()], &move_confirmed)
            .unwrap_err()
            .to_string();
        assert!(error.contains("validator_signer_state_invalid"), "{error}");
        assert_eq!(guard.fastpay_entries(), entries_before);

        // Duplicate conflicting fso entries within one incoming export are refused atomically.
        let s5 = effects(57, &[object(57, 1)], "fastswap_applied");
        let s6 = effects(58, &[object(57, 1)], "fastswap_applied");
        let duplicate_fso = FastSwapSignerExportV1 {
            schema: FASTSWAP_SIGNER_EXPORT_SCHEMA_V1.to_string(),
            validator_id: "validator-0".into(),
            committee_epoch: 2,
            swaps: vec![
                swap_entry(&s5, 0, Some("cancel".to_string()), false),
                swap_entry(&s6, 0, None, false),
            ],
            reservations: vec![
                (bytes_to_hex(&[57; 32]), 1, holder(&s5)),
                (bytes_to_hex(&[57; 32]), 1, holder(&s6)),
            ],
            controls: Vec::new(),
            exits: Vec::new(),
            checkpoint_floor: None,
        };
        let error = guard
            .import_fastswap_state(&[public()], &duplicate_fso)
            .unwrap_err()
            .to_string();
        assert!(error.contains("validator_signer_state_invalid"), "{error}");
        assert_eq!(guard.fastpay_entries(), entries_before);
    }

    /// A catch-up effects vote consuming the maximum 40 unreserved inputs adds
    /// 42 entries (40 fso + fsw + fst), which fits within `MAX_ENTRIES_PER_REQUEST`,
    /// while colliding with any prepared swap is refused.
    #[test]
    fn a_forty_input_catch_up_effects_vote_on_unreserved_objects_succeeds() {
        let d = Directory::new();
        let guard = d.open(true);
        let objects: Vec<FastObjectKeyV1> = (0u8..40u8).map(|i| object(60 + i, 1)).collect();
        let catch_up = effects(141, &objects, "fastswap_applied");
        effects_vote(&guard, &catch_up).unwrap();
        // Every consumed object is now held by catch_up.
        refused(
            prepare(&guard, &effects(142, &[objects[0]], "fastswap_applied")),
            "validator_signer_double_sign",
        );
        refused(
            prepare(&guard, &effects(143, &[objects[39]], "fastswap_applied")),
            "validator_signer_double_sign",
        );
        // A catch-up effects vote colliding with a prepared swap is refused.
        let prepared_swap = effects(144, &[object(120, 1)], "fastswap_applied");
        prepare(&guard, &prepared_swap).unwrap();
        let colliding = effects(145, &[object(120, 1), object(121, 1)], "fastswap_applied");
        refused(
            effects_vote(&guard, &colliding),
            "validator_signer_double_sign",
        );
    }

    /// Recording a Commit vote at round r raises `fsp` (`highest_precommit_round`)
    /// to at least r, preventing later stale Precommit or NewRound votes at <= r.
    #[test]
    fn commit_vote_raises_highest_precommit_round() {
        let d = Directory::new();
        let guard = d.open(true);
        let swap = effects(150, &[object(150, 1)], "fastswap_applied");
        use FastSwapDecisionV1::{Cancel, Confirm};
        use FastSwapPhaseV1::{Commit, Precommit};
        prepare(&guard, &swap).unwrap();
        // Jump straight to Commit at round 2 (from a round-2 PrecommitQC).
        sign_vote(&guard, &vote(&swap, Commit, 2, Confirm), None).unwrap();
        drop(guard);
        let guard = d.open(false);
        // Re-signing the same round-2 commit is idempotent.
        sign_vote(&guard, &vote(&swap, Commit, 2, Confirm), None).unwrap();
        // Precommit at rounds <= 2 is now stale and refused.
        refused(
            sign_vote(&guard, &vote(&swap, Precommit, 1, Cancel), None),
            "validator_signer_double_sign",
        );
        refused(
            sign_vote(&guard, &vote(&swap, Precommit, 2, Cancel), None),
            "validator_signer_double_sign",
        );
        // NewRound targeting rounds <= 2 is refused, and target 3 cannot
        // understate highest_voted_round < 2.
        refused(
            new_round(&guard, &swap, 1, 0, Some((2, Confirm))),
            "validator_signer_double_sign",
        );
        refused(
            new_round(&guard, &swap, 2, 2, Some((2, Confirm))),
            "validator_signer_double_sign",
        );
        refused(
            new_round(&guard, &swap, 3, 1, Some((2, Confirm))),
            "validator_signer_double_sign",
        );
        // Round 3 with accurate highest_voted_round and lock succeeds.
        new_round(&guard, &swap, 3, 2, Some((2, Confirm))).unwrap();
        sign_vote(&guard, &vote(&swap, Precommit, 3, Confirm), None).unwrap();
    }
}
