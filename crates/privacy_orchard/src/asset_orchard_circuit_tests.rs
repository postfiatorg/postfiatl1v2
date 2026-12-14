use super::*;
use crate::asset_orchard::{
    asset_derive_nullifier, asset_orchard_accounting_record, asset_output_rho,
    encrypted_output_hash, hash_to_pallas_base, hash_to_pallas_scalar_nonzero, orchard_commit_ivk,
    orchard_psi, orchard_rcm, swap_binding_hash, AssetNoteOpening, AssetOrchardActionPublicFields,
    AssetOrchardBoundedBytes, AssetOrchardFieldElement, AssetOrchardPoint,
    AssetOrchardPricingClaim, AssetOrchardPricingPublicFields, AssetOrchardProofBytes,
    AssetOrchardSpendAuthSignature, AssetOrchardSwapAccountingRecord, AssetOrchardSwapAction,
    AssetOrchardSwapBindingHash, RandomizedVerificationKeyFields, ASSET_ORCHARD_ACTION_SCHEMA_V1,
    ASSET_ORCHARD_ACTION_VERSION_V1, ASSET_ORCHARD_CIRCUIT_ID_V1, ASSET_ORCHARD_DIVERSIFIER_BYTES,
    ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES, ASSET_ORCHARD_POOL_ID_V1,
    ASSET_ORCHARD_PROOF_SYSTEM_ID_V1, ASSET_ORCHARD_RSEED_BYTES,
};
use crate::asset_orchard_sinsemilla::asset_spend_auth_g;
use ff::PrimeField;
use halo2_proofs::dev::MockProver;
use incrementalmerkletree::{Hashable, Level};
use orchard::{
    note::ExtractedNoteCommitment,
    primitives::redpallas::{SigningKey, SpendAuth, VerificationKey},
    tree::MerkleHashOrchard,
};
use pasta_curves::{arithmetic::CurveExt, group::Curve};
use rand::rngs::OsRng;

const ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K: u32 = 16;
#[cfg(not(feature = "asset-orchard-vk-dev-env"))]
static PRIVATE_EGRESS_VK_ENV_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SWAP_VK_ENV_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn sample_point(seed: &[u8]) -> pallas::Affine {
    pallas::Point::hash_to_curve("postfiat.asset_orchard.circuit.test_point")(seed).to_affine()
}

fn public_fields() -> AssetOrchardActionPublicFields {
    AssetOrchardActionPublicFields {
        pool_domain: hash_to_pallas_base("test", b"pool").expect("pool"),
        anchor: hash_to_pallas_base("test", b"anchor").expect("anchor"),
        nullifiers: [
            hash_to_pallas_base("test", b"nf0").expect("nf0"),
            hash_to_pallas_base("test", b"nf1").expect("nf1"),
        ],
        randomized_verification_keys: [
            RandomizedVerificationKeyFields::from_affine(sample_point(b"rk0")).expect("rk0"),
            RandomizedVerificationKeyFields::from_affine(sample_point(b"rk1")).expect("rk1"),
        ],
        output_commitments: [
            hash_to_pallas_base("test", b"cmx0").expect("cmx0"),
            hash_to_pallas_base("test", b"cmx1").expect("cmx1"),
        ],
        encrypted_output_hashes: [
            encrypted_output_hash(0, b"eo0").expect("eo0"),
            encrypted_output_hash(1, b"eo1").expect("eo1"),
        ],
        pricing: test_pricing_public_fields(),
        fee: 0,
    }
}

fn test_pricing_claim() -> AssetOrchardPricingClaim {
    let base = AssetTag::derive("a651").expect("base tag");
    let quote = AssetTag::derive("pfUSDC").expect("quote tag");
    AssetOrchardPricingClaim {
        nav_epoch: 59,
        reserve_packet_hash: "ab".repeat(48),
        ratio_numerator: 9,
        ratio_denominator: 5,
        mode: "at_nav_with_band".to_string(),
        band_bps: 0,
        base_asset_tag_lo: base.lo,
        base_asset_tag_hi: base.hi,
        quote_asset_tag_lo: quote.lo,
        quote_asset_tag_hi: quote.hi,
    }
}

fn test_pricing_public_fields() -> AssetOrchardPricingPublicFields {
    let claim = test_pricing_claim();
    AssetOrchardPricingPublicFields {
        base_asset_tag: AssetTag {
            lo: claim.base_asset_tag_lo,
            hi: claim.base_asset_tag_hi,
        },
        quote_asset_tag: AssetTag {
            lo: claim.quote_asset_tag_lo,
            hi: claim.quote_asset_tag_hi,
        },
        ratio_numerator: claim.ratio_numerator,
        ratio_denominator: claim.ratio_denominator,
        commitment: claim.commitment_fields().expect("pricing commitment"),
    }
}

fn leg(asset_id: &str, value: u64) -> AssetOrchardSwapPrivateLeg {
    AssetOrchardSwapPrivateLeg {
        asset_tag: AssetTag::derive(asset_id).expect("asset tag"),
        value,
    }
}

fn note_witness(
    pool_domain: pallas::Base,
    asset_id: &str,
    value: u64,
    seed: u8,
) -> AssetOrchardSwapNoteWitness {
    let rho = hash_to_pallas_base("test", &[b"rho".as_slice(), &[seed]].concat()).expect("rho");
    note_witness_with_rho(pool_domain, asset_id, value, seed, rho)
}

fn note_witness_with_rho(
    pool_domain: pallas::Base,
    asset_id: &str,
    value: u64,
    seed: u8,
    rho: pallas::Base,
) -> AssetOrchardSwapNoteWitness {
    let mut diversifier = [0u8; ASSET_ORCHARD_DIVERSIFIER_BYTES];
    diversifier.fill(seed);
    let rseed = [seed; ASSET_ORCHARD_RSEED_BYTES];
    let nk = hash_to_pallas_base("test", &[b"nk".as_slice(), &[seed]].concat()).expect("nk");
    let ak = sample_point(&[b"ak".as_slice(), &[seed]].concat());
    let alpha = pallas::Scalar::from(u64::from(seed) + 10_000);
    let rivk = pallas::Scalar::from(u64::from(seed) + 20_000);
    let g_d = sample_point(&[b"g_d".as_slice(), &[seed]].concat());
    let ivk = orchard_commit_ivk(ak, nk, rivk).expect("ivk");
    let ivk_scalar = pallas::Scalar::from_repr(ivk.to_repr()).expect("ivk scalar");
    let pk_d = (pallas::Point::from(g_d) * ivk_scalar).to_affine();
    let note = AssetNoteOpening {
        diversifier,
        g_d: g_d.into(),
        pk_d: pk_d.into(),
        asset_tag: AssetTag::derive(asset_id).expect("asset tag"),
        value,
        rho: rho.into(),
        psi: orchard_psi(&rseed, rho).expect("psi").into(),
        rcm: orchard_rcm(&rseed, rho).expect("rcm").into(),
    };
    AssetOrchardSwapNoteWitness::from_note_with_nk(pool_domain, note, nk.into())
        .expect("note witness")
        .with_spend_authority(AssetOrchardSpendAuthorityWitness {
            ak: ak.into(),
            alpha: alpha.into(),
            rivk: rivk.into(),
        })
}

fn spend_auth_signing_key(seed: u64) -> SigningKey<SpendAuth> {
    SigningKey::try_from(pallas::Scalar::from(seed).to_repr()).expect("spend auth key")
}

fn verification_key_affine(key: &VerificationKey<SpendAuth>) -> pallas::Affine {
    let bytes = <[u8; 32]>::from(key);
    Option::<pallas::Affine>::from(pallas::Affine::from_bytes(&bytes)).expect("valid key")
}

fn note_witness_with_signing_key(
    pool_domain: pallas::Base,
    asset_id: &str,
    value: u64,
    seed: u8,
    rho: pallas::Base,
    signing_key: &SigningKey<SpendAuth>,
) -> AssetOrchardSwapNoteWitness {
    let mut diversifier = [0u8; ASSET_ORCHARD_DIVERSIFIER_BYTES];
    diversifier.fill(seed);
    let rseed = [seed; ASSET_ORCHARD_RSEED_BYTES];
    let nk = hash_to_pallas_base("test", &[b"nk".as_slice(), &[seed]].concat()).expect("nk");
    let alpha = pallas::Scalar::from(u64::from(seed) + 10_000);
    let rivk = pallas::Scalar::from(u64::from(seed) + 20_000);
    let ak = verification_key_affine(&VerificationKey::from(signing_key));
    let g_d = sample_point(&[b"g_d".as_slice(), &[seed]].concat());
    let ivk = orchard_commit_ivk(ak, nk, rivk).expect("ivk");
    let ivk_scalar = pallas::Scalar::from_repr(ivk.to_repr()).expect("ivk scalar");
    let pk_d = (pallas::Point::from(g_d) * ivk_scalar).to_affine();
    let note = AssetNoteOpening {
        diversifier,
        g_d: g_d.into(),
        pk_d: pk_d.into(),
        asset_tag: AssetTag::derive(asset_id).expect("asset tag"),
        value,
        rho: rho.into(),
        psi: orchard_psi(&rseed, rho).expect("psi").into(),
        rcm: orchard_rcm(&rseed, rho).expect("rcm").into(),
    };
    AssetOrchardSwapNoteWitness::from_note_with_nk(pool_domain, note, nk.into())
        .expect("note witness")
        .with_spend_authority(AssetOrchardSpendAuthorityWitness {
            ak: ak.into(),
            alpha: alpha.into(),
            rivk: rivk.into(),
        })
}

#[test]
fn swap_builder_alpha_randomizes_rk_for_repeated_public_commitment() {
    let chain_id = "postfiat-wan-devnet";
    let genesis_hash = [7u8; 32];
    let protocol_version = 2;
    let note = crate::asset_orchard::build_asset_orchard_wallet_note(
        chain_id,
        genesis_hash,
        protocol_version,
        "a651",
        5,
        &"11".repeat(32),
    )
    .expect("wallet note");
    let signing_key = asset_orchard_spend_signing_key(&note).expect("signing key");

    let first = spend_authority_from_wallet_note(&note, &signing_key).expect("first alpha");
    let second = spend_authority_from_wallet_note(&note, &signing_key).expect("second alpha");
    assert_eq!(*first.ak, *second.ak);
    assert_ne!(*first.alpha, *second.alpha);

    let first_rk =
        (pallas::Point::from(*first.ak) + asset_spend_auth_g() * *first.alpha).to_affine();
    let second_rk =
        (pallas::Point::from(*second.ak) + asset_spend_auth_g() * *second.alpha).to_affine();
    assert_ne!(first_rk, second_rk);

    let old_public_alpha = hash_to_pallas_scalar_nonzero(
        "postfiat.asset_orchard.swap_builder.alpha.v1",
        note.output_commitment.as_hex().as_bytes(),
    )
    .expect("old deterministic alpha");
    let old_public_rk =
        (pallas::Point::from(*first.ak) + asset_spend_auth_g() * old_public_alpha).to_affine();
    assert_ne!(first_rk, old_public_rk);
    assert_ne!(second_rk, old_public_rk);
}

#[test]
fn private_egress_alpha_sampler_uses_fresh_randomness() {
    let first = private_egress_spend_randomizer();
    let second = private_egress_spend_randomizer();
    assert_ne!(*first, *second);
}

#[test]
fn private_primary_redeem_builder_rejects_wrong_input_asset_before_proving() {
    let chain_id = "postfiat-wan-private-primary-redeem-wrong-asset-test";
    let genesis_hash =
        crate::asset_orchard_domain_genesis_hash(&"79".repeat(48)).expect("genesis adapter");
    let settlement_asset_id = "02".repeat(48);
    let native_nav_asset_id = "52".repeat(48);
    let wrong_note = crate::build_asset_orchard_wallet_note(
        chain_id,
        genesis_hash,
        3,
        &settlement_asset_id,
        1_000_000,
        &"71".repeat(32),
    )
    .expect("wrong-asset note");
    let commitments = [wrong_note.output_commitment.as_hex().to_string()];
    let error = build_asset_orchard_private_primary_redeem_action(
        chain_id,
        genesis_hash,
        3,
        wrong_note,
        &"72".repeat(32),
        "pftl-a666-ethereum-wA666-usdc-v1",
        "pf-test-owner",
        "pf-test-settlement-recipient",
        &"73".repeat(48),
        &"74".repeat(32),
        2,
        2,
        &"75".repeat(48),
        1,
        &"76".repeat(48),
        1_000_000,
        999_500,
        1_000,
        &settlement_asset_id,
        &native_nav_asset_id,
        &commitments,
    )
    .expect_err("settlement note cannot be redeemed as NAV");
    assert_eq!(
        error.code(),
        "asset_orchard_private_primary_issue_asset_id_mismatch"
    );
}

#[test]
#[ignore = "two full private-egress proofs are release-scale"]
fn private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs() {
    let chain_id = "postfiat-wan-private-primary-test";
    let genesis_hash_hex = "77".repeat(48);
    let genesis_hash =
        crate::asset_orchard_domain_genesis_hash(&genesis_hash_hex).expect("genesis adapter");
    let protocol_version = 3;
    let settlement_asset_id = "02".repeat(48);
    let native_nav_asset_id = "52".repeat(48);
    let input_note = crate::build_asset_orchard_wallet_note(
        chain_id,
        genesis_hash,
        protocol_version,
        &settlement_asset_id,
        1_005_000,
        &"31".repeat(32),
    )
    .expect("settlement note");
    let commitments = [input_note.output_commitment.as_hex().to_string()];
    AssetOrchardPrivateEgressProvingKey::cached().expect("prewarm private-egress proving key");
    let built = build_asset_orchard_private_primary_issue_action(
        chain_id,
        genesis_hash,
        protocol_version,
        input_note,
        &"32".repeat(32),
        "pftl-a666-ethereum-wA666-usdc-v1",
        "pf-test-subscriber",
        "0x1111111111111111111111111111111111111111",
        &"41".repeat(48),
        &"42".repeat(32),
        2,
        2,
        &"43".repeat(48),
        1,
        &"44".repeat(48),
        1_000_000,
        1_005_000,
        1_000,
        &settlement_asset_id,
        &native_nav_asset_id,
        &commitments,
    )
    .expect("private-primary action");
    eprintln!(
        "private_primary_proof_timing={}",
        serde_json::to_string(&built.proof_timing).expect("serialize proof timing")
    );
    let domain = crate::OrchardAuthorizingDomain::new(
        chain_id,
        genesis_hash_hex,
        protocol_version,
        ASSET_ORCHARD_POOL_ID_V1,
    )
    .expect("domain");
    crate::verify_serialized_asset_orchard_private_primary_issue_action_with_cutover(
        &built.action,
        &domain,
        &settlement_asset_id,
        &native_nav_asset_id,
        true,
    )
    .expect("both proofs verify");
    assert_eq!(built.output_note.value, 1_000_000);
    assert_eq!(
        built.action.output_validity_action.amount,
        built.action.mint_amount_atoms
    );
}

