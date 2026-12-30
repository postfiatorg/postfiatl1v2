//! Comprehensive tests for Cobalt v2 STEP 7B:
//! - BLK-3 exact payload (307 bytes), block ID, and precommit vote vectors
//! - Appendix A `cobalt.state` (tag 67 / 0x43) exact SBK1 leaf vector & round-trip
//! - BLK-6 start naming, parts, restart, 1,024-block expiry, completion, approval & Block C
//! - COB-21 (2) real BLS12-381 start-share quorum gate & postfiat-testnet-1 all-6 rule
//! - COB-21 (3) 1,000 member-occurrence cap across all subsets of all coin keys
//! - COB-14 / COB-20 CHECK open-slot window (<= 9 slots) & 3,674,755-byte limit
//! - BLK-8 3-block handover (H, H + 1, H + 2) & COB-17 (4) signature-kind retirement

use std::collections::BTreeMap;

use postfiat_crypto_provider::{
    bytes_to_hex,
    cobalt_coin::{derive_public_share, CoinSecretShare},
    hash_bytes, hex_to_bytes, sha3_256_bytes, sha3_384_bytes, signature, SignatureKeyPair,
    SignatureScheme::MlDsa87,
};
use postfiat_types::root_accounts::ChainHash;

use super::blocks::{BlockReplayState, CobaltBlock, FastPayPhase, StartBlock};
use super::handover::*;
use super::slots::{
    GenesisConfig, RuleCatalog, SlotsEngine, CHECK_INTERVAL_MS as STEP, MAX_FUTURE_SLOTS,
};
use super::start_state::*;
use super::tests::{chain, frame, six, subset, uniform, view};
use super::wire::*;

const NOON: u64 = 12 * 60 * 60 * 1_000;
const W: u64 = 120_000;
const D: u64 = 900_000;

fn sbk1_hash(tag: u8, parts: &[&[u8]]) -> [u8; 48] {
    let mut input = vec![tag];
    for p in parts {
        input.extend_from_slice(p);
    }
    sha3_384_bytes(&input)
}

fn sbk1_leaf(key: &[u8], value: &[u8]) -> [u8; 48] {
    let p = sbk1_hash(3, &[key]);
    let v = sbk1_hash(2, &[value]);
    sbk1_hash(0, &[&p, &v])
}

fn sign_governance_with_alg(
    chain: &Chain,
    height: u64,
    next_nonce: u64,
    unsigned_json: &str,
    running: &[GovernanceMember],
    signers: &[(usize, &SignatureKeyPair)],
    hash_alg: GovernanceHashAlgorithm,
) -> ProfileApproval {
    let batch_digest = hash_alg.digest(unsigned_json.as_bytes());
    let mut signatures = Vec::new();
    for &(pos, kp) in signers {
        let msg = governance_approval_signing_bytes(
            &chain.genesis_hash,
            next_nonce,
            height,
            &batch_digest,
            &running[pos].ledger_name,
        )
        .unwrap();
        let sig =
            signature::sign(MlDsa87, &kp.private_key, VALIDATOR_GOVERNANCE_CONTEXT, &msg).unwrap();
        signatures.push(GovernanceSignature {
            position: pos as u16,
            signature: sig,
        });
    }
    ProfileApproval {
        nonce: next_nonce,
        inclusion_height: height,
        signatures,
    }
}

fn sign_governance(
    chain: &Chain,
    height: u64,
    next_nonce: u64,
    unsigned_json: &str,
    running: &[GovernanceMember],
    signers: &[(usize, &SignatureKeyPair)],
) -> ProfileApproval {
    sign_governance_with_alg(
        chain,
        height,
        next_nonce,
        unsigned_json,
        running,
        signers,
        GovernanceHashAlgorithm::Sha3_384,
    )
}

struct MockFastPayHandover {
    epochs: BTreeMap<u64, (u64, CommitteeInfo)>,
    next: Option<NextCommitteeInfo>,
    closing_height: Option<u64>,
    handover_height: Option<u64>,
}

impl FastPayHandover for MockFastPayHandover {
    fn epoch_and_committee_at(&self, height: u64) -> Option<(u64, CommitteeInfo)> {
        self.epochs
            .range(..=height)
            .next_back()
            .map(|(_, v)| v.clone())
    }

    fn next_committee(&self) -> Option<NextCommitteeInfo> {
        self.next.clone()
    }

    fn is_closing_height(&self, height: u64) -> bool {
        self.closing_height == Some(height)
    }

    fn is_handover_height(&self, height: u64) -> bool {
        self.handover_height == Some(height)
    }
}

fn scalar(n: u8) -> CoinSecretShare {
    let mut bytes = [0u8; 32];
    bytes[31] = n;
    CoinSecretShare::from_bytes(&bytes).unwrap()
}

