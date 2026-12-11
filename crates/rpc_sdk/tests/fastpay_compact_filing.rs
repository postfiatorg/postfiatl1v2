#![cfg(feature = "new-devnet-accounts")]
//! Compact FastPay recovery filings built with the real builder and real
//! ML-DSA-87 keys expand back to the exact bytes that were signed.

use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature};
use postfiat_execution::{
    owned_transfer_v3_signing_bytes, owned_unwrap_v3_signing_bytes,
    verify_fastpay_cancel_attestation_v1, OWNED_TRANSFER_CONTEXT_V3, OWNED_UNWRAP_CONTEXT_V3,
};
use postfiat_rpc_sdk::build_fastpay_recovery_filing;
use postfiat_rpc_sdk::root_accounts::{sign_everyday_transaction, EverydayBackup};
use postfiat_types::fastpay_compact_filing::{
    decode_compact_fastpay_filing, encode_compact_fastpay_filing,
};
use postfiat_types::root_accounts::{everyday_context, EVERYDAY};
use postfiat_types::*;

const OWNER_EPOCH: u64 = 2;

struct Strings {
    label: &'static str,
    chain_id: String,
    asset: String,
    id_len: Option<usize>,
}

fn members(n: usize, id_len: Option<usize>) -> Vec<(String, signature::SignatureKeyPair)> {
    (0..n)
        .map(|i| {
            let id = match id_len {
                Some(len) => format!("{}{i}", "v".repeat(len - 1)),
                None => format!("member-{i:03}"),
            };
            (
                id,
                signature::keygen_from_seed(EVERYDAY, &[i as u8 + 1; 32]).unwrap(),
            )
        })
        .collect()
}

fn committee(
    strings: &Strings,
    members: &[(String, signature::SignatureKeyPair)],
) -> FastPayRecoveryCommitteeV1 {
    FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
        strings.chain_id.clone(),
        "ab".repeat(48),
        1,
        1,
        1,
        50,
        members
            .iter()
            .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
            .collect(),
        EVERYDAY,
    )
    .unwrap()
}

fn memos() -> Vec<PaymentMemo> {
    vec![
        PaymentMemo {
            memo_type: "aa".repeat(32),
            memo_format: "bb".repeat(32),
            memo_data: "cc".repeat(64)
        };
        4
    ]
}

fn recovery(committee: &FastPayRecoveryCommitteeV1) -> FastPayOrderRecoveryV1 {
    FastPayOrderRecoveryV1 {
        owner_key_epoch: Some(OWNER_EPOCH),
        schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
        committee_epoch: committee.committee_epoch,
        lock_id: String::new(),
        valid_from_height: 4,
        expires_at_height: 6,
        recovery_closes_at_height: 9,
    }
}

fn inputs(k: usize) -> Vec<OwnedObjectRef> {
    (0..k)
        .map(|i| OwnedObjectRef {
            id: format!("{i:096x}"),
            version: 1,
        })
        .collect()
}

