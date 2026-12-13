use super::*;
use ed25519_dalek::{Signer, SigningKey};
use postfiat_crypto_provider::{
    bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context,
};

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn sign(op: &mut NavReserveSubmitOperation, tls: bool) {
    for evidence in &mut op.source_provenance {
        evidence.signatures.clear();
        for i in 0..if tls { 2 } else { 1 } {
            let transcript_hash = tls.then(|| format!("{:096x}", i + 1));
            let digest = evidence.signing_digest(
                &op.issuer,
                &op.sp1_public_values,
                transcript_hash.as_deref(),
            );
            let signer = if tls { key(2 + i) } else { key(1) };
            evidence.signatures.push(NavSourceSignatureV1 {
                key_index: i,
                session: None,
                transcript_hash,
                signature: bytes_to_hex(&signer.sign(&digest).to_bytes()),
            });
        }
    }
}

fn refresh_validator_profile(mut genesis: Genesis) -> Genesis {
    // Registration proofs bind the full genesis descriptor, including reserve routes.
    genesis.validator_profile = None;
    crate::tests::fixture_profile(genesis)
}

fn fixture(tls: bool) -> (Chain, NavReserveSubmitOperation) {
    fixture_with_activation(tls, None)
}
fn fixture_with_activation(
    tls: bool,
    activation: Option<u64>,
) -> (Chain, NavReserveSubmitOperation) {
    let mut c = Chain::setup();
    c.g.nav_authentication_height = activation;
    let pk = |seed| bytes_to_hex(key(seed).verifying_key().as_bytes());
    let pq = ml_dsa_65_keygen_from_seed(&[5; 32]);
    c.g.nav_reserve_routes.push(NavReserveRouteV1 {
        asset_id: c.id.clone(),
        proof_profile: c.l.nav_assets[0].proof_profile.clone(),
        max_age_blocks: 10,
        sources: (1..=2)
            .map(|i| NavSourcePolicyV1 {
                account_commitment: format!("{i:096x}"),
                tls_server_name: "custodian.example".into(),
                query_template_hash: format!("{:096x}", i + 10),
                custodian_keys: vec![pk(1), bytes_to_hex(&pq.public_key)],
                tls_attestor_keys: vec![pk(2), pk(3), pk(4)],
                tls_threshold: 2,
            })
            .collect(),
    });
    c.g = refresh_validator_profile(c.g);
    c.g.validate().unwrap();
    c.freeze(1000);
    let v = c.values(8, 920, 1000, 100_000);
    let mut op = c.proposal(&v, 1005, 101_000).unwrap();
    for source in &c.g.nav_reserve_routes[0].sources {
        let mut evidence = NavSourceEvidenceV1 {
            tls_server_name: source.tls_server_name.clone(),
            query_template_hash: source.query_template_hash.clone(),
            timestamp: 995,
            reserve_value: v.verified_net_assets / 2,
            response_context: String::new(),
            signatures: Vec::new(),
        };
        evidence.response_context =
            evidence.canonical_response(&source.account_commitment, &v.valuation_unit_id);
        op.source_provenance.push(evidence);
    }
    sign(&mut op, tls);
    op.validate().unwrap();
    (c, op)
}

fn bind(c: &Chain, op: &NavReserveSubmitOperation) -> Check<Snapshot> {
    let v = NavReservePublicValuesV1::decode(&op.sp1_public_values).unwrap();
    bind_submission(
        &c.l,
        &c.g,
        &c.l.nav_assets[0],
        &c.l.nav_proof_profiles[0],
        op,
        1005,
        GATE,
        v,
    )
    .map(|(_, snapshot)| snapshot)
}

#[test]
fn custodian_ed25519_and_ml_dsa_bind_base_excluding_overlay() {
    let (c, mut op) = fixture(false);
    let snapshot = bind(&c, &op).unwrap();
    assert_eq!(snapshot.verified_net_assets, 100_000 * V);
    assert_eq!(snapshot.overlay_value, 1000 * V);
    let pq = ml_dsa_65_keygen_from_seed(&[5; 32]);
    let e = &mut op.source_provenance[0];
    let digest = e.signing_digest(&op.issuer, &op.sp1_public_values, None);
    let signature =
        ml_dsa_65_sign_with_context(&pq.private_key, &digest, NAV_SOURCE_SIGNATURE_CONTEXT)
            .unwrap();
    e.signatures[0].key_index = 1;
    e.signatures[0].signature = bytes_to_hex(&signature);
    bind(&c, &op).unwrap();
    op.source_provenance[0].signatures[0].signature = "ff".repeat(signature.len());
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_signature_invalid");
}

