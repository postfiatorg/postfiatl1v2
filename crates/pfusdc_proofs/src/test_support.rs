//! Signed consensus-v2 blocks for the proof statement tests of this crate and
//! of the crates built on it. Every key is derived from a fixed seed.

use std::ops::RangeInclusive;

use postfiat_crypto_provider::{
    bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context, MlDsa65KeyPair,
};
use postfiat_ordering_fast::{
    certify_consensus_v2_votes, consensus_v2_block_ref,
    consensus_v2_block_ref_with_bridge_exit_root, consensus_v2_block_ref_with_commitment_roots,
    consensus_v2_domain, consensus_v2_proposal_signing_bytes, consensus_v2_vote_signing_bytes,
    leader_for_view, ConsensusV2Validator, ConsensusV2ValidatorSet, CONSENSUS_V2_PROPOSAL_CONTEXT,
    CONSENSUS_V2_VOTE_CONTEXT,
};
use postfiat_types::*;

/// A genesis that validates, with consensus v2 from height 1 and compact
/// votes from `compact_vote_activation_height`.
pub fn test_genesis(
    chain_id: &str,
    protocol_version: u32,
    compact_vote_activation_height: Option<u64>,
) -> Genesis {
    let mut genesis = Genesis::new(chain_id);
    genesis.protocol_version = protocol_version;
    genesis.consensus_v2_activation_height = Some(1);
    genesis.compact_vote_activation_height = compact_vote_activation_height;
    genesis
}

/// `validators` signing in the compact form at `height` when `compact`, in the legacy form otherwise.
pub fn signing_form(
    validators: &ConsensusV2ValidatorSet,
    height: u64,
    compact: bool,
) -> ConsensusV2ValidatorSet {
    let mut set = validators.clone();
    set.compact_vote_activation_height = compact.then_some(height);
    set
}

/// The payload hash a block signs for the archived text `payload`, as the V2
/// export guest opens it.
pub fn archive_payload_hash(
    chain_id: &str,
    genesis_hash: &str,
    protocol_version: u32,
    batch_kind: &str,
    batch_id: &str,
    payload: &str,
) -> String {
    let encoded = serde_json::to_vec(&(
        chain_id,
        genesis_hash,
        protocol_version,
        batch_kind,
        batch_id,
        payload,
    ))
    .expect("archive commitment");
    postfiat_crypto_provider::hash_hex("postfiat.batch_archive_payload.v1", &encoded)
}

pub fn committee_records(validators: &ConsensusV2ValidatorSet) -> Vec<ValidatorRegistryEntry> {
    validators
        .validators
        .iter()
        .map(|validator| ValidatorRegistryEntry {
            node_id: validator.validator_id.clone(),
            algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: validator.public_key_hex.clone(),
            active: true,
        })
        .collect()
}

/// A finality segment over `heights` by [`committee`] on the chain of
/// `genesis_hash`: every block but the last is ancestry, the last is the
/// target. Block `h` is certified in the compact form when `compact(h)`. Each
/// block is a `transparent` batch whose signed payload hash opens to the
/// archived text `[]`, as the V2 export guest checks.
pub struct SignedSegment {
    pub prior_checkpoint_block_id: String,
    pub ancestry: Vec<PfUsdcEgressFinalityStepV1>,
    pub target: BlockRecord,
    pub committee_epoch: u64,
    pub committee: Vec<ValidatorRegistryEntry>,
}

