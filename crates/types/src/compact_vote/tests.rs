use super::*;
use crate::{
    ConsensusV2BlockRef, ConsensusV2Domain, ConsensusV2Phase, ConsensusV2Round,
    ConsensusV2Signature, ConsensusV2Vote, CONSENSUS_V2_DOMAIN_SCHEMA, CONSENSUS_V2_VOTE_SCHEMA,
};
use sha2::{Digest, Sha256};

const ML_DSA_65: SignatureScheme = SignatureScheme::MlDsa65;
const ML_DSA_87: SignatureScheme = SignatureScheme::MlDsa87;

fn signature(scheme: SignatureScheme, seed: u8) -> Vec<u8> {
    (0..scheme.signature_len())
        .map(|index| seed.wrapping_add(index as u8))
        .collect()
}

fn vote_set(
    kind: CompactVoteSetKind,
    n: u16,
    positions: &[u16],
    scheme: SignatureScheme,
) -> CompactVoteSet {
    CompactVoteSet {
        kind,
        committee_root: [0x11; COMPACT_VOTE_COMMITTEE_ROOT_BYTES],
        committee_size: n,
        votes: positions
            .iter()
            .map(|&position| CompactVote {
                signer_position: position,
                scheme,
                signature: signature(scheme, position as u8),
            })
            .collect(),
    }
}

fn all(n: u16, scheme: SignatureScheme) -> CompactVoteSet {
    vote_set(
        CompactVoteSetKind::Precommit,
        n,
        &(0..n).collect::<Vec<_>>(),
        scheme,
    )
}

#[test]
fn vote_sets_round_trip_through_bytes_and_base64() {
    for scheme in [ML_DSA_65, ML_DSA_87] {
        for n in [1u16, 6, 16, 25] {
            let set = all(n, scheme);
            let bytes = set.encode().expect("encode");
            assert_eq!(bytes.len(), set.encoded_len());
            assert_eq!(CompactVoteSet::decode(&bytes).expect("decode"), set);
            assert_eq!(
                CompactVoteSet::decode(&bytes).unwrap().encode().unwrap(),
                bytes
            );
            let text = set.to_base64().expect("base64");
            assert_eq!(
                CompactVoteSet::from_base64(&text).expect("from base64"),
                set
            );
        }
    }
    let quorum = vote_set(
        CompactVoteSetKind::BlockCertificate,
        6,
        &[0, 2, 3, 4, 5],
        ML_DSA_65,
    );
    assert_eq!(
        CompactVoteSet::decode(&quorum.encode().unwrap()).unwrap(),
        quorum
    );
    let proposal = vote_set(CompactVoteSetKind::ProposalSignature, 25, &[24], ML_DSA_87);
    assert_eq!(
        CompactVoteSet::decode(&proposal.encode().unwrap()).unwrap(),
        proposal
    );
}

#[test]
fn scheme_and_kind_tags_are_the_spec_table() {
    assert_eq!(compact_scheme_tag(ML_DSA_65), 0x01);
    assert_eq!(compact_scheme_tag(ML_DSA_87), 0x02);
    assert_eq!(compact_scheme_tag(SignatureScheme::SlhDsaSha2_256s), 0x03);
    assert_eq!(compact_scheme_tag(SignatureScheme::SlhDsaShake256s), 0x04);
    for scheme in SignatureScheme::ALL {
        assert_eq!(
            compact_scheme_from_tag(compact_scheme_tag(scheme)),
            Some(scheme)
        );
    }
    assert_eq!(compact_scheme_from_tag(0x00), None);
    assert!((0x05..=0xff).all(|tag| compact_scheme_from_tag(tag).is_none()));
    let kinds = [
        CompactVoteSetKind::BlockCertificate,
        CompactVoteSetKind::Prepare,
        CompactVoteSetKind::Precommit,
        CompactVoteSetKind::TimeoutCertificate,
        CompactVoteSetKind::ProposalSignature,
    ];
    for (index, kind) in kinds.into_iter().enumerate() {
        assert_eq!(kind.tag(), index as u8 + 1);
        assert_eq!(CompactVoteSetKind::from_tag(kind.tag()), Some(kind));
    }
    assert_eq!(CompactVoteSetKind::from_tag(0x00), None);
    assert_eq!(CompactVoteSetKind::from_tag(0x06), None);
}

/// Fixes the bytes: a change to the layout changes this digest.
#[test]
fn golden_vote_set_bytes() {
    let set = vote_set(CompactVoteSetKind::Prepare, 4, &[0, 1, 3], ML_DSA_65);
    let bytes = set.encode().unwrap();
    let header = format!("01{}{}", "02", "11".repeat(48)) + "0004" + "0003";
    assert_eq!(hex(&bytes[..COMPACT_VOTE_SET_HEADER_BYTES]), header);
    // First record: position 0, tag ML-DSA-65, length 3,309 (0x0ced).
    assert_eq!(hex(&bytes[54..59]), "0000010ced");
    // Third record starts after two records of 5 + 3,309 bytes.
    let third = 54 + 2 * (5 + 3309);
    assert_eq!(hex(&bytes[third..third + 5]), "0003010ced");
    assert_eq!(bytes.len(), compact_vote_set_len(3, 3309));
    assert_eq!(bytes.len(), 9_996);
    assert_eq!(
        hex(&Sha256::digest(&bytes)),
        "6bedc3097f24d74989d1f10c8d8f9422954c6c6de1ebaf5b68a1aacdfea1c26d"
    );
}

