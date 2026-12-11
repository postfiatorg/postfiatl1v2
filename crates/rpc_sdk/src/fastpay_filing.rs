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

/// A new filing may choose its spelling: a collected signature is written in
/// lower case, so an upper-case vote that decodes and verifies counts, as it
/// does at execution. An existing filing is never rewritten.
fn lower_case(signature: &mut str) {
    signature.make_ascii_lowercase();
}

fn vote_verifies(public: &str, sig: &str, context: &[u8], message: &[u8]) -> bool {
    let (Ok(public), Ok(sig)) = (hex_to_bytes(public), hex_to_bytes(sig)) else {
        return false;
    };
    signature::verify(ACTIVE, &public, context, message, &sig).is_ok()
}

/// Recovery with a quorum of votes: whatever the caller collected, the filing
/// carries exactly the committee quorum, the first valid voters (or
/// attesters) in committee order, so a ceiling-sized certificate (25 votes,
/// 64 inputs, 8 recipients) still fits the 131,072-byte filing limit. Every
/// encoder (this builder, the CLI and the WASM wallet, which build through
/// it) files this quorum subset.
///
/// Supply the order committee for a reveal and the attesting committee for a cancel.
/// Confirmation of an already revealed order needs no witnesses and uses the original decision.
/// Returns the compact form (tags 9 and 10), which a chain accepts only from
/// its `fastpay_compact_recovery_activation_height`; before it, use
/// [`build_fastpay_recovery_filing_in_form`] with `compact = false`.
pub fn build_fastpay_recovery_filing(
    committee: &FastPayRecoveryCommitteeV1,
    operation: FastLanePrimaryOperationV1,
) -> Result<FastLanePrimaryTransactionV1, String> {
    build_fastpay_recovery_filing_in_form(committee, operation, true)
}

/// As [`build_fastpay_recovery_filing`]; `compact = false` returns the tag 6/7
/// filing for a chain before its activation height (or without one).
pub fn build_fastpay_recovery_filing_in_form(
    committee: &FastPayRecoveryCommitteeV1,
    mut operation: FastLanePrimaryOperationV1,
    compact: bool,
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
                    cert.votes
                        .iter_mut()
                        .for_each(|v| lower_case(&mut v.signature_hex));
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
                    cert.votes
                        .iter_mut()
                        .for_each(|v| lower_case(&mut v.signature_hex));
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
            request
                .cancel_attestations
                .iter_mut()
                .for_each(|a| lower_case(&mut a.signature_hex));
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
    // The compact form's bytes and byte limit are those of the compact
    // encoding (tags 9 and 10); the text form's are those of tags 6 and 7.
    let filing = FastLanePrimaryTransactionV1 { operation };
    if compact {
        filing.compacted()
    } else {
        filing.canonical_bytes().map(|_| filing)
    }
    .map_err(|error| format!("FastPay filing encoding failed: {error:?}"))
}

/// Encode a witness-free root-profile FastPay recovery confirmation decision
/// (for an already-revealed order) in compact (tag 10, `compact = true`) or
/// legacy (tag 7, `compact = false`) form.
///
/// Refuses non-decision operations, non-root-profile orders, and decisions
/// carrying cancel attestations (which must go through
/// [`build_fastpay_recovery_filing_in_form`] for quorum verification).
pub fn build_fastpay_recovery_confirmation_in_form(
    operation: FastLanePrimaryOperationV1,
    compact: bool,
) -> Result<FastLanePrimaryTransactionV1, String> {
    let FastLanePrimaryOperationV1::FastPayRecoveryDecision { ref request } = operation else {
        return Err("expected a FastPay recovery confirmation decision".into());
    };
    if request.signed_order.recovery().owner_key_epoch.is_none() {
        return Err("confirmation requires a root-profile FastPay order".into());
    }
    if !request.cancel_attestations.is_empty() {
        return Err("confirmation decision must not carry cancel attestations".into());
    }
    let filing = FastLanePrimaryTransactionV1 { operation };
    if compact {
        filing.compacted()
    } else {
        filing.canonical_bytes().map(|_| filing)
    }
    .map_err(|error| format!("FastPay confirmation encoding failed: {error:?}"))
}