/// Signed order plus its owner/vote signing bytes and context.
fn signed_order(
    key: &EverydayBackup,
    committee: &FastPayRecoveryCommitteeV1,
    strings: &Strings,
    k: usize,
    unwrap: bool,
) -> (FastPaySignedOrderV1, Vec<u8>, &'static [u8]) {
    let domain = committee.certificate_domain();
    if unwrap {
        let mut order = OwnedUnwrapOrderV3 {
            domain,
            recovery: recovery(committee),
            inputs: inputs(k),
            to_address: "rUnwrapDestination".into(),
            amount: k as u64,
            asset: strings.asset.clone(),
            fee: 0,
            nonce: 31,
            memos: memos(),
        };
        order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
        let signed: SignedOwnedUnwrapOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(
                key,
                OWNER_EPOCH,
                "fastpay-unwrap",
                &serde_json::to_vec(&order).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let bytes = owned_unwrap_v3_signing_bytes(&signed.order);
        (
            FastPaySignedOrderV1::Unwrap(signed),
            bytes,
            OWNED_UNWRAP_CONTEXT_V3,
        )
    } else {
        let recipients: Vec<_> = (0..8)
            .map(|i| {
                bytes_to_hex(
                    &signature::keygen_from_seed(EVERYDAY, &[200 + i as u8; 32])
                        .unwrap()
                        .public_key,
                )
            })
            .collect();
        let mut outputs: Vec<_> = recipients
            .iter()
            .map(|public| OwnedOutputSpec {
                owner_pubkey_hex: public.clone(),
                asset: strings.asset.clone(),
                value: 1,
            })
            .collect();
        outputs.last_mut().unwrap().value = k as u64;
        let mut order = OwnedTransferOrderV3 {
            domain,
            recovery: recovery(committee),
            inputs: inputs(k),
            outputs,
            fee: 0,
            nonce: 29,
            memos: memos(),
        };
        order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
        let signed: SignedOwnedTransferOrderV3 = serde_json::from_slice(
            &sign_everyday_transaction(
                key,
                OWNER_EPOCH,
                "fastpay-transfer",
                &serde_json::to_vec(&order).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let bytes = owned_transfer_v3_signing_bytes(&signed.order);
        (
            FastPaySignedOrderV1::Transfer(signed),
            bytes,
            OWNED_TRANSFER_CONTEXT_V3,
        )
    }
}

fn owner_parts(order: &FastPaySignedOrderV1) -> (&str, &str) {
    match order {
        FastPaySignedOrderV1::Transfer(s) => (&s.owner_pubkey_hex, &s.owner_signature_hex),
        FastPaySignedOrderV1::Unwrap(s) => (&s.owner_pubkey_hex, &s.owner_signature_hex),
    }
}

fn order_signing_bytes(order: &FastPaySignedOrderV1) -> Vec<u8> {
    match order {
        FastPaySignedOrderV1::Transfer(s) => owned_transfer_v3_signing_bytes(&s.order),
        FastPaySignedOrderV1::Unwrap(s) => owned_unwrap_v3_signing_bytes(&s.order),
    }
}

fn verify_owner(order: &FastPaySignedOrderV1, context: &[u8]) {
    let (public, sig) = owner_parts(order);
    let mut full = everyday_context(OWNER_EPOCH);
    full.extend_from_slice(context);
    // The everyday device signs the order bytes under its epoch context.
    let message = order_signing_bytes(order);
    let ok = signature::verify(
        EVERYDAY,
        &hex_to_bytes(public).unwrap(),
        &everyday_context(OWNER_EPOCH),
        &message,
        &hex_to_bytes(sig).unwrap(),
    )
    .is_ok()
        || signature::verify(
            EVERYDAY,
            &hex_to_bytes(public).unwrap(),
            &full,
            &message,
            &hex_to_bytes(sig).unwrap(),
        )
        .is_ok();
    assert!(ok, "owner signature verifies");
}

/// Compacts, expands and compares; returns (tag 6/7 bytes, compact bytes).
fn round_trip(
    filing: &FastLanePrimaryTransactionV1,
    committee: &FastPayRecoveryCommitteeV1,
    context: &[u8],
) -> (Option<usize>, usize) {
    let compact = encode_compact_fastpay_filing(filing).expect("compact");
    let expanded = decode_compact_fastpay_filing(&compact).expect("expand");
    assert_eq!(&expanded, filing);
    let original_bytes = filing.canonical_bytes().ok();
    assert_eq!(
        expanded.canonical_bytes().ok(),
        original_bytes,
        "tag 6/7 canonical bytes"
    );
    assert_eq!(encode_compact_fastpay_filing(&expanded).unwrap(), compact);
    let key_of = |id: &str| {
        committee
            .validators
            .iter()
            .find(|v| v.validator_id == id)
            .unwrap()
            .public_key_hex
            .clone()
    };
    match (&filing.operation, &expanded.operation) {
        (
            FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate: a },
            FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate: b },
        ) => {
            assert_eq!(a.canonical_bytes().unwrap(), b.canonical_bytes().unwrap());
            let (signed, votes): (FastPaySignedOrderV1, Vec<(String, String)>) = match b {
                FastPayCertificateV1::Transfer(c) => (
                    FastPaySignedOrderV1::Transfer(SignedOwnedTransferOrderV3 {
                        order: c.order.clone(),
                        owner_pubkey_hex: c.owner_pubkey_hex.clone(),
                        owner_signature_hex: c.owner_signature_hex.clone(),
                    }),
                    c.votes
                        .iter()
                        .map(|v| (v.validator_id.clone(), v.signature_hex.clone()))
                        .collect(),
                ),
                FastPayCertificateV1::Unwrap(c) => (
                    FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                        order: c.order.clone(),
                        owner_pubkey_hex: c.owner_pubkey_hex.clone(),
                        owner_signature_hex: c.owner_signature_hex.clone(),
                    }),
                    c.votes
                        .iter()
                        .map(|v| (v.validator_id.clone(), v.signature_hex.clone()))
                        .collect(),
                ),
            };
            verify_owner(&signed, context);
            let message = order_signing_bytes(&signed);
            for (id, sig) in votes {
                signature::verify(
                    EVERYDAY,
                    &hex_to_bytes(&key_of(&id)).unwrap(),
                    context,
                    &message,
                    &hex_to_bytes(&sig).unwrap(),
                )
                .expect("vote verifies after expansion");
            }
        }
        (
            FastLanePrimaryOperationV1::FastPayRecoveryDecision { request: a },
            FastLanePrimaryOperationV1::FastPayRecoveryDecision { request: b },
        ) => {
            assert_eq!(a.canonical_bytes().unwrap(), b.canonical_bytes().unwrap());
            assert_eq!(
                order_signing_bytes(&a.signed_order),
                order_signing_bytes(&b.signed_order)
            );
            verify_owner(&b.signed_order, context);
            for (x, y) in a.cancel_attestations.iter().zip(&b.cancel_attestations) {
                assert_eq!(x.signing_bytes().unwrap(), y.signing_bytes().unwrap());
                assert!(verify_fastpay_cancel_attestation_v1(
                    y,
                    &key_of(&y.validator_id)
                ));
            }
        }
        _ => panic!("operation changed"),
    }
    (original_bytes.map(|b| b.len()), compact.len())
}

