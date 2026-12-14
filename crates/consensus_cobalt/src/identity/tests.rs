use super::*;
use postfiat_crypto_provider::{ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context_seed};
use serde_json::json;

const START: &str = "2026-01-01T00:00:00Z";
const END: &str = "2027-01-01T00:00:00Z";
const NOW: i64 = 1767225600;
const ACCOUNT: &str = "validator-42";
const NONCE: [u8; 32] = [77; 32];

fn keys(seed: u8) -> Keys {
    let pk = |i| ml_dsa_65_keygen_from_seed(&[i; 32]).public_key;
    Keys {
        authentication: pk(seed),
        assertion_method: pk(seed + 1),
        capability_invocation: pk(seed + 2),
    }
}

fn sign(seed: u8, bytes: &[u8], context: &[u8]) -> String {
    let pair = ml_dsa_65_keygen_from_seed(&[seed; 32]);
    bytes_to_hex(
        &ml_dsa_65_sign_with_context_seed(&pair.private_key, bytes, context, &[8; 32]).unwrap(),
    )
}

fn change(
    dids: &mut DidRegistry,
    id: &str,
    previous_version: u64,
    keys: Option<Keys>,
    signer: u8,
) -> Result<(), Error> {
    let change = DidChange {
        id: id.into(),
        previous_version,
        updated: START.into(),
        keys,
    };
    let sig = sign(signer, &change.signing_bytes(), DID_CONTEXT);
    dids.apply(change, &sig, NOW)
}

fn create(dids: &mut DidRegistry, seed: u8) -> String {
    let k = keys(seed);
    let id = k.did("test").unwrap();
    change(dids, &id, 0, Some(k), seed + 2).unwrap();
    id
}

#[test]
fn did_control_rotation_replay_and_permanent_tombstone() {
    let mut dids = DidRegistry::new("test").unwrap();
    let id = keys(1).did("test").unwrap();
    assert_eq!(
        dids.resolution("did:bad")["didResolutionMetadata"]["error"],
        "invalidDid"
    );
    assert_eq!(
        dids.resolution(&id)["didResolutionMetadata"]["error"],
        "notFound"
    );
    assert_eq!(
        change(&mut dids, &id, 0, Some(keys(1)), 1),
        Err(Error::InvalidProof)
    );
    assert_eq!(create(&mut dids, 1), id);
    let doc = dids.resolution(&id);
    for (i, p) in ["authentication", "assertionMethod", "capabilityInvocation"]
        .iter()
        .enumerate()
    {
        let method = &doc["didDocument"]["verificationMethod"][i];
        assert_eq!(method["controller"], id);
        assert_eq!(method["id"], doc["didDocument"][p][0]);
    }
    let mut bad = keys(4);
    bad.authentication = bad.assertion_method.clone();
    assert_eq!(
        change(&mut dids, &id, 1, Some(bad), 3),
        Err(Error::InvalidKey)
    );
    assert_eq!(
        change(&mut dids, &id, 1, Some(keys(4)), 2),
        Err(Error::InvalidProof)
    );
    change(&mut dids, &id, 1, Some(keys(4)), 3).unwrap();
    assert_eq!(dids.resolve(&id).unwrap().version, 2);
    assert_eq!(
        change(&mut dids, &id, 1, Some(keys(4)), 3),
        Err(Error::Conflict)
    );
    assert_eq!(change(&mut dids, &id, 2, None, 3), Err(Error::InvalidProof));
    change(&mut dids, &id, 2, None, 6).unwrap();
    let result = dids.resolution(&id);
    assert!(result["didDocument"].is_null());
    assert_eq!(result["didDocumentMetadata"]["deactivated"], true);
    assert_eq!(
        change(&mut dids, &id, 0, Some(keys(1)), 3),
        Err(Error::Conflict)
    );
    assert_eq!(
        change(&mut dids, &id, 3, Some(keys(1)), 6),
        Err(Error::Deactivated)
    );
}

struct Fixture {
    dids: DidRegistry,
    registry: IdentityRegistry,
    issuer: String,
    holder: String,
    owner: String,
}