#[test]
fn tls_quorum_binds_each_transcript_and_proof_root() {
    let (c, op) = fixture(true);
    bind(&c, &op).unwrap();
    let mut changed = op.clone();
    changed.source_provenance[0].signatures[0].transcript_hash = Some("aa".repeat(48));
    assert_eq!(
        bind(&c, &changed).unwrap_err().0,
        "nav_source_signature_invalid"
    );
    let mut changed = op.clone();
    changed.sp1_public_values[316] ^= 1;
    assert_eq!(
        bind(&c, &changed).unwrap_err().0,
        "nav_source_signature_invalid"
    );
    let mut changed = op;
    changed.source_provenance[1].signatures[0].key_index = 2;
    assert_eq!(
        bind(&c, &changed).unwrap_err().0,
        "nav_source_signature_invalid"
    );
}

#[test]
fn tls_insufficient_duplicate_or_mixed_quorum_fails() {
    let (c, mut op) = fixture(true);
    op.source_provenance[0].signatures.pop();
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_quorum_invalid");
    let sig = op.source_provenance[0].signatures[0].clone();
    op.source_provenance[0].signatures.push(sig);
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_quorum_invalid");
    op.source_provenance[0].signatures[1].transcript_hash = None;
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_quorum_invalid");
}

#[test]
fn signed_wrong_template_or_server_fails() {
    let (c, mut op) = fixture(true);
    op.source_provenance[0].query_template_hash = "cc".repeat(48);
    sign(&mut op, true);
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_query_mismatch");
    op.source_provenance[0].query_template_hash = c.g.nav_reserve_routes[0].sources[0]
        .query_template_hash
        .clone();
    op.source_provenance[0].tls_server_name = "other.example".into();
    sign(&mut op, true);
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_query_mismatch");
}

