//! Assemble a root-profile filing before encoding it or computing its transaction ID.
use postfiat_crypto_provider::{hex_to_bytes, signature};
use postfiat_execution::{
    owned_transfer_v3_signing_bytes, owned_unwrap_v3_signing_bytes,
    verify_fastpay_cancel_attestation_v1, OWNED_TRANSFER_CONTEXT_V3, OWNED_UNWRAP_CONTEXT_V3,
};
use postfiat_types::{
    validator_profile::ACTIVE, FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1,
    FastPayCertificateV1, FastPayRecoveryCommitteeV1,
};

fn select_quorum<T>(
    committee: &FastPayRecoveryCommitteeV1,
    responses: Vec<T>,
    fields: impl Fn(&T) -> (&str, &str),
    valid: impl Fn(&T, &str) -> bool,
) -> Result<Vec<T>, String> {
    let mut candidates = responses;
    // When a signer returned multiple signatures, break ties on the signature itself.
    candidates.sort_by(|a, b| fields(a).cmp(&fields(b)));
    let mut selected = Vec::with_capacity(committee.quorum);
    for candidate in candidates {
        let (id, _) = fields(&candidate);
        if selected
            .last()
            .is_some_and(|previous| fields(previous).0 == id)
        {
            continue;
        }
        let Ok(index) = committee
            .validators
            .binary_search_by(|v| v.validator_id.as_str().cmp(id))
        else {
            continue;
        };
        if valid(&candidate, &committee.validators[index].public_key_hex) {
            selected.push(candidate);
            if selected.len() == committee.quorum {
                return Ok(selected);
            }
        }
    }
    Err(format!(
        "only {} valid distinct responses for quorum {}",
        selected.len(),
        committee.quorum
    ))
}

fn vote_verifies(public: &str, sig: &str, context: &[u8], message: &[u8]) -> bool {
    if sig.bytes().any(|b| b.is_ascii_uppercase()) {
        return false;
    }
    let (Ok(public), Ok(sig)) = (hex_to_bytes(public), hex_to_bytes(sig)) else {
        return false;
    };
    signature::verify(ACTIVE, &public, context, message, &sig).is_ok()
}

/// Supply the order committee for a reveal and the attesting committee for a cancel.
/// Confirmation of an already revealed order needs no witnesses and uses the original decision.
pub fn build_fastpay_recovery_filing(
    committee: &FastPayRecoveryCommitteeV1,
    mut operation: FastLanePrimaryOperationV1,
) -> Result<FastLanePrimaryTransactionV1, String> {
    committee.validate()?;
    if committee.scheme()? != ACTIVE {
        return Err("expected a root-profile FastPay recovery committee".into());
    }
    let domain = committee.certificate_domain();
    match &mut operation {
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
            if certificate.domain() != &domain
                || certificate.recovery().committee_epoch != committee.committee_epoch
                || certificate.recovery().owner_key_epoch.is_none()
            {
                return Err("reveal does not match the root-profile order committee".into());
            }
            match certificate {
                FastPayCertificateV1::Transfer(cert) => {
                    let bytes = owned_transfer_v3_signing_bytes(&cert.order);
                    cert.votes = select_quorum(
                        committee,
                        std::mem::take(&mut cert.votes),
                        |v| (&v.validator_id, &v.signature_hex),
                        |v, pk| {
                            vote_verifies(pk, &v.signature_hex, OWNED_TRANSFER_CONTEXT_V3, &bytes)
                        },
                    )?;
                }
                FastPayCertificateV1::Unwrap(cert) => {
                    let bytes = owned_unwrap_v3_signing_bytes(&cert.order);
                    cert.votes = select_quorum(
                        committee,
                        std::mem::take(&mut cert.votes),
                        |v| (&v.validator_id, &v.signature_hex),
                        |v, pk| {
                            vote_verifies(pk, &v.signature_hex, OWNED_UNWRAP_CONTEXT_V3, &bytes)
                        },
                    )?;
                }
            }
        }
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
            let order = &request.signed_order;
            if order.recovery().owner_key_epoch.is_none()
                || order.domain().chain_id != domain.chain_id
                || order.domain().genesis_hash != domain.genesis_hash
                || order.domain().protocol_version != domain.protocol_version
            {
                return Err("cancel does not match the root-profile chain".into());
            }
            request.cancel_attestations = select_quorum(
                committee,
                std::mem::take(&mut request.cancel_attestations),
                |a| (&a.validator_id, &a.signature_hex),
                |a, pk| {
                    a.domain == domain
                        && a.committee_epoch == committee.committee_epoch
                        && a.lock_id == order.recovery().lock_id
                        && a.inputs == order.inputs()
                        && a.validate_shape().is_ok()
                        && verify_fastpay_cancel_attestation_v1(a, pk)
                },
            )?;
        }
        _ => return Err("expected a FastPay reveal or cancellation".into()),
    }
    // New filings travel in the compact form; its bytes and the byte limit
    // are those of the compact encoding (tags 9 and 10).
    FastLanePrimaryTransactionV1 { operation }
        .compacted()
        .map_err(|error| format!("FastPay filing encoding failed: {error:?}"))
}
