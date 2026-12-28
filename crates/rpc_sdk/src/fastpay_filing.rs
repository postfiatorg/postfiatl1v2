//! Assemble a FastPay filing before encoding it or computing its transaction ID.
use postfiat_crypto_provider::{hex_to_bytes, signature, SignatureScheme};
use postfiat_execution::{
    owned_transfer_v3_signing_bytes, owned_unwrap_v3_signing_bytes,
    verify_fastpay_cancel_attestation_v1, OWNED_TRANSFER_CONTEXT_V3, OWNED_UNWRAP_CONTEXT_V3,
};
use postfiat_types::{
    validator_profile::ACTIVE, FastLanePrimaryOperationV1, FastLanePrimaryTransactionV1,
    FastPayCancelAttestationV1, FastPayCertificateV1, FastPayRecoveryCommitteeV1,
};

fn select_quorum<T>(
    committee: &FastPayRecoveryCommitteeV1,
    responses: Vec<T>,
    fields: impl Fn(&T) -> (&str, &str),
    signature_mut: impl Fn(&mut T) -> &mut String,
    valid: impl Fn(&T, &str) -> bool,
) -> Result<Vec<T>, String> {
    let n = committee.validators.len();
    if n == 0
        || committee
            .validators
            .windows(2)
            .any(|pair| pair[0].validator_id >= pair[1].validator_id)
        || Some(committee.quorum) != FastPayRecoveryCommitteeV1::expected_quorum(n)
    {
        return Err("invalid FastPay committee or quorum".into());
    }
    let max_candidates = postfiat_types::fastpay_max_trim_candidates(n)
        .ok_or("too_many_trim_candidates: committee candidate cap overflow")?;
    if responses.len() > max_candidates {
        return Err(format!(
            "too_many_trim_candidates: received {} candidates, max {} for {}-member committee",
            responses.len(),
            max_candidates,
            n
        ));
    }
    let width = 2 * committee.scheme()?.signature_len();
    let mut candidates = responses;
    candidates.retain_mut(|entry| {
        let (id, sig) = fields(entry);
        if sig.len() != width
            || !sig.bytes().all(|b| b.is_ascii_hexdigit())
            || committee
                .validators
                .binary_search_by(|v| v.validator_id.as_str().cmp(id))
                .is_err()
        {
            return false;
        }
        signature_mut(entry).make_ascii_lowercase();
        true
    });
    // UTF-8 str order is byte order. Only a verified candidate occupies its ID.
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

fn vote_verifies(
    scheme: SignatureScheme,
    public: &str,
    sig: &str,
    context: &[u8],
    message: &[u8],
) -> bool {
    if sig.len() != 2 * scheme.signature_len() {
        return false;
    }
    let (Ok(public), Ok(sig)) = (hex_to_bytes(public), hex_to_bytes(sig)) else {
        return false;
    };
    signature::verify(scheme, &public, context, message, &sig).is_ok()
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
    let scheme = committee.scheme()?;
    if compact && scheme != ACTIVE {
        return Err("expected a root-profile FastPay recovery committee".into());
    }
    let domain = committee.certificate_domain();
    match &mut operation {
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
            if certificate.domain() != &domain
                || certificate.recovery().committee_epoch != committee.committee_epoch
                || certificate.recovery().owner_key_epoch.is_some() != (scheme == ACTIVE)
            {
                return Err("reveal does not match the order committee".into());
            }
            match certificate {
                FastPayCertificateV1::Transfer(cert) => {
                    let bytes = owned_transfer_v3_signing_bytes(&cert.order);
                    cert.votes = select_quorum(
                        committee,
                        std::mem::take(&mut cert.votes),
                        |v| (&v.validator_id, &v.signature_hex),
                        |v| &mut v.signature_hex,
                        |v, pk| {
                            vote_verifies(
                                scheme,
                                pk,
                                &v.signature_hex,
                                OWNED_TRANSFER_CONTEXT_V3,
                                &bytes,
                            )
                        },
                    )?;
                }
                FastPayCertificateV1::Unwrap(cert) => {
                    let bytes = owned_unwrap_v3_signing_bytes(&cert.order);
                    cert.votes = select_quorum(
                        committee,
                        std::mem::take(&mut cert.votes),
                        |v| (&v.validator_id, &v.signature_hex),
                        |v| &mut v.signature_hex,
                        |v, pk| {
                            vote_verifies(
                                scheme,
                                pk,
                                &v.signature_hex,
                                OWNED_UNWRAP_CONTEXT_V3,
                                &bytes,
                            )
                        },
                    )?;
                }
            }
        }
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
            let order = &request.signed_order;
            if order.recovery().owner_key_epoch.is_some() != (scheme == ACTIVE)
                || order.domain().chain_id != domain.chain_id
                || order.domain().genesis_hash != domain.genesis_hash
                || order.domain().protocol_version != domain.protocol_version
            {
                return Err("cancel does not match the committee chain".into());
            }
            // A wallet may straddle activation. Never combine signatures
            // over the two different reservations to reach quorum.
            let mut candidates = std::mem::take(&mut request.cancel_attestations);
            let limit = postfiat_types::fastpay_max_trim_candidates(committee.validators.len())
                .ok_or("too_many_trim_candidates: committee candidate cap overflow")?;
            if candidates.len() > limit {
                return Err("too_many_trim_candidates: cancellation candidate cap exceeded".into());
            }
            candidates.retain(|a| {
                a.domain == domain
                    && a.committee_epoch == committee.committee_epoch
                    && a.lock_id == order.recovery().lock_id
                    && a.inputs == order.inputs()
                    && a.validate_signing_shape().is_ok()
                    && a.signature_hex.len() == 2 * scheme.signature_len()
            });
            let select =
                |votes: Vec<FastPayCancelAttestationV1>,
                 verify: fn(&FastPayCancelAttestationV1, &str) -> bool| {
                    select_quorum(
                        committee,
                        votes,
                        |a| (&a.validator_id, &a.signature_hex),
                        |a| &mut a.signature_hex,
                        |a, pk| a.validate_shape().is_ok() && verify(a, pk),
                    )
                };
            request.cancel_attestations = select(
                candidates.clone(),
                postfiat_execution::verify_fastpay_cancel_reservation,
            )
            .or_else(|_| select(candidates, verify_fastpay_cancel_attestation_v1))?;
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

#[cfg(test)]
mod quorum_tests {
    use super::*;
    use postfiat_crypto_provider::bytes_to_hex;
    use postfiat_types::*;

    fn signed(
        scheme: SignatureScheme,
        n: usize,
        inputs: usize,
    ) -> (FastPayRecoveryCommitteeV1, OwnedTransferCertificateV3) {
        let keys = (0..n)
            .map(|i| signature::keygen_from_seed(scheme, &[i as u8; 32]).unwrap())
            .collect::<Vec<_>>();
        let cm = FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
            "test".into(),
            "ab".repeat(48),
            1,
            1,
            1,
            10,
            keys.iter()
                .enumerate()
                .map(|(i, k)| (format!("{i:03}"), bytes_to_hex(&k.public_key)))
                .collect(),
            scheme,
        )
        .unwrap();
        let owner = signature::keygen_from_seed(scheme, &[200; 32]).unwrap();
        let owner_pubkey_hex = bytes_to_hex(&owner.public_key);
        let mut order = OwnedTransferOrderV3 {
            domain: cm.certificate_domain(),
            recovery: FastPayOrderRecoveryV1 {
                owner_key_epoch: (scheme == ACTIVE).then_some(1),
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: 1,
                lock_id: String::new(),
                valid_from_height: 1,
                expires_at_height: 3,
                recovery_closes_at_height: 5,
            },
            inputs: (0..inputs)
                .map(|i| OwnedObjectRef {
                    id: format!("{i:096x}"),
                    version: 1,
                })
                .collect(),
            outputs: vec![
                OwnedOutputSpec {
                    owner_pubkey_hex: owner_pubkey_hex.clone(),
                    value: 1,
                    asset: "PFT".into()
                };
                if inputs == 64 { 8 } else { 1 }
            ],
            memos: vec![],
            fee: 1,
            nonce: 1,
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        let msg = owned_transfer_v3_signing_bytes(&order);
        let sign = |k: &[u8]| {
            bytes_to_hex(&signature::sign(scheme, k, OWNED_TRANSFER_CONTEXT_V3, &msg).unwrap())
        };
        let votes = keys
            .iter()
            .enumerate()
            .map(|(i, k)| OwnedTransferVote {
                validator_id: format!("{i:03}"),
                signature_hex: sign(&k.private_key),
            })
            .collect();
        (
            cm,
            OwnedTransferCertificateV3 {
                order,
                owner_pubkey_hex,
                owner_signature_hex: sign(&owner.private_key),
                votes,
            },
        )
    }
    fn filing(
        cm: &FastPayRecoveryCommitteeV1,
        c: &OwnedTransferCertificateV3,
        compact: bool,
    ) -> Result<FastLanePrimaryTransactionV1, String> {
        build_fastpay_recovery_filing_in_form(
            cm,
            FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Transfer(c.clone()),
            },
            compact,
        )
    }
    #[test]
    fn cancellation_requires_a_quorum_on_one_reservation() {
        let scheme = SignatureScheme::MlDsa65;
        let (committee, cert) = signed(scheme, 4, 1);
        let order = FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
            order: cert.order,
            owner_pubkey_hex: cert.owner_pubkey_hex,
            owner_signature_hex: cert.owner_signature_hex,
        });
        let build = |exclusive: usize| {
            let mut votes = vec![];
            for (i, member) in committee.validators.iter().enumerate() {
                let key = signature::keygen_from_seed(scheme, &[i as u8; 32]).unwrap();
                let mut vote = FastPayCancelAttestationV1 {
                    schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                    domain: committee.certificate_domain(),
                    committee_epoch: committee.committee_epoch,
                    lock_id: order.recovery().lock_id.clone(),
                    inputs: order.inputs().to_vec(),
                    validator_id: member.validator_id.clone(),
                    signature_hex: String::new(),
                };
                if i < exclusive {
                    vote.lock_id = postfiat_execution::fastpay_cancel_reservation_id(&vote.lock_id);
                }
                vote.signature_hex = bytes_to_hex(
                    &signature::sign(
                        scheme,
                        &key.private_key,
                        FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                        &vote.signing_bytes().unwrap(),
                    )
                    .unwrap(),
                );
                vote.lock_id.clone_from(&order.recovery().lock_id);
                votes.push(vote);
            }
            build_fastpay_recovery_filing_in_form(
                &committee,
                FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                    request: FastPayRecoveryDecisionRequestV1 {
                        schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                        submitted_at_height: 7,
                        signed_order: order.clone(),
                        cancel_attestations: votes,
                    },
                },
                false,
            )
        };
        assert!(build(1).is_ok());
        assert!(build(2).is_err());
        assert!(build(3).is_ok());
    }

    #[test]
    fn forged_first_and_candidate_cap() {
        for scheme in [SignatureScheme::MlDsa65, ACTIVE] {
            let (cm, mut cert) = signed(scheme, 6, 1);
            let expected = cert.votes[..5].to_vec();
            let first = cert.votes[0].clone();
            cert.votes[0].signature_hex.make_ascii_uppercase();
            for (id, sig) in [
                ("000", "00".repeat(scheme.signature_len())),
                ("001", "00".into()),
                ("002", "zz".repeat(scheme.signature_len())),
                ("unknown", first.signature_hex.clone()),
                ("003", first.signature_hex.clone()),
                ("004", cert.votes[4].signature_hex.clone()),
            ] {
                cert.votes.push(OwnedTransferVote {
                    validator_id: id.into(),
                    signature_hex: sig,
                });
            }
            assert_eq!(cert.votes.len(), 12);
            for compact in [false, true] {
                if scheme != ACTIVE && compact {
                    assert!(filing(&cm, &cert, true).is_err());
                    continue;
                }
                let tx = filing(&cm, &cert, compact).unwrap();
                cert.votes.reverse();
                assert_eq!(filing(&cm, &cert, compact).unwrap(), tx);
                let expanded = tx.expanded().unwrap();
                let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                    certificate: FastPayCertificateV1::Transfer(c),
                } = &expanded.operation
                else {
                    panic!()
                };
                assert_eq!(c.votes, expected);
            }
            cert.votes.push(first);
            let err = select_quorum(
                &cm,
                cert.votes,
                |_| panic!("inspected candidate"),
                |_| panic!("normalized candidate"),
                |_, _| panic!("verified candidate"),
            )
            .unwrap_err();
            assert_eq!(
                err,
                "too_many_trim_candidates: received 13 candidates, max 12 for 6-member committee"
            );
        }
    }

    #[test]
    fn compact_64_inputs_trim_from_25() {
        let (cm, cert) = signed(ACTIVE, 25, 64);
        let tx = filing(&cm, &cert, true).unwrap();
        assert!(tx.canonical_bytes().unwrap().len() < 131072);
        let expanded = tx.expanded().unwrap();
        let FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } = &expanded.operation
        else {
            panic!()
        };
        assert_eq!(certificate.vote_count(), 17);
    }
}