impl Fixture {
    fn new() -> Self {
        let mut dids = DidRegistry::new("test").unwrap();
        let owner = create(&mut dids, 1);
        let issuer = create(&mut dids, 4);
        let holder = create(&mut dids, 7);
        let guardians = [
            create(&mut dids, 30),
            create(&mut dids, 33),
            create(&mut dids, 36),
        ]
        .into();
        let registry = IdentityRegistry::new(&dids, &owner, guardians, 2).unwrap();
        let mut f = Self {
            dids,
            registry,
            issuer,
            holder,
            owner,
        };
        f.apply(Mutation::Bind {
            account: ACCOUNT.into(),
            did: f.holder.clone(),
        })
        .unwrap();
        f.topic("kyb");
        f
    }
    fn apply(&mut self, mutation: Mutation) -> Result<(), Error> {
        let (signer, seed) = match &mutation {
            Mutation::Publish { .. } => (&self.issuer, 6),
            _ => (&self.owner, 3),
        };
        let change = RegistryChange {
            owner: self.owner.clone(),
            sequence: self.registry.sequence() + 1,
            method: self.dids.resolve(signer)?.method("capabilityInvocation"),
            mutation,
        };
        let sig = sign(seed, &change.signing_bytes(), REGISTRY_CONTEXT);
        self.registry.apply(&self.dids, change, &sig, NOW)
    }
    fn topic(&mut self, topic: &str) {
        self.apply(Mutation::Trust {
            issuer: self.issuer.clone(),
            topic: topic.into(),
            enabled: true,
        })
        .unwrap();
        self.apply(Mutation::Require {
            topic: topic.into(),
            enabled: true,
        })
        .unwrap();
    }
    fn publish(&mut self, byte: u8) -> Result<(), Error> {
        let mut bits = vec![0; STATUS_BYTES];
        bits[1] = byte;
        self.apply(Mutation::Publish {
            issuer: self.issuer.clone(),
            valid_until: "2026-06-01T00:00:00Z".into(),
            bits,
        })
    }
    fn vc(&self, topic: &str) -> Credential {
        let list = format!("{}/revocations", self.issuer);
        let mut vc: Credential=serde_json::from_value(json!({
            "@context":[VC_V2], "id":format!("{}#vc-{topic}",self.issuer),
            "type":["VerifiableCredential",format!("urn:postfiat:claim:{topic}")],
            "issuer":self.issuer,"credentialSubject":{"id":self.holder},
            "validFrom":START, "validUntil": END,
            "credentialStatus":{"id":format!("{list}#9"),"type":"BitstringStatusListEntry",
                "statusPurpose":"revocation","statusListIndex":"9","statusListCredential":list},
            "proof":{"type":PROOF_TYPE,"verificationMethod":self.dids.resolve(&self.issuer).unwrap().method("assertionMethod"),
                "proofPurpose":"assertionMethod","proofValue":""}
        })).unwrap();
        vc.proof.proof_value = sign(5, &vc.signing_bytes(), VC_CONTEXT);
        vc
    }
    fn vp(&self, vcs: Vec<Credential>) -> Presentation {
        let mut vp = Presentation {
            context: [VC_V2.into()],
            id: format!("{}#vp-1", self.holder),
            types: ["VerifiablePresentation".into()],
            holder: self.holder.clone(),
            verifiable_credential: vcs,
            proof: PresentationProof {
                kind: PROOF_TYPE.into(),
                domain: self.owner.clone(),
                proof_purpose: "authentication".into(),
                challenge: Presentation::challenge(ACCOUNT, &NONCE),
                verification_method: self
                    .dids
                    .resolve(&self.holder)
                    .unwrap()
                    .method("authentication"),
                proof_value: String::new(),
            },
        };
        vp.proof.proof_value = sign(7, &vp.signing_bytes(), VP_CONTEXT);
        vp
    }
    fn check(&self, vp: &Presentation) -> Result<(), Error> {
        self.registry
            .is_verified(&self.dids, ACCOUNT, vp, &NONCE, NOW)
    }
}

