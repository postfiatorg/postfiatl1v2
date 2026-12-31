//! Comprehensive tests for Cobalt v2 STEP 7B:
//! - BLK-3 exact payload (307 bytes), block ID, precommit vote, batch ID and committee root vectors
//! - Appendix A `cobalt.state` (tag 67 / 0x43) exact SBK1 leaf vector, invariants & round-trip
//! - Zero block-key refusal across Add, Replace, StartValidator, CommitteeInfo & governance
//! - BLK-6 start naming, multi-part uploads, restart, live eviction on payer replacement,
//!   1,024-block self-enforced expiry, completion, Deferred & Next approval, Block C installation,
//!   apply_post_c_block & post-C restart rebuild_start_block
//! - COB-21 (2) real BLS12-381 start-share quorum gate (exact 2t + 1 boundary, ML-DSA/BLS/duplicate
//!   rejections, other committee sizes, and postfiat-testnet-1 all-6 rule)
//! - COB-21 (3) 1,000 member-occurrence cap across all subsets of all coin keys
//! - COB-14 / COB-20 CHECK open-slot window consistency across live & restart + 3,674,755-byte limit
//! - BLK-8 3-block handover (H, H + 1 with filled Cobalt list, H + 2 with retired member),
//!   height-indexed phase_at_height replay, Z/X/epoch checks & COB-17 (4) signature-kind retirement

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use postfiat_crypto_provider::{
    bytes_to_hex,
    cobalt_coin::{derive_public_share, take_coin_g1_checks, take_coin_pairings, CoinSecretShare},
    hash_bytes, hex_to_bytes, sha3_256_bytes, sha3_384_bytes, signature, SignatureKeyPair,
    SignatureScheme::MlDsa87,
    ML_DSA_87_PUBLIC_KEY_BYTES,
};
use postfiat_types::root_accounts::ChainHash;

