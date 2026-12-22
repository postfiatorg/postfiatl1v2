//! Run with the disposable validator_profile_network keyed testnet fixture.
use super::*;
use crate::{cobalt_authority as authority, cobalt_authority_certificate::*, cobalt_shadow::*};
use postfiat_consensus_cobalt::{
    certify_validator_registry_update, EssentialSubsetConfig, ValidatorRegistryUpdateRequest,
};
use postfiat_crypto_provider::signature::{keygen, sign};
use postfiat_types::{
    validator_profile::*, CobaltValidatorUpdateDecisionCertificateV1,
    SignedCobaltValidatorUpdateAuthorizationV1, ValidatorDecisionV1, ValidatorRegistryEntry,
};
use std::fs;
fn dir() -> PathBuf {
    PathBuf::from(std::env::var_os("PROFILE_FIXTURE").unwrap())
}
fn load<T: serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&fs::read(dir().join(name)).unwrap()).unwrap()
}
fn key(name: &str) -> Vec<u8> {
    let f: ValidatorKeyFile = load(name);
    hex_to_bytes(&f.validators[0].private_key_hex).unwrap()
}
fn council(msg: &[u8]) -> Approval {
    Approval {
        position: 0,
        signature: bytes_to_hex(
            &sign(
                EMERGENCY,
                &key("council-0-governance.json"),
                GOVERNANCE_CONTEXT,
                msg,
            )
            .unwrap(),
        ),
    }
}
fn vote_file(r: &ValidatorRegistry, id: &str) -> String {
    if id == "validator-0"
        && r.validators[0].public_key_hex
            == load::<ValidatorKeyFile>("validator-0-new.json").validators[0].public_key_hex
    {
        "validator-0-new.json".into()
    } else {
        format!("{id}-active.json")
    }
}

