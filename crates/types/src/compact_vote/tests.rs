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

/// The bytes 0x00 to 0x2f in order, so a root written in another byte order
/// shows in the golden vector.
fn committee_root() -> [u8; COMPACT_VOTE_COMMITTEE_ROOT_BYTES] {
    std::array::from_fn(|index| index as u8)
}

fn vote_set(
    kind: CompactVoteSetKind,
    n: u16,
    positions: &[u16],
    scheme: SignatureScheme,
) -> CompactVoteSet {
    CompactVoteSet {
        kind,
        committee_root: committee_root(),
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

/// Fixes the bytes: a change to the layout changes this digest. The spec's
/// Section 4.5 writes the same vector out.
#[test]
fn golden_vote_set_bytes() {
    let set = vote_set(CompactVoteSetKind::Prepare, 4, &[0, 1, 3], ML_DSA_65);
    let bytes = set.encode().unwrap();
    let header = format!("0102{}00040003", hex(&committee_root()));
    assert_eq!(hex(&bytes[..COMPACT_VOTE_SET_HEADER_BYTES]), header);
    // The root's first and last bytes, in order.
    assert_eq!(hex(&bytes[2..6]), "00010203");
    assert_eq!(hex(&bytes[46..50]), "2c2d2e2f");
    // First record: position 0, tag ML-DSA-65, length 3,309 (0x0ced).
    assert_eq!(hex(&bytes[54..59]), "0000010ced");
    let second = 54 + 5 + 3309;
    assert_eq!(hex(&bytes[second..second + 5]), "0001010ced");
    // Third record starts after two records of 5 + 3,309 bytes.
    let third = 54 + 2 * (5 + 3309);
    assert_eq!(hex(&bytes[third..third + 5]), "0003010ced");
    assert_eq!(bytes.len(), compact_vote_set_len(3, 3309));
    assert_eq!(bytes.len(), 9_996);
    assert_eq!(
        hex(&Sha256::digest(&bytes)),
        "33413232b7051de363f088cc13035948d2b6216413fa822578914d0d6327d1ef"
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

/// The refusals of Section 4.3 that `encode` and `validate` apply to a value,
/// read here from bytes.
#[test]
fn refusals_checked_on_values_also_hold_on_bytes() {
    let mut no_votes = all(6, ML_DSA_65).encode().unwrap();
    no_votes[52..54].copy_from_slice(&0u16.to_be_bytes());
    let refusal = CompactVoteSetError::VoteCount {
        count: 0,
        committee_size: 6,
    };
    assert_eq!(CompactVoteSet::decode(&no_votes), Err(refusal.clone()));
    assert_eq!(
        CompactVoteSet::decode(&no_votes[..COMPACT_VOTE_SET_HEADER_BYTES]),
        Err(refusal)
    );
    let mut proposal = vote_set(CompactVoteSetKind::Prepare, 6, &[1, 2], ML_DSA_65)
        .encode()
        .unwrap();
    proposal[1] = CompactVoteSetKind::ProposalSignature.tag();
    assert_eq!(
        CompactVoteSet::decode(&proposal),
        Err(CompactVoteSetError::ProposalVoteCount(2))
    );
    let mut bytes = all(6, ML_DSA_65).encode().unwrap();
    let third = 54 + 2 * (5 + 3309);
    bytes[third..third + 2].copy_from_slice(&0u16.to_be_bytes());
    assert_eq!(
        CompactVoteSet::decode(&bytes),
        Err(CompactVoteSetError::SignerNotAscending {
            position: 0,
            previous: 1
        })
    );
}

/// The two SLH-DSA tags decode with their 29,792-byte length (rule B12). The
/// bytes alone do not tell the two apart; only rule B4 binds the tag.
#[test]
fn slh_dsa_tags_decode_with_their_length() {
    for (scheme, head) in [
        (SignatureScheme::SlhDsaSha2_256s, "0000037460"),
        (SignatureScheme::SlhDsaShake256s, "0000047460"),
    ] {
        assert_eq!(scheme.signature_len(), 29_792);
        let set = vote_set(CompactVoteSetKind::BlockCertificate, 4, &[0, 3], scheme);
        let bytes = set.encode().unwrap();
        assert_eq!(bytes.len(), 59_648);
        assert_eq!(hex(&bytes[54..59]), head);
        assert_eq!(CompactVoteSet::decode(&bytes).unwrap(), set);
        assert_eq!(
            CompactVoteSet::decode(&bytes).unwrap().encode().unwrap(),
            bytes
        );
    }
    let slh_sha2 = SignatureScheme::SlhDsaSha2_256s;
    let mut bytes = vote_set(CompactVoteSetKind::BlockCertificate, 4, &[0], slh_sha2)
        .encode()
        .unwrap();
    bytes[56] = compact_scheme_tag(SignatureScheme::SlhDsaShake256s);
    let swapped = CompactVoteSet::decode(&bytes).unwrap();
    assert_eq!(swapped.votes[0].scheme, SignatureScheme::SlhDsaShake256s);
}

/// A set may mix tags; rule B4 binds each to its signer's record.
#[test]
fn a_set_with_mixed_tags_round_trips() {
    let schemes = [ML_DSA_65, ML_DSA_87, SignatureScheme::SlhDsaShake256s];
    let set = CompactVoteSet {
        kind: CompactVoteSetKind::Precommit,
        committee_root: committee_root(),
        committee_size: 6,
        votes: schemes
            .into_iter()
            .zip(0u16..)
            .map(|(scheme, position)| CompactVote {
                signer_position: position,
                scheme,
                signature: signature(scheme, position as u8),
            })
            .collect(),
    };
    let bytes = set.encode().unwrap();
    assert_eq!(bytes.len(), 37_797);
    let second = 54 + 5 + 3309;
    let third = second + 5 + 4627;
    assert_eq!(hex(&bytes[54..59]), "0000010ced");
    assert_eq!(hex(&bytes[second..second + 5]), "0001021213");
    assert_eq!(hex(&bytes[third..third + 5]), "0002047460");
    assert_eq!(CompactVoteSet::decode(&bytes).unwrap(), set);
}

/// The largest committee the decoder accepts, every member voting.
#[test]
fn the_largest_committee_decodes() {
    let n = COMPACT_VOTE_SET_MAX_COMMITTEE;
    let set = all(n, ML_DSA_65);
    let bytes = set.encode().unwrap();
    assert_eq!(bytes.len(), 3_393_590);
    assert_eq!(CompactVoteSet::decode(&bytes).unwrap(), set);
    let last = bytes.len() - (5 + 3309);
    assert_eq!(hex(&bytes[last..last + 5]), "03ff010ced");
    let mut outside = bytes;
    outside[last..last + 2].copy_from_slice(&n.to_be_bytes());
    assert_eq!(
        CompactVoteSet::decode(&outside),
        Err(CompactVoteSetError::SignerOutsideCommittee {
            position: n,
            committee_size: n
        })
    );
}

/// Rule B8: the only text accepted is the one standard padded base64 gives
/// for the bytes.
#[test]
fn non_canonical_base64_is_refused() {
    let set = all(1, ML_DSA_65);
    let text = set.to_base64().unwrap();
    assert_eq!(CompactVoteSet::from_base64(&text), Ok(set));
    // 3,368 bytes leave two in the last group: one padding character, and two
    // unused bits in the character before it.
    assert!(text.ends_with('=') && !text.ends_with("=="));
    assert!(text.contains('+') || text.contains('/'));
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut trailing_bits = text.clone().into_bytes();
    let last = trailing_bits.len() - 2;
    let value = alphabet
        .iter()
        .position(|&character| character == trailing_bits[last])
        .unwrap();
    trailing_bits[last] = alphabet[value ^ 1];
    let trailing_bits = String::from_utf8(trailing_bits).unwrap();
    let mut wrapped = text.clone();
    wrapped.insert(76, '\n');
    for variant in [
        text.trim_end_matches('=').to_string(),
        trailing_bits,
        format!("{text}\n"),
        wrapped,
        text.replace('+', "-").replace('/', "_"),
    ] {
        assert_eq!(
            CompactVoteSet::from_base64(&variant),
            Err(CompactVoteSetError::Base64)
        );
    }
}

/// The prepare row of the spec's Section 2 and the sizes of its Section 4.4:
/// today's JSON votes of a prepare certificate, as stored by the 6-, 16- and
/// 25-validator chains it measured, and the vote set that replaces them.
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
    serde_json::to_vec(&prepare_votes(n, scheme)).unwrap().len()
}

fn prepare_votes(n: u16, scheme: SignatureScheme) -> Vec<ConsensusV2Vote> {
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
    names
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
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn complete_block_certificate_sizes() {
    use crate::{BlockCertificate, BlockCertificateVote};
    for scheme in [ML_DSA_65, ML_DSA_87] {
        for n in [6u16, 16, 25, 35] {
            let mut names = (0..n).map(|i| format!("validator-{i}")).collect::<Vec<_>>();
            names.sort();
            let root = hex(&committee_root());
            let votes = names
                .iter()
                .map(|name| BlockCertificateVote {
                    vote_id: "6".repeat(96),
                    validator: name.clone(),
                    accept: true,
                    algorithm_id: scheme.algorithm_id().to_owned(),
                    registry_root: root.clone(),
                    public_key_hex: String::new(),
                    signature_hex: "ab".repeat(scheme.signature_len()),
                })
                .collect::<Vec<_>>();
            let vote_bytes = serde_json::to_vec(&votes[0]).unwrap().len();
            let set = vote_set(
                CompactVoteSetKind::BlockCertificate,
                n,
                &(0..n).collect::<Vec<_>>(),
                scheme,
            );
            let certificate = BlockCertificate {
                validators: names,
                quorum: usize::from(n) * 2 / 3 + 1,
                registry_root: root,
                votes: votes.into(),
            };
            let before = serde_json::to_vec(&certificate).unwrap().len();
            let compact = BlockCertificate {
                votes: crate::CertificateVotes::Compact {
                    vote_set: set.clone(),
                },
                ..certificate
            };
            let after = serde_json::to_vec(&compact).unwrap().len();
            assert!(after < before);
            let raw = set.encode().unwrap().len();
            assert_eq!(raw, 54 + usize::from(n) * (5 + scheme.signature_len()));
            let prepare = serde_json::to_vec(&prepare_votes(n, scheme)[0])
                .unwrap()
                .len();
            eprintln!(
                "SIZE {} {n} {vote_bytes} {} {before} {after} {raw} {prepare}",
                scheme.algorithm_id(),
                5 + scheme.signature_len()
            );
        }
    }
}

/// Replay verifies roots and receipts. This separate check compares the actual
/// released snapshot bytes, including JSON field order, for the entire block log.
#[test]
#[ignore = "requires the archived legacy snapshot blocks.json"]
fn archived_block_records_reencode_byte_for_byte() {
    let path =
        std::env::var_os("POSTFIAT_ARCHIVED_BLOCK_LOG").expect("path to archived blocks.json");
    let released = std::fs::read(path).unwrap();
    let blocks: crate::BlockLog = serde_json::from_slice(&released).unwrap();
    assert_eq!(blocks.blocks.len(), 2259);
    let mut encoded = serde_json::to_vec_pretty(&blocks).unwrap();
    encoded.push(b'\n');
    assert_eq!(encoded.len(), released.len(), "archive length changed");
    assert!(encoded == released, "archive bytes changed");
    println!(
        "Matched {} bytes across {} archived records",
        encoded.len(),
        blocks.blocks.len()
    );
}

#[test]
fn genesis_compact_activation_requires_consensus_v2() {
    let mut genesis = crate::Genesis::new("compact-activation-fixture");
    assert!(!genesis
        .to_json()
        .unwrap()
        .contains("compact_vote_activation_height"));
    genesis.compact_vote_activation_height = Some(3);
    assert!(genesis.validate().is_err());
    genesis.consensus_v2_activation_height = Some(4);
    assert!(genesis.validate().is_err());
    genesis.consensus_v2_activation_height = Some(3);
    genesis.validate().unwrap();
    assert!(!genesis.compact_votes_at(2));
    assert!(genesis.compact_votes_at(3));
    genesis.compact_vote_activation_height = Some(0);
    assert!(genesis.validate().is_err());
}