use super::binary::BinaryMessage;
use super::blocks::{AppliedBlockEffects, BlockReplayState, CobaltBlock, FastPayPhase, StartBlock};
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
    /// Height-indexed `next_committee_at(height)` snapshots (the last entry with key <= height).
    next_by_height: BTreeMap<u64, Option<NextCommitteeInfo>>,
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

    fn next_committee_at(&self, height: u64) -> Option<NextCommitteeInfo> {
        self.next_by_height
            .range(..=height)
            .next_back()
            .and_then(|(_, v)| v.clone())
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

fn small_linear_share(a: u8, b: u8, place: u16) -> CoinSecretShare {
    let val = u16::from(a) + place * u16::from(b);
    let mut bytes = [0u8; 32];
    bytes[30..32].copy_from_slice(&val.to_be_bytes());
    CoinSecretShare::from_bytes(&bytes).unwrap()
}

fn small_quadratic_share(a: u8, b: u8, c: u8, place: u16) -> CoinSecretShare {
    let p = u32::from(place);
    let val = u32::from(a) + u32::from(b) * p + u32::from(c) * p * p;
    let mut bytes = [0u8; 32];
    bytes[28..32].copy_from_slice(&val.to_be_bytes());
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

fn six_running_committee() -> (
    Vec<GovernanceMember>,
    Vec<(usize, &'static SignatureKeyPair)>,
) {
    let mut running_pairs: Vec<(GovernanceMember, &'static SignatureKeyPair)> = (0..6)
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
    let signers_5: Vec<(usize, &'static SignatureKeyPair)> = running_pairs
        .iter()
        .enumerate()
        .take(5)
        .map(|(idx, (_, kp))| (idx, *kp))
        .collect();
    (running, signers_5)
}

fn upload_and_approve_content(
    state: &mut CobaltState,
    c: &Chain,
    raw: &[u8],
    digest: Digest,
    payer: [u8; 32],
    running: &[GovernanceMember],
    signers: &[(usize, &SignatureKeyPair)],
    base_height: u64,
    start_nonce: u64,
    target: CommitteeTarget,
) -> StartApprovalOutcome {
    let dec = CobaltNameDecision { digest, payer };
    let name_bid = cobalt_name_batch_id(c, &dec);
    let name_unsigned = cobalt_name_unsigned_batch_json(&dec, name_bid);
    let name_batch = CobaltNameBatch {
        decision: dec,
        batch_id: name_bid,
        profile_approval: sign_governance(
            c,
            base_height,
            start_nonce + 1,
            &name_unsigned,
            running,
            signers,
        ),
    };
    state
        .apply_name_decision(
            c,
            base_height,
            start_nonce,
            GovernanceHashAlgorithm::Sha3_384,
            &name_batch,
            running,
            true,
        )
        .unwrap();

    let chunks: Vec<&[u8]> = raw.chunks(START_PART_CHUNK_BYTES).collect();
    let count = chunks.len() as u16;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let done = state
            .apply_start_part(
                base_height + 1 + idx as u64,
                payer,
                StartPart {
                    digest,
                    index: idx as u16,
                    count,
                    chunk: chunk.to_vec(),
                },
                true,
            )
            .unwrap();
        assert_eq!(done, idx + 1 == usize::from(count));
    }

    let start_height = base_height + 1 + u64::from(count);
    let start_bid = cobalt_start_batch_id(c, digest);
    let start_unsigned = cobalt_start_unsigned_batch_json(digest, start_bid);
    let start_batch = CobaltStartBatch {
        digest,
        batch_id: start_bid,
        profile_approval: sign_governance(
            c,
            start_height,
            start_nonce + 2,
            &start_unsigned,
            running,
            signers,
        ),
    };
    state
        .apply_start_decision(
            c,
            start_height,
            NOON,
            start_nonce + 1,
            GovernanceHashAlgorithm::Sha3_384,
            &start_batch,
            running,
            running,
            target,
            true,
            &check_cobalt_coin_key,
        )
        .unwrap()
}

#[test]
fn blk3_blk5_blk6_exact_text_vectors_payload_block_id_vote_batch_ids_and_committee_root() {
    // Exact test vectors from docs/specs/block-rules-v1.md, docs/specs/chain-state-v1.md,
    // and docs/specs/fastpay-v2.md (PR #951).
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
    assert_eq!(header.canonical_bytes().len(), 837);

    let block_id = header.fastpay_block_id();
    assert_eq!(
        bytes_to_hex(&block_id.0),
        "d43f476eeaa28d0c4e0ad606aa763917dc68074b3a1e5392b5326864363b200c59c7dde6228762a08d92f38c99e24f6f"
    );

    // Member "a" former ID & synthetic 0x09 Cobalt ID vectors from BLK-3 (line 259).
    let member_a_id = sha3_256_bytes(b"a");
    assert_eq!(
        bytes_to_hex(&member_a_id),
        "80084bf2fba02475726feb2cab2d8215eab14bc6bdd8bfb2c8151257032ecd8b"
    );
    let key_09 = [0x09u8; ML_DSA_87_PUBLIC_KEY_BYTES];
    let key_09_id = sha3_256_bytes(&key_09);
    assert_eq!(
        bytes_to_hex(&key_09_id),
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

    // Independently computed (Python from the BLK-6 formula) vectors for cobalt_name &
    // cobalt_start batch IDs on chain "demo" (genesis 00*48, version 2, digest 11*48, payer 22*32).
    let name_bid = cobalt_name_batch_id(
        &demo_chain,
        &CobaltNameDecision {
            digest: Digest([0x11; 48]),
            payer: [0x22; 32],
        },
    );
    assert_eq!(
        bytes_to_hex(&name_bid.0),
        "64b7d76c62c286bc175521b192e427e2f24b35c604ba81f9a4804a97023568363afee70881381e5bec9f7e729fb4279a"
    );
    let start_bid = cobalt_start_batch_id(&demo_chain, Digest([0x11; 48]));
    assert_eq!(
        bytes_to_hex(&start_bid.0),
        "9eb78911f7e4e9a2731c1dc852012505df68f93d7b0eeb7efa633cd36ca49dc4e472413e9729957c4f8d85fb45fec5eb"
    );

    // Independently computed (Python from the FastPay Appendix A formula) CommitteeInfo::root()
    // vectors using the BLK-3 L259 member "a" / key 0x09*2592 inputs (former ID & Cobalt ID).
    let comm_former = CommitteeInfo::new(
        demo_chain.clone(),
        1,
        vec![CommitteeMember::with_former_id(
            "a".into(),
            key_09,
            [0x01; 64],
        )],
        Digest([0x33; 48]),
    )
    .unwrap();
    assert_eq!(
        bytes_to_hex(&comm_former.root().unwrap().0),
        "6113d98a513872cab43d017250f28886178a73520e8bbece3e51c5ee3393c4e98e22c0b14f95d78b10b415e95ad06a05"
    );
    let comm_cobalt = CommitteeInfo::new(
        demo_chain,
        1,
        vec![CommitteeMember::with_cobalt_id(
            ValidatorId(key_09_id),
            "a".into(),
            key_09,
            [0x01; 64],
        )],
        Digest([0x33; 48]),
    )
    .unwrap();
    assert_eq!(
        bytes_to_hex(&comm_cobalt.root().unwrap().0),
        "71961589f04461825e1ae85804a34b3fd20c10240c682816685091a5bd396cd87d7191e0bfda2a80abc4ab80ffae24e6"
    );
}

#[test]
fn zero_block_key_refused_across_add_replace_start_validator_committee_and_governance() {
    let c = chain();
    let zero_block = [0u8; ML_DSA_87_PUBLIC_KEY_BYTES];
    assert_eq!(validate_block_key(&zero_block), Err(Error::InvalidKey));
    assert_eq!(
        ValidatorId::from_public_key(&zero_block),
        Err(Error::InvalidKey)
    );

    // 1. Add and Replace amendments refuse all-zero block keys on encode, decode & eligibility.
    for action in [
        ValidatorAction::Add {
            block_key: Box::new(zero_block),
            bridge_key: [0x11; 64],
        },
        ValidatorAction::Replace {
            block_key: Box::new(zero_block),
            bridge_key: [0x11; 64],
        },
    ] {
        let a = Amendment {
            chain: c.clone(),
            slot: 1,
            previous: Digest([7; 48]),
            body: AmendmentBody::Validator {
                id: six().ids[0],
                action,
            },
        };
        assert_eq!(a.encode(), Err(Error::InvalidKey));
    }
    // Also verify wire decode rejects raw Add (code 1) and Replace (code 2) with 2,592 zero bytes.
    for code in [1u8, 2u8] {
        let mut raw = c.encode();
        raw.extend_from_slice(&1u64.to_be_bytes());
        raw.extend_from_slice(&[7u8; 48]);
        raw.extend_from_slice(&[1, code]);
        raw.extend_from_slice(&six().ids[0].0);
        raw.extend_from_slice(&zero_block);
        raw.extend_from_slice(&[0x11; 64]);
        assert_eq!(Amendment::decode(&raw, &|_| true), Err(Error::InvalidKey));
    }

    // 2. StartValidator refuses all-zero block key and all-zero cobalt key.
    let (mut content, _) = real_start_content(&c);
    content.validators[0].public_key_for_blocks = zero_block;
    assert_eq!(content.validate(NOON), Err(Error::InvalidKey));
    let (mut content2, _) = real_start_content(&c);
    content2.validators[0].cobalt_public_key = zero_block;
    assert_eq!(content2.validate(NOON), Err(Error::InvalidKey));

    // 3. CommitteeInfo refuses all-zero block key.
    let bad_comm = CommitteeInfo::new(
        c.clone(),
        1,
        vec![CommitteeMember::with_former_id(
            "v1".into(),
            zero_block,
            [0x11; 64],
        )],
        Digest([0x33; 48]),
    );
    assert_eq!(bad_comm, Err(HandoverError::InvalidCommittee));

    // 4. Governance running committee refuses all-zero block key.
    let bad_member = GovernanceMember::new("v1".into(), zero_block, [0x11; 64]);
    let dec = CobaltNameDecision {
        digest: Digest([0x22; 48]),
        payer: [0x33; 32],
    };
    let bid = cobalt_name_batch_id(&c, &dec);
    let batch = CobaltNameBatch {
        decision: dec,
        batch_id: bid,
        profile_approval: ProfileApproval {
            nonce: 1,
            inclusion_height: 10,
            signatures: vec![GovernanceSignature {
                position: 0,
                signature: vec![0; 4_627],
            }],
        },
    };
    let mut st = CobaltState::default();
    assert_eq!(
        st.apply_name_decision(
            &c,
            10,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &batch,
            &[bad_member],
            true,
        ),
        Err(StartLedgerError::InvalidCommittee)
    );
}

#[test]
fn cobalt_state_row_67_matches_exact_sbk1_vector_and_rejects_malformed_rows() {
    // Exact tag 67 (0x43) base-row vector from docs/specs/chain-state-v1.md Appendix A.
    let vec_state = CobaltState::with_next_for_sbk1_vector(Digest([0xff; 48]));
    let vec_rows = vec_state.to_sbk1_rows();
    assert_eq!(vec_rows.len(), 1);
    let (key, val) = vec_rows.iter().next().unwrap();
    assert_eq!(key.as_slice(), &[0x43]);
    assert_eq!(
        std::str::from_utf8(val).unwrap(),
        r#"{"named":null,"parts":[],"complete":[],"next":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff","deferred":null,"active":null}"#
    );
    assert_eq!(
        bytes_to_hex(&sbk1_leaf(key, val)),
        "68ed458af2a61b872e35145a1c408b7ca9a265ef9f2f95471e264d0527115334821ef0a8cfa3dde4ae5e44c90e177a7f"
    );
    // Without the matching complete row, from_sbk1_rows refuses dangling `next`.
    assert!(CobaltState::from_sbk1_rows(&vec_rows).is_err());

    // Empty state omits both labelled JSON and SBK1 rows.
    let empty = CobaltState::default();
    assert_eq!(empty.to_labelled_json(), None);
    assert!(empty.to_sbk1_rows().is_empty());
    assert_eq!(
        CobaltState::from_sbk1_rows(&BTreeMap::new())
            .unwrap()
            .verify_for_chain(&chain(), &check_cobalt_coin_key)
            .unwrap(),
        empty
    );

    // State with ONLY completed content (built via verified transitions) omits the
    // unsuffixed [0x43] SBK1 record while keeping its [0x43 || digest_hex(96)] row!
    let c = chain();
    let (running, signers_5) = six_running_committee();
    let sample_bytes = b"raw-start-bytes".to_vec();
    let d = Digest(
        hash_bytes(START_CONTENT_TAG, &sample_bytes)
            .try_into()
            .unwrap(),
    );
    let payer = [0xaa; 32];
    let mut complete_only = CobaltState::default();
    let dec = CobaltNameDecision { digest: d, payer };
    let bid = cobalt_name_batch_id(&c, &dec);
    let unsigned = cobalt_name_unsigned_batch_json(&dec, bid);
    let batch = CobaltNameBatch {
        decision: dec,
        batch_id: bid,
        profile_approval: sign_governance(&c, 10, 1, &unsigned, &running, &signers_5),
    };
    complete_only
        .apply_name_decision(
            &c,
            10,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &batch,
            &running,
            true,
        )
        .unwrap();
    assert!(complete_only
        .apply_start_part(
            11,
            payer,
            StartPart {
                digest: d,
                index: 0,
                count: 1,
                chunk: sample_bytes.clone(),
            },
            true,
        )
        .unwrap());
    let sbk1 = complete_only.to_sbk1_rows();
    assert!(!sbk1.contains_key(&vec![COBALT_STATE_TAG]));
    assert_eq!(sbk1.len(), 1);
    let expected_key = [vec![0x43], bytes_to_hex(&d.0).into_bytes()].concat();
    assert!(sbk1.contains_key(&expected_key));
    assert_eq!(
        CobaltState::from_sbk1_rows(&sbk1)
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key)
            .unwrap(),
        complete_only
    );
    let labelled = complete_only.to_labelled_json().unwrap();
    assert_eq!(
        CobaltState::from_labelled_json(&labelled)
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key)
            .unwrap(),
        complete_only
    );

    // Point 1: `from_labelled_json` and `from_sbk1_rows` return `LoadedCobaltState` (which
    // cannot be turned into a `StartBlock` or advanced), and `verify_for_chain` MUST reject
    // an unapproved `complete[d]` + `next = d` whose start content has a broken `first_view`
    // signature AND/OR a 96-zero-byte coin key!
    {
        let (good_content, _) = real_start_content(&c);
        let good_raw = good_content.encode().unwrap();
        // (i) Corrupt 1 bit in validator 0's `first_view` signature while leaving digest valid:
        let mut forged_sig_content = good_content.clone();
        let mut bad_view_bytes = forged_sig_content.validators[0].first_view.encode();
        let last = bad_view_bytes.len() - 1;
        bad_view_bytes[last] ^= 0x01;
        forged_sig_content.validators[0].first_view =
            SignedTrustView::decode_approved_unchecked(&bad_view_bytes).unwrap();
        let forged_sig_raw = forged_sig_content.encode().unwrap();
        let forged_sig_digest = Digest(
            hash_bytes(START_CONTENT_TAG, &forged_sig_raw)
                .try_into()
                .unwrap(),
        );
        let forged_sig_hex = bytes_to_hex(&forged_sig_digest.0);
        let forged_sig_json = format!(
            r#"{{"named":null,"parts":[],"complete":[["{forged_sig_hex}","{}"]],"next":"{forged_sig_hex}","deferred":null,"active":null}}"#,
            bytes_to_hex(&forged_sig_raw)
        );
        let loaded_forged_sig =
            CobaltState::from_labelled_json(forged_sig_json.as_bytes()).unwrap();
        assert!(matches!(
            loaded_forged_sig.verify_for_chain(&c, &check_cobalt_coin_key),
            Err(StartLedgerError::InvalidStartContent(_))
        ));
        let loaded_forged_sig_sbk1 = CobaltState::from_sbk1_rows(
            &CobaltState::from_labelled_json(forged_sig_json.as_bytes())
                .unwrap()
                .to_sbk1_rows(),
        )
        .unwrap();
        assert!(matches!(
            loaded_forged_sig_sbk1.verify_for_chain(&c, &check_cobalt_coin_key),
            Err(StartLedgerError::InvalidStartContent(_))
        ));

        // (ii) Replace coin key 0's 96 bytes (and leading commitment point) with 96 zero bytes:
        let orig_pk = good_content.coin_keys[0].public_key.as_bytes();
        let mut zero_coin_raw = good_raw;
        let mut replaced = 0usize;
        let mut pos = 0usize;
        while pos + 96 <= zero_coin_raw.len() {
            if &zero_coin_raw[pos..pos + 96] == orig_pk {
                zero_coin_raw[pos..pos + 96].fill(0);
                replaced += 1;
                pos += 96;
            } else {
                pos += 1;
            }
        }
        assert!(replaced >= 2, "expected public key and commitment[0] bytes");
        let zero_coin_digest = Digest(
            hash_bytes(START_CONTENT_TAG, &zero_coin_raw)
                .try_into()
                .unwrap(),
        );
        let zero_coin_hex = bytes_to_hex(&zero_coin_digest.0);
        let zero_coin_json = format!(
            r#"{{"named":null,"parts":[],"complete":[["{zero_coin_hex}","{}"]],"next":"{zero_coin_hex}","deferred":null,"active":null}}"#,
            bytes_to_hex(&zero_coin_raw)
        );
        let loaded_zero_coin = CobaltState::from_labelled_json(zero_coin_json.as_bytes()).unwrap();
        assert!(matches!(
            loaded_zero_coin.verify_for_chain(&c, &check_cobalt_coin_key),
            Err(StartLedgerError::InvalidStartContent(_))
        ));
    }

    // Tampered complete row (digest key does not match bytes) MUST be rejected!
    let mut bad_complete_sbk1 = sbk1.clone();
    bad_complete_sbk1.insert(expected_key, br#""deadbeef""#.to_vec());
    assert_eq!(
        CobaltState::from_sbk1_rows(&bad_complete_sbk1),
        Err(StartLedgerError::ContentDigestMismatch)
    );
    let bad_labelled = format!(
        r#"{{"named":null,"parts":[],"complete":[["{}","deadbeef"]],"next":null,"deferred":null,"active":null}}"#,
        bytes_to_hex(&[0xab; 48])
    );
    assert_eq!(
        CobaltState::from_labelled_json(bad_labelled.as_bytes()),
        Err(StartLedgerError::ContentDigestMismatch)
    );

    // Reading rows back MUST refuse:
    // (a) empty staged chunks (`chunks: []`)
    let payer_hex = bytes_to_hex(&payer);
    let d_hex = bytes_to_hex(&d.0);
    let empty_parts_base = format!(
        r#"{{"named":{{"digest":"{d_hex}","payer":"{payer_hex}","progress_height":11,"maximum":1}},"parts":[[["{payer_hex}","{d_hex}"],{{"first_height":11,"count":2,"chunks":[]}}]],"complete":[],"next":null,"deferred":null,"active":null}}"#
    );
    assert!(CobaltState::from_labelled_json(empty_parts_base.as_bytes()).is_err());
    let mut empty_parts_sbk1 = BTreeMap::new();
    empty_parts_sbk1.insert(vec![0x43], empty_parts_base.as_bytes().to_vec());
    assert!(CobaltState::from_sbk1_rows(&empty_parts_sbk1).is_err());

    // (b) mismatched parts key (payer/digest differs from `named`)
    let other_payer_hex = bytes_to_hex(&[0xbb; 32]);
    let mismatch_base = format!(
        r#"{{"named":{{"digest":"{d_hex}","payer":"{payer_hex}","progress_height":11,"maximum":1}},"parts":[[["{other_payer_hex}","{d_hex}"],{{"first_height":11,"count":2,"chunks":[]}}]],"complete":[],"next":null,"deferred":null,"active":null}}"#
    );
    let full_chunk_json = format!("\"{}\"", bytes_to_hex(&vec![0x55; START_PART_CHUNK_BYTES]));
    let mismatch_chunk_key = [
        vec![0x43],
        other_payer_hex.as_bytes().to_vec(),
        d_hex.as_bytes().to_vec(),
        b"0000".to_vec(),
    ]
    .concat();
    let mut mismatch_sbk1 = BTreeMap::new();
    mismatch_sbk1.insert(vec![0x43], mismatch_base.into_bytes());
    mismatch_sbk1.insert(mismatch_chunk_key, full_chunk_json.into_bytes());
    assert!(CobaltState::from_sbk1_rows(&mismatch_sbk1).is_err());

    // (c) wrong staged chunk length (!= 393_216 bytes) in BOTH SBK1 and labelled JSON!
    let short_chunk_key = [
        vec![0x43],
        payer_hex.as_bytes().to_vec(),
        d_hex.as_bytes().to_vec(),
        b"0000".to_vec(),
    ]
    .concat();
    let mut short_sbk1 = BTreeMap::new();
    short_sbk1.insert(vec![0x43], empty_parts_base.as_bytes().to_vec());
    short_sbk1.insert(short_chunk_key, br#""aabbccdd""#.to_vec());
    assert_eq!(
        CobaltState::from_sbk1_rows(&short_sbk1),
        Err(StartLedgerError::InvalidChunkLength)
    );
    let short_labelled = format!(
        r#"{{"named":{{"digest":"{d_hex}","payer":"{payer_hex}","progress_height":11,"maximum":1}},"parts":[[["{payer_hex}","{d_hex}"],{{"first_height":11,"count":2,"chunks":["aabbccdd"]}}]],"complete":[],"next":null,"deferred":null,"active":null}}"#
    );
    assert_eq!(
        CobaltState::from_labelled_json(short_labelled.as_bytes()),
        Err(StartLedgerError::InvalidChunkLength)
    );

    // (d) orphan chunk without naming / base row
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
fn blk6_naming_live_eviction_multipart_upload_expiry_deferred_block_c_post_c_and_restart() {
    let c = chain();
    let (content, _) = real_start_content(&c);
    let raw = content.encode().unwrap();
    let digest = content.digest();
    let payer_a = [0xaa; 32];
    let payer_b = [0xbb; 32];
    let (running, signers_5) = six_running_committee();
    let signers_4 = &signers_5[..4];

    let mut state = CobaltState::default();

    // 1. Cheap checks BEFORE signatures:
    // - Out-of-order / out-of-bounds signer positions & wrong signature lengths rejected before verify.
    let dec_a = CobaltNameDecision {
        digest,
        payer: payer_a,
    };
    let name_batch_id = cobalt_name_batch_id(&c, &dec_a);
    let name_unsigned = cobalt_name_unsigned_batch_json(&dec_a, name_batch_id);
    let mut bad_order = CobaltNameBatch {
        decision: dec_a.clone(),
        batch_id: name_batch_id,
        profile_approval: sign_governance(&c, 100, 1, &name_unsigned, &running, &signers_5),
    };
    bad_order.profile_approval.signatures.swap(0, 1);
    assert_eq!(
        state.apply_name_decision(
            &c,
            100,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &bad_order,
            &running,
            true,
        ),
        Err(StartLedgerError::InvalidSignature)
    );
    let mut bad_bound = CobaltNameBatch {
        decision: dec_a.clone(),
        batch_id: name_batch_id,
        profile_approval: sign_governance(&c, 100, 1, &name_unsigned, &running, &signers_5),
    };
    bad_bound.profile_approval.signatures[4].position = 99;
    assert_eq!(
        state.apply_name_decision(
            &c,
            100,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &bad_bound,
            &running,
            true,
        ),
        Err(StartLedgerError::InvalidSignature)
    );
    // - Insufficient quorum (4/6) and FastPay not running rejected.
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
    // - apply_start_decision rejects missing content BEFORE verifying governance signatures!
    let missing_bid = cobalt_start_batch_id(&c, digest);
    let bogus_sig_start = CobaltStartBatch {
        digest,
        batch_id: missing_bid,
        profile_approval: ProfileApproval {
            nonce: 1,
            inclusion_height: 100,
            signatures: vec![], // invalid quorum, but ContentNotFound must trigger FIRST!
        },
    };
    assert_eq!(
        state.apply_start_decision(
            &c,
            100,
            NOON,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &bogus_sig_start,
            &running,
            &running,
            CommitteeTarget::Next,
            true,
            &check_cobalt_coin_key,
        ),
        Err(StartLedgerError::ContentNotFound)
    );

    // 2. Valid naming at height 100, stage part 0 at height 101, then replace payer_a with
    // payer_b at height 105 (WELL BEFORE 1,024-block expiry!) and prove live chunks are evicted!
    let name_batch_1 = CobaltNameBatch {
        decision: dec_a,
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
    assert!(!state
        .apply_start_part(101, payer_a, part0.clone(), true)
        .unwrap());
    assert_eq!(state.parts().len(), 1);
    assert!(state.parts().contains_key(&(payer_a, digest)));

    // Replace payer at height 105 (only 4 blocks after progress_height = 101, NOT expired!):
    // old payer's live staged chunks MUST be evicted immediately and maximum reset to 0!
    let dec_b = CobaltNameDecision {
        digest,
        payer: payer_b,
    };
    let name_b_id = cobalt_name_batch_id(&c, &dec_b);
    let name_b_unsigned = cobalt_name_unsigned_batch_json(&dec_b, name_b_id);
    let name_b_batch = CobaltNameBatch {
        decision: dec_b.clone(),
        batch_id: name_b_id,
        profile_approval: sign_governance(&c, 105, 2, &name_b_unsigned, &running, &signers_5),
    };
    state
        .apply_name_decision(
            &c,
            105,
            1,
            GovernanceHashAlgorithm::Sha3_384,
            &name_b_batch,
            &running,
            true,
        )
        .unwrap();
    assert!(
        state.parts().is_empty(),
        "replacing payer before expiry must actively evict old staged chunks"
    );
    assert_eq!(
        state.named(),
        Some(&CobaltNaming {
            digest,
            payer: payer_b,
            progress_height: 105,
            maximum: 0,
        })
    );

    // 3. Multi-part upload of 3 parts (2 full 393,216-byte chunks + 1 final partial chunk)
    // with mid-upload SBK1 restart, failed restart preservation, and 1,024-block self-expiry!
    let mut big_blob = vec![0x42u8; START_PART_CHUNK_BYTES * 2 + 1_234];
    big_blob[0] = 0x01;
    big_blob[START_PART_CHUNK_BYTES] = 0x02;
    big_blob[START_PART_CHUNK_BYTES * 2] = 0x03;
    let big_digest = Digest(hash_bytes(START_CONTENT_TAG, &big_blob).try_into().unwrap());
    let dec_big = CobaltNameDecision {
        digest: big_digest,
        payer: payer_a,
    };
    let big_bid = cobalt_name_batch_id(&c, &dec_big);
    let big_unsigned = cobalt_name_unsigned_batch_json(&dec_big, big_bid);
    let big_name_batch = CobaltNameBatch {
        decision: dec_big,
        batch_id: big_bid,
        profile_approval: sign_governance(&c, 110, 3, &big_unsigned, &running, &signers_5),
    };
    state
        .apply_name_decision(
            &c,
            110,
            2,
            GovernanceHashAlgorithm::Sha3_384,
            &big_name_batch,
            &running,
            true,
        )
        .unwrap();

    // Send part 0 at height 111, part 1 at height 112.
    assert!(!state
        .apply_start_part(
            111,
            payer_a,
            StartPart {
                digest: big_digest,
                index: 0,
                count: 3,
                chunk: big_blob[..START_PART_CHUNK_BYTES].to_vec(),
            },
            true,
        )
        .unwrap());
    assert!(!state
        .apply_start_part(
            112,
            payer_a,
            StartPart {
                digest: big_digest,
                index: 1,
                count: 3,
                chunk: big_blob[START_PART_CHUNK_BYTES..START_PART_CHUNK_BYTES * 2].to_vec(),
            },
            true,
        )
        .unwrap());
    assert_eq!(state.named().unwrap().maximum, 2);
    assert_eq!(state.named().unwrap().progress_height, 112);

    // Round-trip mid-upload state through BOTH SBK1 and labelled JSON!
    let mid_sbk1 = state.to_sbk1_rows();
    assert_eq!(mid_sbk1.len(), 3); // base row + chunk 0000 + chunk 0001
    let mut reloaded_mid = CobaltState::from_sbk1_rows(&mid_sbk1)
        .unwrap()
        .verify_for_chain(&c, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(reloaded_mid, state);
    assert_eq!(
        CobaltState::from_labelled_json(&state.to_labelled_json().unwrap())
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key)
            .unwrap(),
        state
    );

    // Small item: `StartLedgerError::ContentTooLarge` when 171 parts exceed 64 MiB (67,108,864 bytes):
    // 170 * 393,216 = 66,846,720 bytes; adding 262,145 bytes hits 67,108,865 > MAX_START_CONTENT_BYTES!
    {
        let huge_digest = Digest([0xfe; 48]);
        let mut huge_state = CobaltState::default();
        let huge_dec = CobaltNameDecision {
            digest: huge_digest,
            payer: payer_a,
        };
        let huge_bid = cobalt_name_batch_id(&c, &huge_dec);
        let huge_unsigned = cobalt_name_unsigned_batch_json(&huge_dec, huge_bid);
        let huge_batch = CobaltNameBatch {
            decision: huge_dec,
            batch_id: huge_bid,
            profile_approval: sign_governance(&c, 200, 1, &huge_unsigned, &running, &signers_5),
        };
        huge_state
            .apply_name_decision(
                &c,
                200,
                0,
                GovernanceHashAlgorithm::Sha3_384,
                &huge_batch,
                &running,
                true,
            )
            .unwrap();
        let full_chunk = vec![0x42; START_PART_CHUNK_BYTES];
        for idx in 0..170u16 {
            assert!(!huge_state
                .apply_start_part(
                    201,
                    payer_a,
                    StartPart {
                        digest: huge_digest,
                        index: idx,
                        count: MAX_START_PARTS,
                        chunk: full_chunk.clone(),
                    },
                    true,
                )
                .unwrap());
        }
        assert_eq!(
            huge_state.apply_start_part(
                201,
                payer_a,
                StartPart {
                    digest: huge_digest,
                    index: 170,
                    count: MAX_START_PARTS,
                    chunk: vec![0x42; 262_145],
                },
                true,
            ),
            Err(StartLedgerError::ContentTooLarge)
        );
    }

    // Failed index-0 restart (count = 1, wrong digest) MUST leave the existing 2 staged
    // chunks, count = 3, and progress_height = 112 completely intact!
    assert_eq!(
        reloaded_mid.apply_start_part(
            112,
            payer_a,
            StartPart {
                digest: big_digest,
                index: 0,
                count: 1,
                chunk: b"bad restart bytes".to_vec(),
            },
            true,
        ),
        Err(StartLedgerError::ContentDigestMismatch)
    );
    assert_eq!(reloaded_mid.parts()[&(payer_a, big_digest)].count, 3);
    assert_eq!(reloaded_mid.parts()[&(payer_a, big_digest)].chunks.len(), 2);
    assert_eq!(reloaded_mid.named().unwrap().progress_height, 112);

    // Valid BLK-6 restart to a SMALLER declared count (count = 2 while retained maximum = 2)
    // MUST round-trip cleanly through BOTH SBK1 and labelled JSON!
    let mut smaller_restart = reloaded_mid.clone();
    assert!(!smaller_restart
        .apply_start_part(
            113,
            payer_a,
            StartPart {
                digest: big_digest,
                index: 0,
                count: 2,
                chunk: vec![0x77; START_PART_CHUNK_BYTES],
            },
            true,
        )
        .unwrap());
    assert_eq!(smaller_restart.named().unwrap().maximum, 2);
    assert_eq!(smaller_restart.parts()[&(payer_a, big_digest)].count, 2);
    assert_eq!(
        smaller_restart.parts()[&(payer_a, big_digest)].chunks.len(),
        1
    );
    let smaller_sbk1 = smaller_restart.to_sbk1_rows();
    assert_eq!(
        CobaltState::from_sbk1_rows(&smaller_sbk1)
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key)
            .unwrap(),
        smaller_restart
    );
    assert_eq!(
        CobaltState::from_labelled_json(&smaller_restart.to_labelled_json().unwrap())
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key)
            .unwrap(),
        smaller_restart
    );

    // Test `apply_start_part` enforcing 1,024-block expiry ITSELF on a clone without
    // calling `expire_upload_before_block` first (112 + 1_024 = 1_136)!
    let mut expired_probe = reloaded_mid.clone();
    assert_eq!(
        expired_probe.apply_start_part(
            112 + START_UPLOAD_EXPIRY_BLOCKS,
            payer_a,
            StartPart {
                digest: big_digest,
                index: 2,
                count: 3,
                chunk: big_blob[START_PART_CHUNK_BYTES * 2..].to_vec(),
            },
            true,
        ),
        Err(StartLedgerError::NoActiveNaming)
    );
    assert!(expired_probe.named().is_none());
    assert!(expired_probe.parts().is_empty());

    // Complete part 2 at height 113 on the reloaded mid-upload state -> assembles exact big_blob!
    assert!(reloaded_mid
        .apply_start_part(
            113,
            payer_a,
            StartPart {
                digest: big_digest,
                index: 2,
                count: 3,
                chunk: big_blob[START_PART_CHUNK_BYTES * 2..].to_vec(),
            },
            true,
        )
        .unwrap());
    assert!(reloaded_mid.named().is_none());
    assert!(reloaded_mid.parts().is_empty());
    assert_eq!(reloaded_mid.complete().get(&big_digest), Some(&big_blob));
    state = reloaded_mid;

    // Cheap check BEFORE signatures on apply_name_decision: AlreadyCompleted triggers even
    // with empty invalid signatures!
    let bogus_rename = CobaltNameBatch {
        decision: CobaltNameDecision {
            digest: big_digest,
            payer: payer_b,
        },
        batch_id: Digest([0x99; 48]), // even before batch_id/sig checks!
        profile_approval: ProfileApproval {
            nonce: 999,
            inclusion_height: 114,
            signatures: vec![],
        },
    };
    assert_eq!(
        state.apply_name_decision(
            &c,
            114,
            3,
            GovernanceHashAlgorithm::Sha3_384,
            &bogus_rename,
            &running,
            true,
        ),
        Err(StartLedgerError::AlreadyCompleted)
    );

    // 4. Upload real StartContent and exercise `CommitteeTarget::Deferred`!
    let deferred_out = upload_and_approve_content(
        &mut state,
        &c,
        &raw,
        digest,
        payer_b,
        &running,
        &signers_5,
        120,
        3,
        CommitteeTarget::Deferred,
    );
    assert_eq!(deferred_out.target, CommitteeTarget::Deferred);
    assert_eq!(state.next(), None);
    assert_eq!(state.deferred(), Some(digest));

    // Discard Deferred approval, re-approve for Deferred, then promote Deferred -> Next on a
    // non-C handover (`NoCobaltStart`)!
    assert!(state.discard_start_approval(CommitteeTarget::Deferred));
    assert_eq!(state.deferred(), None);
    let reapprove_bid = cobalt_start_batch_id(&c, digest);
    let reapprove_unsigned = cobalt_start_unsigned_batch_json(digest, reapprove_bid);
    let reapprove_batch = CobaltStartBatch {
        digest,
        batch_id: reapprove_bid,
        profile_approval: sign_governance(&c, 125, 6, &reapprove_unsigned, &running, &signers_5),
    };
    // Mismatched bridge key in target committee must be rejected (COB-21 (3)).
    let mut bad_target = running.clone();
    bad_target[0].bridge_key[0] ^= 0xff;
    assert_eq!(
        state.apply_start_decision(
            &c,
            125,
            NOON,
            5,
            GovernanceHashAlgorithm::Sha3_384,
            &reapprove_batch,
            &running,
            &bad_target,
            CommitteeTarget::Deferred,
            true,
            &check_cobalt_coin_key,
        ),
        Err(StartLedgerError::CommitteeMismatch)
    );
    state
        .apply_start_decision(
            &c,
            125,
            NOON,
            5,
            GovernanceHashAlgorithm::Sha3_384,
            &reapprove_batch,
            &running,
            &running,
            CommitteeTarget::Deferred,
            true,
            &check_cobalt_coin_key,
        )
        .unwrap();
    assert_eq!(state.deferred(), Some(digest));
    assert_eq!(
        state.advance_handover(130, NOON).unwrap(),
        HandoverStartOutcome::NoCobaltStart
    );
    assert_eq!(state.next(), Some(digest));
    assert_eq!(state.deferred(), None);

    // 5. Block C handover checks `W + D < X` atomically (rejecting X <= W + D)!
    assert_eq!(
        state.advance_handover(140, W + D),
        Err(StartLedgerError::InvalidTime)
    );
    assert_eq!(state.next(), Some(digest));
    assert!(state.active().is_none());

    // Execute Block C handover and prove ZERO BLS pairings run on installation!
    let _ = take_coin_pairings();
    let x_c = NOON + 7_500;
    let HandoverStartOutcome::StartedCobalt(installed) = state.advance_handover(140, x_c).unwrap()
    else {
        panic!("expected Block C start");
    };
    let block_c_id = Digest([0x77; 48]);
    let start_block = CobaltState::to_start_block(&installed, block_c_id).unwrap();
    assert_eq!(
        take_coin_pairings(),
        0,
        "Block C installation must not repeat BLS pairings"
    );
    assert_eq!(installed.height(), 140);
    assert_eq!(installed.z_ms(), NOON - W);
    assert_eq!(installed.first_time(), NOON + STEP);
    assert!(state.named().is_none());
    assert!(state.parts().is_empty());
    assert!(state.complete().is_empty());
    assert!(state.next().is_none());
    assert!(state.deferred().is_none());

    // Point 5: apply_post_c_block MUST refuse a missing Block C predecessor ID before set_block_c_predecessor!
    let dummy_empty = CobaltBlock {
        height: 1,
        x_ms: start_block.first_check_t_ms() + W,
        fields: CobaltBlockFields {
            z_ms: start_block.first_check_t_ms(),
            listed: vec![],
        },
    };
    assert!(matches!(
        state.apply_post_c_block(&dummy_empty, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::Encoding(_))
    ));

    state.set_block_c_predecessor(block_c_id).unwrap();
    assert_eq!(
        state.set_block_c_predecessor(block_c_id),
        Err(StartLedgerError::PredecessorAlreadySet)
    );

    // 6. Restart right after Block C: verify_for_chain + rebuild_start_block reproduces
    //    StartBlock with 0 BLS pairings!
    let c_sbk1 = state.to_sbk1_rows();
    let restarted_at_c = CobaltState::from_sbk1_rows(&c_sbk1)
        .unwrap()
        .verify_for_chain(&c, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(restarted_at_c, state);
    let _ = take_coin_pairings();
    let rebuilt_at_c = restarted_at_c
        .rebuild_start_block(&c, x_c, block_c_id, digest, &raw, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(
        take_coin_pairings(),
        0,
        "rebuild_start_block must not repeat BLS pairings"
    );
    assert_eq!(rebuilt_at_c.x_ms, start_block.x_ms);
    assert_eq!(rebuilt_at_c.z_ms, start_block.z_ms);
    assert_eq!(rebuilt_at_c.id, start_block.id);
    assert_eq!(
        rebuilt_at_c.first_check_t_ms(),
        start_block.first_check_t_ms()
    );
    assert_eq!(rebuilt_at_c.content.encode(), start_block.content.encode());

    // Point 1 (active): corrupting `active` (broken first_view sig, 96-zero coin key,
    // or zero block key) MUST be rejected by `verify_for_chain`!
    {
        let c_labelled = String::from_utf8(state.to_labelled_json().unwrap()).unwrap();
        let active = state.active().unwrap();
        // (a) Corrupt validator 0's `first_view` signature in `active`:
        let v0 = active.validators.values().next().unwrap();
        let mut bad_view = v0.view.clone();
        let last = bad_view.len() - 1;
        bad_view[last] ^= 0x01;
        let bad_active_sig = c_labelled.replace(&bytes_to_hex(&v0.view), &bytes_to_hex(&bad_view));
        assert!(matches!(
            CobaltState::from_labelled_json(bad_active_sig.as_bytes())
                .unwrap()
                .verify_for_chain(&c, &check_cobalt_coin_key),
            Err(StartLedgerError::InvalidStartContent(_))
        ));
        // (b) Replace validator 0's block key with 2,592 zero bytes in `active`:
        let bad_active_block_key = c_labelled.replace(
            &bytes_to_hex(v0.block.as_ref()),
            &bytes_to_hex(&[0u8; 2592]),
        );
        assert!(matches!(
            CobaltState::from_labelled_json(bad_active_block_key.as_bytes())
                .unwrap()
                .verify_for_chain(&c, &check_cobalt_coin_key),
            Err(StartLedgerError::InvalidStartContent(_))
        ));
        // (c) Replace coin key 0 with 96 zero bytes (rejected immediately at parse) AND
        //     with a non-subgroup G2 point that passes header bits (rejected at `verify_for_chain`)!
        let pk0 = active.coins.keys().next().unwrap();
        let bad_active_zero_coin =
            c_labelled.replace(&bytes_to_hex(pk0.as_bytes()), &bytes_to_hex(&[0u8; 96]));
        assert!(matches!(
            CobaltState::from_labelled_json(bad_active_zero_coin.as_bytes()),
            Err(StartLedgerError::InvalidStartContent(Error::InvalidKey))
        ));
        let mut fake_g2 = *pk0.as_bytes();
        fake_g2[95] ^= 0x01; // keeps valid compressed G2 header bits & sort order, fails subgroup check!
        let bad_active_g2_coin =
            c_labelled.replace(&bytes_to_hex(pk0.as_bytes()), &bytes_to_hex(&fake_g2));
        assert!(matches!(
            CobaltState::from_labelled_json(bad_active_g2_coin.as_bytes())
                .unwrap()
                .verify_for_chain(&c, &check_cobalt_coin_key),
            Err(StartLedgerError::InvalidStartContent(Error::InvalidKey))
        ));

        // (d) COB-21 (7): on `postfiat-testnet-1`, a cryptographically valid 5-validator
        //     `active` state MUST be rejected by `verify_for_chain`!
        let testnet_chain = Chain::new("postfiat-testnet-1", [0x11; 48], 2).unwrap();
        let sub5 = EssentialSubset::new(
            {
                let mut v = six().ids[..5].to_vec();
                v.sort();
                v
            },
            1,
            4,
        )
        .unwrap();
        let c5_0 = scalar(31);
        let c5_1 = scalar(37);
        let pk5 = CoinKey::new(c5_0.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
        let p5_1 = CoinKey::new(c5_1.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
        let mut active5_vals = Vec::new();
        for i in 0..5 {
            let tv = TrustView::new(
                testnet_chain.clone(),
                six().ids[i],
                1,
                1,
                vec![sub5.clone()],
            )
            .unwrap();
            active5_vals.push(StartValidator {
                cobalt_public_key: six().public[i],
                public_key_for_blocks: six().public[i],
                bridge_public_key: [i as u8 + 50; 64],
                ledger_name: format!("t5_{i}"),
                first_view: tv.sign(&six().keys[i]).unwrap(),
            });
        }
        active5_vals.sort_by_key(StartValidator::validator_id);
        let tn_content = StartContent {
            chain: testnet_chain.clone(),
            validators: active5_vals,
            coin_keys: vec![StartCoinKey {
                dealer: six().ids[0],
                public_key: pk5.clone(),
                subsets: vec![StartCoinSubset {
                    subset: sub5.clone(),
                    commitment: vec![pk5.clone(), p5_1.clone()],
                }],
            }],
            w_ms: W,
            d_ms: D,
        };
        let mut vals_json = String::from("[");
        for (idx, v) in tn_content.validators.iter().enumerate() {
            if idx > 0 {
                vals_json.push(',');
            }
            vals_json.push_str(&format!(
                r#"["{}",{{"name":"{}","cobalt":"{}","block":"{}","bridge":"{}","view":"{}"}}]"#,
                bytes_to_hex(&v.validator_id().0),
                v.ledger_name,
                bytes_to_hex(&v.cobalt_public_key),
                bytes_to_hex(&v.public_key_for_blocks),
                bytes_to_hex(&v.bridge_public_key),
                bytes_to_hex(&v.first_view.encode()),
            ));
        }
        vals_json.push(']');
        let sd5_hex = bytes_to_hex(&sub5.digest(&testnet_chain).0);
        let tn5_active_json = format!(
            r#"{{"named":null,"parts":[],"complete":[],"next":null,"deferred":null,"active":{{"start_height":140,"first_time":{},"W":{W},"D":{D},"Z":{},"last_slot":0,"predecessor":null,"pending":[],"switches":[],"settings":[],"coins":[["{}",{{"dealer":"{}","subsets":[["{}",{{"body":"{}","points":["{}","{}"]}}]]}}]],"validators":{vals_json}}}}}"#,
            NOON + STEP,
            NOON - W,
            bytes_to_hex(pk5.as_bytes()),
            bytes_to_hex(&six().ids[0].0),
            sd5_hex,
            bytes_to_hex(&sub5.encode()),
            bytes_to_hex(pk5.as_bytes()),
            bytes_to_hex(p5_1.as_bytes()),
        );
        let loaded_tn5 = CobaltState::from_labelled_json(tn5_active_json.as_bytes()).unwrap();
        assert_eq!(
            loaded_tn5.verify_for_chain(&testnet_chain, &check_cobalt_coin_key),
            Err(StartLedgerError::InvalidStartContent(Error::InvalidGenesis))
        );
    }

    // 7. Apply an EMPTY post-C block that advances Z while last_slot remains 0,
    //    and confirm rebuild_start_block still succeeds after restart!
    let mut replay = BlockReplayState::new(
        start_block.clone(),
        BTreeMap::from([("enable_feature_x".into(), false)]),
        BTreeMap::from([("max_memo".into(), 64), ("storage_price".into(), 100)]),
    )
    .unwrap();
    let t1 = start_block.first_check_t_ms();
    let empty_post_c = CobaltBlock {
        height: 1,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1, // advances Z past NOON - W while last_slot stays 0!
            listed: vec![],
        },
    };
    let eff0 = replay.apply_block(&empty_post_c).unwrap();
    state
        .apply_post_c_block(&empty_post_c, &eff0, &replay.waiting)
        .unwrap();
    assert_eq!(state.active().unwrap().last_slot, 0);
    assert_eq!(state.active().unwrap().z_ms, t1);
    let rebuilt_after_empty = state
        .rebuild_start_block(&c, x_c, block_c_id, digest, &raw, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(rebuilt_after_empty.id, block_c_id);
    assert_eq!(rebuilt_after_empty.z_ms, start_block.z_ms);

    // Point 5: apply_post_c_block MUST refuse:
    // (a) Z going backwards (t1 - STEP < active.z_ms)
    let state_before_bad = state.clone();
    let z_back = CobaltBlock {
        height: 2,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1 - STEP,
            listed: vec![],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&z_back, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidTime)
    );
    // (b) Z off the 15 s grid
    let z_off_grid = CobaltBlock {
        height: 2,
        x_ms: t1 + W + 1,
        fields: CobaltBlockFields {
            z_ms: t1 + 1,
            listed: vec![],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&z_off_grid, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidTime)
    );
    // (c) Slot gap (jumping straight to slot 2 when last_slot == 0)
    let gap_block = CobaltBlock {
        height: 2,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![ListedAmendment {
                time_ms: t1,
                amendment: Amendment {
                    chain: c.clone(),
                    slot: 2,
                    previous: block_c_id,
                    body: AmendmentBody::Setting {
                        name: "storage_price".into(),
                        value: 200,
                    },
                },
            }],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&gap_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    // (d) Wrong predecessor digest on slot 1
    let bad_pred_block = CobaltBlock {
        height: 2,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![ListedAmendment {
                time_ms: t1,
                amendment: Amendment {
                    chain: c.clone(),
                    slot: 1,
                    previous: Digest([0xee; 48]),
                    body: AmendmentBody::Setting {
                        name: "storage_price".into(),
                        value: 200,
                    },
                },
            }],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&bad_pred_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    assert_eq!(
        state, state_before_bad,
        "failed apply_post_c_block must leave state unchanged"
    );

    // 8. Apply a real post-C block (`apply_post_c_block`) with a held RuleSwitch (waiting),
    // an immediate Setting, a FastPay setting, and a RemoveCoinKey!
    let removed_key = start_block.content.coin_keys[0].public_key.clone();
    let removed_dealer = start_block.content.coin_keys[0].dealer;
    let a1 = Amendment {
        chain: c.clone(),
        slot: 1,
        previous: block_c_id,
        body: AmendmentBody::RemoveCoinKey {
            dealer: removed_dealer,
            key: removed_key.clone(),
        },
    };
    let a2 = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: a1.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: "storage_price".into(),
            value: 200,
        },
    };
    let a3 = Amendment {
        chain: c.clone(),
        slot: 3,
        previous: a2.digest().unwrap(),
        body: AmendmentBody::RuleSwitch {
            name: "enable_feature_x".into(),
            enabled: true,
        },
    };
    let post_c_1 = CobaltBlock {
        height: 2,
        x_ms: t1 + W + STEP, // a3 is held until t1 + W + D!
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: a1.clone(),
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: a2,
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: a3.clone(),
                },
            ],
        },
    };
    let eff1 = replay.apply_block(&post_c_1).unwrap();
    state
        .apply_post_c_block(&post_c_1, &eff1, &replay.waiting)
        .unwrap();
    let active1 = state.active().unwrap();
    assert_eq!(active1.z_ms, t1);
    assert_eq!(active1.last_slot, 3);
    assert_eq!(active1.predecessor, Some(a3.digest().unwrap()));
    assert!(!active1.coins.contains_key(&removed_key));
    assert_eq!(active1.coins.len(), 1);
    assert_eq!(active1.settings.get("storage_price"), Some(&200));
    assert_eq!(active1.pending.len(), 1);
    assert!(active1.pending.contains_key(&3));
    assert!(active1.switches.is_empty());

    // Block 3 activates the held RuleSwitch at t1 + W + D and clears `pending`!
    let post_c_2 = CobaltBlock {
        height: 3,
        x_ms: t1 + W + D,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![],
        },
    };
    let eff2 = replay.apply_block(&post_c_2).unwrap();
    state
        .apply_post_c_block(&post_c_2, &eff2, &replay.waiting)
        .unwrap();
    let active2 = state.active().unwrap();
    assert_eq!(active2.switches.get("enable_feature_x"), Some(&1));
    assert!(active2.pending.is_empty());

    // Point 2: Round-trip post-C state AFTER `RemoveCoinKey(K1)` through SBK1 & labelled JSON,
    // rebuild `StartBlock` from the stored original Block C start content (still carrying BOTH
    // K1 and K2!), and prove BOTH `BlockReplayState` replay of `C + 2` (`RemoveCoinKey(K1)`)
    // AND `SlotsEngine::from_stored_state` succeed cleanly!
    let post_sbk1 = state.to_sbk1_rows();
    let restarted_post = CobaltState::from_sbk1_rows(&post_sbk1)
        .unwrap()
        .verify_for_chain(&c, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(restarted_post, state);
    assert_eq!(
        CobaltState::from_labelled_json(&state.to_labelled_json().unwrap())
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key)
            .unwrap(),
        state
    );
    let _ = take_coin_pairings();
    let rebuilt_post = restarted_post
        .rebuild_start_block(&c, x_c, block_c_id, digest, &raw, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(take_coin_pairings(), 0);
    assert_eq!(rebuilt_post.id, block_c_id);
    assert_eq!(rebuilt_post.content.coin_keys.len(), 2);
    assert_eq!(rebuilt_post.content.validators.len(), 6);

    // Replay all post-C blocks (including C + 2 `RemoveCoinKey(K1)`) from `rebuilt_post`:
    let mut replay_rebuilt = BlockReplayState::new(
        rebuilt_post.clone(),
        BTreeMap::from([("enable_feature_x".into(), false)]),
        BTreeMap::from([("max_memo".into(), 64), ("storage_price".into(), 100)]),
    )
    .unwrap();
    replay_rebuilt.apply_block(&empty_post_c).unwrap();
    replay_rebuilt.apply_block(&post_c_1).unwrap();
    replay_rebuilt.apply_block(&post_c_2).unwrap();
    assert_eq!(replay_rebuilt.coin_keys.len(), 1);
    assert!(!replay_rebuilt.coin_keys.contains(&removed_key));

    // Also prove `SlotsEngine::from_stored_state` succeeds with slot 1 (`RemoveCoinKey(K1)`)
    // ratified & applied against `rebuilt_post.genesis(...)`:
    let owner_view = rebuilt_post.content.validators[0].first_view.view().clone();
    let owner_idx = six()
        .ids
        .iter()
        .position(|id| *id == owner_view.owner)
        .unwrap();
    let mut eng = SlotsEngine::new(
        owner_view,
        &six().keys[owner_idx],
        &six().public,
        rebuilt_post.genesis(RuleCatalog::default()),
        &check_cobalt_coin_key,
    )
    .unwrap();
    let v1 = Value {
        amendment_digest: a1.digest().unwrap(),
        time: t1,
    };
    eng.propose(a1.clone()).unwrap();
    eng.operator_yes(a1).unwrap();
    for peer in (0..6).filter(|&i| i != owner_idx) {
        eng.receive(&frame(
            peer,
            1,
            MessageBody::Accept {
                amendment_digest: v1.amendment_digest,
                time: v1.time,
            },
        ))
        .unwrap();
        eng.receive(&frame(
            peer,
            1,
            MessageBody::ValueFinish {
                round: 0,
                value: v1,
            },
        ))
        .unwrap();
        eng.receive(&frame(
            peer,
            1,
            BinaryMessage::Finish { bit: true }.into_body(0),
        ))
        .unwrap();
    }
    assert_eq!(eng.slot_state().applied_through, 1);
    assert!(!eng
        .slot_state()
        .coin_keys
        .contains(&(removed_dealer, removed_key)));
    let (restored_eng, _) = SlotsEngine::from_stored_state(
        rebuilt_post.genesis(RuleCatalog::default()),
        &six().keys[owner_idx],
        &six().public,
        &eng.stored_state(),
        &check_cobalt_coin_key,
    )
    .unwrap();
    assert_eq!(restored_eng.slot_state().applied_through, 1);
    assert_eq!(restored_eng.slot_state().coin_keys.len(), 1);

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
fn cob21_start_share_exact_2t_plus_1_mldsa_bls_duplicates_other_sizes_and_testnet_all_six() {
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

        let mut per_pos: Vec<Vec<Vec<u8>>> = vec![Vec::new(); 6];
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
                per_pos[pos].push(msg.encode(Some(&six().keys[signer_idx])).unwrap());
            }
        }
        per_pos
    };

    let testnet_by_pos = build_shares_for(&testnet, &content);
    let (other_content, _) = real_start_content(&other_chain);
    let other_by_pos = build_shares_for(&other_chain, &other_content);

    let take_k = |by_pos: &[Vec<Vec<u8>>], k: usize| -> Vec<Vec<u8>> {
        by_pos.iter().take(k).flatten().cloned().collect()
    };

    // 1. Exact 2t + 1 boundary on non-testnet chain (t = 1 => 2t + 1 = 3):
    //    2 fails, 3 PASSES!
    assert!(matches!(
        verify_start_shares(&other_content, &take_k(&other_by_pos, 2)),
        Err(StartShareError::InsufficientShares { .. })
    ));
    let exact_three = verify_start_shares(&other_content, &take_k(&other_by_pos, 3)).unwrap();
    assert!(exact_three.verified_counts.values().all(|&n| n == 3));

    // 2. Duplicate/double shares from the same 2 members NEVER satisfy threshold 3
    //    (and duplicate share is skipped before BLS pairing)!
    let mut doubled_two = take_k(&other_by_pos, 2);
    doubled_two.extend(take_k(&other_by_pos, 2));
    let _ = take_coin_pairings();
    assert!(matches!(
        verify_start_shares(&other_content, &doubled_two),
        Err(StartShareError::InsufficientShares { .. })
    ));
    // Only 4 unique shares (2 members * 2 keys), NOT 8!
    let pairings_with_dups = take_coin_pairings();
    let _ = verify_start_shares(&other_content, &take_k(&other_by_pos, 2));
    let pairings_unique = take_coin_pairings();
    assert_eq!(
        pairings_with_dups, pairings_unique,
        "duplicate shares must be skipped before BLS pairings"
    );

    // 3. Genuine ML-DSA and BLS failure tests using the EXACT VALID `place` and `sender`!
    // Take 2 good members + member 2 (pos=2, place=3):
    // (a) Corrupt 1 byte in member 2's ML-DSA-87 signature (valid place, valid BLS share):
    let mut bad_mldsa = take_k(&other_by_pos, 2);
    for mut f in other_by_pos[2].clone() {
        let last = f.len() - 1;
        f[last] ^= 0x01;
        bad_mldsa.push(f);
    }
    assert!(matches!(
        verify_start_shares(&other_content, &bad_mldsa),
        Err(StartShareError::InsufficientShares { .. })
    ));
    // (b) Corrupt member 2's BLS share while RE-SIGNING with member 2's real ML-DSA key
    //     and keeping member 2's exact valid `place = 3`!
    let mut bad_bls = take_k(&other_by_pos, 2);
    for key in &other_content.coin_keys {
        let sharing = &key.subsets[0];
        let subset_digest = sharing.subset.digest(&other_chain);
        let tag = start_coin_tag(&other_chain, &key.public_key);
        let member_id = sharing.subset.members()[2];
        let signer_idx = six().ids.iter().position(|id| *id == member_id).unwrap();
        let wrong_bls_share = small_linear_share(99, 1, 3).sign_tag(&tag.0).unwrap();
        let msg = Message {
            chain: other_chain.clone(),
            sender: member_id,
            slot: 0,
            body: MessageBody::Share {
                tag,
                public_key: key.public_key.clone(),
                subset_digest,
                place: 3, // exact valid place for member 2!
                share: wrong_bls_share,
            },
        };
        bad_bls.push(msg.encode(Some(&six().keys[signer_idx])).unwrap());
    }
    assert!(matches!(
        verify_start_shares(&other_content, &bad_bls),
        Err(StartShareError::InsufficientShares { .. })
    ));

    // Point 3: `verify_start_shares` runs `check_content` (not just `check_layout`) so
    // a zero block key, an unknown dealer, or a forged `first_view` signature is rejected!
    {
        let valid_three = take_k(&other_by_pos, 3);
        // (a) Zero block key:
        let mut zero_bk = other_content.clone();
        zero_bk.validators[0].public_key_for_blocks = [0u8; 2592];
        assert!(matches!(
            verify_start_shares(&zero_bk, &valid_three),
            Err(StartShareError::InvalidContent(_))
        ));
        // (b) Unknown dealer:
        let mut bad_dealer = other_content.clone();
        bad_dealer.coin_keys[0].dealer = ValidatorId([0xee; 32]);
        assert!(matches!(
            verify_start_shares(&bad_dealer, &valid_three),
            Err(StartShareError::InvalidContent(_))
        ));
        // (c) Forged `first_view` signature:
        let mut forged_view = other_content.clone();
        let mut vbytes = forged_view.validators[0].first_view.encode();
        let last = vbytes.len() - 1;
        vbytes[last] ^= 0x01;
        forged_view.validators[0].first_view =
            SignedTrustView::decode_approved_unchecked(&vbytes).unwrap();
        assert!(matches!(
            verify_start_shares(&forged_view, &valid_three),
            Err(StartShareError::InvalidContent(_))
        ));

        // Raw-header pre-filter skips invalid slot, wrong tag, unknown sender, and duplicate
        // frames BEFORE BLS G1 parsing (even when share bytes are invalid BLS G1 `[0xff; 48]`):
        let mut bad_slot_frame = valid_three[0].clone();
        let chain_len = other_chain.encode().len();
        bad_slot_frame[4 + chain_len + 32..4 + chain_len + 40].copy_from_slice(&1u64.to_be_bytes());
        bad_slot_frame[4 + chain_len + 235..4 + chain_len + 283].fill(0xff);
        let mut bad_tag_frame = valid_three[0].clone();
        bad_tag_frame[4 + chain_len + 41] ^= 0x01;
        bad_tag_frame[4 + chain_len + 235..4 + chain_len + 283].fill(0xff);
        let mut bad_sender_frame = valid_three[0].clone();
        bad_sender_frame[4 + chain_len..4 + chain_len + 32].fill(0xee);
        bad_sender_frame[4 + chain_len + 235..4 + chain_len + 283].fill(0xff);
        let mut dup_corrupt_g1 = valid_three[0].clone();
        dup_corrupt_g1[4 + chain_len + 235..4 + chain_len + 283].fill(0xff);
        let mut mixed = vec![bad_slot_frame, bad_tag_frame, bad_sender_frame];
        mixed.extend(valid_three);
        mixed.push(dup_corrupt_g1);
        let _ = take_coin_pairings();
        let ok = verify_start_shares(&other_content, &mixed).unwrap();
        assert!(ok.verified_counts.values().all(|&n| n == 3));
        assert_eq!(take_coin_pairings(), 6);
    }

    // 4. Other committee size: 7 validators, t = 2, q = 6 => 2t + 1 = 5 (4 fails, 5 passes)!
    let mut kps7 = Vec::new();
    let mut ids7 = Vec::new();
    for i in 0..7u8 {
        let kp = signature::keygen_from_seed(MlDsa87, &[200 + i; 32]).unwrap();
        let id = ValidatorId::from_public_key(&kp.public_key).unwrap();
        ids7.push(id);
        kps7.push((id, kp));
    }
    ids7.sort();
    let sub7 = EssentialSubset::new(ids7.clone(), 2, 6).unwrap();
    let mut vals7 = Vec::new();
    for (i, (id, kp)) in kps7.iter().enumerate() {
        let pk: PublicKey = kp.public_key.as_slice().try_into().unwrap();
        let tv = TrustView::new(other_chain.clone(), *id, 1, 1, vec![sub7.clone()]).unwrap();
        vals7.push(StartValidator {
            cobalt_public_key: pk,
            public_key_for_blocks: pk,
            bridge_public_key: [i as u8 + 20; 64],
            ledger_name: format!("s7_{i}"),
            first_view: tv.sign(kp).unwrap(),
        });
    }
    vals7.sort_by_key(StartValidator::validator_id);
    // Degree t = 2 polynomial: f(x) = 7 + 3x + 2x^2
    let c0 = scalar(7);
    let c1 = scalar(3);
    let c2 = scalar(2);
    let pk7 = CoinKey::new(c0.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
    let commit7 = vec![
        pk7.clone(),
        CoinKey::coefficient(c1.public_key().unwrap()).unwrap(),
        CoinKey::coefficient(c2.public_key().unwrap()).unwrap(),
    ];
    let content7 = StartContent {
        chain: other_chain.clone(),
        validators: vals7,
        coin_keys: vec![StartCoinKey {
            dealer: ids7[0],
            public_key: pk7.clone(),
            subsets: vec![StartCoinSubset {
                subset: sub7.clone(),
                commitment: commit7.clone(),
            }],
        }],
        w_ms: W,
        d_ms: D,
    };
    let tag7 = start_coin_tag(&other_chain, &pk7);
    let sd7 = sub7.digest(&other_chain);
    let mut shares7 = Vec::new();
    for (pos, member_id) in sub7.members().iter().enumerate() {
        let place = (pos + 1) as u16;
        let sec = small_quadratic_share(7, 3, 2, place);
        let (_, kp) = kps7.iter().find(|(id, _)| id == member_id).unwrap();
        let msg = Message {
            chain: other_chain.clone(),
            sender: *member_id,
            slot: 0,
            body: MessageBody::Share {
                tag: tag7,
                public_key: pk7.clone(),
                subset_digest: sd7,
                place,
                share: sec.sign_tag(&tag7.0).unwrap(),
            },
        };
        shares7.push(msg.encode(Some(kp)).unwrap());
    }
    // 4 shares fail, 5 shares (2*2 + 1) PASS!
    assert!(matches!(
        verify_start_shares(&content7, &shares7[..4]),
        Err(StartShareError::InsufficientShares { .. })
    ));
    let ok7 = verify_start_shares(&content7, &shares7[..5]).unwrap();
    assert_eq!(ok7.verified_counts.get(&(pk7, sd7)), Some(&5));

    // 5. On postfiat-testnet-1, all-6 rule is derived automatically from chain_id:
    //    3 shares and 5 shares fail, 6 shares pass!
    assert!(matches!(
        verify_start_shares(&content, &take_k(&testnet_by_pos, 3)),
        Err(StartShareError::InsufficientShares { .. })
    ));
    assert!(matches!(
        verify_start_shares(&content, &take_k(&testnet_by_pos, 5)),
        Err(StartShareError::InsufficientShares { .. })
    ));
    let summary = verify_start_shares(&content, &take_k(&testnet_by_pos, 6)).unwrap();
    assert_eq!(summary.verified_counts.len(), 2);
    assert!(summary.verified_counts.values().all(|&n| n == 6));

    // 6. On postfiat-testnet-1, a non-all-6 subset layout is rejected by BOTH
    //    verify_start_shares AND apply_start_decision (COB-21 (7))!
    let mut bad_layout = content.clone();
    let five_sub = subset(&six().ids[..5], 1, 4);
    for key in &mut bad_layout.coin_keys {
        key.subsets[0].subset = five_sub.clone();
    }
    assert_eq!(
        verify_start_shares(&bad_layout, &take_k(&testnet_by_pos, 6)),
        Err(StartShareError::InvalidContent(Error::InvalidGenesis))
    );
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
    let (running, signers_5) = six_running_committee();
    let mut bad_state = CobaltState::default();
    let dec = CobaltNameDecision {
        digest: bad_layout_digest,
        payer: [0xcc; 32],
    };
    let bid = cobalt_name_batch_id(&testnet, &dec);
    let unsigned = cobalt_name_unsigned_batch_json(&dec, bid);
    bad_state
        .apply_name_decision(
            &testnet,
            490,
            0,
            GovernanceHashAlgorithm::Sha3_384,
            &CobaltNameBatch {
                decision: dec,
                batch_id: bid,
                profile_approval: sign_governance(
                    &testnet, 490, 1, &unsigned, &running, &signers_5,
                ),
            },
            &running,
            true,
        )
        .unwrap();
    assert!(bad_state
        .apply_start_part(
            491,
            [0xcc; 32],
            StartPart {
                digest: bad_layout_digest,
                index: 0,
                count: 1,
                chunk: bad_layout_raw,
            },
            true,
        )
        .unwrap());
    let bad_start_bid = cobalt_start_batch_id(&testnet, bad_layout_digest);
    let bad_start_unsigned = cobalt_start_unsigned_batch_json(bad_layout_digest, bad_start_bid);
    let bad_start_batch = CobaltStartBatch {
        digest: bad_layout_digest,
        batch_id: bad_start_bid,
        profile_approval: sign_governance(
            &testnet,
            500,
            2,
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
            1,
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
}

#[test]
fn blk8_three_block_handover_replay_phase_retired_member_filled_h1_committee_sizes_and_cob17() {
    let c = chain();
    let settings_digest = Digest([0x33; 48]);

    // Check quorum = floor(2n / 3) + 1 across multiple committee sizes (n = 1, 4, 6, 7, 10)!
    for (n, expected_q) in [(1usize, 1usize), (4, 3), (6, 5), (7, 5), (10, 7)] {
        let members: Vec<CommitteeMember> = (0..n)
            .map(|i| {
                let kp = signature::keygen_from_seed(MlDsa87, &[100 + i as u8; 32]).unwrap();
                let pk: PublicKey = kp.public_key.as_slice().try_into().unwrap();
                CommitteeMember::with_former_id(format!("m{i}"), pk, [i as u8 + 1; 64])
            })
            .collect();
        let comm = CommitteeInfo::new(c.clone(), 1, members, settings_digest).unwrap();
        assert_eq!(comm.quorum(), expected_q, "wrong quorum for n={n}");
    }

    // Build a 7th validator key (`v7`) to test retiring `v6` (index 5) and adding `v7` at epoch 8!
    let v7_kp = signature::keygen_from_seed(MlDsa87, &[0x77; 32]).unwrap();
    let v7_pk: PublicKey = v7_kp.public_key.as_slice().try_into().unwrap();
    let v7_id = ValidatorId::from_public_key(&v7_pk).unwrap();

    let epoch7_members: Vec<CommitteeMember> = (0..6)
        .map(|i| {
            CommitteeMember::with_former_id(
                format!("v{}", i + 1),
                six().public[i],
                [i as u8 + 1; 64],
            )
        })
        .collect();
    let epoch7 = CommitteeInfo::new(c.clone(), 7, epoch7_members, settings_digest).unwrap();
    let epoch7_root = epoch7.root().unwrap();

    // Epoch 8 switches to Cobalt IDs, RETIRES v6 (six().ids[5]) and ADDS v7!
    let mut epoch8_members: Vec<CommitteeMember> = (0..5)
        .map(|i| {
            CommitteeMember::with_cobalt_id(
                six().ids[i],
                format!("v{}", i + 1),
                six().public[i],
                [i as u8 + 11; 64],
            )
        })
        .collect();
    epoch8_members.push(CommitteeMember::with_cobalt_id(
        v7_id,
        "v7".into(),
        v7_pk,
        [17u8; 64],
    ));
    let epoch8 = CommitteeInfo::new(c.clone(), 8, epoch8_members, settings_digest).unwrap();
    let epoch8_root = epoch8.root().unwrap();
    assert_ne!(epoch7_root, epoch8_root);

    // Height-indexed handover:
    // - height 1..=8_999: epoch 7 Open (closing = false)
    // - height 9_000..=9_004: epoch 7 Closing (closing = true), H = 9_004
    // - height 9_005: H + 1 (handover = Block C)
    // - height 9_006+: epoch 8 Open
    let mut epochs = BTreeMap::new();
    epochs.insert(1, (7, epoch7.clone()));
    epochs.insert(9_006, (8, epoch8.clone()));
    let mut next_by_height = BTreeMap::new();
    next_by_height.insert(
        1,
        Some(NextCommitteeInfo {
            open_target: CommitteeTarget::Next,
            incoming: epoch8.clone(),
            closing: false,
        }),
    );
    next_by_height.insert(
        9_000,
        Some(NextCommitteeInfo {
            open_target: CommitteeTarget::Deferred,
            incoming: epoch8.clone(),
            closing: true,
        }),
    );
    next_by_height.insert(9_006, None);
    let handover = MockFastPayHandover {
        epochs,
        next_by_height,
        closing_height: Some(9_004),
        handover_height: Some(9_005),
    };

    // Point 3: replaying height 8,999 when tip is already past 9,002 MUST still say Open
    // (targeting epoch 7 + 1 = 8), while 9,001 says Closing (targeting epoch 7 + 2 = 9)!
    assert_eq!(phase_at_height(&handover, 8_999), FastPayPhase::Open);
    assert_eq!(
        phase_at_height(&handover, 8_999).epoch_for_end_changes(7),
        Some(8)
    );
    assert_eq!(phase_at_height(&handover, 9_001), FastPayPhase::Closing);
    assert_eq!(
        phase_at_height(&handover, 9_001).epoch_for_end_changes(7),
        Some(9)
    );

    // Prepare a genuinely approved Block C installation at height 9_005, X_C = 90_015_000.
    let (start_content, _) = real_start_content(&c);
    let start_raw = start_content.encode().unwrap();
    let start_digest = start_content.digest();
    let (running, signers_5) = six_running_committee();
    let mut c_state = CobaltState::default();
    upload_and_approve_content(
        &mut c_state,
        &c,
        &start_raw,
        start_digest,
        [0xaa; 32],
        &running,
        &signers_5,
        8_000,
        0,
        CommitteeTarget::Next,
    );
    let HandoverStartOutcome::StartedCobalt(block_c_inst) =
        c_state.advance_handover(9_005, 90_015_000).unwrap()
    else {
        panic!("expected StartedCobalt");
    };
    let hb_9005 = heartbeat_other_transactions_root_sha3_384(&c, 9_005);

    // At H = 9_004 (closing): outgoing epoch 7 signs, next_committee_root is epoch7_root.
    let p_h = Blk3PayloadInputs {
        next_committee_root: epoch7_root,
        fastpay_running: true,
        cobalt_running: false,
        fastpay_start_result: 0,
        x_ms: 90_000_000,
        z_ms: 0,
        ready_root: empty_ready_list_root(),
        end_root: Digest([0xaa; 48]),
        certificate_contents_root: Digest([0xbb; 48]),
        cobalt_digest: Digest([0u8; 48]),
        other_transactions_root: Digest([0xcc; 48]),
    };
    let res_h = validate_blk3_blk8_block(
        &handover,
        9_004,
        &p_h,
        CobaltBlockPayload::BeforeCobalt,
        true,
        GovernanceHashAlgorithm::Sha3_384,
    )
    .unwrap();
    assert_eq!(res_h.signing_epoch, 7);
    assert_eq!(res_h.phase, FastPayPhase::Closing);
    assert_eq!(res_h.target_epoch_for_end_changes, Some(9));

    // At H + 1 = 9_005 (Block C handover): MUST have empty lists AND heartbeat other_transactions_root!
    let p_h1 = Blk3PayloadInputs {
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
        other_transactions_root: hb_9005,
    };
    // Non-heartbeat other_transactions_root at H + 1 refused even when has_other_transactions == false!
    let mut bad_hb = p_h1.clone();
    bad_hb.other_transactions_root = Digest([0xdd; 48]);
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_005,
            &bad_hb,
            CobaltBlockPayload::StartBlockC(&block_c_inst),
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::NonEmptyHandoverBlock)
    );
    // Mismatched X at Block C refused!
    let mut bad_x_c = p_h1.clone();
    bad_x_c.x_ms += 1;
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_005,
            &bad_x_c,
            CobaltBlockPayload::StartBlockC(&block_c_inst),
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::WrongX)
    );
    let res_h1 = validate_blk3_blk8_block(
        &handover,
        9_005,
        &p_h1,
        CobaltBlockPayload::StartBlockC(&block_c_inst),
        false,
        GovernanceHashAlgorithm::Sha3_384,
    )
    .unwrap();
    assert_eq!(res_h1.signing_epoch, 7);
    assert_eq!(res_h1.phase, FastPayPhase::Handover);
    assert_eq!(res_h1.target_epoch_for_end_changes, Some(9));

    // Verify finality quorum at H + 1 = 9_005 and H + 2 = 9_006, including RETIRED member v6!
    let sign_one = |header: &Blk3Header, member_id: [u8; 32], kp: &SignatureKeyPair| -> Blk3Vote {
        let bid = header.fastpay_block_id();
        let msg = Blk3Vote::signing_bytes(
            header,
            bid,
            0,
            Blk3VotePhase::Precommit,
            &member_id,
            ML_DSA_87_SCHEME_TAG,
        );
        let sig = signature::sign(MlDsa87, &kp.private_key, CONSENSUS_VOTE_CONTEXT, &msg).unwrap();
        Blk3Vote {
            view: 0,
            phase: Blk3VotePhase::Precommit,
            validator_id: member_id,
            scheme_tag: ML_DSA_87_SCHEME_TAG,
            signature: sig,
        }
    };
    let sign_committee = |header: &Blk3Header, committee: &CommitteeInfo, count: usize| {
        committee
            .members
            .iter()
            .take(count)
            .map(|m| {
                let kp = if m.block_key.as_ref() == &v7_pk {
                    &v7_kp
                } else {
                    let idx = six()
                        .public
                        .iter()
                        .position(|pk| pk == m.block_key.as_ref())
                        .unwrap();
                    &six().keys[idx]
                };
                sign_one(header, m.member_id, kp)
            })
            .collect::<Vec<_>>()
    };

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
    // Outgoing epoch 7 (including soon-to-be-retired v6!) signs H + 1 cleanly.
    let h1_votes_5 = sign_committee(&header_h1, &epoch7, 5);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &h1_votes_5).unwrap(),
        h1_id
    );
    // Point 4: Comprehensive negative checks on `verify_finality_quorum` (removing
    // `signature::verify` or any vote/header check above it MUST fail these tests!):
    // (a) height 0 refused in BOTH verify_finality_quorum and validate_blk3_blk8_block:
    let mut h0_header = header_h1.clone();
    h0_header.height = 0;
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &h0_header, 7, 0, &h1_votes_5),
        Err(HandoverError::WrongBlockHeight)
    );
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            0,
            &p_h1,
            CobaltBlockPayload::BeforeCobalt,
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::WrongBlockHeight)
    );
    // (b) bad ML-DSA signature (valid length 4,627, 1 flipped bit):
    let mut bad_sig_votes = h1_votes_5.clone();
    bad_sig_votes[0].signature[0] ^= 0x01;
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &bad_sig_votes),
        Err(HandoverError::InvalidSignature)
    );
    // (c) wrong signature length:
    let mut short_sig_votes = h1_votes_5.clone();
    short_sig_votes[0].signature.pop();
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &short_sig_votes),
        Err(HandoverError::InvalidSignature)
    );
    // (d) too few votes (4 < 5):
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &h1_votes_5[..4]),
        Err(HandoverError::InsufficientVotes { have: 4, need: 5 })
    );
    // (e) double signer (same validator twice with 5 total votes):
    let mut dup_votes = h1_votes_5[..4].to_vec();
    dup_votes.push(h1_votes_5[0].clone());
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &dup_votes),
        Err(HandoverError::DuplicateSigner)
    );
    // (f) wrong vote height / view:
    let mut wrong_view_votes = h1_votes_5.clone();
    wrong_view_votes[0].view = 1;
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &wrong_view_votes),
        Err(HandoverError::WrongVoteHeight)
    );
    // (g) wrong vote phase (`Prepare` instead of `Precommit`):
    let mut wrong_phase_votes = h1_votes_5.clone();
    wrong_phase_votes[0].phase = Blk3VotePhase::Prepare;
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &wrong_phase_votes),
        Err(HandoverError::WrongVotePhase)
    );
    // (h) wrong scheme tag (`0x01` instead of `0x02`):
    let mut wrong_tag_votes = h1_votes_5.clone();
    wrong_tag_votes[0].scheme_tag = 0x01;
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &wrong_tag_votes),
        Err(HandoverError::WrongSchemeTag)
    );
    // (i) wrong signing domain & missing clock root & wrong committee root:
    let mut bad_dom_header = header_h1.clone();
    bad_dom_header.domain.chain_id = "other-chain".into();
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &bad_dom_header, 7, 0, &h1_votes_5),
        Err(HandoverError::WrongSigningDomain)
    );
    let mut no_clock_header = header_h1.clone();
    no_clock_header.time_and_late_votes_root = None;
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &no_clock_header, 7, 0, &h1_votes_5),
        Err(HandoverError::MissingClockRoot)
    );
    let mut bad_root_header = header_h1.clone();
    bad_root_header.domain.committee_root = Digest([0xaa; 48]);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &bad_root_header, 7, 0, &h1_votes_5),
        Err(HandoverError::WrongSigningCommitteeRoot)
    );
    // Asking for the wrong expected_epoch (e.g., 8 instead of 7) MUST be rejected!
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 8, 0, &h1_votes_5),
        Err(HandoverError::WrongSigningEpoch)
    );
    // Small item: exercise `CommitteeInfo::with_cobalt_ids` and `CommitteeInfo::with_former_ids`!
    let epoch7_cobalt = epoch7
        .with_cobalt_ids(block_c_inst.former_to_cobalt())
        .unwrap();
    assert_ne!(epoch7_cobalt.root().unwrap(), epoch7_root);
    for (former, cobalt) in block_c_inst.former_to_cobalt() {
        assert!(epoch7_cobalt.member_by_id(&cobalt.0).is_some());
        assert!(epoch7.member_by_id(former).is_some());
    }
    let epoch7_restored = epoch7_cobalt.with_former_ids().unwrap();
    assert_eq!(epoch7_restored.root().unwrap(), epoch7_root);
    assert_eq!(epoch7_restored, epoch7);
    // Incoming member v7 CANNOT sign H + 1!
    let mut h1_with_v7 = sign_committee(&header_h1, &epoch7, 4);
    h1_with_v7.push(sign_one(&header_h1, v7_id.0, &v7_kp));
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h1, 7, 0, &h1_with_v7),
        Err(HandoverError::UnknownSigner)
    );

    // At H + 2 = 9_006 (start_height 9_005 + relative CobaltBlock height 1): epoch 8 signs!
    let post_c_block = CobaltBlock {
        height: 1,
        x_ms: 90_030_000,
        fields: CobaltBlockFields {
            z_ms: 89_910_000,
            listed: vec![],
        },
    };
    let p_h2 = Blk3PayloadInputs {
        next_committee_root: epoch8_root,
        fastpay_running: true,
        cobalt_running: true,
        fastpay_start_result: 0,
        x_ms: 90_030_000,
        z_ms: 89_910_000,
        ready_root: empty_ready_list_root(),
        end_root: empty_end_list_root(),
        certificate_contents_root: empty_certificate_contents_root(),
        cobalt_digest: post_c_block.amendment_list_digest().unwrap(),
        other_transactions_root: heartbeat_other_transactions_root_sha3_384(&c, 9_006),
    };
    // Point 3 negative checks on AfterCobalt:
    // (a) wrong relative height (`start_height + block.height != height`) -> WrongBlockHeight
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_006,
            &p_h2,
            CobaltBlockPayload::AfterCobalt {
                block: &post_c_block,
                start_height: 9_004,
                w_ms: W,
                d_ms: D,
            },
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::WrongBlockHeight)
    );
    // (b) payload.x_ms != block.x_ms -> WrongX
    let mut bad_x = p_h2.clone();
    bad_x.x_ms += 1;
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_006,
            &bad_x,
            CobaltBlockPayload::AfterCobalt {
                block: &post_c_block,
                start_height: 9_005,
                w_ms: W,
                d_ms: D,
            },
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::WrongX)
    );
    // (c) Z off 15 s grid -> WrongZ
    let off_grid_block = CobaltBlock {
        height: 1,
        x_ms: 90_030_000,
        fields: CobaltBlockFields {
            z_ms: 89_910_001,
            listed: vec![],
        },
    };
    let mut off_grid_p = p_h2.clone();
    off_grid_p.z_ms = 89_910_001;
    assert_eq!(
        validate_blk3_blk8_block(
            &handover,
            9_006,
            &off_grid_p,
            CobaltBlockPayload::AfterCobalt {
                block: &off_grid_block,
                start_height: 9_005,
                w_ms: W,
                d_ms: D,
            },
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::WrongZ)
    );
    // (d) Z out of bounds (Z + W > X or X > Z + W + D) -> WrongZ
    for bad_z in [90_030_000 - W + STEP, 90_030_000 - W - D - STEP] {
        let b = CobaltBlock {
            height: 1,
            x_ms: 90_030_000,
            fields: CobaltBlockFields {
                z_ms: bad_z,
                listed: vec![],
            },
        };
        let mut p = p_h2.clone();
        p.z_ms = bad_z;
        assert_eq!(
            validate_blk3_blk8_block(
                &handover,
                9_006,
                &p,
                CobaltBlockPayload::AfterCobalt {
                    block: &b,
                    start_height: 9_005,
                    w_ms: W,
                    d_ms: D,
                },
                false,
                GovernanceHashAlgorithm::Sha3_384,
            ),
            Err(HandoverError::WrongZ)
        );
    }

    let res_h2 = validate_blk3_blk8_block(
        &handover,
        9_006,
        &p_h2,
        CobaltBlockPayload::AfterCobalt {
            block: &post_c_block,
            start_height: 9_005,
            w_ms: W,
            d_ms: D,
        },
        false,
        GovernanceHashAlgorithm::Sha3_384,
    )
    .unwrap();
    assert_eq!(res_h2.signing_epoch, 8);
    assert_eq!(res_h2.phase, FastPayPhase::Open);
    assert_eq!(res_h2.target_epoch_for_end_changes, Some(9));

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
    let h2_votes_5 = sign_committee(&header_h2, &epoch8, 5);
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h2, 8, 0, &h2_votes_5).unwrap(),
        header_h2.fastpay_block_id()
    );
    // Point 6: RETIRED member v6 (six().ids[5]) CANNOT sign at H + 2!
    let mut h2_with_retired = sign_committee(&header_h2, &epoch8, 4);
    h2_with_retired.push(sign_one(&header_h2, six().ids[5].0, &six().keys[5]));
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h2, 8, 0, &h2_with_retired),
        Err(HandoverError::UnknownSigner)
    );
    // Wrong expected epoch at H + 2 rejected!
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover, &header_h2, 7, 0, &h2_votes_5),
        Err(HandoverError::WrongSigningEpoch)
    );

    // Point 6: A post-C handover block at H + 1 (say epoch 8 -> 9 at height 9_105)
    // CAN carry a FILLED Cobalt amendment list while keeping FastPay lists & txs empty!
    let epoch9 = CommitteeInfo::new(c.clone(), 9, epoch8.members.clone(), settings_digest).unwrap();
    let epoch9_root = epoch9.root().unwrap();
    let mut post_c_epochs = BTreeMap::new();
    post_c_epochs.insert(9_006, (8, epoch8.clone()));
    post_c_epochs.insert(9_106, (9, epoch9.clone()));
    let mut post_c_next = BTreeMap::new();
    post_c_next.insert(
        9_100,
        Some(NextCommitteeInfo {
            open_target: CommitteeTarget::Deferred,
            incoming: epoch9.clone(),
            closing: true,
        }),
    );
    let post_c_handover = MockFastPayHandover {
        epochs: post_c_epochs,
        next_by_height: post_c_next,
        closing_height: Some(9_104),
        handover_height: Some(9_105),
    };
    let filled_amendment = ListedAmendment {
        time_ms: 90_045_000,
        amendment: Amendment {
            chain: c.clone(),
            slot: 1,
            previous: h1_id,
            body: AmendmentBody::Setting {
                name: "storage_price".into(),
                value: 250,
            },
        },
    };
    let filled_h1_block = CobaltBlock {
        height: 100, // 9_005 + 100 == 9_105
        x_ms: 90_165_000,
        fields: CobaltBlockFields {
            z_ms: 90_045_000,
            listed: vec![filled_amendment],
        },
    };
    let filled_h1_payload = Blk3PayloadInputs {
        next_committee_root: epoch9_root,
        fastpay_running: true,
        cobalt_running: true,
        fastpay_start_result: 0,
        x_ms: 90_165_000,
        z_ms: 90_045_000,
        ready_root: empty_ready_list_root(),
        end_root: empty_end_list_root(),
        certificate_contents_root: empty_certificate_contents_root(),
        cobalt_digest: filled_h1_block.amendment_list_digest().unwrap(),
        other_transactions_root: heartbeat_other_transactions_root_sha3_384(&c, 9_105),
    };
    let filled_h1_res = validate_blk3_blk8_block(
        &post_c_handover,
        9_105,
        &filled_h1_payload,
        CobaltBlockPayload::AfterCobalt {
            block: &filled_h1_block,
            start_height: 9_005,
            w_ms: W,
            d_ms: D,
        },
        false,
        GovernanceHashAlgorithm::Sha3_384,
    )
    .unwrap();
    assert_eq!(filled_h1_res.signing_epoch, 8);
    assert_eq!(filled_h1_res.phase, FastPayPhase::Handover);
    // Changes in a filled H + 1 list target epoch 8 + 2 = 10!
    assert_eq!(filled_h1_res.target_epoch_for_end_changes, Some(10));

    // Point 3: Bad epoch step (epoch 8 -> epoch 10 skipping 9) at H + 1 MUST fail!
    let bad_epoch10 =
        CommitteeInfo::new(c.clone(), 10, epoch8.members.clone(), settings_digest).unwrap();
    let mut bad_step_epochs = BTreeMap::new();
    bad_step_epochs.insert(9_006, (8, epoch8));
    bad_step_epochs.insert(9_106, (10, bad_epoch10.clone()));
    let bad_step_handover = MockFastPayHandover {
        epochs: bad_step_epochs,
        next_by_height: BTreeMap::new(),
        closing_height: Some(9_104),
        handover_height: Some(9_105),
    };
    let mut bad_step_payload = filled_h1_payload.clone();
    bad_step_payload.next_committee_root = bad_epoch10.root().unwrap();
    assert_eq!(
        validate_blk3_blk8_block(
            &bad_step_handover,
            9_105,
            &bad_step_payload,
            CobaltBlockPayload::AfterCobalt {
                block: &filled_h1_block,
                start_height: 9_005,
                w_ms: W,
                d_ms: D,
            },
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::WrongEpochStep)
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
fn cob14_and_cob20_check_bounds_3674755_bytes_and_live_vs_restart_window_consistency() {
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
    oversized.push(4);
    oversized.resize(4 + MAX_CHECK_BYTES + 1, 0);
    assert_eq!(
        ParsedFrame::parse(&oversized, &|_| true).err(),
        Some(Error::MessageTooLarge)
    );

    let g = GenesisConfig {
        start_digest: Digest([7; 48]),
        first_time: STEP,
        find_delay_ms: 0,
        rule_switch_delay_ms: 0,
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

    // Point 4 (CRITICAL): Live and restarted validators MUST agree on CHECKs naming
    // slot 10 both BEFORE and AFTER `open` advances from 1 to 2!
    let mut live = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        g.clone(),
        &|_| true,
    )
    .unwrap();
    let d10 = Digest([0x10; 48]);
    for sender_idx in 1..6 {
        let far_check = frame(
            sender_idx,
            0,
            MessageBody::Check {
                time: STEP,
                pairs: vec![(10, d10)],
            },
        );
        let emitted = live.receive(&far_check).unwrap();
        assert!(
            emitted.is_empty(),
            "at open = 1, live validator must NOT emit ACCEPT for slot 10"
        );
    }
    assert!(live.stored_state().used_through <= 1 + MAX_FUTURE_SLOTS);
    assert!(!live.stored_state().slots_with_valid_value.contains(&10));

    // Restarting at open = 1 MUST ALSO emit ZERO ACCEPTs for slot 10!
    let (restarted_open1, restart_out1) = SlotsEngine::from_stored_state(
        g.clone(),
        &six().keys[0],
        &six().public,
        &live.stored_state(),
        &|_| true,
    )
    .unwrap();
    for out_msg in &restart_out1 {
        let parsed = ParsedFrame::parse(&out_msg.frame, &|_| true).unwrap();
        assert_ne!(
            parsed.message.slot, 10,
            "at open = 1, restarted validator must NOT emit ACCEPT for slot 10"
        );
    }
    assert!(
        !restarted_open1
            .stored_state()
            .slots_with_valid_value
            .contains(&10),
        "at open = 1, restarted validator must NOT mark slot 10 valid"
    );

    // Now ratify slot 1 (`open` moves 1 -> 2, so slot 10 enters the window `<= 2 + 8`)!
    let a1 = Amendment {
        chain: chain(),
        slot: 1,
        previous: Digest([7; 48]),
        body: AmendmentBody::RuleSwitch {
            name: "r1".into(),
            enabled: true,
        },
    };
    let v1 = Value {
        amendment_digest: a1.digest().unwrap(),
        time: STEP,
    };
    let mut live_saw_slot10_accept = false;
    for peer in 1..6 {
        live.receive(&frame(
            peer,
            1,
            MessageBody::Accept {
                amendment_digest: v1.amendment_digest,
                time: v1.time,
            },
        ))
        .unwrap();
        live.receive(&frame(
            peer,
            1,
            MessageBody::ValueFinish {
                round: 0,
                value: v1,
            },
        ))
        .unwrap();
    }
    for peer in 1..6 {
        let emitted = live
            .receive(&frame(
                peer,
                1,
                BinaryMessage::Finish { bit: true }.into_body(0),
            ))
            .unwrap();
        for out_msg in emitted {
            let parsed = ParsedFrame::parse(&out_msg.frame, &|_| true).unwrap();
            if parsed.message.slot == 10
                && matches!(
                    parsed.message.body,
                    MessageBody::Accept {
                        amendment_digest,
                        time,
                    } if amendment_digest == d10 && time == STEP
                )
            {
                live_saw_slot10_accept = true;
            }
        }
    }
    assert_eq!(live.lowest_unratified_slot(), 2);
    assert!(
        live_saw_slot10_accept,
        "when open moves 1 -> 2, live validator must evaluate stored slot-10 CHECKs and emit ACCEPT(10, d10, STEP)"
    );
    // Restarting from the state at open = 2 has no missing consensus votes (only GetAmendment retries)
    // and keeps own ACCEPT(10, d10, STEP) durably stored; removing own ACCEPT(10) and restarting
    // reproduces the exact same ACCEPT(10, d10, STEP) from stored CHECKs!
    let stored_open2 = live.stored_state();
    let (restarted_open2, restart_out2) = SlotsEngine::from_stored_state(
        g.clone(),
        &six().keys[0],
        &six().public,
        &stored_open2,
        &|_| true,
    )
    .unwrap();
    assert_eq!(restarted_open2.lowest_unratified_slot(), 2);
    assert!(
        restart_out2.iter().all(|o| matches!(
            ParsedFrame::parse(&o.frame, &|_| true)
                .unwrap()
                .message
                .body,
            MessageBody::GetAmendment(_)
        )),
        "restarting after live already emitted ACCEPT(10) must have no missing consensus votes"
    );
    let is_own_accept_10 = |f: &[u8]| {
        let m = ParsedFrame::parse(f, &|_| true).unwrap().message;
        m.sender == six().ids[0]
            && m.slot == 10
            && matches!(
                m.body,
                MessageBody::Accept {
                    amendment_digest,
                    time,
                } if amendment_digest == d10 && time == STEP
            )
    };
    assert!(
        restarted_open2
            .stored_state()
            .stored_frames
            .iter()
            .any(|f| is_own_accept_10(f)),
        "own ACCEPT(10, d10, STEP) must be durably stored"
    );
    let mut stored_before_accept10 = stored_open2;
    stored_before_accept10
        .stored_frames
        .retain(|f| !is_own_accept_10(f));
    let (_, recovered_out) = SlotsEngine::from_stored_state(
        g,
        &six().keys[0],
        &six().public,
        &stored_before_accept10,
        &|_| true,
    )
    .unwrap();
    assert!(
        recovered_out.iter().any(|o| is_own_accept_10(&o.frame)),
        "restarting at open = 2 without own ACCEPT(10) must reproduce ACCEPT(10, d10, STEP)"
    );

    // Also prove that when `drive_coins` (inside `stage()`) advances `open` 1 -> 2,
    // the quiescence loop evaluates stored slot-10 CHECKs identically to restart!
    use super::coin::{CoinKeySpec, CoinSubsetSpec, LocalCoinSecrets};
    let solo_sub = subset(&[six().ids[0]], 0, 1);
    let solo_view = TrustView::new(chain(), six().ids[0], 4, 1, vec![solo_sub.clone()]).unwrap();
    let six_view =
        TrustView::new(chain(), six().ids[0], 5, 2, vec![subset(&six().ids, 1, 5)]).unwrap();
    let c0 = scalar(13);
    let solo_pk = CoinKey::new(c0.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
    let solo_spec = CoinKeySpec {
        dealer: six().ids[0],
        public_key: solo_pk.clone(),
        subsets: BTreeMap::from([(
            solo_sub.digest(&chain()),
            CoinSubsetSpec {
                subset: solo_sub.clone(),
                commitment: vec![solo_pk.clone()],
            },
        )]),
    };
    let mut solo_secrets = LocalCoinSecrets::default();
    solo_secrets
        .holder_shares
        .insert((solo_pk.clone(), solo_sub.digest(&chain()), 1), c0);
    let solo_genesis = GenesisConfig {
        start_digest: Digest([7; 48]),
        first_time: STEP,
        find_delay_ms: 0,
        rule_switch_delay_ms: 0,
        initial_validators: (0..6)
            .map(|i| {
                (
                    six().ids[i],
                    ValidatorKeys::new(six().public[i], [i as u8 + 1; 64]),
                )
            })
            .collect(),
        initial_coin_keys: [(six().ids[0], solo_pk.clone())].into_iter().collect(),
        initial_coin_subsets: [(solo_pk, vec![solo_sub])].into_iter().collect(),
        catalog: RuleCatalog {
            switches: [("r1".to_string(), false)].into_iter().collect(),
            settings: BTreeMap::new(),
        },
    };
    let mut coin_live = SlotsEngine::new(
        solo_view,
        &six().keys[0],
        &six().public,
        solo_genesis,
        &check_cobalt_coin_key,
    )
    .unwrap();
    coin_live.install_view(six_view).unwrap();
    coin_live
        .attach_coin_book(vec![solo_spec], solo_secrets)
        .unwrap();
    for sender_idx in 1..6 {
        let far_check = frame(
            sender_idx,
            0,
            MessageBody::Check {
                time: STEP,
                pairs: vec![(10, d10)],
            },
        );
        assert!(coin_live.receive(&far_check).unwrap().is_empty());
    }
    assert_eq!(coin_live.lowest_unratified_slot(), 1);
    coin_live.propose(a1.clone()).unwrap();
    coin_live.operator_yes(a1).unwrap();
    // `tick_batch` reaches `awaiting_binary_coins(1) == [(0, 0)]`, then `drive_coins`
    // combines the solo coin and ratifies slot 1 (`open` 1 -> 2) INSIDE `stage()`,
    // triggering `evaluate_window_checks` to emit `ACCEPT(10, d10, STEP)`!
    let (tick_out, _) = coin_live.tick_batch(STEP, 1).unwrap();
    assert_eq!(coin_live.lowest_unratified_slot(), 2);
    assert!(
        tick_out.iter().any(|o| is_own_accept_10(&o.frame)),
        "when drive_coins advances open 1 -> 2, live engine must evaluate stored slot-10 CHECKs"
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
    assert_eq!(empty_max_chain_check.len() - 4, 4_795);
    assert_eq!(4_795 + 56 * usize::from(u16::MAX), MAX_CHECK_BYTES);

    let (running, signers_5) = six_running_committee();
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
    assert!(state.named().is_some());
}

#[test]
fn cob21_1000_member_occurrence_cap_across_all_subsets_of_all_coin_keys() {
    let c = chain();
    let (mut content, _) = real_start_content(&c);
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

    content.coin_keys[1] = make_coin_key(key1, &eleven_subsets[0..6]);
    assert_eq!(content.validate(NOON), Err(Error::InvalidGenesis));
    assert_eq!(content.encode(), Err(Error::InvalidGenesis));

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

#[test]
fn verify_start_shares_raw_header_filter_skips_g1_checks_for_invalid_and_duplicate_frames() {
    let other_chain = Chain::new("demo-chain", [0x11; 48], 2).unwrap();
    let (other_content, _) = real_start_content(&other_chain);

    // Build 3 valid members' shares across both coin keys (6 valid shares total).
    let coeffs: Vec<(u8, u8)> = other_content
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
    let mut valid_three = Vec::new();
    for pos in 0..3 {
        let place = (pos + 1) as u16;
        for (k_idx, key) in other_content.coin_keys.iter().enumerate() {
            let (a, b) = coeffs[k_idx];
            let sharing = &key.subsets[0];
            let subset_digest = sharing.subset.digest(&other_chain);
            let tag = start_coin_tag(&other_chain, &key.public_key);
            let member_id = sharing.subset.members()[pos];
            let signer_idx = six().ids.iter().position(|id| *id == member_id).unwrap();
            let share = small_linear_share(a, b, place).sign_tag(&tag.0).unwrap();
            let msg = Message {
                chain: other_chain.clone(),
                sender: member_id,
                slot: 0,
                body: MessageBody::Share {
                    tag,
                    public_key: key.public_key.clone(),
                    subset_digest,
                    place,
                    share,
                },
            };
            valid_three.push(msg.encode(Some(&six().keys[signer_idx])).unwrap());
        }
    }

    // Baseline: each of the 6 valid shares performs 1 G1 check in ParsedFrame::parse
    // and 1 G1 check in verify_share (12 total) plus 1 pairing (6 total).
    let _ = take_coin_g1_checks();
    let _ = take_coin_pairings();
    let baseline = verify_start_shares(&other_content, &valid_three).unwrap();
    assert!(baseline.verified_counts.values().all(|&n| n == 3));
    let baseline_g1 = take_coin_g1_checks();
    assert_eq!(baseline_g1, 12);
    assert_eq!(take_coin_pairings(), 6);

    // Craft frames with corrupt BLS G1 bytes (`[0xff; 48]`) that MUST be dropped by the
    // raw-header pre-filter BEFORE reaching ParsedFrame::parse / validate_signature_point:
    let chain_len = other_chain.encode().len();
    let share_range = (4 + chain_len + 235)..(4 + chain_len + 283);

    let mut bad_slot = valid_three[0].clone();
    bad_slot[4 + chain_len + 32..4 + chain_len + 40].copy_from_slice(&1u64.to_be_bytes());
    bad_slot[share_range.clone()].fill(0xff);

    let mut bad_tag = valid_three[0].clone();
    bad_tag[4 + chain_len + 41] ^= 0x01;
    bad_tag[share_range.clone()].fill(0xff);

    let mut bad_sender = valid_three[0].clone();
    bad_sender[4 + chain_len..4 + chain_len + 32].fill(0xee);
    bad_sender[share_range.clone()].fill(0xff);

    // Use a valid BLS12-381 G2 point that is simply unknown to `other_content` (rather than
    // corrupting the G2 bytes) so G2 validation would pass and only the raw-header pre-filter
    // prevents reaching the G1 point check on the corrupt share bytes.
    let unknown_valid_g2 = scalar(99).public_key().unwrap();
    assert!(postfiat_crypto_provider::cobalt_coin::validate_public_key(&unknown_valid_g2).is_ok());
    assert!(!other_content
        .coin_keys
        .iter()
        .any(|k| *k.public_key.as_bytes() == unknown_valid_g2));
    let mut bad_key = valid_three[0].clone();
    bad_key[4 + chain_len + 89..4 + chain_len + 185].copy_from_slice(&unknown_valid_g2);
    bad_key[share_range.clone()].fill(0xff);

    let mut bad_subset = valid_three[0].clone();
    bad_subset[4 + chain_len + 185] ^= 0x01;
    bad_subset[share_range.clone()].fill(0xff);

    let mut bad_place = valid_three[0].clone();
    bad_place[4 + chain_len + 233..4 + chain_len + 235].copy_from_slice(&2u16.to_be_bytes());
    bad_place[share_range.clone()].fill(0xff);

    let mut dup_corrupt_g1 = valid_three[0].clone();
    dup_corrupt_g1[share_range].fill(0xff);

    // 1a. Unknown valid-G2 key alone MUST also trigger 0 G1 checks (proving the raw-header
    //     pre-filter drops it before ParsedFrame::parse reaches the G1 share point check).
    let _ = take_coin_g1_checks();
    let _ = take_coin_pairings();
    assert!(matches!(
        verify_start_shares(&other_content, std::slice::from_ref(&bad_key)),
        Err(StartShareError::InsufficientShares { .. })
    ));
    assert_eq!(
        take_coin_g1_checks(),
        0,
        "raw-header pre-filter must reject unknown valid-G2 key before G1 validation"
    );
    assert_eq!(take_coin_pairings(), 0);

    // 1b. All filtered-out frames together: 0 G1 checks and 0 pairings.
    let bad_only = vec![
        bad_slot.clone(),
        bad_tag.clone(),
        bad_sender.clone(),
        bad_key.clone(),
        bad_subset.clone(),
        bad_place.clone(),
    ];
    let _ = take_coin_g1_checks();
    let _ = take_coin_pairings();
    assert!(matches!(
        verify_start_shares(&other_content, &bad_only),
        Err(StartShareError::InsufficientShares { .. })
    ));
    assert_eq!(
        take_coin_g1_checks(),
        0,
        "raw-header pre-filter must reject invalid frames before G1 point validation"
    );
    assert_eq!(take_coin_pairings(), 0);

    // 2. Mixed with valid shares + duplicate corrupt-G1 frame: exact baseline G1 count (12).
    let mut mixed = bad_only;
    mixed.extend(valid_three);
    mixed.push(dup_corrupt_g1);
    let _ = take_coin_g1_checks();
    let _ = take_coin_pairings();
    let ok = verify_start_shares(&other_content, &mixed).unwrap();
    assert!(ok.verified_counts.values().all(|&n| n == 3));
    assert_eq!(
        take_coin_g1_checks(),
        baseline_g1,
        "invalid and duplicate frames must add zero G1 point checks"
    );
    assert_eq!(take_coin_pairings(), 6);
}

#[test]
fn advance_handover_refuses_height_zero_without_mutating_state() {
    let c = chain();
    let (content, _) = real_start_content(&c);
    let raw = content.encode().unwrap();
    let digest = content.digest();
    let (running, signers_5) = six_running_committee();
    let x_c = NOON + 7_500;

    // Case 1: Deferred approval (pre-Cobalt handover) refuses height == 0 without promoting deferred.
    let mut state_deferred = CobaltState::default();
    upload_and_approve_content(
        &mut state_deferred,
        &c,
        &raw,
        digest,
        [0xaa; 32],
        &running,
        &signers_5,
        100,
        0,
        CommitteeTarget::Deferred,
    );
    let before_deferred = state_deferred.clone();
    assert_eq!(
        state_deferred.advance_handover(0, x_c),
        Err(StartLedgerError::InvalidTime)
    );
    assert_eq!(
        state_deferred, before_deferred,
        "height == 0 refusal must leave deferred state untouched"
    );

    // Case 2: Next approval (Block C candidate) refuses height == 0 without installing active state.
    let mut state_next = CobaltState::default();
    upload_and_approve_content(
        &mut state_next,
        &c,
        &raw,
        digest,
        [0xaa; 32],
        &running,
        &signers_5,
        100,
        0,
        CommitteeTarget::Next,
    );
    let before_next = state_next.clone();
    assert_eq!(
        state_next.advance_handover(0, x_c),
        Err(StartLedgerError::InvalidTime)
    );
    assert_eq!(
        state_next, before_next,
        "height == 0 refusal must leave next state untouched"
    );
}

#[test]
fn apply_post_c_block_enforces_last_coin_key_waiting_and_first_time_atomically() {
    let c = chain();
    let (content, _) = real_start_content(&c);
    let raw = content.encode().unwrap();
    let digest = content.digest();
    let (running, signers_5) = six_running_committee();
    let x_c = NOON + 7_500;
    let block_c_id = Digest([0xbc; 48]);

    let mut state = CobaltState::default();
    upload_and_approve_content(
        &mut state,
        &c,
        &raw,
        digest,
        [0xaa; 32],
        &running,
        &signers_5,
        100,
        0,
        CommitteeTarget::Next,
    );
    let HandoverStartOutcome::StartedCobalt(installed) = state.advance_handover(140, x_c).unwrap()
    else {
        panic!("expected StartedCobalt");
    };
    state.set_block_c_predecessor(block_c_id).unwrap();
    let start_block = CobaltState::to_start_block(&installed, block_c_id).unwrap();
    let t1 = start_block.first_check_t_ms();
    let k1 = start_block.content.coin_keys[0].public_key.clone();
    let d1 = start_block.content.coin_keys[0].dealer;
    let k2 = start_block.content.coin_keys[1].public_key.clone();
    let d2 = start_block.content.coin_keys[1].dealer;

    // 1. Listed entry with time_ms < active.first_time MUST be refused atomically.
    let before = state.clone();
    let too_early_amendment = Amendment {
        chain: c.clone(),
        slot: 1,
        previous: block_c_id,
        body: AmendmentBody::Setting {
            name: "storage_price".into(),
            value: 200,
        },
    };
    let too_early_block = CobaltBlock {
        height: 1,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![ListedAmendment {
                time_ms: t1 - STEP, // on STEP grid and <= z_ms, but < active.first_time!
                amendment: too_early_amendment,
            }],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&too_early_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidTime)
    );
    assert_eq!(state, before);

    // 2. Decreasing listed times within a single block MUST be refused atomically.
    let dec_a1 = Amendment {
        chain: c.clone(),
        slot: 1,
        previous: block_c_id,
        body: AmendmentBody::Setting {
            name: "storage_price".into(),
            value: 200,
        },
    };
    let dec_a2 = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: dec_a1.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: "storage_price".into(),
            value: 201,
        },
    };
    let decreasing_block = CobaltBlock {
        height: 1,
        x_ms: t1 + STEP + W,
        fields: CobaltBlockFields {
            z_ms: t1 + STEP,
            listed: vec![
                ListedAmendment {
                    time_ms: t1 + STEP,
                    amendment: dec_a1,
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: dec_a2,
                },
            ],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&decreasing_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidTime)
    );
    assert_eq!(state, before);

    // 3. Removing ALL coin keys in one block (2 of 2) MUST be refused atomically.
    let rm1 = Amendment {
        chain: c.clone(),
        slot: 1,
        previous: block_c_id,
        body: AmendmentBody::RemoveCoinKey {
            dealer: d1,
            key: k1.clone(),
        },
    };
    let rm2 = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: rm1.digest().unwrap(),
        body: AmendmentBody::RemoveCoinKey {
            dealer: d2,
            key: k2.clone(),
        },
    };
    let remove_all_block = CobaltBlock {
        height: 1,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: rm1.clone(),
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: rm2,
                },
            ],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&remove_all_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidStartContent(Error::InvalidKey))
    );
    assert_eq!(state, before);

    // 4. Wrong dealer or duplicate RemoveCoinKey in the same block MUST be refused atomically.
    let wrong_dealer_rm = Amendment {
        chain: c.clone(),
        slot: 1,
        previous: block_c_id,
        body: AmendmentBody::RemoveCoinKey {
            dealer: d2, // wrong dealer for k1!
            key: k1.clone(),
        },
    };
    let wrong_dealer_block = CobaltBlock {
        height: 1,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![ListedAmendment {
                time_ms: t1,
                amendment: wrong_dealer_rm,
            }],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&wrong_dealer_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidStartContent(Error::InvalidKey))
    );
    assert_eq!(state, before);

    let dup_rm2 = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: rm1.digest().unwrap(),
        body: AmendmentBody::RemoveCoinKey {
            dealer: d1,
            key: k1.clone(),
        },
    };
    let dup_rm_block = CobaltBlock {
        height: 1,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: rm1.clone(),
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: dup_rm2,
                },
            ],
        },
    };
    assert_eq!(
        state.apply_post_c_block(&dup_rm_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidStartContent(Error::InvalidKey))
    );
    assert_eq!(state, before);

    // 5. Apply a valid removal of k1 plus a held RuleSwitch at slot 2 via BlockReplayState,
    //    then confirm invalid `waiting` entries AND removing the last remaining coin key k2
    //    are ALL refused atomically!
    let mut replay = BlockReplayState::new(
        start_block,
        BTreeMap::from([("enable_feature_x".into(), false)]),
        BTreeMap::from([("storage_price".into(), 100)]),
    )
    .unwrap();
    let rs2 = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: rm1.digest().unwrap(),
        body: AmendmentBody::RuleSwitch {
            name: "enable_feature_x".into(),
            enabled: true,
        },
    };
    let valid_b1 = CobaltBlock {
        height: 1,
        x_ms: t1 + W + STEP, // rs2 held until t1 + W + D
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: rm1.clone(),
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: rs2.clone(),
                },
            ],
        },
    };

    // 5a. Invalid `waiting` cases on valid_b1:
    // - slot == 0
    let mut w_slot0 = ListedAmendment {
        time_ms: t1,
        amendment: rs2.clone(),
    };
    w_slot0.amendment.slot = 0;
    assert_eq!(
        state.apply_post_c_block(&valid_b1, &AppliedBlockEffects::default(), &[w_slot0]),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    // - slot > new_last_slot
    let mut w_future = ListedAmendment {
        time_ms: t1,
        amendment: rs2.clone(),
    };
    w_future.amendment.slot = 3;
    assert_eq!(
        state.apply_post_c_block(&valid_b1, &AppliedBlockEffects::default(), &[w_future]),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    // - duplicate slot in waiting
    let w_ok = ListedAmendment {
        time_ms: t1,
        amendment: rs2.clone(),
    };
    assert_eq!(
        state.apply_post_c_block(
            &valid_b1,
            &AppliedBlockEffects::default(),
            &[w_ok.clone(), w_ok.clone()],
        ),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    // - time_ms < active.first_time
    let mut w_early = w_ok.clone();
    w_early.time_ms = t1 - STEP;
    assert_eq!(
        state.apply_post_c_block(&valid_b1, &AppliedBlockEffects::default(), &[w_early]),
        Err(StartLedgerError::InvalidTime)
    );
    // - time_ms > block.fields.z_ms
    let mut w_late = w_ok.clone();
    w_late.time_ms = t1 + STEP;
    assert_eq!(
        state.apply_post_c_block(&valid_b1, &AppliedBlockEffects::default(), &[w_late]),
        Err(StartLedgerError::InvalidTime)
    );
    // - off-grid time_ms
    let mut w_offgrid = w_ok.clone();
    w_offgrid.time_ms = t1 + 1;
    assert_eq!(
        state.apply_post_c_block(&valid_b1, &AppliedBlockEffects::default(), &[w_offgrid]),
        Err(StartLedgerError::InvalidTime)
    );
    // - non-holdable amendment body (RemoveCoinKey in waiting!)
    let w_rm = ListedAmendment {
        time_ms: t1,
        amendment: rm1,
    };
    assert_eq!(
        state.apply_post_c_block(&valid_b1, &AppliedBlockEffects::default(), &[w_rm]),
        Err(StartLedgerError::InvalidStartContent(Error::WrongAmendment))
    );
    // - tampered amendment bytes for slot 2 not matching the listed entry
    let mut w_tampered = w_ok;
    w_tampered.amendment.body = AmendmentBody::RuleSwitch {
        name: "other_rule".into(),
        enabled: true,
    };
    assert_eq!(
        state.apply_post_c_block(&valid_b1, &AppliedBlockEffects::default(), &[w_tampered]),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    assert_eq!(state, before);

    // Apply valid_b1 cleanly via BlockReplayState: k1 removed, k2 remains, rs2 in waiting!
    let eff1 = replay.apply_block(&valid_b1).unwrap();
    state
        .apply_post_c_block(&valid_b1, &eff1, &replay.waiting)
        .unwrap();
    assert_eq!(state.active().unwrap().coins.len(), 1);
    assert!(state.active().unwrap().coins.contains_key(&k2));

    // 6. Now removing the LAST remaining coin key k2 in block 2 MUST be refused atomically!
    let before_b2 = state.clone();
    let rm_last = Amendment {
        chain: c.clone(),
        slot: 3,
        previous: rs2.digest().unwrap(),
        body: AmendmentBody::RemoveCoinKey {
            dealer: d2,
            key: k2.clone(),
        },
    };
    let remove_last_block = CobaltBlock {
        height: 2,
        x_ms: t1 + W + 2 * STEP,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![ListedAmendment {
                time_ms: t1,
                amendment: rm_last,
            }],
        },
    };
    assert_eq!(
        state.apply_post_c_block(
            &remove_last_block,
            &AppliedBlockEffects::default(),
            &replay.waiting
        ),
        Err(StartLedgerError::InvalidStartContent(Error::InvalidKey))
    );
    assert_eq!(state, before_b2);

    // 7. Confirm resulting state round-trips through SBK1 and verify_for_chain cleanly,
    //    AND verify `verify_for_chain` rejects malformed loaded `active.pending` entries
    //    with `time_ms < active.first_time` or a non-holdable amendment body!
    let rows = state.to_sbk1_rows();
    let reloaded = CobaltState::from_sbk1_rows(&rows)
        .unwrap()
        .verify_for_chain(&c, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(reloaded, state);

    let state_json = String::from_utf8(state.to_labelled_json().unwrap()).unwrap();
    let rs2_hex = bytes_to_hex(&rs2.encode().unwrap());
    let good_pending_snip = format!(r#""pending":[[2,[{t1},"{rs2_hex}"]]]"#);
    assert!(state_json.contains(&good_pending_snip));

    // (a) Loaded pending entry with time_ms < active.first_time MUST fail verify_for_chain:
    let bad_early_pending_json = state_json.replace(
        &good_pending_snip,
        &format!(r#""pending":[[2,[{},"{rs2_hex}"]]]"#, t1 - STEP),
    );
    assert_eq!(
        CobaltState::from_labelled_json(bad_early_pending_json.as_bytes())
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key),
        Err(StartLedgerError::InvalidTime)
    );

    // (b) Loaded pending entry with non-holdable RemoveCoinKey body MUST fail verify_for_chain:
    let bad_body_amend = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: rs2.previous,
        body: AmendmentBody::RemoveCoinKey {
            dealer: d2,
            key: k2.clone(),
        },
    };
    let bad_body_hex = bytes_to_hex(&bad_body_amend.encode().unwrap());
    let bad_body_pending_json = state_json.replace(
        &good_pending_snip,
        &format!(r#""pending":[[2,[{t1},"{bad_body_hex}"]]]"#),
    );
    assert_eq!(
        CobaltState::from_labelled_json(bad_body_pending_json.as_bytes())
            .unwrap()
            .verify_for_chain(&c, &check_cobalt_coin_key),
        Err(StartLedgerError::InvalidStartContent(Error::WrongAmendment))
    );

    // (c) Cross-block listed-time regression below a still-pending entry's time_ms MUST fail:
    let rs3 = Amendment {
        chain: c.clone(),
        slot: 3,
        previous: rs2.digest().unwrap(),
        body: AmendmentBody::RuleSwitch {
            name: "enable_feature_x".into(),
            enabled: false,
        },
    };
    let b2_advance = CobaltBlock {
        height: 2,
        x_ms: t1 + STEP + W + STEP,
        fields: CobaltBlockFields {
            z_ms: t1 + STEP,
            listed: vec![ListedAmendment {
                time_ms: t1 + STEP,
                amendment: rs3.clone(),
            }],
        },
    };
    let eff2 = replay.apply_block(&b2_advance).unwrap();
    state
        .apply_post_c_block(&b2_advance, &eff2, &replay.waiting)
        .unwrap();
    let before_b3 = state.clone();
    let regress_b3 = CobaltBlock {
        height: 3,
        x_ms: t1 + STEP + W + 2 * STEP,
        fields: CobaltBlockFields {
            z_ms: t1 + STEP,
            listed: vec![ListedAmendment {
                time_ms: t1, // < pending slot 3's time_ms (t1 + STEP)!
                amendment: Amendment {
                    chain: c,
                    slot: 4,
                    previous: rs3.digest().unwrap(),
                    body: AmendmentBody::Setting {
                        name: "storage_price".into(),
                        value: 300,
                    },
                },
            }],
        },
    };
    assert_eq!(
        state.apply_post_c_block(
            &regress_b3,
            &AppliedBlockEffects::default(),
            &replay.waiting
        ),
        Err(StartLedgerError::InvalidTime)
    );
    assert_eq!(state, before_b3);

    // (d) Direct `apply_post_c_block` MUST refuse a foreign-chain entry in `listed` or `waiting`
    //     atomically without mutating state (so `verify_for_chain` can never be surprised later).
    let foreign_chain = Chain::new("foreign-chain", [0x99; 48], 2).unwrap();
    let foreign_listed_block = CobaltBlock {
        height: 3,
        x_ms: t1 + STEP + W + 2 * STEP,
        fields: CobaltBlockFields {
            z_ms: t1 + 2 * STEP,
            listed: vec![ListedAmendment {
                time_ms: t1 + 2 * STEP,
                amendment: Amendment {
                    chain: foreign_chain.clone(),
                    slot: 4,
                    previous: rs3.digest().unwrap(),
                    body: AmendmentBody::Setting {
                        name: "storage_price".into(),
                        value: 300,
                    },
                },
            }],
        },
    };
    assert_eq!(
        state.apply_post_c_block(
            &foreign_listed_block,
            &AppliedBlockEffects::default(),
            &replay.waiting,
        ),
        Err(StartLedgerError::InvalidStartContent(Error::WrongChain))
    );
    assert_eq!(state, before_b3);

    let empty_b3 = CobaltBlock {
        height: 3,
        x_ms: t1 + STEP + W + 2 * STEP,
        fields: CobaltBlockFields {
            z_ms: t1 + 2 * STEP,
            listed: Vec::new(),
        },
    };
    let foreign_waiting = ListedAmendment {
        time_ms: t1 + STEP,
        amendment: Amendment {
            chain: foreign_chain,
            slot: 3,
            previous: rs3.previous,
            body: rs3.body.clone(),
        },
    };
    assert_eq!(
        state.apply_post_c_block(
            &empty_b3,
            &AppliedBlockEffects::default(),
            &[foreign_waiting],
        ),
        Err(StartLedgerError::InvalidStartContent(Error::WrongChain))
    );
    assert_eq!(state, before_b3);

    // (e) `waiting` entries with `slot <= active.last_slot`:
    //     - tampered time_ms or body for a still-pending slot (slot 3 <= last_slot 3) is refused,
    //     - an already-drained historical slot (slot 1 <= last_slot 3, not in `active.pending`) is refused,
    //     - an exact matching still-pending entry (slot 3 <= last_slot 3) succeeds.
    assert_eq!(state.active().unwrap().last_slot, 3);
    assert!(state.active().unwrap().pending.contains_key(&3));
    assert!(!state.active().unwrap().pending.contains_key(&1));

    let waiting_tampered_time = ListedAmendment {
        time_ms: t1 + 2 * STEP, // != stored t1 + STEP in active.pending[3]
        amendment: rs3.clone(),
    };
    assert_eq!(
        state.apply_post_c_block(
            &empty_b3,
            &AppliedBlockEffects::default(),
            &[waiting_tampered_time],
        ),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    assert_eq!(state, before_b3);

    let mut rs3_tampered = rs3.clone();
    rs3_tampered.body = AmendmentBody::RuleSwitch {
        name: "enable_feature_x".into(),
        enabled: true,
    };
    let waiting_tampered_body = ListedAmendment {
        time_ms: t1 + STEP,
        amendment: rs3_tampered,
    };
    assert_eq!(
        state.apply_post_c_block(
            &empty_b3,
            &AppliedBlockEffects::default(),
            &[waiting_tampered_body],
        ),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    assert_eq!(state, before_b3);

    // Slot 1 (<= active.last_slot 3) is NOT in `active.pending` — must be refused.
    let waiting_drained_slot1 = ListedAmendment {
        time_ms: t1,
        amendment: Amendment {
            chain: chain(),
            slot: 1,
            previous: block_c_id,
            body: AmendmentBody::RuleSwitch {
                name: "stale_drained".into(),
                enabled: true,
            },
        },
    };
    assert_eq!(
        state.apply_post_c_block(
            &empty_b3,
            &AppliedBlockEffects::default(),
            &[waiting_drained_slot1],
        ),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    assert_eq!(state, before_b3);

    // Exact matching carried-forward pending entry (slot 3 <= last_slot 3) succeeds.
    let waiting_exact_slot3 = ListedAmendment {
        time_ms: t1 + STEP,
        amendment: rs3,
    };
    state
        .apply_post_c_block(
            &empty_b3,
            &AppliedBlockEffects::default(),
            &[waiting_exact_slot3],
        )
        .unwrap();
    assert!(state.active().unwrap().pending.contains_key(&3));
    assert_eq!(state.active().unwrap().z_ms, t1 + 2 * STEP);
}

#[test]
fn decode_approved_unchecked_keeps_verified_false_and_validate_refuses_forged_signature() {
    let c = chain();
    let (content, _) = real_start_content(&c);
    let raw = content.encode().unwrap();
    let x_c = NOON + 7_500;

    // Forge one byte in validator 0's `first_view` ML-DSA-87 signature.
    let valid_view_bytes = content.validators[0].first_view.encode();
    let mut forged_view_bytes = valid_view_bytes.clone();
    let last = forged_view_bytes.len() - 1;
    forged_view_bytes[last] ^= 0x01;

    // 1. `SignedTrustView::decode_approved_unchecked` keeps `verified = false`,
    //    so splicing it into `StartContent` causes `StartContent::validate` to refuse it.
    let decoded_view = SignedTrustView::decode_approved_unchecked(&forged_view_bytes).unwrap();
    let mut spliced_content = content.clone();
    spliced_content.validators[0].first_view = decoded_view;
    assert_eq!(
        spliced_content.validate(x_c),
        Err(Error::Signature(
            postfiat_crypto_provider::SignatureError::VerificationFailed { scheme: MlDsa87 }
        ))
    );

    // Splice the forged `first_view` bytes into the encoded `StartContent`.
    let pos = raw
        .windows(valid_view_bytes.len())
        .position(|w| w == valid_view_bytes.as_slice())
        .expect("validator 0 first_view must appear in StartContent bytes");
    let mut forged_raw = raw.clone();
    forged_raw[pos..pos + valid_view_bytes.len()].copy_from_slice(&forged_view_bytes);
    assert_ne!(forged_raw, raw);

    // 2. `StartContent::decode_approved_unchecked` succeeds structurally while keeping
    //    `first_view.verified = false`, so `StartContent::validate` refuses the forged signature.
    let decoded_content = StartContent::decode_approved_unchecked(&forged_raw).unwrap();
    assert_eq!(
        decoded_content.validate(x_c),
        Err(Error::Signature(
            postfiat_crypto_provider::SignatureError::VerificationFailed { scheme: MlDsa87 }
        ))
    );
}

#[test]
fn rebuild_start_block_after_two_removed_keys_and_added_validator() {
    let c = chain();
    let (mut content, _) = real_start_content(&c);
    // Add a 3rd coin key (K3) so we can remove TWO coin keys (K1, K2) while keeping K3 live!
    let c3_0 = scalar(29);
    let c3_1 = scalar(7);
    let pk3 = CoinKey::new(c3_0.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
    let p3_1 = CoinKey::new(c3_1.public_key().unwrap(), &check_cobalt_coin_key).unwrap();
    let all_six_subset = content.coin_keys[0].subsets[0].subset.clone();
    content.coin_keys.push(StartCoinKey {
        dealer: six().ids[2],
        public_key: pk3,
        subsets: vec![StartCoinSubset {
            subset: all_six_subset,
            commitment: vec![
                CoinKey::new(c3_0.public_key().unwrap(), &check_cobalt_coin_key).unwrap(),
                p3_1,
            ],
        }],
    });
    content
        .coin_keys
        .sort_by(|a, b| a.public_key.cmp(&b.public_key));
    assert_eq!(content.coin_keys.len(), 3);
    content.validate(NOON).unwrap();

    let raw = content.encode().unwrap();
    let digest = content.digest();
    let (running, signers_5) = six_running_committee();
    let x_c = NOON + 7_500;
    let block_c_id = Digest([0x77; 48]);

    let mut state = CobaltState::default();
    upload_and_approve_content(
        &mut state,
        &c,
        &raw,
        digest,
        [0xaa; 32],
        &running,
        &signers_5,
        100,
        0,
        CommitteeTarget::Next,
    );
    let HandoverStartOutcome::StartedCobalt(installed) = state.advance_handover(140, x_c).unwrap()
    else {
        panic!("expected StartedCobalt");
    };
    state.set_block_c_predecessor(block_c_id).unwrap();
    let start_block = CobaltState::to_start_block(&installed, block_c_id).unwrap();
    let t1 = start_block.first_check_t_ms();

    let k1 = start_block.content.coin_keys[0].public_key.clone();
    let d1 = start_block.content.coin_keys[0].dealer;
    let k2 = start_block.content.coin_keys[1].public_key.clone();
    let d2 = start_block.content.coin_keys[1].dealer;
    let k3 = start_block.content.coin_keys[2].public_key.clone();

    let v7_kp = signature::keygen_from_seed(MlDsa87, &[0x79; 32]).unwrap();
    let v7_pk: PublicKey = v7_kp.public_key.as_slice().try_into().unwrap();
    let v7_id = ValidatorId::from_public_key(&v7_pk).unwrap();
    let v7_bridge = [0x79; 64];

    // Post-C block 1 removes K1 (slot 1), removes K2 (slot 2), and adds validator v7 (slot 3)!
    let a1 = Amendment {
        chain: c.clone(),
        slot: 1,
        previous: block_c_id,
        body: AmendmentBody::RemoveCoinKey {
            dealer: d1,
            key: k1.clone(),
        },
    };
    let a2 = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: a1.digest().unwrap(),
        body: AmendmentBody::RemoveCoinKey {
            dealer: d2,
            key: k2.clone(),
        },
    };
    let a3 = Amendment {
        chain: c.clone(),
        slot: 3,
        previous: a2.digest().unwrap(),
        body: AmendmentBody::Validator {
            id: v7_id,
            action: ValidatorAction::Add {
                block_key: Box::new(v7_pk),
                bridge_key: v7_bridge,
            },
        },
    };
    let post_c = CobaltBlock {
        height: 1,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: a1.clone(),
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: a2.clone(),
                },
                ListedAmendment {
                    time_ms: t1,
                    amendment: a3.clone(),
                },
            ],
        },
    };
    let mut replay = BlockReplayState::new(start_block, BTreeMap::new(), BTreeMap::new()).unwrap();
    let eff = replay.apply_block(&post_c).unwrap();
    state
        .apply_post_c_block(&post_c, &eff, &replay.waiting)
        .unwrap();
    assert_eq!(state.active().unwrap().coins.len(), 1);
    assert!(state.active().unwrap().coins.contains_key(&k3));
    assert_eq!(state.active().unwrap().validators.len(), 6);
    assert_eq!(state.active().unwrap().last_slot, 3);

    // Round-trip through SBK1 & labelled JSON, verify_for_chain, then rebuild_start_block (0 pairings)!
    let restarted = CobaltState::from_sbk1_rows(&state.to_sbk1_rows())
        .unwrap()
        .verify_for_chain(&c, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(restarted, state);
    let _ = take_coin_pairings();
    let rebuilt = restarted
        .rebuild_start_block(&c, x_c, block_c_id, digest, &raw, &check_cobalt_coin_key)
        .unwrap();
    assert_eq!(take_coin_pairings(), 0);
    assert_eq!(rebuilt.content.coin_keys.len(), 3);
    assert_eq!(rebuilt.content.validators.len(), 6);

    // 1. Replay post_c from `rebuilt` and confirm both keys removed and v7 added!
    let mut replay2 =
        BlockReplayState::new(rebuilt.clone(), BTreeMap::new(), BTreeMap::new()).unwrap();
    replay2.apply_block(&post_c).unwrap();
    assert_eq!(replay2.coin_keys.len(), 1);
    assert!(replay2.coin_keys.contains(&k3));
    assert_eq!(replay2.validators.len(), 7);
    assert_eq!(
        replay2.validators.get(&v7_id),
        Some(&ValidatorKeys::new(v7_pk, v7_bridge))
    );

    // 2. Ratify & apply all 3 slots in SlotsEngine, then recover via SlotsEngine::from_stored_state!
    let owner_view = rebuilt.content.validators[0].first_view.view().clone();
    let owner_idx = six()
        .ids
        .iter()
        .position(|id| *id == owner_view.owner)
        .unwrap();
    let mut eng = SlotsEngine::new(
        owner_view,
        &six().keys[owner_idx],
        &six().public,
        rebuilt.genesis(RuleCatalog::default()),
        &check_cobalt_coin_key,
    )
    .unwrap();
    for (slot, amendment) in [(1u64, a1), (2, a2), (3, a3)] {
        let val = Value {
            amendment_digest: amendment.digest().unwrap(),
            time: t1,
        };
        eng.propose(amendment.clone()).unwrap();
        eng.operator_yes(amendment).unwrap();
        for peer in (0..6).filter(|&i| i != owner_idx) {
            eng.receive(&frame(
                peer,
                slot,
                MessageBody::Accept {
                    amendment_digest: val.amendment_digest,
                    time: val.time,
                },
            ))
            .unwrap();
            eng.receive(&frame(
                peer,
                slot,
                MessageBody::ValueFinish {
                    round: 0,
                    value: val,
                },
            ))
            .unwrap();
            eng.receive(&frame(
                peer,
                slot,
                BinaryMessage::Finish { bit: true }.into_body(0),
            ))
            .unwrap();
        }
    }
    assert_eq!(eng.slot_state().applied_through, 3);
    assert_eq!(eng.slot_state().coin_keys.len(), 1);
    assert_eq!(eng.slot_state().validators.len(), 7);
    assert!(eng.slot_state().validators.contains_key(&v7_id));

    let (restored_eng, _) = SlotsEngine::from_stored_state(
        rebuilt.genesis(RuleCatalog::default()),
        &six().keys[owner_idx],
        &six().public,
        &eng.stored_state(),
        &check_cobalt_coin_key,
    )
    .unwrap();
    assert_eq!(restored_eng.slot_state().applied_through, 3);
    assert_eq!(restored_eng.slot_state().coin_keys.len(), 1);
    assert!(!restored_eng.slot_state().coin_keys.contains(&(d1, k1)));
    assert!(!restored_eng.slot_state().coin_keys.contains(&(d2, k2)));
    assert_eq!(restored_eng.slot_state().validators.len(), 7);
    assert_eq!(
        restored_eng.slot_state().validators.get(&v7_id),
        Some(&ValidatorKeys::new(v7_pk, v7_bridge))
    );
}

#[test]
fn registered_epoch_at_height_zero_is_refused_by_handover_and_finality_validators() {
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
    let epoch7 = CommitteeInfo::new(c.clone(), 7, epoch7_members, settings_digest).unwrap();
    let epoch7_root = epoch7.root().unwrap();

    // Register epoch 7 explicitly at height 0 so removing the `height == 0` guard would
    // accept height 0 and return Ok(...) instead of MissingCommittee!
    let mut epochs = BTreeMap::new();
    epochs.insert(0, (7, epoch7.clone()));
    let handover_with_h0 = MockFastPayHandover {
        epochs,
        next_by_height: BTreeMap::new(),
        closing_height: None,
        handover_height: None,
    };
    assert!(handover_with_h0.epoch_and_committee_at(0).is_some());

    let p_h0 = Blk3PayloadInputs {
        next_committee_root: epoch7_root,
        fastpay_running: true,
        cobalt_running: false,
        fastpay_start_result: 0,
        x_ms: 90_000_000,
        z_ms: 0,
        ready_root: empty_ready_list_root(),
        end_root: empty_end_list_root(),
        certificate_contents_root: empty_certificate_contents_root(),
        cobalt_digest: Digest([0u8; 48]),
        other_transactions_root: heartbeat_other_transactions_root_sha3_384(&c, 0),
    };
    assert_eq!(
        validate_blk3_blk8_block(
            &handover_with_h0,
            0,
            &p_h0,
            CobaltBlockPayload::BeforeCobalt,
            false,
            GovernanceHashAlgorithm::Sha3_384,
        ),
        Err(HandoverError::WrongBlockHeight)
    );

    let header_h0 = Blk3Header {
        domain: Blk3SigningDomain {
            chain_id: c.chain_id().to_owned(),
            genesis_hash: c.genesis_hash,
            protocol_version: c.protocol_version,
            committee_epoch: 7,
            committee_root: epoch7_root,
        },
        height: 0,
        parent_block_id: Digest([0x00; 48]),
        payload_hash: p_h0.payload_hash(),
        state_root: Digest([0x44; 48]),
        bridge_exit_root: None,
        pftl_uniswap_receipt_root: None,
        external_lane_export_root: None,
        time_and_late_votes_root: Some(Digest([0x55; 48])),
    };
    let h0_id = header_h0.fastpay_block_id();
    let h0_votes: Vec<Blk3Vote> = epoch7
        .members
        .iter()
        .take(5)
        .map(|m| {
            let idx = six()
                .public
                .iter()
                .position(|pk| pk == m.block_key.as_ref())
                .unwrap();
            let msg = Blk3Vote::signing_bytes(
                &header_h0,
                h0_id,
                0,
                Blk3VotePhase::Precommit,
                &m.member_id,
                ML_DSA_87_SCHEME_TAG,
            );
            let sig = signature::sign(
                MlDsa87,
                &six().keys[idx].private_key,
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
        .collect();
    assert_eq!(
        Blk3Vote::verify_finality_quorum(&handover_with_h0, &header_h0, 7, 0, &h0_votes),
        Err(HandoverError::WrongBlockHeight)
    );
}

#[test]
fn evaluate_window_checks_injected_failure_rolls_back_all_stage_writes() {
    let g = GenesisConfig {
        start_digest: Digest([7; 48]),
        first_time: STEP,
        find_delay_ms: 0,
        rule_switch_delay_ms: 0,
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
        catalog: RuleCatalog {
            switches: BTreeMap::from([("r1".into(), false)]),
            ..RuleCatalog::default()
        },
    };

    let mut eng = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        g.clone(),
        &|_| true,
    )
    .unwrap();
    eng.advance_time(STEP);
    let d10 = Digest([0x10; 48]);
    for peer in 1..6 {
        eng.receive(&frame(
            peer,
            0,
            MessageBody::Check {
                time: STEP,
                pairs: vec![(10, d10)],
            },
        ))
        .unwrap();
    }
    let a1 = Amendment {
        chain: chain(),
        slot: 1,
        previous: Digest([7; 48]),
        body: AmendmentBody::RuleSwitch {
            name: "r1".into(),
            enabled: true,
        },
    };
    let v1 = Value {
        amendment_digest: a1.digest().unwrap(),
        time: STEP,
    };
    eng.receive(&frame(1, 1, MessageBody::Init(a1))).unwrap();
    for peer in 1..6 {
        eng.receive(&frame(
            peer,
            1,
            MessageBody::Accept {
                amendment_digest: v1.amendment_digest,
                time: v1.time,
            },
        ))
        .unwrap();
        eng.receive(&frame(
            peer,
            1,
            MessageBody::ValueFinish {
                round: 0,
                value: v1,
            },
        ))
        .unwrap();
    }
    // Deliver 3 peer binary finishes (plus own finish on weak support = 4 < 5 quorum);
    // the 4th peer's finish reaches quorum (5), ratifying slot 1 (`open: 1 -> 2`)
    // and triggering `evaluate_window_checks` for slot 10!
    for peer in 1..4 {
        eng.receive(&frame(
            peer,
            1,
            BinaryMessage::Finish { bit: true }.into_body(0),
        ))
        .unwrap();
    }
    let trigger = frame(4, 1, BinaryMessage::Finish { bit: true }.into_body(0));
    let before_mem = eng.full_memory_snapshot();
    assert_eq!(eng.lowest_unratified_slot(), 1);
    assert!(!eng.requested_digests().contains(&d10));

    // Measure the clean reference outcome and total StageOps (must include MentionerInsert,
    // RequestedInsert, SlotCreated, and SlotAcceptInsert from evaluate_window_checks!).
    let (mut ref_eng, _) = SlotsEngine::from_stored_state_at(
        g,
        &six().keys[0],
        &six().public,
        &eng.stored_state(),
        &|_| true,
        STEP,
    )
    .unwrap();
    assert_eq!(ref_eng.full_memory_snapshot(), before_mem);
    let _ = ref_eng.take_recorded_stage_ops();
    let expected_out = ref_eng.receive(&trigger).unwrap();
    let recorded_ops = ref_eng.take_recorded_stage_ops();
    assert!(recorded_ops.contains(&"MentionerInsert"));
    assert!(recorded_ops.contains(&"RequestedInsert"));
    assert!(recorded_ops.contains(&"SlotAcceptInsert"));
    assert_eq!(ref_eng.lowest_unratified_slot(), 2);
    assert!(ref_eng.requested_digests().contains(&d10));
    let expected_mem = ref_eng.full_memory_snapshot();
    let total_ops = recorded_ops.len();

    // 1. Returned Err directly from inside `evaluate_window_checks` after all mentions & stamps:
    eng.set_fail_in_window_checks(true);
    assert_eq!(eng.receive(&trigger), Err(Error::InvalidSignature));
    assert_eq!(eng.full_memory_snapshot(), before_mem);
    assert_eq!(eng.lowest_unratified_slot(), 1);
    assert!(!eng.requested_digests().contains(&d10));
    eng.assert_speculation_consistent();

    // 2. Panic at every single StageOp across `change` + `evaluate_window_checks`:
    for op_idx in 1..=total_ops {
        eng.set_panic_after_stage_ops(Some(op_idx));
        let panicked = catch_unwind(AssertUnwindSafe(|| eng.receive(&trigger))).is_err();
        assert!(panicked, "expected injected panic at StageOp {op_idx}");
        eng.set_panic_after_stage_ops(None);
        assert_eq!(
            eng.full_memory_snapshot(),
            before_mem,
            "panic at StageOp {op_idx}/{total_ops} must roll back all writes"
        );
        eng.assert_speculation_consistent();
    }

    // 3. Clean replay after all injected failures matches the reference snapshot & ACCEPT(10)!
    let out = eng.receive(&trigger).unwrap();
    assert_eq!(out.len(), expected_out.len());
    assert!(out.iter().any(|o| {
        let p = ParsedFrame::parse(&o.frame, &|_| true).unwrap();
        p.message.slot == 10
            && matches!(
                p.message.body,
                MessageBody::Accept {
                    amendment_digest,
                    time,
                } if amendment_digest == d10 && time == STEP
            )
    }));
    assert_eq!(
        eng.full_memory_snapshot().canonical(),
        expected_mem.canonical()
    );
    eng.assert_speculation_consistent();
}

#[test]
fn with_cobalt_ids_refuses_duplicate_former_id() {
    let c = chain();
    let settings_digest = Digest([0x33; 48]);
    let members: Vec<CommitteeMember> = (0..6)
        .map(|i| {
            CommitteeMember::with_former_id(
                format!("v{}", i + 1),
                six().public[i],
                [i as u8 + 1; 64],
            )
        })
        .collect();
    let comm = CommitteeInfo::new(c, 7, members, settings_digest).unwrap();
    let valid_map: Vec<([u8; 32], ValidatorId)> = (0..6)
        .map(|i| {
            (
                sha3_256_bytes(format!("v{}", i + 1).as_bytes()),
                six().ids[i],
            )
        })
        .collect();
    assert!(comm.with_cobalt_ids(&valid_map).is_ok());

    // 1. 7-entry slice with a duplicate former ID covering all 6 members MUST be refused
    //    (previously `collect::<BTreeMap<_, _>>()` silently overwrote the first entry!).
    let mut dup_7 = vec![(valid_map[0].0, ValidatorId([0xee; 32]))];
    dup_7.extend_from_slice(&valid_map);
    assert_eq!(dup_7.len(), 7);
    assert_eq!(
        comm.with_cobalt_ids(&dup_7),
        Err(HandoverError::InvalidCommittee)
    );

    // 2. 6-entry slice with a duplicate former ID (missing member 5) MUST be refused.
    let mut dup_6 = valid_map.clone();
    dup_6[5].0 = valid_map[0].0;
    assert_eq!(
        comm.with_cobalt_ids(&dup_6),
        Err(HandoverError::InvalidCommittee)
    );

    // 3. Duplicate target Cobalt ID across two distinct former IDs MUST be refused.
    let mut dup_cobalt = valid_map;
    dup_cobalt[5].1 = dup_cobalt[0].1;
    assert_eq!(
        comm.with_cobalt_ids(&dup_cobalt),
        Err(HandoverError::InvalidCommittee)
    );
}

#[test]
fn cobalt_state_block_c_handover_enforces_single_owner_pq_quota() {
    use super::slots::{PQ_MAX_PROOFS_SETTING, PQ_MAX_VERIFY_UNITS_SETTING};
    use postfiat_types::pq_proof_quota::{
        PqBlockQuota, PqQuotaError, GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1,
        GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1,
        GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT,
    };
    use postfiat_types::{
        GovernanceAmendment, GovernanceAmendmentActivationRecord, GovernanceState, GovernanceVote,
        SignedGovernanceAuthorizationV2, GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        PQ_REHEARSAL_CHAIN_ID, PQ_REHEARSAL_GENESIS_HASH,
        SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2,
    };

    let c = chain();
    let (content, _) = real_start_content(&c);
    let raw = content.encode().unwrap();
    let digest = content.digest();
    let (running, signers_5) = six_running_committee();
    let x_c = NOON + 7_500;
    let block_c_height = 300u64;

    let validators: Vec<String> = (0..6).map(|i| format!("v{i}")).collect();
    let make_leg = |id: &str, kind: &str, value: u32, h: u64| {
        let quorum = validators.len() * 2 / 3 + 1;
        let support = validators[..quorum].to_vec();
        let votes: Vec<_> = support
            .iter()
            .enumerate()
            .map(|(idx, v)| GovernanceVote {
                vote_id: format!("vote-{id}-{idx}"),
                validator: v.clone(),
                accept: true,
            })
            .collect();
        let signed_authorizations = votes
            .iter()
            .map(|v| SignedGovernanceAuthorizationV2 {
                schema: SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2.into(),
                validator: v.validator.clone(),
                vote_id: v.vote_id.clone(),
                old_registry_root: "00".repeat(48),
                committee_epoch: 0,
                proposal_slot: h,
                expires_at_height: h,
                algorithm_id: "ML-DSA-65".into(),
                signature_hex: "01".into(),
            })
            .collect();
        GovernanceAmendment {
            amendment_id: id.into(),
            chain_id: PQ_REHEARSAL_CHAIN_ID.into(),
            genesis_hash: PQ_REHEARSAL_GENESIS_HASH.into(),
            protocol_version: 1,
            instance_id: format!("inst-{id}"),
            proposal_id: format!("prop-{id}"),
            certificate_id: format!("cert-{id}"),
            proposer: validators[0].clone(),
            validators: validators.clone(),
            quorum,
            kind: kind.into(),
            value,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            support,
            votes,
            signed_authorizations,
        }
    };
    let apply_leg = |gov: &mut GovernanceState, a: GovernanceAmendment, h: u64| {
        let rec = GovernanceAmendmentActivationRecord {
            schema: "postfiat.governance_amendment_activation_record.v1".into(),
            activation_record_id: format!("act-{}", a.amendment_id),
            amendment_id: a.amendment_id.clone(),
            chain_id: a.chain_id.clone(),
            genesis_hash: a.genesis_hash.clone(),
            protocol_version: a.protocol_version,
            batch_id: format!("batch-{h}"),
            kind: a.kind.clone(),
            value: a.value,
            previous_value: 0,
            new_value: a.value,
            activation_height: 0,
            veto_until_height: 0,
            activated_height: h,
        };
        gov.apply(a);
        gov.amendment_activation_records.push(rec);
    };

    let mut gov = GovernanceState::new(validators.len() as u32);
    gov.apply(make_leg(
        "atomic",
        GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
        1,
        1,
    ));
    apply_leg(
        &mut gov,
        make_leg(
            "start",
            GOVERNANCE_KIND_PQ_QUOTA_V1_ACTIVATION_HEIGHT,
            164,
            100,
        ),
        100,
    );

    // Before Block C: CobaltState has cobalt_start_height == None; legacy governance owns PQ quota.
    let mut state = CobaltState::default();
    assert_eq!(state.cobalt_start_height(), None);
    let pre_p = make_leg("p-8", GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1, 8, 235);
    let pre_u = make_leg(
        "u-2040",
        GOVERNANCE_KIND_PQ_MAX_VERIFY_UNITS_PER_BLOCK_V1,
        2040,
        235,
    );
    state
        .validate_legacy_pq_quota_subset(
            &gov,
            PQ_REHEARSAL_CHAIN_ID,
            PQ_REHEARSAL_GENESIS_HASH,
            1,
            235,
            &validators,
            true,
            &[&pre_p, &pre_u],
        )
        .unwrap();
    apply_leg(&mut gov, pre_p, 235); // due = 299 == C - 1
    apply_leg(&mut gov, pre_u, 235);
    assert_eq!(
        state
            .resolve_pq_block_quota(
                &gov,
                PQ_REHEARSAL_CHAIN_ID,
                PQ_REHEARSAL_GENESIS_HASH,
                1,
                299
            )
            .unwrap(),
        PqBlockQuota::new(8, 2040).unwrap()
    );

    // Install Block C at height 300 and carry over the active pre-C quota into CobaltState.
    upload_and_approve_content(
        &mut state,
        &c,
        &raw,
        digest,
        [0xaa; 32],
        &running,
        &signers_5,
        250,
        0,
        CommitteeTarget::Next,
    );
    let HandoverStartOutcome::StartedCobalt(installed) =
        state.advance_handover(block_c_height, x_c).unwrap()
    else {
        panic!("expected Block C start");
    };
    assert_eq!(state.cobalt_start_height(), Some(block_c_height));
    // Before seeding initial PQ quota, built_in_rule_catalog and post-C resolution fail closed.
    assert!(state.built_in_rule_catalog().is_err());
    assert_eq!(
        state.resolve_pq_block_quota(
            &gov,
            PQ_REHEARSAL_CHAIN_ID,
            PQ_REHEARSAL_GENESIS_HASH,
            1,
            block_c_height,
        ),
        Err(PqQuotaError::LocalUnavailable)
    );

    let carryover = gov
        .pq_block_quota_for_cobalt_start(
            PQ_REHEARSAL_CHAIN_ID,
            PQ_REHEARSAL_GENESIS_HASH,
            1,
            block_c_height,
        )
        .unwrap();
    // Regression (Kimi P1): once `set_block_c_predecessor` runs (and even after an empty
    // post-C block that leaves `last_slot == 0`), `install_pre_c_pq_quota` MUST be refused
    // so settings can never be mutated outside COB-17 after Block C.
    {
        let mut late_seed_state = state.clone();
        let late_block_c_id = Digest([0x77; 48]);
        late_seed_state
            .set_block_c_predecessor(late_block_c_id)
            .unwrap();
        let late_start = CobaltState::to_start_block(&installed, late_block_c_id).unwrap();
        let mut late_replay =
            BlockReplayState::new(late_start.clone(), BTreeMap::new(), BTreeMap::new()).unwrap();
        let empty_b1 = CobaltBlock {
            height: 1,
            x_ms: late_start.first_check_t_ms() + W,
            fields: CobaltBlockFields {
                z_ms: late_start.first_check_t_ms(),
                listed: Vec::new(),
            },
        };
        let empty_eff = late_replay.apply_block(&empty_b1).unwrap();
        late_seed_state
            .apply_post_c_block(&empty_b1, &empty_eff, &late_replay.waiting)
            .unwrap();
        assert_eq!(late_seed_state.active().unwrap().last_slot, 0);
        assert!(late_seed_state.install_pre_c_pq_quota(carryover).is_err());
    }

    state.install_pre_c_pq_quota(carryover).unwrap();
    // Double-seeding is refused.
    assert!(state.install_pre_c_pq_quota(carryover).is_err());
    let cat = state.built_in_rule_catalog().unwrap();
    assert_eq!(cat, RuleCatalog::built_in_from_pq_quota(carryover).unwrap());
    let block_c_id = Digest([0x77; 48]);
    state.set_block_c_predecessor(block_c_id).unwrap();
    let start_block = CobaltState::to_start_block(&installed, block_c_id).unwrap();
    let gen = state.block_c_genesis_built_in(&start_block).unwrap();
    assert_eq!(gen, start_block.genesis_built_in(carryover).unwrap());
    assert_eq!(gen.catalog, cat);

    // At height C: legacy PQ parameter mutations are REFUSED; Cobalt resolves carried-over (8, 2040).
    let post_c_leg = make_leg(
        "post-c-p",
        GOVERNANCE_KIND_PQ_MAX_PROOFS_PER_BLOCK_V1,
        4,
        block_c_height,
    );
    assert_eq!(
        state.validate_legacy_pq_quota_subset(
            &gov,
            PQ_REHEARSAL_CHAIN_ID,
            PQ_REHEARSAL_GENESIS_HASH,
            1,
            block_c_height,
            &validators,
            true,
            &[&post_c_leg],
        ),
        Err(PqQuotaError::GovernanceOrder)
    );
    assert_eq!(
        state
            .resolve_pq_block_quota(
                &gov,
                PQ_REHEARSAL_CHAIN_ID,
                PQ_REHEARSAL_GENESIS_HASH,
                1,
                block_c_height,
            )
            .unwrap(),
        PqBlockQuota::new(8, 2040).unwrap()
    );

    // Apply a post-C Cobalt block updating U_cap -> 4080 and P -> 16; resolve_pq_block_quota
    // immediately reflects Cobalt's new values at C + 1 while pre-C height C - 1 still reads legacy.
    let mut replay = BlockReplayState::new(
        start_block.clone(),
        cat.switches.clone(),
        cat.initial_settings(),
    )
    .unwrap();
    let a1 = Amendment {
        chain: c.clone(),
        slot: 1,
        previous: block_c_id,
        body: AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 4080,
        },
    };
    let a2 = Amendment {
        chain: c.clone(),
        slot: 2,
        previous: a1.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    };
    let t1 = start_block.first_check_t_ms();
    let post_c_block = CobaltBlock {
        height: 1,
        x_ms: t1 + STEP + W,
        fields: CobaltBlockFields {
            z_ms: t1 + STEP,
            listed: vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: a1,
                },
                ListedAmendment {
                    time_ms: t1 + STEP,
                    amendment: a2,
                },
            ],
        },
    };
    let eff = replay.apply_block(&post_c_block).unwrap();
    state
        .apply_post_c_block(&post_c_block, &eff, &replay.waiting)
        .unwrap();
    // Regression (GLM-5.4 P1): after any post-C slot mutates `active.settings` (`last_slot > 0`),
    // `built_in_rule_catalog()` and `block_c_genesis_built_in()` MUST fail closed so live post-C
    // values are never mistaken for Block C genesis values on restart.
    assert_eq!(
        state.built_in_rule_catalog(),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    assert_eq!(
        state.block_c_genesis_built_in(&start_block),
        Err(StartLedgerError::InvalidStartContent(Error::WrongSlot))
    );
    assert_eq!(
        state
            .resolve_pq_block_quota(
                &gov,
                PQ_REHEARSAL_CHAIN_ID,
                PQ_REHEARSAL_GENESIS_HASH,
                1,
                block_c_height + 1,
            )
            .unwrap(),
        PqBlockQuota::new(16, 4080).unwrap()
    );
    assert_eq!(
        state
            .resolve_pq_block_quota(
                &gov,
                PQ_REHEARSAL_CHAIN_ID,
                PQ_REHEARSAL_GENESIS_HASH,
                1,
                block_c_height - 1,
            )
            .unwrap(),
        PqBlockQuota::new(8, 2040).unwrap()
    );
}

#[test]
fn followup_957_1_apply_post_c_block_skips_trust_view_decode_when_empty() {
    let c = chain();
    let (content, _) = real_start_content(&c);
    let raw = content.encode().unwrap();
    let digest = content.digest();
    let (running, signers_5) = six_running_committee();
    let x_c = NOON + 7_500;
    let mut state = CobaltState::default();
    upload_and_approve_content(
        &mut state,
        &c,
        &raw,
        digest,
        [0xaa; 32],
        &running,
        &signers_5,
        250,
        0,
        CommitteeTarget::Next,
    );
    let HandoverStartOutcome::StartedCobalt(installed) = state.advance_handover(300, x_c).unwrap()
    else {
        panic!("expected StartedCobalt");
    };
    let block_c_id = Digest([0x77; 48]);
    state.set_block_c_predecessor(block_c_id).unwrap();
    let start_block = CobaltState::to_start_block(&installed, block_c_id).unwrap();

    // Corrupt the first validator's stored trust view bytes directly in test state.
    state
        .active_mut()
        .unwrap()
        .validators
        .values_mut()
        .next()
        .unwrap()
        .view = vec![0xff];
    let mut corrupted = state;

    // 1. Empty post-C block (`listed = []`, `waiting = []`) MUST succeed without decoding `v.view`!
    let empty_block = CobaltBlock {
        height: 1,
        x_ms: start_block.x_ms + STEP,
        fields: CobaltBlockFields {
            z_ms: start_block.z_ms,
            listed: Vec::new(),
        },
    };
    corrupted
        .apply_post_c_block(&empty_block, &AppliedBlockEffects::default(), &[])
        .expect("empty post-C block must skip decoding first validator trust view");

    // 2. Non-empty post-C block (`listed` non-empty) STILL decodes `v.view` to verify chain and fails!
    let listed_block = CobaltBlock {
        height: 2,
        x_ms: start_block.x_ms + 2 * STEP,
        fields: CobaltBlockFields {
            z_ms: start_block.first_check_t_ms(),
            listed: vec![ListedAmendment {
                time_ms: start_block.first_check_t_ms(),
                amendment: Amendment {
                    chain: content.chain.clone(),
                    slot: 1,
                    previous: start_block.id,
                    body: AmendmentBody::RuleSwitch {
                        name: "flag".into(),
                        enabled: true,
                    },
                },
            }],
        },
    };
    assert!(matches!(
        corrupted.apply_post_c_block(&listed_block, &AppliedBlockEffects::default(), &[]),
        Err(StartLedgerError::InvalidStartContent(_))
    ));
}