#[test]
fn all_topics_require_current_authorized_issuers() {
    let mut f = Fixture::new();
    f.publish(0).unwrap();
    let vc = f.vc("kyb");
    let vp = f.vp(vec![vc.clone()]);
    assert_eq!(f.check(&vp), Ok(()));
    assert_eq!(f.check(&f.vp(vec![])), Err(Error::MissingClaim));
    assert_eq!(
        f.check(&f.vp(vec![f.vc("aml")])),
        Err(Error::UntrustedIssuer)
    );
    f.topic("aml");
    assert_eq!(f.check(&vp), Err(Error::MissingClaim));
    assert_eq!(
        f.check(&f.vp(vec![vc.clone(), vc.clone()])),
        Err(Error::MissingClaim)
    );
    let both = f.vp(vec![vc, f.vc("aml")]);
    assert_eq!(f.check(&both), Ok(()));
    f.apply(Mutation::Trust {
        issuer: f.issuer.clone(),
        topic: "kyb".into(),
        enabled: false,
    })
    .unwrap();
    assert_eq!(f.check(&both), Err(Error::UntrustedIssuer));
    f.apply(Mutation::Remove {
        account: ACCOUNT.into(),
    })
    .unwrap();
    assert_eq!(f.check(&both), Err(Error::Unregistered));
}

#[test]
fn unavailable_expired_and_revoked_bitstrings_deny_even_repeated_presentations() {
    let mut f = Fixture::new();
    let vp = f.vp(vec![f.vc("kyb")]);
    assert_eq!(f.check(&vp), Err(Error::StatusUnavailable));
    f.publish(0x80).unwrap();
    assert_eq!(f.check(&vp), Ok(()));
    assert_eq!(
        f.registry.is_verified(
            &f.dids,
            ACCOUNT,
            &vp,
            &NONCE,
            timestamp("2026-06-01T00:00:00Z").unwrap()
        ),
        Err(Error::StatusUnavailable)
    );
    f.publish(0xc0).unwrap();
    assert_eq!(f.check(&vp), Err(Error::Revoked));
    assert_eq!(f.publish(0), Err(Error::Conflict));
    assert_eq!(f.check(&vp), Err(Error::Revoked));
}

#[test]
fn signed_malformed_expired_future_and_wrong_purpose_claims_fail_closed() {
    let mut f = Fixture::new();
    f.publish(0).unwrap();
    let original = f.vc("kyb");
    for (path, value, err) in [
        ("/@context/0", "https://invalid", Error::InvalidDocument),
        ("/type/0", "Other", Error::InvalidDocument),
        ("/id", "", Error::InvalidDocument),
        ("/credentialSubject/id", "did:other", Error::InvalidDocument),
        ("/validFrom", END, Error::OutsideValidity),
        ("/validUntil", START, Error::OutsideValidity),
        (
            "/validUntil",
            "2026-02-29T00:00:00Z",
            Error::InvalidDocument,
        ),
        (
            "/credentialStatus/statusPurpose",
            "suspension",
            Error::InvalidDocument,
        ),
        (
            "/credentialStatus/statusListIndex",
            "131072",
            Error::InvalidDocument,
        ),
        (
            "/credentialStatus/statusListCredential",
            "did:other",
            Error::InvalidDocument,
        ),
        ("/proof/proofPurpose", "authentication", Error::InvalidProof),
        (
            "/proof/verificationMethod",
            &f.dids.resolve(&f.issuer).unwrap().method("authentication"),
            Error::InvalidProof,
        ),
    ] {
        let mut doc = serde_json::to_value(&original).unwrap();
        *doc.pointer_mut(path).unwrap() = json!(value);
        let mut vc: Credential = serde_json::from_value(doc).unwrap();
        vc.proof.proof_value = sign(5, &vc.signing_bytes(), VC_CONTEXT);
        assert_eq!(f.check(&f.vp(vec![vc])), Err(err), "{path}");
    }
    let mut vc = original.clone();
    vc.proof.proof_value = sign(4, &vc.signing_bytes(), VC_CONTEXT);
    assert_eq!(f.check(&f.vp(vec![vc])), Err(Error::InvalidProof));
    let mut vc = original;
    vc.valid_until = "2028-01-01T00:00:00Z".into();
    assert_eq!(f.check(&f.vp(vec![vc])), Err(Error::InvalidProof));
}