pub fn signed_segment(
    chain_id: &str,
    genesis_hash: &str,
    protocol_version: u32,
    heights: RangeInclusive<u64>,
    compact: impl Fn(u64) -> bool,
) -> SignedSegment {
    let committee_epoch = 1;
    let (validators, keys) = committee();
    let domain = consensus_v2_domain(
        chain_id.to_string(),
        genesis_hash.to_string(),
        protocol_version,
        committee_epoch,
        &validators,
    );
    let records = committee_records(&validators);
    let prior_checkpoint_block_id = "99".repeat(48);
    let mut parent = prior_checkpoint_block_id.clone();
    let mut blocks = Vec::new();
    for height in heights {
        let batch_id = format!("{:096x}", 30_000 + height);
        let block = signed_block_record(
            &domain,
            &signing_form(&validators, height, compact(height)),
            &keys,
            height,
            parent,
            archive_payload_hash(
                chain_id,
                genesis_hash,
                protocol_version,
                "transparent",
                &batch_id,
                "[]",
            ),
            format!("{:096x}", 20_000 + height),
            None,
            "transparent",
            batch_id,
            Vec::new(),
        );
        parent = block.header.block_hash.clone();
        blocks.push(block);
    }
    let target = blocks.pop().expect("a target block");
    SignedSegment {
        prior_checkpoint_block_id,
        ancestry: blocks
            .into_iter()
            .map(|block| PfUsdcEgressFinalityStepV1 {
                block,
                committee_epoch,
                committee: records.clone(),
                governance_payload_json: "[]".to_string(),
                next_committee: Vec::new(),
                next_committee_epoch: 0,
            })
            .collect(),
        target,
        committee_epoch,
        committee: records,
    }
}

pub fn committee() -> (ConsensusV2ValidatorSet, Vec<MlDsa65KeyPair>) {
    seeded_committee(6)
}

/// `validator-i` holds the ML-DSA-65 key of seed `[i + 1; 32]`.
pub fn seeded_committee(count: u8) -> (ConsensusV2ValidatorSet, Vec<MlDsa65KeyPair>) {
    let keys = (0..count)
        .map(|index| ml_dsa_65_keygen_from_seed(&[index + 1; 32]))
        .collect::<Vec<_>>();
    let validators = keys
        .iter()
        .enumerate()
        .map(|(index, key)| ConsensusV2Validator {
            validator_id: format!("validator-{index}"),
            public_key_hex: bytes_to_hex(&key.public_key),
        })
        .collect();
    (
        ConsensusV2ValidatorSet::try_new(validators).expect("committee"),
        keys,
    )
}

fn empty_signature(validator: &ConsensusV2Validator) -> ConsensusV2Signature {
    ConsensusV2Signature {
        algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
        signer: validator.validator_id.clone(),
        public_key_hex: validator.public_key_hex.clone(),
        signature_hex: "00".to_string(),
    }
}

pub fn signed_proposal(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    round: ConsensusV2Round,
    block: ConsensusV2BlockRef,
) -> ConsensusV2Proposal {
    let proposer =
        leader_for_view(&validators.validator_ids(), round.height, round.view).expect("leader");
    let index = validators
        .validators
        .iter()
        .position(|validator| validator.validator_id == proposer)
        .expect("proposer index");
    let mut proposal = ConsensusV2Proposal {
        schema: CONSENSUS_V2_PROPOSAL_SCHEMA.to_string(),
        domain: domain.clone(),
        round,
        block,
        valid_qc: None,
        timeout_certificate_id: None,
        proposer,
        signature: empty_signature(&validators.validators[index]).into(),
    };
    let message = consensus_v2_proposal_signing_bytes(&proposal).expect("proposal bytes");
    let mut signature = empty_signature(&validators.validators[index]);
    signature.signature_hex = bytes_to_hex(
        &ml_dsa_65_sign_with_context(
            &keys[index].private_key,
            &message,
            CONSENSUS_V2_PROPOSAL_CONTEXT,
        )
        .expect("proposal signature"),
    );
    // The legacy form below the set's compact vote activation height, the compact form from it.
    validators
        .set_proposal_signature(&mut proposal, signature)
        .expect("proposal signature form");
    proposal
}