#[test]
fn compact_filing_round_trips_real_builder_filings() {
    let fixture = Strings {
        label: "fixture",
        chain_id: "root-fastpay-test".into(),
        asset: "PFT".into(),
        id_len: None,
    };
    let long = Strings {
        label: "long",
        chain_id: "c".repeat(128),
        asset: "a".repeat(96),
        id_len: Some(255),
    };
    let key = EverydayBackup::generate().unwrap();
    let mut filings = 0;
    for strings in [&fixture, &long] {
        for n in [1usize, 4, 7] {
            let members = members(n, strings.id_len);
            let committee = committee(strings, &members);
            for k in [1usize, 16, 64] {
                for unwrap in [false, true] {
                    let (signed, message, context) =
                        signed_order(&key, &committee, strings, k, unwrap);
                    // Every member answers; the builder keeps a verified quorum.
                    let votes: Vec<(String, String)> = members
                        .iter()
                        .rev()
                        .map(|(id, kp)| {
                            (
                                id.clone(),
                                bytes_to_hex(
                                    &signature::sign(EVERYDAY, &kp.private_key, context, &message)
                                        .unwrap(),
                                ),
                            )
                        })
                        .collect();
                    let certificate = match signed.clone() {
                        FastPaySignedOrderV1::Transfer(s) => {
                            FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                                order: s.order,
                                owner_pubkey_hex: s.owner_pubkey_hex,
                                owner_signature_hex: s.owner_signature_hex,
                                votes: votes
                                    .iter()
                                    .map(|(validator_id, signature_hex)| OwnedTransferVote {
                                        validator_id: validator_id.clone(),
                                        signature_hex: signature_hex.clone(),
                                    })
                                    .collect(),
                            })
                        }
                        FastPaySignedOrderV1::Unwrap(s) => {
                            FastPayCertificateV1::Unwrap(OwnedUnwrapCertificateV3 {
                                order: s.order,
                                owner_pubkey_hex: s.owner_pubkey_hex,
                                owner_signature_hex: s.owner_signature_hex,
                                votes: votes
                                    .iter()
                                    .map(|(validator_id, signature_hex)| OwnedUnwrapVote {
                                        validator_id: validator_id.clone(),
                                        signature_hex: signature_hex.clone(),
                                    })
                                    .collect(),
                            })
                        }
                    };
                    let reveal = build_fastpay_recovery_filing(
                        &committee,
                        FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate },
                    );
                    let reveal = reveal.unwrap_or_else(|e| panic!("reveal n={n} k={k}: {e}"));
                    assert!(matches!(
                        reveal.operation,
                        FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
                    ));
                    let reveal = reveal.expanded().unwrap().into_owned();
                    let (old_reveal, compact_reveal) = round_trip(&reveal, &committee, context);
                    let attestations: Vec<_> = members
                        .iter()
                        .rev()
                        .map(|(id, kp)| {
                            let mut a = FastPayCancelAttestationV1 {
                                schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
                                domain: committee.certificate_domain(),
                                committee_epoch: committee.committee_epoch,
                                lock_id: signed.recovery().lock_id.clone(),
                                inputs: signed.inputs().to_vec(),
                                validator_id: id.clone(),
                                signature_hex: String::new(),
                            };
                            a.signature_hex = bytes_to_hex(
                                &signature::sign(
                                    EVERYDAY,
                                    &kp.private_key,
                                    FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
                                    &a.signing_bytes().unwrap(),
                                )
                                .unwrap(),
                            );
                            a
                        })
                        .collect();
                    let request = FastPayRecoveryDecisionRequestV1 {
                        schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                        submitted_at_height: 9,
                        signed_order: signed.clone(),
                        cancel_attestations: attestations.clone(),
                    };
                    // The builder now emits the compact form, which fits at every n and k here.
                    let cancel = build_fastpay_recovery_filing(
                        &committee,
                        FastLanePrimaryOperationV1::FastPayRecoveryDecision { request },
                    )
                    .unwrap_or_else(|e| panic!("cancel n={n} k={k}: {e}"));
                    assert!(matches!(
                        cancel.operation,
                        FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. }
                    ));
                    let cancel = cancel.expanded().unwrap().into_owned();
                    let (old_cancel, compact_cancel) = round_trip(&cancel, &committee, context);
                    filings += 2;
                    println!(
                        "[{}] {} n={n} q={} k={k} reveal tag6={:?} compact={compact_reveal} cancel tag7={:?} compact={compact_cancel}",
                        strings.label,
                        if unwrap { "unwrap" } else { "transfer" },
                        committee.quorum,
                        old_reveal,
                        old_cancel,
                    );
                }
            }
        }
    }
    println!("compact real-key filings round-tripped: {filings}");
}