#[test]
fn holder_nonce_domain_signature_and_live_key_are_required() {
    let mut f = Fixture::new();
    f.publish(0).unwrap();
    let vp = f.vp(vec![f.vc("kyb")]);
    assert_eq!(
        f.registry.is_verified(&f.dids, ACCOUNT, &vp, &[1; 32], NOW),
        Err(Error::InvalidProof)
    );
    let mut altered = vp.clone();
    altered.proof.domain = f.issuer.clone();
    altered.proof.proof_value = sign(7, &altered.signing_bytes(), VP_CONTEXT);
    assert_eq!(f.check(&altered), Err(Error::InvalidProof));
    let mut altered = vp.clone();
    altered.proof.proof_value = sign(8, &altered.signing_bytes(), VP_CONTEXT);
    assert_eq!(f.check(&altered), Err(Error::InvalidProof));
    change(&mut f.dids, &f.holder, 1, Some(keys(10)), 9).unwrap();
    assert_eq!(f.check(&vp), Err(Error::InvalidProof));
    let mut fresh = f.vp(vp.verifiable_credential);
    fresh.proof.proof_value = sign(10, &fresh.signing_bytes(), VP_CONTEXT);
    assert_eq!(f.check(&fresh), Ok(()));
    change(&mut f.dids, &f.issuer, 1, None, 6).unwrap();
    assert_eq!(f.check(&fresh), Err(Error::Deactivated));
}

#[test]
fn owner_authorization_sequence_and_empty_policy() {
    let mut f = Fixture::new();
    let build = || RegistryChange {
        owner: f.owner.clone(),
        method: f
            .dids
            .resolve(&f.owner)
            .unwrap()
            .method("capabilityInvocation"),
        sequence: 4,
        mutation: Mutation::Require {
            topic: "kyb".into(),
            enabled: false,
        },
    };
    let bad = sign(6, &build().signing_bytes(), REGISTRY_CONTEXT);
    assert_eq!(
        f.registry.apply(&f.dids, build(), &bad, NOW),
        Err(Error::InvalidProof)
    );
    let sig = sign(3, &build().signing_bytes(), REGISTRY_CONTEXT);
    f.registry.apply(&f.dids, build(), &sig, NOW).unwrap();
    assert_eq!(
        f.registry.apply(&f.dids, build(), &sig, NOW),
        Err(Error::Conflict)
    );
    assert_eq!(f.check(&f.vp(vec![])), Err(Error::MissingClaim));
}