fn real_start_content(c: &Chain) -> (StartContent, Vec<(CoinSecretShare, CoinSecretShare)>) {
    let ids = &six().ids;
    let common = subset(ids, 1, 5);
    let mut validators = Vec::new();
    for (i, &owner) in ids.iter().enumerate() {
        let mut v = TrustView::new(c.clone(), owner, 4, 1, vec![common.clone()]).unwrap();
        v.first_slot = 1;
        validators.push(StartValidator {
            cobalt_public_key: six().public[i],
            public_key_for_blocks: six().public[(i + 1) % 6],
            bridge_public_key: [i as u8 + 1; 64],
            ledger_name: format!("v{}", i + 1),
            first_view: v.sign(&six().keys[i]).unwrap(),
        });
    }
    validators.sort_by_key(StartValidator::validator_id);

    // Two real BLS12-381 threshold coin keys with degree t = 1 polynomials:
    // f_k(x) = a_k + b_k * x
    let mut polys = Vec::new();
    let mut coin_keys = Vec::new();
    for (idx, (a, b)) in [(11u8, 3u8), (23u8, 5u8)].into_iter().enumerate() {
        let c0 = scalar(a);
        let c1 = scalar(b);
        let pk = CoinKey::new(c0.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
        let p1 = CoinKey::coefficient(c1.public_key().unwrap()).unwrap();
        coin_keys.push(StartCoinKey {
            dealer: ids[idx],
            public_key: pk.clone(),
            subsets: vec![StartCoinSubset {
                subset: common.clone(),
                commitment: vec![pk, p1],
            }],
        });
        polys.push((c0, c1));
    }
    // Sort coin keys by rising public key bytes (and keep polys aligned).
    let mut paired: Vec<_> = coin_keys.into_iter().zip(polys).collect();
    paired.sort_by(|(k1, _), (k2, _)| k1.public_key.as_bytes().cmp(k2.public_key.as_bytes()));
    let (coin_keys, polys): (Vec<_>, Vec<_>) = paired.into_iter().unzip();

    (
        StartContent {
            chain: c.clone(),
            validators,
            coin_keys,
            w_ms: W,
            d_ms: D,
        },
        polys,
    )
}

fn small_linear_share(a: u8, b: u8, place: u16) -> CoinSecretShare {
    let val = u16::from(a) + place * u16::from(b);
    let mut bytes = [0u8; 32];
    bytes[30..32].copy_from_slice(&val.to_be_bytes());
    CoinSecretShare::from_bytes(&bytes).unwrap()
}

#[test]
fn blk3_exact_height_11_payload_block_id_and_precommit_vote_vectors() {
    // Exact test vectors from docs/specs/block-rules-v1.md (PR #951):
    // chain "demo", genesis_hash = 48 * 0x00, protocol_version = 2, height = 11,
    // epoch = 1, committee_root = 48 * 0x11, parent = 48 * 0x22, state_root = 48 * 0x44,
    // time_and_late_votes_root = 48 * 0x55, X = 165_000, Z = 0.
    let demo_chain = Chain::new("demo", [0u8; 48], 2).unwrap();
    let other_txs = heartbeat_other_transactions_root_sha3_384(&demo_chain, 11);

    let payload = Blk3PayloadInputs {
        next_committee_root: Digest([0x11; 48]),
        fastpay_running: true,
        cobalt_running: false,
        fastpay_start_result: 0,
        x_ms: 165_000,
        z_ms: 0,
        ready_root: empty_ready_list_root(),
        end_root: empty_end_list_root(),
        certificate_contents_root: empty_certificate_contents_root(),
        cobalt_digest: Digest([0u8; 48]),
        other_transactions_root: other_txs,
    };

    let expected_payload_bytes = hex_to_bytes(concat!(
        "111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111",
        "010000000000000002848800000000000000001d05c58a6156820faf8dd1c4cfb7291cfba42c7b8d6228298ee34e7051",
        "2ee388d0b3ac73d77a35ca007584cb11e06c03452f1f4adf65c451ceea37f465082405e7321029c87c9c87cf68bc41cc",
        "9b9fd413ec6ba7a04df11b7f4f1dd9ad869b465dc502d0684718574cbb33ae7e361299b3547bf6bdfc9cb8b88daa5c40",
        "a3e9b2a10f1f83796dc53ed6a25e50b3e6f2550000000000000000000000000000000000000000000000000000000000",
        "00000000000000000000000000000000000000fcf5370d9ef5e66ad39a4e2a4ce6257492ae70f8efbd181172280c03d9",
        "5f51ff2a9e8c4b422bf62ad803987edf68450b"
    ))
    .unwrap();
    assert_eq!(
        payload.encode_bytes().as_slice(),
        expected_payload_bytes.as_slice()
    );

    let payload_hash = payload.payload_hash();
    assert_eq!(
        bytes_to_hex(&payload_hash.0),
        "6a4a220e5610206c8f11d50ee485fa86f5a33f3f9492abc3933c612ce5c1a7bfede7367da94ccddf5c091e8924dfe9d7"
    );

    let header = Blk3Header {
        domain: Blk3SigningDomain {
            chain_id: "demo".into(),
            genesis_hash: [0u8; 48],
            protocol_version: 2,
            committee_epoch: 1,
            committee_root: Digest([0x11; 48]),
        },
        height: 11,
        parent_block_id: Digest([0x22; 48]),
        payload_hash,
        state_root: Digest([0x44; 48]),
        bridge_exit_root: None,
        pftl_uniswap_receipt_root: None,
        external_lane_export_root: None,
        time_and_late_votes_root: Some(Digest([0x55; 48])),
    };
    let header_bytes = header.canonical_bytes();
    assert_eq!(header_bytes.len(), 837);

    let block_id = header.fastpay_block_id();
    assert_eq!(
        bytes_to_hex(&block_id.0),
        "d43f476eeaa28d0c4e0ad606aa763917dc68074b3a1e5392b5326864363b200c59c7dde6228762a08d92f38c99e24f6f"
    );

    // Member "a" former ID & synthetic 0x09 Cobalt ID vectors from BLK-3.
    let member_a_id = sha3_256_bytes(b"a");
    assert_eq!(
        bytes_to_hex(&member_a_id),
        "80084bf2fba02475726feb2cab2d8215eab14bc6bdd8bfb2c8151257032ecd8b"
    );
    assert_eq!(
        bytes_to_hex(&sha3_256_bytes(&[0x09u8; 2_592])),
        "85b7cdb65f4904b0ea76b80cf57c4fef73fb9bc0a62e47ed98b89e7497022c12"
    );

    let vote_bytes = Blk3Vote::signing_bytes(
        &header,
        block_id,
        0,
        Blk3VotePhase::Precommit,
        &member_a_id,
        ML_DSA_87_SCHEME_TAG,
    );
    assert_eq!(vote_bytes.len(), 1_161);
    assert_eq!(
        bytes_to_hex(&sha3_384_bytes(&vote_bytes)),
        "65f7a03dba1f77dce95754fbea81e890ee6b1cfc7634987d553414eded1357672f2423353e6d9ec309c8977c24d4ff53"
    );
}

#[test]
fn cobalt_state_row_67_matches_exact_sbk1_vector_and_round_trips_both_forms() {
    // Exact tag 67 (0x43) vector from docs/specs/chain-state-v1.md Appendix A.
    let state = CobaltState {
        next: Some(Digest([0xff; 48])),
        ..CobaltState::default()
    };
    let rows = state.to_sbk1_rows();
    assert_eq!(rows.len(), 1);
    let (key, val) = rows.iter().next().unwrap();
    assert_eq!(key.as_slice(), &[0x43]);
    assert_eq!(
        std::str::from_utf8(val).unwrap(),
        r#"{"named":null,"parts":[],"complete":[],"next":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff","deferred":null,"active":null}"#
    );
    assert_eq!(
        bytes_to_hex(&sbk1_leaf(key, val)),
        "68ed458af2a61b872e35145a1c408b7ca9a265ef9f2f95471e264d0527115334821ef0a8cfa3dde4ae5e44c90e177a7f"
    );
    assert_eq!(CobaltState::from_sbk1_rows(&rows).unwrap(), state);

    // Empty state omits both labelled JSON and SBK1 rows.
    let empty = CobaltState::default();
    assert_eq!(empty.to_labelled_json(), None);
    assert!(empty.to_sbk1_rows().is_empty());
    assert_eq!(
        CobaltState::from_sbk1_rows(&BTreeMap::new()).unwrap(),
        empty
    );

    // State with ONLY completed content omits the unsuffixed [0x43] SBK1 record
    // while keeping its [0x43 || digest_hex(96)] row!
    let mut complete_only = CobaltState::default();
    let sample_bytes = b"raw-start-bytes".to_vec();
    let d = Digest(
        hash_bytes(START_CONTENT_TAG, &sample_bytes)
            .try_into()
            .unwrap(),
    );
    complete_only.complete.insert(d, sample_bytes);
    let sbk1 = complete_only.to_sbk1_rows();
    assert!(!sbk1.contains_key(&vec![COBALT_STATE_TAG]));
    assert_eq!(sbk1.len(), 1);
    let expected_key = [vec![0x43], bytes_to_hex(&d.0).into_bytes()].concat();
    assert!(sbk1.contains_key(&expected_key));
    assert_eq!(CobaltState::from_sbk1_rows(&sbk1).unwrap(), complete_only);
    let labelled = complete_only.to_labelled_json().unwrap();
    assert_eq!(
        CobaltState::from_labelled_json(&labelled).unwrap(),
        complete_only
    );

    // Tampered complete row (digest key does not match bytes) MUST be rejected by
    // BOTH SBK1 and labelled JSON recovery!
    let mut bad_complete_sbk1 = sbk1.clone();
    bad_complete_sbk1.insert(expected_key, br#""deadbeef""#.to_vec());
    assert_eq!(
        CobaltState::from_sbk1_rows(&bad_complete_sbk1),
        Err(StartLedgerError::ContentDigestMismatch)
    );
    let mut bad_complete_state = CobaltState::default();
    bad_complete_state
        .complete
        .insert(Digest([0xab; 48]), b"tampered".to_vec());
    let bad_complete_json = bad_complete_state.to_labelled_json().unwrap();
    assert_eq!(
        CobaltState::from_labelled_json(&bad_complete_json),
        Err(StartLedgerError::ContentDigestMismatch)
    );

    // Reject unknown field, non-canonical JSON, and orphan chunk row.
    let mut bad_rows = rows.clone();
    bad_rows.insert(
        vec![0x43],
        br#"{"named":null,"parts":[],"complete":[],"next":null,"deferred":null,"active":null,"extra":1}"#
            .to_vec(),
    );
    assert!(CobaltState::from_sbk1_rows(&bad_rows).is_err());

    let mut orphan = BTreeMap::new();
    let orphan_key = [
        vec![0x43],
        bytes_to_hex(&[0x11; 32]).into_bytes(),
        bytes_to_hex(&[0x22; 48]).into_bytes(),
        b"0000".to_vec(),
    ]
    .concat();
    orphan.insert(orphan_key, br#""aabb""#.to_vec());
    assert!(CobaltState::from_sbk1_rows(&orphan).is_err());
}

#[test]
fn blk6_naming_parts_restart_expiry_completion_approval_and_block_c_installation() {
    let c = chain();
    let (content, _) = real_start_content(&c);
    let raw = content.encode().unwrap();
    let digest = content.digest();
    let payer_a = [0xaa; 32];
    let payer_b = [0xbb; 32];

    // Build running committee in rising former-ID order matching content's names,
    // block keys and bridge keys.
    let mut running_pairs: Vec<(GovernanceMember, &SignatureKeyPair)> = (0..6)
        .map(|i| {
            let m = GovernanceMember::new(
                format!("v{}", i + 1),
                six().public[(i + 1) % 6],
                [i as u8 + 1; 64],
            );
            (m, &six().keys[(i + 1) % 6])
        })
        .collect();
    running_pairs.sort_by_key(|(m, _)| m.former_id);
    let running: Vec<GovernanceMember> = running_pairs.iter().map(|(m, _)| m.clone()).collect();
    let signers_5: Vec<(usize, &SignatureKeyPair)> = running_pairs
        .iter()
        .enumerate()
        .take(5)
        .map(|(idx, (_, kp))| (idx, *kp))
        .collect();
    let signers_4 = &signers_5[..4];

    let mut state = CobaltState::default();

    // Name decision refused before FastPay starts or with only 4/6 signatures.
    let dec_a = CobaltNameDecision {
        digest,
        payer: payer_a,
    };
    let name_batch_id = cobalt_name_batch_id(&c, &dec_a);
    let name_unsigned = cobalt_name_unsigned_batch_json(&dec_a, name_batch_id);
    let bad_quorum_batch = CobaltNameBatch {
        decision: dec_a.clone(),
        batch_id: name_batch_id,
        profile_approval: sign_governance(&c, 100, 1, &name_unsigned, &running, signers_4),
    };
    assert_eq!(
        state.apply_name_decision(
            &c,
            100,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &bad_quorum_batch,
            &running,
            false,
        ),
        Err(StartLedgerError::FastPayNotRunning)
    );
    assert_eq!(
        state.apply_name_decision(
            &c,
            100,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &bad_quorum_batch,
            &running,
            true,
        ),
        Err(StartLedgerError::InsufficientSignatures)
    );

    // Valid naming at height 100 with 5/6 signatures.
    let name_batch_1 = CobaltNameBatch {
        decision: dec_a.clone(),
        batch_id: name_batch_id,
        profile_approval: sign_governance(&c, 100, 1, &name_unsigned, &running, &signers_5),
    };
    state
        .apply_name_decision(
            &c,
            100,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &name_batch_1,
            &running,
            true,
        )
        .unwrap();
    assert_eq!(
        state.named,
        Some(CobaltNaming {
            digest,
            payer: payer_a,
            progress_height: 100,
            maximum: 0,
        })
    );

    // Part refused in naming block itself (height 100) and from wrong payer.
    let part0 = StartPart {
        digest,
        index: 0,
        count: 2,
        chunk: vec![0x11; START_PART_CHUNK_BYTES],
    };
    let b64 = part0.encode_base64().unwrap();
    assert_eq!(StartPart::decode_base64(&b64).unwrap(), part0);
    assert_eq!(
        state.apply_start_part(100, payer_a, part0.clone(), true),
        Err(StartLedgerError::PartInNamingBlock)
    );
    assert_eq!(
        state.apply_start_part(101, payer_b, part0.clone(), true),
        Err(StartLedgerError::WrongPayer)
    );

    // Accept part 0 at height 101; advances maximum to 1 and progress_height to 101.
    assert!(!state
        .apply_start_part(101, payer_a, part0.clone(), true)
        .unwrap());
    assert_eq!(state.named.as_ref().unwrap().maximum, 1);
    assert_eq!(state.named.as_ref().unwrap().progress_height, 101);
    assert_eq!(state.parts[&(payer_a, digest)].first_height, 101);

    // Verify SBK1 chunk key encoding and round-trip while staged.
    let staged_sbk1 = state.to_sbk1_rows();
    let expected_chunk_key = [
        vec![0x43],
        bytes_to_hex(&payer_a).into_bytes(),
        bytes_to_hex(&digest.0).into_bytes(),
        b"0000".to_vec(),
    ]
    .concat();
    assert!(staged_sbk1.contains_key(&expected_chunk_key));
    assert_eq!(CobaltState::from_sbk1_rows(&staged_sbk1).unwrap(), state);

    // Failed restart (count = 1, bad digest) leaves existing staged sequence intact!
    let bad_restart = StartPart {
        digest,
        index: 0,
        count: 1,
        chunk: b"wrong bytes".to_vec(),
    };
    assert_eq!(
        state.apply_start_part(105, payer_a, bad_restart, true),
        Err(StartLedgerError::ContentDigestMismatch)
    );
    assert_eq!(state.parts[&(payer_a, digest)].count, 2);
    assert_eq!(state.parts[&(payer_a, digest)].chunks.len(), 1);
    assert_eq!(state.named.as_ref().unwrap().progress_height, 101);

    // Valid restart (index = 0, count = 3) keeps first_height = 101, does NOT reduce
    // maximum (still 1) and does NOT advance progress_height (still 101)!
    let restart_p0 = StartPart {
        digest,
        index: 0,
        count: 3,
        chunk: vec![0x22; START_PART_CHUNK_BYTES],
    };
    assert!(!state
        .apply_start_part(150, payer_a, restart_p0, true)
        .unwrap());
    assert_eq!(state.parts[&(payer_a, digest)].first_height, 101);
    assert_eq!(state.parts[&(payer_a, digest)].count, 3);
    assert_eq!(state.named.as_ref().unwrap().maximum, 1);
    assert_eq!(state.named.as_ref().unwrap().progress_height, 101);

    // Part 1 increases maximum to 2 -> advances progress_height to 200!
    let p1 = StartPart {
        digest,
        index: 1,
        count: 3,
        chunk: vec![0x33; START_PART_CHUNK_BYTES],
    };
    assert!(!state.apply_start_part(200, payer_a, p1, true).unwrap());
    assert_eq!(state.named.as_ref().unwrap().maximum, 2);
    assert_eq!(state.named.as_ref().unwrap().progress_height, 200);

    // Expiry: at 200 + 1_023 = 1_223 not expired yet; at 200 + 1_024 = 1_224 discards naming & chunks.
    assert!(!state.expire_upload_before_block(1_223));
    assert!(state.named.is_some());
    assert!(state.expire_upload_before_block(1_224));
    assert!(state.named.is_none());
    assert!(state.parts.is_empty());

    // Newer naming replaces payer immediately and discards any staged chunks.
    let dec_b = CobaltNameDecision {
        digest,
        payer: payer_b,
    };
    let name_b_id = cobalt_name_batch_id(&c, &dec_b);
    let name_b_unsigned = cobalt_name_unsigned_batch_json(&dec_b, name_b_id);
    let name_b_batch = CobaltNameBatch {
        decision: dec_b.clone(),
        batch_id: name_b_id,
        profile_approval: sign_governance(&c, 1_230, 2, &name_b_unsigned, &running, &signers_5),
    };
    state
        .apply_name_decision(
            &c,
            1_230,
            1,
            GovernanceHashAlgorithm::Sha3_384,
            &name_b_batch,
            &running,
            true,
        )
        .unwrap();

    // Upload real StartContent in parts (with raw < 393_216 bytes, 1 part completes it).
    assert!(raw.len() <= START_PART_CHUNK_BYTES);
    let complete_part = StartPart {
        digest,
        index: 0,
        count: 1,
        chunk: raw.clone(),
    };
    assert!(state
        .apply_start_part(1_231, payer_b, complete_part, true)
        .unwrap());
    assert!(state.named.is_none());
    assert!(state.parts.is_empty());
    assert_eq!(state.complete.get(&digest), Some(&raw));

    // Refuses re-naming an already-completed digest.
    let rename_batch = CobaltNameBatch {
        decision: dec_b,
        batch_id: name_b_id,
        profile_approval: sign_governance(&c, 1_232, 3, &name_b_unsigned, &running, &signers_5),
    };
    assert_eq!(
        state.apply_name_decision(
            &c,
            1_232,
            2,
            GovernanceHashAlgorithm::Sha3_384,
            &rename_batch,
            &running,
            true,
        ),
        Err(StartLedgerError::AlreadyCompleted)
    );

    // Approve cobalt_start at height 1_235 targeting Next committee.
    let start_batch_id = cobalt_start_batch_id(&c, digest);
    let start_unsigned = cobalt_start_unsigned_batch_json(digest, start_batch_id);
    let start_batch = CobaltStartBatch {
        digest,
        batch_id: start_batch_id,
        profile_approval: sign_governance(&c, 1_235, 3, &start_unsigned, &running, &signers_5),
    };
    // Mismatched bridge key in target committee must be rejected (COB-21 (3)).
    let mut bad_target = running.clone();
    bad_target[0].bridge_key[0] ^= 0xff;
    assert_eq!(
        state.apply_start_decision(
            &c,
            1_235,
            NOON,
            2,
            GovernanceHashAlgorithm::Sha3_384,
            &start_batch,
            &running,
            &bad_target,
            CommitteeTarget::Next,
            true,
            &check_cobalt_coin_key,
        ),
        Err(StartLedgerError::CommitteeMismatch)
    );

    let approval_out = state
        .apply_start_decision(
            &c,
            1_235,
            NOON,
            2,
            GovernanceHashAlgorithm::Sha3_384,
            &start_batch,
            &running,
            &running,
            CommitteeTarget::Next,
            true,
            &check_cobalt_coin_key,
        )
        .unwrap();
    assert_eq!(state.next, Some(digest));
    assert_eq!(approval_out.former_to_cobalt.len(), 6);

    // Committee change discards digest (COB-21 (4)), requiring a fresh start decision.
    assert!(state.discard_start_approval(CommitteeTarget::Next));
    assert_eq!(state.next, None);

    // Re-approve for Next at height 1_236.
    let start_batch_2 = CobaltStartBatch {
        digest,
        batch_id: start_batch_id,
        profile_approval: sign_governance(&c, 1_236, 4, &start_unsigned, &running, &signers_5),
    };
    state
        .apply_start_decision(
            &c,
            1_236,
            NOON,
            3,
            GovernanceHashAlgorithm::Sha3_384,
            &start_batch_2,
            &running,
            &running,
            CommitteeTarget::Next,
            true,
            &check_cobalt_coin_key,
        )
        .unwrap();

    // Handover at Block C (height 1_240, X_C = NOON + 7_500):
    // First verify advance_handover is atomic on error (x_ms < W leaves state.next intact!).
    assert_eq!(
        state.advance_handover(1_240, W - 1),
        Err(StartLedgerError::InvalidTime)
    );
    assert_eq!(state.next, Some(digest));
    assert!(state.active.is_none());

    // Z = floor((X_C - W) / 15_000) * 15_000 = NOON - W
    // first_time = first multiple of 15_000 strictly after X_C = NOON + 15_000.
    let x_c = NOON + 7_500;
    let HandoverStartOutcome::StartedCobalt(installed) =
        state.advance_handover(1_240, x_c).unwrap()
    else {
        panic!("expected Block C start");
    };
    assert_eq!(installed.height(), 1_240);
    assert_eq!(installed.z_ms(), NOON - W);
    assert_eq!(installed.first_time(), NOON + STEP);
    assert_eq!(installed.start_digest(), digest);
    assert!(state.named.is_none());
    assert!(state.parts.is_empty());
    assert!(state.complete.is_empty());
    assert!(state.next.is_none());
    assert!(state.deferred.is_none());
    let active = state.active.as_ref().unwrap();
    assert_eq!(active.start_height, 1_240);
    assert_eq!(active.first_time, NOON + STEP);
    assert_eq!(active.z_ms, NOON - W);
    assert_eq!(active.last_slot, 0);
    assert_eq!(active.predecessor, None);
    assert!(active.switches.is_empty());
    assert!(active.settings.is_empty());
    assert_eq!(active.coins.len(), 2);
    assert_eq!(active.validators.len(), 6);

    // Round-trip the full active cobalt.state through BOTH labelled JSON and SBK1 rows!
    let active_labelled = state.to_labelled_json().unwrap();
    assert_eq!(
        CobaltState::from_labelled_json(&active_labelled).unwrap(),
        state
    );
    let active_sbk1 = state.to_sbk1_rows();
    assert_eq!(CobaltState::from_sbk1_rows(&active_sbk1).unwrap(), state);

    // Fill Block C's ID before executing C + 1, then apply a post-C block!
    let block_c_id = Digest([0x77; 48]);
    state.set_block_c_predecessor(block_c_id).unwrap();
    assert_eq!(state.active.as_ref().unwrap().predecessor, Some(block_c_id));
    assert_eq!(
        state.set_block_c_predecessor(block_c_id),
        Err(StartLedgerError::PredecessorAlreadySet)
    );

    // Carry over FPAY-4 quotes from former IDs to Cobalt IDs, leaving unrelated entries intact.
    let mut quotes = BTreeMap::new();
    let unrelated = [0xee; 32];
    quotes.insert(unrelated, 999);
    for (idx, &(former, _)) in installed.former_to_cobalt().iter().enumerate() {
        quotes.insert(former, 100 + idx as u64);
    }
    carry_over_fpay4_quotes(&mut quotes, installed.former_to_cobalt());
    assert_eq!(quotes.get(&unrelated), Some(&999));
    for (idx, &(former, cobalt)) in installed.former_to_cobalt().iter().enumerate() {
        assert!(!quotes.contains_key(&former));
        assert_eq!(quotes.get(&cobalt.0), Some(&(100 + idx as u64)));
    }
}

#[test]
fn cob21_start_share_verification_enforces_2t_plus_1_and_all_six_on_testnet() {
    let testnet = chain(); // "postfiat-testnet-1"
    assert!(require_all_start_shares(&testnet));
    let other_chain = Chain::new("demo-chain", [0x11; 48], 2).unwrap();
    assert!(!require_all_start_shares(&other_chain));

    let (content, _) = real_start_content(&testnet);
    let build_shares_for = |target_chain: &Chain, target_content: &StartContent| {
        let coeffs: Vec<(u8, u8)> = target_content
            .coin_keys
            .iter()
            .map(|k| {
                if *k.public_key.as_bytes() == scalar(11).public_key().unwrap() {
                    (11, 3)
                } else {
                    (23, 5)
                }
            })
            .collect();

        let mut all_frames = Vec::new();
        let mut five_frames = Vec::new();
        let mut two_frames = Vec::new();
        for (k_idx, key) in target_content.coin_keys.iter().enumerate() {
            let (a, b) = coeffs[k_idx];
            let sharing = &key.subsets[0];
            let subset_digest = sharing.subset.digest(target_chain);
            let tag = start_coin_tag(target_chain, &key.public_key);
            let commit_points: Vec<[u8; 96]> =
                sharing.commitment.iter().map(|p| *p.as_bytes()).collect();
            for (pos, member_id) in sharing.subset.members().iter().enumerate() {
                let place = (pos + 1) as u16;
                let secret = small_linear_share(a, b, place);
                assert_eq!(
                    secret.public_key().unwrap(),
                    derive_public_share(&commit_points, place).unwrap()
                );
                let share = secret.sign_tag(&tag.0).unwrap();
                let signer_idx = six().ids.iter().position(|id| id == member_id).unwrap();
                let msg = Message {
                    chain: target_chain.clone(),
                    sender: six().ids[signer_idx],
                    slot: 0,
                    body: MessageBody::Share {
                        tag,
                        public_key: key.public_key.clone(),
                        subset_digest,
                        place,
                        share,
                    },
                };
                let msg_frame = msg.encode(Some(&six().keys[signer_idx])).unwrap();
                all_frames.push(msg_frame.clone());
                if pos < 5 {
                    five_frames.push(msg_frame.clone());
                }
                if pos < 2 {
                    two_frames.push(msg_frame);
                }
            }
        }
        (all_frames, five_frames, two_frames, coeffs)
    };

    let (all_frames, five_frames, two_frames, coeffs) = build_shares_for(&testnet, &content);
    let (other_content, _) = real_start_content(&other_chain);
    let (_, other_five_frames, other_two_frames, _) =
        build_shares_for(&other_chain, &other_content);

    // With t = 1, 2t + 1 = 3:
    // - On a non-testnet chain, 2 shares fails and 5 shares passes (2t + 1 rule).
    assert!(matches!(
        verify_start_shares(&other_content, &other_two_frames),
        Err(StartShareError::InsufficientShares { .. })
    ));
    assert!(verify_start_shares(&other_content, &other_five_frames).is_ok());

    // - On postfiat-testnet-1, all-6 rule is derived automatically from chain_id:
    //   2 shares and 5 shares BOTH fail!
    assert!(matches!(
        verify_start_shares(&content, &two_frames),
        Err(StartShareError::InsufficientShares { .. })
    ));
    assert!(matches!(
        verify_start_shares(&content, &five_frames),
        Err(StartShareError::InsufficientShares { .. })
    ));
    // - Forging the 6th share signed with dealer's Cobalt key instead of holder's key fails!
    let mut forged = five_frames.clone();
    for (k_idx, key) in content.coin_keys.iter().enumerate() {
        let (a, b) = coeffs[k_idx];
        let sharing = &key.subsets[0];
        let subset_digest = sharing.subset.digest(&testnet);
        let tag = start_coin_tag(&testnet, &key.public_key);
        let secret = small_linear_share(a, b, 6);
        let share = secret.sign_tag(&tag.0).unwrap();
        // Wrong Cobalt signer (signer 0 trying to sign place 6).
        let bad_frame = frame(
            0,
            0,
            MessageBody::Share {
                tag,
                public_key: key.public_key.clone(),
                subset_digest,
                place: 6,
                share,
            },
        );
        forged.push(bad_frame);
    }
    assert!(matches!(
        verify_start_shares(&content, &forged),
        Err(StartShareError::InsufficientShares { .. })
    ));
    // - All 6 genuine shares pass postfiat-testnet-1!
    let summary = verify_start_shares(&content, &all_frames).unwrap();
    assert_eq!(summary.verified_counts.len(), 2);
    assert!(summary.verified_counts.values().all(|&n| n == 6));

    // - On postfiat-testnet-1, a non-all-6 subset layout (e.g. 5-member subset) is rejected
    //   by BOTH verify_start_shares AND apply_start_decision (COB-21 (7))!
    let mut bad_layout = content.clone();
    let five_sub = subset(&six().ids[..5], 1, 4);
    for key in &mut bad_layout.coin_keys {
        key.subsets[0].subset = five_sub.clone();
    }
    assert_eq!(
        verify_start_shares(&bad_layout, &all_frames),
        Err(StartShareError::InvalidContent(Error::InvalidGenesis))
    );
    // Also rebuild valid signed views covering the 5-member subset and prove
    // apply_start_decision itself rejects the non-all-6 testnet layout!
    for v in &mut bad_layout.validators {
        let signer_idx = six()
            .ids
            .iter()
            .position(|id| *id == v.validator_id())
            .unwrap();
        let mut tv = TrustView::new(
            testnet.clone(),
            v.validator_id(),
            4,
            1,
            vec![five_sub.clone()],
        )
        .unwrap();
        tv.first_slot = 1;
        v.first_view = tv.sign(&six().keys[signer_idx]).unwrap();
    }
    let bad_layout_raw = bad_layout.encode().unwrap();
    let bad_layout_digest = bad_layout.digest();
    let mut running_pairs: Vec<(GovernanceMember, &SignatureKeyPair)> = (0..6)
        .map(|i| {
            let m = GovernanceMember::new(
                format!("v{}", i + 1),
                six().public[(i + 1) % 6],
                [i as u8 + 1; 64],
            );
            (m, &six().keys[(i + 1) % 6])
        })
        .collect();
    running_pairs.sort_by_key(|(m, _)| m.former_id);
    let running: Vec<GovernanceMember> = running_pairs.iter().map(|(m, _)| m.clone()).collect();
    let signers_5: Vec<(usize, &SignatureKeyPair)> = running_pairs
        .iter()
        .enumerate()
        .take(5)
        .map(|(idx, (_, kp))| (idx, *kp))
        .collect();
    let mut bad_state = CobaltState::default();
    bad_state.complete.insert(bad_layout_digest, bad_layout_raw);
    let bad_start_bid = cobalt_start_batch_id(&testnet, bad_layout_digest);
    let bad_start_unsigned = cobalt_start_unsigned_batch_json(bad_layout_digest, bad_start_bid);
    let bad_start_batch = CobaltStartBatch {
        digest: bad_layout_digest,
        batch_id: bad_start_bid,
        profile_approval: sign_governance(
            &testnet,
            500,
            1,
            &bad_start_unsigned,
            &running,
            &signers_5,
        ),
    };
    assert_eq!(
        bad_state.apply_start_decision(
            &testnet,
            500,
            NOON,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &bad_start_batch,
            &running,
            &running,
            CommitteeTarget::Next,
            true,
            &check_cobalt_coin_key,
        ),
        Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis))
    );

    // Proof that Block C (advance_handover + to_start_block) verifies ONLY the
    // cheap START_CONTENT_TAG digest binding and NEVER repeats BLS or ML-DSA checks:
    // take valid StartContent bytes, flip a signature byte AND a G2 point byte
    // (preserving compressed G2 header byte so structural decode passes), then
    // verify StartContent::decode FAILS while advance_handover + to_start_block SUCCEEDS
    // when keyed by its real digest, and FAILS with ContentDigestMismatch if mismatched!
    let mut tampered_raw = content.encode().unwrap();
    // Flip a byte inside validator 0's ML-DSA signature (exact wire offset).
    let sig_flip_idx = content.chain.encode().len()
        + 2
        + 2_592
        + 2_592
        + 64
        + 1
        + content.validators[0].ledger_name.len()
        + content.validators[0].first_view.view().encode().len()
        + 10;
    tampered_raw[sig_flip_idx] ^= 0x01;
    // Also flip a payload byte inside the last coin key commitment point (just before W and D, 16 bytes from end).
    let g2_flip_idx = tampered_raw.len() - 20;
    tampered_raw[g2_flip_idx] ^= 0x01;
    assert!(
        StartContent::decode(&tampered_raw, &check_cobalt_coin_key).is_err(),
        "tampered signature + G2 point must fail full cryptographic decode"
    );
    let tampered_digest = Digest(
        hash_bytes(START_CONTENT_TAG, &tampered_raw)
            .try_into()
            .unwrap(),
    );
    // Mismatched digest key MUST be rejected at advance_handover!
    let mut mismatch_state = CobaltState::default();
    let wrong_key = Digest([0xee; 48]);
    mismatch_state
        .complete
        .insert(wrong_key, tampered_raw.clone());
    mismatch_state.next = Some(wrong_key);
    assert_eq!(
        mismatch_state.advance_handover(2_000, NOON + 7_500),
        Err(StartLedgerError::ContentDigestMismatch)
    );
    assert_eq!(mismatch_state.next, Some(wrong_key));

    // With matching digest key, advance_handover + to_start_block installs cleanly
    // with ZERO BLS or ML-DSA verification!
    let mut approved_state = CobaltState::default();
    approved_state
        .complete
        .insert(tampered_digest, tampered_raw);
    approved_state.next = Some(tampered_digest);
    let HandoverStartOutcome::StartedCobalt(inst) = approved_state
        .advance_handover(2_000, NOON + 7_500)
        .unwrap()
    else {
        panic!("expected StartedCobalt");
    };
    let start_block = CobaltState::to_start_block(&inst, Digest([0x99; 48])).unwrap();
    assert_eq!(start_block.id, Digest([0x99; 48]));
}

#[test]
fn blk8_three_block_handover_and_cob17_signature_kind_retirement() {
    let c = chain();
    let settings_digest = Digest([0x33; 48]);
    let epoch7_members: Vec<CommitteeMember> = (0..6)
        .map(|i| {
            CommitteeMember::with_former_id(
                format!("v{}", i + 1),
                six().public[i],
                [i as u8 + 1; 64],
            )
        })
        .collect();
    let epoch7 = CommitteeInfo::new(c.clone(), 7, epoch7_members.clone(), settings_digest).unwrap();
    let epoch7_root = epoch7.root().unwrap();

    // Epoch 8 switches to Cobalt IDs (e.g., Block C handover at H + 1 = 9_005).
    let epoch8_members: Vec<CommitteeMember> = (0..6)
        .map(|i| {
            CommitteeMember::with_cobalt_id(
                six().ids[i],
                format!("v{}", i + 1),
                six().public[i],
                [i as u8 + 11; 64],
            )
        })
        .collect();
    let epoch8 = CommitteeInfo::new(c.clone(), 8, epoch8_members, settings_digest).unwrap();
    let epoch8_root = epoch8.root().unwrap();
    assert_ne!(epoch7_root, epoch8_root);

    // Three blocks from BLK-8: H = 9_004 (closing), H + 1 = 9_005 (handover), H + 2 = 9_006 (new epoch).
    let mut epochs = BTreeMap::new();
    epochs.insert(1, (7, epoch7.clone()));
    epochs.insert(9_006, (8, epoch8.clone()));
    let handover = MockFastPayHandover {
        epochs,
        next: Some(NextCommitteeInfo {
            open_target: CommitteeTarget::Deferred,
            incoming: epoch8.clone(),
            closing: true,
        }),
        closing_height: Some(9_004),
        handover_height: Some(9_005),
    };

    let (start_content, _) = real_start_content(&c);
    let start_digest = start_content.digest();
    let other_root = heartbeat_other_transactions_root_sha3_384(&c, 9_005);

    // At H = 9_004 (closing): outgoing epoch 7 signs, next_committee_root is epoch7_root,
    // end-of-block changes target epoch 7 + 2 = 9!
    let p_h = Blk3PayloadInputs {
        next_committee_root: epoch7_root,
        fastpay_running: true,
        cobalt_running: false,
        fastpay_start_result: 0,
        x_ms: 90_000_000,
        z_ms: 0,
        ready_root: empty_ready_list_root(),
        end_root: Digest([0xaa; 48]), // non-empty End list allowed at H!
        certificate_contents_root: Digest([0xbb; 48]),
        cobalt_digest: Digest([0u8; 48]),
        other_transactions_root: other_root,
    };
    let res_h = validate_blk3_blk8_block(
        &handover,
        9_004,
        &p_h,
        CobaltBlockPayload::BeforeCobalt,
        true,
    )
    .unwrap();
    assert_eq!(res_h.signing_epoch, 7);
    assert_eq!(res_h.phase, FastPayPhase::Closing);
    assert_eq!(res_h.target_epoch_for_end_changes, Some(9));

    // At H + 1 = 9_005 (handover = Block C): MUST be empty, outgoing epoch 7 STILL signs,
    // next_committee_root names epoch8_root, end-of-block changes target epoch 7 + 2 = 9!
    let mut non_empty_handover = Blk3PayloadInputs {
        next_committee_root: epoch8_root,
        fastpay_running: true,
        cobalt_running: true,
        fastpay_start_result: 0,
        x_ms: 90_015_000,
        z_ms: 89_895_000,
        ready_root: empty_ready_list_root(),
        end_root: empty_end_list_root(),
        certificate_contents_root: empty_certificate_contents_root(),
        cobalt_digest: start_digest,
        other_transactions_root: other_root,
    };
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_005,
            &non_empty_handover,
            CobaltBlockPayload::StartBlockC {
                start_digest,
                z_ms: 89_895_000,
            },
            true, // non-empty tx list refused!
        ),
        Err(HandoverError::NonEmptyHandoverBlock)
    );
    let res_h1 = validate_blk3_blk8_block(
        &handover,
        9_005,
        &non_empty_handover,
        CobaltBlockPayload::StartBlockC {
            start_digest,
            z_ms: 89_895_000,
        },
        false,
    )
    .unwrap();
    assert_eq!(res_h1.signing_epoch, 7);
    assert_eq!(res_h1.phase, FastPayPhase::Handover);
    assert_eq!(res_h1.target_epoch_for_end_changes, Some(9));

    // Verify finality quorum at H + 1 = 9_005 uses outgoing epoch 7 (former IDs),
    // and at H + 2 = 9_006 uses incoming epoch 8 (Cobalt IDs)!
    let header_h1 = Blk3Header {
        domain: Blk3SigningDomain {
            chain_id: c.chain_id().to_owned(),
            genesis_hash: c.genesis_hash,
            protocol_version: c.protocol_version,
            committee_epoch: 7,
            committee_root: epoch7_root,
        },
        height: 9_005,
        parent_block_id: Digest([0x22; 48]),
        payload_hash: res_h1.payload_hash,
        state_root: Digest([0x44; 48]),
        bridge_exit_root: None,
        pftl_uniswap_receipt_root: None,
        external_lane_export_root: None,
        time_and_late_votes_root: Some(Digest([0x55; 48])),
    };
    let h1_id = header_h1.fastpay_block_id();
    let sign_votes = |header: &Blk3Header, committee: &CommitteeInfo, count: usize| {
        let bid = header.fastpay_block_id();
        committee
            .members
            .iter()
            .take(count)
            .map(|m| {
                let kp_idx = six()
                    .public
                    .iter()
                    .position(|pk| pk == m.block_key.as_ref())
                    .unwrap();
                let msg = Blk3Vote::signing_bytes(
                    header,
                    bid,
                    0,
                    Blk3VotePhase::Precommit,
                    &m.member_id,
                    ML_DSA_87_SCHEME_TAG,
                );
                let sig = signature::sign(
                    MlDsa87,
                    &six().keys[kp_idx].private_key,
                    CONSENSUS_VOTE_CONTEXT,
                    &msg,
                )
                .unwrap();
                Blk3Vote {
                    view: 0,
                    phase: Blk3VotePhase::Precommit,
                    validator_id: m.member_id,
                    scheme_tag: ML_DSA_87_SCHEME_TAG,
                    signature: sig,
                }
            })
            .collect::<Vec<_>>()
    };

    let h1_votes_5 = sign_votes(&header_h1, &epoch7, 5);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 0, &h1_votes_5).unwrap(),
        h1_id
    );
    // Incoming epoch 8 CANNOT certify H + 1 (cannot certify its own admission)!
    let bad_h1_votes = sign_votes(&header_h1, &epoch8, 5);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 0, &bad_h1_votes),
        Err(HandoverError::UnknownSigner)
    );

    // At H + 2 = 9_006: epoch 8 signs with Cobalt IDs, carrying Cobalt amendment list digest!
    let post_c_block = CobaltBlock {
        height: 1,
        x_ms: 90_030_000,
        fields: CobaltBlockFields {
            z_ms: 89_910_000,
            listed: vec![],
        },
    };
    non_empty_handover.next_committee_root = epoch8_root;
    non_empty_handover.x_ms = 90_030_000;
    non_empty_handover.z_ms = 89_910_000;
    non_empty_handover.cobalt_digest = post_c_block.amendment_list_digest().unwrap();
    let res_h2 = validate_blk3_blk8_block(
        &handover,
        9_006,
        &non_empty_handover,
        CobaltBlockPayload::AfterCobalt(&post_c_block),
        false,
    )
    .unwrap();
    assert_eq!(res_h2.signing_epoch, 8);
    // At H + 2 (epoch 8), even though handover.next_committee() still reports
    // the completed epoch 7->8 closing state, phase MUST be Open targeting epoch 9!
    assert_eq!(res_h2.phase, FastPayPhase::Open);
    assert_eq!(res_h2.target_epoch_for_end_changes, Some(9));

    // Negative BLK-3 checks: fastpay_running=false or fastpay_start_result!=0 rejected!
    let mut bad_fp_running = non_empty_handover.clone();
    bad_fp_running.fastpay_running = false;
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_006,
            &bad_fp_running,
            CobaltBlockPayload::AfterCobalt(&post_c_block),
            false,
        ),
        Err(HandoverError::WrongFastPayFlags)
    );
    let mut bad_fp_result = non_empty_handover.clone();
    bad_fp_result.fastpay_start_result = 1;
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_006,
            &bad_fp_result,
            CobaltBlockPayload::AfterCobalt(&post_c_block),
            false,
        ),
        Err(HandoverError::WrongFastPayFlags)
    );

    let header_h2 = Blk3Header {
        domain: Blk3SigningDomain {
            chain_id: c.chain_id().to_owned(),
            genesis_hash: c.genesis_hash,
            protocol_version: c.protocol_version,
            committee_epoch: 8,
            committee_root: epoch8_root,
        },
        height: 9_006,
        parent_block_id: h1_id,
        payload_hash: res_h2.payload_hash,
        state_root: Digest([0x45; 48]),
        bridge_exit_root: None,
        pftl_uniswap_receipt_root: None,
        external_lane_export_root: None,
        time_and_late_votes_root: Some(Digest([0x56; 48])),
    };
    let h2_votes_5 = sign_votes(&header_h2, &epoch8, 5);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h2, 0, &h2_votes_5).unwrap(),
        header_h2.fastpay_block_id()
    );

    // Negative BLK-3 header checks: wrong signing domain & missing clock root rejected!
    let mut bad_domain_header = header_h2.clone();
    bad_domain_header.domain.chain_id = "other-chain".into();
    let bad_domain_votes = sign_votes(&bad_domain_header, &epoch8, 5);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &bad_domain_header, 0, &bad_domain_votes),
        Err(HandoverError::WrongSigningDomain)
    );
    let mut missing_clock_header = header_h2.clone();
    missing_clock_header.time_and_late_votes_root = None;
    let missing_clock_votes = sign_votes(&missing_clock_header, &epoch8, 5);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &missing_clock_header, 0, &missing_clock_votes),
        Err(HandoverError::MissingClockRoot)
    );

    // COB-17 (4): signature kind retirement recorded at exact block height where switch takes effect.
    let start_block = StartBlock::new(90_015_000, h1_id, start_content).unwrap();
    let mut replay = BlockReplayState::new(
        start_block,
        BTreeMap::from([("retire_mldsa65".into(), false)]),
        BTreeMap::new(),
    )
    .unwrap();
    let mut retirements = SignatureKindRetirements {
        switch_to_kind: BTreeMap::from([("retire_mldsa65".into(), 1u8)]),
        retirement_heights: BTreeMap::new(),
    };
    let switch_t = replay.start.first_check_t_ms();
    let switch_amendment = ListedAmendment {
        time_ms: switch_t,
        amendment: Amendment {
            chain: c,
            slot: 1,
            previous: h1_id,
            body: AmendmentBody::RuleSwitch {
                name: "retire_mldsa65".into(),
                enabled: true,
            },
        },
    };
    // Listed at height 1 (X < T + W + D), held -> NOT retired yet.
    let b1 = CobaltBlock {
        height: 1,
        x_ms: switch_t + W,
        fields: CobaltBlockFields {
            z_ms: switch_t,
            listed: vec![switch_amendment],
        },
    };
    let eff1 = replay.apply_block(&b1).unwrap();
    assert!(retirements.record_block_effects(9_006, &eff1).is_empty());
    // Becomes due at height 2 (chain height 9_007, X == T + W + D) -> retired at 9_007!
    let b2 = CobaltBlock {
        height: 2,
        x_ms: switch_t + W + D,
        fields: CobaltBlockFields {
            z_ms: switch_t,
            listed: vec![],
        },
    };
    let eff2 = replay.apply_block(&b2).unwrap();
    assert_eq!(
        retirements.record_block_effects(9_007, &eff2),
        vec![(1u8, 9_007)]
    );
    assert_eq!(retirements.retirement_heights.get(&1u8), Some(&9_007));
}