#[test]
#[ignore = "two full private-egress proofs are release-scale"]
fn private_primary_redeem_builder_proves_exact_output_and_verifies_both_proofs() {
    let chain_id = "postfiat-wan-private-primary-redeem-test";
    let genesis_hash_hex = "78".repeat(48);
    let genesis_hash =
        crate::asset_orchard_domain_genesis_hash(&genesis_hash_hex).expect("genesis adapter");
    let protocol_version = 3;
    let settlement_asset_id = "02".repeat(48);
    let native_nav_asset_id = "52".repeat(48);
    let input_note = crate::build_asset_orchard_wallet_note(
        chain_id,
        genesis_hash,
        protocol_version,
        &native_nav_asset_id,
        1_000_000,
        &"51".repeat(32),
    )
    .expect("NAV note");
    let commitments = [input_note.output_commitment.as_hex().to_string()];
    let built = build_asset_orchard_private_primary_redeem_action(
        chain_id,
        genesis_hash,
        protocol_version,
        input_note,
        &"52".repeat(32),
        "pftl-a666-ethereum-wA666-usdc-v1",
        "pf-test-owner",
        "pf-test-settlement-recipient",
        &"61".repeat(48),
        &"62".repeat(32),
        2,
        2,
        &"63".repeat(48),
        1,
        &"64".repeat(48),
        1_000_000,
        999_500,
        1_000,
        &settlement_asset_id,
        &native_nav_asset_id,
        &commitments,
    )
    .expect("private-primary redeem action");
    let domain = crate::OrchardAuthorizingDomain::new(
        chain_id,
        genesis_hash_hex,
        protocol_version,
        ASSET_ORCHARD_POOL_ID_V1,
    )
    .expect("domain");
    crate::verify_serialized_asset_orchard_private_primary_issue_action_with_cutover(
        &built.action,
        &domain,
        &settlement_asset_id,
        &native_nav_asset_id,
        true,
    )
    .expect("both proofs verify");
    assert!(built.action.is_private_primary_redeem());
    assert_eq!(built.output_note.asset_id, settlement_asset_id);
    assert_eq!(built.output_note.value, 999_500);
    assert_eq!(
        built.action.output_validity_action.amount,
        built.action.settlement_value_atoms
    );
}

fn note_swap_witnesses(
    pool_domain: pallas::Base,
) -> (
    [AssetOrchardSwapNoteWitness; 2],
    [AssetOrchardSwapNoteWitness; 2],
    pallas::Base,
) {
    let input0 = note_witness(pool_domain, "a651", 5, 11);
    let input1 = note_witness(pool_domain, "pfUSDC", 9, 12);
    let (anchor, witnesses) = asset_merkle_witnesses([input0.cmx, input1.cmx]);
    let inputs_for_context = [
        input0.clone().with_merkle_witness(witnesses[0].clone()),
        input1.clone().with_merkle_witness(witnesses[1].clone()),
    ];
    let nullifiers = note_swap_nullifiers(pool_domain, &inputs_for_context);
    let rks = note_swap_rks(&inputs_for_context);
    let output0_rho =
        asset_output_rho(pool_domain, anchor, nullifiers, rks, 0).expect("output0 rho");
    let output1_rho =
        asset_output_rho(pool_domain, anchor, nullifiers, rks, 1).expect("output1 rho");
    (
        inputs_for_context,
        [
            note_witness_with_rho(pool_domain, "pfUSDC", 9, 21, output0_rho),
            note_witness_with_rho(pool_domain, "a651", 5, 22, output1_rho),
        ],
        anchor,
    )
}

fn signed_note_swap_witnesses(
    pool_domain: pallas::Base,
    signing_keys: [&SigningKey<SpendAuth>; ASSET_ORCHARD_LEG_COUNT],
) -> (
    [AssetOrchardSwapNoteWitness; 2],
    [AssetOrchardSwapNoteWitness; 2],
    pallas::Base,
) {
    let input0 = note_witness_with_signing_key(
        pool_domain,
        "a651",
        5,
        31,
        hash_to_pallas_base("test", b"signed-rho0").expect("rho0"),
        signing_keys[0],
    );
    let input1 = note_witness_with_signing_key(
        pool_domain,
        "pfUSDC",
        9,
        32,
        hash_to_pallas_base("test", b"signed-rho1").expect("rho1"),
        signing_keys[1],
    );
    let (anchor, witnesses) = asset_merkle_witnesses([input0.cmx, input1.cmx]);
    let inputs_for_context = [
        input0.clone().with_merkle_witness(witnesses[0].clone()),
        input1.clone().with_merkle_witness(witnesses[1].clone()),
    ];
    let nullifiers = note_swap_nullifiers(pool_domain, &inputs_for_context);
    let rks = note_swap_rks(&inputs_for_context);
    let output0_rho =
        asset_output_rho(pool_domain, anchor, nullifiers, rks, 0).expect("output0 rho");
    let output1_rho =
        asset_output_rho(pool_domain, anchor, nullifiers, rks, 1).expect("output1 rho");
    (
        inputs_for_context,
        [
            note_witness_with_rho(pool_domain, "pfUSDC", 9, 41, output0_rho),
            note_witness_with_rho(pool_domain, "a651", 5, 42, output1_rho),
        ],
        anchor,
    )
}

fn asset_merkle_witnesses(
    leaves: [pallas::Base; ASSET_ORCHARD_LEG_COUNT],
) -> (
    pallas::Base,
    [AssetOrchardMerkleWitness; ASSET_ORCHARD_LEG_COUNT],
) {
    let leaves = leaves
        .iter()
        .copied()
        .map(merkle_hash_from_cmx)
        .collect::<Vec<_>>();
    let root = merkle_root_from_nodes(leaves.clone());
    (
        base_from_merkle_hash(&root),
        [
            merkle_witness_from_nodes(leaves.clone(), 0),
            merkle_witness_from_nodes(leaves, 1),
        ],
    )
}

fn merkle_hash_from_cmx(cmx: pallas::Base) -> MerkleHashOrchard {
    let bytes = cmx.to_repr();
    let extracted = ExtractedNoteCommitment::from_bytes(&bytes).expect("canonical cmx");
    MerkleHashOrchard::from_cmx(&extracted)
}

fn base_from_merkle_hash(hash: &MerkleHashOrchard) -> pallas::Base {
    pallas::Base::from_repr(hash.to_bytes()).expect("canonical merkle hash")
}

fn merkle_root_from_nodes(mut level_nodes: Vec<MerkleHashOrchard>) -> MerkleHashOrchard {
    for level in 0..ASSET_ORCHARD_MERKLE_DEPTH {
        let level = Level::from(level as u8);
        let empty = MerkleHashOrchard::empty_root(level);
        let mut next_level = Vec::with_capacity(level_nodes.len().div_ceil(2));
        for chunk in level_nodes.chunks(2) {
            let left = &chunk[0];
            let right = chunk.get(1).unwrap_or(&empty);
            next_level.push(MerkleHashOrchard::combine(level, left, right));
        }
        level_nodes = next_level;
    }
    level_nodes[0]
}

fn merkle_witness_from_nodes(
    mut level_nodes: Vec<MerkleHashOrchard>,
    position: usize,
) -> AssetOrchardMerkleWitness {
    let mut current_index = position;
    let mut auth_path = Vec::with_capacity(ASSET_ORCHARD_MERKLE_DEPTH);
    for level in 0..ASSET_ORCHARD_MERKLE_DEPTH {
        let level = Level::from(level as u8);
        let empty = MerkleHashOrchard::empty_root(level);
        let sibling_index = if current_index % 2 == 0 {
            current_index + 1
        } else {
            current_index - 1
        };
        let sibling = level_nodes.get(sibling_index).unwrap_or(&empty);
        auth_path.push(base_from_merkle_hash(sibling));

        let mut next_level = Vec::with_capacity(level_nodes.len().div_ceil(2));
        for chunk in level_nodes.chunks(2) {
            let left = &chunk[0];
            let right = chunk.get(1).unwrap_or(&empty);
            next_level.push(MerkleHashOrchard::combine(level, left, right));
        }
        level_nodes = next_level;
        current_index /= 2;
    }
    AssetOrchardMerkleWitness {
        position: position as u32,
        auth_path: auth_path.try_into().expect("fixed-depth auth path"),
    }
}

fn note_swap_nullifiers(
    pool_domain: pallas::Base,
    inputs: &[AssetOrchardSwapNoteWitness; 2],
) -> [pallas::Base; 2] {
    [
        asset_derive_nullifier(
            pool_domain,
            *inputs[0].nk,
            *inputs[0].note.rho,
            *inputs[0].note.psi,
            inputs[0].cmx,
        )
        .expect("nf0"),
        asset_derive_nullifier(
            pool_domain,
            *inputs[1].nk,
            *inputs[1].note.rho,
            *inputs[1].note.psi,
            inputs[1].cmx,
        )
        .expect("nf1"),
    ]
}

fn note_swap_rks(
    inputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
) -> [RandomizedVerificationKeyFields; ASSET_ORCHARD_LEG_COUNT] {
    inputs.each_ref().map(|input| {
        let authority = input.spend_authority.as_ref().expect("spend authority");
        let rk = (pallas::Point::from(*authority.ak) + asset_spend_auth_g() * *authority.alpha)
            .to_affine();
        RandomizedVerificationKeyFields::from_affine(rk).expect("rk")
    })
}

fn note_swap_rk_points(
    inputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
) -> [pallas::Affine; ASSET_ORCHARD_LEG_COUNT] {
    inputs.each_ref().map(|input| {
        let authority = input.spend_authority.as_ref().expect("spend authority");
        (pallas::Point::from(*authority.ak) + asset_spend_auth_g() * *authority.alpha).to_affine()
    })
}

fn asset_swap_test_domain() -> crate::OrchardAuthorizingDomain {
    crate::OrchardAuthorizingDomain::new(
        "postfiat-test",
        "a".repeat(96),
        1,
        ASSET_ORCHARD_POOL_ID_V1,
    )
    .expect("asset-orchard domain")
}

fn asset_orchard_pool_domain_for_domain(domain: &crate::OrchardAuthorizingDomain) -> pallas::Base {
    crate::asset_orchard::AssetOrchardSwapAction::expected_pool_domain(
        &domain.chain_id,
        crate::asset_orchard_domain_genesis_hash(&domain.genesis_hash).expect("genesis32"),
        domain.protocol_version,
    )
    .expect("pool domain")
}

fn asset_orchard_public_fields_from_witness(
    domain: &crate::OrchardAuthorizingDomain,
    inputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
    outputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
    anchor: pallas::Base,
    encrypted_outputs: &[AssetOrchardBoundedBytes; ASSET_ORCHARD_LEG_COUNT],
) -> AssetOrchardActionPublicFields {
    let pool_domain = asset_orchard_pool_domain_for_domain(domain);
    AssetOrchardActionPublicFields {
        pool_domain,
        anchor,
        nullifiers: note_swap_nullifiers(pool_domain, inputs),
        randomized_verification_keys: note_swap_rks(inputs),
        output_commitments: [outputs[0].cmx, outputs[1].cmx],
        encrypted_output_hashes: [
            encrypted_output_hash(0, &encrypted_outputs[0].to_bytes().expect("eo0 bytes"))
                .expect("eo0 hash"),
            encrypted_output_hash(1, &encrypted_outputs[1].to_bytes().expect("eo1 bytes"))
                .expect("eo1 hash"),
        ],
        pricing: test_pricing_public_fields(),
        fee: 0,
    }
}

fn asset_orchard_test_encrypted_outputs() -> [AssetOrchardBoundedBytes; ASSET_ORCHARD_LEG_COUNT] {
    [
        AssetOrchardBoundedBytes::from_bytes(
            b"asset-orchard-eo0",
            ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES,
        )
        .expect("eo0"),
        AssetOrchardBoundedBytes::from_bytes(
            b"asset-orchard-eo1",
            ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES,
        )
        .expect("eo1"),
    ]
}

fn asset_orchard_test_accounting_record(
    output_commitment: pallas::Base,
    asset_id: &str,
    amount: u64,
    blinding_seed: &[u8],
) -> AssetOrchardSwapAccountingRecord {
    let tag = AssetTag::derive(asset_id).expect("asset tag");
    let output_commitment = AssetOrchardFieldElement::from_field(output_commitment);
    let blinding = crate::hash_to_pallas_scalar_nonzero(
        "postfiat.asset_orchard.circuit.test.accounting_blinding",
        blinding_seed,
    )
    .expect("accounting blinding");
    asset_orchard_accounting_record(&output_commitment, tag, amount, blinding)
        .expect("accounting record")
}