#[test]
fn wrong_lengths_are_refused() {
    let bytes = all(6, ML_DSA_65).encode().unwrap();
    assert_eq!(
        CompactVoteSet::decode(&bytes[..53]),
        Err(CompactVoteSetError::TooShort { len: 53 })
    );
    assert_eq!(
        CompactVoteSet::decode(&bytes[..bytes.len() - 1]),
        Err(CompactVoteSetError::Truncated)
    );
    assert_eq!(
        CompactVoteSet::decode(&bytes[..54 + 3]),
        Err(CompactVoteSetError::Truncated)
    );
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(
        CompactVoteSet::decode(&longer),
        Err(CompactVoteSetError::TrailingBytes(1))
    );
    // A signature length field that is not the scheme's.
    let mut wrong = bytes.clone();
    wrong[57..59].copy_from_slice(&3308u16.to_be_bytes());
    assert_eq!(
        CompactVoteSet::decode(&wrong),
        Err(CompactVoteSetError::SignatureLength {
            scheme: ML_DSA_65,
            expected: 3309,
            found: 3308
        })
    );
    // An ML-DSA-87 tag on an ML-DSA-65-sized signature.
    let mut retagged = bytes.clone();
    retagged[56] = 0x02;
    assert!(matches!(
        CompactVoteSet::decode(&retagged),
        Err(CompactVoteSetError::SignatureLength {
            scheme: SignatureScheme::MlDsa87,
            ..
        })
    ));
    let mut short_signature = all(6, ML_DSA_65);
    short_signature.votes[2].signature.pop();
    assert!(matches!(
        short_signature.encode(),
        Err(CompactVoteSetError::SignatureLength { found: 3308, .. })
    ));
    let mut version = bytes.clone();
    version[0] = 0x02;
    assert_eq!(
        CompactVoteSet::decode(&version),
        Err(CompactVoteSetError::UnsupportedVersion(2))
    );
    let mut kind = bytes;
    kind[1] = 0x06;
    assert_eq!(
        CompactVoteSet::decode(&kind),
        Err(CompactVoteSetError::UnknownKind(6))
    );
    assert_eq!(
        CompactVoteSet::from_base64("not base64"),
        Err(CompactVoteSetError::Base64)
    );
}

#[test]
fn unknown_scheme_tags_are_refused() {
    let bytes = all(6, ML_DSA_65).encode().unwrap();
    for tag in [0x00u8, 0x05, 0xff] {
        let mut wrong = bytes.clone();
        wrong[54 + 2] = tag;
        assert_eq!(
            CompactVoteSet::decode(&wrong),
            Err(CompactVoteSetError::UnknownSchemeTag(tag))
        );
    }
}

#[test]
fn signers_outside_the_committee_are_refused() {
    let set = vote_set(CompactVoteSetKind::Prepare, 6, &[0, 6], ML_DSA_65);
    let refusal = CompactVoteSetError::SignerOutsideCommittee {
        position: 6,
        committee_size: 6,
    };
    assert_eq!(set.validate(), Err(refusal.clone()));
    let mut bytes = vote_set(CompactVoteSetKind::Prepare, 6, &[0, 5], ML_DSA_65)
        .encode()
        .unwrap();
    let second = 54 + 5 + 3309;
    bytes[second..second + 2].copy_from_slice(&6u16.to_be_bytes());
    assert_eq!(CompactVoteSet::decode(&bytes), Err(refusal));
    for size in [0u16, COMPACT_VOTE_SET_MAX_COMMITTEE + 1] {
        let mut wrong = all(1, ML_DSA_65).encode().unwrap();
        wrong[50..52].copy_from_slice(&size.to_be_bytes());
        assert_eq!(
            CompactVoteSet::decode(&wrong),
            Err(CompactVoteSetError::CommitteeSize(size))
        );
    }
    let mut too_many = all(6, ML_DSA_65).encode().unwrap();
    too_many[52..54].copy_from_slice(&7u16.to_be_bytes());
    assert_eq!(
        CompactVoteSet::decode(&too_many),
        Err(CompactVoteSetError::VoteCount {
            count: 7,
            committee_size: 6
        })
    );
    let empty = vote_set(CompactVoteSetKind::Prepare, 6, &[], ML_DSA_65);
    assert_eq!(
        empty.encode(),
        Err(CompactVoteSetError::VoteCount {
            count: 0,
            committee_size: 6
        })
    );
    let two = vote_set(CompactVoteSetKind::ProposalSignature, 6, &[1, 2], ML_DSA_65);
    assert_eq!(two.encode(), Err(CompactVoteSetError::ProposalVoteCount(2)));
}