/// P9: recovery with a quorum of votes. A certificate with all 25 votes, 64
/// inputs and 8 recipient keys has no compact form under the filing limit;
/// the builder keeps the first quorum (17) in committee order and the filing
/// fits and expands to a certificate whose signatures verify.
#[test]
fn untrimmed_ceiling_certificate_is_filed_with_a_quorum_of_votes() {
    let strings = Strings {
        label: "ceiling",
        chain_id: "root-fastpay-test".into(),
        asset: "PFT".into(),
        id_len: None,
    };
    let members = members(FASTPAY_COMPACT_COMMITTEE_CAP, None);
    let committee = committee(&strings, &members);
    assert_eq!(committee.quorum, 17);
    let key = EverydayBackup::generate().unwrap();
    let (signed, message, context) = signed_order(&key, &committee, &strings, 64, false);
    let FastPaySignedOrderV1::Transfer(s) = signed else {
        unreachable!()
    };
    assert_eq!(s.order.outputs.len(), 8);
    // All 25 votes, in committee order.
    let votes = members
        .iter()
        .map(|(id, kp)| OwnedTransferVote {
            validator_id: id.clone(),
            signature_hex: bytes_to_hex(
                &signature::sign(EVERYDAY, &kp.private_key, context, &message).unwrap(),
            ),
        })
        .collect();
    let untrimmed = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
            certificate: FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
                order: s.order,
                owner_pubkey_hex: s.owner_pubkey_hex,
                owner_signature_hex: s.owner_signature_hex,
                votes,
            }),
        },
    };
    // Above the filing byte limit in either form.
    assert!(untrimmed.compacted().is_err());
    assert!(untrimmed.canonical_bytes().is_err());
    let filing = build_fastpay_recovery_filing(&committee, untrimmed.operation).unwrap();
    assert!(filing.canonical_bytes().unwrap().len() <= FASTSWAP_MAX_INTENT_BYTES);
    let expanded = filing.expanded().unwrap().into_owned();
    let FastLanePrimaryOperationV1::FastPayRecoveryReveal {
        certificate: FastPayCertificateV1::Transfer(cert),
    } = &expanded.operation
    else {
        unreachable!()
    };
    let first_quorum: Vec<_> = committee.validators[..17]
        .iter()
        .map(|v| v.validator_id.clone())
        .collect();
    let voters: Vec<_> = cert.votes.iter().map(|v| v.validator_id.clone()).collect();
    assert_eq!(voters, first_quorum);
    round_trip(&expanded, &committee, context);
}

