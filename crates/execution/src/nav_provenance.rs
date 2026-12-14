//! Authentication of the base R. The consensus overlay O is never an external claim.
use super::{err, Check, Genesis, NavReservePublicValuesV1, NavReserveSubmitOperation};
use ed25519_dalek::{Signature, VerifyingKey};
use postfiat_crypto_provider::{hex_to_bytes, ml_dsa_65_verify_with_context};
use postfiat_types::{NavSourceEvidenceV1, NavSourcePolicyV1, NAV_SOURCE_SIGNATURE_CONTEXT};
use std::collections::BTreeSet;

const POLICY: &str = "nav_source_policy_mismatch";
const QUORUM: &str = "nav_source_quorum_invalid";
const SIGNATURE: &str = "nav_source_signature_invalid";

fn verify_signature(key: &str, digest: &[u8], signature: &str) -> Check<()> {
    let key = hex_to_bytes(key).map_err(|_| err(SIGNATURE))?;
    let sig = hex_to_bytes(signature).map_err(|_| err(SIGNATURE))?;
    if let Ok(bytes) = <&[u8; 32]>::try_from(key.as_slice()) {
        let vk = VerifyingKey::from_bytes(bytes).map_err(|_| err(SIGNATURE))?;
        let sig = Signature::from_slice(&sig).map_err(|_| err(SIGNATURE))?;
        if vk.to_edwards().compress().as_bytes() != bytes || !vk.to_edwards().is_torsion_free() {
            return Err(err(SIGNATURE));
        }
        vk.verify_strict(digest, &sig).map_err(|_| err(SIGNATURE))
    } else if ml_dsa_65_verify_with_context(&key, digest, &sig, NAV_SOURCE_SIGNATURE_CONTEXT) {
        Ok(())
    } else {
        Err(err(SIGNATURE))
    }
}

fn authenticate(
    policy: &NavSourcePolicyV1,
    evidence: &NavSourceEvidenceV1,
    op: &NavReserveSubmitOperation,
) -> Check<()> {
    let signatures = &evidence.signatures;
    let tls = signatures
        .first()
        .ok_or_else(|| err(QUORUM))?
        .transcript_hash
        .is_some();
    let keys = if tls {
        if policy.tls_threshold < 2 || signatures.len() < usize::from(policy.tls_threshold) {
            return Err(err(QUORUM));
        }
        &policy.tls_attestor_keys
    } else {
        if signatures.len() != 1 {
            return Err(err(QUORUM));
        }
        &policy.custodian_keys
    };
    let mut seen = BTreeSet::new();
    for sig in signatures {
        let key = keys
            .get(usize::from(sig.key_index))
            .ok_or_else(|| err(SIGNATURE))?;
        if sig.transcript_hash.is_some() != tls || !seen.insert(key) {
            return Err(err(QUORUM));
        }
        let digest = evidence.signing_digest(
            &op.issuer,
            &op.sp1_public_values,
            sig.transcript_hash.as_deref(),
        );
        verify_signature(key, &digest, &sig.signature)?;
    }
    Ok(())
}

pub(super) fn verify(
    genesis: &Genesis,
    op: &NavReserveSubmitOperation,
    v: &NavReservePublicValuesV1,
    height: u64,
) -> Check<()> {
    let strict = genesis
        .nav_authentication_height
        .is_some_and(|h| height >= h);
    if !strict && genesis.nav_reserve_routes.is_empty() && op.source_provenance.is_empty() {
        return Ok(());
    }
    let route = genesis
        .nav_reserve_route(&v.nav_asset_id)
        .ok_or_else(|| err(POLICY))?;
    if route.proof_profile != v.proof_profile_id
        || route.sources.len() != v.source_count as usize
        || op.source_provenance.len() != route.sources.len()
        || v.controlled_value != 0
        || v.quantity_trust_counts.controlled != 0
        || v.valuation_trust_counts.controlled != 0
        || v.encode().map_err(|_| err(POLICY))? != op.sp1_public_values
    {
        return Err(err(POLICY));
    }
    let mut sessions = BTreeSet::new();
    let mut net = 0u64;
    for (source, evidence) in route.sources.iter().zip(&op.source_provenance) {
        evidence
            .validate()
            .map_err(|_| err("nav_source_evidence_invalid"))?;
        if evidence.tls_server_name != source.tls_server_name
            || evidence.query_template_hash != source.query_template_hash
        {
            return Err(err("nav_source_query_mismatch"));
        }
        // Consensus time is block height. Never consult the validator's clock.
        if !(v.observation_not_before..=v.observation_not_after).contains(&evidence.timestamp)
            || height
                .checked_sub(evidence.timestamp)
                .is_none_or(|age| age > route.max_age_blocks)
        {
            return Err(err("nav_source_timestamp_invalid"));
        }
        if !evidence.matches_disclosure(&source.account_commitment, &v.valuation_unit_id)
            && (strict
                || evidence.response_context
                    != evidence
                        .canonical_response(&source.account_commitment, &v.valuation_unit_id))
        {
            return Err(err("nav_source_context_invalid"));
        }
        for sig in &evidence.signatures {
            if let Some(session) = &sig.session {
                if !sessions.insert(&session.client_random)
                    || !sessions.insert(&session.server_random)
                    || session.transcript(&evidence.response_context).ok().as_ref()
                        != sig.transcript_hash.as_ref()
                    || sig.transcript_hash.is_none()
                {
                    return Err(err("nav_tls_session_invalid"));
                }
            } else if strict && sig.transcript_hash.is_some() {
                return Err(err("nav_tls_session_invalid"));
            }
        }
        authenticate(source, evidence, op)?;
        net = net
            .checked_add(evidence.reserve_value)
            .ok_or_else(|| err("nav_source_value_mismatch"))?;
    }
    if net != v.verified_net_assets {
        return Err(err("nav_source_value_mismatch"));
    }
    Ok(())
}