#[test]
fn wire_documents_require_explicit_fields_and_preserve_signed_bytes() {
    let mut f = Fixture::new();
    f.publish(0).unwrap();
    let vc = f.vc("kyb");
    let wire = serde_json::to_string(&vc).unwrap();
    let decoded = Credential::from_json(wire.as_bytes()).unwrap();
    assert_eq!(decoded.signing_bytes(), vc.signing_bytes());
    let duplicate = wire.replacen('{', r#"{"id":"ignored","#, 1);
    assert!(Credential::from_json(duplicate.as_bytes()).is_err());
    let vp = f.vp(vec![vc]);
    let mut value = serde_json::to_value(&vp).unwrap();
    let parse =
        |v: &serde_json::Value| Presentation::from_json(&serde_json::to_vec_pretty(v).unwrap());
    assert_eq!(f.check(&parse(&value).unwrap()), Ok(()));
    value["verifiableCredential"][0]["credentialSubject"] = json!([f.holder]);
    assert!(parse(&value).is_err());
    for key in [
        "@context",
        "id",
        "issuer",
        "credentialStatus",
        "validFrom",
        "validUntil",
        "proof",
    ] {
        let mut value = serde_json::to_value(&vp).unwrap();
        value["verifiableCredential"][0]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert!(parse(&value).is_err(), "{key}");
    }
    let mut value = serde_json::to_value(&vp).unwrap();
    value["identity_flag"] = json!("clear");
    assert!(parse(&value).is_err());
}

#[test]
fn issuer_rotation_requires_reissue_and_fresh_status_and_owner_must_stay_active() {
    let mut f = Fixture::new();
    f.publish(0).unwrap();
    let old = f.vp(vec![f.vc("kyb")]);
    // Rotate only the assertion key. The method IDs still all change.
    let mut rotated = keys(4);
    rotated.assertion_method = keys(10).assertion_method;
    change(&mut f.dids, &f.issuer, 1, Some(rotated), 6).unwrap();
    assert_eq!(f.check(&old), Err(Error::InvalidProof));
    let mut fresh = f.vc("kyb");
    fresh.proof.proof_value = sign(11, &fresh.signing_bytes(), VC_CONTEXT);
    let vp = f.vp(vec![fresh]);
    assert_eq!(f.check(&vp), Err(Error::StatusUnavailable));
    f.publish(0).unwrap();
    assert_eq!(f.check(&vp), Ok(()));
    change(&mut f.dids, &f.owner, 1, None, 3).unwrap();
    assert_eq!(f.check(&vp), Err(Error::Deactivated));
}

#[test]
fn passive_cache_observes_revocation_without_a_presentation() {
    let mut f = Fixture::new();
    f.publish(0).unwrap();
    f.apply(Mutation::Cache {
        account: ACCOUNT.into(),
        claims: vec![f.vc("kyb")],
    })
    .unwrap();
    assert_eq!(f.registry.is_eligible(&f.dids, ACCOUNT, NOW), Ok(()));
    f.publish(255).unwrap();
    assert_eq!(
        f.registry.is_eligible(&f.dids, ACCOUNT, NOW),
        Err(Error::Revoked)
    );
}
#[test]
fn scoped_agent_and_threshold_recovery() {
    let mut f = Fixture::new();
    let agent = create(&mut f.dids, 40);
    let next = create(&mut f.dids, 43);
    f.apply(Mutation::Delegate {
        agent: agent.clone(),
        role: AgentRole::Compliance,
        enabled: true,
    })
    .unwrap();
    let mut op = RegistryChange {
        owner: f.owner.clone(),
        method: f
            .dids
            .resolve(&agent)
            .unwrap()
            .method("capabilityInvocation"),
        sequence: f.registry.sequence() + 1,
        mutation: Mutation::Require {
            topic: "kyb".into(),
            enabled: false,
        },
    };
    let sig = sign(42, &op.signing_bytes(), REGISTRY_CONTEXT);
    assert_eq!(
        f.registry.apply(&f.dids, op, &sig, NOW),
        Err(Error::InvalidProof)
    );
    op = RegistryChange {
        owner: f.owner.clone(),
        method: f
            .dids
            .resolve(&agent)
            .unwrap()
            .method("capabilityInvocation"),
        sequence: f.registry.sequence() + 1,
        mutation: Mutation::Remove {
            account: ACCOUNT.into(),
        },
    };
    let sig = sign(42, &op.signing_bytes(), REGISTRY_CONTEXT);
    f.registry.apply(&f.dids, op, &sig, NOW).unwrap();
    let n = f.registry.sequence() + 1;
    let bytes = f.registry.recovery_bytes(&next, n);
    let approvals = [30, 33].map(|seed| {
        let mut d = DidRegistry::new("test").unwrap();
        (
            create(&mut d, seed),
            sign(seed + 2, &bytes, b"postfiat/identity/recovery/v1"),
        )
    });
    assert!(f
        .registry
        .recover(
            &f.dids,
            &next,
            n,
            &[approvals[0].clone(), approvals[0].clone()],
            NOW
        )
        .is_err());
    f.registry
        .recover(&f.dids, &next, n, &approvals, NOW)
        .unwrap();
    assert!(f
        .registry
        .recover(&f.dids, &next, n, &approvals, NOW)
        .is_err());
}

#[test]
fn presentation_challenge_wire_vector() {
    let nonce = std::array::from_fn(|i| i as u8);
    assert_eq!(Presentation::challenge("alice", &nonce), "8aa7f56610b09f3549571cf5e0dbc4d0426ae1b47c79be81e97ebcb1cfae6918995c523d58d6ad94bf59260f57e2e79e");
}

#[test]
fn signed_presentation_example() {
    let mut f = Fixture::new();
    f.publish(0).unwrap();
    let vp = f.vp(vec![f.vc("kyb")]);
    let wire = serde_json::to_vec(&vp).unwrap();
    assert_eq!(wire.as_slice(), include_bytes!("example-presentation.json"));
    f.check(&Presentation::from_json(&wire).unwrap()).unwrap();
}