#[test]
fn cob14_and_cob20_check_bounds_3674755_bytes_and_open_slot_window() {
    assert_eq!(MAX_CHECK_BYTES, 3_674_755);

    // CHECK with slot span == 8 (9 slot numbers: 1..=9) is valid on the wire.
    let ok_frame = frame(
        0,
        0,
        MessageBody::Check {
            time: STEP,
            pairs: vec![(1, Digest([1; 48])), (9, Digest([2; 48]))],
        },
    );
    assert!(ParsedFrame::parse(&ok_frame, &|_| true).is_ok());

    // CHECK with slot span == 9 (slots 1 and 10 -> 10 slots wide) is rejected!
    let bad_span = Message {
        chain: chain(),
        sender: six().ids[0],
        slot: 0,
        body: MessageBody::Check {
            time: STEP,
            pairs: vec![
                (1, Digest([1; 48])),
                (1 + MAX_FUTURE_SLOTS + 1, Digest([2; 48])),
            ],
        },
    };
    assert_eq!(bad_span.encode(Some(&six().keys[0])), Err(Error::WrongSlot));

    // Oversized CHECK frame (> 3,674,755 bytes) rejected immediately in ParsedFrame::parse!
    let mut oversized = Vec::with_capacity(4 + MAX_CHECK_BYTES + 1);
    oversized.extend_from_slice(&((MAX_CHECK_BYTES + 1) as u32).to_be_bytes());
    oversized.extend_from_slice(&chain().encode());
    oversized.extend_from_slice(&six().ids[0].0);
    oversized.extend_from_slice(&0u64.to_be_bytes());
    oversized.push(4); // type 4 = CHECK
    oversized.resize(4 + MAX_CHECK_BYTES + 1, 0);
    assert_eq!(
        ParsedFrame::parse(&oversized, &|_| true).err(),
        Some(Error::MessageTooLarge)
    );

    // COB-14 (1): SlotsEngine::tick_batch only emits pairs in open..=open + 8.
    let mut g = GenesisConfig {
        start_digest: Digest([7; 48]),
        first_time: STEP,
        initial_validators: (0..6)
            .map(|i| {
                (
                    six().ids[i],
                    ValidatorKeys::new(six().public[i], [i as u8 + 1; 64]),
                )
            })
            .collect(),
        initial_coin_keys: [(six().ids[0], CoinKey::new([0x81; 96], &|_| true).unwrap())]
            .into_iter()
            .collect(),
        initial_coin_subsets: BTreeMap::new(),
        catalog: RuleCatalog::default(),
    };
    let _ = &mut g;
    let engine = SlotsEngine::new(uniform(0), &six().keys[0], &six().public, g, &|_| true).unwrap();
    // Restore a state whose pending set contains an out-of-window slot 10 (open = 1, max = 9)
    // plus an in-window slot 9.
    let mut stored = engine.stored_state();
    stored.pending.insert((9, Digest([9; 48])));
    stored.pending.insert((10, Digest([10; 48])));
    let (mut engine, _) = SlotsEngine::from_stored_state(
        engine.genesis().clone(),
        &six().keys[0],
        &six().public,
        &stored,
        &|_| true,
    )
    .unwrap();
    let (out, _) = engine.tick_batch(STEP, 1).unwrap();
    assert_eq!(out.len(), 1);
    let parsed = ParsedFrame::parse(&out[0].frame, &|_| true).unwrap();
    match parsed.message.body {
        MessageBody::Check { pairs, .. } => {
            assert_eq!(pairs, vec![(9, Digest([9; 48]))]);
        }
        other => panic!("expected Check, got {other:?}"),
    }

    // COB-14 (1) / COB-20: on a fresh engine (open == 1, used_through == 0),
    // incoming CHECKs containing a slot beyond open + 8 (slot 10) must NOT create
    // a future slot beyond open + 8, must NOT advance used_through past open + 8,
    // and must NOT emit any slot-10 message even with a full quorum of 5 validators!
    let mut fresh_engine = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        engine.genesis().clone(),
        &|_| true,
    )
    .unwrap();
    for sender_idx in 1..6 {
        let far_check = frame(
            sender_idx,
            0,
            MessageBody::Check {
                time: STEP,
                pairs: vec![(9, Digest([9; 48])), (10, Digest([10; 48]))],
            },
        );
        let emitted = fresh_engine.receive(&far_check).unwrap();
        for out_msg in emitted {
            let parsed_out = ParsedFrame::parse(&out_msg.frame, &|_| true).unwrap();
            assert_ne!(
                parsed_out.message.slot, 10,
                "incoming CHECK beyond open + 8 must not produce any slot-10 message"
            );
        }
    }
    let after = fresh_engine.stored_state();
    assert!(
        after.used_through <= 1 + MAX_FUTURE_SLOTS,
        "incoming CHECK beyond open + 8 must not advance used_through past open + 8 (got {})",
        after.used_through
    );
    assert!(
        !after.slots_with_valid_value.contains(&10),
        "incoming CHECK beyond open + 8 must not mark slot 10 valid"
    );
}

