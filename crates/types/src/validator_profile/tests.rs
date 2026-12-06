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
}