fn decide(
    g: &Genesis,
    s: &GovernanceState,
    r: &ValidatorRegistry,
    graph: TrustGraph,
    h: u64,
    payload: String,
) -> CobaltValidatorUpdateDecisionCertificateV1 {
    let tmp = tempfile::tempdir().unwrap();
    let ids = active_validator_ids(s).unwrap();
    let q = bft_quorum_threshold(ids.len()).unwrap();
    let root = validator_registry_root(r, &ids).unwrap();
    let mut services = ids
        .iter()
        .map(|id| {
            CobaltShadowService::initialize_with_scheme(
                tmp.path().join(format!("{h}-{id}")),
                CobaltShadowIdentity {
                    node_id: id.clone(),
                    chain_id: g.chain_id.clone(),
                    genesis_hash: genesis_hash(g),
                    protocol_version: g.protocol_version,
                },
                CobaltShadowLimits::default(),
                ACTIVE,
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let bindings = services
        .iter()
        .zip(&ids)
        .map(|(service, id)| {
            service
                .create_validator_binding(root.clone(), &dir().join(vote_file(r, id)))
                .unwrap()
        })
        .collect();
    let mut manifest =
        build_registry_binding_manifest(root, r.clone(), bindings, q, graph.activation_height)
            .unwrap();
    manifest.trust_graph = graph;

    let prior = prior_decision(s).unwrap();
    let round = next_cobalt_decision_round(h, prior.as_ref()).unwrap();
    let proposal = services[0]
        .create_protocol_proposal(&manifest, round, payload)
        .unwrap();
    let contributions = services
        .iter_mut()
        .map(|service| {
            service
                .create_protocol_contribution_at_activation_height(&manifest, &proposal, h)
                .unwrap()
        })
        .collect();
    let transcript = assemble_protocol_transcript_at_activation_height_extending(
        &manifest,
        proposal,
        contributions,
        prior.as_ref(),
        h,
    )
    .unwrap();
    compact_cobalt_validator_update_decision_certificate(
        CobaltValidatorUpdateDecisionCertificateV1 {
            schema: postfiat_types::COBALT_VALIDATOR_UPDATE_DECISION_CERTIFICATE_SCHEMA_V1.into(),
            registry_binding: serde_json::to_value(manifest).unwrap(),
            protocol_transcript: serde_json::to_value(transcript).unwrap(),
        },
    )
    .unwrap()
}
fn handover(
    g: &Genesis,
    s: &GovernanceState,
    r: &ValidatorRegistry,
    h: u64,
    parent: &str,
) -> GovernanceActionBatch {
    let ids = active_validator_ids(s).unwrap();
    let root = validator_registry_root(r, &ids).unwrap();
    let graph = cobalt_successor_graph(&cobalt_domain(g), &root, &ids, h, None).unwrap();

    let old = foundation_graph(&cobalt_domain(g), &root, &ids, h).unwrap();
    let payload =
        authority::handover_payload(parent, s, h, &root, &graph.trust_graph_root).unwrap();
    let cert = decide(g, s, r, old.clone(), h, payload.clone());
    let lock = verify_cobalt_validator_update_decision_certificate(
        &cert,
        &cobalt_domain(g),
        r,
        &ids,
        &root,
        &old.trust_graph_root,
        &payload,
        h - 1,
        h,
        None,
    )
    .unwrap()
    .decision_id;
    let mut t = build_unsigned_cobalt_authority_transition(
        g,
        s,
        r,
        h,
        Some(lock),
        Some(graph.trust_graph_root),
    )
    .unwrap();
    for id in &ids {
        let mut a = postfiat_types::SignedCobaltAuthorityTransitionApprovalV1 {
            schema: postfiat_types::SIGNED_COBALT_AUTHORITY_TRANSITION_APPROVAL_SCHEMA_V1.into(),
            validator: id.clone(),
            old_registry_root: root.clone(),
            proposal_slot: h,
            expires_at_height: h + 1,
            algorithm_id: ACTIVE.algorithm_id().into(),
            signature_hex: String::new(),
        };
        a.signature_hex = bytes_to_hex(
            &sign(
                ACTIVE,
                &key(&vote_file(r, id)),
                COBALT_AUTHORITY_TRANSITION_SIGNATURE_CONTEXT_V1,
                &cobalt_authority_transition_approval_signing_bytes(&t, &a).unwrap(),
            )
            .unwrap(),
        );
        t.approvals.push(a);
    }

    let mut b = GovernanceActionBatch::new("", vec![]);
    b.cobalt_authority_transitions.push(t);
    b.validator_decision_v1 = Some(ValidatorDecisionV1 {
        approvals: vec![],
        readiness: vec![],
        handover: Some(cert),
    });
    b
}
fn profile_change(
    g: &Genesis,
    s: &GovernanceState,
    h: u64,
    op: &str,
    subject: &str,
) -> ValidatorChange {
    let epoch = g
        .validator_profile
        .as_ref()
        .unwrap()
        .epoch_at(&s.validator_changes, h)
        .unwrap();
    let admission = (op == "admit").then(|| {
        (
            keygen(ACTIVE).unwrap(),
            keygen(EMERGENCY).unwrap(),
            keygen(EMERGENCY).unwrap(),
        )
    });
    let change = match op {
        "rotate_key" => Change::Rotate {
            validator_id: subject.into(),
            new_vote_key: load::<ValidatorKeyFile>("validator-0-new.json").validators[0]
                .public_key_hex
                .clone(),
        },
        "remove" => Change::Remove {
            validator_id: subject.into(),
        },
        _ => {
            let (a, e, l) = admission.as_ref().unwrap();
            Change::Admit {
                binding: Box::new(ValidatorBinding {
                    validator_id: subject.into(),
                    vote_key: bytes_to_hex(&a.public_key),
                    emergency_key: bytes_to_hex(&e.public_key),
                    link_key: bytes_to_hex(&l.public_key),
                }),
                vote_proof: None,
                emergency_proof: String::new(),
                link_proof: String::new(),
            }
        }
    };
    let mut v = ValidatorChange {
        nonce: s.profile_governance_nonce + 1,
        first_effective: h + 1,
        previous_roster: bytes_to_hex(&epoch.digest(g.root_account_hash.unwrap()).unwrap()),
        change,
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    let body = v.signing_body(&genesis_hash(g)).unwrap();
    let proof = |slot: u8, k: &[u8]| {
        bytes_to_hex(
            &sign(
                if slot == 0 { ACTIVE } else { EMERGENCY },
                k,
                REGISTRATION_CONTEXT,
                &[body.as_slice(), &[slot]].concat(),
            )
            .unwrap(),
        )
    };
    if op == "rotate_key" {
        v.replacement_proof = Some(proof(0, &key("validator-0-new.json")));
        v.fallback_approval = Some(proof(2, &key("validator-0-emergency.json")));
    }
    if let (
        Some((a, e, l)),
        Change::Admit {
            vote_proof,
            emergency_proof,
            link_proof,
            ..
        },
    ) = (admission, &mut v.change)
    {
        *vote_proof = Some(proof(0, &a.private_key));
        *emergency_proof = proof(2, &e.private_key);
        *link_proof = proof(3, &l.private_key);
    }
    v
}

fn update(
    g: &Genesis,
    s: &GovernanceState,
    r: &ValidatorRegistry,
    h: u64,
    parent: &str,
    op: &str,
    subject: &str,
) -> GovernanceActionBatch {
    let d = cobalt_domain(g);
    let v = profile_change(g, s, h, op, subject);
    let mut standalone = GovernanceActionBatch::new("", vec![]);
    let mut old = v.clone();
    old.governance.push(council(
        &old.approval_message(&genesis_hash(g), "council-0").unwrap(),
    ));
    standalone.validator_change = Some(old);
    standalone.batch_id = validator_change_batch_id(g, &standalone).unwrap();
    verify_governance_action_batch_id(g, &standalone).unwrap();
    assert!(authority::verify_at(g, s, r, &standalone, h, parent).is_err());
    if h == 3 {
        // Simulate a pre-release signed rotation scheduled exactly at cutover.
        let mut pending = s.clone();
        pending
            .validator_changes
            .push(standalone.validator_change.unwrap());
        authority::TEST_JOINT.set(false);
        authority::TEST_RELEASE.set(Some(h + 1));
        for at in [h, h + 1, h + 2] {
            let (_, current) = consensus_artifacts::vote_registry_at(g, &pending, r, at).unwrap();
            assert_eq!(&current, r);
            assert_eq!(
                consensus_artifacts::lane_registry_at(g, &pending, r, at)
                    .unwrap()
                    .as_ref(),
                r
            );
        }
        authority::TEST_RELEASE.set(Some(h + 2));
        assert_ne!(
            consensus_artifacts::vote_registry_at(g, &pending, r, h + 2)
                .unwrap()
                .1,
            *r
        );
        authority::TEST_RELEASE.set(Some(2));
        authority::TEST_JOINT.set(true);
    }
    let mut journal = s.validator_changes.clone();
    journal.push(v.clone());
    let mut scratch = s.clone();
    scratch.validator_changes = journal;
    let (next_ids, next) = consensus_artifacts::vote_registry_at(g, &scratch, r, h + 1).unwrap();
    let ids = active_validator_ids(&s).unwrap();
    let q = bft_quorum_threshold(ids.len()).unwrap();
    let root = validator_registry_root(&r, &ids).unwrap();
    let progress = current_cobalt_authority_progress(&s).unwrap();
    let graph = active_graph(&d, &s, &root, &ids).unwrap();
    let nr = validator_registry_root(&next, &next_ids).unwrap();
    let ng = cobalt_successor_graph(&d, &nr, &next_ids, h, Some(&graph.trust_graph_root)).unwrap();
    let transition = postfiat_consensus_cobalt::build_trust_graph_transition(
        &d,
        &root,
        &nr,
        &graph.trust_graph_root,
        &ng.trust_graph_root,
        h,
    )
    .unwrap();
    let entry = |reg: &ValidatorRegistry| {
        reg.validators
            .iter()
            .find(|k| k.node_id == subject)
            .map(|k| ValidatorRegistryEntry {
                node_id: k.node_id.clone(),
                algorithm_id: k.algorithm_id.clone(),
                public_key_hex: k.public_key_hex.clone(),
                active: true,
            })
    };
    let mut u = certify_validator_registry_update(
        &d,
        &EssentialSubsetConfig {
            validators: ids.clone(),
            quorum: q,
        },
        ValidatorRegistryUpdateRequest {
            activation_height: h,
            previous_registry_root: root.clone(),
            new_registry_root: nr,
            previous_trust_graph_root: Some(graph.trust_graph_root.clone()),
            new_trust_graph_root: Some(ng.trust_graph_root),
            trust_graph_transition_id: Some(transition.transition_id),
            previous_validators: ids.clone(),
            new_validators: next_ids.clone(),
            operation: op.into(),
            subject_node_id: subject.into(),
            previous_record: entry(&r),
            new_record: entry(&next),
        },
        ids[..q].to_vec(),
    )
    .unwrap();
    u.cobalt_safety_witness =
        Some(update_witness(&d, &s, &r, &u, COBALT_CHALLENGE_STATE_CLEARED).unwrap());

    u.cobalt_decision_certificate = Some(decide(
        g,
        s,
        r,
        graph,
        h,
        authority::profile_payload(parent, &v, &u).unwrap(),
    ));
    for id in &ids[..q] {
        let mut a = SignedCobaltValidatorUpdateAuthorizationV1 {
            schema: postfiat_types::SIGNED_COBALT_VALIDATOR_UPDATE_AUTHORIZATION_SCHEMA_V1.into(),
            validator: id.clone(),
            authority_transition_id: progress.transition_id.clone(),
            parent_cobalt_lock_hash: progress.parent_lock_hash.clone(),
            amendment_sequence: progress.amendment_sequence + 1,
            proposal_slot: h,
            expires_at_height: h + 1,
            algorithm_id: ACTIVE.algorithm_id().into(),
            signature_hex: String::new(),
        };
        a.signature_hex = bytes_to_hex(
            &sign(
                ACTIVE,
                &key(&vote_file(&r, id)),
                COBALT_VALIDATOR_UPDATE_SIGNATURE_CONTEXT_V1,
                &cobalt_validator_update_authorization_signing_bytes(&u, &a).unwrap(),
            )
            .unwrap(),
        );
        u.cobalt_authorizations.push(a);
    }

    let mut b = GovernanceActionBatch::new("", vec![]);
    b.validator_change = Some(v);
    b.validator_registry_updates.push(u);
    b.validator_decision_v1 = Some(ValidatorDecisionV1 {
        approvals: vec![],
        readiness: vec![],
        handover: None,
    });
    b
}
fn signed(
    g: &Genesis,
    s: &GovernanceState,
    h: u64,
    parent: &str,
    mut b: GovernanceActionBatch,
) -> GovernanceActionBatch {
    if authority::is_trust_batch(&b) {
        b.batch_id = authority::trust_batch_id(g, &b).unwrap();
    }
    let mut witness = b.validator_decision_v1.take().unwrap();
    let sign_set = |journal: &[ValidatorChange], height, purpose| {
        let epoch = g
            .validator_profile
            .as_ref()
            .unwrap()
            .epoch_at(journal, height)
            .unwrap();
        let statement = authority::Statement::new(g, s, h, parent, &b, &epoch, purpose).unwrap();
        let mut scratch = s.clone();
        scratch.validator_changes = journal.to_vec();
        let (_, r) = consensus_artifacts::vote_registry_at(
            g,
            &scratch,
            &ValidatorRegistry { validators: vec![] },
            height,
        )
        .unwrap();
        epoch
            .members
            .iter()
            .enumerate()
            .take(bft_quorum_threshold(epoch.members.len()).unwrap())
            .map(|(i, m)| {
                let position = i as u16;
                Approval {
                    position,
                    signature: bytes_to_hex(
                        &sign(
                            ACTIVE,
                            &key(&vote_file(&r, &m.validator_id)),
                            authority::CONTEXT,
                            &statement.message(position).unwrap(),
                        )
                        .unwrap(),
                    ),
                }
            })
            .collect::<Vec<_>>()
    };
    witness.approvals = sign_set(&s.validator_changes, h, authority::Purpose::Approve);
    if let Some(v) = &b.validator_change {
        let mut journal = s.validator_changes.clone();
        journal.push(v.clone());
        witness.readiness = sign_set(&journal, h + 1, authority::Purpose::Ready);
    }
    b.validator_decision_v1 = Some(witness);
    b
}

#[test]
#[ignore = "needs a fresh validator_profile_network --keyed-testnet fixture"]
fn keyed_profile_decisions() {
    let g: Genesis = load("genesis.json");
    assert_eq!(g.ledger_engine_activation_height, Some(1));
    assert_eq!(
        g.validator_profile.as_ref().unwrap().governance_threshold,
        1
    );
    // The same historical signed envelope verifies below H and cannot
    // authorize a policy action at H, including before the handover.
    let memo: GovernanceActionBatch = load("memo-governance.json");
    let mut prior = g.initial_governance();
    prior.profile_governance_nonce = 3;
    let registry = ValidatorRegistry { validators: vec![] };
    let (ids, registry) = consensus_artifacts::vote_registry_at(&g, &prior, &registry, 25).unwrap();
    assert_eq!(ids.len(), 6);
    let parent = "ba".repeat(48);
    authority::TEST_RELEASE.set(Some(26));
    assert!(
        authority::verify_at(&g, &prior, &registry, &memo, 25, &parent)
            .unwrap()
            .is_none()
    );
    authority::TEST_RELEASE.set(Some(25));
    assert!(
        matches!(authority::verify_at(&g, &prior, &registry, &memo, 25, &parent),
        Err(error) if error.to_string().contains("missing validator decision"))
    );
    authority::TEST_RELEASE.set(Some(2));
    let mut s = g.initial_governance();
    let mut r = ValidatorRegistry { validators: vec![] };
    for (h, op, subject) in [
        (2, "handover", ""),
        (3, "rotate_key", "validator-0"),
        (4, "remove", "validator-5"),
        (5, "admit", "validator-6"),
    ] {
        let parent = format!("{h:096x}");
        let due = crate::block_replay_wallet::activate_committed_registry(&g, &mut s, h, r.clone())
            .unwrap();
        if let Some(next) = due.registry {
            r = next;
        }
        let b = if h == 2 {
            handover(&g, &s, &r, h, &parent)
        } else {
            update(&g, &s, &r, h, &parent, op, subject)
        };
        let b = signed(&g, &s, h, &parent, b);
        println!(
            "{op} bytes {} certificate {}",
            serde_json::to_vec(&b).unwrap().len(),
            serde_json::to_vec(authority::isolated_certificate(&b).unwrap())
                .unwrap()
                .len()
        );
        if h == 2 {
            let before = s.clone();
            assert!(
                authority::verify_at(&g, &s, &r, &b, h, &parent).is_err(),
                "handover must be refused"
            );
            assert_eq!(s, before);
            authority::TEST_JOINT.set(true);
        }
        let mut short = b.clone();
        let proof = short.validator_decision_v1.as_mut().unwrap();
        if h == 2 {
            proof.approvals.pop();
        } else {
            proof.readiness.pop();
        }
        assert!(authority::verify_at(&g, &s, &r, &short, h, &parent).is_err());
        if h >= 4 {
            let epoch = g
                .validator_profile
                .as_ref()
                .unwrap()
                .epoch_at(&s.validator_changes, h)
                .unwrap();
            let mut unsigned = b.clone();
            unsigned.validator_decision_v1 = None;
            let submitted = authority::Statement::new(
                &g,
                &s,
                h,
                &parent,
                &unsigned,
                &epoch,
                authority::Purpose::Approve,
            )
            .unwrap();
            // A replaced or removed key signs the right message for a valid position.
            let obsolete = if h == 4 {
                "validator-0-active.json"
            } else {
                "validator-5-active.json"
            };
            let mut removed = b.clone();
            removed.validator_decision_v1.as_mut().unwrap().approvals[0].signature = bytes_to_hex(
                &sign(
                    ACTIVE,
                    &key(obsolete),
                    authority::CONTEXT,
                    &submitted.message(0).unwrap(),
                )
                .unwrap(),
            );
            assert!(
                matches!(authority::verify_at(&g, &s, &r, &removed, h, &parent), Err(e) if e.to_string().contains("invalid validator decision signature"))
            );
        }
        let permit = authority::verify_at(&g, &s, &r, &b, h, &parent).unwrap();
        let receipts = crate::execution_actions::execute_authorized_governance(
            &mut s,
            None,
            Some(&g),
            &b,
            h,
            false,
            &[],
            Some(&r),
            &parent,
            permit,
        );
        assert!(receipts.len() == 1 && receipts[0].accepted, "{receipts:?}");
        assert!(authority::verify_at(&g, &s, &r, &b, h, &parent).is_err());
        assert_eq!(s.validator_changes.len(), (h - 2) as usize);
        assert_eq!(
            s.validator_registry_updates.len(),
            s.validator_changes.len()
        );
        assert_eq!(s.profile_governance_nonce, h - 1);
        let (now, outgoing) = consensus_artifacts::vote_registry_at(&g, &s, &r, h).unwrap();
        assert_eq!(outgoing, r);
        assert_eq!(now, active_validator_ids(&s).unwrap());
        let (names, next) = consensus_artifacts::vote_registry_at(&g, &s, &r, h + 1).unwrap();
        let lane = consensus_artifacts::lane_registry_at(&g, &s, &r, h + 1).unwrap();
        assert_eq!(lane.as_ref(), &next);
        let (_, epoch) =
            consensus_artifacts::validator_set_for_height(&g, &s, &next, &names, h + 1, 0).unwrap();
        assert_eq!(epoch, h - 1);
        verify_cobalt_authority_history(&g, &s).unwrap();
        s = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    }
    let (ids, _) = consensus_artifacts::vote_registry_at(&g, &s, &r, 6).unwrap();
    assert!(ids.len() == 6 && ids[5] == "validator-6");
    authority::TEST_JOINT.set(false);
    authority::TEST_RELEASE.set(None);
}

/// Local loopback driver only. Read the real parent after each finalized round.
#[test]
#[ignore = "driven by scripts/cobalt-authority-loopback"]
fn prepare_loopback_batch() {
    authority::TEST_RELEASE.set(Some(2));
    let store = NodeStore::try_new_read_only(Path::new(&std::env::var_os("PROFILE_DATA").unwrap()))
        .unwrap();
    let g = store.read_genesis().unwrap();
    assert_eq!(genesis_hash(&g), genesis_hash(&load("genesis.json")));
    assert_ne!(
        genesis_hash(&g),
        postfiat_types::solana_exit::TESTNET_GENESIS
    );
    let tip = store.read_chain_tip().unwrap();
    let h = tip.height + 1;
    let parent = tip.block_hash;
    let mut s = store.read_governance().unwrap();
    let r = crate::block_replay_wallet::activate_committed_registry(
        &g,
        &mut s,
        h,
        ValidatorRegistry { validators: vec![] },
    )
    .unwrap()
    .registry
    .unwrap();
    let b = match h {
        2 => handover(&g, &s, &r, h, &parent),
        3 => update(&g, &s, &r, h, &parent, "rotate_key", "validator-0"),
        4 => update(&g, &s, &r, h, &parent, "remove", "validator-5"),
        5 => update(&g, &s, &r, h, &parent, "admit", "validator-6"),
        6 => {
            use postfiat_consensus_cobalt::{
                ratify_governance_amendment_with_lifecycle, GovernanceAmendmentLifecycle,
            };
            let ids = active_validator_ids(&s).unwrap();
            assert_eq!(ids.len(), 6);
            let actions = [
                postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
                postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT,
                postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
            ]
            .into_iter()
            .map(|kind| {
                ratify_governance_amendment_with_lifecycle(
                    &cobalt_domain(&g),
                    &EssentialSubsetConfig {
                        validators: ids.clone(),
                        quorum: 5,
                    },
                    kind,
                    3020,
                    ids[..5].to_vec(),
                    GovernanceAmendmentLifecycle {
                        activation_height: 0,
                        veto_until_height: 0,
                        paused: false,
                    },
                )
                .unwrap()
            })
            .collect();
            let mut b = build_governance_action_batch(&g, actions, vec![]).unwrap();
            b.validator_decision_v1 = Some(ValidatorDecisionV1 {
                approvals: vec![],
                readiness: vec![],
                handover: None,
            });
            b
        }
        _ => panic!("unexpected height"),
    };
    let b = signed(&g, &s, h, &parent, b);
    let mut short = b.clone();
    short
        .validator_decision_v1
        .as_mut()
        .unwrap()
        .approvals
        .pop();
    assert!(
        matches!(authority::verify_at(&g, &s, &r, &short, h, &parent),
        Err(error) if error.to_string().contains("invalid validator decision quorum"))
    );
    let permit = authority::verify_at(&g, &s, &r, &b, h, &parent).unwrap();
    if h == 6 {
        let receipts = crate::execution_actions::execute_authorized_governance(
            &mut s,
            None,
            Some(&g),
            &b,
            h,
            false,
            &[],
            Some(&r),
            &parent,
            permit,
        );
        assert_eq!(receipts.len(), 3);
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    }
    let path = PathBuf::from(std::env::var_os("PROFILE_OUTPUT").unwrap());
    serde_json::to_writer(fs::File::create_new(path).unwrap(), &b).unwrap();
}