#[test]
fn signed_context_rejects_injection_duplicate_fields_wrong_path_and_account() {
    let (c, mut op) = fixture(false);
    let valid = op.source_provenance[0].response_context.clone();
    for bad in [
        format!("prefix{valid}"),
        format!("{valid}suffix"),
        format!(r#"{{"memo":{valid}}}"#),
        valid.replace("reserve_value", "gross_assets"),
        valid.replace(
            r#""reserve_value":"#,
            r#""reserve_value":0,"reserve_value":"#,
        ),
        valid.replace(':', ": "),
        op.source_provenance[1].response_context.clone(),
    ] {
        op.source_provenance[0].response_context = bad;
        sign(&mut op, false);
        assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_context_invalid");
    }
}

#[test]
fn stale_or_post_cutoff_timestamp_fails_even_with_valid_signatures() {
    let (c, mut op) = fixture(false);
    for timestamp in [994, 1001, 1006] {
        let e = &mut op.source_provenance[0];
        e.timestamp = timestamp;
        e.response_context = e.canonical_response(
            &c.g.nav_reserve_routes[0].sources[0].account_commitment,
            &c.l.nav_proof_profiles[0].valuation_unit_id,
        );
        sign(&mut op, false);
        assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_timestamp_invalid");
    }
}

#[test]
fn pinned_route_requires_every_source_and_exact_net() {
    let (c, mut op) = fixture(false);
    let e = &mut op.source_provenance[1];
    e.reserve_value += 1;
    e.response_context = e.canonical_response(
        &c.g.nav_reserve_routes[0].sources[1].account_commitment,
        &c.l.nav_proof_profiles[0].valuation_unit_id,
    );
    sign(&mut op, false);
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_value_mismatch");
    while op.source_provenance.pop().is_some() {
        assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_policy_mismatch");
    }
}

#[test]
fn route_cannot_downgrade_profile_or_submit_before_overlay() {
    let (mut c, op) = fixture(false);
    let nav = &c.l.nav_assets[0];
    let downgrade = Op::NavAssetRegister(NavAssetRegisterOperation {
        issuer: nav.issuer.clone(),
        asset_id: nav.asset_id.clone(),
        reserve_operator: nav.reserve_operator.clone(),
        proof_profile: "legacy".into(),
        valuation_unit: nav.valuation_unit.clone(),
        redemption_account: nav.redemption_account.clone(),
    });
    assert_eq!(
        c.tx(downgrade, 1005).unwrap_err().0,
        "nav_source_policy_mismatch"
    );
    c.g.navcoin_overlay_guardrails_v1_activation_height = Some(1006);
    c.g = refresh_validator_profile(c.g);
    assert_eq!(
        c.tx(Op::NavReserveSubmit(op), 1005).unwrap_err().0,
        "nav_source_policy_mismatch"
    );
}

#[test]
fn cross_issuer_double_pledge_fails_at_route_admission() {
    let (mut c, _) = fixture(false);
    let mut second = c.g.nav_reserve_routes[0].clone();
    second.asset_id = issued_asset_id(&c.g.chain_id, "different-issuer", "NAV", 1).unwrap();
    second.sources.truncate(1);
    second.sources[0].tls_server_name = "alias.example".into();
    second.sources[0].query_template_hash = "ee".repeat(48);
    c.g.nav_reserve_routes.push(second);
    c.g = refresh_validator_profile(c.g);
    assert_eq!(c.g.validate().unwrap_err(), "nav_reserve_double_pledge");
    assert!(Genesis::from_json(&c.g.to_json().unwrap()).is_err());
    c.g.nav_reserve_routes[1].sources[0].account_commitment = "aa".repeat(48);
    c.g = refresh_validator_profile(c.g);
    c.g.validate().unwrap();
}

#[test]
fn route_rejects_single_verifier_and_duplicate_or_shared_keys() {
    let (c, _) = fixture(true);
    for case in 0..3 {
        let mut g = c.g.clone();
        let source = &mut g.nav_reserve_routes[0].sources[0];
        let expected = match case {
            0 => {
                source.tls_threshold = 1;
                "invalid NAV source or threshold"
            }
            1 => {
                source.tls_attestor_keys[1] = source.tls_attestor_keys[0].clone();
                "duplicate or zero NAV signing key"
            }
            _ => {
                source.tls_attestor_keys[0] = source.custodian_keys[0].clone();
                "duplicate or zero NAV signing key"
            }
        };
        assert_eq!(
            refresh_validator_profile(g).validate().unwrap_err(),
            expected
        );
    }
}

#[test]
fn valid_unlisted_custodian_cannot_sign_or_substitute_a_route() {
    let (mut c, mut op) = fixture(false);
    let e = &mut op.source_provenance[0];
    let digest = e.signing_digest(&op.issuer, &op.sp1_public_values, None);
    e.signatures[0].signature = bytes_to_hex(&key(9).sign(&digest).to_bytes());
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_signature_invalid");
    c.g.nav_reserve_routes[0].asset_id = "ad".repeat(48);
    c.g = refresh_validator_profile(c.g);
    op.source_provenance.clear();
    assert_eq!(
        c.tx(Op::NavReserveSubmit(op), 1005).unwrap_err().0,
        "nav_source_policy_mismatch"
    );
}

#[path = "../tests/lean/navcoin_trace.rs"]
mod conformance;

#[test]
fn strict_routes_bind_unmodified_json_and_fresh_sessions() {
    use postfiat_types::NavTlsSession;
    let (c, mut op) = fixture_with_activation(true, Some(1));
    assert!(bind(&c, &op).is_err());
    for (i, e) in op.source_provenance.iter_mut().enumerate() {
        let raw = e
            .response_context
            .replacen('{', "{ \"private\": [1,2], ", 1)
            .replace(':', ": ");
        assert!(e
            .disclose(raw.replace("reserve_value", "gross").as_bytes(), [1; 32])
            .is_err());
        assert!(e
            .disclose(
                raw.replacen('{', "{\"timestamp\": 995,", 1).as_bytes(),
                [1; 32]
            )
            .is_err());
        let array = format!(r#"["a","b",{},{}]"#, e.reserve_value, e.timestamp);
        assert!(e.disclose(array.as_bytes(), [1; 32]).is_err());
        e.response_context = e.disclose(raw.as_bytes(), [1; 32]).unwrap();
        assert!(!e.response_context.contains("private"));
        let statement = e.clone();
        for sig in &mut e.signatures {
            let n = 1 + 4 * i + 2 * usize::from(sig.key_index);
            let session = NavTlsSession {
                client_random: format!("{n:064x}"),
                server_random: format!("{:064x}", n + 1),
                finished: "ab".repeat(48),
                request: "bc".repeat(48),
                ciphertext: "ca".repeat(48),
                opening_proof: "fe".repeat(48),
                server_records: 3,
            };
            sig.transcript_hash = Some(session.transcript(&e.response_context).unwrap());
            sig.session = Some(session);
            sig.signature = bytes_to_hex(
                &key(2 + sig.key_index)
                    .sign(&statement.signing_digest(
                        &op.issuer,
                        &op.sp1_public_values,
                        sig.transcript_hash.as_deref(),
                    ))
                    .to_bytes(),
            );
        }
    }
    bind(&c, &op).unwrap();
    op.source_provenance[0].signatures[0]
        .session
        .as_mut()
        .unwrap()
        .server_records += 1;
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_tls_session_invalid");
    assert_eq!(NavTlsSession::record_nonce([0; 12], 1).unwrap()[11], 1);
    assert!(NavTlsSession::record_nonce([0; 12], 1024).is_err());
    let mut a = [0; 22];
    a[..5].copy_from_slice(&[23, 3, 3, 0, 17]);
    let mut b = a;
    b[21] = 1;
    assert_ne!(
        NavTlsSession::commit_records(&[&a, &b]).unwrap(),
        NavTlsSession::commit_records(&[&b, &a]).unwrap()
    );
    assert!(NavTlsSession::commit_records(&[&a[..21]]).is_err());
}

#[test]
fn empty_route_legacy_replay_ends_at_sunset() {
    let mut c = Chain::setup();
    c.g.nav_authentication_height = Some(1005);
    c.g = refresh_validator_profile(c.g);
    c.freeze(1000);
    let v = c.values(8, 920, 1000, 100_000);
    let op = c.proposal(&v, 1005, 101_000).unwrap();
    super::super::provenance::verify(&c.g, &op, &v, 1004).unwrap();
    assert_eq!(bind(&c, &op).unwrap_err().0, "nav_source_policy_mismatch");
}