pub fn signed_votes(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    block: &ConsensusV2BlockRef,
) -> Vec<ConsensusV2Vote> {
    validators
        .validators
        .iter()
        .zip(keys)
        .take(validators.quorum)
        .map(|(validator, key)| {
            let mut vote = ConsensusV2Vote {
                schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
                domain: domain.clone(),
                round,
                phase,
                block: Some(block.clone()),
                validator: validator.validator_id.clone(),
                signature: empty_signature(validator),
            };
            let message = consensus_v2_vote_signing_bytes(&vote).expect("vote bytes");
            vote.signature.signature_hex = bytes_to_hex(
                &ml_dsa_65_sign_with_context(&key.private_key, &message, CONSENSUS_V2_VOTE_CONTEXT)
                    .expect("vote signature"),
            );
            vote
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn signed_block_record(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    height: u64,
    parent: String,
    payload_hash: String,
    state_root: String,
    bridge_exit_root: Option<String>,
    batch_kind: &str,
    batch_id: String,
    receipt_ids: Vec<String>,
) -> BlockRecord {
    let block_ref = match bridge_exit_root {
        Some(root) => consensus_v2_block_ref_with_bridge_exit_root(
            domain,
            height,
            parent,
            payload_hash,
            state_root,
            root,
        ),
        None => consensus_v2_block_ref(domain, height, parent, payload_hash, state_root),
    }
    .expect("block ref");
    signed_block_from_ref(
        domain,
        validators,
        keys,
        block_ref,
        batch_kind,
        batch_id,
        receipt_ids,
    )
}

/// A block of `validators` on the chain of `genesis_hash` whose signed
/// payload hash opens to the archived text `payload`. It binds
/// `pftl_uniswap_receipt_root` when one is given.
#[allow(clippy::too_many_arguments)]
pub fn signed_archived_block(
    chain_id: &str,
    genesis_hash: &str,
    protocol_version: u32,
    committee_epoch: u64,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    height: u64,
    parent: String,
    state_root: String,
    pftl_uniswap_receipt_root: Option<String>,
    batch_kind: &str,
    batch_id: String,
    payload: &str,
) -> BlockRecord {
    let domain = consensus_v2_domain(
        chain_id.to_string(),
        genesis_hash.to_string(),
        protocol_version,
        committee_epoch,
        validators,
    );
    let payload_hash = archive_payload_hash(
        chain_id,
        genesis_hash,
        protocol_version,
        batch_kind,
        &batch_id,
        payload,
    );
    let block_ref = match pftl_uniswap_receipt_root {
        Some(root) => consensus_v2_block_ref_with_commitment_roots(
            &domain,
            height,
            parent,
            payload_hash,
            state_root,
            None,
            root,
        ),
        None => consensus_v2_block_ref(&domain, height, parent, payload_hash, state_root),
    }
    .expect("block ref");
    signed_block_from_ref(
        &domain,
        validators,
        keys,
        block_ref,
        batch_kind,
        batch_id,
        Vec::new(),
    )
}

/// The block `block_ref` names, proposed and certified at view 0.
pub fn signed_block_from_ref(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    block_ref: ConsensusV2BlockRef,
    batch_kind: &str,
    batch_id: String,
    receipt_ids: Vec<String>,
) -> BlockRecord {
    let height = block_ref.height;
    let round = ConsensusV2Round { height, view: 0 };
    let proposal = signed_proposal(domain, validators, keys, round, block_ref.clone());
    let prepare_qc = certify_consensus_v2_votes(
        domain,
        validators,
        round,
        ConsensusV2Phase::Prepare,
        Some(block_ref.clone()),
        signed_votes(
            domain,
            validators,
            keys,
            round,
            ConsensusV2Phase::Prepare,
            &block_ref,
        ),
    )
    .expect("prepare QC");
    let precommit_qc = certify_consensus_v2_votes(
        domain,
        validators,
        round,
        ConsensusV2Phase::Precommit,
        Some(block_ref.clone()),
        signed_votes(
            domain,
            validators,
            keys,
            round,
            ConsensusV2Phase::Precommit,
            &block_ref,
        ),
    )
    .expect("precommit QC");
    BlockRecord {
        header: BlockHeader {
            height,
            view: 0,
            parent_hash: block_ref.parent_block_id.clone(),
            proposer: proposal.proposer.clone(),
            batch_kind: batch_kind.to_string(),
            batch_id,
            state_root: block_ref.state_root.clone(),
            bridge_exit_root: block_ref.bridge_exit_root.clone(),
            pftl_uniswap_receipt_root: block_ref.pftl_uniswap_receipt_root.clone(),
            external_lane_export_root: None,
            block_time_ms: None,
            late_votes: Vec::new(),
            receipt_count: receipt_ids.len() as u64,
            certificate_id: "dd".repeat(48),
            certificate: BlockCertificate {
                validators: Vec::new(),
                quorum: 0,
                registry_root: String::new(),
                votes: Vec::new().into(),
            },
            consensus_v2_commit: Some(ConsensusV2Commit {
                schema: CONSENSUS_V2_COMMIT_SCHEMA.to_string(),
                proposal,
                prior_qcs: Vec::new(),
                timeout_certificate: None,
                prepare_qc,
                precommit_qc,
            }),
            block_hash: block_ref.block_id,
        },
        receipt_ids,
        fastpay_pre_state_effects: Vec::new(),
    }
}

/// The compact vote activation height of the boundary tests.
pub const COMPACT_FROM: u64 = 3;

/// The chain's forms: legacy below [`COMPACT_FROM`], compact from it.
pub fn chain_forms(height: u64) -> bool {
    height >= COMPACT_FROM
}

/// The refusal of a target block whose proposal is in the wrong vote form:
/// `ordering_fast::consensus_v2::verify_consensus_v2_proposal` wrapped by
/// `verify_finalized_block`.
pub const TARGET_FORM_REFUSAL: &str =
    "invalid consensus-v2 finality: proposal format differs from activation height";

/// The refusal of an ancestry block whose precommit QC is in the wrong vote
/// form: `ordering_fast::consensus_v2::verify_consensus_v2_qc` wrapped by
/// `verify_finalized_ancestry_block`.
pub const ANCESTRY_FORM_REFUSAL: &str =
    "invalid consensus-v2 ancestry finality: certificate format differs from activation height";

/// `verify(target, compact)` checks a segment over heights 2 to `target` on a
/// chain whose genesis activates compact votes at [`COMPACT_FROM`], with block
/// `h` certified compact when `compact(h)`. The chain's own forms verify with
/// the target before, at and up to two blocks after the activation height. A
/// compact block before it, or a legacy block at or after it, in the ancestry
/// or as the target, is refused with exactly `target_refusal` or
/// `ancestry_refusal`, the error the caller returns for that position.
pub fn assert_compact_boundary(
    verify: impl Fn(u64, &dyn Fn(u64) -> bool) -> Result<(), String>,
    target_refusal: &str,
    ancestry_refusal: &str,
) {
    for target in [
        COMPACT_FROM - 1,
        COMPACT_FROM,
        COMPACT_FROM + 1,
        COMPACT_FROM + 2,
    ] {
        verify(target, &chain_forms)
            .unwrap_or_else(|error| panic!("chain forms up to {target}: {error}"));
    }
    for (target, wrong) in [
        (COMPACT_FROM - 1, COMPACT_FROM - 1),
        (COMPACT_FROM, COMPACT_FROM - 1),
        (COMPACT_FROM, COMPACT_FROM),
        (COMPACT_FROM + 1, COMPACT_FROM),
        (COMPACT_FROM + 1, COMPACT_FROM + 1),
        (COMPACT_FROM + 2, COMPACT_FROM + 1),
    ] {
        let forms = |height: u64| chain_forms(height) != (height == wrong);
        let error = verify(target, &forms).expect_err("a block in the wrong form");
        let expected = if wrong == target {
            target_refusal
        } else {
            ancestry_refusal
        };
        assert_eq!(error, expected, "target {target}, wrong form at {wrong}");
    }
}

/// On a chain whose genesis sets no activation height every block is legacy:
/// the legacy forms verify at every height and a compact block, as the target
/// or in the ancestry, is refused with exactly `target_refusal` or
/// `ancestry_refusal`.
pub fn assert_legacy_only(
    verify: impl Fn(u64, &dyn Fn(u64) -> bool) -> Result<(), String>,
    target_refusal: &str,
    ancestry_refusal: &str,
) {
    for target in [COMPACT_FROM - 1, COMPACT_FROM, COMPACT_FROM + 1] {
        verify(target, &|_| false)
            .unwrap_or_else(|error| panic!("legacy forms up to {target}: {error}"));
        let error = verify(target, &|height| height == target).expect_err("a compact block");
        assert_eq!(error, target_refusal, "compact target {target}");
        if target > COMPACT_FROM - 1 {
            // The segment starts at height 2: only these targets have an ancestry.
            let error = verify(target, &|height| height == target - 1)
                .expect_err("a compact block in the ancestry");
            assert_eq!(error, ancestry_refusal, "target {target}, compact ancestry");
        }
    }
}