#[test]
fn recovery_filing_and_confirmation_gate_compact_vs_legacy_form() {
    use postfiat_rpc_sdk::{
        build_fastpay_recovery_confirmation_in_form, build_fastpay_recovery_filing_in_form,
    };
    let strings = Strings {
        label: "form-gating",
        chain_id: "root-fastpay-test".into(),
        asset: "PFT".into(),
        id_len: None,
    };
    let members = members(FASTPAY_LAUNCH_COMMITTEE_CAP, None);
    let committee = committee(&strings, &members);
    let key = EverydayBackup::generate().unwrap();
    let (signed, message, context) = signed_order(&key, &committee, &strings, 2, false);
    let FastPaySignedOrderV1::Transfer(s) = signed.clone() else {
        unreachable!()
    };
    let votes = members
        .iter()
        .map(|(id, kp)| OwnedTransferVote {
            validator_id: id.clone(),
            signature_hex: bytes_to_hex(
                &signature::sign(EVERYDAY, &kp.private_key, context, &message).unwrap(),
            ),
        })
        .collect();
    let reveal_op = FastLanePrimaryOperationV1::FastPayRecoveryReveal {
        certificate: FastPayCertificateV1::Transfer(OwnedTransferCertificateV3 {
            order: s.order,
            owner_pubkey_hex: s.owner_pubkey_hex,
            owner_signature_hex: s.owner_signature_hex,
            votes,
        }),
    };

    // Pre-activation (compact = false) emits legacy tag 6; post-activation (compact = true) emits tag 9.
    let legacy_reveal =
        build_fastpay_recovery_filing_in_form(&committee, reveal_op.clone(), false).unwrap();
    assert!(matches!(
        legacy_reveal.operation,
        FastLanePrimaryOperationV1::FastPayRecoveryReveal { .. }
    ));
    assert!(legacy_reveal
        .check_fastpay_filing_form(true, FastPayProfileRules::LEGACY)
        .is_ok());
    assert!(legacy_reveal
        .check_fastpay_filing_form(true, FastPayProfileRules::COMPACT)
        .is_err());

    let compact_reveal =
        build_fastpay_recovery_filing_in_form(&committee, reveal_op, true).unwrap();
    assert!(matches!(
        compact_reveal.operation,
        FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal { .. }
    ));
    assert!(compact_reveal
        .check_fastpay_filing_form(true, FastPayProfileRules::COMPACT)
        .is_ok());
    assert!(compact_reveal
        .check_fastpay_filing_form(true, FastPayProfileRules::LEGACY)
        .is_err());

    // Witness-free confirmation decision: legacy tag 7 pre-activation, compact tag 10 post-activation.
    let confirm_op = FastLanePrimaryOperationV1::FastPayRecoveryDecision {
        request: FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 9,
            signed_order: signed.clone(),
            cancel_attestations: Vec::new(),
        },
    };
    let legacy_confirm =
        build_fastpay_recovery_confirmation_in_form(confirm_op.clone(), false).unwrap();
    assert!(matches!(
        legacy_confirm.operation,
        FastLanePrimaryOperationV1::FastPayRecoveryDecision { .. }
    ));
    assert!(legacy_confirm
        .check_fastpay_filing_form(true, FastPayProfileRules::LEGACY)
        .is_ok());
    assert!(legacy_confirm
        .check_fastpay_filing_form(true, FastPayProfileRules::COMPACT)
        .is_err());

    let compact_confirm =
        build_fastpay_recovery_confirmation_in_form(confirm_op.clone(), true).unwrap();
    assert!(matches!(
        compact_confirm.operation,
        FastLanePrimaryOperationV1::FastPayCompactRecoveryDecision { .. }
    ));
    assert!(compact_confirm
        .check_fastpay_filing_form(true, FastPayProfileRules::COMPACT)
        .is_ok());
    assert!(compact_confirm
        .check_fastpay_filing_form(true, FastPayProfileRules::LEGACY)
        .is_err());
    assert_eq!(
        compact_confirm.expanded().unwrap().into_owned(),
        legacy_confirm
    );

    // Witness-free confirmation builder must reject decisions carrying cancel attestations.
    let mut bad_confirm = FastPayRecoveryDecisionRequestV1 {
        schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
        submitted_at_height: 9,
        signed_order: signed,
        cancel_attestations: vec![FastPayCancelAttestationV1 {
            schema: FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.into(),
            domain: committee.certificate_domain(),
            committee_epoch: committee.committee_epoch,
            lock_id: "00".repeat(48),
            inputs: Vec::new(),
            validator_id: members[0].0.clone(),
            signature_hex: "00".repeat(32),
        }],
    };
    assert!(build_fastpay_recovery_confirmation_in_form(
        FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: bad_confirm.clone(),
        },
        true,
    )
    .is_err());
    // Witnessed cancel builder must reject empty cancel attestations.
    bad_confirm.cancel_attestations.clear();
    assert!(build_fastpay_recovery_filing_in_form(
        &committee,
        FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: bad_confirm,
        },
        true,
    )
    .is_err());
}