#[test]
fn governance_sha384_and_heartbeat_json_escaping() {
    let weird_chain = Chain::new("demo\"id\\x", [0x22; 48], 2).unwrap();
    let h_sha3 =
        heartbeat_other_transactions_root(&weird_chain, 11, GovernanceHashAlgorithm::Sha3_384);
    let h_sha2 =
        heartbeat_other_transactions_root(&weird_chain, 11, GovernanceHashAlgorithm::Sha384);
    assert_ne!(h_sha3, h_sha2);

    // Independently compute expected escaped-chain heartbeat vectors via serde_json
    // and assert exact byte-for-byte equality for BOTH SHA3-384 and SHA-384!
    let genesis_hex = bytes_to_hex(&weird_chain.genesis_hash);
    let cid_json = serde_json::to_string(weird_chain.chain_id()).unwrap();
    let hb_payload = format!("[{cid_json},\"{genesis_hex}\",2,\"heartbeat\",11]");
    let hb_payload_hash: [u8; 48] = hash_bytes(
        "postfiat.mempool.heartbeat.payload.v1",
        hb_payload.as_bytes(),
    )
    .try_into()
    .unwrap();
    let hb_batch_in = format!("{}:0", bytes_to_hex(&hb_payload_hash));
    let batch_id: [u8; 48] = hash_bytes(
        "postfiat.mempool.heartbeat.batch.v1",
        hb_batch_in.as_bytes(),
    )
    .try_into()
    .unwrap();
    let batch_id_hex = bytes_to_hex(&batch_id);
    let inner =
        format!("{{\"batch_id\":\"{batch_id_hex}\",\"transactions\":[],\"heartbeat_height\":11}}");
    let inner_esc = serde_json::to_string(&inner).unwrap();
    let archive =
        format!("[{cid_json},\"{genesis_hex}\",2,\"transparent\",\"{batch_id_hex}\",{inner_esc}]");
    let archive_hash: [u8; 48] =
        hash_bytes("postfiat.batch_archive_payload.v1", archive.as_bytes())
            .try_into()
            .unwrap();
    let finality = format!(
        "{FINALITY_PAYLOAD_PREFIX}[\"{}\",[],[]]",
        bytes_to_hex(&archive_hash)
    );
    assert_eq!(
        h_sha3,
        Digest(ChainHash::Sha3_384.digest(&[finality.as_bytes()]))
    );
    assert_eq!(
        h_sha2,
        Digest(ChainHash::Sha384.digest(&[finality.as_bytes()]))
    );

    // Exact boundary verification for MAX_AMENDMENT_BYTES (2,863) and CHECK overhead (4,795)
    // with the longest legal 64-byte ASCII chain ID!
    let max_chain = Chain::new("a".repeat(64), [0x33; 48], 2).unwrap();
    let max_amendment = Amendment {
        chain: max_chain.clone(),
        slot: 1,
        previous: Digest([0x44; 48]),
        body: AmendmentBody::Validator {
            id: six().ids[0],
            action: ValidatorAction::Add {
                block_key: Box::new(six().public[0]),
                bridge_key: [0x55; 64],
            },
        },
    };
    assert_eq!(max_amendment.encode().unwrap().len(), MAX_AMENDMENT_BYTES);
    let empty_max_chain_check = Message {
        chain: max_chain,
        sender: six().ids[0],
        slot: 0,
        body: MessageBody::Check {
            time: STEP,
            pairs: vec![],
        },
    }
    .encode(Some(&six().keys[0]))
    .unwrap();
    // Frame is 4-byte length prefix + 4,795-byte signed CHECK payload (4,795 + 56 * 65,535 = 3,674,755).
    assert_eq!(empty_max_chain_check.len() - 4, 4_795);
    assert_eq!(4_795 + 56 * usize::from(u16::MAX), MAX_CHECK_BYTES);

    // Verify GovernanceHashAlgorithm::Sha384 works end-to-end on cobalt_name batches.
    let mut running_pairs: Vec<(GovernanceMember, &SignatureKeyPair)> = (0..6)
        .map(|i| {
            let m = GovernanceMember::new(
                format!("v{}", i + 1),
                six().public[(i + 1) % 6],
                [i as u8 + 1; 64],
            );
            (m, &six().keys[(i + 1) % 6])
        })
        .collect();
    running_pairs.sort_by_key(|(m, _)| m.former_id);
    let running: Vec<GovernanceMember> = running_pairs.iter().map(|(m, _)| m.clone()).collect();
    let signers_5: Vec<(usize, &SignatureKeyPair)> = running_pairs
        .iter()
        .enumerate()
        .take(5)
        .map(|(idx, (_, kp))| (idx, *kp))
        .collect();

    let dec = CobaltNameDecision {
        digest: Digest([0x44; 48]),
        payer: [0x55; 32],
    };
    let batch_id = cobalt_name_batch_id(&weird_chain, &dec);
    let unsigned = cobalt_name_unsigned_batch_json(&dec, batch_id);
    let batch = CobaltNameBatch {
        decision: dec,
        batch_id,
        profile_approval: sign_governance_with_alg(
            &weird_chain,
            50,
            1,
            &unsigned,
            &running,
            &signers_5,
            GovernanceHashAlgorithm::Sha384,
        ),
    };
    let mut state = CobaltState::default();
    // Fails under Sha3_384, succeeds under Sha384!
    assert_eq!(
        state.apply_name_decision(
            &weird_chain,
            50,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &batch,
            &running,
            true,
        ),
        Err(StartLedgerError::InvalidSignature)
    );
    state
        .apply_name_decision(
            &weird_chain,
            50,
            0,
            GovernanceHashAlgorithm::Sha384,
            &batch,
            &running,
            true,
        )
        .unwrap();
    assert!(state.named.is_some());
}