fn asset_orchard_test_accounting_inputs(
    inputs: &[AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
) -> Vec<AssetOrchardSwapAccountingRecord> {
    vec![
        asset_orchard_test_accounting_record(inputs[0].cmx, "a651", 5, b"a651"),
        asset_orchard_test_accounting_record(inputs[1].cmx, "pfUSDC", 9, b"pfUSDC"),
    ]
}

fn asset_orchard_test_accounting_outputs(
    output_commitments: [pallas::Base; ASSET_ORCHARD_LEG_COUNT],
) -> Vec<AssetOrchardSwapAccountingRecord> {
    vec![
        asset_orchard_test_accounting_record(output_commitments[0], "pfUSDC", 9, b"pfUSDC"),
        asset_orchard_test_accounting_record(output_commitments[1], "a651", 5, b"a651"),
    ]
}

fn signed_asset_orchard_action_from_witness(
    domain: &crate::OrchardAuthorizingDomain,
    inputs: [AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
    outputs: [AssetOrchardSwapNoteWitness; ASSET_ORCHARD_LEG_COUNT],
    anchor: pallas::Base,
    signing_keys: [&SigningKey<SpendAuth>; ASSET_ORCHARD_LEG_COUNT],
    proof: Vec<u8>,
) -> AssetOrchardSwapAction {
    let encrypted_outputs = asset_orchard_test_encrypted_outputs();
    let rk_points = note_swap_rk_points(&inputs);
    let fields = asset_orchard_public_fields_from_witness(
        domain,
        &inputs,
        &outputs,
        anchor,
        &encrypted_outputs,
    );
    let binding =
        AssetOrchardSwapBindingHash::from_bytes(&swap_binding_hash(&fields).expect("binding"));
    let placeholder = AssetOrchardSpendAuthSignature::from_orchard(
        &signing_keys[0].sign(OsRng, b"asset-orchard-placeholder"),
    );
    let mut action = AssetOrchardSwapAction {
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: ASSET_ORCHARD_ACTION_SCHEMA_V1.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: ASSET_ORCHARD_CIRCUIT_ID_V1.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(fields.pool_domain),
        anchor: AssetOrchardFieldElement::from_field(fields.anchor),
        nullifiers: fields
            .nullifiers
            .into_iter()
            .map(AssetOrchardFieldElement::from_field)
            .collect(),
        randomized_verification_keys: rk_points
            .into_iter()
            .map(|rk| AssetOrchardPoint::from_affine(rk).expect("rk point"))
            .collect(),
        output_commitments: fields
            .output_commitments
            .into_iter()
            .map(AssetOrchardFieldElement::from_field)
            .collect(),
        encrypted_outputs: encrypted_outputs.to_vec(),
        accounting_inputs: asset_orchard_test_accounting_inputs(&inputs),
        accounting_outputs: asset_orchard_test_accounting_outputs(fields.output_commitments),
        pricing_claim: test_pricing_claim(),
        swap_binding_hash: binding,
        fee: 0,
        proof: AssetOrchardProofBytes::from_bytes(&proof).expect("proof bytes"),
        spend_authorization_signatures: vec![placeholder.clone(), placeholder],
    };
    let genesis_hash =
        crate::asset_orchard_domain_genesis_hash(&domain.genesis_hash).expect("genesis32");
    let sighash = action
        .sighash(&domain.chain_id, genesis_hash, domain.protocol_version)
        .expect("sighash");
    action.spend_authorization_signatures = signing_keys
        .into_iter()
        .zip(inputs.iter())
        .map(|(key, input)| {
            let alpha = &input
                .spend_authority
                .as_ref()
                .expect("spend authority")
                .alpha;
            AssetOrchardSpendAuthSignature::from_orchard(
                &key.randomize(alpha).sign(OsRng, &sighash),
            )
        })
        .collect();
    action.validate().expect("signed action validates");
    action
}

#[test]
fn conservation_core_accepts_pairwise_private_swap() {
    let fields = public_fields();
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("pfUSDC", 9), leg("a651", 5)],
        true,
        &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    prover.assert_satisfied();
}

#[test]
fn pow5_chip_matches_reference_poseidon_for_randomized_action_vectors() {
    for vector in 0u8..8 {
        let mut fields = public_fields();
        let field = |label: &str, suffix: u8| {
            hash_to_pallas_base(label, &[vector, suffix]).expect("randomized field")
        };
        fields.pool_domain = field("p10.pool", 0);
        fields.anchor = field("p10.anchor", 0);
        fields.nullifiers = [field("p10.nullifier", 0), field("p10.nullifier", 1)];
        fields.output_commitments = [field("p10.output", 0), field("p10.output", 1)];
        fields.encrypted_output_hashes = [
            encrypted_output_hash(0, &[vector, 0]).expect("encrypted output hash 0"),
            encrypted_output_hash(1, &[vector, 1]).expect("encrypted output hash 1"),
        ];
        fields.randomized_verification_keys = [
            RandomizedVerificationKeyFields::from_affine(sample_point(&[vector, 0]))
                .expect("randomized key 0"),
            RandomizedVerificationKeyFields::from_affine(sample_point(&[vector, 1]))
                .expect("randomized key 1"),
        ];

        let circuit = AssetOrchardSwapConservationCircuit::new(
            [leg("a651", 5), leg("pfUSDC", 9)],
            [leg("pfUSDC", 9), leg("a651", 5)],
            true,
            &fields,
        )
        .expect("differential circuit");
        let instance = circuit
            .public_instance()
            .expect("reference public instance");
        let prover = MockProver::run(
            ASSET_ORCHARD_CONSERVATION_CORE_K,
            &circuit,
            vec![instance.to_vec()],
        )
        .expect("Pow5 differential prover");
        prover.assert_satisfied();
    }
}

#[test]
fn pricing_binding_rejects_forged_ratio_for_private_amounts() {
    let mut fields = public_fields();
    fields.pricing.ratio_numerator = 10;
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("pfUSDC", 9), leg("a651", 5)],
        true,
        &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");
    assert!(prover.verify().is_err(), "forged ratio must not satisfy");
}

#[test]
fn pricing_binding_accepts_deterministic_floor_rounding() {
    let mut fields = public_fields();
    fields.pricing.ratio_numerator = 820_102_177;
    fields.pricing.ratio_denominator = 100_000_000;
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 1), leg("pfUSDC", 8)],
        [leg("pfUSDC", 8), leg("a651", 1)],
        true,
        &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");
    prover.assert_satisfied();
}

#[test]
fn pricing_binding_accepts_pfusdc_to_pnok_demo_fix_exactly() {
    let mut fields = public_fields();
    fields.pricing.base_asset_tag = AssetTag::derive("pfUSDC").expect("pfUSDC tag");
    fields.pricing.quote_asset_tag = AssetTag::derive("pNOK").expect("pNOK tag");
    fields.pricing.ratio_numerator = 21;
    fields.pricing.ratio_denominator = 2_000_000;
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("pfUSDC", 20_000_000), leg("pNOK", 210)],
        [leg("pNOK", 210), leg("pfUSDC", 20_000_000)],
        true,
        &fields,
    )
    .expect("pNOK FIX circuit");
    let instance = circuit.public_instance().expect("pNOK FIX instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("pNOK FIX mock prover");
    prover.assert_satisfied();
}

#[test]
fn pricing_binding_rejects_one_atom_pnok_demo_fix_deviation() {
    let mut fields = public_fields();
    fields.pricing.base_asset_tag = AssetTag::derive("pfUSDC").expect("pfUSDC tag");
    fields.pricing.quote_asset_tag = AssetTag::derive("pNOK").expect("pNOK tag");
    fields.pricing.ratio_numerator = 21;
    fields.pricing.ratio_denominator = 2_000_000;
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("pfUSDC", 20_000_000), leg("pNOK", 211)],
        [leg("pNOK", 211), leg("pfUSDC", 20_000_000)],
        true,
        &fields,
    )
    .expect("off-fix pNOK circuit");
    let instance = circuit.public_instance().expect("off-fix pNOK instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("off-fix pNOK mock prover");
    assert!(
        prover.verify().is_err(),
        "one extra pNOK must violate the FIX"
    );
}

#[test]
fn pricing_binding_rejects_non_floor_rounded_private_value() {
    let mut fields = public_fields();
    fields.pricing.ratio_numerator = 820_102_177;
    fields.pricing.ratio_denominator = 100_000_000;
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 1), leg("pfUSDC", 9)],
        [leg("pfUSDC", 9), leg("a651", 1)],
        true,
        &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");
    assert!(
        prover.verify().is_err(),
        "non-floor rounded quote value must not satisfy"
    );
}

#[test]
fn pricing_binding_rejects_private_asset_order_under_constraint() {
    let fields = public_fields();
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("pfUSDC", 5), leg("a651", 9)],
        [leg("a651", 9), leg("pfUSDC", 5)],
        true,
        &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");
    assert!(
        prover.verify().is_err(),
        "asset-order substitution must not satisfy"
    );
}

#[test]
fn pricing_claim_commitment_changes_on_epoch_or_packet_mismatch() {
    let original = test_pricing_claim();
    let mut wrong_epoch = original.clone();
    wrong_epoch.nav_epoch += 1;
    let mut wrong_packet = original.clone();
    wrong_packet.reserve_packet_hash = "cd".repeat(48);
    assert_ne!(
        original.commitment_fields().unwrap(),
        wrong_epoch.commitment_fields().unwrap()
    );
    assert_ne!(
        original.commitment_fields().unwrap(),
        wrong_packet.commitment_fields().unwrap()
    );
}

#[test]
fn conservation_core_accepts_uniform_private_swap_selectors() {
    for (selector_rows, outputs) in [
        ([false, false, false], [leg("a651", 5), leg("pfUSDC", 9)]),
        ([true, true, true], [leg("pfUSDC", 9), leg("a651", 5)]),
    ] {
        let fields = public_fields();
        let circuit = AssetOrchardSwapConservationCircuit {
            inputs: [Some(leg("a651", 5)), Some(leg("pfUSDC", 9))],
            outputs: outputs.map(Some),
            input_notes: [None, None],
            output_notes: [None, None],
            permutation_swap: None,
            permutation_swap_rows: Some(selector_rows),
            public_instance: Some(fields.public_instance().expect("instance")),
        };
        let instance = circuit.public_instance().expect("instance");
        let prover = MockProver::run(
            ASSET_ORCHARD_CONSERVATION_CORE_K,
            &circuit,
            vec![instance.to_vec()],
        )
        .expect("mock prover");

        prover.assert_satisfied();
    }
}

#[test]
fn conservation_core_rejects_split_private_swap_selectors() {
    for (selector_rows, outputs) in [
        ([true, true, false], [leg("pfUSDC", 5), leg("a651", 9)]),
        ([false, false, true], [leg("a651", 9), leg("pfUSDC", 5)]),
    ] {
        let fields = public_fields();
        let circuit = AssetOrchardSwapConservationCircuit {
            inputs: [Some(leg("a651", 5)), Some(leg("pfUSDC", 9))],
            outputs: outputs.map(Some),
            input_notes: [None, None],
            output_notes: [None, None],
            permutation_swap: None,
            permutation_swap_rows: Some(selector_rows),
            public_instance: Some(fields.public_instance().expect("instance")),
        };
        let instance = circuit.public_instance().expect("instance");
        let prover = MockProver::run(
            ASSET_ORCHARD_CONSERVATION_CORE_K,
            &circuit,
            vec![instance.to_vec()],
        )
        .expect("mock prover");

        assert!(
            prover.verify().is_err(),
            "MockProver accepted split selector rows {selector_rows:?}"
        );
    }
}

#[test]
fn conservation_core_rejects_forged_nonconserving_swap() {
    let fields = public_fields();
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("pfUSDC", 10), leg("a651", 5)],
        true,
        &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
fn conservation_core_rejects_nonzero_fee_public_instance() {
    let mut fields = public_fields();
    fields.fee = 1;
    assert!(fields.public_instance().is_err());

    let fields = public_fields();
    let mut circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("a651", 5), leg("pfUSDC", 9)],
        false,
        &fields,
    )
    .expect("circuit");
    let mut instance = circuit.public_instance().expect("instance");
    instance[16] = pallas::Base::ONE;
    let h_inputs =
        h_action_poseidon_inputs_from_public_instance(&instance).expect("h_action inputs");
    let h_out =
        crate::asset_orchard::poseidon_hash2("postfiat.asset_orchard.h_action.v1", &h_inputs[2..])
            .expect("h_action hash");
    instance[26] = h_out[0];
    instance[27] = h_out[1];
    circuit.public_instance = Some(instance);
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    let failures = prover
        .verify()
        .expect_err("nonzero fee with recomputed h_action must fail constant-0 constraint");
    assert!(
        !failures.is_empty()
            && failures.iter().all(|failure| matches!(
                failure,
                halo2_proofs::dev::VerifyFailure::Permutation { .. }
            )),
        "expected pure permutation/constant failure on fee row 16, got: {failures:?}"
    );
}

#[test]
fn conservation_core_rejects_forged_action_context() {
    let fields = public_fields();
    let mut circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("a651", 5), leg("pfUSDC", 9)],
        false,
        &fields,
    )
    .expect("circuit");
    let mut instance = circuit.public_instance().expect("instance");
    instance[17] += pallas::Base::ONE;
    circuit.public_instance = Some(instance);
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
fn conservation_core_rejects_duplicate_public_nullifiers_and_outputs() {
    let mut duplicate_nullifier_fields = public_fields();
    duplicate_nullifier_fields.nullifiers[1] = duplicate_nullifier_fields.nullifiers[0];
    let duplicate_nullifier_circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("pfUSDC", 9), leg("a651", 5)],
        true,
        &duplicate_nullifier_fields,
    )
    .expect("duplicate nullifier circuit");
    let duplicate_nullifier_instance = duplicate_nullifier_circuit
        .public_instance()
        .expect("duplicate nullifier instance");
    let duplicate_nullifier_prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &duplicate_nullifier_circuit,
        vec![duplicate_nullifier_instance.to_vec()],
    )
    .expect("duplicate nullifier prover");
    assert!(duplicate_nullifier_prover.verify().is_err());

    let mut duplicate_output_fields = public_fields();
    duplicate_output_fields.output_commitments[1] = duplicate_output_fields.output_commitments[0];
    let duplicate_output_circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("pfUSDC", 9), leg("a651", 5)],
        true,
        &duplicate_output_fields,
    )
    .expect("duplicate output circuit");
    let duplicate_output_instance = duplicate_output_circuit
        .public_instance()
        .expect("duplicate output instance");
    let duplicate_output_prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &duplicate_output_circuit,
        vec![duplicate_output_instance.to_vec()],
    )
    .expect("duplicate output prover");
    assert!(duplicate_output_prover.verify().is_err());
}

