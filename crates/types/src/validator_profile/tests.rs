use super::*;
use postfiat_crypto_provider::signature::{keygen, sign, SignatureKeyPair};

fn proof(key: &SignatureKeyPair, context: &[u8], bytes: &[u8]) -> String {
    bytes_to_hex(&sign(key.scheme, &key.private_key, context, bytes).unwrap())
}

#[test]
fn registrations_rotation_and_retirement_follow_effective_heights() {
    let active = keygen(ACTIVE).unwrap();
    let emergency = keygen(EMERGENCY).unwrap();
    let link = keygen(EMERGENCY).unwrap();
    let gov = keygen(EMERGENCY).unwrap();
    let mut g = Genesis::new("validator-profile-test");
    g.root_account_hash = Some(ChainHash::Sha3_384);
    g.consensus_v2_activation_height = Some(1);
    g.compact_vote_activation_height = Some(1);
    // Root accounts need an independent governance roster at genesis.
    let account_gov = keygen(crate::root_accounts::ROOT).unwrap();
    g.account_governance = Some(crate::root_accounts::GovernanceRoster {
        members: vec![crate::root_accounts::GovernanceMember {
            id: "account-governor-0".into(),
            public_key_hex: bytes_to_hex(&account_gov.public_key),
        }],
        threshold: 1,
    });
    assert!(g.validate().is_err());
    let binding = ValidatorBinding {
        validator_id: "validator-0".into(),
        vote_key: bytes_to_hex(&active.public_key),
        emergency_key: bytes_to_hex(&emergency.public_key),
        link_key: bytes_to_hex(&link.public_key),
    };
    let mut profile = ValidatorGenesis {
        nonce_hex: "ab".repeat(32),
        validators: vec![ValidatorRegistration {
            binding: binding.clone(),
            vote_proof: String::new(),
            emergency_proof: String::new(),
            link_proof: String::new(),
        }],
        governance: vec![ProfileGovernanceKey {
            member_id: "council-0".into(),
            public_key: bytes_to_hex(&gov.public_key),
        }],
        governance_threshold: 1,
    };
    let d0 = profile.descriptor_digest(&g).unwrap();
    for (slot, key) in [(0, &active), (2, &emergency), (3, &link)] {
        let msg = ValidatorGenesis::registration_message(&g.chain_id, &d0, &binding, slot).unwrap();
        let sig = proof(key, REGISTRATION_CONTEXT, &msg);
        let m = &mut profile.validators[0];
        match slot {
            0 => m.vote_proof = sig,
            2 => m.emergency_proof = sig,
            _ => m.link_proof = sig,
        }
    }
    g.validator_profile = Some(profile.clone());
    g.validate().unwrap();
    let mut other = g.clone();
    other.chain_id.push('x');
    assert!(other.validate().is_err());
    let mut other = profile.clone();
    other.validators[0]
        .binding
        .link_key
        .clone_from(&binding.emergency_key);
    assert!(other.validate(&g).is_err());
    let mut other = profile.clone();
    other.validators[0]
        .link_proof
        .clone_from(&profile.validators[0].emergency_proof);
    assert!(other.validate(&g).is_err());

    let domain =
        postfiat_crypto_provider::hash_hex("postfiat.genesis.v1", g.to_json().unwrap().as_bytes());
    let next = keygen(ACTIVE).unwrap();
    let hash = g.root_account_hash.unwrap();
    let initial = profile.epoch_at(&[], 1).unwrap();
    let mut rotation = ValidatorChange {
        nonce: 1,
        first_effective: 4,
        previous_roster: bytes_to_hex(&initial.digest(hash).unwrap()),
        change: Change::Rotate {
            validator_id: binding.validator_id.clone(),
            new_vote_key: bytes_to_hex(&next.public_key),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    let body = rotation.signing_body(&domain).unwrap();
    rotation.replacement_proof = Some(proof(
        &next,
        REGISTRATION_CONTEXT,
        &[body.as_slice(), &[0]].concat(),
    ));
    rotation.fallback_approval = Some(proof(
        &emergency,
        REGISTRATION_CONTEXT,
        &[body.as_slice(), &[2]].concat(),
    ));
    assert!(rotation.check(&g, &domain, &[], 2).is_err());
    rotation.governance = vec![Approval {
        position: 0,
        signature: proof(
            &gov,
            GOVERNANCE_CONTEXT,
            &rotation.approval_message(&domain, "council-0").unwrap(),
        ),
    }];
    rotation.check(&g, &domain, &[], 2).unwrap();
    assert!(rotation.check(&g, &domain, &[], 4).is_err());
    let mut other = rotation.clone();
    other.fallback_approval = None;
    assert!(other.check(&g, &domain, &[], 2).is_err());
    let mut other = rotation.clone();
    other.governance.push(other.governance[0].clone());
    assert!(other.check(&g, &domain, &[], 2).is_err());
    let mut journal = vec![rotation.clone()];
    assert!(rotation.check(&g, &domain, &journal, 4).is_err());
    assert_eq!(profile.epoch_at(&journal, 3).unwrap().members[0], binding);
    let replaced = profile.epoch_at(&journal, 4).unwrap();
    assert_eq!(replaced.members[0].vote_key, bytes_to_hex(&next.public_key));
    let mut retirement = ValidatorChange {
        nonce: 2,
        first_effective: 6,
        previous_roster: bytes_to_hex(&replaced.digest(hash).unwrap()),
        change: Change::Retire {
            cancel_rotation_nonce: None,
            readiness_digest: bytes_to_hex(
                &roster_digest(hash, EMERGENCY, &replaced.members).unwrap(),
            ),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    retirement.governance.push(Approval {
        position: 0,
        signature: proof(
            &gov,
            GOVERNANCE_CONTEXT,
            &retirement.approval_message(&domain, "council-0").unwrap(),
        ),
    });
    retirement.check(&g, &domain, &journal, 4).unwrap();
    retirement.check(&g, &domain, &journal, 3).unwrap();
    let mut early = retirement.clone();
    early.first_effective = 4;
    early.previous_roster = bytes_to_hex(&initial.digest(hash).unwrap());
    let Change::Retire {
        readiness_digest,
        cancel_rotation_nonce,
    } = &mut early.change
    else {
        unreachable!()
    };
    *readiness_digest = bytes_to_hex(&roster_digest(hash, EMERGENCY, &initial.members).unwrap());
    *cancel_rotation_nonce = Some(rotation.nonce);
    early.governance[0].signature = proof(
        &gov,
        GOVERNANCE_CONTEXT,
        &early.approval_message(&domain, "council-0").unwrap(),
    );
    early.check(&g, &domain, &journal, 3).unwrap();
    let accelerated = [rotation.clone(), early.clone()];
    assert_eq!(profile.epoch_at(&accelerated, 3).unwrap().scheme, ACTIVE);
    let switched = profile.epoch_at(&accelerated, 4).unwrap();
    assert_eq!(switched.scheme, EMERGENCY);
    assert_eq!(switched.members[0], binding);
    if let Change::Retire {
        cancel_rotation_nonce,
        ..
    } = &mut early.change
    {
        *cancel_rotation_nonce = Some(99);
    }
    assert!(early.check(&g, &domain, &journal, 3).is_err());
    journal.push(retirement);
    for (height, scheme, expected) in [
        (3, ACTIVE, &active),
        (4, ACTIVE, &next),
        (5, ACTIVE, &next),
        (6, EMERGENCY, &emergency),
        (7, EMERGENCY, &emergency),
    ] {
        let epoch = profile.epoch_at(&journal, height).unwrap();
        assert_eq!(epoch.scheme, scheme);
        assert_eq!(
            epoch.members[0].key(scheme),
            &bytes_to_hex(&expected.public_key)
        );
    }
    let successor_emergency = keygen(EMERGENCY).unwrap();
    let successor_link = keygen(EMERGENCY).unwrap();
    let retired = profile.epoch_at(&journal, 7).unwrap();
    let mut admission = ValidatorChange {
        nonce: 3,
        first_effective: 9,
        previous_roster: bytes_to_hex(&retired.digest(hash).unwrap()),
        change: Change::Admit {
            binding: Box::new(ValidatorBinding {
                validator_id: "validator-2".into(),
                vote_key: String::new(),
                emergency_key: bytes_to_hex(&successor_emergency.public_key),
                link_key: bytes_to_hex(&successor_link.public_key),
            }),
            vote_proof: None,
            emergency_proof: String::new(),
            link_proof: String::new(),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    let body = admission.signing_body(&domain).unwrap();
    if let Change::Admit {
        emergency_proof,
        link_proof,
        ..
    } = &mut admission.change
    {
        *emergency_proof = proof(
            &successor_emergency,
            REGISTRATION_CONTEXT,
            &[body.as_slice(), &[2]].concat(),
        );
        *link_proof = proof(
            &successor_link,
            REGISTRATION_CONTEXT,
            &[body.as_slice(), &[3]].concat(),
        );
    }
    let authorize = |action: &mut ValidatorChange| {
        action.governance = vec![Approval {
            position: 0,
            signature: proof(
                &gov,
                GOVERNANCE_CONTEXT,
                &action.approval_message(&domain, "council-0").unwrap(),
            ),
        }];
    };
    authorize(&mut admission);
    let link_key = bytes_to_hex(&successor_link.public_key);
    profile
        .verify_catch_up_admission(&domain, &admission, "validator-2", &link_key)
        .unwrap();
    assert!(profile
        .verify_catch_up_admission(&domain, &admission, "validator-0", &link_key)
        .is_err());
    assert!(profile
        .verify_catch_up_admission(
            &domain,
            &admission,
            "validator-2",
            &bytes_to_hex(&successor_emergency.public_key)
        )
        .is_err());
    let mut unsigned = admission.clone();
    unsigned.governance.clear();
    assert!(profile
        .verify_catch_up_admission(&domain, &unsigned, "validator-2", &link_key)
        .is_err());
    admission.check(&g, &domain, &journal, 8).unwrap();
    let mut wrong = admission.clone();
    if let Change::Admit {
        emergency_proof,
        link_proof,
        ..
    } = &mut wrong.change
    {
        std::mem::swap(emergency_proof, link_proof);
    }
    authorize(&mut wrong);
    assert!(wrong.check(&g, &domain, &journal, 8).is_err());
    journal.push(admission.clone());
    assert_eq!(profile.epoch_at(&journal, 8).unwrap().members.len(), 1);
    let expanded = profile.epoch_at(&journal, 9).unwrap();
    assert_eq!(expanded.members.len(), 2);
    let mut removal = ValidatorChange {
        nonce: 4,
        first_effective: 11,
        previous_roster: bytes_to_hex(&expanded.digest(hash).unwrap()),
        change: Change::Remove {
            validator_id: "validator-2".into(),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    authorize(&mut removal);
    removal.check(&g, &domain, &journal, 10).unwrap();
    journal.push(removal);
    assert_eq!(profile.epoch_at(&journal, 10).unwrap().members.len(), 2);
    assert_eq!(profile.epoch_at(&journal, 11).unwrap().members.len(), 1);
    admission.nonce = 5;
    admission.first_effective = 13;
    authorize(&mut admission);
    assert!(admission.check(&g, &domain, &journal, 12).is_err());
}

#[test]
fn legacy_roster_actions_are_outside_profile_council_authority() {
    use serde_json::json;
    let mut genesis = Genesis::new_with_validator_count("profile-roster-domain", 6);
    let state = crate::GovernanceState::new(6);
    // Unsigned skeletons exercise dispatch before either signature verifier.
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
        let batch = serde_json::from_value(wire).unwrap();
        genesis.validator_profile = None;
        verify_batch_approval(&genesis, "", &state, &batch, 1).unwrap();
        genesis.validator_profile = Some(ValidatorGenesis {
            nonce_hex: String::new(),
            validators: vec![],
            governance: vec![],
            governance_threshold: 1,
        });
        assert_eq!(
            verify_batch_approval(&genesis, "", &state, &batch, 1).unwrap_err(),
            "profile validator roster requires a validator change",
            "{field}"
        );
    }
}

struct OneValidator {
    g: Genesis,
    domain: String,
    profile: ValidatorGenesis,
    gov: SignatureKeyPair,
    emergency: SignatureKeyPair,
}

/// `count` registered validators with one council key, as in
/// `registrations_rotation_and_retirement_follow_effective_heights`.
fn registered(count: u32) -> OneValidator {
    let gov = keygen(EMERGENCY).unwrap();
    let mut g = Genesis::new_with_validator_count("validator-profile-refusals", count);
    g.root_account_hash = Some(ChainHash::Sha3_384);
    g.consensus_v2_activation_height = Some(1);
    g.compact_vote_activation_height = Some(1);
    let account_gov = keygen(crate::root_accounts::ROOT).unwrap();
    g.account_governance = Some(crate::root_accounts::GovernanceRoster {
        members: vec![crate::root_accounts::GovernanceMember {
            id: "account-governor-0".into(),
            public_key_hex: bytes_to_hex(&account_gov.public_key),
        }],
        threshold: 1,
    });
    let mut profile = ValidatorGenesis {
        nonce_hex: "ab".repeat(32),
        validators: vec![],
        governance: vec![ProfileGovernanceKey {
            member_id: "council-0".into(),
            public_key: bytes_to_hex(&gov.public_key),
        }],
        governance_threshold: 1,
    };
    let mut keys = vec![];
    for i in 0..count {
        let (active, emergency, link) = (
            keygen(ACTIVE).unwrap(),
            keygen(EMERGENCY).unwrap(),
            keygen(EMERGENCY).unwrap(),
        );
        profile.validators.push(ValidatorRegistration {
            binding: ValidatorBinding {
                validator_id: format!("validator-{i}"),
                vote_key: bytes_to_hex(&active.public_key),
                emergency_key: bytes_to_hex(&emergency.public_key),
                link_key: bytes_to_hex(&link.public_key),
            },
            vote_proof: String::new(),
            emergency_proof: String::new(),
            link_proof: String::new(),
        });
        keys.push((active, emergency, link));
    }
    let d0 = profile.descriptor_digest(&g).unwrap();
    for (m, (active, emergency, link)) in profile.validators.iter_mut().zip(&keys) {
        for (slot, key) in [(0, active), (2, emergency), (3, link)] {
            let msg =
                ValidatorGenesis::registration_message(&g.chain_id, &d0, &m.binding, slot).unwrap();
            let sig = proof(key, REGISTRATION_CONTEXT, &msg);
            match slot {
                0 => m.vote_proof = sig,
                2 => m.emergency_proof = sig,
                _ => m.link_proof = sig,
            }
        }
    }
    g.validator_profile = Some(profile.clone());
    let domain =
        postfiat_crypto_provider::hash_hex("postfiat.genesis.v1", g.to_json().unwrap().as_bytes());
    let emergency = keys.swap_remove(0).1;
    OneValidator {
        g,
        domain,
        profile,
        gov,
        emergency,
    }
}

impl OneValidator {
    fn digest(&self, epoch: &ValidatorEpoch) -> String {
        bytes_to_hex(&epoch.digest(ChainHash::Sha3_384).unwrap())
    }

    fn change(
        &self,
        nonce: u64,
        first_effective: u64,
        roster: &ValidatorEpoch,
        change: Change,
    ) -> ValidatorChange {
        let mut change = ValidatorChange {
            nonce,
            first_effective,
            previous_roster: self.digest(roster),
            change,
            replacement_proof: None,
            fallback_approval: None,
            governance: vec![],
        };
        self.authorize(&mut change);
        change
    }

    /// A valid council approval, so only the check under test can refuse.
    fn authorize(&self, change: &mut ValidatorChange) {
        change.governance = vec![Approval {
            position: 0,
            signature: proof(
                &self.gov,
                GOVERNANCE_CONTEXT,
                &change.approval_message(&self.domain, "council-0").unwrap(),
            ),
        }];
    }

    /// validator-0 rotates its vote key at height 4 (nonce 1).
    fn rotation(&self) -> ValidatorChange {
        let next = keygen(ACTIVE).unwrap();
        let initial = self.profile.epoch_at(&[], 1).unwrap();
        let mut rotation = self.change(
            1,
            4,
            &initial,
            Change::Rotate {
                validator_id: "validator-0".into(),
                new_vote_key: bytes_to_hex(&next.public_key),
            },
        );
        let body = rotation.signing_body(&self.domain).unwrap();
        rotation.replacement_proof = Some(proof(
            &next,
            REGISTRATION_CONTEXT,
            &[body.as_slice(), &[0]].concat(),
        ));
        rotation.fallback_approval = Some(proof(
            &self.emergency,
            REGISTRATION_CONTEXT,
            &[body.as_slice(), &[2]].concat(),
        ));
        self.authorize(&mut rotation);
        rotation
    }

    fn retire(
        &self,
        nonce: u64,
        first_effective: u64,
        roster: &ValidatorEpoch,
        cancel: Option<u64>,
    ) -> ValidatorChange {
        let readiness = roster_digest(ChainHash::Sha3_384, EMERGENCY, &roster.members).unwrap();
        self.change(
            nonce,
            first_effective,
            roster,
            Change::Retire {
                readiness_digest: bytes_to_hex(&readiness),
                cancel_rotation_nonce: cancel,
            },
        )
    }
}

#[test]
fn a_second_change_while_one_is_pending_is_refused() {
    let fx = registered(2);
    let rotation = fx.rotation();
    rotation.check(&fx.g, &fx.domain, &[], 2).unwrap();
    let initial = fx.profile.epoch_at(&[], 3).unwrap();
    let removal = fx.change(
        2,
        6,
        &initial,
        Change::Remove {
            validator_id: "validator-1".into(),
        },
    );
    assert_eq!(
        removal
            .check(&fx.g, &fx.domain, &[rotation], 3)
            .unwrap_err(),
        "validator change conflicts with pending schedule"
    );
}

#[test]
fn a_vote_switch_not_after_a_pending_rotation_is_refused() {
    let fx = registered(1);
    let rotation = fx.rotation();
    let journal = [rotation.clone()];
    // The roster the switch would follow once the rotation has applied.
    let rotated = fx.profile.epoch_at(&journal, 4).unwrap();
    let switch = fx.retire(2, 4, &rotated, None);
    assert_eq!(
        switch.check(&fx.g, &fx.domain, &journal, 3).unwrap_err(),
        "vote switch conflicts with a pending rotation"
    );
    fx.retire(2, 5, &rotated, None)
        .check(&fx.g, &fx.domain, &journal, 3)
        .unwrap();
}

#[test]
fn a_vote_switch_cannot_postpone_a_pending_switch() {
    let fx = registered(1);
    let rotation = fx.rotation();
    let rotated = fx
        .profile
        .epoch_at(std::slice::from_ref(&rotation), 4)
        .unwrap();
    let pending = fx.retire(2, 6, &rotated, None);
    let journal = [rotation, pending];
    let later = fx.retire(3, 7, &rotated, None);
    assert_eq!(
        later.check(&fx.g, &fx.domain, &journal, 4).unwrap_err(),
        "vote switch cannot postpone the pending activation"
    );
}

#[test]
fn removing_a_validator_that_is_not_a_member_is_refused() {
    let fx = registered(1);
    let initial = fx.profile.epoch_at(&[], 2).unwrap();
    let removal = fx.change(
        1,
        4,
        &initial,
        Change::Remove {
            validator_id: "validator-9".into(),
        },
    );
    assert_eq!(
        removal.check(&fx.g, &fx.domain, &[], 2).unwrap_err(),
        "validator is not on the roster"
    );
}

#[test]
fn a_council_approved_cancellation_of_another_nonce_is_refused() {
    let fx = registered(1);
    let rotation = fx.rotation();
    let initial = fx.profile.epoch_at(&[], 3).unwrap();
    // Approved by the council and otherwise valid: only the nonce is wrong.
    let cancel = fx.retire(2, 4, &initial, Some(99));
    assert_eq!(
        cancel
            .check(&fx.g, &fx.domain, std::slice::from_ref(&rotation), 3)
            .unwrap_err(),
        "vote switch cancellation does not name the pending rotation"
    );
    fx.retire(2, 4, &initial, Some(rotation.nonce))
        .check(&fx.g, &fx.domain, &[rotation], 3)
        .unwrap();
}

#[test]
fn a_genesis_above_the_validator_cap_is_refused() {
    let seven = registered(7);
    seven.profile.validate(&seven.g).unwrap();
    let eight = registered(8);
    assert_eq!(
        eight.profile.validate(&eight.g).unwrap_err(),
        "genesis exceeds the active validator cap of 7"
    );
}
