//! Reuse the execution suite's post-Groth16 fixture and private bind_submission.
use super::*;

#[test]
#[ignore = "trace producer for lean_navcoin_vault_conformance"]
fn export() {
    let (c, original) = fixture(false);
    let mut rows = Vec::new();
    // Independent genesis candidates. The alias changes both server and template.
    for account in [1, 3] {
        let mut g = c.g.clone();
        let mut other = g.nav_reserve_routes[0].clone();
        other.asset_id = issued_asset_id(&g.chain_id, "other-issuer", "NAV", 1).unwrap();
        other.sources.truncate(1);
        other.sources[0].account_commitment = format!("{account:096x}");
        other.sources[0].tls_server_name = "alias.example".into();
        other.sources[0].query_template_hash = "ee".repeat(48);
        g.nav_reserve_routes.push(other);
        let candidate = refresh_validator_profile(g);
        let (result, next) = match candidate.validate() {
            Ok(()) => ("ok".into(), candidate.nav_reserve_routes.len()),
            Err(code) => (code, c.g.nav_reserve_routes.len()),
        };
        rows.push(format!(
            "{}|register other {account}|{result}|{next}",
            c.g.nav_reserve_routes.len()
        ));
    }

    // Each candidate binds against the same frozen parent; success returns a
    // snapshot, without committing it to the ledger or consuming the epoch.
    for case in [
        "ed25519",
        "ml-dsa-65",
        "tls",
        "unsigned",
        "missing",
        "unlisted",
        "insufficient",
        "duplicate",
        "mixed",
        "transcript",
        "bad-pq",
        "wrong-net",
    ] {
        let mut op = original.clone();
        if matches!(
            case,
            "tls" | "insufficient" | "duplicate" | "mixed" | "transcript"
        ) {
            sign(&mut op, true);
        }
        let e = &mut op.source_provenance[0];
        match case {
            "ed25519" | "tls" => {}
            "ml-dsa-65" | "bad-pq" => {
                let pq = ml_dsa_65_keygen_from_seed(&[5; 32]);
                let digest = e.signing_digest(&op.issuer, &op.sp1_public_values, None);
                let mut sig = ml_dsa_65_sign_with_context(
                    &pq.private_key,
                    &digest,
                    NAV_SOURCE_SIGNATURE_CONTEXT,
                )
                .unwrap();
                if case == "bad-pq" {
                    sig[0] ^= 1;
                }
                e.signatures[0].key_index = 1;
                e.signatures[0].signature = bytes_to_hex(&sig);
            }
            "unsigned" => op.source_provenance[1].signatures.clear(),
            "missing" => {
                op.source_provenance.pop();
            }
            "unlisted" => e.signatures[0].key_index = 7,
            "insufficient" => e.signatures.truncate(1),
            "duplicate" => e.signatures[1] = e.signatures[0].clone(),
            "mixed" => e.signatures[1].transcript_hash = None,
            "transcript" => e.signatures[0].transcript_hash = Some("aa".repeat(48)),
            "wrong-net" => {
                e.reserve_value += 1;
                e.response_context = e.canonical_response(
                    &c.g.nav_reserve_routes[0].sources[0].account_commitment,
                    &c.l.nav_proof_profiles[0].valuation_unit_id,
                );
                sign(&mut op, false);
            }
            _ => unreachable!(),
        }
        let result = match bind(&c, &op) {
            Ok(s) => format!(
                "ok|{},{},{},{}",
                s.epoch, s.verified_net_assets, s.overlay_value, s.total_assets
            ),
            Err((code, _)) => {
                assert!(code.starts_with("nav_source_"), "{case}: {code}");
                "rejected|-".into()
            }
        };
        rows.push(format!("-|bind {case}|{result}"));
    }
    std::fs::write(
        std::env::var_os("LEAN_TRACE_FILE").unwrap(),
        rows.join("\n") + "\n",
    )
    .unwrap();
}