#[test]
fn conservation_core_rejects_zero_asset_tag_witness() {
    let fields = public_fields();
    let zero_tag = AssetOrchardSwapPrivateLeg {
        asset_tag: AssetTag { lo: 0, hi: 0 },
        value: 5,
    };
    let pfusdc = leg("pfUSDC", 9);
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: [Some(zero_tag), Some(pfusdc)],
        outputs: [Some(zero_tag), Some(pfusdc)],
        input_notes: [None, None],
        output_notes: [None, None],
        permutation_swap: Some(false),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
fn conservation_core_accepts_single_nonzero_asset_tag_limb() {
    let mut fields = public_fields();
    let hi_only = AssetOrchardSwapPrivateLeg {
        asset_tag: AssetTag { lo: 0, hi: 1 },
        value: 5,
    };
    let lo_only = AssetOrchardSwapPrivateLeg {
        asset_tag: AssetTag { lo: 2, hi: 0 },
        value: 9,
    };
    fields.pricing.base_asset_tag = hi_only.asset_tag;
    fields.pricing.quote_asset_tag = lo_only.asset_tag;
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: [Some(hi_only), Some(lo_only)],
        outputs: [Some(lo_only), Some(hi_only)],
        input_notes: [None, None],
        output_notes: [None, None],
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    prover.assert_satisfied();
}

#[test]
fn conservation_core_rejects_zero_value_witness() {
    let fields = public_fields();
    let zero_value = AssetOrchardSwapPrivateLeg {
        asset_tag: AssetTag::derive("a651").expect("asset tag"),
        value: 0,
    };
    let pfusdc = leg("pfUSDC", 9);
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: [Some(zero_value), Some(pfusdc)],
        outputs: [Some(zero_value), Some(pfusdc)],
        input_notes: [None, None],
        output_notes: [None, None],
        permutation_swap: Some(false),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
fn swap_vk_release_pin_hashes_static_attestation_not_debug_format() {
    assert_eq!(
        asset_orchard_swap_vk_attestation_hash(),
        ASSET_ORCHARD_SWAP_V1_VK_HASH
    );
    assert_ne!(
        ASSET_ORCHARD_SWAP_V1_VK_HASH,
        ASSET_ORCHARD_SWAP_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );
    let attestation =
        std::str::from_utf8(asset_orchard_swap_vk_attestation_bytes()).expect("attestation utf8");
    assert!(attestation.starts_with("postfiat.asset_orchard.swap_vk_attestation.v1\n"));
    assert!(attestation.contains("runtime_pinned_vk_fingerprint="));
    assert!(!attestation.contains("PinnedVerificationKey {"));
}

#[test]
fn private_egress_vk_release_pin_hashes_static_attestation() {
    assert_eq!(
        asset_orchard_private_egress_vk_attestation_hash(),
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_VK_HASH
    );
}

#[test]
#[ignore = "full AssetOrchard note-commitment swap circuit is release-only benchmark-scale"]
fn swap_circuit_recomputes_input_and_output_note_commitments() {
    let mut fields = public_fields();
    let (inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    let circuit = AssetOrchardSwapConservationCircuit::new_with_note_witnesses(
        inputs, outputs, true, &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    prover.assert_satisfied();
}

#[test]
#[ignore = "full AssetOrchard note-commitment swap circuit is release-only benchmark-scale"]
fn swap_circuit_rejects_tampered_output_note_commitment() {
    let mut fields = public_fields();
    let (inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    let mut bad_fields = fields;
    bad_fields.output_commitments[0] += pallas::Base::ONE;
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: inputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        outputs: outputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        input_notes: inputs.map(Some),
        output_notes: outputs.map(Some),
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(bad_fields.public_instance().expect("bad instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
#[ignore = "full AssetOrchard note-commitment swap circuit is release-only benchmark-scale"]
fn swap_circuit_rejects_tampered_input_nullifier() {
    let mut fields = public_fields();
    let (inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    let mut bad_fields = fields;
    bad_fields.nullifiers[0] += pallas::Base::ONE;
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: inputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        outputs: outputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        input_notes: inputs.map(Some),
        output_notes: outputs.map(Some),
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(bad_fields.public_instance().expect("bad instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
#[ignore = "full AssetOrchard note-commitment swap circuit is release-only benchmark-scale"]
fn swap_circuit_rejects_wrong_merkle_anchor() {
    let mut fields = public_fields();
    let (inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor + pallas::Base::ONE;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: inputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        outputs: outputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        input_notes: inputs.map(Some),
        output_notes: outputs.map(Some),
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("bad instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
#[ignore = "full AssetOrchard note-commitment swap circuit is release-only benchmark-scale"]
fn swap_circuit_rejects_wrong_merkle_path() {
    let mut fields = public_fields();
    let (mut inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    inputs[0]
        .merkle_witness
        .as_mut()
        .expect("merkle witness")
        .auth_path[0] += pallas::Base::ONE;
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: inputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        outputs: outputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        input_notes: inputs.map(Some),
        output_notes: outputs.map(Some),
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
#[ignore = "full AssetOrchard note-commitment swap circuit is release-only benchmark-scale"]
fn swap_circuit_rejects_tampered_randomized_verification_key() {
    let mut fields = public_fields();
    let (inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.randomized_verification_keys[0].x += pallas::Base::ONE;
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: inputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        outputs: outputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        input_notes: inputs.map(Some),
        output_notes: outputs.map(Some),
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("bad instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
#[ignore = "full AssetOrchard note-commitment swap circuit is release-only benchmark-scale"]
fn swap_circuit_rejects_wrong_spend_authority_relation() {
    let mut fields = public_fields();
    let (mut inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    *inputs[0]
        .spend_authority
        .as_mut()
        .expect("spend authority")
        .rivk += pallas::Scalar::ONE;
    let circuit = AssetOrchardSwapConservationCircuit {
        inputs: inputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        outputs: outputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        input_notes: inputs.map(Some),
        output_notes: outputs.map(Some),
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("instance")),
    };
    let instance = circuit.public_instance().expect("instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");

    assert!(prover.verify().is_err());
}

#[test]
fn conservation_core_real_halo2_proof_verifies_and_binds_instance() {
    let fields = public_fields();
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("pfUSDC", 9), leg("a651", 5)],
        true,
        &fields,
    )
    .expect("circuit");
    let instance = circuit.public_instance().expect("instance");
    let proving_key = AssetOrchardConservationProvingKey::build().expect("pk");
    let verifying_key = AssetOrchardConservationVerifyingKey::build().expect("vk");
    let proof = proving_key.create_proof(&circuit, OsRng).expect("proof");

    verifying_key
        .verify_proof(&proof, &instance)
        .expect("proof verifies");

    let mut mutated_instance = instance;
    mutated_instance[8] += pallas::Base::ONE;
    assert!(verifying_key
        .verify_proof(&proof, &mutated_instance)
        .is_err());

    let mut tampered_proof = proof;
    let last = tampered_proof.last_mut().expect("proof byte");
    *last ^= 0x01;
    assert!(verifying_key
        .verify_proof(&tampered_proof, &instance)
        .is_err());
}

#[test]
#[ignore = "private egress note/Merkle/spend-authority MockProver is release-scale"]
fn private_egress_mock_prover_binds_note_to_public_exit_instance() {
    let domain = asset_swap_test_domain();
    let pool_domain = asset_orchard_pool_domain_for_domain(&domain);
    let input = note_witness(pool_domain, "a651", 5, 81);
    let dummy = note_witness(pool_domain, "dummy", 7, 82);
    let (anchor, witnesses) = asset_merkle_witnesses([input.cmx, dummy.cmx]);
    let input = input.with_merkle_witness(witnesses[0].clone());
    let nullifier = asset_derive_nullifier(
        pool_domain,
        *input.nk,
        *input.note.rho,
        *input.note.psi,
        input.cmx,
    )
    .expect("nullifier");
    let authority = input.spend_authority.as_ref().expect("spend authority");
    let rk_point =
        (pallas::Point::from(*authority.ak) + asset_spend_auth_g() * *authority.alpha).to_affine();
    let exit_binding_hash = asset_orchard_private_egress_exit_binding_hash(
        &AssetOrchardPrivateEgressExitBindingPreimage {
            chain_id: &domain.chain_id,
            genesis_hash: crate::asset_orchard_domain_genesis_hash(&domain.genesis_hash)
                .expect("genesis32"),
            protocol_version: domain.protocol_version,
            pool_id: ASSET_ORCHARD_POOL_ID_V1,
            circuit_id: crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1,
            pool_domain,
            to: "alice",
            asset_id: "a651",
            amount: 5,
            fee: 0,
            policy_id: "postfiat.asset_orchard.private_egress.test",
            disclosure_hash: "test-disclosure",
        },
    )
    .expect("exit binding");
    let fields = AssetOrchardPrivateEgressPublicFields {
        pool_domain,
        anchor,
        nullifier,
        randomized_verification_key: RandomizedVerificationKeyFields::from_affine(rk_point)
            .expect("rk"),
        asset_tag: AssetTag::derive("a651").expect("asset tag"),
        amount: 5,
        fee: 0,
        exit_binding_hash,
    };
    let circuit = AssetOrchardPrivateEgressCircuit::new_with_note_witness(input, &fields)
        .expect("private egress circuit");
    let instance = circuit.public_instance().expect("public instance");
    let prover = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![instance.to_vec()],
    )
    .expect("mock prover");
    prover.assert_satisfied();

    let mut tampered_instance = instance;
    tampered_instance[7] += pallas::Base::ONE;
    let tampered = MockProver::run(
        ASSET_ORCHARD_NOTE_COMMITMENT_TEST_K,
        &circuit,
        vec![tampered_instance.to_vec()],
    )
    .expect("tampered mock prover");
    assert!(tampered.verify().is_err());
}

#[test]
#[ignore = "full AssetOrchard swap proof verification is release-only benchmark-scale"]
fn swap_full_vk_rejects_missing_or_partial_note_witnesses() {
    let proving_key = AssetOrchardSwapProvingKey::build().expect("swap proving key");

    let fields = public_fields();
    let no_note_circuit = AssetOrchardSwapConservationCircuit::new(
        [leg("a651", 5), leg("pfUSDC", 9)],
        [leg("pfUSDC", 9), leg("a651", 5)],
        true,
        &fields,
    )
    .expect("no-note circuit");
    assert_eq!(
        proving_key
            .create_proof(&no_note_circuit, OsRng)
            .expect_err("full swap proof must require note witnesses")
            .code(),
        "asset_orchard_swap_missing_note_witness"
    );

    let mut fields = public_fields();
    let (inputs, outputs, anchor) = note_swap_witnesses(fields.pool_domain);
    fields.anchor = anchor;
    fields.nullifiers = note_swap_nullifiers(fields.pool_domain, &inputs);
    fields.randomized_verification_keys = note_swap_rks(&inputs);
    fields.output_commitments = [outputs[0].cmx, outputs[1].cmx];
    let partial_note_circuit = AssetOrchardSwapConservationCircuit {
        inputs: inputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        outputs: outputs
            .each_ref()
            .map(AssetOrchardSwapNoteWitness::leg)
            .map(Some),
        input_notes: [Some(inputs[0].clone()), None],
        output_notes: outputs.map(Some),
        permutation_swap: Some(true),
        permutation_swap_rows: None,
        public_instance: Some(fields.public_instance().expect("instance")),
    };
    assert_eq!(
        proving_key
            .create_proof(&partial_note_circuit, OsRng)
            .expect_err("full swap proof must reject partial note witnesses")
            .code(),
        "asset_orchard_swap_missing_note_witness"
    );
}

#[test]
#[ignore = "full AssetOrchard swap proof verification is release-only benchmark-scale"]
fn zk_prover_baseline_benchmark() {
    let available_parallelism = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let domain = asset_swap_test_domain();
    let signing_key0 = spend_auth_signing_key(61);
    let signing_key1 = spend_auth_signing_key(62);
    let pool_domain = asset_orchard_pool_domain_for_domain(&domain);
    let (inputs, outputs, anchor) =
        signed_note_swap_witnesses(pool_domain, [&signing_key0, &signing_key1]);
    let encrypted_outputs = asset_orchard_test_encrypted_outputs();
    let fields = asset_orchard_public_fields_from_witness(
        &domain,
        &inputs,
        &outputs,
        anchor,
        &encrypted_outputs,
    );
    let circuit = AssetOrchardSwapConservationCircuit::new_with_note_witnesses(
        inputs, outputs, true, &fields,
    )
    .expect("valid swap circuit");
    let instance = circuit.public_instance().expect("public instance");

    let pk_start = std::time::Instant::now();
    let proving_key = AssetOrchardSwapProvingKey::build().expect("swap proving key");
    let pk_build_ms = pk_start.elapsed().as_millis();

    let prove_start = std::time::Instant::now();
    let proof = proving_key
        .create_proof(&circuit, OsRng)
        .expect("valid proof");
    let baseline_prove_ms = prove_start.elapsed().as_millis();

    let vk_start = std::time::Instant::now();
    let verifying_key = AssetOrchardSwapVerifyingKey::build().expect("swap verifying key");
    let vk_build_ms = vk_start.elapsed().as_millis();

    let verify_start = std::time::Instant::now();
    verifying_key
        .verify_proof(&proof, &instance)
        .expect("proof verifies");
    let baseline_verify_ms = verify_start.elapsed().as_millis();

    println!(
        "zk_prover_baseline_benchmark pk_build_ms={pk_build_ms} baseline_prove_ms={baseline_prove_ms} vk_build_ms={vk_build_ms} baseline_verify_ms={baseline_verify_ms} proof_bytes={} K={} available_parallelism={available_parallelism}",
        proof.len(),
        ASSET_ORCHARD_SWAP_V1_K,
    );
}

#[test]
#[ignore = "full AssetOrchard swap proof verification is release-only benchmark-scale"]
fn zk_prover_cached_key_benchmark() {
    let available_parallelism = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let domain = asset_swap_test_domain();
    let signing_key0 = spend_auth_signing_key(71);
    let signing_key1 = spend_auth_signing_key(72);
    let pool_domain = asset_orchard_pool_domain_for_domain(&domain);
    let (inputs, outputs, anchor) =
        signed_note_swap_witnesses(pool_domain, [&signing_key0, &signing_key1]);
    let encrypted_outputs = asset_orchard_test_encrypted_outputs();
    let fields = asset_orchard_public_fields_from_witness(
        &domain,
        &inputs,
        &outputs,
        anchor,
        &encrypted_outputs,
    );
    let circuit = AssetOrchardSwapConservationCircuit::new_with_note_witnesses(
        inputs, outputs, true, &fields,
    )
    .expect("valid swap circuit");
    let instance = circuit.public_instance().expect("public instance");

    let cold_pk_start = std::time::Instant::now();
    let proving_key = AssetOrchardSwapProvingKey::cached().expect("cached proving key");
    let cold_pk_lookup_ms = cold_pk_start.elapsed().as_millis();

    let first_prove_start = std::time::Instant::now();
    let first_proof = proving_key
        .create_proof(&circuit, OsRng)
        .expect("first proof");
    let first_prove_ms = first_prove_start.elapsed().as_millis();

    let cold_vk_start = std::time::Instant::now();
    let verifying_key = AssetOrchardSwapVerifyingKey::cached().expect("cached verifying key");
    let cold_vk_lookup_ms = cold_vk_start.elapsed().as_millis();

    let first_verify_start = std::time::Instant::now();
    verifying_key
        .verify_proof(&first_proof, &instance)
        .expect("first proof verifies");
    let first_verify_ms = first_verify_start.elapsed().as_millis();

    let hot_pk_start = std::time::Instant::now();
    let hot_proving_key = AssetOrchardSwapProvingKey::cached().expect("hot proving key");
    let hot_pk_lookup_ms = hot_pk_start.elapsed().as_millis();
    assert!(std::ptr::eq(proving_key, hot_proving_key));

    let second_prove_start = std::time::Instant::now();
    let second_proof = hot_proving_key
        .create_proof(&circuit, OsRng)
        .expect("second proof");
    let second_prove_ms = second_prove_start.elapsed().as_millis();

    let hot_vk_start = std::time::Instant::now();
    let hot_verifying_key = AssetOrchardSwapVerifyingKey::cached().expect("hot verifying key");
    let hot_vk_lookup_ms = hot_vk_start.elapsed().as_millis();
    assert!(std::ptr::eq(verifying_key, hot_verifying_key));

    let second_verify_start = std::time::Instant::now();
    hot_verifying_key
        .verify_proof(&second_proof, &instance)
        .expect("second proof verifies");
    let second_verify_ms = second_verify_start.elapsed().as_millis();

    println!(
        "zk_prover_cached_key_benchmark cold_pk_lookup_ms={cold_pk_lookup_ms} first_prove_ms={first_prove_ms} cold_vk_lookup_ms={cold_vk_lookup_ms} first_verify_ms={first_verify_ms} hot_pk_lookup_ms={hot_pk_lookup_ms} second_prove_ms={second_prove_ms} hot_vk_lookup_ms={hot_vk_lookup_ms} second_verify_ms={second_verify_ms} proof_bytes={} K={} available_parallelism={available_parallelism}",
        second_proof.len(),
        ASSET_ORCHARD_SWAP_V1_K,
    );
}

#[test]
#[ignore = "full AssetOrchard swap proof verification is release-only benchmark-scale"]
fn swap_consensus_verifier_accepts_real_proof_and_rejects_forged_nonconservation() {
    let domain = asset_swap_test_domain();
    let signing_key0 = spend_auth_signing_key(51);
    let signing_key1 = spend_auth_signing_key(52);
    let pool_domain = asset_orchard_pool_domain_for_domain(&domain);
    let (inputs, outputs, anchor) =
        signed_note_swap_witnesses(pool_domain, [&signing_key0, &signing_key1]);
    let encrypted_outputs = asset_orchard_test_encrypted_outputs();
    let fields = asset_orchard_public_fields_from_witness(
        &domain,
        &inputs,
        &outputs,
        anchor,
        &encrypted_outputs,
    );
    let circuit = AssetOrchardSwapConservationCircuit::new_with_note_witnesses(
        inputs.clone(),
        outputs.clone(),
        true,
        &fields,
    )
    .expect("valid swap circuit");
    let proving_key = AssetOrchardSwapProvingKey::build().expect("swap proving key");
    let proof = proving_key
        .create_proof(&circuit, OsRng)
        .expect("valid proof");
    let action = signed_asset_orchard_action_from_witness(
        &domain,
        inputs.clone(),
        outputs.clone(),
        anchor,
        [&signing_key0, &signing_key1],
        proof,
    );

    crate::reset_asset_orchard_swap_timings();
    crate::verify_serialized_asset_orchard_swap_action_with_cutover(&action, &domain, true)
        .expect("real asset-orchard proof verifies at consensus boundary");
    let valid_timings = crate::take_asset_orchard_swap_timings();
    assert_eq!(valid_timings.proof_verifications.len(), 1);
    assert!(valid_timings.proof_verifications[0].halo2_verify_proof_ms > 0.0);
    assert_eq!(valid_timings.proof_verifications[0].result, "ok");

    let mut tampered = action.clone();
    tampered.output_commitments[0] =
        AssetOrchardFieldElement::from_field(outputs[0].cmx + pallas::Base::ONE);
    tampered.accounting_outputs[0].output_commitment =
        tampered.output_commitments[0].as_hex().to_string();
    let mut tampered_fields = fields;
    tampered_fields.output_commitments[0] = outputs[0].cmx + pallas::Base::ONE;
    tampered.swap_binding_hash = AssetOrchardSwapBindingHash::from_bytes(
        &swap_binding_hash(&tampered_fields).expect("tampered binding"),
    );
    let genesis_hash =
        crate::asset_orchard_domain_genesis_hash(&domain.genesis_hash).expect("genesis32");
    let sighash = tampered
        .sighash(&domain.chain_id, genesis_hash, domain.protocol_version)
        .expect("tampered sighash");
    tampered.spend_authorization_signatures = [&signing_key0, &signing_key1]
        .into_iter()
        .zip(inputs.iter())
        .map(|(key, input)| {
            let alpha = &input
                .spend_authority
                .as_ref()
                .expect("spend authority")
                .alpha;
            AssetOrchardSpendAuthSignature::from_orchard(
                &key.randomize(alpha).sign(OsRng, &sighash),
            )
        })
        .collect();
    crate::reset_asset_orchard_swap_timings();
    assert_eq!(
        crate::verify_serialized_asset_orchard_swap_action_with_cutover(&tampered, &domain, true)
            .expect_err("proof must not replay across a changed public instance")
            .code(),
        "asset_orchard_swap_proof_verification_failed"
    );
    let rejected_timings = crate::take_asset_orchard_swap_timings();
    assert_eq!(rejected_timings.proof_verifications.len(), 1);
    assert!(rejected_timings.proof_verifications[0].halo2_verify_proof_ms > 0.0);
    assert_eq!(rejected_timings.proof_verifications[0].result, "error");

    let mut forged_outputs = outputs.clone();
    forged_outputs[0] = note_witness_with_rho(pool_domain, "pfUSDC", 10, 43, *outputs[0].note.rho);
    let forged_fields = asset_orchard_public_fields_from_witness(
        &domain,
        &inputs,
        &forged_outputs,
        anchor,
        &encrypted_outputs,
    );
    let forged_circuit = AssetOrchardSwapConservationCircuit::new_with_note_witnesses(
        inputs.clone(),
        forged_outputs.clone(),
        true,
        &forged_fields,
    )
    .expect("forged circuit object");
    if let Ok(forged_proof) = proving_key.create_proof(&forged_circuit, OsRng) {
        let forged_action = signed_asset_orchard_action_from_witness(
            &domain,
            inputs,
            forged_outputs,
            anchor,
            [&signing_key0, &signing_key1],
            forged_proof,
        );
        assert_eq!(
            crate::verify_serialized_asset_orchard_swap_action_with_cutover(
                &forged_action,
                &domain,
                true,
            )
            .expect_err("non-conserving swap proof must be rejected")
            .code(),
            "asset_orchard_swap_proof_verification_failed"
        );
    }
}

#[test]
#[ignore = "full AssetOrchard swap keygen is release-only benchmark-scale"]
fn swap_full_shape_key_metadata_is_pinned_and_consistent() {
    let params = Params::new(ASSET_ORCHARD_SWAP_V1_K);
    let full_shape = AssetOrchardSwapConservationCircuit::full_shape();
    let (vk, pinned_assembly) = keygen_vk_pinned_assembly(&params, &full_shape).expect("swap vk");
    let metadata = AssetOrchardSwapPinnedMetadata::from_vk(&vk, ASSET_ORCHARD_SWAP_V1_K)
        .expect("swap metadata");
    eprintln!("swap_pinned_metadata={metadata:#?}");
    metadata.validate_release_pin().expect("release pin");
    assert_eq!(
        metadata.circuit_id,
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V1
    );
    assert_eq!(metadata.k, ASSET_ORCHARD_SWAP_V1_K);
    assert_eq!(
        metadata.public_instance_len,
        ASSET_ORCHARD_PUBLIC_INSTANCE_LEN
    );
    assert_eq!(metadata.merkle_tree_depth, ASSET_ORCHARD_MERKLE_DEPTH);
    assert_eq!(metadata.vk_hash.len(), 96);
    assert_eq!(
        metadata.public_instance_layout_hash,
        ASSET_ORCHARD_SWAP_V1_PUBLIC_INSTANCE_LAYOUT_HASH
    );
    assert_eq!(metadata.params_hash, ASSET_ORCHARD_SWAP_V1_PARAMS_HASH);
    assert_eq!(metadata.vk_hash, ASSET_ORCHARD_SWAP_V1_VK_HASH);
    assert_eq!(
        metadata.poseidon_parameter_hash,
        ASSET_ORCHARD_SWAP_V1_POSEIDON_PARAMETER_HASH
    );
    assert_eq!(
        metadata.note_message_layout_hash,
        ASSET_ORCHARD_SWAP_V1_NOTE_MESSAGE_LAYOUT_HASH
    );
    assert_eq!(
        metadata.merkle_parameter_hash,
        ASSET_ORCHARD_SWAP_V1_MERKLE_PARAMETER_HASH
    );
    assert_eq!(
        metadata.runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_SWAP_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );

    if let Some(path) = swap_vk_artifact_write_path() {
        write_swap_vk_artifact(&path, &pinned_assembly, &metadata)
            .expect("write swap pinned vk artifact");
        eprintln!("wrote_swap_vk_artifact={}", path.display());
    }
}

#[test]
fn swap_embedded_vk_artifact_loads_and_matches_release_pin() {
    crate::timing::reset_asset_orchard_swap_timings();
    let verifying_key = AssetOrchardSwapVerifyingKey::build().expect("embedded swap vk");
    verifying_key
        .metadata()
        .validate_release_pin()
        .expect("release pin");
    assert_eq!(
        verifying_key.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_SWAP_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );

    let timings = crate::timing::take_asset_orchard_swap_timings();
    assert_eq!(timings.vk_builds.len(), 1);
    let build = &timings.vk_builds[0];
    assert_eq!(build.artifact_mode, "embedded");
    assert_eq!(build.keygen_vk_ms, 0.0);
    assert!(build.artifact_decode_ms > 0.0);
    assert!(build.artifact_vk_reconstruct_ms > 0.0);
    assert_eq!(build.result, "ok");
}

#[test]
fn swap_vk_artifact_tamper_fails_closed() {
    let mut artifact = ASSET_ORCHARD_SWAP_VK_EMBEDDED_ARTIFACT.to_vec();
    let last = artifact.len() - 1;
    artifact[last] ^= 1;
    let error = decode_swap_vk_artifact(&artifact).expect_err("tampered artifact must fail");
    assert_eq!(
        error.code(),
        "asset_orchard_swap_vk_artifact_payload_mismatch"
    );
}

#[test]
fn swap_vk_artifact_wrong_schema_and_metadata_fail_closed() {
    let mut wrong_schema = ASSET_ORCHARD_SWAP_VK_EMBEDDED_ARTIFACT.to_vec();
    wrong_schema[0] = b'X';
    let error = decode_swap_vk_artifact(&wrong_schema).expect_err("wrong schema must fail closed");
    assert_eq!(
        error.code(),
        "asset_orchard_swap_vk_artifact_schema_mismatch"
    );

    let mut wrong_metadata = ASSET_ORCHARD_SWAP_VK_EMBEDDED_ARTIFACT.to_vec();
    let needle = format!("circuit_id={ASSET_ORCHARD_CIRCUIT_ID_V1}");
    let offset = wrong_metadata
        .windows(needle.len())
        .position(|window| window == needle.as_bytes())
        .expect("embedded circuit id");
    wrong_metadata[offset + needle.len() - 1] ^= 1;
    let error =
        decode_swap_vk_artifact(&wrong_metadata).expect_err("wrong metadata must fail closed");
    assert_eq!(
        error.code(),
        "asset_orchard_swap_vk_artifact_metadata_mismatch"
    );
}

#[cfg(not(feature = "asset-orchard-vk-dev-env"))]
#[test]
fn swap_vk_env_overrides_are_ignored_without_dev_feature() {
    let _guard = SWAP_VK_ENV_TEST_LOCK.lock().expect("env test lock");
    let write_path = std::env::temp_dir().join(format!(
        "postfiat-swap-vk-env-ignored-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos()
    ));
    let _ = std::fs::remove_file(&write_path);
    let previous_load = std::env::var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_ARTIFACT").ok();
    let previous_write = std::env::var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_WRITE_ARTIFACT").ok();
    let previous_rebuild = std::env::var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_REBUILD").ok();

    std::env::set_var(
        "POSTFIAT_ASSET_ORCHARD_SWAP_VK_ARTIFACT",
        "/definitely/missing/swap-vk.bin",
    );
    std::env::set_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_WRITE_ARTIFACT", &write_path);
    std::env::set_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_REBUILD", "true");

    crate::timing::reset_asset_orchard_swap_timings();
    let verifying_key = AssetOrchardSwapVerifyingKey::build()
        .expect("production build must ignore swap VK env overrides");
    verifying_key
        .metadata()
        .validate_release_pin()
        .expect("release pin");
    assert!(!write_path.exists());
    let timings = crate::timing::take_asset_orchard_swap_timings();
    assert_eq!(timings.vk_builds.len(), 1);
    assert_eq!(timings.vk_builds[0].artifact_mode, "embedded");
    assert_eq!(timings.vk_builds[0].keygen_vk_ms, 0.0);
    assert_eq!(timings.vk_builds[0].result, "ok");

    match previous_load {
        Some(value) => std::env::set_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_ARTIFACT", value),
        None => std::env::remove_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_ARTIFACT"),
    }
    match previous_write {
        Some(value) => std::env::set_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_WRITE_ARTIFACT", value),
        None => std::env::remove_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_WRITE_ARTIFACT"),
    }
    match previous_rebuild {
        Some(value) => std::env::set_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_REBUILD", value),
        None => std::env::remove_var("POSTFIAT_ASSET_ORCHARD_SWAP_VK_REBUILD"),
    }
    let _ = std::fs::remove_file(write_path);
}

#[test]
fn private_egress_embedded_vk_artifact_loads_and_matches_release_pin() {
    crate::timing::reset_asset_orchard_private_egress_timings();
    let verifying_key =
        AssetOrchardPrivateEgressVerifyingKey::build().expect("embedded private egress vk");
    verifying_key
        .metadata()
        .validate_release_pin()
        .expect("release pin");
    assert_eq!(
        verifying_key.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );

    let timings = crate::timing::take_asset_orchard_private_egress_timings();
    assert_eq!(timings.vk_builds.len(), 1);
    let build = &timings.vk_builds[0];
    assert_eq!(build.artifact_mode, "embedded");
    assert_eq!(build.keygen_vk_ms, 0.0);
    assert!(build.artifact_decode_ms > 0.0);
    assert!(build.artifact_vk_reconstruct_ms > 0.0);
    assert_eq!(build.result, "ok");
}

#[test]
fn shared_circuit_embedded_vk_artifacts_close_together() {
    let swap = AssetOrchardSwapVerifyingKey::build()
        .expect("shared-circuit swap artifact must reconstruct");
    swap.metadata()
        .validate_release_pin()
        .expect("shared-circuit swap artifact must match its release pin");

    let private_egress = AssetOrchardPrivateEgressVerifyingKey::build()
        .expect("shared-circuit private-egress artifact must reconstruct");
    private_egress
        .metadata()
        .validate_release_pin()
        .expect("shared-circuit private-egress artifact must match its release pin");

    assert_eq!(
        swap.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_SWAP_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_eq!(
        private_egress.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );
}

#[test]
fn current_and_replay_vk_identities_are_distinct_and_exactly_pinned() {
    assert_ne!(
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V5,
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY
    );
    assert_ne!(
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V5,
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY
    );
    assert_ne!(
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY
    );
    assert_ne!(
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    );
    assert_ne!(
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY
    );
    assert_ne!(
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY
    );
    assert_eq!(
        asset_orchard_swap_vk_attestation_hash_for_circuit(
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V5
        )
        .expect("current v5 swap attestation"),
        ASSET_ORCHARD_SWAP_V1_VK_HASH
    );
    assert_eq!(
        asset_orchard_swap_vk_attestation_hash_for_circuit(
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY
        )
        .expect("replay v4 swap attestation"),
        ASSET_ORCHARD_SWAP_V4_REPLAY_VK_HASH
    );
    assert_eq!(
        asset_orchard_swap_vk_attestation_hash_for_circuit(
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY
        )
        .expect("replay v3 swap attestation"),
        ASSET_ORCHARD_SWAP_V3_REPLAY_VK_HASH
    );
    assert_eq!(
        asset_orchard_private_egress_vk_attestation_hash_for_circuit(
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3
        )
        .expect("current v3 private-egress attestation"),
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_VK_HASH
    );
    assert_eq!(
        asset_orchard_private_egress_vk_attestation_hash_for_circuit(
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
        )
        .expect("replay v2 private-egress attestation"),
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_VK_HASH
    );
    assert_eq!(
        asset_orchard_private_egress_vk_attestation_hash_for_circuit(
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY
        )
        .expect("replay v1 private-egress attestation"),
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_VK_HASH
    );
    assert_ne!(
        ASSET_ORCHARD_SWAP_V1_RUNTIME_PINNED_VK_FINGERPRINT,
        ASSET_ORCHARD_SWAP_V4_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_ne!(
        ASSET_ORCHARD_SWAP_V1_RUNTIME_PINNED_VK_FINGERPRINT,
        ASSET_ORCHARD_SWAP_V3_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_ne!(
        ASSET_ORCHARD_SWAP_V4_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT,
        ASSET_ORCHARD_SWAP_V3_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_ne!(
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_RUNTIME_PINNED_VK_FINGERPRINT,
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_ne!(
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_RUNTIME_PINNED_VK_FINGERPRINT,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_ne!(
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_eq!(
        AssetOrchardSwapVerifyingKey::cached_for_archive_replay("unknown.swap.circuit")
            .expect_err("unknown swap circuit must fail closed")
            .code(),
        "unsupported_asset_orchard_circuit"
    );
    assert_eq!(
        AssetOrchardPrivateEgressVerifyingKey::cached_for_archive_replay(
            "unknown.private_egress.circuit",
        )
        .expect_err("unknown private-egress circuit must fail closed")
        .code(),
        "unsupported_asset_orchard_private_egress_circuit"
    );
}

#[test]
fn replay_only_vk_artifacts_reconstruct_with_historical_circuit_shapes() {
    let swap_v4 = AssetOrchardSwapVerifyingKey::build_v4_replay()
        .expect("historical swap v4 VK must reconstruct");
    swap_v4
        .metadata()
        .validate_release_pin()
        .expect("historical swap v4 pin");
    assert_eq!(
        swap_v4.metadata().circuit_id,
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY
    );
    assert_eq!(
        swap_v4.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_SWAP_V4_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );

    let swap_v3 = AssetOrchardSwapVerifyingKey::build_v3_replay()
        .expect("historical swap v3 VK must reconstruct");
    swap_v3
        .metadata()
        .validate_release_pin()
        .expect("historical swap v3 pin");
    assert_eq!(
        swap_v3.metadata().circuit_id,
        crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY
    );
    assert_eq!(
        swap_v3.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_SWAP_V3_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );

    let private_egress_v2 = AssetOrchardPrivateEgressVerifyingKey::build_v2_replay()
        .expect("historical private-egress v2 VK must reconstruct");
    private_egress_v2
        .metadata()
        .validate_release_pin()
        .expect("historical private-egress v2 pin");
    assert_eq!(
        private_egress_v2.metadata().circuit_id,
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    );
    assert_eq!(
        private_egress_v2.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );

    let private_egress_v1 = AssetOrchardPrivateEgressVerifyingKey::build_v1_replay()
        .expect("historical private-egress v1 VK must reconstruct");
    private_egress_v1
        .metadata()
        .validate_release_pin()
        .expect("historical private-egress v1 pin");
    assert_eq!(
        private_egress_v1.metadata().circuit_id,
        crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY
    );
    assert_eq!(
        private_egress_v1.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_RUNTIME_PINNED_VK_FINGERPRINT
    );
}

#[test]
fn vk_artifacts_reject_cross_identity_and_replay_tampering() {
    assert_eq!(
        decode_swap_vk_artifact_for_circuit(
            ASSET_ORCHARD_SWAP_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
        )
        .expect_err("current v5 swap artifact must not alias replay v4")
        .code(),
        "asset_orchard_swap_vk_artifact_metadata_mismatch"
    );
    assert_eq!(
        decode_swap_vk_artifact_for_circuit(
            ASSET_ORCHARD_SWAP_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
        )
        .expect_err("current v5 swap artifact must not alias replay v3")
        .code(),
        "asset_orchard_swap_vk_artifact_metadata_mismatch"
    );
    assert_eq!(
        decode_swap_vk_artifact_for_circuit(
            ASSET_ORCHARD_SWAP_V4_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V5,
        )
        .expect_err("replay v4 swap artifact must not alias current v5")
        .code(),
        "asset_orchard_swap_vk_artifact_metadata_mismatch"
    );
    assert_eq!(
        decode_swap_vk_artifact_for_circuit(
            ASSET_ORCHARD_SWAP_V3_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V5,
        )
        .expect_err("replay v3 swap artifact must not alias current v5")
        .code(),
        "asset_orchard_swap_vk_artifact_metadata_mismatch"
    );
    assert_eq!(
        decode_private_egress_vk_artifact_for_circuit(
            ASSET_ORCHARD_PRIVATE_EGRESS_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        )
        .expect_err("current v3 private-egress artifact must not alias replay v2")
        .code(),
        "asset_orchard_private_egress_vk_artifact_metadata_mismatch"
    );
    assert_eq!(
        decode_private_egress_vk_artifact_for_circuit(
            ASSET_ORCHARD_PRIVATE_EGRESS_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
        )
        .expect_err("current v3 private-egress artifact must not alias replay v1")
        .code(),
        "asset_orchard_private_egress_vk_artifact_metadata_mismatch"
    );
    assert_eq!(
        decode_private_egress_vk_artifact_for_circuit(
            ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
        )
        .expect_err("replay v2 private-egress artifact must not alias current v3")
        .code(),
        "asset_orchard_private_egress_vk_artifact_metadata_mismatch"
    );
    assert_eq!(
        decode_private_egress_vk_artifact_for_circuit(
            ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_VK_EMBEDDED_ARTIFACT,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
        )
        .expect_err("replay v1 private-egress artifact must not alias current v3")
        .code(),
        "asset_orchard_private_egress_vk_artifact_metadata_mismatch"
    );

    let mut swap_v4_tampered = ASSET_ORCHARD_SWAP_V4_REPLAY_VK_EMBEDDED_ARTIFACT.to_vec();
    let last = swap_v4_tampered.len() - 1;
    swap_v4_tampered[last] ^= 1;
    assert_eq!(
        decode_swap_vk_artifact_for_circuit(
            &swap_v4_tampered,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
        )
        .expect_err("tampered replay v4 swap artifact must fail")
        .code(),
        "asset_orchard_swap_vk_artifact_payload_mismatch"
    );

    let mut swap_tampered = ASSET_ORCHARD_SWAP_V3_REPLAY_VK_EMBEDDED_ARTIFACT.to_vec();
    let last = swap_tampered.len() - 1;
    swap_tampered[last] ^= 1;
    assert_eq!(
        decode_swap_vk_artifact_for_circuit(
            &swap_tampered,
            crate::asset_orchard::ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
        )
        .expect_err("tampered replay v3 swap artifact must fail")
        .code(),
        "asset_orchard_swap_vk_artifact_payload_mismatch"
    );

    let mut egress_v2_tampered =
        ASSET_ORCHARD_PRIVATE_EGRESS_V2_REPLAY_VK_EMBEDDED_ARTIFACT.to_vec();
    let last = egress_v2_tampered.len() - 1;
    egress_v2_tampered[last] ^= 1;
    assert_eq!(
        decode_private_egress_vk_artifact_for_circuit(
            &egress_v2_tampered,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        )
        .expect_err("tampered replay v2 private-egress artifact must fail")
        .code(),
        "asset_orchard_private_egress_vk_artifact_payload_mismatch"
    );

    let mut egress_tampered = ASSET_ORCHARD_PRIVATE_EGRESS_V1_REPLAY_VK_EMBEDDED_ARTIFACT.to_vec();
    let last = egress_tampered.len() - 1;
    egress_tampered[last] ^= 1;
    assert_eq!(
        decode_private_egress_vk_artifact_for_circuit(
            &egress_tampered,
            crate::asset_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
        )
        .expect_err("tampered replay v1 private-egress artifact must fail")
        .code(),
        "asset_orchard_private_egress_vk_artifact_payload_mismatch"
    );
}

#[cfg(not(feature = "asset-orchard-vk-dev-env"))]
#[test]
fn private_egress_vk_env_overrides_are_ignored_without_dev_feature() {
    let _guard = PRIVATE_EGRESS_VK_ENV_TEST_LOCK
        .lock()
        .expect("env test lock");
    let write_path = std::env::temp_dir().join(format!(
        "postfiat-private-egress-vk-env-ignored-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos()
    ));
    let _ = std::fs::remove_file(&write_path);
    let previous_load = std::env::var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_ARTIFACT").ok();
    let previous_write =
        std::env::var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_WRITE_ARTIFACT").ok();
    let previous_rebuild = std::env::var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_REBUILD").ok();

    std::env::set_var(
        "POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_ARTIFACT",
        "/definitely/missing/private-egress-vk.bin",
    );
    std::env::set_var(
        "POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_WRITE_ARTIFACT",
        &write_path,
    );
    std::env::set_var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_REBUILD", "true");

    crate::timing::reset_asset_orchard_private_egress_timings();
    let verifying_key = AssetOrchardPrivateEgressVerifyingKey::build()
        .expect("default build must ignore private egress VK env overrides");
    verifying_key
        .metadata()
        .validate_release_pin()
        .expect("release pin");
    assert_eq!(
        verifying_key.metadata().runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert!(
        !write_path.exists(),
        "default build must ignore VK artifact write env var"
    );
    let timings = crate::timing::take_asset_orchard_private_egress_timings();
    assert_eq!(timings.vk_builds.len(), 1);
    assert_eq!(timings.vk_builds[0].artifact_mode, "embedded");
    assert_eq!(timings.vk_builds[0].result, "ok");

    match previous_load {
        Some(value) => {
            std::env::set_var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_ARTIFACT", value)
        }
        None => std::env::remove_var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_ARTIFACT"),
    }
    match previous_write {
        Some(value) => std::env::set_var(
            "POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_WRITE_ARTIFACT",
            value,
        ),
        None => std::env::remove_var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_WRITE_ARTIFACT"),
    }
    match previous_rebuild {
        Some(value) => std::env::set_var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_REBUILD", value),
        None => std::env::remove_var("POSTFIAT_ASSET_ORCHARD_PRIVATE_EGRESS_VK_REBUILD"),
    }
    let _ = std::fs::remove_file(write_path);
}

#[test]
fn private_egress_vk_artifact_tamper_fails_closed() {
    let mut artifact = ASSET_ORCHARD_PRIVATE_EGRESS_VK_EMBEDDED_ARTIFACT.to_vec();
    let last = artifact.len() - 1;
    artifact[last] ^= 1;
    let error =
        decode_private_egress_vk_artifact(&artifact).expect_err("tampered artifact must fail");
    assert_eq!(
        error.code(),
        "asset_orchard_private_egress_vk_artifact_payload_mismatch"
    );
}

#[test]
fn embedded_k15_params_artifact_loads_exactly() {
    let params = decode_asset_orchard_k15_params(ASSET_ORCHARD_K15_PARAMS_EMBEDDED_ARTIFACT)
        .expect("embedded K=15 params");
    assert_eq!(params.k(), ASSET_ORCHARD_SWAP_V1_K);
    let mut encoded = Vec::new();
    params
        .write(&mut encoded)
        .expect("serialize decoded params");
    assert_eq!(encoded, ASSET_ORCHARD_K15_PARAMS_EMBEDDED_ARTIFACT);
}

#[test]
fn k15_params_artifact_rejects_wrong_length_k_and_hash() {
    let truncated = &ASSET_ORCHARD_K15_PARAMS_EMBEDDED_ARTIFACT
        [..ASSET_ORCHARD_K15_PARAMS_EMBEDDED_ARTIFACT.len() - 1];
    assert_eq!(
        decode_asset_orchard_k15_params(truncated)
            .expect_err("truncated params must fail")
            .code(),
        "asset_orchard_k15_params_artifact_length_mismatch"
    );

    let mut wrong_k = ASSET_ORCHARD_K15_PARAMS_EMBEDDED_ARTIFACT.to_vec();
    wrong_k[..4].copy_from_slice(&(ASSET_ORCHARD_SWAP_V1_K - 1).to_le_bytes());
    assert_eq!(
        decode_asset_orchard_k15_params(&wrong_k)
            .expect_err("wrong k must fail")
            .code(),
        "asset_orchard_k15_params_artifact_k_mismatch"
    );

    let mut tampered = ASSET_ORCHARD_K15_PARAMS_EMBEDDED_ARTIFACT.to_vec();
    tampered[4] ^= 1;
    assert_eq!(
        decode_asset_orchard_k15_params(&tampered)
            .expect_err("tampered params must fail")
            .code(),
        "asset_orchard_k15_params_artifact_hash_mismatch"
    );
}

#[test]
#[ignore = "full private-egress keygen is release-only benchmark-scale"]
fn private_egress_full_shape_key_metadata_is_pinned_and_consistent() {
    let params = Params::new(ASSET_ORCHARD_PRIVATE_EGRESS_V1_K);
    let full_shape = AssetOrchardPrivateEgressCircuit::full_shape();
    let (vk, pinned_assembly) =
        keygen_vk_pinned_assembly(&params, &full_shape).expect("private egress vk");
    let metadata =
        AssetOrchardPrivateEgressPinnedMetadata::from_vk(&vk, ASSET_ORCHARD_PRIVATE_EGRESS_V1_K)
            .expect("private egress metadata");
    eprintln!("private_egress_pinned_metadata={metadata:#?}");
    metadata.validate_release_pin().expect("release pin");

    let fingerprint = asset_orchard_private_egress_runtime_pinned_vk_fingerprint(&vk);
    let attestation = ASSET_ORCHARD_PRIVATE_EGRESS_V1_VK_ATTESTATION.replace(
        "TODO_PRIVATE_EGRESS_V3_RUNTIME_PINNED_VK_FINGERPRINT",
        &fingerprint,
    );
    let vk_hash = hash_bytes(
        "asset_orchard_private_egress_vk_attestation",
        attestation.as_bytes(),
    );
    assert_eq!(
        fingerprint,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_eq!(vk_hash, ASSET_ORCHARD_PRIVATE_EGRESS_V1_VK_HASH);
    assert_eq!(
        metadata.runtime_pinned_vk_fingerprint,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_RUNTIME_PINNED_VK_FINGERPRINT
    );
    assert_eq!(
        metadata.public_instance_layout_hash,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_PUBLIC_INSTANCE_LAYOUT_HASH
    );
    assert_eq!(
        metadata.params_hash,
        ASSET_ORCHARD_PRIVATE_EGRESS_V1_PARAMS_HASH
    );
    assert_eq!(metadata.vk_hash, ASSET_ORCHARD_PRIVATE_EGRESS_V1_VK_HASH);

    if let Some(path) = private_egress_vk_artifact_write_path() {
        write_private_egress_vk_artifact(&path, &pinned_assembly, &metadata)
            .expect("write private egress pinned vk artifact");
        eprintln!("wrote_private_egress_vk_artifact={}", path.display());
    }
}

#[test]
#[ignore = "K=15 parameter generation is release-only"]
fn write_asset_orchard_k15_params_release_artifact() {
    let path = std::env::var("POSTFIAT_ASSET_ORCHARD_K15_PARAMS_WRITE_ARTIFACT")
        .expect("set K=15 params artifact output path");
    let params = Params::<vesta::Affine>::new(ASSET_ORCHARD_SWAP_V1_K);
    let mut bytes = Vec::new();
    params.write(&mut bytes).expect("serialize K=15 params");
    assert_eq!(
        bytes, ASSET_ORCHARD_K15_PARAMS_EMBEDDED_ARTIFACT,
        "generated K=15 parameters must match the reviewed embedded artifact"
    );
    std::fs::write(&path, &bytes).expect("write K=15 params artifact");
    eprintln!("wrote_k15_params_artifact={path} bytes={}", bytes.len());
}

#[test]
fn pre_cutover_v4_swap_and_v2_egress_builders_prove_and_verify_against_pinned_public_main_keys() {
    let chain_id = "postfiat-pre-cutover-roundtrip-test";
    let genesis_hash_hex = "77".repeat(48);
    let genesis_hash =
        crate::asset_orchard_domain_genesis_hash(&genesis_hash_hex).expect("genesis32");
    let protocol_version = 1;
    let domain = crate::OrchardAuthorizingDomain::new(
        chain_id,
        &genesis_hash_hex,
        protocol_version,
        ASSET_ORCHARD_POOL_ID_V1,
    )
    .expect("domain");
    let base_asset_id = "11".repeat(48);
    let quote_asset_id = "22".repeat(48);
    let base_note = crate::build_asset_orchard_wallet_note(
        chain_id,
        genesis_hash,
        protocol_version,
        &base_asset_id,
        10,
        &"1a".repeat(32),
    )
    .expect("base note");
    let quote_note = crate::build_asset_orchard_wallet_note(
        chain_id,
        genesis_hash,
        protocol_version,
        &quote_asset_id,
        20,
        &"1b".repeat(32),
    )
    .expect("quote note");
    let commitments = vec![
        base_note.output_commitment.as_hex().to_string(),
        quote_note.output_commitment.as_hex().to_string(),
    ];
    let base_tag = AssetTag::derive(&base_asset_id).expect("base tag");
    let quote_tag = AssetTag::derive(&quote_asset_id).expect("quote tag");
    let pricing_claim = crate::asset_orchard::AssetOrchardPricingClaim {
        nav_epoch: 1,
        reserve_packet_hash: "aa".repeat(48),
        ratio_numerator: 2,
        ratio_denominator: 1,
        mode: "at_nav_with_band".to_string(),
        band_bps: 50,
        base_asset_tag_lo: base_tag.lo,
        base_asset_tag_hi: base_tag.hi,
        quote_asset_tag_lo: quote_tag.lo,
        quote_asset_tag_hi: quote_tag.hi,
    };

    // Pre-cutover swap (v4): proves with public/main v4 circuit and verifies against pinned pow5_v4.bin VK.
    let v4_swap = build_asset_orchard_swap_action_with_cutover(
        chain_id,
        genesis_hash,
        protocol_version,
        [base_note.clone(), quote_note.clone()],
        [&"2a".repeat(32), &"2b".repeat(32)],
        &commitments,
        pricing_claim,
        false,
    )
    .expect("build pre-cutover v4 swap");
    assert_eq!(
        v4_swap.action.circuit_id,
        crate::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY
    );
    crate::verify_serialized_asset_orchard_swap_action_for_execution(
        &v4_swap.action,
        &domain,
        false,
        false,
    )
    .expect("v4 swap verifies before cutover");
    crate::verify_serialized_asset_orchard_swap_action_for_execution(
        &v4_swap.action,
        &domain,
        false,
        true,
    )
    .expect("v4 swap verifies on pre-cutover archive replay");
    assert_eq!(
        crate::verify_serialized_asset_orchard_swap_action_for_execution(
            &v4_swap.action,
            &domain,
            true,
            false,
        )
        .expect_err("v4 swap refused live at/after cutover")
        .code(),
        "asset_orchard_legacy_circuit_replay_only"
    );
    assert_eq!(
        crate::verify_serialized_asset_orchard_swap_action_for_execution(
            &v4_swap.action,
            &domain,
            true,
            true,
        )
        .expect_err("v4 swap refused even on archive replay at/after cutover")
        .code(),
        "asset_orchard_legacy_circuit_replay_only"
    );

    // Pre-cutover private egress (v2): proves with public/main v2 circuit and verifies against pinned pow5_v2.bin VK.
    let v2_egress = build_asset_orchard_private_egress_action_with_cutover(
        chain_id,
        genesis_hash,
        protocol_version,
        base_note,
        "pf-recipient-pre-cutover",
        &base_asset_id,
        10,
        0,
        "policy-pre-cutover",
        &"bb".repeat(32),
        &commitments,
        false,
    )
    .expect("build pre-cutover v2 private egress");
    assert_eq!(
        v2_egress.action.circuit_id,
        crate::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    );
    crate::verify_serialized_asset_orchard_private_egress_action_for_execution(
        &v2_egress.action,
        &domain,
        "pf-recipient-pre-cutover",
        &base_asset_id,
        "policy-pre-cutover",
        &"bb".repeat(32),
        false,
        false,
    )
    .expect("v2 private egress verifies before cutover");
    assert_eq!(
        crate::verify_serialized_asset_orchard_private_egress_action_for_execution(
            &v2_egress.action,
            &domain,
            "pf-recipient-pre-cutover",
            &base_asset_id,
            "policy-pre-cutover",
            &"bb".repeat(32),
            true,
            true,
        )
        .expect_err("v2 private egress refused even on archive replay at/after cutover")
        .code(),
        "asset_orchard_private_egress_legacy_circuit_replay_only"
    );

    // Confirm independent generation slots: warming/loading v5/v3 never evicts or
    // disturbs cached v4/v2; explicit eviction retires v4/v2 exactly once; and
    // post-activation requests for v4/v2 are refused without re-running keygen.
    assert!(AssetOrchardSwapProvingKey::is_pre_cutover_cached());
    assert!(AssetOrchardPrivateEgressProvingKey::is_pre_cutover_cached());
    assert!(!AssetOrchardSwapProvingKey::is_pre_cutover_retired());
    assert!(!AssetOrchardPrivateEgressProvingKey::is_pre_cutover_retired());

    let v5_swap_pk = AssetOrchardSwapProvingKey::cached_for_cutover(true).expect("warm v5 swap pk");
    let v3_egress_pk =
        AssetOrchardPrivateEgressProvingKey::cached_for_cutover(true).expect("warm v3 egress pk");
    assert_eq!(
        v5_swap_pk.metadata().circuit_id,
        ASSET_ORCHARD_CIRCUIT_ID_V1
    );
    assert_eq!(
        v3_egress_pk.metadata().circuit_id,
        crate::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1
    );
    assert!(AssetOrchardSwapProvingKey::is_sound_v1_cached());
    assert!(AssetOrchardPrivateEgressProvingKey::is_sound_v1_cached());
    assert!(
        AssetOrchardSwapProvingKey::is_pre_cutover_cached(),
        "loading v5 swap pk must not evict cached v4 swap pk"
    );
    assert!(
        AssetOrchardPrivateEgressProvingKey::is_pre_cutover_cached(),
        "loading v3 egress pk must not evict cached v2 egress pk"
    );
    let still_v4_pk = AssetOrchardSwapProvingKey::cached_for_pre_cutover()
        .expect("v4 swap pk still cached and usable while v5 is warm");
    let still_v2_pk = AssetOrchardPrivateEgressProvingKey::cached_for_pre_cutover()
        .expect("v2 egress pk still cached and usable while v3 is warm");
    assert_eq!(
        still_v4_pk.metadata().circuit_id,
        crate::ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY
    );
    assert_eq!(
        still_v2_pk.metadata().circuit_id,
        crate::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    );
    drop(still_v4_pk);
    drop(still_v2_pk);

    assert!(AssetOrchardSwapProvingKey::evict_pre_cutover());
    assert!(AssetOrchardPrivateEgressProvingKey::evict_pre_cutover());
    assert!(!AssetOrchardSwapProvingKey::is_pre_cutover_cached());
    assert!(!AssetOrchardPrivateEgressProvingKey::is_pre_cutover_cached());
    assert!(AssetOrchardSwapProvingKey::is_pre_cutover_retired());
    assert!(AssetOrchardPrivateEgressProvingKey::is_pre_cutover_retired());
    assert!(AssetOrchardSwapProvingKey::is_sound_v1_cached());
    assert!(AssetOrchardPrivateEgressProvingKey::is_sound_v1_cached());
    assert!(!AssetOrchardSwapProvingKey::evict_pre_cutover());
    assert!(!AssetOrchardPrivateEgressProvingKey::evict_pre_cutover());

    assert_eq!(
        AssetOrchardSwapProvingKey::cached_for_cutover(false)
            .expect_err("retired v4 swap pk must refuse post-activation requests")
            .code(),
        "asset_orchard_swap_v4_pre_cutover_retired"
    );
    assert_eq!(
        AssetOrchardPrivateEgressProvingKey::cached_for_cutover(false)
            .expect_err("retired v2 egress pk must refuse post-activation requests")
            .code(),
        "asset_orchard_private_egress_v2_pre_cutover_retired"
    );
    assert!(!AssetOrchardSwapProvingKey::is_pre_cutover_cached());
    assert!(!AssetOrchardPrivateEgressProvingKey::is_pre_cutover_cached());
}

#[test]
fn pre_cutover_proving_key_slot_warm_new_while_old_serves_evicts_once_and_never_repopulates() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct TrackedKey {
        generation: &'static str,
        drops: Arc<AtomicUsize>,
    }

    impl Drop for TrackedKey {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::AcqRel);
        }
    }

    let old_slot: PreCutoverProvingKeySlot<TrackedKey> = PreCutoverProvingKeySlot::new();
    let new_slot: OnceLock<Arc<TrackedKey>> = OnceLock::new();
    let old_builds = AtomicUsize::new(0);
    let old_drops = Arc::new(AtomicUsize::new(0));
    let new_drops = Arc::new(AtomicUsize::new(0));

    // Unset: load old only.
    let old_a = old_slot
        .get_or_init(
            || {
                old_builds.fetch_add(1, Ordering::AcqRel);
                Ok(TrackedKey {
                    generation: "old",
                    drops: Arc::clone(&old_drops),
                })
            },
            "old_retired",
            "old retired",
        )
        .expect("load old key");
    assert_eq!(old_a.generation, "old");
    assert_eq!(old_builds.load(Ordering::Acquire), 1);
    assert!(old_slot.is_cached());
    assert!(!old_slot.is_retired());
    assert!(new_slot.get().is_none());

    // Scheduled: warm new generation in its independent slot while old serves.
    let new_key = new_slot.get_or_init(|| {
        Arc::new(TrackedKey {
            generation: "new",
            drops: Arc::clone(&new_drops),
        })
    });
    assert_eq!(new_key.generation, "new");
    assert!(old_slot.is_cached());
    assert!(!old_slot.is_retired());

    // Hold an in-flight proof handle to the old key; cache hit does not rebuild.
    let in_flight_old = old_slot
        .get_or_init(
            || {
                old_builds.fetch_add(1, Ordering::AcqRel);
                unreachable!("cached old key must be served without rebuilding")
            },
            "old_retired",
            "old retired",
        )
        .expect("serve cached old key while new is warm");
    assert!(Arc::ptr_eq(&old_a, &in_flight_old));
    assert_eq!(old_builds.load(Ordering::Acquire), 1);
    drop(old_a);

    // Activation: evict/retire old slot once; in-flight handle stays valid until dropped.
    assert!(old_slot.retire(), "first retire evicts cached key");
    assert!(!old_slot.is_cached());
    assert!(old_slot.is_retired());
    assert_eq!(old_drops.load(Ordering::Acquire), 0);
    assert_eq!(in_flight_old.generation, "old");
    assert!(
        !old_slot.retire(),
        "second retire is a no-op and returns false"
    );

    // Post-activation request for old key is refused without re-running keygen.
    let err = old_slot
        .get_or_init(
            || {
                old_builds.fetch_add(1, Ordering::AcqRel);
                Ok(TrackedKey {
                    generation: "old-rebuilt",
                    drops: Arc::clone(&old_drops),
                })
            },
            "old_retired",
            "old retired",
        )
        .expect_err("retired slot must refuse old generation");
    assert_eq!(err.code(), "old_retired");
    assert_eq!(old_builds.load(Ordering::Acquire), 1);
    assert!(!old_slot.is_cached());
    assert!(old_slot.is_retired());

    // In-flight proof completes and drops its Arc -> old key is freed, new key untouched.
    drop(in_flight_old);
    assert_eq!(old_drops.load(Ordering::Acquire), 1);
    assert_eq!(new_drops.load(Ordering::Acquire), 0);
    assert!(new_slot.get().is_some());
}

#[test]
fn pre_cutover_proving_key_slot_drops_evicted_key_outside_write_lock() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DropLockProbe {
        slot: Arc<PreCutoverProvingKeySlot<DropLockProbe>>,
        drops: Arc<AtomicUsize>,
    }

    impl Drop for DropLockProbe {
        fn drop(&mut self) {
            // If `retire()` dropped the evicted key while holding `state.write()`,
            // `try_read()` here would fail with `WouldBlock`.
            assert!(
                self.slot.state.try_read().is_ok(),
                "evicted pre-cutover proving key must be dropped outside the RwLock write lock"
            );
            self.drops.fetch_add(1, Ordering::AcqRel);
        }
    }

    let slot = Arc::new(PreCutoverProvingKeySlot::<DropLockProbe>::new());
    let drops = Arc::new(AtomicUsize::new(0));
    let key = slot
        .get_or_init(
            || {
                Ok(DropLockProbe {
                    slot: Arc::clone(&slot),
                    drops: Arc::clone(&drops),
                })
            },
            "retired",
            "retired",
        )
        .expect("populate slot");
    drop(key);
    assert_eq!(drops.load(Ordering::Acquire), 0);

    assert!(slot.retire());
    assert_eq!(drops.load(Ordering::Acquire), 1);
    assert!(slot.is_retired());
    assert!(!slot.is_cached());
}

#[test]
fn pre_cutover_proving_key_slot_refuses_concurrent_in_flight_build_after_retire() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    struct TrackedBuiltKey {
        slot: Arc<PreCutoverProvingKeySlot<TrackedBuiltKey>>,
        drops: Arc<AtomicUsize>,
    }

    impl Drop for TrackedBuiltKey {
        fn drop(&mut self) {
            assert!(
                self.slot.state.try_read().is_ok(),
                "discarded concurrently-built key must be dropped outside the write lock"
            );
            self.drops.fetch_add(1, Ordering::AcqRel);
        }
    }

    let slot = Arc::new(PreCutoverProvingKeySlot::<TrackedBuiltKey>::new());
    let drops = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let builder_slot = Arc::clone(&slot);
    let builder_drops = Arc::clone(&drops);
    let handle = std::thread::spawn(move || {
        builder_slot.get_or_init(
            || {
                entered_tx.send(()).expect("signal build start");
                release_rx.recv().expect("wait for retire");
                Ok(TrackedBuiltKey {
                    slot: Arc::clone(&builder_slot),
                    drops: builder_drops,
                })
            },
            "old_retired",
            "old retired",
        )
    });

    entered_rx.recv().expect("builder entered keygen");
    // Retire runs immediately without blocking on the in-flight keygen's build_lock.
    assert!(!slot.retire(), "slot was Empty while keygen was in flight");
    assert!(slot.is_retired());
    release_tx.send(()).expect("release builder");

    let build_err = handle
        .join()
        .expect("join builder")
        .err()
        .expect("in-flight pre-cutover build finishing after retire must be refused");
    assert_eq!(build_err.code(), "old_retired");
    assert!(slot.is_retired());
    assert!(!slot.is_cached());
    assert_eq!(drops.load(Ordering::Acquire), 1);
}

#[test]
#[ignore = "benchmark-scale measurement of proving-key keygen time and RSS across cutover"]
fn proving_key_cutover_memory_and_latency_measurement() {
    fn current_vm_rss_kib() -> Option<u64> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                return rest.split_whitespace().next()?.parse::<u64>().ok();
            }
        }
        None
    }

    let rss_baseline = current_vm_rss_kib();

    let t_v4 = std::time::Instant::now();
    let _v4_pk = AssetOrchardSwapProvingKey::cached_for_pre_cutover().expect("v4 swap pk");
    let v4_ms = t_v4.elapsed().as_secs_f64() * 1000.0;
    let rss_after_v4 = current_vm_rss_kib();

    let t_v2 = std::time::Instant::now();
    let _v2_pk =
        AssetOrchardPrivateEgressProvingKey::cached_for_pre_cutover().expect("v2 egress pk");
    let v2_ms = t_v2.elapsed().as_secs_f64() * 1000.0;
    let rss_after_pre_cutover = current_vm_rss_kib();

    // Drop local Arc handles so the static cache is the sole owner before measuring eviction.
    drop(_v4_pk);
    drop(_v2_pk);

    let t_v5 = std::time::Instant::now();
    let _v5_pk = AssetOrchardSwapProvingKey::cached().expect("v5 swap pk");
    let v5_ms = t_v5.elapsed().as_secs_f64() * 1000.0;
    let rss_after_v5 = current_vm_rss_kib();

    let t_v3 = std::time::Instant::now();
    let _v3_pk = AssetOrchardPrivateEgressProvingKey::cached().expect("v3 egress pk");
    let v3_ms = t_v3.elapsed().as_secs_f64() * 1000.0;
    let rss_after_dual_gen = current_vm_rss_kib();

    let t_cutover = std::time::Instant::now();
    let evicted_swap = AssetOrchardSwapProvingKey::evict_pre_cutover();
    let evicted_egress = AssetOrchardPrivateEgressProvingKey::evict_pre_cutover();
    let _warm_v5 = AssetOrchardSwapProvingKey::cached_for_cutover(true).expect("warm v5");
    let _warm_v3 = AssetOrchardPrivateEgressProvingKey::cached_for_cutover(true).expect("warm v3");
    let cutover_warm_access_ms = t_cutover.elapsed().as_secs_f64() * 1000.0;
    let rss_after_evict = current_vm_rss_kib();

    assert!(evicted_swap);
    assert!(evicted_egress);
    assert!(!AssetOrchardSwapProvingKey::is_pre_cutover_cached());
    assert!(!AssetOrchardPrivateEgressProvingKey::is_pre_cutover_cached());
    println!(
        "PK_BENCH baseline_rss_kib={rss_baseline:?} v4_keygen_ms={v4_ms:.1} rss_after_v4_kib={rss_after_v4:?} v2_keygen_ms={v2_ms:.1} rss_after_pre_cutover_kib={rss_after_pre_cutover:?} v5_keygen_ms={v5_ms:.1} rss_after_v5_kib={rss_after_v5:?} v3_keygen_ms={v3_ms:.1} rss_after_dual_gen_kib={rss_after_dual_gen:?} cutover_warm_access_ms={cutover_warm_access_ms:.3} rss_after_evict_kib={rss_after_evict:?}"
    );
}

#[path = "asset_orchard_soundness_review_tests.rs"]
mod soundness_review_tests;

#[test]
fn split_swap_authorizes_each_receipt_and_rejects_reordered_signatures() {
    let domain = asset_swap_test_domain();
    let chain = domain.chain_id.as_str();
    let genesis = crate::asset_orchard_domain_genesis_hash(&domain.genesis_hash).unwrap();
    let seed = |byte: u8| bytes_to_hex(&[byte; 32]);
    let alice = build_asset_orchard_wallet_note(chain, genesis, 1, "a651", 5, &seed(1)).unwrap();
    let bob = build_asset_orchard_wallet_note(chain, genesis, 1, "pfUSDC", 9, &seed(2)).unwrap();
    let encrypt = |note| {
        crate::encrypt_asset_orchard_wallet_note(chain, genesis, 1, note)
            .unwrap()
            .to_bytes()
            .unwrap()
    };
    let alice_bytes = encrypt(&alice);
    let bob_bytes = encrypt(&bob);
    let prepare_alice = |bytes: &[u8]| {
        AssetOrchardSwapLeg::prepare(chain, genesis, 1, &alice, bytes, "pfUSDC", 9, &seed(3))
    };
    assert!(prepare_alice(b"PFAOENC1").is_err());
    assert!(prepare_alice(&bob_bytes).is_err());
    let a = prepare_alice(&alice_bytes).unwrap();
    let b = AssetOrchardSwapLeg::prepare(chain, genesis, 1, &bob, &bob_bytes, "a651", 5, &seed(4))
        .unwrap();
    let pool = [&alice, &bob].map(|n| n.output_commitment.as_hex().to_owned());
    let inputs = [
        a.split_input(chain, genesis, 1, &pool).unwrap(),
        b.split_input(chain, genesis, 1, &pool).unwrap(),
    ];
    let outputs = [
        a.split_output(chain, genesis, 1, 0, &inputs).unwrap(),
        b.split_output(chain, genesis, 1, 1, &inputs).unwrap(),
    ];
    let wire = serde_json::to_string(&(&inputs, &outputs)).unwrap();
    for secret in [
        alice.spend_auth_signing_key.as_str(),
        bob.spend_auth_signing_key.as_str(),
        &seed(3),
        &seed(4),
        alice.nk.as_hex(),
        bob.nk.as_hex(),
        "rseed",
        "rivk",
        "alpha",
        "ovk",
    ] {
        assert!(!wire.contains(secret));
    }
    let (inputs, outputs) = serde_json::from_str(&wire).unwrap();
    let mut proposal =
        split_proposal(chain, genesis, 1, inputs, outputs, test_pricing_claim()).unwrap();
    let blind = pallas::Base::random(OsRng);
    let mut proofs = [
        a.prove_leg(&proposal, 0, &pool, blind).unwrap(),
        b.prove_leg(&proposal, 1, &pool, blind).unwrap(),
    ];
    proofs[0][0] ^= 1;
    assert!(attach_split_proofs(&mut proposal, proofs.clone()).is_err());
    proofs[0][0] ^= 1;
    attach_split_proofs(&mut proposal, proofs).unwrap();
    let json = serde_json::to_value(&proposal).unwrap();
    for input in json["accounting_inputs"].as_array().unwrap() {
        assert!(input.get("output_commitment").is_none());
    }
    assert!(a
        .authorize(
            chain,
            genesis,
            1,
            0,
            &alice,
            &seed(4),
            &test_pricing_claim(),
            &proposal,
            true
        )
        .is_err());
    let (left, receipt) = a
        .authorize(
            chain,
            genesis,
            1,
            0,
            &alice,
            &seed(3),
            &test_pricing_claim(),
            &proposal,
            true,
        )
        .unwrap();
    let (right, _) = b
        .authorize(
            chain,
            genesis,
            1,
            1,
            &bob,
            &seed(4),
            &test_pricing_claim(),
            &proposal,
            true,
        )
        .unwrap();
    assert!(assemble_asset_orchard_swap(
        chain,
        genesis,
        1,
        proposal.clone(),
        [right.clone(), left.clone()]
    )
    .is_err());
    let signed = assemble_asset_orchard_swap(chain, genesis, 1, proposal, [left, right]).unwrap();
    crate::verify_serialized_asset_orchard_swap_action_with_cutover(&signed, &domain, true)
        .unwrap();
    assert!(
        crate::verify_serialized_asset_orchard_swap_action_with_cutover(&signed, &domain, false)
            .is_err()
    );
    let sender = crate::AssetOrchardViewingKey::from_seed(&seed(2)).unwrap();
    let bytes = signed.encrypted_outputs[0].to_bytes().unwrap();
    let cmx = receipt.output_commitment.as_hex();
    assert!(sender
        .incoming(chain, genesis, 1, cmx, &bytes)
        .unwrap()
        .is_none());
    assert!(sender
        .outgoing(chain, genesis, 1, cmx, &bytes)
        .unwrap()
        .is_none());
}

#[test]
#[ignore = "release-only split circuit key generation"]
fn split_swap_pinned_assemblies() {
    let params = asset_orchard_k15_params().unwrap();
    for index in 0..2 {
        let shape = SplitCircuit {
            local: AssetOrchardSwapConservationCircuit::full_shape(),
            index,
            blind: pallas::Base::ZERO,
        };
        let (vk, assembly) = keygen_vk_pinned_assembly(params, &shape).unwrap();
        let mut payload = Vec::new();
        assembly.write(&mut payload).unwrap();
        assert_eq!(
            asset_orchard_swap_runtime_pinned_vk_fingerprint(&vk),
            asset_orchard_swap_runtime_pinned_vk_fingerprint(split_vk(index).unwrap())
        );
        assert_eq!(payload.as_slice(), SPLIT_ASSEMBLIES[index]);
    }
}

#[test]
fn split_verifier_pins_are_distinct() {
    assert_ne!(
        asset_orchard_swap_runtime_pinned_vk_fingerprint(split_vk(0).unwrap()),
        asset_orchard_swap_runtime_pinned_vk_fingerprint(split_vk(1).unwrap())
    );
}

#[test]
#[cfg_attr(debug_assertions, ignore = "two real Halo2 proofs, run with --release")]
fn shielded_funding_two_trees_bind_same_exit_and_nullifier() {
    let chain = "funding-test";
    let hash = "77".repeat(48);
    let genesis = crate::asset_orchard_domain_genesis_hash(&hash).unwrap();
    let domain =
        crate::OrchardAuthorizingDomain::new(chain, &hash, 1, ASSET_ORCHARD_POOL_ID_V1).unwrap();
    let asset = "11".repeat(48);
    let note = |byte: &str| {
        crate::build_asset_orchard_wallet_note(chain, genesis, 1, &asset, 10, &byte.repeat(32))
            .unwrap()
    };
    let input = note("1a");
    let other = note("1b");
    let approved = vec![input.output_commitment.as_hex().to_string()];
    let pool = vec![
        other.output_commitment.as_hex().to_string(),
        approved[0].clone(),
    ];
    let disclosure = "bb".repeat(32);
    let prove = |note, tree: &[String]| {
        build_asset_orchard_private_egress_action_with_cutover(
            chain,
            genesis,
            1,
            note,
            "recipient",
            &asset,
            10,
            0,
            "shielded-funding.v1",
            &disclosure,
            tree,
            true,
        )
    };
    assert!(prove(other, &approved).is_err());
    let spend = prove(input.clone(), &pool).unwrap().action;
    let member = prove(input, &approved).unwrap().action;
    let verify = |a: &_| {
        crate::verify_serialized_asset_orchard_private_egress_action_for_execution(
            a,
            &domain,
            "recipient",
            &asset,
            "shielded-funding.v1",
            &disclosure,
            true,
            false,
        )
    };
    assert_ne!(member.anchor, spend.anchor);
    assert_eq!(
        verify(&spend).unwrap().nullifier,
        verify(&member).unwrap().nullifier
    );
    let mut forged = member.clone();
    forged.anchor = spend.anchor;
    assert!(verify(&forged).is_err());
}