#[test]
fn cob21_1000_member_occurrence_cap_across_all_subsets_of_all_coin_keys() {
    let c = chain();
    let (mut content, _) = real_start_content(&c);
    // Add 167 distinct subsets? Easier: use 100 distinct validators with 11 subsets of 100
    // = 1,100 occurrences (> 1,000), vs 10 subsets of 100 = 1,000 occurrences (accepted)!
    let mut validators = Vec::new();
    let mut signers = Vec::new();
    let mut ids = Vec::new();
    for i in 0..101u8 {
        let kp = signature::keygen_from_seed(MlDsa87, &[i.wrapping_add(10); 32]).unwrap();
        let id = ValidatorId::from_public_key(&kp.public_key).unwrap();
        ids.push(id);
        signers.push((id, kp));
    }
    ids.sort();
    // Create 11 distinct subsets of 100 members each (drop index `k` from the 101 ids).
    let mut eleven_subsets: Vec<EssentialSubset> = (0..11)
        .map(|drop| {
            let members: Vec<_> = ids
                .iter()
                .enumerate()
                .filter_map(|(i, &id)| (i != drop).then_some(id))
                .collect();
            EssentialSubset::new(members, 0, 100).unwrap()
        })
        .collect();
    eleven_subsets.sort_by_key(|s| s.digest(&c));

    for (idx, (id, kp)) in signers.iter().enumerate() {
        let pk: PublicKey = kp.public_key.as_slice().try_into().unwrap();
        let mut bridge = [1u8; 64];
        bridge[0] = idx as u8;
        validators.push(StartValidator {
            cobalt_public_key: pk,
            public_key_for_blocks: pk,
            bridge_public_key: bridge,
            ledger_name: format!("m{idx}"),
            first_view: view(*id, vec![eleven_subsets[0].clone()]).sign(kp).unwrap(),
        });
    }
    validators.sort_by_key(StartValidator::validator_id);

    // Put 5 subsets on key 0 and 5 subsets on key 1 => 10 * 100 = 1,000 member occurrences (EXACT MAX)!
    let key0 = content.coin_keys[0].public_key.clone();
    let key1 = content.coin_keys[1].public_key.clone();
    let make_coin_key = |pk: CoinKey, subs: &[EssentialSubset]| StartCoinKey {
        dealer: ids[0],
        public_key: pk.clone(),
        subsets: subs
            .iter()
            .map(|s| StartCoinSubset {
                subset: s.clone(),
                commitment: vec![pk.clone()],
            })
            .collect(),
    };
    content.validators = validators;
    content.coin_keys = vec![
        make_coin_key(key0.clone(), &eleven_subsets[0..5]),
        make_coin_key(key1.clone(), &eleven_subsets[0..5]),
    ];
    content.validate(NOON).unwrap();
    let valid_wire = content.encode().unwrap();
    assert!(StartContent::decode(&valid_wire, &check_cobalt_coin_key).is_ok());

    // Now add 1 more 100-member subset to key 1 => 11 * 100 = 1,100 > 1,000 -> rejected!
    content.coin_keys[1] = make_coin_key(key1, &eleven_subsets[0..6]);
    assert_eq!(content.validate(NOON), Err(Error::InvalidGenesis));
    assert_eq!(content.encode(), Err(Error::InvalidGenesis));

    // Also verify wire decode rejects > 1,000 occurrences BEFORE any BLS check!
    let mut bad_wire = c.encode();
    bad_wire.extend_from_slice(&(content.validators.len() as u16).to_be_bytes());
    for v in &content.validators {
        bad_wire.extend_from_slice(&v.cobalt_public_key);
        bad_wire.extend_from_slice(&v.public_key_for_blocks);
        bad_wire.extend_from_slice(&v.bridge_public_key);
        bad_wire.push(v.ledger_name.len() as u8);
        bad_wire.extend_from_slice(v.ledger_name.as_bytes());
        bad_wire.extend_from_slice(&v.first_view.encode());
    }
    bad_wire.extend_from_slice(&2u16.to_be_bytes());
    for k in &content.coin_keys {
        bad_wire.extend_from_slice(&k.dealer.0);
        bad_wire.extend_from_slice(k.public_key.as_bytes());
        bad_wire.extend_from_slice(&(k.subsets.len() as u16).to_be_bytes());
        for s in &k.subsets {
            bad_wire.extend_from_slice(&s.subset.encode());
            for pt in &s.commitment {
                bad_wire.extend_from_slice(pt.as_bytes());
            }
        }
    }
    bad_wire.extend_from_slice(&W.to_be_bytes());
    bad_wire.extend_from_slice(&D.to_be_bytes());
    let checks = std::cell::Cell::new(0usize);
    let res = StartContent::decode(&bad_wire, &|_| {
        checks.set(checks.get() + 1);
        true
    });
    assert_eq!(res, Err(Error::InvalidGenesis));
    assert_eq!(
        checks.get(),
        0,
        "1,000-member cap must reject before BLS checks"
    );
}