#[test]
fn duplicate_and_unordered_signers_are_refused() {
    let duplicate = vote_set(CompactVoteSetKind::Precommit, 6, &[0, 2, 2], ML_DSA_65);
    let refusal = CompactVoteSetError::SignerNotAscending {
        position: 2,
        previous: 2,
    };
    assert_eq!(duplicate.validate(), Err(refusal.clone()));
    assert_eq!(duplicate.encode(), Err(refusal.clone()));
    let mut bytes = vote_set(CompactVoteSetKind::Precommit, 6, &[0, 2, 3], ML_DSA_65)
        .encode()
        .unwrap();
    let third = 54 + 2 * (5 + 3309);
    bytes[third..third + 2].copy_from_slice(&2u16.to_be_bytes());
    assert_eq!(CompactVoteSet::decode(&bytes), Err(refusal));
    let unordered = vote_set(CompactVoteSetKind::Precommit, 6, &[3, 1], ML_DSA_65);
    assert_eq!(
        unordered.validate(),
        Err(CompactVoteSetError::SignerNotAscending {
            position: 1,
            previous: 3
        })
    );
}

/// The sizes of the spec's Sections 2, 4.4 and 5: today's JSON votes of a
/// prepare certificate, as stored by the 6-, 16- and 25-validator chains it
/// measured, and the vote set that replaces them.
#[test]
fn certificate_sizes_match_the_spec() {
    // (validators, prepare votes member as measured, vote set bytes on
    // ML-DSA-65 and ML-DSA-87)
    let cases = [
        (6u16, 69_477usize, 19_938usize, 27_846usize),
        (16, 185_285, 53_078, 74_166),
        (25, 289_514, 82_904, 115_854),
    ];
    for (n, measured_member, compact_65, compact_87) in cases {
        let today_65 = today_prepare_votes(n, ML_DSA_65);
        // The record counts `"votes":` with the array.
        assert_eq!(today_65 + "\"votes\":".len(), measured_member, "n={n}");
        // ML-DSA-87: each vote grows by 1,318 signature and 640 key bytes, as hexadecimal.
        assert_eq!(
            today_prepare_votes(n, ML_DSA_87),
            today_65 + usize::from(n) * 2 * (1_318 + 640),
            "n={n}"
        );
        for (scheme, expected) in [(ML_DSA_65, compact_65), (ML_DSA_87, compact_87)] {
            let bytes = all(n, scheme).encode().unwrap();
            assert_eq!(bytes.len(), expected, "n={n} {}", scheme.algorithm_id());
            assert_eq!(
                bytes.len(),
                compact_vote_set_len(n.into(), scheme.signature_len())
            );
            assert_eq!(
                all(n, scheme).to_base64().unwrap().len(),
                4 * bytes.len().div_ceil(3)
            );
        }
    }
    // Section 4.4, quorum rows.
    for (q, expected_65, expected_87) in [
        (5usize, 16_624usize, 23_214usize),
        (11, 36_508, 51_006),
        (17, 56_392, 78_798),
    ] {
        assert_eq!(compact_vote_set_len(q, 3309), expected_65);
        assert_eq!(compact_vote_set_len(q, 4627), expected_87);
    }
}

/// Serialized `Vec<ConsensusV2Vote>` of a prepare certificate on the
/// measured chains: chain id `postfiat-block-byte-account-{n}`, block 3, every
/// hash 96 hexadecimal characters, validators named in text order.
fn today_prepare_votes(n: u16, scheme: SignatureScheme) -> usize {
    let domain = ConsensusV2Domain {
        schema: CONSENSUS_V2_DOMAIN_SCHEMA.to_string(),
        chain_id: format!("postfiat-block-byte-account-{n}"),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        committee_epoch: 0,
        committee_root: "b".repeat(96),
    };
    let block = ConsensusV2BlockRef {
        height: 3,
        block_id: "c".repeat(96),
        parent_block_id: "d".repeat(96),
        payload_hash: "e".repeat(96),
        state_root: "f".repeat(96),
        bridge_exit_root: None,
        pftl_uniswap_receipt_root: None,
        external_lane_export_root: None,
        time_and_late_votes_root: None,
    };
    let mut names = (0..n)
        .map(|index| format!("validator-{index}"))
        .collect::<Vec<_>>();
    names.sort();
    let votes = names
        .into_iter()
        .map(|validator| ConsensusV2Vote {
            schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
            domain: domain.clone(),
            round: ConsensusV2Round { height: 3, view: 0 },
            phase: ConsensusV2Phase::Prepare,
            block: Some(block.clone()),
            validator: validator.clone(),
            signature: ConsensusV2Signature {
                algorithm_id: scheme.algorithm_id().to_string(),
                signer: validator,
                public_key_hex: "0".repeat(2 * scheme.public_key_len()),
                signature_hex: "0".repeat(2 * scheme.signature_len()),
            },
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&votes).unwrap().len()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
